import { beforeEach, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentSession } from "../src/agent";
import { NUDGE } from "../src/agent";
import type { Orchestrator } from "../src/orchestrator";
import { inputs, ROLE, sdk, sessions, useChat, userLines } from "./chat-harness";

// spawn_agent returns at once; a child's result reaches its parent as a message at the end of the parent's turn (or wakes it
// when it is idle); an agent finishes only through report_result; stop_agent and message_agent.

const chat = useChat();

beforeEach(() => {
  const roles = join(chat.project, ".metal", "roles");
  writeFileSync(join(roles, "master.md"), ROLE("master", "can_spawn: [worker, lead, plain]\n", "spawn_agent, report_result, reply"));
  writeFileSync(join(roles, "lead.md"), ROLE("lead", "can_spawn: [worker]\n", "spawn_agent, report_result, reply"));
  writeFileSync(join(roles, "plain.md"), ROLE("plain", "", "reply")); // no report_result
});

/** Starts a child the way spawn_agent does and gives it its session. */
async function spawn(o: Orchestrator, parent: AgentSession, role = "worker"): Promise<AgentSession> {
  const c = (await o.spawnChild(parent, role, "do it")) as AgentSession;
  sdk.init(c, `sess-${c.info.id}`);
  return c;
}

/** The child reports and its turn ends; its result reaches the parent. */
async function finish(c: AgentSession, text: string) {
  c.reportResult(text);
  sdk.result(c);
  await c.finished;
  await Bun.sleep(1);
}

const idleMaster = async () => {
  const { o, master } = await chat.withMaster();
  sdk.result(master); // the first turn ends: Master is idle
  expect(master.info.status).toBe("idle");
  return { o, master };
};

test("spawn_agent returns at once; an idle parent is woken by the child's result", async () => {
  const { o, master } = await idleMaster();
  const w = await spawn(o, master);
  expect(w.info.status).toBe("running"); // the child works; the parent was not held
  expect(master.info.status).toBe("idle");
  const before = inputs(master).length;
  await finish(w, "R1");
  expect(master.info.status).toBe("running");
  expect(inputs(master).slice(before)).toEqual(["[Result from Worker #1 (reported)]\nR1"]);
  expect(userLines(master).at(-1)).toMatchObject({ from: "Worker #1", text: "Result from Worker #1 (reported): R1" });
});

test("a result that arrives mid-turn is not pushed into the session; it goes out when the turn ends", async () => {
  const { o, master } = await chat.withMaster(); // the first turn is open
  const w = await spawn(o, master);
  const before = inputs(master).length;
  await finish(w, "R1");
  expect(inputs(master).slice(before)).toEqual([]);
  expect(master.pendingInput()).toEqual(["[Result from Worker #1 (reported)]\nR1"]);
  sdk.result(master);
  expect(inputs(master).slice(before)).toEqual(["[Result from Worker #1 (reported)]\nR1"]);
  expect(master.pendingInput()).toEqual([]);
  expect(master.info.status).toBe("running");
});

test("two results that arrive during a turn are one message", async () => {
  const { o, master } = await chat.withMaster();
  const a = await spawn(o, master);
  const b = await spawn(o, master);
  const before = inputs(master).length;
  await finish(b, "B");
  await finish(a, "A");
  sdk.result(master);
  expect(inputs(master).slice(before)).toEqual(["[Result from Worker #2 (reported)]\nB\n\n[Result from Worker #1 (reported)]\nA"]);
});

test("a result and a queued user message are one message, the result first", async () => {
  const { o, master } = await chat.withMaster();
  const w = await spawn(o, master);
  const before = inputs(master).length;
  master.sendFromUser("and one more thing", [], false); // queued: the turn is open
  await finish(w, "R1");
  expect(inputs(master).slice(before)).toEqual([]);
  sdk.result(master);
  expect(inputs(master).slice(before)).toEqual(["[Result from Worker #1 (reported)]\nR1\n\nand one more thing"]);
  expect(master.queueItems()).toEqual([]);
});

