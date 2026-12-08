import { afterAll, afterEach, beforeAll, beforeEach, expect, spyOn, test } from "bun:test";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { AgentSession } from "../src/agent";
import { GitQueue, GitService, diffHashOf, parseDiffText, parseNumstatZ, parseStatusEntries, spyOnRunner } from "../src/git";
import { GH_MISSING, GH_NOT_SIGNED_IN, GitTools, NO_REMOTE, checkPath, type GitToolsDeps } from "../src/git-tools";
import { Orchestrator } from "../src/orchestrator";
import {
  Event,
  GitBranches,
  GitCommitResult,
  GitDiff,
  GitDiscardResult,
  GitLog,
  GitPrResult,
  GitPullResult,
  GitPushResult,
  GitShow,
  GitStatus,
  GitSummaryResult,
  Request,
  Response,
  type GitItem,
} from "../src/protocol";
import type { WorktreeRow } from "../src/store";
import { git } from "../src/worktree";

// Git for the Code area (round 3, part 3, batch 2): scratch repositories in a temp folder, a local bare repository as the remote, and a
// stub `gh`. Nothing here talks to a real remote or to the real `gh`.

let base: string;
let calls: { binary: string; args: string[] }[] = [];

beforeAll(() => spyOnRunner((binary, args) => void calls.push({ binary, args })));
afterAll(() => spyOnRunner(null));
beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-gt-"));
});
afterEach(() => rmSync(base, { recursive: true, force: true }));

