import { describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { WorkflowEditStep, WorkflowRun, WorkflowRunStep, WorkflowStepStatus } from "../src/protocol";
import {
  agentsToPause,
  agentsToResume,
  ancestors,
  applyEdit,
  clearEndedPauses,
  pauseScope,
  stepPauseError,
  checkSteps,
  checkLibrary,
  childRunInput,
  childWorkflow,
  leafResults,
  runsText,
  MAX_RUN_DEPTH,
  slugId,
  checkItems,
  checkWorkflowName,
  cutWithNote,
  decide,
  failureNote,
  findCycle,
  interruptRun,
  stopInterruptedRun,
  itemCount,
  itemsOutcome,
  itemsProgress,
  itemsResult,
  itemsSection,
  loadWorkflows,
  nextReview,
  reviewOf,
  staleReviews,
  textHash,
  workflowFormat,
  workflowListText,
  type ReviewRow,
  MAX_ITEM_CHARS,
  MAX_ITEMS,
  newItems,
  parseWorkflow,
  resultSources,
  runReport,
  runStatusText,
  stepMessage,
  stopItems,
  wireResult,
  type StepView,
} from "../src/workflow";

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
    expect(error(wf(["  - id: a", "    role: explorer", "    prompt: p", "    colour: red"]))).toBe('steps[0]: unknown key "colour" (allowed: id, title, role, prompt, needs, gate, in_worktree_of, for_each, workflow)');
    expect(error(wf(["  - just text"]))).toContain("steps[0]: must be a mapping");
    expect(error(wf(["  - id: a b", "    role: explorer", "    prompt: p"]))).toBe("steps[0].id: needs letters, digits, - and _ only");
    expect(error(wf(["  - role: explorer", "    prompt: p"]))).toBe("steps[0].id: needs letters, digits, - and _ only");
    expect(error(wf(["  - id: a", "    role: explorer", "    prompt: p", "  - id: a", "    role: explorer", "    prompt: p"]))).toBe('steps[1].id: "a" is used twice');
    expect(error(wf(["  - id: a", "    prompt: p"]))).toBe("steps[0].role: an agent step needs a role (or gate: approval, or workflow)");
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

  test("interruptRun marks a running run interrupted and leaves its steps as they are", () => {
    const r = run({ status: "running", note: null, endedAt: null });
    r.steps[1]!.status = "running";
    r.steps[1]!.paused = true;
    r.steps.push({ ...r.steps[1]!, id: "c", status: "pending", startedAt: null, note: null, paused: false });
    r.paused = true;
    const out = interruptRun(r, "now");
    expect(out).toMatchObject({ status: "interrupted", note: null, endedAt: null, paused: true });
    expect(out.steps).toEqual(r.steps);
    expect(out.changes.at(-1)).toEqual({ time: "now", text: "Interrupted when the app closed" });
  });

  test("stopInterruptedRun stops a run and its unfinished steps", () => {
    const r = run({ status: "interrupted", note: null, endedAt: null });
    r.steps[1]!.status = "running";
    r.steps.push({ ...r.steps[1]!, id: "c", status: "pending", startedAt: null, note: null });
    const out = stopInterruptedRun(r, "now", "Stopped by you");
    expect(out).toMatchObject({ status: "stopped", note: "Stopped by you", endedAt: "now" });
    expect(out.steps.map((s) => s.status)).toEqual(["done", "stopped", "stopped"]);
    expect(out.steps[2]).toMatchObject({ endedAt: null });
    expect(out.changes.at(-1)).toEqual({ time: "now", text: "Stopped by you" });
  });
});

