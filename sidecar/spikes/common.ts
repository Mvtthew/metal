// Shared helpers for the spikes. Nothing here prints identifying account data.
import { appendFileSync, mkdirSync } from "node:fs";
import type { Options, SDKMessage, SDKUserMessage } from "@anthropic-ai/claude-agent-sdk";

export type Account = "personal" | "work";

export const CONFIG_DIRS: Record<Account, string> = {
  personal: "/Users/mat/.claude",
  work: "/Users/mat/.claude-work",
};

export const SCRATCH = "/private/tmp/claude-502/s/898162802480/scratchpad";
export const CWD = `${SCRATCH}/cwd`;
export const MODEL = process.env.SPIKE_MODEL ?? "claude-haiku-5-5";

mkdirSync(CWD, { recursive: true });

const ENV_ALLOWLIST = ["PATH", "HOME", "TMPDIR", "LANG", "USER", "SHELL"] as const;

/** Explicit allowlist. Never ANTHROPIC_API_KEY, ANTHROPIC_AUTH_TOKEN or CLAUDE_CODE_USE_*. */
export function buildEnv(account: Account, extra: Record<string, string> = {}): Record<string, string> {
  const env: Record<string, string> = {};
  for (const key of ENV_ALLOWLIST) {
    const v = process.env[key];
    if (v !== undefined) env[key] = v;
  }
  env.CLAUDE_CONFIG_DIR = CONFIG_DIRS[account];
  for (const [k, v] of Object.entries(extra)) {
    if (/^ANTHROPIC_(API_KEY|AUTH_TOKEN)$/.test(k) || k.startsWith("CLAUDE_CODE_USE_")) {
      throw new Error(`refusing to pass ${k}`);
    }
    env[k] = v;
  }
  return env;
}

export function baseOptions(account: Account, over: Partial<Options> = {}): Options {
  return {
    model: MODEL,
    cwd: CWD,
    settingSources: [],
    env: buildEnv(account),
    maxTurns: 2,
    tools: [],
    strictMcpConfig: true,
    ...over,
  };
}

/** Push-style async iterable used as the streaming-input prompt. */
export class InputQueue implements AsyncIterable<SDKUserMessage> {
  private items: SDKUserMessage[] = [];
  private waiters: ((r: IteratorResult<SDKUserMessage>) => void)[] = [];
  private closed = false;

  push(text: string) {
    const msg: SDKUserMessage = {
      type: "user",
      message: { role: "user", content: text },
      parent_tool_use_id: null,
    } as SDKUserMessage;
    const w = this.waiters.shift();
    if (w) w({ value: msg, done: false });
    else this.items.push(msg);
  }

  close() {
    this.closed = true;
    for (const w of this.waiters.splice(0)) w({ value: undefined as never, done: true });
  }

  [Symbol.asyncIterator](): AsyncIterator<SDKUserMessage> {
    return {
      next: () => {
        const item = this.items.shift();
        if (item) return Promise.resolve({ value: item, done: false });
        if (this.closed) return Promise.resolve({ value: undefined as never, done: true });
        return new Promise((resolve) => this.waiters.push(resolve));
      },
    };
  }
}

const t0 = Date.now();
export const elapsed = () => `${((Date.now() - t0) / 1000).toFixed(1)}s`;
export function log(tag: string, ...rest: unknown[]) {
  console.log(`[${elapsed()}] [${tag}]`, ...rest);
}

export function assistantText(m: SDKMessage): string {
  if (m.type !== "assistant") return "";
  const content = (m as any).message?.content;
  if (!Array.isArray(content)) return "";
  return content
    .map((b: any) => (b.type === "text" ? b.text : b.type === "tool_use" ? `<tool_use ${b.name} ${JSON.stringify(b.input)}>` : `<${b.type}>`))
    .join("");
}

export class ApiKeyInUse extends Error {}

/**
 * Per-message bookkeeping shared by all spikes:
 * - billing guard: throws if init reports an apiKeySource other than "none"
 * - records rate_limit_event payloads (non-identifying) to a JSONL file per account
 * Returns a one-line summary safe to print.
 */
export function observe(account: Account, spike: string, m: SDKMessage): string {
  const any = m as any;
  if (m.type === "system" && any.subtype === "init") {
    if (any.apiKeySource !== "none") {
      throw new ApiKeyInUse(`apiKeySource=${any.apiKeySource} on ${account}`);
    }
    return `init apiKeySource=${any.apiKeySource} model=${any.model} effort=${any.effort} permissionMode=${any.permissionMode} cc=${any.claude_code_version} tools=${JSON.stringify(any.tools)} mcp=${JSON.stringify((any.mcp_servers ?? []).map((s: any) => `${s.name}:${s.status}`))} session=${any.session_id}`;
  }
  if (m.type === ("rate_limit_event" as any)) {
    appendFileSync(
      `${SCRATCH}/rate_limit_events.jsonl`,
      JSON.stringify({ account, spike, at: new Date().toISOString(), rate_limit_info: any.rate_limit_info }) + "\n",
    );
    return `rate_limit_event ${JSON.stringify(any.rate_limit_info)}`;
  }
  if (m.type === "assistant") {
    const err = any.error ? ` error=${any.error}` : "";
    return `assistant${err}: ${assistantText(m).slice(0, 300).replace(/\n/g, "\\n")}`;
  }
  if (m.type === "result") {
    return `result subtype=${any.subtype} is_error=${any.is_error} num_turns=${any.num_turns} stop_reason=${any.stop_reason} cost=${any.total_cost_usd} result=${JSON.stringify(String(any.result ?? "").slice(0, 200))}`;
  }
  if (m.type === "user") {
    const c = any.message?.content;
    const s = typeof c === "string" ? c : JSON.stringify(c);
    return `user: ${String(s).slice(0, 200)}`;
  }
  if (m.type === "system") return `system/${any.subtype}${any.state ? ` state=${any.state}` : ""}${any.status ? ` status=${any.status}` : ""}`;
  return `${m.type}${any.subtype ? `/${any.subtype}` : ""}`;
}
