import { describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  DEFAULT_LIMITS,
  PauseTracker,
  capFor,
  countActive,
  applyLimit,
  fanOutReason,
  holdsSlot,
  limitsToml,
  loadLimitLayers,
  loadLimits,
  mergeLimits,
  needsFanOutApproval,
  parseLimitsTable,
  pickStartable,
  rewriteLimitsToml,
  waitNote,
  writeLimitsLayer,
  type Limits,
  type SlotAgent,
} from "../src/guard";
import type { UsageWindow } from "../src/protocol";

const limits = (extra: Partial<Limits> = {}): Limits => mergeLimits(DEFAULT_LIMITS, extra);
const agent = (account: string, status: SlotAgent["status"], extra: Partial<SlotAgent> = {}): SlotAgent => ({
  account,
  status,
  open: true,
  ...extra,
});

describe("limits", () => {
  function dirs(globalToml: string | null, projectToml: string | null) {
    const base = mkdtempSync(join(tmpdir(), "metal-limits-"));
    const root = join(base, "config");
    const project = join(base, "project");
    mkdirSync(root);
    mkdirSync(join(project, ".metal"), { recursive: true });
    if (globalToml !== null) writeFileSync(join(root, "settings.toml"), globalToml);
    if (projectToml !== null) writeFileSync(join(project, ".metal", "project.toml"), projectToml);
    return { root, project };
  }

  test("missing files give the defaults", () => {
    const { root, project } = dirs(null, null);
    expect(loadLimits(project, root)).toEqual(DEFAULT_LIMITS);
    expect(DEFAULT_LIMITS).toEqual({ maxDepth: 4, maxConcurrent: 8, maxConcurrentByAccount: {}, fanOutApproval: 9, pauseAtPercent: 85, asksPerPair: 5, askTimeoutMinutes: 10, maxWaitMinutes: 120, noteBudgetChars: 6000, noteUnreadRuns: 20, cleanupUnreadDays: 14, trashDays: 30 });
  });

  test("global settings, overridden key by key by the project", () => {
    const { root, project } = dirs(
      '[limits]\nmax_depth = 6\nmax_concurrent = 5\npause_at_percent = 90.5\n[limits.max_concurrent_by_account]\nwork = 2\npersonal = 4\n',
      'account = "work"\n[limits]\nmax_concurrent = 1\nfan_out_approval = 8\n[limits.max_concurrent_by_account]\nwork = 1\n',
    );
    expect(loadLimits(project, root)).toEqual({
      maxDepth: 6,
      maxConcurrent: 1,
      maxConcurrentByAccount: { work: 1, personal: 4 },
      fanOutApproval: 8,
      pauseAtPercent: 90.5,
      asksPerPair: 5,
      askTimeoutMinutes: 10,
      maxWaitMinutes: 120,
      noteBudgetChars: 6000,
      noteUnreadRuns: 20,
      cleanupUnreadDays: 14,
      trashDays: 30,
    });
  });

  test("bad values are rejected with the file and the key", () => {
    for (const bad of ["max_depth = 0", "max_concurrent = -1", 'max_depth = "3"', "fan_out_approval = 2.5", "pause_at_percent = 0", "max_concurrent_by_account = 3"]) {
      const { root, project } = dirs(`[limits]\n${bad}\n`, null);
      const key = bad.split(" ")[0]!;
      expect(() => loadLimits(project, root)).toThrow(new RegExp(`settings\\.toml.*${key}`));
    }
    const { root, project } = dirs(null, "[limits.max_concurrent_by_account]\nwork = 0\n");
    expect(() => loadLimits(project, root)).toThrow(/project\.toml.*max_concurrent_by_account\.work/);
    expect(() => parseLimitsTable({ nope: 1 }, "f.toml")).toThrow(/unknown key "nope"/);
  });
});

