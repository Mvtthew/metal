// Git for the Code area (round 3, part 3): status, diff, stage, commit, discard, log, branches, and the remote (fetch, pull, push, pull request).
//
// Every command is an argument array run through `run()` of git.ts (no shell), with a timeout and an output cap. Commands that change
// anything go through the repository's queue; reads use --no-optional-locks and run beside it. The sidecar never forces anything: no
// --force, no reset, no clean, no rebase, no stash, no branch deletion (rule 1 of part 3b), and a worktree an agent works in is read only.
import { existsSync, lstatSync, openSync, readSync, closeSync, readlinkSync, realpathSync, unlinkSync, accessSync, constants, statSync } from "node:fs";
import { delimiter, dirname, isAbsolute, join, resolve, sep } from "node:path";
import {
  type GitQueue,
  type GitService,
  type Ran,
  computeSummary,
  diffHashOf,
  explainFailure,
  firstLine,
  hunkLines,
  LINE_CAP,
  MIB,
  NO_REPOSITORY,
  parseDiffText,
  parseNumstatZ,
  parseStatusEntries,
  parseStatusV2,
  run,
  READ_TIMEOUT_MS,
  type RawHunk,
  type StatusEntry,
  TimedOut,
} from "./git";
import { untrackedLines } from "./lines";
import {
  localTime,
  type GitBranch,
  type GitBranches,
  type GitCommit,
  type GitCommitResult,
  type GitDiff,
  type GitDiscardResult,
  type GitFile,
  type GitItem,
  type GitLog,
  type GitPrResult,
  type GitPullResult,
  type GitPushResult,
  type GitShow,
  type GitStatus,
  type GitSummary,
} from "./protocol";
import type { WorktreeRow } from "./store";
import { isJunkPath } from "./worktree";

const EMPTY_TREE = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const MAX_FILES = 2000;
const MAX_BRANCHES = 100;
const LOG_CHAIN_LIMIT = 5000;

export const GH_MISSING = "The GitHub CLI (gh) is not installed. Install it from https://cli.github.com, or push the branch and open the pull request on the website.";
export const GH_NOT_SIGNED_IN = 'gh is not signed in. Run "gh auth login" in a terminal.';
export const NO_REMOTE = "This repository has no remote. Add one with: git remote add origin <url>";

/** Where `gh` is looked for: PATH, plus the usual install folders an app started from Finder does not have. */
export function findGh(): string | null {
  const dirs = [...(process.env.PATH ?? "").split(delimiter).filter((d) => d !== ""), "/opt/homebrew/bin", "/usr/local/bin"];
  for (const dir of dirs) {
    const file = join(dir, "gh");
    try {
      if (statSync(file).isFile()) {
        accessSync(file, constants.X_OK);
        return file;
      }
    } catch {
      // not here
    }
  }
  return null;
}

export interface GitToolsDeps {
  project: string;
  queue: GitQueue;
  service: () => GitService | null;
  /** The worktree row of an agent branch. */
  worktree: (branch: string) => WorktreeRow | undefined;
  /** True while an open agent works in the worktree of this branch. */
  inUse: (branch: string) => boolean;
  /** Open agents whose folder is the target (null: the shared project folder). */
  workingAgents: (branch: string | null) => { agentId: string; name: string }[];
  /** True while an open agent has an Edit or Write call in flight in the project folder. */
  editsInFlight: () => boolean;
  /** Names of the shared-checkout agents whose counted edits touched a file this run. */
  editors: (path: string) => string[];
  /** The lines of each agent branch, from the lines tracker. */
  branchLines: () => Map<string, { added: number; removed: number }>;
  /** Who made a commit, from `line_commits`; null when it is not recorded. */
  attribution: (hash: string) => { kind: "agent" | "user"; agentId: string | null; agentName: string | null; runId: string | null } | null;
  /** The user committed in a target: remembered as the user's, so the lines report counts it under "you". */
  recordUserCommit?: (c: { hash: string; at: number; subject: string; added: number; removed: number; files: number }, branch: string | null) => void;
  /** Called after every write, once the queue is free: the worktree list and the lines are looked at again. Must not throw. */
  afterWrite?: () => Promise<void>;
  /** The git program (tests point it at a stub). */
  gitBinary?: string;
  /** Where `gh` is (null: not installed). */
  gh?: () => string | null;
  /** Timeouts in ms: local commands 20 s, reads 15 s, commands that talk to a remote 60 s. */
  timeouts?: Partial<{ local: number; read: number; remote: number }>;
}

interface Target {
  branch: string | null;
  row: WorktreeRow | null;
  /** The top level of the repository the target is in; null when it is in none. */
  root: string | null;
}

const ZERO_STATUS = (branch: string | null, reason: string): GitStatus => ({
  branch,
  repo: false,
  reason,
  current: null,
  detached: false,
  head: null,
  upstream: null,
  ahead: 0,
  behind: 0,
  base: null,
  aheadOfBase: 0,
  operation: null,
  files: [],
  totalFiles: 0,
  truncated: false,
  workingAgents: [],
  canWrite: false,
  writeBlockedReason: reason,
});

const OPERATION_FILES: [file: string, name: NonNullable<GitSummary["operation"]>][] = [
  ["MERGE_HEAD", "merge"],
  ["rebase-merge", "rebase"],
  ["rebase-apply", "rebase"],
  ["CHERRY_PICK_HEAD", "cherry-pick"],
  ["REVERT_HEAD", "revert"],
];

/** A path as the requests send it: relative, inside the repository, not a way to name everything. Throws `bad path`. */
export function checkPath(p: unknown): string {
  if (typeof p !== "string" || p === "" || p.includes("\0") || p.includes("\n") || p.startsWith("/") || p.startsWith(":") || isAbsolute(p)) throw new Error(`bad path: ${String(p)}`);
  const parts = p.split("/");
  if (parts.some((s) => s === "" || s === "." || s === "..") || parts[0] === ".git") throw new Error(`bad path: ${p}`);
  return p;
}

/** A branch, ref or remote name that is safe to hand to git as an argument (it cannot be read as an option). */
function checkName(s: unknown, what: string): string {
  if (typeof s !== "string" || s.trim() === "" || s.startsWith("-") || /[\0\n\r]/.test(s)) throw new Error(`bad ${what}: ${String(s)}`);
  return s;
}

