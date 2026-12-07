import { describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { WorkflowRun, WorkflowStepStatus } from "../src/protocol";
import { ancestors, cutWithNote, decide, failureNote, findCycle, interruptRun, loadWorkflows, parseWorkflow, resultSources, runReport, stepMessage, wireResult, type StepView } from "../src/workflow";

const ROLES = new Set(["explorer", "developer", "tester"]);

const GOOD = `
description: Explore, approve, build, test.   # a comment
steps:
  - id: explore
    title: Explore
    role: explorer
    prompt: Map the code that the task touches.
    needs: []
  - id: approve
    gate: approval
    needs: [explore]
  - id: build
    role: developer
    prompt: Implement the task and commit it.
    needs: [approve]
  - id: test
    role: tester
    prompt: Run the tests on the Developer's change.
    needs: [build]
    in_worktree_of: build
`;

const parse = (text: string) => parseWorkflow(text, ROLES);
const error = (text: string) => {
  const r = parse(text);
  if (r.ok) throw new Error("expected an error");
  return r.error;
};
/** A one-step-at-a-time builder: each line is "id[:role|gate]<needs,...>". */
const wf = (steps: string[]) => `steps:\n${steps.join("\n")}\n`;

describe("parseWorkflow", () => {
  test("a good file: defaults filled in, gate without role", () => {
    const r = parse(GOOD);
    if (!r.ok) throw new Error(r.error);
    expect(r.description).toBe("Explore, approve, build, test.");
    expect(r.steps.map((s) => [s.id, s.title, s.kind, s.role, s.needs, s.inWorktreeOf])).toEqual([
      ["explore", "Explore", "agent", "explorer", [], null],
      ["approve", "approve", "gate", null, ["explore"], null],
      ["build", "build", "agent", "developer", ["approve"], null],
      ["test", "test", "agent", "tester", ["build"], "build"],
    ]);
    expect(r.steps[1]!.prompt).toBe("");
  });

  test("each problem is one line that says where it is", () => {
    expect(error("a: [")).toMatch(/^not valid YAML: /);
    expect(error("- a\n- b")).toContain("mapping");
    expect(error("")).toContain("mapping");
    expect(error("steps: []")).toBe("steps: needs 1 to 50 steps, found 0");
    expect(error("description: 1\nsteps: [{id: a, role: explorer, prompt: p}]")).toBe("description: must be text");
    expect(error("steps: 3")).toBe("steps: must be a list of steps");
    expect(error("extra: 1\nsteps: []")).toContain('unknown key "extra"');
    expect(error(wf(["  - id: a", "    role: explorer", "    prompt: p", "    colour: red"]))).toBe('steps[0]: unknown key "colour" (allowed: id, title, role, prompt, needs, gate, in_worktree_of)');
    expect(error(wf(["  - just text"]))).toContain("steps[0]: must be a mapping");
    expect(error(wf(["  - id: a b", "    role: explorer", "    prompt: p"]))).toBe("steps[0].id: needs letters, digits, - and _ only");
    expect(error(wf(["  - role: explorer", "    prompt: p"]))).toBe("steps[0].id: needs letters, digits, - and _ only");
    expect(error(wf(["  - id: a", "    role: explorer", "    prompt: p", "  - id: a", "    role: explorer", "    prompt: p"]))).toBe('steps[1].id: "a" is used twice');
    expect(error(wf(["  - id: a", "    prompt: p"]))).toBe("steps[0].role: an agent step needs a role (or gate: approval)");
    expect(error(wf(["  - id: a", "    role: wizard", "    prompt: p"]))).toBe('steps[0].role: there is no role "wizard"');
    expect(error(wf(["  - id: a", "    role: explorer"]))).toBe("steps[0].prompt: an agent step needs a prompt");
    expect(error(wf(["  - id: a", "    role: explorer", "    prompt: '  '"]))).toBe("steps[0].prompt: an agent step needs a prompt");
    expect(error(wf(["  - id: a", "    gate: approval", "    role: explorer"]))).toBe("steps[0].role: a gate has no role");
    expect(error(wf(["  - id: a", "    gate: yes-please"]))).toBe('steps[0].gate: only "approval" is known');
    expect(error(wf(["  - id: a", "    gate: approval", "    in_worktree_of: b"]))).toBe("steps[0].in_worktree_of: a gate has no agent");
    expect(error(wf(["  - id: a", "    role: explorer", "    prompt: p", "    needs: a"]))).toBe("steps[0].needs: must be a list of step ids");
  });

  test("needs: unknown, itself, cycles", () => {
    const step = (id: string, needs: string) => [`  - id: ${id}`, "    role: explorer", "    prompt: p", `    needs: [${needs}]`];
    expect(error(wf([...step("a", ""), ...step("b", "serch")]))).toBe('steps[1].needs: no step named "serch"');
    expect(error(wf(step("a", "a")))).toBe('steps[0].needs: "a" cannot need itself');
    expect(error(wf([...step("a", "c"), ...step("b", "a"), ...step("c", "b")]))).toBe("steps: a -> c -> b -> a need each other in a circle");
    expect(parse(wf([...step("a", ""), ...step("b", "a"), ...step("c", "a, b")])).ok).toBe(true);
  });

  test("in_worktree_of names an agent step this step depends on, directly or not", () => {
    const base = [
      "  - id: build",
      "    role: developer",
      "    prompt: p",
      "  - id: gate1",
      "    gate: approval",
      "    needs: [build]",
      "  - id: mid",
      "    role: explorer",
      "    prompt: p",
      "    needs: [gate1]",
    ];
    const test = (extra: string[]) => wf([...base, "  - id: test", "    role: tester", "    prompt: p", ...extra]);
    expect(parse(test(["    needs: [mid]", "    in_worktree_of: build"])).ok).toBe(true);
    expect(error(test(["    needs: [mid]", "    in_worktree_of: nope"]))).toBe('steps[3].in_worktree_of: no step named "nope"');
    expect(error(test(["    needs: [mid]", "    in_worktree_of: gate1"]))).toBe('steps[3].in_worktree_of: "gate1" is a gate, not an agent step');
    expect(error(test(["    in_worktree_of: build"]))).toBe('steps[3].in_worktree_of: "test" does not depend on "build" (add it to needs)');
  });

  test("at most 50 steps", () => {
    const many = (n: number) => wf(Array.from({ length: n }, (_, i) => `  - {id: s${i}, role: explorer, prompt: p}`));
    expect(parse(many(50)).ok).toBe(true);
    expect(error(many(51))).toBe("steps: needs 1 to 50 steps, found 51");
  });

  test("helpers", () => {
    const steps = [
      { id: "a", needs: [] as string[] },
      { id: "b", needs: ["a"] },
      { id: "c", needs: ["b"] },
    ];
    expect(ancestors(steps, "c")).toEqual(new Set(["a", "b"]));
    expect(findCycle(steps)).toBeNull();
    expect(findCycle([{ id: "a", needs: ["b"] }, { id: "b", needs: ["a"] }])).toEqual(["a", "b", "a"]);
  });
});

describe("loadWorkflows", () => {
  const dirs = () => {
    const base = mkdtempSync(join(tmpdir(), "metal-wf-"));
    const global = join(base, "global");
    const project = join(base, "project");
    mkdirSync(global);
    mkdirSync(join(project, ".metal", "workflows"), { recursive: true });
    return { global, project, pfile: (n: string, t: string) => writeFileSync(join(project, ".metal", "workflows", n), t), gfile: (n: string, t: string) => writeFileSync(join(global, n), t) };
  };

  test("a project file replaces the global one of the same name; sorted by name; invalid files are listed", () => {
    const d = dirs();
    d.gfile("zeta.yaml", GOOD);
    d.gfile("shared.yaml", "description: from global\n" + wf(["  - {id: a, role: explorer, prompt: p}"]));
    d.pfile("shared.yaml", "description: from project\n" + wf(["  - {id: a, role: explorer, prompt: p}", "  - {id: b, role: tester, prompt: p, needs: [a]}"]));
    d.gfile("research-report.yaml", wf(["  - {id: a, role: explorer, prompt: p}", "  - {id: b, role: explorer, prompt: p, needs: [serch]}"]));
    d.pfile("bad name.yaml", GOOD);
    d.pfile("notes.txt", "ignored");
    d.pfile("alpha.yaml", "steps: [");
    const list = loadWorkflows(d.global, d.project, ROLES);
    expect(list.map((w) => [w.name, w.source, w.steps.length, w.error === null])).toEqual([
      ["alpha", "project", 0, false],
      ["bad name", "project", 0, false],
      ["research-report", "global", 0, false],
      ["shared", "project", 2, true],
      ["zeta", "global", 4, true],
    ]);
    expect(list.find((w) => w.name === "shared")!.description).toBe("from project");
    expect(list.find((w) => w.name === "research-report")!.error).toBe('steps[1].needs: no step named "serch"');
    expect(list.find((w) => w.name === "bad name")!.error).toContain("file name");
  });

  test("an invalid project file hides a valid global one of the same name; a missing folder is no error", () => {
    const d = dirs();
    d.gfile("x.yaml", GOOD);
    d.pfile("x.yaml", "steps: []");
    expect(loadWorkflows(d.global, d.project, ROLES)).toMatchObject([{ name: "x", source: "project", steps: [], error: expect.any(String) }]);
    expect(loadWorkflows(join(d.global, "nope"), null, ROLES)).toEqual([]);
  });
});

describe("decide", () => {
  const s = (id: string, status: WorkflowStepStatus, needs: string[] = [], kind: "agent" | "gate" = "agent"): StepView => ({ id, kind, needs, status });

  test("the first steps start; independent ones start together", () => {
    expect(decide([s("a", "pending"), s("b", "pending"), s("c", "pending", ["a", "b"])])).toEqual({ skip: [], start: ["a", "b"], openGates: [], over: null });
  });

  test("a step starts only when every need is done", () => {
    expect(decide([s("a", "done"), s("b", "running"), s("c", "pending", ["a", "b"])])).toEqual({ skip: [], start: [], openGates: [], over: null });
    expect(decide([s("a", "done"), s("b", "done"), s("c", "pending", ["a", "b"])]).start).toEqual(["c"]);
  });

  test("a gate opens when its needs are done and keeps the run open", () => {
    expect(decide([s("a", "done"), s("g", "pending", ["a"], "gate"), s("b", "pending", ["g"])])).toEqual({ skip: [], start: [], openGates: ["g"], over: null });
    expect(decide([s("a", "done"), s("g", "gate", ["a"], "gate"), s("b", "pending", ["g"])])).toEqual({ skip: [], start: [], openGates: [], over: null });
  });

  test("dependants of a failed, skipped or stopped step are skipped, down the chain; other branches go on", () => {
    const d = decide([s("a", "done"), s("g", "failed", ["a"], "gate"), s("b", "pending", ["g"]), s("c", "pending", ["b"]), s("side", "pending", ["a"])]);
    expect(d).toEqual({ skip: ["b", "c"], start: ["side"], openGates: [], over: null });
    expect(decide([s("a", "stopped"), s("b", "pending", ["a"])]).skip).toEqual(["b"]);
    expect(decide([s("a", "skipped"), s("b", "pending", ["a"])]).skip).toEqual(["b"]);
  });

  test("the run is over when every step is final: done only if all are done", () => {
    expect(decide([s("a", "done"), s("b", "done", ["a"])]).over).toBe("done");
    expect(decide([s("a", "done"), s("b", "failed", ["a"]), s("c", "pending", ["b"])])).toEqual({ skip: ["c"], start: [], openGates: [], over: "failed" });
    expect(decide([s("a", "done"), s("b", "failed", ["a"]), s("c", "running", ["a"])]).over).toBeNull();
    expect(decide([s("a", "done"), s("g", "failed", ["a"], "gate")]).over).toBe("failed");
  });

  test("failureNote names the steps that failed or were rejected", () => {
    expect(
      failureNote([
        { title: "Build", kind: "agent", status: "failed" },
        { title: "Approve", kind: "gate", status: "failed" },
        { title: "Test", kind: "agent", status: "skipped" },
      ]),
    ).toBe("Build failed; Approve was rejected");
  });
});

describe("texts", () => {
  test("stepMessage: prompt, input, results, each cut to 8000 characters with a note", () => {
    expect(stepMessage("Do it.", "", [])).toBe("Do it.");
    expect(stepMessage("Do it.", "  the goal ", [])).toBe("Do it.\n\n## Input for this run\nthe goal");
    const m = stepMessage("Do it.", "goal", [
      { title: "Explore", result: "found it" },
      { title: "Plan", result: "x".repeat(8100) },
    ]);
    expect(m).toContain("## Results of the steps before this one\n### Explore\nfound it\n\n### Plan\n");
    expect(m).toContain(`${"x".repeat(8000)}\n[cut: 8100 characters, the first 8000 are shown]`);
    expect(m).not.toContain("x".repeat(8001));
  });

  test("cutWithNote and wireResult", () => {
    expect(cutWithNote("abc", 3)).toBe("abc");
    expect(wireResult("a".repeat(2000))).toHaveLength(2000);
    expect(wireResult("a".repeat(2001))).toHaveLength(2000);
  });

  test("resultSources: needed agent steps, looking through gates, in file order", () => {
    const steps = [
      { id: "explore", kind: "agent" as const, needs: [] as string[] },
      { id: "plan", kind: "agent" as const, needs: [] },
      { id: "approve", kind: "gate" as const, needs: ["plan", "explore"] },
      { id: "build", kind: "agent" as const, needs: ["approve"] },
      { id: "test", kind: "agent" as const, needs: ["build"] },
    ];
    expect(resultSources(steps, "build")).toEqual(["explore", "plan"]);
    expect(resultSources(steps, "test")).toEqual(["build"]);
    expect(resultSources(steps, "explore")).toEqual([]);
  });

  const run = (over: Partial<WorkflowRun> = {}): WorkflowRun => ({
    id: "w1",
    number: 1,
    name: "wf",
    status: "failed",
    input: "",
    startedBy: { agentId: null, name: "You" },
    parentAgentId: "a1",
    startedAt: "t",
    endedAt: "t",
    note: "Test failed",
    steps: [
      { id: "a", title: "Explore", kind: "agent", role: "explorer", prompt: "p", needs: [], inWorktreeOf: null, status: "done", agentIds: ["a2"], startedAt: "t", endedAt: "t", result: "short", note: null },
      { id: "b", title: "Test", kind: "agent", role: "tester", prompt: "p", needs: ["a"], inWorktreeOf: null, status: "failed", agentIds: ["a3"], startedAt: "t", endedAt: "t", result: null, note: "Tester #1 failed: ended: error_max_turns" },
    ],
    changes: [],
    ...over,
  });

  test("runReport: status, results of done agent steps, notes of the others", () => {
    const text = runReport(run(), new Map([["a", "full ".repeat(3000)]]));
    expect(text).toContain("Workflow wf, run w1: failed (Test failed).");
    expect(text).toContain("## Explore\nfull full");
    expect(text).toContain("[cut: 15000 characters, the first 8000 are shown]");
    expect(text).toContain("- Test (failed): Tester #1 failed: ended: error_max_turns");
  });

  test("interruptRun stops a running run and its unfinished steps", () => {
    const r = run({ status: "running", note: null, endedAt: null });
    r.steps[1]!.status = "running";
    r.steps.push({ ...r.steps[1]!, id: "c", status: "pending", startedAt: null, note: null });
    const out = interruptRun(r, "now");
    expect(out).toMatchObject({ status: "stopped", note: "Interrupted: Metal was closed", endedAt: "now" });
    expect(out.steps.map((s) => s.status)).toEqual(["done", "stopped", "stopped"]);
    expect(out.steps[2]).toMatchObject({ endedAt: null });
    expect(out.changes.at(-1)).toEqual({ time: "now", text: "Interrupted: Metal was closed" });
  });
});
