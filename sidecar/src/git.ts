// Git of the project folder, as far as round 3 batch 1 needs it: the queue that runs changes one at a time, the
// summary of the project folder (`Snapshot.git`, `git.updated`) and the poll that keeps it current.
// git is always called with an argument array through `git()` of worktree.ts (re-exported here).
import { accessSync, constants, existsSync, statSync } from "node:fs";
import { delimiter, join, resolve } from "node:path";
import { createHash } from "node:crypto";
import { localTime, type Event, type GitSummary } from "./protocol";
import { gitEnv, git } from "./worktree";

export { git, gitEnv, type GitResult } from "./worktree";

/** Git commands that change a repository run through one queue per repository, so two of them never fight over a lock file. */
export class GitQueue {
  private waiting: { fn: () => Promise<unknown>; first: boolean; resolve: (v: unknown) => void; reject: (e: unknown) => void }[] = [];
  private running = false;

  /** One job at a time, in order. A `first` job goes ahead of the waiting jobs that are not `first`, never ahead of the running one. */
  run<T>(fn: () => Promise<T>, opts?: { first?: boolean }): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      const job = { fn, first: opts?.first === true, resolve: resolve as (v: unknown) => void, reject };
      if (job.first) {
        let at = 0;
        while (at < this.waiting.length && this.waiting[at]?.first) at++;
        this.waiting.splice(at, 0, job);
      } else {
        this.waiting.push(job);
      }
      this.pump();
    });
  }

  private pump(): void {
    if (this.running) return;
    const job = this.waiting.shift();
    if (!job) return;
    this.running = true;
    Promise.resolve()
      .then(job.fn)
      .then(job.resolve, job.reject)
      .finally(() => {
        this.running = false;
        this.pump();
      });
  }
}

/** Reads that must not wait long: a stuck git (a hung network folder, say) is killed and the figure is kept as it was. */
export const READ_TIMEOUT_MS = 15_000;

export const NO_REPOSITORY = "This folder is not a git repository.";

/** Where an app started from Finder does not look: its PATH is minimal, so the usual install folders are added. */
function searchDirs(): string[] {
  return [...(process.env.PATH ?? "").split(delimiter).filter((d) => d !== ""), "/opt/homebrew/bin", "/usr/local/bin"];
}

/** True when the GitHub CLI (`gh`) can be found. */
export function ghInstalled(): boolean {
  for (const dir of searchDirs()) {
    const file = join(dir, "gh");
    try {
      if (statSync(file).isFile()) {
        accessSync(file, constants.X_OK);
        return true;
      }
    } catch {
      // not here
    }
  }
  return false;
}

export function emptySummary(reason: string | null, gh: boolean): GitSummary {
  return {
    repo: false,
    reason,
    branch: null,
    detached: false,
    head: null,
    upstream: null,
    ahead: 0,
    behind: 0,
    remote: null,
    dirty: 0,
    staged: 0,
    operation: null,
    fetchedAt: null,
    ghInstalled: gh,
  };
}

export interface StatusHeader {
  oid: string | null;
  branch: string | null;
  detached: boolean;
  upstream: string | null;
  ahead: number;
  behind: number;
  dirty: number;
  staged: number;
}

/** Reads `git status --porcelain=v2 --branch -z`: the branch header lines and one entry per changed file. */
export function parseStatusV2(out: string): StatusHeader {
  const h: StatusHeader = { oid: null, branch: null, detached: false, upstream: null, ahead: 0, behind: 0, dirty: 0, staged: 0 };
  const parts = out.split("\0");
  for (let i = 0; i < parts.length; i++) {
    const e = parts[i]!;
    if (e === "") continue;
    if (e.startsWith("# branch.oid ")) {
      const v = e.slice("# branch.oid ".length);
      h.oid = v === "(initial)" ? null : v;
    } else if (e.startsWith("# branch.head ")) {
      const v = e.slice("# branch.head ".length);
      if (v === "(detached)") h.detached = true;
      else h.branch = v;
    } else if (e.startsWith("# branch.upstream ")) h.upstream = e.slice("# branch.upstream ".length);
    else if (e.startsWith("# branch.ab ")) {
      const m = /\+(\d+) -(\d+)/.exec(e);
      if (m) {
        h.ahead = Number(m[1]);
        h.behind = Number(m[2]);
      }
    } else if (e.startsWith("1 ") || e.startsWith("2 ") || e.startsWith("u ")) {
      h.dirty += 1;
      if (e[0] !== "u" && e[2] !== ".") h.staged += 1;
      if (e[0] === "2") i += 1; // the original path of a rename follows as its own field
    }
  }
  return h;
}

