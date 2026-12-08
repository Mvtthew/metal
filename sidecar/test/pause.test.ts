import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { Event as EventSchema, Snapshot, type Event, type WorkflowRun } from "../src/protocol";

// Pause and resume of an agent, a step and a run. The agents are real AgentSessions whose `start` is replaced, so no
// model runs; `open` makes one look opened (a fake query whose interrupt ends the turn the way the SDK does).

let base: string;
let project: string;
let saved: string | undefined;
let events: Event[];
let started: { agent: string; text: string | null }[];
let o: Orchestrator;
const spies: { mockRestore(): void }[] = [];

const ROLE = (name: string, tools = "report_result, reply") => `---\nname: ${name}\nmodel: claude-haiku-5-5\ntools: [Read]\nmetal_tools: [${tools}]\n---\nYou are ${name}.\n`;

async function waitFor<T>(what: string, f: () => T | undefined | false, ms = 3000): Promise<T> {
  const end = Date.now() + ms;
  for (;;) {
    const v = f();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await Bun.sleep(5);
  }
}

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-pause-"));
  project = join(base, "project");
  mkdirSync(join(project, ".metal", "roles"), { recursive: true });
  mkdirSync(join(project, ".metal", "workflows"), { recursive: true });
  mkdirSync(join(base, "config", "workflows"), { recursive: true });
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  const roles = join(project, ".metal", "roles");
  writeFileSync(join(roles, "checker.md"), ROLE("checker"));
  writeFileSync(join(roles, "other.md"), ROLE("other"));
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml");
  started = [];
  spies.push(
    spyOn(AgentSession.prototype, "start").mockImplementation(function (this: AgentSession, text: string | null, _from: string) {
      started.push({ agent: this.info.name, text });
      // What the real start does: the session is open and the first turn runs.
      (this as any).started = true;
      (this as any).setStatus("running", "thinking");
    }),
  );
  events = [];
  o = new Orchestrator((e) => events.push(e), {
    watch: { worktreePollMs: 50, notesDebounceMs: 30 },
    probe: async (_a, state) => {
      state.ok = true;
      state.checked = true;
    },
  });
});

afterEach(() => {
  for (const e of events) EventSchema.parse(e);
  Snapshot.parse(o.snapshot());
  o.shutdown();
  for (const s of spies.splice(0)) s.mockRestore();
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
});

const sessions = () => (o as any).agents as Map<string, AgentSession>;
const status = (a: AgentSession) => a.info.status;
/** What the agent was sent since it was opened (the fake queue keeps it). */
const inputs = (a: AgentSession) => ((a as any).input.items as { message: { content: string } }[]).map((m) => m.message.content);
const projectFile = (name: string, text: string) => writeFileSync(join(project, ".metal", "workflows", `${name}.yaml`), text);
const logOf = (a: AgentSession) => a.events.filter((e) => e.kind === "system").map((e) => e.text);

/** Makes the agent look opened and in a turn. Its interrupt ends the turn the way the SDK does: with an error result. */
function open(agent: AgentSession, interrupts?: { n: number }) {
  const a = agent as any;
  a.started = true;
  a.q = {
    interrupt: async () => {
      if (interrupts) interrupts.n += 1;
      a.handle({ type: "result", subtype: "error_during_execution" });
    },
    close() {},
  };
  a.turnOpen = true;
  a.setStatus("running", "thinking");
  return agent;
}

/** A Master that has opened and sits idle (holding no slot), and a child of it. */
async function setup(cap = 20) {
  o.openProject(project);
  o.limits.maxConcurrent = cap;
  await o.sendToMaster("hello");
  const master = sessions().get(o.snapshot().agents[0]!.id)!;
  (master as any).setStatus("idle", "waiting for a message");
  return master;
}

async function child(parent: AgentSession, role = "checker", task = "do it") {
  const c = await (o as any).startChild(parent, role, task, task, { fanOut: false });
  return c as AgentSession;
}

