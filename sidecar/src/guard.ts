// Guardrails: limits, concurrency slots, usage pauses and the fan-out check.
// Pure decision logic with no SDK imports; the orchestrator calls it and does the side effects.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { configRoot } from "./env";
import type { AgentStatus, LimitKey, LimitLayers, Limits, PartialLimits, UsageWindow } from "./protocol";

export type { Limits };

export const DEFAULT_LIMITS: Limits = {
  maxDepth: 4,
  maxConcurrent: 3,
  maxConcurrentByAccount: {},
  fanOutApproval: 4,
  pauseAtPercent: 85,
  asksPerPair: 5,
  askTimeoutMinutes: 10,
  maxWaitMinutes: 120,
  noteBudgetChars: 6000,
  noteUnreadRuns: 20,
  cleanupUnreadDays: 14,
  trashDays: 30,
};

// ---- loading limits ---------------------------------------------------------

const INT_KEYS = {
  max_depth: "maxDepth",
  max_concurrent: "maxConcurrent",
  fan_out_approval: "fanOutApproval",
  asks_per_pair: "asksPerPair",
  ask_timeout_minutes: "askTimeoutMinutes",
  max_wait_minutes: "maxWaitMinutes",
  note_budget_chars: "noteBudgetChars",
  note_unread_runs: "noteUnreadRuns",
  cleanup_unread_days: "cleanupUnreadDays",
  trash_days: "trashDays",
} as const;

/** Reads one `[limits]` table. Throws an error naming the file and the key for a bad value. */
export function parseLimitsTable(raw: unknown, file: string): Partial<Limits> {
  const out: Partial<Limits> = {};
  if (raw === undefined) return out;
  const fail = (key: string, why: string, got: unknown): never => {
    throw new Error(`${file}: [limits] ${key} ${why} (got ${JSON.stringify(got)})`);
  };
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) throw new Error(`${file}: [limits] must be a table`);
  for (const [key, value] of Object.entries(raw as Record<string, unknown>)) {
    if (key in INT_KEYS) {
      if (typeof value !== "number" || !Number.isInteger(value) || value <= 0) fail(key, "must be a whole number greater than 0", value);
      out[INT_KEYS[key as keyof typeof INT_KEYS]] = value as number;
    } else if (key === "pause_at_percent") {
      if (typeof value !== "number" || !Number.isFinite(value) || value <= 0) fail(key, "must be a number greater than 0", value);
      out.pauseAtPercent = value as number;
    } else if (key === "max_concurrent_by_account") {
      if (typeof value !== "object" || value === null || Array.isArray(value)) fail(key, "must be a table of account = count", value);
      const map: Record<string, number> = {};
      for (const [account, n] of Object.entries(value as Record<string, unknown>)) {
        if (typeof n !== "number" || !Number.isInteger(n) || n <= 0) fail(`max_concurrent_by_account.${account}`, "must be a whole number greater than 0", n);
        map[account] = n as number;
      }
      out.maxConcurrentByAccount = map;
    } else {
      throw new Error(`${file}: [limits] unknown key "${key}"`);
    }
  }
  return out;
}

/** Later layers win key by key; the per-account table is merged account by account. */
export function mergeLimits(base: Limits, ...layers: Partial<Limits>[]): Limits {
  const out: Limits = { ...base, maxConcurrentByAccount: { ...base.maxConcurrentByAccount } };
  for (const layer of layers) {
    const { maxConcurrentByAccount, ...rest } = layer;
    Object.assign(out, rest);
    if (maxConcurrentByAccount) Object.assign(out.maxConcurrentByAccount, maxConcurrentByAccount);
  }
  return out;
}

export function readLimitsFile(file: string): PartialLimits {
  if (!existsSync(file)) return {};
  let parsed: { limits?: unknown };
  try {
    parsed = Bun.TOML.parse(readFileSync(file, "utf8")) as { limits?: unknown };
  } catch (e) {
    throw new Error(`${file}: ${(e as Error).message}`);
  }
  return parseLimitsTable(parsed.limits, file);
}

export function globalLimitsFile(root = configRoot()): string {
  return join(root, "settings.toml");
}

export function projectLimitsFile(projectDir: string): string {
  return join(projectDir, ".metal", "project.toml");
}

/** What each file sets, nothing merged. `projectDir` is null while no project is open. */
export function loadLimitLayers(projectDir: string | null, root = configRoot()): LimitLayers {
  return {
    global: readLimitsFile(globalLimitsFile(root)),
    project: projectDir ? readLimitsFile(projectLimitsFile(projectDir)) : {},
  };
}

