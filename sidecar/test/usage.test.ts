import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { PriceBook } from "../src/prices";
import { Event as EventSchema, Snapshot, type Event } from "../src/protocol";
import { Store } from "../src/store";
import { UsageTracker, bucketStart, durationShort, fromModelUsage, modelDeltas, tokensShort, type AgentRef } from "../src/usage";

// Usage: the delta rule, the stored cursor, the overlay of a turn in progress, the throttle, and the activity line.
// No SDK session is opened: results and assistant messages are written by hand in the shape of sdk.d.ts.

let base: string;
let saved: Record<string, string | undefined>;
const spies: { mockRestore(): void }[] = [];
const ENV = ["METAL_CONFIG_DIR", "METAL_PRICES_FILE", "METAL_REGISTRY_FILE"];

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-usage-"));
  saved = Object.fromEntries(ENV.map((k) => [k, process.env[k]]));
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_PRICES_FILE = join(base, "no-prices.toml");
  process.env.METAL_REGISTRY_FILE = join(base, "no-registry.toml");
});

afterEach(() => {
  for (const s of spies.splice(0)) s.mockRestore();
  for (const k of ENV) {
    if (saved[k] === undefined) delete process.env[k];
    else process.env[k] = saved[k];
  }
  rmSync(base, { recursive: true, force: true });
});

const AGENT: AgentRef = { id: "a1.2", name: "Developer #1", role: "developer", account: "personal", workflowRun: null, model: "sonnet" };

/** The shape of ModelUsage in sdk.d.ts. */
const mu = (o: Partial<Record<string, number | string>> = {}) => ({
  inputTokens: 0,
  outputTokens: 0,
  cacheReadInputTokens: 0,
  cacheCreationInputTokens: 0,
  webSearchRequests: 0,
  costUSD: 0,
  contextWindow: 200000,
  maxOutputTokens: 32000,
  costBasis: "list",
  ...o,
});
const result = (uuid: string | undefined, modelUsage: Record<string, unknown> | undefined, extra: Record<string, unknown> = {}) => ({
  type: "result",
  subtype: "success",
  uuid,
  duration_ms: 72_000,
  modelUsage,
  ...extra,
});

function tracker(dir = join(base, "project"), opts: { throttleMs?: number; now?: () => number } = {}) {
  mkdirSync(dir, { recursive: true });
  const store = new Store(dir);
  const events: Event[] = [];
  const logs: string[] = [];
  const prices = new PriceBook({ project: () => dir, log: (_l, m) => logs.push(m) });
  const t = new UsageTracker({
    db: store.database,
    project: dir,
    runId: store.runId,
    runNumber: store.runNumber,
    prices,
    emit: (e) => events.push(e),
    log: (_l, m) => logs.push(m),
    ledger: () => null,
    workflowName: () => null,
    throttleMs: opts.throttleMs ?? 1000,
    now: opts.now,
  });
  return { dir, store, t, events, logs, prices };
}

const rows = (store: Store) => store.database.query("SELECT * FROM usage_turns ORDER BY id").all() as any[];
const sum = (rs: any[]) => rs.reduce((n, r) => n + r.input + r.output + r.cache_read + r.cache_write, 0);

test("helpers: token and duration formats, buckets, and the delta rule", () => {
  expect([842, 9400, 41_000, 412_345, 1_710_000, 48_200_000, 1_200_000_000].map(tokensShort)).toEqual(["842", "9.4k", "41k", "412k", "1.71M", "48.2M", "1.2B"]);
  expect([0, 42_000, 72_000, 3_600_000 + 5 * 60_000].map(durationShort)).toEqual(["0s", "42s", "1m 12s", "1h 05m"]);
  expect(bucketStart("2026-12-09", "week")).toBe("2026-12-07"); // a Wednesday: its Monday
  expect(bucketStart("2026-12-07", "week")).toBe("2026-12-07");
  expect(bucketStart("2026-12-06", "week")).toBe("2026-11-30"); // a Sunday belongs to the week before
  expect(bucketStart("2026-12-17", "month")).toBe("2026-12-01");
  expect(fromModelUsage(mu({ inputTokens: 5, costUSD: 0.0123456 }))).toMatchObject({ i: 5, cost: 12346 });
});

