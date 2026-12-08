import { afterEach, beforeEach, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { UsageExportParams, UsagePrices, UsageReport, UsageReportParams } from "../src/protocol";
import { Ledger } from "../src/usage-ledger";
import { csv } from "../src/usage-report";
import { agentRef, makeProject, noon } from "./usage-fakes";

let base: string;
let saved: Record<string, string | undefined>;
const ENV = ["METAL_CONFIG_DIR", "METAL_PRICES_FILE"];

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-report-"));
  saved = Object.fromEntries(ENV.map((k) => [k, process.env[k]]));
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_PRICES_FILE = join(base, "no-prices.toml");
});

afterEach(() => {
  for (const k of ENV) {
    if (saved[k] === undefined) delete process.env[k];
    else process.env[k] = saved[k];
  }
  rmSync(base, { recursive: true, force: true });
});

const DEV = agentRef("a1.2", "Developer #1", "developer", "personal");
const TESTER = agentRef("a1.3", "Tester #1", "tester", "work");

const params = (over: Partial<UsageReportParams> = {}): UsageReportParams =>
  UsageReportParams.parse({ from: "2026-11-18", to: "2026-12-07", bucket: "day", scope: "project", account: null, stack: "account", breakdown: "role", limitKind: "session", limitHours: 12, ...over });

/** Twenty days, 2026-11-18 to 2026-12-07 (a Wednesday to a Monday): a developer on personal and a tester on work every day. */
function twentyDays(ledger: Ledger | null = null, name = "harbor") {
  const p = makeProject(base, name, ledger);
  for (let d = 0; d < 20; d++) {
    p.clock.t = noon(new Date(Date.UTC(2026, 10, 18 + d)).toISOString().slice(0, 10));
    p.turn(DEV, "claude-sonnet-5-5", { i: 1000, o: 500, cr: 4000, cw: 500 }, 0.01);
    p.turn(TESTER, "claude-haiku-5-5", { i: 200, o: 100 }, 0.001);
  }
  return p;
}

test("buckets: day, week from Monday, month; the range is inclusive; empty buckets are left out", () => {
  const p = twentyDays();
  const day = p.reports.report(params());
  UsageReport.parse(day);
  expect(day.totals).toMatchObject({ input: 20 * 1200, output: 20 * 600, cacheRead: 20 * 4000, cacheWrite: 20 * 500, turns: 40, unpricedTokens: 0 });
  expect(day.totals.costUsd).toBe(0.22);
  expect(day.series).toHaveLength(40); // 20 days, two accounts
  expect(day.series[0]).toMatchObject({ start: "2026-11-18", key: "personal", input: 1000, costUsd: 0.01, turns: 1 });
  const week = p.reports.report(params({ bucket: "week" }));
  expect([...new Set(week.series.map((s) => s.start))]).toEqual(["2026-11-16", "2026-11-23", "2026-11-30", "2026-12-07"]);
  expect(week.series.find((s) => s.start === "2026-11-16" && s.key === "personal")).toMatchObject({ turns: 5, input: 5000 });
  expect(week.series.find((s) => s.start === "2026-12-07" && s.key === "personal")).toMatchObject({ turns: 1 });
  const month = p.reports.report(params({ bucket: "month" }));
  expect(month.series.filter((s) => s.key === "work").map((s) => [s.start, s.turns])).toEqual([["2026-11-01", 13], ["2026-12-01", 7]]);
  // Both edges of the range count; a single day is one point per account; a range with no rows is empty, not an error.
  const one = p.reports.report(params({ from: "2026-12-07", to: "2026-12-07" }));
  expect(one.series.map((s) => [s.start, s.key, s.turns])).toEqual([["2026-12-07", "personal", 1], ["2026-12-07", "work", 1]]);
  const none = p.reports.report(params({ from: "2026-01-01", to: "2026-01-31" }));
  expect(none.series).toEqual([]);
  expect(none.totals).toMatchObject({ input: 0, costUsd: 0, turns: 0 });
  expect(() => p.reports.report(params({ from: "2026-12-07", to: "2026-12-01" }))).toThrow("starts after");
  p.store.close();
});

