// Probe the untyped mcpAuthenticate control request against a fake server that cannot register clients.
import { query } from "@anthropic-ai/claude-agent-sdk";
import { sessionEnv, emptyCwd, startHttp, controlledPrompt, sleep } from "./common";
const http = startHttp();
const prompt = controlledPrompt();
const q: any = query({
  prompt: prompt.stream,
  options: {
    cwd: emptyCwd(), env: sessionEnv(), settingSources: [], persistSession: false, strictMcpConfig: true,
    mcpServers: { "c2-http-401-meta": { type: "http", url: `${http.base}/auth2/mcp` } },
    tools: [], maxTurns: 1,
  },
});
(async () => { for await (const _ of q) {} })().catch(() => {});
try {
  await q.initializationResult();
  await sleep(2500);
  console.log("status:", (await q.mcpServerStatus()).map((s: any) => `${s.name}=${s.status} (${s.error ?? ""})`));
  console.log("typeof mcpAuthenticate:", typeof q.mcpAuthenticate, "mcpSubmitOAuthCallbackUrl:", typeof q.mcpSubmitOAuthCallbackUrl, "mcpClearAuth:", typeof q.mcpClearAuth);
  const before = http.log.length;
  try {
    const r = await Promise.race([q.mcpAuthenticate("c2-http-401-meta"), sleep(15000).then(() => "TIMEOUT")]);
    console.log("mcpAuthenticate result keys:", r && typeof r === "object" ? Object.keys(r) : r, JSON.stringify(r).slice(0, 300));
  } catch (e: any) { console.log("mcpAuthenticate threw:", e?.message); }
  console.log("requests during authenticate:", JSON.stringify(http.log.slice(before).map((l) => `${l.method} ${l.path}`)));
} catch (e: any) { console.log("ERROR:", e?.message); }
prompt.close(); try { q.close?.(); } catch {}
http.server.stop(true); process.exit(0);