/** Defaults, then ~/.config/metal/settings.toml, then <project>/.metal/project.toml. */
export function loadLimits(projectDir: string, root = configRoot()): Limits {
  const layers = loadLimitLayers(projectDir, root);
  return mergeLimits(DEFAULT_LIMITS, layers.global, layers.project);
}

// ---- editing limits ---------------------------------------------------------

const SCALAR_KEYS: [toml: string, key: Exclude<LimitKey, "maxConcurrentByAccount">][] = [
  ["max_depth", "maxDepth"],
  ["max_concurrent", "maxConcurrent"],
  ["fan_out_approval", "fanOutApproval"],
  ["pause_at_percent", "pauseAtPercent"],
  ["asks_per_pair", "asksPerPair"],
  ["ask_timeout_minutes", "askTimeoutMinutes"],
  ["max_wait_minutes", "maxWaitMinutes"],
  ["note_budget_chars", "noteBudgetChars"],
  ["note_unread_runs", "noteUnreadRuns"],
  ["cleanup_unread_days", "cleanupUnreadDays"],
  ["trash_days", "trashDays"],
];

/** Smallest value a key accepts, when it is more than 1. */
const LIMIT_MIN: Partial<Record<LimitKey, number>> = { noteBudgetChars: 1000 };

/**
 * Sets (value) or removes (null) one key in a layer and returns the new layer. Throws an error
 * written for the user when the request is not valid.
 */
export function applyLimit(layer: PartialLimits, key: LimitKey, account: string | null, value: number | null): PartialLimits {
  if (key === "maxConcurrentByAccount") {
    if (!account) throw new Error("maxConcurrentByAccount needs an account");
  } else if (account !== null) {
    throw new Error(`${key} is not set per account; account must be null`);
  }
  if (value !== null) {
    if (key === "pauseAtPercent") {
      if (!Number.isFinite(value) || value <= 0 || value > 100) throw new Error("pauseAtPercent must be a number greater than 0 and at most 100");
    } else if (!Number.isSafeInteger(value) || value <= 0) {
      throw new Error(`${key} must be a whole number greater than 0`);
    } else if (value < (LIMIT_MIN[key] ?? 1)) {
      throw new Error(`${key} must be at least ${LIMIT_MIN[key]}`);
    }
  }
  const out: PartialLimits = { ...layer };
  if (key === "maxConcurrentByAccount") {
    const map = { ...layer.maxConcurrentByAccount };
    if (value === null) delete map[account!];
    else map[account!] = value;
    if (Object.keys(map).length > 0) out.maxConcurrentByAccount = map;
    else delete out.maxConcurrentByAccount;
  } else if (value === null) {
    delete out[key];
  } else {
    out[key] = value;
  }
  return out;
}

/** A key as TOML writes it: bare when it can be, otherwise quoted. */
function tomlKey(name: string): string {
  return /^[A-Za-z0-9_-]+$/.test(name) ? name : JSON.stringify(name);
}

/** The `[limits]` sections for a layer; empty text for an empty layer. */
export function limitsToml(layer: PartialLimits): string {
  const sections: string[] = [];
  const scalars = SCALAR_KEYS.filter(([, key]) => layer[key] !== undefined).map(([toml, key]) => `${toml} = ${layer[key]}`);
  if (scalars.length > 0) sections.push(`[limits]\n${scalars.join("\n")}\n`);
  const accounts = Object.entries(layer.maxConcurrentByAccount ?? {});
  if (accounts.length > 0) sections.push(`[limits.max_concurrent_by_account]\n${accounts.map(([a, n]) => `${tomlKey(a)} = ${n}`).join("\n")}\n`);
  return sections.join("\n");
}

const LIMITS_HEADER = /^\s*\[limits(\]|\.)/;
const ANY_HEADER = /^\s*\[/;

/**
 * Replaces the `[limits]` sections of a settings file with ones for `layer`, keeping every other
 * line. A `[limits...]` section runs up to the next header that is not a `[limits...]` one.
 */
export function rewriteLimitsToml(text: string, layer: PartialLimits): string {
  const lines = text.split("\n");
  const kept: string[] = [];
  let inLimits = false;
  let removed = false;
  for (const line of lines) {
    if (ANY_HEADER.test(line)) inLimits = LIMITS_HEADER.test(line);
    if (inLimits) removed = true;
    else kept.push(line);
  }
  const add = limitsToml(layer);
  if (!removed && !add) return text;
  let rest = kept.join("\n").trimEnd();
  if (rest) rest += "\n";
  return add ? (rest ? `${rest}\n${add}` : add) : rest;
}

/** Writes a layer into a settings file, keeping its other content. Creates the file and its folder. */
export function writeLimitsLayer(file: string, layer: PartialLimits) {
  const before = existsSync(file) ? readFileSync(file, "utf8") : "";
  const after = rewriteLimitsToml(before, layer);
  if (after === before) return;
  try {
    parseLimitsTable((Bun.TOML.parse(after) as { limits?: unknown }).limits, file);
  } catch (e) {
    throw new Error(`could not rewrite ${file}: ${(e as Error).message}`);
  }
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, after);
}

