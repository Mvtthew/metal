import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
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
  base = mkdtempSync(join(tmpdir(), "metal-wf-orch-"));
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

const FEATURE = `description: Explore, approve, build, test.
steps:
  - id: explore
    title: Explore
    role: checker
    prompt: Map the code.
  - id: approve
    title: Approve plan
    gate: approval
    prompt: Check the report.
    needs: [explore]
  - id: build
    title: Build
    role: checker
    prompt: Implement the task.
    needs: [approve]
`;

const sessions = () => (o as any).agents as Map<string, AgentSession>;
const run = (id = "w1"): WorkflowRun => {
  const live = [...events].reverse().find((e) => e.event === "workflow.updated" && e.run.id === id);
  if (live?.event !== "workflow.updated") throw new Error(`no run ${id}`);
  return live.run;
};
const step = (id: string, runId = "w1") => run(runId).steps.find((s) => s.id === id)!;
/** The session of the agent of a step, once it exists. */
const agentOf = (stepId: string, runId = "w1") =>
  waitFor(`the agent of ${stepId}`, () => {
    const info = o.snapshot().agents.find((a) => a.workflowRun === runId && a.workflowStep === stepId);
    return info ? sessions().get(info.id) : undefined;
  });
/** Ends an agent the way its session does, then lets the run react. */
async function end(agent: AgentSession, status: "done" | "error" = "done", text = "all good") {
  (agent as any).settle(status, text, status === "done" ? "finished" : "ended: error_max_turns");
  await agent.finished;
  await Bun.sleep(1);
}
const started1 = (name: string) => started.find((s) => s.agent === name);

test("a run with a gate: explore, approve, build; results and input reach the next message", async () => {
  projectFile("feature", FEATURE);
  const master = await open();
  const reply = await o.workflowStartRequest("feature", "Add a --verbose flag.");
  expect(reply).toEqual({ runId: "w1" });
  expect(run()).toMatchObject({ id: "w1", number: 1, name: "feature", status: "running", input: "Add a --verbose flag.", startedBy: { agentId: null, name: "You" }, parentAgentId: master.id });
  expect(run().changes[0]!.text).toBe("You started run 1 from the project workflow feature");

  const explorer = await agentOf("explore");
  expect(explorer.info).toMatchObject({ parentId: master.id, depth: 1, workflowRun: "w1", workflowStep: "explore", task: "Map the code." });
  expect(step("explore")).toMatchObject({ status: "running", agentIds: [explorer.info.id] });
  expect(step("approve").status).toBe("pending");
  expect(started1("Checker #1")!.message).toBe("Map the code.\n\n## Input for this run\nAdd a --verbose flag.");

  await end(explorer, "done", "The flag parsing is in cli.py.");
  expect(step("explore")).toMatchObject({ status: "done", result: "The flag parsing is in cli.py." });
  // The gate waits: no agent, no slot, nothing else blocked.
  expect(step("approve")).toMatchObject({ status: "gate", agentIds: [] });
  expect(run().status).toBe("running");
  expect(o.snapshot().accounts[0]!.active).toBe(1); // only the Master
  expect(o.snapshot().agents.filter((a) => a.workflowRun === "w1")).toHaveLength(1);

  expect(() => o.workflowGateRequest("w1", "explore", true, null)).toThrow(/not a gate/);
  expect(() => o.workflowGateRequest("w1", "build", true, null)).toThrow(/not a gate/);
  expect(() => o.workflowGateRequest("w1", "nope", true, null)).toThrow(/no step/);
  expect(() => o.workflowGateRequest("w9", "approve", true, null)).toThrow(/no workflow run/);
  o.workflowGateRequest("w1", "approve", true, "go ahead");
  expect(step("approve")).toMatchObject({ status: "done", note: "Approved by you: go ahead" });
  expect(() => o.workflowGateRequest("w1", "approve", true, null)).toThrow(/not waiting/);

  // Build gets the prompt, the input, and the Explorer's result (looking through the gate).
  const builder = await agentOf("build");
  expect(started1("Checker #2")!.message).toBe(
    "Implement the task.\n\n## Input for this run\nAdd a --verbose flag.\n\n## Results of the steps before this one\n### Explore\nThe flag parsing is in cli.py.",
  );
  await end(builder, "done", "built");
  expect(run()).toMatchObject({ status: "done", note: null });
  expect(run().endedAt).not.toBeNull();
  expect(run().changes.map((c) => c.text)).toEqual([
    "You started run 1 from the project workflow feature",
    "Explore started",
    "Explore finished",
    "Approve plan waits for your approval",
    "Approve plan approved by you: go ahead",
    "Build started",
    "Build finished",
  ]);
  // Stored: the 20 newest are in the snapshot.
  expect(o.snapshot().workflowRuns.map((r) => [r.id, r.status])).toEqual([["w1", "done"]]);
  // Run ids continue.
  const second = await o.workflowStartRequest("feature", "");
  expect(second.runId).toBe("w2");
  expect(o.snapshot().workflowRuns.map((r) => r.id)).toEqual(["w2", "w1"]);
});

test("a rejected gate skips what depends on it while an independent branch finishes", async () => {
  projectFile(
    "branches",
    `steps:
  - {id: explore, role: checker, prompt: look}
  - {id: approve, title: Approve plan, gate: approval, needs: [explore]}
  - {id: build, title: Build, role: checker, prompt: build, needs: [approve]}
  - {id: ship, title: Ship, role: checker, prompt: ship, needs: [build]}
  - {id: docs, title: Docs, role: other, prompt: write docs, needs: [explore]}
`,
  );
  await open();
  await o.workflowStartRequest("branches", "x");
  await end(await agentOf("explore"));
  // The gate and the independent step are both open at once.
  const docs = await agentOf("docs");
  expect(step("approve").status).toBe("gate");
  o.workflowGateRequest("w1", "approve", false, "The report misses the config loader.");
  expect(step("approve")).toMatchObject({ status: "failed", note: "Rejected by you: The report misses the config loader." });
  expect(step("build")).toMatchObject({ status: "skipped", note: "Approve plan was rejected" });
  expect(step("ship")).toMatchObject({ status: "skipped", note: "Build was skipped" });
  expect(run().status).toBe("running"); // docs still runs
  await end(docs);
  expect(run()).toMatchObject({ status: "failed", note: "Approve plan was rejected" });
  expect(step("docs").status).toBe("done");
  expect(run().changes.map((c) => c.text)).toContain("Build skipped: Approve plan was rejected");
  expect(o.snapshot().agents.some((a) => a.workflowStep === "build")).toBe(false);
});

test("a failing agent step fails the run and skips its dependants; a stopped agent counts as failed", async () => {
  projectFile("two", `steps:\n${AGENT("a", "one")}${AGENT("b", "two")}  - {id: c, role: checker, prompt: three, needs: [a, b]}\n`);
  await open();
  await o.workflowStartRequest("two", "");
  const [a, b] = [await agentOf("a"), await agentOf("b")]; // run side by side
  expect(started.filter((s) => s.agent.startsWith("Checker"))).toHaveLength(2);
  await end(a, "error", "boom");
  expect(step("a")).toMatchObject({ status: "failed", note: "Checker #1 failed: ended: error_max_turns" });
  expect(step("c")).toMatchObject({ status: "skipped", note: "a failed" }); // at once; b still runs
  expect(run().status).toBe("running");
  o.stop(b.info.id); // the user's Stop
  await Bun.sleep(5);
  expect(step("b")).toMatchObject({ status: "failed", note: "Checker #2 was stopped (stopped by the user)" });
  expect(run()).toMatchObject({ status: "failed", note: "a failed; b failed" });
});

test("stop: running agents are stopped, running, gate and pending steps become stopped", async () => {
  projectFile("feature", FEATURE + "  - {id: after, role: checker, prompt: later, needs: [build]}\n");
  await open();
  await o.workflowStartRequest("feature", "");
  const explorer = await agentOf("explore");
  o.workflowStopRequest("w1");
  expect(explorer.info.status).toBe("stopped");
  expect(run()).toMatchObject({ status: "stopped", note: "Stopped by you" });
  expect(run().endedAt).not.toBeNull();
  expect(run().steps.map((s) => s.status)).toEqual(["stopped", "stopped", "stopped", "stopped"]);
  expect(step("explore").endedAt).not.toBeNull();
  expect(step("build").endedAt).toBeNull();
  expect(run().changes.at(-1)!.text).toBe("Stopped by you");
  await Bun.sleep(5);
  expect(run().status).toBe("stopped"); // the agent's end does not change the run
  expect(step("explore").note).toBeNull();
  o.workflowStopRequest("w1"); // already ended: nothing happens
  expect(() => o.workflowStopRequest("w7")).toThrow(/no workflow run/);

  // A run stopped at its gate.
  await o.workflowStartRequest("feature", "");
  await end(await agentOf("explore", "w2"));
  expect(step("approve", "w2").status).toBe("gate");
  o.workflowStopRequest("w2");
  expect(step("approve", "w2").status).toBe("stopped");
  expect(() => o.workflowGateRequest("w2", "approve", true, null)).toThrow(/stopped/);
});

test("when the Master that runs it closes, the run stops", async () => {
  projectFile("feature", FEATURE);
  const master = await open();
  await o.workflowStartRequest("feature", "");
  const explorer = await agentOf("explore");
  o.stop(master.id);
  expect(explorer.info.status).toBe("stopped");
  expect(run()).toMatchObject({ status: "stopped", note: "Master closed" });
  expect(step("explore").status).toBe("stopped");
  // No Master is open any more: a user start makes a new idle one.
  const again = await o.workflowStartRequest("feature", "");
  const second = o.snapshot().agents.filter((a) => a.role === "master" && a.id !== master.id);
  expect(second).toHaveLength(1);
  expect(second[0]).toMatchObject({ status: "idle", parentId: null });
  expect(run(again.runId).parentAgentId).toBe(second[0]!.id);
});