test("delta: two results give two rows that add up to the second; a late model; a reset; nothing changed; the same uuid once", () => {
  const { store, t } = tracker();
  const first = t.recordResult(AGENT, result("r1", { "claude-sonnet-5-5": mu({ inputTokens: 100, outputTokens: 50, cacheReadInputTokens: 1000, cacheCreationInputTokens: 200, costUSD: 0.01 }) }));
  expect(first).toEqual({ turn: 1, tokens: 1350, duplicate: false });
  const second = t.recordResult(AGENT, result("r2", { "claude-sonnet-5-5": mu({ inputTokens: 130, outputTokens: 90, cacheReadInputTokens: 1500, cacheCreationInputTokens: 200, costUSD: 0.016 }) }));
  expect(second).toEqual({ turn: 2, tokens: 30 + 40 + 500, duplicate: false });
  expect(rows(store).map((r) => [r.input, r.output, r.cache_read, r.cache_write, r.sdk_cost_micro])).toEqual([
    [100, 50, 1000, 200, 10000],
    [30, 40, 500, 0, 6000],
  ]);
  expect(sum(rows(store))).toBe(130 + 90 + 1500 + 200);
  // A model that shows up late (a subagent's haiku) is counted from zero; the first row of a result carries the turn.
  const third = t.recordResult(AGENT, result("r3", { "claude-sonnet-5-5": mu({ inputTokens: 130, outputTokens: 90, cacheReadInputTokens: 1500, cacheCreationInputTokens: 200, costUSD: 0.016 }), "claude-haiku-5-5": mu({ inputTokens: 70, outputTokens: 5, costUSD: 0.001 }) }));
  expect(third.tokens).toBe(75);
  expect(rows(store).at(-1)).toMatchObject({ model: "claude-haiku-5-5", input: 70, turn_n: 1 });
  // Every field unchanged: no row, but the turn is counted.
  const same = t.recordResult(AGENT, result("r4", { "claude-sonnet-5-5": mu({ inputTokens: 130, outputTokens: 90, cacheReadInputTokens: 1500, cacheCreationInputTokens: 200, costUSD: 0.016 }), "claude-haiku-5-5": mu({ inputTokens: 70, outputTokens: 5, costUSD: 0.001 }) }));
  expect(same).toEqual({ turn: 4, tokens: 0, duplicate: false });
  expect(rows(store)).toHaveLength(3);
  // A cumulative that drops (a /clear): the whole of the new value is recorded.
  const reset = t.recordResult(AGENT, result("r5", { "claude-sonnet-5-5": mu({ inputTokens: 20, outputTokens: 10, costUSD: 0.002 }) }));
  expect(reset.tokens).toBe(30);
  // The same uuid again writes nothing and does not move the cursor.
  const again = t.recordResult(AGENT, result("r5", { "claude-sonnet-5-5": mu({ inputTokens: 9999 }) }));
  expect(again).toMatchObject({ duplicate: true, turn: 5, tokens: 0 });
  expect(rows(store)).toHaveLength(4);
  // The run total is what the rows say.
  const live = t.snapshot();
  expect(live.run.totals).toMatchObject({ input: 100 + 30 + 70 + 20, output: 50 + 40 + 5 + 10, turns: 4 });
  expect(live.agents).toHaveLength(1);
  store.close();
});

test("a result without modelUsage counts the turn and records nothing", () => {
  const { store, t } = tracker();
  expect(t.recordResult(AGENT, result(undefined, undefined))).toEqual({ turn: 1, tokens: 0, duplicate: false });
  expect(t.recordResult(AGENT, { type: "result", subtype: "success" })).toMatchObject({ turn: 2 });
  expect(rows(store)).toEqual([]);
  store.close();
});

