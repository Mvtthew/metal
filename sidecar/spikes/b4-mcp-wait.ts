// Spike B4: in-process MCP tool whose handler resolves after 150 s.
// TOOL_WAIT_MS overrides the wait; MCP_SERVER_TIMEOUT_MS sets createSdkMcpServer({ timeout }).
import { createSdkMcpServer, query, tool } from "@anthropic-ai/claude-agent-sdk";
import { z } from "zod";
import { InputQueue, baseOptions, buildEnv, log, observe } from "./common";

const account = "personal" as const;
const TOOL_WAIT_MS = Number(process.env.TOOL_WAIT_MS ?? 150_000);
const serverTimeout = process.env.MCP_SERVER_TIMEOUT_MS ? Number(process.env.MCP_SERVER_TIMEOUT_MS) : undefined;
const envExtra: Record<string, string> = process.env.SPIKE_MCP_TOOL_TIMEOUT ? { MCP_TOOL_TIMEOUT: process.env.SPIKE_MCP_TOOL_TIMEOUT } : {};

let handlerStarted = 0;
let handlerFinished = 0;

const server = createSdkMcpServer({
  name: "metal",
  version: "0.0.1",
  ...(serverTimeout ? { timeout: serverTimeout } : {}),
  tools: [
    tool(
      "wait_for_reply",
      "Asks the human a question and waits for the reply. May take several minutes.",
      { question: z.string() },
      async (args) => {
        handlerStarted = Date.now();
        log(account, `handler started, question=${JSON.stringify(args.question)}, waiting ${TOOL_WAIT_MS} ms`);
        await new Promise((r) => setTimeout(r, TOOL_WAIT_MS));
        handlerFinished = Date.now();
        log(account, "handler resolving");
        return { content: [{ type: "text", text: "The human replied: blue-42" }] };
      },
    ),
  ],
});

const input = new InputQueue();
const q = query({
  prompt: input,
  options: baseOptions(account, {
    maxTurns: 3,
    env: buildEnv(account, envExtra),
    mcpServers: { metal: server },
    allowedTools: ["mcp__metal__wait_for_reply"],
  }),
});

input.push("Call the wait_for_reply tool with question 'colour?'. Then tell me the reply verbatim, nothing else.");
let final: any;
const toolResults: string[] = [];
for await (const m of q) {
  log(account, observe(account, "B4", m));
  if (m.type === "user") toolResults.push(JSON.stringify((m as any).message?.content).slice(0, 300));
  if (m.type === "result") {
    final = { subtype: (m as any).subtype, is_error: (m as any).is_error, result: String((m as any).result ?? "").slice(0, 200), duration_ms: (m as any).duration_ms };
    input.close();
  }
}
console.log(
  JSON.stringify(
    {
      TOOL_WAIT_MS,
      serverTimeout,
      envExtra,
      handler_ran_ms: handlerFinished ? handlerFinished - handlerStarted : null,
      toolResults,
      final,
      got_reply: /blue-42/.test(final?.result ?? ""),
    },
    null,
    1,
  ),
);
