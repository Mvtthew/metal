import { Database } from "bun:sqlite";
import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { Event as EventSchema, Snapshot, type Event, type WorkflowRun } from "../src/protocol";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

// Continuing a workflow run that the app's closing interrupted. Two orchestrators share one project folder: the first
// makes the run and quits, the second opens it again. No SDK session is opened: `openSession` is replaced by a fake.

let base: string;
let project: string;
let saved: string | undefined;
let events: Event[];
let all: Orchestrator[];
let opened: { id: string; options: any }[];
const spies: { mockRestore(): void }[] = [];

const ROLE = (name: string, extra = "", tools = "report_result, reply") => `---\nname: ${name}\nmodel: claude-haiku-5-5\ntools: [Read]\nmetal_tools: [${tools}]\n${extra}---\nYou are ${name}.\n`;

async function waitFor<T>(what: string, f: () => T | undefined | false, ms = 3000): Promise<T> {
  const end = Date.now() + ms;
  for (;;) {
    const v = f();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await Bun.sleep(5);
  }
}

function fakeQuery() {
  return {
    [Symbol.asyncIterator]: () => ({ next: () => new Promise<never>(() => {}) }),
    close() {},
    interrupt: async () => {},
  };
}

function makeOrchestrator() {
  events = [];
  const o = new Orchestrator((e) => events.push(e), {
    watch: { worktreePollMs: 50, notesDebounceMs: 30 },
    probe: async (_a, state) => {
      state.ok = true;
      state.checked = true;
    },
  });
  all.push(o);
  return o;
}

const projectFile = (name: string, text: string) => writeFileSync(join(project, ".metal", "workflows", `${name}.yaml`), text);

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-wf-resume-"));
  project = join(base, "project");
  mkdirSync(join(project, ".metal", "roles"), { recursive: true });
  mkdirSync(join(project, ".metal", "workflows"), { recursive: true });
  mkdirSync(join(base, "config", "workflows"), { recursive: true });
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  const roles = join(project, ".metal", "roles");
  writeFileSync(join(roles, "master.md"), ROLE("master", "can_spawn: [checker]\n", "spawn_agent, wait_agent, report_result, reply, workflow_run, workflow_status"));
  writeFileSync(join(roles, "checker.md"), ROLE("checker"));
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml");
  all = [];
  opened = [];
  spies.push(
    spyOn(AgentSession.prototype as any, "openSession").mockImplementation(function (this: AgentSession, options: unknown) {
      opened.push({ id: this.info.id, options });
      return fakeQuery();
    }),
  );
});

afterEach(() => {
  for (const e of events) EventSchema.parse(e);
  for (const o of all) {
    Snapshot.parse(o.snapshot());
    o.shutdown();
  }
  for (const s of spies.splice(0)) s.mockRestore();
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
});

const sessions = (o: Orchestrator) => (o as any).agents as Map<string, AgentSession>;
const inputs = (a: AgentSession) => ((a as any).input.items as { message: { content: string } }[]).map((m) => m.message.content);
const initSession = (a: AgentSession, id: string) => (a as any).handle({ type: "system", subtype: "init", apiKeySource: "none", session_id: id });
const lastRun = (id = "w1"): WorkflowRun => {
  const e = [...events].reverse().find((x) => x.event === "workflow.updated" && x.run.id === id);
  if (e?.event !== "workflow.updated") throw new Error(`no run ${id}`);
  return e.run;
};
const snapRun = (o: Orchestrator, id = "w1") => o.snapshot().workflowRuns.find((r) => r.id === id)!;
const stepOf = (id: string, runId = "w1") => lastRun(runId).steps.find((s) => s.id === id)!;
const agentOf = (o: Orchestrator, stepId: string, runId = "w1", item?: number) =>
  waitFor(`the agent of ${stepId}`, () => {
    const info = [...o.snapshot().agents].reverse().find((a) => a.workflowRun === runId && a.workflowStep === stepId && (item === undefined || a.workflowItem === item));
    return info ? sessions(o).get(info.id) : undefined;
  });
