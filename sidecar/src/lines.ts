// Lines added and removed by the agents of a run.
//
// Two sources, chosen per agent: an agent with a branch (its own worktree, or the one it was started in) is measured by git, as
// the net change of the branch against where it left its base, committed and uncommitted together. An agent in the shared
// project folder is measured from its own successful Edit and Write tool calls, because git cannot tell who wrote a line there.
// History for the report is the sum over commits (churn), recorded once per hash, plus those edits.
import type { Database } from "bun:sqlite";
import { existsSync, lstatSync, readFileSync, statSync } from "node:fs";
import { basename, join, relative, resolve, sep } from "node:path";
import { git, READ_TIMEOUT_MS } from "./git";
import { localTime, type Event, type LinesFigure, type LinesLive, type LinesReport, type LinesReportParams } from "./protocol";
import type { WorktreeRow } from "./store";
import { bucketStart, localDay } from "./usage";
import type { Ledger } from "./usage-ledger";
import { isJunkPath } from "./worktree";

// ---- counting -----------------------------------------------------------------

/** The lines of a text: a final newline does not start another line, and "" has none. */
export function textLines(text: string): string[] {
  if (text === "") return [];
  const lines = text.split("\n");
  if (lines[lines.length - 1] === "") lines.pop();
  return lines;
}

/** How many lines a text has: the number of newlines, plus one when the last line has none. */
export function lineCount(text: string): number {
  return textLines(text).length;
}

/** Beyond this many lines on either side a change is counted as all removed and all added. */
export const DIFF_LINE_CAP = 5000;

/**
 * Lines added and removed going from `oldText` to `newText`: the lines that are not in a longest common subsequence.
 * Above DIFF_LINE_CAP lines on either side it does not compare: all of the old lines are removed and all of the new ones added.
 */
export function diffCounts(oldText: string, newText: string): { added: number; removed: number } {
  let a = textLines(oldText);
  let b = textLines(newText);
  if (a.length > DIFF_LINE_CAP || b.length > DIFF_LINE_CAP) return { added: b.length, removed: a.length };
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start += 1;
  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) {
    endA -= 1;
    endB -= 1;
  }
  a = a.slice(start, endA);
  b = b.slice(start, endB);
  if (a.length === 0 || b.length === 0) return { added: b.length, removed: a.length };
  // Length of the longest common subsequence with two rows.
  let prev = new Uint32Array(b.length + 1);
  let cur = new Uint32Array(b.length + 1);
  for (let i = 1; i <= a.length; i++) {
    for (let j = 1; j <= b.length; j++) cur[j] = a[i - 1] === b[j - 1] ? prev[j - 1]! + 1 : Math.max(prev[j]!, cur[j - 1]!);
    [prev, cur] = [cur, prev];
  }
  const lcs = prev[b.length]!;
  return { added: b.length - lcs, removed: a.length - lcs };
}

export interface TreeFigure {
  added: number;
  removed: number;
  /** Distinct changed paths, at most MAX_FILES. */
  files: number;
  paths: Set<string>;
}

export const MAX_FILES = 2000;
const MAX_UNTRACKED_BYTES = 1_000_000;

/** The records of `git diff --numstat -z --no-renames`: `added TAB removed TAB path NUL`; `-` for a binary file. */
export function parseNumstat(out: string): { path: string; added: number; removed: number; binary: boolean }[] {
  const rows: { path: string; added: number; removed: number; binary: boolean }[] = [];
  for (const rec of out.split("\0")) {
    if (rec === "") continue;
    const m = /^(-|\d+)\t(-|\d+)\t(.*)$/s.exec(rec);
    if (!m) continue;
    const binary = m[1] === "-" || m[2] === "-";
    rows.push({ path: m[3]!, added: binary ? 0 : Number(m[1]), removed: binary ? 0 : Number(m[2]), binary });
  }
  return rows;
}

/** An untracked file counts all its lines as added. A binary file (a NUL in its first 8000 bytes) or one over 1 MB counts as a file with no lines. */
export function untrackedLines(file: string): number {
  try {
    const st = lstatSync(file); // a symlink is not followed: it could point out of the folder
    if (!st.isFile() || st.size > MAX_UNTRACKED_BYTES) return 0;
    const buf = readFileSync(file);
    if (buf.subarray(0, 8000).includes(0)) return 0;
    return lineCount(buf.toString("utf8"));
  } catch {
    return 0;
  }
}

