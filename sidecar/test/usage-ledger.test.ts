import { Database } from "bun:sqlite";
import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import type { Event } from "../src/protocol";
import { Ledger, ledgerPath } from "../src/usage-ledger";
import { agentRef, makeProject } from "./usage-fakes";

let base: string;
let saved: Record<string, string | undefined>;
const spies: { mockRestore(): void }[] = [];
const ENV = ["METAL_CONFIG_DIR", "METAL_PRICES_FILE", "METAL_REGISTRY_FILE"];

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-ledger-"));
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

const count = (db: Database, table: string) => (db.query(`SELECT COUNT(*) AS n FROM ${table}`).get() as { n: number }).n;
const DEV = agentRef("a1.2", "Developer #1", "developer", "personal");

test("the ledger is in the config folder, and a sync copies rows, runs, line commits and line edits once", () => {
  expect(ledgerPath()).toBe(join(base, "config", "usage.db"));
  const ledger = new Ledger();
  const p = makeProject(base, "harbor", ledger);
  p.turn(DEV, "claude-sonnet-5-5", { i: 10 });
  p.turn(DEV, "claude-sonnet-5-5", { i: 10 });
  p.store.setRunTitleOnce("Rate limiting");
  const db = p.store.database;
  db.query("INSERT INTO line_commits (hash, kind, run_id, agent_id, agent_name, role, branch, at, day, added, removed, files, subject) VALUES ('h1', 'agent', 'run-1', 'a1.2', 'Developer #1', 'developer', 'metal/run-1/developer-1', 1, '2026-12-07', 5, 1, 2, 'x')").run();
  db.query("INSERT INTO line_edits (run_id, agent_id, agent_name, role, path, added, removed, at, day) VALUES ('run-1', 'a1.3', 'Tester #1', 'tester', 'a.txt', 3, 0, 1, '2026-12-07')").run();
  p.tracker.syncNow();
  expect([count(ledger.db, "turns"), count(ledger.db, "runs"), count(ledger.db, "line_commits"), count(ledger.db, "line_edits")]).toEqual([2, 1, 1, 1]);
  expect(ledger.db.query("SELECT title FROM runs").get()).toEqual({ title: "Rate limiting" });
  // Repeating changes nothing; a new row is copied alone; a title set later reaches the ledger.
  ledger.sync(p.dir, db);
  ledger.sync(p.dir, db);
  expect(count(ledger.db, "turns")).toBe(2);
  p.turn(DEV, "claude-sonnet-5-5", { i: 10 });
  ledger.sync(p.dir, db);
  expect(count(ledger.db, "turns")).toBe(3);
  expect(count(ledger.db, "line_commits")).toBe(1);
  p.store.close();
  ledger.close();
});

test("a second project is kept apart by its path; two projects with the same agent id do not collide", () => {
  const ledger = new Ledger();
  const a = makeProject(base, "harbor", ledger);
  const b = makeProject(base, "tidepool", ledger);
  a.turn(DEV, "claude-sonnet-5-5", { i: 10 });
  b.turn(DEV, "claude-sonnet-5-5", { i: 20 });
  a.tracker.syncNow();
  b.tracker.syncNow();
  expect(ledger.db.query("SELECT project, input FROM turns ORDER BY input").all()).toEqual([
    { project: a.dir, input: 10 },
    { project: b.dir, input: 20 },
  ]);
  expect(ledger.projects()).toEqual([a.dir, b.dir].sort());
  // Reopening the ledger file (another window) sees the same rows and does not copy them again.
  const again = new Ledger();
  again.sync(a.dir, a.store.database);
  expect(count(again.db, "turns")).toBe(2);
  again.close();
  a.store.close();
  b.store.close();
  ledger.close();
});

