import { afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { AgentSession } from "../src/agent";
import { setAccountToml } from "../src/guard";
import { Orchestrator } from "../src/orchestrator";
import { Event as EventSchema, Request, Response, Snapshot, type Event } from "../src/protocol";
import { Router } from "../src/router";
import { TaskBoard } from "../src/tasks";

let base: string;
let project: string;
let saved: string | undefined;
let events: Event[];
let o: Orchestrator;
const spies: { mockRestore(): void }[] = [];

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-roundb-"));
  project = join(base, "project");
  mkdirSync(project);
  mkdirSync(join(base, "config"));
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n\n[accounts.other]\nconfig_dir = "${base}"\n`);
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml");
  spies.push(spyOn(AgentSession.prototype, "start").mockImplementation(() => {}));
  events = [];
  o = new Orchestrator((e) => events.push(e), {
    probe: async (_a, state) => {
      state.ok = true;
      state.checked = true;
    },
  });
});

afterEach(() => {
  for (const e of events) EventSchema.parse(e);
  o.shutdown();
  for (const s of spies.splice(0)) s.mockRestore();
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
});

const of = <K extends Event["event"]>(kind: K) => events.filter((e) => e.event === kind) as Extract<Event, { event: K }>[];
const logs = () => o.snapshot().messages.filter((m) => m.to === "Tasks");

describe("tasks by the user", () => {
  test("create, update, delete go through the board, the store and the log", () => {
    o.openProject(project);
    const { id } = o.taskCreateRequest("Write the notes", "");
    expect(id).toBe(1);
    expect(o.snapshot().tasks[0]).toMatchObject({ title: "Write the notes", detail: null, createdBy: "You", owner: null, status: "todo" });
    expect(of("task.updated").at(-1)!.task.id).toBe(1);

    expect(o.taskUpdateRequest(1, { title: null, detail: "More", status: "doing", note: null })).toEqual({});
    // The owner is not changed by a user update, not even by moving to doing.
    expect(o.snapshot().tasks[0]).toMatchObject({ title: "Write the notes", detail: "More", status: "doing", owner: null });
    o.taskUpdateRequest(1, { title: "Notes", detail: null, status: null, note: "waits" });
    expect(o.snapshot().tasks[0]).toMatchObject({ title: "Notes", detail: "More", status: "doing", note: "waits" });
    expect(() => o.taskUpdateRequest(1, { title: " ", detail: null, status: null, note: null })).toThrow(/empty/);
    expect(() => o.taskUpdateRequest(9, { title: null, detail: null, status: null, note: null })).toThrow(/no task 9/);
    expect(() => o.taskCreateRequest("", "")).toThrow(/empty/);

    o.taskDeleteRequest(1);
    expect(o.snapshot().tasks).toEqual([]);
    expect(of("tasks.removed")).toEqual([{ event: "tasks.removed", ids: [1] }]);
    expect(() => o.taskDeleteRequest(1)).toThrow(/no task 1/);

    expect(logs().map((m) => [m.from, m.kind, m.text])).toEqual([
      ["You", "memory", "Added task #1: Write the notes"],
      ["You", "memory", "Changed task #1: Write the notes"],
      ["You", "memory", "Changed task #1: Notes"],
      ["You", "memory", "Removed task #1: Notes"],
    ]);
  });

  test("an update changes a task another agent owns and leaves the owner", () => {
    o.openProject(project);
    const board = (o as any).board as TaskBoard;
    board.create({ title: "x", createdBy: "m", owner: { id: "a7", name: "Tester #1" } });
    o.taskUpdateRequest(1, { title: null, detail: null, status: "blocked", note: null });
    expect(o.snapshot().tasks[0]).toMatchObject({ status: "blocked", owner: "Tester #1" });
  });

  test("clear_done removes the done tasks, sends one event, and sends none when there are none; the store keeps the rest", () => {
    o.openProject(project);
    for (const t of ["a", "b", "c", "d"]) o.taskCreateRequest(t, "");
    o.taskUpdateRequest(2, { title: null, detail: null, status: "done", note: null });
    o.taskUpdateRequest(4, { title: null, detail: null, status: "done", note: null });
    expect(o.tasksClearDoneRequest()).toEqual({ removed: 2 });
    expect(of("tasks.removed")).toEqual([{ event: "tasks.removed", ids: [2, 4] }]);
    expect(o.snapshot().tasks.map((t) => t.id)).toEqual([1, 3]);
    expect(logs().at(-1)!.text).toBe("Removed 2 done tasks");
    expect(o.tasksClearDoneRequest()).toEqual({ removed: 0 });
    expect(of("tasks.removed")).toHaveLength(1);
    // Store round trip: a new sidecar run sees the same tasks.
    o.shutdown();
    events = [];
    o = new Orchestrator((e) => events.push(e), { probe: async (_a, s) => void (s.ok = true) });
    expect(o.openProject(project).tasks.map((t) => t.title)).toEqual(["a", "c"]);
  });

  test("an agent that owned a deleted task gets the normal no such task error", () => {
    o.openProject(project);
    o.taskCreateRequest("x", "");
    o.taskDeleteRequest(1);
    const agent = { info: { id: "a1", name: "Master" } } as any;
    expect(() => o.taskUpdate(agent, { id: 1, status: "done" })).toThrow(/no task 1/);
  });

  test("the board's delete and clearDone", () => {
    const b = new TaskBoard("run-1");
    b.create({ title: "one", createdBy: "m" });
    b.create({ title: "two", createdBy: "m" });
    b.update(2, { status: "done" }, { id: null, name: "You" });
    expect(b.clearDone()).toEqual([2]);
    b.delete(1);
    expect(() => b.delete(1)).toThrow(/no task 1/);
    expect(b.create({ title: "three", createdBy: "m" }).id).toBe(3);
  });
});

describe("artifact.delete", () => {
  const put = (name: string, text = "x") => {
    const file = join(project, ".metal", "artifacts", name);
    mkdirSync(join(file, ".."), { recursive: true });
    writeFileSync(file, text);
    return file;
  };

  test("removes the file, its index rows and empty parent folders, and sends the list", () => {
    o.openProject(project);
    const agent = { info: { id: "a1", name: "Master" } } as any;
    o.artifactPut(agent, "plans/deep/feature.md", "hello", undefined);
    put("plans/other.md");
    expect(o.snapshot().artifacts.map((a) => a.name).sort()).toEqual(["plans/deep/feature.md", "plans/other.md"]);
    events = [];
    expect(o.artifactDeleteRequest("plans/deep/feature.md")).toEqual({});
    const root = join(project, ".metal", "artifacts");
    expect(existsSync(join(root, "plans", "deep"))).toBe(false);
    expect(existsSync(join(root, "plans", "other.md"))).toBe(true);
    expect(of("artifacts.updated").at(-1)!.artifacts.map((a) => a.name)).toEqual(["plans/other.md"]);
    expect(o.snapshot().messages.at(-1)).toMatchObject({ from: "You", to: "Artifacts", kind: "artifact", text: "You removed artifact plans/deep/feature.md" });
    // The last file goes: its folder goes, the artifacts folder stays.
    o.artifactDeleteRequest("plans/other.md");
    expect(existsSync(join(root, "plans"))).toBe(false);
    expect(existsSync(root)).toBe(true);
    expect(readdirSync(root)).toEqual([]);
    // The index is clean.
    expect(((o as any).store as any).allArtifacts()).toEqual([]);
    expect(((o as any).store as any).allArtifactAccess().filter((r: any) => r.name === "plans/deep/feature.md")).toEqual([]);
  });

  test("the name guard and a missing file", () => {
    o.openProject(project);
    writeFileSync(join(project, "secret.txt"), "keep");
    expect(() => o.artifactDeleteRequest("../../secret.txt")).toThrow(/\.\./);
    expect(() => o.artifactDeleteRequest("/etc/passwd")).toThrow(/absolute/);
    expect(() => o.artifactDeleteRequest("nope.md")).toThrow(/no artifact/);
    expect(() => o.artifactDeleteRequest("")).toThrow();
    put("dir/a.md");
    expect(() => o.artifactDeleteRequest("dir")).toThrow(/no artifact/); // a folder is not an artifact
    expect(readFileSync(join(project, "secret.txt"), "utf8")).toBe("keep");
  });
});

describe("default account", () => {
  const toml = () => join(project, ".metal", "project.toml");

  test("setAccountToml replaces, inserts before the first table, appends, and keeps the rest", () => {
    expect(setAccountToml('# mine\naccount = "me"\n\n[limits]\nmax_depth = 2\n', "other")).toBe('# mine\naccount = "other"\n\n[limits]\nmax_depth = 2\n');
    expect(setAccountToml("# mine\n[limits]\nmax_depth = 2\n", "other")).toBe('# mine\naccount = "other"\n\n[limits]\nmax_depth = 2\n');
    expect(setAccountToml("# only a comment\n", "other")).toBe('# only a comment\naccount = "other"\n');
    expect(setAccountToml("", "other")).toBe('account = "other"\n');
    // An account line inside a table is not the top-level one.
    expect(setAccountToml('[roles]\naccount = "inner"\n', "other")).toBe('account = "other"\n\n[roles]\naccount = "inner"\n');
  });

  test("project.account.set rewrites the file, keeps [limits] and comments, tells the app and checks the account", async () => {
    mkdirSync(join(project, ".metal"));
    writeFileSync(toml(), '# project settings\naccount = "me"\n\n# limits below\n[limits]\nmax_depth = 2 # keep\n\n[limits.max_concurrent_by_account]\nme = 1\n');
    const probed: string[] = [];
    o.shutdown();
    events = [];
    o = new Orchestrator((e) => events.push(e), {
      probe: async (a, state) => {
        probed.push(a.name);
        state.ok = true;
      },
    });
    expect(o.openProject(project).defaultAccount).toBe("me");
    await Bun.sleep(30);
    probed.length = 0;
    expect(o.projectAccountSet("other")).toEqual({});
    expect(readFileSync(toml(), "utf8")).toBe('# project settings\naccount = "other"\n\n# limits below\n[limits]\nmax_depth = 2 # keep\n\n[limits.max_concurrent_by_account]\nme = 1\n');
    expect(of("project.updated")).toEqual([{ event: "project.updated", defaultAccount: "other" }]);
    expect(o.snapshot().defaultAccount).toBe("other");
    await Bun.sleep(30);
    expect(probed).toEqual(["other"]);
    expect(o.snapshot().limits.maxDepth).toBe(2);
  });

  test("it creates the file when missing and refuses an unknown account", () => {
    o.openProject(project);
    expect(existsSync(toml())).toBe(false);
    expect(() => o.projectAccountSet("ghost")).toThrow(/not a configured account/);
    expect(existsSync(toml())).toBe(false);
    o.projectAccountSet("other");
    expect(readFileSync(toml(), "utf8")).toBe('account = "other"\n');
    expect(o.snapshot().defaultAccount).toBe("other");
  });
});

describe("wait cycle count", () => {
  const a = { id: "a1", name: "A" };
  const b = { id: "a2", name: "B" };

  test("a cycle is counted and reported, a budget refusal is not", () => {
    const seen: number[] = [];
    const router = new Router({ maxPerPair: 1, onCycleRefused: (n) => seen.push(n) });
    expect(router.waitCyclesRefused).toBe(0);
    router.ask(a, b, "one");
    expect(() => router.ask(b, a, "back")).toThrow(/deadlock/);
    expect(router.waitCyclesRefused).toBe(1);
    expect(() => router.ask(b, a, "again")).toThrow(/deadlock/);
    expect(seen).toEqual([1, 2]);
    // The pair budget (1) is used up: refused for the budget, not counted.
    expect(() => router.ask(a, b, "two")).toThrow(/already asked/);
    expect(router.waitCyclesRefused).toBe(2);
    expect(() => router.ask(a, a, "me")).toThrow(/yourself/);
    expect(router.waitCyclesRefused).toBe(2);
    router.dispose();
  });

  test("the orchestrator puts the count in the snapshot and sends router.updated", () => {
    o.openProject(project);
    expect(o.snapshot().waitCyclesRefused).toBe(0);
    const router = (o as any).router as Router;
    router.ask(a, b, "x");
    expect(() => router.ask(b, a, "y")).toThrow();
    expect(of("router.updated")).toEqual([{ event: "router.updated", waitCyclesRefused: 1 }]);
    expect(o.snapshot().waitCyclesRefused).toBe(1);
  });
});

test("the round B fixtures parse", () => {
  const dir = resolve(import.meta.dir, "..", "..", "fixtures", "protocol");
  const read = (f: string) => JSON.parse(readFileSync(join(dir, f), "utf8"));
  for (const f of ["request.task_create.json", "request.task_update.json", "request.task_delete.json", "request.tasks_clear_done.json", "request.artifact_delete.json", "request.project_account_set.json"]) {
    expect(Request.safeParse(read(f)).success, f).toBe(true);
  }
  expect(Request.parse(read("request.task_update.json"))).toMatchObject({ method: "task.update", params: { id: 3, title: null, status: "doing" } });
  for (const f of ["response.tasks_clear_done.json", "response.task_create.json"]) expect(Response.safeParse(read(f)).success, f).toBe(true);
  for (const f of ["event.tasks_removed.json", "event.project_updated.json", "event.router_updated.json"]) expect(EventSchema.safeParse(read(f)).success, f).toBe(true);
  expect(Snapshot.parse(read("response.snapshot.json").result).waitCyclesRefused).toBe(0);
});
