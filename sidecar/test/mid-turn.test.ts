import { expect, test } from "bun:test";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentSession } from "../src/agent";
import type { Orchestrator } from "../src/orchestrator";
import { inputs, lastQueue, sdk, useChat, userLines } from "./chat-harness";

// 1.4.0: a text message that arrives while an agent's turn runs is handed to it at its next tool call (hook PostToolBatch,
// additionalContext), not at the end of the turn. Results, notes and messages with images keep waiting for the end.

const chat = useChat();
const PNG = Buffer.from("89504e470d0a1a0a0000000d49484452", "hex");
const ONE = "This arrived while you were working and takes effect now.";
const MANY = "These arrived while you were working and take effect now.";

/** The `PostToolBatch` hook of the agent's open session, called the way the SDK does after a batch of tool calls. */
async function batch(a: AgentSession, tools: string[] = ["Bash"]): Promise<string | null> {
  const q = chat.queries.filter((x) => x.owner === a).at(-1)!;
  const out: any = await q.options.hooks.PostToolBatch[0].hooks[0]({ hook_event_name: "PostToolBatch", tool_calls: tools.map((t, i) => ({ tool_name: t, tool_input: {}, tool_use_id: `c${i}` })) }, undefined, { signal: new AbortController().signal });
  if (!out || !out.hookSpecificOutput) return null;
  expect(out.hookSpecificOutput.hookEventName).toBe("PostToolBatch");
  return out.hookSpecificOutput.additionalContext;
}

async function worker(o: Orchestrator, parent: AgentSession): Promise<AgentSession> {
  const c = (await o.spawnChild(parent, "worker", "do it")) as AgentSession;
  sdk.init(c, `sess-${c.info.id}`);
  return c;
}

test("a message_agent text reaches a working agent at its next tool batch, as it would as a turn input, and not again at the turn end", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  const before = inputs(w).length;
  o.messageChild(master, "Worker #1", "use the other file");
  expect(inputs(w).slice(before)).toEqual([]);
  expect(await batch(w)).toBe(`${ONE}\n\n[Message from Master]\nuse the other file`);
  expect(w.pendingInput()).toEqual([]); // gone from the inbox, also for a restart
  expect(userLines(w).filter((e) => e.text.includes("use the other file"))).toHaveLength(1); // shown once
  expect(await batch(w)).toBeNull(); // not twice
  sdk.result(w); // no report: the nudge, and nothing else
  expect(inputs(w).slice(before).join("\n")).not.toContain("use the other file");
});

test("two messages go out together in order under the plural line", async () => {
  const { o, master } = await chat.withMaster();
  const lead = (await o.spawnChild(master, "worker", "x")) as AgentSession;
  sdk.init(lead, "s");
  o.messageChild(master, lead.info.name, "first");
  o.messageChild(master, lead.info.name, "second");
  expect(await batch(lead)).toBe(`${MANY}\n\n[Message from Master]\nfirst\n\n[Message from Master]\nsecond`);
});

test("the user's text message to a working agent is taken out of its queue and recorded when it is handed over", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  const before = inputs(w).length;
  o.sendToAgent(w.info.id, "stop using Bash for that");
  expect(lastQueue(chat.events, w.info.id)).toEqual(["stop using Bash for that"]);
  expect(userLines(w).map((e) => e.text)).not.toContain("stop using Bash for that");
  expect(await batch(w)).toBe(`${ONE}\n\nstop using Bash for that`);
  expect(lastQueue(chat.events, w.info.id)).toEqual([]);
  expect(userLines(w).filter((e) => e.text === "stop using Bash for that")).toEqual([expect.objectContaining({ from: "you" })]);
  expect(o.snapshot().queues).toEqual([]);
  sdk.result(w);
  expect(inputs(w).slice(before).join("\n")).not.toContain("stop using Bash");
});

test("it works for Master too: the user's message and a message mid-turn", async () => {
  const { o, master } = await chat.withMaster();
  await o.sendToMaster("and mention the docs");
  expect(await batch(master)).toBe(`${ONE}\n\nand mention the docs`);
  const before = inputs(master).length;
  sdk.result(master);
  expect(inputs(master).slice(before)).toEqual([]);
  expect(master.info.status).toBe("idle");
});

test("results, notes, questions and messages with images wait for the end of the turn", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  const before = inputs(master).length;
  w.reportResult("R1");
  sdk.result(w); // Worker #1's result reaches Master, whose first turn is still open
  await w.finished;
  await Bun.sleep(1);
  master.receiveNote("Not delivered: X has ended. message_agent reopens it.");
  const imgDir = join(chat.base, "img");
  mkdirSync(imgDir, { recursive: true });
  writeFileSync(join(imgDir, "a.png"), PNG);
  await o.sendToMaster("look at this", [join(imgDir, "a.png")]);
  expect(await batch(master)).toBeNull();
  expect(inputs(master).slice(before)).toEqual([]);
  expect(master.pendingInput()).toEqual(["[Result from Worker #1 (reported)]\nR1", "[Not delivered: X has ended. message_agent reopens it.]"]);
  sdk.result(master);
  const sent = inputs(master).slice(before);
  expect(sent).toHaveLength(1);
  expect(JSON.stringify(sent[0])).toContain("[Result from Worker #1 (reported)]\\nR1");
  expect(JSON.stringify(sent[0])).toContain("look at this");
});

test("text and a result together: the text goes now, the result at the end", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  const w2 = await worker(o, master);
  o.messageChild(master, w2.info.name, "hurry");
  w.reportResult("R1");
  sdk.result(w);
  await w.finished;
  await Bun.sleep(1);
  await o.sendToMaster("also this");
  expect(await batch(master)).toBe(`${ONE}\n\nalso this`);
  expect(master.pendingInput()).toEqual(["[Result from Worker #1 (reported)]\nR1"]);
  expect(await batch(w2)).toBe(`${ONE}\n\n[Message from Master]\nhurry`);
});

test("an agent that is ending its turn (report_result or wait in the batch) gets nothing mid-turn: it is delivered as before", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  const before = inputs(w).length;
  o.messageChild(master, "Worker #1", "one more thing");
  expect(await batch(w, ["mcp__metal__report_result"])).toBeNull();
  expect(await batch(w, ["mcp__metal__wait"])).toBeNull();
  expect(w.pendingInput()).toEqual(["[Message from Master]\none more thing"]);
  w.reportResult("done");
  expect(await batch(w)).toBeNull(); // reported: the turn is over, the rest goes at its end
  sdk.result(w);
  expect(inputs(w).slice(before)).toEqual(["[Message from Master]\none more thing"]); // one more turn before it settles
});

test("a turn that ends with no further tool call delivers the message at its end, as before", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  const before = inputs(w).length;
  o.messageChild(master, "Worker #1", "late note");
  sdk.result(w);
  expect(inputs(w).slice(before)).toEqual(["[Message from Master]\nlate note"]);
});

test("an interrupted or finished turn hands nothing over", async () => {
  const { o, master } = await chat.withMaster();
  const w = await worker(o, master);
  o.messageChild(master, "Worker #1", "x");
  sdk.result(w); // turn over, the message started the next one
  expect(w.pendingInput()).toEqual([]);
  o.messageChild(master, "Worker #1", "y"); // mid-turn again
  await w.interrupt();
  expect(await batch(w)).toBeNull();
});

test("the shared prompt says that a message reaches a working agent at its next tool call", async () => {
  const { master } = await chat.withMaster();
  const prompt = JSON.stringify(chat.queries[0]!.options.systemPrompt);
  expect(prompt).toContain("A message sent to an agent that is working reaches it at its next tool call");
  void master;
});