describe("for_each", () => {
  const FE = (extra: string) => `steps:
  - {id: find, role: explorer, prompt: list the files}
  - {id: fix, role: developer, prompt: fix one file, for_each: find${extra}}
`;

  test("a for_each step gets the named step as its first need, once", () => {
    const r = parse(FE(""));
    if (!r.ok) throw new Error(r.error);
    expect(r.steps.map((s) => [s.id, s.forEach, s.needs])).toEqual([
      ["find", null, []],
      ["fix", "find", ["find"]],
    ]);
    const listed = parse(`steps:\n  - {id: a, role: explorer, prompt: p}\n  - {id: find, role: explorer, prompt: p}\n  - {id: fix, role: developer, prompt: p, for_each: find, needs: [a, find]}\n`);
    if (!listed.ok) throw new Error(listed.error);
    expect(listed.steps[2]!.needs).toEqual(["a", "find"]);
    const added = parse(`steps:\n  - {id: a, role: explorer, prompt: p}\n  - {id: find, role: explorer, prompt: p}\n  - {id: fix, role: developer, prompt: p, for_each: find, needs: [a]}\n`);
    if (!added.ok) throw new Error(added.error);
    expect(added.steps[2]!.needs).toEqual(["find", "a"]);
  });

  test("each problem is one line that says where it is", () => {
    expect(error(`steps:\n  - {id: g, gate: approval, for_each: g}\n`)).toBe("steps[0].for_each: a gate cannot run once per item");
    expect(error(`steps:\n  - {id: a, role: explorer, prompt: p, for_each: ghost}\n`)).toBe('steps[0].for_each: no step named "ghost"');
    expect(error(`steps:\n  - {id: a, role: explorer, prompt: p, for_each: a}\n`)).toBe('steps[0].for_each: "a" cannot name itself');
    expect(error(`steps:\n  - {id: g, gate: approval}\n  - {id: a, role: explorer, prompt: p, for_each: g}\n`)).toBe('steps[1].for_each: "g" is a gate, not an agent step');
    expect(error(`steps:\n  - {id: a, role: explorer, prompt: p}\n  - {id: b, role: explorer, prompt: p, for_each: a}\n  - {id: c, role: explorer, prompt: p, for_each: b}\n`)).toBe('steps[2].for_each: "b" has for_each itself, so it reports no items');
    expect(error(`steps:\n  - {id: a, role: explorer, prompt: p}\n  - {id: b, role: explorer, prompt: p, for_each: a, in_worktree_of: a}\n`)).toBe("steps[1].for_each: a for_each step cannot use in_worktree_of");
    expect(error(`steps:\n  - {id: a, role: explorer, prompt: p}\n  - {id: b, role: developer, prompt: p, for_each: a}\n  - {id: c, role: tester, prompt: p, needs: [b], in_worktree_of: b}\n`)).toBe(
      'steps[2].in_worktree_of: "b" is a for_each step, which has one agent per item',
    );
    expect(error(`steps:\n  - {id: a, role: explorer, prompt: p, for_each: 5}\n`)).toBe('steps[0].for_each: no step named "5"');
    expect(error(`steps:\n  - {id: a, role: explorer, prompt: p, for_each: [x]}\n`)).toBe("steps[0].for_each: must be a step id");
  });

  test("the cycle check runs after the automatic need", () => {
    expect(error(`steps:\n  - {id: a, role: explorer, prompt: p, needs: [b]}\n  - {id: b, role: developer, prompt: p, for_each: a}\n`)).toBe("steps: a -> b -> a need each other in a circle");
  });

  test("checkItems: trims, allows none, refuses too many, empty, long and repeated items", () => {
    expect(checkItems(["  a.py ", "b.py"])).toEqual({ ok: true, items: ["a.py", "b.py"] });
    expect(checkItems([])).toEqual({ ok: true, items: [] });
    expect(checkItems(Array.from({ length: MAX_ITEMS }, (_, i) => `f${i}`)).ok).toBe(true);
    expect(checkItems(Array.from({ length: MAX_ITEMS + 1 }, (_, i) => `f${i}`))).toEqual({ ok: false, error: "21 items is too many: group them into at most 20." });
    expect(checkItems(["a", "  "])).toEqual({ ok: false, error: "Item 2 is empty: give each item a short text." });
    expect(checkItems(["x".repeat(MAX_ITEM_CHARS)]).ok).toBe(true);
    expect(checkItems(["a", "x".repeat(MAX_ITEM_CHARS + 1)])).toEqual({ ok: false, error: "Item 2 has 501 characters: shorten it to at most 500." });
    expect(checkItems(["a", "b", " a"])).toEqual({ ok: false, error: "Items 1 and 3 are the same: list each item once." });
  });

  test("messages: the item section sits after the prompt, the report instruction ends a source's message", () => {
    expect(stepMessage("Fix it.", "the input", [{ title: "Find", result: "r" }], { item: { index: 2, total: 3, text: "src/b.py" } })).toBe(
      "Fix it.\n\n## Item 2 of 3\nsrc/b.py\n\n## Input for this run\nthe input\n\n## Results of the steps before this one\n### Find\nr",
    );
    const source = stepMessage("List.", "", [], { reportFor: ["Fix one file", "Check"] });
    expect(source).toBe(`List.\n\n${itemsSection(["Fix one file", "Check"])}`);
    expect(source).toContain("## Items to report\nBefore you finish, call report_items with one short string per item");
    expect(source).toContain("(Fix one file, Check)");
    expect(source).toContain("An empty list means there is nothing to do.");
    expect(stepMessage("Plain.", "", [])).toBe("Plain.");
  });

  const items = (...status: string[]) => newItems(status.map((_, i) => `file${i + 1}`)).map((it, i) => ({ ...it, status: status[i] as any }));

  test("newItems, itemCount", () => {
    expect(newItems(["a", "b"])).toEqual([
      { index: 1, text: "a", status: "pending", agentId: null, runId: null, result: null, note: null },
      { index: 2, text: "b", status: "pending", agentId: null, runId: null, result: null, note: null },
    ]);
    expect(itemCount(1)).toBe("1 item");
    expect(itemCount(0)).toBe("0 items");
    expect(itemCount(3)).toBe("3 items");
  });

  test("itemsOutcome: done, failed, or did not finish when one was stopped", () => {
    expect(itemsOutcome(items("done", "done"))).toEqual({ status: "done", note: null });
    expect(itemsOutcome(items("done", "failed", "failed"))).toEqual({ status: "failed", note: "2 of 3 items failed" });
    expect(itemsOutcome(items("done", "failed", "stopped"))).toEqual({ status: "failed", note: "2 of 3 items did not finish" });
    expect(itemsOutcome(items("stopped"))).toEqual({ status: "failed", note: "1 of 1 items did not finish" });
  });

  test("itemsResult joins the done items, in order, by blank lines", () => {
    const list = items("done", "failed", "done");
    expect(itemsResult(list, new Map([[1, "one"], [2, "two"], [3, "three"]]))).toBe("### Item 1: file1\none\n\n### Item 3: file3\nthree");
    expect(itemsResult(items("failed"), new Map())).toBe("");
  });

  test("itemsProgress, and K of N items done in the status text and the report", () => {
    expect(itemsProgress({ items: null })).toBe("");
    expect(itemsProgress({})).toBe("");
    expect(itemsProgress({ items: items("done", "running", "failed") })).toBe("1 of 3 items done");
    const base = { kind: "agent" as const, role: "developer", prompt: "p", needs: [] as string[], inWorktreeOf: null, forEach: null as string | null, agentIds: [] as string[], startedAt: "t" as string | null, endedAt: "t" as string | null };
    const run: WorkflowRun = {
      id: "w1",
      number: 1,
      name: "wf",
      status: "failed",
      input: "",
      startedBy: { agentId: null, name: "You" },
      parentAgentId: "a1",
      startedAt: "t",
      endedAt: "t",
      note: "Fix failed",
      steps: [
        { ...base, id: "fix", title: "Fix", forEach: "find", items: items("done", "failed"), status: "failed", result: "### Item 1: file1\nok", note: "1 of 2 items failed" },
        { ...base, id: "ok", title: "Okay", forEach: "find", items: items("done"), status: "done", result: "x", note: null },
        { ...base, id: "plain", title: "Plain", items: null, status: "done", result: "y", note: null },
      ],
      changes: [],
    };
    const status = runStatusText(run, new Map());
    expect(status).toContain("- Fix (fix, developer): failed, 1 of 2 items done - 1 of 2 items failed");
    expect(status).toContain("- Okay (ok, developer): done, 1 of 1 items done\n");
    expect(status).toContain("- Plain (plain, developer): done\n");
    const report = runReport(run, new Map());
    expect(report).toContain("## Okay (1 of 1 items done)\nx");
    expect(report).toContain("## Plain\ny");
    expect(report).toContain("- Fix (failed, 1 of 2 items done): 1 of 2 items failed");
  });

  test("stopItems and stopInterruptedRun stop the items that are not closed", () => {
    expect(stopItems(items("done", "running", "pending", "failed")).map((i) => i.status)).toEqual(["done", "stopped", "stopped", "failed"]);
    const step = { id: "fix", title: "Fix", kind: "agent" as const, role: "developer", prompt: "p", needs: [] as string[], inWorktreeOf: null, forEach: "find" as string | null, agentIds: [] as string[], startedAt: "t" as string | null, endedAt: null, result: null, note: null };
    const out = stopInterruptedRun(
      {
        id: "w1",
        number: 1,
        name: "wf",
        status: "running",
        input: "",
        startedBy: { agentId: null, name: "You" },
        parentAgentId: "a1",
        startedAt: "t",
        endedAt: null,
        note: null,
        steps: [{ ...step, status: "running", items: items("done", "running", "pending") }, { ...step, id: "later", forEach: null, status: "pending", startedAt: null, items: null }],
        changes: [],
      },
      "now",
      "Stopped by you",
    );
    expect(out.steps[0]).toMatchObject({ status: "stopped", endedAt: "now" });
    expect(out.steps[0]!.items!.map((i) => i.status)).toEqual(["done", "stopped", "stopped"]);
    expect(out.steps[1]!.items).toBeNull();
  });
});

