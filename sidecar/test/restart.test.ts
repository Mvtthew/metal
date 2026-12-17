import { Database } from "bun:sqlite";
import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { AgentInfo, Event as EventSchema, Request, Snapshot, type Event } from "../src/protocol";
import { Store, presentAgentId } from "../src/store";
import { git } from "../src/worktree";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

// Restart and resume: what a run leaves in the store, how the next run lists it, and how an interrupted agent is resumed.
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
  base = mkdtempSync(join(tmpdir(), "metal-restart-"));
  project = join(base, "project");
  mkdirSync(join(project, ".metal", "roles"), { recursive: true });
  mkdirSync(join(base, "config", "workflows"), { recursive: true });
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  const roles = join(project, ".metal", "roles");
  writeFileSync(join(roles, "master.md"), ROLE("master", "can_spawn: [checker, dev]\n", "spawn_agent, report_result, reply"));
  writeFileSync(join(roles, "checker.md"), ROLE("checker", "can_spawn: [checker]\n", "spawn_agent, report_result, reply"));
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
const child = async (o: Orchestrator, parent: AgentSession, role = "checker", task = "do it") => (await (o as any).startChild(parent, role, task, task, { fanOut: false })) as AgentSession;
const rows = (): { run_id: string; id: string; data: any }[] =>
  (new Database(join(project, ".metal", "state.db")).query("SELECT run_id, id, data FROM agents").all() as any[]).map((r) => ({ ...r, data: JSON.parse(r.data) }));

/** A run in which Master, a child of it and a grandchild are open, each with an SDK session; then the app quits. Returns their ids. */
async function runThatQuits() {
  const o = makeOrchestrator();
  o.openProject(project);
  await o.sendToMaster("hello");
  const master = sessions(o).get("a1.1")!;
  initSession(master, "sess-master");
  const c = await child(o, master);
  initSession(c, "sess-child");
  const g = await child(o, c, "checker", "sub task");
  initSession(g, "sess-grand");
  expect([master.info.id, c.info.id, g.info.id]).toEqual(["a1.1", "a1.2", "a1.3"]);
  expect(master.info).toMatchObject({ run: "run-1", status: "running" });
  expect(master.info.createdAt).toMatch(/^\d{4}-\d\d-\d\dT/);
  o.shutdown();
  all.pop();
  opened = [];
  return { master, c, g };
}

test("shutdown saves open agents as interrupted, with no stop result for their spawners", async () => {
  const o = makeOrchestrator();
  o.openProject(project);
  await o.sendToMaster("hello");
  const master = sessions(o).get("a1.1")!;
  const c = await child(o, master);
  const pending = o.requestApproval(c, "Bash", { command: "ls" });
  expect(o.snapshot().approvals.find((a) => a.status === "pending")?.id).toMatch(/^ap1\.\d+$/);
  o.askQuestion(c, { kind: "user" }, "Which file?");
  expect(o.snapshot().questions[0]!.id).toBe("q1.1");
  o.shutdown();
  expect(await pending).toBe("deny");
  // The approval was cancelled, the question settled, as for a stop.
  expect(events.find((e) => e.event === "approval.resolved" && e.approval.status === "cancelled")).toBeDefined();
  expect(events.find((e) => e.event === "question.answered" && e.question.status === "expired")).toBeDefined();
  // Saved as interrupted, never as stopped; the spawner heard nothing.
  expect(rows().map((r) => [r.id, r.data.status])).toEqual([["a1.1", "interrupted"], ["a1.2", "interrupted"]]);
  expect(master.events.map((e) => e.text).join("\n")).not.toContain("the app is closing");
  expect(master.events.filter((e) => e.kind === "user" && e.text.startsWith("Result from"))).toEqual([]);
  expect(rows()[0]!.data.resume).toMatchObject({ persistent: true, pending: [] });
  all.pop();
});