test("stack and breakdown by every dimension, and the account filter", () => {
  const p = twentyDays();
  const byRole = p.reports.report(params({ stack: "role", breakdown: "model" }));
  expect([...new Set(byRole.series.map((s) => s.key))].sort()).toEqual(["developer", "tester"]);
  expect(byRole.breakdown.map((b) => [b.key, b.totals.input])).toEqual([["claude-sonnet-5-5", 20000], ["claude-haiku-5-5", 4000]]);
  const byModel = p.reports.report(params({ stack: "model", breakdown: "role" }));
  expect([...new Set(byModel.series.map((s) => s.key))].sort()).toEqual(["claude-haiku-5-5", "claude-sonnet-5-5"]);
  expect(byModel.breakdown.map((b) => [b.key, b.label])).toEqual([["developer", "Developer"], ["tester", "Tester"]]); // largest first; a role without a title is capitalised
  expect(p.reports.report(params({ breakdown: "account" })).breakdown.map((b) => b.key)).toEqual(["personal", "work"]);
  expect(p.reports.report(params({ breakdown: "workflow" })).breakdown).toMatchObject([{ key: "none", label: "No workflow" }]);
  const byProject = p.reports.report(params({ breakdown: "project" }));
  expect(byProject.breakdown).toMatchObject([{ key: p.dir, label: "harbor" }]);
  const work = p.reports.report(params({ account: "work" }));
  expect(work.totals).toMatchObject({ input: 4000, turns: 20 });
  expect(work.breakdown.map((b) => b.key)).toEqual(["tester"]);
  expect(work.accounts).toEqual(["personal", "work"]);
  p.store.close();
});

test("a workflow run's agents are named by the workflow in the breakdown", () => {
  const p = makeProject(base, "harbor", null);
  p.turn({ ...DEV, workflowRun: "w1" }, "claude-sonnet-5-5", { i: 100 });
  p.turn(TESTER, "claude-haiku-5-5", { i: 10 });
  const r = p.reports.report(params({ breakdown: "workflow", from: "2026-12-07", to: "2026-12-07" }));
  expect(r.breakdown.map((b) => [b.key, b.label, b.totals.input])).toEqual([["feature-build", "feature-build", 100], ["none", "No workflow", 10]]);
  p.store.close();
});

test("largest runs and agents are ordered by tokens, runs carry their title and are marked live", () => {
  const dir = join(base, "harbor");
  const first = makeProject(base, "harbor", null);
  first.turn(DEV, "claude-sonnet-5-5", { i: 5000 });
  first.store.setRunTitleOnce("Cursor pagination\nmore");
  first.tracker.close();
  first.store.close();
  const p = makeProject(base, "harbor", null); // run-2
  expect(p.store.runId).toBe("run-2");
  p.turn(DEV, "claude-sonnet-5-5", { i: 100 });
  p.turn(TESTER, "claude-haiku-5-5", { i: 300 });
  const r = p.reports.report(params({ from: "2026-12-07", to: "2026-12-07" }));
  UsageReport.parse(r);
  expect(r.largestRuns.map((x) => [x.runId, x.number, x.title, x.live, x.totals.input])).toEqual([["run-1", 1, "Cursor pagination", false, 5000], ["run-2", 2, null, true, 400]]);
  expect(r.largestRuns[0]!.startedAt).toMatch(/^\d{4}-\d\d-\d\dT.*[+-]\d\d:\d\d$/);
  expect(r.largestAgents.map((x) => [x.runId, x.agentId, x.name, x.role, x.totals.input])).toEqual([
    ["run-1", "a1.2", "Developer #1", "developer", 5000],
    ["run-2", "a1.3", "Tester #1", "tester", 300],
    ["run-2", "a1.2", "Developer #1", "developer", 100],
  ]);
  expect(r.largestRuns[0]!.project).toBe(dir);
  p.store.close();
});

