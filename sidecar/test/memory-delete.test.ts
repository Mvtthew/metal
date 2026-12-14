import { afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { INJECT_LIMIT_CHARS } from "../src/memory";
import { Orchestrator } from "../src/orchestrator";
import type { Event } from "../src/protocol";

let base: string;
let project: string;
let saved: string | undefined;
let events: Event[];
let o: Orchestrator;
const spies: { mockRestore(): void }[] = [];
const probe = async (_a: any, state: any) => {
  state.ok = true;
  state.checked = true;
};
const agent = (tools: string[] = ["memory_write", "memory_delete"]) => ({ info: { id: "a1", name: "Dev" }, role: { name: "developer", metalTools: tools } }) as any;
const store = () => (o as any).store;

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-memdel-"));
  project = join(base, "project");
  mkdirSync(project);
  mkdirSync(join(base, "config"));
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml");
  spies.push(spyOn(AgentSession.prototype, "start").mockImplementation(() => {}));
  events = [];
  o = new Orchestrator((e) => events.push(e), { probe });
  o.openProject(project);
});

afterEach(() => {
  o.shutdown();
  for (const s of spies.splice(0)) s.mockRestore();
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
});

describe("memory_delete", () => {
  test("moves the note to the trash under the agent's name", () => {
    o.memoryWriteRequest("shared", null, "a.md", "# A\nbody", null);
    expect(o.memoryDelete(agent(), "shared", "a.md")).toBe("Deleted a.md. The user can restore it from the trash.");
    expect(existsSync(join(project, ".metal", "memory", "a.md"))).toBe(false);
    const row = store().allTrash().find((r: any) => r.path === "a.md");
    expect(row.by).toBe("Dev");
    expect(row.reason).toBe("deleted by agent");
    expect(events.some((e) => e.event === "trash.updated")).toBe(true);
  });

  test("errors for a missing note", () => {
    expect(() => o.memoryDelete(agent(), "shared", "nope.md")).toThrow(/no note/);
  });

  test("errors for a pinned note and leaves it", () => {
    o.memoryWriteRequest("shared", null, "a.md", "# A", null);
    store().setPin({ kind: "note", scope: "shared", role: null, path: "a.md" }, true);
    expect(() => o.memoryDelete(agent(), "shared", "a.md")).toThrow("a.md is pinned by the user and cannot be deleted");
    expect(o.memoryRead(agent(), "shared", "a.md")).toContain("# A");
  });
});

describe("memory_write budget warning", () => {
  test("no warning under the limit", () => {
    expect(o.memoryWrite(agent(), "shared", "a.md", "# A")).toBe("Saved a.md (3 characters).");
  });

  test("warns over the limit with the totals", () => {
    const big = "x".repeat(INJECT_LIMIT_CHARS + 10);
    const out = o.memoryWrite(agent(), "shared", "big.md", big);
    expect(out).toContain(`Saved big.md (${big.length} characters).\n`);
    expect(out).toContain(`these notes now total ${big.length} characters, over the ${INJECT_LIMIT_CHARS} limit.`);
    expect(out).toContain("(memory_delete)");
  });

  test("leaves out the memory_delete clause without that tool", () => {
    const out = o.memoryWrite(agent(["memory_write"]), "shared", "big.md", "x".repeat(INJECT_LIMIT_CHARS + 1));
    expect(out).toContain("Merge or shorten notes (memory_write) before adding more.");
    expect(out).not.toContain("memory_delete");
  });
});
