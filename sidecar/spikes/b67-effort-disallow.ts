// Spike B6 + B7.
// B7: default tool preset with and without the subagent tool in disallowedTools; compare init.tools.
// B6: options.effort accepted for a session; also Query.applyFlagSettings({ effortLevel }) mid-session.
import { query } from "@anthropic-ai/claude-agent-sdk";
import { type Account, InputQueue, baseOptions, log, observe } from "./common";

const account: Account = "work";
const PRESET = { type: "preset", preset: "claude_code" } as const;

/** Opens a session, returns the tools from the first init message. Sends a prompt only if init does not arrive on its own. */
async function initTools(label: string, over: Parameters<typeof baseOptions>[1]) {
  const input = new InputQueue();
  const q = query({ prompt: input, options: baseOptions(account, { maxTurns: 1, tools: PRESET, ...over }) });
  let prompted = false;
  const timer = setTimeout(() => {
    prompted = true;
    log(label, "no init after 8 s without a prompt; sending a one-word prompt");
    input.push("Reply with the single word: pong");
  }, 8000);
  let tools: string[] = [];
  let effort: unknown;
  for await (const m of q) {
    if (m.type === "system" && (m as any).subtype === "init") {
      observe(account, "B67", m);
      clearTimeout(timer);
      tools = (m as any).tools;
      effort = (m as any).effort;
      log(label, `init: ${tools.length} tools, effort=${effort}, needed_prompt=${prompted}`);
      if (!prompted) break;
    } else if (m.type === "result") {
      break;
    } else {
      observe(account, "B67", m);
    }
  }
  input.close();
  q.close();
  return { tools, effort, prompted };
}

// ONLY_DISALLOWED=1 skips the default session and the B6 part, comparing against the default list seen earlier.
const ONLY = process.env.ONLY_DISALLOWED === "1";
const SEEN_DEFAULT = ["Task","Bash","CronCreate","CronDelete","CronList","DesignSync","Edit","EnterWorktree","ExitWorktree","ListAgents","McpTaskCheck","Monitor","NotebookEdit","PublishPlugin","PushNotification","Read","RemoteTrigger","ReportFindings","ScheduleWakeup","SendMessage","ShareOnboardingGuide","Skill","TaskStop","ToolSearch","WebSearch","Workflow","Write"];
const base = ONLY ? { tools: SEEN_DEFAULT, effort: undefined, prompted: true } : await initTools("default", {});
const subagentTool = base.tools.find((t) => t === "Agent" || t === "Task");
log("B7", `subagent tool name in init.tools: ${subagentTool}`);
log("B7", `default tools: ${JSON.stringify(base.tools)}`);

const without = await initTools("disallowed", { disallowedTools: [subagentTool ?? "Agent"] });
console.log(
  JSON.stringify({
    B7: {
      subagentTool,
      present_by_default: !!subagentTool,
      present_when_disallowed: without.tools.includes(subagentTool ?? "Agent"),
      removed: base.tools.filter((t) => !without.tools.includes(t)),
      added: without.tools.filter((t) => !base.tools.includes(t)),
      counts: [base.tools.length, without.tools.length],
      has_Agent: without.tools.includes("Agent"),
    },
  }),
);
if (ONLY) process.exit(0);

// B6: effort as a query() option, one real turn, then change it mid-session.
const input = new InputQueue();
const q = query({ prompt: input, options: baseOptions(account, { maxTurns: 1, effort: "low" }) });
const models = await q.supportedModels();
console.log(
  JSON.stringify({
    B6_supportedModels: models.map((m: any) => ({ value: m.value, supportsEffort: m.supportsEffort, supportedEffortLevels: m.supportedEffortLevels })),
  }),
);
input.push("Reply with the single word: pong");
const efforts: unknown[] = [];
let turns = 0;
for await (const m of q) {
  log("B6", observe(account, "B67", m));
  if (m.type === "system" && (m as any).subtype === "init") efforts.push((m as any).effort);
  if (m.type === "result") {
    turns++;
    if (turns === 1) {
      try {
        await q.applyFlagSettings({ effortLevel: "high" });
        log("B6", "applyFlagSettings({effortLevel:'high'}) resolved");
      } catch (e) {
        log("B6", `applyFlagSettings rejected: ${(e as Error).message}`);
      }
      input.push("Reply with the single word: ping");
    } else {
      input.close();
    }
  }
}
console.log(JSON.stringify({ B6: { option: "effort: 'low'", init_effort_per_turn: efforts } }));