describe("limits layers and editing", () => {
  const parse = (text: string) => parseLimitsTable((Bun.TOML.parse(text) as { limits?: unknown }).limits, "t.toml");

  test("the new keys load and are validated", () => {
    expect(parseLimitsTable({ asks_per_pair: 7, ask_timeout_minutes: 2, max_wait_minutes: 30 }, "f")).toEqual({ asksPerPair: 7, askTimeoutMinutes: 2, maxWaitMinutes: 30 });
    expect(() => parseLimitsTable({ asks_per_pair: 0 }, "f")).toThrow(/asks_per_pair/);
    expect(() => parseLimitsTable({ ask_timeout_minutes: 1.5 }, "f")).toThrow(/ask_timeout_minutes/);
  });

  test("applyLimit sets, clears and validates", () => {
    expect(applyLimit({}, "maxDepth", null, 3)).toEqual({ maxDepth: 3 });
    expect(applyLimit({ maxDepth: 3, asksPerPair: 2 }, "maxDepth", null, null)).toEqual({ asksPerPair: 2 });
    expect(applyLimit({}, "pauseAtPercent", null, 99.5)).toEqual({ pauseAtPercent: 99.5 });
    expect(applyLimit({}, "maxConcurrentByAccount", "work", 2)).toEqual({ maxConcurrentByAccount: { work: 2 } });
    expect(applyLimit({ maxConcurrentByAccount: { work: 2, me: 1 } }, "maxConcurrentByAccount", "work", null)).toEqual({ maxConcurrentByAccount: { me: 1 } });
    expect(applyLimit({ maxConcurrentByAccount: { work: 2 } }, "maxConcurrentByAccount", "work", null)).toEqual({});
    const before = { maxDepth: 3 };
    applyLimit(before, "maxDepth", null, 5);
    expect(before).toEqual({ maxDepth: 3 });
    expect(() => applyLimit({}, "maxDepth", null, 0)).toThrow(/whole number/);
    expect(() => applyLimit({}, "maxDepth", null, 2.5)).toThrow(/whole number/);
    expect(() => applyLimit({}, "pauseAtPercent", null, 101)).toThrow(/at most 100/);
    expect(() => applyLimit({}, "pauseAtPercent", null, 0)).toThrow(/at most 100/);
    expect(() => applyLimit({}, "maxConcurrentByAccount", null, 2)).toThrow(/needs an account/);
    expect(() => applyLimit({}, "maxConcurrent", "work", 2)).toThrow(/account must be null/);
  });

  test("limitsToml writes both sections and quotes odd account names", () => {
    expect(limitsToml({})).toBe("");
    const text = limitsToml({ maxDepth: 2, pauseAtPercent: 90.5, maxConcurrentByAccount: { work: 2, "my acct": 1 } });
    expect(text).toBe('[limits]\nmax_depth = 2\npause_at_percent = 90.5\n\n[limits.max_concurrent_by_account]\nwork = 2\n"my acct" = 1\n');
    expect(parse(text)).toEqual({ maxDepth: 2, pauseAtPercent: 90.5, maxConcurrentByAccount: { work: 2, "my acct": 1 } });
    // Only per-account values: no empty [limits] header.
    expect(limitsToml({ maxConcurrentByAccount: { work: 2 } })).toBe("[limits.max_concurrent_by_account]\nwork = 2\n");
  });

  test("rewrite keeps other tables before and after [limits]", () => {
    const text =
      'account = "work"\n\n[roles]\nx = 1\n\n[limits]\nmax_depth = 9\n\n[limits.max_concurrent_by_account]\nwork = 9\n\n[other]\ny = "z"\n';
    const out = rewriteLimitsToml(text, { maxConcurrent: 2 });
    expect(out).toBe('account = "work"\n\n[roles]\nx = 1\n\n[other]\ny = "z"\n\n[limits]\nmax_concurrent = 2\n');
    expect(Bun.TOML.parse(out)).toEqual({ account: "work", roles: { x: 1 }, other: { y: "z" }, limits: { max_concurrent: 2 } });
    // An empty layer removes the sections and nothing else.
    expect(rewriteLimitsToml(text, {})).toBe('account = "work"\n\n[roles]\nx = 1\n\n[other]\ny = "z"\n');
  });

  test("setting and then clearing a key gives back the file without [limits]", () => {
    const original = '# my settings\naccount = "work"\n\n[roles]\nx = 1\n';
    const set = rewriteLimitsToml(original, applyLimit({}, "askTimeoutMinutes", null, 3));
    expect(set).toContain("[limits]\nask_timeout_minutes = 3\n");
    expect(parse(set)).toEqual({ askTimeoutMinutes: 3 });
    const cleared = rewriteLimitsToml(set, applyLimit(parse(set), "askTimeoutMinutes", null, null));
    expect(cleared).toBe(original);
    expect(cleared).not.toContain("[limits");
    // No change when there is nothing to remove or add.
    expect(rewriteLimitsToml(original, {})).toBe(original);
    expect(rewriteLimitsToml("", {})).toBe("");
  });

  test("a table named like limits is left alone", () => {
    const text = "[limitsfoo]\na = 1\n";
    expect(rewriteLimitsToml(text, {})).toBe(text);
  });

  test("writeLimitsLayer creates the folder and layers load back", () => {
    const base = mkdtempSync(join(tmpdir(), "metal-limits-"));
    const root = join(base, "new-config-dir");
    const project = join(base, "project");
    mkdirSync(project);
    const file = join(root, "settings.toml");
    writeLimitsLayer(file, { maxDepth: 2, maxConcurrentByAccount: { work: 1 } });
    expect(loadLimitLayers(project, root)).toEqual({ global: { maxDepth: 2, maxConcurrentByAccount: { work: 1 } }, project: {} });
    expect(loadLimits(project, root).maxDepth).toBe(2);
    // Clearing a key that is not there creates no file.
    const missing = join(base, "none", "project.toml");
    writeLimitsLayer(missing, {});
    expect(existsSync(missing)).toBe(false);
    writeLimitsLayer(file, {});
    expect(readFileSync(file, "utf8")).toBe("");
  });
});

