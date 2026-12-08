// Usage: tokens per turn, an estimate of their cost, and the live figures the app shows.
//
// Unit of record: the result message of a turn. `modelUsage` of a result is CUMULATIVE for the query() call, so the
// difference to the previous result of the same agent is what a turn used (the cursor is stored, because a resumed
// session starts from its transcript's total). Cost is not stored, only the SDK's own cost per row; it is computed
// when figures are asked for: a price row of the user wins, else the SDK's cost for that model, else unpriced.
import type { Database } from "bun:sqlite";
import { localTime, type Event, type LimitShare, type LinesFigure, type UsageLive, type UsageTotals } from "./protocol";
import { lookupPrice, priceOf, round4, type PriceBook, type PriceTable, type TokenCounts } from "./prices";
import type { Ledger } from "./usage-ledger";

// ---- pure helpers -------------------------------------------------------------

/** The local calendar date of an instant, `YYYY-MM-DD`. */
export function localDay(ms: number): string {
  return localTime(new Date(ms)).slice(0, 10);
}

/** 842, 9.4k, 412k, 1.71M, 48.2M, 1.2B. */
export function tokensShort(n: number): string {
  if (n < 1000) return String(Math.round(n));
  if (n < 10_000) return `${(Math.floor(n / 100) / 10).toFixed(1)}k`;
  if (n < 1_000_000) return `${Math.round(n / 1000)}k`;
  if (n < 10_000_000) return `${(Math.round(n / 10_000) / 100).toFixed(2)}M`;
  if (n < 1_000_000_000) return `${(Math.round(n / 100_000) / 10).toFixed(1)}M`;
  return `${(Math.round(n / 100_000_000) / 10).toFixed(1)}B`;
}

