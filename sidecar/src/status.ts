// <project>/.metal/status.json: what the welcome window shows for a recent project (last time open, what the run was doing).
// The welcome window runs without a sidecar, so the file is the interface (round 3 part 5, D10).
//
// Written atomically (a temporary file in the same folder, flushed, then renamed over the real one), so a reader sees the old
// file or the new one, never half of one. A sidecar that dies leaves `windowOpen: true` with an `updatedAt` that stops moving:
// the heartbeat refreshes it every 30 seconds, and the app treats a file older than 90 seconds as closed.
import { appendFileSync, closeSync, existsSync, fsyncSync, openSync, readFileSync, realpathSync, renameSync, rmSync, writeFileSync, writeSync } from "node:fs";
import { join, resolve } from "node:path";
import { z } from "zod";
import { localTime } from "./protocol";

export const STATUS_FILE = "status.json";
/** Changes within this time of each other go out as one write. */
export const COALESCE_MS = 200;
/** At most one write caused by changes per this time. */
export const MIN_INTERVAL_MS = 2000;
/** The file is refreshed this often while the window is open. */
export const HEARTBEAT_MS = 30_000;

export const RunState = z.enum(["idle", "running", "needs_you", "paused", "interrupted"]);
export type RunState = z.infer<typeof RunState>;

export const ProjectStatus = z.object({
  version: z.literal(1),
  /** Canonical folder path. */
  projectPath: z.string(),
  /** Local time the sidecar opened the project. */
  openedAt: z.string().nullable(),
  /** Local time of this write: the "last open time" the welcome window shows. */
  updatedAt: z.string(),
  /** Null before any agent exists. */
  run: z
    .object({
      id: z.string(),
      number: z.number().int(),
      startedAt: z.string().nullable(),
      state: RunState,
      openAgents: z.number().int(),
      runningAgents: z.number().int(),
      waiting: z.number().int(),
      pausedAccounts: z.array(z.string()),
    })
    .nullable(),
  branch: z.string().nullable(),
  ahead: z.number().int(),
  windowOpen: z.boolean(),
});
export type ProjectStatus = z.infer<typeof ProjectStatus>;

/** What the orchestrator knows; `deriveState` and the writer turn it into the file. */
export interface StatusData {
  run: null | { id: string; number: number; startedAt: string | null; openAgents: number; runningAgents: number; waiting: number; pausedAccounts: string[] };
  branch: string | null;
  ahead: number;
}

/**
 * The state of a run, by priority: `interrupted` (the final write, with agents open: they are saved as interrupted),
 * `paused` (an account is paused and agents are open), `needs_you` (something waits for the user), `running`, else `idle`.
 */
export function deriveState(r: { final: boolean; openAgents: number; runningAgents: number; waiting: number; pausedAccounts: readonly string[] }): RunState {
  if (r.final && r.openAgents > 0) return "interrupted";
  if (r.pausedAccounts.length > 0 && r.openAgents > 0) return "paused";
  if (r.waiting > 0) return "needs_you";
  if (r.runningAgents > 0) return "running";
  return "idle";
}

/** The lines `.metal/.gitignore` must have: the state is machine-specific and must not be committed. */
const IGNORED = ["state.db*", "worktrees/", "trash/", `${STATUS_FILE}*`];

/** Creates `<project>/.metal/.gitignore`, or appends the lines an existing one lacks. Never throws for a file it cannot write. */
export function ensureMetalGitignore(metalDir: string): void {
  const file = join(metalDir, ".gitignore");
  try {
    if (!existsSync(file)) {
      writeFileSync(file, IGNORED.join("\n") + "\n");
      return;
    }
    const text = readFileSync(file, "utf8");
    const have = new Set(text.split(/\r?\n/).map((l) => l.trim()));
    const missing = IGNORED.filter((l) => !have.has(l));
    if (!missing.length) return;
    appendFileSync(file, (text === "" || text.endsWith("\n") ? "" : "\n") + missing.join("\n") + "\n");
  } catch {
    // a read-only .metal: the state database fails first and says so
  }
}

/** Timers, so a test can drive time. */
export interface Scheduler {
  after(ms: number, fn: () => void): unknown;
  every(ms: number, fn: () => void): unknown;
  cancel(handle: unknown): void;
}

export const realScheduler: Scheduler = {
  after: (ms, fn) => {
    const t = setTimeout(fn, ms);
    t.unref?.();
    return t;
  },
  every: (ms, fn) => {
    const t = setInterval(fn, ms);
    t.unref?.();
    return t;
  },
  cancel: (h) => {
    clearTimeout(h as ReturnType<typeof setTimeout>);
    clearInterval(h as ReturnType<typeof setInterval>);
  },
};

