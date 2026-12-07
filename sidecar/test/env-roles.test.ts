import { describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { buildEnv, isBillingVariable, loadAccounts } from "../src/env";
import { Event, NoteVersion, Request, Response, Snapshot } from "../src/protocol";
import { builtinRolesDir, loadRoles, parseRole } from "../src/roles";

describe("buildEnv", () => {
  const parent = {
    PATH: "/usr/bin",
    HOME: "/Users/someone",
    ANTHROPIC_API_KEY: "sk-should-never-pass",
    ANTHROPIC_AUTH_TOKEN: "token",
    ANTHROPIC_BASE_URL: "https://elsewhere.example",
    CLAUDE_CODE_USE_BEDROCK: "1",
    CLAUDE_CODE_OAUTH_TOKEN: "oauth",
    CLAUDE_CONFIG_DIR: "/somewhere/else",
    AWS_PROFILE: "prod",
    RANDOM_OTHER: "x",
  };

  test("passes only the allowlist and sets the account's config directory", () => {
    const env = buildEnv("/accounts/work", {}, parent);
    expect(env).toEqual({ PATH: "/usr/bin", HOME: "/Users/someone", CLAUDE_CONFIG_DIR: "/accounts/work" });
  });

  test("no billing variable from the parent survives", () => {
    const env = buildEnv("/accounts/work", {}, parent);
    for (const key of Object.keys(env)) expect(isBillingVariable(key)).toBe(false);
  });

  test("refuses billing variables and a config directory passed as extras", () => {
    expect(() => buildEnv("/a", { ANTHROPIC_API_KEY: "k" }, parent)).toThrow();
    expect(() => buildEnv("/a", { CLAUDE_CODE_USE_VERTEX: "1" }, parent)).toThrow();
    expect(() => buildEnv("/a", { CLAUDE_CONFIG_DIR: "/b" }, parent)).toThrow();
    expect(buildEnv("/a", { MCP_TOOL_TIMEOUT: "1000" }, parent).MCP_TOOL_TIMEOUT).toBe("1000");
  });
});

test("loadAccounts reads accounts.toml", () => {
  const root = mkdtempSync(join(tmpdir(), "metal-cfg-"));
  writeFileSync(join(root, "accounts.toml"), '[accounts.me]\nconfig_dir = "~/somewhere"\n[accounts.job]\nconfig_dir = "/abs/dir"\n');
  const accounts = loadAccounts(root);
  expect(accounts.map((a) => a.name)).toEqual(["me", "job"]);
  expect(accounts[0]!.configDir.endsWith("/somewhere")).toBe(true);
  expect(accounts[0]!.configDir.startsWith("~")).toBe(false);
  expect(accounts[1]!.configDir).toBe("/abs/dir");
});

describe("roles", () => {
  const role = (name: string, extra = "") =>
    `---\nname: ${name}\nmodel: claude-haiku-5-5\n${extra}---\nPrompt for ${name}.\n`;

  test("all nine built-in roles load with their spawn rights and a description", () => {
    const roles = loadRoles(null, { global: "/nonexistent" });
    const spawns: Record<string, string[]> = {
      master: ["leader", "explorer", "planner", "websearch", "webchrome"],
      leader: ["explorer", "planner", "developer", "reviewer", "tester", "websearch"],
      explorer: [],
      planner: [],
      developer: [],
      reviewer: [],
      tester: [],
      websearch: [],
      webchrome: [],
    };
    expect([...roles.keys()].sort()).toEqual(Object.keys(spawns).sort());
    for (const [name, can] of Object.entries(spawns)) {
      const r = roles.get(name)!;
      expect(r.source).toBe("builtin");
      expect([...r.canSpawn].sort()).toEqual([...can].sort());
      expect(r.description.length).toBeGreaterThan(0);
    }
    expect(roles.get("webchrome")!.mcpServers).toEqual([{ name: "chrome-devtools", optional: false }]);
  });

  test("description defaults to an empty string and is trimmed", () => {
    expect(parseRole(role("a"), "a.md", "project").description).toBe("");
    expect(parseRole(role("a", 'description: "  Does a thing.  "\n'), "a.md", "project").description).toBe("Does a thing.");
  });

  test("the built-in roles load and reference each other correctly", () => {
    const roles = loadRoles(null, { global: "/nonexistent" });
    expect(roles.has("master")).toBe(true);
    expect(roles.get("master")!.canSpawn).toContain("explorer");
    expect(roles.get("explorer")!.canSpawn).toEqual([]);
    expect(roles.get("explorer")!.tools).not.toContain("Edit");
    expect(builtinRolesDir().endsWith("/roles")).toBe(true);
  });

  test("project overrides global, global overrides built-in", () => {
    const base = mkdtempSync(join(tmpdir(), "metal-roles-"));
    const builtin = join(base, "builtin");
    const global = join(base, "global");
    const project = join(base, "project");
    for (const d of [builtin, global, join(project, ".metal", "roles")]) mkdirSync(d, { recursive: true });
    writeFileSync(join(builtin, "a.md"), role("a", "effort: low\n"));
    writeFileSync(join(builtin, "b.md"), role("b"));
    writeFileSync(join(global, "a.md"), role("a", "effort: high\n"));
    writeFileSync(join(project, ".metal", "roles", "b.md"), role("b", "effort: max\n"));
    const roles = loadRoles(project, { builtin, global });
    expect(roles.get("a")!.effort).toBe("high");
    expect(roles.get("a")!.source).toBe("global");
    expect(roles.get("b")!.effort).toBe("max");
    expect(roles.get("b")!.source).toBe("project");
  });

  test("bad role files are rejected with the file name", () => {
    expect(() => parseRole("no frontmatter", "x.md", "builtin")).toThrow(/x\.md/);
    expect(() => parseRole("---\nname: a\nmodel: m\nunknown_key: 1\n---\nP\n", "x.md", "builtin")).toThrow(/x\.md/);
    expect(() => parseRole("---\nname: a\nmodel: m\n---\n", "x.md", "builtin")).toThrow(/no prompt/);
    const base = mkdtempSync(join(tmpdir(), "metal-roles-"));
    writeFileSync(join(base, "a.md"), role("a", "can_spawn: [ghost]\n"));
    expect(() => loadRoles(null, { builtin: base, global: "/nonexistent" })).toThrow(/ghost/);
  });
});

test("every protocol fixture parses", () => {
  const dir = resolve(import.meta.dir, "..", "..", "fixtures", "protocol");
  const files = readdirSync(dir).filter((f) => f.endsWith(".json"));
  expect(files.length).toBeGreaterThan(0);
  for (const f of files) {
    const value = JSON.parse(readFileSync(join(dir, f), "utf8"));
    const schema = f.startsWith("request.") ? Request : f.startsWith("response.") ? Response : Event;
    const parsed = schema.safeParse(value);
    if (!parsed.success) throw new Error(`${f}: ${parsed.error.message}`);
  }
  for (const f of ["event.artifacts_updated.json", "event.message_logged_artifact.json", "request.artifact_read.json", "response.artifact_read.json", "request.memory_history.json", "response.memory_history.json"]) expect(files, f).toContain(f);
  const history = JSON.parse(readFileSync(join(dir, "response.memory_history.json"), "utf8"));
  const versions = NoteVersion.array().parse(history.result.versions);
  expect(versions.length).toBeGreaterThan(0);
  const snapshot = JSON.parse(readFileSync(join(dir, "response.snapshot.json"), "utf8"));
  expect(Snapshot.parse(snapshot.result).artifacts.length).toBeGreaterThan(0);
});

describe("default roles for notes, tasks and worktrees", () => {
  const roles = loadRoles(null, { global: "/nonexistent" });
  test("every role can read, write and search notes and list and update tasks", () => {
    for (const role of roles.values()) {
      for (const t of ["memory_read", "memory_write", "memory_search", "task_list", "task_update"]) expect(role.metalTools as string[], `${role.name} ${t}`).toContain(t);
      expect(role.metalTools.includes("task_create" as never), role.name).toBe(["master", "leader", "planner"].includes(role.name));
    }
  });
  test("every role has the three artifact tools", () => {
    for (const role of roles.values()) for (const t of ["artifact_put", "artifact_get", "artifact_list"]) expect(role.metalTools as string[], `${role.name} ${t}`).toContain(t);
    for (const name of ["planner", "explorer"]) expect(roles.get(name)!.prompt, name).toContain("artifact_put");
  });
  test("developer works in a worktree and may use the git commands it needs; the others do not", () => {
    const dev = roles.get("developer")!;
    expect(dev.isolation).toBe("worktree");
    for (const rule of ["Bash(git add *)", "Bash(git commit *)", "Bash(git status *)", "Bash(git diff *)", "Bash(git log *)"]) expect(dev.allowedTools).toContain(rule);
    for (const r of roles.values()) if (r.name !== "developer") expect(r.isolation, r.name).not.toBe("worktree");
    expect(roles.get("leader")!.prompt).toContain("in_worktree_of");
  });
});
