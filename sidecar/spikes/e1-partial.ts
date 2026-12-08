// Spike E1: includePartialMessages event sequence with text -> tool_use -> text.
import { query } from "@anthropic-ai/claude-agent-sdk";
import { InputQueue, baseOptions, log, observe } from "./common";

const CWD = "/private/tmp/claude-502/s/734572389245/scratchpad/spike-cwd";
const input = new InputQueue();
const q = query({
  prompt: input,
  options: baseOptions("personal", { cwd: CWD, maxTurns: 3, includePartialMessages: true, ...(process.env.THINK ? { thinking: (process.env.THINK === "adaptive" ? { type: "adaptive" } : { type: "enabled", budgetTokens: 2000 }) as any } : {}), tools: ["Bash"], permissionMode: "bypassPermissions", allowDangerouslySkipPermissions: true }),
});
const timer = setTimeout(() => { log("e1", "TIMEOUT"); q.close(); }, 90_000);
input.push(process.env.PROMPT ?? "First write one sentence saying what you will do, then call Bash with `echo hi`, then after the result write one sentence saying you are done.");

const seq: string[] = [];
const seen = new Set<string>();
for await (const m of q) {
  const a = m as any;
  if (m.type === "stream_event") {
    const ev = a.event;
    const d = ev.delta?.type ? `/${ev.delta.type}` : "";
    const idx = ev.index !== undefined ? `#${ev.index}` : "";
    const cb = ev.content_block?.type ? `(${ev.content_block.type})` : "";
    const extra = ev.type === "message_start" ? ` id=${ev.message?.id}` : "";
    if (process.env.RAW && (ev.type==="message_start"||ev.type==="content_block_start"||(ev.type==="content_block_delta"&&!seen.has(ev.delta.type+ev.index)))) { seen.add(ev.delta?.type+ev.index); console.log("RAW", JSON.stringify(a).slice(0,400)); }
    seq.push(`${ev.type}${idx}${cb}${d}${extra} parent=${JSON.stringify(a.parent_tool_use_id)}`);
    continue;
  }
  if (m.type === "assistant") {
    seq.push(`ASSISTANT msgid=${a.message.id} blocks=${a.message.content.map((b: any) => b.type).join(",")} parent=${JSON.stringify(a.parent_tool_use_id)} uuid=${a.uuid} stop=${a.message.stop_reason}`);
    continue;
  }
  seq.push(observe("personal", "E1", m).slice(0, 120));
  if (m.type === "result") input.close();
}
clearTimeout(timer);
// collapse consecutive content_block_delta lines
const out: string[] = [];
for (const s of seq) {
  const prev = out[out.length - 1];
  if (prev && s.startsWith("content_block_delta") && prev.replace(/ x\d+$/, "") === s) {
    const n = Number(prev.match(/ x(\d+)$/)?.[1] ?? 1) + 1;
    out[out.length - 1] = s + ` x${n}`;
  } else out.push(s);
}
console.log(out.join("\n"));