test("a stored row of an earlier run keeps working: ids are mapped in one place, open agents become interrupted and are saved so", () => {
  expect(presentAgentId("a2", "run-7")).toBe("a7.2");
  expect(presentAgentId("a7.2", "run-9")).toBe("a7.2");
  expect(presentAgentId(null, "run-7")).toBeNull();
  // Rows as the sidecar wrote them before this change: ids a<n>, no run, no createdAt.
  const store = new Store(project); // run-1
  const old = (id: string, parentId: string | null, status: AgentInfo["status"]): AgentInfo => ({
    id,
    parentId,
    role: id === "a1" ? "master" : "checker",
    name: id === "a1" ? "Master" : `Checker #${id.slice(1)}`,
    status,
    account: "me",
    model: "claude-haiku-5-5",
    effort: null,
    cwd: project,
    depth: parentId ? 1 : 0,
    task: "old task",
    now: "thinking",
    sessionId: id === "a3" ? null : `s-${id}`,
    tools: [],
    branch: null,
    nowSince: null,
    roleStale: false,
  });
  store.saveAgent(old("a1", null, "running"));
  store.saveAgent(old("a2", "a1", "done"));
  store.saveAgent(old("a3", "a1", "needs_approval"));
  store.saveEvent({ agentId: "a3", seq: 1, time: "t", kind: "user", text: "first", tool: null, from: "you", blockId: null, callId: null, attachments: [] });
  store.saveEvent({ agentId: "a3", seq: 2, time: "t", kind: "assistant", text: "second", tool: null, from: null, blockId: null, callId: null, attachments: [] });
  store.saveMessage({ seq: 0, time: "t", fromId: null, from: "You", toId: "a1", to: "Master", kind: "you", text: "hi" });
  store.saveMessage({ seq: 1, time: "t", fromId: "a1", from: "Master", toId: "a3", to: "Checker #3", kind: "spawn", text: "go" });
  store.saveWorktree({ branch: "metal/run-1/checker-3", path: join(project, ".metal", "worktrees", "none"), base: "main", agent: "Checker #3", runId: "run-1", agentId: "a3" });
  store.saveTask({ task: { id: 1, title: "t", detail: null, status: "doing", ownerId: "a3", owner: "Checker #3", createdBy: "Master", note: null, createdAt: "x", updatedAt: "x", needs: [], files: [], design: "none", needsDesign: false }, ownerRun: "run-1" });
  store.close();

  const o = makeOrchestrator();
  const snap = o.openProject(project);
  expect(snap.agents.map((a) => [a.id, a.parentId, a.status, a.run, a.createdAt])).toEqual([
    ["a1.1", null, "interrupted", "run-1", null],
    ["a1.2", "a1.1", "done", "run-1", null],
    ["a1.3", "a1.1", "interrupted", "run-1", null],
  ]);
  expect(snap.messages.map((m) => [m.seq, m.fromId, m.toId])).toEqual([[0, null, "a1.1"], [1, "a1.1", "a1.3"]]);
  expect(snap.tasks[0]).toMatchObject({ ownerId: "a1.3" }); // its owner is interrupted, so it keeps it
  expect(o.eventsOf("a1.3").map((e) => [e.agentId, e.seq])).toEqual([["a1.3", 1], ["a1.3", 2]]);
  expect(snap.approvals).toEqual([]);
  expect(snap.questions).toEqual([]);
  // The conversion was saved; the rest of the old rows were not rewritten.
  const saved = rows().filter((r) => r.id.includes("."));
  expect(saved.map((r) => [r.run_id, r.id, r.data.status])).toEqual([["run-1", "a1.1", "interrupted"], ["run-1", "a1.3", "interrupted"]]);
  // Message seq continues after the highest stored one.
  const first = events.length;
  const a = sessions(o).get("a1.3")!;
  o.sendToAgent("a1.3", "again");
  const logged = events.slice(first).find((e) => e.event === "message.logged");
  expect(logged?.event === "message.logged" && logged.message.seq).toBe(2);
  expect(a.info.run).toBe("run-1");
});

test("messages of earlier runs are not presented (the Timeline is the current run's); new ones continue after the highest stored seq", async () => {
  for (let run = 1; run <= 2; run++) {
    const store = new Store(project);
    for (let seq = 0; seq < 2; seq++) store.saveMessage({ seq, time: "t", fromId: null, from: "You", toId: null, to: "Master", kind: "you", text: `run ${run} message ${seq}` });
    store.close();
  }
  const o = makeOrchestrator();
  const snap = o.openProject(project);
  expect(snap.messages).toEqual([]);
  await o.sendToMaster("hello");
  const logged = events.find((e) => e.event === "message.logged");
  expect(logged?.event === "message.logged" && logged.message.seq).toBe(2);
  expect(new Database(join(project, ".metal", "state.db")).query("SELECT run_id, seq FROM messages ORDER BY run_id, seq").all()).toEqual([{ run_id: "run-1", seq: 0 }, { run_id: "run-1", seq: 1 }, { run_id: "run-2", seq: 0 }, { run_id: "run-2", seq: 1 }, { run_id: "run-3", seq: 2 }]); // nothing of the earlier runs is deleted
});

