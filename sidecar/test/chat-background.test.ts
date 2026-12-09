import { expect, spyOn, test } from "bun:test";
import type { Event } from "../src/protocol";
import { NUDGE } from "../src/agent";
import type { AgentSession } from "../src/agent";
import { inputs, sdk, until, useChat } from "./chat-harness";

// Background tasks: what the SDK says about them, the list per run, stopping them (with and without telling the agent), and what closes them.

const chat = useChat();
const changed = () => chat.events.filter((e): e is Extract<Event, { event: "background.changed" }> => e.event === "background.changed");
const lastList = () => changed().at(-1)?.tasks.map((t) => [t.agentId, t.taskId, t.description, t.taskType]);

const started = (a: any, id: string, description: string, backgrounded = true) =>
  sdk.system(a, "task_started", { task_id: id, tool_use_id: "toolu_1", description, is_backgrounded: backgrounded, task_type: "local_bash" });
const list = (a: any, tasks: { id: string; description: string; start?: number }[]) =>
  sdk.system(a, "background_tasks_changed", { tasks: tasks.map((t) => ({ task_id: t.id, task_type: "local_bash", description: t.description, start_time: t.start ?? 1_765_180_000_000 })) });

test("a backgrounded shell command is listed from background_tasks_changed, enriched by task_started, and leaves with its notification", async () => {
  const { o, master } = await chat.withMaster();
  const id = master.info.id;
  started(master, "b1", "sleep 300");
  expect(changed()).toEqual([]); // the list is what background_tasks_changed says
  list(master, [{ id: "b1", description: "sleep 300", start: 1_765_180_000_000 }]);
  expect(lastList()).toEqual([[id, "b1", "sleep 300", "local_bash"]]);
  const task = changed().at(-1)!.tasks[0]!;
  expect(task.startedAt).toMatch(/^2025-12-08T\d\d:\d\d:\d\d\.\d{3}[+-]\d\d:\d\d$/);
  expect(o.snapshot().backgroundTasks).toEqual(changed().at(-1)!.tasks);
  // an unchanged list sends nothing again
  const n = changed().length;
  list(master, [{ id: "b1", description: "sleep 300", start: 1_765_180_000_000 }]);
  expect(changed().length).toBe(n);
  // a second one: the list is replaced as a whole
  list(master, [{ id: "b1", description: "sleep 300" }, { id: "b2", description: "npm run dev" }]);
  expect(lastList()!.map((t) => t[1])).toEqual(["b1", "b2"]);
  expect(changed().at(-1)!.tasks[0]!.startedAt).toBe(task.startedAt); // a task keeps its start time
  sdk.system(master, "task_updated", { task_id: "b2", patch: { description: "npm run dev -- --port 3000" } });
  expect(lastList()![1]![2]).toBe("npm run dev -- --port 3000");
  sdk.system(master, "task_updated", { task_id: "b1", patch: { status: "killed" } });
  expect(lastList()!.map((t) => t[1])).toEqual(["b2"]);
  sdk.system(master, "task_notification", { task_id: "b2", status: "completed" });
  expect(lastList()).toEqual([]);
  expect(o.snapshot().backgroundTasks).toEqual([]);
  sdk.system(master, "task_notification", { task_id: "b2", status: "completed" }); // already gone: nothing new
  expect(changed().at(-1)!.tasks).toEqual([]);
});

test("a foreground command that ran a few seconds is never listed", async () => {
  const { o, master } = await chat.withMaster();
  started(master, "f1", "sleep 5; echo done", false);
  sdk.system(master, "task_updated", { task_id: "f1", patch: { is_backgrounded: false } });
  sdk.system(master, "task_notification", { task_id: "f1", status: "completed" });
  expect(changed()).toEqual([]);
  expect(o.snapshot().backgroundTasks).toEqual([]);
});

test("the list of the run holds every agent's tasks", async () => {
  const { o, master } = await chat.withMaster();
  const worker = (await (o as any).startChild(master, "worker", "t", "t", { fanOut: false })) as any;
  list(master, [{ id: "m1", description: "watch" }]);
  list(worker, [{ id: "w1", description: "serve" }]);
  expect(lastList()).toEqual([[master.info.id, "m1", "watch", "local_bash"], [worker.info.id, "w1", "serve", "local_bash"]]);
  // an ambient task (a watcher) is left out
  sdk.system(worker, "background_tasks_changed", { tasks: [{ task_id: "w1", task_type: "local_bash", description: "serve" }, { task_id: "w2", task_type: "monitor", description: "auto", ambient: true }] });
  expect(o.snapshot().backgroundTasks.map((t) => t.taskId)).toEqual(["m1", "w1"]);
});

