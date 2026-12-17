import { expect, test } from "bun:test";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentSession } from "../src/agent";
import type { Orchestrator } from "../src/orchestrator";
import { ROLE, inputs, sdk, useChat } from "./chat-harness";

// Wide split: tiers on spawn_agent, task needs, file overlap, "Files you own" and "Now free".

const chat = useChat();

const TIERS = "tiers:\n  hard:\n    model: claude-opus-5-5\n    effort: high\n  mechanical:\n    model: claude-haiku-4-5\n";
async function start(workerExtra = "") {
  if (workerExtra) writeFileSync(join(chat.project, ".metal", "roles", "worker.md"), ROLE("worker", workerExtra));
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  return { o, master };
}
const add = (o: Orchestrator, m: AgentSession, input: { title: string; needs?: number[]; files?: string[]; tier?: "mechanical" | "normal" | "hard" }) =>
  Number(/#(\d+)/.exec(o.taskCreate(m, input))![1]);
async function spawn(o: Orchestrator, m: AgentSession, taskId?: number, tier?: "mechanical" | "normal" | "hard") {
  const c = (await o.spawnChild(m, "worker", "do it", undefined, taskId, tier)) as AgentSession;
  if (c.info.status !== "queued") sdk.init(c, `sess-${c.info.id}`);
  return c;
}
async function report(c: AgentSession) {
  c.reportResult("done");
  sdk.result(c);
  await c.finished;
  await Bun.sleep(1);
}
const optionsOf = (c: AgentSession) => chat.queries.find((q) => q.owner === c)!.options;

test("a spawn with open needs is refused; it passes once the needed task is done", async () => {
  const { o, master } = await start();
  const a = add(o, master, { title: "First" });
  const b = add(o, master, { title: "Second", needs: [a] });
  await expect(spawn(o, master, b)).rejects.toThrow(`task #${b} waits for #${a} (todo); start it when they are done`);
  const w = await spawn(o, master, a);
  await expect(spawn(o, master, b)).rejects.toThrow(`#${a} (doing)`);
  await report(w);
  const w2 = await spawn(o, master, b);
  expect(w2.info.taskId).toBe(b);
});

test("overlapping files: refused while the first agent is open, allowed after it closed", async () => {
  const { o, master } = await start();
  const a = add(o, master, { title: "A", files: ["src/a.ts", "src/shared.ts"] });
  const b = add(o, master, { title: "B", files: ["src/shared.ts", "src/b.ts"] });
  const w = await spawn(o, master, a);
  await expect(spawn(o, master, b)).rejects.toThrow(`task #${b} shares files with running task #${a}: src/shared.ts; add #${a} to its needs or split the files differently`);
  await report(w);
  const w2 = await spawn(o, master, b);
  expect(w2.info.taskId).toBe(b);
});

test("a task with no files never collides", async () => {
  const { o, master } = await start();
  const a = add(o, master, { title: "A", files: ["x.ts"] });
  const b = add(o, master, { title: "B" });
  await spawn(o, master, a);
  expect((await spawn(o, master, b)).info.taskId).toBe(b);
});

test("an unknown tier is refused with the list; a hard spawn gets the tier's model, effort and info.tier", async () => {
  const { o, master } = await start();
  await expect(spawn(o, master, undefined, "hard")).rejects.toThrow('role worker has no tier "hard"; it has: normal');
  const t = await start(TIERS);
  const c = await spawn(t.o, t.master, undefined, "hard");
  expect(c.info).toMatchObject({ tier: "hard", model: "claude-opus-5-5", effort: "high" });
  expect(optionsOf(c)).toMatchObject({ model: "claude-opus-5-5", effort: "high" });
});

test("the tier comes from the task when the parameter is absent; a spec without effort sends none", async () => {
  const { o, master } = await start(TIERS);
  const id = add(o, master, { title: "Rename", tier: "mechanical" });
  const c = await spawn(o, master, id);
  expect(c.info).toMatchObject({ tier: "mechanical", model: "claude-haiku-4-5", effort: null });
  expect(optionsOf(c).effort).toBeUndefined();
  const normal = await spawn(o, master, undefined, "normal");
  expect(normal.info.tier).toBeUndefined();
  expect(normal.info.model).toBe("claude-haiku-5-5");
});

test("the child's task text ends with the files it owns", async () => {
  const { o, master } = await start();
  const a = add(o, master, { title: "A", files: ["a.ts", "b.ts"] });
  const c = await spawn(o, master, a);
  expect(JSON.stringify(inputs(c))).toContain("do it\\n\\nFiles you own: a.ts, b.ts");
});

test("the parent's result ends with Now free when a need was the last one", async () => {
  const { o, master } = await start();
  const a = add(o, master, { title: "First" });
  const b = add(o, master, { title: "Second", needs: [a] });
  const w = await spawn(o, master, a);
  await report(w);
  await Bun.sleep(5);
  const got = inputs(master).map((m) => JSON.stringify(m)).find((m) => m.includes("Result from Worker #1"))!;
  expect(got).toContain(`Now free: #${b} Second`);
});