test("resume opens the stored session with the option resume; an agent that never started starts fresh with its task", async () => {
  await runThatQuits();
  const o = makeOrchestrator();
  o.openProject(project);
  const master = sessions(o).get("a1.1")!;
  const c = sessions(o).get("a1.2")!;
  expect(master.info.status).toBe("interrupted");
  expect(master.isOpen).toBe(false);
  expect(master.info.sessionId).toBe("sess-master");
  expect(o.snapshot().accounts[0]!.active).toBe(0); // interrupted agents hold no slot
  // Not allowed while interrupted.
  await expect(o.pauseAgent("a1.2")).rejects.toThrow(/interrupted/);
  await expect(o.interrupt("a1.2")).rejects.toThrow(/interrupted/);

  await o.resumeAgent("a1.2");
  await waitFor("the session of a1.2", () => opened.find((x) => x.id === "a1.2"));
  expect(opened.find((x) => x.id === "a1.2")!.options.resume).toBe("sess-child");
  expect(c.info.status).toBe("running");
  expect(inputs(c)).toEqual(["The app was restarted. A command that was running at that moment was cut off: run it again if you still need its result. Continue where you stopped. Agents you started are still open; their results will arrive as messages."]); // its own child is not closed
  expect(c.events.at(-1)!.seq).toBe(o.eventsOf("a1.2").at(-1)!.seq);

  // Never started: no session id, so it starts like a new agent with its task.
  const never = new AgentSession(o as any, { id: "x", name: "N", role: (o as any).roles.get("checker"), account: { name: "me", configDir: base }, cwd: project, depth: 0, parent: null, task: "t", persistent: false, model: "m" });
  expect((never as any).buildOptions().resume).toBeUndefined();
  (never as any).resumeFrom = "sess-1";
  expect((never as any).buildOptions().resume).toBe("sess-1");
});

test("resuming an agent resumes its interrupted descendants; closed ones stay closed; a message to Master resumes it instead of making a new Master", async () => {
  await runThatQuits();
  const o = makeOrchestrator();
  o.openProject(project);
  const master = sessions(o).get("a1.1")!;
  const info = await o.sendToMaster("carry on");
  expect(info.id).toBe("a1.1"); // the interrupted Master, no new one
  expect([...sessions(o).keys()]).toEqual(["a1.1", "a1.2", "a1.3"]);
  await waitFor("all three sessions", () => opened.length === 3);
  expect(Object.fromEntries(opened.map((x) => [x.id, x.options.resume]))).toEqual({ "a1.1": "sess-master", "a1.2": "sess-child", "a1.3": "sess-grand" });
  // The user's text replaces the first line; the hint is added because children are not closed.
  expect(inputs(master)).toEqual(["The app was restarted. Agents you started are still open; their results will arrive as messages.\n\ncarry on"]);
  expect(inputs(sessions(o).get("a1.3")!)).toEqual(["The app was restarted. A command that was running at that moment was cut off: run it again if you still need its result. Continue where you stopped."]);
  expect([...sessions(o).values()].map((a) => a.info.status)).toEqual(["running", "running", "running"]);
  // The run continues: its ids are not handed out twice, and no run was started.
  const fresh = await child(o, master, "checker", "another");
  expect(fresh.info).toMatchObject({ id: "a1.4", run: "run-1" });
});

test("a result that arrives for an interrupted parent is kept, survives another restart and is delivered when the parent is resumed", async () => {
  await runThatQuits();
  let o = makeOrchestrator();
  o.openProject(project);
  const c = sessions(o).get("a1.3")!; // the grandchild, resumed alone
  await o.resumeAgent("a1.3");
  await waitFor("its session", () => opened.length === 1);
  (c as any).reported = "the sub report"; // it called report_result
  (c as any).settle("done", "the sub report", "finished");
  await c.finished;
  const parent = sessions(o).get("a1.2")!;
  expect(parent.info.status).toBe("interrupted");
  expect(parent.pendingInput()).toEqual(["[Result from Checker #2 (reported)]\nthe sub report"]);
  o.shutdown();
  all.pop();
  opened = [];

  o = makeOrchestrator();
  o.openProject(project);
  const again = sessions(o).get("a1.2")!;
  expect(again.pendingInput()).toEqual(["[Result from Checker #2 (reported)]\nthe sub report"]);
  expect(sessions(o).get("a1.3")!.info.status).toBe("done");
  await o.resumeAgent("a1.2");
  await waitFor("its session", () => opened.find((x) => x.id === "a1.2"));
  expect(opened.find((x) => x.id === "a1.2")!.options.resume).toBe("sess-child");
  // Its child is closed now, so there is no hint about open agents; the kept result follows the first line.
  expect(inputs(again)).toEqual(["The app was restarted. A command that was running at that moment was cut off: run it again if you still need its result. Continue where you stopped.\n\n[Result from Checker #2 (reported)]\nthe sub report"]);
  expect(again.pendingInput()).toEqual([]);
});