const EMPTY_TREE = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/** The net change of the working tree in `cwd` against `ref` (tracked files, staged or not) plus its untracked files. */
export async function treeFigure(cwd: string, ref: string, skip: (path: string) => boolean = () => false): Promise<TreeFigure> {
  const t = { timeoutMs: READ_TIMEOUT_MS };
  const tracked = await git(cwd, ["-c", "core.quotepath=off", "diff", "--numstat", "-z", "--no-renames", "--no-ext-diff", ref], t);
  if (tracked.code !== 0) throw new Error(`git diff failed: ${tracked.stderr.trim().split("\n")[0] || `exit ${tracked.code}`}`);
  const fig: TreeFigure = { added: 0, removed: 0, files: 0, paths: new Set() };
  for (const r of parseNumstat(tracked.stdout)) {
    fig.added += r.added;
    fig.removed += r.removed;
    fig.paths.add(r.path);
  }
  const others = await git(cwd, ["-c", "core.quotepath=off", "ls-files", "--others", "--exclude-standard", "-z"], t);
  if (others.code === 0) {
    const paths = others.stdout.split("\0").filter((p) => p !== "" && !isJunkPath(p) && !skip(p));
    paths.forEach((p, i) => {
      fig.paths.add(p);
      if (i < MAX_FILES) fig.added += untrackedLines(join(cwd, p));
    });
  }
  fig.files = Math.min(fig.paths.size, MAX_FILES);
  return fig;
}

/** The commits `git log --numstat --format=%x1e%H%x1f%aI%x1f%s[%x1f%ae]` printed. */
export function parseLog(out: string): { hash: string; at: number; subject: string; email: string; added: number; removed: number; files: number }[] {
  const commits = [];
  for (const rec of out.split("\x1e")) {
    if (rec.trim() === "") continue;
    const [head = "", ...rest] = rec.split("\n");
    const [hash = "", date = "", subject = "", email = ""] = head.split("\x1f");
    let added = 0;
    let removed = 0;
    let files = 0;
    for (const l of rest) {
      const m = /^(-|\d+)\t(-|\d+)\t/.exec(l);
      if (!m) continue;
      files += 1;
      if (m[1] !== "-") added += Number(m[1]);
      if (m[2] !== "-") removed += Number(m[2]);
    }
    const at = Date.parse(date);
    if (hash && !Number.isNaN(at)) commits.push({ hash, at, subject, email, added, removed, files });
  }
  return commits;
}

/** The count of occurrences of `needle` in `text`, not overlapping. */
function occurrences(text: string, needle: string): number {
  if (needle === "") return 0;
  let n = 0;
  for (let i = text.indexOf(needle); i >= 0; i = text.indexOf(needle, i + needle.length)) n += 1;
  return n;
}

/** What one Edit or Write tool call changed: the file as it was before (read when the call was seen), and the call's input. */
export function editCounts(tool: "Edit" | "Write", input: Record<string, unknown>, before: string | null): { added: number; removed: number } {
  if (tool === "Write") {
    const content = typeof input.content === "string" ? input.content : "";
    return before === null ? { added: lineCount(content), removed: 0 } : diffCounts(before, content);
  }
  const oldS = typeof input.old_string === "string" ? input.old_string : "";
  const newS = typeof input.new_string === "string" ? input.new_string : "";
  const d = diffCounts(oldS, newS);
  const times = input.replace_all === true && before !== null ? Math.max(1, occurrences(before, oldS)) : 1;
  return { added: d.added * times, removed: d.removed * times };
}

// ---- the tracker --------------------------------------------------------------

export interface LinesAgent {
  id: string;
  name: string;
  role: string;
  /** Null: the agent works in the shared project folder. */
  branch: string | null;
}

interface Stat {
  branch: string;
  runId: string;
  agentId: string;
  agentName: string;
  role: string;
  base: string;
  added: number;
  removed: number;
  files: number;
  commits: number;
  final: boolean;
}