const ACCOUNT_LINE = /^\s*account\s*=/;

/**
 * Sets the top-level `account = "<name>"` line of a project file: an existing one is replaced, else the
 * line goes in before the first table header (or at the end when there is none). Every other line is kept.
 */
export function setAccountToml(text: string, account: string): string {
  const line = `account = ${JSON.stringify(account)}`;
  const lines = text.split("\n");
  const header = lines.findIndex((l) => ANY_HEADER.test(l));
  const top = header < 0 ? lines.length : header;
  for (let i = 0; i < top; i++) {
    if (ACCOUNT_LINE.test(lines[i]!)) {
      lines[i] = line;
      return lines.join("\n");
    }
  }
  if (header >= 0) return [...lines.slice(0, header), line, "", ...lines.slice(header)].join("\n");
  if (!text.trim()) return `${line}\n`;
  return `${text.endsWith("\n") ? text : `${text}\n`}${line}\n`;
}

/**
 * Writes the project's default account into a project file, keeping its other content. Creates the file and
 * its folder. The result is parsed again first: the account must read back and `[limits]` must be unchanged.
 */
export function writeProjectAccount(file: string, account: string) {
  const before = existsSync(file) ? readFileSync(file, "utf8") : "";
  const after = setAccountToml(before, account);
  if (after === before) return;
  try {
    const was = Bun.TOML.parse(before) as { account?: unknown; limits?: unknown };
    const now = Bun.TOML.parse(after) as { account?: unknown; limits?: unknown };
    if (now.account !== account) throw new Error("the account line did not read back");
    if (JSON.stringify(now.limits ?? null) !== JSON.stringify(was.limits ?? null)) throw new Error("[limits] would change");
  } catch (e) {
    throw new Error(`could not rewrite ${file}: ${(e as Error).message}`);
  }
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, after);
}

// ---- concurrency slots ------------------------------------------------------

export interface SlotAgent {
  account: string;
  open: boolean;
  status: AgentStatus;
}

const SLOT_STATUSES: readonly AgentStatus[] = ["starting", "running", "needs_approval"];

/**
 * An agent holds a slot while it is open and working. A spawner that waits for its children is idle, so it holds none
 * and a deep tree cannot deadlock at the cap; an idle agent that has input and waits for a slot (a queued wake) holds none either,
 * so the agents that run always finish and free one.
 */
export function holdsSlot(a: SlotAgent): boolean {
  return a.open && SLOT_STATUSES.includes(a.status);
}

export function countActive(agents: Iterable<SlotAgent>, account: string): number {
  let n = 0;
  for (const a of agents) if (a.account === account && holdsSlot(a)) n += 1;
  return n;
}

export function capFor(limits: Limits, account: string): number {
  return limits.maxConcurrentByAccount[account] ?? limits.maxConcurrent;
}

/**
 * Which queued items may start now. First in, first out per account; accounts are independent. Wake entries (an idle agent that
 * has input and waits for a slot) go before new starts on the same account: an agent that already has a context and a parent
 * waiting for it finishes before another begins. The cap holds for wakes too (see `AgentSession.tryWake`), so the count never
 * exceeds it except for the Master, which is counted and never gated. An account's pause keeps back starts, not wakes: a pause
 * stops new work, and a wake continues work that was already going.
 */
export function pickStartable<T extends { account: string; wake?: boolean }>(
  queue: readonly T[],
  ctx: { limits: Limits; active: (account: string) => number; paused: (account: string) => boolean },
): T[] {
  const picked: T[] = [];
  const taken = new Map<string, number>();
  const full = new Set<string>();
  const ordered = [...queue.filter((i) => i.wake), ...queue.filter((i) => !i.wake)];
  for (const item of ordered) {
    const acc = item.account;
    if (full.has(acc)) continue;
    const used = ctx.active(acc) + (taken.get(acc) ?? 0);
    if ((ctx.paused(acc) && !item.wake) || used >= capFor(ctx.limits, acc)) {
      full.add(acc); // later items of this account wait behind this one
      continue;
    }
    taken.set(acc, (taken.get(acc) ?? 0) + 1);
    picked.push(item);
  }
  return picked;
}

