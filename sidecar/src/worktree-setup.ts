// The per-project worktree setup command: `[worktree] setup = "<shell command>"` in `.metal/project.toml`. It runs in every new
// (and every restored) worktree, but only when the user approved exactly this command for this project. The approval is a hash of
// the project path and the command, kept in the user's config folder, never in the project.
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { configRoot } from "./env";
import { git } from "./worktree";

/** The command may run this long. */
export const SETUP_TIMEOUT_MS = 10 * 60_000;
/** How much of the end of its output is kept. */
export const SETUP_OUTPUT_BYTES = 4096;
/** Time given to the last output after the command ended or was killed (a background child may hold the pipes open). */
const OUTPUT_GRACE_MS = 1000;

export interface SetupResult {
  branch: string;
  agent: string;
  ok: boolean;
  timedOut: boolean;
  /** Null when the command was killed. */
  exitCode: number | null;
  /** The last ~4 kB of what it printed (standard output and error). */
  output: string;
  /** How long it ran, in seconds. */
  seconds: number;
  /** Local time when it ended. */
  at: string;
}

/** The setup command of the project, or null when there is none (or the file cannot be read). Read again on every call: the user edits the file by hand. */
export function readSetupCommand(project: string): string | null {
  const file = join(project, ".metal", "project.toml");
  if (!existsSync(file)) return null;
  try {
    const parsed = Bun.TOML.parse(readFileSync(file, "utf8")) as { worktree?: { setup?: unknown } };
    const cmd = parsed.worktree?.setup;
    return typeof cmd === "string" && cmd.trim() !== "" ? cmd : null;
  } catch {
    return null;
  }
}

function approvalFile(root: string): string {
  return join(root, "worktree-setup.json");
}

/** What is stored for one approval: a hash of the project path and the command, so the command itself never sits in the file. */
export function approvalHash(project: string, command: string): string {
  return createHash("sha256").update(`${resolve(project)}\n${command}`).digest("hex");
}

function readApprovals(root: string): string[] {
  try {
    const parsed = JSON.parse(readFileSync(approvalFile(root), "utf8")) as { approved?: unknown };
    return Array.isArray(parsed.approved) ? parsed.approved.filter((h): h is string => typeof h === "string") : [];
  } catch {
    return [];
  }
}

export function isApproved(project: string, command: string, root = configRoot()): boolean {
  return readApprovals(root).includes(approvalHash(project, command));
}

export function approve(project: string, command: string, root = configRoot()) {
  const hash = approvalHash(project, command);
  const have = readApprovals(root);
  if (have.includes(hash)) return;
  const file = approvalFile(root);
  mkdirSync(dirname(file), { recursive: true });
  const tmp = `${file}.${process.pid}.tmp`;
  writeFileSync(tmp, `${JSON.stringify({ approved: [...have, hash] }, null, 2)}\n`);
  renameSync(tmp, file);
}

/** The top-level untracked entries of a worktree (a folder as `dir/`), as `git status --untracked-files=normal` shows them. */
export async function untrackedTop(cwd: string): Promise<Set<string>> {
  const r = await git(cwd, ["--no-optional-locks", "status", "--porcelain", "-z", "--untracked-files=normal"]);
  const out = new Set<string>();
  if (r.code !== 0) return out;
  for (const entry of r.stdout.split("\0")) if (entry.startsWith("?? ")) out.add(entry.slice(3));
  return out;
}

interface Ran {
  ok: boolean;
  timedOut: boolean;
  exitCode: number | null;
  output: string;
  seconds: number;
}

/** Runs `sh -c command` in `worktree`. Never throws; a command that cannot start is a failure with its message as output. */
export async function runSetupCommand(o: { command: string; project: string; worktree: string; timeoutMs?: number }): Promise<Ran> {
  const started = Date.now();
  const limit = o.timeoutMs ?? SETUP_TIMEOUT_MS;
  let tail = "";
  const keep = (text: string) => {
    tail = (tail + text).slice(-SETUP_OUTPUT_BYTES * 2);
  };
  let proc: ReturnType<typeof Bun.spawn>;
  try {
    proc = Bun.spawn(["sh", "-c", o.command], {
      cwd: o.worktree,
      env: { ...process.env, METAL_PROJECT_DIR: o.project, METAL_WORKTREE_DIR: o.worktree },
      stdout: "pipe",
      stderr: "pipe",
      stdin: "ignore",
    });
  } catch (e) {
    return { ok: false, timedOut: false, exitCode: null, output: (e as Error).message, seconds: 0 };
  }
  const decoder = new TextDecoder();
  const pump = async (stream: ReadableStream<Uint8Array> | number | undefined) => {
    if (!stream || typeof stream === "number") return;
    try {
      for await (const chunk of stream) keep(decoder.decode(chunk, { stream: true }));
    } catch {
      // the stream was closed under us
    }
  };
  const pumps = Promise.all([pump(proc.stdout as ReadableStream<Uint8Array>), pump(proc.stderr as ReadableStream<Uint8Array>)]);
  let timedOut = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<"timeout">((resolveTimeout) => {
    timer = setTimeout(() => resolveTimeout("timeout"), limit);
  });
  const outcome = await Promise.race([proc.exited, timeout]);
  clearTimeout(timer);
  let exitCode: number | null = null;
  if (outcome === "timeout") {
    timedOut = true;
    try {
      Bun.spawnSync(["pkill", "-KILL", "-P", String(proc.pid)]); // what the shell started
    } catch {
      // no pkill: the shell itself is killed below
    }
    proc.kill("SIGKILL");
  } else exitCode = outcome;
  let grace: ReturnType<typeof setTimeout> | undefined;
  await Promise.race([pumps, new Promise<void>((r) => (grace = setTimeout(r, OUTPUT_GRACE_MS)))]);
  clearTimeout(grace);
  const output = tail.length > SETUP_OUTPUT_BYTES ? tail.slice(-SETUP_OUTPUT_BYTES) : tail;
  return { ok: !timedOut && exitCode === 0, timedOut, exitCode, output: output.trim(), seconds: Math.round((Date.now() - started) / 100) / 10 };
}

const LAST_LINES = 12;

function lastLines(output: string): string {
  const lines = output.split("\n").filter((l) => l.trim() !== "");
  return lines.slice(-LAST_LINES).join("\n");
}

function clip(text: string, n: number): string {
  const one = text.replace(/\s+/g, " ").trim();
  return one.length > n ? `${one.slice(0, n - 1)}…` : one;
}

/** The one line (plus the last output lines of a failure) the agent whose worktree it is gets in its start or reopen message. */
export function setupLine(command: string, what: "approved-missing" | SetupResult): string {
  if (what === "approved-missing") {
    return `Worktree setup was not run: the project's setup command (${clip(command, 100)}) is not approved by the user yet. Install what you need yourself.`;
  }
  const secs = `${what.seconds} s`;
  if (what.ok) return `Worktree setup ran (${clip(command, 100)}, ${secs}): your worktree is ready, do not run it again.`;
  const why = what.timedOut ? `timed out after ${secs}` : `failed with exit ${what.exitCode ?? "?"} after ${secs}`;
  const out = lastLines(what.output);
  return `Worktree setup ${why} (${clip(command, 100)}). It does not block you; fix or skip what it should have done.${out ? ` Last output:\n${out}` : ""}`;
}
