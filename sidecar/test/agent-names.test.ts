import { beforeEach, expect, test } from "bun:test";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentSession } from "../src/agent";
import { cleanName, type Orchestrator } from "../src/orchestrator";
import { ROLE, sdk, useChat } from "./chat-harness";

const chat = useChat();

beforeEach(() => {
  const roles = join(chat.project, ".metal", "roles");
  writeFileSync(join(roles, "master.md"), ROLE("master", "can_spawn: [worker]\n", "spawn_agent, report_result, reply"));
});

/** The orchestrator never calls the model in tests (probe is set); this hook stands in for it. */
function hook(o: Orchestrator, fn: (i: { role: string; task: string }) => Promise<string | undefined>) {
  (o as any).opts.nameAgent = fn;
}

async function spawn(o: Orchestrator, parent: AgentSession, name?: string): Promise<AgentSession> {
  const c = (await o.spawnChild(parent, "worker", "do it", undefined, undefined, undefined, name)) as AgentSession;
  sdk.init(c, `sess-${c.info.id}`);
  return c;
}

test("cleanName", () => {
  expect(cleanName("  Auth \n  tests ")).toBe("Auth tests");
  expect(cleanName("#7 Fix 'the' \"bug\" `now`")).toBe("7 Fix the");
  expect(cleanName("one two three four five")).toBe("one two three");
  expect(cleanName("Auth tests.")).toBe("Auth tests");
  expect(cleanName("a".repeat(50))).toBe("a".repeat(32));
  expect(cleanName("  ")).toBeUndefined();
  expect(cleanName("#'\"")).toBeUndefined();
  expect(cleanName(undefined)).toBeUndefined();
});

test("a supplied name is used; a duplicate gets a number", async () => {
  const { o, master } = await chat.withMaster();
  const a = await spawn(o, master, "Auth tests");
  const b = await spawn(o, master, "auth tests");
  expect(a.info.name).toBe("Auth tests");
  expect(a.info.seq).toBe(1);
  expect(b.info.name).toBe("auth tests 2");
  expect(b.info.seq).toBe(2);
  expect(o.childByName(master, "Worker #2")).toBe(b);
});

test("a model name renames the agent; the old name still addresses it", async () => {
  const { o, master } = await chat.withMaster();
  hook(o, async () => "Auth Tests");
  const w = await spawn(o, master);
  await Bun.sleep(5);
  expect(w.info.name).toBe("Auth Tests");
  const updated = chat.events.filter((e: any) => e.event === "agent.updated" && e.agent.id === w.info.id);
  expect((updated.at(-1) as any).agent.name).toBe("Auth Tests");
  expect(o.childByName(master, "Worker #1")).toBe(w);
  expect(o.childByName(master, "auth tests")).toBe(w);
  expect(o.childByName(master, w.info.id)).toBe(w);
});

test("GENERIC, the role title and an error leave the name", async () => {
  const { o, master } = await chat.withMaster();
  for (const fn of [async () => "generic", async () => "worker", async () => { throw new Error("no"); }, async () => undefined]) {
    hook(o, fn as any);
    const w = await spawn(o, master);
    await Bun.sleep(5);
    expect(w.info.name).toBe(`Worker #${w.info.seq}`);
  }
});

test("the persistent Master is not named", async () => {
  const o = chat.make();
  let calls = 0;
  hook(o, async () => (calls++, "Boss"));
  o.openProject(chat.project);
  await o.sendToMaster("hello");
  await Bun.sleep(5);
  expect(calls).toBe(0);
  expect(o.snapshot().agents[0]!.name).toBe("Master");
});

test("the results file of a renamed agent keeps its number", async () => {
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  hook(o, async () => "Auth Tests");
  const w = await spawn(o, master);
  await Bun.sleep(5);
  const long = Array.from({ length: 400 }, (_, i) => `line ${i}`).join("\n");
  w.reportResult(long);
  sdk.result(w);
  await w.finished;
  await Bun.sleep(1);
  expect(readFileSync(join(chat.project, ".metal", "artifacts", "results", `${w.info.id}-worker-1.md`), "utf8")).toBe(long);
});
