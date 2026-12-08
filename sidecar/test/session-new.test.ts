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

// "New session" (`session.new`): what it stops and in which order, what happens to workflow runs and to what waits for the user,
// the run it starts, and the Master that the next message creates. No SDK session is opened: `openSession` is replaced by a fake.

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
  base = mkdtempSync(join(tmpdir(), "metal-session-new-"));
  project = join(base, "project");
  mkdirSync(join(project, ".metal", "roles"), { recursive: true });
  mkdirSync(join(project, ".metal", "workflows"), { recursive: true });
  mkdirSync(join(base, "config", "workflows"), { recursive: true });
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  const roles = join(project, ".metal", "roles");
  writeFileSync(join(roles, "master.md"), ROLE("master", "can_spawn: [checker]\n", "spawn_agent, wait_agent, report_result, reply, workflow_run, workflow_status"));
  writeFileSync(join(roles, "checker.md"), ROLE("checker", "can_spawn: [checker]\n", "spawn_agent, wait_agent, report_result, reply"));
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

const child = async (o: Orchestrator, parent: AgentSession, role = "checker", task = "do it") => (await (o as any).startChild(parent, role, task, task, { fanOut: false })) as AgentSession;
const status = (o: Orchestrator, id: string) => sessions(o).get(id)!.info.status;
/** The ids of the agents in the order their stop was reported. */
const stopOrder = () => events.flatMap((e) => (e.event === "agent.updated" && e.agent.status === "stopped" ? [e.agent.id] : []));
const dedupe = (ids: string[]) => ids.filter((id, i) => ids.indexOf(id) === i);

test("it stops Master and every open agent of the run, children before parents, and answers with them", async () => {
  const o = await start();
  const master = sessions(o).get("a1.1")!;
  const leader = await child(o, master);
  const dev = await child(o, leader);
  const other = await child(o, master);
  await end(other, "done already"); // a finished agent is not stopped again
  const reset = o.newSession();
  expect(reset.agents).toEqual(["a1.3", "a1.2", "a1.1"]);
  expect(dedupe(stopOrder())).toEqual(["a1.3", "a1.2", "a1.1"]);
  expect(["a1.1", "a1.2", "a1.3"].map((id) => status(o, id))).toEqual(["stopped", "stopped", "stopped"]);
  expect(status(o, "a1.4")).toBe("done");
  expect(dev.info.status).toBe("stopped");
  expect(reset.workflowRuns).toEqual([]);
});

test("the next message creates a new Master in a new run; the old session stays, with its usage", async () => {
  const o = await start();
  const master = sessions(o).get("a1.1")!;
  await child(o, master);
  expect(o.snapshot().usage!.run).toMatchObject({ id: "run-1", number: 1 });
  const reset = o.newSession();
  expect(reset.run).toBe("run-2");
  // The figures of the old run are not the live run any more; a usage.updated and a lines.updated say so at once.
  const usage = [...events].reverse().find((e) => e.event === "usage.updated");
  expect(usage?.event === "usage.updated" && usage.usage.run).toMatchObject({ id: "run-2", number: 2 });
  expect(usage?.event === "usage.updated" && usage.usage.run.totals.input).toBe(0);
  expect(o.snapshot().usage!.run.id).toBe("run-2");
  // Nothing was started by the command itself.
  expect(sessions(o).size).toBe(2);
  await o.sendToMaster("start over");
  expect(sessions(o).size).toBe(3);
  const fresh = sessions(o).get("a2.1")!;
  expect(fresh.info).toMatchObject({ id: "a2.1", role: "master", parentId: null, run: "run-2" });
  expect(fresh.info.status).not.toBe("stopped");
  expect(master.info.status).toBe("stopped");
  expect(master.info.run).toBe("run-1");
  // The old session is still listed, and its transcript can still be read.
  expect(o.snapshot().agents.map((a) => [a.id, a.run])).toEqual([["a1.1", "run-1"], ["a1.2", "run-1"], ["a2.1", "run-2"]]);
  expect(o.eventsOf("a1.1").map((e) => e.text)).toContain("stopped by the user");
  const db = new Database(join(project, ".metal", "state.db"));
  expect(db.query("SELECT id FROM runs ORDER BY started_at, id").all()).toEqual([{ id: "run-1" }, { id: "run-2" }]);
  expect(db.query("SELECT run_id, id FROM agents ORDER BY run_id, id").all()).toEqual([
    { run_id: "run-1", id: "a1.1" },
    { run_id: "run-1", id: "a1.2" },
    { run_id: "run-2", id: "a2.1" },
  ]);
  db.close();
});

test("a running workflow run stops with its Master and does not make a new one; its gate closes", async () => {
  projectFile("gated", GATED);
  const o = await start();
  const master = sessions(o).get("a1.1")!;
  await o.workflowStartRequest("gated", "go");
  const a = await agentOf(o, "a");
  await end(a, "RESULT-A");
  await waitFor("the gate", () => stepOf("g").status === "gate");
  expect(o.snapshot().workflowRuns[0]!.status).toBe("running");
  const reset = o.newSession();
  expect(reset.workflowRuns).toEqual(["w1"]);
  expect(snapRun(o)).toMatchObject({ status: "stopped", note: "Master closed" });
  expect(snapRun(o).steps.map((s) => s.status)).toEqual(["done", "stopped", "stopped"]);
  // The stopped run cannot be gated or resumed, and nothing in it starts an agent or a Master.
  await Bun.sleep(30);
  expect(() => o.workflowGateRequest("w1", "g", true, null)).toThrow(/is stopped/);
  expect(sessions(o).size).toBe(2);
  expect([...sessions(o).values()].filter((s) => s.info.parentId === null).map((s) => s.info.id)).toEqual(["a1.1"]);
  expect(master.info.status).toBe("stopped");
  const db = new Database(join(project, ".metal", "state.db"));
  expect(db.query("SELECT status FROM workflow_runs").all()).toEqual([{ status: "stopped" }]);
  db.close();
});

