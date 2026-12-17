// Git worktrees for roles with `isolation: worktree`. git is always called with an argument array.
// A worktree lives in <project>/.metal/worktrees/<run>-<role>-<n> on the branch metal/<run>/<role>-<n>.
import { existsSync, realpathSync } from "node:fs";
import { join, resolve } from "node:path";
import { GitQueue } from "./git";
import { SIZE_MEASURE_MS } from "./disk";
import type { WorktreeRow } from "./store";
import { localTime, type Worktree } from "./protocol";

/** `restore` found neither the folder nor the branch: the work on it cannot be brought back. */
export class BranchGoneError extends Error {}

export interface GitResult {
  code: number;
  stdout: string;
  stderr: string;
}

/** The ssh settings a user may have chosen survive the removal of the other GIT_ variables. */
const KEEP_GIT_VARS = new Set(["GIT_SSH_COMMAND", "GIT_SSH"]);

export function gitEnv(): Record<string, string> {
  const env: Record<string, string> = {};
  for (const [k, v] of Object.entries(process.env)) {
    // A GIT_DIR or index inherited from a hook or an outer git call would point git at the wrong repository.
    if (v !== undefined && (!k.startsWith("GIT_") || KEEP_GIT_VARS.has(k))) env[k] = v;
  }
  env.GIT_TERMINAL_PROMPT = "0";
  env.LC_ALL = "C";
  // A missing passphrase must fail, not wait for a terminal that does not exist.
  if (!env.GIT_SSH_COMMAND && !env.GIT_SSH) env.GIT_SSH_COMMAND = "ssh -o BatchMode=yes";
  env.GH_PROMPT_DISABLED = "1";
  env.NO_COLOR = "1";
  return env;
}

/** Runs git with an argument array. With `timeoutMs` the process is killed when it takes longer, and the call rejects with "timed out after N s". */
export async function git(cwd: string, args: string[], opts: { timeoutMs?: number } = {}): Promise<GitResult> {
  const proc = Bun.spawn(["git", ...args], { cwd, stdout: "pipe", stderr: "pipe", stdin: "ignore", env: gitEnv() });
  let timedOut = false;
  const timer = opts.timeoutMs
    ? setTimeout(() => {
        timedOut = true;
        proc.kill();
      }, opts.timeoutMs)
    : null;
  try {
    const [stdout, stderr, code] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text(), proc.exited]);
    if (timedOut) throw new Error(`git ${args[0]} timed out after ${Math.round((opts.timeoutMs ?? 0) / 1000)} s`);
    return { code, stdout, stderr };
  } finally {
    if (timer) clearTimeout(timer);
  }
}

async function gitOk(cwd: string, args: string[]): Promise<string> {
  const r = await git(cwd, args);
  if (r.code !== 0) throw new Error(`git ${args[0]} failed: ${(r.stderr || r.stdout).trim() || `exit ${r.code}`}`);
  return r.stdout;
}

/** True when `dir` is inside a git repository whose HEAD has a commit. */
export async function hasCommit(dir: string): Promise<boolean> {
  try {
    return (await git(dir, ["rev-parse", "--verify", "-q", "HEAD^{commit}"])).code === 0;
  } catch {
    return false; // git is not installed
  }
}

/** The branch checked out in `dir`, or the short commit id when HEAD is detached. */
export async function currentBase(dir: string): Promise<string> {
  const branch = await git(dir, ["symbolic-ref", "--short", "-q", "HEAD"]);
  if (branch.code === 0 && branch.stdout.trim()) return branch.stdout.trim();
  return (await gitOk(dir, ["rev-parse", "--short", "HEAD"])).trim();
}

