import { afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { Event as EventSchema, Request, Response, Snapshot, type Event, type WorkflowInput, type WorkflowStepDef } from "../src/protocol";
import { checkLibrary, loadWorkflows, normalizeDefSteps, parseWorkflow, workflowFileText, workflowFormat } from "../src/workflow";

// The workflow editor: workflow.write and workflow.delete, the text built from a structure, and the new library fields.

let base: string;
let project: string;
let saved: Record<string, string | undefined> = {};
let events: Event[];
let o: Orchestrator;
const spies: { mockRestore(): void }[] = [];

const ROLE = (name: string) => `---\nname: ${name}\nmodel: claude-haiku-5-5\ntools: [Read]\nmetal_tools: [report_result, reply]\n---\nYou are ${name}.\n`;
const ROLES = new Set(["explorer", "developer", "tester", "checker"]);

const projectDir = () => join(project, ".metal", "workflows");
const globalWorkflows = () => join(base, "config", "workflows");
const projectFile = (name: string) => join(projectDir(), `${name}.yaml`);
const globalFile = (name: string) => join(globalWorkflows(), `${name}.yaml`);
const count = (name: Event["event"]) => events.filter((e) => e.event === name).length;
const last = <T extends Event["event"]>(name: T) => events.filter((e) => e.event === name).at(-1) as Extract<Event, { event: T }>;
const library = (name: string) => o.snapshot().workflows.find((w) => w.name === name);

const def = (id: string, over: Partial<WorkflowStepDef> = {}): WorkflowStepDef => ({ id, title: id, kind: "agent", role: "checker", prompt: `Do ${id}.`, needs: [], inWorktreeOf: null, forEach: null, workflow: null, ...over });
const input = (steps: WorkflowStepDef[], description = "A workflow."): WorkflowInput => ({ description, steps });
const SIMPLE = (): WorkflowInput => input([def("a"), def("b", { needs: ["a"] })]);

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-wf-editor-t-"));
  project = join(base, "project");
  mkdirSync(join(project, ".metal", "roles"), { recursive: true });
  mkdirSync(join(base, "config"), { recursive: true });
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  for (const r of ["checker", "dev"]) writeFileSync(join(project, ".metal", "roles", `${r}.md`), ROLE(r));
  for (const k of ["METAL_CONFIG_DIR", "METAL_REGISTRY_FILE"]) saved[k] = process.env[k];
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml");
  spies.push(spyOn(AgentSession.prototype, "start").mockImplementation(function () {}));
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
  for (const [k, v] of Object.entries(saved)) {
    if (v === undefined) delete process.env[k];
    else process.env[k] = v;
  }
  saved = {};
});

/** The structure the loader reads from a text. */
function read(text: string, roles: ReadonlySet<string> = ROLES) {
  const p = parseWorkflow(text, roles);
  if (!p.ok) throw new Error(p.error);
  return p;
}