test("the result carries the worktree note of the child", async () => {
  const { o, master } = await idleMaster();
  spyOn(o as any, "worktreeClosing").mockResolvedValue("Its worktree has 2 commits that are not merged.");
  const w = await spawn(o, master);
  w.info.branch = "metal/run-1/worker-1";
  const before = inputs(master).length;
  await finish(w, "R1");
  expect(inputs(master).slice(before)).toEqual(["[Result from Worker #1 (reported)]\nR1\n\nIts worktree has 2 commits that are not merged."]);
});

test("a turn that ends without a report is nudged once, then closed with its last message", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  sdk.text(lead, "m1", "partial work");
  const before = inputs(lead).length;
  sdk.result(lead);
  expect(lead.info.status).toBe("running");
  expect(inputs(lead).slice(before)).toEqual([NUDGE]);
  expect(userLines(lead).at(-1)).toMatchObject({ text: NUDGE, from: "Metal" });
  sdk.text(lead, "m2", "still working on it");
  sdk.result(lead);
  expect(lead.info).toMatchObject({ status: "done", now: "finished without a report" });
  expect(await lead.finished).toBe("still working on it");
});

test("any other message clears the nudge: the next turn without a report is nudged again", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  sdk.result(lead); // nudged
  lead.receive("Message from Master", "carry on", "Master"); // arrives mid-turn
  sdk.result(lead); // the message goes out
  expect(inputs(lead).at(-1)).toBe("[Message from Master]\ncarry on");
  const n = inputs(lead).length;
  sdk.result(lead); // no report again: nudged again, not closed
  expect(lead.info.status).toBe("running");
  expect(inputs(lead).slice(n)).toEqual([NUDGE]);
});

test("no nudge while an agent it started is open; none for a role without report_result", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  const w = await spawn(o, lead);
  const before = inputs(lead).length;
  sdk.result(lead);
  expect(lead.info).toMatchObject({ status: "idle", now: "waiting for Worker #1" });
  expect(inputs(lead).slice(before)).toEqual([]);
  // the child's result wakes it; it reports and finishes
  await finish(w, "W");
  expect(inputs(lead).slice(before)).toEqual(["[Result from Worker #1 (reported)]\nW"]);
  expect(lead.reportResult("done")).toBe("Result recorded. End your turn now.");
  sdk.result(lead);
  expect(lead.info.status).toBe("done");
  expect(await lead.finished).toBe("done");

  const plain = await spawn(o, master, "plain");
  sdk.text(plain, "p1", "the answer");
  sdk.result(plain);
  expect(plain.info).toMatchObject({ status: "done", now: "finished" });
  expect(await plain.finished).toBe("the answer");
});

test("report_result is refused, with names, while agents or runs it started are open", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  const a = await spawn(o, lead);
  await spawn(o, lead);
  expect(lead.reportResult("early")).toBe("Not recorded: still open: Worker #1, Worker #2. Stop them with stop_agent or end your turn and wait for their results.");
  // a running workflow run is listed the same way
  spyOn((o as any).runs, "openRunsOf").mockReturnValue(["w3"]);
  o.stopChild(lead, a.info.name);
  expect(lead.reportResult("early")).toContain("still open: Worker #2, run w3.");
  sdk.result(lead);
  expect(lead.info.status).toBe("idle"); // the refused report was not recorded: it waits
  expect(lead.info.now).toBe("waiting for Worker #2, run w3");
});

test("a parent that fails or is stopped stops the agents it started", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  const w = await spawn(o, lead);
  sdk.result(lead, "error_max_turns");
  expect(lead.info.status).toBe("error");
  expect(w.info).toMatchObject({ status: "stopped", now: "stopped: Lead #1 ended" });
  await Bun.sleep(1);
  expect(lead.pendingInput()).toEqual([]);

  const second = await spawn(o, master, "lead");
  const child = await spawn(o, second);
  second.stop(); // not through the orchestrator's stop: the close itself takes the children down
  expect(child.info.status).toBe("stopped");
});