async function end(agent: AgentSession, text = "all good") {
  (agent as any).settle("done", text, "finished");
  await agent.finished;
  await Bun.sleep(1);
}

test("pausing a running agent interrupts the turn, holds no slot, and its result is not final", async () => {
  const master = await setup();
  const c = open(await child(master));
  const calls = { n: 0 };
  open(c, calls);
  expect(await o.pauseAgent(c.info.id)).toBeNull();
  expect(calls.n).toBe(1);
  expect(c.info).toMatchObject({ status: "paused", now: "paused by you" });
  expect(c.isOpen).toBe(true); // the interrupted turn's result was not taken as the end
  expect(logOf(c)).toEqual(["paused by you"]);
  expect(o.snapshot().accounts[0]!.active).toBe(0);

  await o.resumeAgent(c.info.id);
  expect(c.info.status).toBe("running");
  expect(inputs(c)).toEqual(["You were paused by the user. Continue where you stopped."]);
  expect(logOf(c)).toEqual(["paused by you", "resumed by you"]);
  expect(c.isOpen).toBe(true);
});

test("while an agent is being paused, a stopped tool call is a plain line and the interrupted result adds none; interrupt is unchanged", async () => {
  const master = await setup();
  const c = await child(master);
  const a = c as any;
  const toolError = () => a.handle({ type: "user", message: { content: [{ type: "tool_result", is_error: true, content: "The user doesn't want to proceed with this tool use." }] } });
  open(c);
  a.q.interrupt = async () => {
    toolError();
    a.handle({ type: "result", subtype: "error_during_execution" });
  };
  await o.pauseAgent(c.info.id);
  expect(c.events.map((e) => [e.kind, e.text])).toEqual([
    ["system", "paused by you"],
    ["tool_result", "stopped by the pause"],
  ]);
  // After the result, an error result is an error again, and the plain interrupt records what it did before.
  await o.resumeAgent(c.info.id);
  toolError();
  expect(c.events.at(-1)).toMatchObject({ kind: "error", text: "The user doesn't want to proceed with this tool use." });
  a.q.interrupt = async () => a.handle({ type: "result", subtype: "error_during_execution" });
  await c.interrupt();
  expect(c.events.at(-1)).toMatchObject({ kind: "result", text: "Turn 2 interrupted · 0 tokens" });
});

test("agents that cannot be paused or resumed give an error", async () => {
  const master = await setup();
  await expect(o.pauseAgent(master.info.id)).rejects.toThrow("Master is not running.");
  const c = await child(master);
  await expect(o.resumeAgent(c.info.id)).rejects.toThrow("is not paused");
  await o.pauseAgent(c.info.id);
  await expect(o.pauseAgent(c.info.id)).rejects.toThrow("Checker #1 is not running.");
  await end(c);
  await expect(o.pauseAgent(c.info.id)).rejects.toThrow("is not running");
});

test("a paused agent that waits for approval has its approvals cancelled", async () => {
  const master = await setup();
  const c = open(await child(master));
  const decision = c.awaitingApproval("Bash: ls", () => o.requestApproval(c, "Bash", { command: "ls" }));
  expect(c.info.status).toBe("needs_approval");
  await o.pauseAgent(c.info.id);
  expect(await decision).toBe("deny");
  expect(o.snapshot().approvals.map((a) => a.status)).toEqual(["cancelled"]);
  expect(c.info.status).toBe("paused"); // finishing the approval did not move it back to running
});