/** 42s, 1m 12s, 1h 05m. */
export function durationShort(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m ${s % 60}s`;
  return `${Math.floor(m / 60)}h ${String(m % 60).padStart(2, "0")}m`;
}

/** The first day of the bucket a date (`YYYY-MM-DD`) falls in: the day, its Monday, or the 1st of its month. */
export function bucketStart(day: string, bucket: "day" | "week" | "month"): string {
  if (bucket === "day") return day;
  const [y, m, d] = day.split("-").map(Number) as [number, number, number];
  if (bucket === "month") return `${String(y).padStart(4, "0")}-${String(m).padStart(2, "0")}-01`;
  const date = new Date(Date.UTC(y, m - 1, d));
  date.setUTCDate(date.getUTCDate() - ((date.getUTCDay() + 6) % 7));
  return date.toISOString().slice(0, 10);
}

/** What one model used, as the SDK reports it cumulatively (`ModelUsage`), with the cost in micro-USD. */
export interface Cum {
  i: number;
  o: number;
  cr: number;
  cw: number;
  cw1h: number;
  ws: number;
  cost: number;
}
const ZERO: Cum = { i: 0, o: 0, cr: 0, cw: 0, cw1h: 0, ws: 0, cost: 0 };
const FIELDS: (keyof Cum)[] = ["i", "o", "cr", "cw", "cw1h", "ws", "cost"];

export function fromModelUsage(u: any): Cum {
  const n = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? Math.max(0, Math.round(v)) : 0);
  return {
    i: n(u?.inputTokens),
    o: n(u?.outputTokens),
    cr: n(u?.cacheReadInputTokens),
    cw: n(u?.cacheCreationInputTokens),
    cw1h: n(u?.cacheCreationEphemeral1hInputTokens),
    ws: n(u?.webSearchRequests),
    cost: typeof u?.costUSD === "number" && Number.isFinite(u.costUSD) ? Math.max(0, Math.round(u.costUSD * 1_000_000)) : 0,
  };
}

/**
 * The delta rule: per model, cur minus prev field by field; when any field went down (a /clear, or a resumed session whose
 * transcript carried no total) the model's cursor counts as zero and the delta is the whole of `cur`. A model that is not in
 * `prev` has zero before it. Models whose delta is all zero are left out.
 */
export function modelDeltas(prev: Record<string, Cum>, cur: Record<string, Cum>): Record<string, Cum> {
  const out: Record<string, Cum> = {};
  for (const [model, c] of Object.entries(cur)) {
    let p = prev[model] ?? ZERO;
    if (FIELDS.some((f) => c[f] < p[f])) p = ZERO;
    const d = { ...ZERO };
    for (const f of FIELDS) d[f] = c[f] - p[f];
    if (FIELDS.some((f) => d[f] !== 0)) out[model] = d;
  }
  return out;
}

// ---- groups and pricing -------------------------------------------------------

/** A sum of rows that are priced the same way: one model, and either all with a usable SDK cost or none. */
export interface Group {
  /** The model a price is looked up for: the canonical name when the SDK gave one. */
  pm: string;
  t: TokenCounts;
  /** Micro-USD the SDK reported for these rows (0 when none). */
  sdkMicro: number;
  /** The SDK's cost may be used: it is there and not a guess (`costBasis` is not "unknown"). */
  sdkOk: boolean;
  turns: number;
}

export function emptyTotals(): UsageTotals {
  return { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, costUsd: 0, unpricedTokens: 0, turns: 0 };
}

export const tokensIn = (t: Pick<UsageTotals, "input" | "cacheRead" | "cacheWrite">) => t.input + t.cacheRead + t.cacheWrite;
export const tokensAll = (t: Pick<UsageTotals, "input" | "output" | "cacheRead" | "cacheWrite">) => t.input + t.output + t.cacheRead + t.cacheWrite;

/** The estimate of one group in USD, and whether it could be priced at all. */
export function costOfGroup(g: Group, table: PriceTable): { cost: number; priced: boolean } {
  const row = lookupPrice(table, g.pm);
  if (row) return { cost: priceOf(row, g.t, table.webSearchPer1k), priced: true };
  if (g.sdkOk) return { cost: g.sdkMicro / 1_000_000, priced: true };
  return { cost: 0, priced: false };
}

/**
 * Totals of groups. `costUsd` is a lower bound when `unpricedTokens` is above 0, and null when every token is unpriced
 * (and there is at least one). Money is rounded to four decimals.
 */
export function totalsOf(groups: Iterable<Group>, table: PriceTable): UsageTotals {
  const t = emptyTotals();
  let cost = 0;
  let pricedTokens = 0;
  for (const g of groups) {
    t.input += g.t.input;
    t.output += g.t.output;
    t.cacheRead += g.t.cacheRead;
    t.cacheWrite += g.t.cacheWrite;
    t.turns += g.turns;
    const all = g.t.input + g.t.output + g.t.cacheRead + g.t.cacheWrite;
    const c = costOfGroup(g, table);
    if (c.priced) {
      cost += c.cost;
      pricedTokens += all;
    } else t.unpricedTokens += all;
  }
  t.costUsd = t.unpricedTokens > 0 && pricedTokens === 0 ? null : round4(cost);
  return t;
}

export function addTokens(a: TokenCounts, b: TokenCounts): TokenCounts {
  return {
    input: a.input + b.input,
    output: a.output + b.output,
    cacheRead: a.cacheRead + b.cacheRead,
    cacheWrite: a.cacheWrite + b.cacheWrite,
    cacheWrite1h: a.cacheWrite1h + b.cacheWrite1h,
    webSearch: a.webSearch + b.webSearch,
  };
}

// ---- the tracker --------------------------------------------------------------

/** What the tracker needs to know about an agent when it records. */
export interface AgentRef {
  id: string;
  name: string;
  role: string;
  account: string;
  /** The workflow run ("w3") the agent was started for; null otherwise. */
  workflowRun: string | null;
  /** The model the agent was asked to use (it may be an alias); the overlay uses it when a message names none. */
  model: string;
}

/** One stored group with the facts that tell whose it is. */
interface Stored extends Group {
  runId: string;
  agentId: string;
  role: string;
  account: string;
  workflowRun: string | null;
}

interface Overlay {
  ref: AgentRef;
  /** Per assistant message id the highest value seen of each field (one API response can arrive as several messages). */
  messages: Map<string, { i: number; o: number; cr: number; cw: number; model: string | null }>;
}

const overlayTotal = (o: { i: number; o: number; cr: number; cw: number }) => o.i + o.o + o.cr + o.cw;

export interface UsageDeps {
  db: Database;
  project: string;
  runId: string;
  runNumber: number;
  prices: PriceBook;
  emit: (event: Event) => void;
  log: (level: "info" | "warn" | "error", message: string) => void;
  ledger: () => Ledger | null;
  /** The name of a workflow run for the `workflow` column; null when unknown. */
  workflowName: (runId: string) => string | null;
  /** The lines of the agents of a workflow run, for `UsageLive.workflows`. */
  workflowLines?: (runId: string) => LinesFigure | null;
  /** The account's `session` window as the app shows it: percent and when it resets (local ISO); null without a reading. */
  sessionUsage?: (account: string) => { percent: number; resetsAt: string | null } | null;
  /** Milliseconds between `usage.updated` events (default 1000). */
  throttleMs?: number;
  /** Milliseconds between ledger syncs (default 5000). */
  syncMs?: number;
  now?: () => number;
}

export class UsageTracker {
  private groups = new Map<string, Stored>();
  private overlays = new Map<string, Overlay>();
  /** epoch minute -> tokens (can be negative before display) for the current run. */
  private minutes = new Map<number, number>();
  private dirtyMinutes = new Set<number>();
  private lastEventJson = "";
  private sentAgents = new Map<string, string>();
  private lastSentAt = -Infinity;
  private pending = false;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private syncTimer: ReturnType<typeof setTimeout> | null = null;
  private needsSync = false;
  private ledgerWarned = 0;
  private shares: { at: number; key: string; map: Map<string, LimitShare> } | null = null;
  private closed = false;

  constructor(private deps: UsageDeps) {
    this.reload();
  }

  private now(): number {
    return (this.deps.now ?? Date.now)();
  }

  /** Rebuilds the in-memory sums from the stored rows (project open). */
  private reload() {
    const rows = this.deps.db
      .query(
        `SELECT run_id, agent_id, role, account, workflow_run, COALESCE(canonical_model, model) AS pm,
           CASE WHEN sdk_cost_micro IS NOT NULL AND COALESCE(sdk_basis, '') != 'unknown' THEN 1 ELSE 0 END AS sdk_ok,
           SUM(input) AS i, SUM(output) AS o, SUM(cache_read) AS cr, SUM(cache_write) AS cw, SUM(cache_write_1h) AS cw1h, SUM(web_search) AS ws,
           COALESCE(SUM(sdk_cost_micro), 0) AS cost, SUM(turn_n) AS turns
         FROM usage_turns GROUP BY run_id, agent_id, role, account, workflow_run, pm, sdk_ok`,
      )
      .all() as any[];
    for (const r of rows) {
      const g: Stored = {
        runId: r.run_id,
        agentId: r.agent_id,
        role: r.role,
        account: r.account,
        workflowRun: r.workflow_run,
        pm: r.pm,
        sdkOk: r.sdk_ok === 1,
        sdkMicro: r.cost,
        t: { input: r.i, output: r.o, cacheRead: r.cr, cacheWrite: r.cw, cacheWrite1h: r.cw1h, webSearch: r.ws },
        turns: r.turns,
      };
      this.groups.set(groupKey(g), g);
    }
    if (rows.length > 0) this.needsSync = true;
    for (const m of this.deps.db.query("SELECT minute, tokens FROM usage_minutes WHERE run_id = ?").all(this.deps.runId) as { minute: number; tokens: number }[]) {
      this.minutes.set(m.minute, m.tokens);
    }
  }

  private warnLedger(e: unknown) {
    const now = this.now();
    if (now - this.ledgerWarned < 60_000) return;
    this.ledgerWarned = now;
    this.deps.log("warn", `usage ledger not written: ${(e as Error).message}`);
  }

  // ---- recording ----------------------------------------------------------------

  /** The number of the next turn of an agent and what it used so far, from the stored cursor. */
  private cursorOf(agentId: string): { turns: number; models: Record<string, Cum> } {
    const r = this.deps.db.query("SELECT turns, models FROM usage_cursor WHERE agent_id = ?").get(agentId) as { turns: number; models: string } | null;
    return r ? { turns: r.turns, models: JSON.parse(r.models) } : { turns: 0, models: {} };
  }

  /**
   * A result message arrived. Records the difference to the agent's previous result and returns what the activity line shows:
   * the number of the turn (counted per agent, across restarts) and the tokens of this turn.
   */
  recordResult(agent: AgentRef, m: any): { turn: number; tokens: number; duplicate: boolean } {
    const db = this.deps.db;
    const at = this.now();
    const uuid: string | null = typeof m?.uuid === "string" ? m.uuid : null;
    const cursor = this.cursorOf(agent.id);
    if (uuid && db.query("SELECT 1 FROM usage_turns WHERE result_uuid = ? LIMIT 1").get(uuid)) {
      this.overlays.delete(agent.id);
      return { turn: cursor.turns, tokens: 0, duplicate: true };
    }
    const hasUsage = m?.modelUsage !== undefined && m.modelUsage !== null && typeof m.modelUsage === "object";
    const cur: Record<string, Cum> = {};
    const meta: Record<string, { canonical: string | null; basis: string | null }> = {};
    if (hasUsage) {
      for (const [model, u] of Object.entries(m.modelUsage as Record<string, any>)) {
        cur[model] = fromModelUsage(u);
        meta[model] = { canonical: typeof u?.canonicalModel === "string" ? u.canonicalModel : null, basis: typeof u?.costBasis === "string" ? u.costBasis : null };
      }
    }
    const deltas = hasUsage ? modelDeltas(cursor.models, cur) : {};
    const turn = cursor.turns + 1;
    const duration = typeof m?.duration_ms === "number" ? Math.round(m.duration_ms) : null;
    const workflow = agent.workflowRun ? this.deps.workflowName(agent.workflowRun) : null;
    let deltaTokens = 0;
    const touched: Stored[] = [];
    const tx = db.transaction(() => {
      let first = true;
      for (const [model, d] of Object.entries(deltas)) {
        const mt = meta[model]!;
        db.query(
          `INSERT INTO usage_turns (result_uuid, run_id, agent_id, agent_name, role, account, workflow, workflow_run, model, canonical_model, at, day,
             input, output, cache_read, cache_write, cache_write_1h, web_search, sdk_cost_micro, sdk_basis, duration_ms, kind, turn_n)
           VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'turn', ?)`,
        ).run(uuid, this.deps.runId, agent.id, agent.name, agent.role, agent.account, workflow, agent.workflowRun, model, mt.canonical, at, localDay(at), d.i, d.o, d.cr, d.cw, d.cw1h, d.ws, d.cost, mt.basis, duration, first ? 1 : 0);
        deltaTokens += d.i + d.o + d.cr + d.cw;
        touched.push(
          this.add(agent, {
            pm: mt.canonical ?? model,
            sdkOk: mt.basis !== "unknown",
            sdkMicro: d.cost,
            t: { input: d.i, output: d.o, cacheRead: d.cr, cacheWrite: d.cw, cacheWrite1h: d.cw1h, webSearch: d.ws },
            turns: first ? 1 : 0,
          }),
        );
        first = false;
      }
      db.query("INSERT OR REPLACE INTO usage_cursor (agent_id, turns, models) VALUES (?, ?, ?)").run(
        agent.id,
        turn,
        JSON.stringify(hasUsage ? cur : cursor.models),
      );
      // The minute series: what the overlay already put in, then the correction, so the sum over minutes equals the sum over turns.
      const overlay = this.overlays.get(agent.id);
      const seen = overlay ? [...overlay.messages.values()].reduce((s, o) => s + overlayTotal(o), 0) : 0;
      this.addMinute(Math.floor(at / 60_000), deltaTokens - seen);
      this.flushMinutes();
    });
    tx();
    this.overlays.delete(agent.id);
    this.changed();
    return { turn, tokens: deltaTokens, duplicate: false };
  }

  private add(agent: AgentRef, g: Omit<Stored, "runId" | "agentId" | "role" | "account" | "workflowRun">): Stored {
    const s: Stored = { ...g, runId: this.deps.runId, agentId: agent.id, role: agent.role, account: agent.account, workflowRun: agent.workflowRun };
    const key = groupKey(s);
    this.shares = null; // a new row changes everybody's share of the limit
    const have = this.groups.get(key);
    if (have) {
      have.t = addTokens(have.t, s.t);
      have.sdkMicro += s.sdkMicro;
      have.turns += s.turns;
      return have;
    }
    this.groups.set(key, s);
    return s;
  }

  private addMinute(minute: number, tokens: number) {
    if (tokens === 0) return;
    this.minutes.set(minute, (this.minutes.get(minute) ?? 0) + tokens);
    this.dirtyMinutes.add(minute);
  }

  private flushMinutes() {
    for (const minute of this.dirtyMinutes) {
      this.deps.db.query("INSERT OR REPLACE INTO usage_minutes (run_id, minute, tokens) VALUES (?, ?, ?)").run(this.deps.runId, minute, this.minutes.get(minute) ?? 0);
    }
    this.dirtyMinutes.clear();
    this.scheduleSync();
  }

  /**
   * An assistant message of the main loop arrived: its `usage` is the overlay of the turn in progress. One API response can arrive
   * as several messages with the same id, so each field keeps its highest value per id.
   */
  seen(agent: AgentRef, messageId: string, usage: any, model: string | null) {
    if (!usage || typeof usage !== "object") return;
    const n = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? Math.max(0, v) : 0);
    const next = { i: n(usage.input_tokens), o: n(usage.output_tokens), cr: n(usage.cache_read_input_tokens), cw: n(usage.cache_creation_input_tokens), model };
    let overlay = this.overlays.get(agent.id);
    if (!overlay) this.overlays.set(agent.id, (overlay = { ref: agent, messages: new Map() }));
    overlay.ref = agent;
    const before = overlay.messages.get(messageId) ?? { i: 0, o: 0, cr: 0, cw: 0, model: null };
    const after = { i: Math.max(before.i, next.i), o: Math.max(before.o, next.o), cr: Math.max(before.cr, next.cr), cw: Math.max(before.cw, next.cw), model: model ?? before.model };
    overlay.messages.set(messageId, after);
    const grew = overlayTotal(after) - overlayTotal(before);
    if (grew > 0) this.addMinute(Math.floor(this.now() / 60_000), grew);
    this.changed();
  }

  /** The agent ended without a result while a turn was in progress: what it had used is written as one `partial` row. */
  flushPartial(agent: AgentRef) {
    const overlay = this.overlays.get(agent.id);
    if (!overlay || overlay.messages.size === 0) {
      this.overlays.delete(agent.id);
      return;
    }
    const sum = { i: 0, o: 0, cr: 0, cw: 0 };
    let model = overlay.ref.model;
    for (const o of overlay.messages.values()) {
      sum.i += o.i;
      sum.o += o.o;
      sum.cr += o.cr;
      sum.cw += o.cw;
      if (o.model) model = o.model;
    }
    this.overlays.delete(agent.id);
    if (overlayTotal(sum) === 0) return;
    const at = this.now();
    const pm = this.deps.prices.resolve(model);
    const workflow = agent.workflowRun ? this.deps.workflowName(agent.workflowRun) : null;
    this.deps.db
      .query(
        `INSERT INTO usage_turns (result_uuid, run_id, agent_id, agent_name, role, account, workflow, workflow_run, model, canonical_model, at, day,
           input, output, cache_read, cache_write, cache_write_1h, web_search, sdk_cost_micro, sdk_basis, duration_ms, kind, turn_n)
         VALUES (NULL, ?, ?, ?, ?, ?, ?, ?, ?, NULL, ?, ?, ?, ?, ?, ?, 0, 0, NULL, NULL, NULL, 'partial', 0)`,
      )
      .run(this.deps.runId, agent.id, agent.name, agent.role, agent.account, workflow, agent.workflowRun, pm, at, localDay(at), sum.i, sum.o, sum.cr, sum.cw);
    this.add(agent, { pm, sdkOk: false, sdkMicro: 0, t: { input: sum.i, output: sum.o, cacheRead: sum.cr, cacheWrite: sum.cw, cacheWrite1h: 0, webSearch: 0 }, turns: 0 });
    this.flushMinutes();
    this.changed();
  }

  // ---- live figures -------------------------------------------------------------

  private table(): PriceTable {
    return this.deps.prices.table();
  }

  private overlayGroups(): Stored[] {
    const out: Stored[] = [];
    for (const [agentId, o] of this.overlays) {
      const sum = { i: 0, o: 0, cr: 0, cw: 0 };
      let model = o.ref.model;
      for (const m of o.messages.values()) {
        sum.i += m.i;
        sum.o += m.o;
        sum.cr += m.cr;
        sum.cw += m.cw;
        if (m.model) model = m.model;
      }
      if (overlayTotal(sum) === 0) continue;
      out.push({
        runId: this.deps.runId,
        agentId,
        role: o.ref.role,
        account: o.ref.account,
        workflowRun: o.ref.workflowRun,
        pm: this.deps.prices.resolve(model),
        sdkOk: false,
        sdkMicro: 0,
        t: { input: sum.i, output: sum.o, cacheRead: sum.cr, cacheWrite: sum.cw, cacheWrite1h: 0, webSearch: 0 },
        turns: 0,
      });
    }
    return out;
  }

  /** The tokens of an agent so far (stored and in progress), all four kinds. */
  tokensOf(agentId: string): number {
    let n = 0;
    for (const g of this.groups.values()) if (g.agentId === agentId) n += g.t.input + g.t.output + g.t.cacheRead + g.t.cacheWrite;
    for (const g of this.overlayGroups()) if (g.agentId === agentId) n += g.t.input + g.t.output + g.t.cacheRead + g.t.cacheWrite;
    return n;
  }

  /**
   * The live figures. `changedOnly`: the `usage.updated` form, with only the agents of the current run whose figures changed
   * since the last event; otherwise (the snapshot) every agent that has a recorded turn, of every run.
   */
  live(changedOnly: boolean): UsageLive {
    const table = this.table();
    const all = [...this.groups.values(), ...this.overlayGroups()];
    const current = all.filter((g) => g.runId === this.deps.runId);
    const byKey = (pick: (g: Stored) => string) => {
      const m = new Map<string, Stored[]>();
      for (const g of current) {
        const k = pick(g);
        const l = m.get(k);
        if (l) l.push(g);
        else m.set(k, [g]);
      }
      return [...m.entries()]
        .map(([key, gs]) => ({ key, totals: totalsOf(gs, table) }))
        .sort((a, b) => tokensAll(b.totals) - tokensAll(a.totals) || a.key.localeCompare(b.key));
    };
    const perAgent = new Map<string, Stored[]>();
    for (const g of all) {
      const l = perAgent.get(g.agentId);
      if (l) l.push(g);
      else perAgent.set(g.agentId, [g]);
    }
    const live = new Set(this.overlays.keys());
    const shares = this.limitShares();
    let agents = [...perAgent.entries()].map(([agentId, gs]) => ({
      agentId,
      totals: totalsOf(gs, table),
      live: live.has(agentId),
      limitShare: shares.get(agentId) ?? null,
      current: gs.some((g) => g.runId === this.deps.runId),
    }));
    if (changedOnly) {
      agents = agents.filter((a) => {
        if (!a.current) return false;
        const j = JSON.stringify(a);
        if (this.sentAgents.get(a.agentId) === j) return false;
        return true;
      });
    }
    const workflowGroups = new Map<string, Stored[]>();
    for (const g of all) {
      if (!g.workflowRun) continue;
      const l = workflowGroups.get(g.workflowRun);
      if (l) l.push(g);
      else workflowGroups.set(g.workflowRun, [g]);
    }
    const workflows = [...workflowGroups.entries()]
      .sort((a, b) => Number(b[0].slice(1)) - Number(a[0].slice(1)))
      .slice(0, 20)
      .map(([runId, gs]) => ({ runId, totals: totalsOf(gs, table), lines: this.deps.workflowLines?.(runId) ?? null }));
    const row = (this.deps.db.query("SELECT started_at FROM runs WHERE id = ?").get(this.deps.runId) as { started_at: string } | null)?.started_at;
    const nowMinute = Math.floor(this.now() / 60_000);
    const perMinute = [...this.minutes.entries()]
      .filter(([minute, tokens]) => minute > nowMinute - 60 && Math.max(0, tokens) > 0)
      .sort((a, b) => a[0] - b[0])
      .map(([minute, tokens]) => ({ minute: localTime(new Date(minute * 60_000)), tokens: Math.max(0, tokens) }));
    return {
      asOf: localTime(new Date(this.now())),
      run: { id: this.deps.runId, number: this.deps.runNumber, startedAt: row ? localTime(new Date(row)) : null, totals: totalsOf(current, table) },
      agents: agents.map(({ current: _c, ...a }) => a),
      byRole: byKey((g) => g.role),
      byModel: byKey((g) => g.pm),
      byAccount: byKey((g) => g.account),
      workflows,
      perMinute,
    };
  }

  /** The `usage` key of the snapshot. */
  snapshot(): UsageLive {
    return this.live(false);
  }

  // ---- limit share --------------------------------------------------------------

  /**
   * The estimated share of an account's 5-hour limit that an agent used: the account's percent times the agent's cost in the
   * window over the cost of every agent of that account (every project, from the ledger). Kept for ten seconds.
   */
  private limitShares(): Map<string, LimitShare> {
    const sessionUsage = this.deps.sessionUsage;
    if (!sessionUsage) return new Map();
    const accounts = new Set<string>();
    for (const g of this.groups.values()) accounts.add(g.account);
    const readings = [...accounts].map((a) => [a, sessionUsage(a)] as const);
    const key = JSON.stringify(readings);
    const now = this.now();
    if (this.shares && this.shares.key === key && now - this.shares.at < 10_000) return this.shares.map;
    const map = new Map<string, LimitShare>();
    try {
      for (const [account, reading] of readings) {
        if (!reading) continue;
        const resets = reading.resetsAt ? Date.parse(reading.resetsAt) : NaN;
        const start = (Number.isNaN(resets) ? now : resets) - 5 * 3_600_000;
        for (const [agentId, percent] of this.shareOf(account, start, reading.percent)) map.set(agentId, { account, window: "session", percent });
      }
    } catch (e) {
      this.warnLedger(e);
    }
    this.shares = { at: now, key, map };
    return map;
  }

  /** Per agent of this project: whole percent of `percent`, in proportion to token cost (tokens when nothing in the window is priced). */
  private shareOf(account: string, start: number, percent: number): Map<string, number> {
    const ledger = this.deps.ledger();
    let rows: { project: string; agent_id: string; pm: string; sdk_ok: number; i: number; o: number; cr: number; cw: number; cw1h: number; ws: number; cost: number }[];
    const cols = `agent_id, COALESCE(canonical_model, model) AS pm,
      CASE WHEN sdk_cost_micro IS NOT NULL AND COALESCE(sdk_basis, '') != 'unknown' THEN 1 ELSE 0 END AS sdk_ok,
      SUM(input) AS i, SUM(output) AS o, SUM(cache_read) AS cr, SUM(cache_write) AS cw, SUM(cache_write_1h) AS cw1h, SUM(web_search) AS ws, COALESCE(SUM(sdk_cost_micro), 0) AS cost`;
    if (ledger) {
      this.syncNow();
      rows = ledger.db.query(`SELECT project, ${cols} FROM turns WHERE account = ? AND at >= ? GROUP BY project, agent_id, pm, sdk_ok`).all(account, start) as any[];
    } else {
      rows = (this.deps.db.query(`SELECT '' AS project, ${cols} FROM usage_turns WHERE account = ? AND at >= ? GROUP BY agent_id, pm, sdk_ok`).all(account, start) as any[]).map((r) => r);
    }
    const mine = ledger ? this.deps.project : "";
    const table = this.table();
    const per = new Map<string, { cost: number; tokens: number }>();
    let cost = 0;
    let tokens = 0;
    for (const r of rows) {
      const g: Group = { pm: r.pm, sdkOk: r.sdk_ok === 1, sdkMicro: r.cost, turns: 0, t: { input: r.i, output: r.o, cacheRead: r.cr, cacheWrite: r.cw, cacheWrite1h: r.cw1h, webSearch: r.ws } };
      const c = costOfGroup(g, table);
      const tk = r.i + r.o + r.cr + r.cw;
      cost += c.cost;
      tokens += tk;
      if (r.project === mine) {
        const p = per.get(r.agent_id) ?? { cost: 0, tokens: 0 };
        p.cost += c.cost;
        p.tokens += tk;
        per.set(r.agent_id, p);
      }
    }
    const out = new Map<string, number>();
    for (const [agentId, p] of per) out.set(agentId, Math.round(cost > 0 ? (percent * p.cost) / cost : tokens > 0 ? (percent * p.tokens) / tokens : 0));
    return out;
  }

  // ---- events and the ledger ----------------------------------------------------

  /** Something changed: a `usage.updated` goes out now when none went in the last second, else once the second is over. */
  changed() {
    if (this.closed) return;
    this.pending = true;
    this.scheduleSync();
    if (this.timer) return;
    const wait = this.lastSentAt + (this.deps.throttleMs ?? 1000) - this.now();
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

  private send() {
    if (!this.pending || this.closed) return;
    this.pending = false;
    const usage = this.live(true);
    const { asOf: _asOf, agents, ...rest } = usage;
    const json = JSON.stringify(rest);
    if (agents.length === 0 && json === this.lastEventJson) return;
    this.lastEventJson = json;
    this.lastSentAt = this.now();
    for (const a of usage.agents) this.sentAgents.set(a.agentId, JSON.stringify({ ...a, current: true }));
    this.deps.emit({ event: "usage.updated", usage });
  }

  /** Something the ledger copies changed (usage, lines, a run title): it is brought up to date within a few seconds. */
  scheduleSync() {
    this.needsSync = true;
    if (this.syncTimer || this.closed) return;
    this.syncTimer = setTimeout(() => {
      this.syncTimer = null;
      this.syncNow();
    }, this.deps.syncMs ?? 5000);
    this.syncTimer.unref?.();
  }

  /** Copies what the ledger lacks. A failure is a warning; the next sync repairs it. */
  syncNow() {
    if (!this.needsSync) return;
    const ledger = this.deps.ledger();
    if (!ledger) return;
    try {
      ledger.sync(this.deps.project, this.deps.db);
      this.needsSync = false;
    } catch (e) {
      this.warnLedger(e);
    }
  }

  /**
   * The user started a new session: the run changes (`rotate` makes the store start it). What is in memory for the old run is
   * written first; the live figures of the new one start at zero and are sent at once, so the app does not keep showing
   * the old run's totals as the live run. The old run's rows and the figures of its agents stay.
   */
  newRun(rotate: () => void) {
    this.flushMinutes();
    rotate();
    this.minutes.clear();
    this.dirtyMinutes.clear();
    this.shares = null;
    this.pending = true;
    this.send();
  }

  /** The project is closing: what is in memory is written and the ledger is brought up to date. */
  close() {
    if (this.closed) return;
    try {
      this.flushMinutes();
    } catch {
      // the store is closed already
    }
    this.syncNow();
    this.closed = true;
    if (this.timer) clearTimeout(this.timer);
    if (this.syncTimer) clearTimeout(this.syncTimer);
    this.timer = this.syncTimer = null;
  }
}

function groupKey(g: Stored): string {
  return [g.runId, g.agentId, g.role, g.account, g.workflowRun ?? "", g.pm, g.sdkOk ? 1 : 0].join("\u0000");
}