test("stop kills the task through the SDK; the agent is not told unless asked", async () => {
  const { o, master } = await chat.withMaster();
  sdk.result(master); // idle
  list(master, [{ id: "b1", description: "sleep 300" }]);
  const before = inputs(master).length;
  await o.backgroundStopRequest(master.info.id, "b1", false);
  expect(chat.queries.at(-1)!.stopped).toEqual(["b1"]);
  expect(lastList()).toEqual([]);
  expect(inputs(master).length).toBe(before);
  expect(master.events.at(-1)!.kind).toBe("system");
  expect(master.events.at(-1)!.text).toContain("sleep 300");
  // the SDK's own follow-ups find nothing to change
  sdk.system(master, "task_updated", { task_id: "b1", patch: { status: "killed" } });
  sdk.system(master, "task_notification", { task_id: "b1", status: "stopped" });
  sdk.system(master, "background_tasks_changed", { tasks: [] });
  expect(lastList()).toEqual([]);
});

const note = (d: string) => `[Message from Metal]\nThe user stopped your background task '${d}'. Do not start it again unless asked.`;

test("stop and tell, mid-turn: the note waits for the end of the turn; it does not go through the user queue", async () => {
  const { o, master } = await chat.withMaster();
  list(master, [{ id: "b1", description: "sleep 300" }]);
  const before = inputs(master).length;
  await o.backgroundStopRequest(master.info.id, "b1", true);
  expect(inputs(master).slice(before)).toEqual([]);
  expect(master.queueItems()).toEqual([]);
  expect(master.info.status).toBe("running");
  sdk.result(master);
  expect(inputs(master).slice(before)).toEqual([note("sleep 300")]);
  expect(master.info.status).toBe("running");
});

test("stop and tell, idle: the note is delivered at once and starts a turn", async () => {
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  list(master, [{ id: "b2", description: "tail -f log" }]);
  const idle = inputs(master).length;
  await o.backgroundStopRequest(master.info.id, "b2", true);
  expect(inputs(master).slice(idle)).toEqual([note("tail -f log")]);
  expect(master.info.status).toBe("running");
  expect(master.queueItems()).toEqual([]);
});

test("stop and tell, paused: the note is kept until the agent is resumed; without notify nothing is sent", async () => {
  const { o, master } = await chat.withMaster();
  const worker = (await (o as any).startChild(master, "worker", "t", "t", { fanOut: false })) as any;
  sdk.init(worker, "sess-w");
  list(worker, [{ id: "w1", description: "serve" }, { id: "w2", description: "watch" }]);
  await o.pauseAgent(worker.info.id);
  const before = inputs(worker).length;
  await o.backgroundStopRequest(worker.info.id, "w2", false);
  await o.backgroundStopRequest(worker.info.id, "w1", true);
  expect(inputs(worker).length).toBe(before);
  await o.resumeAgent(worker.info.id);
  await Bun.sleep(20);
  const sent = inputs(worker).slice(before).join("\n");
  expect(sent).toContain(note("serve"));
  expect(sent).not.toContain("watch");
});

test("stop fails for a task or a session that is gone", async () => {
  const { o, master } = await chat.withMaster();
  await expect(o.backgroundStopRequest(master.info.id, "nope", false)).rejects.toThrow(/no running background task nope/);
  list(master, [{ id: "b1", description: "sleep" }]);
  chat.queries.at(-1)!.stopFails = true;
  await expect(o.backgroundStopRequest(master.info.id, "b1", false)).rejects.toThrow(/no such task/);
  expect(lastList()).toEqual([[master.info.id, "b1", "sleep", "local_bash"]]); // still listed
  await expect(o.backgroundStopRequest("a9.9", "b1", false)).rejects.toThrow(/unknown agent/);
  o.stop(master.info.id);
  await expect(o.backgroundStopRequest(master.info.id, "b1", false)).rejects.toThrow(/no running background task/);
});

test("closing the query ends the tasks: stop, suspend, restart and settle clear the list and say so", async () => {
  // stop
  const { o, master } = await chat.withMaster();
  const worker = (await (o as any).startChild(master, "worker", "t", "t", { fanOut: false })) as any;
  list(worker, [{ id: "w1", description: "serve" }]);
  list(master, [{ id: "m1", description: "watch" }]);
  o.stop(worker.info.id);
  expect(lastList()).toEqual([[master.info.id, "m1", "watch", "local_bash"]]);
  // restart (role settings)
  sdk.init(master, "sess-1");
  await o.agentRestartRequest(master.info.id);
  expect(lastList()).toEqual([]);
  // settle through a finished session
  const w2 = (await (o as any).startChild(master, "worker", "t2", "t2", { fanOut: false })) as any;
  w2.reportResult("done"); // refused while a command runs, so the report comes first and the command starts after it
  list(w2, [{ id: "w2", description: "serve 2" }]);
  expect(lastList()!.length).toBe(1);
  sdk.result(w2);
  expect(w2.info.status).toBe("done");
  expect(lastList()).toEqual([]);
});

