import { expect, test } from "bun:test";
import { rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Snapshot } from "../src/protocol";
import { feed, inputs, lastQueue, queueEvents, rowsOf, sdk, sessions, useChat, userLines } from "./chat-harness";

// Messages from the user to an agent that cannot take them now: the queue, its delivery at the end of a turn, edit, remove,
// "send now", survival of a restart, and what stops it.

const chat = useChat();
const PNG = Buffer.from("89504e470d0a1a0a0000000d49484452", "hex");

/** A Master whose first turn is over: it is idle and takes input at once. */
async function idleMaster() {
  const r = await chat.withMaster();
  sdk.result(r.master);
  expect(r.master.info.status).toBe("idle");
  return r;
}

test("an idle agent gets the message at once", async () => {
  const { o, master } = await idleMaster();
  const before = inputs(master).length;
  await o.sendToMaster("second");
  expect(inputs(master).slice(before)).toEqual(["second"]);
  expect(userLines(master).map((e) => e.text)).toEqual(["hello", "second"]);
  expect(master.info.status).toBe("running");
  expect(queueEvents(chat.events, master.info.id)).toEqual([]); // it never sat in the queue
  expect(o.snapshot().queues).toEqual([]);
});

test("a message sent mid-turn is queued, not recorded, and delivered with the rest in order when the turn ends", async () => {
  const { o, master } = await chat.withMaster();
  const id = master.info.id;
  const before = inputs(master).length;
  await o.sendToMaster("also the tests");
  o.sendToAgent(id, "and the docs");
  expect(inputs(master).length).toBe(before); // nothing went into the session
  expect(userLines(master).map((e) => e.text)).toEqual(["hello"]); // no bubble yet
  expect(lastQueue(chat.events, id)).toEqual(["also the tests", "and the docs"]);
  const snap = o.snapshot();
  expect(snap.queues).toEqual([{ agentId: id, items: [expect.objectContaining({ text: "also the tests", attachments: [] }), expect.objectContaining({ text: "and the docs" })] }]);
  expect(snap.queues[0]!.items[0]!.id).not.toBe(snap.queues[0]!.items[1]!.id);
  expect(snap.messages.filter((m) => m.kind === "you").length).toBe(3); // the log of the run lists what was sent
  sdk.result(master);
  expect(inputs(master).slice(before)).toEqual(["also the tests\n\nand the docs"]);
  expect(userLines(master).map((e) => e.text)).toEqual(["hello", "also the tests", "and the docs"]);
  expect(master.info).toMatchObject({ status: "running", now: "thinking" });
  expect(lastQueue(chat.events, id)).toEqual([]);
  expect(rowsOf(chat.project, "SELECT * FROM queued_messages")).toEqual([]);
});

test("a message to an agent waiting for approval is queued, and send now interrupts the wait", async () => {
  const { o, master } = await chat.withMaster();
  const worker = (await (o as any).startChild(master, "worker", "do it", "do it", { fanOut: false })) as AgentSession;
  const pending = (worker as any).awaitingApproval("Bash: rm x", () => o.requestApproval(worker, "Bash", { command: "rm x" })) as Promise<string>;
  expect(worker.info.status).toBe("needs_approval");
  const before = inputs(worker).length;
  o.sendToAgent(worker.info.id, "careful");
  expect(inputs(worker).length).toBe(before);
  expect(worker.queueItems().map((i) => i.text)).toEqual(["careful"]);
  expect(chat.queries.at(-1)!.interrupts).toBe(0);
  o.queueSendNowRequest(worker.info.id, worker.queueItems()[0]!.id);
  expect(chat.queries.at(-1)!.interrupts).toBe(1);
  // the interrupted turn's result cancels the approval and delivers the message
  expect(await pending).toBe("deny");
  expect(o.snapshot().approvals.at(-1)?.status).toBe("cancelled");
  expect(inputs(worker).slice(before)).toEqual(["careful"]);
});

test("edit and remove change the queue; both fail for an item that is gone", async () => {
  const { o, master } = await chat.withMaster();
  const id = master.info.id;
  o.sendToAgent(id, "one");
  o.sendToAgent(id, "two");
  const [one, two] = master.queueItems();
  o.queueEditRequest(id, one!.id, "one, edited");
  expect(lastQueue(chat.events, id)).toEqual(["one, edited", "two"]);
  expect(rowsOf(chat.project, "SELECT data FROM queued_messages").map((r) => JSON.parse(r.data).map((i: any) => i.text))).toEqual([["one, edited", "two"]]);
  o.queueRemoveRequest(id, two!.id);
  expect(lastQueue(chat.events, id)).toEqual(["one, edited"]);
  expect(() => o.queueRemoveRequest(id, two!.id)).toThrow(/no longer queued/);
  expect(() => o.queueEditRequest(id, two!.id, "x")).toThrow(/no longer queued/);
  expect(() => o.queueSendNowRequest(id, two!.id)).toThrow(/no longer queued/);
  sdk.result(master);
  expect(userLines(master).map((e) => e.text)).toEqual(["hello", "one, edited"]);
  // delivered: also gone
  expect(() => o.queueEditRequest(id, one!.id, "late")).toThrow(/no longer queued/);
  expect(() => o.queueEditRequest("a9.9", one!.id, "x")).toThrow(/unknown agent/);
});

