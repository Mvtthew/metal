import { beforeEach, expect, spyOn, test } from "bun:test";
import { existsSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentSession } from "../src/agent";
import type { Orchestrator } from "../src/orchestrator";
import { git } from "../src/worktree";
import { feed, inputs, ROLE, rowsOf, sdk, sessions, until, useChat } from "./chat-harness";

// An agent that has ended (reported, ended without a report, failed, stopped) is reopened with its context when its spawner
// writes to it (message_agent, ask_agent) or the user does (agent.send): same session, same id, name, role, worktree; its new
// result reaches its spawner as usual.

const chat = useChat();

beforeEach(() => {
  const roles = join(chat.project, ".metal", "roles");
  writeFileSync(join(roles, "master.md"), ROLE("master", "can_spawn: [worker, lead, dev]\n", "spawn_agent, report_result, reply"));
  writeFileSync(join(roles, "lead.md"), ROLE("lead", "can_spawn: [worker]\n", "spawn_agent, report_result, reply"));
  writeFileSync(join(roles, "dev.md"), ROLE("dev", "isolation: worktree\n"));
});

type How = "reported" | "unreported" | "failed" | "stopped";
const LABEL: Record<How, string> = { reported: "reported", unreported: "ended without a report", failed: "failed", stopped: "stopped" };
const FIRST: Record<How, string> = { reported: "first", unreported: "first", failed: "first", stopped: "stopped by you" };

async function spawn(o: Orchestrator, parent: AgentSession, role = "worker", taskId?: number): Promise<AgentSession> {
  const c = (await o.spawnChild(parent, role, "do it", undefined, taskId)) as AgentSession;
  if (c.info.status !== "queued") sdk.init(c, `sess-${c.info.id}`);
  return c;
}

/** The agent ends the way `how` says, and its result has reached its spawner's inbox. */
async function endAs(o: Orchestrator, c: AgentSession, how: How, text = "first") {
  if (how === "reported") {
    c.reportResult(text);
    sdk.result(c);
  } else if (how === "unreported") {
    sdk.text(c, "m1", text);
    sdk.result(c); // nudged
    sdk.result(c);
  } else if (how === "failed") {
    sdk.text(c, "m1", text);
    sdk.result(c, "error_max_turns");
  } else {
    o.stop(c.info.id, "stopped by you");
  }
  await c.finished;
  await Bun.sleep(1);
}

