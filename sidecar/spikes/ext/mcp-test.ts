// Q1, Q2, Q4: MCP statuses, static credentials, dynamic server management.
// Usage: bun mcp-test.ts [--turn <model>] [--strict]
import { query } from "@anthropic-ai/claude-agent-sdk";
import { readFileSync, existsSync, rmSync } from "node:fs";
import { join } from "node:path";
import { ROOT, sessionEnv, emptyCwd, startHttp, controlledPrompt, sleep, summarise } from "./common";

const args = process.argv.slice(2);
const turnModel = args.includes("--turn") ? args[args.indexOf("--turn") + 1] : null;
const strict = args.includes("--strict");

const http = startHttp();
const stdioOut = join(ROOT, "stdio-env.json");
rmSync(stdioOut, { force: true });

const mcpServers: Record<string, any> = {
  "a-stdio-ok": {
    command: process.execPath,
    args: [join(ROOT, "stdio-server.js")],
    env: { SPIKE_SECRET: "dummy-stdio-123", SPIKE_OUT: stdioOut },
  },
  "b-stdio-missing": { command: "/nonexistent/spike-mcp-binary", args: [] },
  "c-http-401": { type: "http", url: `${http.base}/auth/mcp` },
  "c2-http-401-meta": { type: "http", url: `${http.base}/auth2/mcp` },
  "d-http-header": { type: "http", url: `${http.base}/ok/mcp`, headers: { "X-Spike-Token": "dummy-http-456" } },
};
const mine = new Set([...Object.keys(mcpServers), "e-late-http"]);

const prompt = controlledPrompt();
const stderrLines: string[] = [];
const q = query({
  prompt: prompt.stream,
  options: {
    cwd: emptyCwd(),
    env: sessionEnv(),
    settingSources: [],
    persistSession: false,
    mcpServers,
    strictMcpConfig: strict || undefined,
    tools: [],
    systemPrompt: "Reply with the single word OK.",
    maxTurns: 1,
    ...(turnModel ? { model: turnModel } : {}),
    stderr: (d: string) => stderrLines.push(d),
  },
});

const t0 = Date.now();
const el = () => `${((Date.now() - t0) / 1000).toFixed(1)}s`;

let initMsg: any = null;
let resultMsg: any = null;
const consumer = (async () => {
  for await (const m of q as any) {
    if (m.type === "system" && m.subtype === "init") initMsg = m;
    if (m.type === "result") { resultMsg = m; break; }
  }
})();

try {
  const init = await q.initializationResult();
  console.log(`[${el()}] initializationResult keys:`, Object.keys(init).sort().join(","));
  console.log("  mcp_servers_applied:", (init as any).mcp_servers_applied, "plugins_applied:", (init as any).plugins_applied,
    "claude_code_version:", (init as any).claude_code_version);
  console.log("  models:", init.models.map((m: any) => `${m.value}${m.resolvedModel ? "->" + m.resolvedModel : ""}`).join(" | "));

  for (const wait of [0, 1500, 4000]) {
    await sleep(wait);
    const st = await q.mcpServerStatus();
    console.log(`[${el()}] mcpServerStatus():`, JSON.stringify(summarise(st, mine)));
  }

  console.log("stdio env file:", existsSync(stdioOut) ? readFileSync(stdioOut, "utf8") : "(not written)");
  console.log("http log:", JSON.stringify(http.log));

  // Q4: dynamic management, no model turn involved.
  const r1 = await q.setMcpServers({
    "e-late-http": { type: "http", url: `${http.base}/ok/mcp`, headers: { "X-Spike-Token": "dummy-late-789" } },
  });
  console.log(`[${el()}] setMcpServers(add e-late-http):`, JSON.stringify(r1));
  await sleep(1000);
  console.log("  status:", JSON.stringify(summarise(await q.mcpServerStatus(), mine).own.map((s) => `${s.name}=${s.status}`)));

  try { await q.toggleMcpServer("a-stdio-ok", false); console.log("toggleMcpServer(a-stdio-ok,false): ok"); }
  catch (e: any) { console.log("toggleMcpServer(false) threw:", e?.message); }
  console.log("  status:", JSON.stringify(summarise(await q.mcpServerStatus(), mine).own.map((s) => `${s.name}=${s.status}`)));
  try { await q.toggleMcpServer("a-stdio-ok", true); console.log("toggleMcpServer(a-stdio-ok,true): ok"); }
  catch (e: any) { console.log("toggleMcpServer(true) threw:", e?.message); }
  await sleep(800);
  console.log("  status:", JSON.stringify(summarise(await q.mcpServerStatus(), mine).own.map((s) => `${s.name}=${s.status}`)));

  for (const name of ["a-stdio-ok", "b-stdio-missing", "c-http-401", "c2-http-401-meta"]) {
    try { await q.reconnectMcpServer(name); console.log(`reconnectMcpServer(${name}): ok`); }
    catch (e: any) { console.log(`reconnectMcpServer(${name}) threw:`, e?.message); }
  }

  const r2 = await q.setMcpServers({});
  console.log(`[${el()}] setMcpServers({}):`, JSON.stringify(r2));
  await sleep(500);
  console.log("  status:", JSON.stringify(summarise(await q.mcpServerStatus(), mine).own.map((s) => `${s.name}=${s.status}`)));

  if (turnModel) {
    prompt.push("Say OK.");
    const deadline = Date.now() + 60000;
    while (!resultMsg && Date.now() < deadline) await sleep(200);
    if (initMsg) {
      const own = initMsg.mcp_servers.filter((s: any) => mine.has(s.name));
      console.log(`[${el()}] init message: model=${initMsg.model} apiKeySource=${initMsg.apiKeySource}`);
      console.log("  init.mcp_servers (own):", JSON.stringify(own));
      console.log("  init.mcp_servers (others, count):", initMsg.mcp_servers.length - own.length);
      console.log("  init.tools:", JSON.stringify(initMsg.tools));
      console.log("  init.skills:", JSON.stringify(initMsg.skills), "plugins:", initMsg.plugins?.length);
    }
    if (resultMsg) {
      console.log("  result:", resultMsg.subtype, "is_error:", resultMsg.is_error, "turns:", resultMsg.num_turns,
        "text:", JSON.stringify(String(resultMsg.result ?? "").slice(0, 80)));
    } else console.log("  no result within 60s");
  }
} catch (e: any) {
  console.log("ERROR:", e?.message);
} finally {
  prompt.close();
  try { (q as any).close?.(); } catch {}
  await Promise.race([consumer, sleep(3000)]);
  http.server.stop(true);
  const errs = stderrLines.join("").split("\n").filter((l) => /mcp|auth|oauth|error/i.test(l)).slice(0, 15);
  if (errs.length) console.log("stderr (filtered):\n" + errs.map((l) => "  " + l.slice(0, 300)).join("\n"));
  process.exit(0);
}