async function end(agent: AgentSession, text = "all good") {
  (agent as any).settle("done", text, "finished");
  await agent.finished;
  await Bun.sleep(1);
}
/** Ends the first orchestrator: its open agents and runs are saved as interrupted. */
function quit(o: Orchestrator) {
  o.shutdown();
  all.splice(all.indexOf(o), 1);
  opened = [];
}
/** Changes the stored copy of a run, as an earlier sidecar might have left it. */
function editStored(runId: string, change: (run: any) => void) {
  const db = new Database(join(project, ".metal", "state.db"));
  const row = db.query("SELECT data FROM workflow_runs WHERE id = ?").get(runId) as { data: string };
  const run = JSON.parse(row.data);
  change(run);
  db.query("UPDATE workflow_runs SET data = ?, status = ? WHERE id = ?").run(JSON.stringify(run), run.status, runId);
  db.close();
}

/** A Master with a session, so that it can be resumed. */
async function start() {
  const o = makeOrchestrator();
  o.openProject(project);
  o.limits.maxConcurrent = 20;
  await o.sendToMaster("hello");
  initSession(sessions(o).get("a1.1")!, "sess-master");
  return o;
}

const THREE = `steps:
  - {id: a, title: A, role: checker, prompt: Do A}
  - {id: b, title: B, role: checker, prompt: Do B}
  - {id: c, title: C, role: checker, prompt: Do C, needs: [a, b]}
`;
const GATED = `steps:
  - {id: a, title: A, role: checker, prompt: Do A}
  - {id: g, title: Approve, gate: approval, prompt: Check A, needs: [a]}
  - {id: c, title: C, role: checker, prompt: Do C, needs: [g]}
`;
const EACH = `steps:
  - {id: find, title: Find, role: checker, prompt: List the files}
  - {id: fix, title: Fix, role: checker, prompt: Fix the file, for_each: find}
  - {id: after, title: After, role: checker, prompt: Summarize, needs: [fix]}
`;
const CHILD = `steps:
  - {id: x, title: X, role: checker, prompt: Do X}
`;
const PARENT = `steps:
  - {id: sub, title: Sub, workflow: child, prompt: Go}
  - {id: after, title: After, role: checker, prompt: Summarize, needs: [sub]}
`;

/** A run of THREE in which A is done ("RESULT-A") and B is running; the app quits. */
async function threeThatQuits() {
  projectFile("three", THREE);
  const o = await start();
  await o.workflowStartRequest("three", "the input");
  const a = await agentOf(o, "a");
  const b = await agentOf(o, "b");
  initSession(a, "sess-a");
  initSession(b, "sess-b");
  await end(a, "RESULT-A");
  quit(o);
}

test("at start a running run becomes interrupted, its steps untouched; at shutdown the open runs are saved so", async () => {
  await threeThatQuits();
  const db = new Database(join(project, ".metal", "state.db"));
  expect(db.query("SELECT status FROM workflow_runs").all()).toEqual([{ status: "interrupted" }]);
  db.close();
  const o = makeOrchestrator();
  const snap = o.openProject(project);
  const r = snap.workflowRuns[0]!;
  expect(r).toMatchObject({ id: "w1", status: "interrupted", endedAt: null, note: null });
  expect(r.steps.map((s) => s.status)).toEqual(["done", "running", "pending"]);
  expect(r.steps[1]!.agentIds).toEqual(["a1.3"]);
  expect(r.changes.filter((c) => c.text === "Interrupted when the app closed")).toHaveLength(1);
  expect(sessions(o).get("a1.3")!.info.status).toBe("interrupted");
  // A crash leaves the run stored as running: the next start marks it too, once.
  quit(o);
  editStored("w1", (run) => (run.status = "running"));
  const again = makeOrchestrator();
  expect(again.openProject(project).workflowRuns[0]).toMatchObject({ status: "interrupted" });
});

test("resume re-attaches to the interrupted step agent; the run ends done and a later step gets the earlier results", async () => {
  await threeThatQuits();
  const o = makeOrchestrator();
  o.openProject(project);
  const master = sessions(o).get("a1.1")!;
  const b = sessions(o).get("a1.3")!;
  await o.workflowResumeRequest("w1", null);
  expect(snapRun(o).status).toBe("running");
  expect(lastRun().changes.map((c) => c.text)).toContain("Continued by you");
  expect(master.info.status).not.toBe("interrupted");
  expect(b.info.status).not.toBe("interrupted");
  await waitFor("both sessions", () => opened.length === 2);
  expect(Object.fromEntries(opened.map((x) => [x.id, x.options.resume]))).toEqual({ "a1.1": "sess-master", "a1.3": "sess-b" });
  // The parent is told once, with its restart message.
  expect(inputs(master)).toHaveLength(1);
  expect(inputs(master)[0]).toContain("Workflow run w1 (three) was continued after the restart. Call workflow_status with wait to get its result.");
  expect(inputs(master)[0]).toContain("The app was restarted.");
  await o.workflowResumeRequest("w1", null); // a run that is live is left alone
  expect(inputs(master)).toHaveLength(1);

  await end(b, "RESULT-B");
  const c = await agentOf(o, "c");
  const first = inputs(c)[0] ?? "";
  expect(first).toContain("### A\nRESULT-A");
  expect(first).toContain("### B\nRESULT-B");
  await end(c, "RESULT-C");
  expect(lastRun()).toMatchObject({ status: "done" });
  expect(lastRun().steps.map((s) => s.status)).toEqual(["done", "done", "done"]);
  expect(o.workflowStatus(master, "w1")).toContain("RESULT-C");
});