describe("agent-written workflows", () => {
  test("checkWorkflowName: lowercase letters, digits and -, 1 to 40, starting with a letter or digit", () => {
    for (const ok of ["a", "lint-sweep", "9-lives", "a".repeat(40)]) expect(checkWorkflowName(ok), ok).toBeNull();
    for (const bad of ["", "Lint", "-x", "a_b", "a b", "a.b", "../x", "a/b", "a".repeat(41)]) expect(checkWorkflowName(bad), bad).toContain("is not a good workflow name");
  });

  const row = (text: string, extra: Partial<ReviewRow> = {}): ReviewRow => ({ name: "w", hash: textHash(text), by: "Master", agentId: "a1", time: "t1", isNew: true, previous: null, ...extra });

  test("reviewOf: in review only while the file's hash equals the stored one", () => {
    expect(reviewOf(row("one"), "one")).toEqual({ by: "Master", agentId: "a1", time: "t1", isNew: true });
    expect(reviewOf(row("one"), "one edited")).toBeNull();
    expect(reviewOf(row("one"), null)).toBeNull();
    expect(reviewOf(undefined, "one")).toBeNull();
  });

  test("staleReviews names the rows whose file was changed or removed", () => {
    const files: Record<string, string> = { a: "text a", b: "changed by hand" };
    const rows = [row("text a", { name: "a" }), row("text b", { name: "b" }), row("text c", { name: "c" })];
    expect(staleReviews(rows, (n) => files[n] ?? null)).toEqual(["b", "c"]);
  });

  test("nextReview keeps the oldest previous text and the first isNew while in review", () => {
    const w = { name: "w", by: "Leader #1", agentId: "a2", time: "t2" };
    const first = nextReview(undefined, { ...w, text: "v2", current: "v1" });
    expect(first).toMatchObject({ isNew: false, previous: "v1", hash: textHash("v2"), by: "Leader #1" });
    const second = nextReview(first, { ...w, text: "v3", current: "v2", time: "t3" });
    expect(second).toMatchObject({ isNew: false, previous: "v1", hash: textHash("v3"), time: "t3" });
    const made = nextReview(undefined, { ...w, text: "v1", current: null });
    expect(made).toMatchObject({ isNew: true, previous: null });
    expect(nextReview(made, { ...w, text: "v2", current: "v1" })).toMatchObject({ isNew: true, previous: null });
  });

  test("loadWorkflows shows the review of a project file that matches, never of a global one", () => {
    const base = mkdtempSync(join(tmpdir(), "metal-wf-review-"));
    const globalDir = join(base, "global");
    const project = join(base, "project");
    mkdirSync(globalDir);
    mkdirSync(join(project, ".metal", "workflows"), { recursive: true });
    const text = "steps:\n  - {id: a, role: dev, prompt: p}\n";
    writeFileSync(join(globalDir, "g.yaml"), text);
    writeFileSync(join(project, ".metal", "workflows", "p.yaml"), text);
    writeFileSync(join(project, ".metal", "workflows", "edited.yaml"), `${text}# by hand\n`);
    const rows = new Map([
      ["g", row(text, { name: "g" })],
      ["p", row(text, { name: "p" })],
      ["edited", row(text, { name: "edited" })],
    ]);
    const list = loadWorkflows(globalDir, project, new Set(["dev"]), rows);
    expect(list.map((w) => [w.name, w.review?.by ?? null])).toEqual([["edited", null], ["g", null], ["p", "Master"]]);
    expect(loadWorkflows(globalDir, project, new Set(["dev"])).every((w) => w.review === null)).toBe(true);
  });

  test("workflow_list marks a workflow waiting for approval", () => {
    const step = { id: "a", title: "A", kind: "agent" as const, role: "dev", prompt: "p", needs: [], inWorktreeOf: null, forEach: null };
    const w = { name: "x", source: "project" as const, description: "Does x.", steps: [step], error: null };
    expect(workflowListText([w])).toBe("x (project): Does x.\n  Steps: A");
    expect(workflowListText([{ ...w, review: { by: "Master", agentId: "a1", time: "t", isNew: true } }])).toBe("x (project) (waiting for the user's approval): Does x.\n  Steps: A");
  });

  test("the example in the tool description is a valid workflow", () => {
    const text = workflowFormat(["explorer", "developer", "tester"]);
    expect(text).toContain("Roles that exist: explorer, developer, tester.");
    const example = text.slice(text.indexOf("description: Find, fix, check."));
    const parsed = parseWorkflow(example, new Set(["explorer", "developer", "tester"]));
    expect(parsed).toMatchObject({ ok: true });
    expect(parsed.ok && parsed.steps.map((s) => s.id)).toEqual(["find", "ok", "fix", "test"]);
  });
});