const lit = (p: string) => `:(literal)${p}`;

function inside(root: string, p: string): boolean {
  return p === root || p.startsWith(root.endsWith(sep) ? root : root + sep);
}

function ago(iso: string): string {
  const t = Date.parse(iso);
  return Number.isNaN(t) ? iso : localTime(new Date(t));
}

/** The text of a hunk request that cannot proceed. */
const CHANGED = (path: string) => `${path} changed since you looked at it. Reload the diff.`;

interface LogRecord {
  hash: string;
  author: string;
  time: string;
  parents: string[];
  subject: string;
  added: number;
  removed: number;
  files: number;
}

/** The output of `git log --format=%x1e%H%x1f%an%x1f%aI%x1f%P%x1f%s --numstat`. */
function parseLogRecords(out: string): LogRecord[] {
  const recs: LogRecord[] = [];
  for (const rec of out.split("\x1e")) {
    if (rec.trim() === "") continue;
    const [head = "", ...rest] = rec.split("\n");
    const [hash = "", author = "", time = "", parents = "", subject = ""] = head.split("\x1f");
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
    if (hash) recs.push({ hash, author, time, parents: parents.split(" ").filter((p) => p !== ""), subject, added, removed, files });
  }
  return recs;
}

/** What a stage, unstage or discard of a hunk applies: the patch, cut from the diff the user looked at. */
interface HunkPatch {
  patch: string;
  added: number;
  removed: number;
}

export class GitTools {
  constructor(private deps: GitToolsDeps) {}

  // ---- running git ------------------------------------------------------------------

  private ms(kind: "local" | "read" | "remote"): number {
    const t = this.deps.timeouts ?? {};
    return kind === "local" ? (t.local ?? 20_000) : kind === "read" ? (t.read ?? READ_TIMEOUT_MS) : (t.remote ?? 60_000);
  }

  private exec(cwd: string, args: string[], kind: "local" | "read" | "remote", o: { stdin?: string; maxBytes?: number } = {}): Promise<Ran> {
    return run(cwd, args, { timeoutMs: this.ms(kind), binary: this.deps.gitBinary, label: "git", ...o });
  }

  /** A read: no optional locks, so it runs beside a write. */
  private read(cwd: string, args: string[], o: { maxBytes?: number } = {}): Promise<Ran> {
    return this.exec(cwd, ["--no-optional-locks", ...args], "read", o);
  }

  /** Runs a command that must succeed; its failure is the sentence of the error table. */
  private async must(cwd: string, args: string[], kind: "local" | "read" | "remote", ctx: Parameters<typeof explainFailure>[2] = {}, o: { stdin?: string; maxBytes?: number } = {}): Promise<Ran> {
    const r = await this.exec(cwd, args, kind, o);
    if (r.code !== 0) throw new Error(explainFailure(args.find((a) => !a.startsWith("-")) ?? args[0] ?? "", r, ctx));
    return r;
  }

  // ---- targets ----------------------------------------------------------------------

  private async target(branch: string | null): Promise<Target> {
    let row: WorktreeRow | null = null;
    if (branch !== null) {
      row = this.deps.worktree(branch) ?? null;
      if (!row || !existsSync(row.path)) throw new Error(`there is no worktree for branch ${branch}`);
    }
    const dir = row ? row.path : this.deps.project;
    let root: string | null = null;
    try {
      const r = await this.exec(dir, ["rev-parse", "--show-toplevel"], "read");
      if (r.code === 0 && r.stdout.trim()) root = r.stdout.trim();
    } catch (e) {
      if (e instanceof TimedOut) throw e;
    }
    return { branch, row, root };
  }

  private root(t: Target): string {
    if (!t.root) throw new Error(NO_REPOSITORY);
    return t.root;
  }

  private async operationOf(root: string): Promise<GitSummary["operation"]> {
    const r = await this.exec(root, ["rev-parse", ...OPERATION_FILES.flatMap(([f]) => ["--git-path", f])], "read");
    const lines = r.code === 0 ? r.stdout.split("\n") : [];
    for (let i = 0; i < OPERATION_FILES.length; i++) {
      const p = lines[i];
      if (p && existsSync(resolve(root, p))) return OPERATION_FILES[i]![1];
    }
    return null;
  }

  private async hasHead(root: string): Promise<boolean> {
    return (await this.exec(root, ["rev-parse", "--verify", "-q", "HEAD^{commit}"], "read")).code === 0;
  }

  private who(branch: string | null, row: WorktreeRow | null): string[] {
    const names = this.deps.workingAgents(branch).map((a) => a.name);
    return names.length ? names : row ? [row.agent] : [];
  }

  private inUseSentence(t: Target): string {
    const names = this.who(t.branch, t.row);
    const list = names.length > 1 ? `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}` : (names[0] ?? "An agent");
    return names.length > 1
      ? `${list} are working in ${t.branch}. Metal changes nothing there while agents work in it.`
      : `${list} is working in ${t.branch}. Metal changes nothing there while an agent works in it.`;
  }

  /** Throws unless Metal may change this target now (rule 2, and the operation rule of part 3e). */
  private async assertWritable(t: Target): Promise<void> {
    const root = this.root(t);
    if (t.branch !== null && this.deps.inUse(t.branch)) throw new Error(this.inUseSentence(t));
    const op = await this.operationOf(root);
    if (op) throw new Error(`A ${op} is in progress. Finish or abort it in a terminal first.`);
  }

  /**
   * A request that changes the repository: it waits its turn in the queue, is refused when the target is not writable (`guard`), and
   * afterwards the summary and the worktree list are looked at again, whatever happened.
   */
  private async write<T>(branch: string | null, guard: boolean, fn: (t: Target) => Promise<T>): Promise<T> {
    const t = await this.target(branch);
    this.root(t);
    try {
      return await this.deps.queue.run(async () => {
        if (guard) await this.assertWritable(t);
        return fn(t);
      });
    } finally {
      await this.settle();
    }
  }

  private async settle(): Promise<void> {
    try {
      await this.deps.service()?.refresh(true);
    } catch {
      // the summary poll reports its own trouble
    }
    try {
      await this.deps.afterWrite?.();
    } catch {
      // as above
    }
  }

  private async summaryNow(): Promise<GitSummary> {
    const svc = this.deps.service();
    if (svc) return svc.refresh(true);
    return (await computeSummary(this.deps.project)).summary;
  }