describe("slots", () => {
  test("only open, working agents hold a slot", () => {
    expect(holdsSlot(agent("a", "starting"))).toBe(true);
    expect(holdsSlot(agent("a", "running"))).toBe(true);
    expect(holdsSlot(agent("a", "needs_approval"))).toBe(true);
    expect(holdsSlot(agent("a", "idle"))).toBe(false);
    expect(holdsSlot(agent("a", "queued"))).toBe(false);
    expect(holdsSlot(agent("a", "running", { open: false }))).toBe(false);
  });

  test("an idle spawner (it waits for results as messages) is not counted; other accounts are ignored", () => {
    const all = [agent("a", "running"), agent("a", "idle"), agent("b", "running"), agent("a", "needs_approval")];
    expect(countActive(all, "a")).toBe(2);
    expect(countActive(all, "b")).toBe(1);
  });

  test("the account override beats the global cap", () => {
    const l = limits({ maxConcurrent: 3, maxConcurrentByAccount: { work: 1 } });
    expect(capFor(l, "work")).toBe(1);
    expect(capFor(l, "personal")).toBe(3);
  });

  test("wait notes", () => {
    expect(waitNote("work", 2, 2, null)).toBe("waits for a slot: work 2 of 2 running");
    expect(waitNote("work", 0, 2, { reason: "usage limit reached (five_hour window)" })).toBe("waits: work is paused (usage limit reached (five_hour window))");
  });
});

