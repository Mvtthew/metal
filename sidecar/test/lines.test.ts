import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { Database } from "bun:sqlite";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { DIFF_LINE_CAP, LinesTracker, countBase, diffCounts, editCounts, lineCount, parseLog, parseNumstat, parseReflog, reflogKind, textLines, treeFigure, untrackedLines, type ReflogEntry } from "../src/lines";
import { Orchestrator } from "../src/orchestrator";
import { Event as EventSchema, LinesLive, LinesReport, LinesReportParams, Snapshot, type Event } from "../src/protocol";
import { Store } from "../src/store";
import { Ledger } from "../src/usage-ledger";
import { WorktreeManager, git } from "../src/worktree";

// Lines changed: counting, the worktree figure on scratch repositories, edits of shared-checkout agents, commit history, the report.

let base: string;
let project: string;
let saved: Record<string, string | undefined>;
const spies: { mockRestore(): void }[] = [];
const ENV = ["METAL_CONFIG_DIR", "METAL_PRICES_FILE", "METAL_REGISTRY_FILE"];

async function g(cwd: string, ...args: string[]) {
  const r = await git(cwd, ["-c", "user.name=Test", "-c", "user.email=test@example.com", ...args]);
  if (r.code !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr}`);
  return r.stdout;
}

const lines = (n: number, prefix = "l") => Array.from({ length: n }, (_, i) => `${prefix}${i + 1}`).join("\n") + "\n";

async function commitAll(cwd: string, message: string) {
  await g(cwd, "add", "-A");
  await g(cwd, "commit", "-m", message);
}

beforeEach(async () => {
  base = mkdtempSync(join(tmpdir(), "metal-lines-"));
  project = join(base, "project");
  mkdirSync(project);
  saved = Object.fromEntries(ENV.map((k) => [k, process.env[k]]));
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_PRICES_FILE = join(base, "no-prices.toml");
  process.env.METAL_REGISTRY_FILE = join(base, "no-registry.toml");
});

afterEach(() => {
  for (const s of spies.splice(0)) s.mockRestore();
  for (const k of ENV) {
    if (saved[k] === undefined) delete process.env[k];
    else process.env[k] = saved[k];
  }
  rmSync(base, { recursive: true, force: true });
});

/** A repository on main with a.txt (1 line) and old.txt (5 lines). */
async function repo() {
  await g(project, "init", "-b", "main");
  await g(project, "config", "user.name", "Test");
  await g(project, "config", "user.email", "test@example.com");
  writeFileSync(join(project, "a.txt"), "one\n");
  writeFileSync(join(project, "old.txt"), lines(5, "o"));
  writeFileSync(join(project, ".gitignore"), ".metal/\n");
  await commitAll(project, "base");
}

function setup() {
  const store = new Store(project);
  const events: Event[] = [];
  const logs: string[] = [];
  const open = new Set<string>();
  const roles = new Map<string, string>([["a1.2", "developer"]]);
  const tracker = new LinesTracker({
    db: store.database,
    project,
    runId: store.runId,
    emit: (e) => events.push(e),
    log: (_l, m) => logs.push(m),
    ledger: () => null,
    syncNow: () => {},
    roleOf: (id) => roles.get(id) ?? "",
    roleTitle: (r) => (r === "developer" ? "Developer" : null),
    throttleMs: 0,
  });
  const mgr = new WorktreeManager(project, {
    runId: store.runId,
    store: null,
    inUse: (b) => open.has(b),
    measure: async (row, i) => tracker.measure(row, i),
    beforeEnd: async (row, i) => tracker.finalize(row, i),
  });
  return { store, events, logs, open, tracker, mgr };
}

// ---- counting ---------------------------------------------------------------

test("lineCount and diffCounts on small cases", () => {
  expect([lineCount(""), lineCount("a"), lineCount("a\n"), lineCount("a\nb"), lineCount("a\n\nb\n")]).toEqual([0, 1, 1, 2, 3]);
  expect(textLines("a\nb\n")).toEqual(["a", "b"]);
  expect(diffCounts("", "a\nb\n")).toEqual({ added: 2, removed: 0 });
  expect(diffCounts("a\nb\n", "")).toEqual({ added: 0, removed: 2 });
  expect(diffCounts("a\nb\nc\n", "a\nb\nc\n")).toEqual({ added: 0, removed: 0 });
  expect(diffCounts("a\nb\nc\n", "a\nX\nc\n")).toEqual({ added: 1, removed: 1 });
  expect(diffCounts("a\nb\nc\nd\n", "b\nd\ne\n")).toEqual({ added: 1, removed: 2 }); // the longest common subsequence is b, d
  expect(diffCounts("a\nb\n", "b\na\n")).toEqual({ added: 1, removed: 1 });
  expect(diffCounts("same\n", "same")).toEqual({ added: 0, removed: 0 }); // a final newline is not a line
});

test("diffCounts above 5000 lines on either side counts everything as removed and added", () => {
  const big = lines(DIFF_LINE_CAP + 1);
  expect(diffCounts(big, big)).toEqual({ added: DIFF_LINE_CAP + 1, removed: DIFF_LINE_CAP + 1 });
  expect(diffCounts("x\n", big)).toEqual({ added: DIFF_LINE_CAP + 1, removed: 1 });
  const edge = lines(DIFF_LINE_CAP - 1);
  expect(diffCounts(edge, edge + "extra\n")).toEqual({ added: 1, removed: 0 }); // at the cap it still compares
});

test("editCounts: Edit by line diff, replace_all times the occurrences, Write over an existing file or a new one", () => {
  expect(editCounts("Edit", { old_string: "a\nb\n", new_string: "a\nB\nc\n" }, "a\nb\nx\n")).toEqual({ added: 2, removed: 1 });
  expect(editCounts("Edit", { old_string: "foo", new_string: "bar", replace_all: true }, "foo foo\nfoo\n")).toEqual({ added: 3, removed: 3 });
  expect(editCounts("Edit", { old_string: "foo", new_string: "bar", replace_all: false }, "foo foo\nfoo\n")).toEqual({ added: 1, removed: 1 });
  expect(editCounts("Write", { content: "1\n2\n3\n" }, null)).toEqual({ added: 3, removed: 0 });
  expect(editCounts("Write", { content: "1\n2\n3\n4\n" }, "1\n2\n3\n")).toEqual({ added: 1, removed: 0 });
});

test("parseNumstat and parseLog read git's records", () => {
  expect(parseNumstat("3\t1\tsrc/a b.rs\0-\t-\timg.png\0")).toEqual([
    { path: "src/a b.rs", added: 3, removed: 1, binary: false },
    { path: "img.png", added: 0, removed: 0, binary: true },
  ]);
  const log = `\x1eh1\x1f2026-12-07T10:00:00+01:00\x1fsubject one\n\n3\t1\ta.rs\n-\t-\tb.png\n\x1eh2\x1f2026-12-07T11:00:00+01:00\x1fsecond\x1fme@x.org\n\n10\t0\tc.rs\n`;
  expect(parseLog(log).map((c) => [c.hash, c.subject, c.email, c.added, c.removed, c.files])).toEqual([
    ["h1", "subject one", "", 3, 1, 2],
    ["h2", "second", "me@x.org", 10, 0, 1],
  ]);
});

// ---- a worktree's figure ----------------------------------------------------

test("the figure of a worktree: commits, a staged change, an unstaged one, untracked files, junk and binary files, net against the base", async () => {
  await repo();
  const { store, tracker, mgr } = setup();
  const row = await mgr.create("developer", { id: "a1.2", name: "Developer #1" });
  const w = row.path;
  writeFileSync(join(w, "b.txt"), lines(3, "b"));
  writeFileSync(join(w, "bin.dat"), Buffer.from([1, 2, 0, 3]));
  await commitAll(w, "add b and a binary");
  writeFileSync(join(w, "a.txt"), "one\ntwo\n");
  await commitAll(w, "a gets a line");
  writeFileSync(join(w, "b.txt"), "b1\nb3\n"); // staged: one line of b removed again
  await g(w, "add", "b.txt");
  writeFileSync(join(w, "a.txt"), "one\ntwo\nthree\n"); // unstaged: a third line
  writeFileSync(join(w, "old.txt"), lines(3, "o")); // unstaged: two lines removed
  writeFileSync(join(w, "d.txt"), lines(4, "d")); // untracked
  writeFileSync(join(w, "img.bin"), Buffer.from([0, 1, 2])); // untracked binary
  mkdirSync(join(w, "__pycache__"));
  writeFileSync(join(w, "__pycache__", "m.pyc"), "junk\njunk\n"); // generated junk is not counted
  const i = await mgr.inspect(row.branch);
  expect(i).toMatchObject({ ahead: 2, dirty: true });
  const fig = await tracker.measure(row, i);
  // Against the base: a.txt +2, b.txt +2, d.txt +4, old.txt -2; bin.dat and img.bin are files with no lines.
  expect(fig).toEqual({ files: 6, added: 8, removed: 2, stale: false });
  const live = tracker.live();
  expect(live.branches).toEqual([{ branch: row.branch, agentId: "a1.2", agentName: "Developer #1", base: "main", figure: { added: 8, removed: 2, files: 6, commits: 2, source: "git", stale: false } }]);
  expect(live.run).toEqual({ added: 8, removed: 2, files: 6, commits: 2, branches: 1, source: "git", stale: false });
  expect(live.agents).toEqual([{ agentId: "a1.2", branch: row.branch, figure: { added: 8, removed: 2, files: 6, commits: 2, source: "git", stale: false } }]);
  // The list a worktree is sent in carries the figure and the unmerged commits.
  const listed = (await mgr.list())[0]!;
  expect(listed).toMatchObject({ files: 6, added: 8, removed: 2, ahead: 2 });
  expect(listed.unmergedCommits!.map((c) => c.subject)).toEqual(["a gets a line", "add b and a binary"]);
  expect(listed.unmergedCommits![0]!.hash).toMatch(/^[0-9a-f]{40}$/);
  LinesLive.parse(live);
  store.close();
});

test("a clean worktree is not measured again while its HEAD stays; a dirty one is; a change of HEAD is", async () => {
  await repo();
  const { store, tracker, mgr } = setup();
  const row = await mgr.create("developer", { id: "a1.2", name: "Developer #1" });
  const w = row.path;
  writeFileSync(join(w, "b.txt"), lines(3, "b"));
  await commitAll(w, "b");
  const counted = () => (tracker as any).computations as number;
  expect(await tracker.measure(row, await mgr.inspect(row.branch))).toEqual({ files: 1, added: 3, removed: 0, stale: false });
  const after = counted();
  expect(after).toBe(1);
  await tracker.measure(row, await mgr.inspect(row.branch));
  await tracker.measure(row, await mgr.inspect(row.branch));
  expect(counted()).toBe(after); // nothing changed: the last figure stands
  writeFileSync(join(w, "b.txt"), lines(4, "b"));
  expect(await tracker.measure(row, await mgr.inspect(row.branch))).toEqual({ files: 1, added: 4, removed: 0, stale: false });
  expect(counted()).toBe(after + 1);
  await commitAll(w, "more b");
  await tracker.measure(row, await mgr.inspect(row.branch)); // dirty before, so it is measured again, now clean
  expect(counted()).toBe(after + 2);
  await tracker.measure(row, await mgr.inspect(row.branch));
  expect(counted()).toBe(after + 2);
  writeFileSync(join(w, "c.txt"), "c\n");
  await commitAll(w, "c"); // HEAD moved
  expect(await tracker.measure(row, await mgr.inspect(row.branch))).toEqual({ files: 2, added: 5, removed: 0, stale: false });
  store.close();
});

test("a merge keeps the final figure; commits are recorded once across refreshes and across a --no-ff merge", async () => {
  await repo();
  const { store, tracker, mgr, logs } = setup();
  const row = await mgr.create("developer", { id: "a1.2", name: "Developer #1" });
  const w = row.path;
  writeFileSync(join(w, "b.txt"), lines(3, "b"));
  await commitAll(w, "first");
  writeFileSync(join(w, "old.txt"), lines(2, "o"));
  await commitAll(w, "second");
  const db = store.database;
  await tracker.measure(row, await mgr.inspect(row.branch));
  await tracker.measure(row, await mgr.inspect(row.branch), true);
  expect(db.query("SELECT COUNT(*) AS n FROM line_commits").get()).toEqual({ n: 2 });
  expect(db.query("SELECT subject, kind, run_id, agent_id, role, added, removed, files FROM line_commits ORDER BY subject").all()).toEqual([
    { subject: "first", kind: "agent", run_id: "run-1", agent_id: "a1.2", role: "developer", added: 3, removed: 0, files: 1 },
    { subject: "second", kind: "agent", run_id: "run-1", agent_id: "a1.2", role: "developer", added: 0, removed: 3, files: 1 },
  ]);
  // The merge: the hook measures once more before it acts, then the worktree and its branch are gone.
  await mgr.merge(row.branch);
  await mgr.cleanup(row.branch);
  expect(await mgr.list()).toEqual([]);
  expect(db.query("SELECT branch, added, removed, files, commits, final FROM line_stats").all()).toEqual([{ branch: row.branch, added: 3, removed: 3, files: 2, commits: 2, final: 1 }]);
  const live = tracker.live();
  expect(live.run).toMatchObject({ added: 3, removed: 3, files: 2, commits: 2, branches: 1 });
  // The project folder's commits are looked at: the merged commits are on main now, with the user's e-mail, but stay the agent's.
  // Only the user's own "base" commit is new.
  await tracker.refreshProject();
  expect(db.query("SELECT COUNT(*) AS n FROM line_commits").get()).toEqual({ n: 3 });
  expect(db.query("SELECT subject FROM line_commits WHERE kind = 'agent' ORDER BY subject").all()).toEqual([{ subject: "first" }, { subject: "second" }]);
  expect(logs).toEqual([]);
  store.close();
});

test("the user's commits on the project's branch are recorded under their e-mail, once; other authors are not", async () => {
  await repo();
  const { store, tracker } = setup();
  writeFileSync(join(project, "u.txt"), lines(7, "u"));
  await commitAll(project, "my change");
  writeFileSync(join(project, "x.txt"), "x\n");
  await g(project, "add", "-A");
  await g(project, "-c", "user.email=colleague@example.com", "commit", "-m", "theirs");
  await tracker.refreshProject();
  await tracker.refreshProject();
  const rows = store.database.query("SELECT subject, kind, role, run_id, added FROM line_commits ORDER BY subject").all();
  expect(rows).toEqual([
    { subject: "base", kind: "user", role: "you", run_id: null, added: 7 },
    { subject: "my change", kind: "user", role: "you", run_id: null, added: 7 },
  ]);
  expect(tracker.live().projectFolder).toEqual({ branch: "main", figure: { added: 0, removed: 0, files: 0, commits: 0, source: "git", stale: false } });
  // The folder's own change: tracked and untracked files, not .metal.
  writeFileSync(join(project, "a.txt"), "one\ntwo\n");
  writeFileSync(join(project, "n.txt"), lines(3, "n"));
  mkdirSync(join(project, ".metal", "memory"), { recursive: true });
  writeFileSync(join(project, ".metal", "memory", "note.md"), "# note\n");
  await tracker.refreshProject();
  expect(tracker.live().projectFolder.figure).toMatchObject({ added: 4, removed: 0, files: 2 });
  store.close();
});

test("no repository: zeros, no branch, nothing recorded, nothing thrown", async () => {
  const { store, tracker, events } = setup();
  await tracker.refreshProject();
  expect(tracker.live().projectFolder).toEqual({ branch: null, figure: { added: 0, removed: 0, files: 0, commits: 0, source: "git", stale: false } });
  expect(tracker.live().run).toEqual({ added: 0, removed: 0, files: 0, commits: 0, branches: 0, source: "git", stale: false });
  // A worktree row that does not exist is not measured and does not throw.
  const row = { branch: "metal/run-1/x-1", path: join(base, "nowhere"), base: "main", agent: "X #1", runId: "run-1", agentId: "a1.9" };
  expect(await tracker.measure(row, { ahead: 0, dirty: false })).toBeNull();
  expect(store.database.query("SELECT COUNT(*) AS n FROM line_commits").get()).toEqual({ n: 0 });
  expect(events).toEqual([]);
  const report = await tracker.report(LinesReportParams.parse({ from: "2026-12-01", to: "2026-12-03", bucket: "day", scope: "project", groupBy: "role" }));
  expect(report.buckets).toHaveLength(3);
  expect(report.runs).toEqual([]);
  store.close();
});

// ---- the report -----------------------------------------------------------------

test("report: buckets of every kind with zeros, groups with 'you', runs with merged counted by --is-ancestor", async () => {
  await repo();
  const { store, tracker, mgr } = setup();
  const db = store.database;
  const row = await mgr.create("developer", { id: "a1.2", name: "Developer #1" });
  writeFileSync(join(row.path, "b.txt"), lines(2, "b"));
  await commitAll(row.path, "one");
  writeFileSync(join(row.path, "c.txt"), lines(2, "c"));
  await commitAll(row.path, "two");
  await tracker.measure(row, await mgr.inspect(row.branch));
  // Put the commits on known days (the day is the one recorded when the commit was seen), and add the rest by hand.
  db.query("UPDATE line_commits SET day = '2026-12-02' WHERE subject = 'one'").run();
  db.query("UPDATE line_commits SET day = '2026-12-09' WHERE subject = 'two'").run();
  db.query("INSERT INTO line_commits (hash, kind, run_id, agent_id, agent_name, role, branch, at, day, added, removed, files, subject) VALUES ('u1', 'user', NULL, NULL, NULL, 'you', NULL, 1, '2026-12-06', 10, 4, 1, 'mine')").run();
  db.query("INSERT INTO line_edits (run_id, agent_id, agent_name, role, path, added, removed, at, day) VALUES ('run-1', 'a1.3', 'Tester #1', 'tester', 'x.txt', 7, 2, 1, '2026-12-09')").run();
  db.query("UPDATE runs SET title = 'Rate limiting' WHERE id = 'run-1'").run();
  const p = (over: object) => LinesReportParams.parse({ from: "2026-12-01", to: "2026-12-13", bucket: "day", scope: "project", groupBy: "role", ...over });
  const day = await tracker.report(p({}));
  LinesReport.parse(day);
  expect(day.buckets).toHaveLength(13); // every day, zeros included
  expect(day.buckets.find((b) => b.start === "2026-12-02")).toEqual({ start: "2026-12-02", added: 2, removed: 0, commits: 1 });
  expect(day.buckets.find((b) => b.start === "2026-12-03")).toEqual({ start: "2026-12-03", added: 0, removed: 0, commits: 0 });
  expect(day.totals).toEqual({ added: 2 + 2 + 10 + 7, removed: 4 + 2, commits: 3 });
  const week = await tracker.report(p({ bucket: "week" })); // 2026-12-01 is a Tuesday: the first bucket is the Monday before
  expect(week.buckets.map((b) => [b.start, b.added, b.commits])).toEqual([["2026-11-30", 12, 2], ["2026-12-07", 9, 1]]);
  const month = await tracker.report(p({ bucket: "month" }));
  expect(month.buckets).toEqual([{ start: "2026-12-01", added: 21, removed: 6, commits: 3 }]);
  expect(day.groups.map((x) => [x.key, x.label, x.added, x.removed, x.commits])).toEqual([["you", "You", 10, 4, 1], ["tester", "Tester", 7, 2, 0], ["developer", "Developer", 4, 0, 2]]);
  expect((await tracker.report(p({ groupBy: "agent" }))).groups.map((x) => x.key)).toEqual(["you", "a1.3", "a1.2"]);
  expect((await tracker.report(p({ groupBy: "project" }))).groups.map((x) => [x.key, x.label])).toEqual([[project, "project"]]);
  // The run: its two commits and the tester's edits; none of the commits is in main yet.
  expect(day.runs).toEqual([{ project, projectName: "project", runId: "run-1", number: 1, title: "Rate limiting", startedAt: expect.stringMatching(/^\d{4}-/), commits: 2, added: 11, removed: 2, merged: 0 }]);
  await mgr.merge(row.branch);
  expect((await tracker.report(p({}))).runs[0]).toMatchObject({ commits: 2, merged: 2 });
  expect((await tracker.report(p({ scope: "all" }))).runs[0]!.merged).toBe(2); // no ledger here: the project's own rows, checked in the project
  await expect(tracker.report(p({ from: "2025-01-01", to: "2026-12-13" }))).rejects.toThrow("366 days");
  store.close();
});

test("report: merged for scope all is checked in the folder of each run's project; a missing folder is null; stale marks only the open project's runs", async () => {
  await repo();
  const { store, mgr } = setup();
  const row = await mgr.create("developer", dev(1));
  writeFileSync(join(row.path, "b.txt"), lines(2, "b"));
  await commitAll(row.path, "one");
  const hash = await sha(row.path);
  await mgr.merge(row.branch);
  const ledger = new Ledger(join(base, "ledger.db"));
  const gone = join(base, "gone");
  const insert = (project: string, runId: string, h: string) =>
    ledger.db.query("INSERT INTO line_commits (project, hash, kind, run_id, agent_id, agent_name, role, branch, at, day, added, removed, files, subject) VALUES (?, ?, 'agent', ?, 'a1.2', 'Developer #1', 'developer', NULL, 1, '2026-12-02', 2, 0, 1, 'one')").run(project, h, runId);
  insert(project, store.runId, hash);
  insert(gone, store.runId, "f".repeat(40)); // the same run id in a project whose folder was removed
  const tracker = new LinesTracker({ db: store.database, project, runId: store.runId, emit: () => {}, log: () => {}, ledger: () => ledger, syncNow: () => {}, roleOf: () => "", roleTitle: () => null, throttleMs: 0 });
  const p = (over: object) => LinesReportParams.parse({ from: "2026-12-01", to: "2026-12-13", bucket: "day", scope: "all", groupBy: "role", ...over });
  const stale = () => store.database.query("UPDATE line_stats SET stale = 1").run();
  store.database.query("INSERT INTO line_stats (branch, run_id, agent_id, agent_name, role, base, added, removed, files, commits, updated_at, final, stale) VALUES ('b', ?, 'a1.2', 'Developer #1', 'developer', 'main', 2, 0, 1, 1, 1, 0, 0)").run(store.runId);
  let all = await tracker.report(p({}));
  LinesReport.parse(all);
  const mine = all.runs.find((r) => r.project === project)!;
  const theirs = all.runs.find((r) => r.project === gone)!;
  expect(mine.merged).toBe(1);
  expect(theirs.merged).toBeNull();
  expect(mine).not.toHaveProperty("stale"); // the figure is up to date
  stale();
  all = await tracker.report(p({}));
  expect(all.runs.find((r) => r.project === project)).toMatchObject({ stale: true });
  expect(all.runs.find((r) => r.project === gone)).not.toHaveProperty("stale"); // only the open project has line_stats
  ledger.close();
  store.close();
});

test("report: a run with a stale figure carries stale: true, the others leave the key out", async () => {
  await repo();
  const { store, tracker, mgr } = setup();
  const row = await mgr.create("developer", dev(1));
  writeFileSync(join(row.path, "b.txt"), lines(2, "b"));
  await commitAll(row.path, "one");
  await tracker.measure(row, await inspectOf(mgr, row));
  store.database.query("UPDATE line_commits SET day = '2026-12-02'").run();
  store.database.query("INSERT INTO line_edits (run_id, agent_id, agent_name, role, path, added, removed, at, day) VALUES ('run-9', 'a1.3', 'Tester #1', 'tester', 'x.txt', 7, 2, 1, '2026-12-09')").run();
  const q = LinesReportParams.parse({ from: "2026-12-01", to: "2026-12-13", bucket: "day", scope: "project", groupBy: "role" });
  const before = await tracker.report(q);
  expect(before.runs.map((r) => r.runId).sort()).toEqual(["run-1", "run-9"]);
  for (const r of before.runs) expect(r).not.toHaveProperty("stale");
  store.database.query("UPDATE line_stats SET stale = 1").run();
  const after = await tracker.report(q);
  LinesReport.parse(JSON.parse(JSON.stringify(after)));
  expect(after.runs.find((r) => r.runId === row.runId)).toMatchObject({ stale: true });
  expect(after.runs.find((r) => r.runId === "run-9")).not.toHaveProperty("stale");
  store.close();
});

// ---- Edit and Write through an agent session ------------------------------------

const ROLE = (name: string, tools = "report_result") => `---\nname: ${name}\nmodel: claude-haiku-5-5\ntools: [Read, Edit, Write]\nmetal_tools: [${tools}]\n---\nYou are ${name}.\n`;

test("successful Edit and Write calls of an agent in the shared folder are counted; failures, other folders and shell commands are not", async () => {
  mkdirSync(join(project, ".metal", "roles"), { recursive: true });
  mkdirSync(join(base, "config"), { recursive: true });
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  writeFileSync(join(project, ".metal", "roles", "master.md"), ROLE("master"));
  writeFileSync(join(project, "a.txt"), "one\ntwo\nthree\n");
  writeFileSync(join(project, "r.txt"), "foo foo\nfoo\n");
  writeFileSync(join(base, "outside.txt"), "x\n");
  spies.push(spyOn(AgentSession.prototype as any, "openSession").mockImplementation(() => ({ [Symbol.asyncIterator]: () => ({ next: () => new Promise<never>(() => {}) }), close() {}, interrupt: async () => {} })));
  const events: Event[] = [];
  const o = new Orchestrator((e) => events.push(e), {
    probe: async (_a, s) => {
      s.ok = true;
      s.checked = true;
    },
    throttle: { usageMs: 10_000, linesMs: 0, syncMs: 10_000, gitPollMs: { idle: 60_000, busy: 60_000 } },
  });
  o.openProject(project);
  await o.ready();
  await o.sendToMaster("go");
  const a = ((o as any).agents as Map<string, AgentSession>).get("a1.1")! as any;
  const call = (id: string, name: string, input: Record<string, unknown>, error = false) => {
    a.handle({ type: "assistant", parent_tool_use_id: null, uuid: `u${id}`, message: { id: `m${id}`, content: [{ type: "tool_use", id, name, input }] } });
    a.handle({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: id, is_error: error, content: error ? "no" : "ok" }] } });
  };
  call("t1", "Edit", { file_path: join(project, "a.txt"), old_string: "two\n", new_string: "2\nextra\n" }); // +2 -1
  call("t2", "Edit", { file_path: join(project, "a.txt"), old_string: "one\n", new_string: "ONE\n" }, true); // refused: not counted
  call("t3", "Edit", { file_path: join(project, "r.txt"), old_string: "foo", new_string: "bar", replace_all: true }); // 3 occurrences: +3 -3
  call("t4", "Write", { file_path: join(project, "a.txt"), content: "one\ntwo\nthree\nfour\n" }); // over the existing file: +1
  call("t5", "Write", { file_path: join(project, "new", "n.txt"), content: lines(4) }); // a new file: +4
  call("t6", "Write", { file_path: join(base, "outside.txt"), content: lines(9) }); // outside the project: ignored
  call("t7", "Bash", { command: "sed -i s/a/b/ a.txt" }); // a shell command is not counted
  const live = o.snapshot().lines!;
  Snapshot.parse(o.snapshot());
  expect(live.agents).toEqual([{ agentId: "a1.1", branch: null, figure: { added: 2 + 3 + 1 + 4, removed: 1 + 3, files: 3, commits: 0, source: "edits", stale: false } }]);
  expect(live.run).toEqual({ added: 10, removed: 4, files: 3, commits: 0, branches: 0, source: "edits", stale: false });
  expect(live.projectFolder.branch).toBeNull(); // not a repository
  const stored = (o as any).store.database.query("SELECT path, added, removed FROM line_edits ORDER BY id").all();
  expect(stored.map((r: any) => r.path)).toEqual(["a.txt", "r.txt", "a.txt", join("new", "n.txt")]);
  const sent = events.filter((e) => e.event === "lines.updated");
  expect(sent.length).toBeGreaterThan(0);
  for (const e of events) EventSchema.parse(e);
  o.shutdown();
});

test("lines.updated is sent at most once per throttle, only when the figures changed", async () => {
  const { store, tracker, events } = setup();
  (tracker as any).deps.throttleMs = 60;
  const edit = (id: string) => {
    tracker.toolUse({ id: "a1.2", name: "Developer #1", role: "developer", branch: null }, { id, name: "Write", input: { file_path: join(project, `f${id}.txt`), content: "x\n" } });
    tracker.toolResult(id, false);
  };
  for (let i = 0; i < 20; i++) edit(`t${i}`);
  await Bun.sleep(150);
  expect(events.filter((e) => e.event === "lines.updated")).toHaveLength(2);
  tracker.changed();
  await Bun.sleep(100);
  expect(events.filter((e) => e.event === "lines.updated")).toHaveLength(2); // nothing changed
  tracker.close();
  store.close();
});

test("untrackedLines reads asynchronously and keeps its rules: a NUL in the first 8000 bytes, over 1 MB, a symlink and a missing file count no lines", async () => {
  writeFileSync(join(base, "ok.txt"), "a\nb\nc\n");
  const pending = untrackedLines(join(base, "ok.txt"));
  expect(pending).toBeInstanceOf(Promise); // it does not read the file before it returns
  expect(await pending).toBe(3);
  writeFileSync(join(base, "bin.dat"), Buffer.from([65, 10, 0, 66, 10]));
  expect(await untrackedLines(join(base, "bin.dat"))).toBe(0);
  writeFileSync(join(base, "late-nul.txt"), "x\n".repeat(5000) + "\0"); // the NUL is past the first 8000 bytes: counted
  expect(await untrackedLines(join(base, "late-nul.txt"))).toBe(5001); // the NUL itself is a last line without a newline
  writeFileSync(join(base, "big.txt"), "x\n".repeat(500_001)); // 1,000,002 bytes
  expect(await untrackedLines(join(base, "big.txt"))).toBe(0);
  writeFileSync(join(base, "edge.txt"), "x".repeat(999_999) + "\n"); // 1,000,000 bytes: still read
  expect(await untrackedLines(join(base, "edge.txt"))).toBe(1);
  symlinkSync(join(base, "ok.txt"), join(base, "link.txt"));
  expect(await untrackedLines(join(base, "link.txt"))).toBe(0);
  expect(await untrackedLines(join(base, "missing.txt"))).toBe(0);
});

test("treeFigure reads the untracked files without blocking the event loop", async () => {
  await repo();
  mkdirSync(join(project, "many"));
  for (let i = 0; i < 600; i++) writeFileSync(join(project, "many", `f${i}.txt`), "x\ny\n");
  let ticks = 0;
  const timer = setInterval(() => (ticks += 1), 1);
  try {
    const fig = await treeFigure(project, "HEAD");
    expect(fig.added).toBe(1200);
  } finally {
    clearInterval(timer);
  }
  expect(ticks).toBeGreaterThan(0); // timers ran while the files were read
});

test("treeFigure counts the 2001st untracked file and later as files with no lines, and follows no symlink out of the folder", async () => {
  await repo();
  mkdirSync(join(project, "many"));
  for (let i = 0; i < 2003; i++) writeFileSync(join(project, "many", `f${i}.txt`), "x\n");
  writeFileSync(join(base, "secret.txt"), lines(50));
  symlinkSync(join(base, "secret.txt"), join(project, "link.txt"));
  const fig = await treeFigure(project, "HEAD");
  expect(fig.files).toBe(2000); // capped
  expect(fig.paths.size).toBeGreaterThan(2000);
  expect(fig.added).toBeLessThanOrEqual(2000);
  void readFileSync;
});

// ---- where the count starts -------------------------------------------------

/** Reflog entries as a list oldest first: [hash, subject]. countBase takes them newest first, as git prints them. */
const reflog = (...e: [string, string][]): ReflogEntry[] => e.map(([hash, subject]) => ({ hash, subject })).reverse();
const never = () => false;

test("countBase: commits leave the base alone; a reset, checkout, pull, rebase or merge onto foreign work moves it", async () => {
  const F = "f0";
  const start: [string, string] = [F, ""];
  // Own commits: commit, amend, cherry-pick, revert, rebase picks.
  expect(await countBase(F, reflog(start, ["c1", "commit: a"], ["c2", "commit (amend): a"], ["c3", "cherry-pick: x"], ["c4", "revert: y"]), never)).toEqual({ base: F, stale: false, segments: [], own: ["c1", "c2", "c3", "c4"] });
  expect(await countBase(F, [], never)).toEqual({ base: F, stale: false, segments: [], own: [] });
  // A reset to a foreign commit: the work before it is a segment (to be banked if it was kept), the base moves.
  expect(await countBase(F, reflog(start, ["c1", "commit: a"], ["X", "reset: moving to origin/dev"]), never)).toEqual({ base: "X", stale: false, segments: [{ base: F, head: "c1" }], own: ["c1"] });
  // Nothing was made before the reset: no segment.
  expect(await countBase(F, reflog(start, ["X", "reset: moving to origin/dev"], ["c1", "commit: a"]), never)).toMatchObject({ base: "X", segments: [], own: ["c1"] });
  // A checkout of a foreign commit.
  expect(await countBase(F, reflog(start, ["c1", "commit: a"], ["X", "checkout: moving from metal/run-1/developer-1 to origin/dev"]), never)).toMatchObject({ base: "X", segments: [{ base: F, head: "c1" }] });
  // A checkout that does not move HEAD (a new branch) and a reset back to the agent's own earlier commit change nothing.
  expect(await countBase(F, reflog(start, ["c1", "commit: a"], ["c1", "checkout: moving from main to topic"], [F, "reset: moving to HEAD~1"]), never)).toMatchObject({ base: F, segments: [] });
  expect(await countBase(F, reflog(start, ["c1", "commit: a"], ["c2", "commit: b"], ["c1", "reset: moving to HEAD~1"], ["c3", "commit: c"]), never)).toMatchObject({ base: F, segments: [], own: ["c1", "c2", "c3"] });
  // A target between the base and the HEAD (not in the reflog as a commit of its own) is the agent's line, by ancestry.
  const line = (a: string, b: string) => (a === F && b === "mid") || (a === "mid" && b === "c2") || (a === F && b === "c2");
  expect(await countBase(F, reflog(start, ["c1", "commit: a"], ["c2", "commit: b"], ["mid", "reset: moving to mid"]), line)).toMatchObject({ base: F, segments: [] });
  // A fast-forward pull or merge, with and without work before it.
  expect(await countBase(F, reflog(start, ["c1", "commit: a"], ["P", "pull: Fast-forward"]), never)).toMatchObject({ base: "P", segments: [{ base: F, head: "c1" }] });
  expect(await countBase(F, reflog(start, ["P", "merge origin/dev: Fast-forward"]), never)).toMatchObject({ base: "P", segments: [] });
  expect(await countBase(F, reflog(start, ["P", "pull: Already up to date."]), never)).toMatchObject({ base: F });
  // A rebase onto foreign work: the base is where it starts; its picks are the agent's; finish changes nothing; abort puts it back.
  const rebased = await countBase(F, reflog(start, ["c1", "commit: a"], ["X", "rebase (start): checkout origin/dev"], ["c1b", "rebase (pick): a"], ["c1b", "rebase (finish): returning to refs/heads/metal/run-1/developer-1"]), never);
  expect(rebased).toEqual({ base: "X", stale: false, segments: [{ base: F, head: "c1" }], own: ["c1", "c1b"] });
  const aborted = await countBase(F, reflog(start, ["c1", "commit: a"], ["X", "rebase (start): checkout origin/dev"], ["c1", "rebase (abort): returning to refs/heads/metal/run-1/developer-1"]), never);
  expect(aborted).toMatchObject({ base: F, segments: [], stale: false });
  // A true merge: stale; the base goes to the merged-in parent when it can be told, else it stays.
  const merged = reflog(start, ["c1", "commit: a"], ["M", "merge origin/dev: Merge made by the 'ort' strategy."]);
  expect(await countBase(F, merged, never, (h) => (h === "M" ? ["c1", "P2"] : []))).toMatchObject({ base: "P2", stale: true, segments: [] });
  expect(await countBase(F, merged, never)).toMatchObject({ base: F, stale: true });
  expect(await countBase(F, reflog(start, ["M", "commit (merge): fix conflicts"]), never, () => ["f0", "P2"])).toMatchObject({ base: "P2", stale: true });
  // A second move: both stretches are kept.
  expect(await countBase(F, reflog(start, ["c1", "commit: a"], ["X", "reset: moving to origin/dev"], ["c2", "commit: b"], ["Y", "reset: moving to origin/dev"]), never)).toMatchObject({ base: "Y", segments: [{ base: F, head: "c1" }, { base: "X", head: "c2" }] });
});

test("reflogKind and parseReflog read git's messages", () => {
  const kinds = (subjects: string[]) => subjects.map(reflogKind);
  expect(kinds(["commit: x", "commit (initial): x", "commit (amend): x", "cherry-pick: x", "revert: x", "rebase (pick): x", "rebase (squash): x", "rebase -i (fixup): x", "am: x", "pull --rebase (pick): x", "pull --rebase ../main main (pick): own3", "pull --rebase origin main (reword): x"])).toEqual(Array(12).fill("own"));
  expect(kinds(["reset: moving to x", "checkout: moving from a to b", "rebase (start): checkout x", "pull: Fast-forward", "merge x: Fast-forward", "pull --rebase (start): checkout x", "pull --rebase ../main main (start): checkout 13d152a5d0c61a79dc2d59c04445f63d0fd15028", "pull --rebase=merges origin main (start): checkout x"])).toEqual(Array(8).fill("move"));
  // What git 2.54 writes for a rebase and for `git pull --rebase <args>`, in a HEAD reflog and in a branch reflog.
  expect(kinds(["pull --rebase ../main main (abort): returning to refs/heads/x"])).toEqual(["abort"]);
  expect(kinds(["pull --rebase ../main main (finish): returning to refs/heads/x", "pull --rebase ../main main (finish): refs/heads/x onto 13d152a5d0c61a79dc2d59c04445f63d0fd15028", "rebase (finish): refs/heads/x onto 13d152a5d0c61a79dc2d59c04445f63d0fd15028"])).toEqual(["other", "other", "other"]);
  expect(kinds(["pull origin main: Fast-forward", "pull: Already up to date.", "pull origin main: Merge made by the 'ort' strategy."])).toEqual(["move", "other", "merge"]);
  expect(kinds(["commit (merge): x", "merge x: Merge made by the 'ort' strategy.", "pull: Merge made by the 'ort' strategy."])).toEqual(Array(3).fill("merge"));
  expect(kinds(["rebase (abort): returning to refs/heads/x", "rebase (finish): returning to refs/heads/x", "", "branch: Created from HEAD"])).toEqual(["abort", "other", "other", "other"]);
  expect(parseReflog("abc1234\x1fcommit: x\n0000000\x1f\n\nnot a hash\x1fx\n")).toEqual([{ hash: "abc1234", subject: "commit: x" }, { hash: "0000000", subject: "" }]);
});

async function sha(cwd: string, ref = "HEAD") {
  return (await g(cwd, "rev-parse", ref)).trim();
}

/** Someone else's work: a commit on top of the project's HEAD, left as `ref` (a remote branch). The project's checkout is not changed. */
async function foreignRef(ref: string, files: Record<string, string>) {
  const branch = (await g(project, "symbolic-ref", "--short", "HEAD")).trim();
  await g(project, "checkout", "-q", "-b", "tmp-foreign");
  for (const [name, text] of Object.entries(files)) writeFileSync(join(project, name), text);
  await commitAll(project, `foreign ${ref}`);
  await g(project, "update-ref", ref, "HEAD");
  await g(project, "checkout", "-q", branch);
  await g(project, "branch", "-D", "tmp-foreign");
}

const dev = (n: number) => ({ id: `a1.${n + 1}`, name: `Developer #${n}` });
const inspectOf = (mgr: WorktreeManager, row: { branch: string }) => mgr.inspect(row.branch);

test("a worktree records the commit it was created at; the figure of an agent that reset to a newer remote branch is only its own lines", async () => {
  await repo();
  const { store, tracker, mgr } = setup();
  await foreignRef("refs/remotes/origin/main", { "other.txt": lines(50, "x") }); // others' merged work; the local main is behind it
  const row = await mgr.create("developer", dev(1));
  expect(row.forkSha).toBe(await sha(project));
  const w = row.path;
  await g(w, "reset", "--hard", "origin/main");
  writeFileSync(join(w, "mine.txt"), lines(3, "m"));
  await commitAll(w, "mine");
  // From the merge base with the stale local main this would be 53 lines.
  expect(await tracker.measure(row, await inspectOf(mgr, row))).toEqual({ files: 1, added: 3, removed: 0, stale: false });
  expect(store.database.query("SELECT count_from, banked_added, stale FROM line_stats").get()).toEqual({ count_from: await sha(project, "origin/main"), banked_added: 0, stale: 0 });
  // Only the agent's own commit is recorded as its commit, not the foreign one it reset onto.
  expect(store.database.query("SELECT subject, kind FROM line_commits").all()).toEqual([{ subject: "mine", kind: "agent" }]);
  store.close();
});

test("an agent that has no commits and has not changed anything shows nothing, whatever the base is", async () => {
  await repo();
  const { store, tracker, mgr } = setup();
  await foreignRef("refs/remotes/origin/main", { "other.txt": lines(1001, "x") });
  const row = await mgr.create("developer", dev(1));
  await g(row.path, "reset", "--hard", "origin/main");
  expect(await tracker.measure(row, await inspectOf(mgr, row))).toMatchObject({ files: 0, added: 0, removed: 0 });
  store.close();
});

test("two worktrees reset to the same pull request branch: the PR counts for neither, the commit on top counts once", async () => {
  await repo();
  const { store, tracker, mgr } = setup();
  await foreignRef("refs/remotes/origin/pr-7", { "pr.txt": lines(200, "p") });
  const one = await mgr.create("developer", dev(1));
  const two = await mgr.create("developer", dev(2));
  for (const r of [one, two]) await g(r.path, "reset", "--hard", "origin/pr-7");
  writeFileSync(join(one.path, "on-top.txt"), lines(2, "t"));
  await commitAll(one.path, "on top");
  expect(await tracker.measure(one, await inspectOf(mgr, one))).toMatchObject({ added: 2, removed: 0 });
  expect(await tracker.measure(two, await inspectOf(mgr, two))).toMatchObject({ added: 0, removed: 0 });
  expect(tracker.live().run).toMatchObject({ added: 2, removed: 0, branches: 1, commits: 1, stale: false }); // the other has no lines: not a branch of the figure
  store.close();
});

test("a worktree that reset onto a pull request branch, lost its folder and got it back still counts only its own lines", async () => {
  await repo();
  const { store, tracker, mgr } = setup();
  await foreignRef("refs/remotes/origin/pr-7", { "pr.txt": lines(200, "p") });
  const row = await mgr.create("developer", dev(1));
  await g(row.path, "reset", "--hard", "origin/pr-7");
  writeFileSync(join(row.path, "mine.txt"), lines(3, "m"));
  await commitAll(row.path, "mine");
  expect(await tracker.measure(row, await inspectOf(mgr, row))).toMatchObject({ added: 3, removed: 0 });
  await tracker.finalize(row, await inspectOf(mgr, row));
  await g(project, "worktree", "remove", "--force", row.path);
  const back = await mgr.restore(row.branch, { path: row.path, agentId: row.agentId, agent: row.agent, run: row.runId });
  expect(back.restored).toBe(true);
  tracker.reopened(row.branch);
  // A commit after the restore: the count base is worked out again, from a reflog that no longer has the reset onto the PR.
  writeFileSync(join(back.path, "more.txt"), lines(2, "n"));
  await commitAll(back.path, "more");
  expect(await tracker.measure(back, await inspectOf(mgr, back))).toMatchObject({ added: 5, removed: 0 });
  expect(store.database.query("SELECT count_from FROM line_stats").get()).toEqual({ count_from: await sha(project, "origin/pr-7") });
  store.close();
});

test("a restored worktree is told by where its reflog starts, whatever git wrote there; a reset after the restore still moves the base", async () => {
  await repo();
  const { store, tracker, mgr } = setup();
  await foreignRef("refs/remotes/origin/pr-7", { "pr.txt": lines(200, "p") });
  await foreignRef("refs/remotes/origin/pr-8", { "pr8.txt": lines(70, "q") });
  const row = await mgr.create("developer", dev(1));
  await g(row.path, "reset", "--hard", "origin/pr-7");
  writeFileSync(join(row.path, "mine.txt"), lines(3, "m"));
  await commitAll(row.path, "mine");
  await tracker.measure(row, await inspectOf(mgr, row));
  await g(project, "update-ref", "refs/remotes/origin/mine", await sha(row.path)); // pushed
  const tip = await sha(row.path);
  const headLog = join((await g(row.path, "rev-parse", "--git-dir")).trim(), "logs", "HEAD");
  const zero = "0".repeat(40);
  const who = "Test <test@example.com> 1700000000 +0000";
  // The two shapes git has written for `git worktree add <path> <branch>`: one entry with no message, or that and a reset to HEAD.
  for (const shape of [[""], ["", "reset: moving to HEAD"], ["reset: moving to HEAD"]]) {
    writeFileSync(headLog, shape.map((s, n) => `${n === 0 ? zero : tip} ${tip} ${who}\t${s}\n`).join(""));
    expect(await tracker.measure(row, await inspectOf(mgr, row), true)).toMatchObject({ added: 3, removed: 0 });
    store.database.query("UPDATE line_stats SET final = 0").run();
  }
  // Onto another pull request after the restore: the pushed work is banked, the new one is not the agent's.
  await g(row.path, "reset", "--hard", "origin/pr-8");
  writeFileSync(join(row.path, "again.txt"), "one\n");
  await commitAll(row.path, "again");
  expect(await tracker.measure(row, await inspectOf(mgr, row))).toMatchObject({ added: 4, removed: 0 });
  expect(store.database.query("SELECT count_from, bank_moves FROM line_stats").get()).toEqual({ count_from: await sha(project, "origin/pr-8"), bank_moves: 1 });
  store.close();
});

test("repair puts right a stored figure that counted the pull request the agent reset onto, and leaves the others alone", async () => {
  await repo();
  const { store, tracker, mgr, logs } = setup();
  await foreignRef("refs/remotes/origin/pr-7", { "pr.txt": lines(200, "p") });
  const wrong = await mgr.create("developer", dev(1));
  const right = await mgr.create("developer", dev(2));
  const gone = await mgr.create("developer", dev(3));
  for (const r of [wrong, gone]) await g(r.path, "reset", "--hard", "origin/pr-7");
  for (const r of [wrong, right, gone]) {
    writeFileSync(join(r.path, "mine.txt"), lines(3, "m"));
    await commitAll(r.path, "mine");
    await tracker.finalize(r, await inspectOf(mgr, r));
    await g(project, "worktree", "remove", "--force", r.path);
  }
  await g(project, "branch", "-D", gone.branch);
  // What the defect left behind: the figure of the whole pull request, counted from the fork commit.
  store.database.query("UPDATE line_stats SET added = 203, files = 2, count_from = ? WHERE branch IN (?, ?)").run(wrong.forkSha!, wrong.branch, gone.branch);
  expect(await tracker.repair([wrong, right, gone])).toBe(1);
  expect(store.database.query("SELECT branch, added, removed, files, count_from, final FROM line_stats ORDER BY branch").all()).toEqual([
    { branch: wrong.branch, added: 3, removed: 0, files: 1, count_from: await sha(project, "origin/pr-7"), final: 1 },
    { branch: right.branch, added: 3, removed: 0, files: 1, count_from: right.forkSha!, final: 1 },
    { branch: gone.branch, added: 203, removed: 0, files: 2, count_from: gone.forkSha!, final: 1 },
  ]);
  expect(logs.some((l) => l.includes("counted again"))).toBe(true);
  expect(tracker.live().run).toMatchObject({ added: 209 });
  expect(await tracker.repair([wrong, right, gone])).toBe(0); // nothing left to put right
  store.close();
});

test("a restored worktree with no stored base, whose branch was rebased onto foreign commits, counts only the agent's own lines", async () => {
  await repo();
  const { store, tracker, mgr } = setup();
  await foreignRef("refs/remotes/origin/main", { "other.txt": lines(50, "x") });
  const row = await mgr.create("developer", dev(1));
  writeFileSync(join(row.path, "mine.txt"), lines(3, "m"));
  await commitAll(row.path, "mine");
  await g(row.path, "rebase", "origin/main"); // the branch reflog gets one entry for it: `rebase (finish): refs/heads/<branch> onto <sha>`
  const onto = await sha(project, "origin/main");
  expect((await g(project, "reflog", "show", `refs/heads/${row.branch}`, "--format=%gs")).split("\n")[0]).toBe(`rebase (finish): refs/heads/${row.branch} onto ${onto}`);
  await g(project, "worktree", "remove", "--force", row.path); // nothing was measured: no stored figure, no stored base
  const back = await mgr.restore(row.branch, { path: row.path, agentId: row.agentId, agent: row.agent, run: row.runId });
  expect(back.restored).toBe(true);
  expect(store.database.query("SELECT count(*) AS n FROM line_stats").get()).toEqual({ n: 0 });
  expect(await tracker.measure(back, await inspectOf(mgr, back))).toEqual({ files: 1, added: 3, removed: 0, stale: false });
  expect(store.database.query("SELECT count_from FROM line_stats").get()).toEqual({ count_from: onto });
  // The same when it was a `git pull --rebase` (the message carries the arguments), and when the onto commit cannot be read: stale.
  const log = join(project, ".git", "logs", "refs", "heads", row.branch);
  const text = readFileSync(log, "utf8");
  writeFileSync(log, text.replace("rebase (finish)", "pull --rebase origin main (finish)"));
  store.database.query("DELETE FROM line_stats").run();
  expect(await tracker.measure(back, await inspectOf(mgr, back), true)).toMatchObject({ added: 3, stale: false });
  writeFileSync(log, text.replace(` onto ${onto}`, " onto"));
  store.database.query("DELETE FROM line_stats").run();
  expect(await tracker.measure(back, await inspectOf(mgr, back), true)).toMatchObject({ stale: true });
  store.close();
});

test("a live worktree that ran git pull --rebase onto foreign commits counts only the agent's own lines and is not stale", async () => {
  await repo();
  const { store, tracker, mgr } = setup();
  const row = await mgr.create("developer", dev(1));
  writeFileSync(join(row.path, "mine.txt"), lines(3, "m"));
  await commitAll(row.path, "mine");
  await foreignRef("refs/heads/upstream", { "other.txt": lines(50, "x") });
  await g(row.path, "pull", "--rebase", project, "upstream"); // HEAD reflog: "pull --rebase <path> upstream (start): checkout <sha>", (pick), (finish)
  const upstream = await sha(project, "upstream");
  expect((await g(row.path, "reflog", "show", "HEAD", "--format=%gs")).split("\n").some((s) => s.startsWith("pull --rebase ") && s.includes("(start)"))).toBe(true);
  expect(await tracker.measure(row, await inspectOf(mgr, row))).toEqual({ files: 1, added: 3, removed: 0, stale: false });
  expect(store.database.query("SELECT count_from, stale FROM line_stats").get()).toEqual({ count_from: upstream, stale: 0 });
  expect(store.database.query("SELECT subject, kind FROM line_commits").all()).toEqual([{ subject: "mine", kind: "agent" }]);
  store.close();
});

test("repair writes the stale flag of the figure it puts right", async () => {
  await repo();
  const { store, tracker, mgr } = setup();
  await foreignRef("refs/remotes/origin/pr-7", { "pr.txt": lines(200, "p") });
  const row = await mgr.create("developer", dev(1));
  writeFileSync(join(row.path, "mine.txt"), lines(3, "m"));
  await commitAll(row.path, "mine");
  await g(row.path, "merge", "--no-edit", "origin/pr-7"); // a true merge: the figure is stale, from the merged-in parent
  await tracker.finalize(row, await inspectOf(mgr, row));
  await g(project, "worktree", "remove", "--force", row.path);
  store.database.query("UPDATE line_stats SET added = 203, files = 2, count_from = ?, stale = 0").run(row.forkSha!);
  expect(await tracker.repair([row])).toBe(1);
  expect(store.database.query("SELECT added, count_from, stale FROM line_stats").get()).toEqual({ added: 3, count_from: await sha(project, "origin/pr-7"), stale: 1 });
  store.close();
});

test("work that was pushed before the agent reset onto a newer base is banked; work that was thrown away is not", async () => {
  await repo();
  const { store, tracker, mgr } = setup();
  const row = await mgr.create("developer", dev(1));
  const gone = await mgr.create("developer", dev(2));
  for (const [r, name] of [[row, "kept.txt"], [gone, "lost.txt"]] as const) {
    writeFileSync(join(r.path, name), lines(3, "k"));
    await commitAll(r.path, `add ${name}`);
    await tracker.measure(r, await inspectOf(mgr, r));
  }
  expect(tracker.live().run.added).toBe(6);
  await g(project, "update-ref", "refs/remotes/origin/feature", await sha(row.path)); // pushed; the other one was not
  await foreignRef("refs/remotes/origin/main", { "other.txt": lines(40, "x") });
  for (const r of [row, gone]) {
    await g(r.path, "reset", "--hard", "origin/main");
    writeFileSync(join(r.path, "after.txt"), "one\n");
    await commitAll(r.path, "after the reset");
  }
  expect(await tracker.measure(row, await inspectOf(mgr, row))).toMatchObject({ added: 4, removed: 0, files: 2 }); // 3 banked + 1 now
  expect(await tracker.measure(gone, await inspectOf(mgr, gone))).toMatchObject({ added: 1, removed: 0 });
  expect(store.database.query("SELECT branch, banked_added, bank_moves FROM line_stats ORDER BY branch").all()).toEqual([
    { branch: row.branch, banked_added: 3, bank_moves: 1 },
    { branch: gone.branch, banked_added: 0, bank_moves: 1 },
  ]);
  // Measured again with nothing new: nothing is banked a second time.
  writeFileSync(join(row.path, "more.txt"), "x\n");
  expect(await tracker.measure(row, await inspectOf(mgr, row))).toMatchObject({ added: 5 });
  store.close();
});

test("merging the branch into the base outside the app and then cleaning up keeps the real figure; an old worktree row is not zeroed either", async () => {
  await repo();
  const { store, tracker, mgr } = setup();
  const row = await mgr.create("developer", dev(1));
  writeFileSync(join(row.path, "b.txt"), lines(3, "b"));
  await commitAll(row.path, "b");
  await g(project, "merge", "--no-ff", "--no-edit", row.branch); // by the user, in a terminal: the base now has everything
  expect(await mgr.cleanup(row.branch)).toBe("deleted");
  expect(store.database.query("SELECT added, removed, files, final, stale FROM line_stats").all()).toEqual([{ added: 3, removed: 0, files: 1, final: 1, stale: 0 }]);
  expect(tracker.live().run).toMatchObject({ added: 3, stale: false });

  // A row from before the fork commit was recorded: counted from the merge base, sent as stale, and its figure survives the merge.
  const old = { ...(await mgr.create("developer", dev(2))), forkSha: null };
  writeFileSync(join(old.path, "c.txt"), lines(4, "c"));
  await commitAll(old.path, "c");
  expect(await tracker.measure(old, await inspectOf(mgr, old))).toMatchObject({ added: 4, stale: true });
  await g(project, "merge", "--no-ff", "--no-edit", old.branch);
  await tracker.finalize(old, { ahead: 0, dirty: false });
  expect(store.database.query("SELECT added, final, stale FROM line_stats WHERE branch = ?").get(old.branch)).toEqual({ added: 4, final: 1, stale: 1 });
  store.close();
});

test("a worktree folder the agent deleted keeps the last figure, which becomes final and is not marked stale", async () => {
  await repo();
  const { store, tracker, mgr } = setup();
  const row = await mgr.create("developer", dev(1));
  writeFileSync(join(row.path, "b.txt"), lines(3, "b"));
  await commitAll(row.path, "b");
  await tracker.measure(row, await inspectOf(mgr, row));
  rmSync(row.path, { recursive: true, force: true });
  expect(await tracker.measure(row, { ahead: 1, dirty: false })).toEqual({ files: 1, added: 3, removed: 0, stale: false });
  expect(store.database.query("SELECT added, final, stale FROM line_stats").get()).toEqual({ added: 3, final: 1, stale: 0 });
  expect(existsSync(row.path)).toBe(false);
  expect(tracker.live().run).toMatchObject({ added: 3 });
  store.close();
});

test("a failed measurement keeps the figure and marks it stale; the next success clears the mark", async () => {
  await repo();
  const { store, tracker, mgr, events, logs } = setup();
  const row = await mgr.create("developer", dev(1));
  writeFileSync(join(row.path, "b.txt"), lines(3, "b"));
  await commitAll(row.path, "b");
  await tracker.measure(row, await inspectOf(mgr, row));
  const pointer = readFileSync(join(row.path, ".git"), "utf8");
  writeFileSync(join(row.path, ".git"), "gitdir: /nonexistent/metal-test\n"); // git cannot read the folder
  events.length = 0;
  expect(await tracker.measure(row, { ahead: 1, dirty: true })).toEqual({ files: 1, added: 3, removed: 0, stale: true });
  expect(logs.some((l) => l.includes("not measured"))).toBe(true);
  expect(tracker.live().run).toMatchObject({ added: 3, stale: true });
  expect(tracker.live().agents[0]!.figure.stale).toBe(true);
  expect(events.at(-1)).toMatchObject({ event: "lines.updated", lines: { run: { added: 3, stale: true } } });
  writeFileSync(join(row.path, ".git"), pointer);
  expect(await tracker.measure(row, await inspectOf(mgr, row))).toEqual({ files: 1, added: 3, removed: 0, stale: false });
  expect(tracker.live().run.stale).toBe(false);
  // The list sends the stored figure, not 0, while a measurement fails.
  writeFileSync(join(row.path, ".git"), "gitdir: /nonexistent/metal-test\n");
  expect(await tracker.measure(row, { ahead: 1, dirty: true })).toMatchObject({ added: 3, stale: true });
  writeFileSync(join(row.path, ".git"), pointer);
  store.close();
});

test("the user's commits are a figure of their own, never in the run total; a commit first taken for the user's that a reflog claims becomes the agent's", async () => {
  await repo();
  const { store, tracker, mgr } = setup();
  await tracker.refreshProject(); // the user's "base" commit: 7 lines
  expect(tracker.live().user).toEqual({ added: 7, removed: 0, files: 3, commits: 1, source: "git", stale: false });
  const row = await mgr.create("developer", dev(1));
  writeFileSync(join(row.path, "b.txt"), lines(3, "b"));
  await commitAll(row.path, "b"); // committed with the user's identity
  const hash = await sha(row.path);
  tracker.recordUserCommit({ hash, at: Date.now(), subject: "b", added: 3, removed: 0, files: 1 }, row.branch); // seen first as the user's
  expect(tracker.live().user).toMatchObject({ added: 10, commits: 2 });
  await tracker.measure(row, await inspectOf(mgr, row));
  expect(store.database.query("SELECT kind, agent_id, branch FROM line_commits WHERE hash = ?").get(hash)).toEqual({ kind: "agent", agent_id: "a1.2", branch: row.branch });
  const live = tracker.live();
  expect(live.user).toMatchObject({ added: 7, commits: 1 });
  expect(live.run).toMatchObject({ added: 3, commits: 1 });
  expect(live.agents.map((a) => a.figure.added)).toEqual([3]);
  expect(live.branches.map((b) => b.figure.added)).toEqual([3]);
  LinesLive.parse(live);
  // Later the commit is on the project's branch with the user's e-mail, and its branch is gone: it is not taken for the user's again.
  store.database.query("DELETE FROM line_commits WHERE hash = ?").run(hash);
  await g(project, "merge", "--ff-only", row.branch);
  await g(project, "worktree", "remove", "--force", row.path);
  await g(project, "branch", "-d", row.branch);
  await tracker.refreshProject();
  expect(store.database.query("SELECT COUNT(*) AS n FROM line_commits WHERE hash = ?").get(hash)).toEqual({ n: 0 });
  store.close();
});

test("a project database from before the fork commit opens; its rows are sent as stale", async () => {
  mkdirSync(join(project, ".metal"), { recursive: true });
  const old = new Database(join(project, ".metal", "state.db"));
  old.exec(`
    CREATE TABLE worktrees (branch TEXT PRIMARY KEY, path TEXT NOT NULL, base TEXT NOT NULL, agent TEXT NOT NULL, run_id TEXT NOT NULL, agent_id TEXT NOT NULL);
    CREATE TABLE line_stats (
      branch TEXT PRIMARY KEY, run_id TEXT NOT NULL, agent_id TEXT NOT NULL, agent_name TEXT NOT NULL, role TEXT NOT NULL, base TEXT NOT NULL,
      added INTEGER NOT NULL, removed INTEGER NOT NULL, files INTEGER NOT NULL, commits INTEGER NOT NULL, updated_at INTEGER NOT NULL, final INTEGER NOT NULL DEFAULT 0
    );
    INSERT INTO worktrees VALUES ('metal/run-1/developer-1', '/x', 'main', 'Developer #1', 'run-1', 'a1.2');
    INSERT INTO line_stats VALUES ('metal/run-1/developer-1', 'run-1', 'a1.2', 'Developer #1', 'developer', 'main', 40, 5, 3, 2, 1, 0);
  `);
  old.close();
  const store = new Store(project);
  expect(store.loadWorktrees()).toEqual([{ branch: "metal/run-1/developer-1", path: "/x", base: "main", agent: "Developer #1", runId: "run-1", agentId: "a1.2" }]);
  store.saveWorktree({ ...store.loadWorktrees()[0]!, forkSha: "abc" });
  expect(store.loadWorktrees()[0]!.forkSha).toBe("abc");
  expect(store.runId).toBe("run-1");
  const tracker = new LinesTracker({ db: store.database, project, runId: store.runId, emit: () => {}, log: () => {}, ledger: () => null, syncNow: () => {}, roleOf: () => "", roleTitle: () => null, throttleMs: 0 });
  const live = tracker.live();
  expect(live.run).toMatchObject({ added: 40, removed: 5, files: 3, stale: true });
  expect(live.branches[0]!.figure.stale).toBe(true);
  store.close();
  new Store(project).close(); // opening it again changes nothing
  const again = new Store(project);
  expect(again.database.query("SELECT stale FROM line_stats").get()).toEqual({ stale: 1 });
  again.close();
});
