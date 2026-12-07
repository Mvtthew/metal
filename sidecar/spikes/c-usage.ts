// Spike C: usage visibility per account.
// 1. Send "/usage" as a prompt and look for a usage report (text + structured `usage_report`).
// 2. Call the experimental control request behind /usage.
// Identity strings from accountInfo() are scrubbed in-process before anything is printed.
import { query } from "@anthropic-ai/claude-agent-sdk";
import { type Account, InputQueue, baseOptions, log, observe } from "./common";

async function run(account: Account) {
  const input = new InputQueue();
  const q = query({ prompt: input, options: baseOptions(account, { maxTurns: 1 }) });
  const info = await q.accountInfo();
  const secrets = [info.email, info.organization].filter((s): s is string => !!s && s.length > 2);
  const scrub = (s: string) => {
    let out = s;
    for (const x of secrets) out = out.split(x).join("<redacted>");
    return out.replace(/[\w.+-]+@[\w-]+\.[\w.-]+/g, "<email>");
  };

  const commands = await q.supportedCommands();
  log(account, `supportedCommands includes usage: ${commands.some((c: any) => c.name === "usage")}`);

  input.push("/usage");
  const out: any = { account, messages: [] as string[] };
  for await (const m of q) {
    const any = m as any;
    if (m.type === "system" && any.subtype === "init") {
      observe(account, "C", m);
      out.slash_commands_has_usage = (any.slash_commands ?? []).includes("usage");
      continue;
    }
    if (m.type === ("rate_limit_event" as any)) {
      observe(account, "C", m);
      out.messages.push("rate_limit_event");
      continue;
    }
    out.messages.push(`${m.type}${any.subtype ? "/" + any.subtype : ""}`);
    if (m.type === "assistant") {
      const text = (any.message?.content ?? []).map((b: any) => (b.type === "text" ? b.text : "")).join("");
      out.assistant_model = any.message?.model;
      out._text = text;
      // Only the plan lines; the rest of the text is a scan of local transcripts (project names).
      out.assistant_text_lines = scrub(text).split("\n").filter((l) => /^Current |subscription/.test(l.trim()));
      out.assistant_text_total_lines = text.split("\n").length;
      out.has_usage_report_field = "usage_report" in any;
      if (any.usage_report) {
        out.usage_report_keys = Object.keys(any.usage_report);
        out.usage_report_rate_limits = JSON.parse(scrub(JSON.stringify(any.usage_report.rate_limits)));
        out.usage_report_session = { total_cost_usd: any.usage_report.session?.total_cost_usd, models: Object.keys(any.usage_report.session?.model_usage ?? {}) };
      }
    }
    if (m.type === "user") out.user_echo = scrub(JSON.stringify(any.message?.content)).slice(0, 300);
    if (m.type === "result") {
      out.result = { subtype: any.subtype, num_turns: any.num_turns, total_cost_usd: any.total_cost_usd, result_equals_assistant_text: String(any.result ?? "").trim() === String(out._text ?? "").trim() };
      // Control request must be sent while the message loop is still open:
      // leaving the for-await closes the query ("Query closed before response received").
      try {
        const u: any = await q.usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET({ skipBehaviors: true });
        out.control_usage = {
          keys: Object.keys(u),
          subscription_type: u.subscription_type,
          rate_limits_available: u.rate_limits_available,
          rate_limits: JSON.parse(scrub(JSON.stringify(u.rate_limits ?? null))),
        };
      } catch (e) {
        out.control_usage_error = scrub((e as Error).message);
      }
      break;
    }
  }
  input.close();
  q.close();
  delete out._text;
  return out;
}

const which = (process.argv[2] as Account | undefined) ?? undefined;
const accounts: Account[] = which ? [which] : ["personal", "work"];
for (const a of accounts) {
  console.log(JSON.stringify(await run(a), null, 1));
}