/** "Developer #1" gives 1. A name without a number gives 1. */
export function numberOf(agentName: string): number {
  const m = agentName.match(/#(\d+)\s*$/);
  return m ? Number(m[1]) : 1;
}

export function branchName(runId: string, role: string, n: number): string {
  return `metal/${runId}/${role}-${n}`;
}

export function worktreePath(project: string, runId: string, role: string, n: number): string {
  return join(project, ".metal", "worktrees", `${runId}-${role}-${n}`);
}

export interface Inspection {
  ahead: number;
  /** Uncommitted changes that count: tracked files changed or staged, or untracked files that are not generated junk. */
  dirty: boolean;
  /** Untracked generated junk is left in the folder (see `isJunkPath`). It never makes the worktree dirty. */
  junk: boolean;
}

const JUNK_DIRS = new Set(["__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache"]);

/** True for an untracked path that is only generated junk: a cache folder anywhere in the path, a `.pyc` file, `.DS_Store`. */
export function isJunkPath(path: string): boolean {
  const parts = path.split("/").filter((p) => p !== "");
  if (parts.length === 0) return false;
  if (parts.some((p) => JUNK_DIRS.has(p))) return true;
  const name = parts[parts.length - 1]!;
  return name === ".DS_Store" || name.endsWith(".pyc");
}

/** True when `path` (an untracked path as `git status` lists it) is one of the paths the project's setup command created (`dir/` for a folder). */
export function isSetupPath(path: string, setupPaths: readonly string[] | undefined): boolean {
  if (!setupPaths || setupPaths.length === 0) return false;
  return setupPaths.some((p) => (p.endsWith("/") ? path === p.slice(0, -1) || path.startsWith(p) : path === p));
}

/**
 * Reads the output of `git status --porcelain -z`. Anything but an untracked file makes the worktree
 * dirty; an untracked path counts only when it is not junk and `ignore` does not name it (the paths a setup command created).
 * A directory entry such as `__pycache__/` (git without `--untracked-files=all`) is judged by its own path.
 */
export function readStatus(porcelainZ: string, ignore?: (path: string) => boolean): { dirty: boolean; junk: boolean } {
  const entries = porcelainZ.split("\0").filter((e) => e !== "");
  let dirty = false;
  let junk = false;
  for (let i = 0; i < entries.length; i++) {
    const entry = entries[i]!;
    const xy = entry.slice(0, 2);
    const path = entry.slice(3);
    if (xy[0] === "R" || xy[0] === "C" || xy[1] === "R" || xy[1] === "C") i++; // the next entry is the original path
    if (xy === "??") {
      if (ignore?.(path)) continue;
      if (isJunkPath(path)) junk = true;
      else dirty = true;
    } else if (xy !== "!!") dirty = true;
  }
  return { dirty, junk };
}

/** Commits on `branch` that are not in `base`, and whether the worktree has uncommitted changes (untracked files count, generated junk does not). */
export async function inspect(project: string, row: Pick<WorktreeRow, "branch" | "path" | "base"> & Partial<Pick<WorktreeRow, "removedAt" | "setupPaths">>): Promise<Inspection> {
  // A worktree whose folder was removed has no changes to look at: only its commits.
  const status =
    row.removedAt != null
      ? { dirty: false, junk: false }
      : readStatus(await gitOk(row.path, ["--no-optional-locks", "status", "--porcelain", "-z", "--untracked-files=all"]), (p) => isSetupPath(p, row.setupPaths));
  let ahead: number;
  const count = await git(project, ["rev-list", "--count", `${row.base}..${row.branch}`]);
  if (count.code === 0) ahead = Number(count.stdout.trim());
  else {
    // The base is gone (a deleted branch): count against the project's HEAD instead.
    const fallback = await git(project, ["rev-list", "--count", `HEAD..${row.branch}`]);
    // Unknown counts as "has commits", so nothing is removed on a guess.
    ahead = fallback.code === 0 ? Number(fallback.stdout.trim()) : 1;
  }
  return { ahead, dirty: status.dirty, junk: status.junk };
}

export type RawState = "active" | "dirty" | "unmerged" | "clean";

export function stateOf(inUse: boolean, i: Pick<Inspection, "ahead" | "dirty">): RawState {
  if (inUse) return "active";
  if (i.dirty) return "dirty";
  if (i.ahead > 0) return "unmerged";
  return "clean";
}

/** Folders git lists as worktrees, as real paths. */
async function listedPaths(project: string): Promise<Set<string>> {
  const out = await gitOk(project, ["worktree", "list", "--porcelain"]);
  const paths = new Set<string>();
  for (const line of out.split("\n")) {
    if (!line.startsWith("worktree ")) continue;
    const p = line.slice("worktree ".length);
    paths.add(existsSync(p) ? realpathSync(p) : resolve(p));
  }
  return paths;
}

/** The commits on `branch` that are not in `base` (the project's HEAD when the base is gone), newest first, at most `limit`. */
export async function unmergedCommits(project: string, row: Pick<WorktreeRow, "branch" | "base">, limit = 10): Promise<{ hash: string; short: string; subject: string }[]> {
  const fmt = ["log", "-n", String(limit), "--format=%H%x1f%h%x1f%s"];
  let r = await git(project, [...fmt, `${row.base}..${row.branch}`]);
  if (r.code !== 0) r = await git(project, [...fmt, `HEAD..${row.branch}`]);
  if (r.code !== 0) return [];
  return r.stdout
    .split("\n")
    .filter((l) => l !== "")
    .map((l) => {
      const [hash = "", short = "", subject = ""] = l.split("\x1f");
      return { hash, short, subject };
    });
}

export interface WorktreeStore {
  save(row: WorktreeRow): void;
  delete(branch: string): void;
  load(): WorktreeRow[];
}

/** A worktree with no open agent is looked at in full (status, commit count, unmerged commits, lines) at most this often. */
export const IDLE_INSPECT_MS = 60_000;

type Figure = { files: number; added: number; removed: number; stale?: boolean };

/** What the last full look at a worktree found. `figure` is undefined until it was measured. */
interface Seen {
  at: number;
  /** An agent was working in it at that time: such a look is never reused. */
  open: boolean;
  inspection: Inspection;
  commits: Worktree["unmergedCommits"];
  figure: Figure | null | undefined;
}

type Listed = Exclude<RawState, "clean"> | "removed";

/** What `cleanup` did: the worktree and its branch were deleted (it had nothing on it), only the folder was removed (the work is safe elsewhere), or nothing. */
export type CleanupResult = "deleted" | "removed" | null;

export class WorktreeManager {
  private rows = new Map<string, WorktreeRow>();
  /** The last full look at each worktree, reused for one with no open agent (see `list`). */
  private seen = new Map<string, Seen>();
  /** git changes run one at a time (per repository, shared with the git service), so two of them never fight over a lock file. */
  private queue: GitQueue;
  /** Worktrees that were just made or restored for an agent that does not have them yet (its setup command may run): never removed meanwhile. */
  private pinned = new Set<string>();
  /** The size of each worktree folder on disk, with when it was measured (0: measure again at the next list). */
  private sizes = new Map<string, { bytes: number | null; at: number; pending: boolean }>();

  constructor(
    readonly project: string,
    private deps: {
      runId: string;
      store: WorktreeStore | null;
      /** True while an open agent works in the worktree (the owner, or one started with in_worktree_of). */
      inUse: (branch: string) => boolean;
      /** True for an agent id that is known in this run (also one read back from an earlier run). */
      knowsAgent?: (agentId: string) => boolean;
      /** The queue of the repository; a manager made without one has its own. */
      queue?: GitQueue;
      /** The net change of a worktree that is listed (not clean): files, lines added and removed. Reads only. Null when it cannot be measured. */
      measure?: (row: WorktreeRow, i: Inspection) => Promise<Figure | null>;
      /** How long the look at a worktree with no open agent is reused (default IDLE_INSPECT_MS). */
      idleInspectMs?: number;
      /** The clock, in milliseconds. Default Date.now. */
      clock?: () => number;
      /** Called before a merge or a remove acts, while the branch still exists: the last chance to measure and record it. Must not throw. */
      beforeEnd?: (row: WorktreeRow, i: Inspection) => Promise<void>;
      /** The size of a folder in bytes (default none: sizes are not sent). Runs outside the git queue. */
      size?: (path: string) => Promise<number | null>;
      /** A size was measured: the list should be sent again. */
      onSize?: () => void;
      /** How long a measured size is kept (default SIZE_MEASURE_MS). */
      sizeMs?: number;
    },
  ) {
    this.queue = deps.queue ?? new GitQueue();
    for (const row of deps.store?.load() ?? []) this.rows.set(row.branch, row);
  }

  private serial<T>(fn: () => Promise<T>, opts?: { first?: boolean }): Promise<T> {
    return this.queue.run(fn, opts);
  }

  private now(): number {
    return (this.deps.clock ?? Date.now)();
  }

  /** An agent works in the worktree, or it was just made for one that does not have it yet. */
  private busy(branch: string): boolean {
    return this.deps.inUse(branch) || this.pinned.has(branch);
  }

  /** The agent has the worktree now (or it never will): it may be cleaned up again. */
  unpin(branch: string) {
    this.pinned.delete(branch);
  }

  get(branch: string): WorktreeRow | undefined {
    return this.rows.get(branch);
  }

  /** Every worktree the sidecar made that still has a row, whatever its state. */
  all(): WorktreeRow[] {
    return [...this.rows.values()];
  }

  /** Creates the branch and the worktree from the project's current HEAD. With `pin` it stays pinned (never cleaned up) until `unpin`. */
  create(role: string, agent: { id: string; name: string }, opts: { pin?: boolean; from?: string } = {}): Promise<WorktreeRow> {
    const n = numberOf(agent.name);
    return this.serial(async () => {
      const row = await this.makeFresh(branchName(this.deps.runId, role, n), worktreePath(this.project, this.deps.runId, role, n), { id: agent.id, name: agent.name, run: this.deps.runId }, { from: opts.from });
      if (opts.pin) this.pinned.add(row.branch);
      return row;
    });
  }

  /** The feature worktree of a Leader, or undefined. */
  featureOf(ownerId: string): WorktreeRow | undefined {
    return [...this.rows.values()].find((r) => r.kind === "feature" && r.agentId === ownerId);
  }

  /** Every row cut from `featureBranch` (also those whose folder was removed). */
  childrenOf(featureBranch: string): WorktreeRow[] {
    return [...this.rows.values()].filter((r) => r.parent === featureBranch);
  }

  /** The feature branch `metal/<run>/feature-<n>` and its worktree from the project's HEAD, owned by `owner`. A second call returns the existing row (made again when its folder was removed). */
  createFeature(owner: { id: string; name: string }, opts: { pin?: boolean } = {}): Promise<WorktreeRow> {
    return this.serial(async () => {
      const had = this.featureOf(owner.id);
      if (had) {
        const row = had.removedAt != null ? await this.restoreInner(had.branch, { path: had.path, agentId: had.agentId, agent: had.agent, run: had.runId }, opts) : had;
        if (opts.pin) this.pinned.add(row.branch);
        return row;
      }
      const n = numberOf(owner.name);
      const row = await this.makeFresh(branchName(this.deps.runId, "feature", n), worktreePath(this.project, this.deps.runId, "feature", n), { id: owner.id, name: owner.name, run: this.deps.runId }, { kind: "feature" });
      if (opts.pin) this.pinned.add(row.branch);
      return row;
    });
  }

  /** Inside the git queue: a new branch `branch` and a worktree at `path`, both from the project's current HEAD, with their row. */
  private async makeFresh(branch: string, path: string, agent: { id: string; name: string; run: string }, opts: { from?: string; kind?: "feature" } = {}): Promise<WorktreeRow> {
    const from = opts.from;
    const base = from ?? (await currentBase(this.project));
    // The commit the worktree starts at: the lines of its agent are counted from here (see lines.ts).
    const forkSha = (await gitOk(this.project, ["rev-parse", from ? `refs/heads/${from}` : "HEAD"])).trim();
    await gitOk(this.project, ["worktree", "add", path, "-b", branch, ...(from ? [from] : [])]);
    const row: WorktreeRow = { branch, path, base, agent: agent.name, runId: agent.run, agentId: agent.id, forkSha, ...(from ? { parent: from } : {}), ...(opts.kind ? { kind: opts.kind } : {}) };
    this.rows.set(branch, row);
    this.deps.store?.save(row);
    return row;
  }

  /**
   * Makes the worktree of `branch` again for an agent that is reopened (or that is started in it): when its folder is gone (removed to save
   * disk, or by hand; git no longer lists it), `git worktree add <same path> <branch>` checks the existing branch out there. A branch that was
   * deleted meanwhile is made again from the commit the worktree was removed at (`headSha`), when that still exists. The stored row is
   * reused and its removal mark cleared; one that was dropped is registered again (`fallback` says which agent and run it belonged to; the
   * base is the project's current branch and the fork point the merge base of the branch with HEAD). A folder that is still there is left as it
   * is. Throws a reason when the branch is gone too, or git refuses. With `pin` it stays pinned until `unpin`.
   * With `emptyBefore` (the worktree was removed because it had no commits and no changes) a branch that is gone too is made again, with
   * its folder, from the project's current HEAD; the row is then returned with `fresh: true`. `restored` says that a folder was made.
   */
  restore(
    branch: string,
    fallback: { path: string; agentId: string; agent: string; run: string | null },
    opts: { emptyBefore?: boolean; pin?: boolean } = {},
  ): Promise<WorktreeRow & { fresh?: boolean; restored?: boolean; wasMarked?: boolean }> {
    return this.serial(() => this.restoreInner(branch, fallback, opts));
  }

  /** `restore` inside the git queue. */
  private async restoreInner(
    branch: string,
    fallback: { path: string; agentId: string; agent: string; run: string | null },
    opts: { emptyBefore?: boolean; pin?: boolean } = {},
  ): Promise<WorktreeRow & { fresh?: boolean; restored?: boolean; wasMarked?: boolean }> {
    {
      this.invalidate(branch);
      let row = this.rows.get(branch);
      const wasMarked = row?.removedAt != null;
      const path = row?.path ?? fallback.path;
      let listed: Set<string>;
      try {
        listed = await listedPaths(this.project);
      } catch (e) {
        throw new Error(`git could not list the worktrees: ${(e as Error).message}`);
      }
      const there = existsSync(path) && listed.has(realpathSync(path));
      if (!there) {
        const branchThere = (await git(this.project, ["show-ref", "--verify", "--quiet", `refs/heads/${branch}`])).code === 0;
        const head = row?.headSha;
        const headThere = !branchThere && !!head && (await git(this.project, ["cat-file", "-e", `${head}^{commit}`])).code === 0;
        if (!branchThere && !headThere) {
          if (opts.emptyBefore) {
            await git(this.project, ["worktree", "prune"]);
            const made = await this.makeFresh(branch, path, { id: fallback.agentId, name: fallback.agent, run: fallback.run ?? this.deps.runId });
            if (opts.pin) this.pinned.add(branch);
            return { ...made, fresh: true, restored: true };
          }
          throw new BranchGoneError(`its worktree folder is gone and so is its branch ${branch}, so its work cannot be restored`);
        }
        await git(this.project, ["worktree", "prune"]); // a registration of the missing folder would make `add` refuse
        const added = await git(this.project, headThere ? ["worktree", "add", path, "-b", branch, head!] : ["worktree", "add", path, branch]);
        if (added.code !== 0) throw new Error(`its worktree folder is gone and git could not make it again from branch ${branch}: ${(added.stderr || added.stdout).trim() || `exit ${added.code}`}`);
      }
      if (!row) {
        const base = await currentBase(this.project);
        const fork = await git(this.project, ["merge-base", "HEAD", branch]);
        row = { branch, path, base, agent: fallback.agent, runId: fallback.run ?? this.deps.runId, agentId: fallback.agentId, ...(fork.code === 0 && fork.stdout.trim() ? { forkSha: fork.stdout.trim() } : {}) };
        this.rows.set(branch, row);
        this.deps.store?.save(row);
      } else if (row.removedAt != null || row.headSha) {
        row.removedAt = null;
        row.headSha = null;
        this.deps.store?.save(row);
      }
      if (opts.pin) this.pinned.add(branch);
      return { ...row, ...(there ? {} : { restored: true }), ...(wasMarked ? { wasMarked: true } : {}) };
    }
  }

  /** Records top-level paths the setup command created in a worktree (they never make it dirty). */
  addSetupPaths(branch: string, paths: string[]) {
    const row = this.rows.get(branch);
    if (!row || paths.length === 0) return;
    row.setupPaths = [...new Set([...(row.setupPaths ?? []), ...paths])];
    this.deps.store?.save(row);
    this.invalidate(branch);
  }

  async inspect(branch: string): Promise<Inspection> {
    const row = this.require(branch);
    return inspect(this.project, row);
  }

  /** The next `list` looks at `branch` (every worktree without it) in full again: a git write, a change made outside the app. */
  invalidate(branch?: string) {
    if (branch === undefined) this.seen.clear();
    else this.seen.delete(branch);
  }

  /** The size of `branch`'s folder is measured again at the next list, whatever its age (its agent closed). */
  invalidateSize(branch: string) {
    const s = this.sizes.get(branch);
    if (s) s.at = 0;
  }

  /** The size measured last, and a new measurement in the background when it is older than `sizeMs` (the list is sent again when it ends). */
  private sizeOf(row: WorktreeRow): number | null {
    const measure = this.deps.size;
    if (!measure || row.removedAt != null) return null;
    const had = this.sizes.get(row.branch);
    if (!had || (!had.pending && this.now() - had.at >= (this.deps.sizeMs ?? SIZE_MEASURE_MS))) {
      this.sizes.set(row.branch, { bytes: had?.bytes ?? null, at: this.now(), pending: true });
      void measure(row.path)
        .catch(() => null)
        .then((bytes) => {
          this.sizes.set(row.branch, { bytes: bytes ?? had?.bytes ?? null, at: this.now(), pending: false });
          this.deps.onSize?.();
        });
    }
    return had?.bytes ?? null;
  }

  /**
   * The worktrees as sent to the app. A clean one with no agent in it is left out: it is about to be removed. One whose folder was removed
   * (clean, and its work is merged or pushed) is listed as `removed`, with its last lines figure and no look at git beyond its commit count.
   * A worktree an agent works in is looked at in full every time. One with no open agent is looked at in full at most every
   * `idleInspectMs` (60 s): in between, what the last look found is reused, with its lines figure. Each look runs as its own job in the
   * shared git queue; the lines are measured after it, outside the queue, so a slow measure never holds up a merge or a commit.
   * That look is also when a worktree that became removable (its branch was pushed or merged) is removed.
   */
  async list(): Promise<Worktree[]> {
    const looked = await this.lookAtAll();
    const out: Worktree[] = [];
    for (const { row, seen, state } of looked) {
      if (seen.figure === undefined) {
        try {
          seen.figure = (await this.deps.measure?.(row, seen.inspection)) ?? null;
        } catch {
          seen.figure = null; // the tracker keeps the last figure when it cannot measure; only a worktree it never measured is left at 0
        }
      }
      const figure = seen.figure;
      const i = seen.inspection;
      const size = state === "removed" ? null : this.sizeOf(row);
      out.push({
        branch: row.branch,
        path: row.path,
        base: row.base,
        agentId: row.runId === this.deps.runId || this.deps.knowsAgent?.(row.agentId) ? row.agentId : null,
        agent: row.agent,
        state,
        ahead: i.ahead,
        dirty: i.dirty,
        files: figure?.files ?? 0,
        added: figure?.added ?? 0,
        removed: figure?.removed ?? 0,
        unmergedCommits: seen.commits,
        ...(row.kind === "feature" ? { kind: "feature" as const } : {}),
        ...(row.parent ? { parent: row.parent } : {}),
        ...(row.integrated ? { integrated: row.integrated } : {}),
        ...(row.forkSha ? { forkSha: row.forkSha } : {}),
        ...(figure?.stale ? { stale: true } : {}),
        ...(size !== null ? { sizeBytes: size } : {}),
        ...(row.removedAt != null ? { removedAt: localTime(new Date(row.removedAt)) } : {}),
        ...(row.removedAt != null && row.headSha ? { headSha: row.headSha } : {}),
      });
    }
    return out;
  }

  /** The look at each listed worktree, fresh or reused; each look is its own job in the git queue, so a clean-up can go between two. */
  private async lookAtAll(): Promise<{ row: WorktreeRow; seen: Seen; state: Listed }[]> {
    const found: { row: WorktreeRow; seen: Seen; state: Listed }[] = [];
    const now = this.now();
    const reuseFor = this.deps.idleInspectMs ?? IDLE_INSPECT_MS;
    for (const row of [...this.rows.values()]) {
      const e = await this.serial(() => this.lookAt(row, now, reuseFor));
      if (e) found.push(e);
    }
    return found;
  }

  /** Inside the git queue: the look at one worktree, or null when it is not listed (or was dropped since the list began). */
  private async lookAt(row: WorktreeRow, now: number, reuseFor: number): Promise<{ row: WorktreeRow; seen: Seen; state: Listed } | null> {
    if (this.rows.get(row.branch) !== row) return null;
    const open = this.busy(row.branch);
    const gone = row.removedAt != null;
    let seen = this.seen.get(row.branch);
    if (open || !seen || seen.open || (!gone && now - seen.at >= reuseFor)) {
      let i: Inspection;
      try {
        i = await inspect(this.project, row);
      } catch {
        this.seen.delete(row.branch);
        return null; // the folder is gone; reconcile drops the row
      }
      let commits: Worktree["unmergedCommits"] = [];
      if (i.ahead > 0 && stateOf(open, i) !== "clean" && !gone) commits = await unmergedCommits(this.project, row);
      seen = { at: now, open, inspection: i, commits, figure: undefined };
      this.seen.set(row.branch, seen);
      // Nobody works in it, nothing is uncommitted, and its commits are merged or pushed elsewhere: the folder is not needed.
      if (!open && !gone && !i.dirty && i.ahead > 0) {
        try {
          if (await this.retire(row, i)) {
            seen.commits = [];
            return { row, seen, state: "removed" };
          }
        } catch {
          // kept as it is; the next look tries again
        }
      }
    }
    if (gone) return { row, seen, state: "removed" };
    const state = stateOf(open, seen.inspection);
    if (state === "clean") return null;
    return { row, seen, state };
  }

  /** A feature worktree while a row is cut from it, and a package worktree that was merged into its feature branch: neither is cleaned up by itself. */
  private keep(row: WorktreeRow): boolean {
    if (row.kind === "feature") return this.childrenOf(row.branch).length > 0;
    return !!row.parent && row.integrated === "merged";
  }

  /**
   * Inside the git queue, for a worktree nobody works in that has no uncommitted changes: true when its HEAD is safe elsewhere (an
   * ancestor of the base, or in a remote-tracking branch). Reads only.
   */
  private async headSafe(row: WorktreeRow): Promise<string | null> {
    const headResult = await git(row.path, ["rev-parse", "HEAD"]);
    if (headResult.code !== 0) return null;
    const head = headResult.stdout.trim();
    if ((await git(this.project, ["merge-base", "--is-ancestor", head, row.base])).code === 0) return head;
    const remote = await git(this.project, ["for-each-ref", "--contains", head, "--format=%(refname)", "refs/remotes"]);
    return remote.code === 0 && remote.stdout.trim() !== "" ? head : null;
  }

  /** Inside the git queue: removes the folder of a clean worktree whose HEAD is safe elsewhere; the branch and the row stay (marked removed). */
  private async retire(row: WorktreeRow, i: Inspection): Promise<boolean> {
    if (this.busy(row.branch) || row.removedAt != null || i.dirty || this.keep(row)) return false;
    const head = await this.headSafe(row);
    if (head === null) return false;
    await this.deps.beforeEnd?.(row, i);
    await this.removeFolder(row, i.junk || (row.setupPaths?.length ?? 0) > 0);
    row.removedAt = this.now();
    row.headSha = head;
    this.deps.store?.save(row);
    this.sizes.delete(row.branch);
    this.seen.delete(row.branch);
    return true;
  }

  /**
   * Removes the worktree's folder, and its branch when it has nothing on it: when nobody works in it, it has no uncommitted changes and
   * no commits that are not in the base ("deleted"). A clean one whose commits are not in the base but are safe elsewhere (merged into a
   * remote-tracking base, or pushed) loses its folder only; its branch and row are kept, marked removed ("removed"). Anything else is kept (null).
   */
  cleanup(branch: string, opts?: { first?: boolean }): Promise<CleanupResult> {
    return this.serial(async () => {
      this.invalidate(branch);
      const row = this.rows.get(branch);
      if (!row || this.busy(branch) || this.keep(row)) return null;
      let i: Inspection;
      try {
        i = await inspect(this.project, row);
      } catch {
        return null;
      }
      if (row.removedAt != null) {
        // The folder is already gone: only a branch that was merged meanwhile is cleared away.
        if (i.ahead > 0) return null;
        await git(this.project, ["branch", "-d", row.branch]);
        this.dropRow(row);
        return "deleted";
      }
      if (i.dirty) return null;
      if (i.ahead === 0) {
        await this.deps.beforeEnd?.(row, i);
        await this.removeNow(row, i.junk || (row.setupPaths?.length ?? 0) > 0, false);
        return "deleted";
      }
      return (await this.retire(row, i)) ? "removed" : null;
    }, opts);
  }

  /**
   * Looks at the rows again: one whose folder is gone and that is not marked removed is marked so when its branch exists, and dropped when the
   * branch is gone too; a removed row whose branch and commit are both gone is dropped; clean worktrees with nothing on them, and clean ones
   * whose work is safe elsewhere, lose their folder. `git worktree prune` clears stale registrations. Runs at project open and on refresh.
   */
  async reconcile(): Promise<void> {
    if (this.rows.size === 0) return;
    let listed: Set<string>;
    try {
      await this.serial(() => git(this.project, ["worktree", "prune"]));
      listed = await listedPaths(this.project);
    } catch {
      return; // not a git repository (any more): nothing to reconcile
    }
    for (const row of [...this.rows.values()]) {
      if (this.busy(row.branch)) continue;
      if (row.removedAt != null) {
        const branchThere = (await git(this.project, ["show-ref", "--verify", "--quiet", `refs/heads/${row.branch}`])).code === 0;
        const headThere = !!row.headSha && (await git(this.project, ["cat-file", "-e", `${row.headSha}^{commit}`])).code === 0;
        if (!branchThere && !headThere) this.dropRow(row);
        continue;
      }
      const there = existsSync(row.path) && listed.has(realpathSync(row.path));
      if (!there) {
        const head = await git(this.project, ["rev-parse", "--verify", "-q", `refs/heads/${row.branch}^{commit}`]);
        if (head.code === 0) {
          row.removedAt = this.now();
          row.headSha = head.stdout.trim();
          this.deps.store?.save(row);
          this.invalidate(row.branch);
        } else this.dropRow(row);
        continue;
      }
      await this.cleanup(row.branch);
    }
  }

  private dropRow(row: WorktreeRow) {
    this.rows.delete(row.branch);
    this.deps.store?.delete(row.branch);
    this.seen.delete(row.branch);
    this.sizes.delete(row.branch);
    this.pinned.delete(row.branch);
  }

  /** Merges the branch into the project folder with a merge commit. Throws with a message for the user. */
  merge(branch: string): Promise<void> {
    return this.serial(async () => {
      this.invalidate(); // whatever happens, the next list looks again
      const row = this.require(branch);
      if (this.busy(branch)) throw new Error(`${row.agent} is still working in ${branch}`);
      const i = await inspect(this.project, row);
      if (i.dirty) throw new Error(`${branch} has uncommitted changes. They would not be part of the merge.`);
      const tracked = await gitOk(this.project, ["status", "--porcelain", "--untracked-files=no"]);
      if (tracked.trim()) throw new Error("the project folder has uncommitted changes to tracked files. Commit or stash them first.");
      const now = await currentBase(this.project);
      if (now !== row.base) throw new Error(`the project folder is on ${now}, but ${branch} was made from ${row.base}. Switch back to ${row.base} first.`);
      await this.deps.beforeEnd?.(row, i);
      const r = await git(this.project, ["merge", "--no-ff", "--no-edit", branch]);
      if (r.code === 0) return;
      const merging = (await git(this.project, ["rev-parse", "-q", "--verify", "MERGE_HEAD"])).code === 0;
      if (merging) await git(this.project, ["merge", "--abort"]);
      const conflict = /CONFLICT/.test(r.stdout + r.stderr);
      throw new Error(
        conflict
          ? `merging ${branch} into ${row.base} has conflicts. The merge was aborted and the project folder is unchanged.`
          : `git merge failed${merging ? " (the merge was aborted)" : ""}: ${(r.stderr || r.stdout).trim()}`,
      );
    });
  }

  /**
   * Removes a worktree and its branch for the user. Without `force`, dirty and unmerged ones are refused. A worktree whose folder was
   * removed already (kept for its branch) has only its branch to delete; without `force` a branch that is not merged is refused.
   */
  remove(branch: string, force: boolean): Promise<void> {
    return this.serial(() => this.removeInner(branch, force));
  }

  /** Inside the git queue: `remove`. A feature row with children that still have a folder is refused, unless `force`, which removes the children first. */
  private async removeInner(branch: string, force: boolean): Promise<void> {
    {
      this.invalidate(branch);
      const row = this.require(branch);
      if (row.kind === "feature") {
        const children = this.childrenOf(branch);
        const live = children.filter((c) => c.removedAt == null);
        if (live.length > 0 && !force) throw new Error(`${branch} still has ${live.length} worktree${live.length === 1 ? "" : "s"} cut from it (${live.map((c) => c.branch).join(", ")}). Remove it with force to remove them too.`);
        for (const c of children) await this.removeInner(c.branch, true);
      }
      if (this.busy(branch)) throw new Error(`${row.agent} is still working in ${branch}`);
      if (row.removedAt != null) {
        const del = await git(this.project, ["branch", force ? "-D" : "-d", branch]);
        if (del.code !== 0 && /not fully merged/.test(del.stderr)) throw new Error(`${branch} has commits that are not merged. Remove it with force to discard them.`);
        this.dropRow(row);
        return;
      }
      let junkOnly = false;
      if (!force) {
        const i = await inspect(this.project, row);
        if (i.dirty) throw new Error(`${branch} has uncommitted changes. Remove it with force to discard them.`);
        if (i.ahead > 0) throw new Error(`${branch} has ${i.ahead} commit${i.ahead === 1 ? "" : "s"} that are not merged. Remove it with force to discard them.`);
        junkOnly = i.junk;
      }
      await this.deps.beforeEnd?.(row, await inspect(this.project, row).catch(() => ({ ahead: 0, dirty: false, junk: false })));
      await this.removeNow(row, force || junkOnly || (row.setupPaths?.length ?? 0) > 0, force);
    }
  }

  /**
   * Merges `branch` (a package worktree cut from a feature branch) into its feature branch, in the feature folder, with a merge commit.
   * Throws when either folder has uncommitted tracked changes. A conflict is aborted, so the feature folder stays clean, and the paths are returned.
   * The branch's own worktree is kept.
   */
  mergeInto(branch: string): Promise<{ ok: true } | { ok: false; conflict: string[] }> {
    return this.serial(async () => {
      this.invalidate();
      const row = this.require(branch);
      const parent = row.parent ? this.rows.get(row.parent) : undefined;
      if (!row.parent || !parent) throw new Error(`${branch} was not cut from a feature branch`);
      if (this.busy(branch)) throw new Error(`${row.agent} is still working in ${branch}`);
      if (row.removedAt == null && (await gitOk(row.path, ["status", "--porcelain", "--untracked-files=no"])).trim()) {
        throw new Error(`${branch} has uncommitted changes. They would not be part of the merge.`);
      }
      if (parent.removedAt != null) await this.restoreInner(parent.branch, { path: parent.path, agentId: parent.agentId, agent: parent.agent, run: parent.runId });
      if ((await gitOk(parent.path, ["status", "--porcelain", "--untracked-files=no"])).trim()) {
        throw new Error(`the feature folder ${parent.branch} has uncommitted changes to tracked files. Commit or stash them first.`);
      }
      const ahead = Number((await gitOk(this.project, ["rev-list", "--count", `${parent.branch}..${branch}`])).trim());
      if (ahead === 0) {
        row.integrated = "merged";
        this.deps.store?.save(row);
        return { ok: true as const };
      }
      const r = await git(parent.path, ["merge", "--no-ff", "--no-edit", branch]);
      if (r.code === 0) {
        row.integrated = "merged";
        this.deps.store?.save(row);
        return { ok: true as const };
      }
      const merging = (await git(parent.path, ["rev-parse", "-q", "--verify", "MERGE_HEAD"])).code === 0;
      const paths = merging ? (await git(parent.path, ["diff", "--name-only", "--diff-filter=U"])).stdout.split("\n").filter((l) => l !== "") : [];
      if (merging) await git(parent.path, ["merge", "--abort"]);
      if (merging && paths.length > 0) {
        row.integrated = "conflict";
        this.deps.store?.save(row);
        return { ok: false as const, conflict: paths };
      }
      throw new Error(`git merge failed${merging ? " (the merge was aborted)" : ""}: ${(r.stderr || r.stdout).trim()}`);
    });
  }

  private require(branch: string): WorktreeRow {
    const row = this.rows.get(branch);
    if (!row) throw new Error(`there is no worktree for branch ${branch}`);
    return row;
  }

  /** `git worktree remove` of the folder only (`--force` when only generated junk or setup output is left); a folder that is gone is pruned. */
  private async removeFolder(row: WorktreeRow, forceFolder: boolean) {
    if (existsSync(row.path)) await gitOk(this.project, ["worktree", "remove", ...(forceFolder ? ["--force"] : []), row.path]);
    else await git(this.project, ["worktree", "prune"]);
  }

  /**
   * `forceFolder` passes --force to git, which is needed when only generated junk is left (git refuses
   * a worktree with untracked files). `discardBranch` deletes the branch even when it is not merged.
   */
  private async removeNow(row: WorktreeRow, forceFolder: boolean, discardBranch: boolean) {
    await this.removeFolder(row, forceFolder);
    const del = await git(this.project, ["branch", discardBranch ? "-D" : "-d", row.branch]);
    this.dropRow(row);
    // `branch -d` only refuses a branch that is not merged; the worktree is gone either way.
    if (del.code !== 0 && /not fully merged/.test(del.stderr)) throw new Error(`the worktree was removed but ${row.branch} was kept: ${del.stderr.trim()}`);
  }
}