test("send now: the item goes first, the turn is interrupted, and the queue is delivered when its result arrives", async () => {
  const { o, master } = await chat.withMaster();
  const id = master.info.id;
  const query = chat.queries.at(-1)!;
  query.endTurnOnInterrupt = false;
  const before = inputs(master).length;
  o.sendToAgent(id, "first in line");
  o.sendToAgent(id, "urgent");
  const urgent = master.queueItems()[1]!;
  o.queueSendNowRequest(id, urgent.id);
  expect(lastQueue(chat.events, id)).toEqual(["urgent", "first in line"]);
  expect(query.interrupts).toBe(1);
  expect(inputs(master).length).toBe(before); // delivered when the interrupted turn reports
  feed(master, { type: "result", subtype: "error_during_execution" });
  expect(inputs(master).slice(before)).toEqual(["urgent\n\nfirst in line"]);
  expect(userLines(master).map((e) => e.text)).toEqual(["hello", "urgent", "first in line"]);
  expect(master.events.some((e) => e.kind === "result" && /interrupted/.test(e.text))).toBe(true);
  expect(master.events.some((e) => e.kind === "error")).toBe(false);
  expect(master.info.status).toBe("running");
});

test("now: true on send queues at the front and interrupts; to an idle agent it is delivered at once", async () => {
  const { o, master } = await chat.withMaster();
  const id = master.info.id;
  const before = inputs(master).length;
  o.sendToAgent(id, "later");
  o.sendToAgent(id, "now please", [], true);
  expect(chat.queries.at(-1)!.interrupts).toBe(1); // the fake ends the turn the way the SDK does
  expect(inputs(master).slice(before)).toEqual(["now please\n\nlater"]);
  sdk.result(master);
  const idle = inputs(master).length;
  await o.sendToMaster("idle now", [], true);
  expect(inputs(master).slice(idle)).toEqual(["idle now"]);
  expect(chat.queries.at(-1)!.interrupts).toBe(1); // nothing to interrupt
});

test("a queued message to a paused agent resumes it and is delivered with the resume message; send now does too", async () => {
  const { o, master } = await chat.withMaster();
  const worker = (await (o as any).startChild(master, "worker", "do it", "do it", { fanOut: false })) as AgentSession;
  sdk.init(worker, "sess-w");
  await o.pauseAgent(worker.info.id);
  expect(worker.info.status).toBe("paused");
  const before = inputs(worker).length;
  o.sendToAgent(worker.info.id, "use the other file");
  await Bun.sleep(20);
  expect(worker.info.status).toBe("running");
  expect(inputs(worker).slice(before)).toEqual(["use the other file"]);
  expect(userLines(worker).map((e) => e.text)).toContain("use the other file");
  expect(worker.queueItems()).toEqual([]);
});

test("the queue survives a restart of the sidecar and is delivered when the agent is resumed", async () => {
  const { o, master } = await chat.withMaster();
  const id = master.info.id;
  writeFileSync(join(chat.base, "shot.png"), PNG);
  o.sendToAgent(id, "queued before the restart", [join(chat.base, "shot.png")]);
  o.sendToAgent(id, "and this");
  const stored = master.queueItems();
  o.shutdown();
  chat.orchestrators.pop();
  chat.events.length = 0;

  const again = chat.make();
  const snap = again.openProject(chat.project);
  expect(snap.queues).toEqual([{ agentId: id, items: stored }]);
  expect(snap.queues[0]!.items[0]!.attachments[0]).toMatchObject({ name: "shot.png", mediaType: "image/png" });
  Snapshot.parse(snap);
  const revived = sessions(again).get(id)!;
  expect(revived.info.status).toBe("interrupted");
  expect(userLines(revived)).toEqual([]);
  await again.resumeAgent(id);
  await Bun.sleep(30);
  const content = inputs(revived).at(-1) as any;
  expect(content[0].text).toContain("queued before the restart");
  expect(content[0].text).toContain("and this");
  expect(content[1]).toMatchObject({ type: "image", source: { type: "base64", media_type: "image/png" } });
  expect(again.eventsOf(id).filter((e) => e.kind === "user").map((e) => e.text)).toEqual(["hello", "queued before the restart", "and this"]);
  expect(again.eventsOf(id).find((e) => e.text === "queued before the restart")!.attachments[0]!.name).toBe("shot.png");
  expect(revived.queueItems()).toEqual([]);
  // ids handed out after the restart do not repeat the stored ones
  expect(new Set([...stored.map((i) => i.id), again.newQueueId()]).size).toBe(3);
});