describe("the text of a workflow file", () => {
  const roundTrip = (description: string, steps: WorkflowStepDef[]) => {
    const normal = normalizeDefSteps(steps);
    const text = workflowFileText(description, normal);
    const p = read(text, new Set(["explorer", "developer", "tester", "checker", "odd name"]));
    expect(p.description).toBe(description.trim());
    expect(p.steps).toEqual(normal);
    return text;
  };

  test("round trip for the example in workflowFormat", () => {
    const example = workflowFormat(["explorer"]).split("Example:\n")[1]!;
    const first = read(example);
    const text = workflowFileText(first.description, first.steps);
    const again = read(text);
    expect(again).toEqual(first);
    expect(first.steps.map((s) => s.id)).toEqual(["find", "ok", "fix", "test"]);
  });

  test("keys come in the order id, title, role, prompt, needs, for_each; the title is left out when it is the id", () => {
    const text = workflowFileText("Find, fix.", normalizeDefSteps([def("find", { role: "explorer", title: "Find files" }), def("fix", { role: "developer", needs: ["find"], forEach: "find" })]));
    expect(text).toBe(
      ["description: Find, fix.", "steps:", "  - id: find", "    title: Find files", "    role: explorer", "    prompt: Do find.", "  - id: fix", "    role: developer", "    prompt: Do fix.", "    for_each: find", ""].join("\n"),
    );
  });

  test("a definition with a multi-line prompt, a gate, for_each, in_worktree_of and a workflow step", () => {
    const steps = [
      def("find", { role: "explorer", title: "Find files", prompt: "First line.\n\n  Indented line: with a colon\n# not a comment\n- not a list\nLast line." }),
      def("ok", { kind: "gate", role: null, title: "Approve the list", prompt: "Check it.\nThen go on.", needs: ["find"] }),
      def("fix", { role: "developer", needs: ["find", "ok"], forEach: "find", prompt: "Fix the file named as the item." }),
      def("build", { role: "developer", needs: ["ok"] }),
      def("test", { role: "tester", needs: ["build"], inWorktreeOf: "build", prompt: "Run: the tests (all of them)." }),
      def("sub", { kind: "workflow", role: null, workflow: "other-flow", prompt: "", needs: ["test"] }),
      def("sub-each", { kind: "workflow", role: null, workflow: "other-flow", prompt: "Extra input", needs: ["find"], forEach: "find" }),
    ];
    const text = roundTrip("Multi-line\ndescription.", steps);
    expect(text).toContain("    prompt: |-\n      First line.\n\n        Indented line: with a colon\n      # not a comment\n");
    expect(text).toContain("    gate: approval\n");
    expect(text).toContain("    workflow: other-flow\n");
    expect(text).toContain("    needs: [ok]\n    for_each: find\n"); // the for_each step is not repeated in needs
    expect(text).toContain("  - id: sub-each\n    workflow: other-flow\n    prompt: Extra input\n    for_each: find\n");
    expect(text).toContain("    in_worktree_of: build\n");
  });

  test("texts that need quoting read back as written", () => {
    const odd = ["yes", "No", "null", "42", "1e3", "- dash", "#hash", "a: b", "a #b", "ends:", ' "quoted" ', "tab\there", "line\nwith\ttab", "trailing  \nspaces  ", "back\\slash", "ünïcode ✓", "{braces}", "[brackets]", "&anchor", "*alias", "!tag", "%percent", "@at", "`tick`", "'single'", "|pipe", ">gt"];
    for (const text of odd) {
      const steps = [def("a", { title: `T ${text}`.replace(/\n/g, " "), prompt: text.trim() === "" ? "x" : text }), def("b", { needs: ["a"], prompt: `Then ${text}` })];
      roundTrip(text.trim() === "" ? "d" : text, steps);
    }
    // Ids that look like other things.
    const ids = ["yes", "no", "null", "true", "1", "007", "1e3", "a_b", "A-B", "_x"];
    roundTrip("ids", ids.map((id, i) => def(id, { needs: i ? [ids[i - 1]!] : [] })));
  });

  test("empty description and a prompt with blank-only lines", () => {
    roundTrip("", [def("a")]);
    roundTrip("d", [def("a", { prompt: "one\n   \ntwo\r\nthree" })]);
  });
});

describe("the library fields", () => {
  test("updatedAt, path and layers come with every workflow", () => {
    mkdirSync(globalWorkflows(), { recursive: true });
    mkdirSync(projectDir(), { recursive: true });
    writeFileSync(globalFile("both"), "steps:\n  - {id: a, role: checker, prompt: g}\n");
    writeFileSync(projectFile("both"), "steps:\n  - {id: a, role: checker, prompt: p}\n");
    writeFileSync(globalFile("only-global"), "steps:\n  - {id: a, role: checker, prompt: g}\n");
    writeFileSync(projectFile("only-project"), "not: [valid");
    utimesSync(projectFile("both"), new Date("2026-12-07T10:00:00.000Z"), new Date("2026-12-07T10:00:00.000Z"));
    const snap = o.openProject(project);
    const w = (name: string) => snap.workflows.find((x) => x.name === name)!;
    expect(w("both")).toMatchObject({ source: "project", path: ".metal/workflows/both.yaml", layers: ["global", "project"], error: null });
    expect(w("both").updatedAt).toMatch(/^2026-12-07T\d\d:00:00\.000[+-]\d\d:\d\d$/);
    expect(w("only-global")).toMatchObject({ source: "global", path: globalFile("only-global"), layers: ["global"] });
    expect(typeof w("only-global").updatedAt).toBe("string");
    expect(w("only-project")).toMatchObject({ path: ".metal/workflows/only-project.yaml", layers: ["project"] });
    expect(w("only-project").error).not.toBeNull();
    expect(w("only-project").updatedAt).toEqual(expect.any(String));
    expect(last("workflows.updated").workflows.map((x) => x.layers)).toEqual(snap.workflows.map((x) => x.layers));
  });

  test("a library without a project has the fields too", () => {
    mkdirSync(globalWorkflows(), { recursive: true });
    writeFileSync(globalFile("g"), "steps:\n  - {id: a, role: checker, prompt: g}\n");
    const list = loadWorkflows(globalWorkflows(), null, ROLES);
    expect(list).toMatchObject([{ name: "g", layers: ["global"], updatedAt: expect.any(String), path: expect.stringContaining("g.yaml") }]);
    expect(checkLibrary(list)[0]!.layers).toEqual(["global"]);
  });
});