test("samples older than 30 days are deleted when the ledger is opened; pauses open when a sidecar died are closed", () => {
  const first = new Ledger();
  first.recordSample("personal", "session", Date.now() - 31 * 86_400_000, 10);
  first.recordSample("personal", "session", Date.now() - 86_400_000, 20);
  const open = first.startPause("/p", "personal", "session", "r", Date.now() - 1000, null);
  first.startPause("/other", "personal", "session", "r", Date.now() - 1000, null);
  first.close();
  const second = new Ledger();
  expect(count(second.db, "limit_samples")).toBe(1);
  second.closeOpenPauses("/p", 42);
  expect(second.db.query("SELECT ended_at FROM limit_pauses WHERE id = ?").get(open)).toEqual({ ended_at: 42 });
  expect(second.db.query("SELECT COUNT(*) AS n FROM limit_pauses WHERE ended_at IS NULL").get()).toEqual({ n: 1 });
  second.close();
});

test("a ledger that fails only logs: recording goes on, and the next sync repairs it", () => {
  let broken = true;
  const real = new Ledger();
  const flaky = { db: real.db, projects: () => real.projects(), sync: (project: string, db: Database) => (broken ? (() => { throw new Error("database is locked"); })() : real.sync(project, db)) } as unknown as Ledger;
  const p = makeProject(base, "harbor", flaky);
  expect(p.turn(DEV, "claude-sonnet-5-5", { i: 10 }).tokens).toBe(10);
  p.tracker.syncNow();
  p.tracker.syncNow();
  expect(p.logs.filter((l) => l.includes("usage ledger not written: database is locked"))).toHaveLength(1); // once a minute, not on every try
  expect(count(real.db, "turns")).toBe(0);
  expect(p.tracker.snapshot().run.totals.input).toBe(10); // the figure is kept
  broken = false;
  p.tracker.scheduleSync();
  p.tracker.syncNow();
  expect(count(real.db, "turns")).toBe(1);
  p.store.close();
  real.close();
});

const ROLE = (name: string) => `---\nname: ${name}\nmodel: claude-haiku-5-5\ntools: [Read]\nmetal_tools: [report_result]\n---\nYou are ${name}.\n`;

test("an unwritable ledger folder is a warning when a project runs; the turn is recorded all the same", async () => {
  const project = join(base, "project");
  mkdirSync(join(project, ".metal", "roles"), { recursive: true });
  writeFileSync(join(project, ".metal", "roles", "master.md"), ROLE("master"));
  writeFileSync(join(base, "config-is-a-file"), "x");
  mkdirSync(join(base, "accounts"), { recursive: true });
  // Accounts come from the config folder, so the folder is real; the ledger is made unopenable by a directory in the way of its file.
  mkdirSync(join(base, "config"), { recursive: true });
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  mkdirSync(join(base, "config", "usage.db"));
  spies.push(spyOn(AgentSession.prototype as any, "openSession").mockImplementation(() => ({ [Symbol.asyncIterator]: () => ({ next: () => new Promise<never>(() => {}) }), close() {}, interrupt: async () => {} })));
  const events: Event[] = [];
  const o = new Orchestrator((e) => events.push(e), {
    probe: async (_a, s) => {
      s.ok = true;
      s.checked = true;
    },
    throttle: { usageMs: 10_000, syncMs: 10, gitPollMs: { idle: 60_000, busy: 60_000 } },
  });
  o.openProject(project);
  await o.ready();
  await o.sendToMaster("hello");
  const master = ((o as any).agents as Map<string, AgentSession>).get("a1.1")!;
  (master as any).handle({ type: "result", subtype: "success", uuid: "u1", modelUsage: { "claude-haiku-5-5": { inputTokens: 5, outputTokens: 5, cacheReadInputTokens: 0, cacheCreationInputTokens: 0, webSearchRequests: 0, costUSD: 0.001, costBasis: "list" } } });
  expect(master.events.at(-1)!.text).toMatch(/^Turn 1 · 10 tokens/);
  await Bun.sleep(60);
  expect(o.snapshot().usage!.run.totals.input).toBe(5);
  const warns = events.filter((e) => e.event === "log" && e.level === "warn" && e.message.includes("usage ledger not opened"));
  expect(warns.length).toBeGreaterThanOrEqual(1);
  expect(warns.length).toBeLessThanOrEqual(1); // retried at most once a minute
  o.shutdown();
});