const masters = () => o.snapshot().agents.filter((a) => a.role === "master");
const startedMaster = () => started.filter((s) => s.agent === "Master");

test("a user start without a Master creates an idle one, sends it nothing, and the run proceeds under it", async () => {
  projectFile("feature", FEATURE);
  o.openProject(project);
  o.limits.maxConcurrent = 20;
  const { runId } = await o.workflowStartRequest("feature", "the task");
  const [master] = masters();
  expect(masters()).toHaveLength(1);
  expect(master).toMatchObject({ name: "Master", status: "idle", now: "waiting for a message", parentId: null, depth: 0, sessionId: null });
  expect(events.some((e) => e.event === "agent.created" && e.agent.id === master!.id && e.agent.status === "idle")).toBe(true);
  expect(startedMaster()).toEqual([]); // no session was opened, so no model turn
  expect(sessions().get(master!.id)!.events).toEqual([]);
  expect(run(runId).parentAgentId).toBe(master!.id);
  const explorer = await agentOf("explore");
  expect(explorer.info.parentId).toBe(master!.id);
  expect(started1("Checker #1")).toBeDefined();
  expect(master!.id).toBe(o.snapshot().agents.find((a) => a.role === "master")!.id);
});

test("a later master.send reaches the Master made for the run and opens its session with that message", async () => {
  projectFile("feature", FEATURE);
  o.openProject(project);
  await o.workflowStartRequest("feature", "");
  const [master] = masters();
  const info = await o.sendToMaster("how is it going?");
  expect(info.id).toBe(master!.id);
  await waitFor("the Master to start", () => startedMaster().length > 0);
  expect(masters()).toHaveLength(1);
  expect(sessions().get(master!.id)!.isDormant).toBe(false);
  expect(o.snapshot().messages.some((m) => m.text === "how is it going?")).toBe(true);
  // start is faked here: the message waits in the queue and is delivered, and recorded, by the real start.
  expect(sessions().get(master!.id)!.queueItems().map((i) => i.text)).toEqual(["how is it going?"]);
});

test("a user start while a Master is open uses that one; two quick starts make one Master", async () => {
  projectFile("feature", FEATURE);
  const master = await open();
  const { runId } = await o.workflowStartRequest("feature", "");
  expect(run(runId).parentAgentId).toBe(master.id);
  expect(masters()).toHaveLength(1);

  o.stop(master.id);
  const [a, b] = await Promise.all([o.workflowStartRequest("feature", ""), o.workflowStartRequest("feature", "")]);
  const open2 = masters().filter((m) => m.status === "idle");
  expect(open2).toHaveLength(1);
  expect(run(a.runId).parentAgentId).toBe(open2[0]!.id);
  expect(run(b.runId).parentAgentId).toBe(open2[0]!.id);
});

test("when the steps of a run finish, the idle Master is left open and the run is not stopped by it", async () => {
  projectFile("feature", FEATURE);
  o.openProject(project);
  o.limits.maxConcurrent = 20;
  await o.workflowStartRequest("feature", "");
  const [master] = masters();
  await end(await agentOf("explore"));
  o.workflowGateRequest("w1", "approve", true, null);
  await end(await agentOf("build"));
  expect(run()).toMatchObject({ status: "done" });
  expect(sessions().get(master!.id)!.isOpen).toBe(true);
  expect(masters()[0]).toMatchObject({ id: master!.id, status: "idle" });
  expect(startedMaster()).toEqual([]);
  // The Master can still be used afterwards.
  expect((await o.sendToMaster("thanks")).id).toBe(master!.id);
});

test("a dormant Master is stopped like any other: the run stops with it", async () => {
  projectFile("feature", FEATURE);
  o.openProject(project);
  await o.workflowStartRequest("feature", "");
  const [master] = masters();
  o.stop(master!.id);
  expect(run()).toMatchObject({ status: "stopped", note: "Master closed" });
});

test("a user start without a Master fails for an unknown or invalid workflow and makes no Master", async () => {
  projectFile("feature", FEATURE);
  projectFile("broken", "steps: []\n");
  o.openProject(project);
  await expect(o.workflowStartRequest("nope", "")).rejects.toThrow(/no workflow named "nope". Workflows: feature\./);
  await expect(o.workflowStartRequest("broken", "")).rejects.toThrow(/not valid: steps: needs 1 to 50 steps, found 0/);
  expect(masters()).toEqual([]);
  expect(o.snapshot().workflowRuns).toEqual([]);
});

test("a step whose agent cannot be started fails with the reason (depth cap), without the spawner's spawn rights", async () => {
  projectFile("feature", FEATURE);
  await open();
  o.limits.maxDepth = 0;
  await o.workflowStartRequest("feature", "");
  await Bun.sleep(20);
  expect(step("explore")).toMatchObject({ status: "failed", note: "spawn depth limit of 0 reached" });
  expect(run()).toMatchObject({ status: "failed", note: "Explore failed" });
  // Master has no can_spawn for "checker": the workflow file decides the roles.
  o.limits.maxDepth = 4;
  await o.workflowStartRequest("feature", "");
  expect(await agentOf("explore", "w2")).toBeDefined();
});

test("the concurrency cap queues step agents like any other agent", async () => {
  projectFile("par", `steps:\n${AGENT("a", "one")}${AGENT("b", "two")}`);
  const masterInfo = await open();
  o.limits.maxConcurrent = 1;
  await o.workflowStartRequest("par", "");
  const a = await agentOf("a");
  const b = await agentOf("b");
  // The Master (the spawner) still works and holds the only slot: both agents wait for its turn to end.
  expect([a.info.status, b.info.status]).toEqual(["queued", "queued"]);
  const master = sessions().get(masterInfo.id)! as any;
  expect(started.filter((s) => s.agent !== "Master")).toEqual([]); // nothing started while the Master worked
  master.turnOpen = false;
  master.setStatus("idle", "waiting for a message"); // its turn ended: it holds no slot, so the queue drains (start is replaced here, so the started agents stay "queued" and both may go)
  expect(started.filter((s) => s.agent !== "Master").length).toBeGreaterThanOrEqual(1);
  expect(step("b").status).toBe("running"); // a queued agent's step is running
});

test("in_worktree_of: the step's agent works in the worktree of that step's agent", async () => {
  await g(project, "init", "-b", "main");
  writeFileSync(join(project, "a.txt"), "one\n");
  writeFileSync(join(project, ".gitignore"), ".metal/\n");
  await g(project, "add", "a.txt", ".gitignore");
  await g(project, "commit", "-m", "first");
  projectFile("bt", `steps:\n  - {id: build, role: dev, prompt: change it}\n  - {id: test, role: checker, prompt: check it, needs: [build], in_worktree_of: build}\n`);
  await open();
  await o.ready();
  await o.workflowStartRequest("bt", "");
  const dev = await agentOf("build");
  await waitFor("the worktree", () => dev.info.branch);
  expect(dev.info.cwd).toContain(".metal/worktrees");
  writeFileSync(join(dev.info.cwd, "b.txt"), "two\n");
  await g(dev.info.cwd, "add", "b.txt");
  await g(dev.info.cwd, "commit", "-m", "add b");
  await end(dev, "done", "committed b.txt");
  expect(step("build").result).toContain("committed b.txt");
  const tester = await agentOf("test");
  expect(tester.info).toMatchObject({ cwd: dev.info.cwd, branch: dev.info.branch });
  expect(started1("Checker #1")!.message).toContain("### build\ncommitted b.txt");
  await end(tester);
  expect(run().status).toBe("done");
  expect(existsSync(dev.info.cwd)).toBe(true); // committed work is kept
});

test("in_worktree_of fails the step when the first agent has no worktree of its own", async () => {
  projectFile("bt", `steps:\n  - {id: build, role: checker, prompt: change it}\n  - {id: test, role: checker, prompt: check it, needs: [build], in_worktree_of: build}\n`);
  await open();
  await o.workflowStartRequest("bt", "");
  await end(await agentOf("build"));
  await Bun.sleep(20);
  expect(step("test")).toMatchObject({ status: "failed" });
  expect(step("test").note).toMatch(/does not work in a worktree of its own/);
});

test("a result is cut to 2000 characters in the run and passed whole, up to 8000, to the next step", async () => {
  projectFile("two", `steps:\n${AGENT("a", "one")}  - {id: b, role: checker, prompt: two, needs: [a]}\n`);
  await open();
  await o.workflowStartRequest("two", "");
  await end(await agentOf("a"), "done", "z".repeat(9000));
  expect(step("a").result).toHaveLength(2000);
  await agentOf("b");
  const message = started1("Checker #2")!.message!;
  expect(message).toContain("z".repeat(8000));
  expect(message).not.toContain("z".repeat(8001));
  expect(message).toContain("[cut: 9000 characters, the first 8000 are shown]");
});

test("the changes keep at most 100 lines", async () => {
  const many = Array.from({ length: 50 }, (_, i) => `  - {id: s${i}, role: checker, prompt: p${i}${i ? `, needs: [s${i - 1}]` : ""}}`).join("\n");
  projectFile("long", `steps:\n${many}\n`);
  await open();
  await o.workflowStartRequest("long", "");
  for (let i = 0; i < 50; i++) await end(await agentOf(`s${i}`));
  expect(run().status).toBe("done");
  expect(run().changes).toHaveLength(100);
  expect(run().changes.at(-1)!.text).toBe("s49 finished");
});