test("stopping an interrupted agent stops it and what it started; events of an earlier run are read from the store", async () => {
  await runThatQuits();
  const o = makeOrchestrator();
  o.openProject(project);
  o.stop("a1.2");
  expect(["a1.2", "a1.3"].map((id) => sessions(o).get(id)!.info.status)).toEqual(["stopped", "stopped"]);
  expect(sessions(o).get("a1.1")!.info.status).toBe("interrupted");
  const events2 = o.eventsOf("a1.2");
  expect(events2.map((e) => e.text)).toContain("stopped by the user");
  expect(events2.map((e) => e.seq)).toEqual(events2.map((_, i) => i + 1));
  expect(events2.some((e) => e.text === "interrupted when the app closed")).toBe(true);
});

test("an interrupted agent's worktree and branch are kept by the start-up reconcile; a stopped one's clean worktree goes", async () => {
  const g = async (...args: string[]) => {
    const r = await git(project, ["-c", "user.name=T", "-c", "user.email=t@example.com", ...args]);
    if (r.code !== 0) throw new Error(r.stderr);
  };
  await g("init", "-b", "main");
  writeFileSync(join(project, "a.txt"), "one\n");
  await g("add", "a.txt");
  await g("commit", "-m", "first");
  let o = makeOrchestrator();
  o.openProject(project);
  await o.ready();
  await o.sendToMaster("hello");
  const master = sessions(o).get("a1.1")!;
  const dev = await child(o, master, "dev", "change it");
  await waitFor("the worktree", () => dev.info.branch);
  const branch = dev.info.branch!;
  const path = dev.info.cwd;
  expect(existsSync(path)).toBe(true);
  o.shutdown();
  all.pop();

  o = makeOrchestrator();
  o.openProject(project);
  await o.ready();
  expect(existsSync(path)).toBe(true); // a clean, empty worktree would have been removed
  expect(o.snapshot().worktrees).toMatchObject([{ branch, agentId: dev.info.id, state: "active" }]);
  expect(sessions(o).get(dev.info.id)!.info).toMatchObject({ status: "interrupted", branch, cwd: path });
  o.stop(dev.info.id);
  await sessions(o).get(dev.info.id)!.finished;
  expect(existsSync(path)).toBe(false);
});

/** A project repo, a Master and a dev with a worktree and a session; the app quits (dev interrupted) or not. */
async function devWithWorktree(quit: boolean) {
  const g = async (...args: string[]) => {
    const r = await git(project, ["-c", "user.name=T", "-c", "user.email=t@example.com", ...args]);
    if (r.code !== 0) throw new Error(r.stderr);
  };
  await g("init", "-b", "main");
  writeFileSync(join(project, "a.txt"), "one\n");
  await g("add", "a.txt");
  await g("commit", "-m", "first");
  let o = makeOrchestrator();
  o.openProject(project);
  await o.ready();
  await o.sendToMaster("hello");
  const master = sessions(o).get("a1.1")!;
  const dev = await child(o, master, "dev", "change it");
  await waitFor("the worktree", () => dev.info.branch);
  await waitFor("its session", () => dev.wasOpened);
  initSession(dev, "sess-dev");
  const { branch, cwd } = dev.info;
  if (quit) {
    o.shutdown();
    all.pop();
    o = makeOrchestrator();
    o.openProject(project);
    await o.ready();
  }
  opened = [];
  return { g, o, dev: sessions(o).get(dev.info.id)!, branch: branch!, path: cwd };
}

test("an interrupted agent whose worktree folder was removed gets it again when it is resumed, and is told", async () => {
  const { o, dev, path } = await devWithWorktree(true);
  rmSync(path, { recursive: true, force: true });
  await o.resumeAgent(dev.info.id);
  await waitFor("the session of dev", () => opened.find((x) => x.id === dev.info.id));
  expect(existsSync(path)).toBe(true);
  expect(opened.find((x) => x.id === dev.info.id)!.options.cwd).toBe(path);
  expect(inputs(dev).join("\n")).toContain("Your worktree folder had been removed; it is back");
});

