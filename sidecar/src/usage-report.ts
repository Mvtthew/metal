// Reports over the stored usage rows: the Usage screen's report, the CSV export and the price table as the app shows it.
// Rows are read grouped by model and price group (see usage.ts), priced in code and summed, which is exact because cost
// is linear in the token counts. Scope "project" reads the project's state.db; scope "all" reads the global ledger.
import type { Database } from "bun:sqlite";
import { existsSync, statSync, writeFileSync } from "node:fs";
import { basename, dirname, isAbsolute } from "node:path";
import { localTime, type UsageExportParams, type UsagePrices, type UsageReport, type UsageReportParams } from "./protocol";
import { lookupPrice, round4, type PriceBook } from "./prices";
import { bucketStart, tokensAll, totalsOf, type Group } from "./usage";
import type { Ledger } from "./usage-ledger";

interface Source {
  db: Database;
  table: "usage_turns" | "turns";
  /** The project of every row when the table has no `project` column. */
  project: string | null;
}

const esc = (s: string) => s.replace(/'/g, "''");

const SDK_OK = `CASE WHEN sdk_cost_micro IS NOT NULL AND COALESCE(sdk_basis, '') != 'unknown' THEN 1 ELSE 0 END`;
const PM = "COALESCE(canonical_model, model)";

interface Row {
  d: string[];
  group: Group;
  extra: Record<string, any>;
}

export interface ReportDeps {
  db: Database;
  project: string;
  runId: string;
  prices: PriceBook;
  ledger: () => Ledger | null;
  /** Brings the ledger up to date with the project's own rows. */
  syncNow: () => void;
  /** Every run of this project (the ledger only has runs that were copied). */
  localRuns: () => { id: string; startedAt: string; title: string | null }[];
  pauseAtPercent: () => number;
  roleTitle: (role: string) => string | null;
  accountNames: () => string[];
  log: (level: "info" | "warn" | "error", message: string) => void;
}

export class UsageReports {
  constructor(private deps: ReportDeps) {}

  private source(scope: "project" | "all"): { src: Source; ledger: Ledger | null } {
    const ledger = this.deps.ledger();
    if (scope === "all" && ledger) {
      this.deps.syncNow();
      return { src: { db: ledger.db, table: "turns", project: null }, ledger };
    }
    return { src: { db: this.deps.db, table: "usage_turns", project: this.deps.project }, ledger };
  }

  private query(src: Source, p: { from: string; to: string; account: string | null }, dims: string[], agg = "", where = ""): Row[] {
    const proj = src.project === null ? "project" : `'${esc(src.project)}'`;
    const dimSql = dims.map((d, i) => `${d.replace(/\$PROJECT/g, proj)} AS d${i}`);
    const sql = `SELECT ${dimSql.length ? `${dimSql.join(", ")}, ` : ""}${PM} AS pm, ${SDK_OK} AS sdk_ok,
        SUM(input) AS i, SUM(output) AS o, SUM(cache_read) AS cr, SUM(cache_write) AS cw, SUM(cache_write_1h) AS cw1h, SUM(web_search) AS ws,
        COALESCE(SUM(sdk_cost_micro), 0) AS cost, SUM(turn_n) AS turns${agg ? `, ${agg}` : ""}
      FROM ${src.table} WHERE day >= ? AND day <= ?${p.account ? " AND account = ?" : ""}${where}
      GROUP BY ${dims.map((_, i) => `d${i}`).concat(["pm", "sdk_ok"]).join(", ")}`;
    const args: string[] = [p.from, p.to];
    if (p.account) args.push(p.account);
    return (src.db.query(sql).all(...args) as any[]).map((r) => ({
      d: dims.map((_, i) => String(r[`d${i}`] ?? "")),
      group: { pm: r.pm, sdkOk: r.sdk_ok === 1, sdkMicro: r.cost, turns: r.turns, t: { input: r.i, output: r.o, cacheRead: r.cr, cacheWrite: r.cw, cacheWrite1h: r.cw1h, webSearch: r.ws } },
      extra: r,
    }));
  }

  private runInfo(src: Source, ledger: Ledger | null): Map<string, { title: string | null; startedAt: string }> {
    const m = new Map<string, { title: string | null; startedAt: string }>();
    for (const r of this.deps.localRuns()) m.set(`${this.deps.project}\u0000${r.id}`, { title: r.title, startedAt: r.startedAt });
    if (src.project === null && ledger) {
      for (const r of ledger.db.query("SELECT project, run_id, title, started_at FROM runs").all() as any[]) {
        m.set(`${r.project}\u0000${r.run_id}`, { title: r.title, startedAt: r.started_at });
      }
    }
    return m;
  }

  private projects(src: Source, ledger: Ledger | null): { path: string; name: string }[] {
    const paths = new Set<string>([this.deps.project]);
    if (src.project === null && ledger) for (const p of ledger.projects()) paths.add(p);
    return [...paths].sort().map((path) => ({ path, name: basename(path) || path }));
  }

  report(p: UsageReportParams): UsageReport {
    if (p.from > p.to) throw new Error("the range starts after it ends");
    const { src, ledger } = this.source(p.scope);
    const table = this.deps.prices.table();
    const range = { from: p.from, to: p.to, account: p.account };
    const label = (dim: string, key: string): string =>
      dim === "role" ? (this.deps.roleTitle(key) ?? key.charAt(0).toUpperCase() + key.slice(1)) : dim === "project" ? basename(key) || key : dim === "workflow" && key === "none" ? "No workflow" : key;
    const dimSql = (dim: string): string =>
      ({ role: "role", account: "account", model: PM, workflow: "COALESCE(workflow, 'none')", project: "$PROJECT" })[dim] ?? "role";

    const totals = totalsOf(this.query(src, range, []).map((r) => r.group), table);

    // Series: per day and stack key, then folded into buckets.
    const folded = new Map<string, { start: string; key: string; groups: Group[] }>();
    for (const r of this.query(src, range, ["day", dimSql(p.stack)])) {
      const start = bucketStart(r.d[0]!, p.bucket);
      const k = `${start}\u0000${r.d[1]}`;
      const e = folded.get(k) ?? { start, key: r.d[1]!, groups: [] };
      e.groups.push(r.group);
      folded.set(k, e);
    }
    const series = [...folded.values()]
      .sort((a, b) => a.start.localeCompare(b.start) || a.key.localeCompare(b.key))
      .map((e) => ({ start: e.start, key: e.key, ...totalsOf(e.groups, table) }));

    const groupBy = (rows: Row[], key: (r: Row) => string) => {
      const m = new Map<string, Row[]>();
      for (const r of rows) {
        const k = key(r);
        const l = m.get(k);
        if (l) l.push(r);
        else m.set(k, [r]);
      }
      return m;
    };

    const breakdown = [...groupBy(this.query(src, range, [dimSql(p.breakdown)]), (r) => r.d[0]!).entries()]
      .map(([key, rows]) => ({ key, label: label(p.breakdown, key), totals: totalsOf(rows.map((r) => r.group), table) }))
      .sort((a, b) => tokensAll(b.totals) - tokensAll(a.totals) || a.key.localeCompare(b.key))
      .slice(0, 50);

    const runs = this.runInfo(src, ledger);
    const projectName = (path: string) => basename(path) || path;
    const largestRuns = [...groupBy(this.query(src, range, ["$PROJECT", "run_id"]), (r) => `${r.d[0]}\u0000${r.d[1]}`).entries()]
      .map(([k, rows]) => {
        const [project, runId] = k.split("\u0000") as [string, string];
        const info = runs.get(k);
        return {
          project,
          projectName: projectName(project),
          runId,
          number: Number(runId.slice(4)) || 0,
          title: info?.title ?? null,
          startedAt: info ? localTime(new Date(info.startedAt)) : null,
          live: project === this.deps.project && runId === this.deps.runId,
          totals: totalsOf(rows.map((r) => r.group), table),
        };
      })
      .sort((a, b) => tokensAll(b.totals) - tokensAll(a.totals) || b.number - a.number)
      .slice(0, 10);

    const largestAgents = [...groupBy(this.query(src, range, ["$PROJECT", "run_id", "agent_id"], "MAX(agent_name) AS name, MAX(role) AS role"), (r) => r.d.join("\u0000")).entries()]
      .map(([, rows]) => ({
        project: rows[0]!.d[0]!,
        projectName: projectName(rows[0]!.d[0]!),
        runId: rows[0]!.d[1]!,
        agentId: rows[0]!.d[2]!,
        name: String(rows[0]!.extra.name ?? rows[0]!.d[2]),
        role: String(rows[0]!.extra.role ?? ""),
        totals: totalsOf(rows.map((r) => r.group), table),
      }))
      .sort((a, b) => tokensAll(b.totals) - tokensAll(a.totals) || a.agentId.localeCompare(b.agentId))
      .slice(0, 10);

    const accounts = new Set<string>(this.deps.accountNames());
    for (const r of src.db.query(`SELECT DISTINCT account FROM ${src.table}`).all() as { account: string }[]) accounts.add(r.account);

    const { limitSeries, pauses, pauseCount } = this.limits(p, ledger);
    return {
      from: p.from,
      to: p.to,
      bucket: p.bucket,
      scope: p.scope,
      account: p.account,
      totals,
      series,
      limitSeries,
      breakdown,
      largestRuns,
      largestAgents,
      pauses,
      pauseCount,
      projects: this.projects(src, ledger),
      accounts: [...accounts].sort(),
    };
  }

  /** Limit use over time and the pauses of the range. Account-level, so they come from the ledger only. */
  private limits(p: UsageReportParams, ledger: Ledger | null) {
    const out = { limitSeries: [] as UsageReport["limitSeries"], pauses: [] as UsageReport["pauses"], pauseCount: 0 };
    if (!ledger) return out;
    const now = Date.now();
    const since = now - Math.max(1, p.limitHours) * 3_600_000;
    const rows = ledger.db
      .query(`SELECT account, at, percent FROM limit_samples WHERE kind = ? AND at >= ?${p.account ? " AND account = ?" : ""} ORDER BY account, at`)
      .all(...(p.account ? [p.limitKind, since, p.account] : [p.limitKind, since])) as { account: string; at: number; percent: number }[];
    const by = new Map<string, { at: number; percent: number }[]>();
    for (const r of rows) {
      const l = by.get(r.account);
      if (l) l.push(r);
      else by.set(r.account, [r]);
    }
    for (const [account, pts] of by) {
      const keep = pts.length <= 120 ? pts : Array.from({ length: 120 }, (_, i) => pts[Math.round((i * (pts.length - 1)) / 119)]!);
      out.limitSeries.push({ account, window: p.limitKind, pauseAtPercent: this.deps.pauseAtPercent(), points: keep.map((q) => ({ time: localTime(new Date(q.at)), percent: q.percent })) });
    }
    // The range as instants: the first day from its start, the last day to its end, in the local zone of that day.
    const fromMs = Date.parse(`${p.from}T00:00:00`);
    const toMs = Date.parse(`${p.to}T00:00:00`) + 86_400_000;
    let pauses = ledger.db
      .query(
        `SELECT project, account, window, reason, started_at, ended_at FROM limit_pauses WHERE started_at < ? AND (ended_at IS NULL OR ended_at >= ?)${p.account ? " AND account = ?" : ""}${p.scope === "project" ? " AND project = ?" : ""} ORDER BY started_at DESC`,
      )
      .all(...([toMs, fromMs, ...(p.account ? [p.account] : []), ...(p.scope === "project" ? [this.deps.project] : [])] as any[])) as {
      project: string;
      account: string;
      window: string;
      reason: string;
      started_at: number;
      ended_at: number | null;
    }[];
    if (p.scope === "all") pauses = mergePauses(pauses);
    out.pauseCount = pauses.length;
    out.pauses = pauses.slice(0, 50).map((r) => ({
      account: r.account,
      window: r.window,
      startedAt: localTime(new Date(r.started_at)),
      endedAt: r.ended_at === null ? null : localTime(new Date(r.ended_at)),
      reason: r.reason,
    }));
    return out;
  }

  // ---- export -----------------------------------------------------------------

  export(p: UsageExportParams): { path: string; rows: number; bytes: number } {
    if (!isAbsolute(p.path)) throw new Error("the export path must be absolute");
    if (!p.path.toLowerCase().endsWith(".csv")) throw new Error("the export file must end in .csv");
    if (!existsSync(dirname(p.path)) || !statSync(dirname(p.path)).isDirectory()) throw new Error(`the folder ${dirname(p.path)} does not exist`);
    if (existsSync(p.path) && !p.overwrite) throw new Error(`${p.path} exists already`);
    if (p.from > p.to) throw new Error("the range starts after it ends");
    const { src } = this.source(p.scope);
    const table = this.deps.prices.table();
    const range = { from: p.from, to: p.to, account: p.account };
    const money = (g: Group[]) => {
      const t = totalsOf(g, table);
      return { t, cost: t.costUsd === null ? "" : t.costUsd.toFixed(4), priced: t.unpricedTokens === 0 ? "yes" : "no" };
    };
    const lines: string[] = [];
    if (p.granularity === "day") {
      lines.push("date,project,account,role,model,workflow,turns,input_tokens,output_tokens,cache_read_tokens,cache_write_tokens,cost_usd_estimate,priced");
      const m = new Map<string, Row[]>();
      for (const r of this.query(src, range, ["day", "$PROJECT", "account", "role", PM, "COALESCE(workflow, '')"])) {
        const k = r.d.join("\u0000");
        const l = m.get(k);
        if (l) l.push(r);
        else m.set(k, [r]);
      }
      const keys = [...m.keys()].sort((a, b) => {
        const [da, ...ra] = a.split("\u0000");
        const [db, ...rb] = b.split("\u0000");
        return db!.localeCompare(da!) || ra.join().localeCompare(rb.join());
      });
      for (const k of keys) {
        const rows = m.get(k)!;
        const d = rows[0]!.d;
        const { t, cost, priced } = money(rows.map((r) => r.group));
        lines.push(csv([d[0]!, basename(d[1]!) || d[1]!, d[2]!, d[3]!, d[4]!, d[5]!, t.turns, t.input, t.output, t.cacheRead, t.cacheWrite, cost, priced]));
      }
    } else {
      lines.push("time,project,run,agent,role,account,model,workflow,input_tokens,output_tokens,cache_read_tokens,cache_write_tokens,cost_usd_estimate,priced,kind");
      const proj = src.project === null ? "project" : `'${esc(src.project)}'`;
      const rows = src.db
        .query(
          `SELECT ${proj} AS project, run_id, agent_name, role, account, ${PM} AS pm, COALESCE(workflow, '') AS workflow, at, input, output, cache_read, cache_write, cache_write_1h, web_search,
             COALESCE(sdk_cost_micro, 0) AS cost, ${SDK_OK} AS sdk_ok, kind
           FROM ${src.table} WHERE day >= ? AND day <= ?${p.account ? " AND account = ?" : ""} ORDER BY at, ${src.table === "turns" ? "project, src_id" : "id"}`,
        )
        .all(...(p.account ? [p.from, p.to, p.account] : [p.from, p.to])) as any[];
      for (const r of rows) {
        const g: Group = { pm: r.pm, sdkOk: r.sdk_ok === 1, sdkMicro: r.cost, turns: 0, t: { input: r.input, output: r.output, cacheRead: r.cache_read, cacheWrite: r.cache_write, cacheWrite1h: r.cache_write_1h, webSearch: r.web_search } };
        const { cost, priced } = money([g]);
        lines.push(csv([localTime(new Date(r.at)), basename(r.project) || r.project, r.run_id, r.agent_name, r.role, r.account, r.pm, r.workflow, r.input, r.output, r.cache_read, r.cache_write, cost, priced, r.kind]));
      }
    }
    const text = `${lines.join("\n")}\n`;
    writeFileSync(p.path, text);
    return { path: p.path, rows: lines.length - 1, bytes: Buffer.byteLength(text) };
  }

  // ---- prices -----------------------------------------------------------------

  prices(): UsagePrices {
    const book = this.deps.prices;
    const table = book.table(true);
    const { src } = this.source("all");
    const seen = new Map<string, { tokens: number; sdk: number; sdkAny: boolean }>();
    const rows = src.db
      .query(
        `SELECT ${PM} AS pm, ${SDK_OK} AS sdk_ok, SUM(input + output + cache_read + cache_write) AS tokens, COALESCE(SUM(sdk_cost_micro), 0) AS cost FROM ${src.table} GROUP BY pm, sdk_ok`,
      )
      .all() as { pm: string; sdk_ok: number; tokens: number; cost: number }[];
    for (const r of rows) {
      const s = seen.get(r.pm) ?? { tokens: 0, sdk: 0, sdkAny: false };
      s.tokens += r.tokens;
      if (r.sdk_ok === 1) {
        s.sdk += r.cost;
        s.sdkAny = true;
      }
      seen.set(r.pm, s);
    }
    const tokensSeen = new Map<string, number>();
    const unpriced: UsagePrices["unpriced"] = [];
    for (const [pm, s] of seen) {
      const row = lookupPrice(table, pm);
      if (row) tokensSeen.set(row.model, (tokensSeen.get(row.model) ?? 0) + s.tokens);
      else if (s.tokens > 0) unpriced.push({ model: pm, tokens: s.tokens, sdkCostUsd: s.sdkAny ? round4(s.sdk / 1_000_000) : null });
    }
    return {
      files: book.files().map((f) => ({ layer: f.layer, path: f.path, exists: f.exists })),
      models: [...table.models.values()].map((r) => ({
        model: r.model,
        input: r.input,
        output: r.output,
        cacheRead: r.cacheRead,
        cacheWrite5m: r.cacheWrite5m,
        cacheWrite1h: r.cacheWrite1h,
        layer: r.layer,
        tokensSeen: tokensSeen.get(r.model) ?? 0,
      })),
      aliases: [...table.aliases.entries()].map(([alias, model]) => ({ alias, model })),
      webSearchPer1k: table.webSearchPer1k,
      unpriced: unpriced.sort((a, b) => b.tokens - a.tokens),
    };
  }
}

/** Two windows that watched the same pause record it twice: overlapping pauses of one account and window become one. */
function mergePauses<T extends { account: string; window: string; started_at: number; ended_at: number | null }>(rows: T[]): T[] {
  const out: T[] = [];
  const sorted = [...rows].sort((a, b) => a.started_at - b.started_at);
  for (const r of sorted) {
    const last = [...out].reverse().find((o) => o.account === r.account && o.window === r.window);
    if (last && (last.ended_at === null || last.ended_at >= r.started_at)) {
      last.ended_at = last.ended_at === null || r.ended_at === null ? null : Math.max(last.ended_at, r.ended_at);
      continue;
    }
    out.push({ ...r });
  }
  return out.sort((a, b) => b.started_at - a.started_at);
}

/** One CSV line: a field with a comma, quote or newline is quoted with doubled quotes. */
export function csv(fields: (string | number)[]): string {
  return fields
    .map((f) => {
      const s = String(f);
      return /[",\n\r]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
    })
    .join(",");
}