describe("editing the steps of a run", () => {
  const rs = (id: string, over: Partial<WorkflowRunStep> = {}): WorkflowRunStep => ({
    id,
    title: id[0]!.toUpperCase() + id.slice(1),
    kind: "agent",
    role: "developer",
    prompt: `do ${id}`,
    needs: [],
    inWorktreeOf: null,
    forEach: null,
    status: "pending",
    items: null,
    agentIds: [],
    startedAt: null,
    endedAt: null,
    result: null,
    note: null,
    ...over,
  });
  const form = (over: Partial<WorkflowEditStep> = {}): WorkflowEditStep => ({ id: null, title: "New", kind: "agent", role: "tester", prompt: "p", needs: [], inWorktreeOf: null, forEach: null, ...over });
  const ctx = { roles: ROLES, reported: new Set<string>() };
  const steps = [rs("a", { status: "done" }), rs("b", { needs: ["a"] }), rs("c", { needs: ["b"] })];
  const ok = (r: ReturnType<typeof applyEdit>) => {
    if (!r.ok) throw new Error(r.error);
    return r;
  };
  const bad = (r: ReturnType<typeof applyEdit>) => {
    if (r.ok) throw new Error("expected an error");
    return r.error;
  };

  test("slugId: lowercase, other characters as -, at most 30, step when empty, unique", () => {
    expect(slugId("Check the Docs!", new Set())).toBe("check-the-docs");
    expect(slugId("  ", new Set())).toBe("step");
    expect(slugId("Ünï", new Set())).toBe("n");
    expect(slugId("x".repeat(40), new Set())).toBe("x".repeat(30));
    expect(slugId("Docs", new Set(["docs"]))).toBe("docs-2");
    expect(slugId("Docs", new Set(["docs", "docs-2"]))).toBe("docs-3");
  });

  test("checkSteps is what parseWorkflow uses; by title it names steps by title", () => {
    const defs = [rs("a"), rs("b", { needs: ["a", "x"] })];
    expect(checkSteps(defs, ROLES, false)).toBe('steps[1].needs: no step named "x"');
    expect(checkSteps(defs, ROLES, true)).toBe('B: no step named "x"');
    expect(checkSteps([rs("a", { needs: ["b"] }), rs("b", { needs: ["a"] })], ROLES, true)).toBe("Steps need each other in a circle: A -> B -> A");
    expect(checkSteps([rs("a"), rs("b")], ROLES, true)).toBeNull();
  });

  test("add: at the end, status pending, same objects for the others, input untouched", () => {
    const before = JSON.stringify(steps);
    const r = ok(applyEdit(steps, { op: "add", step: form({ title: "Ship it", needs: ["c", "c"] }) }, ctx));
    expect(r).toMatchObject({ stepId: "ship-it", change: "You added step Ship it" });
    expect(r.steps.slice(0, 3)).toEqual(steps);
    expect(r.steps[0]).toBe(steps[0]!);
    expect(r.steps[3]).toMatchObject({ id: "ship-it", title: "Ship it", kind: "agent", role: "tester", needs: ["c"], status: "pending", agentIds: [], items: null, result: null });
    expect(JSON.stringify(steps)).toBe(before);
    expect(bad(applyEdit(steps, { op: "add", step: form({ id: "b" }) }, ctx))).toBe('The id "b" is already used by another step.');
    expect(ok(applyEdit(steps, { op: "add", step: form({ id: "mine" }) }, ctx)).stepId).toBe("mine");
    expect(bad(applyEdit(steps, { op: "add", step: form({ id: "no good" }) }, ctx))).toContain("needs letters, digits");
    expect(bad(applyEdit(steps, { op: "add", step: form({ title: " " }) }, ctx))).toBe("A step needs a title.");
    expect(bad(applyEdit(steps, { op: "add", step: form({ role: "wizard" }) }, ctx))).toBe('New: there is no role "wizard"');
    expect(bad(applyEdit(steps, { op: "add", step: form({ needs: ["zz"] }) }, ctx))).toBe('New: no step named "zz"');
    expect(bad(applyEdit(steps, { op: "add", step: form({ kind: "gate", role: "tester" }) }, ctx))).toBe("New: a gate has no role");
    expect(ok(applyEdit(steps, { op: "add", step: form({ kind: "gate", role: null, prompt: "" }) }, ctx)).steps[3]).toMatchObject({ kind: "gate", role: null });
  });

  test("add: at most 50 steps", () => {
    const many = Array.from({ length: 50 }, (_, i) => rs(`s${i}`));
    expect(bad(applyEdit(many, { op: "add", step: form() }, ctx))).toBe("A run has at most 50 steps.");
    expect(ok(applyEdit(many.slice(1), { op: "add", step: form() }, ctx)).steps).toHaveLength(50);
  });

  test("update: replaces the fields, keeps the id and the run state, refuses a started step or another kind", () => {
    const r = ok(applyEdit(steps, { op: "update", stepId: "b", step: form({ id: "zzz", title: "Bee", prompt: "new", needs: ["a"] }) }, ctx));
    expect(r).toMatchObject({ stepId: "b", change: "You changed step Bee" });
    expect(r.steps[1]).toMatchObject({ id: "b", title: "Bee", role: "tester", prompt: "new", status: "pending" });
    expect(r.steps[0]).toBe(steps[0]!);
    expect(r.steps[2]).toBe(steps[2]!);
    expect(bad(applyEdit(steps, { op: "update", stepId: "a", step: form() }, ctx))).toBe("A is already done.");
    expect(bad(applyEdit(steps, { op: "update", stepId: "b", step: form({ kind: "gate", role: null }) }, ctx))).toBe("B is an agent step; its kind cannot change.");
    expect(bad(applyEdit(steps, { op: "update", stepId: "b", step: form({ needs: ["c"] }) }, ctx))).toBe("Steps need each other in a circle: New -> C -> New");
    expect(bad(applyEdit(steps, { op: "update", stepId: "b", step: form({ needs: ["b"] }) }, ctx))).toBe("New: New cannot need itself");
    expect(bad(applyEdit(steps, { op: "update", stepId: "q", step: form() }, ctx))).toBe('This run has no step "q".');
  });

  test("for_each: the source joins the needs; it must be pending or have reported items", () => {
    const run = [rs("src", { status: "running" }), rs("later"), rs("fresh")];
    const each = (source: string) => applyEdit(run, { op: "add", step: form({ title: "Each", forEach: source }) }, ctx);
    expect(bad(each("src"))).toBe("Src has already started without being asked for items.");
    expect(ok(each("later")).steps[3]!.needs).toEqual(["later"]);
    const reported = applyEdit(run, { op: "add", step: form({ title: "Each", forEach: "src", needs: ["fresh"] }) }, { roles: ROLES, reported: new Set(["src"]) });
    expect(ok(reported).steps[3]!.needs).toEqual(["src", "fresh"]);
    expect(bad(applyEdit(run, { op: "add", step: form({ forEach: "src", inWorktreeOf: "src" }) }, { roles: ROLES, reported: new Set(["src"]) }))).toBe("New: a for_each step cannot use in_worktree_of");
    expect(bad(applyEdit(run, { op: "add", step: form({ forEach: "ghost" }) }, ctx))).toBe('New: no step named "ghost"');
  });

  test("reasons: a source that was skipped, failed or stopped says so; a step in another state says what happened", () => {
    const run = [rs("sk", { status: "skipped" }), rs("fa", { status: "failed" }), rs("st", { status: "stopped" }), rs("ru", { status: "running" }), rs("ga", { status: "gate", kind: "gate", role: null })];
    const each = (source: string) => bad(applyEdit(run, { op: "add", step: form({ title: "Each", forEach: source }) }, ctx));
    expect(each("sk")).toBe("Sk was skipped, so it reports no items.");
    expect(each("fa")).toBe("Fa failed without reporting items.");
    expect(each("st")).toBe("St was stopped without reporting items.");
    expect(each("ru")).toBe("Ru has already started without being asked for items.");
    const upd = (id: string) => bad(applyEdit(run, { op: "update", stepId: id, step: form() }, ctx));
    expect(upd("sk")).toBe("Sk was skipped.");
    expect(upd("fa")).toBe("Fa has failed.");
    expect(upd("st")).toBe("St was stopped.");
    expect(upd("ru")).toBe("Ru has already started.");
    expect(bad(applyEdit(run, { op: "update", stepId: "ga", step: form({ kind: "gate", role: null }) }, ctx))).toBe("Ga has already started.");
  });

  test("gate_before: the gate is before the step with the step's needs; the step needs the gate", () => {
    const r = ok(applyEdit(steps, { op: "gate_before", stepId: "c" }, ctx));
    expect(r).toMatchObject({ stepId: "approve-before-c", change: "You added an approval gate before C" });
    expect(r.steps.map((s) => s.id)).toEqual(["a", "b", "approve-before-c", "c"]);
    expect(r.steps[2]).toMatchObject({ title: "Approve before C", kind: "gate", role: null, prompt: "", needs: ["b"], status: "pending" });
    expect(r.steps[3]!.needs).toEqual(["approve-before-c"]);
    expect(bad(applyEdit(steps, { op: "gate_before", stepId: "a" }, ctx))).toBe("A is already done.");
    // A second gate gets another id; a for_each step keeps its source.
    const twice = ok(applyEdit(r.steps, { op: "gate_before", stepId: "c" }, ctx));
    expect(twice.stepId).toBe("approve-before-c-2");
    const each = [rs("src"), rs("each", { forEach: "src", needs: ["src"] })];
    const g = ok(applyEdit(each, { op: "gate_before", stepId: "each" }, ctx));
    expect(g.steps[2]!.needs).toEqual(["src", g.stepId]);
    expect(g.steps[1]!.needs).toEqual(["src"]);
  });

  test("remove: dependants get its needs; refused for a for_each source or a worktree owner", () => {
    const r = ok(applyEdit([...steps, rs("d", { needs: ["a", "b"] })], { op: "remove", stepId: "b" }, ctx));
    expect(r).toMatchObject({ stepId: "b", change: "You removed step B" });
    expect(r.steps.map((s) => [s.id, s.needs])).toEqual([["a", []], ["c", ["a"]], ["d", ["a"]]]);
    expect(bad(applyEdit(steps, { op: "remove", stepId: "a" }, ctx))).toBe("A is already done.");
    const each = [rs("src"), rs("each", { forEach: "src", needs: ["src"] })];
    expect(bad(applyEdit(each, { op: "remove", stepId: "src" }, ctx))).toBe("Each repeats over it");
    const tree = [rs("build"), rs("test", { needs: ["build"], inWorktreeOf: "build" })];
    expect(bad(applyEdit(tree, { op: "remove", stepId: "build" }, ctx))).toBe("Test works in its worktree");
    expect(ok(applyEdit(tree, { op: "remove", stepId: "test" }, ctx)).steps.map((s) => s.id)).toEqual(["build"]);
  });
});

