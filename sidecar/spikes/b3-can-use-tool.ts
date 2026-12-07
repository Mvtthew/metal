// Spike B3: canUseTool. Bash is in `tools` but not in `allowedTools`.
// First call: callback waits 20 s, then allows. Second call: callback denies.
// Observed: with CMD1="echo hi" the callback never fires (read-only command runs unprompted in
// permissionMode "default"). The defaults below use a command that writes, which does prompt.
// HOOK_ASK=1 adds a PreToolUse hook returning permissionDecision "ask" to force a prompt for every call.
import { query, type PermissionResult } from "@anthropic-ai/claude-agent-sdk";
import { InputQueue, baseOptions, log, observe } from "./common";

const account = "work" as const;
const WAIT_MS = Number(process.env.WAIT_MS ?? 20_000);
const CMD1 = process.env.CMD1 ?? "touch b3-allowed.txt";
const CMD2 = process.env.CMD2 ?? "touch b3-denied.txt";
const HOOK_ASK = process.env.HOOK_ASK === "1";
const input = new InputQueue();
const calls: any[] = [];

const q = query({
  prompt: input,
  options: baseOptions(account, {
    maxTurns: 3,
    tools: ["Bash"],
    allowedTools: [],
    permissionMode: "default",
    ...(HOOK_ASK
      ? {
          hooks: {
            PreToolUse: [
              {
                hooks: [
                  async () => ({
                    hookSpecificOutput: { hookEventName: "PreToolUse" as const, permissionDecision: "ask" as const, permissionDecisionReason: "host gates every call" },
                  }),
                ],
              },
            ],
          },
        }
      : {}),
    canUseTool: async (toolName, toolInput, opts): Promise<PermissionResult> => {
      const n = calls.length + 1;
      const started = Date.now();
      log(account, `canUseTool #${n} fired: tool=${toolName} input=${JSON.stringify(toolInput)} optionKeys=${Object.keys(opts).join(",")}`);
      if (n === 1) {
        await new Promise((r) => setTimeout(r, WAIT_MS));
        calls.push({ n, toolName, decision: "allow", waited_ms: Date.now() - started, aborted: opts.signal.aborted });
        log(account, `canUseTool #${n} allowing after ${Date.now() - started} ms (signal.aborted=${opts.signal.aborted})`);
        return { behavior: "allow", updatedInput: toolInput };
      }
      calls.push({ n, toolName, decision: "deny" });
      return { behavior: "deny", message: "Denied by the spike harness. Do not retry; just say the command was denied." };
    },
  }),
});

input.push(`Use the Bash tool to run exactly \`${CMD1}\` and tell me its output.`);
const results: any[] = [];
const toolResults: string[] = [];

for await (const m of q) {
  log(account, observe(account, "B3", m));
  if (m.type === "user") toolResults.push(JSON.stringify((m as any).message?.content).slice(0, 200));
  if (m.type === "result") {
    results.push({ subtype: (m as any).subtype, result: String((m as any).result ?? "").slice(0, 120), permission_denials: (m as any).permission_denials });
    if (results.length === 1) {
      if (!CMD2 || CMD2 === "-") input.close();
      else input.push(`Now use the Bash tool to run exactly \`${CMD2}\`.`);
    } else {
      input.close();
    }
  }
}
const { existsSync } = await import("node:fs");
const { CWD } = await import("./common");
console.log(
  JSON.stringify(
    { CMD1, CMD2, HOOK_ASK, calls, toolResults, results, allowed_file_exists: existsSync(`${CWD}/b3-allowed.txt`), denied_file_exists: existsSync(`${CWD}/b3-denied.txt`) },
    null,
    1,
  ),
);
