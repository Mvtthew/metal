// Spike E4: resume with changed tools / system prompt. Usage: e4-resume-options.ts start | resume <id> [snapshotfalse] | idle <id>
import { query } from "@anthropic-ai/claude-agent-sdk";
import { InputQueue, baseOptions, log, observe } from "./common";

const CWD = "/private/tmp/claude-502/s/734572389245/scratchpad/spike-cwd";
const [mode, id, flag] = process.argv.slice(2);
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const preset = (append?: string, snapshot?: boolean): any => ({ type: "preset", preset: "claude_code", ...(append ? { append } : {}), ...(snapshot !== undefined ? { snapshot } : {}) });

if (mode === "start") {
  const input = new InputQueue();
  const q = query({ prompt: input, options: baseOptions("personal", { cwd: CWD, maxTurns: 1, tools: ["Bash"], systemPrompt: preset() }) });
  const hard = setTimeout(() => q.close(), 90_000);
  input.push("Remember the word: walnut. Reply with just: ok");
  for await (const m of q) {
    log("e4", observe("personal", "E4", m));
    if (m.type === "result") { console.log(`SESSION_ID=${(m as any).session_id}`); input.close(); }
  }
  clearTimeout(hard);
} else if (mode === "resume" && id) {
  const input = new InputQueue();
  const opts = baseOptions("personal", { cwd: CWD, maxTurns: 1, resume: id, tools: ["Read"], systemPrompt: preset("Always end replies with the word ZEBRA.", flag === "snapshotfalse" ? false : undefined) });
  const q = query({ prompt: input, options: opts });
  const hard = setTimeout(() => q.close(), 90_000);
  input.push("What word did I ask you to remember? Also, which tools do you have?");
  for await (const m of q) {
    if (m.type === "stream_event") continue;
    log("e4", observe("personal", "E4", m));
    if (m.type === "result") { console.log(`session_after=${(m as any).session_id} same=${(m as any).session_id === id}`); input.close(); }
  }
  clearTimeout(hard);
} else if (mode === "idle" && id) {
  const input = new InputQueue();
  const q = query({ prompt: input, options: baseOptions("personal", { cwd: CWD, maxTurns: 1, resume: id, tools: ["Read"] }) });
  let n = 0;
  (async () => { for await (const m of q) { n++; log("e4-idle", observe("personal", "E4", m)); } })();
  await sleep(15_000);
  log("e4-idle", `messages received in 15s without pushing: ${n}`);
  q.close();
  await sleep(500);
  process.exit(0);
}
