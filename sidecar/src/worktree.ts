// Git worktrees for roles with `isolation: worktree`. git is always called with an argument array.
// A worktree lives in <project>/.metal/worktrees/<run>-<role>-<n> on the branch metal/<run>/<role>-<n>.
import { existsSync, realpathSync } from "node:fs";
import { join, resolve } from "node:path";
import { GitQueue } from "./git";
import type { WorktreeRow } from "./store";
import type { Worktree } from "./protocol";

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

/**
 * Reads the output of `git status --porcelain -z`. Anything but an untracked file makes the worktree
 * dirty; an untracked path counts only when it is not junk. A directory entry such as `__pycache__/`
 * (git without `--untracked-files=all`) is judged by its own path.
 */
export function readStatus(porcelainZ: string): { dirty: boolean; junk: boolean } {
  const entries = porcelainZ.split("\0").filter((e) => e !== "");
  let dirty = false;
  let junk = false;
  for (let i = 0; i < entries.length; i++) {
    const entry = entries[i]!;
    const xy = entry.slice(0, 2);
    const path = entry.slice(3);
    if (xy[0] === "R" || xy[0] === "C" || xy[1] === "R" || xy[1] === "C") i++; // the next entry is the original path
    if (xy === "??") {
      if (isJunkPath(path)) junk = true;
      else dirty = true;
    } else if (xy !== "!!") dirty = true;
  }
  return { dirty, junk };
}