test("a running step whose agent is closed starts again with a new agent", async () => {
  await threeThatQuits();
  const o = makeOrchestrator();
  o.openProject(project);
  o.stop("a1.3"); // ended while the app was closed
  expect(sessions(o).get("a1.3")!.info.status).toBe("stopped");
  expect(snapRun(o).status).toBe("interrupted");
  await o.workflowResumeRequest("w1", null);
  const again = await waitFor("the new agent of B", () => sessions(o).get("a1.4"));
  expect(again.info).toMatchObject({ workflowRun: "w1", workflowStep: "b" });
  expect(stepOf("b")).toMatchObject({ status: "running", agentIds: ["a1.3", "a1.4"] });
  expect(lastRun().changes.map((c) => c.text)).toContain("B: Started again: its agent ended while the app was closed");
  expect(inputs(again)[0] ?? "").toContain("Do B");
  await end(again, "RESULT-B2");
  const c = await agentOf(o, "c");
  expect(inputs(c)[0]).toContain("RESULT-B2");
});

test("a waiting gate survives the restart and can be answered after the resume; until then the run refuses changes", async () => {
  projectFile("gated", GATED);
  let o = await start();
  await o.workflowStartRequest("gated", "");
  await end(await agentOf(o, "a"), "RESULT-A");
  expect(stepOf("g").status).toBe("gate");
  quit(o);
  o = makeOrchestrator();
  o.openProject(project);
  expect(snapRun(o).steps.map((s) => s.status)).toEqual(["done", "gate", "pending"]);
  const refused = "gated was interrupted when the app closed\\. Resume it first\\.";
  expect(() => o.workflowGateRequest("w1", "g", true, null)).toThrow(new RegExp(refused));
  await expect(o.workflowPauseRequest("w1", null)).rejects.toThrow(new RegExp(refused));
  await expect(o.workflowPauseRequest("w1", "c")).rejects.toThrow(new RegExp(refused));
  expect(() => o.workflowEditRequest("w1", { op: "remove", stepId: "c" })).toThrow(new RegExp(refused));
  await expect(o.workflowResumeRequest("w1", "c")).rejects.toThrow("Resume the run first.");
  expect(snapRun(o).status).toBe("interrupted");

  await o.workflowResumeRequest("w1", null);
  expect(stepOf("g").status).toBe("gate");
  o.workflowGateRequest("w1", "g", true, "ok");
  expect(stepOf("g")).toMatchObject({ status: "done", note: "Approved by you: ok" });
  const c = await agentOf(o, "c");
  expect(inputs(c)[0]).toContain("RESULT-A");
  await end(c);
  expect(lastRun().status).toBe("done");
});