test("a run that an earlier sidecar left running is interrupted at open, its steps untouched", async () => {
  const stored = new Store(project);
  const step = (id: string, status: string, startedAt: string | null) => ({ id, title: id, kind: "agent", role: "checker", prompt: "p", needs: [], inWorktreeOf: null, status, agentIds: [], startedAt, endedAt: null, result: null, note: null });
  const make = (number: number, status: string) => ({
    id: `w${number}`,
    number,
    name: "old",
    status,
    input: "",
    startedBy: { agentId: null, name: "You" },
    parentAgentId: "a1",
    startedAt: "2026-12-07T14:00:00.000+01:00",
    endedAt: status === "running" ? null : "2026-12-07T14:05:00.000+01:00",
    note: null,
    steps: [step("a", "done", "t"), step("b", "running", "t"), step("c", "pending", null)],
    changes: [{ time: "t", text: "You started run 1 from the project workflow old" }],
  });
  stored.saveWorkflowRun(make(1, "running") as any, {});
  stored.saveWorkflowRun(make(2, "done") as any, {});
  stored.close();

  const snap = o.openProject(project);
  const [newest, older] = snap.workflowRuns;
  expect(newest!.id).toBe("w2");
  expect(newest!.status).toBe("done"); // untouched
  expect(older).toMatchObject({ id: "w1", status: "interrupted", note: null, endedAt: null });
  expect(older!.steps.map((s) => s.status)).toEqual(["done", "running", "pending"]);
  expect(older!.changes.at(-1)!.text).toBe("Interrupted when the app closed");
  // The next run continues the numbering.
  projectFile("feature", FEATURE);
  await o.sendToMaster("hello");
  expect((await o.workflowStartRequest("feature", "")).runId).toBe("w3");
});

test("the library: project file overrides global, an invalid file is listed, refresh and the folder watch send the list", async () => {
  const ok = "description: from here\nsteps:\n" + AGENT("a", "p");
  globalFile("shared", "description: from global\nsteps:\n" + AGENT("a", "p"));
  globalFile("zeta", ok);
  projectFile("shared", ok);
  projectFile("alpha", "steps:\n  - {id: a, role: checker, prompt: p}\n  - {id: b, role: checker, prompt: p, needs: [serch]}\n");
  const snap = o.openProject(project);
  expect(snap.workflows.map((w) => [w.name, w.source, w.error])).toEqual([
    ["alpha", "project", 'steps[1].needs: no step named "serch"'],
    ["shared", "project", null],
    ["zeta", "global", null],
  ]);
  expect(snap.workflows[0]).toMatchObject({ steps: [], description: "" });
  expect(snap.workflows[1]!.description).toBe("from here");
  const sent = events.filter((e) => e.event === "workflows.updated");
  expect(sent).toHaveLength(1);

  // A file made by hand is picked up by the folder watch.
  // The recursive watch (FSEvents) is armed asynchronously: a file made in the first moments after it starts can be
  // missed when the machine is busy. That is a property of the platform, so the test touches the file again until it is seen.
  projectFile("fresh", ok);
  let touches = 0;
  await waitFor("workflows.updated", () => {
    if (events.filter((e) => e.event === "workflows.updated").length === 2) return true;
    if (++touches % 40 === 0) projectFile("fresh", ok + `# touch ${touches}\n`);
    return false;
  });
  const list = (events.filter((e) => e.event === "workflows.updated").at(-1) as any).workflows;
  expect(list.map((w: any) => w.name)).toEqual(["alpha", "fresh", "shared", "zeta"]);
  // The global folder is not watched: refresh reads it again, and sends nothing when nothing changed.
  globalFile("late", ok);
  expect(o.snapshot().workflows).toHaveLength(4);
  expect(o.workflowsRefresh()).toBeNull();
  expect(events.filter((e) => e.event === "workflows.updated")).toHaveLength(3);
  expect(o.snapshot().workflows.map((w) => w.name)).toContain("late");
  o.workflowsRefresh();
  expect(events.filter((e) => e.event === "workflows.updated")).toHaveLength(3);
});

test("a role that is not loaded makes the file invalid", () => {
  projectFile("ghost", "steps:\n  - {id: a, role: ghost, prompt: p}\n");
  expect(o.openProject(project).workflows[0]).toMatchObject({ name: "ghost", steps: [], error: 'steps[0].role: there is no role "ghost"' });
});

// ---- tools -----------------------------------------------------------------

/** A real session that is not registered with the orchestrator, standing for a Leader or Master that calls the tools. */
function caller(roleName = "lead", id = "a0") {
  const roles = (o as any).roles as Map<string, any>;
  const role = { ...roles.get(roleName), name: "boss", title: "Boss", canSpawn: [] };
  return new AgentSession(o, { id, name: "Boss", role, account: (o as any).accounts.get("me"), cwd: project, depth: 0, parent: null, task: "t", persistent: false, model: "m" });
}

test("workflow_list, workflow_status and the first-message line", async () => {
  expect(started).toEqual([]);
  projectFile("feature", FEATURE);
  projectFile("broken", "steps: []\n");
  await open();
  const boss = caller();
  const list = o.workflowList(boss);
  expect(list).toContain("feature (project): Explore, approve, build, test.");
  expect(list).toContain("Steps: Explore > Approve plan > Build");
  expect(list).not.toContain("broken");
  // Roles with workflow_list get a line in their first message, others do not.
  projectFile("lead", "steps:\n  - {id: l, role: lead, prompt: lead it}\n");
  o.workflowsRefresh();
  const r = await o.workflowStartRequest("lead", "");
  await agentOf("l", r.runId);
  expect(started1("Lead #1")!.message).toBe("lead it\n\n2 workflows exist; workflow_list shows them.");
  const r2 = await o.workflowStartRequest("feature", "");
  await agentOf("explore", r2.runId);
  expect(started1("Checker #1")!.message).toBe("Map the code."); // its role has no workflow_list
  expect(o.workflowStatus(boss, "w2")).toContain("Workflow feature, run w2: running.");
  expect(o.workflowStatus(boss, "w2")).toContain("- Approve plan (approve, gate): pending");
  expect(() => o.workflowStatus(boss, "w9")).toThrow(/no workflow run/);
});

test("workflow_run: an agent starts a run under itself; a question and the report reach it as messages at the end of its turn", async () => {
  projectFile("two", `steps:\n${AGENT("a", "one")}  - {id: b, title: Second, role: checker, prompt: two, needs: [a]}\n`);
  await open();
  const boss = caller();
  expect(o.workflowStart(boss, "two", "the input")).toBe("Workflow run w1 started. Its status and each step's result will reach you as a message when it ends.");
  expect(run()).toMatchObject({ startedBy: { agentId: "a0", name: "Boss" }, parentAgentId: "a0" });
  expect(run().changes[0]!.text).toBe("Boss started run 1 from the project workflow two");

  const a = await agentOf("a");
  expect(a.parent).toBe(boss);
  // The step's agent asks its parent: the question is in the parent's inbox for the end of its turn.
  o.askQuestion(a, { kind: "parent" }, "Which file?");
  expect(boss.pendingInput()).toEqual(['[Question q1.1 from Checker #1]\nWhich file?\nAnswer with the reply tool, id "q1.1".']);
  expect(run().status).toBe("running");
  o.replyQuestion(boss, "q1.1", "cli.py");
  await Bun.sleep(1);
  expect(a.pendingInput()).toEqual(["[Answer to q1.1 from Boss]\ncli.py"]); // the answer is a message to the step agent too

  await end(a, "done", "found it");
  const b = await agentOf("b");
  await end(b, "done", "checked it");
  await Bun.sleep(1);
  const pending = boss.pendingInput();
  expect(pending).toHaveLength(2);
  const report = pending[1]!;
  expect(report).toStartWith("[Workflow run w1 ended]\nWorkflow two, run w1: done.");
  expect(report).toContain("## a\nfound it");
  expect(report).toContain("## Second\nchecked it");
});

test("a run's report wakes an idle starter; report_result is refused while the run runs", async () => {
  projectFile("two", `steps:\n${AGENT("a", "one")}`);
  await open();
  const boss = caller();
  o.workflowStart(boss, "two", "");
  expect(boss.reportResult("early")).toBe("Not recorded: still open: run w1. Stop them with stop_agent or end your turn and wait for their results.");
  const a = await agentOf("a");
  // the starter is idle: its turn ended while the run goes on
  (boss as any).started = true;
  (boss as any).turnOpen = false;
  (boss as any).setStatus("idle", "waiting for run w1");
  const before = ((boss as any).input.items as unknown[]).length;
  await end(a, "done", "all linted");
  await Bun.sleep(1);
  expect(boss.info.status).toBe("running");
  const sent = ((boss as any).input.items as { message: { content: string } }[]).slice(before).map((m) => m.message.content);
  expect(sent).toHaveLength(1);
  expect(sent[0]).toStartWith("[Workflow run w1 ended]\nWorkflow two, run w1: done.");
  expect(boss.reportResult("late")).toBe("Result recorded. End your turn now.");
});

test("a step agent's ask_parent wakes an idle starter of the run", async () => {
  projectFile("two", `steps:\n${AGENT("a", "one")}`);
  await open();
  const boss = caller();
  o.workflowStart(boss, "two", "");
  const a = await agentOf("a");
  (boss as any).started = true;
  (boss as any).turnOpen = false;
  (boss as any).setStatus("idle", "waiting for run w1");
  const before = ((boss as any).input.items as unknown[]).length;
  o.askQuestion(a, { kind: "parent" }, "Which file?");
  const sent = ((boss as any).input.items as { message: { content: string } }[]).slice(before).map((m) => m.message.content);
  expect(sent).toEqual(['[Question q1.1 from Checker #1]\nWhich file?\nAnswer with the reply tool, id "q1.1".']);
  expect(boss.info.status).toBe("running");
});

test("workflow_run reports a failed run with the notes of the steps that failed", async () => {
  projectFile("two", `steps:\n${AGENT("a", "one")}  - {id: b, role: checker, prompt: two, needs: [a]}\n`);
  await open();
  const boss = caller();
  o.workflowStart(boss, "two", "");
  await end(await agentOf("a"), "error", "x");
  await Bun.sleep(1);
  const report = boss.pendingInput()[0]!;
  expect(report).toStartWith("[Workflow run w1 ended]\n");
  expect(report).toContain("Workflow two, run w1: failed (a failed).");
  expect(report).toContain("## Steps that did not finish");
  expect(report).toContain("- a (failed): Checker #1 failed: ended: error_max_turns");
  expect(report).toContain("- b (skipped): a failed");
});