export interface LinesDeps {
  db: Database;
  project: string;
  runId: string;
  emit: (event: Event) => void;
  log: (level: "info" | "warn" | "error", message: string) => void;
  ledger: () => Ledger | null;
  syncNow: () => void;
  /** Something the ledger copies was written. */
  wrote?: () => void;
  /** The role of an agent by id; "" when unknown. */
  roleOf: (agentId: string) => string;
  roleTitle: (role: string) => string | null;
  /** Milliseconds between `lines.updated` events (default 5000). */
  throttleMs?: number;
  now?: () => number;
}

const ZERO_FIGURE: LinesFigure = { added: 0, removed: 0, files: 0, commits: 0, source: "git" };

export class LinesTracker {
  /** Measured this session, with the paths (for the run's distinct files). */
  /** How many times a worktree's figure was computed from git (tests read it to see that a clean worktree is not measured again). */
  computations = 0;
  private measured = new Map<string, { head: string; dirty: boolean; fig: TreeFigure; mergeBase: string }>();
  private pendingEdits = new Map<string, { agent: LinesAgent; path: string; added: number; removed: number }>();
  private projectFigure: { branch: string | null; fig: TreeFigure } = { branch: null, fig: { added: 0, removed: 0, files: 0, paths: new Set() } };
  private warned = new Set<string>();
  private lastJson = "";
  private lastSentAt = -Infinity;
  private pending = false;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private lastUserHead: string | null = null;
  private closed = false;

  constructor(private deps: LinesDeps) {}

  private now(): number {
    return (this.deps.now ?? Date.now)();
  }

  private warnOnce(key: string, message: string) {
    if (this.warned.has(key)) return;
    this.warned.add(key);
    this.deps.log("warn", message);
  }

  // ---- worktrees ------------------------------------------------------------------

  private async mergeBase(row: Pick<WorktreeRow, "base" | "branch">): Promise<string | null> {
    const t = { timeoutMs: READ_TIMEOUT_MS };
    let r = await git(this.deps.project, ["merge-base", row.base, row.branch], t);
    if (r.code !== 0) r = await git(this.deps.project, ["merge-base", "HEAD", row.branch], t);
    return r.code === 0 ? r.stdout.trim() : null;
  }

  /**
   * The net change of a worktree's branch against where it left its base. Recomputed only when the tree is dirty or its HEAD
   * changed since the last time; otherwise the last figure stands. Returns null when it cannot be measured.
   */
  async measure(row: WorktreeRow, i: { ahead: number; dirty: boolean }, force = false): Promise<{ files: number; added: number; removed: number } | null> {
    try {
      const head = (await git(row.path, ["rev-parse", "HEAD"], { timeoutMs: READ_TIMEOUT_MS })).stdout.trim();
      const last = this.measured.get(row.branch);
      let fig: TreeFigure;
      let mb: string;
      if (!force && last && last.head === head && !i.dirty && !last.dirty) {
        fig = last.fig;
        mb = last.mergeBase;
      } else {
        const found = await this.mergeBase(row);
        if (found === null) {
          const stored = this.stat(row.branch);
          return stored ? { files: stored.files, added: stored.added, removed: stored.removed } : null; // the last stored figure stands
        }
        mb = found;
        fig = await treeFigure(row.path, mb);
        this.computations += 1;
        this.measured.set(row.branch, { head, dirty: i.dirty, fig, mergeBase: mb });
        if (!last || last.head !== head || force) await this.collectCommits(row, mb);
      }
      this.saveStat(row, fig, i.ahead, force);
      return { files: fig.files, added: fig.added, removed: fig.removed };
    } catch (e) {
      this.warnOnce(`measure:${row.branch}`, `lines of ${row.branch} not measured: ${(e as Error).message}`);
      const stored = this.stat(row.branch);
      return stored ? { files: stored.files, added: stored.added, removed: stored.removed } : null;
    }
  }

  /** Before a merge or a remove: measures the branch once more and keeps the figure as final, with its commits. Never throws. */
  async finalize(row: WorktreeRow, i: { ahead: number; dirty: boolean }) {
    if (this.stat(row.branch)?.final) return; // the figure of the merge or the removal stands (the cleanup that follows a merge finds it)
    try {
      await this.measure(row, i, true);
    } catch {
      // measure reports its own problems
    }
  }