describe("workflow.write", () => {
  beforeEach(() => {
    o.openProject(project);
  });

  test("a new project file: text, folder, reload, event, version", () => {
    const before = count("workflows.updated");
    expect(o.workflowWriteRequest("my-flow", "project", SIMPLE(), null)).toEqual({ conflict: null });
    expect(readFileSync(projectFile("my-flow"), "utf8")).toBe("description: A workflow.\nsteps:\n  - id: a\n    role: checker\n    prompt: Do a.\n  - id: b\n    role: checker\n    prompt: Do b.\n    needs: [a]\n");
    expect(count("workflows.updated")).toBe(before + 1);
    expect(library("my-flow")).toMatchObject({ source: "project", error: null, path: ".metal/workflows/my-flow.yaml", layers: ["project"], steps: [{ id: "a" }, { id: "b", needs: ["a"] }] });
    expect(library("my-flow")!.updatedAt).toEqual(expect.any(String));
    expect(last("workflows.updated").workflows.find((w) => w.name === "my-flow")!.updatedAt).toBe(library("my-flow")!.updatedAt);
  });

  test("a new global file, with the folder made", () => {
    expect(existsSync(globalWorkflows())).toBe(false);
    expect(o.workflowWriteRequest("shared", "global", SIMPLE(), null)).toEqual({ conflict: null });
    expect(existsSync(globalFile("shared"))).toBe(true);
    expect(library("shared")).toMatchObject({ source: "global", layers: ["global"], error: null });
  });

  test("an edit with the right version saves; a stale version is a conflict and writes nothing", () => {
    o.workflowWriteRequest("f", "project", SIMPLE(), null);
    const v1 = library("f")!.updatedAt!;
    const edited = input([def("a", { prompt: "Changed." })], "Edited.");
    expect(o.workflowWriteRequest("f", "project", edited, v1)).toEqual({ conflict: null });
    const v2 = library("f")!.updatedAt!;
    expect(v2).not.toBe(v1);
    expect(library("f")).toMatchObject({ description: "Edited.", steps: [{ id: "a", prompt: "Changed." }] });
    // Someone else changed the file since the editor loaded it.
    const bytes = readFileSync(projectFile("f"), "utf8");
    expect(o.workflowWriteRequest("f", "project", SIMPLE(), v1)).toEqual({ conflict: { updatedAt: v2 } });
    expect(readFileSync(projectFile("f"), "utf8")).toBe(bytes);
    // A hand edit moves the version too.
    writeFileSync(projectFile("f"), bytes + "\n");
    utimesSync(projectFile("f"), new Date(Date.now() + 5000), new Date(Date.now() + 5000));
    expect(o.workflowWriteRequest("f", "project", SIMPLE(), v2).conflict).not.toBeNull();
    // Overwrite: the editor sends the version it was told.
    const told = o.workflowWriteRequest("f", "project", SIMPLE(), v2).conflict!.updatedAt;
    expect(o.workflowWriteRequest("f", "project", SIMPLE(), told)).toEqual({ conflict: null });
  });

  test("refused: a bad name, an existing file with a null base, an unknown role, a cycle, an unknown need, a workflow step naming itself", () => {
    const refused = (name: string, w: WorkflowInput, re: RegExp | string, scope: "project" | "global" = "project", base: string | null = null) => {
      const files = () => [existsSync(projectDir()) ? readdirSync(projectDir()) : [], existsSync(globalWorkflows()) ? readdirSync(globalWorkflows()) : []];
      const before = JSON.stringify(files());
      expect(() => o.workflowWriteRequest(name, scope, w, base), name).toThrow(re);
      expect(JSON.stringify(files())).toBe(before);
    };
    for (const name of ["Bad Name", "UPPER", "a/b", "../x", "-dash", "", "x".repeat(41), "under_score"]) refused(name, SIMPLE(), /workflow name|not a good workflow name/);
    refused("fine", input([def("a", { role: "ghost" })]), 'steps[0].role: there is no role "ghost"');
    refused("fine", input([def("a", { needs: ["b"] }), def("b", { needs: ["a"] })]), "steps: a -> b -> a need each other in a circle");
    refused("fine", input([def("a", { needs: ["nope"] })]), 'steps[0].needs: no step named "nope"');
    refused("fine", input([def("a"), def("a")]), '"a" is used twice');
    refused("fine", input([]), /needs 1 to 50 steps/);
    refused("fine", input([def("a", { prompt: "" })]), "an agent step needs a prompt");
    refused("fine", input([def("x", { kind: "workflow", role: null, workflow: "fine" })]), /fine would run itself \(fine > fine\)/);
    refused("fine", input([def("x", { kind: "workflow", role: null, workflow: "missing" })]), 'steps[0].workflow: no workflow named "missing"');
    refused("fine", input([def("x", { kind: "gate", role: "checker" })]), "a gate has no role");
    // A file that exists is not created again.
    o.workflowWriteRequest("taken", "project", SIMPLE(), null);
    expect(() => o.workflowWriteRequest("taken", "project", SIMPLE(), null)).toThrow(/\.metal\/workflows\/taken\.yaml already exists/);
    // The same name in the other scope is a new file.
    expect(o.workflowWriteRequest("taken", "global", SIMPLE(), null)).toEqual({ conflict: null });
    expect(library("taken")!.layers).toEqual(["global", "project"]);
  });

  test("an existing file keeps its name whatever it is; the loader's name rule still applies", () => {
    mkdirSync(projectDir(), { recursive: true });
    writeFileSync(projectFile("Old_Name"), "steps:\n  - {id: a, role: checker, prompt: x}\n");
    o.openProject(project);
    const v = library("Old_Name")!.updatedAt!;
    expect(o.workflowWriteRequest("Old_Name", "project", SIMPLE(), v)).toEqual({ conflict: null });
    expect(library("Old_Name")!.error).toBeNull();
  });

  test("a workflow step needs a valid workflow of the library; the library is checked as it will be", () => {
    o.workflowWriteRequest("child", "project", SIMPLE(), null);
    const parent = input([def("a"), def("run", { kind: "workflow", role: null, workflow: "child", prompt: "", needs: ["a"] })]);
    expect(o.workflowWriteRequest("parent", "project", parent, null)).toEqual({ conflict: null });
    expect(library("parent")!.error).toBeNull();
    // The child may not run the parent, which runs the child.
    const v = library("child")!.updatedAt!;
    expect(() => o.workflowWriteRequest("child", "project", input([def("r", { kind: "workflow", role: null, workflow: "parent", prompt: "" })]), v)).toThrow(/would run itself/);
    expect(library("child")!.steps).toHaveLength(2);
  });

  test("a global file hidden by a project file is still checked", () => {
    o.workflowWriteRequest("dup", "project", SIMPLE(), null);
    expect(() => o.workflowWriteRequest("dup", "global", input([def("a", { role: "ghost" })]), null)).toThrow(/no role "ghost"/);
    expect(o.workflowWriteRequest("dup", "global", SIMPLE(), null)).toEqual({ conflict: null });
    expect(library("dup")).toMatchObject({ source: "project", layers: ["global", "project"] });
  });

  test("path safety: a file that is a link leading out is refused", () => {
    const outside = join(base, "outside");
    mkdirSync(outside);
    mkdirSync(projectDir(), { recursive: true });
    symlinkSync(join(outside, "target.yaml"), projectFile("esc")); // dangling
    expect(() => o.workflowWriteRequest("esc", "project", SIMPLE(), null)).toThrow(/would be outside the workflows folder/);
    writeFileSync(join(outside, "real.yaml"), "keep");
    symlinkSync(join(outside, "real.yaml"), projectFile("esc2"));
    expect(() => o.workflowWriteRequest("esc2", "project", SIMPLE(), "x")).toThrow(/would be outside the workflows folder/);
    expect(() => o.workflowDeleteRequest("esc2", "project")).toThrow(/would be outside the workflows folder/);
    expect(readdirSync(outside).sort()).toEqual(["real.yaml"]);
    expect(readFileSync(join(outside, "real.yaml"), "utf8")).toBe("keep");
    expect(() => o.workflowDeleteRequest("../x", "project")).toThrow(/not a workflow name/);
  });

  test("a write by the user clears the review of an agent's file", () => {
    const store = (o as any).store;
    const agent = Object.assign(Object.create(AgentSession.prototype), { info: { id: "a0", name: "Boss", depth: 0 }, role: { name: "master", title: "Master", canSpawn: [] } }) as AgentSession;
    (o as any).logMessage = () => {}; // the agent is a stub
    o.workflowWrite(agent, "create", "agentic", "description: By an agent.\nsteps:\n  - {id: a, role: checker, prompt: x}\n");
    expect(library("agentic")!.review).toMatchObject({ by: "Boss", isNew: true });
    expect(store.loadWorkflowReviews()).toHaveLength(1);
    o.workflowWriteRequest("agentic", "project", SIMPLE(), library("agentic")!.updatedAt!);
    expect(library("agentic")!.review).toBeNull();
    expect(store.loadWorkflowReviews()).toEqual([]);
  });
});