test("stop_agent stops the agent with what it started and sends no result message", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  const mid = await spawn(o, lead, "worker");
  const before = inputs(lead).length;
  expect(o.stopChild(lead, "Worker #1")).toBe("Stopped Worker #1.");
  expect(mid.info).toMatchObject({ status: "stopped", now: "stopped by Lead #1" });
  await Bun.sleep(1);
  expect(inputs(lead).slice(before)).toEqual([]);
  expect(lead.pendingInput()).toEqual([]);
  expect(o.openWork(lead)).toEqual([]);
  expect(() => o.stopChild(lead, "Worker #1")).toThrow("Worker #1 has already ended.");
  expect(() => o.stopChild(lead, "Nobody #9")).toThrow('you did not start an agent named "Nobody #9". Your agents: Worker #1.');
  // not an agent of someone else
  const other = await spawn(o, master);
  expect(() => o.stopChild(lead, other.info.name)).toThrow(/did not start/);
});

test("message_agent reaches the agent when its current turn ends", async () => {
  const { o, master } = await idleMaster();
  const w = await spawn(o, master);
  const before = inputs(w).length;
  expect(o.messageChild(master, "Worker #1", "use the other file")).toContain("Message sent to Worker #1");
  expect(inputs(w).slice(before)).toEqual([]);
  expect(userLines(w).at(-1)).toMatchObject({ from: "Master", text: "Message from Master: use the other file" });
  sdk.result(w);
  expect(inputs(w).slice(before)).toEqual(["[Message from Master]\nuse the other file"]);
  expect(w.info.status).toBe("running");
  expect(() => o.messageChild(master, "Nobody #9", "hi")).toThrow(/did not start/);
});

test("an idle agent that gets a message starts a turn at once", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  const w = await spawn(o, lead);
  sdk.result(lead); // idle, waiting for Worker #2
  const before = inputs(lead).length;
  o.messageChild(master, "Lead #1", "status?");
  expect(inputs(lead).slice(before)).toEqual(["[Message from Master]\nstatus?"]);
  expect(lead.info.status).toBe("running");
  void w;
});

test("the inbox survives an app restart", async () => {
  const { o, master } = await chat.withMaster(); // the first turn is open
  const w = await spawn(o, master);
  await finish(w, "R1");
  expect(master.pendingInput()).toEqual(["[Result from Worker #1 (reported)]\nR1"]);
  o.shutdown();
  chat.orchestrators.splice(chat.orchestrators.indexOf(o), 1);
  const o2 = chat.make();
  o2.openProject(chat.project);
  const again = sessions(o2).get(master.info.id)!;
  expect(again.info.status).toBe("interrupted");
  expect(again.pendingInput()).toEqual(["[Result from Worker #1 (reported)]\nR1"]);
});

test("a result for an interrupted parent is kept: the child that finishes after a restart is still awaited", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  await spawn(o, lead);
  o.shutdown();
  chat.orchestrators.splice(chat.orchestrators.indexOf(o), 1);
  const o2 = chat.make();
  o2.openProject(chat.project);
  const restored = [...sessions(o2).values()].find((a) => a.info.name === "Lead #1")!;
  expect(o2.openWork(restored).map((w) => w.label)).toEqual(["Worker #1"]);
  await o2.resumeAgent("a1.3");
  const child = sessions(o2).get("a1.3")!;
  child.reportResult("late result");
  (child as any).settle("done", "late result", "finished");
  await child.finished;
  await Bun.sleep(1);
  expect(restored.pendingInput()).toEqual(["[Result from Worker #1 (reported)]\nlate result"]);
});