test("a running workflow step agent is stopped with its run, and the run does not go on to the next step", async () => {
  projectFile("three", THREE);
  const o = await start();
  await o.workflowStartRequest("three", "go");
  const a = await agentOf(o, "a");
  const b = await agentOf(o, "b");
  await end(a, "RESULT-A");
  const reset = o.newSession();
  expect(reset.agents).toEqual([b.info.id, "a1.1"]);
  expect(reset.workflowRuns).toEqual(["w1"]);
  await Bun.sleep(30); // the stopped agent's end reaches the run after the command is done
  expect(snapRun(o)).toMatchObject({ status: "stopped", note: "Master closed" });
  expect(snapRun(o).steps.map((s) => s.status)).toEqual(["done", "stopped", "stopped"]);
  expect(sessions(o).size).toBe(3);
});

test("what waits for the user from the stopped agents ends: approvals are cancelled, questions expire", async () => {
  const o = await start();
  const master = sessions(o).get("a1.1")!;
  const dev = await child(o, master);
  const decision = o.requestApproval(dev, "Bash", { command: "cargo tree" });
  const { answer } = o.askQuestion(dev, { kind: "user" }, "Per IP or per key?");
  const answered = answer.then(
    (a) => `answered: ${a}`,
    (e) => `ended: ${(e as Error).message}`,
  );
  expect(o.snapshot().approvals.map((a) => a.status)).toEqual(["pending"]);
  expect(o.snapshot().questions.map((q) => q.status)).toEqual(["pending"]);
  o.newSession();
  expect(await decision).toBe("deny");
  expect(o.snapshot().approvals.map((a) => a.status)).toEqual(["cancelled"]);
  expect(o.snapshot().questions.map((q) => q.status)).toEqual(["expired"]);
  expect(await answered).toContain("ended");
});

test("an interrupted Master and what it started are stopped; the next message starts a new Master and does not resume the old one", async () => {
  projectFile("three", THREE);
  const first = await start();
  await first.workflowStartRequest("three", "go");
  const a = await agentOf(first, "a");
  const b = await agentOf(first, "b");
  initSession(a, "sess-a");
  initSession(b, "sess-b");
  await end(a, "RESULT-A");
  quit(first);

  const o = makeOrchestrator();
  o.openProject(project);
  expect(["a1.1", "a1.3"].map((id) => status(o, id))).toEqual(["interrupted", "interrupted"]);
  expect(snapRun(o).status).toBe("interrupted");
  const reset = o.newSession();
  expect(reset.agents).toEqual(["a1.3", "a1.1"]);
  expect(reset.workflowRuns).toEqual(["w1"]);
  expect(["a1.1", "a1.3"].map((id) => status(o, id))).toEqual(["stopped", "stopped"]);
  expect(snapRun(o)).toMatchObject({ status: "stopped", note: "Master closed" });
  // This run (run-2) has no agent yet: there is nothing to leave behind, so it stays the current run.
  expect(reset.run).toBe("run-2");
  await o.sendToMaster("fresh start");
  const fresh = [...sessions(o).values()].filter((s) => s.info.parentId === null && s.info.status !== "stopped");
  expect(fresh.map((s) => [s.info.id, s.info.run])).toEqual([["a2.1", "run-2"]]);
  expect(opened.find((x) => x.id === "a1.1")).toBeUndefined();
});

test("with nothing open it stops nothing, and starts a new run when the run had agents", async () => {
  const o = makeOrchestrator();
  o.openProject(project);
  // A brand-new project: no agent, nothing to reset.
  expect(o.newSession()).toEqual({ run: "run-1", agents: [], workflowRuns: [] });
  await o.sendToMaster("hello");
  o.stop("a1.1");
  // Master was stopped by hand: nothing is open, the run is over, the figures start again.
  expect(o.newSession()).toEqual({ run: "run-2", agents: [], workflowRuns: [] });
  expect(o.snapshot().usage!.run.id).toBe("run-2");
  expect(o.newSession().run).toBe("run-2"); // asking again changes nothing
  await o.sendToMaster("again");
  expect(sessions(o).get("a2.1")!.info).toMatchObject({ role: "master", run: "run-2" });
  expect(status(o, "a1.1")).toBe("stopped");
});

test("it is refused while Master is still being created", async () => {
  const o = makeOrchestrator();
  o.openProject(project);
  (o as any).masterStarting = new Promise(() => {});
  expect(() => o.newSession()).toThrow("Master is still starting");
  (o as any).masterStarting = null;
});

test("tasks, notes and worktrees are not touched, and a task keeps its owner", async () => {
  const o = await start();
  const master = sessions(o).get("a1.1")!;
  o.taskCreateRequest("Write the limiter", "");
  const owned = (o as any).board.create({ title: "Owned", owner: { id: master.info.id, name: master.info.name }, createdBy: master.info.name });
  expect(owned.ownerId).toBe("a1.1");
  const before = o.snapshot().tasks;
  o.newSession();
  expect(o.snapshot().tasks).toEqual(before);
  expect(o.snapshot().tasks.find((t) => t.title === "Owned")!.ownerId).toBe("a1.1");
});