test("suspending for shutdown clears the list too", async () => {
  const { o, master } = await chat.withMaster();
  list(master, [{ id: "m1", description: "watch" }]);
  o.shutdown();
  chat.orchestrators.pop();
  expect(lastList()).toEqual([]);
  const again = chat.make();
  expect(again.openProject(chat.project).backgroundTasks).toEqual([]);
});

// ---- a running background command is open work ------------------------------------------------------------

/** A worker of the Master with a session, whose first turn is open. */
async function worker(o: any, master: AgentSession): Promise<AgentSession> {
  const w = (await o.startChild(master, "worker", "t", "t", { fanOut: false })) as AgentSession;
  sdk.init(w, `sess-${w.info.id}`);
  return w;
}

/** What the SDK says when a background command ends: the update, the notification, the empty list. */
function ends(a: any, id: string, summary = 'Background command "sleep 300" completed (exit code 0)', output = "/tmp/tasks/b1.output") {
  sdk.system(a, "task_updated", { task_id: id, patch: { status: "completed" } });
  sdk.system(a, "task_notification", { task_id: id, status: "completed", output_file: output, summary });
  sdk.system(a, "background_tasks_changed", { tasks: [] });
}

test("an agent whose turn ends with a background command running idles: not nudged, not settled; the model's own turn then ends it", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  list(w, [{ id: "b1", description: "sleep 300" }]);
  const before = inputs(w).length;
  sdk.result(w);
  expect(w.info).toMatchObject({ status: "idle", now: "waiting for background: sleep 300" });
  expect(inputs(w).slice(before)).toEqual([]);
  expect(inputs(w)).not.toContain(NUDGE);
  sdk.result(w); // a second turn end changes nothing either
  expect(w.info.status).toBe("idle");
  list(w, [{ id: "b1", description: "sleep 300" }, { id: "b2", description: "tail -f log" }]);
  sdk.result(w);
  expect(w.info.now).toBe("waiting for background: sleep 300 (+1 more)");
  expect(w.backgroundTasks().map((t) => t.taskId)).toEqual(["b1", "b2"]);
});

test("report_result is refused while a background command of the agent runs, naming it; it works once the command is gone", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  list(w, [{ id: "b1", description: "npm run bench" }]);
  expect(w.reportResult("done")).toBe("Not recorded: still open: your background command 'npm run bench'. End your turn: you are woken when it ends. Or stop it first, if you no longer need it.");
  sdk.result(w);
  expect(w.info.status).toBe("idle"); // not reported, not settled
  await o.backgroundStopRequest(w.info.id, "b1", false);
  expect(w.reportResult("done")).toBe("Result recorded. End your turn now.");
});

test("a turn the session starts by itself when the command ends is accounted: running, a system line, then the normal end of turn", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  list(w, [{ id: "b1", description: "sleep 300" }]);
  sdk.result(w);
  expect(w.info.status).toBe("idle");
  const before = inputs(w).length;
  const turns = chat.events.filter((e) => e.event === "usage.updated").length;
  ends(w, "b1");
  expect(w.info.status).toBe("idle"); // the CLI has not started its turn yet
  sdk.init(w, "sess-w1"); // a new init, same session: nothing pushed by Metal
  expect(w.info).toMatchObject({ status: "running", now: "thinking" });
  expect(w.events.filter((e) => e.kind === "system").at(-1)!.text).toBe('Background command ended: Background command "sleep 300" completed (exit code 0)');
  sdk.text(w, "msg_x", "The benchmark finished: 42 ops/s.");
  expect(w.info.status).toBe("running");
  expect(w.reportResult("42 ops/s")).toBe("Result recorded. End your turn now.");
  sdk.result(w);
  expect(w.info).toMatchObject({ status: "done", now: "finished" });
  expect(w.info.ending).toBe("reported");
  expect(inputs(w).slice(before)).toEqual([]); // Metal pushed nothing
  expect(chat.events.filter((e) => e.event === "usage.updated").length).toBeGreaterThanOrEqual(turns);
  expect(await w.finished).toBe("42 ops/s");
});