test("resume: the first result after a restart carries the old total, and only the new part is recorded", () => {
  const dir = join(base, "project");
  const a = tracker(dir);
  const usage1 = { "claude-sonnet-5-5": mu({ inputTokens: 100, outputTokens: 50, cacheReadInputTokens: 1000, costUSD: 0.01 }) };
  a.t.recordResult(AGENT, result("r1", usage1));
  a.t.close();
  a.store.close();
  // A new sidecar run, the agent is resumed with `options.resume`: its first result already includes the earlier turns.
  const b = tracker(dir);
  const resumed = b.t.recordResult(AGENT, result("r2", { "claude-sonnet-5-5": mu({ inputTokens: 160, outputTokens: 80, cacheReadInputTokens: 1400, costUSD: 0.017 }) }));
  expect(resumed).toEqual({ turn: 2, tokens: 60 + 30 + 400, duplicate: false });
  expect(sum(rows(b.store))).toBe(160 + 80 + 1400);
  // A resumed session whose transcript carried no total starts below the cursor: it is recorded in full.
  const low = b.t.recordResult(AGENT, result("r3", { "claude-sonnet-5-5": mu({ inputTokens: 10, outputTokens: 5, costUSD: 0.001 }) }));
  expect(low.tokens).toBe(15);
  expect(b.store.runId).toBe("run-2");
  expect(rows(b.store).map((r) => r.run_id)).toEqual(["run-1", "run-2", "run-2"]);
  // The totals of the earlier run are rebuilt from the rows when a tracker is made.
  b.t.close();
  b.store.close();
  const c = tracker(dir);
  expect(c.t.snapshot().agents[0]!.totals).toMatchObject({ input: 170, output: 85, turns: 3 });
  expect(c.t.snapshot().run.totals.turns).toBe(0); // the current run (run-3) has no turn yet
  c.store.close();
});

test("overlay: messages with one id count once at their highest; the result replaces the overlay; minutes add up to turns", () => {
  const T = Date.parse("2026-12-07T21:52:30.000+01:00");
  let now = T;
  const { store, t } = tracker(join(base, "project"), { now: () => now, throttleMs: 0 });
  const u = (i: number, o: number, cr = 0, cw = 0) => ({ input_tokens: i, output_tokens: o, cache_read_input_tokens: cr, cache_creation_input_tokens: cw });
  t.seen(AGENT, "msg_1", u(10, 1, 100, 20), "claude-sonnet-5-5");
  t.seen(AGENT, "msg_1", u(10, 7, 100, 20), "claude-sonnet-5-5"); // the same response again, with more output
  expect(t.snapshot().agents[0]).toMatchObject({ agentId: "a1.2", live: true, totals: { input: 10, output: 7, cacheRead: 100, cacheWrite: 20 } });
  now = T + 61_000;
  t.seen(AGENT, "msg_2", u(5, 3), "claude-sonnet-5-5");
  expect(t.tokensOf("a1.2")).toBe(10 + 7 + 100 + 20 + 5 + 3);
  // The authoritative result is a little larger (a subagent's tokens): the overlay goes, the minutes are corrected.
  now = T + 62_000;
  const r = t.recordResult(AGENT, result("r1", { "claude-sonnet-5-5": mu({ inputTokens: 15, outputTokens: 12, cacheReadInputTokens: 100, cacheCreationInputTokens: 20, costUSD: 0.01 }) }));
  expect(r.tokens).toBe(147);
  expect(t.snapshot().agents[0]!.live).toBe(false);
  const minutes = store.database.query("SELECT SUM(tokens) AS n FROM usage_minutes").get() as { n: number };
  expect(minutes.n).toBe(sum(rows(store)));
  expect(t.snapshot().perMinute.reduce((n, m) => n + m.tokens, 0)).toBe(147);
  store.close();
});