test("a queued agent is taken out of the queue; resume puts it back and it starts under the normal rules", async () => {
  const master = await setup(1);
  const first = await child(master);
  expect(first.info.status).toBe("running"); // holds the only slot
  const second = await child(master);
  expect(second.info.status).toBe("queued");
  await o.pauseAgent(second.info.id);
  expect(second.info).toMatchObject({ status: "paused", now: "paused by you" });
  await end(first); // the slot frees, but the paused agent does not take it
  await Bun.sleep(5);
  expect(started.map((s) => s.agent)).toEqual(["Master", "Checker #1"]);
  expect(second.wasOpened).toBe(false);
  await o.resumeAgent(second.info.id);
  await waitFor("the second agent to start", () => started.some((s) => s.agent === "Checker #2"));
  expect(started.find((s) => s.agent === "Checker #2")!.text).toBe("do it");
});

test("pausing frees the slot, so a queued agent starts; resuming under a full cap queues", async () => {
  const master = await setup(1);
  const first = open(await child(master));
  const second = await child(master);
  expect(second.info.status).toBe("queued");
  await o.pauseAgent(first.info.id);
  await waitFor("the queued agent to start", () => started.some((s) => s.agent === "Checker #2"));

  await o.resumeAgent(first.info.id);
  expect(first.info.status).toBe("queued"); // the cap is full: it waits like any start
  expect(first.info.now).toContain("waits for a slot");
  expect(inputs(first)).toEqual([]);
  await end(second);
  expect(first.info.status).toBe("running");
  expect(inputs(first)).toEqual(["You were paused by the user. Continue where you stopped."]);
});

test("a message from the user resumes the agent with that message", async () => {
  const master = await setup();
  const c = open(await child(master));
  await o.pauseAgent(c.info.id);
  o.sendToAgent(c.info.id, "Use the other file instead.");
  await waitFor("the agent to continue", () => status(c) === "running");
  expect(inputs(c)).toEqual(["Use the other file instead."]);
  expect(o.snapshot().messages.at(-1)).toMatchObject({ kind: "you", text: "Use the other file instead." });

});

test("a message to a paused agent that was never opened is delivered at its start", async () => {
  const master = await setup(1);
  await child(master); // holds the only slot
  const queued = await child(master);
  expect(queued.info.status).toBe("queued");
  await o.pauseAgent(queued.info.id);
  o.sendToAgent(queued.info.id, "hi");
  await waitFor("the agent to be queued again", () => queued.info.status === "queued"); // a message resumes it; it waits for the slot
  // The message is queued; its `user` line is recorded when it is delivered, at the start.
  expect(queued.queueItems().map((i) => i.text)).toEqual(["hi"]);
  expect(queued.events.filter((e) => e.kind === "user")).toEqual([]);
});

test("a question and a child's result are kept while paused and delivered in order on resume", async () => {
  const master = await setup();
  const c = await child(master);
  const other = await child(master, "other");
  open(master); // the Master works
  // Master waits for its child in a spawn_agent call, then is paused.
  (master as any).blockedOnChild.push({ target: { finished: c.finished, owns: () => true, earlyText: () => "" }, wake: () => {} });
  await o.pauseAgent(master.info.id);
  expect(master.info.status).toBe("paused");

  const asked = o.askQuestion(other, { kind: "parent" }, "Which file?");
  asked.answer.catch(() => {});
  expect(master.info.status).toBe("paused");
  await end(c, "The report.");
  expect(inputs(master)).toEqual([]);
  expect(master.events.filter((e) => e.kind === "user").map((e) => e.text)).toEqual(["Question q1.1: Which file?", "Result from Checker #1: The report."]);

  await o.resumeAgent(master.info.id);
  expect(status(master)).toBe("running");
  // One child is done, the other (which asked) is not: the Master is told to wait for it.
  expect(inputs(master)).toEqual([
    "You were paused by the user. Continue where you stopped. Call wait_agent for the agents you started.\n\n[Question q1.1 from Other #1]\nWhich file?\nAnswer with the reply tool, id \"q1.1\".\n\n[Result from Checker #1]\nThe report.",
  ]);
});

