import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { PriceBook } from "../src/prices";
import { Store } from "../src/store";
import { UsageTracker, type AgentRef } from "../src/usage";
import { UsageReports } from "../src/usage-report";
import type { Ledger } from "../src/usage-ledger";
import type { Event } from "../src/protocol";

/** A project with a store, a usage tracker and reports, on a clock the test sets. */
export function makeProject(
  base: string,
  name: string,
  ledger: Ledger | null,
  opts: { session?: (account: string) => { percent: number; resetsAt: string | null } | null } = {},
) {
  const dir = join(base, name);
  mkdirSync(dir, { recursive: true });
  const store = new Store(dir);
  const clock = { t: Date.parse("2026-12-07T12:00:00") };
  const events: Event[] = [];
  const logs: string[] = [];
  const prices = new PriceBook({ project: () => dir, log: (_l, m) => logs.push(m), now: () => clock.t });
  const tracker = new UsageTracker({
    db: store.database,
    project: dir,
    runId: store.runId,
    runNumber: store.runNumber,
    prices,
    emit: (e) => events.push(e),
    log: (_l, m) => logs.push(m),
    ledger: () => ledger,
    workflowName: (id) => (id === "w1" ? "feature-build" : null),
    sessionUsage: opts.session,
    now: () => clock.t,
    throttleMs: 0,
  });
  const reports = new UsageReports({
    db: store.database,
    project: dir,
    runId: store.runId,
    prices,
    ledger: () => ledger,
    syncNow: () => tracker.syncNow(),
    localRuns: () => store.allRuns(),
    pauseAtPercent: () => 85,
    roleTitle: (role) => (role === "developer" ? "Developer" : null),
    accountNames: () => ["personal", "work"],
    log: (_l, m) => logs.push(m),
  });
  let seq = 0;
  const counters = new Map<string, { i: number; o: number; cr: number; cw: number; cost: number }>();
  /**
   * Records a turn of `agent` that used `tokens` of one model (cumulative per agent and model, as the SDK reports).
   * `cost` is the SDK's cost of those tokens.
   */
  const turn = (agent: AgentRef, model: string, tokens: { i?: number; o?: number; cr?: number; cw?: number }, cost = 0.01, uuid?: string) => {
    const key = `${agent.id}\u0000${model}`;
    const c = counters.get(key) ?? { i: 0, o: 0, cr: 0, cw: 0, cost: 0 };
    c.i += tokens.i ?? 0;
    c.o += tokens.o ?? 0;
    c.cr += tokens.cr ?? 0;
    c.cw += tokens.cw ?? 0;
    c.cost += cost;
    counters.set(key, c);
    return tracker.recordResult(agent, {
      type: "result",
      subtype: "success",
      uuid: uuid ?? `${name}-${store.runId}-${agent.id}-${clock.t}-${model}-${seq++}`,
      duration_ms: 1000,
      modelUsage: {
        [model]: {
          inputTokens: c.i,
          outputTokens: c.o,
          cacheReadInputTokens: c.cr,
          cacheCreationInputTokens: c.cw,
          webSearchRequests: 0,
          costUSD: c.cost,
          costBasis: "list",
        },
      },
    });
  };
  return { dir, store, clock, events, logs, prices, tracker, reports, turn };
}

export const agentRef = (id: string, name: string, role: string, account: string): AgentRef => ({ id, name, role, account, workflowRun: null, model: "sonnet" });

/** Local noon of a date, as epoch ms. */
export const noon = (date: string) => Date.parse(`${date}T12:00:00`);