  // ---- status -----------------------------------------------------------------------

  /** Every changed file of a target, with its figures (not cut at 2000). */
  private async collect(t: Target, root: string): Promise<{ header: ReturnType<typeof parseStatusV2>; files: GitFile[] }> {
    const st = await this.read(root, ["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all"], { maxBytes: 4 * MIB });
    if (st.code !== 0) throw new Error(explainFailure("status", st));
    if (st.truncated) throw new Error("git status produced too much output to read.");
    const header = parseStatusV2(st.stdout);
    const hidden = (e: StatusEntry) => t.branch === null && (e.path === ".metal" || e.path.startsWith(".metal/")) ? true : e.worktree === "?" && isJunkPath(e.path);
    const entries = parseStatusEntries(st.stdout).filter((e) => !hidden(e));
    const base = header.oid !== null ? "HEAD" : EMPTY_TREE;
    const nm = await this.read(root, ["diff", "--numstat", "-z", "--no-ext-diff", base], { maxBytes: 4 * MIB });
    const numbers = nm.code === 0 ? parseNumstatZ(nm.stdout) : new Map<string, { added: number; removed: number; binary: boolean }>();
    const files: GitFile[] = [];
    for (const e of entries) {
      let n = numbers.get(e.path) ?? { added: 0, removed: 0, binary: false };
      if (e.worktree === "?") n = await untrackedFigure(join(root, e.path)); // one at a time: the list is not cut at 2000
      files.push({
        path: e.path,
        oldPath: e.oldPath,
        index: e.index,
        worktree: e.worktree,
        added: n.added,
        removed: n.removed,
        binary: n.binary,
        agents: t.branch === null ? this.deps.editors(e.path) : [],
      });
    }
    files.sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0));
    return { header, files };
  }

  private async statusOf(t: Target): Promise<GitStatus> {
    if (!t.root) return ZERO_STATUS(t.branch, NO_REPOSITORY);
    const root = t.root;
    const [{ header, files }, operation] = await Promise.all([this.collect(t, root), this.operationOf(root)]);
    let base: string | null = null;
    let aheadOfBase = 0;
    if (t.row) {
      base = t.row.base;
      let r = await this.read(root, ["rev-list", "--count", `${t.row.base}..HEAD`]);
      if (r.code !== 0) r = await this.read(this.deps.project, ["rev-list", "--count", `HEAD..${t.row.branch}`]);
      aheadOfBase = r.code === 0 ? Number(r.stdout.trim()) || 0 : 0;
    }
    const working = this.deps.workingAgents(t.branch);
    let canWrite = true;
    let reason: string | null = null;
    if (t.branch !== null && this.deps.inUse(t.branch)) {
      canWrite = false;
      const names = this.who(t.branch, t.row);
      reason =
        names.length > 1
          ? `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]} are working in this folder. Their changes are shown, but only the agents can change them while they work.`
          : `${names[0] ?? "An agent"} is working in this folder. Its changes are shown, but only the agent can change them while it works.`;
    } else if (operation) {
      canWrite = false;
      reason = `A ${operation} is in progress. Finish or abort it in a terminal first.`;
    }
    return {
      branch: t.branch,
      repo: true,
      reason: null,
      current: header.branch,
      detached: header.detached,
      head: header.oid ? header.oid.slice(0, 7) : null,
      upstream: header.upstream,
      ahead: header.ahead,
      behind: header.behind,
      base,
      aheadOfBase,
      operation,
      files: files.slice(0, MAX_FILES),
      totalFiles: files.length,
      truncated: files.length > MAX_FILES,
      workingAgents: working,
      canWrite,
      writeBlockedReason: reason,
    };
  }

  async status(branch: string | null): Promise<GitStatus> {
    this.deps.service()?.touch();
    const t = await this.target(branch);
    return this.statusOf(t);
  }

  async refresh(): Promise<null> {
    this.deps.service()?.touch();
    await this.summaryNow();
    await this.deps.afterWrite?.().catch(() => {});
    return null;
  }

  // ---- diff -------------------------------------------------------------------------

  private async isUntracked(root: string, path: string): Promise<boolean> {
    const r = await this.read(root, ["ls-files", "--others", "--exclude-standard", "-z", "--", lit(path)]);
    return r.code === 0 && r.stdout.split("\0").includes(path);
  }

  /** The raw text of one file's diff, and the figures from `numstat` when it was cut. */
  private async diffRaw(root: string, path: string, side: GitDiff["side"], commit: string | null, context: number): Promise<{ raw: string; cut: boolean; totals: { added: number; removed: number } | null }> {
    const U = `-U${context}`;
    let args: string[];
    let numArgs: string[];
    let allowOne = false;
    if (side === "commit") {
      const h = this.hash(commit);
      args = ["show", "--no-color", "--no-ext-diff", "--no-renames", "--diff-merges=first-parent", "--format=", U, h, "--", lit(path)];
      numArgs = ["show", "--no-ext-diff", "--no-renames", "--diff-merges=first-parent", "--format=", "--numstat", h, "--", lit(path)];
    } else if (side === "staged") {
      args = ["diff", "--cached", "--no-color", "--no-ext-diff", "--no-renames", U, "--", lit(path)];
      numArgs = ["diff", "--cached", "--no-ext-diff", "--no-renames", "--numstat", "--", lit(path)];
    } else if (await this.isUntracked(root, path)) {
      this.checkInside(root, path);
      args = ["diff", "--no-index", "--no-color", U, "--", "/dev/null", path];
      numArgs = ["diff", "--no-index", "--numstat", "--", "/dev/null", path];
      allowOne = true;
    } else {
      args = ["diff", "--no-color", "--no-ext-diff", "--no-renames", U, "--", lit(path)];
      numArgs = ["diff", "--no-ext-diff", "--no-renames", "--numstat", "--", lit(path)];
    }
    const r = await this.read(root, args, { maxBytes: MIB });
    if (!r.truncated && r.code !== 0 && !(allowOne && r.code === 1)) throw new Error(explainFailure("diff", r));
    let raw = r.stdout;
    if (r.truncated) raw = raw.slice(0, raw.lastIndexOf("\n") + 1); // a cut line is not a line
    let totals: { added: number; removed: number } | null = null;
    if (r.truncated) {
      const n = await this.read(root, numArgs);
      const m = /^(\d+)\t(\d+)\t/.exec(n.stdout);
      if (m) totals = { added: Number(m[1]), removed: Number(m[2]) };
    }
    return { raw, cut: r.truncated, totals };
  }

  private hash(h: unknown): string {
    if (typeof h !== "string" || !/^[0-9a-fA-F]{4,64}$/.test(h)) throw new Error(`bad commit: ${String(h)}`);
    return h;
  }

  /** An untracked file is read from the folder: it must be inside it. */
  private checkInside(root: string, path: string) {
    const abs = join(root, path);
    let real: string;
    try {
      real = join(realpathSync(dirname(abs)), abs.slice(dirname(abs).length + 1));
    } catch {
      throw new Error(`${path} is not in this folder.`);
    }
    if (!inside(realpathSync(root), real)) throw new Error(`${path} is outside this folder.`);
  }

  async diff(branch: string | null, pathIn: string, side: GitDiff["side"], commit: string | null, contextIn: number): Promise<GitDiff> {
    const path = checkPath(pathIn);
    const t = await this.target(branch);
    const root = this.root(t);
    const context = Number.isFinite(contextIn) ? Math.min(20, Math.max(0, Math.trunc(contextIn))) : 3;
    const { raw, cut, totals } = await this.diffRaw(root, path, side, commit, context);
    const hash = diffHashOf(raw);
    const base = { branch, path, oldPath: null, side, commit: side === "commit" ? commit : null, hash };
    const parsed = parseDiffText(raw);
    if (parsed.binary) return { ...base, binary: true, added: 0, removed: 0, truncated: false, tooLarge: false, notice: "Binary file: not shown.", hunks: [] };
    const hunks: GitDiff["hunks"] = [];
    let shown = 0;
    let truncated = cut;
    let added = 0;
    let removed = 0;
    for (const h of parsed.hunks) {
      if (shown >= LINE_CAP) {
        truncated = true;
        break;
      }
      const { lines, cut: lineCut } = hunkLines(h, LINE_CAP - shown);
      shown += lines.length;
      if (lineCut) truncated = true;
      for (const l of h.raw.slice(1)) {
        if (l[0] === "+") added += 1;
        else if (l[0] === "-") removed += 1;
      }
      hunks.push({ index: hunks.length, header: h.header, oldStart: h.oldStart, oldLines: h.oldLines, newStart: h.newStart, newLines: h.newLines, section: h.section, lines });
    }
    if (truncated && totals) {
      added = totals.added;
      removed = totals.removed;
    }
    const notice = truncated ? `Showing the first ${shown} of ${added + removed} changed lines. Open the file in an editor to see the rest.` : null;
    return { ...base, binary: false, added, removed, truncated, tooLarge: cut, notice, hunks };
  }

  /** The patch of one hunk of a diff the user looked at: refused when the file changed, or the diff was cut. */
  private async hunkPatch(root: string, item: GitItem, side: "unstaged" | "staged"): Promise<HunkPatch> {
    if (item.diffHash === null) throw new Error(`${item.path}: a hunk request needs the hash of the diff you looked at.`);
    // The hash is of the diff with the default context of 3 lines, as the app asks for it.
    const { raw, cut } = await this.diffRaw(root, item.path, side, null, 3);
    if (diffHashOf(raw) !== item.diffHash) throw new Error(CHANGED(item.path));
    const parsed = parseDiffText(raw);
    // A diff the app saw cut (past 1 MiB or 2000 lines) is never changed by hunk.
    if (cut || parsed.hunks.reduce((n, h) => n + h.raw.length - 1, 0) > LINE_CAP) throw new Error(`${item.path} is too large to change by hunk.`);
    const hunk: RawHunk | undefined = item.hunk === null ? undefined : parsed.hunks[item.hunk];
    if (parsed.binary || !hunk) throw new Error(CHANGED(item.path));
    let added = 0;
    let removed = 0;
    for (const l of hunk.raw.slice(1)) {
      if (l[0] === "+") added += 1;
      else if (l[0] === "-") removed += 1;
    }
    return { patch: [...parsed.fileHeader, ...hunk.raw].join("\n") + "\n", added, removed };
  }

  // ---- show -------------------------------------------------------------------------

  async show(branch: string | null, hashIn: string): Promise<GitShow> {
    const t = await this.target(branch);
    const root = this.root(t);
    const hash = this.hash(hashIn);
    const meta = await this.read(root, ["show", "-s", "--no-color", "--format=%H%x1f%an%x1f%aI%x1f%P%x1f%s%x1f%b%x1e", hash]);
    if (meta.code !== 0) throw new Error(`There is no commit ${hash}.`);
    const f = meta.stdout.split("\x1e")[0]!.split("\x1f");
    const [full = "", author = "", time = "", parents = "", subject = ""] = f;
    const body = f.slice(5).join("\x1f");
    const nm = await this.read(root, ["show", "--no-color", "--no-renames", "--diff-merges=first-parent", "--raw", "--numstat", "-z", "--format=", hash], { maxBytes: 4 * MIB });
    const raws = new Map<string, string>();
    const numbers = new Map<string, { added: number; removed: number; binary: boolean }>();
    const parts = nm.stdout.split("\0");
    for (let i = 0; i < parts.length; i++) {
      const p = parts[i]!;
      if (p.startsWith(":")) {
        const status = p.split(" ").pop() ?? "M";
        raws.set(parts[i + 1] ?? "", status[0] ?? "M");
        i += 1;
      } else {
        const m = /^(-|\d+)\t(-|\d+)\t(.*)$/s.exec(p);
        if (m) {
          const binary = m[1] === "-" || m[2] === "-";
          numbers.set(m[3]!, { added: binary ? 0 : Number(m[1]), removed: binary ? 0 : Number(m[2]), binary });
        }
      }
    }
    const all: GitFile[] = [...raws.entries()].map(([path, letter]) => {
      const n = numbers.get(path) ?? { added: 0, removed: 0, binary: false };
      return { path, oldPath: null, index: letter, worktree: "", added: n.added, removed: n.removed, binary: n.binary, agents: [] };
    });
    all.sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0));
    const commit = this.commitOf(
      { hash: full, author, time, parents: parents.split(" ").filter((p) => p !== ""), subject, added: all.reduce((n, x) => n + x.added, 0), removed: all.reduce((n, x) => n + x.removed, 0), files: all.length },
      null,
    );
    return { commit, body, files: all.slice(0, MAX_FILES), truncated: all.length > MAX_FILES || nm.truncated };
  }

  private commitOf(r: LogRecord, fallback: { agentId: string; agentName: string; runId: string } | null): GitCommit {
    const known = this.deps.attribution(r.hash);
    let kind: "agent" | "user" = "user";
    let agentId: string | null = null;
    let agentName: string | null = null;
    let runId: string | null = null;
    if (known) {
      kind = known.kind;
      agentId = known.agentId;
      agentName = known.agentName;
      runId = known.runId;
    } else if (fallback) {
      kind = "agent";
      agentId = fallback.agentId;
      agentName = fallback.agentName;
      runId = fallback.runId;
    }
    return {
      hash: r.hash,
      short: r.hash.slice(0, 7),
      subject: r.subject,
      author: r.author,
      authorKind: kind,
      agentId,
      agentName,
      runId,
      time: ago(r.time),
      added: r.added,
      removed: r.removed,
      files: r.files,
      merge: r.parents.length > 1,
    };
  }

  // ---- stage and unstage ------------------------------------------------------------

  private checkItems(items: GitItem[]): GitItem[] {
    if (items.length === 0) throw new Error("There is nothing to do: no files were named.");
    for (const it of items) {
      checkPath(it.path);
      if (it.hunk !== null && it.diffHash === null) throw new Error(`${it.path}: a hunk request needs the hash of the diff you looked at.`);
    }
    return items;
  }

  async stage(branch: string | null, itemsIn: GitItem[]): Promise<GitStatus> {
    const items = this.checkItems(itemsIn);
    return this.write(branch, true, async (t) => {
      const root = this.root(t);
      for (const it of items) {
        try {
          if (it.hunk === null) await this.must(root, ["add", "-A", "--", lit(it.path)], "local");
          else {
            const p = await this.hunkPatch(root, it, "unstaged");
            await this.must(root, ["apply", "--cached", "--recount", "-"], "local", {}, { stdin: p.patch });
          }
        } catch (e) {
          throw new Error(`Could not stage ${it.path}: ${(e as Error).message}`);
        }
      }
      return this.statusOf(t);
    });
  }

  async unstage(branch: string | null, itemsIn: GitItem[]): Promise<GitStatus> {
    const items = this.checkItems(itemsIn);
    return this.write(branch, true, async (t) => {
      const root = this.root(t);
      const born = await this.hasHead(root);
      for (const it of items) {
        try {
          if (it.hunk === null) {
            if (born) await this.must(root, ["restore", "--staged", "--", lit(it.path)], "local");
            else await this.must(root, ["rm", "--cached", "-q", "--", lit(it.path)], "local");
          } else {
            const p = await this.hunkPatch(root, it, "staged");
            await this.must(root, ["apply", "--cached", "--reverse", "--recount", "-"], "local", {}, { stdin: p.patch });
          }
        } catch (e) {
          throw new Error(`Could not unstage ${it.path}: ${(e as Error).message}`);
        }
      }
      return this.statusOf(t);
    });
  }

  // ---- commit -----------------------------------------------------------------------

  async commit(branch: string | null, message: string): Promise<GitCommitResult> {
    if (message.trim() === "") throw new Error("The commit message is empty.");
    return this.write(branch, true, async (t) => {
      const root = this.root(t);
      const staged = await this.exec(root, ["diff", "--cached", "--quiet"], "read");
      if (staged.code === 0) throw new Error("nothing is staged");
      const r = await this.exec(root, ["commit", "-F", "-", "--cleanup=whitespace"], "local", { stdin: message });
      if (r.code !== 0) {
        const text = `${r.stderr}\n${r.stdout}`;
        const known = /Please tell me who you are|empty ident|unable to auto-detect|Author identity unknown|index\.lock|not a git repository/i.test(text);
        if (!known && text.trim() !== "") {
          const tail = text.split("\n").map((l) => l.trimEnd()).filter((l) => l !== "").slice(-3).join("\n");
          throw new Error(`The commit was stopped by a hook: ${tail}`);
        }
        throw new Error(explainFailure("commit", r));
      }
      const log = await this.must(root, ["log", "-1", "--no-color", "--format=%x1e%H%x1f%an%x1f%aI%x1f%P%x1f%s", "--numstat", "--no-renames", "--diff-merges=first-parent", "HEAD"], "read");
      const rec = parseLogRecords(log.stdout)[0];
      if (!rec) throw new Error("git commit failed: the new commit could not be read.");
      this.deps.recordUserCommit?.({ hash: rec.hash, at: Date.parse(rec.time), subject: rec.subject, added: rec.added, removed: rec.removed, files: rec.files }, t.branch);
      return { commit: this.commitOf(rec, null), status: await this.statusOf(t) };
    });
  }

  // ---- discard ----------------------------------------------------------------------

  async discard(branch: string | null, itemsIn: GitItem[]): Promise<GitDiscardResult> {
    const items = this.checkItems(itemsIn);
    return this.write(branch, true, async (t) => {
      const root = this.root(t);
      // 1. Everything is checked before the first thing is touched.
      const { files } = await this.collect(t, root);
      const byPath = new Map(files.map((f) => [f.path, f]));
      const whole = new Map<string, GitFile>();
      const hunks: { item: GitItem; file: GitFile; patch: HunkPatch }[] = [];
      for (const it of items) {
        const file = byPath.get(it.path);
        if (!file) throw new Error(`${it.path} has no changes to discard (the list was out of date). Nothing was discarded.`);
        if (it.hunk === null) whole.set(it.path, file);
      }
      for (const it of items) {
        if (it.hunk === null || whole.has(it.path)) continue;
        const file = byPath.get(it.path)!;
        if (file.worktree === "" || file.worktree === "?") throw new Error(`${it.path} has no unstaged changes to discard (the list was out of date). Nothing was discarded.`);
        hunks.push({ item: it, file, patch: await this.hunkPatch(root, it, "unstaged") });
      }
      for (const file of whole.values()) if (file.worktree === "?") await this.checkUntracked(root, file.path);
      // 2. Then they are thrown away, one by one; what cannot be done is reported.
      const lost = new Map<string, { path: string; added: number; removed: number }>();
      const failed: GitDiscardResult["failed"] = [];
      let discarded = 0;
      const loseBy = (path: string, added: number, removed: number) => {
        const l = lost.get(path) ?? { path, added: 0, removed: 0 };
        l.added += added;
        l.removed += removed;
        lost.set(path, l);
      };
      for (const file of whole.values()) {
        try {
          await this.discardFile(root, file);
          discarded += 1;
          loseBy(file.path, file.added, file.removed);
        } catch (e) {
          failed.push({ path: file.path, error: (e as Error).message });
        }
      }
      for (const h of [...hunks].sort((a, b) => (a.item.path === b.item.path ? b.item.hunk! - a.item.hunk! : a.item.path < b.item.path ? -1 : 1))) {
        try {
          await this.must(root, ["apply", "--reverse", "--recount", "-"], "local", {}, { stdin: h.patch.patch });
          discarded += 1;
          loseBy(h.item.path, h.patch.added, h.patch.removed);
        } catch (e) {
          failed.push({ path: h.item.path, error: (e as Error).message });
        }
      }
      return { discarded, failed, lost: [...lost.values()], status: await this.statusOf(t) };
    });
  }

  /** An untracked file is deleted for good: it must be a file inside the folder, not a link that leaves it. */
  private async checkUntracked(root: string, path: string): Promise<void> {
    const listed = await this.read(root, ["ls-files", "--others", "--exclude-standard", "-z", "--", lit(path)]);
    if (listed.code !== 0 || !listed.stdout.split("\0").includes(path)) throw new Error(`${path} is not an untracked file. Nothing was discarded.`);
    const abs = join(root, path);
    let st;
    try {
      st = lstatSync(abs);
    } catch {
      throw new Error(`${path} has no changes to discard (the list was out of date). Nothing was discarded.`);
    }
    if (st.isDirectory()) throw new Error(`${path} is a folder. Nothing was discarded.`);
    const rootReal = realpathSync(root);
    if (!inside(rootReal, join(realpathSync(dirname(abs)), abs.slice(dirname(abs).length + 1)))) throw new Error(`${path} is outside this folder. Nothing was discarded.`);
    if (st.isSymbolicLink()) {
      const to = resolve(dirname(abs), readlinkSync(abs));
      let real = to;
      try {
        real = realpathSync(to);
      } catch {
        // a link to nothing: judged by where it names
      }
      if (!inside(rootReal, real)) throw new Error(`${path} is a link that points outside this folder. Nothing was discarded.`);
    }
  }

  private async discardFile(root: string, f: GitFile): Promise<void> {
    if (f.worktree === "?") {
      await this.checkUntracked(root, f.path); // once more, as late as possible
      unlinkSync(join(root, f.path));
      return;
    }
    if (f.index === "A" || f.index === "C") {
      await this.must(root, ["rm", "-f", "-q", "--", lit(f.path)], "local");
      return;
    }
    if (f.index === "R" && f.oldPath) {
      await this.must(root, ["rm", "-f", "-q", "--", lit(f.path)], "local");
      await this.must(root, ["restore", "--source=HEAD", "--staged", "--worktree", "--", lit(f.oldPath)], "local");
      return;
    }
    await this.must(root, ["restore", "--source=HEAD", "--staged", "--worktree", "--", lit(f.path)], "local");
  }

  // ---- log and branches -------------------------------------------------------------

  async log(ref: string, base: string | null, limitIn: number, cursor: string | null): Promise<GitLog> {
    checkName(ref, "branch");
    if (base !== null) checkName(base, "branch");
    const root = this.root(await this.target(null));
    const limit = limitIn > 0 ? Math.min(200, Math.trunc(limitIn)) : 50;
    let head: string;
    let skip = 0;
    if (cursor !== null) {
      const m = /^([0-9a-f]{7,64}):(\d+)$/.exec(cursor);
      if (!m) throw new Error(`bad cursor: ${cursor}`);
      head = m[1]!;
      skip = Number(m[2]);
    } else {
      const r = await this.read(root, ["rev-parse", "--verify", "-q", `${ref}^{commit}`]);
      if (r.code !== 0) {
        // An empty repository has no commits at all; any other unknown name is the caller's mistake.
        if (!(await this.hasHead(root))) return { ref, head: "", base, commits: [], nextCursor: null };
        throw new Error(`There is no branch or commit named ${ref}.`);
      }
      head = r.stdout.trim();
    }
    const room = Math.max(0, Math.min(limit, LOG_CHAIN_LIMIT - skip));
    if (room === 0) return { ref, head, base, commits: [], nextCursor: null };
    const args = ["log", "--no-color", "--format=%x1e%H%x1f%an%x1f%aI%x1f%P%x1f%s", "--numstat", "--no-renames", "--diff-merges=first-parent", "-n", String(room + 1), "--skip", String(skip), head];
    if (base !== null) args.push(`^${base}`);
    const r = await this.read(root, args, { maxBytes: 4 * MIB });
    if (r.code !== 0) throw new Error(explainFailure("log", r));
    const recs = parseLogRecords(r.stdout);
    const row = this.deps.worktree(ref);
    const fallback = row && base !== null ? { agentId: row.agentId, agentName: row.agent, runId: row.runId } : null;
    const more = recs.length > room;
    return {
      ref,
      head,
      base,
      commits: recs.slice(0, room).map((c) => this.commitOf(c, fallback)),
      nextCursor: more && skip + room < LOG_CHAIN_LIMIT ? `${head}:${skip + room}` : null,
    };
  }

  async branches(): Promise<GitBranches> {
    const t = await this.target(null);
    const root = this.root(t);
    const [refs, remotes, cur, wt] = await Promise.all([
      this.read(root, [
        "for-each-ref",
        "--format=%(refname:short)%1f%(objectname:short)%1f%(upstream:short)%1f%(upstream:track,nobracket)%1f%(committerdate:iso-strict)%1f%(subject)",
        "refs/heads",
      ]),
      this.read(root, ["remote"]),
      this.read(root, ["symbolic-ref", "--short", "-q", "HEAD"]),
      this.read(root, ["worktree", "list", "--porcelain"]),
    ]);
    if (refs.code !== 0) throw new Error(explainFailure("for-each-ref", refs));
    const current = cur.code === 0 && cur.stdout.trim() ? cur.stdout.trim() : null;
    const paths = new Map<string, string>();
    {
      let dir = "";
      const rootReal = realpathSync(root);
      for (const line of wt.stdout.split("\n")) {
        if (line.startsWith("worktree ")) dir = line.slice(9);
        else if (line.startsWith("branch refs/heads/")) {
          const p = existsSync(dir) ? realpathSync(dir) : dir;
          if (p !== rootReal) paths.set(line.slice("branch refs/heads/".length), dir);
        }
      }
    }
    const lines = this.deps.branchLines();
    const out: (GitBranch & { at: number })[] = [];
    for (const l of refs.stdout.split("\n")) {
      if (l === "") continue;
      const [name = "", short = "", upstream = "", track = "", date = "", subject = ""] = l.split("\x1f");
      const ahead = Number(/ahead (\d+)/.exec(track)?.[1] ?? 0);
      const behind = Number(/behind (\d+)/.exec(track)?.[1] ?? 0);
      const row = this.deps.worktree(name);
      let aheadOfBase: number | null = null;
      if (row) {
        let r = await this.read(root, ["rev-list", "--count", `${row.base}..${name}`]);
        if (r.code !== 0) r = await this.read(root, ["rev-list", "--count", `HEAD..${name}`]);
        aheadOfBase = r.code === 0 ? Number(r.stdout.trim()) || 0 : null;
      }
      out.push({
        name,
        current: name === current,
        upstream: upstream || null,
        ahead,
        behind,
        aheadOfBase,
        base: row ? row.base : null,
        agentId: row ? row.agentId : null,
        agentName: row ? row.agent : null,
        worktreePath: row ? row.path : (paths.get(name) ?? null),
        inUse: row ? this.deps.inUse(name) : false,
        lastCommit: { short, subject, time: ago(date) },
        lines: row ? (lines.get(name) ?? null) : null,
        at: Date.parse(date) || 0,
      });
    }
    const rank = (b: GitBranch) => (b.current ? 0 : b.agentId !== null ? 1 : 2);
    out.sort((a, b) => rank(a) - rank(b) || b.at - a.at || (a.name < b.name ? -1 : 1));
    return {
      current,
      detached: current === null,
      remotes: remotes.stdout.split("\n").filter((r) => r !== ""),
      branches: out.slice(0, MAX_BRANCHES).map(({ at: _at, ...b }) => b),
      truncated: out.length > MAX_BRANCHES,
    };
  }

  // ---- switch and create ------------------------------------------------------------

  private async moveHead<T>(fn: (root: string) => Promise<T>): Promise<{ summary: GitSummary }> {
    return this.write(null, true, async (t) => {
      if (this.deps.editsInFlight()) throw new Error("An agent is editing a file in this folder right now. Try again in a moment.");
      await fn(this.root(t));
      return { summary: await this.summaryNow() };
    });
  }

  async switchTo(name: string): Promise<{ summary: GitSummary }> {
    checkName(name, "branch name");
    return this.moveHead(async (root) => {
      await this.must(root, ["switch", "--no-guess", name], "local");
    });
  }

  async createBranch(name: string, from: string | null): Promise<{ summary: GitSummary }> {
    checkName(name, "branch name");
    if (from !== null) checkName(from, "starting point");
    if (name.startsWith("metal/")) throw new Error("Branch names starting with metal/ are reserved for agents. Choose another name.");
    return this.moveHead(async (root) => {
      const ok = await this.exec(root, ["check-ref-format", "--branch", name], "read");
      if (ok.code !== 0) throw new Error(`"${name}" is not a valid branch name.`);
      const exists = await this.exec(root, ["show-ref", "--verify", "-q", `refs/heads/${name}`], "read");
      if (exists.code === 0) throw new Error(`A branch named ${name} already exists.`);
      await this.must(root, ["switch", "-c", name, ...(from === null ? [] : [from])], "local");
    });
  }

  // ---- the remote -------------------------------------------------------------------

  private async remoteInfo(root: string, branch: string | null) {
    const remotes = (await this.read(root, ["remote"])).stdout.split("\n").filter((r) => r !== "");
    let cfgRemote: string | null = null;
    let cfgMerge: string | null = null;
    let upstream: string | null = null;
    if (branch) {
      const r = await this.read(root, ["config", "--get", `branch.${branch}.remote`]);
      if (r.code === 0 && r.stdout.trim()) cfgRemote = r.stdout.trim();
      const m = await this.read(root, ["config", "--get", `branch.${branch}.merge`]);
      if (m.code === 0 && m.stdout.trim()) cfgMerge = m.stdout.trim();
      const u = await this.read(root, ["rev-parse", "--abbrev-ref", "--symbolic-full-name", `${branch}@{upstream}`]);
      if (u.code === 0 && u.stdout.trim()) upstream = u.stdout.trim();
    }
    let remote: string | null = cfgRemote && remotes.includes(cfgRemote) ? cfgRemote : null;
    if (!remote) remote = remotes.length === 1 ? remotes[0]! : remotes.includes("origin") ? "origin" : null;
    return { remotes, remote, upstream, cfgRemote, cfgMerge };
  }

  private async currentBranch(root: string): Promise<string | null> {
    const r = await this.read(root, ["symbolic-ref", "--short", "-q", "HEAD"]);
    return r.code === 0 && r.stdout.trim() ? r.stdout.trim() : null;
  }

  async fetch(): Promise<{ summary: GitSummary }> {
    return this.write(null, false, async (t) => {
      const root = this.root(t);
      const info = await this.remoteInfo(root, await this.currentBranch(root));
      if (!info.remote) throw new Error(NO_REMOTE);
      await this.must(root, ["fetch", "--prune", info.remote], "remote", { remote: info.remote });
      return { summary: await this.summaryNow() };
    });
  }

  async pull(): Promise<GitPullResult> {
    return this.write(null, true, async (t) => {
      const root = this.root(t);
      const branch = await this.currentBranch(root);
      if (!branch) throw new Error("HEAD is detached. Switch to a branch to pull.");
      const info = await this.remoteInfo(root, branch);
      if (!info.remote) throw new Error(NO_REMOTE);
      if (!info.upstream) throw new Error(`${branch} has no upstream. Set one with: git branch --set-upstream-to=${info.remote}/${branch}`);
      await this.must(root, ["fetch", info.remote], "remote", { remote: info.remote });
      const behind = await this.must(root, ["rev-list", "--count", "HEAD..@{upstream}"], "read");
      const commits = Number(behind.stdout.trim()) || 0;
      if (commits === 0) return { outcome: "up_to_date" as const, commits: 0, summary: await this.summaryNow() };
      await this.must(root, ["merge", "--ff-only", "@{upstream}"], "local", { branch, upstream: info.upstream });
      return { outcome: "fast_forward" as const, commits, summary: await this.summaryNow() };
    });
  }

  /** Pushes a branch, in the queue's turn. Never forced; one named ref only. */
  private async pushNow(t: Target, nameIn: string | null): Promise<{ pushed: number; upstream: string; setUpstream: boolean }> {
    const root = this.root(t);
    const name = nameIn ?? (await this.currentBranch(root));
    if (!name) throw new Error("HEAD is detached. Switch to a branch to push.");
    const info = await this.remoteInfo(root, name);
    if (info.remotes.length === 0) throw new Error(NO_REMOTE);
    if (info.upstream && info.cfgRemote && info.cfgMerge?.startsWith("refs/heads/") && info.remotes.includes(info.cfgRemote)) {
      const dest = info.cfgMerge.slice("refs/heads/".length);
      const count = await this.read(root, ["rev-list", "--count", `${info.upstream}..${name}`]);
      await this.must(root, ["push", info.cfgRemote, `refs/heads/${name}:refs/heads/${dest}`], "remote", { upstream: info.upstream, remote: info.cfgRemote, branch: name });
      return { pushed: Number(count.stdout.trim()) || 0, upstream: info.upstream, setUpstream: false };
    }
    const remote = info.remotes.length === 1 ? info.remotes[0]! : info.remotes.includes("origin") ? "origin" : null;
    if (!remote) throw new Error(`${name} has no upstream and there is more than one remote. Set one with: git push -u <remote> ${name}`);
    const count = await this.read(root, ["rev-list", "--count", `refs/heads/${name}`, "--not", `--remotes=${remote}`]);
    await this.must(root, ["push", "-u", remote, `refs/heads/${name}:refs/heads/${name}`], "remote", { upstream: `${remote}/${name}`, remote, branch: name });
    return { pushed: Number(count.stdout.trim()) || 0, upstream: `${remote}/${name}`, setUpstream: true };
  }

  async push(branch: string | null): Promise<GitPushResult> {
    return this.write(branch, false, async (t) => {
      const r = await this.pushNow(t, branch);
      return { ...r, summary: await this.summaryNow() };
    });
  }

  async pr(branch: string | null, base: string, title: string, body: string, draft: boolean): Promise<GitPrResult> {
    const gh = (this.deps.gh ?? findGh)();
    if (!gh) throw new Error(GH_MISSING);
    checkName(base, "base branch");
    if (branch !== null) checkName(branch, "branch");
    if (title.trim() === "") throw new Error("A pull request needs a title.");
    // A branch with a worktree is read there; any other local branch is the project folder's to push and to open a request for,
    // whether or not it is checked out (the History tab offers the button for every branch).
    const inWorktree = branch !== null && !!this.deps.worktree(branch);
    const t = await this.target(inWorktree ? branch : null);
    const root = this.root(t);
    if (branch !== null && !inWorktree && (await this.read(root, ["rev-parse", "--verify", "-q", `refs/heads/${branch}`])).code !== 0) {
      throw new Error(`There is no branch named ${branch}.`);
    }
    const gx = async (args: string[], o: { stdin?: string } = {}) => this.exec2(gh, root, args, o);
    const ver = await gx(["--version"]);
    if (ver.code !== 0) throw new Error(`gh failed: ${firstLine(ver.stderr) || `exit ${ver.code}`}`);
    const auth = await gx(["auth", "status"]);
    if (auth.code !== 0) throw new Error(GH_NOT_SIGNED_IN);
    const name = branch ?? (await this.currentBranch(root));
    if (!name) throw new Error("HEAD is detached. Switch to a branch to open a pull request.");
    const info = await this.remoteInfo(root, name);
    if (info.remotes.length === 0) throw new Error(NO_REMOTE);
    let needPush = !info.upstream;
    if (info.upstream) {
      const c = await this.read(root, ["rev-list", "--count", `${info.upstream}..${name}`]);
      needPush = (Number(c.stdout.trim()) || 0) > 0;
    }
    let pushed = false;
    try {
      if (needPush) {
        await this.deps.queue.run(() => this.pushNow(t, name));
        pushed = true;
      }
      const view = await gx(["pr", "view", name, "--json", "url", "-q", ".url"]);
      const existing = view.code === 0 ? view.stdout.trim().split("\n").pop()!.trim() : "";
      if (existing) return { url: existing, existed: true, pushed };
      const args = ["pr", "create", "--head", name, "--base", base, "--title", title, "--body-file", "-", ...(draft ? ["--draft"] : [])];
      const created = await gx(args, { stdin: body });
      if (created.code !== 0) throw new Error(`gh pr create failed: ${firstLine(created.stderr) || firstLine(created.stdout) || `exit ${created.code}`}`);
      const url = created.stdout.split("\n").map((l) => l.trim()).reverse().find((l) => /^https?:\/\//.test(l));
      if (!url) throw new Error("gh pr create did not say where the pull request is.");
      return { url, existed: false, pushed };
    } finally {
      if (pushed) await this.settle();
    }
  }

  /** `gh`, run like git: argument array, timeout, no prompts. */
  private exec2(binary: string, cwd: string, args: string[], o: { stdin?: string }): Promise<Ran> {
    return run(cwd, args, { timeoutMs: this.ms("remote"), binary, ...o });
  }
}

/** The figures of an untracked file: its lines, or `binary` when it has a NUL in its first 8000 bytes. */
async function untrackedFigure(file: string): Promise<{ added: number; removed: number; binary: boolean }> {
  try {
    const st = lstatSync(file);
    if (st.isFile()) {
      const fd = openSync(file, "r");
      try {
        const buf = Buffer.alloc(Math.min(8000, st.size));
        readSync(fd, buf, 0, buf.length, 0);
        if (buf.includes(0)) return { added: 0, removed: 0, binary: true };
      } finally {
        closeSync(fd);
      }
    }
  } catch {
    return { added: 0, removed: 0, binary: false };
  }
  return { added: await untrackedLines(file), removed: 0, binary: false };
}
