import { Database } from "bun:sqlite";
import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { Event as EventSchema, Snapshot, UsageReportParams, type Event } from "../src/protocol";
import { Store } from "../src/store";

// A run belongs to a session, not to an app launch: what the sidecar does with the run when a project is opened again.
// No SDK session is opened: `openSession` is replaced by a fake that records the options it got.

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

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-run-continue-"));
  project = join(base, "project");
  mkdirSync(join(project, ".metal", "roles"), { recursive: true });
  mkdirSync(join(base, "config", "workflows"), { recursive: true });
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  const roles = join(project, ".metal", "roles");
  writeFileSync(join(roles, "master.md"), ROLE("master", "can_spawn: [checker, dev]\n", "spawn_agent, wait_agent, report_result, reply"));
  writeFileSync(join(roles, "checker.md"), ROLE("checker", "can_spawn: [checker]\n", "spawn_agent, wait_agent, report_result, reply"));
  writeFileSync(join(roles, "dev.md"), ROLE("dev", "isolation: worktree\n"));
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


const usageOf = (o: Orchestrator) => o.snapshot().usage!;
const dbRows = <T,>(sql: string): T[] => {
  const db = new Database(join(project, ".metal", "state.db"), { readonly: true });
  try {
    return db.query(sql).all() as T[];
  } finally {
    db.close();
  }
};
const runIds = () => dbRows<{ id: string }>("SELECT id FROM runs ORDER BY CAST(SUBSTR(id, 5) AS INTEGER)").map((r) => r.id);

/** A result message of a turn; `modelUsage` is cumulative for the session, as the SDK reports it. */
let uuid = 0;
function turn(o: Orchestrator, agent: AgentSession, cum: { i: number; o: number; cr?: number; cw?: number }) {
  return (o as any).usage.recordResult((o as any).refOf(agent), {
    type: "result",
    subtype: "success",
    uuid: `u-${uuid++}`,
    duration_ms: 10,
    modelUsage: {
      "claude-haiku-5-5": { inputTokens: cum.i, outputTokens: cum.o, cacheReadInputTokens: cum.cr ?? 0, cacheCreationInputTokens: cum.cw ?? 0, webSearchRequests: 0, costUSD: 0.001, costBasis: "list" },
    },
  }) as { turn: number; tokens: number; duplicate: boolean };
}
const agentTotals = (o: Orchestrator, id: string) => usageOf(o).agents.find((a) => a.agentId === id)?.totals;

/** Master with a session and one turn behind it (100 in, 50 out), a child with one (10 in), then the app quits. */
async function sessionThatQuits() {
  const o = makeOrchestrator();
  o.openProject(project);
  await o.sendToMaster("Plan the work");
  const master = sessions(o).get("a1.1")!;
  initSession(master, "sess-master");
  const c = (await (o as any).startChild(master, "checker", "look", "look", { fanOut: false })) as AgentSession;
  initSession(c, "sess-child");
  expect(turn(o, master, { i: 100, o: 50 })).toMatchObject({ turn: 1, tokens: 150 });
  expect(turn(o, c, { i: 10, o: 0 })).toMatchObject({ turn: 1, tokens: 10 });
  expect(usageOf(o).run.totals).toMatchObject({ input: 110, output: 50, turns: 2 });
  o.shutdown();
  all.pop();
  opened = [];
}

test("restart with an interrupted Master: the same run, its totals include the earlier turns, and a further turn adds only its delta", async () => {
  await sessionThatQuits();
  const o = makeOrchestrator();
  const snap = o.openProject(project);
  // No run was started: the Master is the one of run-1 and so are the figures.
  expect(runIds()).toEqual(["run-1"]);
  expect(snap.agents.map((a) => [a.id, a.run, a.status])).toEqual([["a1.1", "run-1", "interrupted"], ["a1.2", "run-1", "interrupted"]]);
  expect(snap.usage!.run).toMatchObject({ id: "run-1", number: 1, totals: { input: 110, output: 50, turns: 2 } });
  expect(agentTotals(o, "a1.1")).toMatchObject({ input: 100, output: 50, turns: 1 });
  expect(snap.usage!.run.startedAt).not.toBeNull();

  // The message resumes the Master; its session starts from the transcript, so its next result is cumulative: 130 in, 70 out.
  const info = await o.sendToMaster("carry on");
  expect(info).toMatchObject({ id: "a1.1", run: "run-1" });
  const master = sessions(o).get("a1.1")!;
  expect(runIds()).toEqual(["run-1"]);
  expect(turn(o, master, { i: 130, o: 70 })).toMatchObject({ turn: 2, tokens: 50 }); // the delta, not 200
  expect(usageOf(o).run.totals).toMatchObject({ input: 140, output: 70, turns: 3 });
  expect(agentTotals(o, "a1.1")).toMatchObject({ input: 130, output: 70, turns: 2 });
  // A session that restarts from a smaller total (the transcript carried none) counts as a whole, not as a negative.
  expect(turn(o, master, { i: 20, o: 10 })).toMatchObject({ turn: 3, tokens: 30 });
  expect(agentTotals(o, "a1.1")).toMatchObject({ input: 150, output: 80, turns: 3 });
  // One row per turn and model, all in the one run.
  expect(dbRows<{ run_id: string; n: number }>("SELECT run_id, COUNT(*) AS n FROM usage_turns GROUP BY run_id")).toEqual([{ run_id: "run-1", n: 4 }]);
  // Ids of the run are not handed out twice, and the new agent belongs to the run.
  const fresh = (await (o as any).startChild(master, "checker", "more", "more", { fanOut: false })) as AgentSession;
  expect(fresh.info).toMatchObject({ id: "a1.3", run: "run-1", name: "Checker #2" });
  // The run strip's start and the status file agree with the run the Master belongs to.
  expect(snap.usage!.run.startedAt).toBe(usageOf(o).run.startedAt);
});

