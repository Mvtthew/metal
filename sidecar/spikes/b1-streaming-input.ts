// Spike B1: streaming input. One session, async-iterable prompt, two messages, two answers.
import { query } from "@anthropic-ai/claude-agent-sdk";
import { InputQueue, baseOptions, log, observe } from "./common";

const account = "personal" as const;
const input = new InputQueue();
const q = query({ prompt: input, options: baseOptions(account, { maxTurns: 1 }) });

input.push("Remember the number 41. Reply with just: ok");
const sessionIds = new Set<string>();
const answers: string[] = [];

for await (const m of q) {
  log(account, observe(account, "B1", m));
  if ((m as any).session_id) sessionIds.add((m as any).session_id);
  if (m.type === "result") {
    answers.push(String((m as any).result));
    if (answers.length === 1) {
      // Session is still open: the input iterable has not ended.
      input.push("What is that number plus one? Reply with digits only.");
    } else {
      input.close();
    }
  }
}
console.log(JSON.stringify({ answers, distinct_session_ids: sessionIds.size, second_answer_uses_context: answers[1]?.includes("42") }));