test("an agent parked by a usage limit keeps its inbox until the limit resets", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  o.rateLimit(lead.account, { status: "rejected", rateLimitType: "five_hour", resetsAt: Math.floor(Date.now() / 1000) + 3600 });
  sdk.result(lead, "error_max_turns");
  expect(lead.info).toMatchObject({ status: "idle", now: "paused: usage limit" });
  const before = inputs(lead).length;
  lead.receive("Message from Master", "when you can", "Master");
  expect(inputs(lead).slice(before)).toEqual([]); // idle, but parked: nothing goes out
  expect(lead.pendingInput()).toEqual(["[Message from Master]\nwhen you can"]);
  (o as any).pauses.resume(lead.account.name, false);
  (o as any).pauseChanged(lead.account.name, "resumed");
  expect(inputs(lead).slice(before)).toEqual(["The usage limit has reset. Continue your task.\n\n[Message from Master]\nwhen you can"]);
  expect(lead.info.status).toBe("running");
  expect(lead.pendingInput()).toEqual([]);
});

// ---- asks ----------------------------------------------------------------------

test("an ask returns at once; the answer wakes an idle asker", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  const asked = o.askQuestion(lead, { kind: "parent" }, "Which file?");
  expect(asked).toEqual({ id: "q1.1", waitingFor: "Master" });
  expect(inputs(master).at(-1)).toBe('[Question q1.1 from Lead #1]\nWhich file?\nAnswer with the reply tool, id "q1.1".'); // wakes the idle Master
  sdk.result(lead); // the asker's turn ends with only the question open
  expect(lead.info).toMatchObject({ status: "idle", now: "waiting for an answer from Master" });
  expect(o.replyQuestion(master, "q1.1", "cli.py")).toBe("Answer sent to Lead #1.");
  await Bun.sleep(1);
  expect(inputs(lead).at(-1)).toBe("[Answer to q1.1 from Master]\ncli.py");
  expect(lead.info.status).toBe("running");
});

test("a question that times out reaches the asker as a No answer message", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  (o as any).router.opts.timeoutMs = 30;
  o.askQuestion(lead, { kind: "parent" }, "Which file?");
  sdk.result(lead);
  expect(lead.info.status).toBe("idle");
  const before = inputs(lead).length;
  await Bun.sleep(60);
  expect(inputs(lead).slice(before)).toHaveLength(1);
  expect(inputs(lead).at(-1)).toStartWith("[No answer to q1.1 from Master]\nNo answer came from Master within ");
  expect(lead.info.status).toBe("running");
});

test("two agents may ask each other at the same time", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  const plain = await spawn(o, master, "plain");
  o.askQuestion(lead, { kind: "agent", name: plain.info.name }, "Your view?");
  expect(() => o.askQuestion(plain, { kind: "agent", name: lead.info.name }, "And yours?")).not.toThrow();
  expect(lead.pendingInput().join()).toContain("[Question q1.2 from Plain #1]");
  expect(plain.pendingInput().join()).toContain("[Question q1.1 from Lead #1]");
});

test("ask_user answered by the user reaches Master as a message", async () => {
  const { o, master } = await idleMaster();
  expect(o.askQuestion(master, { kind: "user" }, "Which?")).toEqual({ id: "q1.1", waitingFor: "you" });
  o.answerQuestion("q1.1", "That one.");
  await Bun.sleep(1);
  expect(inputs(master).at(-1)).toBe("[Answer to q1.1 from the user]\nThat one.");
  expect(master.info.status).toBe("running");
});

test("closing the app tells an asker that no answer came; the note survives in its pending input", async () => {
  const { o, master } = await chat.withMaster();
  const lead = await spawn(o, master, "lead");
  o.askQuestion(lead, { kind: "user" }, "Which?");
  o.shutdown();
  chat.orchestrators.splice(chat.orchestrators.indexOf(o), 1);
  const note = "[No answer to q1.1 from the user]\nThe app was closed before an answer came. Ask again if you still need it.";
  expect(lead.pendingInput()).toEqual([note]);
  const o2 = chat.make();
  o2.openProject(chat.project);
  const again = [...sessions(o2).values()].find((a) => a.info.name === "Lead #1")!;
  expect(again.pendingInput()).toEqual([note]);
});

// ---- workflows -----------------------------------------------------------------