const OPERATIONS: [file: string, name: NonNullable<GitSummary["operation"]>][] = [
  ["MERGE_HEAD", "merge"],
  ["rebase-merge", "rebase"],
  ["rebase-apply", "rebase"],
  ["CHERRY_PICK_HEAD", "cherry-pick"],
  ["REVERT_HEAD", "revert"],
];

/** The summary of the folder, and the raw status output (for fingerprints). */
export async function computeSummary(project: string): Promise<{ summary: GitSummary; status: string }> {
  const gh = ghInstalled();
  const t = { timeoutMs: READ_TIMEOUT_MS };
  let inside: Awaited<ReturnType<typeof git>>;
  try {
    inside = await git(project, ["rev-parse", "--is-inside-work-tree"], t);
  } catch (e) {
    return { summary: emptySummary(`git cannot be run: ${(e as Error).message}`, gh), status: "" };
  }
  if (inside.code !== 0 || inside.stdout.trim() !== "true") return { summary: emptySummary(NO_REPOSITORY, gh), status: "" };
  const st = await git(project, ["--no-optional-locks", "status", "--porcelain=v2", "--branch", "-z", "--untracked-files=no"], t);
  if (st.code !== 0) return { summary: emptySummary(NO_REPOSITORY, gh), status: "" };
  const h = parseStatusV2(st.stdout);
  // Where git keeps its operation markers and FETCH_HEAD; right for a folder that is itself a worktree too.
  const paths = await git(project, ["rev-parse", ...OPERATIONS.flatMap(([f]) => ["--git-path", f]), "--git-path", "FETCH_HEAD"], t);
  const lines = paths.code === 0 ? paths.stdout.split("\n") : [];
  let operation: GitSummary["operation"] = null;
  OPERATIONS.forEach(([, name], i) => {
    const p = lines[i];
    if (!operation && p && existsSync(resolve(project, p))) operation = name;
  });
  let fetchedAt: string | null = null;
  const fetchHead = lines[OPERATIONS.length];
  if (fetchHead) {
    try {
      fetchedAt = localTime(new Date(statSync(resolve(project, fetchHead)).mtimeMs));
    } catch {
      // never fetched
    }
  }
  const remotes = (await git(project, ["remote"], t)).stdout.split("\n").filter((r) => r !== "");
  let remote: string | null = null;
  if (h.branch) {
    const r = await git(project, ["config", "--get", `branch.${h.branch}.remote`], t);
    if (r.code === 0 && r.stdout.trim() && remotes.includes(r.stdout.trim())) remote = r.stdout.trim();
  }
  if (!remote) remote = remotes.length === 1 ? remotes[0]! : remotes.includes("origin") ? "origin" : null;
  return {
    summary: {
      repo: true,
      reason: null,
      branch: h.branch,
      detached: h.detached,
      head: h.oid ? h.oid.slice(0, 7) : null,
      upstream: h.upstream,
      ahead: h.ahead,
      behind: h.behind,
      remote,
      dirty: h.dirty,
      staged: h.staged,
      operation,
      fetchedAt,
      ghInstalled: gh,
    },
    status: st.stdout,
  };
}

const hash = (s: string) => createHash("sha1").update(s).digest("hex").slice(0, 16);

/**
 * What the Changes view would show for a folder, as one fingerprint: the full status (new untracked files included), the
 * per-file figures against HEAD, and size and time of the untracked files. A plain status of tracked files misses a further edit
 * of a file that is already listed and every new or changed untracked file, so the view would not catch up with an editor.
 */