test("closing the agent that called workflow_run stops its run", async () => {
  projectFile("two", `steps:\n${AGENT("a", "one")}`);
  await open();
  const boss = caller();
  o.workflowStart(boss, "two", "");
  const a = await agentOf("a");
  boss.stop("done");
  expect(run()).toMatchObject({ status: "stopped", note: "Boss closed" });
  await Bun.sleep(1);
  expect(a.info.status).toBe("stopped");
});

// ---- approvals of agents that end are cancelled, not denied ----------------

const resolvedApprovals = () => events.flatMap((e) => (e.event === "approval.resolved" ? [e.approval] : []));

test("stopping an agent that waits for an approval cancels it; the user's Deny is still denied", async () => {
  const master = await open();
  const session = sessions().get(master.id)!;
  const first = o.requestApproval(session, "Bash", { command: "sleep 300" });
  const second = o.requestApproval(session, "Bash", { command: "ls" });
  const [a1, a2] = events.flatMap((e) => (e.event === "approval.requested" ? [e.approval] : []));
  o.resolveApproval(a1!.id, "deny");
  expect(await first).toBe("deny");
  o.stop(master.id); // the user's Stop
  await second; // refused internally: the agent is going away
  expect(resolvedApprovals().map((a) => [a.id, a.status])).toEqual([[a1!.id, "denied"], [a2!.id, "cancelled"]]);
  expect(o.snapshot().approvals.map((a) => a.status)).toEqual(["denied", "cancelled"]);
  expect(o.snapshot().messages.map((m) => m.text)).toContain("Cancelled: Bash: ls");
  expect(o.snapshot().messages.map((m) => m.text)).toContain("Denied: Bash: sleep 300");
});

test("an approval pending when its agent ends by itself, or its turn ends, is cancelled", async () => {
  projectFile("one", `steps:\n${AGENT("a", "one")}`);
  const master = await open();
  const ended = o.requestApproval(sessions().get(master.id)!, "Bash", { command: "a" });
  (sessions().get(master.id) as any).host.turnEnded(sessions().get(master.id)); // a turn that ends under the call
  await ended;
  await o.workflowStartRequest("one", "");
  const agent = await agentOf("a");
  void o.requestApproval(agent, "Bash", { command: "b" });
  await end(agent, "error", "boom"); // the agent fails while the approval waits
  expect(resolvedApprovals().map((a) => a.status)).toEqual(["cancelled", "cancelled"]);
});

test("stopping a workflow run whose step agent waits for an approval cancels the approval", async () => {
  projectFile("one", `steps:\n${AGENT("a", "one")}`);
  await open();
  await o.workflowStartRequest("one", "");
  const agent = await agentOf("a");
  const decision = o.requestApproval(agent, "Bash", { command: "sleep 300" });
  expect(o.snapshot().approvals.map((a) => a.status)).toEqual(["pending"]);
  o.workflowStopRequest("w1");
  await decision;
  expect(agent.info.status).toBe("stopped");
  expect(resolvedApprovals()).toHaveLength(1);
  expect(resolvedApprovals()[0]).toMatchObject({ agentName: agent.info.name, summary: "Bash: sleep 300", status: "cancelled" });
  expect(o.snapshot().approvals.some((a) => a.status === "pending")).toBe(false);
});

test("a fan-out approval of a parent that is stopped is cancelled, and a question it asked the user expires", async () => {
  const master = await open();
  const session = sessions().get(master.id)!;
  void o.requestApproval(session, "spawn_agent", { role: "checker", task: "x" }, "fan-out");
  o.askQuestion(session, { kind: "user" }, "Which file?");
  o.stop(master.id);
  expect(resolvedApprovals().map((a) => a.status)).toEqual(["cancelled"]);
  const q = o.snapshot().questions[0]!;
  expect(q.status).toBe("expired");
});

// ---- for_each ---------------------------------------------------------------

const EACH = `description: One agent per file.
steps:
  - {id: find, title: Find files, role: checker, prompt: List the files}
  - {id: fix, title: Fix one file, role: dev, prompt: Fix the file, for_each: find}
  - {id: review, title: Review, role: other, prompt: Review the fixes, needs: [fix]}
`;

/** The session of the agent of one item of a for_each step, once it exists. */
const itemAgent = (stepId: string, index: number, runId = "w1") =>
  waitFor(`the agent of ${stepId} item ${index}`, () => {
    const info = o.snapshot().agents.find((a) => a.workflowRun === runId && a.workflowStep === stepId && a.workflowItem === index);
    return info ? sessions().get(info.id) : undefined;
  });
const items = (id: string, runId = "w1") => step(id, runId).items!.map((i) => [i.index, i.text, i.status]);
const metalTools = (agent: AgentSession) => ((agent as any).buildOptions().allowedTools as string[]).filter((t) => t.startsWith("mcp__metal__"));

test("a source step reports items and the for_each step starts one agent per item", async () => {
  projectFile("each", EACH);
  const master = await open();
  await o.workflowStartRequest("each", "Fix the lint warnings.");
  const finder = await agentOf("find");
  // Only the agent of a source step has report_items, and it needs no approval (it is a metal tool).
  expect(metalTools(finder)).toContain("mcp__metal__report_items");
  expect(finder.info.tools).not.toContain("report_items");
  expect(finder.info.workflowItem).toBeNull();
  const finderMessage = started1("Checker #1")!.message!;
  expect(finderMessage).toBe(`List the files\n\n## Input for this run\nFix the lint warnings.\n\n## Items to report\nBefore you finish, call report_items with one short string per item: what a later step (Fix one file) should handle one at a time. Then give your usual result. An empty list means there is nothing to do.`);
  expect(step("find").items).toBeNull();
  expect(step("fix")).toMatchObject({ forEach: "find", needs: ["find"], items: null, status: "pending" });

  expect(o.reportItems(finder, ["src/cli.py", " src/config.py ", "src/report.py"])).toBe("Recorded 3 items.");
  expect(o.reportItems(finder, ["src/cli.py", "src/config.py", "src/report.py"])).toBe("Recorded 3 items."); // a second call replaces the first
  await end(finder, "done", "Three files have warnings.");
  expect(step("find")).toMatchObject({ status: "done", result: "Three files have warnings." });

  expect(items("fix")).toEqual([
    [1, "src/cli.py", "running"],
    [2, "src/config.py", "running"],
    [3, "src/report.py", "running"],
  ]);
  expect(step("fix")).toMatchObject({ status: "running", note: null });
  const agents = [await itemAgent("fix", 1), await itemAgent("fix", 2), await itemAgent("fix", 3)];
  for (const a of agents) {
    expect(a.info).toMatchObject({ parentId: master.id, depth: 1, workflowRun: "w1", workflowStep: "fix", role: "dev" });
    expect(metalTools(a)).not.toContain("mcp__metal__report_items");
  }
  expect(step("fix").items!.map((i) => i.agentId)).toEqual(agents.map((a) => a.info.id));
  expect(step("fix").agentIds).toEqual(agents.map((a) => a.info.id));
  await waitFor("the three item agents to start", () => started.filter((s) => s.agent.startsWith("Dev")).length === 3);
  expect(started.filter((s) => s.agent.startsWith("Dev")).map((s) => s.text).sort()).toEqual([
    "Fix the file\n\n## Item 1 of 3\nsrc/cli.py\n\n## Input for this run\nFix the lint warnings.\n\n## Results of the steps before this one\n### Find files\nThree files have warnings.",
    "Fix the file\n\n## Item 2 of 3\nsrc/config.py\n\n## Input for this run\nFix the lint warnings.\n\n## Results of the steps before this one\n### Find files\nThree files have warnings.",
    "Fix the file\n\n## Item 3 of 3\nsrc/report.py\n\n## Input for this run\nFix the lint warnings.\n\n## Results of the steps before this one\n### Find files\nThree files have warnings.",
  ]);
  expect(run().changes.map((c) => c.text)).toContain("Find files reported 3 items");
  expect(run().changes.map((c) => c.text)).toContain("Fix one file started for 3 items");
  expect(step("review").status).toBe("pending");

  await end(agents[1]!, "done", "fixed config");
  expect(items("fix").map((i) => i[2])).toEqual(["running", "done", "running"]);
  expect(step("fix").items![1]).toMatchObject({ result: "fixed config", note: null });
  expect(step("fix").status).toBe("running");
  await end(agents[0]!, "done", "fixed cli");
  await end(agents[2]!, "done", "fixed report");
  expect(step("fix")).toMatchObject({ status: "done", note: null });
  expect(step("fix").result).toBe("### Item 1: src/cli.py\nfixed cli\n\n### Item 2: src/config.py\nfixed config\n\n### Item 3: src/report.py\nfixed report");

  // The next step gets the joined result.
  const reviewer = await agentOf("review");
  expect(started1("Other #1")!.message).toBe(`Review the fixes\n\n## Input for this run\nFix the lint warnings.\n\n## Results of the steps before this one\n### Fix one file\n${step("fix").result}`);
  await end(reviewer);
  expect(run().status).toBe("done");

  // Items and their full results are stored with the run.
  const stored = new Store(project);
  const row = stored.loadWorkflowRun("w1")!;
  expect(row.run.steps[1]!.items!.map((i) => i.status)).toEqual(["done", "done", "done"]);
  expect(row.results["fix#2"]).toBe("fixed config");
  expect(row.results["fix"]).toBe(step("fix").result!);
  stored.close();
});

