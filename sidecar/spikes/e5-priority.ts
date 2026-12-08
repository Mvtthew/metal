// Spike E5: priority of a user message pushed mid-tool. Usage: e5-priority.ts now|next|later|none
import { query } from "@anthropic-ai/claude-agent-sdk";
import { InputQueue, baseOptions, observe } from "./common";

const CWD = "/private/tmp/claude-502/s/734572389245/scratchpad/spike-cwd";
const prio = process.argv[2] ?? "none";
const t0 = Date.now();
const say = (...a: unknown[]) => console.log(`[${((Date.now() - t0) / 1000).toFixed(1)}s]`, ...a);
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const input = new InputQueue();
const q = query({ prompt: input, options: baseOptions("personal", { cwd: CWD, maxTurns: 6, tools: ["Bash"], permissionMode: "bypassPermissions", allowDangerouslySkipPermissions: true }) });
const hard = setTimeout(() => { say("HARD TIMEOUT"); q.close(); }, 90_000);
const pushRaw = (text: string, priority?: string) => {
  const msg: any = { type: "user", parent_tool_use_id: null, message: { role: "user", content: text }, ...(priority ? { priority } : {}) };
  const w = (input as any).waiters.shift();
  if (w) w({ value: msg, done: false }); else (input as any).items.push(msg);
};
let results = 0, sent = false, toolStart = 0;
(async () => {
  for await (const m of q) {
    if (m.type === "stream_event") continue;
    const a = m as any;
    if (m.type === "system" && /^(task_|background|thinking|status)/.test(a.subtype)) { if (a.subtype.startsWith("task_")) say(`${a.subtype} ${JSON.stringify(a.patch ?? a.status ?? "")}`); continue; }
    say(observe("personal", "E5", m).slice(0, 230));
    if (m.type === "result") results++;
  }
})();
pushRaw("Use Bash to run exactly: `echo begin; sleep 20; echo end`. Then reply with just: tool-done");
await sleep(7000);
say(`pushing message priority=${prio}`);
pushRaw("Reply with just the word: PING", prio === "none" ? undefined : prio);
const s = Date.now();
while (results < 2 && Date.now() - s < 70000) await sleep(300);
say(`results=${results}`);
clearTimeout(hard);
input.close(); q.close(); await sleep(500); process.exit(0);