test("a self-started turn that ends without a report is nudged like any other; one that starts a second command idles again", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  list(w, [{ id: "b1", description: "step one" }]);
  sdk.result(w);
  ends(w, "b1", "step one done");
  sdk.text(w, "m1", "Starting step two."); // no init at all: the first model message starts the turn
  expect(w.info.status).toBe("running");
  list(w, [{ id: "b2", description: "step two" }]);
  sdk.result(w);
  expect(w.info).toMatchObject({ status: "idle", now: "waiting for background: step two" });
  ends(w, "b2", "step two done");
  sdk.text(w, "m2", "All done, I think.");
  expect(w.info.status).toBe("running");
  const before = inputs(w).length;
  sdk.result(w); // no report, no command left
  expect(inputs(w).slice(before)).toEqual([NUDGE]);
});

test("without a turn of its own after 3 s, the notice is delivered as a message through the normal wake path", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  w.selfStartGraceMs = 30;
  list(w, [{ id: "b1", description: "sleep 300" }]);
  sdk.result(w);
  const before = inputs(w).length;
  ends(w, "b1");
  expect(inputs(w).slice(before)).toEqual([]);
  await until("the fallback message", () => inputs(w).length > before);
  expect(inputs(w).slice(before)).toEqual(['[Background command ended]\nBackground command "sleep 300" completed (exit code 0)\nOutput file: /tmp/tasks/b1.output']);
  expect(w.info.status).toBe("running");
  const line = w.events.filter((e) => e.kind === "user").at(-1)!;
  expect(line.from).toBe("Metal");
  expect(line.text).toStartWith("Background command ended: ");
});

test("the fallback goes through the concurrency gate: a refused wake leaves the agent idle until a slot is free", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  w.selfStartGraceMs = 10;
  list(w, [{ id: "b1", description: "sleep 300" }]);
  sdk.result(w);
  const gate = spyOn(o as any, "mayWake").mockReturnValue(false);
  const before = inputs(w).length;
  ends(w, "b1");
  await until("the refused wake", () => w.info.now === "has input, waits for a slot");
  expect(inputs(w).slice(before)).toEqual([]);
  gate.mockRestore();
  w.wakeNow();
  expect(inputs(w).at(-1)).toStartWith("[Background command ended]");
  expect(w.info.status).toBe("running");
});

test("a self-started turn is not held back by the cap: it runs although no slot is free", async () => {
  // Metal learns of it only when it has begun (comment at AgentSession.maybeSelfStart).
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  list(w, [{ id: "b1", description: "sleep 300" }]);
  sdk.result(w);
  const gate = spyOn(o as any, "mayWake").mockReturnValue(false);
  ends(w, "b1");
  sdk.text(w, "m1", "back");
  expect(w.info.status).toBe("running");
  expect(gate).not.toHaveBeenCalled();
  gate.mockRestore();
});

test("a stopped agent ignores a late notification: no fallback message, no turn, no new life", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  w.selfStartGraceMs = 15;
  list(w, [{ id: "b1", description: "sleep 300" }]);
  sdk.result(w);
  ends(w, "b1"); // the fallback timer is running
  o.stop(w.info.id);
  expect(w.info.status).toBe("stopped");
  const before = inputs(w).length;
  const events = w.events.length;
  await Bun.sleep(60);
  expect(inputs(w).length).toBe(before);
  expect(w.info.status).toBe("stopped");
  // and the notice that comes after the stop
  list(w, [{ id: "b2", description: "late" }]);
  ends(w, "b2");
  sdk.init(w, "sess-w1");
  sdk.text(w, "m1", "hello?");
  await Bun.sleep(40);
  expect(w.info.status).toBe("stopped");
  expect(inputs(w).length).toBe(before);
  expect(w.events.slice(events).some((e) => e.text.startsWith("Background command ended"))).toBe(false);
  expect(o.snapshot().backgroundTasks.filter((t) => t.agentId === w.info.id)).toEqual([]);
});

test("a command the user stopped leaves no notice behind", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  w.selfStartGraceMs = 15;
  list(w, [{ id: "b1", description: "sleep 300" }]);
  sdk.result(w);
  await o.backgroundStopRequest(w.info.id, "b1", false);
  const before = inputs(w).length;
  sdk.system(w, "task_notification", { task_id: "b1", status: "stopped", summary: "stopped", output_file: "/tmp/x" });
  await Bun.sleep(50);
  expect(inputs(w).length).toBe(before);
  expect(w.info.status).toBe("idle");
});

test("the command's end while a turn is open adds nothing: the turn gets it", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  w.selfStartGraceMs = 15;
  list(w, [{ id: "b1", description: "sleep 300" }]);
  const before = inputs(w).length;
  ends(w, "b1"); // the first turn is still open
  await Bun.sleep(50);
  expect(inputs(w).length).toBe(before);
  expect(w.info.status).toBe("running");
  expect(w.events.some((e) => e.text.startsWith("Background command ended"))).toBe(false);
});