test("the wire copy of an item's result is cut to 2000 characters, the next step gets it whole", async () => {
  projectFile("each", EACH);
  await open();
  await o.workflowStartRequest("each", "");
  const finder = await agentOf("find");
  o.reportItems(finder, ["one"]);
  await end(finder);
  const worker = await itemAgent("fix", 1);
  await end(worker, "done", "x".repeat(5000));
  expect(step("fix").items![0]!.result).toBe(`${"x".repeat(1999)}…`);
  expect(step("fix").result!.length).toBe(2000);
  await agentOf("review");
  expect(started1("Other #1")!.message).toContain("x".repeat(5000));
});

test("zero items: the for_each step is done at once with a note and the run goes on", async () => {
  projectFile("each", EACH);
  await open();
  await o.workflowStartRequest("each", "");
  const finder = await agentOf("find");
  expect(o.reportItems(finder, [])).toBe("Recorded 0 items.");
  await end(finder);
  expect(step("fix")).toMatchObject({ status: "done", note: "No items", items: [], result: "" });
  expect(step("fix").endedAt).not.toBeNull();
  expect(o.snapshot().agents.some((a) => a.workflowStep === "fix")).toBe(false);
  expect(run().changes.map((c) => c.text)).toContain("Find files reported 0 items");
  const reviewer = await agentOf("review");
  expect(started1("Other #1")!.message).toContain("### Fix one file\n");
  await end(reviewer);
  expect(run()).toMatchObject({ status: "done", note: null });

  // One item says "1 item".
  await o.workflowStartRequest("each", "");
  o.reportItems(await agentOf("find", "w2"), ["only"]);
  await end(await agentOf("find", "w2"));
  expect(run("w2").changes.map((c) => c.text)).toContain("Find files reported 1 item");
  expect(run("w2").changes.map((c) => c.text)).toContain("Fix one file started for 1 item");
});

test("report_items refuses what does not fit and tells what to fix; other agents may not call it", async () => {
  projectFile("each", EACH);
  await open();
  await o.workflowStartRequest("each", "");
  const finder = await agentOf("find");
  expect(() => o.reportItems(finder, Array.from({ length: 21 }, (_, i) => `f${i}`))).toThrow("group them into at most 20");
  expect(() => o.reportItems(finder, ["a", "a"])).toThrow(/same/);
  expect(() => o.reportItems(finder, ["a", " "])).toThrow(/empty/);
  expect(() => o.reportItems(finder, ["x".repeat(501)])).toThrow(/at most 500/);
  expect(run().steps.find((s) => s.id === "find")!.status).toBe("running");
  // Nothing was recorded: finishing now is a failure.
  await end(finder, "done", "forgot");
  expect(step("find")).toMatchObject({ status: "failed" });

  // A step nobody uses for_each on has no such tool; a Master has no run.
  projectFile("plain", `steps:\n${AGENT("a", "p")}`);
  await o.workflowStartRequest("plain", "");
  const plain = await agentOf("a", "w2");
  expect(metalTools(plain)).not.toContain("mcp__metal__report_items");
  expect(() => o.reportItems(plain, ["a"])).toThrow(/nothing to report/);
  expect(() => o.reportItems(sessions().get(o.snapshot().agents[0]!.id)!, ["a"])).toThrow(/nothing to report/);
});

test("a source agent that never calls report_items fails its step, keeps its result, and skips what needs it", async () => {
  projectFile("each", EACH);
  await open();
  await o.workflowStartRequest("each", "");
  await end(await agentOf("find"), "done", "Some files.");
  expect(step("find")).toMatchObject({ status: "failed", note: "Finished without calling report_items", result: "Some files." });
  expect(step("fix")).toMatchObject({ status: "skipped", note: "Find files failed", items: null });
  expect(step("review")).toMatchObject({ status: "skipped" });
  expect(run()).toMatchObject({ status: "failed", note: "Find files failed" });
  expect(run().changes.map((c) => c.text)).toContain("Find files failed: Finished without calling report_items");
  expect(o.snapshot().agents.some((a) => a.workflowStep === "fix")).toBe(false);
});

test("one item failing: the others finish, then the step fails with how many did not", async () => {
  projectFile("each", EACH);
  await open();
  await o.workflowStartRequest("each", "");
  const finder = await agentOf("find");
  o.reportItems(finder, ["a.py", "b.py", "c.py"]);
  await end(finder);
  const [a, b, c] = [await itemAgent("fix", 1), await itemAgent("fix", 2), await itemAgent("fix", 3)];
  await end(b, "error", "boom");
  expect(items("fix").map((i) => i[2])).toEqual(["running", "failed", "running"]);
  expect(step("fix").items![1]!.note).toBe("Dev #2 failed: ended: error_max_turns");
  expect(step("fix").status).toBe("running");
  expect(run().status).toBe("running");
  await end(a, "done", "ra");
  expect(step("fix").status).toBe("running");
  await end(c, "done", "rc");
  expect(step("fix")).toMatchObject({ status: "failed", note: "1 of 3 items failed" });
  expect(step("fix").result).toBe("### Item 1: a.py\nra\n\n### Item 3: c.py\nrc");
  expect(step("review")).toMatchObject({ status: "skipped", note: "Fix one file failed" });
  expect(run()).toMatchObject({ status: "failed", note: "Fix one file failed" });
  expect(run().changes.map((c) => c.text)).toContain("Fix one file failed: 1 of 3 items failed");
});

test("an item whose agent was stopped by the user counts as not finished", async () => {
  projectFile("each", EACH);
  await open();
  await o.workflowStartRequest("each", "");
  const finder = await agentOf("find");
  o.reportItems(finder, ["a.py", "b.py"]);
  await end(finder);
  const [a, b] = [await itemAgent("fix", 1), await itemAgent("fix", 2)];
  o.stop(b.info.id);
  await Bun.sleep(5);
  expect(step("fix").items![1]).toMatchObject({ status: "stopped", note: "Dev #2 was stopped (stopped by the user)" });
  expect(run().status).toBe("running");
  await end(a);
  expect(step("fix")).toMatchObject({ status: "failed", note: "1 of 2 items did not finish" });
});

test("an item whose agent cannot be started fails with the reason; the others go on", async () => {
  projectFile("each", EACH);
  await open();
  o.limits.maxDepth = 1; // the Master is at depth 0, so a step agent at depth 1 is the deepest
  await o.workflowStartRequest("each", "");
  const finder = await agentOf("find");
  o.reportItems(finder, ["a.py", "b.py"]);
  o.limits.maxDepth = 0;
  await end(finder);
  await waitFor("the step to end", () => step("fix").status === "failed");
  expect(items("fix").map((i) => i[2])).toEqual(["failed", "failed"]);
  expect(step("fix").items![0]!.note).toBe("spawn depth limit of 0 reached");
  expect(step("fix").note).toBe("2 of 2 items failed");
});

test("stopping the run while items run: running and pending items become stopped, their agents are stopped", async () => {
  projectFile("each", EACH);
  await open();
  o.limits.maxConcurrent = 1; // item agents queue behind the cap
  await o.workflowStartRequest("each", "");
  const finder = await agentOf("find");
  o.reportItems(finder, ["a.py", "b.py", "c.py"]);
  await end(finder);
  const [a, b, c] = [await itemAgent("fix", 1), await itemAgent("fix", 2), await itemAgent("fix", 3)];
  await end(a, "done", "ra");
  o.workflowStopRequest("w1");
  expect(b.info.status).toBe("stopped");
  expect(c.info.status).toBe("stopped");
  expect(run()).toMatchObject({ status: "stopped", note: "Stopped by you" });
  expect(step("fix")).toMatchObject({ status: "stopped" });
  expect(items("fix").map((i) => i[2])).toEqual(["done", "stopped", "stopped"]);
  expect(step("fix").items![1]!.note).toBeNull();
  expect(step("review").status).toBe("stopped");
  await Bun.sleep(5);
  expect(items("fix").map((i) => i[2])).toEqual(["done", "stopped", "stopped"]); // the agents' ends change nothing
  expect(run().status).toBe("stopped");
});

test("closing the parent while items run stops the run and its items", async () => {
  projectFile("each", EACH);
  const master = await open();
  await o.workflowStartRequest("each", "");
  const finder = await agentOf("find");
  o.reportItems(finder, ["a.py", "b.py"]);
  await end(finder);
  const [a, b] = [await itemAgent("fix", 1), await itemAgent("fix", 2)];
  o.stop(master.id);
  expect(a.info.status).toBe("stopped");
  expect(b.info.status).toBe("stopped");
  expect(run()).toMatchObject({ status: "stopped", note: "Master closed" });
  expect(items("fix").map((i) => i[2])).toEqual(["stopped", "stopped"]);
});

test("a run left running at open keeps its items as they were; stopping it stops them", async () => {
  const stored = new Store(project);
  const base = { kind: "agent", role: "dev", prompt: "p", inWorktreeOf: null, agentIds: [], endedAt: null, result: null, note: null };
  stored.saveWorkflowRun(
    {
      id: "w1",
      number: 1,
      name: "old",
      status: "running",
      input: "",
      startedBy: { agentId: null, name: "You" },
      parentAgentId: "a1",
      startedAt: "t",
      endedAt: null,
      note: null,
      steps: [
        { ...base, id: "find", title: "Find", needs: [], forEach: null, items: null, status: "done", startedAt: "t" },
        {
          ...base,
          id: "fix",
          title: "Fix",
          needs: ["find"],
          forEach: "find",
          status: "running",
          startedAt: "t",
          items: [
            { index: 1, text: "a", status: "done", agentId: "a2", result: "ok", note: null },
            { index: 2, text: "b", status: "running", agentId: "a3", result: null, note: null },
            { index: 3, text: "c", status: "pending", agentId: null, result: null, note: null },
          ],
        },
      ],
      changes: [],
    } as any,
    { "fix#1": "ok" },
  );
  stored.close();
  const snap = o.openProject(project);
  expect(snap.workflowRuns[0]).toMatchObject({ status: "interrupted", note: null });
  expect(snap.workflowRuns[0]!.steps[1]!.items!.map((i) => i.status)).toEqual(["done", "running", "pending"]);
  expect(snap.workflowRuns[0]!.steps[1]!.status).toBe("running");
  o.workflowStopRequest("w1");
  expect(run().note).toBe("Stopped by you");
  expect(run().steps[1]!.items!.map((i) => i.status)).toEqual(["done", "stopped", "stopped"]);
  expect(run().steps[1]!.status).toBe("stopped");
});

