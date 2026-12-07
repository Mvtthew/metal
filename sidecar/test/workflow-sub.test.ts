import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { Event as EventSchema, Snapshot, type Event, type WorkflowRun } from "../src/protocol";
import { Store } from "../src/store";
import { git } from "../src/worktree";

// The agents are real AgentSessions whose `start` is replaced, so no model runs. A test ends an agent
// by settling it, which is what the session does itself when its turn ends.

let base: string;
let project: string;
let saved: string | undefined;
let events: Event[];
let started: { agent: string; text: string | null; message: string | null }[];
let o: Orchestrator;
const spies: { mockRestore(): void }[] = [];

const ROLE = (name: string, extra = "", tools = "report_result, reply") =>
  `---\nname: ${name}\nmodel: claude-haiku-5-5\ntools: [Read]\nmetal_tools: [${tools}]\n${extra}---\nYou are ${name}.\n`;

const AGENT = (id: string, desc: string) => `  - id: ${id}\n    role: checker\n    prompt: ${desc}\n`;

async function g(cwd: string, ...args: string[]) {
  const r = await git(cwd, ["-c", "user.name=Test", "-c", "user.email=test@example.com", ...args]);
  if (r.code !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr}`);
  return r.stdout;
}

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
  base = mkdtempSync(join(tmpdir(), "metal-wf-sub-"));
  project = join(base, "project");
  mkdirSync(join(project, ".metal", "roles"), { recursive: true });
  mkdirSync(join(project, ".metal", "workflows"), { recursive: true });
  mkdirSync(join(base, "config", "workflows"), { recursive: true });
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  const roles = join(project, ".metal", "roles");
  writeFileSync(join(roles, "dev.md"), ROLE("dev", "isolation: worktree\n"));
  writeFileSync(join(roles, "checker.md"), ROLE("checker"));
  writeFileSync(join(roles, "other.md"), ROLE("other"));
  writeFileSync(join(roles, "lead.md"), ROLE("lead", "", "report_result, reply, workflow_list, workflow_run, workflow_status"));
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml");
  started = [];
  spies.push(
    spyOn(AgentSession.prototype, "start").mockImplementation(function (this: AgentSession, text: string | null, _from: string) {
      started.push({ agent: this.info.name, text, message: text === null ? null : this.firstMessage(text) });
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

const projectFile = (name: string, text: string) => writeFileSync(join(project, ".metal", "workflows", `${name}.yaml`), text);
const globalFile = (name: string, text: string) => writeFileSync(join(base, "config", "workflows", `${name}.yaml`), text);

/** Opens the project and a Master (its start is replaced, so it only exists). */
async function open() {
  o.openProject(project);
  o.limits.maxConcurrent = 20;
  await o.sendToMaster("hello");
  return o.snapshot().agents[0]!;
}


/** A real session that is not registered with the orchestrator, standing for a Leader or Master that calls the tools. */
function caller(roleName = "lead", id = "a0") {
  const roles = (o as any).roles as Map<string, any>;
  const role = { ...roles.get(roleName), name: "boss", title: "Boss", canSpawn: [] };
  return new AgentSession(o, { id, name: "Boss", role, account: (o as any).accounts.get("me"), cwd: project, depth: 0, parent: null, task: "t", persistent: false, model: "m" });
}

const sessions = () => (o as any).agents as Map<string, AgentSession>;
const run = (id = "w1"): WorkflowRun => {
  const live = [...events].reverse().find((e) => e.event === "workflow.updated" && e.run.id === id);
  if (live?.event !== "workflow.updated") throw new Error(`no run ${id}`);
  return live.run;
};
const step = (id: string, runId = "w1") => run(runId).steps.find((s) => s.id === id)!;
const agentOf = (stepId: string, runId = "w1") =>
  waitFor(`the agent of ${stepId} in ${runId}`, () => {
    const info = o.snapshot().agents.find((a) => a.workflowRun === runId && a.workflowStep === stepId && a.workflowItem == null);
    return info ? sessions().get(info.id) : undefined;
  });
/** Makes the agent look opened and in a turn; its interrupt ends the turn the way the SDK does. */
function look(agent: AgentSession) {
  const a = agent as any;
  a.started = true;
  a.q = { interrupt: async () => a.handle({ type: "result", subtype: "error_during_execution" }), close() {} };
  a.turnOpen = true;
  a.setStatus("running", "thinking");
  return agent;
}
async function end(agent: AgentSession, status: "done" | "error" = "done", text = "all good") {
  (agent as any).settle(status, text, status === "done" ? "finished" : "ended: error_max_turns");
  await agent.finished;
  await Bun.sleep(1);
}
const messageOf = (name: string) => started.find((s) => s.agent === name)?.message;

async function begin() {
  o.openProject(project);
  o.limits.maxConcurrent = 20;
  await o.sendToMaster("hello");
  return o.snapshot().agents[0]!;
}

const FIX_ONE = `description: Fix and check one file.
steps:
  - {id: build, title: Build, role: checker, prompt: Fix it}
  - {id: test, title: Test, role: other, prompt: Check it, needs: [build]}
`;
const FIX_ALL = `description: Find, then fix.
steps:
  - {id: find, title: Find, role: checker, prompt: List the files}
  - {id: fix, title: Fix, workflow: fix-one, prompt: Handle the lint warnings., needs: [find]}
  - {id: after, title: After, role: other, prompt: Summarize, needs: [fix]}
`;
const EACH_ALL = `description: Find, then fix each.
steps:
  - {id: find, title: Find, role: checker, prompt: List the files}
  - {id: fix, title: Fix, workflow: fix-one, for_each: find}
  - {id: after, title: After, role: other, prompt: Summarize, needs: [fix]}
`;

test("a workflow step runs a child to done; its leaf result reaches the next parent step", async () => {
  projectFile("fix-one", FIX_ONE);
  projectFile("fix-all", FIX_ALL);
  const master = await begin();
  await o.workflowStartRequest("fix-all", "Fix the lint warnings.");
  await end(await agentOf("find"), "done", "Two files.");

  const fix = await waitFor("the child run", () => step("fix").childRunIds?.length === 1 && step("fix"));
  expect(fix).toMatchObject({ status: "running", childRunIds: ["w2"], agentIds: [], kind: "workflow", workflow: "fix-one", role: null });
  expect(run("w2")).toMatchObject({ id: "w2", number: 2, name: "fix-one", status: "running", parentRunId: "w1", parentStepId: "fix", parentItem: null, parentAgentId: master.id, startedBy: { agentId: null, name: "You" } });
  expect(run("w2").input).toBe("Fix the lint warnings.\n\nHandle the lint warnings.\n\n## Results of the steps before this one\n### Find\nTwo files.");
  expect(run("w2").steps[0]).toMatchObject({ workflow: null, childRunIds: [] });
  expect(run("w1")).toMatchObject({ parentRunId: null, parentStepId: null, parentItem: null });
  expect(run("w2").changes[0]!.text).toBe("Run w1 started run 2 from the project workflow fix-one (step Fix)");
  expect(run().changes.map((c) => c.text)).toContain("Fix started run 2");

  const build = await agentOf("build", "w2");
  expect(build.info).toMatchObject({ parentId: master.id, depth: 1, workflowRun: "w2" });
  expect(messageOf("Checker #2")).toBe("Fix it\n\n## Input for this run\nFix the lint warnings.\n\nHandle the lint warnings.\n\n## Results of the steps before this one\n### Find\nTwo files.");
  expect(o.workflowStatus(master as any, "w1")).toContain("- Fix (fix, runs fix-one as w2): running");
  await end(build, "done", "Fixed.");
  expect(step("fix").status).toBe("running");
  await end(await agentOf("test", "w2"), "done", "Checked.");
  expect(run("w2")).toMatchObject({ status: "done", note: null });
  expect(step("fix")).toMatchObject({ status: "done", result: "Checked.", note: null, agentIds: [] }); // the only leaf: just its result

  const after = await agentOf("after");
  expect(messageOf("Other #2")).toContain("## Results of the steps before this one\n### Fix\nChecked.");
  await end(after);
  expect(run().status).toBe("done");
  expect(o.workflowStatus(master as any, "w1")).toContain("- Fix (fix, runs fix-one as w2): done");

  // Stored with the run; parents come before children in the snapshot.
  const stored = new Store(project);
  expect(stored.loadWorkflowRun("w2")!.run.parentRunId).toBe("w1");
  expect(stored.loadWorkflowRun("w1")!.results.fix).toBe("Checked.");
  stored.close();
  expect(o.snapshot().workflowRuns.map((r) => r.id)).toEqual(["w1", "w2"]);
});

test("two leaves of the child come back as titled parts", async () => {
  projectFile("fix-one", "steps:\n  - {id: a, title: A, role: checker, prompt: one}\n  - {id: b, title: B, role: other, prompt: two}\n");
  projectFile("fix-all", "steps:\n  - {id: fix, title: Fix, workflow: fix-one}\n");
  await begin();
  await o.workflowStartRequest("fix-all", "");
  expect(run("w2").input).toBe(""); // no input, no prompt, nothing before
  await end(await agentOf("a", "w2"), "done", "Result A");
  await end(await agentOf("b", "w2"), "done", "Result B");
  expect(step("fix")).toMatchObject({ status: "done", result: "### A\nResult A\n\n### B\nResult B" });
  expect(run().status).toBe("done");
});

test("a for_each workflow step runs one child per item, all together", async () => {
  projectFile("fix-one", FIX_ONE);
  projectFile("fix-all", EACH_ALL);
  const master = await begin();
  await o.workflowStartRequest("fix-all", "Goal.");
  const finder = await agentOf("find");
  o.reportItems(finder, ["src/cli.py", "src/config.py"]);
  await end(finder, "done", "Two files.");

  await waitFor("both children", () => step("fix").childRunIds?.length === 2);
  expect(step("fix")).toMatchObject({ status: "running", childRunIds: ["w2", "w3"], agentIds: [] });
  expect(step("fix").items!.map((i) => [i.index, i.status, i.agentId, i.runId])).toEqual([
    [1, "running", null, "w2"],
    [2, "running", null, "w3"],
  ]);
  expect(run("w2")).toMatchObject({ parentRunId: "w1", parentStepId: "fix", parentItem: 1 });
  expect(run("w3")).toMatchObject({ parentRunId: "w1", parentStepId: "fix", parentItem: 2 });
  expect(run("w3").input).toBe("Goal.\n\n## Item 2 of 2\nsrc/config.py\n\n## Results of the steps before this one\n### Find\nTwo files.");
  expect(o.snapshot().agents.filter((a) => a.workflowRun === "w2" || a.workflowRun === "w3").map((a) => a.parentId)).toEqual([master.id, master.id]);

  await end(await agentOf("build", "w3"));
  await end(await agentOf("test", "w3"), "done", "config ok");
  expect(step("fix").items!.map((i) => i.status)).toEqual(["running", "done"]);
  expect(step("fix").items![1]).toMatchObject({ result: "config ok", runId: "w3" });
  await end(await agentOf("build", "w2"));
  await end(await agentOf("test", "w2"), "done", "cli ok");
  expect(step("fix")).toMatchObject({ status: "done", result: "### Item 1: src/cli.py\ncli ok\n\n### Item 2: src/config.py\nconfig ok" });
  await end(await agentOf("after"));
  expect(run().status).toBe("done");
  expect(o.snapshot().workflowRuns.map((r) => r.id)).toEqual(["w1", "w2", "w3"]);
});

test("a child that fails fails the step and skips what needs it", async () => {
  projectFile("fix-one", FIX_ONE);
  projectFile("fix-all", FIX_ALL);
  await begin();
  await o.workflowStartRequest("fix-all", "");
  await end(await agentOf("find"));
  await end(await agentOf("build", "w2"), "error", "boom");
  expect(run("w2")).toMatchObject({ status: "failed", note: "Build failed" });
  expect(step("test", "w2").status).toBe("skipped");
  expect(step("fix")).toMatchObject({ status: "failed", note: "Run w2 failed: Build failed", result: null });
  expect(step("after")).toMatchObject({ status: "skipped", note: "Fix failed" });
  expect(run()).toMatchObject({ status: "failed", note: "Fix failed" });
});

test("an item whose child fails: the other child goes on, then the step fails with the count", async () => {
  projectFile("fix-one", FIX_ONE);
  projectFile("fix-all", EACH_ALL);
  await begin();
  await o.workflowStartRequest("fix-all", "");
  const finder = await agentOf("find");
  o.reportItems(finder, ["a", "b"]);
  await end(finder);
  await waitFor("both children", () => step("fix").childRunIds?.length === 2);
  await end(await agentOf("build", "w2"), "error");
  expect(step("fix").items![0]).toMatchObject({ status: "failed", note: "Run w2 failed: Build failed" });
  expect(step("fix").status).toBe("running");
  await end(await agentOf("build", "w3"));
  await end(await agentOf("test", "w3"));
  expect(step("fix")).toMatchObject({ status: "failed", note: "1 of 2 items failed" });
  expect(run().status).toBe("failed");
});

test("a gate inside a child is answered like any gate", async () => {
  projectFile("gated", "steps:\n  - {id: ask, title: Ask, gate: approval, prompt: OK?}\n  - {id: go, title: Go, role: checker, prompt: Go, needs: [ask]}\n");
  projectFile("outer", "steps:\n  - {id: g, title: G, workflow: gated}\n");
  await begin();
  await o.workflowStartRequest("outer", "");
  await waitFor("the gate", () => step("ask", "w2").status === "gate");
  expect(step("g").status).toBe("running");
  o.workflowGateRequest("w2", "ask", true, null);
  await end(await agentOf("go", "w2"), "done", "went");
  expect(step("g")).toMatchObject({ status: "done", result: "went" });
  expect(run().status).toBe("done");

  // Rejected: the child fails with the gate, the parent step with the child.
  await o.workflowStartRequest("outer", "");
  await waitFor("the gate", () => step("ask", "w4").status === "gate");
  o.workflowGateRequest("w4", "ask", false, "no");
  expect(step("g", "w3")).toMatchObject({ status: "failed", note: "Run w4 failed: Ask was rejected" });
});

test("stopping the parent stops the child, its agent, and the step", async () => {
  projectFile("fix-one", FIX_ONE);
  projectFile("fix-all", FIX_ALL);
  await begin();
  await o.workflowStartRequest("fix-all", "");
  await end(await agentOf("find"));
  const build = await agentOf("build", "w2");
  o.workflowStopRequest("w1");
  expect(build.info.status).toBe("stopped");
  expect(run("w1")).toMatchObject({ status: "stopped", note: "Stopped by you" });
  expect(step("fix").status).toBe("stopped");
  expect(run("w2")).toMatchObject({ status: "stopped", note: "Stopped with run w1" });
  expect(run("w2").steps.map((s) => s.status)).toEqual(["stopped", "stopped"]);
  await Bun.sleep(5);
  expect(run("w1").status).toBe("stopped");
  expect(step("fix").note).toBeNull();
});

test("stopping the parent stops every child of a for_each step, recursively", async () => {
  projectFile("fix-one", FIX_ONE);
  projectFile("mid", "steps:\n  - {id: m, title: M, workflow: fix-one}\n");
  projectFile("fix-all", "steps:\n  - {id: top, title: Top, workflow: mid}\n");
  await begin();
  await o.workflowStartRequest("fix-all", "");
  const build = await agentOf("build", "w3");
  expect(run("w3")).toMatchObject({ parentRunId: "w2" });
  o.workflowStopRequest("w1");
  expect(build.info.status).toBe("stopped");
  expect(["w1", "w2", "w3"].map((id) => run(id).status)).toEqual(["stopped", "stopped", "stopped"]);
});

test("stopping a child alone: the parent step is stopped, what needs it is skipped, the run fails", async () => {
  projectFile("fix-one", FIX_ONE);
  projectFile("fix-all", FIX_ALL);
  await begin();
  await o.workflowStartRequest("fix-all", "");
  await end(await agentOf("find"));
  const build = await agentOf("build", "w2");
  o.workflowStopRequest("w2");
  expect(build.info.status).toBe("stopped");
  expect(run("w2").status).toBe("stopped");
  expect(step("fix")).toMatchObject({ status: "stopped", note: "Run w2 was stopped" });
  expect(step("after")).toMatchObject({ status: "skipped", note: "Fix was stopped" });
  expect(run("w1")).toMatchObject({ status: "failed", note: "A step did not finish" });
});

test("pausing the parent pauses the child's agent; resuming continues to done", async () => {
  projectFile("fix-one", FIX_ONE);
  projectFile("fix-all", FIX_ALL);
  await begin();
  await o.workflowStartRequest("fix-all", "");
  await end(await agentOf("find"));
  const build = look(await agentOf("build", "w2"));
  await o.workflowPauseRequest("w1", null);
  expect(run("w1").paused).toBe(true);
  expect(run("w2").paused).toBe(true);
  expect(build.info.status).toBe("paused");
  await o.workflowResumeRequest("w1", null);
  expect(run("w1").paused).toBe(false);
  expect(run("w2").paused).toBe(false);
  expect(build.info.status).toBe("running");
  await end(build);
  await end(await agentOf("test", "w2"), "done", "ok");
  await end(await agentOf("after"));
  expect(run().status).toBe("done");

  // A step pause reaches the child of that step only; a child can be paused and resumed alone.
  await o.workflowStartRequest("fix-all", "");
  await end(await agentOf("find", "w3"));
  const build2 = look(await agentOf("build", "w4"));
  await o.workflowPauseRequest("w4", null);
  expect(build2.info.status).toBe("paused");
  expect(run("w3").paused).toBe(false);
  await o.workflowResumeRequest("w4", null);
  expect(build2.info.status).toBe("running");
  await o.workflowPauseRequest("w3", "fix");
  expect(run("w4").paused).toBe(true);
  expect(build2.info.status).toBe("paused");
  await o.workflowResumeRequest("w3", "fix");
  expect(run("w4").paused).toBe(false);
  expect(build2.info.status).toBe("running");
});

test("a child made while its parent is paused starts paused and does not start its agents until resumed", async () => {
  projectFile("fix-one", FIX_ONE);
  projectFile("fix-all", FIX_ALL);
  await begin();
  await o.workflowStartRequest("fix-all", "");
  const finder = await agentOf("find");
  await o.workflowPauseRequest("w1", "fix"); // the step is pending: it will not start
  await end(finder);
  await Bun.sleep(20);
  expect(step("fix")).toMatchObject({ status: "pending", paused: true });
  await o.workflowResumeRequest("w1", "fix");
  await waitFor("the child", () => step("fix").childRunIds?.length === 1);
  expect(run("w2").paused).toBe(false);
  await agentOf("build", "w2");
});

test("a workflow waiting for the user's review, or gone, fails the step and starts no child", async () => {
  projectFile("fix-one", FIX_ONE);
  projectFile("fix-all", FIX_ALL);
  await begin();
  await o.workflowStartRequest("fix-all", "");
  const finder = await agentOf("find");
  const boss = caller();
  o.workflowWrite(boss, "update", "fix-one", FIX_ONE + "  - {id: extra, role: checker, prompt: more, needs: [test]}\n");
  await end(finder);
  await waitFor("the step to fail", () => step("fix").status === "failed");
  expect(step("fix")).toMatchObject({ note: "Workflow fix-one is waiting for your approval.", childRunIds: [] });
  expect(o.snapshot().workflowRuns.map((r) => r.id)).toEqual(["w1"]);
  expect(run("w1")).toMatchObject({ status: "failed", note: "Fix failed" });

  rmSync(join(project, ".metal", "workflows", "fix-one.yaml"));
});

test("a workflow that is gone when its step would start fails the step", async () => {
  projectFile("fix-one", FIX_ONE);
  projectFile("fix-all", FIX_ALL);
  await begin();
  await o.workflowStartRequest("fix-all", "");
  const finder = await agentOf("find");
  rmSync(join(project, ".metal", "workflows", "fix-one.yaml"));
  await end(finder);
  await waitFor("the step to fail", () => step("fix").status === "failed");
  expect(step("fix").note).toBe('There is no workflow named "fix-one".');
  // The library marks fix-all invalid meanwhile.
  expect(o.snapshot().workflows.find((w) => w.name === "fix-all")!.error).toBe('steps[1].workflow: no workflow named "fix-one"');
});

test("nesting deeper than 3 levels of child runs is refused when the child would start", async () => {
  projectFile("n4", "steps:\n  - {id: leaf, title: Leaf, role: checker, prompt: x}\n");
  for (const [n, next] of [["n3", "n4"], ["n2", "n3"], ["n1", "n2"], ["n0", "n1"]] as const) projectFile(n, `steps:\n  - {id: s, title: S, workflow: ${next}}\n`);
  await begin();
  await o.workflowStartRequest("n0", "");
  await waitFor("w4", () => o.snapshot().workflowRuns.length >= 4 && run("w4").status !== "running");
  expect(o.snapshot().workflowRuns.map((r) => r.id)).toEqual(["w1", "w2", "w3", "w4"]); // w4 is n3, a child of depth 3
  expect(step("s", "w4")).toMatchObject({ status: "failed", note: "Workflows can be nested 3 levels deep at most.", childRunIds: [] });
  expect(step("s", "w1").status).toBe("failed");
  expect(step("s", "w1").note).toContain("Run w2 failed: ");
  expect(run("w1").status).toBe("failed");
});

test("workflows that would run themselves are invalid and cannot be started", async () => {
  projectFile("a", "steps:\n  - {id: s, workflow: b}\n");
  projectFile("b", "steps:\n  - {id: s, workflow: a}\n");
  await begin();
  expect(o.snapshot().workflows.map((w) => [w.name, w.error])).toEqual([
    ["a", "steps[0].workflow: a would run itself (a > b > a)"],
    ["b", "steps[0].workflow: b would run itself (b > a > b)"],
  ]);
  await expect(o.workflowStartRequest("a", "")).rejects.toThrow("is not valid");
});

test("edit: a workflow step can be added to a run, changed while pending, and must name a valid other workflow", async () => {
  projectFile("fix-one", FIX_ONE);
  projectFile("fix-all", FIX_ALL);
  projectFile("fix-two", "steps:\n  - {id: only, title: Only, role: other, prompt: Do it}\n");
  await begin();
  await o.workflowStartRequest("fix-all", "Goal.");
  const form = (workflow: string | null, extra = {}) => ({ title: "Extra", kind: "workflow" as const, role: null, prompt: "More.", needs: ["find"], workflow, ...extra });
  expect(() => o.workflowEditRequest("w1", { op: "add", step: form("nope") })).toThrow('there is no valid workflow named "nope"');
  expect(() => o.workflowEditRequest("w1", { op: "add", step: form("fix-all") })).toThrow("is this run's own workflow");
  expect(() => o.workflowEditRequest("w1", { op: "add", step: form(null) })).toThrow("needs the name of a workflow");
  expect(o.workflowEditRequest("w1", { op: "add", step: form("fix-two") })).toEqual({ stepId: "extra" });
  expect(step("extra")).toMatchObject({ kind: "workflow", workflow: "fix-two", status: "pending", childRunIds: [] });
  expect(o.workflowEditRequest("w1", { op: "update", stepId: "extra", step: form("fix-one", { title: "Extra two" }) })).toEqual({ stepId: "extra" });
  expect(step("extra")).toMatchObject({ title: "Extra two", workflow: "fix-one" });
  await end(await agentOf("find"), "done", "Two files.");
  await waitFor("both children", () => step("extra").childRunIds?.length === 1 && step("fix").childRunIds?.length === 1);
  expect(run("w3").input).toBe("Goal.\n\nMore.\n\n## Results of the steps before this one\n### Find\nTwo files.");
  expect(() => o.workflowEditRequest("w1", { op: "update", stepId: "extra", step: form("fix-two") })).toThrow("already started");
  // Editing works inside a child run too.
  expect(o.workflowEditRequest("w2", { op: "add", step: { title: "Late", kind: "agent", role: "other", prompt: "late", needs: ["test"] } })).toEqual({ stepId: "late" });
  expect(step("late", "w2").status).toBe("pending");
});

test("a run left running at open is interrupted, children too; stopping the parent stops them", async () => {
  const stored = new Store(project);
  const mk = (n: number, parent: string | null, status = "running") => ({
    id: `w${n}`, number: n, name: "old", status, input: "", startedBy: { agentId: null, name: "You" }, parentAgentId: "a1",
    parentRunId: parent, parentStepId: parent ? "s" : null, parentItem: null,
    startedAt: "t", endedAt: null, note: null, changes: [],
    steps: [{ id: "s", title: "S", kind: parent ? "agent" : "workflow", role: parent ? "checker" : null, workflow: parent ? null : "old", prompt: "p", needs: [], inWorktreeOf: null, forEach: null, status: "running", agentIds: [], childRunIds: parent ? [] : ["w2"], startedAt: "t", endedAt: null, result: null, note: null }],
  });
  stored.saveWorkflowRun(mk(1, null) as any, {});
  stored.saveWorkflowRun(mk(2, "w1") as any, {});
  stored.close();
  const snap = o.openProject(project);
  expect(snap.workflowRuns.map((r) => [r.id, r.status, r.parentRunId ?? null])).toEqual([["w1", "interrupted", null], ["w2", "interrupted", "w1"]]);
  o.workflowStopRequest("w1");
  const last = (id: string) => [...events].reverse().find((e) => e.event === "workflow.updated" && e.run.id === id) as any;
  expect([last("w1").run.status, last("w1").run.note, last("w2").run.status, last("w2").run.note]).toEqual(["stopped", "Stopped by you", "stopped", "Stopped with run w1"]);
});

test("the snapshot holds the 20 newest top-level runs with all their children, parents first", () => {
  const stored = new Store(project);
  const mk = (n: number, parent: string | null) => ({
    id: `w${n}`, number: n, name: "r", status: "done", input: "", startedBy: { agentId: null, name: "You" }, parentAgentId: "a1",
    parentRunId: parent, parentStepId: parent ? "s" : null, parentItem: null, startedAt: "t", endedAt: "t", note: null, changes: [], steps: [],
  });
  for (let n = 1; n <= 22; n++) stored.saveWorkflowRun(mk(n, null) as any, {});
  stored.saveWorkflowRun(mk(23, "w3") as any, {});
  stored.saveWorkflowRun(mk(24, "w23") as any, {});
  stored.saveWorkflowRun(mk(25, "w3") as any, {});
  stored.saveWorkflowRun(mk(26, "w1") as any, {}); // a child of a run that is not among the 20 newest
  const ids = stored.loadWorkflowRuns(20).map((r) => r.run.id);
  stored.close();
  expect(ids).toEqual(["w22", "w21", "w20", "w19", "w18", "w17", "w16", "w15", "w14", "w13", "w12", "w11", "w10", "w9", "w8", "w7", "w6", "w5", "w4", "w3", "w23", "w24", "w25"]);
  expect(o.openProject(project).workflowRuns.map((r) => r.id)).toEqual(ids);
});

test("a question from an agent of a child run returns the caller's wait early", async () => {
  projectFile("fix-one", FIX_ONE);
  projectFile("fix-all", FIX_ALL);
  const master = await begin();
  const boss = caller();
  const waitable = o.workflowStart(boss, "fix-all", "");
  await end(await agentOf("find"));
  const build = await agentOf("build", "w2");
  expect(waitable.owns(build.info.id)).toBe(true);
  expect(waitable.earlyText({ id: "q1", askerId: build.info.id, askerName: build.info.name, text: "Which?" } as any)).toContain(`${build.info.name} (step Build, run w2) asks (question q1): Which?`);
  expect(waitable.owns(master.id)).toBe(false);
});
