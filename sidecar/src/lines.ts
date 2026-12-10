// Lines added and removed by the agents of a run.
//
// Two sources, chosen per agent: an agent with a branch (its own worktree, or the one it was started in) is measured by git, as
// the net change of the branch against where it left its base, committed and uncommitted together. An agent in the shared
// project folder is measured from its own successful Edit and Write tool calls, because git cannot tell who wrote a line there.
// History for the report is the sum over commits (churn), recorded once per hash, plus those edits.
//
// Where an agent's count starts. A worktree records the commit it was created at (`fork_sha`). Its figure is the net change of its
// tree against a count base, which starts at that commit and moves forward when the agent takes foreign commits into its tree
// (a reset or checkout onto someone else's commit, a pull, a rebase onto another branch): see `countBase`, fed by the worktree's
// own HEAD reflog. Work that was pushed or merged elsewhere before the base moved is banked, so the figure keeps it. A figure that
// could not be measured is kept and marked stale; so is one from a worktree that has no fork commit, and one whose agent merged
// foreign work in with a true merge (the merged-in side is only approximated). Known limits: agents that share one folder through
// in_worktree_of are credited to the folder's owner; true merges of foreign work are marked stale.
import type { Database } from "bun:sqlite";
import { existsSync, lstatSync, readFileSync, statSync } from "node:fs";
import { lstat, readFile } from "node:fs/promises";
import { basename, join, relative, resolve, sep } from "node:path";
import { git, READ_TIMEOUT_MS } from "./git";
import { localTime, type Event, type LinesFigure, type LinesLive, type LinesReport, type LinesReportParams } from "./protocol";
import type { WorktreeRow } from "./store";
import { bucketStart, localDay } from "./usage";
import type { Ledger } from "./usage-ledger";
import { isJunkPath, isSetupPath } from "./worktree";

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
/** Untracked files read at the same time by `treeFigure`. */
const UNTRACKED_READS_AT_ONCE = 16;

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
export async function untrackedLines(file: string): Promise<number> {
  try {
    const st = await lstat(file); // a symlink is not followed: it could point out of the folder
    if (!st.isFile() || st.size > MAX_UNTRACKED_BYTES) return 0;
    const buf = await readFile(file); // asynchronous: up to 2000 files must not block the event loop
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
    for (const p of paths) fig.paths.add(p);
    // The first MAX_FILES files are read, a few at a time; the rest count as files with no lines.
    const counted = paths.slice(0, MAX_FILES);
    for (let i = 0; i < counted.length; i += UNTRACKED_READS_AT_ONCE) {
      const batch = await Promise.all(counted.slice(i, i + UNTRACKED_READS_AT_ONCE).map((p) => untrackedLines(join(cwd, p))));
      for (const n of batch) fig.added += n;
    }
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

// ---- where the count starts ---------------------------------------------------

export interface ReflogEntry {
  /** The commit HEAD pointed at after the entry. */
  hash: string;
  /** The reflog message, e.g. "commit: fix typo" or "reset: moving to origin/dev". */
  subject: string;
}

/** The lines of `git reflog show HEAD --format=%H%x1f%gs`, newest first as git prints them. */
export function parseReflog(out: string): ReflogEntry[] {
  const entries: ReflogEntry[] = [];
  for (const line of out.split("\n")) {
    if (line === "") continue;
    const [hash = "", subject = ""] = line.split("\x1f");
    if (/^[0-9a-f]{7,64}$/.test(hash)) entries.push({ hash, subject });
  }
  return entries;
}

type ReflogKind = "own" | "move" | "merge" | "abort" | "other";

/**
 * What a reflog message says happened. own: the agent made a commit (commit, amend, cherry-pick, revert, a rebase replaying its
 * commits, am). move: HEAD went to a commit that need not be the agent's (reset, checkout, the start of a rebase, a fast-forward
 * merge or pull). merge: a true merge. abort: a rebase was abandoned. other: nothing that changes who owns what.
 */
export function reflogKind(subject: string): ReflogKind {
  const s = subject.trim();
  if (/^commit \(merge\)/.test(s)) return "merge";
  if (/^(commit|cherry-pick|revert|am)\b/.test(s)) return "own";
  // `pull --rebase` carries the arguments of the pull: "pull --rebase origin main (start): checkout <sha>".
  const rebase = /^(?:rebase(?: -i)?(?:=\w+)?|pull --rebase(?:=\w+)?(?: [^(]*)?) \((\w+)\)/.exec(s);
  if (rebase) {
    const phase = rebase[1];
    if (phase === "start") return "move";
    if (phase === "abort") return "abort";
    if (phase === "finish") return "other";
    return "own"; // pick, reword, squash, fixup, edit, continue, exec
  }
  if (/^(reset|checkout):/.test(s)) return "move";
  if (/^(pull|merge)\b/.test(s)) {
    if (/Already up[ -]to[ -]date/i.test(s)) return "other";
    return /Fast-forward/.test(s) ? "move" : "merge";
  }
  return "other";
}

/** The commits in a reflog that the agent made itself, newest first as given. */
export function ownCommits(entries: ReflogEntry[]): string[] {
  return entries.filter((e) => reflogKind(e.subject) === "own").map((e) => e.hash);
}

export interface CountBase {
  /** The commit the lines are counted from: the net change of the tree against it is the agent's. */
  base: string;
  /** True when a true merge was seen: what the merged-in side brought is only approximated. */
  stale: boolean;
  /** The stretches the base moved away from, each from its base to the HEAD the agent left behind. Work in them is banked if it is kept elsewhere. */
  segments: { base: string; head: string }[];
  /** Every commit the agent made, in the order they were made, including those before a base move. */
  own: string[];
}

/**
 * Where to start counting an agent's lines, worked out from its worktree's HEAD reflog (`entries`, newest first, as
 * `git reflog show HEAD --format=%H%x1f%gs` prints them). It starts at `forkSha`. Commits the agent makes leave it alone. A reset or
 * checkout onto a commit that is not on the agent's own line since the base, a rebase that starts on another commit, and a
 * fast-forward pull or merge move it to that commit: everything up to there is somebody else's. A true merge moves it to the
 * merged-in parent when `parentsOf` can tell, and marks the figure stale either way. A rebase that is aborted puts it back.
 * `isAncestor(a, b)` says whether a is an ancestor of b; it is only asked about a target that is not obviously the agent's own.
 */
export async function countBase(
  forkSha: string,
  entries: ReflogEntry[],
  isAncestor: (ancestor: string, descendant: string) => boolean | Promise<boolean>,
  parentsOf?: (hash: string) => string[] | Promise<string[]>,
  startHead?: string,
): Promise<CountBase> {
  let base = forkSha;
  // `startHead`: the reflog does not start at the base but at this commit (a worktree made again from its branch tip).
  let head = startHead ?? forkSha;
  let stale = false;
  let chain = new Set<string>(); // the agent's own commits since the base
  const segments: { base: string; head: string }[] = [];
  const own: string[] = [];
  let rebase: { base: string; chain: Set<string>; segments: number } | null = null;
  const moveTo = async (target: string) => {
    const within = target === head || target === base || chain.has(target) || ((await isAncestor(base, target)) && (await isAncestor(target, head)));
    if (!within) {
      if (head !== base) segments.push({ base, head });
      base = target;
      chain = new Set();
    }
    head = target;
  };
  for (const e of [...entries].reverse()) {
    switch (reflogKind(e.subject)) {
      case "own":
        chain.add(e.hash);
        own.push(e.hash);
        head = e.hash;
        break;
      case "move":
        if (/^(?:rebase|pull --rebase)/.test(e.subject)) rebase = { base, chain: new Set(chain), segments: segments.length };
        await moveTo(e.hash);
        break;
      case "merge": {
        stale = true;
        let parents: string[] = [];
        try {
          parents = (await parentsOf?.(e.hash)) ?? [];
        } catch {
          parents = [];
        }
        const foreign = parents[1];
        if (foreign && foreign !== base) {
          base = foreign;
          chain = new Set([...chain, e.hash]);
        }
        head = e.hash;
        break;
      }
      case "abort":
        if (rebase) {
          base = rebase.base;
          chain = rebase.chain;
          segments.length = rebase.segments;
          rebase = null;
        }
        head = e.hash;
        break;
      default:
        head = e.hash;
    }
  }
  return { base, stale, segments, own };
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
  stale: boolean;
  /** The commit the figure is counted from; null for a row written before lines were counted from the fork commit. */
  countFrom: string | null;
  /** What was kept from before the count base moved (already part of added, removed and files). */
  banked: Banked;
}

interface Banked {
  added: number;
  removed: number;
  files: number;
  /** How many base moves it covers (the segments of `countBase`). */
  moves: number;
}

/** What a worktree's figure is counted from, and what it is made of. */
interface Plan {
  base: string;
  stale: boolean;
  /** No fork commit is known: the base is the merge base, as before. */
  fallback: boolean;
  segments: { base: string; head: string }[];
  /** Commits the agent made itself (reflog), newest first. */
  own: string[];
  /** The worktree was made again from its branch after its folder was removed: its reflog starts at the branch tip, not at the fork. */
  restored?: boolean;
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

const USER_DAYS = 30;

export class LinesTracker {
  /** Measured this session, with the paths (for the run's distinct files). */
  /** How many times a worktree's figure was computed from git (tests read it to see that a clean worktree is not measured again). */
  computations = 0;
  private measured = new Map<string, { head: string; dirty: boolean; fig: TreeFigure; plan: Plan; commits: number }>();
  /** Every commit any agent made, by its reflog: the user's commits never include these. */
  private ownHashes = new Set<string>();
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

  /** Where the count of a worktree starts, from its HEAD reflog (or, with no fork commit on record, the merge base). Null: no merge base either. */
  private async plan(row: WorktreeRow, had: Stat | null = null): Promise<Plan | null> {
    const t = { timeoutMs: READ_TIMEOUT_MS };
    const rl = await git(row.path, ["reflog", "show", "HEAD", "--format=%H%x1f%gs"], t);
    if (rl.code !== 0) throw new Error(`git reflog failed: ${rl.stderr.trim().split("\n")[0] || `exit ${rl.code}`}`);
    let entries = parseReflog(rl.stdout);
    // A worktree made again from its branch (its folder was removed to save disk) starts its reflog at the branch tip, not at the
    // fork commit. What git writes there depends on its version (an entry with no message, "reset: moving to HEAD", or both), so it is
    // told by the commit, not by the wording. That tip is not somebody else's work: the count goes on from where it was.
    const tip = entries[entries.length - 1]?.hash;
    const restored = !!row.forkSha && tip !== undefined && tip !== row.forkSha;
    if (restored) {
      const made = (e: ReflogEntry | undefined) => e !== undefined && e.hash === tip && (e.subject.trim() === "" || e.subject.trim() === "reset: moving to HEAD");
      while (made(entries[entries.length - 1])) entries = entries.slice(0, -1);
    }
    if (!row.forkSha) {
      const mb = await this.mergeBase(row);
      return mb === null ? null : { base: mb, stale: true, fallback: true, segments: [], own: ownCommits(entries) };
    }
    const known = new Map<string, boolean>();
    const isAncestor = async (a: string, b: string) => {
      const key = `${a} ${b}`;
      let v = known.get(key);
      if (v === undefined) {
        const r = await git(this.deps.project, ["merge-base", "--is-ancestor", a, b], t);
        if (r.code > 1) throw new Error(`git merge-base failed: ${r.stderr.trim().split("\n")[0] || `exit ${r.code}`}`);
        v = r.code === 0;
        known.set(key, v);
      }
      return v;
    };
    const parentsOf = async (hash: string) => (await git(this.deps.project, ["rev-list", "--parents", "-n", "1", hash], t)).stdout.trim().split(" ").slice(1);
    if (restored) {
      // The moves before the removal are not in the new reflog. The stored base says where the count was, with as many banked segments
      // as were counted; what happened since the folder is back is read from the new reflog, starting at the branch tip.
      if (had?.countFrom && had.countFrom !== row.forkSha) {
        const cb = await countBase(had.countFrom, entries, isAncestor, parentsOf, tip);
        const kept = Array.from({ length: had.banked.moves }, () => ({ base: had.countFrom!, head: had.countFrom! }));
        return { base: cb.base, stale: cb.stale || had.stale, fallback: false, segments: kept.concat(cb.segments), own: cb.own.reverse(), restored };
      }
      // Nothing stored, or the fork commit (which is also what a count that lost its moves reads): the branch's own reflog, which
      // outlives the folder, says whether the agent moved onto somebody else's work.
      const byBranch = await this.branchBase(row.branch, row.forkSha, isAncestor, parentsOf);
      if (byBranch) return { base: byBranch.base, stale: byBranch.stale || (had?.stale ?? false), fallback: false, segments: byBranch.segments, own: byBranch.own.reverse(), restored };
      const cb = await countBase(row.forkSha, entries, isAncestor, parentsOf, tip);
      return { base: cb.base, stale: cb.stale || (had?.stale ?? false), fallback: false, segments: cb.segments, own: cb.own.reverse(), restored };
    }
    const cb = await countBase(row.forkSha, entries, isAncestor, parentsOf);
    return { base: cb.base, stale: cb.stale, fallback: false, segments: cb.segments, own: cb.own.reverse() };
  }

  /**
   * The count base by the reflog of the branch itself (in the project repository), which is kept when the worktree folder is removed.
   * It has the resets, pulls and commits made on the branch, but not what a rebase did step by step: that is one entry, `rebase
   * (finish): refs/heads/<branch> onto <sha>` (also `pull --rebase <args> (finish)`), which counts as a move to <sha>, as the start
   * of a rebase does in a HEAD reflog. If <sha> cannot be read from it the figure is stale. Null: the branch has no reflog.
   */
  private async branchBase(branch: string, forkSha: string, isAncestor: (a: string, b: string) => Promise<boolean>, parentsOf: (hash: string) => Promise<string[]>): Promise<CountBase | null> {
    const r = await git(this.deps.project, ["reflog", "show", `refs/heads/${branch}`, "--format=%H%x1f%gs"], { timeoutMs: READ_TIMEOUT_MS });
    if (r.code !== 0) return null;
    const read = parseReflog(r.stdout);
    // A branch that was made again from the commit its worktree was removed at starts there: its reflog says nothing about before.
    if (read.length === 0 || read[read.length - 1]!.hash !== forkSha) return null;
    let unread = false;
    const entries: ReflogEntry[] = [];
    for (const e of read) {
      entries.push(e);
      if (!/^(?:rebase|pull --rebase)\b.*\(finish\): refs\/heads\//.test(e.subject.trim())) continue;
      const onto = /\sonto ([0-9a-f]{40}|[0-9a-f]{64})$/.exec(e.subject.trim())?.[1];
      if (onto) entries.push({ hash: onto, subject: `reset: moving to ${onto}` }); // just before the finish, as entries are newest first
      else unread = true;
    }
    const cb = await countBase(forkSha, entries, isAncestor, parentsOf);
    return unread ? { ...cb, stale: true } : cb;
  }

  /** True when `head` is also reachable from a ref other than the branch of `row` (another branch, a remote branch): it was kept somewhere. */
  private async keptElsewhere(row: WorktreeRow, head: string): Promise<boolean> {
    const r = await git(this.deps.project, ["for-each-ref", "--contains", head, "--format=%(refname)"], { timeoutMs: READ_TIMEOUT_MS });
    if (r.code !== 0) throw new Error(`git for-each-ref failed: ${r.stderr.trim().split("\n")[0] || `exit ${r.code}`}`);
    return r.stdout.split("\n").some((ref) => ref !== "" && ref !== `refs/heads/${row.branch}` && !ref.startsWith("refs/stash"));
  }

  /**
   * What the stretches the count base moved away from are worth. The work of a stretch is banked when its last HEAD is kept in
   * another ref (it was pushed or merged); work that is nowhere else was thrown away and is not counted. Worked out once per base
   * move; work pushed only after the move is not added later.
   */
  private async bank(row: WorktreeRow, had: Stat | null, plan: Plan): Promise<Banked> {
    const kept = had?.banked ?? { added: 0, removed: 0, files: 0, moves: 0 };
    if (plan.segments.length === kept.moves) return kept;
    const banked: Banked = { added: 0, removed: 0, files: 0, moves: plan.segments.length };
    const paths = new Set<string>();
    for (const seg of plan.segments) {
      if (!(await this.keptElsewhere(row, seg.head))) continue;
      const r = await git(this.deps.project, ["-c", "core.quotepath=off", "diff", "--numstat", "-z", "--no-renames", "--no-ext-diff", seg.base, seg.head], { timeoutMs: READ_TIMEOUT_MS });
      if (r.code !== 0) throw new Error(`git diff failed: ${r.stderr.trim().split("\n")[0] || `exit ${r.code}`}`);
      for (const n of parseNumstat(r.stdout)) {
        banked.added += n.added;
        banked.removed += n.removed;
        paths.add(n.path);
      }
    }
    banked.files = paths.size;
    return banked;
  }

  /**
   * The net change of a worktree's agent: its tree against the count base (see `countBase`), plus what was banked. Recomputed only
   * when the tree is dirty or its HEAD changed since the last time; otherwise the last figure stands. A folder that is gone leaves
   * the last stored figure, which becomes final. A measurement that fails keeps the stored figure and marks it stale (the next
   * success clears that). Returns null only when nothing was ever stored and nothing could be measured.
   */
  async measure(row: WorktreeRow, i: { ahead: number; dirty: boolean }, force = false): Promise<{ files: number; added: number; removed: number; stale: boolean } | null> {
    const had = this.stat(row.branch);
    const stored = () => {
      const now = this.stat(row.branch);
      return now ? { files: now.files, added: now.added, removed: now.removed, stale: now.stale } : null;
    };
    if (!existsSync(row.path)) {
      // The folder is gone (the agent or the user removed it): there is nothing left to measure.
      this.markFinal(row.branch);
      return stored();
    }
    try {
      const headResult = await git(row.path, ["rev-parse", "HEAD"], { timeoutMs: READ_TIMEOUT_MS });
      if (headResult.code !== 0) throw new Error(`git rev-parse failed: ${headResult.stderr.trim().split("\n")[0] || `exit ${headResult.code}`}`);
      const head = headResult.stdout.trim();
      const last = this.measured.get(row.branch);
      let fig: TreeFigure;
      let plan: Plan;
      let commits: number;
      if (!force && last && last.head === head && !i.dirty && !last.dirty) {
        fig = last.fig;
        plan = last.plan;
        commits = last.commits;
      } else {
        const moved = !last || last.head !== head || force;
        const found = !moved && last ? last.plan : await this.plan(row, had);
        if (found === null) {
          this.markStale(row.branch); // an old worktree whose base is gone: the last stored figure stands
          return stored();
        }
        plan = found;
        fig = await treeFigure(row.path, plan.base, (p) => isSetupPath(p, row.setupPaths));
        this.computations += 1;
        commits = moved ? await this.collectCommits(row, plan, i.ahead) : (last?.commits ?? i.ahead);
        this.measured.set(row.branch, { head, dirty: i.dirty, fig, plan, commits });
      }
      const banked = await this.bank(row, had, plan);
      // An old worktree (no fork commit) is counted from the merge base, which reads 0 once its work is merged: the figure stored
      // before stands then, and is not replaced by that 0.
      if (plan.fallback && fig.added === 0 && fig.removed === 0 && had && had.added + had.removed > 0) {
        this.markStale(row.branch);
        return stored();
      }
      this.saveStat(row, fig, Math.max(commits, banked.moves > 0 || plan.restored ? (had?.commits ?? 0) : 0), { final: force, stale: plan.stale, countFrom: plan.fallback ? null : plan.base, banked });
      return stored() ?? { files: fig.files, added: fig.added, removed: fig.removed, stale: plan.stale };
    } catch (e) {
      this.warnOnce(`measure:${row.branch}`, `lines of ${row.branch} not measured: ${(e as Error).message}`);
      this.markStale(row.branch);
      return stored();
    }
  }

  /** The agent of a worktree whose folder was removed (its figure was kept as final) is reopened: the figure is measured again from now on. */
  reopened(branch: string) {
    this.deps.db.query("UPDATE line_stats SET final = 0 WHERE branch = ? AND final = 1").run(branch);
  }

  /** Before a merge or a remove: measures the branch once more and keeps the figure as final, with its commits. Never throws. */
  async finalize(row: WorktreeRow, i: { ahead: number; dirty: boolean }) {
    if (this.stat(row.branch)?.final) return; // the figure of the merge or the removal stands (the cleanup that follows a merge finds it)
    try {
      await this.measure(row, i, true);
    } catch {
      // measure reports its own problems
    }
    this.markFinal(row.branch); // whatever the last measurement left stands, measured or not
  }

  /**
   * Puts right the figures that were stored from the fork commit although the agent had moved onto somebody else's work (a worktree
   * that was made again after its folder was removed lost that move, and the whole of the foreign work was counted as the agent's).
   * Only figures that are not measured any more are touched: final ones, and those whose folder is gone. The base is read from the
   * branch's reflog and the figure is the committed change from there to the branch tip. Returns how many were changed. Never throws.
   */
  async repair(rows: WorktreeRow[]): Promise<number> {
    const t = { timeoutMs: READ_TIMEOUT_MS };
    let fixed = 0;
    for (const row of rows) {
      if (this.closed) return fixed;
      try {
        const had = this.stat(row.branch);
        if (!had || !row.forkSha || had.countFrom !== row.forkSha) continue;
        if (!had.final && existsSync(row.path)) continue; // still measured: `plan` reads the same reflog
        const isAncestor = async (a: string, b: string) => (await git(this.deps.project, ["merge-base", "--is-ancestor", a, b], t)).code === 0;
        const parentsOf = async (hash: string) => (await git(this.deps.project, ["rev-list", "--parents", "-n", "1", hash], t)).stdout.trim().split(" ").slice(1);
        const cb = await this.branchBase(row.branch, row.forkSha, isAncestor, parentsOf);
        if (!cb || cb.base === row.forkSha) continue;
        const tip = await git(this.deps.project, ["rev-parse", "--verify", "--quiet", `refs/heads/${row.branch}^{commit}`], t);
        if (tip.code !== 0) continue;
        const d = await git(this.deps.project, ["-c", "core.quotepath=off", "diff", "--numstat", "-z", "--no-renames", "--no-ext-diff", cb.base, tip.stdout.trim()], t);
        if (d.code !== 0) continue;
        const stats = parseNumstat(d.stdout);
        const plan: Plan = { base: cb.base, stale: cb.stale, fallback: false, segments: cb.segments, own: cb.own };
        const banked = await this.bank(row, had, plan);
        const added = banked.added + stats.reduce((n, s) => n + s.added, 0);
        const removed = banked.removed + stats.reduce((n, s) => n + s.removed, 0);
        const files = Math.min(banked.files + stats.length, MAX_FILES);
        this.deps.db
          .query("UPDATE line_stats SET added = ?, removed = ?, files = ?, stale = ?, count_from = ?, banked_added = ?, banked_removed = ?, banked_files = ?, bank_moves = ?, updated_at = ? WHERE branch = ?")
          .run(added, removed, files, cb.stale ? 1 : 0, cb.base, banked.added, banked.removed, banked.files, banked.moves, this.now(), row.branch);
        this.measured.delete(row.branch);
        this.deps.log("info", `lines of ${row.branch} counted again from ${cb.base.slice(0, 9)}: +${added} -${removed} (was +${had.added} -${had.removed})`);
        fixed += 1;
      } catch (e) {
        this.warnOnce(`repair:${row.branch}`, `lines of ${row.branch} not put right: ${(e as Error).message}`);
      }
    }
    if (fixed > 0) this.changed();
    return fixed;
  }

  private markFinal(branch: string) {
    this.deps.db.query("UPDATE line_stats SET final = 1 WHERE branch = ? AND final = 0").run(branch);
  }

  /** A figure that could not be brought up to date keeps its numbers and is marked stale (never a final one). */
  private markStale(branch: string) {
    const r = this.deps.db.query("UPDATE line_stats SET stale = 1 WHERE branch = ? AND stale = 0 AND final = 0").run(branch);
    if (r.changes > 0) this.changed();
  }

  private saveStat(row: WorktreeRow, fig: TreeFigure, commits: number, o: { final: boolean; stale: boolean; countFrom: string | null; banked: Banked }) {
    const had = this.stat(row.branch);
    if (had?.final && !o.final) return; // a final figure is not replaced by a later measurement
    const role = this.deps.roleOf(row.agentId) || had?.role || "";
    const added = o.banked.added + fig.added;
    const removed = o.banked.removed + fig.removed;
    const files = Math.min(o.banked.files + fig.files, MAX_FILES);
    this.deps.db
      .query(
        `INSERT OR REPLACE INTO line_stats (branch, run_id, agent_id, agent_name, role, base, added, removed, files, commits, updated_at, final, stale, count_from, banked_added, banked_removed, banked_files, bank_moves)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
      )
      .run(row.branch, row.runId, row.agentId, row.agent, role, row.base, added, removed, files, commits, this.now(), o.final ? 1 : 0, o.stale ? 1 : 0, o.countFrom, o.banked.added, o.banked.removed, o.banked.files, o.banked.moves);
    if (!had || had.added !== added || had.removed !== removed || had.files !== files || had.commits !== commits || had.stale !== o.stale) this.changed();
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

  /**
   * The commits the agent made itself (its reflog says so) that are in its tree since the fork, each recorded once. A commit that
   * was first taken for the user's (their e-mail is on it) and is claimed here becomes the agent's. Commits in the range that the
   * agent did not make (pulled in, the base it reset onto) are not recorded. Returns the number of the agent's commits in its tree.
   */
  private async collectCommits(row: WorktreeRow, plan: Plan, fallbackCount: number): Promise<number> {
    for (const h of plan.own) this.ownHashes.add(h);
    if (plan.own.length === 0) return 0;
    const t = { timeoutMs: READ_TIMEOUT_MS };
    const range = await git(row.path, ["rev-list", `${row.forkSha ?? plan.base}..HEAD`], t);
    if (range.code !== 0) return fallbackCount;
    const inTree = new Set(range.stdout.split("\n").filter((h) => h !== ""));
    const mine = plan.own.filter((h) => inTree.has(h));
    const role = this.deps.roleOf(row.agentId) || null;
    let changed = false;
    for (let k = 0; k < mine.length; k += 100) {
      const r = await git(
        this.deps.project,
        ["-c", "core.quotepath=off", "log", "--no-walk=unsorted", "--no-merges", "--numstat", "--no-renames", "--format=%x1e%H%x1f%aI%x1f%s", ...mine.slice(k, k + 100)],
        t,
      );
      if (r.code !== 0) continue;
      for (const c of parseLog(r.stdout)) {
        const was = this.deps.db.query("SELECT kind FROM line_commits WHERE hash = ?").get(c.hash) as { kind: string } | null;
        if (was === null) {
          this.insertCommit(c, "agent", { runId: row.runId, agentId: row.agentId, agentName: row.agent, role, branch: row.branch });
          changed = true;
        } else if (was.kind === "user") {
          this.deps.db
            .query("UPDATE line_commits SET kind = 'agent', run_id = ?, agent_id = ?, agent_name = ?, role = ?, branch = ? WHERE hash = ? AND kind = 'user'")
            .run(row.runId, row.agentId, row.agent, role, row.branch, c.hash);
          changed = true;
        }
      }
    }
    if (changed) this.changed();
    return mine.length;
  }

  /** The user's own commits of the last 30 days on the project's branch that no agent branch owns. Only looked at when HEAD moved. */
  private async collectUserCommits(head: string) {
    if (head === this.lastUserHead) return;
    const t = { timeoutMs: READ_TIMEOUT_MS };
    const email = (await git(this.deps.project, ["config", "user.email"], t)).stdout.trim().toLowerCase();
    if (!email) return;
    const r = await git(
      this.deps.project,
      ["-c", "core.quotepath=off", "log", "--no-merges", "--numstat", "--no-renames", `--since=${USER_DAYS}.days.ago`, "--format=%x1e%H%x1f%aI%x1f%s%x1f%ae", "HEAD", "--not", "--branches=metal/*"],
      t,
    );
    if (r.code !== 0) return;
    this.lastUserHead = head;
    // Agents commit with the user's git identity: a commit that an agent's reflog claims is the agent's, whatever its e-mail says.
    for (const c of parseLog(r.stdout)) if (c.email.toLowerCase() === email && !this.ownHashes.has(c.hash)) this.insertCommit(c, "user", { runId: null, agentId: null, agentName: null, role: "you", branch: null });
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
    const figureOf = (s: Stat): LinesFigure => ({ added: s.added, removed: s.removed, files: s.files, commits: s.commits, source: "git", stale: s.stale });
    const agents: LinesLive["agents"] = [];
    for (const s of stats) if (nonzero(s)) agents.push({ agentId: s.agentId, branch: s.branch, figure: figureOf(s) });
    for (const e of edits) if (nonzero(e)) agents.push({ agentId: e.agent_id, branch: null, figure: { added: e.added, removed: e.removed, files: e.files, commits: 0, source: "edits", stale: false } });
    const mine = stats.filter((s) => s.runId === this.deps.runId && nonzero(s));
    const myEdits = edits.filter((e) => e.run_id === this.deps.runId && nonzero(e));
    // Distinct paths over the run: known where this session measured them, otherwise the figure's own count.
    const paths = new Set<string>();
    let unknownFiles = 0;
    for (const s of mine) {
      const m = this.measured.get(s.branch);
      if (m) for (const p of m.fig.paths) paths.add(p);
      else unknownFiles += s.files;
      if (m) unknownFiles += s.banked.files;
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
      stale: mine.some((s) => s.stale),
    };
    // The user's own commits of the last 30 days: a figure of their own, never part of the run, the agents or the branches.
    const u = this.deps.db
      .query("SELECT COUNT(*) AS commits, COALESCE(SUM(added), 0) AS added, COALESCE(SUM(removed), 0) AS removed, COALESCE(SUM(files), 0) AS files FROM line_commits WHERE kind = 'user' AND at >= ?")
      .get(this.now() - USER_DAYS * 86_400_000) as { commits: number; added: number; removed: number; files: number };
    const user: LinesFigure = { added: u.added, removed: u.removed, files: u.files, commits: u.commits, source: "git", stale: false };
    return {
      asOf: localTime(new Date(this.now())),
      run,
      agents,
      branches: mine.map((s) => ({ branch: s.branch, agentId: s.agentId, agentName: s.agentName, base: s.base, figure: figureOf(s) })),
      projectFolder: {
        branch: this.projectFigure.branch,
        figure: { added: this.projectFigure.fig.added, removed: this.projectFigure.fig.removed, files: this.projectFigure.fig.files, commits: 0, source: "git", stale: false },
      },
      user,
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
      stale: hits.some((h) => h.figure.stale),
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

    // `merged`: how many of a run's commits the current branch of the run's own project contains, at most 200 commits looked at. A
    // project whose folder is gone or that has no commit yet is null. `stale`: the open project's figure of the run could not be kept
    // up to date (only its state.db has line_stats, so runs of other projects are never marked).
    let budget = 200;
    const repos = new Map<string, boolean>();
    const hasHead = async (path: string) => {
      let ok = repos.get(path);
      if (ok === undefined) {
        ok = existsSync(path) && (await git(path, ["rev-parse", "--verify", "-q", "HEAD"], { timeoutMs: READ_TIMEOUT_MS }).catch(() => ({ code: 1 }))).code === 0;
        repos.set(path, ok);
      }
      return ok;
    };
    const staleRuns = new Set((this.deps.db.query("SELECT DISTINCT run_id FROM line_stats WHERE stale = 1").all() as { run_id: string | null }[]).map((x) => x.run_id));
    const runList = [...runs.values()]
      .map((r) => ({ ...r, number: Number(r.runId.slice(4)) || 0 }))
      .sort((a, b) => b.number - a.number || a.project.localeCompare(b.project))
      .slice(0, 20);
    const outRuns: LinesReport["runs"] = [];
    for (const r of runList) {
      let merged: number | null = null;
      if (await hasHead(r.project)) {
        merged = 0;
        for (const h of r.hashes) {
          if (budget <= 0) break;
          budget -= 1;
          const res = await git(r.project, ["merge-base", "--is-ancestor", h, "HEAD"], { timeoutMs: READ_TIMEOUT_MS }).catch(() => ({ code: 1 }));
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
        ...(r.project === this.deps.project && staleRuns.has(r.runId) ? { stale: true } : {}),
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
    stale: r.stale === 1,
    countFrom: r.count_from ?? null,
    banked: { added: r.banked_added ?? 0, removed: r.banked_removed ?? 0, files: r.banked_files ?? 0, moves: r.bank_moves ?? 0 },
  };
}
