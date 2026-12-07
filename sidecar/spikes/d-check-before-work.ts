// Spike D: "check before work" start order for the billing guard.
//   bun run spikes/d-check-before-work.ts [personal|work]
// Per account:
//   1. Open a streaming-input session with a role system prompt and tools; send NO prompt.
//      Try control requests (accountInfo, initializationResult, mcpServerStatus, experimental usage).
//   2. Send "/usage" as the FIRST message: expect init (apiKeySource) + usage report, zero model turns.
//   3. Only then send the real task in the same session; check role prompt, tools and context.
//   4. Control session: the same task without "/usage" first, to compare prompt token counts.
// Identity strings are never printed.
import { query } from "@anthropic-ai/claude-agent-sdk";
import { type Account, InputQueue, baseOptions, log, observe } from "./common";

const ROLE_PROMPT = "You are the 'reviewer' role in a test harness. The role word is quartz. Answer in one short line.";
const TASK =
  "Reply in exactly this form: role=<the role word>; prior=<YES if this conversation contains any message, command or command output before this message, otherwise NO>";

const withTimeout = <T>(p: Promise<T>, ms = 10_000) =>
  Promise.race([
    p.then((v) => ({ ok: true as const, v })),
    new Promise<{ ok: false; err: string }>((r) => setTimeout(() => r({ ok: false, err: `no reply in ${ms} ms` }), ms)),
  ]).catch((e) => ({ ok: false as const, err: String((e as Error).message).slice(0, 120) }));

function opts(account: Account) {
  return baseOptions(account, { maxTurns: 1, systemPrompt: ROLE_PROMPT, tools: ["Bash", "Read"] });
}

function tokens(m: any) {
  const u = m.usage ?? {};
  const total = (u.input_tokens ?? 0) + (u.cache_creation_input_tokens ?? 0) + (u.cache_read_input_tokens ?? 0);
  return { prompt_tokens_total: total, output_tokens: u.output_tokens, models: Object.keys(m.modelUsage ?? {}) };
}

async function checkFirst(account: Account) {
  const out: any = { account, before_any_prompt: {} };
  const input = new InputQueue();
  const q = query({ prompt: input, options: opts(account) });

  // --- 1. zero prompts sent ---
  const ai = await withTimeout(q.accountInfo());
  out.before_any_prompt.accountInfo = ai.ok
    ? { ok: true, keys: Object.keys(ai.v).sort(), apiKeySource: (ai.v as any).apiKeySource, tokenSource: (ai.v as any).tokenSource, subscriptionType: ai.v.subscriptionType, apiProvider: ai.v.apiProvider }
    : ai;
  const ir = await withTimeout(q.initializationResult());
  out.before_any_prompt.initializationResult = ir.ok
    ? { ok: true, has_apiKeySource: "apiKeySource" in (ir.v as any), account_keys: Object.keys((ir.v as any).account ?? {}).sort() }
    : ir;
  const ms = await withTimeout(q.mcpServerStatus());
  out.before_any_prompt.mcpServerStatus = ms.ok ? { ok: true, servers: (ms.v as any[]).length } : ms;
  const us = await withTimeout(q.usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET({ skipBehaviors: true }));
  out.before_any_prompt.usage_control = us.ok
    ? {
        ok: true,
        subscription_type: (us.v as any).subscription_type,
        rate_limits_available: (us.v as any).rate_limits_available,
        five_hour: (us.v as any).rate_limits?.five_hour?.utilization,
        seven_day: (us.v as any).rate_limits?.seven_day?.utilization,
      }
    : us;

  // --- 2. "/usage" first, 3. real task second ---
  input.push("/usage");
  let phase: "usage" | "task" = "usage";
  const seq: string[] = [];
  for await (const m of q) {
    const any = m as any;
    const line = observe(account, "D", m); // throws if init.apiKeySource !== "none" -> task is never sent
    const kind = `${m.type}${any.subtype ? "/" + any.subtype : ""}`;
    seq.push(`${phase}:${kind}`);
    if (m.type === "system" && any.subtype === "init") {
      out[`${phase}_init`] = { apiKeySource: any.apiKeySource, model: any.model, tools: any.tools, session: any.session_id };
    } else if (m.type === "assistant" && phase === "usage") {
      const limits = any.usage_report?.rate_limits?.limits ?? null;
      out.usage_report = { model: any.message?.model, has_usage_report: !!any.usage_report, limits: limits?.map((l: any) => [l.kind, l.percent]) };
    } else if (m.type === "assistant") {
      log(account, line);
    } else if (m.type === "result" && phase === "usage") {
      out.usage_result = { subtype: any.subtype, num_turns: any.num_turns, total_cost_usd: any.total_cost_usd, ...tokens(any) };
      phase = "task";
      input.push(TASK);
    } else if (m.type === "result") {
      out.task_result = { subtype: any.subtype, num_turns: any.num_turns, answer: String(any.result).slice(0, 120), ...tokens(any) };
      // getContextUsage is a free control request; shows what the model's context holds.
      const cu = await withTimeout(q.getContextUsage({ detail: "summary" }));
      if (cu.ok) out.context_categories = ((cu.v as any).categories ?? []).map((c: any) => [c.name, c.tokens]);
      break;
    }
  }
  out.message_sequence = seq;
  input.close();
  q.close();
  return out;
}

async function control(account: Account) {
  const input = new InputQueue();
  const q = query({ prompt: input, options: opts(account) });
  input.push(TASK);
  const out: any = {};
  for await (const m of q) {
    const any = m as any;
    observe(account, "D-control", m);
    if (m.type === "system" && any.subtype === "init") out.tools = any.tools;
    if (m.type === "result") {
      out.result = { answer: String(any.result).slice(0, 120), ...tokens(any) };
      const cu = await withTimeout(q.getContextUsage({ detail: "summary" }));
      if (cu.ok) out.context_categories = ((cu.v as any).categories ?? []).map((c: any) => [c.name, c.tokens]);
      break;
    }
  }
  input.close();
  q.close();
  return out;
}

const which = process.argv[2] as Account | undefined;
for (const account of which ? [which] : (["personal", "work"] as Account[])) {
  const a = await checkFirst(account);
  const c = await control(account);
  console.log(
    JSON.stringify(
      {
        ...a,
        control_without_usage: c,
        compare: {
          same_session_for_both_messages: a.usage_init?.session === a.task_init?.session,
          tools_same_as_control: JSON.stringify(a.task_init?.tools) === JSON.stringify(c.tools),
          prompt_token_delta_vs_control: (a.task_result?.prompt_tokens_total ?? NaN) - (c.result?.prompt_tokens_total ?? NaN),
        },
      },
      null,
      1,
    ),
  );
}