describe("workflow.delete", () => {
  beforeEach(() => {
    o.openProject(project);
  });

  test("removes the scope's file; the other scope's file is in effect again", () => {
    o.workflowWriteRequest("w", "global", SIMPLE(), null);
    o.workflowWriteRequest("w", "project", input([def("only")]), null);
    expect(library("w")).toMatchObject({ source: "project", layers: ["global", "project"] });
    expect(o.workflowDeleteRequest("w", "project")).toEqual({});
    expect(existsSync(projectFile("w"))).toBe(false);
    expect(library("w")).toMatchObject({ source: "global", layers: ["global"], steps: [{ id: "a" }, { id: "b" }] });
    expect(o.workflowDeleteRequest("w", "global")).toEqual({});
    expect(library("w")).toBeUndefined();
    expect(last("workflows.updated").workflows.find((w) => w.name === "w")).toBeUndefined();
  });

  test("refused when it would cease to exist while a valid workflow runs it", () => {
    o.workflowWriteRequest("child", "project", SIMPLE(), null);
    o.workflowWriteRequest("p1", "project", input([def("r", { kind: "workflow", role: null, workflow: "child", prompt: "" })]), null);
    o.workflowWriteRequest("p2", "global", input([def("r", { kind: "workflow", role: null, workflow: "child", prompt: "" })]), null);
    expect(() => o.workflowDeleteRequest("child", "project")).toThrow("child is run by p1, p2. Change that first.");
    expect(existsSync(projectFile("child"))).toBe(true);
    // With a global file of the name left, the others still find it.
    o.workflowWriteRequest("child", "global", SIMPLE(), null);
    expect(o.workflowDeleteRequest("child", "project")).toEqual({});
    expect(library("p1")!.error).toBeNull();
    // Once the users are gone, it can go.
    o.workflowDeleteRequest("p1", "project");
    o.workflowDeleteRequest("p2", "global");
    expect(o.workflowDeleteRequest("child", "global")).toEqual({});
  });

  test("an invalid user does not hold it; a missing file is an error", () => {
    o.workflowWriteRequest("child", "project", SIMPLE(), null);
    writeFileSync(projectFile("broken"), "steps:\n  - {id: r, workflow: child, role: checker}\n");
    expect(o.workflowDeleteRequest("child", "project")).toEqual({});
    expect(() => o.workflowDeleteRequest("child", "project")).toThrow('there is no project file for the workflow "child"');
    expect(() => o.workflowDeleteRequest("nothing", "global")).toThrow('there is no global file for the workflow "nothing"');
  });

  test("a file that is invalid can be removed, and an agent's review goes with it", () => {
    const store = (o as any).store;
    const agent = Object.assign(Object.create(AgentSession.prototype), { info: { id: "a0", name: "Boss", depth: 0 }, role: { name: "master", title: "Master", canSpawn: [] } }) as AgentSession;
    (o as any).logMessage = () => {};
    o.workflowWrite(agent, "create", "rev", "steps:\n  - {id: a, role: checker, prompt: x}\n");
    expect(store.loadWorkflowReviews()).toHaveLength(1);
    expect(o.workflowDeleteRequest("rev", "project")).toEqual({});
    expect(store.loadWorkflowReviews()).toEqual([]);
    writeFileSync(projectFile("bad"), "nope: nope");
    o.workflowsRefresh();
    expect(library("bad")!.error).not.toBeNull();
    expect(o.workflowDeleteRequest("bad", "project")).toEqual({});
    expect(library("bad")).toBeUndefined();
  });
});