async function contentPrint(path: string): Promise<string> {
  const t = { timeoutMs: READ_TIMEOUT_MS };
  const [st, ns] = await Promise.all([
    git(path, ["--no-optional-locks", "status", "--porcelain=v2", "-z", "--untracked-files=all"], t),
    git(path, ["--no-optional-locks", "diff", "--numstat", "-z", "HEAD"], t),
  ]);
  let stamps = "";
  for (const e of parseStatusEntries(st.stdout).filter((x) => x.worktree === "?").slice(0, 300)) {
    try {
      const f = statSync(resolve(path, e.path));
      stamps += `${e.path}\0${f.size}\0${f.mtimeMs}\0`;
    } catch {
      // gone again
    }
  }
  return hash(st.stdout + "\u0001" + ns.stdout + "\u0001" + stamps);
}

export interface GitServiceDeps {
  project: string;
  emit: (event: Event) => void;
  log: (level: "info" | "warn" | "error", message: string) => void;
  queue: GitQueue;
  /** The worktrees whose state is watched: their HEAD and tracked changes are part of the fingerprint. */
  worktrees: () => { branch: string; path: string }[];
  /** True while any agent runs: the poll is faster. */
  busy: () => boolean;
  /** Called after each poll tick, for what shares the poll (the lines of the project folder). */
  onTick?: () => Promise<void> | void;
  /** Poll intervals in ms (default 15 s, and 5 s while an agent runs or the Code area is open). */
  pollMs?: { idle: number; busy: number };
}

/** The summary of the project folder, kept current by a poll; `git.updated` goes out when it, or a watched folder, changed. */
export class GitService {
  private current: GitSummary | null = null;
  private fingerprints = new Map<string | null, string>();
  private timer: ReturnType<typeof setTimeout> | null = null;
  private running: Promise<GitSummary> | null = null;
  private activeUntil = 0;
  private stopped = false;
  private warnedTimeout = false;

  constructor(private deps: GitServiceDeps) {}

  summary(): GitSummary | null {
    return this.current;
  }

  /** The Code area asked for something: poll quickly for the next minute. */
  touch() {
    this.activeUntil = Date.now() + 60_000;
  }

  /**
   * Computes the summary now. The first call only stores it (the snapshot carries it); later ones send `git.updated` when the
   * summary, or the HEAD or tracked changes of a watched folder, differ from before. Calls that overlap share one run.
   */
  refresh(fresh = false): Promise<GitSummary> {
    if (this.running) {
      // After a write a run that began before it may hold the old state: wait for it, then look again.
      if (fresh) return this.running.then(() => this.refresh(true), () => this.refresh(true));
      return this.running;
    }
    const run = this.compute().finally(() => {
      this.running = null;
    });
    this.running = run;
    return run;
  }

  private async compute(): Promise<GitSummary> {
    const first = this.current === null;
    let summary: GitSummary;
    const prints = new Map<string | null, string>();
    try {
      const r = await computeSummary(this.deps.project);
      summary = r.summary;
      prints.set(null, hash(JSON.stringify(summary) + r.status + (summary.repo ? await contentPrint(this.deps.project) : "")));
      if (summary.repo) {
        for (const w of this.deps.worktrees()) {
          if (!existsSync(w.path)) continue;
          const [head, content] = await Promise.all([git(w.path, ["rev-parse", "HEAD"], { timeoutMs: READ_TIMEOUT_MS }), contentPrint(w.path)]);
          prints.set(w.branch, hash(head.stdout.trim() + content));
        }
      }
    } catch (e) {
      if (!this.warnedTimeout) {
        this.warnedTimeout = true;
        this.deps.log("warn", `git summary not updated: ${(e as Error).message}`);
      }
      return this.current ?? emptySummary(NO_REPOSITORY, ghInstalled());
    }
    const changed: (string | null)[] = [];
    for (const [target, fp] of prints) if (this.fingerprints.get(target) !== fp) changed.push(target);
    for (const target of this.fingerprints.keys()) if (!prints.has(target)) changed.push(target);
    const summaryChanged = JSON.stringify(summary) !== JSON.stringify(this.current);
    this.current = summary;
    this.fingerprints = prints;
    if (!first && !this.stopped && (summaryChanged || changed.length > 0)) this.deps.emit({ event: "git.updated", summary: { ...summary }, changed });
    return summary;
  }