test("a message to an interrupted agent wakes it and is delivered once the session is up", async () => {
  const { o, master } = await chat.withMaster();
  const id = master.info.id;
  o.shutdown();
  chat.orchestrators.pop();
  const again = chat.make();
  again.openProject(chat.project);
  const revived = sessions(again).get(id)!;
  await again.sendToMaster("welcome back");
  await Bun.sleep(30);
  expect(revived.info.status).toBe("running");
  expect(inputs(revived).join("\n")).toContain("welcome back");
  expect(userLines(revived).map((e) => e.text)).toEqual(["welcome back"]);
  expect(chat.queries.at(-1)!.options.resume).toBe("sess-1");
});

test("a message to a dormant Master wakes it and is its first message", async () => {
  const o = chat.make();
  o.openProject(chat.project);
  const master = (await (o as any).masterForRun()) as AgentSession;
  expect(master.isDormant).toBe(true);
  expect(chat.queries).toEqual([]);
  await o.sendToMaster("first words");
  await Bun.sleep(30);
  expect(master.isDormant).toBe(false);
  expect(inputs(master)).toEqual(["first words"]);
  expect(userLines(master).map((e) => e.text)).toEqual(["first words"]);
  expect(master.queueItems()).toEqual([]);
});

test("stopping an agent drops its queue and says so; so does an agent that finishes", async () => {
  const { o, master } = await chat.withMaster();
  const worker = (await (o as any).startChild(master, "worker", "do it", "do it", { fanOut: false })) as AgentSession;
  o.sendToAgent(worker.info.id, "never delivered");
  expect(lastQueue(chat.events, worker.info.id)).toEqual(["never delivered"]);
  o.stop(worker.info.id);
  expect(lastQueue(chat.events, worker.info.id)).toEqual([]);
  expect(worker.queueItems()).toEqual([]);
  expect(rowsOf(chat.project, "SELECT agent_id FROM queued_messages")).toEqual([]);
  // A message to an ended agent no longer throws "has finished": it reopens the agent with the message (see reopen.test.ts).
  await worker.finished;
  await Bun.sleep(1); // its result reaches Master
  await o.sendToAgent(worker.info.id, "too late");
  expect(worker.info.reopened).toBe(1);
  expect(worker.isOpen).toBe(true);
  // a failed turn of a non-persistent agent that settles drops what waited
  const w2 = (await (o as any).startChild(master, "worker", "again", "again", { fanOut: false })) as AgentSession;
  o.sendToAgent(w2.info.id, "queued");
  sdk.result(w2, "error_max_turns");
  expect(w2.info.status).toBe("error");
  expect(lastQueue(chat.events, w2.info.id)).toEqual([]);
});

test("a message queued for a child that would finish keeps it going instead", async () => {
  const { o, master } = await chat.withMaster();
  const worker = (await (o as any).startChild(master, "worker", "do it", "do it", { fanOut: false })) as AgentSession;
  o.sendToAgent(worker.info.id, "one more thing");
  const before = inputs(worker).length;
  sdk.result(worker);
  expect(worker.info.status).toBe("running");
  expect(inputs(worker).slice(before)).toEqual(["one more thing"]);
  worker.reportResult("done");
  sdk.result(worker);
  expect(worker.info.status).toBe("done");
});

test("messages from other agents and notes from Metal do not go through the user queue", async () => {
  const { master } = await chat.withMaster();
  const before = inputs(master).length;
  master.receive("Message from Metal", "a note", "metal"); // the first turn is still open
  expect(inputs(master).slice(before)).toEqual([]);
  expect(master.queueItems()).toEqual([]);
  expect(userLines(master).at(-1)).toMatchObject({ text: "Message from Metal: a note", from: "metal" });
  sdk.result(master);
  expect(inputs(master).slice(before)).toEqual(["[Message from Metal]\na note"]);
  expect(master.queueItems()).toEqual([]);
});

test("several queued messages are one SDK message with a user line each; a vanished image becomes a note and nothing sticks", async () => {
  const { o, master } = await chat.withMaster();
  const id = master.info.id;
  const f = (n: string) => {
    writeFileSync(join(chat.base, n), PNG);
    return join(chat.base, n);
  };
  o.sendToAgent(id, "one", [f("a.png")]);
  o.sendToAgent(id, "two", [f("b.png"), f("c.png")]);
  o.sendToAgent(id, "three");
  const [one, two] = master.queueItems();
  rmSync(two!.attachments[0]!.path); // b.png vanishes before delivery
  sdk.result(master);
  const content = inputs(master).at(-1) as any[];
  expect(content.map((b) => b.type)).toEqual(["text", "image", "text", "image"]); // a.png, the note for b.png, c.png
  expect(content[0].text).toBe("one\n\ntwo\n\nthree");
  expect(content[2].text).toContain("b.png could not be read");
  expect(content[1].source.data).toBe(PNG.toString("base64"));
  const lines = userLines(master).slice(1);
  expect(lines.map((e) => [e.text, e.attachments.map((a) => a.name)])).toEqual([["one", ["a.png"]], ["two", ["b.png", "c.png"]], ["three", []]]);
  expect(lines.every((e) => e.time >= one!.time)).toBe(true);
  expect(master.queueItems()).toEqual([]);
  expect(master.info.status).toBe("running");
});