  private saveStat(row: WorktreeRow, fig: TreeFigure, commits: number, final: boolean) {
    const had = this.stat(row.branch);
    if (had?.final && !final) return; // a final figure is not replaced by a later measurement
    const role = this.deps.roleOf(row.agentId) || had?.role || "";
    this.deps.db
      .query(
        `INSERT OR REPLACE INTO line_stats (branch, run_id, agent_id, agent_name, role, base, added, removed, files, commits, updated_at, final)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
      )
      .run(row.branch, row.runId, row.agentId, row.agent, role, row.base, fig.added, fig.removed, fig.files, commits, this.now(), final ? 1 : 0);
    if (!had || had.added !== fig.added || had.removed !== fig.removed || had.files !== fig.files || had.commits !== commits) this.changed();
  }

  private stat(branch: string): Stat | null {
    const r = this.deps.db.query("SELECT * FROM line_stats WHERE branch = ?").get(branch) as any;
    return r ? statOf(r) : null;
  }

  private stats(): Stat[] {
    return (this.deps.db.query("SELECT * FROM line_stats").all() as any[]).map(statOf);
  }

  // ---- commits --------------------------------------------------------------------

  private insertCommit(c: ReturnType<typeof parseLog>[number], kind: "agent" | "user", meta: { runId: string | null; agentId: string | null; agentName: string | null; role: string | null; branch: string | null }) {
    this.deps.db
      .query(
        `INSERT OR IGNORE INTO line_commits (hash, kind, run_id, agent_id, agent_name, role, branch, at, day, added, removed, files, subject, is_merge)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0)`,
      )
      .run(c.hash, kind, meta.runId, meta.agentId, meta.agentName, meta.role, meta.branch, c.at, localDay(c.at), c.added, c.removed, c.files, c.subject);
  }

  /** The commits of a branch since it left its base, each recorded once. */
  private async collectCommits(row: WorktreeRow, mb: string) {
    const r = await git(this.deps.project, ["-c", "core.quotepath=off", "log", "--no-merges", "--numstat", "--no-renames", "--format=%x1e%H%x1f%aI%x1f%s", `${mb}..${row.branch}`], { timeoutMs: READ_TIMEOUT_MS });
    if (r.code !== 0) return;
    const role = this.deps.roleOf(row.agentId) || null;
    let added = 0;
    for (const c of parseLog(r.stdout)) {
      const before = (this.deps.db.query("SELECT 1 FROM line_commits WHERE hash = ?").get(c.hash) as unknown) !== null;
      this.insertCommit(c, "agent", { runId: row.runId, agentId: row.agentId, agentName: row.agent, role, branch: row.branch });
      if (!before) added += 1;
    }
    if (added > 0) this.changed();
  }

  /** The user's own commits of the last 30 days on the project's branch that no agent branch owns. Only looked at when HEAD moved. */
  private async collectUserCommits(head: string) {
    if (head === this.lastUserHead) return;
    const t = { timeoutMs: READ_TIMEOUT_MS };
    const email = (await git(this.deps.project, ["config", "user.email"], t)).stdout.trim().toLowerCase();
    if (!email) return;
    const r = await git(
      this.deps.project,
      ["-c", "core.quotepath=off", "log", "--no-merges", "--numstat", "--no-renames", "--since=30.days.ago", "--format=%x1e%H%x1f%aI%x1f%s%x1f%ae", "HEAD", "--not", "--branches=metal/*"],
      t,
    );
    if (r.code !== 0) return;
    this.lastUserHead = head;
    for (const c of parseLog(r.stdout)) if (c.email.toLowerCase() === email) this.insertCommit(c, "user", { runId: null, agentId: null, agentName: null, role: "you", branch: null });
  }

  // ---- the project folder ---------------------------------------------------------

  /** Measures the project folder and collects the user's commits. Called with the git poll. */
  async refreshProject() {
    const t = { timeoutMs: READ_TIMEOUT_MS };
    try {
      const head = await git(this.deps.project, ["rev-parse", "HEAD"], t);
      const inside = head.code === 0 || (await git(this.deps.project, ["rev-parse", "--is-inside-work-tree"], t)).stdout.trim() === "true";
      if (!inside) {
        this.setProjectFigure(null, { added: 0, removed: 0, files: 0, paths: new Set() });
        return;
      }
      const branch = (await git(this.deps.project, ["symbolic-ref", "--short", "-q", "HEAD"], t)).stdout.trim() || null;
      const fig = await treeFigure(this.deps.project, head.code === 0 ? "HEAD" : EMPTY_TREE, (p) => p === ".metal" || p.startsWith(".metal/"));
      this.setProjectFigure(branch, fig);
      if (head.code === 0) await this.collectUserCommits(head.stdout.trim());
    } catch (e) {
      this.warnOnce("project", `lines of the project folder not measured: ${(e as Error).message}`);
    }
  }

  private setProjectFigure(branch: string | null, fig: TreeFigure) {
    const was = this.projectFigure;
    this.projectFigure = { branch, fig };
    if (was.branch !== branch || was.fig.added !== fig.added || was.fig.removed !== fig.removed || was.fig.files !== fig.files) this.changed();
  }

  // ---- edits of shared-checkout agents ----------------------------------------------

  /** An Edit or Write call of an agent in the shared folder was seen: what it will change is worked out now, from the file as it is. */
  toolUse(agent: LinesAgent, block: { id?: string; name?: string; input?: Record<string, unknown> }) {
    if (agent.branch !== null || !block.id || (block.name !== "Edit" && block.name !== "Write")) return;
    const input = block.input ?? {};
    if (typeof input.file_path !== "string") return;
    const abs = resolve(this.deps.project, input.file_path);
    if (abs !== this.deps.project && !abs.startsWith(this.deps.project + sep)) return; // outside the project
    let before: string | null = null;
    try {
      if (existsSync(abs) && statSync(abs).size <= MAX_UNTRACKED_BYTES) before = readFileSync(abs, "utf8");
    } catch {
      before = null;
    }
    const { added, removed } = editCounts(block.name, input, before);
    this.pendingEdits.set(block.id, { agent, path: relative(this.deps.project, abs), added, removed });
  }

  /** The result of a tool call: a successful Edit or Write that was seen is stored. */
  toolResult(toolUseId: string, isError: boolean) {
    const p = this.pendingEdits.get(toolUseId);
    if (!p) return;
    this.pendingEdits.delete(toolUseId);
    if (isError) return;
    const at = this.now();
    this.deps.db
      .query("INSERT INTO line_edits (run_id, agent_id, agent_name, role, path, added, removed, at, day) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)")
      .run(this.deps.runId, p.agent.id, p.agent.name, p.agent.role, p.path, p.added, p.removed, at, localDay(at));
    this.changed();
  }

  // ---- for the git tools ----------------------------------------------------------

  /** True while an Edit or Write call of an agent in the shared folder is in flight (between its tool_use and its tool_result). */
  editsInFlight(): boolean {
    return this.pendingEdits.size > 0;
  }

  /** Names of the shared-checkout agents whose counted edits touched `path` (relative to the project folder) in this run. */
  editors(path: string): string[] {
    const rows = this.deps.db.query("SELECT agent_name FROM line_edits WHERE run_id = ? AND path = ? GROUP BY agent_name ORDER BY MIN(id)").all(this.deps.runId, path) as { agent_name: string }[];
    return rows.map((r) => r.agent_name);
  }

  /** Who made a commit, when it is recorded. */
  attribution(hash: string): { kind: "agent" | "user"; agentId: string | null; agentName: string | null; runId: string | null } | null {
    const r = this.deps.db.query("SELECT kind, agent_id, agent_name, run_id FROM line_commits WHERE hash = ?").get(hash) as { kind: string; agent_id: string | null; agent_name: string | null; run_id: string | null } | null;
    return r ? { kind: r.kind === "agent" ? "agent" : "user", agentId: r.agent_id, agentName: r.agent_name, runId: r.run_id } : null;
  }

  /** The lines of every agent branch that has a figure. */
  branchLines(): Map<string, { added: number; removed: number }> {
    return new Map(this.stats().map((s) => [s.branch, { added: s.added, removed: s.removed }]));
  }

  /** The user committed (in the project folder or in an agent's worktree): recorded once, as theirs. */
  recordUserCommit(c: { hash: string; at: number; subject: string; added: number; removed: number; files: number }, branch: string | null) {
    this.insertCommit({ ...c, email: "" }, "user", { runId: null, agentId: null, agentName: null, role: "you", branch });
    this.changed();
  }

  // ---- live figures ---------------------------------------------------------------

  live(): LinesLive {
    const stats = this.stats();
    const edits = this.deps.db
      .query("SELECT run_id, agent_id, SUM(added) AS added, SUM(removed) AS removed, COUNT(DISTINCT path) AS files FROM line_edits GROUP BY run_id, agent_id")
      .all() as { run_id: string; agent_id: string; added: number; removed: number; files: number }[];
    const nonzero = (f: { added: number; removed: number; files: number }) => f.added > 0 || f.removed > 0 || f.files > 0;
    const figureOf = (s: Stat): LinesFigure => ({ added: s.added, removed: s.removed, files: s.files, commits: s.commits, source: "git" });
    const agents: LinesLive["agents"] = [];
    for (const s of stats) if (nonzero(s)) agents.push({ agentId: s.agentId, branch: s.branch, figure: figureOf(s) });
    for (const e of edits) if (nonzero(e)) agents.push({ agentId: e.agent_id, branch: null, figure: { added: e.added, removed: e.removed, files: e.files, commits: 0, source: "edits" } });
    const mine = stats.filter((s) => s.runId === this.deps.runId && nonzero(s));
    const myEdits = edits.filter((e) => e.run_id === this.deps.runId && nonzero(e));
    // Distinct paths over the run: known where this session measured them, otherwise the figure's own count.
    const paths = new Set<string>();
    let unknownFiles = 0;
    for (const s of mine) {
      const m = this.measured.get(s.branch);
      if (m) for (const p of m.fig.paths) paths.add(p);
      else unknownFiles += s.files;
    }
    for (const r of this.deps.db.query("SELECT DISTINCT path FROM line_edits WHERE run_id = ?").all(this.deps.runId) as { path: string }[]) paths.add(r.path);
    const hasGit = mine.length > 0;
    const edited = myEdits.length > 0;
    const run = {
      added: mine.reduce((n, s) => n + s.added, 0) + myEdits.reduce((n, e) => n + e.added, 0),
      removed: mine.reduce((n, s) => n + s.removed, 0) + myEdits.reduce((n, e) => n + e.removed, 0),
      files: Math.min(paths.size + unknownFiles, MAX_FILES),
      commits: mine.reduce((n, s) => n + s.commits, 0),
      branches: mine.length,
      source: (hasGit && edited ? "mixed" : edited ? "edits" : "git") as LinesFigure["source"],
    };
    return {
      asOf: localTime(new Date(this.now())),
      run,
      agents,
      branches: mine.map((s) => ({ branch: s.branch, agentId: s.agentId, agentName: s.agentName, base: s.base, figure: figureOf(s) })),
      projectFolder: {
        branch: this.projectFigure.branch,
        figure: { added: this.projectFigure.fig.added, removed: this.projectFigure.fig.removed, files: this.projectFigure.fig.files, commits: 0, source: "git" },
      },
    };
  }

  /** The lines of the agents of one workflow run, summed; null when none of them has a figure. */
  figureOfAgents(agentIds: Set<string>): LinesFigure | null {
    const live = this.live();
    const hits = live.agents.filter((a) => agentIds.has(a.agentId));
    if (hits.length === 0) return null;
    const kinds = new Set(hits.map((h) => h.figure.source));
    return {
      added: hits.reduce((n, h) => n + h.figure.added, 0),
      removed: hits.reduce((n, h) => n + h.figure.removed, 0),
      files: hits.reduce((n, h) => n + h.figure.files, 0),
      commits: hits.reduce((n, h) => n + h.figure.commits, 0),
      source: kinds.size > 1 ? "mixed" : (hits[0]!.figure.source as LinesFigure["source"]),
    };
  }

  // ---- events ---------------------------------------------------------------------

  /** At most one `lines.updated` in five seconds, and only when the figures changed. The first goes out at once. */
  changed() {
    if (this.closed) return;
    this.pending = true;
    this.deps.wrote?.();
    if (this.timer) return;
    const wait = this.lastSentAt + (this.deps.throttleMs ?? 5000) - this.now();
    if (wait <= 0) this.send();
    else {
      this.timer = setTimeout(() => {
        this.timer = null;
        try {
          this.send();
        } catch {
          // the database was closed under a timer that outlived its project
        }
      }, wait);
      this.timer.unref?.();
    }
  }

  /** The run changed (a New session): the figures of the new run are sent at once. */
  newRun() {
    if (this.closed) return;
    this.pending = true;
    this.deps.wrote?.();
    this.send();
  }

  private send() {
    if (!this.pending || this.closed) return;
    this.pending = false;
    const lines = this.live();
    const { asOf: _asOf, ...rest } = lines;
    const json = JSON.stringify(rest);
    if (json === this.lastJson) return;
    this.lastJson = json;
    this.lastSentAt = this.now();
    this.deps.emit({ event: "lines.updated", lines });
  }

  close() {
    this.closed = true;
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
  }

  // ---- report ---------------------------------------------------------------------

  async report(p: LinesReportParams): Promise<LinesReport> {
    if (p.from > p.to) throw new Error("the range starts after it ends");
    const days = Math.round((Date.parse(`${p.to}T00:00:00Z`) - Date.parse(`${p.from}T00:00:00Z`)) / 86_400_000) + 1;
    if (days > 366) throw new Error("the range is longer than 366 days");
    const ledger = p.scope === "all" ? this.deps.ledger() : null;
    if (ledger) this.deps.syncNow();
    const db = ledger ? ledger.db : this.deps.db;
    const proj = ledger ? "project" : `'${this.deps.project.replace(/'/g, "''")}'`;
    const commits = db
      .query(`SELECT ${proj} AS project, hash, kind, run_id, agent_id, agent_name, role, day, added, removed FROM line_commits WHERE day >= ? AND day <= ?`)
      .all(p.from, p.to) as { project: string; hash: string; kind: string; run_id: string | null; agent_id: string | null; agent_name: string | null; role: string | null; day: string; added: number; removed: number }[];
    const edits = db
      .query(`SELECT ${proj} AS project, run_id, agent_id, agent_name, role, day, added, removed FROM line_edits WHERE day >= ? AND day <= ?`)
      .all(p.from, p.to) as { project: string; run_id: string; agent_id: string; agent_name: string; role: string; day: string; added: number; removed: number }[];

    // Every bucket of the range, zeros included.
    const buckets = new Map<string, { start: string; added: number; removed: number; commits: number }>();
    for (let t = Date.parse(`${p.from}T00:00:00Z`); t <= Date.parse(`${p.to}T00:00:00Z`); t += 86_400_000) {
      const start = bucketStart(new Date(t).toISOString().slice(0, 10), p.bucket);
      if (!buckets.has(start)) buckets.set(start, { start, added: 0, removed: 0, commits: 0 });
    }
    const totals = { added: 0, removed: 0, commits: 0 };
    const groups = new Map<string, { key: string; label: string; added: number; removed: number; commits: number }>();
    const group = (key: string, label: string, added: number, removed: number, commit: number) => {
      const g = groups.get(key) ?? { key, label, added: 0, removed: 0, commits: 0 };
      g.added += added;
      g.removed += removed;
      g.commits += commit;
      groups.set(key, g);
    };
    const roleLabel = (role: string) => (role === "you" ? "You" : (this.deps.roleTitle(role) ?? role.charAt(0).toUpperCase() + role.slice(1)));
    const runs = new Map<string, { project: string; runId: string; commits: number; added: number; removed: number; hashes: string[] }>();
    const bump = (day: string, added: number, removed: number, commit: number) => {
      const b = buckets.get(bucketStart(day, p.bucket));
      if (!b) return;
      b.added += added;
      b.removed += removed;
      b.commits += commit;
      totals.added += added;
      totals.removed += removed;
      totals.commits += commit;
    };
    for (const c of commits) {
      bump(c.day, c.added, c.removed, 1);
      const you = c.kind === "user";
      if (p.groupBy === "role") group(you ? "you" : (c.role ?? "other"), roleLabel(you ? "you" : (c.role ?? "other")), c.added, c.removed, 1);
      else if (p.groupBy === "agent") group(you ? "you" : (c.agent_id ?? "other"), you ? "You" : (c.agent_name ?? "other"), c.added, c.removed, 1);
      else group(c.project, basename(c.project) || c.project, c.added, c.removed, 1);
      if (!you && c.run_id) {
        const k = `${c.project}\u0000${c.run_id}`;
        const r = runs.get(k) ?? { project: c.project, runId: c.run_id, commits: 0, added: 0, removed: 0, hashes: [] };
        r.commits += 1;
        r.added += c.added;
        r.removed += c.removed;
        r.hashes.push(c.hash);
        runs.set(k, r);
      }
    }
    for (const e of edits) {
      bump(e.day, e.added, e.removed, 0);
      if (p.groupBy === "role") group(e.role, roleLabel(e.role), e.added, e.removed, 0);
      else if (p.groupBy === "agent") group(e.agent_id, e.agent_name, e.added, e.removed, 0);
      else group(e.project, basename(e.project) || e.project, e.added, e.removed, 0);
      const k = `${e.project}\u0000${e.run_id}`;
      const r = runs.get(k) ?? { project: e.project, runId: e.run_id, commits: 0, added: 0, removed: 0, hashes: [] };
      r.added += e.added;
      r.removed += e.removed;
      runs.set(k, r);
    }

    const runRows = new Map<string, { title: string | null; startedAt: string }>();
    for (const r of this.deps.db.query("SELECT id, title, started_at FROM runs").all() as { id: string; title: string | null; started_at: string }[]) {
      runRows.set(`${this.deps.project}\u0000${r.id}`, { title: r.title, startedAt: r.started_at });
    }
    const projects = new Map<string, string>([[this.deps.project, basename(this.deps.project) || this.deps.project]]);
    if (ledger) {
      for (const r of ledger.db.query("SELECT project, run_id, title, started_at FROM runs").all() as any[]) runRows.set(`${r.project}\u0000${r.run_id}`, { title: r.title, startedAt: r.started_at });
      for (const path of ledger.projects()) projects.set(path, basename(path) || path);
    }

    // `merged`: how many of a run's commits the project's current branch contains. Only for the project, at most 200 commits looked at.
    let budget = 200;
    let repo = false;
    if (p.scope === "project") repo = (await git(this.deps.project, ["rev-parse", "--verify", "-q", "HEAD"], { timeoutMs: READ_TIMEOUT_MS }).catch(() => ({ code: 1 }))).code === 0;
    const runList = [...runs.values()]
      .map((r) => ({ ...r, number: Number(r.runId.slice(4)) || 0 }))
      .sort((a, b) => b.number - a.number || a.project.localeCompare(b.project))
      .slice(0, 20);
    const outRuns: LinesReport["runs"] = [];
    for (const r of runList) {
      let merged: number | null = null;
      if (p.scope === "project" && repo) {
        merged = 0;
        for (const h of r.hashes) {
          if (budget <= 0) break;
          budget -= 1;
          const res = await git(this.deps.project, ["merge-base", "--is-ancestor", h, "HEAD"], { timeoutMs: READ_TIMEOUT_MS }).catch(() => ({ code: 1 }));
          if (res.code === 0) merged += 1;
        }
      }
      const info = runRows.get(`${r.project}\u0000${r.runId}`);
      outRuns.push({
        project: r.project,
        projectName: basename(r.project) || r.project,
        runId: r.runId,
        number: r.number,
        title: info?.title ?? null,
        startedAt: info ? localTime(new Date(info.startedAt)) : null,
        commits: r.commits,
        added: r.added,
        removed: r.removed,
        merged,
      });
    }
    return {
      from: p.from,
      to: p.to,
      bucket: p.bucket,
      scope: p.scope,
      totals,
      buckets: [...buckets.values()].sort((a, b) => a.start.localeCompare(b.start)),
      groups: [...groups.values()].sort((a, b) => b.added + b.removed - (a.added + a.removed) || a.key.localeCompare(b.key)).slice(0, 50),
      runs: outRuns,
      projects: [...projects.entries()].sort((a, b) => a[0].localeCompare(b[0])).map(([path, name]) => ({ path, name })),
    };
  }
}

function statOf(r: any): Stat {
  return {
    branch: r.branch,
    runId: r.run_id,
    agentId: r.agent_id,
    agentName: r.agent_name,
    role: r.role,
    base: r.base,
    added: r.added,
    removed: r.removed,
    files: r.files,
    commits: r.commits,
    final: r.final === 1,
  };
}