test("a step agent that ends without a report is nudged, then closed; the step settles and the report reaches the starter", async () => {
  const { o, master } = await idleMaster();
  mkdirSync(join(chat.project, ".metal", "workflows"), { recursive: true });
  writeFileSync(join(chat.project, ".metal", "workflows", "one.yaml"), "steps:\n  - {id: a, title: A, role: worker, prompt: do it}\n");
  o.workflowsRefresh();
  const before = inputs(master).length;
  expect(o.workflowStart(master, "one", "")).toStartWith("Workflow run w1 started.");
  expect(master.reportResult("early")).toContain("still open: run w1");
  let step: AgentSession | undefined;
  for (let i = 0; i < 100 && !step; i++) {
    step = [...sessions(o).values()].find((a) => a.info.workflowRun === "w1");
    if (!step) await Bun.sleep(5);
  }
  if (!step) throw new Error("the step agent did not start");
  sdk.init(step, "sess-step");
  sdk.text(step, "m1", "I looked at it");
  sdk.result(step);
  expect(inputs(step).at(-1)).toBe(NUDGE);
  expect(step.info.status).toBe("running");
  sdk.result(step);
  expect(step.info).toMatchObject({ status: "done", now: "finished without a report" });
  await Bun.sleep(5);
  expect(o.snapshot().workflowRuns[0]).toMatchObject({ id: "w1", status: "done" });
  expect(o.snapshot().workflowRuns[0]!.steps[0]).toMatchObject({ status: "done", result: "I looked at it" });
  expect(inputs(master).slice(before)).toHaveLength(1);
  expect(inputs(master).at(-1)).toStartWith("[Workflow run w1 ended]\nWorkflow one, run w1: done.");
});

// ---- long results for Master -------------------------------------------------------

const lines = (n: number) => Array.from({ length: n }, (_, i) => `line ${i}`).join("\n");

test("a result of exactly 1,500 characters reaches Master whole; 1,501 is cut and saved as an artifact", async () => {
  const { o, master } = await idleMaster();
  const w = await spawn(o, master);
  await finish(w, "x".repeat(1500));
  expect(inputs(master).at(-1)).toBe(`[Result from Worker #1 (reported)]\n${"x".repeat(1500)}`);
  sdk.result(master);
  const w2 = await spawn(o, master);
  const long = lines(400); // 1,501+ characters, with line ends
  expect(long.length).toBeGreaterThan(1500);
  await finish(w2, long);
  const got = inputs(master).at(-1) as string;
  const body = got.slice("[Result from Worker #2 (reported)]\n".length);
  const [head, note] = body.split("\n\n");
  expect(head!.length).toBeLessThanOrEqual(1200);
  expect(long.startsWith(head!)).toBe(true);
  expect(long[head!.length]).toBe("\n"); // cut at a line end
  expect(note).toBe(`[Cut. ${long.length.toLocaleString("en-US")} characters in all; the full text is artifact results/${w2.info.id}-worker-2.md (artifact_get).]`);
  expect(readFileSync(join(chat.project, ".metal", "artifacts", "results", `${w2.info.id}-worker-2.md`), "utf8")).toBe(long);
  expect(o.snapshot().artifacts.find((a) => a.name === `results/${w2.info.id}-worker-2.md`)).toMatchObject({ kind: "report" });
  // exactly one character over the limit
  sdk.result(master);
  const w3 = await spawn(o, master);
  await finish(w3, "y".repeat(1501));
  expect(inputs(master).at(-1)).toContain("[Cut. 1,501 characters in all;");
});

test("a parent that is not Master gets the full result", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  const w = await spawn(o, lead);
  sdk.result(lead); // idle, waiting for the Worker
  await finish(w, lines(2000));
  expect(inputs(lead).at(-1)).toBe(`[Result from Worker #1 (reported)]\n${lines(2000)}`);
  expect(existsSync(join(chat.project, ".metal", "artifacts", "results"))).toBe(false);
});

test("when the artifact cannot be written Master gets the first 20,000 characters and the reason", async () => {
  const { o, master } = await idleMaster();
  spyOn(o as any, "artifactPut").mockImplementation(() => {
    throw new Error("the disk is full");
  });
  const w = await spawn(o, master);
  const long = "z".repeat(25_000);
  await finish(w, long);
  expect(inputs(master).at(-1)).toBe(`[Result from Worker #1 (reported)]\n${"z".repeat(20_000)}\n\n[Could not save the full text as an artifact (the disk is full); this is the first 20,000 of 25,000 characters.]`);
});