test("a status text shows K of N items done; a workflow can have two for_each steps on one source", async () => {
  projectFile(
    "two",
    `steps:
  - {id: find, title: Find, role: checker, prompt: List}
  - {id: fix, title: Fix, role: dev, prompt: Fix, for_each: find}
  - {id: doc, title: Doc, role: other, prompt: Document, for_each: find}
`,
  );
  await open();
  await o.workflowStartRequest("two", "");
  const finder = await agentOf("find");
  expect(started1("Checker #1")!.message).toContain("(Fix, Doc)");
  o.reportItems(finder, ["a", "b"]);
  await end(finder);
  await end(await itemAgent("fix", 1), "done", "x");
  const text = o.workflowStatus(sessions().values().next().value!, "w1");
  expect(text).toContain("- Fix (fix, dev): running, 1 of 2 items done");
  expect(text).toContain("- Doc (doc, other): running, 0 of 2 items done");
  expect(step("doc").items).toHaveLength(2); // both start from the same report
});

// ---- workflows written by agents ---------------------------------------------

const V1 = "description: First.\nsteps:\n  - {id: a, role: checker, prompt: one}\n";
const V2 = "description: Second.\nsteps:\n  - {id: a, role: checker, prompt: one}\n  - {id: b, role: checker, prompt: two, needs: [a]}\n";
const V3 = "description: Third.\nsteps:\n  - {id: c, role: other, prompt: three}\n";
const file = (name: string) => join(project, ".metal", "workflows", `${name}.yaml`);
const library = (name: string) => o.snapshot().workflows.find((w) => w.name === name);
const reviewRows = () => ((o as any).store.loadWorkflowReviews() as { name: string; previous: string | null; isNew: boolean }[]);
const pendingApprovals = () => o.snapshot().approvals.filter((a) => a.status === "pending");
const libraryEvents = () => events.filter((e) => e.event === "workflows.updated").length;

test("workflow_create writes the project file, lists it in review and logs it", async () => {
  await open();
  const boss = caller();
  const before = libraryEvents();
  expect(o.workflowWrite(boss, "create", "lint", V2)).toBe("Saved lint (2 steps). The user must approve it before its first run; workflow_run will ask them.");
  expect(readFileSync(file("lint"), "utf8")).toBe(V2);
  expect(library("lint")).toMatchObject({ source: "project", error: null, review: { by: "Boss", agentId: "a0", isNew: true } });
  expect(libraryEvents()).toBe(before + 1);
  expect(o.workflowList(boss)).toContain("lint (project) (waiting for the user's approval): Second.");
  expect(o.snapshot().messages.map((m) => m.text)).toContain("Boss created workflow lint");
  expect(reviewRows()).toMatchObject([{ name: "lint", isNew: true, previous: null }]);
  // Text without a final newline is saved with one; the global file of that name is overridden and the answer says so.
  globalFile("shared", V1);
  o.workflowsRefresh();
  expect(o.workflowWrite(boss, "create", "shared", V1.trimEnd())).toContain("It overrides the global workflow named shared.");
  expect(readFileSync(file("shared"), "utf8")).toBe(V1);
  expect(library("shared")).toMatchObject({ source: "project", review: { isNew: true } });
});

test("workflow_create refuses a bad name, and invalid yaml writes nothing with the reason", async () => {
  await open();
  const boss = caller();
  expect(() => o.workflowWrite(boss, "create", "Bad Name", V1)).toThrow(/not a good workflow name/);
  expect(() => o.workflowWrite(boss, "create", "x", "steps:\n  - {id: a, role: ghost, prompt: p}\n")).toThrow('the workflow is not valid, nothing was written: steps[0].role: there is no role "ghost"');
  expect(() => o.workflowWrite(boss, "create", "x", "steps: []\n")).toThrow(/needs 1 to 50 steps/);
  expect(() => o.workflowWrite(boss, "create", "x", "{ not: [yaml")).toThrow(/not valid YAML/);
  expect(existsSync(file("x"))).toBe(false);
  expect(o.snapshot().workflows).toEqual([]);
  expect(reviewRows()).toEqual([]);
  // An update that is invalid leaves the file and its review as they were.
  projectFile("keep", V1);
  o.workflowsRefresh();
  expect(() => o.workflowWrite(boss, "update", "keep", "steps: nope\n")).toThrow(/steps: must be a list/);
  expect(readFileSync(file("keep"), "utf8")).toBe(V1);
  expect(reviewRows()).toEqual([]);
});

test("workflow_create over an existing project file is refused; workflow_update needs a project file", async () => {
  projectFile("mine", V1);
  globalFile("theirs", V1);
  await open();
  const boss = caller();
  expect(() => o.workflowWrite(boss, "create", "mine", V2)).toThrow('the project already has a workflow named "mine". Use workflow_update to change it.');
  expect(readFileSync(file("mine"), "utf8")).toBe(V1);
  expect(library("mine")!.review ?? null).toBeNull();
  expect(() => o.workflowWrite(boss, "update", "theirs", V2)).toThrow('"theirs" is a global workflow; workflow_create makes a project copy that overrides it.');
  expect(existsSync(file("theirs"))).toBe(false);
  expect(() => o.workflowWrite(boss, "update", "nothing", V2)).toThrow(/there is no workflow named "nothing" to update/);
});

test("workflow_read gives the file with a first line saying where it is from", async () => {
  projectFile("mine", V1);
  globalFile("theirs", V2);
  await open();
  const boss = caller();
  expect(o.workflowRead(boss, "mine")).toBe(`Project workflow mine (.metal/workflows/mine.yaml):\n\n${V1}`);
  expect(o.workflowRead(boss, "theirs")).toMatch(new RegExp(`^Global workflow theirs[^\\n]*\\n\\n${V2.slice(0, 20)}`));
  expect(() => o.workflowRead(boss, "ghost")).toThrow(/there is no workflow named "ghost"/);
  expect(() => o.workflowRead(boss, "../secret")).toThrow(/is not a workflow name/);
});

test("two updates in a row keep the oldest previous text; rejecting restores the one the user had", async () => {
  projectFile("w", V1);
  await open();
  const boss = caller();
  o.workflowWrite(boss, "update", "w", V2);
  expect(o.snapshot().messages.map((m) => m.text)).toContain("Boss changed workflow w");
  expect(reviewRows()).toMatchObject([{ name: "w", isNew: false, previous: V1 }]);
  o.workflowWrite(boss, "update", "w", V3);
  expect(reviewRows()).toMatchObject([{ name: "w", isNew: false, previous: V1 }]); // not V2
  expect(library("w")).toMatchObject({ description: "Third.", review: { by: "Boss", isNew: false } });
  expect(o.workflowReviewRequest("w", false)).toBeNull();
  expect(readFileSync(file("w"), "utf8")).toBe(V1);
  expect(library("w")).toMatchObject({ description: "First.", review: null });
  expect(reviewRows()).toEqual([]);
  expect(libraryEvents()).toBeGreaterThan(0);
});

test("a second write to a new workflow keeps it new: rejecting deletes the file", async () => {
  await open();
  const boss = caller();
  o.workflowWrite(boss, "create", "fresh", V1);
  o.workflowWrite(boss, "update", "fresh", V2);
  expect(reviewRows()).toMatchObject([{ name: "fresh", isNew: true, previous: null }]);
  o.workflowReviewRequest("fresh", false);
  expect(existsSync(file("fresh"))).toBe(false);
  expect(library("fresh")).toBeUndefined();
  expect(reviewRows()).toEqual([]);
});

test("workflow.review approve ends the review and sends the library; the file stays", async () => {
  await open();
  const boss = caller();
  o.workflowWrite(boss, "create", "lint", V1);
  const before = libraryEvents();
  expect(o.workflowReviewRequest("lint", true)).toBeNull();
  expect(library("lint")).toMatchObject({ error: null, review: null });
  expect(readFileSync(file("lint"), "utf8")).toBe(V1);
  expect(reviewRows()).toEqual([]);
  expect(libraryEvents()).toBe(before + 1);
  const last = events.filter((e) => e.event === "workflows.updated").at(-1) as any;
  expect(last.workflows.find((w: any) => w.name === "lint").review).toBeNull();
  // Not in review any more, or never was: refused.
  expect(() => o.workflowReviewRequest("lint", true)).toThrow(/not waiting for your approval/);
  expect(() => o.workflowReviewRequest("ghost", false)).toThrow(/not waiting for your approval/);
});

test("workflow.review reject of a new workflow deletes the file, and the global one it overrode shows again", async () => {
  globalFile("lint", V1);
  await open();
  const boss = caller();
  o.workflowWrite(boss, "create", "lint", V2);
  expect(library("lint")).toMatchObject({ source: "project", description: "Second." });
  o.workflowReviewRequest("lint", false);
  expect(existsSync(file("lint"))).toBe(false);
  expect(library("lint")).toMatchObject({ source: "global", description: "First.", review: null });
});

