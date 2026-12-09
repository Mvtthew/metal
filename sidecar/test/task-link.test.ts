import { expect, test } from "bun:test";
import type { AgentSession } from "../src/agent";
import type { Orchestrator } from "../src/orchestrator";
import { sdk, sessions, useChat } from "./chat-harness";

// spawn_agent task_id: Metal keeps the status of the task an agent works on (doing when it starts, done when it reports,
// blocked with a note when it ends any other way) and leaves a task alone that somebody moved by hand.

const chat = useChat();

const idleMaster = async () => {
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  return { o, master };
};
const task = (o: Orchestrator, id: number) => o.snapshot().tasks.find((t) => t.id === id)!;
const add = (o: Orchestrator, master: AgentSession, title = "Fix the redirect") => Number(/#(\d+)/.exec(o.taskCreate(master, { title }))![1]);
async function spawnFor(o: Orchestrator, master: AgentSession, taskId: number) {
  const c = (await o.spawnChild(master, "worker", "do it", undefined, taskId)) as AgentSession;
  if (c.info.status !== "queued") sdk.init(c, `sess-${c.info.id}`);
  return c;
}
async function closeAs(c: AgentSession, how: "reported" | "unreported" | "failed" | "stopped", o: Orchestrator) {
  if (how === "reported") c.reportResult("all done");
  if (how === "unreported") {
    sdk.text(c, "m1", "all I have");
    sdk.result(c); // nudged
  }
  if (how === "failed") sdk.text(c, "m1", "half done");
  if (how === "stopped") o.stop(c.info.id, "stopped by you");
  else sdk.result(c, how === "failed" ? "error_max_turns" : "success");
  await c.finished;
  await Bun.sleep(1);
}

test("the task is doing and owned by the agent once it starts; the agent carries taskId", async () => {
  const { o, master } = await idleMaster();
  const id = add(o, master);
  expect(task(o, id)).toMatchObject({ status: "todo", owner: null });
  const w = await spawnFor(o, master, id);
  expect(w.info.taskId).toBe(id);
  expect(task(o, id)).toMatchObject({ status: "doing", owner: "Worker #1", ownerId: w.info.id });
  const ev = chat.events.filter((e) => e.event === "task.updated").at(-1) as any;
  expect(ev.task).toMatchObject({ id, status: "doing", ownerId: w.info.id });
  expect(chat.events.filter((e) => e.event === "agent.created").some((e: any) => e.agent.taskId === id)).toBe(true);
});

test("an agent that waits for a slot leaves the task alone until it starts", async () => {
  const { o, master } = await chat.withMaster(); // Master's turn is open and holds the slot
  o.limits.maxConcurrent = 1;
  const id = add(o, master);
  const w = await spawnFor(o, master, id);
  expect(w.info.status).toBe("queued");
  expect(task(o, id)).toMatchObject({ status: "todo", owner: null });
  sdk.result(master);
  expect(w.info.status).toBe("running");
  expect(task(o, id)).toMatchObject({ status: "doing", ownerId: w.info.id });
});

test("a task of an agent stopped while queued stays todo", async () => {
  const { o, master } = await chat.withMaster();
  o.limits.maxConcurrent = 1;
  const id = add(o, master);
  const w = await spawnFor(o, master, id);
  o.stop(w.info.id);
  await w.finished;
  expect(task(o, id)).toMatchObject({ status: "todo", owner: null, note: null });
});

test("reported: the task is done and keeps its owner", async () => {
  const { o, master } = await idleMaster();
  const id = add(o, master);
  const w = await spawnFor(o, master, id);
  await closeAs(w, "reported", o);
  expect(task(o, id)).toMatchObject({ status: "done", owner: "Worker #1" });
});

test("ended without a report, failed and stopped: blocked with a note that names how and quotes the result", async () => {
  const { o, master } = await idleMaster();
  const cases = [
    ["unreported", "Worker #1 ended without a report: all I have"],
    ["failed", "Worker #2 failed: half done"],
    ["stopped", "Worker #3 was stopped: stopped by you"],
  ] as const;
  for (const [how, note] of cases) {
    const id = add(o, master);
    const w = await spawnFor(o, master, id);
    await closeAs(w, how, o);
    expect(w.info.ending).toBe(how);
    expect(task(o, id)).toMatchObject({ status: "blocked", note, owner: w.info.name });
    sdk.result(master);
  }
});

test("the note holds the first 200 characters of the result, on one line", async () => {
  const { o, master } = await idleMaster();
  const id = add(o, master);
  const w = await spawnFor(o, master, id);
  o.stop(w.info.id, `line one\nline two ${"x".repeat(400)}`);
  await w.finished;
  const note = task(o, id).note!;
  expect(note.startsWith("Worker #1 was stopped: line one line two xxx")).toBe(true);
  expect(note.length).toBe("Worker #1 was stopped: ".length + 200);
});

test("a task the user or another agent moved or reassigned by hand is left alone", async () => {
  const { o, master } = await idleMaster();
  const a = add(o, master, "moved by the user");
  const b = add(o, master, "reassigned");
  const c = add(o, master, "done by the agent");
  const wa = await spawnFor(o, master, a);
  const wb = await spawnFor(o, master, b);
  const wc = await spawnFor(o, master, c);
  o.taskUpdateRequest(a, { title: null, detail: null, status: "todo", note: "wait", });
  o.taskUpdate(master, { id: b, owner: master.info.id });
  o.taskUpdate(wc, { id: c, status: "done" });
  for (const w of [wa, wb, wc]) await closeAs(w, "stopped", o);
  expect(task(o, a)).toMatchObject({ status: "todo", note: "wait" });
  expect(task(o, b)).toMatchObject({ status: "doing", ownerId: master.info.id });
  expect(task(o, c)).toMatchObject({ status: "done", note: null }); // done is not moved to blocked
});

test("a task that is deleted while its agent runs is not brought back", async () => {
  const { o, master } = await idleMaster();
  const id = add(o, master);
  const w = await spawnFor(o, master, id);
  o.taskDeleteRequest(id);
  await closeAs(w, "reported", o);
  expect(o.snapshot().tasks).toEqual([]);
});

test("an unknown task id is refused and names the id; no agent is made", async () => {
  const { o, master } = await idleMaster();
  await expect(o.spawnChild(master, "worker", "do it", undefined, 9)).rejects.toThrow(/no task #9.*task_list/);
  expect(sessions(o).size).toBe(1);
});

test("a task linked to an open agent is refused with that agent's name; once it has ended, another agent may take it", async () => {
  const { o, master } = await idleMaster();
  const id = add(o, master);
  const w = await spawnFor(o, master, id);
  await expect(o.spawnChild(master, "worker", "again", undefined, id)).rejects.toThrow(/task #1 is already linked to Worker #1/);
  await closeAs(w, "failed", o);
  const w2 = await spawnFor(o, master, id);
  expect(w2.info.taskId).toBe(id);
  // A retry takes the task over from the ended agent that Metal blocked it for.
  expect(task(o, id)).toMatchObject({ status: "doing", ownerId: w2.info.id });
  await closeAs(w2, "reported", o);
  expect(task(o, id)).toMatchObject({ status: "done", owner: "Worker #2" });
});

test("two spawns for one task at the same time: one is refused", async () => {
  const { o, master } = await idleMaster();
  const id = add(o, master);
  const results = await Promise.allSettled([o.spawnChild(master, "worker", "a", undefined, id), o.spawnChild(master, "worker", "b", undefined, id)]);
  expect(results.map((r) => r.status).sort()).toEqual(["fulfilled", "rejected"]);
});

test("a task linked to an open agent shows its name in task_list", async () => {
  const { o, master } = await idleMaster();
  const id = add(o, master);
  const w = await spawnFor(o, master, id);
  expect(o.taskList(master, undefined)).toContain(`[doing] (Worker #1 ${w.info.id}) Fix the redirect [agent: Worker #1]`);
  await closeAs(w, "reported", o);
  expect(o.taskList(master, undefined)).not.toContain("[agent:");
});

test("taskReopened moves the task back to doing for its owner, and only then", async () => {
  const { o, master } = await idleMaster();
  const id = add(o, master);
  const w = await spawnFor(o, master, id);
  await closeAs(w, "reported", o);
  expect(task(o, id).status).toBe("done");
  o.taskReopened(w);
  expect(task(o, id)).toMatchObject({ status: "doing", ownerId: w.info.id, owner: "Worker #1" });
  // Reassigned meanwhile: left alone.
  o.taskUpdate(master, { id, status: "done" });
  o.taskUpdate(master, { id, owner: master.info.id });
  o.taskReopened(w);
  expect(task(o, id)).toMatchObject({ status: "done", ownerId: master.info.id });
});

test("closing the app leaves the task as it is", async () => {
  const { o, master } = await idleMaster();
  const id = add(o, master);
  const w = await spawnFor(o, master, id);
  o.shutdown();
  chat.orchestrators.splice(chat.orchestrators.indexOf(o), 1);
  expect(w.info.status).toBe("interrupted");
  const o2 = chat.make();
  const tasks = o2.openProject(chat.project).tasks;
  expect(tasks.find((t) => t.id === id)).toMatchObject({ status: "doing", note: null, owner: "Worker #1" });
  expect([...sessions(o2).values()].find((a) => a.info.name === "Worker #1")!.info.taskId).toBe(id);
});
