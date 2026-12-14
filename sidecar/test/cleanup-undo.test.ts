import { afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";

let base: string;
let project: string;
let saved: string | undefined;
let o: Orchestrator;
const spies: { mockRestore(): void }[] = [];
const probe = async (_a: any, state: any) => {
  state.ok = true;
  state.checked = true;
};
const make = () => new Orchestrator(() => {}, { probe });
const store = () => (o as any).store;
const rep = "this line is repeated and long enough to count\n";
const mk = (path: string, body: string) => o.memoryWriteRequest("shared", null, path, body, null);
const art = (n: string) => join(project, ".metal", "artifacts", n);
const body = (path: string) => o.memoryReadRequest("shared", null, path).body;
const dup = "# Same\nsome content that is the same in both notes\n";
const long = `# R\n${rep}${rep}${rep}end\n`;

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-cleanupundo-"));
  project = join(base, "project");
  mkdirSync(project);
  mkdirSync(join(base, "config"));
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml");
  spies.push(spyOn(AgentSession.prototype, "start").mockImplementation(() => {}));
  o = make();
  o.openProject(project);
});

afterEach(() => {
  o.shutdown();
  for (const s of spies.splice(0)) s.mockRestore();
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
});

function setup() {
  mk("a.md", dup);
  mk("b.md", dup);
  mk("rep.md", long);
  mkdirSync(join(project, ".metal", "artifacts"), { recursive: true });
  writeFileSync(art("old.md"), "text");
  store().recordArtifactAccess({ name: "old.md", kind: "write", runId: "run-0", agentId: null, agent: "x", at: Date.now() });
  return o.cleanupRunRequest("all", null, "clean", null);
}

describe("cleanup undo", () => {
  test("a cleanup is fully undone", () => {
    const r = setup();
    expect(r.trashed).toBe(2);
    expect(r.changed).toBe(1);
    expect(body("rep.md")).not.toBe(long);
    o.cleanupUndoRequest(r.id!);
    expect(body("rep.md")).toBe(long);
    expect(body("a.md")).toBe(dup);
    expect(body("b.md")).toBe(dup);
    expect(existsSync(art("old.md"))).toBe(true);
    expect(store().trashByCleanup(r.id!)).toEqual([]);
    expect(store().getCleanup(r.id!).undoneAt).not.toBeNull();
  });

  test("undoing twice and unknown ids error", () => {
    const r = setup();
    o.cleanupUndoRequest(r.id!);
    expect(() => o.cleanupUndoRequest(r.id!)).toThrow("That cleanup was already undone");
    expect(() => o.cleanupUndoRequest("nope")).toThrow("That cleanup is not known");
  });

  test("a note edited after the cleanup is skipped, the rest is undone", () => {
    const r = setup();
    mk("rep.md", "edited later\n");
    o.cleanupUndoRequest(r.id!);
    expect(body("rep.md")).toBe("edited later\n");
    expect(body("a.md")).toBe(dup);
    expect(existsSync(art("old.md"))).toBe(true);
  });

  test("everything skipped throws and stays undoable", () => {
    mk("rep.md", long);
    const r = o.cleanupRunRequest("all", null, "clean", null);
    expect(r.changed).toBe(1);
    mk("rep.md", "edited later\n");
    expect(() => o.cleanupUndoRequest(r.id!)).toThrow("Nothing could be undone");
    expect(store().getCleanup(r.id!).undoneAt).toBeNull();
  });

  test("a restore whose path was taken is reported, the rest is undone", () => {
    const r = setup();
    writeFileSync(art("old.md"), "new owner");
    o.cleanupUndoRequest(r.id!);
    expect(body("rep.md")).toBe(long);
    expect(readFileSync(art("old.md"), "utf8")).toBe("new owner");
    expect(store().trashByCleanup(r.id!).length).toBe(1);
  });

  test("old cleanups are pruned at reopen", () => {
    const r = setup();
    store().db.query("UPDATE cleanups SET at = ? WHERE id = ?").run(Date.now() - 31 * 86_400_000, r.id);
    o.shutdown();
    o = make();
    o.openProject(project);
    expect(store().getCleanup(r.id!)).toBeNull();
    expect(store().cleanupChanges(r.id!)).toEqual([]);
  });
});