/** The opening message of the new session: the first input of the agent's new queue. */
const opening = (c: AgentSession) => until("the reopened session gets its first message", () => inputs(c)[0] as string | undefined);
const lastQuery = (c: AgentSession) => chat.queries.filter((q) => q.owner === c).at(-1)!;
const systemLines = (a: AgentSession) => a.events.filter((e) => e.kind === "system").map((e) => e.text);
const head = (how: How, by = "Master") => `You had ended (${LABEL[how]}). ${by} reopened you. Your earlier result was delivered; do what is asked below and call report_result again with what is new.`;
const task = (o: Orchestrator, id: number) => o.snapshot().tasks.find((t) => t.id === id)!;
const add = (o: Orchestrator, master: AgentSession, title = "Fix the redirect") => Number(/#(\d+)/.exec(o.taskCreate(master, { title }))![1]);

// ---- message_agent -----------------------------------------------------------------------------------------

for (const how of ["reported", "unreported", "failed", "stopped"] as const) {
  test(`message_agent reopens an agent that ${LABEL[how]}: same session, new result with its label, the old promise stays as it was`, async () => {
    const { o, master } = await chat.withMaster();
    const c = await spawn(o, master);
    const sess = c.info.sessionId!;
    const oldFinished = c.finished;
    await endAs(o, c, how);
    expect(c.info.status).toBe(how === "failed" ? "error" : how === "stopped" ? "stopped" : "done");
    sdk.result(master); // Master reads the first result (its turn was open)
    expect(String(inputs(master).at(-1))).toContain(`[Result from Worker #1 (${LABEL[how]})]`);
    if (how !== "reported") expect(String(inputs(master).at(-1))).toContain("Worker #1 is closed. message_agent reopens it with its context.");

    expect(await o.messageChild(master, "Worker #1", "also do X")).toBe("Reopened Worker #1 with your message.");
    expect(c.info).toMatchObject({ reopened: 1, ending: null, sessionId: sess });
    expect(c.isOpen).toBe(true);
    expect(systemLines(c)).toContain("reopened by Master");
    expect(c.finished).not.toBe(oldFinished);
    expect(await oldFinished).toContain(FIRST[how]); // the old result is still the old result
    // the parent has open work again and cannot report
    expect(o.openWork(master)).toEqual([{ label: "Worker #1", blocks: true }]);
    expect(master.reportResult("done")).toContain("Not recorded: still open: Worker #1");

    const first = await opening(c);
    expect(first).toBe(`${head(how)}\n\n[Message from Master]\nalso do X`);
    expect(lastQuery(c).options.resume).toBe(sess);
    expect(c.info.status).toBe("running");

    // the second episode ends and its result is delivered with its own label
    sdk.init(c, sess);
    c.reportResult("second");
    sdk.result(c);
    expect(await c.finished).toBe("second");
    await Bun.sleep(1);
    expect(c.info.ending).toBe("reported");
    expect(o.openWork(master)).toEqual([]);
    sdk.result(master);
    expect(String(inputs(master).at(-1))).toBe("[Result from Worker #1 (reported)]\nsecond");
  });
}

test("a first episode that reported does not make the second one reported: an episode that ends without a report is labelled so", async () => {
  const { o, master } = await chat.withMaster();
  const c = await spawn(o, master);
  await endAs(o, c, "reported", "R1");
  sdk.result(master);
  await o.messageChild(master, "Worker #1", "one more thing");
  await opening(c);
  sdk.init(c, c.info.sessionId!);
  sdk.text(c, "m2", "half an answer");
  sdk.result(c); // nudged
  expect(inputs(c).at(-1)).toContain("report_result");
  sdk.result(c);
  expect(await c.finished).toBe("half an answer");
  expect(c.info.ending).toBe("unreported");
  await Bun.sleep(1);
  sdk.result(master);
  expect(String(inputs(master).at(-1))).toContain("[Result from Worker #1 (ended without a report)]\nhalf an answer");
});

test("input the agent never read is kept and goes into the opening message, before the new note", async () => {
  const { o, master } = await chat.withMaster();
  const c = await spawn(o, master);
  expect(o.messageChild(master, "Worker #1", "unread note")).toContain("Message sent"); // sits in its inbox
  sdk.text(c, "m1", "half");
  sdk.result(c, "error_max_turns"); // a failed turn settles with the input kept
  await c.finished;
  await Bun.sleep(1);
  expect(c.info.status).toBe("error");
  expect(c.pendingInput()).toEqual(["[Message from Master]\nunread note"]);
  sdk.result(master); // Master reads "Not delivered ..." and the failure
  expect(inputs(master).map(String).join("\n")).toContain("[Not delivered: Worker #1 has ended. message_agent reopens it.]");
  await o.messageChild(master, "Worker #1", "new note");
  expect(await opening(c)).toBe(`${head("failed")}\n\n[Message from Master]\nunread note\n\n[Message from Master]\nnew note`);
  expect(c.pendingInput()).toEqual([]);
});

test("an empty assistant message at the start of a resumed session is harmless", async () => {
  const { o, master } = await chat.withMaster();
  const c = await spawn(o, master);
  await endAs(o, c, "reported");
  await o.messageChild(master, "Worker #1", "go on");
  await opening(c);
  feed(c, { type: "assistant", parent_tool_use_id: null, message: { id: "m0", content: [] } });
  sdk.init(c, c.info.sessionId!);
  expect(c.info.status).toBe("running");
  expect(c.events.filter((e) => e.kind === "assistant")).toEqual([]);
  c.reportResult("fine");
  sdk.result(c);
  expect(await c.finished).toBe("fine");
});

test("reopened counts every reopen and the snapshot says so", async () => {
  const { o, master } = await chat.withMaster();
  const c = await spawn(o, master);
  await endAs(o, c, "reported", "R1");
  for (let n = 1; n <= 2; n++) {
    await o.messageChild(master, "Worker #1", `round ${n}`);
    await opening(c);
    sdk.init(c, c.info.sessionId!);
    c.reportResult(`R${n + 1}`);
    sdk.result(c);
    await c.finished;
    await Bun.sleep(1);
    expect(c.info.reopened).toBe(n);
  }
  expect(o.snapshot().agents.find((a) => a.id === c.info.id)!.reopened).toBe(2);
  expect(systemLines(c).filter((l) => l === "reopened by Master")).toHaveLength(2);
  expect(chat.events.some((e) => e.event === "agent.updated" && e.agent.id === c.info.id && e.agent.reopened === 2)).toBe(true);
});

test("two messages at once reopen the agent once; the second is an ordinary note", async () => {
  const { o, master } = await chat.withMaster();
  const c = await spawn(o, master);
  await endAs(o, c, "reported");
  const [a, b] = await Promise.all([o.messageChild(master, "Worker #1", "one"), o.messageChild(master, "Worker #1", "two")]);
  expect(a).toBe("Reopened Worker #1 with your message.");
  expect(String(b)).toContain("Worker #1");
  expect(c.info.reopened).toBe(1);
  expect(await opening(c)).toBe(`${head("reported")}\n\n[Message from Master]\none\n\n[Message from Master]\ntwo`);
});

// ---- the cap, the queue, the linked task -------------------------------------------------------------------

test("a reopened agent goes through the queue like a restart and counts against the cap when it runs", async () => {
  const { o, master } = await chat.withMaster();
  o.limits.maxConcurrent = 1;
  sdk.result(master); // idle: holds no slot
  const w1 = await spawn(o, master);
  await endAs(o, w1, "reported");
  sdk.result(master);
  sdk.result(master);
  expect(master.info.status).toBe("idle");
  const w2 = await spawn(o, master);
  expect(w2.info.status).toBe("running");
  await o.messageChild(master, "Worker #1", "again please");
  expect(w1.info.status).toBe("queued");
  expect(w1.isOpen).toBe(true);
  expect(chat.queries.filter((q) => q.owner === w1)).toHaveLength(1); // only its first session
  w2.reportResult("w2 done");
  sdk.result(w2);
  await w2.finished;
  await Bun.sleep(1);
  sdk.result(master); // Master takes the result of Worker #2 and ends that turn too
  sdk.result(master);
  await opening(w1);
  expect(w1.info.status).toBe("running");
  expect(chat.queries.filter((q) => q.owner === w1)).toHaveLength(2);
  expect(chat.events.some((e) => e.event === "account.updated" && e.account.active >= 1)).toBe(true);
});

test("a reopen at a full cap goes straight to queued: the account never counts more than the cap, not even for one event", async () => {
  const { o, master } = await chat.withMaster();
  o.limits.maxConcurrent = 2;
  sdk.result(master); // idle: holds no slot
  const w1 = await spawn(o, master);
  await endAs(o, w1, "reported");
  sdk.result(master);
  sdk.result(master);
  expect(master.info.status).toBe("idle");
  const w2 = await spawn(o, master);
  const w3 = await spawn(o, master);
  expect([w2.info.status, w3.info.status]).toEqual(["running", "running"]); // 2 of 2
  const from = chat.events.length;
  await o.messageChild(master, "Worker #1", "again please");
  expect(w1.info.status).toBe("queued");
  expect(w1.info.now).toContain("waits for a slot");
  // free a slot (Master is not woken by it: it would count too, and it is never gated): the reopened agent opens its session
  o.stopChild(master, "Worker #2");
  await opening(w1);
  expect(w1.info.status).toBe("running");
  const seen = chat.events.slice(from);
  const accounts = seen.flatMap((e) => (e.event === "account.updated" ? [e.account] : []));
  expect(accounts.length).toBeGreaterThan(0);
  expect(Math.max(...accounts.map((a) => a.active))).toBeLessThanOrEqual(2);
  // the reopened agent is never shown as starting before it has a slot: its first status after the reopen is queued
  const mine = seen.flatMap((e) => (e.event === "agent.updated" && e.agent.id === w1.info.id ? [e.agent.status] : []));
  expect(mine[0]).toBe("queued");
  expect(mine.slice(0, mine.indexOf("running"))).not.toContain("starting");
  // every agent update, replayed: the agents holding a slot never exceed the cap
  const status = new Map<string, string>();
  for (const a of sessions(o).values()) status.set(a.info.id, "done");
  for (const e of chat.events.slice(from)) {
    if (e.event !== "agent.updated") continue;
    status.set(e.agent.id, e.agent.status);
    const holding = [...status.values()].filter((st) => ["starting", "running"].includes(st)).length;
    expect(holding).toBeLessThanOrEqual(2);
  }
});

test("a reopen counts as an open child again for the fan-out guard and asks for no approval itself", async () => {
  const { o, master } = await chat.withMaster();
  o.limits.fanOutApproval = 3;
  o.limits.maxConcurrent = 10;
  const w1 = await spawn(o, master);
  await endAs(o, w1, "reported");
  await spawn(o, master); // Worker #2 is open
  const asked = () => chat.events.filter((e) => e.event === "approval.requested").length;
  expect(asked()).toBe(0);
  await o.messageChild(master, "Worker #1", "again"); // two open children now, and no approval for the reopen
  expect(asked()).toBe(0);
  const spawning = o.spawnChild(master, "worker", "a third").catch((e: Error) => e);
  await until("the fan-out approval", () => asked() === 1);
  const ap = chat.events.find((e) => e.event === "approval.requested") as any;
  expect(ap.approval.summary).toContain("Start Worker");
  o.resolveApproval(ap.approval.id, "deny");
  expect(String(await spawning)).toContain("declined");
});

test("the linked task goes back to doing when its agent is reopened and is done again when it reports; a blocked one too", async () => {
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  const id = add(o, master);
  const w = await spawn(o, master, "worker", id);
  await endAs(o, w, "reported");
  expect(task(o, id)).toMatchObject({ status: "done", owner: "Worker #1" });
  await o.messageChild(master, "Worker #1", "it still fails");
  expect(task(o, id)).toMatchObject({ status: "doing", owner: "Worker #1", ownerId: w.info.id });
  await opening(w);
  sdk.init(w, w.info.sessionId!);
  w.reportResult("fixed for real");
  sdk.result(w);
  await w.finished;
  expect(task(o, id)).toMatchObject({ status: "done" });
  // blocked: an agent that failed
  const id2 = add(o, master, "Second task");
  const w2 = await spawn(o, master, "worker", id2);
  await endAs(o, w2, "failed");
  expect(task(o, id2)).toMatchObject({ status: "blocked" });
  await o.messageChild(master, "Worker #2", "retry");
  expect(task(o, id2)).toMatchObject({ status: "doing", ownerId: w2.info.id });
});

// ---- no session --------------------------------------------------------------------------------------------

test("an agent stopped before it ever started is started again from its task, with the new message after it", async () => {
  const { o, master } = await chat.withMaster();
  o.limits.maxConcurrent = 1; // Master's open turn holds the slot
  const w = await spawn(o, master);
  expect(w.info.status).toBe("queued");
  o.stop(w.info.id);
  await w.finished;
  await Bun.sleep(1);
  expect(w.info.sessionId).toBeNull();
  expect(await o.messageChild(master, "Worker #1", "start with the tests")).toBe("Reopened Worker #1 with your message.");
  for (let i = 0; i < 3 && w.info.status !== "running"; i++) sdk.result(master);
  const first = String(await opening(w));
  expect(first).toContain("do it");
  expect(first).toContain("[Message from Master]\nstart with the tests");
  expect(first).not.toContain("You had ended");
  expect(lastQuery(w).options.resume).toBeUndefined();
  expect(w.info.reopened).toBe(1);
});

// ---- the user ----------------------------------------------------------------------------------------------

test("the user's agent.send reopens an ended agent with the message; its result reaches its parent", async () => {
  const { o, master } = await chat.withMaster();
  const c = await spawn(o, master);
  await endAs(o, c, "reported");
  sdk.result(master);
  await o.sendToAgent(c.info.id, "please also check the docs");
  expect(c.info.reopened).toBe(1);
  expect(systemLines(c)).toContain("reopened by you");
  expect(await opening(c)).toBe(`${head("reported", "you").replace("you reopened", "The user reopened")}\n\nplease also check the docs`);
  expect(c.events.some((e) => e.kind === "user" && e.from === "you" && e.text === "please also check the docs")).toBe(true);
  expect(o.openWork(master)).toEqual([{ label: "Worker #1", blocks: true }]);
  sdk.init(c, c.info.sessionId!);
  c.reportResult("docs checked");
  sdk.result(c);
  await c.finished;
  await Bun.sleep(1);
  sdk.result(master);
  expect(String(inputs(master).at(-1))).toBe("[Result from Worker #1 (reported)]\ndocs checked");
});

test("the user reopens an agent whose parent has ended: it runs, and its next result is recorded as not delivered", async () => {
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  const lead = await spawn(o, master, "lead");
  const w = (await o.spawnChild(lead, "worker", "inner task")) as AgentSession;
  sdk.init(w, "sess-w");
  sdk.result(lead); // idle, waiting for Worker #1
  w.reportResult("inner done");
  sdk.result(w);
  await w.finished;
  await Bun.sleep(1);
  lead.reportResult("lead done");
  sdk.result(lead);
  await lead.finished;
  expect(lead.info.status).toBe("done");
  expect(w.info.parentId).toBe(lead.info.id);
  const events = chat.events.length;
  await o.sendToAgent(w.info.id, "one more question");
  expect(w.isOpen).toBe(true);
  expect(w.info.reopened).toBe(1);
  expect(systemLines(w)).toContain("Its next result will not be delivered: Lead #1 has ended");
  expect(chat.events.slice(events).some((e) => e.event === "log" && e.level === "warn" && e.message.includes("Lead #1 has ended"))).toBe(true);
  expect(o.openWork(lead)).toEqual([]);
  await opening(w);
  sdk.init(w, "sess-w");
  w.reportResult("answer");
  sdk.result(w);
  expect(await w.finished).toBe("answer");
  await Bun.sleep(1);
  expect(inputs(master).map(String).join("\n")).not.toContain("answer"); // nobody received it: Lead #1 had ended
});

test("an ask_agent to an ended child of the asker reopens it with the question; an ended agent of someone else stays out of reach", async () => {
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  const w = await spawn(o, master);
  await endAs(o, w, "reported");
  sdk.result(master);
  const asked = await o.askQuestion(master, { kind: "agent", name: "Worker #1" }, "Which file did you change?");
  expect(asked.waitingFor).toBe("Worker #1");
  expect(w.info.reopened).toBe(1);
  expect(String(await opening(w))).toMatch(/\[Question q[\d.]+ from Master\]/);
  // the grandchild belongs to Lead #1: Master may not reopen it by asking
  const lead = await spawn(o, master, "lead");
  const g2 = (await o.spawnChild(lead, "worker", "inner")) as AgentSession;
  sdk.init(g2, "sess-g2");
  g2.reportResult("done");
  sdk.result(g2);
  await g2.finished;
  await Bun.sleep(1);
  expect(() => o.askQuestion(master, { kind: "agent", name: g2.info.name }, "hello?")).toThrow(/no open agent named/);
  expect(g2.info.reopened ?? 0).toBe(0);
});

// ---- a message right after the agent reported ------------------------------------------------------------

/** The agent has a branch whose closing note waits for the test: its result is on the way to its parent. */
function resultOnTheWay(o: Orchestrator, w: AgentSession) {
  let resolve!: (note: string) => void;
  const gate = new Promise<string>((r) => (resolve = r));
  const spy = spyOn(o as any, "worktreeClosing").mockReturnValue(gate);
  w.info.branch = "metal/run-1/worker-1";
  return {
    /** The note arrives; the agent has no worktree after all, so the reopen has nothing to restore. */
    deliver() {
      w.info.branch = null;
      resolve("");
      spy.mockRestore();
    },
  };
}

test("a message to an agent whose last result is still on its way waits for the delivery and then reopens it", async () => {
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  const w = await spawn(o, master);
  const way = resultOnTheWay(o, w);
  w.reportResult("R1");
  sdk.result(w);
  await until("the agent has ended", () => w.isClosed);
  expect(o.openWork(master)).toEqual([{ label: "Worker #1", blocks: true }]); // settled, not delivered
  let outcome = null as string | Error | null;
  const sent = Promise.resolve(o.messageChild(master, "Worker #1", "hurry")).then(
    (v) => (outcome = v),
    (e) => (outcome = e as Error),
  );
  await Bun.sleep(30);
  expect(outcome).toBeNull(); // waiting, not refused
  expect(w.info.reopened ?? 0).toBe(0);
  way.deliver();
  await sent;
  expect(outcome).toBe("Reopened Worker #1 with your message.");
  expect(w.info.reopened).toBe(1);
  expect(String(inputs(master).at(-1))).toContain("[Result from Worker #1 (reported)]\nR1"); // the first result was delivered first
  expect(await opening(w)).toBe(`${head("reported")}\n\n[Message from Master]\nhurry`);
});

test("the user's message waits for the delivery too", async () => {
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  const w = await spawn(o, master);
  const way = resultOnTheWay(o, w);
  w.reportResult("R1");
  sdk.result(w);
  await until("the agent has ended", () => w.isClosed);
  const sent = o.sendToAgent(w.info.id, "and this");
  await Bun.sleep(20);
  expect(w.info.reopened ?? 0).toBe(0);
  way.deliver();
  await sent;
  expect(w.info.reopened).toBe(1);
});

test("a result that has not been delivered after the wait is refused as before", async () => {
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  (o as any).opts.reopenWaitMs = 40;
  const w = await spawn(o, master);
  const way = resultOnTheWay(o, w);
  w.reportResult("R1");
  sdk.result(w);
  await until("the agent has ended", () => w.isClosed);
  const started = Date.now();
  await expect(Promise.resolve(o.messageChild(master, "Worker #1", "hurry"))).rejects.toThrow("Worker #1's last result has not reached Master yet. Try again in a moment.");
  expect(Date.now() - started).toBeGreaterThanOrEqual(35);
  expect(w.info.reopened ?? 0).toBe(0);
  way.deliver(); // later it has arrived: the next message reopens it
  await w.finished;
  await Bun.sleep(1);
  expect(await o.messageChild(master, "Worker #1", "now")).toBe("Reopened Worker #1 with your message.");
});

// ---- refusals ----------------------------------------------------------------------------------------------

test("a workflow step agent, an agent whose role or account is gone, and Master are not reopened", async () => {
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  const w = await spawn(o, master);
  await endAs(o, w, "reported");
  w.info.workflowRun = "w1";
  await expect(Promise.resolve(o.messageChild(master, "Worker #1", "more"))).rejects.toThrow(/workflow run w1.*cannot be reopened.*Start a new agent/);
  await expect(Promise.resolve(o.sendToAgent(w.info.id, "more"))).rejects.toThrow(/workflow run w1/);
  w.info.workflowRun = null;
  const roles = (o as any).roles as Map<string, unknown>;
  const worker = roles.get("worker");
  roles.delete("worker");
  await expect(Promise.resolve(o.messageChild(master, "Worker #1", "more"))).rejects.toThrow(/role "worker" is no longer defined/);
  roles.set("worker", worker);
  const accounts = (o as any).accounts as Map<string, unknown>;
  const acc = accounts.get(w.info.account);
  accounts.delete(w.info.account);
  await expect(Promise.resolve(o.messageChild(master, "Worker #1", "more"))).rejects.toThrow(/account ".*" is no longer configured/);
  accounts.set(w.info.account, acc);
  expect(w.info.reopened).toBe(0);
  expect(w.isClosed).toBe(true);
  // Master never ends
  o.stop(master.info.id);
  expect(master.isClosed).toBe(true);
  await expect(Promise.resolve(o.sendToAgent(master.info.id, "hello"))).rejects.toThrow(/Master and never ends/);
});

test("an agent with no saved session and no task cannot be reopened", async () => {
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  const w = await spawn(o, master);
  await endAs(o, w, "reported");
  w.info.sessionId = null;
  w.info.task = " ";
  await expect(Promise.resolve(o.messageChild(master, "Worker #1", "more"))).rejects.toThrow(/no saved session and no task/);
});

test("a running agent and an unknown name are handled as before", async () => {
  const { o, master } = await chat.withMaster();
  const w = await spawn(o, master);
  expect(o.messageChild(master, "Worker #1", "hi")).toBe("Message sent to Worker #1. It reads it at its next tool call, or when its turn ends.");
  expect(() => o.messageChild(master, "Nobody #9", "hi")).toThrow(/did not start/);
  expect(w.info.reopened).toBe(0);
  // stop_agent still refuses an ended agent
  o.stopChild(master, "Worker #1");
  expect(() => o.stopChild(master, "Worker #1")).toThrow(/has already ended/);
});

// ---- an agent of an earlier app session ----------------------------------------------------------------------

test("an agent read back from an earlier app session reopens: stored session id, kept input, new log lines after the old ones", async () => {
  const first = await chat.withMaster();
  sdk.result(first.master);
  const w = await spawn(first.o, first.master);
  const workerId = w.info.id;
  const sess = w.info.sessionId!;
  sdk.text(w, "m1", "half");
  first.o.messageChild(first.master, "Worker #1", "unread note");
  sdk.result(w, "error_max_turns");
  await w.finished;
  await Bun.sleep(1);
  const lastSeq = w.events.at(-1)!.seq;
  first.o.shutdown();

  const o = chat.make();
  o.openProject(chat.project);
  const back = sessions(o).get(workerId)!;
  expect(back.info).toMatchObject({ status: "error", sessionId: sess });
  expect(back.isClosed).toBe(true);
  expect(await back.finished).toContain("had already ended");
  await o.sendToAgent(workerId, "please continue");
  expect(back.info.reopened).toBe(1);
  expect(back.isOpen).toBe(true);
  expect(await opening(back)).toBe(`${head("failed", "you").replace("you reopened", "The user reopened")}\n\n[Message from Master]\nunread note\n\nplease continue`);
  expect(lastQuery(back).options.resume).toBe(sess);
  const line = back.events.find((e) => e.text === "reopened by you")!;
  expect(line.seq).toBe(lastSeq + 1);
  // its new result has a receiver: the Master of the earlier session (interrupted, it takes it when resumed)
  expect(o.openWork(back.parent!)).toEqual([{ label: "Worker #1", blocks: true }]);
  expect(rowsOf(chat.project, `SELECT seq FROM events WHERE agent_id = '${workerId}' AND data LIKE '%reopened by you%'`)).toHaveLength(1);
});

// ---- the worktree --------------------------------------------------------------------------------------------

async function repo() {
  const g = async (cwd: string, ...args: string[]) => {
    const r = await git(cwd, ["-c", "user.name=Test", "-c", "user.email=test@example.com", ...args]);
    if (r.code !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr}`);
    return r.stdout;
  };
  await g(chat.project, "init", "-b", "main");
  writeFileSync(join(chat.project, ".gitignore"), ".metal/\n");
  writeFileSync(join(chat.project, "a.txt"), "one\n");
  await g(chat.project, "add", ".");
  await g(chat.project, "commit", "-m", "start");
  return g;
}

/** A dev agent with a worktree and one commit on its branch, ended with a report. */
async function endedDev(o: Orchestrator, master: AgentSession, g: Awaited<ReturnType<typeof repo>>) {
  const d = (await o.spawnChild(master, "dev", "build it")) as AgentSession;
  await until("its worktree", () => d.wasOpened);
  sdk.init(d, "sess-dev");
  writeFileSync(join(d.info.cwd, "built.txt"), "built\n");
  await g(d.info.cwd, "add", "built.txt");
  await g(d.info.cwd, "commit", "-m", "build");
  d.reportResult("built");
  sdk.result(d);
  await d.finished;
  await Bun.sleep(1);
  return d;
}

test("a worktree whose folder is gone is made again from its branch; the agent keeps its branch and folder", async () => {
  const g = await repo();
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  const d = await endedDev(o, master, g);
  const { cwd, branch } = d.info;
  expect(branch).toMatch(/^metal\//);
  rmSync(cwd, { recursive: true, force: true }); // gone, with git still listing it
  expect(existsSync(cwd)).toBe(false);
  expect(await o.messageChild(master, "Dev #1", "add a test")).toBe("Reopened Dev #1 with your message.");
  expect(existsSync(join(cwd, "built.txt"))).toBe(true); // the branch's own commit is back
  expect(d.info).toMatchObject({ cwd, branch, reopened: 1 });
  expect((await g(chat.project, "worktree", "list", "--porcelain")).includes(cwd)).toBe(true);
  await opening(d);
  expect(lastQuery(d).options.cwd).toBe(cwd);
});

test("a dropped worktree row is registered again with the agent, run and base", async () => {
  const g = await repo();
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  const d = await endedDev(o, master, g);
  const { cwd, branch } = d.info;
  const wt = (o as any).worktrees;
  const row = { ...wt.get(branch) };
  wt.rows.delete(branch);
  rmSync(cwd, { recursive: true, force: true });
  await g(chat.project, "worktree", "prune");
  await o.messageChild(master, "Dev #1", "again");
  const again = wt.get(branch);
  expect(again).toMatchObject({ branch, path: cwd, agentId: d.info.id, agent: "Dev #1", runId: row.runId, base: row.base });
  expect(again.forkSha).toBe(row.forkSha);
  expect(rowsOf(chat.project, `SELECT branch FROM worktrees WHERE branch = '${branch}'`)).toHaveLength(1);
});

test("when the branch is gone too the reopen is refused with that reason and a new agent is suggested", async () => {
  const g = await repo();
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  const d = await endedDev(o, master, g);
  const { cwd, branch } = d.info;
  await g(chat.project, "worktree", "remove", "--force", cwd);
  await g(chat.project, "branch", "-D", branch!);
  await expect(Promise.resolve(o.messageChild(master, "Dev #1", "again"))).rejects.toThrow(/Dev #1 cannot be reopened.*its branch metal\/.*so its work cannot be restored.*Start a new agent instead/);
  expect(d.isClosed).toBe(true);
  expect(d.info.reopened).toBe(0);
  await expect(Promise.resolve(o.sendToAgent(d.info.id, "again"))).rejects.toThrow(/so its work cannot be restored/);
});

test("an agent that shared another's worktree is reopened when that worktree can be made again", async () => {
  const g = await repo();
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  const owner = await endedDev(o, master, g);
  const sharer = (await o.spawnChild(master, "worker", "review it", owner.info.id)) as AgentSession;
  sdk.init(sharer, "sess-sharer");
  expect(sharer.info.cwd).toBe(owner.info.cwd);
  sharer.reportResult("looks fine");
  sdk.result(sharer);
  await sharer.finished;
  await Bun.sleep(1);
  rmSync(owner.info.cwd, { recursive: true, force: true });
  await o.messageChild(master, "Worker #1", "look again");
  expect(existsSync(join(owner.info.cwd, "built.txt"))).toBe(true);
  expect(sharer.info).toMatchObject({ reopened: 1, branch: owner.info.branch, cwd: owner.info.cwd });
});

// ---- a worktree that was removed because it was empty -------------------------------------------------------

/** A dev agent with a worktree and no commit and no change, ended as `how`: Metal removes its worktree and branch. */
async function endedEmptyDev(o: Orchestrator, master: AgentSession, how: "reported" | "stopped") {
  const d = (await o.spawnChild(master, "dev", "look around")) as AgentSession;
  await until("its worktree", () => d.wasOpened);
  sdk.init(d, "sess-dev");
  if (how === "reported") {
    d.reportResult("nothing to change");
    sdk.result(d);
  } else {
    o.stop(d.info.id, "stopped by you");
  }
  await d.finished;
  await Bun.sleep(1);
  return d;
}

for (const how of ["reported", "stopped"] as const) {
  test(`an agent that ${how} with an empty worktree gets a fresh worktree at the same path, from the current HEAD, when it is reopened`, async () => {
    const g = await repo();
    const { o, master } = await chat.withMaster();
    sdk.result(master);
    const d = await endedEmptyDev(o, master, how);
    const { cwd, branch } = d.info;
    expect(existsSync(cwd)).toBe(false); // removed as empty
    expect((await git(chat.project, ["show-ref", "--verify", "--quiet", `refs/heads/${branch}`])).code).not.toBe(0);
    expect(d.worktreeEnd).toBe("empty");
    // the project moves on meanwhile
    writeFileSync(join(chat.project, "b.txt"), "two\n");
    await g(chat.project, "add", "b.txt");
    await g(chat.project, "commit", "-m", "more");
    const headNow = (await g(chat.project, "rev-parse", "HEAD")).trim();
    sdk.result(master);

    expect(await o.messageChild(master, "Dev #1", "now add a file")).toBe("Reopened Dev #1 with your message.");
    expect(d.info).toMatchObject({ cwd, branch, reopened: 1 });
    expect(d.worktreeEnd).toBeNull();
    expect(existsSync(join(cwd, "b.txt"))).toBe(true); // made from the current HEAD
    expect((await g(cwd, "rev-parse", "HEAD")).trim()).toBe(headNow);
    expect((await g(cwd, "symbolic-ref", "--short", "HEAD")).trim()).toBe(branch!);
    const row = (o as any).worktrees.get(branch);
    expect(row).toMatchObject({ branch, path: cwd, agentId: d.info.id, forkSha: headNow, base: "main" });
    expect(rowsOf(chat.project, `SELECT branch FROM worktrees WHERE branch = '${branch}'`)).toHaveLength(1);
    const first = String(await opening(d));
    expect(first).toBe(
      `You had ended (${how === "reported" ? "reported" : "stopped"}). Master reopened you. Your earlier worktree had no changes and was removed; you have a fresh one at the same path, on the current main. Your earlier result was delivered; do what is asked below and call report_result again with what is new.\n\n[Message from Master]\nnow add a file`,
    );
    expect(lastQuery(d).options.cwd).toBe(cwd);
    expect(lastQuery(d).options.resume).toBe("sess-dev");
  });
}

test("a reopen of an agent whose worktree still exists, or was restored from its branch, says nothing about a fresh worktree", async () => {
  const g = await repo();
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  const d = await endedDev(o, master, g);
  rmSync(d.info.cwd, { recursive: true, force: true });
  await o.messageChild(master, "Dev #1", "again");
  expect(await opening(d)).toBe(`${head("reported")}\n\n[Message from Master]\nagain`);
});

test("the record that a worktree was removed as empty survives a restart of the app", async () => {
  const g = await repo();
  const first = await chat.withMaster();
  sdk.result(first.master);
  const d = await endedEmptyDev(first.o, first.master, "reported");
  const id = d.info.id;
  const { cwd, branch } = d.info;
  first.o.shutdown();
  const o = chat.make();
  o.openProject(chat.project);
  const back = sessions(o).get(id)!;
  expect(back.isClosed).toBe(true);
  expect(back.worktreeEnd).toBe("empty");
  await o.sendToAgent(id, "start again");
  expect(back.info).toMatchObject({ reopened: 1, cwd, branch });
  expect(existsSync(cwd)).toBe(true);
  expect(String(await opening(back))).toContain("Your earlier worktree had no changes and was removed; you have a fresh one at the same path, on the current main.");
  expect(await g(cwd, "symbolic-ref", "--short", "HEAD")).toBe(`${branch}\n`);
});

test("a branch that had commits and was merged and removed is refused, and the message says it was merged", async () => {
  const g = await repo();
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  const d = await endedDev(o, master, g);
  await o.worktreeMerge(d.info.branch!);
  expect(existsSync(d.info.cwd)).toBe(false);
  expect(d.worktreeEnd).toBe("merged");
  await expect(Promise.resolve(o.messageChild(master, "Dev #1", "again"))).rejects.toThrow(/Dev #1 cannot be reopened: its branch metal\/.* was merged and removed, so its work is already in the project\. Start a new agent instead/);
  expect(d.isClosed).toBe(true);
});

test("a branch with commits that the user removed with force is refused, and the message says its work is gone", async () => {
  const g = await repo();
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  const d = await endedDev(o, master, g);
  await o.worktreeRemove(d.info.branch!, true);
  expect(d.worktreeEnd).toBe("discarded");
  await expect(Promise.resolve(o.messageChild(master, "Dev #1", "again"))).rejects.toThrow(/Dev #1 cannot be reopened: its worktree and branch metal\/.* were removed with force, so its work is gone\. Start a new agent instead/);
});

test("an agent reopened with a fresh worktree that ends empty again can be reopened again", async () => {
  const g = await repo();
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  const d = await endedEmptyDev(o, master, "reported");
  await o.messageChild(master, "Dev #1", "again");
  await opening(d);
  sdk.init(d, "sess-dev");
  const { cwd, branch } = d.info;
  d.reportResult("still nothing");
  sdk.result(d);
  await d.finished;
  await Bun.sleep(1);
  expect(existsSync(cwd)).toBe(false);
  expect(d.worktreeEnd).toBe("empty");
  expect(await o.messageChild(master, "Dev #1", "and again")).toBe("Reopened Dev #1 with your message.");
  expect(existsSync(cwd)).toBe(true);
  expect(d.info.branch).toBe(branch);
});
