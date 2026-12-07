// Git worktrees for roles with `isolation: worktree`. git is always called with an argument array.
// A worktree lives in <project>/.metal/worktrees/<run>-<role>-<n> on the branch metal/<run>/<role>-<n>.
import { existsSync, realpathSync } from "node:fs";
import { join, resolve } from "node:path";
import type { WorktreeRow } from "./store";
import type { Worktree } from "./protocol";

export interface GitResult {
  code: number;
  stdout: string;
  stderr: string;
}

function gitEnv(): Record<string, string> {
  const env: Record<string, string> = {};
  for (const [k, v] of Object.entries(process.env)) {
    // A GIT_DIR or index inherited from a hook or an outer git call would point git at the wrong repository.
    if (v !== undefined && !k.startsWith("GIT_")) env[k] = v;
  }
  env.GIT_TERMINAL_PROMPT = "0";
  env.LC_ALL = "C";
  return env;
}

export async function git(cwd: string, args: string[]): Promise<GitResult> {
  const proc = Bun.spawn(["git", ...args], { cwd, stdout: "pipe", stderr: "pipe", stdin: "ignore", env: gitEnv() });
  const [stdout, stderr, code] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text(), proc.exited]);
  return { code, stdout, stderr };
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
  dirty: boolean;
}

/** Commits on `branch` that are not in `base`, and whether the worktree has uncommitted changes (untracked files count). */
export async function inspect(project: string, row: Pick<WorktreeRow, "branch" | "path" | "base">): Promise<Inspection> {
  const status = await gitOk(row.path, ["--no-optional-locks", "status", "--porcelain"]);
  let ahead: number;
  const count = await git(project, ["rev-list", "--count", `${row.base}..${row.branch}`]);
  if (count.code === 0) ahead = Number(count.stdout.trim());
  else {
    // The base is gone (a deleted branch): count against the project's HEAD instead.
    const fallback = await git(project, ["rev-list", "--count", `HEAD..${row.branch}`]);
    // Unknown counts as "has commits", so nothing is removed on a guess.
    ahead = fallback.code === 0 ? Number(fallback.stdout.trim()) : 1;
  }
  return { ahead, dirty: status.trim() !== "" };
}

export type RawState = "active" | "dirty" | "unmerged" | "clean";

export function stateOf(inUse: boolean, i: Inspection): RawState {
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

export interface WorktreeStore {
  save(row: WorktreeRow): void;
  delete(branch: string): void;
  load(): WorktreeRow[];
}

export class WorktreeManager {
  private rows = new Map<string, WorktreeRow>();
  /** git changes run one at a time, so two of them never fight over a lock file. */
  private chain: Promise<unknown> = Promise.resolve();

  constructor(
    readonly project: string,
    private deps: {
      runId: string;
      store: WorktreeStore | null;
      /** True while an open agent works in the worktree (the owner, or one started with in_worktree_of). */
      inUse: (branch: string) => boolean;
    },
  ) {
    for (const row of deps.store?.load() ?? []) this.rows.set(row.branch, row);
  }

  private serial<T>(fn: () => Promise<T>): Promise<T> {
    const run = this.chain.then(fn, fn);
    this.chain = run.catch(() => {});
    return run;
  }

  get(branch: string): WorktreeRow | undefined {
    return this.rows.get(branch);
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
      out.push({
        branch: row.branch,
        path: row.path,
        base: row.base,
        agentId: row.runId === this.deps.runId ? row.agentId : null,
        agent: row.agent,
        state,
        ahead: i.ahead,
        dirty: i.dirty,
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
      await this.removeNow(row, false);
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
      if (!force) {
        const i = await inspect(this.project, row);
        if (i.dirty) throw new Error(`${branch} has uncommitted changes. Remove it with force to discard them.`);
        if (i.ahead > 0) throw new Error(`${branch} has ${i.ahead} commit${i.ahead === 1 ? "" : "s"} that are not merged. Remove it with force to discard them.`);
      }
      await this.removeNow(row, force);
    });
  }

  private require(branch: string): WorktreeRow {
    const row = this.rows.get(branch);
    if (!row) throw new Error(`there is no worktree for branch ${branch}`);
    return row;
  }

  private async removeNow(row: WorktreeRow, force: boolean) {
    if (existsSync(row.path)) await gitOk(this.project, ["worktree", "remove", ...(force ? ["--force"] : []), row.path]);
    else await git(this.project, ["worktree", "prune"]);
    const del = await git(this.project, ["branch", force ? "-D" : "-d", row.branch]);
    this.rows.delete(row.branch);
    this.deps.store?.delete(row.branch);
    // `branch -d` only refuses a branch that is not merged; the worktree is gone either way.
    if (del.code !== 0 && /not fully merged/.test(del.stderr)) throw new Error(`the worktree was removed but ${row.branch} was kept: ${del.stderr.trim()}`);
  }
}