/** The `now` line of a queued agent. */
export function waitNote(account: string, active: number, cap: number, pause: { reason: string } | null): string {
  return pause ? `waits: ${account} is paused (${pause.reason})` : `waits for a slot: ${account} ${active} of ${cap} running`;
}

// ---- fan-out approval -------------------------------------------------------

/**
 * Whether a spawn needs the user's approval first: starting one more would give the spawner
 * `fanOutApproval` or more open agents, unless its role was approved for the rest of the run.
 */
export function needsFanOutApproval(openChildren: number, limits: Limits, role: string, alwaysRoles: ReadonlySet<string>): boolean {
  return !alwaysRoles.has(role) && openChildren + 1 >= limits.fanOutApproval;
}

export function fanOutReason(spawnerName: string, openChildren: number, limits: Limits): string {
  const n = openChildren;
  return `${spawnerName} already has ${n} open agent${n === 1 ? "" : "s"}. Starting another needs your approval (fan-out limit ${limits.fanOutApproval}).`;
}

// ---- pauses -----------------------------------------------------------------

export interface PauseInfo {
  /** "threshold": usage reached pauseAtPercent. "rejected": the account refused a request. */
  kind: "threshold" | "rejected";
  reason: string;
  /** Epoch ms; null when unknown. */
  resumesAtMs: number | null;
  /** The window that crossed the threshold or refused the request: `session`, `weekly_all`, or the SDK's own name. */
  window: string;
}

export type PauseChange = "paused" | "resumed" | null;

const OVERRIDE_UNKNOWN_MS = 60 * 60_000;

function windowName(kind: string): string {
  return kind === "session" ? "session" : kind === "weekly_all" ? "weekly" : kind;
}

/** Pause state per account. Takes the clock as a function so tests control time. */
export class PauseTracker {
  private paused = new Map<string, PauseInfo>();
  /** A manual resume: the threshold does not pause the account again until this time (epoch ms). */
  private overrides = new Map<string, number>();

  constructor(private now: () => number = Date.now) {}

  get(account: string): PauseInfo | null {
    return this.paused.get(account) ?? null;
  }

  isPaused(account: string): boolean {
    return this.paused.has(account);
  }

  /** A usage update. Pauses at the threshold, and lifts a threshold pause once usage is below it. */
  usage(account: string, windows: readonly UsageWindow[], pauseAtPercent: number): PauseChange {
    const current = this.paused.get(account);
    if (current?.kind === "rejected") return null; // only the reset time or the user lifts this one
    const until = this.overrides.get(account);
    if (until !== undefined && this.now() >= until) this.overrides.delete(account);
    const over = windows.filter((w) => w.percent >= pauseAtPercent).sort((a, b) => b.percent - a.percent)[0];
    if (!over) {
      if (current) {
        this.paused.delete(account);
        return "resumed";
      }
      return null;
    }
    if (current) return null;
    if (this.overrides.has(account)) return null;
    const at = over.resetsAt ? Date.parse(over.resetsAt) : NaN;
    this.paused.set(account, {
      kind: "threshold",
      reason: `usage is at ${over.percent}% of the ${windowName(over.kind)} window (pause threshold ${pauseAtPercent}%)`,
      resumesAtMs: Number.isNaN(at) ? null : at,
      window: over.kind,
    });
    return "paused";
  }

  /** A rate_limit_event with status "rejected". `resetsAt` is in epoch seconds. */
  rejected(account: string, info: { resetsAt?: number; rateLimitType?: string }): PauseChange {
    const resumesAtMs = typeof info.resetsAt === "number" ? info.resetsAt * 1000 : null;
    const reason = `usage limit reached (${info.rateLimitType ?? "unknown"} window)`;
    const current = this.paused.get(account);
    if (current?.kind === "rejected" && current.reason === reason && current.resumesAtMs === resumesAtMs) return null;
    const window = info.rateLimitType === "five_hour" ? "session" : info.rateLimitType === "seven_day" ? "weekly_all" : (info.rateLimitType ?? "unknown");
    this.paused.set(account, { kind: "rejected", reason, resumesAtMs, window });
    this.overrides.delete(account);
    return "paused";
  }

  /**
   * Lifts a pause. A manual resume also keeps the threshold from pausing the account again until
   * the pause's reset time, or for an hour when that is unknown. Throws when not paused.
   */
  resume(account: string, manual: boolean): PauseInfo {
    const current = this.paused.get(account);
    if (!current) throw new Error(`account "${account}" is not paused`);
    this.paused.delete(account);
    if (manual) this.overrides.set(account, current.resumesAtMs ?? this.now() + OVERRIDE_UNKNOWN_MS);
    return current;
  }
}