test("the resume message tells a spawner that was waiting to call wait_agent while it has open children", async () => {
  const master = await setup();
  const c = await child(master);
  open(master);
  (master as any).blockedOnChild.push({ target: { finished: c.finished, owns: () => true, earlyText: () => "" }, wake: () => {} });
  expect(master.waitingOnChild).toBe(true);
  await o.pauseAgent(master.info.id);
  expect(master.waitingOnChild).toBe(false);
  expect(c.isOpen).toBe(true); // its children are not touched
  await o.resumeAgent(master.info.id);
  expect(inputs(master)).toEqual(["You were paused by the user. Continue where you stopped. Call wait_agent for the agents you started."]);
});

test("a question to a paused agent keeps timing out, and the answer to a paused asker is kept", async () => {
  const master = await setup();
  const asker = open(await child(master));
  const target = open(await child(master, "other"));
  await o.pauseAgent(target.info.id);
  const waiting = o.askQuestion(asker, { kind: "agent", name: target.info.name }, "Ready?");
  expect(target.events.filter((e) => e.kind === "user").map((e) => e.text)).toEqual(["Question q1.1: Ready?"]);
  // The asker is paused while it waits; the user then answers a question it had asked.
  const fromUser = o.askQuestion(asker, { kind: "user" }, "Which?");
  await o.pauseAgent(asker.info.id);
  const q = events.find((e) => e.event === "question.asked");
  if (q?.event !== "question.asked") throw new Error("no question");
  o.answerQuestion(q.question.id, "That one.");
  expect(await fromUser.answer).toBe("That one.");
  await o.resumeAgent(asker.info.id);
  expect(inputs(asker)).toEqual(["You were paused by the user. Continue where you stopped.\n\n[Answer to your question q1.2, from the user]\nThat one."]);
  void waiting.answer.catch(() => {});
});

test("stopping a paused agent works", async () => {
  const master = await setup();
  const c = open(await child(master));
  await o.pauseAgent(c.info.id);
  o.stop(c.info.id);
  expect(c.info.status).toBe("stopped");
  expect(c.isOpen).toBe(false);
});

// ---- workflows --------------------------------------------------------------------------------

const run = (id = "w1"): WorkflowRun => {
  const live = [...events].reverse().find((e) => e.event === "workflow.updated" && e.run.id === id);
  if (live?.event !== "workflow.updated") throw new Error(`no run ${id}`);
  return live.run;
};
const step = (id: string, runId = "w1") => run(runId).steps.find((s) => s.id === id)!;
const agentOf = (stepId: string, runId = "w1") =>
  waitFor(`the agent of ${stepId}`, () => {
    const info = o.snapshot().agents.find((a) => a.workflowRun === runId && a.workflowStep === stepId);
    return info ? sessions().get(info.id) : undefined;
  });
const agentsOf = (stepId: string) => o.snapshot().agents.filter((a) => a.workflowStep === stepId).map((a) => sessions().get(a.id)!);

const CHAIN = `description: Explore, approve, build, test.
steps:
  - {id: explore, title: Explore, role: checker, prompt: Map the code}
  - {id: approve, title: Approve plan, gate: approval, prompt: Check it, needs: [explore]}
  - {id: build, title: Build, role: other, prompt: Build it, needs: [approve]}
  - {id: test, title: Test, role: checker, prompt: Test it, needs: [build]}
`;

test("pausing a pending step holds it past its needs; resuming starts it", async () => {
  projectFile("chain", CHAIN);
  await setup();
  await o.workflowStartRequest("chain", "go");
  expect(run()).toMatchObject({ paused: false });
  await o.workflowPauseRequest("w1", "build");
  expect(step("build")).toMatchObject({ status: "pending", paused: true });
  expect(run().changes.at(-1)!.text).toBe("You paused step Build");
  await end(await agentOf("explore"));
  o.workflowGateRequest("w1", "approve", true, null);
  await Bun.sleep(20);
  expect(step("approve").status).toBe("done");
  expect(step("build")).toMatchObject({ status: "pending", paused: true }); // its needs are done, but it waits
  expect(agentsOf("build")).toEqual([]);
  expect(run().status).toBe("running"); // a run is not over while a step is paused

  await o.workflowResumeRequest("w1", "build");
  expect(run().changes.map((c) => c.text)).toContain("You resumed step Build");
  expect(step("build")).toMatchObject({ status: "running", paused: false });
  await end(await agentOf("build"));
  await end(await agentOf("test"));
  expect(run().status).toBe("done");
});