test("a stopped agent with an overlay and no result gets one partial row; one without an overlay gets none", () => {
  const { store, t } = tracker();
  t.flushPartial(AGENT);
  expect(rows(store)).toEqual([]);
  t.seen(AGENT, "msg_1", { input_tokens: 10, output_tokens: 4, cache_read_input_tokens: 50, cache_creation_input_tokens: 0 }, null);
  t.flushPartial(AGENT);
  expect(rows(store)).toHaveLength(1);
  expect(rows(store)[0]).toMatchObject({ kind: "partial", result_uuid: null, sdk_cost_micro: null, input: 10, output: 4, cache_read: 50, model: "sonnet", turn_n: 0 });
  expect(t.snapshot().agents[0]!.totals).toMatchObject({ input: 10, unpricedTokens: 64, costUsd: null }); // nothing to price a partial row with
  t.flushPartial(AGENT); // the overlay is gone
  expect(rows(store)).toHaveLength(1);
  store.close();
});

test("throttle: 50 assistant messages in one tick give at most two usage.updated events; nothing changed sends nothing", async () => {
  const { store, t, events } = tracker(join(base, "project"), { throttleMs: 60 });
  for (let i = 0; i < 50; i++) t.seen(AGENT, `msg_${i}`, { input_tokens: 1, output_tokens: 1 }, "claude-sonnet-5-5");
  await Bun.sleep(150);
  const sent = events.filter((e) => e.event === "usage.updated");
  expect(sent.length).toBeLessThanOrEqual(2);
  expect(sent.length).toBe(2); // the leading edge, and the trailing one
  for (const e of sent) EventSchema.parse(e);
  const last = sent[1]!;
  if (last.event !== "usage.updated") throw new Error("wrong event");
  expect(last.usage.run.totals).toMatchObject({ input: 50, output: 50 });
  expect(last.usage.agents.map((a) => a.agentId)).toEqual(["a1.2"]);
  // Nothing changes: nothing is sent, however long we wait or however often we ask.
  t.changed();
  await Bun.sleep(150);
  expect(events.filter((e) => e.event === "usage.updated")).toHaveLength(2);
  // A change of one agent sends only that agent.
  const other: AgentRef = { ...AGENT, id: "a1.3", name: "Developer #2" };
  t.seen(other, "msg_x", { input_tokens: 2, output_tokens: 2 }, "claude-sonnet-5-5");
  await Bun.sleep(150);
  const again = events.filter((e) => e.event === "usage.updated").at(-1)!;
  if (again.event !== "usage.updated") throw new Error("wrong event");
  expect(again.usage.agents.map((a) => a.agentId)).toEqual(["a1.3"]);
  t.close();
  store.close();
});

// ---- through an agent session ---------------------------------------------------

const ROLE = (name: string, extra = "", tools = "report_result, reply") => `---\nname: ${name}\nmodel: claude-haiku-5-5\ntools: [Read]\nmetal_tools: [${tools}]\n${extra}---\nYou are ${name}.\n`;

function fakeQuery() {
  return { [Symbol.asyncIterator]: () => ({ next: () => new Promise<never>(() => {}) }), close() {}, interrupt: async () => {} };
}

async function orchestrator() {
  const project = join(base, "project");
  mkdirSync(join(project, ".metal", "roles"), { recursive: true });
  mkdirSync(join(base, "config"), { recursive: true });
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  writeFileSync(join(project, ".metal", "roles", "master.md"), ROLE("master", "can_spawn: [dev]\n", "spawn_agent, wait_agent, report_result, reply"));
  writeFileSync(join(project, ".metal", "roles", "dev.md"), ROLE("dev"));
  spies.push(spyOn(AgentSession.prototype as any, "openSession").mockImplementation(() => fakeQuery()));
  const events: Event[] = [];
  const o = new Orchestrator((e) => events.push(e), {
    probe: async (_a, s) => {
      s.ok = true;
      s.checked = true;
    },
    throttle: { usageMs: 10_000, syncMs: 10_000, gitPollMs: { idle: 60_000, busy: 60_000 } },
  });
  o.openProject(project);
  await o.ready();
  await o.sendToMaster("Add a --verbose flag\nand more detail on the second line");
  const master = ((o as any).agents as Map<string, AgentSession>).get("a1.1")!;
  return { o, events, master, project };
}

