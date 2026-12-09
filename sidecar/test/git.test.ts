import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { GitQueue, GitService, NO_REPOSITORY, computeSummary, parseStatusV2 } from "../src/git";
import { Event, GitSummary, Request, Response, Snapshot, Worktree } from "../src/protocol";
import { git } from "../src/worktree";

// The minimal git summary of the project folder (round 3, part 3): parsing, a scratch repository, and when git.updated goes out.

let base: string;
beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-git-"));
});
afterEach(() => rmSync(base, { recursive: true, force: true }));

async function g(cwd: string, ...args: string[]) {
  const r = await git(cwd, ["-c", "user.name=T", "-c", "user.email=t@example.com", ...args]);
  if (r.code !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr}`);
}
async function repo(dir = join(base, "p")) {
  mkdirSync(dir, { recursive: true });
  await g(dir, "init", "-b", "main");
  writeFileSync(join(dir, "a.txt"), "1\n");
  await g(dir, "add", "-A");
  await g(dir, "commit", "-m", "base");
  return dir;
}

test("parseStatusV2: branch header, ahead and behind, dirty and staged counts, renames, a detached head, an unborn branch", () => {
  const out = [
    "# branch.oid 3b1f6c0aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "# branch.head main",
    "# branch.upstream origin/main",
    "# branch.ab +2 -1",
    "1 M. N... 100644 100644 100644 aaa bbb staged.txt",
    "1 .M N... 100644 100644 100644 aaa bbb unstaged.txt",
    "2 R. N... 100644 100644 100644 aaa bbb R100 new name.txt",
    "old name.txt",
    "u UU N... 1 2 3 4 aaa bbb ccc conflict.txt",
    "? untracked.txt",
    "",
  ].join("\0");
  expect(parseStatusV2(out)).toEqual({ oid: "3b1f6c0aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", branch: "main", detached: false, upstream: "origin/main", ahead: 2, behind: 1, dirty: 4, staged: 2 });
  expect(parseStatusV2("# branch.oid (initial)\0# branch.head main\0")).toMatchObject({ oid: null, branch: "main", dirty: 0 });
  expect(parseStatusV2("# branch.oid abc\0# branch.head (detached)\0")).toMatchObject({ branch: null, detached: true });
});

test("computeSummary on a scratch repository: clean, dirty and staged, in the middle of a merge; and where there is no repository", async () => {
  const dir = await repo();
  const clean = (await computeSummary(dir)).summary;
  GitSummary.parse(clean);
  expect(clean).toMatchObject({ repo: true, reason: null, branch: "main", detached: false, upstream: null, ahead: 0, behind: 0, remote: null, dirty: 0, staged: 0, operation: null });
  expect(clean.head).toMatch(/^[0-9a-f]{7}$/);
  writeFileSync(join(dir, "a.txt"), "1\n2\n");
  writeFileSync(join(dir, "b.txt"), "b\n");
  await g(dir, "add", "b.txt");
  expect((await computeSummary(dir)).summary).toMatchObject({ dirty: 2, staged: 1 });
  await g(dir, "add", "-A");
  await g(dir, "commit", "-m", "two");
  await g(dir, "checkout", "-b", "other", "HEAD~1");
  writeFileSync(join(dir, "a.txt"), "x\n");
  await g(dir, "commit", "-am", "other");
  await g(dir, "checkout", "main");
  await git(dir, ["merge", "other"]); // conflicts in a.txt: the merge stays open
  expect((await computeSummary(dir)).summary).toMatchObject({ operation: "merge" });
  const none = join(base, "plain");
  mkdirSync(none);
  const s = (await computeSummary(none)).summary;
  GitSummary.parse(s);
  expect(s).toMatchObject({ repo: false, reason: NO_REPOSITORY, branch: null, head: null, dirty: 0 });
  expect(typeof s.ghInstalled).toBe("boolean");
});

test("GitService: the first compute is silent, an unchanged repository sends nothing, a change sends git.updated once with what changed", async () => {
  const dir = await repo();
  const events: Event[] = [];
  const wt = join(base, "wt");
  await g(dir, "worktree", "add", "-b", "metal/run-1/dev-1", wt);
  const svc = new GitService({ project: dir, emit: (e) => events.push(e), log: () => {}, queue: new GitQueue(), worktrees: () => [{ branch: "metal/run-1/dev-1", path: wt }], busy: () => false, pollMs: { idle: 60_000, busy: 60_000 } });
  const first = await svc.refresh();
  expect(first.branch).toBe("main");
  expect(svc.summary()).toEqual(first);
  expect(events).toEqual([]);
  await svc.refresh();
  await Promise.all([svc.refresh(), svc.refresh()]); // overlapping calls share one run
  expect(events).toEqual([]);
  writeFileSync(join(dir, "a.txt"), "changed\n");
  await svc.refresh();
  expect(events).toHaveLength(1);
  const e = events[0]!;
  Event.parse(e);
  if (e.event !== "git.updated") throw new Error("wrong event");
  expect(e.summary.dirty).toBe(1);
  expect(e.changed).toEqual([null]);
  await svc.refresh();
  expect(events).toHaveLength(1);
  // A tracked change in a watched worktree names that branch alone, though the summary of the project did not change.
  writeFileSync(join(wt, "a.txt"), "in the worktree\n");
  await svc.refresh();
  expect(events).toHaveLength(2);
  expect((events[1] as any).changed).toEqual(["metal/run-1/dev-1"]);
  // A folder that stops being a repository is a summary with a reason, and is sent.
  rmSync(join(dir, ".git"), { recursive: true, force: true });
  await svc.refresh();
  expect((events.at(-1) as any).summary).toMatchObject({ repo: false, reason: NO_REPOSITORY });
  svc.stop();
});

test("the batch 1 fixtures parse, round trip, and agree: Σ agents = run totals in the snapshot, the worktree extras are optional", () => {
  const dir = resolve(import.meta.dir, "..", "..", "fixtures", "protocol");
  const read = (f: string) => JSON.parse(readFileSync(join(dir, f), "utf8"));
  const names = [
    "event.usage_updated.json", "event.lines_updated.json", "event.lines_updated.stale.json", "event.git_updated.json", "event.worktrees_updated.lines.json",
    "request.usage_report.json", "response.usage_report.json", "request.usage_export.json", "response.usage_export.json",
    "request.usage_prices.json", "response.usage_prices.json", "request.lines_report.json", "response.lines_report.json",
    "files/prices.example.toml", "files/usage_export.example.csv",
  ];
  for (const n of names) expect(() => readFileSync(join(dir, n)), n).not.toThrow();
  const snap = Snapshot.parse(read("response.snapshot.json").result);
  const u = snap.usage!;
  const sum = (k: "input" | "output" | "cacheRead" | "cacheWrite" | "turns") => u.agents.reduce((n, a) => n + a.totals[k], 0);
  for (const k of ["input", "output", "cacheRead", "cacheWrite", "turns"] as const) expect(sum(k), k).toBe(u.run.totals[k]);
  expect(snap.git).toMatchObject({ repo: true, branch: "main" });
  expect(snap.lines!.projectFolder).toBeDefined();
  // Parsing keeps every key of the fixtures (a round trip drops nothing); the event sends only the agents that changed.
  for (const n of names.filter((f) => f.endsWith(".json"))) {
    const v = read(n);
    const schema = n.startsWith("request.") ? Request : n.startsWith("response.") ? Response : Event;
    expect(schema.parse(v), n).toEqual(v);
  }
  const wt = Event.parse(read("event.worktrees_updated.lines.json"));
  if (wt.event !== "worktrees.updated") throw new Error("wrong event");
  expect(wt.worktrees[0]).toMatchObject({ files: 4, added: 214, removed: 38 });
  expect(wt.worktrees[0]!.unmergedCommits![0]!.short).toBe("a41c9e2");
  // Older worktree lists carry none of the extras.
  const old = Worktree.parse({ branch: "b", path: "/p", base: "main", agentId: "a1", agent: "X", state: "active", ahead: 0, dirty: false });
  expect(old.files).toBeUndefined();
});