  /** Starts the poll. */
  start() {
    this.stopped = false;
    this.schedule();
  }

  stop() {
    this.stopped = true;
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
  }

  private schedule() {
    if (this.stopped || this.timer) return;
    const poll = this.deps.pollMs ?? { idle: 15_000, busy: 5_000 };
    const fast = this.deps.busy() || Date.now() < this.activeUntil;
    this.timer = setTimeout(async () => {
      this.timer = null;
      try {
        await this.refresh();
        await this.deps.onTick?.();
      } catch (e) {
        this.deps.log("warn", `git poll: ${(e as Error).message}`);
      }
      this.schedule();
    }, fast ? poll.busy : poll.idle);
    this.timer.unref?.();
  }
}

// ---- the runner of round 3 batch 2: stdin, timeouts, output caps ------------------

export interface Ran {
  code: number;
  stdout: string;
  stderr: string;
  /** The output went past the cap and the process was killed. `stdout` holds what was read. */
  truncated: boolean;
}

export interface RunOptions {
  /** Written to the process's stdin (then closed). */
  stdin?: string;
  timeoutMs: number;
  /** Bytes of stdout read before the process is killed (default 4 MiB). */
  maxBytes?: number;
  /** The program (default `git`); tests point it at a stub. */
  binary?: string;
  /** The name of the program in the sentence of a timeout (default: `git`, or the program's own name). */
  label?: string;
}

/** Thrown when a command ran out of time; the message is the sentence for the user. */
export class TimedOut extends Error {}

let spy: ((binary: string, args: string[]) => void) | null = null;
/** Tests: sees the argument array of every command the runner starts. */
export function spyOnRunner(fn: ((binary: string, args: string[]) => void) | null) {
  spy = fn;
}

/** The name of the command in a list of arguments: the first one that is not an option. */
export function commandName(args: string[]): string {
  return args.find((a) => !a.startsWith("-")) ?? args[0] ?? "";
}

export const ERR_CAP = 256 * 1024;
export const MIB = 1024 * 1024;

function capture(stream: ReadableStream<Uint8Array>, cap: number, onCap: () => void) {
  const reader = stream.getReader();
  const chunks: Uint8Array[] = [];
  let size = 0;
  let capped = false;
  const done = (async () => {
    try {
      for (;;) {
        const { value, done: end } = await reader.read();
        if (end) break;
        if (capped) continue;
        chunks.push(value);
        size += value.length;
        if (size > cap) {
          capped = true;
          onCap();
        }
      }
    } catch {
      // cancelled
    }
    const buf = Buffer.concat(chunks.map((c) => Buffer.from(c.buffer, c.byteOffset, c.byteLength)));
    return { text: (capped ? buf.subarray(0, cap) : buf).toString("utf8"), capped };
  })();
  return { done, cancel: () => void reader.cancel().catch(() => {}) };
}

/** Runs a program with an argument array (never a shell). Rejects with `TimedOut` when it takes longer than `timeoutMs`. */
export async function run(cwd: string, args: string[], o: RunOptions): Promise<Ran> {
  const binary = o.binary ?? "git";
  spy?.(binary, args);
  const proc = Bun.spawn([binary, ...args], {
    cwd,
    stdout: "pipe",
    stderr: "pipe",
    stdin: o.stdin === undefined ? "ignore" : Buffer.from(o.stdin, "utf8"),
    env: gitEnv(),
  });
  let timedOut = false;
  const kill = () => {
    try {
      proc.kill("SIGKILL");
    } catch {
      // already gone
    }
  };
  const out = capture(proc.stdout, o.maxBytes ?? 4 * MIB, kill);
  const err = capture(proc.stderr, ERR_CAP, () => {});
  const timer = setTimeout(() => {
    timedOut = true;
    kill();
    out.cancel(); // a child that outlives the kill must not keep us waiting on its pipes
    err.cancel();
  }, o.timeoutMs);
  try {
    const [so, se, code] = await Promise.all([out.done, err.done, proc.exited]);
    if (timedOut) {
      const secs = o.timeoutMs >= 1000 ? Math.round(o.timeoutMs / 1000) : o.timeoutMs / 1000;
      throw new TimedOut(`${o.label ?? binary.split("/").pop()} ${commandName(args)} timed out after ${secs} s and was stopped.`);
    }
    return { code, stdout: so.text, stderr: se.text, truncated: so.capped };
  } finally {
    clearTimeout(timer);
  }
}