test("restart with an interrupted Master: ids of approvals and questions continue after the stored ones", async () => {
  const o1 = makeOrchestrator();
  o1.openProject(project);
  await o1.sendToMaster("hello");
  const master = sessions(o1).get("a1.1")!;
  const pending = o1.requestApproval(master, "Bash", { command: "ls" });
  const q = o1.askQuestion(master, { kind: "user" }, "Which file?");
  q.answer.catch(() => {});
  expect(o1.snapshot().approvals[0]!.id).toBe("ap1.1");
  o1.shutdown();
  all.pop();
  await pending;
  const o2 = makeOrchestrator();
  o2.openProject(project);
  const m2 = sessions(o2).get("a1.1")!;
  void o2.requestApproval(m2, "Bash", { command: "pwd" });
  const q2 = o2.askQuestion(m2, { kind: "user" }, "Which dir?");
  q2.answer.catch(() => {});
  expect(o2.snapshot().approvals.map((a) => a.id)).toEqual(["ap1.2"]);
  expect(o2.snapshot().questions.map((x) => x.id)).toEqual(["q1.2"]);
  expect(dbRows<{ id: string }>("SELECT id FROM approvals ORDER BY id")).toEqual([{ id: "ap1.1" }, { id: "ap1.2" }]);
});

test("restart with a finished Master: no session yet, and the next message opens a new run", async () => {
  const o1 = makeOrchestrator();
  o1.openProject(project);
  await o1.sendToMaster("first");
  const m1 = sessions(o1).get("a1.1")!;
  initSession(m1, "sess-1");
  turn(o1, m1, { i: 100, o: 50 });
  o1.stop("a1.1");
  expect(m1.info.status).toBe("stopped");
  o1.shutdown();
  all.pop();

  const o = makeOrchestrator();
  const snap = o.openProject(project);
  // The empty run of "no session yet": the old Master is listed, as a stopped one of run-1, and no figure of run-1 is live.
  expect(runIds()).toEqual(["run-1", "run-2"]);
  expect(snap.usage!.run).toMatchObject({ id: "run-2", number: 2, totals: { input: 0, output: 0, turns: 0 } });
  expect(snap.agents.map((a) => [a.id, a.run, a.status])).toEqual([["a1.1", "run-1", "stopped"]]);
  expect(snap.agents.filter((a) => a.run === snap.usage!.run.id)).toEqual([]);
  expect(snap.usage!.agents.map((a) => a.agentId)).toEqual(["a1.1"]); // its figures stay, as an agent of an earlier run

  // Opening again without a message reuses the empty run instead of counting up.
  o.shutdown();
  all.pop();
  const again = makeOrchestrator();
  expect(again.openProject(project).usage!.run.id).toBe("run-2");
  expect(runIds()).toEqual(["run-1", "run-2"]);

  const info = await again.sendToMaster("second");
  expect(info).toMatchObject({ id: "a2.1", run: "run-2", role: "master" });
  expect(runIds()).toEqual(["run-1", "run-2"]);
  expect(dbRows<{ id: string; title: string }>("SELECT id, title FROM runs ORDER BY id")).toEqual([{ id: "run-1", title: "first" }, { id: "run-2", title: "second" }]);
});

test("a Master that is stopped in the session is not resumed: the next message starts a new run, as New session does", async () => {
  const o = makeOrchestrator();
  o.openProject(project);
  await o.sendToMaster("first");
  turn(o, sessions(o).get("a1.1")!, { i: 100, o: 50 });
  o.stop("a1.1");
  await o.sendToMaster("second");
  expect(sessions(o).get("a2.1")!.info).toMatchObject({ run: "run-2", role: "master" });
  expect(usageOf(o).run).toMatchObject({ id: "run-2", totals: { input: 0 } });
  expect(runIds()).toEqual(["run-1", "run-2"]);
  expect(dbRows<{ id: string; title: string }>("SELECT id, title FROM runs ORDER BY id")).toEqual([{ id: "run-1", title: "first" }, { id: "run-2", title: "second" }]);
});

