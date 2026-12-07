// Q5: plugins and skills with settingSources: [].
// Usage: bun plugin-test.ts [--turn <model>] [--no-plugins]
import { query } from "@anthropic-ai/claude-agent-sdk";
import { join } from "node:path";
import { ROOT, sessionEnv, emptyCwd, controlledPrompt, sleep } from "./common";

const args = process.argv.slice(2);
const turnModel = args.includes("--turn") ? args[args.indexOf("--turn") + 1] : null;
const noPlugins = args.includes("--no-plugins");
const HOME = process.env.HOME!;
const short = (p: string) => p.replace(ROOT, "<spike>").replace(HOME, "~");

const prompt = controlledPrompt();
const q = query({
  prompt: prompt.stream,
  options: {
    cwd: emptyCwd(),
    env: sessionEnv(),
    settingSources: [],
    persistSession: false,
    strictMcpConfig: true,
    ...(noPlugins ? {} : {
      plugins: [
        { type: "local", path: join(ROOT, "spike-plugin") },
        { type: "local", path: join(ROOT, "bare-plugin") },
        { type: "local", path: join(ROOT, "does-not-exist") },
      ],
      additionalDirectories: [join(ROOT, "adddir")],
    }),
    tools: ["Skill"],
    systemPrompt: "Follow the instructions exactly.",
    maxTurns: 1,
    ...(turnModel ? { model: turnModel } : {}),
  } as any,
});

let initMsg: any = null, resultMsg: any = null;
const consumer = (async () => {
  for await (const m of q as any) {
    if (m.type === "system" && m.subtype === "init") initMsg = m;
    if (m.type === "result") { resultMsg = m; break; }
  }
})();

try {
  const init: any = await q.initializationResult();
  console.log("plugins_applied:", init.plugins_applied);
  const cmds = await q.supportedCommands();
  const interesting = cmds.filter((c: any) => /spike|hello|bye|addskill|bare/.test(c.name));
  console.log("supportedCommands total:", cmds.length, "matching ours:", JSON.stringify(interesting.map((c: any) => c.name)));
  console.log("all command names:", cmds.map((c: any) => c.name).join(","));
  if (turnModel) {
    prompt.push("/spike-plugin:hello");
    const deadline = Date.now() + 60000;
    while (!resultMsg && Date.now() < deadline) await sleep(200);
    if (initMsg) {
      console.log("init.plugins:", JSON.stringify(initMsg.plugins.map((p: any) => ({ name: p.name, path: short(p.path), version: p.version }))));
      console.log("init.plugin_errors:", JSON.stringify((initMsg.plugin_errors ?? []).map((e: any) => ({ plugin: e.plugin, type: e.type, message: short(String(e.message)).slice(0, 160) }))));
      console.log("init.skills:", JSON.stringify(initMsg.skills));
      console.log("init.slash_commands:", JSON.stringify(initMsg.slash_commands));
      console.log("init.agents:", JSON.stringify(initMsg.agents));
      console.log("init.tools:", JSON.stringify(initMsg.tools));
      console.log("init.mcp_servers count:", initMsg.mcp_servers.length);
    }
    if (resultMsg) console.log("result:", resultMsg.subtype, "turns:", resultMsg.num_turns, "text:", JSON.stringify(String(resultMsg.result ?? "").slice(0, 120)));
    else console.log("no result within 60s");
  }
} catch (e: any) {
  console.log("ERROR:", e?.message);
} finally {
  prompt.close();
  try { (q as any).close?.(); } catch {}
  await Promise.race([consumer, sleep(3000)]);
  process.exit(0);
}