test("the result event names the turn, its tokens and its time; an interrupted turn says so; failures stay errors", async () => {
  const { o, events, master } = await orchestrator();
  const a = master as any;
  a.handle({ type: "system", subtype: "init", apiKeySource: "none", session_id: "s1" });
  a.handle(result("r1", { "claude-haiku-5-5": mu({ inputTokens: 300, outputTokens: 100, cacheReadInputTokens: 40_000, costUSD: 0.02 }) }, { duration_ms: 72_000 }));
  expect(master.events.at(-1)).toMatchObject({ kind: "result", text: "Turn 1 · 40k tokens · 1m 12s" });
  a.interrupted = true;
  a.handle(result("r2", { "claude-haiku-5-5": mu({ inputTokens: 300, outputTokens: 100, cacheReadInputTokens: 52_000, costUSD: 0.03 }) }));
  expect(master.events.at(-1)).toMatchObject({ kind: "result", text: "Turn 2 interrupted · 12k tokens" });
  a.interrupted = false;
  a.handle(result("r3", { "claude-haiku-5-5": mu({ inputTokens: 300, outputTokens: 100, cacheReadInputTokens: 52_000, costUSD: 0.03 }) }, { subtype: "error_during_execution" }));
  expect(master.events.at(-1)).toMatchObject({ kind: "error", text: "turn ended: error_during_execution" });
  const snap = o.snapshot();
  Snapshot.parse(snap);
  expect(snap.usage!.run.totals).toMatchObject({ input: 300, output: 100, cacheRead: 52_000, turns: 2 });
  expect(snap.usage!.run.totals.costUsd).toBe(0.03); // no price file: the SDK's own cost
  expect(snap.usage!.run.id).toBe("run-1");
  expect(snap.usage!.agents[0]).toMatchObject({ agentId: "a1.1", live: false });
  expect(events.filter((e) => e.event === "usage.updated").length).toBeGreaterThan(0);
  for (const e of events) EventSchema.parse(e);
  o.shutdown();
});

test("a stop in the middle of a turn flushes the overlay once; an interrupt does not; the run is titled by the first message", async () => {
  const { o, master, project } = await orchestrator();
  const a = master as any;
  a.handle({ type: "system", subtype: "init", apiKeySource: "none", session_id: "s1" });
  const assistant = (id: string, output: number) => ({
    type: "assistant",
    parent_tool_use_id: null,
    uuid: `u-${id}-${output}`,
    message: { id, model: "claude-haiku-5-5", content: [{ type: "text", text: "working" }], usage: { input_tokens: 10, output_tokens: output, cache_read_input_tokens: 90, cache_creation_input_tokens: 0 } },
  });
  a.handle(assistant("msg_1", 2));
  a.handle(assistant("msg_1", 8)); // the same response, more output
  expect(o.snapshot().usage!.agents[0]).toMatchObject({ live: true, totals: { input: 10, output: 8, cacheRead: 90 } });
  await master.interrupt(); // the result of an interrupted turn still arrives; nothing is flushed here
  const db = (o as any).store.database;
  expect(db.query("SELECT COUNT(*) AS n FROM usage_turns").get().n).toBe(0);
  a.handle(result("r1", { "claude-haiku-5-5": mu({ inputTokens: 10, outputTokens: 8, cacheReadInputTokens: 90, costUSD: 0.001 }) }));
  expect(db.query("SELECT COUNT(*) AS n FROM usage_turns").get().n).toBe(1);
  expect(o.snapshot().usage!.agents[0]!.live).toBe(false);
  // A new turn, then a stop with no result.
  a.handle(assistant("msg_2", 5));
  o.stop(master.info.id);
  const kinds = db.query("SELECT kind, input, output FROM usage_turns ORDER BY id").all();
  expect(kinds).toEqual([
    { kind: "turn", input: 10, output: 8 },
    { kind: "partial", input: 10, output: 5 },
  ]);
  expect(db.query("SELECT title FROM runs WHERE id = 'run-1'").get().title).toBe("Add a --verbose flag");
  o.shutdown();
  void project;
});
