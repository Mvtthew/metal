import { afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";

let base: string;
let project: string;
let saved: string | undefined;
let o: Orchestrator;
let events: any[];
let rewrite: (account: any, prompt: string) => Promise<{ text: string; result: unknown }>;
const spies: { mockRestore(): void }[] = [];
const probe = async (_a: any, state: any) => {
  state.ok = true;
  state.checked = true;
};
const store = () => (o as any).store;
const roles = () => [...(o as any).roles.keys()] as string[];
const mk = (role: string, path: string, body: string) => o.memoryWriteRequest("role", role, path, body, null);
const read = (role: string, path: string) => o.memoryReadRequest("role", role, path).body;
const file = (role: string, path: string) => join(project, ".metal", "memory", "roles", role, path);
const answer = (files: { path: string; body: string }[], dropped: { path: string; reason: string }[] = []) => JSON.stringify({ files, dropped });
const result = (uuid: string) => ({
  type: "result",
  subtype: "success",
  uuid,
  duration_ms: 500,
  modelUsage: { "claude-haiku-5-5": { inputTokens: 100, outputTokens: 20, cacheReadInputTokens: 0, cacheCreationInputTokens: 0, webSearchRequests: 0, costUSD: 0.001, costBasis: "list" } },
});
const A = "# A\nfact one about the build\n";
const B = "# B\nfact two about the tests\n";
const C = "# C\nfact three about releases\n";
const MERGED = "# Merged\nbuild, tests, releases\n";
const merge3 = (uuid = "u1") => async () => ({
  text: answer([{ path: "merged.md", body: MERGED }], [{ path: "a.md", reason: "merged into merged.md" }, { path: "b.md", reason: "merged into merged.md" }, { path: "c.md", reason: "merged into merged.md" }]),
  result: result(uuid),
});
const usageRows = () => store().database.query("SELECT * FROM usage_turns").all() as any[];

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-optimize-"));
  project = join(base, "project");
  mkdirSync(project);
  mkdirSync(join(base, "config"));
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml");
  spies.push(spyOn(AgentSession.prototype, "start").mockImplementation(() => {}));
  events = [];
  rewrite = merge3();
  o = new Orchestrator((e) => events.push(e), { probe, rewrite: (a, p) => rewrite(a, p) });
  o.openProject(project);
});

afterEach(() => {
  o.shutdown();
  for (const s of spies.splice(0)) s.mockRestore();
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
});

function three(role: string) {
  mk(role, "a.md", A);
  mk(role, "b.md", B);
  mk(role, "c.md", C);
}