async function g(cwd: string, ...args: string[]) {
  const r = await git(cwd, ["-c", "user.name=Test", "-c", "user.email=test@example.com", ...args]);
  if (r.code !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr}`);
  return r.stdout;
}
const lines = (n: number, prefix = "l") => Array.from({ length: n }, (_, i) => `${prefix}${i + 1}`).join("\n") + "\n";
const w = (dir: string, name: string, text: string) => {
  mkdirSync(join(dir, name, ".."), { recursive: true });
  writeFileSync(join(dir, name), text);
};
const file = (path: string, hunk: number | null = null, diffHash: string | null = null): GitItem => ({ path, hunk, diffHash });

async function repo(dir = join(base, "p"), files: Record<string, string> = { "a.txt": lines(20) }) {
  mkdirSync(dir, { recursive: true });
  await g(dir, "init", "-b", "main");
  await g(dir, "config", "user.name", "Test");
  await g(dir, "config", "user.email", "test@example.com");
  for (const [n, t] of Object.entries(files)) w(dir, n, t);
  await g(dir, "add", "-A");
  await g(dir, "commit", "-m", "base");
  return dir;
}

/** A project with a bare `origin` it was pushed to. */
async function withRemote() {
  const project = await repo();
  const bare = join(base, "origin.git");
  await g(base, "init", "--bare", "-b", "main", bare);
  await g(project, "remote", "add", "origin", bare);
  await g(project, "push", "-u", "origin", "main");
  return { project, bare };
}

/** A second clone of the bare remote, where somebody else works. */
async function clone(bare: string) {
  const dir = join(base, "other");
  await g(base, "clone", bare, dir);
  await g(dir, "config", "user.name", "Other");
  await g(dir, "config", "user.email", "other@example.com");
  return dir;
}

function mk(project: string, over: Partial<GitToolsDeps> = {}) {
  const rows = new Map<string, WorktreeRow>();
  const inUse = new Set<string>();
  const tools = new GitTools({
    project,
    queue: new GitQueue(),
    service: () => null,
    worktree: (b) => rows.get(b),
    inUse: (b) => inUse.has(b),
    workingAgents: (b) => (b !== null && inUse.has(b) ? [{ agentId: "a1.2", name: rows.get(b)?.agent ?? "Developer #1" }] : b === null ? [{ agentId: "a1.1", name: "Master" }] : []),
    editsInFlight: () => false,
    editors: () => [],
    branchLines: () => new Map(),
    attribution: () => null,
    gh: () => null,
    ...over,
  });
  return { tools, rows, inUse };
}

/** A worktree of an agent on its own branch, as the manager makes it. */
async function worktree(project: string, rows: Map<string, WorktreeRow>, name = "developer-1") {
  const branch = `metal/run-1/${name}`;
  const path = join(base, "wt", name);
  await g(project, "worktree", "add", path, "-b", branch);
  rows.set(branch, { branch, path, base: "main", agent: "Developer #1", runId: "run-1", agentId: "a1.2" });
  return { branch, path };
}

const rejects = async (p: Promise<unknown> | (() => Promise<unknown>)) => {
  try {
    await (typeof p === "function" ? p() : p);
  } catch (e) {
    return (e as Error).message;
  }
  throw new Error("expected the request to fail");
};

// ---- parsers -------------------------------------------------------------------------------------------------------------------------------

test("checkPath: relative, inside, no way to name everything", () => {
  expect(checkPath("src/a.rs")).toBe("src/a.rs");
  expect(checkPath("a b/ü \"q\".txt")).toBe("a b/ü \"q\".txt");
  for (const bad of ["", "/etc/passwd", ":(top)x", "../x", "a/../x", "a//b", "./a", ".", "a/.", ".git/config", "a\0b", "a\nb"]) expect(() => checkPath(bad), bad).toThrow(/^bad path/);
});

test("parseStatusEntries and parseNumstatZ read the v2 and -z formats, including renames and odd paths", () => {
  const out = [
    "# branch.oid abc",
    "# branch.head main",
    "1 M. N... 100644 100644 100644 a b staged.txt",
    "1 .M N... 100644 100644 100644 a b with space/ü \"q\".txt",
    "2 R. N... 100644 100644 100644 a b R100 new name.txt",
    "old name.txt",
    "u UU N... 1 2 3 4 a b c conflict.txt",
    "? untracked.txt",
    "! ignored.txt",
    "",
  ].join("\0");
  expect(parseStatusEntries(out)).toEqual([
    { path: "staged.txt", oldPath: null, index: "M", worktree: "" },
    { path: 'with space/ü "q".txt', oldPath: null, index: "", worktree: "M" },
    { path: "new name.txt", oldPath: "old name.txt", index: "R", worktree: "" },
    { path: "conflict.txt", oldPath: null, index: "U", worktree: "U" },
    { path: "untracked.txt", oldPath: null, index: "", worktree: "?" },
  ]);
  const n = parseNumstatZ("3\t1\ta.txt\0-\t-\tb.png\0" + "0\t0\t\0old.txt\0new.txt\0");
  expect(n.get("a.txt")).toEqual({ added: 3, removed: 1, binary: false });
  expect(n.get("b.png")).toEqual({ added: 0, removed: 0, binary: true });
  expect(n.get("new.txt")).toEqual({ added: 0, removed: 0, binary: false });
});

test("parseDiffText: header, hunks with their section, binary", () => {
  const raw = "diff --git a/x b/x\nindex 1..2 100644\n--- a/x\n+++ b/x\n@@ -1,2 +1,3 @@ fn main()\n a\n+b\n c\n@@ -9 +10,0 @@\n-z\n";
  const p = parseDiffText(raw);
  expect(p.fileHeader).toHaveLength(4);
  expect(p.hunks.map((h) => [h.oldStart, h.oldLines, h.newStart, h.newLines, h.section])).toEqual([
    [1, 2, 1, 3, "fn main()"],
    [9, 1, 10, 0, ""],
  ]);
  expect(parseDiffText("diff --git a/x b/x\nBinary files a/x and b/x differ\n").binary).toBe(true);
  expect(diffHashOf(raw)).toMatch(/^[0-9a-f]{12}$/);
});

// ---- status --------------------------------------------------------------------------------------------------------------------------------

test("status: modified, staged, both, added, deleted, renamed, untracked (odd names), binary, junk hidden, sorted, with figures", async () => {
  const project = await repo(join(base, "p"), { "mod.txt": lines(3), "gone.txt": lines(2), "both.txt": lines(3), "ren.txt": lines(10), ".gitignore": ".metal/\n" });
  w(project, "mod.txt", lines(3) + "x\n");
  w(project, "both.txt", lines(3) + "y\n");
  await g(project, "add", "both.txt");
  w(project, "both.txt", lines(3) + "y\nz\n");
  w(project, "added.txt", "n\n");
  await g(project, "add", "added.txt");
  await g(project, "rm", "-q", "gone.txt");
  await g(project, "mv", "ren.txt", "renamed.txt");
  w(project, 'new dir/ü "q".txt', "1\n2\n3\n");
  writeFileSync(join(project, "image.png"), Buffer.from([1, 2, 0, 3]));
  w(project, "__pycache__/x.pyc", "junk");
  w(project, ".metal/worktrees/x/file", "internal");
  const { tools } = mk(project);
  const st = GitStatus.parse(await tools.status(null));
  const by = Object.fromEntries(st.files.map((f) => [f.path, f]));
  expect(st.files.map((f) => f.path)).toEqual([...st.files.map((f) => f.path)].sort());
  expect(Object.keys(by).sort()).toEqual(["added.txt", "both.txt", "gone.txt", "image.png", "mod.txt", 'new dir/ü "q".txt', "renamed.txt"]);
  expect(by["mod.txt"]).toMatchObject({ index: "", worktree: "M", added: 1, removed: 0 });
  expect(by["both.txt"]).toMatchObject({ index: "M", worktree: "M", added: 2, removed: 0 });
  expect(by["added.txt"]).toMatchObject({ index: "A", worktree: "", added: 1 });
  expect(by["gone.txt"]).toMatchObject({ index: "D", removed: 2 });
  expect(by["renamed.txt"]).toMatchObject({ index: "R", oldPath: "ren.txt", added: 0, removed: 0 });
  expect(by['new dir/ü "q".txt']).toMatchObject({ index: "", worktree: "?", added: 3, binary: false });
  expect(by["image.png"]).toMatchObject({ worktree: "?", binary: true, added: 0 });
  expect(st).toMatchObject({ branch: null, repo: true, current: "main", detached: false, operation: null, canWrite: true, writeBlockedReason: null, totalFiles: 7, truncated: false });
  expect(st.head).toMatch(/^[0-9a-f]{7}$/);
  expect(st.workingAgents).toEqual([{ agentId: "a1.1", name: "Master" }]);
});

test("status: the agents that edited a file are named; an unborn branch, a detached head and no repository", async () => {
  const project = await repo();
  w(project, "a.txt", lines(21));
  const { tools } = mk(project, { editors: (p) => (p === "a.txt" ? ["Leader #1"] : []) });
  expect((await tools.status(null)).files[0]!.agents).toEqual(["Leader #1"]);

  const empty = join(base, "empty");
  mkdirSync(empty);
  await g(empty, "init", "-b", "trunk");
  w(empty, "f.txt", "a\nb\n");
  await g(empty, "add", "f.txt");
  w(empty, "u.txt", "u\n");
  const st = GitStatus.parse(await mk(empty).tools.status(null));
  expect(st).toMatchObject({ repo: true, head: null, current: "trunk" });
  expect(st.files.map((f) => [f.path, f.index, f.worktree, f.added])).toEqual([
    ["f.txt", "A", "", 2],
    ["u.txt", "", "?", 1],
  ]);

  const sha = (await g(project, "rev-parse", "HEAD")).trim();
  await g(project, "checkout", "-q", "--detach", sha);
  expect(await mk(project).tools.status(null)).toMatchObject({ current: null, detached: true, head: sha.slice(0, 7), canWrite: true });

  const none = join(base, "none");
  mkdirSync(none);
  const s2 = GitStatus.parse(await mk(none).tools.status(null));
  expect(s2).toMatchObject({ repo: false, reason: "This folder is not a git repository.", canWrite: false, files: [], workingAgents: [] });
  // Every other request in such a folder is an error with the same sentence.
  const { tools: nt } = mk(none);
  for (const p of [() => nt.stage(null, [file("a")]), () => nt.commit(null, "m"), () => nt.branches(), () => nt.fetch(), () => nt.pull(), () => nt.push(null), () => nt.log("main", null, 5, null), () => nt.diff(null, "a", "unstaged", null, 3)]) {
    expect(await rejects(p)).toBe("This folder is not a git repository.");
  }
});

test("status: ahead and behind against a bare remote, after a local commit and after a commit pushed from a second clone", async () => {
  const { project, bare } = await withRemote();
  const { tools } = mk(project);
  expect(await tools.status(null)).toMatchObject({ upstream: "origin/main", ahead: 0, behind: 0 });
  w(project, "b.txt", "b\n");
  await g(project, "add", "-A");
  await g(project, "commit", "-m", "local");
  expect(await tools.status(null)).toMatchObject({ ahead: 1, behind: 0 });
  const other = await clone(bare);
  w(other, "c.txt", "c\n");
  await g(other, "add", "-A");
  await g(other, "commit", "-m", "theirs");
  await g(other, "push");
  expect(await tools.status(null)).toMatchObject({ ahead: 1, behind: 0 }); // no automatic fetch
  await tools.fetch();
  expect(await tools.status(null)).toMatchObject({ ahead: 1, behind: 1 });
});

test("status: during a conflicted merge the operation is named, files show U, and every write is refused", async () => {
  const project = await repo();
  await g(project, "checkout", "-q", "-b", "side");
  w(project, "a.txt", "side\n");
  await g(project, "commit", "-qam", "side");
  await g(project, "checkout", "-q", "main");
  w(project, "a.txt", "main\n");
  await g(project, "commit", "-qam", "main");
  await git(project, ["-c", "user.name=T", "-c", "user.email=t@e.c", "merge", "side"]);
  const { tools } = mk(project);
  const st = await tools.status(null);
  expect(st).toMatchObject({ operation: "merge", canWrite: false, writeBlockedReason: "A merge is in progress. Finish or abort it in a terminal first." });
  expect(st.files[0]).toMatchObject({ path: "a.txt", index: "U", worktree: "U" });
  for (const p of [() => tools.stage(null, [file("a.txt")]), () => tools.unstage(null, [file("a.txt")]), () => tools.commit(null, "x"), () => tools.discard(null, [file("a.txt")]), () => tools.switchTo("side"), () => tools.createBranch("n", null), () => tools.pull()]) {
    expect(await rejects(p)).toBe("A merge is in progress. Finish or abort it in a terminal first.");
  }
});

test("status of a worktree: base and commits ahead of it, untracked files, and writes blocked while an agent works in it", async () => {
  const project = await repo();
  const { tools, rows, inUse } = mk(project);
  const { branch, path } = await worktree(project, rows);
  w(path, "n.txt", "1\n2\n");
  await g(path, "add", "-A");
  await g(path, "commit", "-m", "one");
  w(path, "u.txt", "u\n");
  inUse.add(branch);
  const st = GitStatus.parse(await tools.status(branch));
  expect(st).toMatchObject({ branch, current: branch, base: "main", aheadOfBase: 1, canWrite: false, workingAgents: [{ agentId: "a1.2", name: "Developer #1" }] });
  expect(st.writeBlockedReason).toBe("Developer #1 is working in this folder. Its changes are shown, but only the agent can change them while it works.");
  expect(st.files.map((f) => f.path)).toEqual(["u.txt"]);
  expect(await rejects(tools.status("metal/nope"))).toBe("there is no worktree for branch metal/nope");
});

// ---- diff ----------------------------------------------------------------------------------------------------------------------------------

test("diff: two hunks with numbers and section, no newline at the end, new, deleted and staged files, and a commit", async () => {
  const text = Array.from({ length: 40 }, (_, i) => `line ${i + 1}`).join("\n") + "\n";
  const project = await repo(join(base, "p"), { "f.txt": text, "del.txt": "bye\n", "nl.txt": "a\nb" });
  w(project, "f.txt", text.replace("line 3\n", "line 3 changed\n").replace("line 38\n", "line 38\nextra\n"));
  w(project, "nl.txt", "a\nB");
  await g(project, "rm", "-q", "-f", "del.txt");
  w(project, "new.txt", "x\ny\n");
  const { tools } = mk(project);
  const d = GitDiff.parse(await tools.diff(null, "f.txt", "unstaged", null, 3));
  expect(d).toMatchObject({ added: 2, removed: 1, truncated: false, tooLarge: false, binary: false, notice: null, side: "unstaged", commit: null });
  expect(d.hunks).toHaveLength(2);
  expect(d.hunks[0]).toMatchObject({ index: 0, oldStart: 1, oldLines: 6, newStart: 1, newLines: 6 });
  expect(d.hunks[0]!.lines.filter((l) => l.kind === "del").map((l) => [l.old, l.new, l.text])).toEqual([[3, null, "line 3"]]);
  expect(d.hunks[0]!.lines.find((l) => l.kind === "add")).toMatchObject({ old: null, new: 3, text: "line 3 changed" });
  expect(d.hunks[1]!.lines.find((l) => l.kind === "add")).toMatchObject({ text: "extra" });
  expect(d.hash).toMatch(/^[0-9a-f]{12}$/);
  expect((await tools.diff(null, "f.txt", "unstaged", null, 3)).hash).toBe(d.hash);
  expect((await tools.diff(null, "f.txt", "unstaged", null, 20)).hunks).toHaveLength(1); // more context joins them

  const nl = await tools.diff(null, "nl.txt", "unstaged", null, 3);
  expect(nl.hunks[0]!.lines.map((l) => l.kind)).toEqual(["context", "del", "noeol", "add", "noeol"]);

  const nu = await tools.diff(null, "new.txt", "unstaged", null, 3); // untracked
  expect(nu).toMatchObject({ added: 2, removed: 0, binary: false });
  expect(nu.hunks[0]!.lines.map((l) => l.text)).toEqual(["x", "y"]);
  const dl = await tools.diff(null, "del.txt", "staged", null, 3);
  expect(dl).toMatchObject({ added: 0, removed: 1 });

  await tools.stage(null, [file("new.txt")]);
  expect((await tools.diff(null, "new.txt", "staged", null, 3)).added).toBe(2);
  await tools.commit(null, "add new");
  const sha = (await g(project, "rev-parse", "HEAD")).trim();
  expect(await tools.diff(null, "new.txt", "commit", sha, 3)).toMatchObject({ side: "commit", commit: sha, added: 2 });
  expect(await rejects(tools.diff(null, "new.txt", "commit", "--oops", 3))).toMatch(/^bad commit/);
  expect(await rejects(tools.diff(null, "../x", "unstaged", null, 3))).toMatch(/^bad path/);
});

test("diff: a binary file, a 3000-line file hitting the cap, and a file past 1 MiB", async () => {
  const project = await repo();
  writeFileSync(join(project, "b.bin"), Buffer.from([0, 1, 2, 3, 0, 255]));
  w(project, "big.txt", lines(3000, "row "));
  w(project, "huge.txt", ("x".repeat(99) + "\n").repeat(20_000)); // about 2 MB
  const { tools } = mk(project);
  expect(await tools.diff(null, "b.bin", "unstaged", null, 3)).toMatchObject({ binary: true, hunks: [], added: 0, removed: 0, notice: "Binary file: not shown." });
  const big = GitDiff.parse(await tools.diff(null, "big.txt", "unstaged", null, 3));
  expect(big).toMatchObject({ truncated: true, tooLarge: false, added: 3000, removed: 0, notice: "Showing the first 2000 of 3000 changed lines. Open the file in an editor to see the rest." });
  expect(big.hunks.reduce((n, h) => n + h.lines.length, 0)).toBe(2000);
  const huge = await tools.diff(null, "huge.txt", "unstaged", null, 3);
  expect(huge).toMatchObject({ truncated: true, tooLarge: true, added: 20_000 });
  expect(huge.hunks.reduce((n, h) => n + h.lines.length, 0)).toBe(2000);
  // A hunk of a cut diff is refused.
  expect(await rejects(tools.stage(null, [file("big.txt", 0, big.hash)]))).toMatch(/too large to change by hunk/);
  // A line over 2000 characters is cut.
  w(project, "wide.txt", "y".repeat(5000) + "\n");
  const wide = await tools.diff(null, "wide.txt", "unstaged", null, 3);
  expect(wide.hunks[0]!.lines[0]!.text).toBe("y".repeat(2000) + "…");
});

// ---- stage, unstage, commit ----------------------------------------------------------------------------------------------------------------

test("stage one hunk of two, unstage it; a hash that does not match is refused; whole files and deletions", async () => {
  const text = Array.from({ length: 40 }, (_, i) => `line ${i + 1}`).join("\n") + "\n";
  const project = await repo(join(base, "p"), { "f.txt": text, "gone.txt": "x\n" });
  w(project, "f.txt", text.replace("line 3\n", "line 3 changed\n").replace("line 38\n", "line 38\nextra\n"));
  rmSync(join(project, "gone.txt"));
  const { tools } = mk(project);
  const d = await tools.diff(null, "f.txt", "unstaged", null, 3);
  const st = await tools.stage(null, [file("f.txt", 1, d.hash)]);
  expect(st.files.find((f) => f.path === "f.txt")).toMatchObject({ index: "M", worktree: "M" });
  const cached = await g(project, "diff", "--cached", "--", "f.txt");
  expect(cached).toContain("+extra");
  expect(cached).not.toContain("line 3 changed");
  expect(GitStatus.parse(st).files.find((f) => f.path === "f.txt")).toMatchObject({ added: 2, removed: 1 });

  const staged = await tools.diff(null, "f.txt", "staged", null, 3);
  expect(staged.hunks).toHaveLength(1);
  const after = await tools.unstage(null, [file("f.txt", 0, staged.hash)]);
  expect(after.files.find((f) => f.path === "f.txt")).toMatchObject({ index: "", worktree: "M" });
  expect(await g(project, "diff", "--cached")).toBe("");

  const msg = await rejects(tools.stage(null, [file("f.txt", 0, "000000000000")]));
  expect(msg).toBe("Could not stage f.txt: f.txt changed since you looked at it. Reload the diff.");
  expect(await rejects(tools.stage(null, [file("f.txt", 0, null)]))).toMatch(/needs the hash/);
  expect(await g(project, "diff", "--cached")).toBe("");

  // Whole files; a deletion is staged too; the first failure stops and names the item.
  const both = await tools.stage(null, [file("f.txt"), file("gone.txt")]);
  expect(both.files.map((f) => [f.path, f.index])).toEqual([["f.txt", "M"], ["gone.txt", "D"]]);
  const undone = await tools.unstage(null, [file("gone.txt")]);
  expect(undone.files.find((f) => f.path === "gone.txt")).toMatchObject({ index: "", worktree: "D" });
  expect(await rejects(tools.stage(null, [file("f.txt"), file("a/../b")]))).toMatch(/^bad path/); // checked before anything is done
  // In a repository without a commit a file is unstaged with `rm --cached`.
  const empty = join(base, "empty");
  mkdirSync(empty);
  await g(empty, "init", "-b", "main");
  w(empty, "n.txt", "n\n");
  const { tools: et } = mk(empty);
  expect((await et.stage(null, [file("n.txt")])).files[0]).toMatchObject({ index: "A" });
  expect((await et.unstage(null, [file("n.txt")])).files[0]).toMatchObject({ index: "", worktree: "?" });
});

test("commit: a multi-line message with # lines, the identity of git, a failing hook and a passing one, nothing staged", async () => {
  const project = await repo();
  const { tools } = mk(project);
  expect(await rejects(tools.commit(null, "m"))).toBe("nothing is staged");
  w(project, "a.txt", lines(21));
  await tools.stage(null, [file("a.txt")]);
  expect(await rejects(tools.commit(null, "  \n"))).toBe("The commit message is empty.");
  const message = "Wire the layer\n\n# Notes\n- limits only /v1/*\n";
  const r = GitCommitResult.parse(await tools.commit(null, message));
  expect(r.commit).toMatchObject({ subject: "Wire the layer", author: "Test", authorKind: "user", added: 1, removed: 0, files: 1, merge: false, agentId: null });
  expect(r.commit.hash).toBe((await g(project, "rev-parse", "HEAD")).trim());
  expect(r.status.files).toEqual([]);
  expect(await g(project, "log", "-1", "--format=%B")).toBe("Wire the layer\n\n# Notes\n- limits only /v1/*\n\n");

  // A hook that fails: its output is in the error, and nothing is committed.
  const hook = join(project, ".git", "hooks", "pre-commit");
  writeFileSync(hook, "#!/bin/sh\necho 'lint: trailing space in a.txt'\necho 'lint: 2 problems' >&2\nexit 1\n");
  chmodSync(hook, 0o755);
  w(project, "a.txt", lines(22));
  await tools.stage(null, [file("a.txt")]);
  const msg = await rejects(tools.commit(null, "blocked"));
  expect(msg).toMatch(/^The commit was stopped by a hook: /);
  expect(msg).toContain("lint: 2 problems");
  expect((await g(project, "log", "--format=%s")).trim().split("\n")[0]).toBe("Wire the layer");
  writeFileSync(hook, "#!/bin/sh\nexit 0\n");
  expect((await tools.commit(null, "allowed")).commit.subject).toBe("allowed");

  // git does not know who the user is.
  const lonely = join(base, "lonely");
  mkdirSync(lonely);
  await g(lonely, "init", "-b", "main");
  w(lonely, "f", "f\n");
  const prev = { ...process.env };
  process.env.GIT_CONFIG_GLOBAL = "/dev/null";
  process.env.GIT_CONFIG_NOSYSTEM = "1";
  process.env.GIT_AUTHOR_NAME = process.env.GIT_COMMITTER_NAME = "";
  process.env.HOME = lonely;
  try {
    const { tools: lt } = mk(lonely);
    await lt.stage(null, [file("f")]);
    const err = await rejects(lt.commit(null, "m"));
    expect(err === "git does not know who you are. Set user.name and user.email (git config --global ...), then commit again." || /^git commit failed/.test(err)).toBe(true);
  } finally {
    for (const k of ["GIT_CONFIG_GLOBAL", "GIT_CONFIG_NOSYSTEM", "GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME", "HOME"]) {
      if (prev[k] === undefined) delete process.env[k];
      else process.env[k] = prev[k];
    }
  }
});

test("commit by the user in a worktree that no agent works in is recorded as the user's, and attribution comes from line_commits", async () => {
  const project = await repo();
  const recorded: { hash: string; branch: string | null }[] = [];
  const known = new Map<string, any>();
  const { tools, rows } = mk(project, {
    attribution: (h) => known.get(h) ?? null,
    recordUserCommit: (c, branch) => {
      recorded.push({ hash: c.hash, branch });
      known.set(c.hash, { kind: "user", agentId: null, agentName: null, runId: null });
    },
  });
  const { branch, path } = await worktree(project, rows);
  w(path, "n.txt", "n\n");
  const st = await tools.stage(branch, [file("n.txt")]);
  expect(st.canWrite).toBe(true);
  const r = await tools.commit(branch, "mine");
  expect(r.commit.authorKind).toBe("user");
  expect(recorded).toEqual([{ hash: r.commit.hash, branch }]);
  expect((await g(path, "log", "-1", "--format=%s")).trim()).toBe("mine");
});

// ---- discard -------------------------------------------------------------------------------------------------------------------------------

test("discard: a modified file, a staged new file and an untracked file; the answer lists what was lost", async () => {
  const project = await repo(join(base, "p"), { "a.txt": lines(5), "keep.txt": "k\n" });
  w(project, "a.txt", lines(5) + "6\n7\n");
  w(project, "staged.txt", "s1\ns2\n");
  await g(project, "add", "staged.txt");
  w(project, "notes.txt", "n1\nn2\nn3");
  w(project, "keep.txt", "changed\n");
  const { tools } = mk(project);
  const r = GitDiscardResult.parse(await tools.discard(null, [file("a.txt"), file("staged.txt"), file("notes.txt")]));
  expect(r.discarded).toBe(3);
  expect(r.failed).toEqual([]);
  expect([...r.lost].sort((a, b) => (a.path < b.path ? -1 : 1))).toEqual([
    { path: "a.txt", added: 2, removed: 0 },
    { path: "notes.txt", added: 3, removed: 0 },
    { path: "staged.txt", added: 2, removed: 0 },
  ]);
  expect(readFileSync(join(project, "a.txt"), "utf8")).toBe(lines(5));
  expect(existsSync(join(project, "staged.txt"))).toBe(false);
  expect(existsSync(join(project, "notes.txt"))).toBe(false);
  expect(r.status.files.map((f) => f.path)).toEqual(["keep.txt"]);
  expect(await g(project, "status", "--porcelain")).toBe(" M keep.txt\n");
});

test("discard: a file that is not in the fresh status discards nothing; bad paths, folders and links out of the folder are refused", async () => {
  const project = await repo(join(base, "p"), { "a.txt": lines(3), "dir/x.txt": "x\n" });
  w(project, "a.txt", "changed\n");
  w(project, "u.txt", "u\n");
  writeFileSync(join(base, "outside.txt"), "precious\n");
  symlinkSync(join(base, "outside.txt"), join(project, "link.txt"));
  symlinkSync(base, join(project, "linkdir"));
  const { tools } = mk(project);
  const msg = await rejects(tools.discard(null, [file("a.txt"), file("u.txt"), file("docs/old.md")]));
  expect(msg).toBe("docs/old.md has no changes to discard (the list was out of date). Nothing was discarded.");
  expect(readFileSync(join(project, "a.txt"), "utf8")).toBe("changed\n");
  expect(existsSync(join(project, "u.txt"))).toBe(true);
  expect(await rejects(tools.discard(null, [file("../outside.txt")]))).toMatch(/^bad path/);
  expect(await rejects(tools.discard(null, [file("/etc/hosts")]))).toMatch(/^bad path/);
  expect(await rejects(tools.discard(null, [file("a.txt"), file("link.txt")]))).toBe("link.txt is a link that points outside this folder. Nothing was discarded.");
  expect(readFileSync(join(base, "outside.txt"), "utf8")).toBe("precious\n");
  expect(readFileSync(join(project, "a.txt"), "utf8")).toBe("changed\n"); // the other path was not touched either
  expect(await rejects(tools.discard(null, [file("linkdir/outside.txt")]))).toMatch(/has no changes to discard|outside/);
  expect(existsSync(join(base, "outside.txt"))).toBe(true);
  expect(await rejects(tools.discard(null, [file("dir")]))).toMatch(/has no changes to discard/);
  expect(await rejects(tools.discard(null, []))).toMatch(/nothing to do/);
});

test("discard one hunk of two; a stale hash discards nothing", async () => {
  const text = Array.from({ length: 40 }, (_, i) => `line ${i + 1}`).join("\n") + "\n";
  const project = await repo(join(base, "p"), { "f.txt": text });
  const edited = text.replace("line 3\n", "line 3 changed\n").replace("line 38\n", "line 38\nextra\n");
  w(project, "f.txt", edited);
  const { tools } = mk(project);
  const d = await tools.diff(null, "f.txt", "unstaged", null, 3);
  expect(await rejects(tools.discard(null, [file("f.txt", 0, "ffffffffffff")]))).toBe(CHANGED("f.txt"));
  expect(readFileSync(join(project, "f.txt"), "utf8")).toBe(edited);
  const r = await tools.discard(null, [file("f.txt", 0, d.hash)]);
  expect(r).toMatchObject({ discarded: 1, lost: [{ path: "f.txt", added: 1, removed: 1 }] });
  expect(readFileSync(join(project, "f.txt"), "utf8")).toBe(text.replace("line 38\n", "line 38\nextra\n"));
});
const CHANGED = (p: string) => `${p} changed since you looked at it. Reload the diff.`;

// ---- worktrees an agent works in -----------------------------------------------------------------------------------------------------------

test("every write is refused in a worktree reported in use, allowed when it is not, and push stays allowed", async () => {
  const { project } = await withRemote();
  const { tools, rows, inUse } = mk(project);
  const { branch, path } = await worktree(project, rows);
  w(path, "n.txt", "n\n");
  inUse.add(branch);
  const sentence = "Developer #1 is working in metal/run-1/developer-1. Metal changes nothing there while an agent works in it.";
  for (const p of [() => tools.stage(branch, [file("n.txt")]), () => tools.unstage(branch, [file("n.txt")]), () => tools.commit(branch, "m"), () => tools.discard(branch, [file("n.txt")])]) expect(await rejects(p)).toBe(sentence);
  expect(existsSync(join(path, "n.txt"))).toBe(true);
  expect(await g(path, "status", "--porcelain")).toBe("?? n.txt\n");
  // Reads and push work; push sets the upstream because there is one remote.
  expect((await tools.show(branch, (await g(path, "rev-parse", "HEAD")).trim())).commit.subject).toBe("base");
  const pushed = await tools.push(branch);
  expect(pushed).toMatchObject({ upstream: `origin/${branch}`, setUpstream: true, pushed: 0 });
  inUse.delete(branch);
  const st = await tools.stage(branch, [file("n.txt")]);
  expect(st.files[0]).toMatchObject({ index: "A" });
  expect((await tools.commit(branch, "n")).commit.files).toBe(1);
  // Two agents in one worktree are named together.
  inUse.add(branch);
  const two = mk(project, { inUse: (b) => b === branch, workingAgents: () => [{ agentId: "a1", name: "Developer #1" }, { agentId: "a2", name: "Tester #1" }], worktree: (b) => rows.get(b) });
  expect(await rejects(two.tools.commit(branch, "x"))).toBe("Developer #1 and Tester #1 are working in metal/run-1/developer-1. Metal changes nothing there while agents work in it.");
});

// ---- log, show, branches -------------------------------------------------------------------------------------------------------------------

test("log: three pages with a moving head, base exclusion, attribution from line_commits and for an agent branch", async () => {
  const project = await repo();
  for (let i = 1; i <= 6; i++) {
    w(project, "a.txt", lines(20 + i));
    await g(project, "commit", "-qam", `c${i}`);
  }
  const attributed = new Map<string, any>();
  const { tools, rows } = mk(project, { attribution: (h) => attributed.get(h) ?? null });
  const first = GitLog.parse(await tools.log("main", null, 3, null));
  expect(first.commits.map((c) => c.subject)).toEqual(["c6", "c5", "c4"]);
  expect(first.commits[0]).toMatchObject({ added: 1, removed: 0, files: 1, merge: false, authorKind: "user", author: "Test" });
  expect(first.nextCursor).toBe(`${first.head}:3`);
  w(project, "a.txt", lines(40)); // the head moves; the pinned head keeps the pages consistent
  await g(project, "commit", "-qam", "late");
  const second = await tools.log("main", null, 3, first.nextCursor);
  expect(second.head).toBe(first.head);
  expect(second.commits.map((c) => c.subject)).toEqual(["c3", "c2", "c1"]);
  expect(second.nextCursor).toBe(`${first.head}:6`);
  const third = await tools.log("main", null, 3, second.nextCursor);
  expect(third.commits.map((c) => c.subject)).toEqual(["base"]);
  expect(third.nextCursor).toBeNull();
  expect(await rejects(tools.log("main", null, 3, "nonsense"))).toMatch(/^bad cursor/);
  expect(await rejects(tools.log("nobody", null, 3, null))).toBe("There is no branch or commit named nobody.");
  expect(await rejects(tools.log("--all", null, 3, null))).toMatch(/^bad branch/);

  // An agent branch against main: its commits are the agent's; the one recorded as the user's stays the user's.
  const { branch, path } = await worktree(project, rows);
  w(path, "x.txt", "x\n");
  await g(path, "add", "-A");
  await g(path, "commit", "-m", "by agent");
  w(path, "y.txt", "y\n");
  await g(path, "add", "-A");
  await g(path, "commit", "-m", "by user");
  const mine = (await g(path, "rev-parse", "HEAD")).trim();
  attributed.set(mine, { kind: "user", agentId: null, agentName: null, runId: null });
  const l = await tools.log(branch, "main", 10, null);
  expect(l.commits.map((c) => [c.subject, c.authorKind, c.agentName, c.runId])).toEqual([
    ["by user", "user", null, null],
    ["by agent", "agent", "Developer #1", "run-1"],
  ]);
  const s = await tools.show(null, l.commits[1]!.hash);
  expect(GitShow.parse(s).files).toEqual([{ path: "x.txt", oldPath: null, index: "A", worktree: "", added: 1, removed: 0, binary: false, agents: [] }]);
  expect(await rejects(tools.show(null, "deadbeef00"))).toBe("There is no commit deadbeef00.");
  expect(s.commit.authorKind).toBe("user"); // show only knows line_commits; the log gave the branch's agent a fallback
  // An empty repository has no commits.
  const empty = join(base, "empty");
  mkdirSync(empty);
  await g(empty, "init", "-b", "main");
  expect(await mk(empty).tools.log("main", null, 5, null)).toMatchObject({ commits: [], nextCursor: null });
});

test("log: a merge commit shows the lines of the merge, and the show of a body with several lines", async () => {
  const project = await repo();
  await g(project, "checkout", "-q", "-b", "f");
  w(project, "f.txt", "1\n2\n3\n");
  await g(project, "add", "-A");
  await g(project, "commit", "-qm", "feat\n\nBody line one.\nBody line two.");
  await g(project, "checkout", "-q", "main");
  await g(project, "merge", "--no-ff", "-qm", "Merge f", "f");
  const { tools } = mk(project);
  const l = await tools.log("main", null, 5, null);
  expect(l.commits[0]).toMatchObject({ subject: "Merge f", merge: true, added: 3, files: 1 });
  const s = await tools.show(null, l.commits.find((c) => c.subject === "feat")!.hash);
  expect(s.body).toBe("Body line one.\nBody line two.\n");
  expect(s.commit).toMatchObject({ subject: "feat", added: 3 });
});

test("branches: upstream tracking, agent branches with their agent and lines, order, in use", async () => {
  const { project, bare } = await withRemote();
  const { tools, rows, inUse } = mk(project, { branchLines: () => new Map([["metal/run-1/developer-1", { added: 5, removed: 1 }]]) });
  w(project, "l.txt", "l\n");
  await g(project, "add", "-A");
  await g(project, "commit", "-m", "local");
  const other = await clone(bare);
  w(other, "o.txt", "o\n");
  await g(other, "add", "-A");
  await g(other, "commit", "-m", "theirs");
  await g(other, "push");
  await tools.fetch();
  const { branch, path } = await worktree(project, rows);
  w(path, "n.txt", "n\n");
  await g(path, "add", "-A");
  await g(path, "commit", "-m", "agent work");
  inUse.add(branch);
  await g(project, "branch", "release/1");
  const b = GitBranches.parse(await tools.branches());
  expect(b).toMatchObject({ current: "main", detached: false, remotes: ["origin"], truncated: false });
  expect(b.branches.map((x) => x.name)).toEqual(["main", branch, "release/1"]);
  expect(b.branches[0]).toMatchObject({ current: true, upstream: "origin/main", ahead: 1, behind: 1, aheadOfBase: null, agentId: null, lines: null, worktreePath: null });
  expect(b.branches[1]).toMatchObject({ agentId: "a1.2", agentName: "Developer #1", base: "main", aheadOfBase: 1, inUse: true, lines: { added: 5, removed: 1 }, lastCommit: { subject: "agent work" } });
  expect(b.branches[1]!.worktreePath).toBe(path);
  expect(b.branches[2]).toMatchObject({ upstream: null, ahead: 0, behind: 0, inUse: false });
});

// ---- switch and create ---------------------------------------------------------------------------------------------------------------------

test("switch: success, a refusal that names the files, no guessing of remote names; create: invalid, reserved, existing, in flight", async () => {
  const project = await repo(join(base, "p"), { "a.txt": "main\n" });
  await g(project, "checkout", "-q", "-b", "other");
  w(project, "a.txt", "other\n");
  await g(project, "commit", "-qam", "other");
  await g(project, "checkout", "-q", "main");
  let flight = false;
  const { tools } = mk(project, { editsInFlight: () => flight });
  w(project, "a.txt", "dirty\n");
  expect(await rejects(tools.switchTo("other"))).toBe("Switching would overwrite your uncommitted changes in: a.txt. Commit or discard them first.");
  await g(project, "checkout", "-q", "--", "a.txt");
  const r = await tools.switchTo("other");
  expect(r.summary).toMatchObject({ branch: "other" });
  GitSummaryResult.parse(r);
  expect(await rejects(tools.switchTo("-f"))).toMatch(/^bad branch name/);
  expect(await rejects(tools.switchTo("nope"))).toMatch(/^git switch failed/);
  expect((await tools.createBranch("feature/x", null)).summary.branch).toBe("feature/x");
  expect((await tools.createBranch("from-main", "main")).summary.branch).toBe("from-main");
  expect(await g(project, "rev-parse", "main")).toBe(await g(project, "rev-parse", "HEAD"));
  expect(await rejects(tools.createBranch("bad name", null))).toBe('"bad name" is not a valid branch name.');
  expect(await rejects(tools.createBranch("a..b", null))).toMatch(/not a valid branch name/);
  expect(await rejects(tools.createBranch("metal/run-9/x", null))).toMatch(/reserved for agents/);
  expect(await rejects(tools.createBranch("other", null))).toBe("A branch named other already exists.");
  flight = true;
  expect(await rejects(tools.switchTo("main"))).toMatch(/editing a file in this folder right now/);
  expect(await rejects(tools.createBranch("zzz", null))).toMatch(/editing a file/);
  expect((await g(project, "symbolic-ref", "--short", "HEAD")).trim()).toBe("from-main");
});

// ---- the remote ----------------------------------------------------------------------------------------------------------------------------

test("fetch, pull (fast-forward only: up to date, one commit, diverged) and the no-remote error", async () => {
  const { project, bare } = await withRemote();
  const { tools } = mk(project);
  expect(await tools.pull()).toMatchObject({ outcome: "up_to_date", commits: 0 });
  const other = await clone(bare);
  w(other, "c.txt", "c\n");
  await g(other, "add", "-A");
  await g(other, "commit", "-m", "theirs");
  await g(other, "push");
  const before = (await g(project, "rev-parse", "HEAD")).trim();
  const r = GitPullResult.parse(await tools.pull());
  expect(r).toMatchObject({ outcome: "fast_forward", commits: 1, summary: { ahead: 0, behind: 0 } });
  expect((await g(project, "rev-parse", "HEAD")).trim()).not.toBe(before);
  expect(existsSync(join(project, "c.txt"))).toBe(true);
  expect(r.summary.fetchedAt).not.toBeNull();
  // Both sides moved: the pull fails with the sentence and changes nothing.
  w(project, "mine.txt", "m\n");
  await g(project, "add", "-A");
  await g(project, "commit", "-m", "mine");
  w(other, "d.txt", "d\n");
  await g(other, "add", "-A");
  await g(other, "commit", "-m", "more theirs");
  await g(other, "push");
  const head = (await g(project, "rev-parse", "HEAD")).trim();
  expect(await rejects(tools.pull())).toBe("cannot fast-forward: main and origin/main have both moved. Merge or rebase in a terminal; Metal only fast-forwards.");
  expect((await g(project, "rev-parse", "HEAD")).trim()).toBe(head);
  expect((await g(project, "log", "--merges", "--format=%H")).trim()).toBe("");
  // No remote.
  const solo = await repo(join(base, "solo"));
  const { tools: st } = mk(solo);
  for (const p of [() => st.fetch(), () => st.pull(), () => st.push(null)]) expect(await rejects(p)).toBe(NO_REMOTE);
  // A branch without upstream cannot be pulled.
  await g(project, "checkout", "-q", "-b", "local-only");
  expect(await rejects(tools.pull())).toBe("local-only has no upstream. Set one with: git branch --set-upstream-to=origin/local-only");
});

test("push: to the bare remote, rejected when the remote is ahead (never forced), -u with one remote, an error with two remotes, detached", async () => {
  const { project, bare } = await withRemote();
  const { tools } = mk(project);
  w(project, "p1.txt", "1\n");
  await g(project, "add", "-A");
  await g(project, "commit", "-m", "p1");
  w(project, "p2.txt", "2\n");
  await g(project, "add", "-A");
  await g(project, "commit", "-m", "p2");
  const pushed = GitPushResult.parse(await tools.push(null));
  expect(pushed).toMatchObject({ pushed: 2, upstream: "origin/main", setUpstream: false, summary: { ahead: 0, behind: 0 } });
  expect((await g(bare, "log", "-1", "--format=%s", "main")).trim()).toBe("p2");
  expect(await tools.push(null)).toMatchObject({ pushed: 0 });
  // The remote moved: rejected, and the remote is unchanged.
  const other = await clone(bare);
  w(other, "o.txt", "o\n");
  await g(other, "add", "-A");
  await g(other, "commit", "-m", "theirs");
  await g(other, "push");
  w(project, "p3.txt", "3\n");
  await g(project, "add", "-A");
  await g(project, "commit", "-m", "p3");
  const msg = await rejects(tools.push(null));
  expect(msg).toMatch(/^push rejected: origin\/main has commits you do not have\. Pull first \(Metal never forces a push\)\. git said: .*rejected/);
  expect((await g(bare, "log", "-1", "--format=%s", "main")).trim()).toBe("theirs");
  // -u on a new branch with one remote.
  await g(project, "checkout", "-q", "-b", "topic");
  w(project, "t.txt", "t\n");
  await g(project, "add", "-A");
  await g(project, "commit", "-m", "t");
  expect(await tools.push(null)).toMatchObject({ upstream: "origin/topic", setUpstream: true, pushed: 2 });
  expect((await g(project, "rev-parse", "--abbrev-ref", "topic@{upstream}")).trim()).toBe("origin/topic");
  // Two remotes and no origin or upstream.
  const second = join(base, "second.git");
  await g(base, "init", "--bare", second);
  await g(project, "remote", "rename", "origin", "alpha");
  await g(project, "remote", "add", "beta", second);
  await g(project, "checkout", "-q", "-b", "lonely");
  expect(await rejects(tools.push(null))).toBe("lonely has no upstream and there is more than one remote. Set one with: git push -u <remote> lonely");
  // With an origin among them, the push goes there.
  await g(project, "remote", "rename", "alpha", "origin");
  expect(await tools.push(null)).toMatchObject({ upstream: "origin/lonely", setUpstream: true });
  // Detached.
  await g(project, "checkout", "-q", "--detach");
  expect(await rejects(tools.push(null))).toBe("HEAD is detached. Switch to a branch to push.");
  expect(await rejects(tools.pull())).toBe("HEAD is detached. Switch to a branch to pull.");
});

/** A stub `gh` that records its calls and answers from files next to it. */
function stubGh(dir: string, o: { auth?: boolean; existing?: string; create?: string } = {}) {
  mkdirSync(dir, { recursive: true });
  const script = `#!/bin/sh
d="$(dirname "$0")"
echo "$*" >> "$d/calls.log"
case "$1 $2" in
  "--version "*) echo "gh version 2.0.0"; exit 0;;
  "auth status") ${o.auth === false ? "echo 'not logged in' >&2; exit 1" : "exit 0"};;
  "pr view") ${o.existing ? `echo "${o.existing}"; exit 0` : "echo 'no pull requests found' >&2; exit 1"};;
  "pr create") cat > "$d/body.txt"; ${o.create ? `echo "Creating pull request..." >&2; echo "${o.create}"; exit 0` : "echo 'boom' >&2; exit 1"};;