test("a hand edit of the file drops the review, and so does removing it", async () => {
  await open();
  const boss = caller();
  o.workflowWrite(boss, "create", "lint", V1);
  o.workflowWrite(boss, "create", "gone", V1);
  writeFileSync(file("lint"), V3);
  rmSync(file("gone"));
  o.workflowsRefresh();
  expect(library("lint")).toMatchObject({ description: "Third.", review: null });
  expect(library("gone")).toBeUndefined();
  expect(reviewRows()).toEqual([]);
  expect(() => o.workflowReviewRequest("lint", false)).toThrow(/not waiting for your approval/);
  expect(readFileSync(file("lint"), "utf8")).toBe(V3);
  // A write after the user's edit starts from the user's text.
  o.workflowWrite(boss, "update", "lint", V2);
  expect(reviewRows()).toMatchObject([{ name: "lint", isNew: false, previous: V3 }]);
  // The folder watcher notices an edit by hand without a refresh.
  writeFileSync(file("lint"), V1);
  let touches = 0;
  await waitFor("the review to drop", () => {
    if (library("lint")?.review === null) return true;
    if (++touches % 40 === 0) writeFileSync(file("lint"), V1); // a watcher can miss a change made right after it started
    return false;
  });
});

test("workflow.start by the user approves a workflow in review and starts the run", async () => {
  await open();
  const boss = caller();
  o.workflowWrite(boss, "create", "lint", V1);
  expect(library("lint")!.review).not.toBeNull();
  const { runId } = await o.workflowStartRequest("lint", "go");
  expect(runId).toBe("w1");
  expect(library("lint")!.review).toBeNull();
  expect(reviewRows()).toEqual([]);
  expect(run().status).toBe("running");
  await agentOf("a");
});

test("workflow_run by an agent on a workflow in review raises an approval; Allow approves it and the run starts", async () => {
  await open();
  const boss = caller();
  o.workflowWrite(boss, "create", "lint", V1);
  const pending = o.workflowRun(boss, "lint", "the input");
  const [approval] = await waitFor("the approval", () => pendingApprovals().length > 0 && pendingApprovals());
  expect(approval).toMatchObject({ agentId: "a0", agentName: "Boss", tool: "workflow_run", summary: "Run workflow lint", reason: "Boss wrote this workflow and you have not approved it yet." });
  expect(boss.info.status).toBe("needs_approval");
  expect(o.snapshot().workflowRuns).toEqual([]);
  o.resolveApproval(approval!.id, "allow");
  expect(await pending).toStartWith("Workflow run w1 started.");
  expect(boss.info.status).not.toBe("needs_approval");
  expect(library("lint")!.review).toBeNull();
  expect(reviewRows()).toEqual([]);
  expect(run()).toMatchObject({ id: "w1", name: "lint", input: "the input", startedBy: { agentId: "a0" } });
  expect(o.snapshot().approvals.map((a) => a.status)).toEqual(["allowed"]);
  await end(await agentOf("a"), "done", "linted");
  await Bun.sleep(1);
  expect(boss.pendingInput().join("\n")).toContain("## a\nlinted");
  // Workflow already approved: no second approval.
  await o.workflowRun(boss, "lint", "");
  expect(o.snapshot().approvals).toHaveLength(1);
});

test("workflow_run: Allow always is no more than Allow; Deny leaves the workflow in review and starts nothing", async () => {
  await open();
  const boss = caller();
  o.workflowWrite(boss, "create", "lint", V1);
  const denied = o.workflowRun(boss, "lint", "");
  const [first] = await waitFor("the approval", () => pendingApprovals().length > 0 && pendingApprovals());
  o.resolveApproval(first!.id, "deny");
  expect(await denied).toBe("The user did not approve workflow lint.");
  expect(library("lint")!.review).not.toBeNull();
  expect(o.snapshot().workflowRuns).toEqual([]);
  expect(o.snapshot().approvals.map((a) => a.status)).toEqual(["denied"]);
  expect(boss.info.status).not.toBe("needs_approval");
  // Asking again asks again; always-allow starts the run and adds no rule for the role.
  const again = o.workflowRun(boss, "lint", "");
  const [second] = await waitFor("the second approval", () => pendingApprovals().length > 0 && pendingApprovals());
  o.resolveApproval(second!.id, "allow_always");
  await again;
  expect(run().id).toBe("w1");
  expect((o as any).runtimeRules.size).toBe(0);
});

test("workflow_run waiting for approval resolves when the user approves or rejects the workflow on the Workflows screen", async () => {
  await open();
  const boss = caller();
  o.workflowWrite(boss, "create", "lint", V1);
  const viaScreen = o.workflowRun(boss, "lint", "");
  await waitFor("the approval", () => pendingApprovals().length > 0);
  o.workflowReviewRequest("lint", true);
  expect(pendingApprovals()).toEqual([]);
  await viaScreen;
  expect(run().name).toBe("lint");
  expect(o.snapshot().approvals.map((a) => a.status)).toEqual(["allowed"]);

  o.workflowWrite(boss, "create", "other", V1);
  const rejected = o.workflowRun(boss, "other", "").catch((e) => (e as Error).message);
  await waitFor("the second approval", () => pendingApprovals().length > 0);
  o.workflowReviewRequest("other", false);
  expect(pendingApprovals()).toEqual([]);
  expect(await rejected).toBe("the user rejected workflow other.");
  expect(o.snapshot().approvals.map((a) => a.status)).toEqual(["allowed", "cancelled"]);
  expect(o.snapshot().workflowRuns).toHaveLength(1);
});

// ---- editing steps that have not started ----------------------------------------

const form = (over: Record<string, unknown> = {}) => ({ id: null, title: "Extra", kind: "agent" as const, role: "checker", prompt: "Do the extra thing.", needs: [] as string[], inWorktreeOf: null, forEach: null, ...over });
const edit = (e: Parameters<Orchestrator["workflowEditRequest"]>[1], runId = "w1") => o.workflowEditRequest(runId, e);
const ids = () => run().steps.map((s) => s.id);
const lastChange = () => run().changes[run().changes.length - 1]!.text;

test("edit add: a step with no needs starts at once, with a slug id, a change line, and is stored", async () => {
  projectFile("feature", FEATURE);
  await open();
  await o.workflowStartRequest("feature", "Task.");
  await agentOf("explore");
  expect(edit({ op: "add", step: form({ title: "Check the docs!" }) })).toEqual({ stepId: "check-the-docs" });
  expect(ids()).toEqual(["explore", "approve", "build", "check-the-docs"]);
  expect(lastChange()).toBe("Check the docs! started");
  expect(run().changes.map((c) => c.text)).toContain("You added step Check the docs!");
  const extra = await agentOf("check-the-docs");
  expect(started1("Checker #2")!.message).toBe("Do the extra thing.\n\n## Input for this run\nTask.");
  expect(step("check-the-docs")).toMatchObject({ status: "running", title: "Check the docs!", role: "checker", forEach: null, items: null });
  // The same title again gets a free id; a given id must be unused.
  expect(edit({ op: "add", step: form({ title: "Check the docs!", needs: ["build"] }) })).toEqual({ stepId: "check-the-docs-2" });
  expect(() => edit({ op: "add", step: form({ id: "build" }) })).toThrow('The id "build" is already used by another step.');
  expect(() => edit({ op: "add", step: form({ title: "  " }) })).toThrow("A step needs a title.");
});

test("edit add: a step after a pending one waits; a finished step may be named in needs; the run does not end before it", async () => {
  projectFile("feature", FEATURE);
  await open();
  await o.workflowStartRequest("feature", "");
  const explorer = await agentOf("explore");
  await end(explorer, "done", "mapped");
  expect(step("approve").status).toBe("gate");
  expect(edit({ op: "add", step: form({ title: "Docs", needs: ["explore"] }) })).toEqual({ stepId: "docs" }); // explore is done: starts at once
  expect(step("docs").status).toBe("running");
  expect(edit({ op: "add", step: form({ title: "Ship", needs: ["build", "docs"] }) })).toEqual({ stepId: "ship" });
  expect(step("ship")).toMatchObject({ status: "pending", needs: ["build", "docs"] });
  o.workflowGateRequest("w1", "approve", true, null);
  await end(await agentOf("build"));
  await end(await agentOf("docs"));
  expect(step("ship").status).toBe("running");
  expect(run().status).toBe("running");
  await end(await agentOf("ship"));
  expect(run().status).toBe("done");
  const stored = new Store(project);
  expect(stored.loadWorkflowRun("w1")!.run.steps.map((s) => s.id)).toEqual(["explore", "approve", "build", "docs", "ship"]);
  stored.close();
});

test("edit add: a step that needs a failed step is skipped", async () => {
  projectFile("feature", FEATURE);
  await open();
  await o.workflowStartRequest("feature", "");
  await end(await agentOf("explore"), "error");
  expect(step("explore").status).toBe("failed");
  expect(run().status).toBe("failed");
  expect(() => edit({ op: "add", step: form({ needs: ["explore"] }) })).toThrow("Run w1 is over.");
});

test("edit add: a new step below a broken chain is skipped like any other", async () => {
  projectFile(
    "two",
    `steps:
  - {id: a, title: A, role: checker, prompt: a}
  - {id: b, title: B, role: checker, prompt: b}
  - {id: c, title: C, role: checker, prompt: c, needs: [b]}
`,
  );
  await open();
  await o.workflowStartRequest("two", "");
  await end(await agentOf("b"), "error");
  expect(run().status).toBe("running"); // a still runs
  edit({ op: "add", step: form({ title: "After B", needs: ["b"] }) });
  expect(step("after-b")).toMatchObject({ status: "skipped", note: "B failed" });
});