test("a run report for Master is cut the same way", async () => {
  const { o, master } = await idleMaster();
  mkdirSync(join(chat.project, ".metal", "workflows"), { recursive: true });
  writeFileSync(join(chat.project, ".metal", "workflows", "one.yaml"), "steps:\n  - {id: a, title: A, role: worker, prompt: do it}\n");
  o.workflowsRefresh();
  o.workflowStart(master, "one", "");
  let step: AgentSession | undefined;
  for (let i = 0; i < 100 && !step; i++) {
    step = [...sessions(o).values()].find((a) => a.info.workflowRun === "w1");
    if (!step) await Bun.sleep(5);
  }
  sdk.init(step!, "sess-step");
  step!.reportResult(lines(500));
  sdk.result(step!);
  await Bun.sleep(10);
  const got = inputs(master).at(-1) as string;
  expect(got).toStartWith("[Workflow run w1 ended]\nWorkflow one, run w1: done.");
  expect(got).toContain("the full text is artifact results/run-w1.md (artifact_get).]");
  expect(readFileSync(join(chat.project, ".metal", "artifacts", "results", "run-w1.md"), "utf8")).toContain("line 499");
});

test("a role with tools: [] is given no built-in tools", async () => {
  const roles = join(chat.project, ".metal", "roles");
  writeFileSync(join(roles, "master.md"), `---\nname: master\nmodel: claude-haiku-5-5\ntools: []\nallowed_tools: []\nmetal_tools: [spawn_agent, reply]\ncan_spawn: [worker]\n---\nYou are master.\n`);
  const { master } = await chat.withMaster();
  expect(master.role.tools).toEqual([]);
  expect(chat.queries.find((q) => q.owner === master)!.options.tools).toEqual([]);
});

// ---- how a child ended: the label of its result --------------------------------

const CLOSED_LINE = (name: string) => `${name} is closed. message_agent reopens it with its context.`;

test("a result is labelled by how the child ended: reported, ended without a report, failed, stopped", async () => {
  const { o, master } = await idleMaster();
  const after = (n: number) => inputs(master).slice(n);

  // reported: no closing line
  let n = inputs(master).length;
  const w1 = await spawn(o, master);
  await finish(w1, "R1");
  expect(w1.info.ending).toBe("reported");
  expect(after(n)).toEqual(["[Result from Worker #1 (reported)]\nR1"]);
  sdk.result(master);

  // ended without a report: nudged once, then closed with its last text
  n = inputs(master).length;
  const w2 = await spawn(o, master);
  sdk.text(w2, "m1", "all I have");
  sdk.result(w2); // nudged
  sdk.result(w2); // closed
  await w2.finished;
  await Bun.sleep(1);
  expect(w2.info.ending).toBe("unreported");
  expect(after(n)).toEqual([`[Result from Worker #2 (ended without a report)]\n${"all I have"}\n\n${CLOSED_LINE("Worker #2")}`]);
  sdk.result(master);

  // failed
  n = inputs(master).length;
  const w3 = await spawn(o, master);
  sdk.text(w3, "m2", "half done");
  sdk.result(w3, "error_max_turns");
  await w3.finished;
  await Bun.sleep(1);
  expect(w3.info).toMatchObject({ status: "error", ending: "failed" });
  expect(after(n)).toEqual([`[Result from Worker #3 (failed)]\nhalf done\n\n${CLOSED_LINE("Worker #3")}`]);
  sdk.result(master);

  // stopped by the user (a parent that stops its child gets no result at all)
  n = inputs(master).length;
  const w4 = await spawn(o, master);
  o.stop(w4.info.id, "stopped by you");
  await w4.finished;
  await Bun.sleep(1);
  expect(w4.info).toMatchObject({ status: "stopped", ending: "stopped" });
  expect(after(n)).toEqual([`[Result from Worker #4 (stopped)]\nstopped by you\n\n${CLOSED_LINE("Worker #4")}`]);
});