esac
exit 2
`;
  const path = join(dir, "gh");
  writeFileSync(path, script);
  chmodSync(path, 0o755);
  return { path, calls: () => (existsSync(join(dir, "calls.log")) ? readFileSync(join(dir, "calls.log"), "utf8").trim().split("\n") : []), body: () => readFileSync(join(dir, "body.txt"), "utf8") };
}

test("pull request through gh: missing, not signed in, an existing one, and a new one that pushes first with the body on stdin", async () => {
  const { project, bare } = await withRemote();
  const { tools: none } = mk(project, { gh: () => null });
  expect(await rejects(none.pr(null, "main", "T", "B", false))).toBe(GH_MISSING);

  const out = stubGh(join(base, "gh1"), { auth: false });
  const { tools: out1 } = mk(project, { gh: () => out.path });
  expect(await rejects(out1.pr(null, "main", "T", "B", false))).toBe(GH_NOT_SIGNED_IN);
  expect(out.calls()).toEqual(["--version", "auth status"]);

  await g(project, "checkout", "-q", "-b", "feature");
  w(project, "f.txt", "f\n");
  await g(project, "add", "-A");
  await g(project, "commit", "-m", "f");
  const ex = stubGh(join(base, "gh2"), { existing: "https://github.com/me/harbor/pull/7" });
  const { tools: t2 } = mk(project, { gh: () => ex.path });
  const existing = GitPrResult.parse(await t2.pr(null, "main", "T", "B", false));
  expect(existing).toEqual({ url: "https://github.com/me/harbor/pull/7", existed: true, pushed: true }); // the branch was not on the remote
  expect((await g(bare, "branch", "--list", "feature")).trim()).toBe("feature");

  const cr = stubGh(join(base, "gh3"), { create: "https://github.com/me/harbor/pull/58" });
  const { tools: t3 } = mk(project, { gh: () => cr.path });
  w(project, "g.txt", "g\n");
  await g(project, "add", "-A");
  await g(project, "commit", "-m", "g");
  const body = "- RedisStore: INCR + EXPIRE in one MULTI\n- Add TTL jitter\n";
  const made = await t3.pr(null, "main", "Redis-backed rate limit counters", body, true);
  expect(made).toEqual({ url: "https://github.com/me/harbor/pull/58", existed: false, pushed: true });
  expect(cr.calls()).toEqual(["--version", "auth status", "pr view feature --json url -q .url", "pr create --head feature --base main --title Redis-backed rate limit counters --body-file - --draft"]);
  expect(cr.body()).toBe(body);
  // Nothing new to push the second time.
  const again = await t3.pr(null, "main", "T", "b", false);
  expect(again.pushed).toBe(false);
  // gh create fails: its first line is the error.
  const bad = stubGh(join(base, "gh4"), {});
  const { tools: t4 } = mk(project, { gh: () => bad.path });
  expect(await rejects(t4.pr(null, "main", "T", "b", false))).toBe("gh pr create failed: boom");
  expect(await rejects(t4.pr(null, "main", "  ", "b", false))).toBe("A pull request needs a title.");
});

test("pull request for a local branch that is not checked out and has no worktree: pushed from the project folder, no worktree needed", async () => {
  const { project, bare } = await withRemote();
  await g(project, "checkout", "-q", "-b", "side");
  w(project, "s.txt", "s\n");
  await g(project, "add", "-A");
  await g(project, "commit", "-m", "s");
  await g(project, "checkout", "-q", "main");
  const cr = stubGh(join(base, "gh5"), { create: "https://github.com/me/harbor/pull/9" });
  const { tools } = mk(project, { gh: () => cr.path });
  const made = await tools.pr("side", "main", "Side work", "", false);
  expect(made).toEqual({ url: "https://github.com/me/harbor/pull/9", existed: false, pushed: true });
  expect((await g(bare, "branch", "--list", "side")).trim()).toBe("side");
  expect(cr.calls().at(-1)).toBe("pr create --head side --base main --title Side work --body-file -");
  expect((await g(project, "branch", "--show-current")).trim()).toBe("main"); // the checkout did not move
  expect(await rejects(tools.pr("nope", "main", "T", "", false))).toBe("There is no branch named nope.");
});

// ---- time, events, safety ------------------------------------------------------------------------------------------------------------------

test("a command that takes too long is killed and the error says so (the timeout is injected)", async () => {
  const project = await repo();
  const stub = join(base, "slowgit");
  writeFileSync(stub, "#!/bin/sh\nexec sleep 5\n");
  chmodSync(stub, 0o755);
  const { tools } = mk(project, { gitBinary: stub, timeouts: { read: 300, local: 300, remote: 300 } });
  const t0 = Date.now();
  const msg = await rejects(tools.status(null));
  expect(msg).toMatch(/^git rev-parse timed out after 0\.3 s and was stopped\.$/);
  expect(Date.now() - t0).toBeLessThan(3000);
});

test("the summary poll emits git.updated after a write and only when something changed", async () => {
  const project = await repo();
  const events: Event[] = [];
  const queue = new GitQueue();
  const svc = new GitService({ project, emit: (e) => void events.push(e), log: () => {}, queue, worktrees: () => [], busy: () => false });
  const { tools } = mk(project, { queue, service: () => svc });
  await svc.refresh();
  await svc.refresh();
  expect(events).toEqual([]);
  w(project, "n.txt", "n\n");
  await tools.stage(null, [file("n.txt")]);
  const ups = events.filter((e) => e.event === "git.updated") as any[];
  expect(ups.length).toBeGreaterThanOrEqual(1);
  expect(ups.at(-1).summary).toMatchObject({ dirty: 1, staged: 1 });
  expect(ups.at(-1).changed).toEqual([null]);
  const n = events.length;
  await tools.refresh();
  expect(events.length).toBe(n);
  for (const e of events) Event.parse(e);
  svc.stop();
});

test("the summary poll also sees what only the Changes view shows: a further edit of a listed file, a new or changed untracked file", async () => {
  const project = await repo();
  w(project, "a.txt", "one\n");
  await g(project, "add", "-A");
  await g(project, "commit", "-m", "a");
  w(project, "a.txt", "two\n");
  const events: Event[] = [];
  const svc = new GitService({ project, emit: (e) => void events.push(e), log: () => {}, queue: new GitQueue(), worktrees: () => [], busy: () => false });
  await svc.refresh();
  const count = () => events.filter((e) => e.event === "git.updated").length;
  await svc.refresh();
  expect(count()).toBe(0);
  w(project, "a.txt", "two\nthree\n"); // still just ` M`
  await svc.refresh();
  expect(count()).toBe(1);
  w(project, "new.txt", "x\n"); // untracked
  await svc.refresh();
  expect(count()).toBe(2);
  w(project, "new.txt", "x\ny\nz\n");
  await svc.refresh();
  expect(count()).toBe(3);
  await svc.refresh();
  expect(count()).toBe(3);
  svc.stop();
});

test("the fixtures of batch 2 parse as requests, responses and results, and the requests round trip", () => {
  const dir = resolve(import.meta.dir, "..", "..", "fixtures", "protocol");
  const read = (f: string) => JSON.parse(readFileSync(join(dir, f), "utf8"));
  for (const f of [
    "request.git_status.json", "request.git_status.worktree.json", "request.git_diff.json", "request.git_show.json", "request.git_stage.json", "request.git_unstage.json",
    "request.git_commit.json", "request.git_discard.json", "request.git_log.json", "request.git_log.next.json", "request.git_branches.json", "request.git_switch.json",
    "request.git_branch_create.json", "request.git_fetch.json", "request.git_pull.json", "request.git_push.json", "request.git_pr.json", "request.git_refresh.json",
  ]) {
    const v = read(f);
    expect(Request.parse(v), f).toEqual(v);
  }
  const results: [string, { parse: (v: unknown) => unknown }][] = [
    ["response.git_status.json", GitStatus], ["response.git_status.worktree.json", GitStatus], ["response.git_status.no_repo.json", GitStatus], ["response.git_status.detached.json", GitStatus],
    ["response.git_diff.json", GitDiff], ["response.git_diff.binary.json", GitDiff], ["response.git_diff.truncated.json", GitDiff], ["response.git_show.json", GitShow],
    ["response.git_stage.json", GitStatus], ["response.git_unstage.json", GitStatus], ["response.git_commit.json", GitCommitResult], ["response.git_discard.json", GitDiscardResult],
    ["response.git_log.json", GitLog], ["response.git_log.page.json", GitLog], ["response.git_branches.json", GitBranches], ["response.git_switch.json", GitSummaryResult],
    ["response.git_branch_create.json", GitSummaryResult], ["response.git_fetch.json", GitSummaryResult], ["response.git_pull.json", GitPullResult], ["response.git_push.json", GitPushResult],
    ["response.git_pr.json", GitPrResult],
  ];
  for (const [f, schema] of results) {
    const v = read(f);
    expect(Response.parse(v), f).toEqual(v);
    expect(schema.parse(v.result), f).toEqual(v.result); // nothing is dropped, nothing is missing
  }
  for (const f of ["gh_missing", "git_branch_in_use", "git_discard_unlisted", "git_pull_diverged", "git_push_rejected"]) {
    const v = read(`response.error.${f}.json`);
    expect(Response.parse(v)).toMatchObject({ ok: false });
  }
  // The sentences of the error fixtures are the ones the code sends.
  expect(read("response.error.gh_missing.json").error).toBe(GH_MISSING);
  expect(Event.parse(read("event.git_updated.json")).event).toBe("git.updated");
  expect(read("request.git_log.json").params.limit).toBe(50);
  expect(read("response.git_diff.json").result.hash).toMatch(/^[0-9a-f]{12}$/);
});

test("through the orchestrator: the shared-checkout agent is a working agent of the folder, its in-flight edit blocks a switch, and its edit marks the file", async () => {
  const dir = await repo(join(base, "proj"));
  const cfg = join(base, "config");
  mkdirSync(join(dir, ".metal", "roles"), { recursive: true });
  mkdirSync(cfg, { recursive: true });
  writeFileSync(join(cfg, "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  writeFileSync(join(dir, ".metal", "roles", "master.md"), `---\ntitle: Master\nmodel: sonnet\nisolation: none\n---\nYou are the master.\n`);
  const saved = Object.fromEntries(["METAL_CONFIG_DIR", "METAL_PRICES_FILE", "METAL_REGISTRY_FILE"].map((k) => [k, process.env[k]]));
  process.env.METAL_CONFIG_DIR = cfg;
  process.env.METAL_PRICES_FILE = join(base, "no-prices.toml");
  process.env.METAL_REGISTRY_FILE = join(base, "no-registry.toml");
  const spy = spyOn(AgentSession.prototype as any, "openSession").mockImplementation(() => ({ [Symbol.asyncIterator]: () => ({ next: () => new Promise<never>(() => {}) }), close() {}, interrupt: async () => {} }));
  const events: Event[] = [];
  const o = new Orchestrator((e) => events.push(e), {
    probe: async (_a, s) => {
      s.ok = true;
      s.checked = true;
    },
    throttle: { usageMs: 10_000, linesMs: 0, syncMs: 10_000, gitPollMs: { idle: 60_000, busy: 60_000 } },
  });
  try {
    expect(await rejects(Promise.resolve().then(() => o.git()))).toMatch(/open a project/);
    o.openProject(dir);
    await o.ready();
    await o.sendToMaster("go");
    const a = ((o as any).agents as Map<string, AgentSession>).get("a1.1")! as any;
    const st = await o.git().status(null);
    expect(st.workingAgents.map((x) => x.name)).toEqual(["Master"]);
    // An Edit that has been asked for but has not answered yet.
    a.handle({ type: "assistant", parent_tool_use_id: null, uuid: "u1", message: { id: "m1", content: [{ type: "tool_use", id: "t1", name: "Edit", input: { file_path: join(dir, "a.txt"), old_string: "l1\n", new_string: "L1\n" } }] } });
    expect(await rejects(o.git().createBranch("x", null))).toMatch(/editing a file/);
    w(dir, "a.txt", "L1\n" + lines(20).slice(3));
    a.handle({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: "t1", is_error: false, content: "ok" }] } });
    expect((await o.git().status(null)).files[0]).toMatchObject({ path: "a.txt", agents: ["Master"] });
    expect((await o.git().createBranch("x", null)).summary.branch).toBe("x");
    const c = await o.git().stage(null, [file("a.txt")]).then(() => o.git().commit(null, "by the user"));
    expect(c.commit.authorKind).toBe("user");
    expect((o as any).store.database.query("SELECT kind, role FROM line_commits WHERE hash = ?").get(c.commit.hash)).toEqual({ kind: "user", role: "you" });
    for (const e of events) Event.parse(e);
  } finally {
    spy.mockRestore();
    for (const [k, v] of Object.entries(saved)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
    o.shutdown();
  }
});

test("none of the forbidden flags and commands of rule 1 ever reached the runner during this file", () => {
  expect(calls.length).toBeGreaterThan(100);
  const FORBIDDEN_WORDS = new Set(["reset", "clean", "rebase", "cherry-pick", "stash", "gc", "mirror", "bisect"]);
  const FORBIDDEN_FLAGS = ["--force", "--force-with-lease", "--hard", "--tags", "--mirror", "--all", "--delete", "-D", "-d", "--no-verify", "--amend", "--discard-changes", "--detach", "-C"];
  for (const { binary, args } of calls) {
    const text = `${binary} ${args.join(" ")}`;
    expect(Array.isArray(args), text).toBe(true);
    const cmd = args.find((a) => !a.startsWith("-"));
    // Nothing but --no-optional-locks stands before the command: no `-c` that changes how git behaves.
    for (const a of args.slice(0, args.indexOf(cmd ?? ""))) expect(a, text).toBe("--no-optional-locks");
    expect(FORBIDDEN_WORDS.has(cmd ?? ""), text).toBe(false);
    for (const f of FORBIDDEN_FLAGS) expect(args.includes(f), `${f} in ${text}`).toBe(false);
    if (args.includes("-f")) expect(cmd === "rm" && args.includes("-q"), `-f only for git rm of a discarded file: ${text}`).toBe(true);
    if (cmd === "worktree") expect(args.includes("remove"), text).toBe(false);
    if (cmd === "branch") throw new Error(`the git tools never run git branch: ${text}`);
    if (cmd === "config") expect(args.includes("--get"), text).toBe(true);
    if (cmd === "push") {
      expect(args.some((a) => a.startsWith("+")), text).toBe(false);
      expect(args.filter((a) => !a.startsWith("-")).length, text).toBeLessThanOrEqual(3); // push <remote> <one refspec>
    }
    if (cmd === "merge") expect(args.includes("--ff-only"), text).toBe(true);
    for (const a of args) if (a.includes("\n") && cmd !== "commit") expect(a.startsWith("--format"), text).toBe(true);
  }
  // The git tools never use a shell: the runner takes an array and spawns the program directly.
  expect(readFileSync(resolve(import.meta.dir, "..", "src", "git-tools.ts"), "utf8")).not.toMatch(/shell:\s*true|sh -c|bash -c|execSync|child_process/);
});