test("edit update: a pending step's prompt, role and needs change and its agent gets the new prompt", async () => {
  projectFile("feature", FEATURE);
  await open();
  await o.workflowStartRequest("feature", "Task.");
  await end(await agentOf("explore"), "done", "mapped");
  o.workflowGateRequest("w1", "approve", true, null);
  // Build already started. Add one that waits, then change it.
  edit({ op: "add", step: form({ title: "Later", needs: ["build"] }) });
  expect(edit({ op: "update", stepId: "later", step: form({ id: "ignored", title: "Later still", role: "other", prompt: "New words.", needs: ["build"] }) })).toEqual({ stepId: "later" });
  expect(ids()).toEqual(["explore", "approve", "build", "later"]);
  expect(step("later")).toMatchObject({ title: "Later still", role: "other", prompt: "New words.", status: "pending" });
  expect(lastChange()).toBe("You changed step Later still");
  await end(await agentOf("build"));
  await agentOf("later");
  expect(started1("Other #1")!.message).toContain("New words.");
  expect(started1("Other #1")!.message).not.toContain("Do the extra thing.");
});

test("edit update: refused on a started step, on a changed kind, and when the result would be invalid", async () => {
  projectFile("feature", FEATURE);
  await open();
  await o.workflowStartRequest("feature", "");
  await agentOf("explore");
  expect(() => edit({ op: "update", stepId: "explore", step: form({ title: "Explore", prompt: "x" }) })).toThrow("Explore has already started.");
  expect(() => edit({ op: "update", stepId: "approve", step: form({ title: "Approve plan" }) })).toThrow("Approve plan is an approval gate; its kind cannot change.");
  expect(() => edit({ op: "update", stepId: "build", step: form({ title: "Build", kind: "gate", role: null, needs: ["approve"] }) })).toThrow("Build is an agent step; its kind cannot change.");
  expect(() => edit({ op: "update", stepId: "build", step: form({ title: "Build", needs: ["nope"] }) })).toThrow('Build: no step named "nope"');
  expect(() => edit({ op: "update", stepId: "build", step: form({ title: "Build", role: "wizard" }) })).toThrow('Build: there is no role "wizard"');
  expect(() => edit({ op: "update", stepId: "build", step: form({ title: "Build", prompt: "  " }) })).toThrow("Build: an agent step needs a prompt");
  expect(() => edit({ op: "update", stepId: "build", step: form({ title: " " }) })).toThrow("A step needs a title.");
  expect(() => edit({ op: "update", stepId: "ghost", step: form() })).toThrow('This run has no step "ghost".');
  expect(step("build")).toMatchObject({ title: "Build", prompt: "Implement the task.", needs: ["approve"] });
});

test("edit gate_before: the gate takes the step's needs and holds the step until it is approved", async () => {
  projectFile("feature", FEATURE);
  await open();
  await o.workflowStartRequest("feature", "");
  await end(await agentOf("explore"), "done", "mapped");
  expect(edit({ op: "gate_before", stepId: "build" })).toEqual({ stepId: "approve-before-build" });
  expect(ids()).toEqual(["explore", "approve", "approve-before-build", "build"]);
  expect(step("approve-before-build")).toMatchObject({ title: "Approve before Build", kind: "gate", prompt: "", needs: ["approve"], role: null, status: "pending" });
  expect(step("build").needs).toEqual(["approve-before-build"]);
  expect(lastChange()).toBe("You added an approval gate before Build");
  o.workflowGateRequest("w1", "approve", true, null);
  expect(step("approve-before-build").status).toBe("gate"); // opens: its need is done
  expect(step("build").status).toBe("pending");
  expect(o.snapshot().agents.filter((a) => a.workflowStep === "build")).toHaveLength(0);
  o.workflowGateRequest("w1", "approve-before-build", true, null);
  await agentOf("build");
  expect(step("build").status).toBe("running");
  expect(() => edit({ op: "gate_before", stepId: "build" })).toThrow("Build has already started.");
});

test("edit gate_before on a step whose needs are all done: the gate opens at once", async () => {
  projectFile("feature", FEATURE);
  await open();
  await o.workflowStartRequest("feature", "");
  expect(edit({ op: "gate_before", stepId: "approve" })).toEqual({ stepId: "approve-before-approve-plan" });
  expect(step("approve-before-approve-plan")).toMatchObject({ needs: ["explore"], status: "pending" });
  await end(await agentOf("explore"));
  expect(step("approve-before-approve-plan").status).toBe("gate");
});

test("edit gate_before keeps the for_each source in the step's needs", async () => {
  projectFile("each", EACH);
  await open();
  await o.workflowStartRequest("each", "");
  await agentOf("find");
  edit({ op: "gate_before", stepId: "fix" });
  expect(step("fix")).toMatchObject({ forEach: "find", needs: ["find", "approve-before-fix-one-file"] });
  expect(step("approve-before-fix-one-file").needs).toEqual(["find"]);
});

test("edit remove: what needed the step gets its needs, without duplicates", async () => {
  projectFile(
    "chain",
    `steps:
  - {id: a, title: A, role: checker, prompt: a}
  - {id: b, title: B, role: checker, prompt: b, needs: [a]}
  - {id: c, title: C, role: checker, prompt: c, needs: [a, b]}
  - {id: d, title: D, role: checker, prompt: d, needs: [b]}
`,
  );
  await open();
  await o.workflowStartRequest("chain", "");
  await agentOf("a");
  expect(edit({ op: "remove", stepId: "b" })).toEqual({ stepId: "b" });
  expect(ids()).toEqual(["a", "c", "d"]);
  expect(step("c").needs).toEqual(["a"]);
  expect(step("d").needs).toEqual(["a"]);
  expect(lastChange()).toBe("You removed step B");
  expect(() => edit({ op: "remove", stepId: "a" })).toThrow("A has already started.");
  await end(await agentOf("a"));
  await end(await agentOf("c"));
  await end(await agentOf("d"));
  expect(run().status).toBe("done");
});

test("edit remove: refused for a for_each source and for a worktree owner", async () => {
  projectFile(
    "held",
    `steps:
  - {id: ok, title: Ok, gate: approval}
  - {id: find, title: Find, role: checker, prompt: list, needs: [ok]}
  - {id: fix, title: Fix, role: checker, prompt: fix, needs: [find], for_each: find}
  - {id: build, title: Build, role: dev, prompt: build, needs: [ok]}
  - {id: test, title: Test, role: checker, prompt: test, needs: [build], in_worktree_of: build}
`,
  );
  await open();
  await o.workflowStartRequest("held", "");
  expect(() => edit({ op: "remove", stepId: "find" })).toThrow("Fix repeats over it");
  expect(() => edit({ op: "remove", stepId: "build" })).toThrow("Test works in its worktree");
  expect(ids()).toEqual(["ok", "find", "fix", "build", "test"]);
  expect(edit({ op: "remove", stepId: "fix" })).toEqual({ stepId: "fix" });
  expect(edit({ op: "remove", stepId: "find" })).toEqual({ stepId: "find" }); // nothing repeats over it now
});

test("edit: a finished or stopped run is refused, and so is an unknown run", async () => {
  projectFile("feature", FEATURE);
  await open();
  await o.workflowStartRequest("feature", "");
  o.workflowStopRequest("w1");
  expect(() => edit({ op: "add", step: form() })).toThrow("Run w1 is over.");
  expect(() => edit({ op: "remove", stepId: "build" })).toThrow("Run w1 is over.");
  expect(() => edit({ op: "add", step: form() }, "w9")).toThrow('there is no workflow run "w9"');
});

test("edit: a cycle, a for_each on a started step or a gate, and too many steps are refused and change nothing", async () => {
  projectFile("feature", FEATURE);
  await open();
  await o.workflowStartRequest("feature", "");
  await agentOf("explore");
  edit({ op: "add", step: form({ title: "P", needs: ["build"] }) });
  edit({ op: "add", step: form({ title: "Q", needs: ["p"] }) });
  const before = JSON.stringify([run().steps, run().changes]);
  const saves = events.length;
  expect(() => edit({ op: "update", stepId: "p", step: form({ title: "P", needs: ["q"] }) })).toThrow("Steps need each other in a circle: P -> Q -> P");
  expect(() => edit({ op: "add", step: form({ title: "R", forEach: "explore" }) })).toThrow("Explore has already started without being asked for items.");
  expect(() => edit({ op: "add", step: form({ title: "R", forEach: "approve" }) })).toThrow("R: Approve plan is a gate, not an agent step");
  expect(() => edit({ op: "add", step: form({ title: "R", needs: ["build"], inWorktreeOf: "p" }) })).toThrow("R: it does not depend on P (add it to needs)");
  expect(JSON.stringify([run().steps, run().changes])).toBe(before);
  expect(events.length).toBe(saves); // nothing was saved or sent
  const stored = new Store(project);
  expect(JSON.stringify(stored.loadWorkflowRun("w1")!.run.steps)).toBe(JSON.stringify(run().steps));
  stored.close();
  for (let i = run().steps.length; i < 50; i++) edit({ op: "add", step: form({ title: `S${i}`, needs: ["build"] }) });
  expect(run().steps).toHaveLength(50);
  expect(() => edit({ op: "add", step: form({ title: "One more" }) })).toThrow("A run has at most 50 steps.");
});

test("edit add: a for_each step may name a pending source, which is then asked for items", async () => {
  projectFile(
    "held",
    `steps:
  - {id: ok, title: Ok, gate: approval}
  - {id: find, title: Find, role: checker, prompt: list, needs: [ok]}
`,
  );
  await open();
  await o.workflowStartRequest("held", "");
  expect(edit({ op: "add", step: form({ title: "Each", forEach: "find" }) })).toEqual({ stepId: "each" });
  expect(step("each")).toMatchObject({ forEach: "find", needs: ["find"] });
  o.workflowGateRequest("w1", "ok", true, null);
  const finder = await agentOf("find");
  expect(started1("Checker #1")!.message).toContain("## Items to report");
  expect(o.reportItems(finder, ["x", "y"])).toBe("Recorded 2 items.");
  // Once the source has reported, another for_each step may name it too.
  expect(edit({ op: "add", step: form({ title: "Each too", forEach: "find" }) })).toEqual({ stepId: "each-too" });
  await end(finder, "done", "two");
  expect(step("each").items).toHaveLength(2);
});