describe("optimize", () => {
  test("three notes merge into one and the cleanup is undone", async () => {
    const role = roles()[0]!;
    three(role);
    const r = await o.cleanupRunRequest("role", role, "optimize", null);
    expect(r.id).not.toBeNull();
    expect(r.trashed).toBe(3);
    expect(r.changed).toBe(1);
    expect(r.savedChars).toBe(A.length + B.length + C.length - MERGED.length);
    expect(read(role, "merged.md")).toBe(MERGED);
    for (const p of ["a.md", "b.md", "c.md"]) expect(existsSync(file(role, p))).toBe(false);
    expect(store().trashByCleanup(r.id).length).toBe(3);
    const fin = events.filter((e) => e.event === "cleanup.finished");
    expect(fin.length).toBe(1);
    expect(fin[0].mode).toBe("optimize");
    expect(fin[0].id).toBe(r.id);
    expect(usageRows().length).toBe(1);
    o.cleanupUndoRequest(r.id!);
    expect(read(role, "a.md")).toBe(A);
    expect(read(role, "b.md")).toBe(B);
    expect(read(role, "c.md")).toBe(C);
    expect(existsSync(file(role, "merged.md"))).toBe(false);
    expect(store().cleanupChanges(r.id).length).toBe(1);
  });

  test("a pinned note is never changed, even if the model returns it", async () => {
    const role = roles()[0]!;
    three(role);
    o.pinSetRequest({ kind: "note", scope: "role", role, path: "a.md" } as any, true);
    rewrite = async () => ({ text: answer([{ path: "a.md", body: "# A\nx\n" }]), result: result("u2") });
    await expect(o.cleanupRunRequest("role", role, "optimize", null)).rejects.toThrow("Optimize made no changes");
    expect(read(role, "a.md")).toBe(A);
    expect(read(role, "b.md")).toBe(B);
  });

  test("items limits what may change", async () => {
    const role = roles()[0]!;
    three(role);
    let prompt = "";
    rewrite = async (_a, p) => {
      prompt = p;
      return { text: answer([{ path: "bc.md", body: "# BC\nb c\n" }], [{ path: "b.md", reason: "merged" }, { path: "c.md", reason: "merged" }]), result: result("u3") };
    };
    const r = await o.cleanupRunRequest("role", role, "optimize", [
      { kind: "note", scope: "role", role, path: "b.md" },
      { kind: "note", scope: "role", role, path: "c.md" },
    ] as any);
    expect(prompt).toContain("pinned: yes");
    expect(r.trashed).toBe(2);
    expect(read(role, "a.md")).toBe(A);
    expect(existsSync(file(role, "b.md"))).toBe(false);
    expect(read(role, "bc.md")).toBe("# BC\nb c\n");
  });

  test("invalid JSON throws and changes nothing", async () => {
    const role = roles()[0]!;
    three(role);
    rewrite = async () => ({ text: "sorry, no", result: result("u4") });
    await expect(o.cleanupRunRequest("role", role, "optimize", null)).rejects.toThrow("Optimize made no changes");
    expect(read(role, "a.md")).toBe(A);
    expect(events.filter((e) => e.event === "cleanup.finished")).toEqual([]);
  });

  test("a note written during the call aborts the scope", async () => {
    const role = roles()[0]!;
    three(role);
    rewrite = async () => {
      writeFileSync(file(role, "d.md"), "# D\nnew\n");
      return merge3("u5")();
    };
    await expect(o.cleanupRunRequest("role", role, "optimize", null)).rejects.toThrow("notes changed while optimizing; nothing was applied");
    expect(read(role, "a.md")).toBe(A);
    expect(existsSync(file(role, "merged.md"))).toBe(false);
  });

  test("a second concurrent call is refused", async () => {
    const role = roles()[0]!;
    three(role);
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    rewrite = async () => {
      await gate;
      return merge3("u6")();
    };
    const first = o.cleanupRunRequest("role", role, "optimize", null);
    await expect(o.cleanupRunRequest("role", role, "optimize", null)).rejects.toThrow("Optimize is already running");
    release();
    expect((await first).trashed).toBe(3);
  });

  test("all continues past one failing scope and records usage once per call", async () => {
    const [r1, r2] = roles();
    expect(r2).toBeDefined();
    mk(r1!, "a.md", A);
    mk(r1!, "b.md", B);
    mk(r2!, "a.md", A);
    mk(r2!, "b.md", B);
    let n = 0;
    rewrite = async (_a, p) => {
      n++;
      if (p.includes(`notes of the role ${r1}`)) return { text: "garbage", result: result("f1") };
      return { text: answer([{ path: "ab.md", body: "# AB\nboth\n" }], [{ path: "a.md", reason: "merged" }, { path: "b.md", reason: "merged" }]), result: result("f2") };
    };
    const r = await o.cleanupRunRequest("all", null, "optimize", null);
    expect(n).toBe(2);
    expect(r.trashed).toBe(2);
    expect(read(r1!, "a.md")).toBe(A);
    expect(read(r2!, "ab.md")).toBe("# AB\nboth\n");
    expect(usageRows().length).toBe(2);
    expect(events.filter((e) => e.event === "cleanup.finished").length).toBe(1);
  });

  test("artifacts cannot be optimized", () => {
    expect(() => o.cleanupRunRequest("artifacts", null, "optimize", null)).toThrow("Artifacts cannot be optimized");
  });
});