// ---- parsers ------------------------------------------------------------------

export interface StatusEntry {
  path: string;
  oldPath: string | null;
  /** Porcelain letters; "" for none. An untracked file has index "" and worktree "?". */
  index: string;
  worktree: string;
}

/** The entries of `git status --porcelain=v2 -z` (the branch header lines are read by `parseStatusV2`). Ignored files are left out. */
export function parseStatusEntries(out: string): StatusEntry[] {
  const entries: StatusEntry[] = [];
  const parts = out.split("\0");
  const letter = (c: string | undefined) => (c === undefined || c === "." ? "" : c);
  for (let i = 0; i < parts.length; i++) {
    const e = parts[i]!;
    if (e === "" || e.startsWith("#")) continue;
    const kind = e[0];
    if (kind === "1") {
      const f = e.split(" ");
      entries.push({ path: f.slice(8).join(" "), oldPath: null, index: letter(e[2]), worktree: letter(e[3]) });
    } else if (kind === "2") {
      const f = e.split(" ");
      entries.push({ path: f.slice(9).join(" "), oldPath: parts[i + 1] ?? null, index: letter(e[2]), worktree: letter(e[3]) });
      i += 1;
    } else if (kind === "u") {
      const f = e.split(" ");
      entries.push({ path: f.slice(10).join(" "), oldPath: null, index: letter(e[2]), worktree: letter(e[3]) });
    } else if (kind === "?") entries.push({ path: e.slice(2), oldPath: null, index: "", worktree: "?" });
  }
  return entries;
}

/** `git diff --numstat -z` (renames on): `added TAB removed TAB path NUL`, or for a rename `added TAB removed TAB NUL old NUL new NUL`. Keyed by the (new) path. */
export function parseNumstatZ(out: string): Map<string, { added: number; removed: number; binary: boolean }> {
  const map = new Map<string, { added: number; removed: number; binary: boolean }>();
  const parts = out.split("\0");
  for (let i = 0; i < parts.length; i++) {
    const m = /^(-|\d+)\t(-|\d+)\t(.*)$/s.exec(parts[i]!);
    if (!m) continue;
    const binary = m[1] === "-" || m[2] === "-";
    let path = m[3]!;
    if (path === "") {
      path = parts[i + 2] ?? "";
      i += 2;
    }
    map.set(path, { added: binary ? 0 : Number(m[1]), removed: binary ? 0 : Number(m[2]), binary });
  }
  return map;
}

export interface RawHunk {
  /** The hunk as git printed it, header first (what `git apply` needs). */
  raw: string[];
  oldStart: number;
  oldLines: number;
  newStart: number;
  newLines: number;
  header: string;
  section: string;
}

export interface ParsedDiff {
  /** The lines before the first hunk (`diff --git`, `index`, `---`, `+++`). */
  fileHeader: string[];
  binary: boolean;
  hunks: RawHunk[];
}

const HUNK_HEADER = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@ ?(.*)$/;

/** Splits the text of a one-file diff into its header and hunks. */
export function parseDiffText(raw: string): ParsedDiff {
  const lines = raw.split("\n");
  if (lines[lines.length - 1] === "") lines.pop();
  const out: ParsedDiff = { fileHeader: [], binary: false, hunks: [] };
  let cur: RawHunk | null = null;
  for (const line of lines) {
    const m = HUNK_HEADER.exec(line);
    if (m) {
      cur = {
        raw: [line],
        oldStart: Number(m[1]),
        oldLines: m[2] === undefined ? 1 : Number(m[2]),
        newStart: Number(m[3]),
        newLines: m[4] === undefined ? 1 : Number(m[4]),
        header: line,
        section: m[5] ?? "",
      };
      out.hunks.push(cur);
    } else if (cur) cur.raw.push(line);
    else {
      if (line.startsWith("Binary files ") || line.startsWith("GIT binary patch")) out.binary = true;
      out.fileHeader.push(line);
    }
  }
  return out;
}

