import { beforeEach, expect, test } from "bun:test";
import { AgentSession, MASTER_COMPACT_HINT, MASTER_COMPACT_TOKENS } from "../src/agent";
import type { Orchestrator } from "../src/orchestrator";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { inputs, ROLE, sdk, until, useChat } from "./chat-harness";

// 1.4.0: Master's token cost. Auto-compact near 120k with a hint for the summary, results for an idle Master batched for a few
// seconds, and the context size of every agent's last turn in AgentInfo.

const chat = useChat();

beforeEach(() => {
  const roles = join(chat.project, ".metal", "roles");
  writeFileSync(join(roles, "master.md"), ROLE("master", "can_spawn: [worker, lead]\n", "spawn_agent, report_result, reply"));
  writeFileSync(join(roles, "lead.md"), ROLE("lead", "can_spawn: [worker]\n", "spawn_agent, report_result, reply"));
});

async function worker(o: Orchestrator, parent: AgentSession): Promise<AgentSession> {
  const c = (await o.spawnChild(parent, "worker", "do it")) as AgentSession;
  sdk.init(c, `sess-${c.info.id}`);
  return c;
}
async function report(c: AgentSession, text: string) {
  c.reportResult(text);
  sdk.result(c);
  await c.finished;
  await Bun.sleep(1);
}
const idleMaster = async (batchMs: number) => {
  const r = await chat.withMaster();
  sdk.result(r.master);
  r.master.resultBatchMs = batchMs;
  return r;
};
const timerOf = (a: AgentSession) => (a as any).batchTimer;

test("Master compacts at about 120k tokens and gets a hint for the summary; other roles keep the SDK default", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  const m = chat.queries.find((q) => q.owner === master)!.options;
  const k = chat.queries.find((q) => q.owner === w)!.options;
  // the SDK compacts 33,000 tokens below the window it is given (seen with getContextUsage): 120,000 asks for a window of 153,000
  expect(MASTER_COMPACT_TOKENS).toBe(120_000);
  expect(m.settings.autoCompactWindow).toBe(153_000);
  expect(m.settings.attribution).toEqual({ commit: "", pr: "" });
  const out = await m.hooks.PreCompact[0].hooks[0]({ hook_event_name: "PreCompact", trigger: "auto", custom_instructions: null }, undefined, { signal: new AbortController().signal });
  expect(out).toEqual({ systemMessage: MASTER_COMPACT_HINT });
  expect(MASTER_COMPACT_HINT).toContain("open agent");
  expect(k.settings.autoCompactWindow).toBeUndefined();
  expect(k.hooks.PreCompact).toBeUndefined();
});

test("two results within the batch time wake an idle Master once, in one input, each labelled", async () => {
  const { o, master } = await idleMaster(60);
  const w1 = await worker(o, master);
  const w2 = await worker(o, master);
  const before = inputs(master).length;
  await report(w1, "R1");
  expect(master.info.status).toBe("idle");
  expect(inputs(master).slice(before)).toEqual([]);
  await report(w2, "R2");
  expect(inputs(master).slice(before)).toEqual([]);
  await until("Master woken", () => inputs(master).length > before);
  expect(inputs(master).slice(before)).toEqual(["[Result from Worker #1 (reported)]\nR1\n\n[Result from Worker #2 (reported)]\nR2"]);
  expect(master.info.status).toBe("running");
  expect(timerOf(master)).toBeNull();
});

test("a user message does not wait for the batch: it goes with the results at once, and the timer is gone", async () => {
  const { o, master } = await idleMaster(60_000);
  const w1 = await worker(o, master);
  const before = inputs(master).length;
  await report(w1, "R1");
  expect(timerOf(master)).not.toBeNull();
  expect(inputs(master).slice(before)).toEqual([]);
  await o.sendToMaster("what is happening?");
  expect(inputs(master).slice(before)).toEqual(["[Result from Worker #1 (reported)]\nR1\n\nwhat is happening?"]);
  expect(timerOf(master)).toBeNull();
});

test("a result for a running Master is not delayed: no timer, and it goes out when the turn ends", async () => {
  const { o, master } = await chat.withMaster(); // first turn open
  master.resultBatchMs = 60_000;
  const w1 = await worker(o, master);
  const before = inputs(master).length;
  await report(w1, "R1");
  expect(timerOf(master)).toBeNull();
  sdk.result(master);
  expect(inputs(master).slice(before)).toEqual(["[Result from Worker #1 (reported)]\nR1"]);
});

test("a question or note for an idle Master is not batched either", async () => {
  const { master } = await idleMaster(60_000);
  const before = inputs(master).length;
  master.receiveNote("Not delivered: X has ended. message_agent reopens it.");
  expect(inputs(master).slice(before)).toEqual(["[Not delivered: X has ended. message_agent reopens it.]"]);
  expect(timerOf(master)).toBeNull();
});

test("only Master is batched: a Leader's idle wake by a result is at once", async () => {
  const { o, master } = await idleMaster(60_000);
  const lead = (await o.spawnChild(master, "lead", "lead it")) as AgentSession;
  sdk.init(lead, "sl");
  lead.resultBatchMs = 60_000;
  const w = await worker(o, lead);
  sdk.result(lead);
  expect(lead.info.status).toBe("idle");
  const before = inputs(lead).length;
  await report(w, "R1");
  expect(inputs(lead).slice(before)).toEqual(["[Result from Worker #1 (reported)]\nR1"]);
  expect(timerOf(lead)).toBeNull();
});

test("the context size of an agent's last turn is input + cache read + cache creation of its last model message", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  expect(w.info.contextTokens).toBeNull();
  const msg = (id: string, usage: unknown) => ({ type: "assistant", parent_tool_use_id: null, message: { id, content: [{ type: "text", text: "hi" }], usage } });
  (w as any).handle(msg("m1", { input_tokens: 5, cache_read_input_tokens: 1000, cache_creation_input_tokens: 100, output_tokens: 7 }));
  (w as any).handle(msg("m2", { input_tokens: 2, cache_read_input_tokens: 83_000, cache_creation_input_tokens: 1210, output_tokens: 9 }));
  expect(w.info.contextTokens).toBeNull(); // updated when the turn ends
  const events = chat.events.length;
  sdk.result(w);
  expect(w.info.contextTokens).toBe(84_212);
  expect(chat.events.slice(events).some((e) => e.event === "agent.updated" && e.agent.id === w.info.id && e.agent.contextTokens === 84_212)).toBe(true);
  // a turn with no usage keeps the last figure
  sdk.result(w);
  expect(w.info.contextTokens).toBe(84_212);
});

test("the result head for Master is 600 characters (limit 1,000): the two-line summary, the cut marker and the closed line stay", async () => {
  const { o, master } = await idleMaster(0);
  const w = await worker(o, master);
  const long = ["Summary line one.", "Summary line two.", ...Array.from({ length: 200 }, (_, i) => `detail ${i}`)].join("\n");
  expect(long.length).toBeGreaterThan(1000);
  await report(w, long);
  const got = (inputs(master).at(-1) as string).slice("[Result from Worker #1 (reported)]\n".length);
  const [head, note] = got.split("\n\n");
  expect(head!.length).toBeLessThanOrEqual(600);
  expect(head!.length).toBeGreaterThan(300);
  expect(head).toStartWith("Summary line one.\nSummary line two.\n");
  expect(note).toBe(`[Cut. ${long.length.toLocaleString("en-US")} characters in all; the full text is artifact results/${w.info.id}-worker-1.md (artifact_get).]`);
});
