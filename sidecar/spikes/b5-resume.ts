// Spike B5: resume after the host process is killed mid-session.
//   bun run spikes/b5-resume.ts start      -> prints SESSION_ID=..., then SIGKILLs itself mid-turn
//   bun run spikes/b5-resume.ts resume ID  -> new process, options.resume = ID
import { query } from "@anthropic-ai/claude-agent-sdk";
import { InputQueue, baseOptions, log, observe } from "./common";

const account = "personal" as const;
const [mode, id] = process.argv.slice(2);

if (mode === "start") {
  const input = new InputQueue();
  const q = query({ prompt: input, options: baseOptions(account, { maxTurns: 1, includePartialMessages: true }) });
  input.push("Remember the code word 'heliotrope'. Reply with just: ok");
  let turn = 0;
  let deltas = 0;
  for await (const m of q) {
    if (m.type === "stream_event") {
      const ev = (m as any).event;
      if (turn === 1 && ev?.type === "content_block_delta" && ev.delta?.type === "text_delta" && ++deltas >= 3) {
        log(account, "second turn is streaming; SIGKILL self now");
        process.kill(process.pid, "SIGKILL");
      }
      continue;
    }
    log(account, observe(account, "B5", m));
    if (m.type === "result") {
      turn++;
      console.log(`SESSION_ID=${(m as any).session_id}`);
      input.push("Count slowly from 1 to 300, one number per line. No other text.");
    }
  }
} else if (mode === "resume" && id) {
  const q = query({
    prompt: "What was the code word? Reply with that one word only.",
    options: baseOptions(account, { maxTurns: 1, resume: id }),
  });
  let sid = "";
  let answer = "";
  for await (const m of q) {
    log(account, observe(account, "B5", m));
    if (m.type === "result") {
      sid = (m as any).session_id;
      answer = String((m as any).result);
    }
  }
  console.log(JSON.stringify({ resumed_id: id, session_id_after_resume: sid, same_id: sid === id, answer, context_present: /heliotrope/i.test(answer) }));
} else {
  console.error("usage: b5-resume.ts start | resume <session-id>");
  process.exit(2);
}