describe("queue", () => {
  type Item = { id: string; account: string };
  const q = (...items: string[]): Item[] => items.map((s) => ({ id: s, account: s[0]! }));
  const ids = (xs: Item[]) => xs.map((x) => x.id);
  const ctx = (l: Limits, active: Record<string, number> = {}, paused: string[] = []) => ({
    limits: l,
    active: (a: string) => active[a] ?? 0,
    paused: (a: string) => paused.includes(a),
  });

  test("starts in FIFO order up to the free slots", () => {
    const queue = q("a1", "a2", "a3", "a4");
    expect(ids(pickStartable(queue, ctx(limits({ maxConcurrent: 2 }), { a: 1 })))).toEqual(["a1"]);
    expect(ids(pickStartable(queue, ctx(limits({ maxConcurrent: 3 }))))).toEqual(["a1", "a2", "a3"]);
    expect(pickStartable(queue, ctx(limits({ maxConcurrent: 2 }), { a: 2 }))).toEqual([]);
  });

  test("accounts are independent", () => {
    const queue = q("a1", "b1", "a2", "b2");
    const l = limits({ maxConcurrent: 1, maxConcurrentByAccount: { b: 2 } });
    expect(ids(pickStartable(queue, ctx(l, { a: 1 })))).toEqual(["b1", "b2"]);
    expect(ids(pickStartable(queue, ctx(l, { a: 0, b: 2 })))).toEqual(["a1"]);
  });

  test("the queue reacts to a raised cap", () => {
    const queue = q("a1", "a2", "a3");
    const l = limits({ maxConcurrent: 1 });
    expect(ids(pickStartable(queue, ctx(l, { a: 1 })))).toEqual([]);
    l.maxConcurrent = 3; // limits are read at every decision
    expect(ids(pickStartable(queue, ctx(l, { a: 1 })))).toEqual(["a1", "a2"]);
  });

  test("a paused account starts nothing, the others go on", () => {
    expect(ids(pickStartable(q("a1", "b1"), ctx(limits(), {}, ["a"])))).toEqual(["b1"]);
  });

  test("wake entries go before new starts on the same account", () => {
    const queue = [{ account: "a", id: "start1" }, { account: "a", id: "wake1", wake: true }, { account: "a", id: "start2" }, { account: "a", id: "wake2", wake: true }];
    const names = (r: { id: string }[]) => r.map((x) => x.id);
    expect(names(pickStartable(queue, ctx(limits({ maxConcurrent: 3 }))))).toEqual(["wake1", "wake2", "start1"]);
    expect(names(pickStartable(queue, ctx(limits({ maxConcurrent: 2 }), { a: 1 })))).toEqual(["wake1"]);
    // a wake that does not fit holds back the starts behind it; another account is not held back
    expect(names(pickStartable([...queue, { account: "b", id: "bstart" }], ctx(limits({ maxConcurrent: 1 }), { a: 1 })))).toEqual(["bstart"]);
  });

  test("the cap holds for wakes: none is picked above it", () => {
    const queue = [{ account: "a", id: "wake1", wake: true }];
    expect(pickStartable(queue, ctx(limits({ maxConcurrent: 2 }), { a: 2 }))).toEqual([]);
    expect(pickStartable(queue, ctx(limits({ maxConcurrent: 2 }), { a: 1 }))).toHaveLength(1);
  });

  test("a pause keeps back starts but not wakes", () => {
    const queue = [{ account: "a", id: "start1" }, { account: "a", id: "wake1", wake: true }];
    expect(pickStartable(queue, ctx(limits(), {}, ["a"])).map((x) => x.id)).toEqual(["wake1"]);
  });
});