test("restart, then New session: the continued run ends, the next message starts the next one", async () => {
  await sessionThatQuits();
  const o = makeOrchestrator();
  o.openProject(project);
  expect(usageOf(o).run.id).toBe("run-1");
  const reset = o.newSession();
  expect(reset.run).toBe("run-2");
  expect(reset.agents.sort()).toEqual(["a1.1", "a1.2"]); // the interrupted Master and its child are stopped
  expect(usageOf(o).run).toMatchObject({ id: "run-2", totals: { input: 0, turns: 0 } });
  expect(runIds()).toEqual(["run-1", "run-2"]);
  await o.sendToMaster("start over");
  expect(sessions(o).get("a2.1")!.info).toMatchObject({ run: "run-2", role: "master" });
  turn(o, sessions(o).get("a2.1")!, { i: 7, o: 3 });
  expect(usageOf(o).run.totals).toMatchObject({ input: 7, output: 3, turns: 1 });
  // The first run keeps what it had.
  expect(dbRows<{ run_id: string; i: number }>("SELECT run_id, SUM(input) AS i FROM usage_turns GROUP BY run_id")).toEqual([{ run_id: "run-1", i: 110 }, { run_id: "run-2", i: 7 }]);
});

test("the usage report lists a continued run once, with the turns before and after the restart", async () => {
  await sessionThatQuits();
  const o = makeOrchestrator();
  o.openProject(project);
  await o.sendToMaster("carry on");
  turn(o, sessions(o).get("a1.1")!, { i: 130, o: 70 });
  const report = o.usageReportRequest(
    UsageReportParams.parse({ from: "2000-01-01", to: "2999-12-31", bucket: "month", scope: "project", account: null, stack: "role", breakdown: "role", limitKind: "session", limitHours: 12 }),
  );
  expect(report.largestRuns.map((r) => [r.runId, r.live, r.totals.input, r.totals.output, r.title])).toEqual([["run-1", true, 140, 70, "Plan the work"]]);
  expect(report.largestAgents.map((a) => [a.runId, a.agentId, a.totals.input]).sort()).toEqual([["run-1", "a1.1", 130], ["run-1", "a1.2", 10]]);
});

test("rows an older sidecar wrote for a resumed agent into a run of its own are moved back to the agent's run", async () => {
  // As the old rule left them: run-2 holds the Master (interrupted), run-3 was opened by the restart and holds only the turns after it.
  const db = new Database(join(project, ".metal", "state.db"));
  db.exec("PRAGMA journal_mode = WAL");
  const store = new Store(project); // run-1
  store.close();
  const raw = new Database(join(project, ".metal", "state.db"));
  raw.exec("DELETE FROM runs");
  raw.query("INSERT INTO runs (id, started_at, title) VALUES ('run-2', '2026-12-08T11:45:07.662Z', 'Ask me'), ('run-3', '2026-12-08T11:51:42.869Z', 'Reply OK')").run();
  const info = { id: "a2.1", parentId: null, role: "master", name: "Master", status: "interrupted", account: "me", model: "claude-haiku-5-5", effort: null, cwd: project, depth: 0, task: "t", now: "x", sessionId: "s", tools: [], branch: null, run: "run-2", createdAt: null };
  raw.query("INSERT INTO agents (run_id, id, data) VALUES ('run-2', 'a2.1', ?)").run(JSON.stringify(info));
  const turnRow = (run: string, input: number, n: number) =>
    raw
      .query(
        `INSERT INTO usage_turns (result_uuid, run_id, agent_id, agent_name, role, account, model, at, day, input, output, cache_read, cache_write, kind, turn_n)
         VALUES (?, ?, 'a2.1', 'Master', 'master', 'me', 'claude-haiku-5-5', 1765190000000, '2026-12-08', ?, 0, 0, 0, 'turn', ?)`,
      )
      .run(`legacy-${n}`, run, input, 1);
  turnRow("run-2", 1200, 1);
  turnRow("run-3", 2, 2);
  raw.close();
  db.close();

  const o = makeOrchestrator();
  const snap = o.openProject(project);
  expect(snap.usage!.run).toMatchObject({ id: "run-2", number: 2, totals: { input: 1202, turns: 2 } });
  expect(snap.agents.map((a) => [a.id, a.run, a.status])).toEqual([["a2.1", "run-2", "interrupted"]]);
  expect(dbRows<{ run_id: string; n: number }>("SELECT run_id, COUNT(*) AS n FROM usage_turns GROUP BY run_id")).toEqual([{ run_id: "run-2", n: 2 }]);
  expect(runIds()).toEqual(["run-2", "run-3"]); // nothing is deleted, nothing new was opened
});
