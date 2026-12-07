// Spike B2: interrupt() mid-turn, then keep using the same session.
import { query } from "@anthropic-ai/claude-agent-sdk";
import { InputQueue, baseOptions, log, observe } from "./common";

const account = "work" as const;
const input = new InputQueue();
const q = query({
  prompt: input,
  options: baseOptions(account, { maxTurns: 1, includePartialMessages: true }),
});

input.push("Count slowly from 1 to 200, one number per line. No other text.");

let interrupted = false;
let deltas = 0;
let partialText = "";
const results: any[] = [];

for await (const m of q) {
  if (m.type === "stream_event") {
    const ev = (m as any).event;
    if (ev?.type === "content_block_delta" && ev.delta?.type === "text_delta") {
      deltas++;
      partialText += ev.delta.text;
      if (!interrupted && deltas >= 3) {
        interrupted = true;
        log(account, `calling interrupt() after ${deltas} text deltas`);
        q.interrupt().then(
          (r) => log(account, `interrupt() resolved: ${JSON.stringify(r)}`),
          (e) => log(account, `interrupt() rejected: ${e?.message}`),
        );
      }
    }
    continue;
  }
  log(account, observe(account, "B2", m));
  if (m.type === "result") {
    results.push({ subtype: (m as any).subtype, is_error: (m as any).is_error, stop_reason: (m as any).stop_reason, result: String((m as any).result ?? "").slice(0, 60) });
    if (results.length === 1) {
      input.push("Reply with the single word: alive");
    } else {
      input.close();
    }
  }
}
const lines = partialText.trim().split("\n").length;
console.log(JSON.stringify({ lines_streamed_before_stop: lines, reached_200: /\b200\b/.test(partialText), results }));