test("for_each with one item done, one running and one pending goes on; the reported items are kept with the run", async () => {
  projectFile("each", EACH);
  let o = await start();
  await o.workflowStartRequest("each", "");
  const finder = await agentOf(o, "find");
  o.reportItems(finder, ["a.py", "b.py"]);
  await end(finder, "found");
  const one = await agentOf(o, "fix", "w1", 1);
  const two = await agentOf(o, "fix", "w1", 2);
  initSession(two, "sess-two");
  await end(one, "FIXED-1");
  quit(o);
  // An item whose agent was not made yet when the app closed.
  editStored("w1", (run) => run.steps[1].items.push({ index: 3, text: "c.py", status: "pending", agentId: null, result: null, note: null }));
  o = makeOrchestrator();
  const snap = o.openProject(project);
  expect(snap.workflowRuns[0]!.steps[1]!.items!.map((i) => i.status)).toEqual(["done", "running", "pending"]);
  await o.workflowResumeRequest("w1", null);
  const two2 = sessions(o).get(two.info.id)!;
  expect(two2.info.status).not.toBe("interrupted");
  const three = await agentOf(o, "fix", "w1", 3);
  expect(three.info.id).toBe("a1.5");
  expect(stepOf("fix").items!.map((i) => [i.status, i.agentId])).toEqual([["done", one.info.id], ["running", two.info.id], ["running", "a1.5"]]);
  await end(two2, "FIXED-2");
  expect(stepOf("fix").status).toBe("running");
  await end(three, "FIXED-3");
  expect(stepOf("fix")).toMatchObject({ status: "done" });
  const after = await agentOf(o, "after");
  const message = inputs(after)[0] ?? "";
  expect(message).toContain("FIXED-1");
  expect(message).toContain("FIXED-2");
  expect(message).toContain("FIXED-3");
  await end(after);
  expect(lastRun().status).toBe("done");
});

test("the items a source step reported are in the stored run and a pending for_each step needs them after the resume", async () => {
  projectFile("each", EACH);
  let o = await start();
  await o.workflowStartRequest("each", "");
  const finder = await agentOf(o, "find");
  o.reportItems(finder, ["a.py", "b.py"]);
  // The source agent is still running when the app quits; its report was made.
  quit(o);
  o = makeOrchestrator();
  o.openProject(project);
  await o.workflowResumeRequest("w1", null);
  const f2 = sessions(o).get(finder.info.id)!;
  await end(f2, "found");
  expect(stepOf("find").status).toBe("done"); // not "Finished without calling report_items"
  expect(stepOf("fix").items!.map((i) => i.text)).toEqual(["a.py", "b.py"]);
});

test("a sub-workflow child run is resumed with its parent: resuming the child continues the top-most run", async () => {
  projectFile("child", CHILD);
  projectFile("parent", PARENT);
  let o = await start();
  await o.workflowStartRequest("parent", "");
  const x = await agentOf(o, "x", "w2");
  initSession(x, "sess-x");
  quit(o);
  o = makeOrchestrator();
  const snap = o.openProject(project);
  expect(snap.workflowRuns.map((r) => [r.id, r.status])).toEqual([["w1", "interrupted"], ["w2", "interrupted"]]);
  await o.workflowResumeRequest("w2", null);
  expect(lastRun("w1").status).toBe("running");
  expect(lastRun("w2").status).toBe("running");
  expect(stepOf("sub").childRunIds).toEqual(["w2"]);
  const x2 = sessions(o).get(x.info.id)!;
  expect(x2.info.status).not.toBe("interrupted");
  await end(x2, "X-DONE");
  expect(lastRun("w2").status).toBe("done");
  expect(stepOf("sub").status).toBe("done");
  const after = await agentOf(o, "after");
  expect(inputs(after)[0]).toContain("X-DONE");
  await end(after);
  expect(lastRun("w1").status).toBe("done");
});

test("a child run that was stopped while the app was closed settles its step when the parent run continues", async () => {
  projectFile("child", CHILD);
  projectFile("parent", PARENT);
  let o = await start();
  await o.workflowStartRequest("parent", "");
  await agentOf(o, "x", "w2");
  quit(o);
  o = makeOrchestrator();
  o.openProject(project);
  o.workflowStopRequest("w2"); // the child alone
  expect(snapRun(o, "w2")).toMatchObject({ status: "stopped", note: "Stopped by you" });
  expect(snapRun(o, "w1").status).toBe("interrupted");
  await o.workflowResumeRequest("w1", null);
  expect(stepOf("sub")).toMatchObject({ status: "stopped", note: "Run w2 was stopped" });
  expect(lastRun("w1").status).toBe("failed");
});

test("resuming Master resumes its interrupted run; so does resuming a step agent, which resumes Master", async () => {
  await threeThatQuits();
  let o = makeOrchestrator();
  o.openProject(project);
  const info = await o.sendToMaster("carry on");
  expect(info.id).toBe("a1.1");
  expect(lastRun().status).toBe("running");
  expect(sessions(o).get("a1.3")!.info.status).not.toBe("interrupted");
  await waitFor("both sessions", () => opened.length === 2);
  expect(inputs(sessions(o).get("a1.1")!)[0]).toContain("was continued after the restart");
  quit(o);

  o = makeOrchestrator();
  o.openProject(project);
  expect(snapRun(o).status).toBe("interrupted");
  await o.resumeAgent("a1.3");
  expect(lastRun().status).toBe("running");
  expect(sessions(o).get("a1.1")!.info.status).not.toBe("interrupted");
  await waitFor("both sessions", () => opened.length === 2);
  expect(opened.map((x) => x.id).sort()).toEqual(["a1.1", "a1.3"]); // each only once
});

