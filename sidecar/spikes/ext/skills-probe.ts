// Zero-turn probe: does settings.disableBundledSkills remove bundled skills while plugin skills stay?
import { query } from "@anthropic-ai/claude-agent-sdk";
import { join } from "node:path";
import { ROOT, sessionEnv, emptyCwd, controlledPrompt } from "./common";
const prompt = controlledPrompt();
const q: any = query({
  prompt: prompt.stream,
  options: {
    cwd: emptyCwd(), env: sessionEnv(), settingSources: [], persistSession: false, strictMcpConfig: true,
    plugins: [{ type: "local", path: join(ROOT, "spike-plugin") }],
    settings: { disableBundledSkills: true } as any,
    skills: ["spike-plugin:hello"],
    tools: ["Skill"], maxTurns: 1,
  },
});
(async () => { for await (const _ of q) {} })().catch(() => {});
try {
  await q.initializationResult();
  const cmds = await q.supportedCommands();
  console.log("commands:", cmds.length, cmds.map((c: any) => c.name).join(","));
} catch (e: any) { console.log("ERROR:", e?.message); }
prompt.close(); try { q.close?.(); } catch {}
process.exit(0);