test("scope all reads the ledger: two projects, the project list, and limit use and pauses", () => {
  const ledger = new Ledger(join(base, "ledger.db"));
  const a = twentyDays(ledger, "harbor");
  const b = makeProject(base, "tidepool", ledger);
  b.clock.t = noon("2026-12-02");
  b.turn(agentRef("a1.1", "Master", "master", "personal"), "claude-opus-5-5", { i: 7000, o: 700 }, 1);
  b.tracker.syncNow();
  const mine = a.reports.report(params({ scope: "project", from: "2026-12-02", to: "2026-12-02" }));
  expect(mine.totals.input).toBe(1200);
  const all = a.reports.report(params({ scope: "all", from: "2026-12-02", to: "2026-12-02", breakdown: "project" }));
  expect(all.totals).toMatchObject({ input: 1200 + 7000, turns: 3 });
  expect(all.breakdown.map((x) => [x.label, x.totals.input])).toEqual([["tidepool", 7000], ["harbor", 1200]]);
  expect(all.projects.map((x) => x.name)).toEqual(["harbor", "tidepool"]);
  expect(all.largestRuns.map((x) => [x.projectName, x.runId])).toEqual([["tidepool", "run-1"], ["harbor", "run-1"]]);
  // Limit samples and pauses live in the ledger only.
  const now = Date.now();
  ledger.recordSample("personal", "session", now - 3_600_000, 30);
  ledger.recordSample("personal", "session", now - 1_800_000, 55);
  ledger.recordSample("personal", "weekly_all", now - 1_800_000, 12);
  ledger.recordSample("work", "session", now - 60_000, 90);
  const lim = a.reports.report(params({ scope: "all" }));
  expect(lim.limitSeries.map((s) => [s.account, s.window, s.pauseAtPercent, s.points.map((p) => p.percent)])).toEqual([["personal", "session", 85, [30, 55]], ["work", "session", 85, [90]]]);
  expect(a.reports.report(params({ limitKind: "weekly_all", account: "personal" })).limitSeries.map((s) => s.points.map((p) => p.percent))).toEqual([[12]]);
  // 60 pauses in the range, one before it, one open; two windows saw the same pause (merged in scope all).
  for (let i = 0; i < 60; i++) {
    const at = Date.parse("2026-12-01T00:00:00") + i * 3_600_000;
    ledger.endPause(ledger.startPause(a.dir, "personal", "session", `pause ${i}`, at, at + 1000), at + 60_000);
  }
  ledger.endPause(ledger.startPause(a.dir, "personal", "session", "too early", Date.parse("2026-10-01T10:00:00"), null), Date.parse("2026-10-01T11:00:00"));
  ledger.startPause(a.dir, "work", "weekly_all", "open one", Date.parse("2026-12-07T08:00:00"), null);
  const twin = Date.parse("2026-12-07T08:00:30");
  ledger.startPause(b.dir, "work", "weekly_all", "open one", twin, null);
  const p1 = a.reports.report(params({ scope: "all", from: "2026-11-30", to: "2026-12-07" }));
  expect(p1.pauseCount).toBe(61);
  expect(p1.pauses).toHaveLength(50);
  expect(p1.pauses[0]).toMatchObject({ account: "work", window: "weekly_all", endedAt: null, reason: "open one" }); // newest first
  expect(p1.pauses.slice(1).map((x) => x.reason)[0]).toBe("pause 59");
  expect(a.reports.report(params({ scope: "project", from: "2026-11-30", to: "2026-12-07", account: "work" })).pauseCount).toBe(1);
  UsageReport.parse(p1);
  a.store.close();
  b.store.close();
  ledger.close();
});