test("stopping an interrupted run closes it and its interrupted agents; the parent stays interrupted", async () => {
  await threeThatQuits();
  const o = makeOrchestrator();
  o.openProject(project);
  o.workflowStopRequest("w1");
  expect(snapRun(o)).toMatchObject({ status: "stopped", note: "Stopped by you" });
  expect(snapRun(o).endedAt).not.toBeNull();
  expect(snapRun(o).steps.map((s) => s.status)).toEqual(["done", "stopped", "stopped"]);
  expect(sessions(o).get("a1.3")!.info.status).toBe("stopped");
  expect(sessions(o).get("a1.1")!.info.status).toBe("interrupted");
  await expect(o.workflowResumeRequest("w1", null)).rejects.toThrow(/is stopped/);
});

test("a run whose agent has ended refuses to continue; stopping that agent stops its interrupted runs", async () => {
  await threeThatQuits();
  let o = makeOrchestrator();
  o.openProject(project);
  editStored("w1", (run) => (run.parentAgentId = "a9.9"));
  await expect(o.workflowResumeRequest("w1", null)).rejects.toThrow("The agent that started this run has ended; the run cannot continue.");
  expect(snapRun(o).status).toBe("interrupted");
  editStored("w1", (run) => (run.parentAgentId = "a1.1"));
  o.stop("a1.1");
  expect(snapRun(o)).toMatchObject({ status: "stopped", note: "Master closed" });
  expect(sessions(o).get("a1.3")!.info.status).toBe("stopped");
  o = makeOrchestrator();
  o.openProject(project);
  expect(snapRun(o).status).toBe("stopped"); // stays so
});

test("a wait for an interrupted run returns at once and says so", async () => {
  await threeThatQuits();
  const o = makeOrchestrator();
  o.openProject(project);
  const master = sessions(o).get("a1.1")!;
  const text = await o.workflowWaitable(master, "w1").finished;
  expect(text).toContain("run w1: interrupted");
  expect(text).toContain("resume");
  expect(o.workflowStatus(master, "w1")).toContain("interrupted");
});

test("a paused step keeps its agents interrupted until the step is resumed", async () => {
  projectFile("three", THREE);
  let o = await start();
  await o.workflowStartRequest("three", "");
  const a = await agentOf(o, "a");
  const b = await agentOf(o, "b");
  initSession(a, "sess-a");
  initSession(b, "sess-b");
  void o.workflowPauseRequest("w1", "b").catch(() => {}); // the fake session never reports the interrupted turn
  await waitFor("B paused", () => b.info.status === "paused");
  quit(o);
  o = makeOrchestrator();
  o.openProject(project);
  expect(snapRun(o).steps.map((s) => [s.status, s.paused])).toEqual([["running", false], ["running", true], ["pending", false]]);
  await o.workflowResumeRequest("w1", null);
  expect(sessions(o).get("a1.2")!.info.status).not.toBe("interrupted"); // A runs again
  expect(sessions(o).get("a1.3")!.info.status).toBe("interrupted"); // B waits for "Resume step"
  expect(lastRun().status).toBe("running");
  await o.workflowResumeRequest("w1", "b");
  expect(sessions(o).get("a1.3")!.info.status).not.toBe("interrupted");
  expect(stepOf("b").paused).toBe(false);
});

test("the fixture of an interrupted run parses", () => {
  const fixture = JSON.parse(readFileSync(resolve(import.meta.dir, "..", "..", "fixtures", "protocol", "event.workflow_updated.interrupted.json"), "utf8"));
  const e = EventSchema.parse(fixture);
  if (e.event !== "workflow.updated") throw new Error("wrong event");
  expect(e.run.status).toBe("interrupted");
  expect(e.run.endedAt).toBeNull();
  expect(e.run.steps.map((s) => s.status)).toEqual(["done", "running", "gate", "pending"]);
  expect(e.run.steps[1]!.agentIds).toEqual(["a7.3"]);
});