export interface StatusWriterOptions {
  project: string;
  /** What is true now. Called at every write, so a change is never written from an old copy. */
  gather: () => StatusData;
  log?: (level: "warn", message: string) => void;
  scheduler?: Scheduler;
  now?: () => number;
  coalesceMs?: number;
  minIntervalMs?: number;
  heartbeatMs?: number;
}

/** Keeps `.metal/status.json` current. Never throws. */
export class StatusWriter {
  readonly file: string;
  private readonly dir: string;
  private readonly projectPath: string;
  private readonly sched: Scheduler;
  private readonly now: () => number;
  private readonly coalesceMs: number;
  private readonly minIntervalMs: number;
  private readonly heartbeatMs: number;
  private openedAt: string | null = null;
  private pending: unknown = null;
  private heartbeat: unknown = null;
  private lastWriteAt = -Infinity;
  /** The last content written, without `updatedAt`, so a change that changed nothing writes nothing. */
  private lastBody: string | null = null;
  private warned = false;
  private closed = false;
  /** Writes made (tests). */
  writes = 0;

  constructor(private opts: StatusWriterOptions) {
    this.dir = join(opts.project, ".metal");
    this.file = join(this.dir, STATUS_FILE);
    this.projectPath = canonical(opts.project);
    this.sched = opts.scheduler ?? realScheduler;
    this.now = opts.now ?? Date.now;
    this.coalesceMs = opts.coalesceMs ?? COALESCE_MS;
    this.minIntervalMs = opts.minIntervalMs ?? MIN_INTERVAL_MS;
    this.heartbeatMs = opts.heartbeatMs ?? HEARTBEAT_MS;
  }

  /** The project is open: writes at once (`openedAt` is now) and starts the heartbeat. */
  open() {
    if (this.closed || this.heartbeat !== null) return;
    this.openedAt = localTime(new Date(this.now()));
    this.write(true, false);
    this.heartbeat = this.sched.every(this.heartbeatMs, () => this.write(true, false));
  }

  /** Something the file shows may have changed. The write comes after a short quiet time, at most one per `minIntervalMs`. */
  changed() {
    if (this.closed || this.pending !== null || this.heartbeat === null) return;
    const wait = Math.max(this.coalesceMs, this.lastWriteAt + this.minIntervalMs - this.now());
    this.pending = this.sched.after(wait, () => {
      this.pending = null;
      this.write(false, false);
    });
  }

  /** The window is closing: the last write, `windowOpen: false`, with `interrupted` when agents are still open. */
  close() {
    if (this.closed) return;
    const wasOpen = this.heartbeat !== null;
    this.cancelTimers();
    if (wasOpen) this.write(true, true);
    this.closed = true;
  }

  private cancelTimers() {
    if (this.pending !== null) this.sched.cancel(this.pending);
    if (this.heartbeat !== null) this.sched.cancel(this.heartbeat);
    this.pending = this.heartbeat = null;
  }

  /** Builds the file. `force` writes even when only `updatedAt` would differ (heartbeat, final). */
  private write(force: boolean, final: boolean) {
    try {
      const data = this.opts.gather();
      const status: ProjectStatus = {
        version: 1,
        projectPath: this.projectPath,
        openedAt: this.openedAt,
        updatedAt: localTime(new Date(this.now())),
        run: data.run
          ? {
              id: data.run.id,
              number: data.run.number,
              startedAt: data.run.startedAt,
              state: deriveState({ ...data.run, final }),
              openAgents: data.run.openAgents,
              runningAgents: data.run.runningAgents,
              waiting: data.run.waiting,
              pausedAccounts: [...data.run.pausedAccounts],
            }
          : null,
        branch: data.branch,
        ahead: data.ahead,
        windowOpen: !final,
      };
      const { updatedAt: _, ...rest } = status;
      const body = JSON.stringify(rest);
      if (!force && body === this.lastBody) return;
      atomicWrite(this.file, JSON.stringify(status, null, 2) + "\n");
      this.lastBody = body;
      this.lastWriteAt = this.now();
      this.writes++;
    } catch (e) {
      if (!this.warned) {
        this.warned = true;
        this.opts.log?.("warn", `status file not written (${this.file}): ${(e as Error).message}`);
      }
    }
  }
}

/** Writes `<file>.tmp` in the same folder, flushes it, and renames it over `file`. A failure removes the temporary file and throws. */
export function atomicWrite(file: string, text: string) {
  const tmp = `${file}.tmp`;
  try {
    const fd = openSync(tmp, "w");
    try {
      writeSync(fd, text);
      fsyncSync(fd);
    } finally {
      closeSync(fd);
    }
    renameSync(tmp, file);
  } catch (e) {
    try {
      rmSync(tmp, { force: true });
    } catch {
      // nothing to clean
    }
    throw e;
  }
}

function canonical(path: string): string {
  try {
    return realpathSync(resolve(path));
  } catch {
    return resolve(path);
  }
}