test("limit share: the account's percent in proportion to token cost, across projects; null without a reading", () => {
  const ledger = new Ledger(join(base, "ledger.db"));
  const T = Date.parse("2026-12-07T21:00:00");
  const reading = { percent: 40, resetsAt: new Date(T + 3_600_000).toISOString() };
  const a = makeProject(base, "harbor", ledger, { session: (acc) => (acc === "personal" ? reading : null) });
  const b = makeProject(base, "tidepool", ledger);
  a.clock.t = b.clock.t = T - 3_600_000; // inside the 5-hour window that ends at the reset
  a.turn(DEV, "claude-sonnet-5-5", { i: 100 }, 0.03);
  a.turn({ ...DEV, id: "a1.9", name: "Developer #5" }, "claude-sonnet-5-5", { i: 100 }, 0.01);
  b.turn(agentRef("a1.2", "Developer #1", "developer", "personal"), "claude-sonnet-5-5", { i: 100 }, 0.06); // the same id in another project is another agent
  b.tracker.syncNow();
  // An old turn outside the window does not count.
  a.clock.t = T - 6 * 3_600_000;
  a.turn(agentRef("a1.4", "Developer #3", "developer", "personal"), "claude-sonnet-5-5", { i: 100 }, 5);
  a.tracker.syncNow();
  a.clock.t = T;
  const live = a.tracker.snapshot();
  const share = (id: string) => live.agents.find((x) => x.agentId === id)!.limitShare;
  expect(share("a1.2")).toEqual({ account: "personal", window: "session", percent: 12 }); // 40 x 0.03 / 0.10
  expect(share("a1.9")).toEqual({ account: "personal", window: "session", percent: 4 });
  expect(share("a1.4")).toBeNull(); // no turn in the window
  // The tester's account has no reading: null.
  a.turn(TESTER, "claude-haiku-5-5", { i: 10 }, 0.001);
  expect(a.tracker.snapshot().agents.find((x) => x.agentId === "a1.3")!.limitShare).toBeNull();
  a.store.close();
  b.store.close();
  ledger.close();
});

test("limit share: a turn that arrives right after another is in everybody's share at once", () => {
  const T = Date.parse("2026-12-07T21:00:00");
  const reading = { percent: 50, resetsAt: new Date(T + 3_600_000).toISOString() };
  const a = makeProject(base, "harbor", null, { session: () => reading });
  a.clock.t = T;
  a.turn(DEV, "claude-sonnet-5-5", { i: 100 }, 0.01);
  const first = a.tracker.snapshot().agents.find((x) => x.agentId === "a1.2")!.limitShare;
  expect(first?.percent).toBe(50); // alone in the window
  // Within the ten seconds the figures are kept for, a second agent finishes a turn three times as expensive.
  a.clock.t = T + 3_000;
  a.turn({ ...DEV, id: "a1.9", name: "Developer #5" }, "claude-sonnet-5-5", { i: 100 }, 0.03);
  const live = a.tracker.snapshot();
  expect(live.agents.find((x) => x.agentId === "a1.2")!.limitShare?.percent).toBe(13); // 50 x 0.01 / 0.04
  expect(live.agents.find((x) => x.agentId === "a1.9")!.limitShare?.percent).toBe(38);
  a.store.close();
});