test("a gate and a finished step cannot be paused", async () => {
  projectFile("chain", CHAIN);
  await setup();
  await o.workflowStartRequest("chain", "go");
  await expect(o.workflowPauseRequest("w1", "approve")).rejects.toThrow("A gate already waits for you.");
  await expect(o.workflowPauseRequest("w1", "nope")).rejects.toThrow('no step "nope"');
  await end(await agentOf("explore"));
  await expect(o.workflowPauseRequest("w1", "explore")).rejects.toThrow("Explore has already finished.");
  await expect(o.workflowPauseRequest("w9", null)).rejects.toThrow("no workflow run");
});

test("pausing a running step pauses its open agents; resuming resumes them", async () => {
  projectFile("chain", CHAIN);
  await setup();
  await o.workflowStartRequest("chain", "go");
  const explorer = open(await agentOf("explore"));
  await o.workflowPauseRequest("w1", "explore");
  expect(step("explore")).toMatchObject({ status: "running", paused: true });
  expect(explorer.info.status).toBe("paused");
  expect(run().status).toBe("running");
  await o.workflowResumeRequest("w1", "explore");
  expect(step("explore").paused).toBe(false);
  expect(explorer.info.status).toBe("running");
});

const EACH = `description: One agent per file.
steps:
  - {id: find, title: Find, role: checker, prompt: List the files}
  - {id: fix, title: Fix one file, role: other, prompt: Fix the file, for_each: find}
`;

test("pausing a running for_each step pauses every item agent; resuming goes through the cap", async () => {
  projectFile("each", EACH);
  await setup(2);
  await o.workflowStartRequest("each", "go");
  const finder = await agentOf("find");
  o.reportItems(finder, ["a", "b", "c"]);
  await end(finder, "three");
  await waitFor("the item agents", () => agentsOf("fix").length === 3);
  const items = agentsOf("fix");
  expect(items.map(status)).toEqual(["running", "running", "queued"]); // the cap is 2
  open(items[0]!);
  open(items[1]!);
  await o.workflowPauseRequest("w1", "fix");
  expect(items.map(status)).toEqual(["paused", "paused", "paused"]);
  expect(step("fix").paused).toBe(true);
  expect(run().status).toBe("running");

  await o.workflowResumeRequest("w1", "fix");
  expect(step("fix").paused).toBe(false);
  expect(items.map(status)).toEqual(["running", "running", "queued"]);
  expect(inputs(items[0]!)).toEqual(["You were paused by the user. Continue where you stopped."]);
  expect(started.filter((s) => s.agent.startsWith("Other")).length).toBe(2); // the third was never opened yet
  await end(items[0]!);
  await waitFor("the third item to start", () => started.filter((s) => s.agent.startsWith("Other")).length === 3);
});

test("an agent of a paused step that starts later is paused as soon as it exists", async () => {
  projectFile("each", EACH);
  await setup();
  await o.workflowStartRequest("each", "go");
  const finder = await agentOf("find");
  o.reportItems(finder, ["a", "b"]);
  await o.workflowPauseRequest("w1", null); // the run is paused while the finder works
  expect(finder.info.status).toBe("paused");
  await end(finder, "two"); // it finished anyway
  await Bun.sleep(20);
  expect(step("fix")).toMatchObject({ status: "pending" }); // no step starts while the run is paused
  expect(agentsOf("fix")).toEqual([]);
});