export const LINE_CAP = 2000;
export const TEXT_CAP = 2000;

/** The lines of a hunk with their numbers on both sides. Lines past `room` are left out (`cut` says so). */
export function hunkLines(h: RawHunk, room: number): { lines: import("./protocol").GitHunk["lines"]; cut: boolean } {
  const lines: import("./protocol").GitHunk["lines"] = [];
  let o = h.oldStart;
  let n = h.newStart;
  for (const l of h.raw.slice(1)) {
    if (lines.length >= room) return { lines, cut: true };
    const text = l.slice(1);
    const t = text.length > TEXT_CAP ? text.slice(0, TEXT_CAP) + "…" : text;
    const c = l[0];
    if (c === "+") lines.push({ kind: "add", old: null, new: n++, text: t });
    else if (c === "-") lines.push({ kind: "del", old: o++, new: null, text: t });
    else if (c === "\\") lines.push({ kind: "noeol", old: null, new: null, text: t });
    else lines.push({ kind: "context", old: o++, new: n++, text: c === " " ? t : l.length > TEXT_CAP ? l.slice(0, TEXT_CAP) + "…" : l });
  }
  return { lines, cut: false };
}

/** The 12 hex characters of the sha1 of a diff's raw text: what a hunk request must send back. */
export function diffHashOf(raw: string): string {
  return createHash("sha1").update(raw).digest("hex").slice(0, 12);
}

// ---- the words of the errors ----------------------------------------------------

export const firstLine = (s: string) => (s.split("\n").map((l) => l.trim()).find((l) => l !== "") ?? "").replace(/\s+/g, " ");

export interface ErrorContext {
  upstream?: string | null;
  remote?: string | null;
  branch?: string | null;
}

/** The sentence for a git command that failed, from its stderr (the table of part 3b). `command` is the git sub-command. */
export function explainFailure(command: string, r: { code: number; stdout: string; stderr: string }, ctx: ErrorContext = {}): string {
  const text = `${r.stderr}\n${r.stdout}`;
  const line = firstLine(r.stderr) || firstLine(r.stdout);
  if (/not a git repository/i.test(text)) return NO_REPOSITORY;
  if (/Please tell me who you are|empty ident|unable to auto-detect email|Author identity unknown/i.test(text)) {
    return "git does not know who you are. Set user.name and user.email (git config --global ...), then commit again.";
  }
  if (/index\.lock/.test(text)) return "git is busy in this folder (another git command is running). Try again.";
  if (command === "push" && /non-fast-forward|\[rejected\]|fetch first|\[remote rejected\]/.test(text)) {
    const said = (text.split("\n").map((l) => l.trim()).find((l) => /rejected/.test(l)) ?? line).replace(/\s+/g, " ");
    return `push rejected: ${ctx.upstream ?? "the remote branch"} has commits you do not have. Pull first (Metal never forces a push). git said: ${said}`;
  }
  if (/Not possible to fast-forward|diverging/i.test(text)) {
    return `cannot fast-forward: ${ctx.branch ?? "the branch"} and ${ctx.upstream ?? "its upstream"} have both moved. Merge or rebase in a terminal; Metal only fast-forwards.`;
  }
  if (command === "switch" && /would be overwritten by checkout|Your local changes/.test(text)) {
    const files = text
      .split("\n")
      .filter((l) => /^\s+\S/.test(l) && !/^\s*(Please|Aborting|error:|hint:)/.test(l))
      .map((l) => l.trim());
    return `Switching would overwrite your uncommitted changes in: ${files.length ? files.join(", ") : "some files"}. Commit or discard them first.`;
  }
  if (/has no upstream branch|no upstream/i.test(text)) {
    return `${ctx.branch ?? "The branch"} has no upstream and there is more than one remote. Set one with: git push -u <remote> ${ctx.branch ?? "<branch>"}`;
  }
  if (/Could not resolve host|unable to access|Connection timed out|Permission denied \(publickey\)|Could not read from remote|Connection refused/i.test(text)) {
    return `Could not reach ${ctx.remote ?? "the remote"}: ${line}`;
  }
  return `git ${command} failed: ${line || `exit ${r.code}`}`;
}