describe("protocol", () => {
  test("the workflow fixtures parse and agree", () => {
    const dir = resolve(import.meta.dir, "..", "..", "fixtures", "protocol");
    const readJson = (f: string) => JSON.parse(readFileSync(join(dir, f), "utf8"));
    const names = readdirSync(dir);
    for (const f of ["request.workflow_write.json", "request.workflow_write.edit.json", "request.workflow_delete.json", "response.workflow_write.json", "response.workflow_write_conflict.json"]) expect(names, f).toContain(f);
    const write = Request.parse(readJson("request.workflow_write.json"));
    if (write.method !== "workflow.write") throw new Error("wrong request");
    expect(write.params).toMatchObject({ name: "lint-sweep", scope: "project", baseUpdatedAt: null });
    expect(write.params.workflow.steps.map((s) => [s.kind, s.forEach ?? null])).toEqual([["agent", null], ["gate", null], ["agent", "find"]]);
    const edit = Request.parse(readJson("request.workflow_write.edit.json"));
    if (edit.method !== "workflow.write") throw new Error("wrong request");
    expect(edit.params.baseUpdatedAt).toBe("2026-12-07T14:05:00.000+01:00");
    const del = Request.parse(readJson("request.workflow_delete.json"));
    if (del.method !== "workflow.delete") throw new Error("wrong request");
    expect(del.params).toEqual({ name: "lint-sweep", scope: "project" });
    expect(Response.parse(readJson("response.workflow_write.json"))).toMatchObject({ ok: true, result: { conflict: null } });
    expect(Response.parse(readJson("response.workflow_write_conflict.json"))).toMatchObject({ ok: true, result: { conflict: { updatedAt: expect.any(String) } } });
    // The library fixtures carry the new fields.
    for (const f of ["event.workflows_updated.json", "event.workflows_updated.review.json"]) {
      const ev = EventSchema.parse(readJson(f));
      if (ev.event !== "workflows.updated") throw new Error("wrong event");
      for (const w of ev.workflows) expect([w.name, typeof w.updatedAt, typeof w.path, w.layers!.length > 0]).toEqual([w.name, "string", "string", true]);
    }
    const snap = Snapshot.parse(readJson("response.snapshot.json").result);
    expect(snap.workflows[0]).toMatchObject({ updatedAt: "2026-12-07T14:05:00.000+01:00", path: ".metal/workflows/feature-build.yaml", layers: ["project"] });
    // The example write is a valid workflow with the roles of the fixtures.
    const ok = parseWorkflow(workflowFileText(write.params.workflow.description, normalizeDefSteps(write.params.workflow.steps as WorkflowStepDef[])), new Set(["explorer", "developer"]));
    expect(ok.ok).toBe(true);
  });
});