/** Commits on `branch` that are not in `base`, and whether the worktree has uncommitted changes (untracked files count, generated junk does not). */
export async function inspect(project: string, row: Pick<WorktreeRow, "branch" | "path" | "base">): Promise<Inspection> {
  const status = readStatus(await gitOk(row.path, ["--no-optional-locks", "status", "--porcelain", "-z", "--untracked-files=all"]));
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

export class WorktreeManager {
  private rows = new Map<string, WorktreeRow>();
  /** git changes run one at a time (per repository, shared with the git service), so two of them never fight over a lock file. */
  private queue: GitQueue;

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
      measure?: (row: WorktreeRow, i: Inspection) => Promise<{ files: number; added: number; removed: number } | null>;
      /** Called before a merge or a remove acts, while the branch still exists: the last chance to measure and record it. Must not throw. */
      beforeEnd?: (row: WorktreeRow, i: Inspection) => Promise<void>;
    },
  ) {
    this.queue = deps.queue ?? new GitQueue();
    for (const row of deps.store?.load() ?? []) this.rows.set(row.branch, row);
  }

  private serial<T>(fn: () => Promise<T>): Promise<T> {
    return this.queue.run(fn);
  }

  get(branch: string): WorktreeRow | undefined {
    return this.rows.get(branch);
  }

  /** Every worktree the sidecar made that still has a row, whatever its state. */
  all(): WorktreeRow[] {
    return [...this.rows.values()];
  }

  /** Creates the branch and the worktree from the project's current HEAD. */
  create(role: string, agent: { id: string; name: string }): Promise<WorktreeRow> {
    return this.serial(async () => {
      const n = numberOf(agent.name);
      const branch = branchName(this.deps.runId, role, n);
      const path = worktreePath(this.project, this.deps.runId, role, n);
      const base = await currentBase(this.project);
      await gitOk(this.project, ["worktree", "add", path, "-b", branch]);
      const row: WorktreeRow = { branch, path, base, agent: agent.name, runId: this.deps.runId, agentId: agent.id };
      this.rows.set(branch, row);
      this.deps.store?.save(row);
      return row;
    });
  }

  async inspect(branch: string): Promise<Inspection> {
    const row = this.require(branch);
    return inspect(this.project, row);
  }

  /** The worktrees as sent to the app. A clean one with no agent in it is left out: it is about to be removed. */
  list(): Promise<Worktree[]> {
    return this.serial(() => this.listNow());
  }

  private async listNow(): Promise<Worktree[]> {
    const out: Worktree[] = [];
    for (const row of this.rows.values()) {
      let i: Inspection;
      try {
        i = await inspect(this.project, row);
      } catch {
        continue; // the folder is gone; reconcile drops the row
      }
      const state = stateOf(this.deps.inUse(row.branch), i);
      if (state === "clean") continue;
      let figure: { files: number; added: number; removed: number } | null = null;
      try {
        figure = (await this.deps.measure?.(row, i)) ?? null;
      } catch {
        // a figure that cannot be measured is left at 0; the list is still right
      }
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
        unmergedCommits: i.ahead > 0 ? await unmergedCommits(this.project, row) : [],
      });
    }
    return out;
  }

  /**
   * Removes the worktree and its branch when nobody works in it, it has no uncommitted changes and
   * no commits that are not in the base. Anything else is kept. Returns true when it was removed.
   */
  cleanup(branch: string): Promise<boolean> {
    return this.serial(async () => {
      const row = this.rows.get(branch);
      if (!row || this.deps.inUse(branch)) return false;
      let i: Inspection;
      try {
        i = await inspect(this.project, row);
      } catch {
        return false;
      }
      if (i.dirty || i.ahead > 0) return false;
      await this.deps.beforeEnd?.(row, i);
      await this.removeNow(row, i.junk, false);
      return true;
    });
  }

  /** At project open: forgets rows whose folder is gone and removes clean, empty leftovers. */
  async reconcile(): Promise<void> {
    if (this.rows.size === 0) return;
    let listed: Set<string>;
    try {
      listed = await listedPaths(this.project);
      await this.serial(() => git(this.project, ["worktree", "prune"]));
    } catch {
      return; // not a git repository (any more): nothing to reconcile
    }
    for (const row of [...this.rows.values()]) {
      const there = existsSync(row.path) && listed.has(realpathSync(row.path));
      if (!there) {
        this.rows.delete(row.branch);
        this.deps.store?.delete(row.branch);
        continue;
      }
      await this.cleanup(row.branch);
    }
  }

  /** Merges the branch into the project folder with a merge commit. Throws with a message for the user. */
  merge(branch: string): Promise<void> {
    return this.serial(async () => {
      const row = this.require(branch);
      if (this.deps.inUse(branch)) throw new Error(`${row.agent} is still working in ${branch}`);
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

  /** Removes a worktree and its branch for the user. Without `force`, dirty and unmerged ones are refused. */
  remove(branch: string, force: boolean): Promise<void> {
    return this.serial(async () => {
      const row = this.require(branch);
      if (this.deps.inUse(branch)) throw new Error(`${row.agent} is still working in ${branch}`);
      let junkOnly = false;
      if (!force) {
        const i = await inspect(this.project, row);
        if (i.dirty) throw new Error(`${branch} has uncommitted changes. Remove it with force to discard them.`);
        if (i.ahead > 0) throw new Error(`${branch} has ${i.ahead} commit${i.ahead === 1 ? "" : "s"} that are not merged. Remove it with force to discard them.`);
        junkOnly = i.junk;
      }
      await this.deps.beforeEnd?.(row, await inspect(this.project, row).catch(() => ({ ahead: 0, dirty: false, junk: false })));
      await this.removeNow(row, force || junkOnly, force);
    });
  }

  private require(branch: string): WorktreeRow {
    const row = this.rows.get(branch);
    if (!row) throw new Error(`there is no worktree for branch ${branch}`);
    return row;
  }

  /**
   * `forceFolder` passes --force to git, which is needed when only generated junk is left (git refuses
   * a worktree with untracked files). `discardBranch` deletes the branch even when it is not merged.
   */
  private async removeNow(row: WorktreeRow, forceFolder: boolean, discardBranch: boolean) {
    if (existsSync(row.path)) await gitOk(this.project, ["worktree", "remove", ...(forceFolder ? ["--force"] : []), row.path]);
    else await git(this.project, ["worktree", "prune"]);
    const del = await git(this.project, ["branch", discardBranch ? "-D" : "-d", row.branch]);
    this.rows.delete(row.branch);
    this.deps.store?.delete(row.branch);
    // `branch -d` only refuses a branch that is not merged; the worktree is gone either way.
    if (del.code !== 0 && /not fully merged/.test(del.stderr)) throw new Error(`the worktree was removed but ${row.branch} was kept: ${del.stderr.trim()}`);
  }
}
