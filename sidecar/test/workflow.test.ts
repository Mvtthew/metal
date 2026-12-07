import { describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { WorkflowRun, WorkflowStepStatus } from "../src/protocol";
import {
  ancestors,
  checkItems,
  checkWorkflowName,
  cutWithNote,
  decide,
  failureNote,
  findCycle,
  interruptRun,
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
    expect(error(wf(["  - id: a", "    role: explorer", "    prompt: p", "    colour: red"]))).toBe('steps[0]: unknown key "colour" (allowed: id, title, role, prompt, needs, gate, in_worktree_of, for_each)');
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
      { index: 1, text: "a", status: "pending", agentId: null, result: null, note: null },
      { index: 2, text: "b", status: "pending", agentId: null, result: null, note: null },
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

  test("stopItems and interruptRun stop the items that are not closed", () => {
    expect(stopItems(items("done", "running", "pending", "failed")).map((i) => i.status)).toEqual(["done", "stopped", "stopped", "failed"]);
    const step = { id: "fix", title: "Fix", kind: "agent" as const, role: "developer", prompt: "p", needs: [] as string[], inWorktreeOf: null, forEach: "find" as string | null, agentIds: [] as string[], startedAt: "t" as string | null, endedAt: null, result: null, note: null };
    const out = interruptRun(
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
