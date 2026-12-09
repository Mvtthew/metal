import { beforeEach, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { Store, type WorktreeRow } from "../src/store";
import { WorktreeManager, git, type WorktreeStore } from "../src/worktree";
import { approvalHash, isApproved, readSetupCommand, runSetupCommand, untrackedTop } from "../src/worktree-setup";
import { LOW_DISK_BYTES } from "../src/disk";
import { Event, Request, Snapshot } from "../src/protocol";
import { ROLE, inputs, sdk, sessions, until, useChat } from "./chat-harness";

// A1: a worktree nobody works in that is clean and whose HEAD is safe elsewhere loses its folder (branch and row kept, `removed`).
// A2: the project's `[worktree] setup` command runs in new and restored worktrees once the user approved exactly that command.

const chat = useChat();

async function g(cwd: string, ...args: string[]) {
  const r = await git(cwd, ["-c", "user.name=Test", "-c", "user.email=test@example.com", ...args]);
  if (r.code !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr}`);
  return r.stdout;
}

/** The project is a git repository with a bare remote called origin that already has main. */
async function repoWithRemote() {
  await g(chat.project, "init", "-b", "main");
  writeFileSync(join(chat.project, ".gitignore"), ".metal/\n");
  writeFileSync(join(chat.project, "a.txt"), "one\n");
  await g(chat.project, "add", ".");
  await g(chat.project, "commit", "-m", "start");
  const remote = join(chat.base, "remote.git");
  await g(chat.base, "init", "--bare", "-b", "main", remote);
  await g(chat.project, "remote", "add", "origin", remote);
  await g(chat.project, "push", "origin", "main");
}

beforeEach(() => {
  const roles = join(chat.project, ".metal", "roles");
  writeFileSync(join(roles, "master.md"), ROLE("master", "can_spawn: [worker, dev, rev]\n", "spawn_agent, report_result, reply"));
  writeFileSync(join(roles, "dev.md"), ROLE("dev", "isolation: worktree\n"));
  writeFileSync(join(roles, "rev.md"), ROLE("rev"));
});

type Opts = ConstructorParameters<typeof Orchestrator>[1];

function make(opts: Opts = {}): Orchestrator {
  const o = new Orchestrator((e) => chat.events.push(e), {
    watch: { worktreePollMs: 50, notesDebounceMs: 30 },
    worktrees: { idleInspectMs: 0 },
    disk: { size: async () => null },
    setup: { configRoot: join(chat.base, "config") },
    probe: async (_a, state) => {
      state.ok = true;
      state.checked = true;
    },
    ...opts,
  });
  chat.orchestrators.push(o);
  return o;
}

async function withMaster(opts: Opts = {}) {
  const o = make(opts);
  o.openProject(chat.project);
  await o.sendToMaster("hello");
  const master = sessions(o).get(o.snapshot().agents[0]!.id)!;
  sdk.init(master, "sess-1");
  sdk.result(master);
  return { o, master };
}

async function startDev(o: Orchestrator, master: AgentSession): Promise<AgentSession> {
  const d = (await o.spawnChild(master, "dev", "build it")) as AgentSession;
  await until("its worktree", () => d.wasOpened);
  sdk.init(d, `sess-${d.info.id}`);
  return d;
}

async function commitIn(d: AgentSession, file = "built.txt", text = "a\nb\nc\n") {
  writeFileSync(join(d.info.cwd, file), text);
  await g(d.info.cwd, "add", file);
  await g(d.info.cwd, "commit", "-m", `add ${file}`);
}

async function finish(d: AgentSession, text = "built") {
  d.reportResult(text);
  sdk.result(d);
  await d.finished;
}

const rowOf = (o: Orchestrator, branch: string): WorktreeRow | undefined => (o as any).worktrees.get(branch);
const stateOf = (o: Orchestrator, branch: string) => o.snapshot().worktrees.find((w) => w.branch === branch)?.state;

// ---- A1 at the manager level ---------------------------------------------------------------------------------------

function manager(project: string, rows: Map<string, WorktreeRow>, extra: Record<string, unknown> = {}) {
  const store: WorktreeStore = { save: (r) => void rows.set(r.branch, r), delete: (b) => void rows.delete(b), load: () => [...rows.values()] };
  return new WorktreeManager(project, { runId: "run-1", store, inUse: () => false, idleInspectMs: 0, ...extra });
}

test("cleanup removes the folder of a clean worktree whose commits are pushed, keeps the branch and marks the row; unpushed or dirty ones stay", async () => {
  await repoWithRemote();
  const rows = new Map<string, WorktreeRow>();
  const mgr = manager(chat.project, rows);
  const pushed = await mgr.create("dev", { id: "a1", name: "Dev #1" });
  const unpushed = await mgr.create("dev", { id: "a2", name: "Dev #2" });
  const dirty = await mgr.create("dev", { id: "a3", name: "Dev #3" });
  for (const row of [pushed, unpushed, dirty]) {
    writeFileSync(join(row.path, "x.txt"), `${row.branch}\n`); // each commit differs
    await g(row.path, "add", "x.txt");
    await g(row.path, "commit", "-m", row.branch);
  }
  await g(pushed.path, "push", "origin", pushed.branch);
  await g(dirty.path, "push", "origin", dirty.branch);
  writeFileSync(join(dirty.path, "wip.txt"), "wip\n");

  expect(await mgr.cleanup(unpushed.branch)).toBeNull();
  expect(await mgr.cleanup(dirty.branch)).toBeNull();
  const head = (await g(pushed.path, "rev-parse", "HEAD")).trim();
  expect(await mgr.cleanup(pushed.branch)).toBe("removed");
  expect(existsSync(pushed.path)).toBe(false);
  expect((await g(chat.project, "branch", "--list", pushed.branch)).trim()).toContain(pushed.branch);
  expect(rows.get(pushed.branch)).toMatchObject({ headSha: head });
  expect(rows.get(pushed.branch)!.removedAt).toBeGreaterThan(0);
  expect(existsSync(unpushed.path) && existsSync(dirty.path)).toBe(true);

  const listed = await mgr.list();
  expect(listed.find((w) => w.branch === pushed.branch)).toMatchObject({ state: "removed", ahead: 1, dirty: false, headSha: head });
  expect(listed.find((w) => w.branch === unpushed.branch)?.state).toBe("unmerged");
  expect(listed.find((w) => w.branch === dirty.branch)?.state).toBe("dirty");
});

test("a branch that is in the base, or that only a remote-tracking base has, counts as safe", async () => {
  await repoWithRemote();
  const rows = new Map<string, WorktreeRow>();
  const mgr = manager(chat.project, rows);
  const row = await mgr.create("dev", { id: "a1", name: "Dev #1" });
  writeFileSync(join(row.path, "x.txt"), "x\n");
  await g(row.path, "add", "x.txt");
  await g(row.path, "commit", "-m", "x");
  expect(await mgr.cleanup(row.branch)).toBeNull(); // not in main, not pushed
  // Pushed as main: the remote-tracking base has it, the local base does not.
  await g(row.path, "push", "origin", `${row.branch}:main`);
  await g(chat.project, "fetch", "origin");
  expect(await mgr.cleanup(row.branch)).toBe("removed");
});

test("a worktree that becomes removable later (pushed, merged) is removed by the next look; one an agent works in never is", async () => {
  await repoWithRemote();
  const rows = new Map<string, WorktreeRow>();
  const open = new Set<string>();
  const mgr = manager(chat.project, rows, { inUse: (b: string) => open.has(b) });
  const row = await mgr.create("dev", { id: "a1", name: "Dev #1" });
  writeFileSync(join(row.path, "x.txt"), "x\n");
  await g(row.path, "add", "x.txt");
  await g(row.path, "commit", "-m", "x");
  expect((await mgr.list())[0]).toMatchObject({ state: "unmerged" });
  await g(row.path, "push", "origin", row.branch);
  open.add(row.branch);
  expect((await mgr.list())[0]).toMatchObject({ state: "active" });
  expect(existsSync(row.path)).toBe(true);
  open.delete(row.branch);
  expect((await mgr.list())[0]).toMatchObject({ state: "removed" });
  expect(existsSync(row.path)).toBe(false);
  // Listing again reads nothing from git for it and keeps it.
  expect((await mgr.list())[0]).toMatchObject({ state: "removed", ahead: 1 });
});

test("restore makes the folder of a removed worktree again at the same path; a branch deleted meanwhile is made again from head_sha", async () => {
  await repoWithRemote();
  const rows = new Map<string, WorktreeRow>();
  const mgr = manager(chat.project, rows);
  const row = await mgr.create("dev", { id: "a1", name: "Dev #1" });
  writeFileSync(join(row.path, "x.txt"), "x\n");
  await g(row.path, "add", "x.txt");
  await g(row.path, "commit", "-m", "x");
  await g(row.path, "push", "origin", row.branch);
  expect(await mgr.cleanup(row.branch)).toBe("removed");
  const back = await mgr.restore(row.branch, { path: row.path, agentId: "a1", agent: "Dev #1", run: "run-1" });
  expect(back).toMatchObject({ restored: true, wasMarked: true, path: row.path });
  expect(readFileSync(join(row.path, "x.txt"), "utf8")).toBe("x\n");
  expect(rows.get(row.branch)).toMatchObject({ removedAt: null, headSha: null });

  expect(await mgr.cleanup(row.branch)).toBe("removed");
  await g(chat.project, "branch", "-D", row.branch); // the user deleted the branch after pushing it
  const again = await mgr.restore(row.branch, { path: row.path, agentId: "a1", agent: "Dev #1", run: "run-1" });
  expect(again.restored).toBe(true);
  expect(readFileSync(join(row.path, "x.txt"), "utf8")).toBe("x\n");
  expect((await g(row.path, "symbolic-ref", "--short", "HEAD")).trim()).toBe(row.branch);
});

test("paths the setup command created never make a worktree dirty; other untracked files still do", async () => {
  await repoWithRemote();
  const rows = new Map<string, WorktreeRow>();
  const mgr = manager(chat.project, rows);
  const row = await mgr.create("dev", { id: "a1", name: "Dev #1" });
  mkdirSync(join(row.path, "deps", "lib"), { recursive: true });
  writeFileSync(join(row.path, "deps", "lib", "m.js"), "x\n");
  writeFileSync(join(row.path, "setup.log"), "x\n");
  expect((await mgr.inspect(row.branch)).dirty).toBe(true);
  mgr.addSetupPaths(row.branch, ["deps/", "setup.log"]);
  expect((await mgr.inspect(row.branch)).dirty).toBe(false);
  writeFileSync(join(row.path, "mine.txt"), "x\n");
  expect((await mgr.inspect(row.branch)).dirty).toBe(true);
  rmSync(join(row.path, "mine.txt"));
  // Clean now, so it is removed (git needs --force for the untracked setup output; nothing of the agent is lost).
  expect(await mgr.cleanup(row.branch)).toBe("deleted");
  expect(existsSync(row.path)).toBe(false);
});

test("folder sizes are measured in the background at most every 5 minutes, and again after invalidateSize", async () => {
  await repoWithRemote();
  const rows = new Map<string, WorktreeRow>();
  let now = 1_000_000;
  const calls: string[] = [];
  let onSize = 0;
  const mgr = manager(chat.project, rows, {
    clock: () => now,
    size: async (p: string) => (calls.push(p), 5 * 1024 * 1024),
    onSize: () => void (onSize += 1),
  });
  const row = await mgr.create("dev", { id: "a1", name: "Dev #1" });
  writeFileSync(join(row.path, "w.txt"), "x\n"); // dirty, so it stays listed
  expect((await mgr.list())[0]!.sizeBytes).toBeUndefined(); // not measured yet
  await until("the first size", () => onSize === 1);
  expect((await mgr.list())[0]!.sizeBytes).toBe(5 * 1024 * 1024);
  now += 4 * 60_000;
  await mgr.list();
  expect(calls).toHaveLength(1);
  now += 2 * 60_000;
  await mgr.list();
  await until("the second size", () => calls.length === 2);
  mgr.invalidateSize(row.branch);
  await mgr.list();
  await until("the third size", () => calls.length === 3);
});

// ---- A1 in the orchestrator ----------------------------------------------------------------------------------------

test("when its last agent closes, a clean pushed worktree loses its folder; the result is delivered with a note, the row stays and the lines figure keeps its value; reopening brings the folder back", async () => {
  await repoWithRemote();
  const { o, master } = await withMaster();
  const d = await startDev(o, master);
  const { cwd, branch } = d.info;
  await commitIn(d);
  await g(cwd, "push", "origin", branch!);
  await finish(d);
  await until("the folder is removed", () => !existsSync(cwd));
  await until("the list says so", () => stateOf(o, branch!) === "removed" && o.snapshot().worktrees[0]!.added === 3);
  expect(o.snapshot().worktrees[0]).toMatchObject({ state: "removed", added: 3, files: 1, headSha: expect.stringMatching(/^[0-9a-f]{40}$/) });
  expect(o.snapshot().worktrees[0]!.stale).toBeUndefined();
  expect(o.snapshot().lines!.run).toMatchObject({ added: 3, stale: false });
  const stored = new Store(chat.project);
  const saved = stored.loadWorktrees()[0]!;
  stored.close();
  expect(saved).toMatchObject({ branch, removedAt: expect.any(Number), headSha: expect.any(String) });
  // The result reached Master, with the note about the folder.
  await until("Master got the result", () => inputs(master).some((m) => String(m).includes("[Result from Dev #1")));
  expect(inputs(master).map(String).join("\n")).toContain("The folder was removed to save disk space; the branch is kept");

  sdk.result(master);
  await o.messageChild(master, "Dev #1", "one more change");
  expect(existsSync(cwd)).toBe(true);
  expect((await g(cwd, "symbolic-ref", "--short", "HEAD")).trim()).toBe(branch!);
  expect(readFileSync(join(cwd, "built.txt"), "utf8")).toBe("a\nb\nc\n");
  const first = String(await until("the opening message", () => inputs(d)[0] as string | undefined));
  expect(first).toContain("Your worktree folder had been removed; it is back at the same path");
  await until("the list shows it in use", () => stateOf(o, branch!) === "active");
  expect(rowOf(o, branch!)!.removedAt).toBeNull();
  expect(o.snapshot().lines!.run).toMatchObject({ added: 3, stale: false });
  // Work after the reopen is counted again.
  writeFileSync(join(cwd, "more.txt"), "1\n2\n");
  await o.worktreesRefresh();
  await until("the new lines are counted", () => o.snapshot().lines!.run.added === 5);
});

test("an agent that shares the worktree keeps it open; the folder goes when the last one closes, and a sharer can reopen it", async () => {
  await repoWithRemote();
  const { o, master } = await withMaster();
  const d = await startDev(o, master);
  const { cwd, branch } = d.info;
  await commitIn(d);
  await g(cwd, "push", "origin", branch!);
  const rev = (await o.spawnChild(master, "rev", "review it", d.info.id)) as AgentSession;
  sdk.init(rev, "sess-rev");
  expect(rev.info.cwd).toBe(cwd);
  await finish(d);
  await o.worktreesRefresh(); // a look at every worktree: the reviewer is still in this one
  expect(existsSync(cwd)).toBe(true); // the reviewer is still in it
  expect(stateOf(o, branch!)).toBe("active");
  await finish(rev, "looks fine");
  await until("the folder is removed", () => !existsSync(cwd));
  await until("the list says so", () => stateOf(o, branch!) === "removed");
  sdk.result(master);
  await o.messageChild(master, "Rev #1", "look again");
  expect(existsSync(cwd)).toBe(true);
  expect(rev.info.cwd).toBe(cwd);
  await until("the list shows it in use", () => stateOf(o, branch!) === "active");
  expect(String(await until("the opening message", () => inputs(rev)[0] as string | undefined))).toContain("it is back at the same path");
});

test("in_worktree_of a removed worktree makes the folder again for the new agent", async () => {
  await repoWithRemote();
  const { o, master } = await withMaster();
  const d = await startDev(o, master);
  const { cwd, branch } = d.info;
  await commitIn(d);
  await g(cwd, "push", "origin", branch!);
  await finish(d);
  await until("the folder is removed", () => !existsSync(cwd));
  const rev = (await o.spawnChild(master, "rev", "review it", d.info.id)) as AgentSession;
  expect(rev.info).toMatchObject({ cwd, branch });
  expect(existsSync(join(cwd, "built.txt"))).toBe(true);
  await until("the list shows it in use", () => stateOf(o, branch!) === "active");
});

test("reconcile on the refresh command: a folder deleted by hand is marked removed when the branch exists; a worktree whose branch is gone too is dropped", async () => {
  await repoWithRemote();
  const { o, master } = await withMaster();
  const d = await startDev(o, master);
  const { cwd, branch } = d.info;
  await commitIn(d);
  await finish(d); // unpushed: stays
  await until("listed", () => stateOf(o, branch!) === "unmerged");
  rmSync(cwd, { recursive: true, force: true });
  await o.worktreesRefresh();
  expect(stateOf(o, branch!)).toBe("removed");
  expect(rowOf(o, branch!)!.headSha).toBe((await g(chat.project, "rev-parse", branch!)).trim());
  await g(chat.project, "branch", "-D", branch!);
  rowOf(o, branch!)!.headSha = null;
  await o.worktreesRefresh();
  expect(o.snapshot().worktrees).toEqual([]);
  expect(rowOf(o, branch!)).toBeUndefined();
});

test("an old database opens: the worktrees table gets removed_at, head_sha and setup_paths", () => {
  const dir = mkdtempSync(join(tmpdir(), "metal-old-"));
  try {
    mkdirSync(join(dir, ".metal"), { recursive: true });
    const { Database } = require("bun:sqlite") as typeof import("bun:sqlite");
    const db = new Database(join(dir, ".metal", "state.db"));
    db.exec("CREATE TABLE worktrees (branch TEXT PRIMARY KEY, path TEXT NOT NULL, base TEXT NOT NULL, agent TEXT NOT NULL, run_id TEXT NOT NULL, agent_id TEXT NOT NULL, fork_sha TEXT)");
    db.query("INSERT INTO worktrees VALUES ('b', '/p', 'main', 'Dev #1', 'run-1', 'a1', 'abc')").run();
    db.close();
    const store = new Store(dir);
    expect(store.loadWorktrees()).toEqual([{ branch: "b", path: "/p", base: "main", agent: "Dev #1", runId: "run-1", agentId: expect.any(String), forkSha: "abc" }]);
    store.saveWorktree({ branch: "b", path: "/p", base: "main", agent: "Dev #1", runId: "run-1", agentId: "a1", forkSha: "abc", removedAt: 5, headSha: "def", setupPaths: ["deps/"] });
    expect(store.loadWorktrees()[0]).toMatchObject({ removedAt: 5, headSha: "def", setupPaths: ["deps/"] });
    store.close();
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// ---- low disk ------------------------------------------------------------------------------------------------------

test("below the threshold a start that needs a new worktree waits, queued with its reason, and an event warns; one that reuses a folder or needs none starts; it starts when space is back", async () => {
  await repoWithRemote();
  let free = 500 * 1024 * 1024;
  const { o, master } = await withMaster({ disk: { size: async () => null, free: () => free, pollMs: 40 } });
  expect(o.snapshot().disk).toMatchObject({ low: true, freeBytes: 500 * 1024 * 1024, thresholdBytes: LOW_DISK_BYTES });
  const d = (await o.spawnChild(master, "dev", "build it")) as AgentSession;
  expect(d.info.status).toBe("queued");
  expect(d.info.now).toContain("low disk space");
  expect(d.info.now).toContain("500 MB");
  expect(existsSync(join(chat.project, ".metal", "worktrees"))).toBe(false);
  const low = chat.events.filter((e) => e.event === "disk.updated");
  expect(low.at(-1)).toMatchObject({ disk: { low: true, freeBytes: 500 * 1024 * 1024, worktreesBytes: 0 } });
  // A start that works in the shared folder is not held.
  const w = (await o.spawnChild(master, "worker", "look")) as AgentSession;
  expect(w.info.status).not.toBe("queued");
  expect(d.info.status).toBe("queued");

  free = 3 * 1024 ** 3;
  await until("the dev starts", () => d.wasOpened);
  expect(d.info.branch).toMatch(/^metal\//);
  expect(chat.events.filter((e) => e.event === "disk.updated").at(-1)).toMatchObject({ disk: { low: false } });
});

test("the reopen of an agent whose folder must be made again is refused while the disk is low", async () => {
  await repoWithRemote();
  let free = 5 * 1024 ** 3;
  const { o, master } = await withMaster({ disk: { size: async () => null, free: () => free, pollMs: 40 } });
  const d = await startDev(o, master);
  await commitIn(d);
  await g(d.info.cwd, "push", "origin", d.info.branch!);
  await finish(d);
  await until("the folder is removed", () => !existsSync(d.info.cwd));
  sdk.result(master);
  free = 100 * 1024 * 1024;
  await expect(o.messageChild(master, "Dev #1", "again")).rejects.toThrow(/not enough disk space/);
  expect(existsSync(d.info.cwd)).toBe(false);
  free = 5 * 1024 ** 3;
  await o.messageChild(master, "Dev #1", "again");
  expect(existsSync(d.info.cwd)).toBe(true);
});

// ---- A2: the setup command -----------------------------------------------------------------------------------------

const setupToml = (command: string) => writeFileSync(join(chat.project, ".metal", "project.toml"), `[worktree]\nsetup = ${JSON.stringify(command)}\n`);
const approve = (o: Orchestrator, command: string) => o.worktreeSetupApprove(command);

test("an unapproved setup command is not run: the worktree is made, the agent is told, the snapshot asks for approval; changing the command needs a new approval", async () => {
  await repoWithRemote();
  setupToml("echo hi > ran.txt");
  const { o, master } = await withMaster();
  expect(o.snapshot().worktreeSetup).toEqual({ command: "echo hi > ran.txt", approved: false, lastResult: null });
  const d = await startDev(o, master);
  expect(existsSync(join(d.info.cwd, "ran.txt"))).toBe(false);
  expect(String(inputs(d)[0])).toContain("Worktree setup was not run: the project's setup command (echo hi > ran.txt) is not approved");

  approve(o, "echo hi > ran.txt");
  expect(o.snapshot().worktreeSetup).toMatchObject({ approved: true });
  expect(chat.events.filter((e) => e.event === "worktree.setup.updated").at(-1)).toMatchObject({ setup: { command: "echo hi > ran.txt", approved: true } });
  // The approval is a hash in the config folder, never the command itself, and it is not in the project.
  const file = readFileSync(join(chat.base, "config", "worktree-setup.json"), "utf8");
  expect(file).toContain(approvalHash(chat.project, "echo hi > ran.txt"));
  expect(file).not.toContain("echo hi");
  expect(existsSync(join(chat.project, ".metal", "worktree-setup.json"))).toBe(false);

  // Not the command shown: refused.
  expect(() => approve(o, "something else")).toThrow(/not the one you were shown/);
  // The user edits the file: the new command is not approved.
  setupToml("echo hi > ran.txt; echo more");
  expect(isApproved(chat.project, readSetupCommand(chat.project)!, join(chat.base, "config"))).toBe(false);
  await o.worktreesRefresh();
  expect(o.snapshot().worktreeSetup).toMatchObject({ command: "echo hi > ran.txt; echo more", approved: false });
  expect(chat.events.filter((e) => e.event === "worktree.setup.updated").at(-1)).toMatchObject({ setup: { approved: false } });
});

test("an approved command runs in the new worktree with its two variables; the agent gets one line; the paths it created are recorded and do not make the tree dirty or count as lines", async () => {
  await repoWithRemote();
  const command = 'echo "$METAL_PROJECT_DIR|$METAL_WORKTREE_DIR" > env.txt; mkdir -p deps/lib; echo x > deps/lib/m.js';
  setupToml(command);
  const { o, master } = await withMaster();
  approve(o, command);
  const d = await startDev(o, master);
  expect(readFileSync(join(d.info.cwd, "env.txt"), "utf8").trim()).toBe(`${chat.project}|${d.info.cwd}`);
  expect(String(inputs(d)[0])).toMatch(/Worktree setup ran \(.*, [\d.]+ s\): your worktree is ready/);
  expect(rowOf(o, d.info.branch!)!.setupPaths!.sort()).toEqual(["deps/", "env.txt"]);
  expect(o.snapshot().worktreeSetup?.lastResult).toMatchObject({ ok: true, exitCode: 0, timedOut: false, branch: d.info.branch });
  // Only the setup output is untracked: not dirty, no lines. The agent's own file is the only change that counts.
  await o.worktreesRefresh();
  expect(o.snapshot().worktrees[0]).toMatchObject({ state: "active", dirty: false, added: 0, files: 0 });
  writeFileSync(join(d.info.cwd, "mine.txt"), "1\n");
  await o.worktreesRefresh();
  await until("the figure", () => o.snapshot().worktrees[0]?.added === 1);
  expect(o.snapshot().worktrees[0]).toMatchObject({ state: "active", dirty: true, added: 1, files: 1 });
  await g(d.info.cwd, "add", "mine.txt");
  await g(d.info.cwd, "commit", "-m", "mine");
  await g(d.info.cwd, "push", "origin", d.info.branch!);
  await finish(d);
  // Clean apart from the setup output, and pushed: the folder is removed (with the setup output in it).
  await until("the folder is removed", () => !existsSync(d.info.cwd));
  await until("the list says so", () => stateOf(o, d.info.branch!) === "removed");
});

test("a restored worktree runs the setup command again", async () => {
  await repoWithRemote();
  const command = "echo run >> runs.txt";
  setupToml(command);
  const { o, master } = await withMaster();
  approve(o, command);
  const d = await startDev(o, master);
  await commitIn(d);
  await g(d.info.cwd, "push", "origin", d.info.branch!);
  await finish(d);
  await until("the folder is removed", () => !existsSync(d.info.cwd));
  sdk.result(master);
  await o.messageChild(master, "Dev #1", "again");
  expect(readFileSync(join(d.info.cwd, "runs.txt"), "utf8")).toBe("run\n"); // a new folder: one run
  expect(String(await until("the opening message", () => inputs(d)[0] as string | undefined))).toMatch(/it is back at the same path.*Worktree setup ran/);
});

test("a failed or timed out setup does not block the agent: it is told, with the last lines of output", async () => {
  await repoWithRemote();
  const failing = "echo one; echo boom >&2; exit 3";
  setupToml(failing);
  const { o, master } = await withMaster({ setup: { configRoot: join(chat.base, "config"), timeoutMs: 400 } });
  approve(o, failing);
  const d = await startDev(o, master);
  expect(d.info.status).toBe("running");
  const text = String(inputs(d)[0]);
  expect(text).toContain("Worktree setup failed with exit 3");
  expect(text).toContain("boom");
  expect(o.snapshot().worktreeSetup?.lastResult).toMatchObject({ ok: false, exitCode: 3, timedOut: false });

  const slow = "echo started; sleep 30";
  setupToml(slow);
  approve(o, slow);
  const t0 = Date.now();
  const e = await startDev(o, master);
  expect(Date.now() - t0).toBeLessThan(10_000);
  expect(String(inputs(e)[0])).toContain("Worktree setup timed out");
  expect(String(inputs(e)[0])).toContain("started");
  expect(o.snapshot().worktreeSetup?.lastResult).toMatchObject({ ok: false, timedOut: true, exitCode: null });
});

test("runSetupCommand keeps only the last 4 kB of output; untrackedTop lists top-level entries", async () => {
  await repoWithRemote();
  const r = await runSetupCommand({ command: "i=0; while [ $i -lt 2000 ]; do echo line-$i-xxxxxxxxxx; i=$((i+1)); done; mkdir -p d; touch d/f f", project: chat.project, worktree: chat.project });
  expect(r.ok).toBe(true);
  expect(r.output.length).toBeLessThanOrEqual(4096);
  expect(r.output.endsWith("line-1999-xxxxxxxxxx")).toBe(true);
  expect([...(await untrackedTop(chat.project))].sort()).toEqual(["d/", "f"]);
  rmSync(join(chat.project, "d"), { recursive: true });
  rmSync(join(chat.project, "f"));
});

test("the 1.4.0 fixtures parse and round trip; older worktree lists and snapshots without the new keys still parse", () => {
  const dir = join(import.meta.dir, "..", "..", "fixtures", "protocol");
  const read = (f: string) => JSON.parse(readFileSync(join(dir, f), "utf8"));
  for (const f of ["event.worktrees_updated.removed.json", "event.disk_updated.json", "event.worktree_setup_updated.json", "event.worktree_setup_updated.failed.json"]) expect(Event.parse(read(f)), f).toEqual(read(f));
  expect(Request.parse(read("request.worktree_setup_approve.json"))).toEqual(read("request.worktree_setup_approve.json"));
  const listed = Event.parse(read("event.worktrees_updated.removed.json"));
  if (listed.event !== "worktrees.updated") throw new Error("wrong event");
  expect(listed.worktrees.map((w) => [w.state, w.sizeBytes ?? null, w.removedAt ?? null])).toEqual([["unmerged", 734003200, null], ["removed", null, "2026-12-09T10:41:07.512+01:00"]]);
  const snap = read("response.snapshot.json").result;
  expect(Snapshot.parse(snap)).toMatchObject({ disk: { low: false }, worktreeSetup: { approved: true } });
  delete snap.disk;
  delete snap.worktreeSetup;
  const old = Snapshot.parse(snap);
  expect(old.disk).toBeUndefined();
  expect(old.worktreeSetup).toBeUndefined();
});