test("ending is null while an agent is open and for a role without report_result that finished normally", async () => {
  const { o, master } = await idleMaster();
  expect(master.info.ending).toBeNull();
  const plain = await spawn(o, master, "plain");
  expect(plain.info.ending).toBeNull();
  sdk.text(plain, "p1", "the answer");
  sdk.result(plain);
  await plain.finished;
  await Bun.sleep(1);
  expect(plain.info).toMatchObject({ status: "done", ending: null });
  // no label and no closing line: there is nothing to say about how it ended
  expect(inputs(master).at(-1)).toBe("[Result from Plain #1]\nthe answer");
});

test("a Master cut keeps the closing line of a child that did not report", async () => {
  const { o, master } = await idleMaster();
  const w = await spawn(o, master);
  const long = lines(400);
  expect(long.length).toBeGreaterThan(1500);
  sdk.text(w, "m1", long);
  sdk.result(w, "error_max_turns"); // failed
  await w.finished;
  await Bun.sleep(1);
  const got = inputs(master).at(-1) as string;
  expect(got.startsWith("[Result from Worker #1 (failed)]\n")).toBe(true);
  expect(got).toContain("[Cut. ");
  expect(got.endsWith(`\n\n${CLOSED_LINE("Worker #1")}`)).toBe(true);
  // the artifact holds the child's text only
  expect(readFileSync(join(chat.project, ".metal", "artifacts", "results", `${w.info.id}-worker-1.md`), "utf8")).toBe(long);
});

// ---- the concurrency cap holds for wakes and for spawners ------------------------

/** Agents that hold a slot now, with or without the Master. */
const slotsHeld = (o: Orchestrator, withMaster = true) =>
  [...sessions(o).values()].filter((a) => a.isOpen && ["starting", "running", "needs_approval"].includes(a.info.status) && (withMaster || !a.isPersistent));

test("five idle parents woken at cap 2 never run more than 2 at a time; the others wait with a wake entry", async () => {
  const { o, master } = await idleMaster();
  o.limits.maxConcurrent = 20;
  o.limits.fanOutApproval = 100;
  const leads: AgentSession[] = [];
  const workers: AgentSession[] = [];
  for (let i = 0; i < 5; i++) {
    const lead = await spawn(o, master, "lead");
    workers.push(await spawn(o, lead));
    sdk.result(lead); // the turn ends with the Worker open: idle, waiting
    leads.push(lead);
  }
  o.limits.maxConcurrent = 2;
  let peak = 0;
  const watch = () => (peak = Math.max(peak, slotsHeld(o, false).length));
  for (const [i, w] of workers.entries()) {
    await finish(w, "r");
    // the Workers that were started before the cap went down are still running; a woken Lead takes only a slot that is free
    expect(slotsHeld(o, false).length).toBeLessThanOrEqual(Math.max(2, workers.length - 1 - i));
  }
  peak = 0;
  // all five Workers are done: two Leads run, three wait for a slot with their result in the inbox
  expect(leads.map((l) => l.info.status)).toEqual(["running", "running", "idle", "idle", "idle"]);
  expect(leads.slice(2).map((l) => l.info.now)).toEqual(["has input, waits for a slot", "has input, waits for a slot", "has input, waits for a slot"]);
  expect(leads[2]!.pendingInput()).toEqual(["[Result from Worker #3 (reported)]\nr"]);
  expect(o.snapshot().accounts.map((a) => a.queued)).toEqual([3]);
  // they are woken in order, one for each slot that frees
  for (let i = 0; i < 5; i++) {
    const lead = leads[i]!;
    expect(lead.info.status).toBe("running");
    lead.reportResult(`lead ${i + 1} done`);
    sdk.result(lead);
    await lead.finished;
    await Bun.sleep(1);
    watch();
    sdk.result(master); // the Master (counted, never held) was woken by the result and ends its turn
    expect(slotsHeld(o, false).length).toBeLessThanOrEqual(2);
    if (i < 3) expect(leads[i + 2]!.info.status).toBe("running");
  }
  expect(peak).toBeLessThanOrEqual(2);
  expect(leads.map((l) => l.info.status)).toEqual(["done", "done", "done", "done", "done"]);
  expect(o.snapshot().accounts.map((a) => a.queued)).toEqual([0]);
});

