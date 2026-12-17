import { afterEach, beforeEach, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { branchName, currentBase, git, hasCommit, isJunkPath, numberOf, readStatus, stateOf, WorktreeManager, type WorktreeStore } from "../src/worktree";
import type { WorktreeRow } from "../src/store";

let dir: string;
let project: string;
let open: Set<string>;
let rows: Map<string, WorktreeRow>;
let mgr: WorktreeManager;

const store = (): WorktreeStore => ({
  save: (r) => void rows.set(r.branch, r),
  delete: (b) => void rows.delete(b),
  load: () => [...rows.values()],
});

async function g(cwd: string, ...args: string[]) {
  const r = await git(cwd, ["-c", "user.name=Test", "-c", "user.email=test@example.com", ...args]);
  if (r.code !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr}`);
  return r.stdout;
}

async function commitFile(cwd: string, name: string, text: string, message = `add ${name}`) {
  writeFileSync(join(cwd, name), text);
  await g(cwd, "add", name);
  await g(cwd, "commit", "-m", message);
}

beforeEach(async () => {
  dir = mkdtempSync(join(tmpdir(), "metal-wt-"));
  project = join(dir, "project");
  mkdirSync(project);
  await g(project, "init", "-b", "main");
  // Local identity, so merges made by the code under test need no global git config.
  await g(project, "config", "user.name", "Test");
  await g(project, "config", "user.email", "test@example.com");
  await commitFile(project, "a.txt", "one\n");
  writeFileSync(join(project, ".gitignore"), ".metal/\n");
  await g(project, "add", ".gitignore");
  await g(project, "commit", "-m", "ignore .metal");
  open = new Set();
  rows = new Map();
  // idleInspectMs 0: every list looks again, as these tests change the folders by hand; the 60 s reuse has its own tests below.
  mgr = new WorktreeManager(project, { runId: "run-1", store: store(), inUse: (b) => open.has(b), idleInspectMs: 0 });
});

afterEach(() => rmSync(dir, { recursive: true, force: true }));

test("names", () => {
  expect(numberOf("Developer #3")).toBe(3);
  expect(numberOf("Master")).toBe(1);
  expect(branchName("run-2", "developer", 1)).toBe("metal/run-2/developer-1");
});

test("hasCommit tells a repository with a commit from the rest", async () => {
  expect(await hasCommit(project)).toBe(true);
  const empty = join(dir, "empty");
  mkdirSync(empty);
  expect(await hasCommit(empty)).toBe(false); // not a repository
  await g(empty, "init");
  expect(await hasCommit(empty)).toBe(false); // no commit yet
});

test("create makes the branch and folder from HEAD; base is the checked out branch or the short id", async () => {
  const row = await mgr.create("developer", { id: "a4", name: "Developer #1" });
  expect(row.branch).toBe("metal/run-1/developer-1");
  expect(row.base).toBe("main");
  expect(row.path).toBe(join(project, ".metal", "worktrees", "run-1-developer-1"));
  expect(existsSync(join(row.path, "a.txt"))).toBe(true);
  expect(rows.get(row.branch)).toEqual(row);
  expect((await g(project, "branch", "--list", row.branch)).trim()).toContain(row.branch);

  await g(project, "checkout", "--detach");
  const sha = (await g(project, "rev-parse", "--short", "HEAD")).trim();
  expect(await currentBase(project)).toBe(sha);
  const second = await mgr.create("developer", { id: "a5", name: "Developer #2" });
  expect(second.base).toBe(sha);
});

test("state: active while open, then dirty, unmerged, clean", async () => {
  const row = await mgr.create("developer", { id: "a4", name: "Developer #1" });
  open.add(row.branch);
  let list = await mgr.list();
  expect(list).toEqual([{ branch: row.branch, path: row.path, base: "main", agentId: "a4", agent: "Developer #1", state: "active", ahead: 0, dirty: false, files: 0, added: 0, removed: 0, unmergedCommits: [], forkSha: row.forkSha }]);
  expect(list[0]!.path).toBe(row.path);

  // Commits and an untracked file: still active while the agent is open.
  await commitFile(row.path, "b.txt", "two\n");
  writeFileSync(join(row.path, "scratch.txt"), "x");
  expect(await mgr.inspect(row.branch)).toEqual({ ahead: 1, dirty: true, junk: false });
  expect((await mgr.list())[0]).toMatchObject({ state: "active", ahead: 1, dirty: true });

  open.delete(row.branch);
  expect((await mgr.list())[0]).toMatchObject({ state: "dirty", ahead: 1, dirty: true });
  writeFileSync(join(row.path, "scratch.txt"), ""); // still untracked
  await g(row.path, "add", "scratch.txt");
  await g(row.path, "commit", "-m", "scratch");
  expect((await mgr.list())[0]).toMatchObject({ state: "unmerged", ahead: 2, dirty: false });
  expect(stateOf(false, { ahead: 0, dirty: false })).toBe("clean");

  // An agent of an earlier run: no agent id.
  const later = new WorktreeManager(project, { runId: "run-2", store: store(), inUse: () => false });
  expect((await later.list())[0]).toMatchObject({ agentId: null, agent: "Developer #1" });
});

test("a clean worktree with no commits is removed together with its branch; others are kept", async () => {
  const clean = await mgr.create("developer", { id: "a4", name: "Developer #1" });
  const dirty = await mgr.create("developer", { id: "a5", name: "Developer #2" });
  const ahead = await mgr.create("developer", { id: "a6", name: "Developer #3" });
  writeFileSync(join(dirty.path, "x.txt"), "x");
  await commitFile(ahead.path, "c.txt", "c\n");
  open.add(clean.branch);
  expect(await mgr.cleanup(clean.branch)).toBe(null); // an agent is still in it
  open.clear();
  expect(await mgr.cleanup(clean.branch)).toBe("deleted");
  expect(existsSync(clean.path)).toBe(false);
  expect((await g(project, "branch", "--list", clean.branch)).trim()).toBe("");
  expect(rows.has(clean.branch)).toBe(false);
  expect(await mgr.cleanup(dirty.branch)).toBe(null);
  expect(await mgr.cleanup(ahead.branch)).toBe(null);
  expect(existsSync(dirty.path) && existsSync(ahead.path)).toBe(true);
});

test("merge makes a merge commit, then the worktree is clean and can be removed", async () => {
  const row = await mgr.create("developer", { id: "a4", name: "Developer #1" });
  await commitFile(row.path, "b.txt", "two\n");
  open.add(row.branch);
  await expect(mgr.merge(row.branch)).rejects.toThrow(/still working/);
  open.clear();
  await mgr.merge(row.branch);
  expect(readFileSync(join(project, "b.txt"), "utf8")).toBe("two\n");
  expect((await g(project, "log", "-1", "--format=%p")).trim().split(" ")).toHaveLength(2); // a merge commit
  expect(await mgr.inspect(row.branch)).toEqual({ ahead: 0, dirty: false, junk: false });
  expect(await mgr.cleanup(row.branch)).toBe("deleted");
  expect(existsSync(row.path)).toBe(false);
});

test("merge is refused for uncommitted work, a dirty project and a project that left the base", async () => {
  const row = await mgr.create("developer", { id: "a4", name: "Developer #1" });
  await commitFile(row.path, "b.txt", "two\n");
  writeFileSync(join(row.path, "u.txt"), "u");
  await expect(mgr.merge(row.branch)).rejects.toThrow(/uncommitted changes/);
  await g(row.path, "add", "u.txt");
  await g(row.path, "commit", "-m", "u");
  writeFileSync(join(project, "a.txt"), "changed\n");
  await expect(mgr.merge(row.branch)).rejects.toThrow(/project folder has uncommitted/);
  await g(project, "checkout", "--", "a.txt");
  writeFileSync(join(project, "untracked.txt"), "fine"); // untracked files do not block a merge
  await g(project, "checkout", "-b", "other");
  await expect(mgr.merge(row.branch)).rejects.toThrow(/on other/);
  await g(project, "checkout", "main");
  await mgr.merge(row.branch);
  expect(existsSync(join(project, "u.txt"))).toBe(true);
});

test("a merge conflict is aborted and leaves the project clean", async () => {
  const row = await mgr.create("developer", { id: "a4", name: "Developer #1" });
  await commitFile(row.path, "a.txt", "from the branch\n");
  await commitFile(project, "a.txt", "from main\n", "change a on main");
  const head = (await g(project, "rev-parse", "HEAD")).trim();
  await expect(mgr.merge(row.branch)).rejects.toThrow(/conflicts.*aborted/);
  expect((await g(project, "rev-parse", "HEAD")).trim()).toBe(head);
  expect((await g(project, "status", "--porcelain", "--untracked-files=no")).trim()).toBe("");
  expect(readFileSync(join(project, "a.txt"), "utf8")).toBe("from main\n");
  expect((await git(project, ["rev-parse", "-q", "--verify", "MERGE_HEAD"])).code).not.toBe(0);
  expect((await mgr.list())[0]).toMatchObject({ state: "unmerged" });
});

test("remove is refused while active, and without force when dirty or unmerged", async () => {
  const row = await mgr.create("developer", { id: "a4", name: "Developer #1" });
  open.add(row.branch);
  await expect(mgr.remove(row.branch, true)).rejects.toThrow(/still working/);
  open.clear();
  writeFileSync(join(row.path, "x.txt"), "x");
  await expect(mgr.remove(row.branch, false)).rejects.toThrow(/uncommitted/);
  await g(row.path, "add", "x.txt");
  await g(row.path, "commit", "-m", "x");
  await expect(mgr.remove(row.branch, false)).rejects.toThrow(/not merged/);
  expect(existsSync(row.path)).toBe(true);
  await mgr.remove(row.branch, true);
  expect(existsSync(row.path)).toBe(false);
  expect((await g(project, "branch", "--list", row.branch)).trim()).toBe("");
  expect(rows.size).toBe(0);
  await expect(mgr.remove(row.branch, true)).rejects.toThrow(/no worktree/);
});

test("reconcile marks rows whose folder is gone as removed (the branch is kept) and removes clean leftovers", async () => {
  const gone = await mgr.create("developer", { id: "a4", name: "Developer #1" });
  const keep = await mgr.create("developer", { id: "a5", name: "Developer #2" });
  const leftover = await mgr.create("developer", { id: "a6", name: "Developer #3" });
  await commitFile(keep.path, "k.txt", "k\n");
  await Bun.spawn(["rm", "-rf", gone.path]).exited;
  const next = new WorktreeManager(project, { runId: "run-2", store: store(), inUse: () => false });
  await next.reconcile();
  expect(rows.get(gone.branch)?.removedAt).toBeGreaterThan(0); // the folder is gone but its branch exists: the row stays, marked
  expect(rows.get(gone.branch)?.headSha).toBe((await g(project, "rev-parse", gone.branch)).trim());
  expect(rows.has(leftover.branch)).toBe(false);
  expect(existsSync(leftover.path)).toBe(false);
  expect(rows.has(keep.branch)).toBe(true);
  expect((await next.list()).map((w) => [w.branch, w.state, w.agentId]).sort()).toEqual([[gone.branch, "removed", null], [keep.branch, "unmerged", null]].sort());
  // Once its branch is gone too, nothing is left to restore from: the row is dropped.
  await g(project, "branch", "-D", gone.branch);
  rows.get(gone.branch)!.headSha = null;
  await next.reconcile();
  expect(rows.has(gone.branch)).toBe(false);
});

test("isJunkPath: cache folders anywhere in the path, .pyc files and .DS_Store", () => {
  for (const p of ["__pycache__/", "__pycache__/a.cpython-312.pyc", "pkg/__pycache__/x.txt", ".pytest_cache/v/cache/lastfailed", "a/.mypy_cache/", ".ruff_cache/0.1/x", "m.pyc", "pkg/m.pyc", ".DS_Store", "docs/.DS_Store"]) {
    expect(isJunkPath(p)).toBe(true);
  }
  for (const p of ["a.py", "notes.txt", "pycache/x", "my__pycache__/x", "x.pyc.txt", ".DS_Store.bak", "src/.cache/x", ""]) {
    expect(isJunkPath(p)).toBe(false);
  }
});

test("readStatus: only untracked junk is not dirty", () => {
  const z = (...e: string[]) => e.map((x) => x + "\0").join("");
  expect(readStatus("")).toEqual({ dirty: false, junk: false });
  expect(readStatus(z("?? __pycache__/", "?? pkg/m.pyc", "?? .DS_Store"))).toEqual({ dirty: false, junk: true });
  expect(readStatus(z("?? __pycache__/", "?? notes.txt"))).toEqual({ dirty: true, junk: true });
  expect(readStatus(z(" M a.txt"))).toEqual({ dirty: true, junk: false });
  expect(readStatus(z("M  a.txt", "?? __pycache__/x.pyc"))).toEqual({ dirty: true, junk: true });
  expect(readStatus(z("A  b.txt"))).toEqual({ dirty: true, junk: false });
  // A rename lists the original path as a second entry, which must not be read as a status line.
  expect(readStatus(z("R  new.txt", "old.txt"))).toEqual({ dirty: true, junk: false });
  expect(readStatus(z("?? untracked-dir/"))).toEqual({ dirty: true, junk: false });
});

function addJunk(path: string) {
  mkdirSync(join(path, "pkg", "__pycache__"), { recursive: true });
  writeFileSync(join(path, "pkg", "__pycache__", "m.cpython-312.pyc"), "x");
  mkdirSync(join(path, ".pytest_cache"), { recursive: true });
  writeFileSync(join(path, ".pytest_cache", "README.md"), "x");
  writeFileSync(join(path, ".DS_Store"), "x");
}

test("a worktree with only junk untracked is not dirty, merges and is removed", async () => {
  const row = await mgr.create("developer", { id: "a4", name: "Developer #1" });
  await commitFile(row.path, "b.txt", "two\n");
  addJunk(row.path);
  expect(await mgr.inspect(row.branch)).toEqual({ ahead: 1, dirty: false, junk: true });
  expect((await mgr.list())[0]).toMatchObject({ state: "unmerged", dirty: false });
  await mgr.merge(row.branch);
  expect(readFileSync(join(project, "b.txt"), "utf8")).toBe("two\n");
  expect(await mgr.cleanup(row.branch)).toBe("deleted");
  expect(existsSync(row.path)).toBe(false);
  expect((await g(project, "branch", "--list", row.branch)).trim()).toBe("");
});

test("a junk-only worktree with no commits is removed by cleanup, at open and by remove without force", async () => {
  const a = await mgr.create("developer", { id: "a4", name: "Developer #1" });
  const b = await mgr.create("developer", { id: "a5", name: "Developer #2" });
  const c = await mgr.create("developer", { id: "a6", name: "Developer #3" });
  for (const r of [a, b, c]) addJunk(r.path);
  expect(await mgr.cleanup(a.branch)).toBe("deleted");
  expect(existsSync(a.path)).toBe(false);
  await mgr.remove(b.branch, false);
  expect(existsSync(b.path)).toBe(false);
  const next = new WorktreeManager(project, { runId: "run-2", store: store(), inUse: () => false });
  await next.reconcile();
  expect(existsSync(c.path)).toBe(false);
  expect(rows.size).toBe(0);
});

test("junk plus a real untracked file, or a changed tracked file, is dirty and kept", async () => {
  const real = await mgr.create("developer", { id: "a4", name: "Developer #1" });
  const tracked = await mgr.create("developer", { id: "a5", name: "Developer #2" });
  addJunk(real.path);
  writeFileSync(join(real.path, "new.txt"), "work");
  addJunk(tracked.path);
  writeFileSync(join(tracked.path, "a.txt"), "changed\n");
  expect(await mgr.inspect(real.branch)).toMatchObject({ dirty: true, junk: true });
  expect(await mgr.inspect(tracked.branch)).toMatchObject({ dirty: true, junk: true });
  expect(await mgr.cleanup(real.branch)).toBe(null);
  expect(await mgr.cleanup(tracked.branch)).toBe(null);
  await expect(mgr.remove(real.branch, false)).rejects.toThrow(/uncommitted/);
  await expect(mgr.merge(real.branch)).rejects.toThrow(/uncommitted changes/);
  expect(existsSync(join(real.path, "new.txt"))).toBe(true);
  expect(readFileSync(join(tracked.path, "a.txt"), "utf8")).toBe("changed\n");
  const next = new WorktreeManager(project, { runId: "run-2", store: store(), inUse: () => false });
  await next.reconcile();
  expect(existsSync(real.path) && existsSync(tracked.path)).toBe(true);
});

test("a junk-only worktree with unmerged commits is not removed without force", async () => {
  const row = await mgr.create("developer", { id: "a4", name: "Developer #1" });
  await commitFile(row.path, "b.txt", "two\n");
  addJunk(row.path);
  expect(await mgr.cleanup(row.branch)).toBe(null);
  await expect(mgr.remove(row.branch, false)).rejects.toThrow(/not merged/);
  expect(existsSync(row.path)).toBe(true);
});

// ---- the look at a worktree with no open agent is reused for 60 s ---------------------------------------

/** A manager with a clock the test moves, and counters for what it measured. */
function reusing(extra: { measure?: (row: WorktreeRow, i: { ahead: number; dirty: boolean }) => Promise<null | { files: number; added: number; removed: number }> } = {}) {
  const clock = { now: 1_000_000 };
  const measured: string[] = [];
  const m = new WorktreeManager(project, {
    runId: "run-1",
    store: store(),
    inUse: (b) => open.has(b),
    clock: () => clock.now,
    measure: async (row, i) => {
      measured.push(row.branch);
      return (await extra.measure?.(row, i)) ?? { files: 1, added: i.ahead, removed: 0 };
    },
  });
  return { m, clock, measured };
}

test("a worktree with no open agent is looked at in full at most every 60 s; its last look, with the figure, is reused in between", async () => {
  const { m, clock, measured } = reusing();
  const row = await m.create("developer", { id: "a1", name: "Developer #1" });
  await commitFile(row.path, "b.txt", "two\n");
  expect((await m.list())[0]).toMatchObject({ state: "unmerged", ahead: 1, dirty: false, added: 1 });
  expect(measured).toHaveLength(1);

  // Changed by hand 30 s later: not seen yet, and nothing is measured again.
  await commitFile(row.path, "c.txt", "three\n");
  clock.now += 30_000;
  expect((await m.list())[0]).toMatchObject({ ahead: 1, added: 1, unmergedCommits: [{ subject: "add b.txt" }] });
  expect(measured).toHaveLength(1);

  // 60 s after the look: a new one.
  clock.now += 30_000;
  expect((await m.list())[0]).toMatchObject({ ahead: 2, added: 2 });
  expect(measured).toHaveLength(2);
});

test("a worktree an agent works in is looked at in full every time, and a fresh look follows the agent's close", async () => {
  const { m, measured } = reusing();
  const row = await m.create("developer", { id: "a1", name: "Developer #1" });
  open.add(row.branch);
  expect((await m.list())[0]).toMatchObject({ state: "active", ahead: 0 });
  await commitFile(row.path, "b.txt", "two\n");
  expect((await m.list())[0]).toMatchObject({ state: "active", ahead: 1 });
  await commitFile(row.path, "c.txt", "three\n");
  open.delete(row.branch); // the agent closes: what it did last is seen at once, not the look made while it worked
  expect((await m.list())[0]).toMatchObject({ state: "unmerged", ahead: 2 });
  expect(measured).toHaveLength(3);
});

test("a merge, a remove, a cleanup and invalidate force a fresh look", async () => {
  const { m, measured } = reusing();
  const a = await m.create("developer", { id: "a1", name: "Developer #1" });
  const b = await m.create("developer", { id: "a2", name: "Developer #2" });
  await commitFile(a.path, "a1.txt", "x\n");
  await commitFile(b.path, "b1.txt", "y\n");
  expect(await m.list()).toHaveLength(2);
  expect(measured).toHaveLength(2);
  // Another commit by hand is not seen...
  await commitFile(b.path, "b2.txt", "z\n");
  expect((await m.list()).find((w) => w.branch === b.branch)).toMatchObject({ ahead: 1 });
  // ...until a write asks for a new look at everything (the base moved, so every count may differ).
  await m.merge(a.branch);
  const after = await m.list();
  expect(after.find((w) => w.branch === b.branch)).toMatchObject({ ahead: 2 });
  // invalidate(branch) drops one look only.
  await commitFile(b.path, "b3.txt", "w\n");
  m.invalidate(a.branch);
  expect((await m.list()).find((w) => w.branch === b.branch)).toMatchObject({ ahead: 2 });
  m.invalidate();
  expect((await m.list()).find((w) => w.branch === b.branch)).toMatchObject({ ahead: 3 });
  // remove forces a look at that worktree: the list no longer has it.
  await m.remove(b.branch, true);
  expect((await m.list()).map((w) => w.branch)).not.toContain(b.branch);
  void measured;
});

test("the lines are measured outside the git queue: a slow measure does not hold up a git write", async () => {
  let release: () => void = () => {};
  const gate = new Promise<void>((r) => (release = r));
  const { m } = reusing({ measure: async () => (await gate, null) });
  const row = await m.create("developer", { id: "a1", name: "Developer #1" });
  await commitFile(row.path, "b.txt", "two\n");
  const listing = m.list();
  await Bun.sleep(100); // the look is done, the measure waits for the gate
  const merged = await Promise.race([m.merge(row.branch).then(() => "merged"), Bun.sleep(3000).then(() => "held up")]);
  expect(merged).toBe("merged");
  release();
  await listing;
});

// ---- restore: the worktree of a reopened agent ----------------------------------------------------------------

test("restore makes the worktree again from its branch when the folder is gone, and keeps the stored row", async () => {
  const row = await mgr.create("developer", { id: "a1", name: "Developer #1" });
  await commitFile(row.path, "b.txt", "two\n");
  rmSync(row.path, { recursive: true, force: true });
  const back = await mgr.restore(row.branch, { path: row.path, agentId: "a1", agent: "Developer #1", run: "run-1" });
  expect(back).toEqual({ ...row, restored: true });
  expect(readFileSync(join(row.path, "b.txt"), "utf8")).toBe("two\n");
  expect((await g(project, "worktree", "list", "--porcelain")).includes(row.path)).toBe(true);
});

test("restore leaves a folder that is still there alone, and registers a dropped row again", async () => {
  const row = await mgr.create("developer", { id: "a1", name: "Developer #1" });
  writeFileSync(join(row.path, "wip.txt"), "uncommitted\n");
  expect(await mgr.restore(row.branch, { path: row.path, agentId: "a1", agent: "Developer #1", run: "run-1" })).toEqual(row);
  expect(readFileSync(join(row.path, "wip.txt"), "utf8")).toBe("uncommitted\n");
  rows.delete(row.branch);
  mgr = new WorktreeManager(project, { runId: "run-2", store: store(), inUse: (b) => open.has(b) });
  const again = await mgr.restore(row.branch, { path: row.path, agentId: "a1", agent: "Developer #1", run: "run-1" });
  expect(again).toMatchObject({ branch: row.branch, path: row.path, agentId: "a1", agent: "Developer #1", runId: "run-1", base: "main", forkSha: row.forkSha });
  expect(rows.get(row.branch)).toEqual(again);
});

test("restore refuses when the branch is gone too, and says so", async () => {
  const row = await mgr.create("developer", { id: "a1", name: "Developer #1" });
  await mgr.remove(row.branch, true);
  await expect(mgr.restore(row.branch, { path: row.path, agentId: "a1", agent: "Developer #1", run: "run-1" })).rejects.toThrow(/gone and so is its branch/);
  expect(existsSync(row.path)).toBe(false);
});

// Feature branches: a Leader's worktree, with package worktrees cut from it and merged into it.
const leader = { id: "l1", name: "Leader #1" };
const dev = (n: number) => ({ id: `d${n}`, name: `Developer #${n}` });

test("createFeature twice for one owner gives one row, listed as a feature", async () => {
  const a = await mgr.createFeature(leader);
  const b = await mgr.createFeature(leader);
  expect(a.branch).toBe("metal/run-1/feature-1");
  expect(b).toBe(a);
  expect(mgr.all().length).toBe(1);
  expect(mgr.featureOf("l1")?.branch).toBe(a.branch);
  const listed = await mgr.list();
  expect(listed.filter((w) => w.kind === "feature").length).toBe(0); // clean and nothing ahead: not listed
  await commitFile(a.path, "f.txt", "f\n");
  expect((await mgr.list()).find((w) => w.branch === a.branch)?.kind).toBe("feature");
});

test("create with from starts at the feature branch", async () => {
  const f = await mgr.createFeature(leader);
  await commitFile(f.path, "f.txt", "f\n");
  const row = await mgr.create("developer", dev(1), { from: f.branch });
  expect(row.parent).toBe(f.branch);
  expect(row.base).toBe(f.branch);
  expect(existsSync(join(row.path, "f.txt"))).toBe(true);
  expect(row.forkSha).toBe((await g(f.path, "rev-parse", "HEAD")).trim());
  expect(mgr.childrenOf(f.branch).map((r) => r.branch)).toEqual([row.branch]);
});

test("mergeInto merges two packages, a dirty package is refused, then merge brings all into the project", async () => {
  const f = await mgr.createFeature(leader);
  const d1 = await mgr.create("developer", dev(1), { from: f.branch });
  const d2 = await mgr.create("developer", dev(2), { from: f.branch });
  await commitFile(d1.path, "one.txt", "1\n");
  await commitFile(d2.path, "two.txt", "2\n");
  writeFileSync(join(d1.path, "a.txt"), "changed\n");
  await expect(mgr.mergeInto(d1.branch)).rejects.toThrow(/uncommitted/);
  await g(d1.path, "checkout", "a.txt");
  expect(await mgr.mergeInto(d1.branch)).toEqual({ ok: true });
  expect(await mgr.mergeInto(d2.branch)).toEqual({ ok: true });
  expect(existsSync(join(f.path, "one.txt")) && existsSync(join(f.path, "two.txt"))).toBe(true);
  expect(mgr.get(d1.branch)?.integrated).toBe("merged");
  expect(existsSync(d1.path)).toBe(true);
  // cleanup keeps the feature (children) and the merged package
  expect(await mgr.cleanup(f.branch)).toBeNull();
  expect(await mgr.cleanup(d1.branch)).toBeNull();
  await mgr.list();
  expect(existsSync(d1.path)).toBe(true);
  // remove of a feature with children is refused without force
  await expect(mgr.remove(f.branch, false)).rejects.toThrow(/cut from it/);
  await mgr.merge(f.branch);
  expect(existsSync(join(project, "one.txt")) && existsSync(join(project, "two.txt"))).toBe(true);
});

test("mergeInto reports a conflict, leaves the feature folder clean, and succeeds after the package merged the feature", async () => {
  const f = await mgr.createFeature(leader);
  const d1 = await mgr.create("developer", dev(1), { from: f.branch });
  const d2 = await mgr.create("developer", dev(2), { from: f.branch });
  await commitFile(d1.path, "a.txt", "from one\n");
  await commitFile(d2.path, "a.txt", "from two\n");
  expect(await mgr.mergeInto(d1.branch)).toEqual({ ok: true });
  const r = await mgr.mergeInto(d2.branch);
  expect(r).toEqual({ ok: false, conflict: ["a.txt"] });
  expect(mgr.get(d2.branch)?.integrated).toBe("conflict");
  expect((await g(f.path, "status", "--porcelain")).trim()).toBe("");
  expect((await git(f.path, ["rev-parse", "-q", "--verify", "MERGE_HEAD"])).code).not.toBe(0);
  // the package merges the feature branch and resolves
  await git(d2.path, ["-c", "user.name=T", "-c", "user.email=t@e.com", "merge", "--no-edit", f.branch]);
  writeFileSync(join(d2.path, "a.txt"), "resolved\n");
  await g(d2.path, "add", "a.txt");
  await g(d2.path, "commit", "--no-edit");
  expect(await mgr.mergeInto(d2.branch)).toEqual({ ok: true });
  expect(readFileSync(join(f.path, "a.txt"), "utf8")).toBe("resolved\n");
});

test("remove of a feature with force removes its children first", async () => {
  const f = await mgr.createFeature(leader);
  const d1 = await mgr.create("developer", dev(1), { from: f.branch });
  await mgr.remove(f.branch, true);
  expect(mgr.get(f.branch)).toBeUndefined();
  expect(mgr.get(d1.branch)).toBeUndefined();
  expect(existsSync(d1.path)).toBe(false);
});
