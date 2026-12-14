import { expect, test } from "bun:test";
import { buildOptimizePrompt, diffPlan, inputChars, parseOptimizeOutput, type OptimizeInput } from "../src/optimize.ts";

const input: OptimizeInput = {
  scopeLabel: "the shared notes",
  budgetChars: 500,
  notes: [
    { path: "a.md", body: "# A\nuse bun test", pinned: false, hints: ["names src/gone.ts which no longer exists"] },
    { path: "b.md", body: "# B\nuse bun test please", pinned: false, hints: [] },
    { path: "dir/c.md", body: "# C\nrun cargo build", pinned: false, hints: [] },
    { path: "keep.md", body: "# Keep\nunchanged", pinned: false, hints: [] },
    { path: "pin.md", body: "# Pin\nfixed", pinned: true, hints: [] },
  ],
};
const good = { files: [{ path: "a.md", body: "# A\nbun test, cargo build" }, { path: "keep.md", body: "# Keep\nunchanged" }], dropped: [{ path: "b.md", reason: "duplicate" }, { path: "nope.md", reason: "x" }] };
const err = (o: unknown) => {
  const r = parseOptimizeOutput(typeof o === "string" ? o : JSON.stringify(o), input);
  return "error" in r ? r.error : null;
};

test("prompt has paths, pinned marks, hints and budget", () => {
  const p = buildOptimizePrompt(input);
  for (const n of input.notes) expect(p).toContain(n.path);
  expect(p).toContain("pinned: yes");
  expect(p).toContain("pinned: no");
  expect(p).toContain("src/gone.ts");
  expect(p).toContain("500 characters");
  expect(p).toContain("the shared notes");
  expect(p.indexOf("durable facts")).toBeLessThan(p.indexOf("Answer with one JSON"));
  expect(p.indexOf("Answer with one JSON")).toBeLessThan(p.indexOf("path: a.md"));
});

test("inputChars skips pinned", () => {
  expect(inputChars(input)).toBe(input.notes.filter((n) => !n.pinned).reduce((s, n) => s + n.body.length, 0));
});

test("accepts plain, fenced and prose-wrapped JSON", () => {
  const j = JSON.stringify(good);
  for (const t of [j, "```json\n" + j + "\n```", "Here you go:\n" + j + "\nDone."]) {
    const r = parseOptimizeOutput(t, input);
    expect("plan" in r).toBe(true);
    if ("plan" in r) {
      expect(r.plan.files.length).toBe(2);
      expect(r.plan.dropped.map((d) => d.path)).toEqual(["b.md"]);
    }
  }
});

test("rejections", () => {
  expect(err("not json")).toBeTruthy();
  expect(err({ files: [] })).toBeTruthy();
  expect(err({ files: [{ path: "../x.md", body: "# x" }], dropped: [] })).toContain("../x.md");
  expect(err({ files: [{ path: "a.md", body: "# a" }, { path: "a.md", body: "# b" }], dropped: [] })).toContain("Two files");
  expect(err({ files: [{ path: "pin.md", body: "# p" }], dropped: [] })).toContain("pinned");
  expect(err({ files: [{ path: "a.md", body: "" }], dropped: [] })).toContain("empty");
  expect(err({ files: [{ path: "a.md", body: "no title" }], dropped: [] })).toContain("title");
  expect(err({ files: [{ path: "a.md", body: "# " + "x".repeat(500) }], dropped: [] })).toContain("longer");
  expect(err({ files: [], dropped: [] })).toContain("no files");
});

test("empty files is fine when the input has no unpinned content", () => {
  const empty: OptimizeInput = { ...input, notes: input.notes.filter((n) => n.pinned) };
  expect("plan" in parseOptimizeOutput('{"files":[],"dropped":[]}', empty)).toBe(true);
});

test("diffPlan merges three notes into one", () => {
  const r = parseOptimizeOutput(JSON.stringify(good), input);
  if (!("plan" in r)) throw new Error(r.error);
  const d = diffPlan(input, r.plan);
  expect(d.write.map((f) => f.path)).toEqual(["a.md"]);
  expect(d.trash).toEqual([{ path: "b.md", reason: "duplicate" }, { path: "dir/c.md", reason: "merged" }]);
  const out = good.files.reduce((s, f) => s + f.body.length, 0);
  expect(d.savedChars).toBe(inputChars(input) - out);
});
