// Spike B6/B7 follow-up, one session, one prompt:
// - B7: default preset minus disallowedTools ["Task"]; print exactly which tool names differ
//   from the default list observed in b67-effort-disallow.ts (same count was suspicious).
// - B6: init carries no `effort` field in SDK sessions, so verify options.effort through the
//   PreToolUse hook input (`effort.level`) and the CLAUDE_EFFORT variable Bash sees.
// - B3 follow-up: PreToolUse hook returning permissionDecision "ask" forces canUseTool even for
//   a read-only command that otherwise runs unprompted.
import { query } from "@anthropic-ai/claude-agent-sdk";
import { InputQueue, baseOptions, log, observe } from "./common";

const account = "personal" as const;
const EFFORT = (process.env.SPIKE_EFFORT ?? "low") as "low" | "medium" | "high" | "xhigh" | "max";
const DEFAULT_TOOLS = ["Task","Bash","CronCreate","CronDelete","CronList","DesignSync","Edit","EnterWorktree","ExitWorktree","ListAgents","McpTaskCheck","Monitor","NotebookEdit","PublishPlugin","PushNotification","Read","RemoteTrigger","ReportFindings","ScheduleWakeup","SendMessage","ShareOnboardingGuide","Skill","TaskStop","ToolSearch","WebSearch","Workflow","Write"];

const input = new InputQueue();
const seen: any = { hookEffort: [], canUseTool: [] };

const q = query({
  prompt: input,
  options: baseOptions(account, {
    maxTurns: 3,
    tools: { type: "preset", preset: "claude_code" },
    disallowedTools: ["Task"],
    effort: EFFORT,
    permissionMode: "default",
    hooks: {
      PreToolUse: [
        {
          hooks: [
            async (hookInput: any) => {
              seen.hookEffort.push({ tool: hookInput.tool_name, effort: hookInput.effort });
              return { hookSpecificOutput: { hookEventName: "PreToolUse" as const, permissionDecision: "ask" as const, permissionDecisionReason: "host gates every call" } };
            },
          ],
        },
      ],
    },
    canUseTool: async (toolName, toolInput) => {
      seen.canUseTool.push({ toolName, command: (toolInput as any).command });
      return { behavior: "allow", updatedInput: toolInput };
    },
  }),
});

const init = await q.initializationResult();
log("init-result", `keys=${JSON.stringify(Object.keys(init).sort())}`);

input.push("Use the Bash tool to run exactly `echo effort=$CLAUDE_EFFORT` and reply with its output only.");
let tools: string[] = [];
let initEffortPresent = false;
let toolResult = "";
let result = "";
for await (const m of q) {
  const line = observe(account, "B67b", m);
  if (m.type === "system" && (m as any).subtype === "init") {
    tools = (m as any).tools;
    initEffortPresent = "effort" in (m as any);
    log(account, `init: ${tools.length} tools, has effort field=${initEffortPresent}, model=${(m as any).model}`);
    continue;
  }
  log(account, line);
  if (m.type === "user") toolResult = JSON.stringify((m as any).message?.content).slice(0, 200);
  if (m.type === "result") {
    result = String((m as any).result ?? "").slice(0, 100);
    input.close();
  }
}
console.log(
  JSON.stringify(
    {
      B7: {
        removed_vs_default: DEFAULT_TOOLS.filter((t) => !tools.includes(t)),
        added_vs_default: tools.filter((t) => !DEFAULT_TOOLS.includes(t)),
        has_Task: tools.includes("Task"),
        has_Agent: tools.includes("Agent"),
      },
      B6: { option_effort: EFFORT, init_has_effort_field: initEffortPresent, hook_input_effort: seen.hookEffort, bash_tool_result: toolResult, result },
      B3_hook_ask: { canUseTool_calls: seen.canUseTool },
    },
    null,
    1,
  ),
);