test("export: both granularities, quoting, and what is refused", () => {
  const p = makeProject(base, "harbor", null);
  p.clock.t = noon("2026-12-07");
  p.turn({ ...DEV, name: 'Dev, "the" first' }, "claude-sonnet-5-5", { i: 1000, o: 500, cr: 4000, cw: 500 }, 0.0123);
  p.turn(TESTER, "claude-haiku-5-5", { i: 10 }, 0);
  const out = join(base, "out");
  mkdirSync(out);
  const file = join(out, "day.csv");
  const day = (over: object = {}) => UsageExportParams.parse({ from: "2026-12-07", to: "2026-12-07", scope: "project", account: null, granularity: "day", path: file, overwrite: false, ...over });
  const r = p.reports.export(day());
  expect(r).toMatchObject({ path: file, rows: 2 });
  const text = readFileSync(file, "utf8");
  expect(r.bytes).toBe(Buffer.byteLength(text));
  expect(text).toBe(
    [
      "date,project,account,role,model,workflow,turns,input_tokens,output_tokens,cache_read_tokens,cache_write_tokens,cost_usd_estimate,priced",
      "2026-12-07,harbor,personal,developer,claude-sonnet-5-5,,1,1000,500,4000,500,0.0123,yes",
      "2026-12-07,harbor,work,tester,claude-haiku-5-5,,1,10,0,0,0,0.0000,yes",
      "",
    ].join("\n"),
  );
  // One row per recorded turn row, with the agent name quoted.
  const turns = join(out, "turn.csv");
  p.reports.export(day({ granularity: "turn", path: turns }));
  const lines = readFileSync(turns, "utf8").split("\n");
  expect(lines[0]).toBe("time,project,run,agent,role,account,model,workflow,input_tokens,output_tokens,cache_read_tokens,cache_write_tokens,cost_usd_estimate,priced,kind");
  expect(lines[1]).toMatch(/^2026-12-07T12:00:00\.000[+-]\d\d:\d\d,harbor,run-1,"Dev, ""the"" first",developer,personal,claude-sonnet-5-5,,1000,500,4000,500,0\.0123,yes,turn$/);
  expect(csv(["a,b", 'q"q', "n\nl", 3])).toBe('"a,b","q""q","n\nl",3');
  // A model nobody can price is an empty cost and "no".
  const unknown = join(out, "unknown.csv");
  p.tracker.recordResult(TESTER, { type: "result", uuid: "guess", modelUsage: { "claude-guess": { inputTokens: 7, outputTokens: 0, cacheReadInputTokens: 0, cacheCreationInputTokens: 0, webSearchRequests: 0, costUSD: 0.5, costBasis: "unknown" } } });
  p.reports.export(day({ path: unknown }));
  expect(readFileSync(unknown, "utf8")).toContain("2026-12-07,harbor,work,tester,claude-guess,,1,7,0,0,0,,no");
  // Refusals: an existing file, a relative path, the wrong extension, a missing folder; and overwrite is allowed.
  expect(() => p.reports.export(day())).toThrow("exists already");
  expect(() => p.reports.export(day({ overwrite: true }))).not.toThrow();
  expect(() => p.reports.export(day({ path: "relative.csv" }))).toThrow("absolute");
  expect(() => p.reports.export(day({ path: join(out, "x.txt") }))).toThrow(".csv");
  expect(() => p.reports.export(day({ path: join(base, "missing", "x.csv") }))).toThrow("does not exist");
  expect(existsSync(join(out, "x.txt"))).toBe(false);
  p.store.close();
});

test("usage.prices: files, the table with tokens seen, aliases, and models seen without a price", () => {
  writeFileSync(process.env.METAL_PRICES_FILE!, `[models."claude-sonnet-5-5"]\ninput = 3\noutput = 15\n[aliases]\nsonnet = "claude-sonnet-5-5"\n`);
  const p = makeProject(base, "harbor", null);
  p.turn(DEV, "claude-sonnet-5-5", { i: 1000, o: 500 }, 0.5);
  p.turn(DEV, "claude-sonnet-5-5-20261101", { i: 100 }, 0.1); // matched by prefix
  p.turn(TESTER, "claude-fable-5-2", { i: 800_000, o: 40_000 }, 6.31);
  const prices = p.reports.prices();
  UsagePrices.parse(prices);
  expect(prices.files.map((f) => [f.layer, f.path, f.exists])).toEqual([["builtin", join(base, "no-prices.toml"), true], ["global", join(base, "config", "prices.toml"), false], ["project", ".metal/prices.toml", false]]);
  expect(prices.models).toEqual([{ model: "claude-sonnet-5-5", input: 3, output: 15, cacheRead: 0.3, cacheWrite5m: 3.75, cacheWrite1h: 6, layer: "builtin", tokensSeen: 1600 }]);
  expect(prices.aliases).toEqual([{ alias: "sonnet", model: "claude-sonnet-5-5" }]);
  expect(prices.unpriced).toEqual([{ model: "claude-fable-5-2", tokens: 840_000, sdkCostUsd: 6.31 }]);
  // The user's row wins over the SDK's cost, and a model with only the SDK's cost is estimated with it.
  const total = p.reports.report(params({ from: "2026-12-07", to: "2026-12-07" })).totals;
  expect(total.unpricedTokens).toBe(0);
  expect(total.costUsd).toBeCloseTo((1000 * 3 + 500 * 15 + 100 * 3) / 1e6 + 6.31, 4);
  p.store.close();
});
