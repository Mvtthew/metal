import { afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { startMemory } from "../src/memory";
import { Orchestrator } from "../src/orchestrator";

let base: string;
let project: string;
let saved: string | undefined;
let o: Orchestrator;
let events: any[];
let calls: string[];
const spies: { mockRestore(): void }[] = [];
const probe = async (_a: any, state: any) => {
  state.ok = true;
  state.checked = true;
};
const roles = () => [...(o as any).roles.keys()] as string[];
const mk = (role: string, path: string, body: string) => o.memoryWriteRequest("role", role, path, body, null);
const sharedMk = (path: string, body: string) => o.memoryWriteRequest("shared", null, path, body, null);
const finished = () => events.filter((e) => e.event === "cleanup.finished");
const result = (uuid: string) => ({
  type: "result",
  subtype: "success",
  uuid,
  duration_ms: 500,
  modelUsage: { "claude-haiku-5-5": { inputTokens: 100, outputTokens: 20, cacheReadInputTokens: 0, cacheCreationInputTokens: 0, webSearchRequests: 0, costUSD: 0.001, costBasis: "list" } },
});
const stub = async (_a: any, prompt: string) => {
  calls.push(prompt);
  return { text: JSON.stringify({ files: [], dropped: [] }), result: result(`u${calls.length}`) };
};
const settle = () => new Promise((r) => setTimeout(r, 50));
const settings = (auto: boolean, optimize: boolean) => ((o as any).cleanupSettings = { auto, optimize });
const DUP = "# Dup\nthe same fact about the build\n";
/** Puts an agent in the run, so the next new session rotates it. */
const withAgent = async () => {
  await o.sendToMaster("hello");
};

function open() {
  o = new Orchestrator((e) => events.push(e), { probe, rewrite: stub });
  o.openProject(project);
}

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-auto-cleanup-"));
  project = join(base, "project");
  mkdirSync(join(project, ".metal", "workflows"), { recursive: true });
  mkdirSync(join(base, "config"));
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml");
  spies.push(spyOn(AgentSession.prototype, "start").mockImplementation(() => {}));
  events = [];
  calls = [];
  open();
});

afterEach(() => {
  o.shutdown();
  for (const s of spies.splice(0)) s.mockRestore();
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
});

describe("automatic cleanup", () => {
  test("a new session cleans the finished run: auto trigger, old run id, duplicate trashed", async () => {
    const role = roles()[0]!;
    settings(true, false);
    mk(role, "a.md", DUP);
    mk(role, "b.md", DUP);
    await withAgent();
    const prev = (o as any).store.runId;
    o.newSession();
    const f = finished();
    expect(f.length).toBe(1);
    expect(f[0]).toMatchObject({ trigger: "auto", runId: prev });
    expect(f[0].trashed).toBeGreaterThan(0);
    expect((o as any).store.runId).not.toBe(prev);
  });

  test("with auto off nothing happens", async () => {
    settings(false, true);
    mk(roles()[0]!, "a.md", DUP);
    mk(roles()[0]!, "b.md", DUP);
    await withAgent();
    o.newSession();
    await settle();
    expect(finished()).toEqual([]);
    expect(calls).toEqual([]);
  });

  test("optimize runs only for a role over the budget", async () => {
    const [big, small] = [roles()[0]!, roles()[1]!];
    settings(true, true);
    (o as any).limits.noteBudgetChars = 100;
    mk(big, "a.md", "# A\n" + "alpha fact. ".repeat(20));
    mk(big, "b.md", "# B\n" + "beta thing. ".repeat(20));
    mk(small, "c.md", "# C\nshort\n");
    await withAgent();
    o.newSession();
    await settle();
    expect(calls.length).toBe(1);
    expect(calls[0]).toContain("alpha");
  });

  test("with optimize off the stub is never called", async () => {
    settings(true, false);
    (o as any).limits.noteBudgetChars = 100;
    mk(roles()[0]!, "a.md", "# A\n" + "alpha fact. ".repeat(20));
    await withAgent();
    o.newSession();
    await settle();
    expect(calls).toEqual([]);
  });

  test("a lowered budget changes the injection decision and the optimize trigger", async () => {
    const entries = [{ path: "a.md", title: "A", body: "x".repeat(500) }] as any;
    expect(startMemory("Dev", entries, 0, true, true).injected).toEqual(["a.md"]);
    expect(startMemory("Dev", entries, 0, true, true, 100).injected).toEqual([]);
    settings(true, true);
    mk(roles()[0]!, "a.md", "# A\n" + "z".repeat(500));
    await withAgent();
    o.newSession();
    await settle();
    expect(calls).toEqual([]); // under the default budget
    (o as any).limits.noteBudgetChars = 100;
    await withAgent();
    o.newSession();
    await settle();
    expect(calls.length).toBe(1);
  });

  test("trashDays drives the purge at reopen", () => {
    const role = roles()[0]!;
    const put = () => {
      mk(role, "gone.md", DUP);
      o.trashPutRequest([{ kind: "note", scope: "role", role, path: "gone.md" } as any]);
    };
    const count = () => o.snapshot().trash!.length;
    put();
    expect(count()).toBe(1);
    (o as any).store.database.run("UPDATE trash SET deleted_at = ?", [Date.now() - 5 * 86_400_000]);
    o.shutdown();
    open(); // 30 days: kept
    expect(count()).toBe(1);
    o.shutdown();
    writeFileSync(join(project, ".metal", "project.toml"), "[limits]\ntrash_days = 1\n");
    open();
    expect((o as any).limits.trashDays).toBe(1);
    expect(count()).toBe(0);
  });

  test("a top-level workflow run ending runs the pass; a child run ending does not", async () => {
    settings(true, false);
    writeFileSync(join(project, ".metal", "workflows", "one.yaml"), `steps:\n  - {id: a, title: A, role: ${roles()[0]}, prompt: Do A}\n`);
    await withAgent();
    mk(roles()[0]!, "a.md", DUP);
    mk(roles()[0]!, "b.md", DUP);
    await o.workflowStartRequest("one", "go");
    const runs = (o as any).runs;
    const id = o.snapshot().workflowRuns[0]!.id;
    const before = finished().length;
    runs.runEnded({ run: { parentRunId: "w0", parentStepId: null }, results: new Map() });
    expect(finished().length).toBe(before);
    runs.stop(id);
    expect(finished().length).toBe(before + 1);
    expect(finished().at(-1)).toMatchObject({ trigger: "auto" });
  });

  test("two triggers for the same run within 5 seconds run it once", async () => {
    settings(true, false);
    mk(roles()[0]!, "a.md", DUP);
    mk(roles()[0]!, "b.md", DUP);
    await withAgent();
    (o as any).autoCleanup("run-x");
    (o as any).autoCleanup("run-x");
    expect(finished().length).toBe(1);
  });
});
