import { afterEach, beforeEach, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { branchName, currentBase, git, hasCommit, numberOf, stateOf, WorktreeManager, type WorktreeStore } from "../src/worktree";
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
  mgr = new WorktreeManager(project, { runId: "run-1", store: store(), inUse: (b) => open.has(b) });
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
  expect(list).toEqual([{ branch: row.branch, path: row.path, base: "main", agentId: "a4", agent: "Developer #1", state: "active", ahead: 0, dirty: false }]);
  expect(list[0]!.path).toBe(row.path);

  // Commits and an untracked file: still active while the agent is open.
  await commitFile(row.path, "b.txt", "two\n");
  writeFileSync(join(row.path, "scratch.txt"), "x");
  expect(await mgr.inspect(row.branch)).toEqual({ ahead: 1, dirty: true });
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
  expect(await mgr.cleanup(clean.branch)).toBe(false); // an agent is still in it
  open.clear();
  expect(await mgr.cleanup(clean.branch)).toBe(true);
  expect(existsSync(clean.path)).toBe(false);
  expect((await g(project, "branch", "--list", clean.branch)).trim()).toBe("");
  expect(rows.has(clean.branch)).toBe(false);
  expect(await mgr.cleanup(dirty.branch)).toBe(false);
  expect(await mgr.cleanup(ahead.branch)).toBe(false);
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
  expect(await mgr.inspect(row.branch)).toEqual({ ahead: 0, dirty: false });
  expect(await mgr.cleanup(row.branch)).toBe(true);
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

test("reconcile drops rows whose folder is gone and removes clean leftovers", async () => {
  const gone = await mgr.create("developer", { id: "a4", name: "Developer #1" });
  const keep = await mgr.create("developer", { id: "a5", name: "Developer #2" });
  const leftover = await mgr.create("developer", { id: "a6", name: "Developer #3" });
  await commitFile(keep.path, "k.txt", "k\n");
  await Bun.spawn(["rm", "-rf", gone.path]).exited;
  const next = new WorktreeManager(project, { runId: "run-2", store: store(), inUse: () => false });
  await next.reconcile();
  expect(rows.has(gone.branch)).toBe(false);
  expect(rows.has(leftover.branch)).toBe(false);
  expect(existsSync(leftover.path)).toBe(false);
  expect(rows.has(keep.branch)).toBe(true);
  expect((await next.list()).map((w) => [w.branch, w.state, w.agentId])).toEqual([[keep.branch, "unmerged", null]]);
});