test("a run pause holds new steps and gates until the resume, which goes on to done", async () => {
  projectFile("chain", CHAIN);
  await setup();
  await o.workflowStartRequest("chain", "go");
  const explorer = open(await agentOf("explore"));
  await o.workflowPauseRequest("w1", null);
  expect(run()).toMatchObject({ status: "running", paused: true });
  expect(run().changes.at(-1)!.text).toBe("You paused the run");
  expect(explorer.info.status).toBe("paused");

  await end(explorer, "mapped"); // it was done anyway
  await Bun.sleep(20);
  expect(step("explore").status).toBe("done");
  expect(step("approve").status).toBe("pending"); // the gate does not open
  expect(o.snapshot().agents.filter((a) => a.workflowStep === "build")).toEqual([]);

  await o.workflowResumeRequest("w1", null);
  expect(run()).toMatchObject({ status: "running", paused: false });
  expect(run().changes.map((c) => c.text)).toContain("You resumed the run");
  expect(step("approve").status).toBe("gate");

  // A gate that waits can be answered while the run is paused, but what follows waits.
  await o.workflowPauseRequest("w1", null);
  o.workflowGateRequest("w1", "approve", true, null);
  await Bun.sleep(20);
  expect(step("approve").status).toBe("done");
  expect(step("build").status).toBe("pending");
  await o.workflowResumeRequest("w1", null);
  await end(await agentOf("build"));
  await end(await agentOf("test"));
  expect(run()).toMatchObject({ status: "done", paused: false });
});

test("a run resume leaves the agents of a paused step paused", async () => {
  projectFile("each", `description: Two in parallel.\nsteps:\n  - {id: a, role: checker, prompt: A}\n  - {id: b, role: other, prompt: B}\n`);
  await setup();
  await o.workflowStartRequest("each", "go");
  const a = open(await agentOf("a"));
  const b = open(await agentOf("b"));
  await o.workflowPauseRequest("w1", "a");
  await o.workflowPauseRequest("w1", null);
  expect([a.info.status, b.info.status]).toEqual(["paused", "paused"]);
  await o.workflowResumeRequest("w1", null);
  expect([a.info.status, b.info.status]).toEqual(["paused", "running"]);
  expect(step("a").paused).toBe(true);
  // One agent of a paused step can be resumed by itself.
  await o.resumeAgent(a.info.id);
  expect(a.info.status).toBe("running");
  expect(step("a").paused).toBe(true);
});

test("stop works on a paused run: the flags are cleared and the paused agents stop", async () => {
  projectFile("chain", CHAIN);
  await setup();
  await o.workflowStartRequest("chain", "go");
  const explorer = open(await agentOf("explore"));
  await o.workflowPauseRequest("w1", "build");
  await o.workflowPauseRequest("w1", null);
  expect(explorer.info.status).toBe("paused");
  o.workflowStopRequest("w1");
  expect(run()).toMatchObject({ status: "stopped", paused: false });
  expect(run().steps.map((s) => [s.status, s.paused])).toEqual([["stopped", false], ["stopped", false], ["stopped", false], ["stopped", false]]);
  expect(explorer.info.status).toBe("stopped");
});

test("workflow_status says paused for the run and a paused step; a waiting caller keeps waiting", async () => {
  projectFile("chain", CHAIN);
  const master = await setup();
  await o.workflowStartRequest("chain", "go");
  const caller = o.workflowWaitable(master, "w1");
  let ended = false;
  void caller.finished.then(() => (ended = true));
  await o.workflowPauseRequest("w1", "build");
  await o.workflowPauseRequest("w1", null);
  const text = o.workflowStatus(master, "w1");
  expect(text).toContain("run w1: running, paused.");
  expect(text).toContain("- Build (build, other): pending, paused");
  expect(text).toMatch(/- Test \(test, checker\): pending$/);
  await Bun.sleep(20);
  expect(ended).toBe(false);
});