test("cap 1: Master -> Leader -> Developer completes; each child starts when its spawner's turn ends", async () => {
  const { o, master } = await chat.withMaster(); // the Master's first turn is open: it holds the only slot
  o.limits.maxConcurrent = 1;
  const lead = (await o.spawnChild(master, "lead", "plan it")) as AgentSession;
  expect(lead.info.status).toBe("queued");
  expect(lead.info.now).toContain("waits for a slot");
  sdk.result(master); // the spawner's turn ends: it is idle, holds no slot, the Leader starts
  expect(lead.info.status).toBe("running");
  sdk.init(lead, "sess-lead");
  const dev = (await o.spawnChild(lead, "worker", "build it")) as AgentSession;
  expect(dev.info.status).toBe("queued");
  expect(slotsHeld(o).map((a) => a.info.name)).toEqual(["Lead #1"]);
  sdk.result(lead); // idle, waiting for the Developer: the Developer starts
  expect(lead.info.status).toBe("idle");
  expect(dev.info.status).toBe("running");
  sdk.init(dev, "sess-dev");
  expect(slotsHeld(o).map((a) => a.info.name)).toEqual(["Worker #1"]);
  await finish(dev, "built");
  // the Leader is woken by the result: a slot is free
  expect(lead.info.status).toBe("running");
  expect(inputs(lead).at(-1)).toBe("[Result from Worker #1 (reported)]\nbuilt");
  expect(slotsHeld(o).map((a) => a.info.name)).toEqual(["Lead #1"]);
  await finish(lead, "all built");
  // the Master is woken by the Leader's result
  expect(master.info.status).toBe("running");
  expect(inputs(master).at(-1)).toBe("[Result from Lead #1 (reported)]\nall built");
});

test("the Master is counted but never held: a user message and a result reach it while the cap is full", async () => {
  const { o, master } = await idleMaster();
  o.limits.maxConcurrent = 1;
  const w = await spawn(o, master); // holds the only slot
  expect(w.info.status).toBe("running");
  await o.sendToMaster("are you there?");
  expect(master.info.status).toBe("running");
  expect(master.info.now).not.toContain("slot");
  expect(inputs(master).at(-1)).toBe("are you there?");
  sdk.result(master);
  expect(master.info.status).toBe("idle");
  // a result wakes it too, though it makes two agents on a cap of one
  const w2 = await spawn(o, master);
  expect(w2.info.status).toBe("queued"); // the cap is full: the new Worker waits
  await finish(w, "R");
  expect(master.info.status).toBe("running");
  expect(slotsHeld(o).length).toBeLessThanOrEqual(2); // the Master and the Worker that took the free slot
});

test("a user message to an idle agent at a full cap stays queued, visibly, until a slot frees", async () => {
  const { o, master } = await idleMaster();
  o.limits.maxConcurrent = 20;
  const lead = await spawn(o, master, "lead");
  const w = await spawn(o, lead);
  sdk.result(lead); // idle, waiting for the Worker
  o.limits.maxConcurrent = 1;
  expect(w.info.status).toBe("running"); // holds the only slot
  o.sendToAgent(lead.info.id, "change of plan");
  expect(lead.info).toMatchObject({ status: "idle", now: "has input, waits for a slot" });
  expect(lead.queueItems().map((i) => i.text)).toEqual(["change of plan"]);
  expect(userLines(lead).some((e) => e.text === "change of plan")).toBe(false); // recorded at delivery
  await finish(w, "r");
  expect(lead.info.status).toBe("running");
  expect(lead.queueItems()).toEqual([]);
  expect(inputs(lead).at(-1)).toContain("change of plan");
});