describe("pause and resume", () => {
  const v = (id: string, status: WorkflowStepStatus, over: Partial<StepView> = {}): StepView => ({ id, kind: "agent", needs: [], status, ...over });

  test("decide: a paused step does not start even when its needs are done", () => {
    const steps = [v("a", "done"), v("b", "pending", { needs: ["a"], paused: true }), v("c", "pending", { needs: ["a"] })];
    expect(decide(steps)).toEqual({ skip: [], start: ["c"], openGates: [], over: null });
    expect(decide([v("a", "done"), v("b", "pending", { needs: ["a"], paused: true })])).toEqual({ skip: [], start: [], openGates: [], over: null }); // not over
    expect(decide([v("a", "done"), v("b", "pending", { needs: ["a"], paused: false })]).start).toEqual(["b"]);
  });

  test("decide: a paused run starts no step and opens no gate, but still skips what cannot run", () => {
    const steps = [v("a", "done"), v("g", "pending", { kind: "gate", needs: ["a"] }), v("b", "pending", { needs: ["a"] }), v("x", "failed"), v("y", "pending", { needs: ["x"] })];
    expect(decide(steps, { runPaused: true })).toEqual({ skip: ["y"], start: [], openGates: [], over: null });
    expect(decide(steps, { runPaused: false })).toEqual({ skip: ["y"], start: ["b"], openGates: ["g"], over: null });
    expect(decide([v("a", "done")], { runPaused: true }).over).toBe("done");
  });

  test("stepPauseError: only agent steps that have not finished can be paused", () => {
    const step = (kind: "agent" | "gate", status: WorkflowStepStatus) => stepPauseError({ title: "Build", kind, status });
    expect(step("agent", "pending")).toBeNull();
    expect(step("agent", "running")).toBeNull();
    expect(step("gate", "gate")).toBe("A gate already waits for you.");
    expect(step("gate", "pending")).toBe("A gate already waits for you.");
    for (const st of ["done", "failed", "skipped", "stopped"] as const) expect(step("agent", st)).toBe("Build has already finished.");
    expect(step("gate", "done")).toBe("Build has already finished.");
  });

  test("pauseScope: the running agent steps a pause or resume reaches", () => {
    const steps = [
      { id: "a", kind: "agent", status: "running", paused: false },
      { id: "b", kind: "agent", status: "running", paused: true },
      { id: "c", kind: "agent", status: "pending", paused: false },
      { id: "g", kind: "gate", status: "gate", paused: false },
      { id: "d", kind: "agent", status: "done", paused: false },
    ] as const;
    expect(pauseScope(steps, null, "pause")).toEqual(["a", "b"]);
    expect(pauseScope(steps, null, "resume")).toEqual(["a"]); // b is paused itself
    expect(pauseScope(steps, "b", "resume")).toEqual(["b"]);
    expect(pauseScope(steps, "b", "pause")).toEqual(["b"]);
    expect(pauseScope(steps, "c", "pause")).toEqual([]); // a pending step has no agents
    expect(pauseScope(steps, "d", "resume")).toEqual([]);
  });

  test("agentsToPause and agentsToResume pick agents by state, the ones not open yet first", () => {
    const agents = [
      { id: "1", status: "running" },
      { id: "2", status: "idle" },
      { id: "3", status: "queued" },
      { id: "4", status: "done" },
      { id: "5", status: "needs_approval" },
      { id: "6", status: "paused" },
      { id: "7", status: "starting" },
      { id: "8", status: "held" },
      { id: "9", status: "stopped" },
    ] as const;
    expect(agentsToPause(agents)).toEqual(["3", "8", "7", "1", "5"]);
    expect(agentsToResume(agents)).toEqual(["6"]);
  });

  const runWith = (steps: WorkflowRunStep[], over: Partial<WorkflowRun> = {}): WorkflowRun => ({
    id: "w1", number: 1, name: "wf", status: "running", input: "", startedBy: { agentId: null, name: "You" }, parentAgentId: "a1", startedAt: "t", endedAt: null, note: null, changes: [], paused: true, steps, ...over,
  });
  const base: Omit<WorkflowRunStep, "id" | "title" | "status"> = { kind: "agent", role: "explorer", prompt: "p", needs: [], inWorktreeOf: null, agentIds: [], startedAt: "t", endedAt: null, result: null, note: null };

  test("clearEndedPauses: a finished step and an ended run are not paused", () => {
    const r = runWith([{ ...base, id: "a", title: "A", status: "pending", paused: true }, { ...base, id: "b", title: "B", status: "done", paused: true }, { ...base, id: "c", title: "C", status: "stopped", paused: true }]);
    clearEndedPauses(r);
    expect(r.steps.map((s) => s.paused)).toEqual([true, false, false]);
    expect(r.paused).toBe(true);
    r.status = "stopped";
    clearEndedPauses(r);
    expect(r.paused).toBe(false);
  });

  test("runStatusText says paused for the run and a paused step", () => {
    const r = runWith([{ ...base, id: "a", title: "A", status: "running", paused: true }, { ...base, id: "b", title: "B", status: "pending" }]);
    expect(runStatusText(r, new Map())).toBe("Workflow wf, run w1: running, paused.\n- A (a, explorer): running, paused\n- B (b, explorer): pending");
  });

  test("stopInterruptedRun clears the paused flags", () => {
    const r = runWith([{ ...base, id: "a", title: "A", status: "running", paused: true }, { ...base, id: "b", title: "B", status: "done", paused: true }]);
    const out = stopInterruptedRun(r, "now", "Stopped by you");
    expect(out.paused).toBe(false);
    expect(out.steps.map((s) => [s.status, s.paused])).toEqual([["stopped", false], ["done", false]]);
  });
});