test("an interrupted agent whose folder and branch are both gone cannot be resumed: it stops and no session opens", async () => {
  const { g, o, dev, branch, path } = await devWithWorktree(true);
  rmSync(path, { recursive: true, force: true });
  await g("worktree", "prune");
  await g("branch", "-D", branch);
  await o.resumeAgent(dev.info.id);
  await waitFor("the stop", () => dev.info.status === "stopped");
  expect(o.eventsOf(dev.info.id).map((e) => e.text).join("\n")).toContain("cannot be resumed");
  expect(opened.find((x) => x.id === dev.info.id)).toBeUndefined();
});

test("a paused agent whose worktree folder was removed gets it again when it is resumed", async () => {
  const { o, dev, path } = await devWithWorktree(false);
  (dev as any).turnOpen = false; // the fake session never ends a turn
  await o.pauseAgent(dev.info.id);
  expect(dev.info.status).toBe("paused");
  rmSync(path, { recursive: true, force: true });
  await o.resumeAgent(dev.info.id);
  expect(existsSync(path)).toBe(true);
  expect(dev.info.status).not.toBe("paused");
});

test("an agent whose folder is already gone closes without the slow-close warning and says so in its result", async () => {
  const { o, dev, path } = await devWithWorktree(false);
  (o as any).opts.worktrees = { closeNoteMs: 40 };
  rmSync(path, { recursive: true, force: true });
  const note = await (o as any).worktreeClosing(dev);
  expect(note).toContain("is gone; the branch is kept");
  await Bun.sleep(80);
  expect(events.some((e) => e.event === "log" && e.message.includes("took longer than"))).toBe(false);
});

test("the fixture of an interrupted agent parses, and the old shapes still do", () => {
  const read = (f: string) => JSON.parse(readFileSync(resolve(import.meta.dir, "..", "..", "fixtures", "protocol", f), "utf8"));
  const e = EventSchema.parse(read("event.agent_updated.interrupted.json"));
  if (e.event !== "agent.updated") throw new Error("wrong event");
  expect(e.agent).toMatchObject({ id: "a7.2", parentId: "a7.1", status: "interrupted", run: "run-7" });
  expect(e.agent.createdAt).toBeTruthy();
  expect(AgentInfo.parse(read("event.agent_updated.json").agent).run).toBeUndefined();
  expect(Request.parse(read("request.agent_resume.json")).method).toBe("agent.resume");
});

test("a new agent's number continues after the highest of its role in the run it joins, over two restarts; ids never repeat", async () => {
  await runThatQuits(); // Master a1.1, Checker #1 (a1.2), Checker #2 (a1.3)
  const o = makeOrchestrator();
  o.openProject(project);
  const names = (x: Orchestrator) => [...sessions(x).values()].map((a) => `${a.info.id} ${a.info.name}`);
  expect(names(o)).toEqual(["a1.1 Master", "a1.2 Checker #1", "a1.3 Checker #2"]);
  const master = sessions(o).get("a1.1")!;
  // A finished agent counts too.
  o.stop("a1.2"); // and a1.3 with it
  expect(sessions(o).get("a1.2")!.info.status).toBe("stopped");
  const fresh = await child(o, master, "checker", "another");
  expect(fresh.info).toMatchObject({ id: "a1.4", name: "Checker #3", run: "run-1" }); // the run continues: the next id and number of the run
  // Another role has its own count.
  expect((await child(o, master, "dev", "work")).info.name).toBe("Dev #1");
  o.shutdown();
  all.pop();

  const o3 = makeOrchestrator();
  o3.openProject(project);
  const master3 = sessions(o3).get("a1.1")!;
  const again = await child(o3, master3, "checker", "and again");
  expect(again.info).toMatchObject({ id: "a1.6", name: "Checker #4", run: "run-1" });
  expect((await child(o3, sessions(o3).get("a1.4")!, "checker", "deeper")).info.name).toBe("Checker #5"); // same tree, a child of an agent made after the first restart
  const ids = [...sessions(o3).keys()];
  expect(new Set(ids).size).toBe(ids.length);
  const stored = rows().map((r) => `${r.run_id}/${r.data.id}`);
  expect(new Set(stored).size).toBe(stored.length);
});
