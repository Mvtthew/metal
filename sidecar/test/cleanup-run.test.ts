import { afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { Event as EventSchema, type Event } from "../src/protocol";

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

const rep = "this line is repeated and long enough to count\n";
const mk = (path: string, body: string, role: string | null = null) => o.memoryWriteRequest(role ? "role" : "shared", role, path, body, null);

describe("cleanup run", () => {
  test("trashes empty and duplicate notes, rewrites repeated lines, skips pinned", () => {
    mk("empty.md", "   \n");
    mk("a.md", "# Same\nsome content that is the same in both notes\n");
    mk("b.md", "# Same\nsome content that is the same in both notes\n");
    mk("pinned-dup.md", "# Same\nsome content that is the same in both notes\n");
    o.pinSetRequest(note("pinned-dup.md"), true);
    mk("rep.md", `# R\n${rep}${rep}${rep}end\n`);
    events = [];
    const r = o.cleanupRunRequest("shared", null, "clean", null);
    expect(r.id).not.toBeNull();
    expect(r.trashed).toBe(3);
    expect(r.changed).toBe(1);
    expect(r.savedChars).toBeGreaterThan(0);
    const fin = of("cleanup.finished");
    expect(fin.length).toBe(1);
    expect(fin[0]!.id).toBe(r.id!);
    expect(fin[0]!.trigger).toBe("manual");
    const trash = store().allTrash();
    expect(trash.length).toBe(3);
    for (const t of trash) {
      expect(t.cleanupId).toBe(r.id);
      expect(t.by).toBe("Cleanup");
      expect(t.reason.length).toBeGreaterThan(0);
    }
    const paths = o.snapshot().notes.map((n) => n.path).sort();
    expect(paths).toContain("pinned-dup.md");
    expect(paths).toContain("rep.md");
    expect(paths).not.toContain("empty.md");
    expect(store().noteVersions("shared", null, "rep.md").length).toBe(2);
    expect(store().noteVersions("shared", null, "rep.md")[0].agent).toBe("Cleanup");
  });

  test("items limit the action", () => {
    mk("e1.md", "");
    mk("e2.md", "");
    const r = o.cleanupRunRequest("all", null, "clean", [note("e1.md")]);
    expect(r.trashed).toBe(1);
    expect(o.snapshot().notes.map((n) => n.path)).toEqual(["e2.md"]);
  });

  test("target role touches only that role", () => {
    mk("e.md", "");
    mk("e.md", "", "developer");
    const r = o.cleanupRunRequest("role", "developer", "clean", null);
    expect(r.trashed).toBe(1);
    expect(o.snapshot().notes.map((n) => n.scope)).toEqual(["shared"]);
    expect(() => o.cleanupRunRequest("role", "nope", "clean", null)).toThrow();
  });

  test("artifacts from a finished run are trashed, pinned ones are not", () => {
    for (const n of ["results/a.md", "results/b.md"]) {
      mkdirSync(join(project, ".metal", "artifacts", "results"), { recursive: true });
      writeFileSync(join(project, ".metal", "artifacts", n), "text");
      store().recordArtifactAccess({ name: n, kind: "write", runId: "run-0", agentId: null, agent: "x", at: Date.now() });
    }
    o.pinSetRequest(art("results/b.md"), true);
    const r = o.cleanupRunRequest("artifacts", null, "clean", null);
    expect(r.trashed).toBe(1);
    expect(o.snapshot().artifacts.map((a) => a.name)).toEqual(["results/b.md"]);
  });

  test("nothing to do: id null and no event", () => {
    mk("ok.md", "# Fine\nunique text");
    events = [];
    expect(o.cleanupRunRequest("all", null, "clean", null)).toEqual({ id: null, trashed: 0, changed: 0, savedChars: 0 });
    expect(of("cleanup.finished")).toEqual([]);
  });

  test("stale for a missing file in backticks, not when pinned", () => {
    mk("s.md", "see `src/gone.ts` for details");
    expect(o.snapshot().notes[0]!.stale).toBe(true);
    o.pinSetRequest(note("s.md"), true);
    expect(o.snapshot().notes[0]!.stale).toBeFalsy();
  });

  test("optimize with nothing to rewrite changes nothing", async () => {
    expect((await o.cleanupRunRequest("all", null, "optimize", null)).id).toBeNull();
  });
});