describe("sub-workflows", () => {
  const sub = (lines: string[]) => wf(lines);
  const WF = (id: string, extra = "") => `  - {id: ${id}, workflow: fix-one${extra}}`;

  test("a workflow step: kind workflow, no role, prompt optional, needs and for_each allowed", () => {
    const r = parse(wf(["  - {id: find, role: explorer, prompt: List the files.}", "  - {id: fix, title: Fix one, workflow: fix-one, needs: [find], for_each: find, prompt: Handle the file.}", "  - {id: after, workflow: fix-two, needs: [fix]}"]));
    if (!r.ok) throw new Error(r.error);
    expect(r.steps.map((s) => [s.id, s.kind, s.role, s.workflow, s.forEach ?? null, s.prompt])).toEqual([
      ["find", "agent", "explorer", null, null, "List the files."],
      ["fix", "workflow", null, "fix-one", "find", "Handle the file."],
      ["after", "workflow", null, "fix-two", null, ""],
    ]);
    expect(r.steps[1]!.needs).toEqual(["find"]);
  });

  test("gate, role and workflow exclude each other; no in_worktree_of on or to a workflow step", () => {
    expect(error(sub(["  - {id: a, workflow: x, role: explorer}"]))).toBe("steps[0].role: a step has either a role or a workflow");
    expect(error(sub(["  - {id: a, workflow: x, gate: approval}"]))).toBe("steps[0].workflow: a gate runs no workflow");
    expect(error(sub(["  - {id: a, role: explorer, prompt: p}", "  - {id: b, workflow: x, needs: [a], in_worktree_of: a}"]))).toBe("steps[1].in_worktree_of: a workflow step has no agent of its own");
    expect(error(sub(["  - {id: a, workflow: x}", "  - {id: b, role: explorer, prompt: p, needs: [a], in_worktree_of: a}"]))).toBe('steps[1].in_worktree_of: "a" is a workflow step, which has no agent of its own');
    expect(error(sub(["  - {id: a, workflow: x}", "  - {id: b, workflow: y, needs: [a], for_each: a}"]))).toBe('steps[1].for_each: "a" is a workflow step, which reports no items');
    expect(error(sub(["  - {id: a, workflow: 3x y}"]))).toContain("is not a workflow name");
    expect(error(sub(["  - {id: a, workflow: [x]}"]))).toBe("steps[0].workflow: must be a workflow name");
  });

  const lib = (files: Record<string, string>) => {
    const dir = mkdtempSync(join(tmpdir(), "metal-sub-"));
    for (const [name, text] of Object.entries(files)) writeFileSync(join(dir, `${name}.yaml`), text);
    return loadWorkflows(dir, null, ROLES);
  };
  const agent = (id = "a") => `  - {id: ${id}, role: explorer, prompt: p}`;

  test("the library pass: missing, invalid and circular names", () => {
    const list = lib({
      good: wf([agent()]),
      uses: wf([agent(), "  - {id: b, workflow: good, needs: [a]}"]),
      missing: wf([agent(), "  - {id: b, workflow: nope, needs: [a]}"]),
      broken: "steps: 3",
      "uses-broken": wf(["  - {id: a, workflow: broken}"]),
      "uses-missing": wf(["  - {id: a, workflow: missing}"]),
    });
    const by = Object.fromEntries(list.map((w) => [w.name, w]));
    expect(by.uses!.error).toBeNull();
    expect(by.uses!.steps).toHaveLength(2);
    expect(by.missing!.error).toBe('steps[1].workflow: no workflow named "nope"');
    expect(by.missing!.steps).toEqual([]);
    expect(by["uses-broken"]!.error).toBe('steps[0].workflow: workflow "broken" is not valid');
    expect(by["uses-missing"]!.error).toBe('steps[0].workflow: workflow "missing" is not valid'); // it follows the one before it
  });

  test("the library pass: a workflow that would run itself, directly or through others", () => {
    const list = lib({
      "fix-all": wf([agent(), "  - {id: b, workflow: fix-one, needs: [a]}"]),
      "fix-one": wf([agent(), "  - {id: b, workflow: fix-all, needs: [a]}"]),
      self: wf(["  - {id: a, workflow: self}"]),
      "uses-loop": wf(["  - {id: a, workflow: fix-all}"]),
      plain: wf([agent()]),
    });
    const by = Object.fromEntries(list.map((w) => [w.name, w.error]));
    expect(by["fix-all"]).toBe("steps[1].workflow: fix-all would run itself (fix-all > fix-one > fix-all)");
    expect(by["fix-one"]).toBe("steps[1].workflow: fix-one would run itself (fix-one > fix-all > fix-one)");
    expect(by.self).toBe("steps[0].workflow: self would run itself (self > self)");
    expect(by["uses-loop"]).toBe('steps[0].workflow: workflow "fix-all" is not valid');
    expect(by.plain).toBeNull();
  });

  test("checkLibrary does not change its argument", () => {
    const w = (name: string, target: string) => ({ name, source: "project" as const, description: "d", error: null, steps: [{ id: "a", title: "A", kind: "workflow" as const, role: null, prompt: "", needs: [], inWorktreeOf: null, workflow: target }] });
    const list = [w("one", "nope")];
    expect(checkLibrary(list)[0]!.error).toBe('steps[0].workflow: no workflow named "nope"');
    expect(list[0]!.error).toBeNull();
  });

  test("childWorkflow: missing, invalid, in review", () => {
    const list = lib({ ok: wf([agent()]), bad: "steps: 3" });
    expect(childWorkflow(list, "ok")).toMatchObject({ ok: true });
    expect(childWorkflow(list, "nope")).toEqual({ ok: false, note: 'There is no workflow named "nope".' });
    expect(childWorkflow(list, "bad")).toMatchObject({ ok: false, note: expect.stringContaining("Workflow bad is not valid") });
    const review = list.map((w) => (w.name === "ok" ? { ...w, review: { by: "Lead", agentId: "a1", time: "t", isNew: true } } : w));
    expect(childWorkflow(review, "ok")).toEqual({ ok: false, note: "Workflow ok is waiting for your approval." });
  });

  test("childRunInput: parent input, prompt, item, results", () => {
    expect(childRunInput("Fix the lint warnings.", "", [])).toBe("Fix the lint warnings.");
    expect(childRunInput("Goal.", "Handle the file.", [])).toBe("Goal.\n\nHandle the file.");
    expect(childRunInput("Goal.", "Handle it.", [{ title: "Find", result: "Two files." }], { index: 2, total: 3, text: "src/a.py" })).toBe(
      "Goal.\n\nHandle it.\n\n## Item 2 of 3\nsrc/a.py\n\n## Results of the steps before this one\n### Find\nTwo files.",
    );
    expect(childRunInput("", "Only the prompt.", [])).toBe("Only the prompt.");
    // The same results section an agent step gets.
    const agentMessage = stepMessage("P", "", [{ title: "Find", result: "Two files." }]);
    expect(childRunInput("", "", [{ title: "Find", result: "Two files." }])).toBe(agentMessage.slice(agentMessage.indexOf("## Results")));
  });

  test("leafResults: steps no other step needs, done, with a result", () => {
    const step = (id: string, needs: string[], status: string, result: string | null) => ({ id, title: id.toUpperCase(), needs, status: status as any, result });
    const full = new Map([["c", "Full C"], ["d", "Full D"]]);
    expect(leafResults([step("a", [], "done", "A"), step("b", ["a"], "done", "B")], new Map())).toBe("B");
    expect(leafResults([step("a", [], "done", "A"), step("c", ["a"], "done", "cut C"), step("d", ["a"], "done", "D")], full)).toBe("### C\nFull C\n\n### D\nFull D");
    expect(leafResults([step("a", [], "done", "A"), step("g", ["a"], "done", null)], new Map())).toBe(""); // a gate is a leaf without a result
    expect(leafResults([step("a", [], "done", "A"), step("b", ["a"], "failed", null)], new Map())).toBe("");
  });

  test("status lines: runs <name> as <ids>", () => {
    expect(runsText({ workflow: "fix-one", childRunIds: [] })).toBe("runs fix-one");
    expect(runsText({ workflow: "fix-one", childRunIds: ["w4"] })).toBe("runs fix-one as w4");
    expect(runsText({ workflow: "fix-one", childRunIds: ["w4", "w5"] })).toBe("runs fix-one as w4, w5");
    const run = {
      id: "w3", number: 3, name: "fix-all", status: "running", input: "", startedBy: { agentId: null, name: "You" }, parentAgentId: "a1", startedAt: "t", endedAt: null, note: null, changes: [],
      steps: [
        { id: "fix", title: "Fix", kind: "workflow", role: null, workflow: "fix-one", prompt: "", needs: [], inWorktreeOf: null, forEach: null, status: "running", agentIds: [], childRunIds: ["w4"], startedAt: null, endedAt: null, result: null, note: null },
        { id: "done", title: "Done one", kind: "workflow", role: null, workflow: "fix-two", prompt: "", needs: [], inWorktreeOf: null, forEach: null, status: "done", agentIds: [], childRunIds: ["w5"], startedAt: null, endedAt: null, result: "Child result.", note: null },
      ],
    } as unknown as WorkflowRun;
    expect(runStatusText(run, new Map())).toContain("- Fix (fix, runs fix-one as w4): running");
    expect(runStatusText(run, new Map())).toContain("## Done one\nChild result.");
    expect(runReport(run, new Map())).toContain("## Done one (runs fix-two as w5)\nChild result.");
  });

  test("decide: a workflow step starts like an agent step and can be paused", () => {
    const view = (id: string, kind: "agent" | "workflow", needs: string[], status: any, paused = false) => ({ id, kind, needs, status, paused }) as StepView;
    expect(decide([view("a", "agent", [], "done"), view("w", "workflow", ["a"], "pending")]).start).toEqual(["w"]);
    expect(decide([view("a", "agent", [], "done"), view("w", "workflow", ["a"], "pending", true)]).start).toEqual([]);
    expect(pauseScope([{ id: "w", kind: "workflow", status: "running", paused: false }, { id: "g", kind: "gate", status: "gate", paused: false }], null, "pause")).toEqual(["w"]);
    expect(MAX_RUN_DEPTH).toBe(3);
  });

  test("editing: add and change a workflow step; the workflow must exist and not be the run's own", () => {
    const base = parse(wf(["  - {id: a, role: explorer, prompt: p}"]));
    if (!base.ok) throw new Error(base.error);
    const steps = base.steps.map((s) => ({ ...s, status: "pending", items: null, agentIds: [], childRunIds: [], startedAt: null, endedAt: null, result: null, note: null, paused: false })) as WorkflowRunStep[];
    const ctx = { roles: ROLES, reported: new Set<string>(), workflows: new Set(["fix-one", "fix-all"]), own: "fix-all" };
    const form = (extra: Partial<WorkflowEditStep>): WorkflowEditStep => ({ title: "Child", kind: "workflow", role: null, prompt: "", needs: ["a"], workflow: "fix-one", ...extra });
    const added = applyEdit(steps, { op: "add", step: form({}) }, ctx);
    if (!added.ok) throw new Error(added.error);
    expect(added.steps[1]).toMatchObject({ id: "child", kind: "workflow", role: null, workflow: "fix-one", childRunIds: [], needs: ["a"] });
    const changed = applyEdit(added.steps, { op: "update", stepId: "child", step: form({ title: "Child two", workflow: "fix-all", prompt: "x" }) }, { ...ctx, own: "other" });
    expect(changed.ok && changed.steps[1]).toMatchObject({ title: "Child two", workflow: "fix-all", prompt: "x" });
    expect(applyEdit(steps, { op: "add", step: form({ workflow: "nope" }) }, ctx)).toEqual({ ok: false, error: 'Child: there is no valid workflow named "nope".' });
    expect(applyEdit(steps, { op: "add", step: form({ workflow: "fix-all" }) }, ctx)).toEqual({ ok: false, error: "Child: fix-all is this run's own workflow." });
    expect(applyEdit(steps, { op: "add", step: form({ workflow: null }) }, ctx)).toMatchObject({ ok: false });
    expect(applyEdit(steps, { op: "add", step: form({ role: "explorer" }) }, ctx)).toEqual({ ok: false, error: "Child: a step has either a role or a workflow" });
    expect(applyEdit(steps, { op: "add", step: form({ inWorktreeOf: "a" }) }, ctx)).toMatchObject({ ok: false });
    expect(applyEdit(steps, { op: "add", step: form({ forEach: "a" }) }, ctx)).toMatchObject({ ok: true });
    expect(applyEdit(added.steps, { op: "update", stepId: "child", step: form({ kind: "agent", role: "explorer", workflow: null, prompt: "p" }) }, ctx)).toEqual({ ok: false, error: "Child is a workflow step; its kind cannot change." });
    expect(applyEdit(steps, { op: "add", step: form({ kind: "agent", workflow: "fix-one", role: "explorer", prompt: "p" }) }, ctx)).toMatchObject({ ok: false });
  });
});
