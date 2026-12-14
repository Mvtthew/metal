import { afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { Event as EventSchema, type Event } from "../src/protocol";
import { trashArtifact } from "../src/trash";

let base: string;
let project: string;
let saved: string | undefined;
let events: Event[];
let o: Orchestrator;
const spies: { mockRestore(): void }[] = [];
const agent = { info: { id: "a1", name: "Master" } } as any;
const probe = async (_a: any, state: any) => {
  state.ok = true;
  state.checked = true;
};
const make = () => new Orchestrator((e) => events.push(e), { probe });
const note = (path: string) => ({ kind: "note" as const, scope: "shared" as const, role: null, path });
const art = (path: string) => ({ kind: "artifact" as const, scope: null, role: null, path });
const store = () => (o as any).store;
const of = <K extends Event["event"]>(kind: K) => events.filter((e) => e.event === kind) as Extract<Event, { event: K }>[];

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-trashreq-"));
  project = join(base, "project");
  mkdirSync(project);
  mkdirSync(join(base, "config"));
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml");
  spies.push(spyOn(AgentSession.prototype, "start").mockImplementation(() => {}));
  events = [];
  o = make();
  o.openProject(project);
});

afterEach(() => {
  // artifactPut with the fake agent logs a message without a sender; those are not valid events.
  for (const e of events) if (e.event !== "message.logged" || e.message.from !== undefined) EventSchema.parse(e);
  o.shutdown();
  for (const s of spies.splice(0)) s.mockRestore();
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
});

describe("trash requests", () => {
  test("trash a note and an artifact, then restore both", () => {
    o.memoryWriteRequest("shared", null, "a.md", "# A\nbody", null);
    o.artifactPut(agent, "plan.md", "hello", undefined);
    events = [];
    expect(o.trashPutRequest([note("a.md"), art("plan.md"), note("missing.md")])).toEqual({ trashed: 2 });
    let snap = o.snapshot();
    expect(snap.notes).toEqual([]);
    expect(snap.artifacts).toEqual([]);
    expect(snap.trash!.map((t) => t.path).sort()).toEqual(["a.md", "plan.md"]);
    expect(snap.trash![0]).toMatchObject({ by: "You", reason: "deleted", cleanupId: null });
    expect(snap.trash![0]).not.toHaveProperty("body");
    expect(of("trash.updated").at(-1)!.trash).toHaveLength(2);
    expect(snap.messages.at(-1)!.text).toBe("You removed 2 items");

    events = [];
    const ids = snap.trash!.map((t) => t.id);
    expect(o.trashRestoreRequest(ids)).toEqual({ restored: 2, failed: [] });
    snap = o.snapshot();
    expect(snap.trash).toEqual([]);
    expect(snap.notes.map((n) => n.path)).toEqual(["a.md"]);
    expect(snap.notes[0]!.writers.at(-1)!.name).toBe("You");
    expect(snap.artifacts.map((a) => a.name)).toEqual(["plan.md"]);
    expect(of("trash.updated").at(-1)!.trash).toEqual([]);
    expect(of("memory.updated")).toHaveLength(1);
    expect(store().noteVersions("shared", null, "a.md")[0].body).toBe("# A\nbody");
  });

  test("restore is refused when the path was rewritten meanwhile", () => {
    o.memoryWriteRequest("shared", null, "a.md", "old", null);
    o.artifactPut(agent, "plan.md", "old", undefined);
    o.trashPutRequest([note("a.md"), art("plan.md")]);
    o.memoryWriteRequest("shared", null, "a.md", "new", null);
    o.artifactPut(agent, "plan.md", "new", undefined);
    const ids = o.snapshot().trash!.map((t) => t.id);
    const r = o.trashRestoreRequest(ids);
    expect(r.restored).toBe(0);
    expect(r.failed.map((f) => f.id).sort()).toEqual([...ids].sort());
    expect(r.failed[0]!.error).toMatch(/already exists/);
    expect(o.snapshot().trash).toHaveLength(2);
  });

  test("artifactDeleteRequest lands in the trash", () => {
    o.artifactPut(agent, "plan.md", "hello", undefined);
    expect(o.artifactDeleteRequest("plan.md")).toEqual({});
    expect(o.snapshot().trash!.map((t) => t.path)).toEqual(["plan.md"]);
    expect(o.snapshot().messages.at(-1)!.text).toBe("You removed artifact plan.md");
  });

  test("pin shows in the lists and is dropped when the item is trashed", () => {
    o.memoryWriteRequest("shared", null, "a.md", "x", null);
    o.artifactPut(agent, "plan.md", "x", undefined);
    expect(o.snapshot().notes[0]!.pinned).toBe(false);
    o.pinSetRequest(note("a.md"), true);
    o.pinSetRequest(art("plan.md"), true);
    expect(o.snapshot().notes[0]!.pinned).toBe(true);
    expect(o.snapshot().artifacts[0]!.pinned).toBe(true);
    expect(() => o.pinSetRequest(note("nope.md"), true)).toThrow();
    o.trashPutRequest([note("a.md"), art("plan.md")]);
    expect(store().allPins()).toEqual([]);
    o.pinSetRequest(art("plan.md"), false);
  });

  test("empty clears the trash", () => {
    o.artifactPut(agent, "plan.md", "x", undefined);
    o.trashPutRequest([art("plan.md")]);
    events = [];
    expect(o.trashEmptyRequest()).toEqual({});
    expect(o.snapshot().trash).toEqual([]);
    expect(of("trash.updated").at(-1)!.trash).toEqual([]);
  });

  test("reopening purges rows older than 30 days", () => {
    o.artifactPut(agent, "old.md", "x", undefined);
    o.artifactPut(agent, "new.md", "x", undefined);
    const day = 86_400_000;
    trashArtifact(project, store(), "old.md", { by: "You", reason: "deleted", now: Date.now() - 31 * day });
    trashArtifact(project, store(), "new.md", { by: "You", reason: "deleted", now: Date.now() - 29 * day });
    o.shutdown();
    events = [];
    o = make();
    o.openProject(project);
    expect(o.snapshot().trash!.map((t) => t.path)).toEqual(["new.md"]);
    expect(of("trash.updated").at(-1)!.trash).toHaveLength(1);
    expect(existsSync(join(project, ".metal", "artifacts", "old.md"))).toBe(false);
  });
});
