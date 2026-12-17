import { describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { buildEnv, isBillingVariable, loadAccounts } from "../src/env";
import { AgentInfo, Event, NoteVersion, Request, Response, SessionReset, Snapshot, WorkflowEdit } from "../src/protocol";
import { builtinRolesDir, loadRoles, parseRole } from "../src/roles";

describe("buildEnv", () => {
  const parent = {
    PATH: "/usr/bin",
    HOME: "/Users/someone",
    ANTHROPIC_API_KEY: "sk-should-never-pass",
    ANTHROPIC_AUTH_TOKEN: "token",
    ANTHROPIC_BASE_URL: "https://elsewhere.example",
    CLAUDE_CODE_USE_BEDROCK: "1",
    CLAUDE_CODE_OAUTH_TOKEN: "oauth",
    CLAUDE_CONFIG_DIR: "/somewhere/else",
    AWS_PROFILE: "prod",
    RANDOM_OTHER: "x",
  };

  test("passes only the allowlist and sets the account's config directory", () => {
    const env = buildEnv("/accounts/work", {}, parent);
    expect(env).toEqual({ PATH: "/usr/bin", HOME: "/Users/someone", CLAUDE_CONFIG_DIR: "/accounts/work", PYTHONDONTWRITEBYTECODE: "1" });
  });

  test("PYTHONDONTWRITEBYTECODE is fixed: not taken from the parent, not overridden by extras", () => {
    expect(buildEnv("/a", {}, { ...parent, PYTHONDONTWRITEBYTECODE: "0" }).PYTHONDONTWRITEBYTECODE).toBe("1");
    expect(buildEnv("/a", { PYTHONDONTWRITEBYTECODE: "" }, parent).PYTHONDONTWRITEBYTECODE).toBe("1");
  });

  test("no billing variable from the parent survives", () => {
    const env = buildEnv("/accounts/work", {}, parent);
    for (const key of Object.keys(env)) expect(isBillingVariable(key)).toBe(false);
  });

  test("refuses billing variables and a config directory passed as extras", () => {
    expect(() => buildEnv("/a", { ANTHROPIC_API_KEY: "k" }, parent)).toThrow();
    expect(() => buildEnv("/a", { CLAUDE_CODE_USE_VERTEX: "1" }, parent)).toThrow();
    expect(() => buildEnv("/a", { CLAUDE_CONFIG_DIR: "/b" }, parent)).toThrow();
    expect(buildEnv("/a", { MCP_TOOL_TIMEOUT: "1000" }, parent).MCP_TOOL_TIMEOUT).toBe("1000");
  });
});

test("loadAccounts reads accounts.toml", () => {
  const root = mkdtempSync(join(tmpdir(), "metal-cfg-"));
  writeFileSync(join(root, "accounts.toml"), '[accounts.me]\nconfig_dir = "~/somewhere"\n[accounts.job]\nconfig_dir = "/abs/dir"\n');
  const accounts = loadAccounts(root);
  expect(accounts.map((a) => a.name)).toEqual(["me", "job"]);
  expect(accounts[0]!.configDir.endsWith("/somewhere")).toBe(true);
  expect(accounts[0]!.configDir.startsWith("~")).toBe(false);
  expect(accounts[1]!.configDir).toBe("/abs/dir");
});

describe("roles", () => {
  const role = (name: string, extra = "") =>
    `---\nname: ${name}\nmodel: claude-haiku-5-5\n${extra}---\nPrompt for ${name}.\n`;

  test("all eleven built-in roles load with their spawn rights and a description", () => {
    const roles = loadRoles(null, { global: "/nonexistent" });
    const spawns: Record<string, string[]> = {
      master: ["leader", "general-purpose", "explorer", "planner", "designer", "websearch", "webchrome"],
      leader: ["explorer", "planner", "designer", "developer", "reviewer", "tester", "websearch", "general-purpose"],
      "general-purpose": ["explorer"],
      explorer: [],
      planner: [],
      designer: [],
      developer: [],
      reviewer: [],
      tester: [],
      websearch: [],
      webchrome: [],
    };
    expect([...roles.keys()].sort()).toEqual(Object.keys(spawns).sort());
    for (const [name, can] of Object.entries(spawns)) {
      const r = roles.get(name)!;
      expect(r.source).toBe("builtin");
      expect([...r.canSpawn].sort()).toEqual([...can].sort());
      expect(r.description.length).toBeGreaterThan(0);
    }
    expect(roles.get("webchrome")!.mcpServers).toEqual([{ name: "chrome-devtools", optional: false }]);
  });

  test("description defaults to an empty string and is trimmed", () => {
    expect(parseRole(role("a"), "a.md", "project").description).toBe("");
    expect(parseRole(role("a", 'description: "  Does a thing.  "\n'), "a.md", "project").description).toBe("Does a thing.");
  });

  test("the built-in roles load and reference each other correctly", () => {
    const roles = loadRoles(null, { global: "/nonexistent" });
    expect(roles.has("master")).toBe(true);
    expect(roles.get("master")!.canSpawn).toContain("explorer");
    expect(roles.get("explorer")!.canSpawn).toEqual([]);
    expect(roles.get("explorer")!.tools).not.toContain("Edit");
    expect(builtinRolesDir().endsWith("/roles")).toBe(true);
  });

  test("project overrides global, global overrides built-in", () => {
    const base = mkdtempSync(join(tmpdir(), "metal-roles-"));
    const builtin = join(base, "builtin");
    const global = join(base, "global");
    const project = join(base, "project");
    for (const d of [builtin, global, join(project, ".metal", "roles")]) mkdirSync(d, { recursive: true });
    writeFileSync(join(builtin, "a.md"), role("a", "effort: low\n"));
    writeFileSync(join(builtin, "b.md"), role("b"));
    writeFileSync(join(global, "a.md"), role("a", "effort: high\n"));
    writeFileSync(join(project, ".metal", "roles", "b.md"), role("b", "effort: max\n"));
    const roles = loadRoles(project, { builtin, global });
    expect(roles.get("a")!.effort).toBe("high");
    expect(roles.get("a")!.source).toBe("global");
    expect(roles.get("b")!.effort).toBe("max");
    expect(roles.get("b")!.source).toBe("project");
  });

  test("bad role files are rejected with the file name", () => {
    expect(() => parseRole("no frontmatter", "x.md", "builtin")).toThrow(/x\.md/);
    expect(() => parseRole("---\nname: a\nmodel: m\nunknown_key: 1\n---\nP\n", "x.md", "builtin")).toThrow(/x\.md/);
    expect(() => parseRole("---\nname: a\nmodel: m\n---\n", "x.md", "builtin")).toThrow(/no prompt/);
    const base = mkdtempSync(join(tmpdir(), "metal-roles-"));
    writeFileSync(join(base, "a.md"), role("a", "can_spawn: [ghost]\n"));
    expect(() => loadRoles(null, { builtin: base, global: "/nonexistent" })).toThrow(/ghost/);
  });
});

test("every protocol fixture parses", () => {
  const dir = resolve(import.meta.dir, "..", "..", "fixtures", "protocol");
  const files = readdirSync(dir).filter((f) => f.endsWith(".json"));
  expect(files.length).toBeGreaterThan(0);
  for (const f of files) {
    const value = JSON.parse(readFileSync(join(dir, f), "utf8"));
    const schema = f.startsWith("request.") ? Request : f.startsWith("response.") ? Response : Event;
    const parsed = schema.safeParse(value);
    if (!parsed.success) throw new Error(`${f}: ${parsed.error.message}`);
  }
  for (const f of ["event.artifacts_updated.json", "event.message_logged_artifact.json", "request.artifact_read.json", "response.artifact_read.json", "request.memory_history.json", "response.memory_history.json", "event.usage_updated.json", "event.lines_updated.json", "event.lines_updated.stale.json", "event.git_updated.json", "event.worktrees_updated.lines.json", "request.usage_report.json", "response.usage_report.json", "request.usage_export.json", "response.usage_export.json", "request.usage_prices.json", "response.usage_prices.json", "request.lines_report.json", "response.lines_report.json",
    // batch 2 (git)
    "request.git_branch_create.json", "request.git_branches.json", "request.git_commit.json", "request.git_diff.json", "request.git_discard.json", "request.git_fetch.json", "request.git_log.json", "request.git_log.next.json", "request.git_pr.json", "request.git_pull.json", "request.git_push.json", "request.git_refresh.json", "request.git_show.json", "request.git_stage.json", "request.git_status.json", "request.git_status.worktree.json", "request.git_switch.json", "request.git_unstage.json", "response.error.gh_missing.json", "response.error.git_branch_in_use.json", "response.error.git_discard_unlisted.json", "response.error.git_pull_diverged.json", "response.error.git_push_rejected.json", "response.error.json", "response.git_branch_create.json", "response.git_branches.json", "response.git_commit.json", "response.git_diff.binary.json", "response.git_diff.json", "response.git_diff.truncated.json", "response.git_discard.json", "response.git_fetch.json", "response.git_log.json", "response.git_log.page.json", "response.git_pr.json", "response.git_pull.json", "response.git_push.json", "response.git_show.json", "response.git_stage.json", "response.git_status.detached.json", "response.git_status.json", "response.git_status.no_repo.json", "response.git_status.worktree.json", "response.git_switch.json", "response.git_unstage.json",
    // batch 3 (search)
    "request.search_query.json", "response.search_query.json"]) expect(files, f).toContain(f);
  const history = JSON.parse(readFileSync(join(dir, "response.memory_history.json"), "utf8"));
  const versions = NoteVersion.array().parse(history.result.versions);
  expect(versions.length).toBeGreaterThan(0);
  const snapshot = JSON.parse(readFileSync(join(dir, "response.snapshot.json"), "utf8"));
  expect(Snapshot.parse(snapshot.result).artifacts.length).toBeGreaterThan(0);
  // The workflow fixtures are checked against the types, not just parsed: the run in the snapshot, its event and the library agree.
  for (const f of ["event.workflows_updated.json", "event.workflow_updated.json", "request.workflow_start.json", "response.workflow_start.json", "request.session_new.json", "response.session_new.json", "request.workflow_stop.json", "request.workflow_gate.json", "request.workflows_refresh.json", "event.workflow_updated.sub_parent.json", "event.workflow_updated.sub_child.json"]) expect(files, f).toContain(f);
  const parsed = Snapshot.parse(snapshot.result);
  expect(parsed.workflows.map((w) => [w.name, w.error === null, w.steps.length])).toEqual([["feature-build", true, 4]]);
  expect(parsed.workflowRuns).toHaveLength(1);
  expect(parsed.agents.every((a) => a.workflowRun === null && a.workflowStep === null)).toBe(true);
  const read = (f: string) => JSON.parse(readFileSync(join(dir, f), "utf8"));
  const updated = Event.parse(read("event.workflow_updated.json"));
  if (updated.event !== "workflow.updated") throw new Error("wrong event");
  expect(updated.run.steps.map((s) => s.status)).toEqual(["done", "gate", "pending", "pending"]);
  const library = Event.parse(read("event.workflows_updated.json"));
  if (library.event !== "workflows.updated") throw new Error("wrong event");
  expect(library.workflows[0]).toEqual(parsed.workflows[0]);
  expect(library.workflows[1]).toMatchObject({ name: "research-report", steps: [], error: expect.stringContaining("steps[1].needs") });
  const start = Request.parse(read("request.workflow_start.json"));
  if (start.method !== "workflow.start") throw new Error("wrong request");
  expect(start.params).toEqual({ name: "feature-build", input: "Add a --verbose flag." });
  expect(Request.parse(read("request.session_new.json"))).toMatchObject({ method: "session.new", params: {} });
  expect(SessionReset.parse(read("response.session_new.json").result)).toEqual({ run: "run-8", agents: ["a7.4", "a7.2", "a7.1"], workflowRuns: ["w3"] });
  const gate = Request.parse(read("request.workflow_gate.json"));
  if (gate.method !== "workflow.gate") throw new Error("wrong request");
  expect(gate.params).toMatchObject({ runId: "w1", stepId: "approve", approve: false });
  const review = Event.parse(read("event.workflows_updated.review.json"));
  if (review.event !== "workflows.updated") throw new Error("wrong event");
  expect(review.workflows.map((w) => w.review?.isNew ?? null)).toEqual([true, false, null]);
  const decision = Request.parse(read("request.workflow_review.json"));
  if (decision.method !== "workflow.review") throw new Error("wrong request");
  expect(decision.params).toEqual({ name: "lint-sweep", approve: true });
  const edits = ["add", "update", "gate_before", "remove"].map((op) => {
    const e = Request.parse(read(`request.workflow_edit.${op}.json`));
    if (e.method !== "workflow.edit") throw new Error("wrong request");
    return e.params.edit.op;
  });
  expect(edits).toEqual(["add", "update", "gate_before", "remove"]);
  const cancelled = Event.parse(read("event.approval_resolved_cancelled.json"));
  if (cancelled.event !== "approval.resolved") throw new Error("wrong event");
  expect(cancelled.approval.status).toBe("cancelled");
  // The for_each fixture: a step with items in three states, and the agent field for them.
  const each = Event.parse(read("event.workflow_updated.for_each.json"));
  if (each.event !== "workflow.updated") throw new Error("wrong event");
  expect(each.run.steps.map((s) => [s.id, s.forEach ?? null, s.items === null || s.items === undefined ? null : s.items.length])).toEqual([["find", null, null], ["fix", "find", 3], ["review", null, null]]);
  expect(each.run.steps[1]!.items!.map((i) => [i.index, i.status, i.agentId])).toEqual([[1, "done", "a3"], [2, "running", "a4"], [3, "failed", "a5"]]);
  expect(each.run.steps[1]!.items![2]!.note).toContain("failed");
  expect(each.run.steps[1]!.agentIds).toEqual(["a3", "a4", "a5"]);
  expect(AgentInfo.parse({ ...read("event.agent_created.json").agent, workflowItem: 2 }).workflowItem).toBe(2);
  expect(AgentInfo.parse(read("event.agent_created.json").agent).workflowItem).toBeUndefined(); // older fixtures omit it
  // Pause and resume: the four requests, and a run with both flags.
  const pause = Request.parse(read("request.agent_pause.json"));
  if (pause.method !== "agent.pause") throw new Error("wrong request");
  expect(pause.params).toEqual({ agentId: "a2" });
  const resume = Request.parse(read("request.agent_resume.json"));
  if (resume.method !== "agent.resume") throw new Error("wrong request");
  expect(resume.params).toEqual({ agentId: "a2" });
  const stepPause = Request.parse(read("request.workflow_pause.json"));
  if (stepPause.method !== "workflow.pause") throw new Error("wrong request");
  expect(stepPause.params).toEqual({ runId: "w1", stepId: "build" });
  const runResume = Request.parse(read("request.workflow_resume.json"));
  if (runResume.method !== "workflow.resume") throw new Error("wrong request");
  expect(runResume.params).toEqual({ runId: "w1", stepId: null });
  const paused = Event.parse(read("event.workflow_updated.paused.json"));
  if (paused.event !== "workflow.updated") throw new Error("wrong event");
  expect(paused.run.paused).toBe(true);
  expect(paused.run.status).toBe("running");
  expect(paused.run.steps.map((s) => s.paused)).toEqual([false, false, true, false]);
  expect(updated.run.paused).toBeUndefined(); // older fixtures omit the flags
  expect(AgentInfo.parse({ ...read("event.agent_created.json").agent, status: "paused" }).status).toBe("paused");
  // Sub-workflows: a parent with a for_each workflow step, and one of its child runs.
  const parent = Event.parse(read("event.workflow_updated.sub_parent.json"));
  const sub = Event.parse(read("event.workflow_updated.sub_child.json"));
  if (parent.event !== "workflow.updated" || sub.event !== "workflow.updated") throw new Error("wrong event");
  expect([parent.run.parentRunId, parent.run.parentStepId, parent.run.parentItem]).toEqual([null, null, null]);
  expect([sub.run.id, sub.run.parentRunId, sub.run.parentStepId, sub.run.parentItem]).toEqual(["w5", "w3", "fix", 2]);
  const fix = parent.run.steps[1]!;
  expect([fix.kind, fix.role, fix.workflow, fix.forEach, fix.childRunIds, fix.agentIds]).toEqual(["workflow", null, "fix-one", "find", ["w4", "w5"], []]);
  expect(fix.items!.map((i) => [i.index, i.status, i.agentId, i.runId])).toEqual([[1, "done", null, "w4"], [2, "running", null, "w5"]]);
  expect(parent.run.steps[0]!.items).toBeNull();
  expect(parent.run.steps[0]!.childRunIds).toEqual([]);
  expect(sub.run.steps.map((s) => [s.kind, s.workflow, s.childRunIds])).toEqual([["agent", null, []], ["agent", null, []]]);
  expect(updated.run.parentRunId).toBeUndefined(); // older fixtures omit them
  expect(updated.run.steps[0]!.childRunIds).toBeUndefined();
  expect(WorkflowEdit.parse({ op: "add", step: { title: "T", kind: "workflow", role: null, prompt: "", needs: [], workflow: "fix-one" } })).toMatchObject({ step: { workflow: "fix-one" } });
  expect(WorkflowEdit.parse({ op: "add", step: { title: "T", kind: "agent", role: "x", prompt: "p", needs: [] } })).toMatchObject({ step: { title: "T" } }); // workflow absent is null
  // The agent events carry no workflow fields: they are optional when parsing.
  expect(Event.parse(read("event.agent_created.json"))).toMatchObject({ event: "agent.created" });
});

test("only master and leader have the workflow tools", () => {
  const roles = loadRoles(null, { global: "/nonexistent" });
  for (const role of roles.values()) {
    const has = ["workflow_list", "workflow_read", "workflow_create", "workflow_update", "workflow_run", "workflow_status"].map((t) => (role.metalTools as string[]).includes(t));
    expect(has, role.name).toEqual(Array(6).fill(["master", "leader"].includes(role.name)));
  }
});

test("developer commits what belongs to the change, tester commits nothing, both leave caches alone", () => {
  const roles = loadRoles(null, { global: "/nonexistent" });
  for (const name of ["developer", "tester"]) {
    const prompt = roles.get(name)!.prompt;
    expect(prompt, name).toContain("`__pycache__` alone: Metal ignores them. Do not use `rm` for them.");
    expect(prompt, name).not.toContain("`git status --short` must show nothing");
  }
  expect(roles.get("developer")!.prompt).toContain("commit everything that belongs to the change");
  expect(roles.get("tester")!.prompt).toContain("Commit nothing.");
});

describe("default roles for notes, tasks and worktrees", () => {
  const roles = loadRoles(null, { global: "/nonexistent" });
  test("every role can read, write and search notes and list and update tasks", () => {
    for (const role of roles.values()) {
      for (const t of ["memory_read", "memory_write", "memory_search", "task_list", "task_update"]) if (!(role.name === "designer" && t === "task_update")) expect(role.metalTools as string[], `${role.name} ${t}`).toContain(t);
      expect(role.metalTools.includes("task_create" as never), role.name).toBe(["master", "leader", "planner"].includes(role.name));
    }
  });
  test("every role has the three artifact tools", () => {
    for (const role of roles.values()) for (const t of ["artifact_put", "artifact_get", "artifact_list"]) expect(role.metalTools as string[], `${role.name} ${t}`).toContain(t);
    for (const name of ["planner", "explorer"]) expect(roles.get(name)!.prompt, name).toContain("artifact_put");
  });
  test("developer and general purpose work in a worktree and developer may use the git commands it needs; the others do not", () => {
    const dev = roles.get("developer")!;
    expect(dev.isolation).toBe("worktree");
    for (const rule of ["Bash(git add *)", "Bash(git commit *)", "Bash(git status *)", "Bash(git diff *)", "Bash(git log *)"]) expect(dev.allowedTools).toContain(rule);
    for (const r of roles.values()) if (r.name !== "developer" && r.name !== "general-purpose") expect(r.isolation, r.name).not.toBe("worktree");
    expect(roles.get("leader")!.prompt).toContain("in_worktree_of");
  });
});
