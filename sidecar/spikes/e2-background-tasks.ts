// Spike E2: background Bash tasks. Usage: e2-background-tasks.ts bg | fg | close
import { query } from "@anthropic-ai/claude-agent-sdk";
import { InputQueue, baseOptions, observe } from "./common";

const CWD = "/private/tmp/claude-502/s/734572389245/scratchpad/spike-cwd";
const mode = process.argv[2] ?? "bg";
const t0 = Date.now();
const T = () => `${((Date.now() - t0) / 1000).toFixed(1)}s`;
const say = (...a: unknown[]) => console.log(`[${T()}]`, ...a);
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const sleeps = async () => {
  const p = Bun.spawn(["pgrep", "-fl", "sleep (120|30)"], { stdout: "pipe" });
  const out = (await new Response(p.stdout).text()).trim();
  return out.split("\n").filter((l) => l && !/pgrep|bun /.test(l)).join(" | ") || "(none)";
};

const input = new InputQueue();
const q = query({
  prompt: input,
  options: baseOptions("personal", { cwd: CWD, maxTurns: 4, tools: ["Bash"], permissionMode: "bypassPermissions", allowDangerouslySkipPermissions: true }),
});
const hard = setTimeout(() => { say("HARD TIMEOUT"); q.close(); }, 90_000);

const TASK = /^(task_started|task_updated|task_progress|task_notification|background_tasks_changed)$/;
let taskId = "";
let results = 0;
(async () => {
  for await (const m of q) {
    const a = m as any;
    if (m.type === "system" && TASK.test(a.subtype)) {
      const { uuid, session_id, ...rest } = a;
      say("TASKMSG", JSON.stringify(rest));
      if (a.subtype === "task_started" && !taskId) taskId = a.task_id;
    } else if (m.type === "stream_event") continue;
    else {
      say(observe("personal", "E2", m).slice(0, 260));
      if (m.type === "result") results++;
    }
  }
  say("query iterator ended");
})();
const waitResults = async (n: number, ms = 60000) => { const s = Date.now(); while (results < n && Date.now() - s < ms) await sleep(200); };

if (mode === "bg" || mode === "close") {
  input.push("Use the Bash tool with run_in_background set to true to run `sleep 120`. Then reply with just: started");
  await waitResults(1);
  say("turn 1 done; sleeps:", await sleeps());
  await sleep(4000);
  say("4s after turn end, sleeps:", await sleeps());
  if (mode === "bg") {
    say("calling stopTask", taskId);
    await q.stopTask(taskId).then(() => say("stopTask resolved"), (e) => say("stopTask rejected", e?.message));
    await sleep(8000);
    say("8s after stopTask, results so far:", results, "sleeps:", await sleeps());
    if (results === 1) {
      input.push("Did anything happen to your background task? Answer in one sentence.");
      await waitResults(2);
    }
    say("sleeps at end:", await sleeps());
  } else {
    say("calling q.close()");
    q.close();
    await sleep(3000);
    say("3s after close, sleeps:", await sleeps());
    await sleep(5000);
    say("8s after close, sleeps:", await sleeps());
  }
} else {
  input.push("Use the Bash tool in the FOREGROUND (no run_in_background) to run exactly: `echo begin; sleep 30; echo end`. Then reply with just: finished");
  const s = Date.now();
  while (results < 1 && Date.now() - s < 70000) { await sleep(5000); say("poll sleeps:", await sleeps()); }
}
clearTimeout(hard);
input.close();
q.close();
await sleep(500);
say("final sleeps:", await sleeps());
process.exit(0);