describe("pause", () => {
  const session = (percent: number, resetsAt: string | null = "2026-12-07T12:00:00.000Z"): UsageWindow[] => [
    { kind: "session", percent, resetsAt },
    { kind: "weekly_all", percent: 10, resetsAt: null },
  ];
  const t0 = Date.parse("2026-12-07T10:00:00.000Z");

  test("pauses when a window reaches the threshold, and lifts it when usage falls", () => {
    const p = new PauseTracker(() => t0);
    expect(p.usage("a", session(84), 85)).toBeNull();
    expect(p.usage("a", session(87), 85)).toBe("paused");
    expect(p.get("a")).toEqual({
      kind: "threshold",
      reason: "usage is at 87% of the session window (pause threshold 85%)",
      resumesAtMs: Date.parse("2026-12-07T12:00:00.000Z"),
      window: "session",
    });
    expect(p.usage("a", session(88), 85)).toBeNull();
    expect(p.isPaused("b")).toBe(false);
    expect(p.usage("a", session(10), 85)).toBe("resumed");
    expect(p.isPaused("a")).toBe(false);
  });

  test("pauses on a rejected rate limit event until the reset time", () => {
    const p = new PauseTracker(() => t0);
    expect(p.rejected("a", { resetsAt: 1796644800, rateLimitType: "five_hour" })).toBe("paused");
    expect(p.get("a")).toEqual({ kind: "rejected", reason: "usage limit reached (five_hour window)", resumesAtMs: 1796644800_000, window: "session" });
    expect(p.rejected("a", { resetsAt: 1796644800, rateLimitType: "five_hour" })).toBeNull();
    expect(p.usage("a", session(5), 85)).toBeNull(); // low numbers do not lift a rejection
    expect(p.isPaused("a")).toBe(true);
    p.resume("a", false);
    expect(p.isPaused("a")).toBe(false);
  });

  test("a rejection upgrades a threshold pause", () => {
    const p = new PauseTracker(() => t0);
    p.usage("a", session(90), 85);
    expect(p.rejected("a", { rateLimitType: "seven_day" })).toBe("paused");
    expect(p.get("a")).toMatchObject({ kind: "rejected", resumesAtMs: null });
  });

  test("resume needs a pause", () => {
    expect(() => new PauseTracker().resume("a", true)).toThrow(/not paused/);
  });

  test("a manual resume is not undone by the next usage update, and expires at the reset", () => {
    let now = t0;
    const p = new PauseTracker(() => now);
    p.usage("a", session(87), 85);
    p.resume("a", true);
    expect(p.usage("a", session(88), 85)).toBeNull();
    expect(p.isPaused("a")).toBe(false);
    now = Date.parse("2026-12-07T12:00:01.000Z");
    expect(p.usage("a", session(88), 85)).toBe("paused");
  });

  test("a manual resume without a reset time lasts an hour", () => {
    let now = t0;
    const p = new PauseTracker(() => now);
    p.usage("a", session(87, null), 85);
    p.resume("a", true);
    now = t0 + 59 * 60_000;
    expect(p.usage("a", session(87, null), 85)).toBeNull();
    now = t0 + 61 * 60_000;
    expect(p.usage("a", session(87, null), 85)).toBe("paused");
  });

  test("an automatic resume sets no override, and a later rejection pauses despite an override", () => {
    const p = new PauseTracker(() => t0);
    p.usage("a", session(87), 85);
    p.resume("a", false);
    expect(p.usage("a", session(87), 85)).toBe("paused");
    p.resume("a", true);
    expect(p.rejected("a", { rateLimitType: "five_hour" })).toBe("paused");
  });
});

describe("fan-out approval", () => {
  test("asks when the new agent would reach the limit", () => {
    const l = limits({ fanOutApproval: 4 });
    const none = new Set<string>();
    expect(needsFanOutApproval(0, l, "master", none)).toBe(false);
    expect(needsFanOutApproval(2, l, "master", none)).toBe(false);
    expect(needsFanOutApproval(3, l, "master", none)).toBe(true);
    expect(needsFanOutApproval(7, l, "master", none)).toBe(true);
  });

  test("an approved role needs no approval, other roles still do", () => {
    const l = limits({ fanOutApproval: 4 });
    const always = new Set(["master"]);
    expect(needsFanOutApproval(5, l, "master", always)).toBe(false);
    expect(needsFanOutApproval(5, l, "planner", always)).toBe(true);
  });

  test("the limit is read at every decision", () => {
    const l = limits({ fanOutApproval: 4 });
    expect(needsFanOutApproval(3, l, "master", new Set())).toBe(true);
    l.fanOutApproval = 10;
    expect(needsFanOutApproval(3, l, "master", new Set())).toBe(false);
  });

  test("the reason names the spawner and the limit", () => {
    expect(fanOutReason("Master", 3, limits({ fanOutApproval: 4 }))).toBe("Master already has 3 open agents. Starting another needs your approval (fan-out limit 4).");
  });
});
