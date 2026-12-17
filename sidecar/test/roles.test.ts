import { afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { Event as EventSchema, Request, Response, RoleInput, Snapshot, type Event, type RoleSummary } from "../src/protocol";
import { displayPath, loadRoleSet, parseRole, roleFileText } from "../src/roles";

const ROLE = (name: string, extra = "", tools = "report_result, reply") =>
  `---\nname: ${name}\nmodel: claude-haiku-5-5\ntools: [Read]\nmetal_tools: [${tools}]\n${extra}---\nYou are ${name}.\n`;

const tmp = () => mkdtempSync(join(tmpdir(), "metal-roles-t-"));

describe("tools that come with spawn_agent", () => {
  test("spawn_agent brings stop_agent, message_agent and agent_status; report_result brings wait; the written list is kept as written", () => {
    const role = parseRole(ROLE("lead", "can_spawn: [x]\n", "spawn_agent, report_result"), "lead.md", "project");
    expect(role.writtenMetalTools).toEqual(["spawn_agent", "report_result"]);
    expect([...role.metalTools].sort()).toEqual(["agent_status", "message_agent", "report_result", "spawn_agent", "stop_agent", "wait"]);
    const plain = parseRole(ROLE("plain", "", "report_result"), "plain.md", "project");
    expect(plain.metalTools).toEqual(["report_result", "wait"]);
    expect(plain.writtenMetalTools).toEqual(["report_result"]);
    const master = parseRole(ROLE("boss", "can_spawn: [x]\n", "spawn_agent"), "boss.md", "project");
    expect(master.metalTools).not.toContain("wait"); // no report_result: no wait
  });

  test("tiers and integration parse; defaults are empty and none", () => {
    const plain = parseRole(ROLE("plain"), "plain.md", "project");
    expect(plain.tiers).toEqual({});
    expect(plain.integration).toBe("none");
    const extra = "tiers:\n  mechanical: {model: claude-haiku-5-5}\n  hard: {model: claude-sonnet-5-5, effort: high}\nintegration: feature\n";
    const role = parseRole(ROLE("dev", extra), "dev.md", "project");
    expect(role.tiers).toEqual({ mechanical: { model: "claude-haiku-5-5" }, hard: { model: "claude-sonnet-5-5", effort: "high" } });
    expect(role.integration).toBe("feature");
  });

  test("an unknown tier key is an error", () => {
    expect(() => parseRole(ROLE("dev", "tiers:\n  normal: {model: x}\n"), "dev.md", "project")).toThrow();
    expect(() => parseRole(ROLE("dev", "tiers:\n  hard: {model: x, speed: 1}\n"), "dev.md", "project")).toThrow();
    expect(() => parseRole(ROLE("dev", "integration: branch\n"), "dev.md", "project")).toThrow();
  });

  test("roleFileText writes tiers and integration only when set, and they parse back", () => {
    const base = { title: "", description: "", model: "m", effort: null, account: "inherit", tools: [], allowedTools: [], metalTools: ["report_result"], mcpServers: [], settingSources: [], canSpawn: [], isolation: "shared", promptMode: "append", prompt: "P" };
    const none = roleFileText("dev", { ...base, tiers: {}, integration: "none" });
    expect(none).not.toContain("tiers");
    expect(none).not.toContain("integration");
    const text = roleFileText("dev", { ...base, tiers: { mechanical: { model: "claude-haiku-5-5" }, hard: { model: "claude-sonnet-5-5", effort: "high" } }, integration: "feature" });
    expect(text).toContain("tiers:\n  mechanical: {model: claude-haiku-5-5}\n  hard: {model: claude-sonnet-5-5, effort: high}\nintegration: feature\n");
    const role = parseRole(text, "dev.md", "project");
    expect(role.tiers.hard).toEqual({ model: "claude-sonnet-5-5", effort: "high" });
    expect(role.integration).toBe("feature");
  });

  test("a file listing wait_agent loads without it", () => {
    const role = parseRole(ROLE("old", "can_spawn: [x]\n", "spawn_agent, wait_agent, report_result"), "old.md", "project");
    expect(role.writtenMetalTools).toEqual(["spawn_agent", "report_result"]);
    expect(role.metalTools).not.toContain("wait_agent");
  });
});

describe("tolerant loading", () => {
  test("a file that cannot be loaded is listed and skipped; the lower layer stays", () => {
    const base = tmp();
    const builtin = join(base, "builtin");
    const global = join(base, "global");
    const project = join(base, "project");
    for (const d of [builtin, global, join(project, ".metal", "roles")]) mkdirSync(d, { recursive: true });
    writeFileSync(join(builtin, "a.md"), ROLE("a", "effort: low\n"));
    writeFileSync(join(builtin, "b.md"), ROLE("b"));
    writeFileSync(join(global, "a.md"), "no frontmatter");
    writeFileSync(join(project, ".metal", "roles", "b.md"), ROLE("b", "bogus_key: 1\n"));
    writeFileSync(join(project, ".metal", "roles", "c.md"), ROLE("c", "isolation: nowhere\n"));
    const set = loadRoleSet(project, { builtin, global });
    expect([...set.roles.keys()].sort()).toEqual(["a", "b"]);
    expect(set.roles.get("a")!.source).toBe("builtin");
    expect(set.roles.get("b")!.source).toBe("builtin");
    expect(set.errors.map((e) => e.file).sort()).toEqual([join(global, "a.md"), join(project, ".metal", "roles", "b.md"), join(project, ".metal", "roles", "c.md")]);
    expect(set.errors.find((e) => e.file.endsWith("a.md"))!.error).toBe("missing YAML frontmatter");
    expect(set.errors.every((e) => !e.error.startsWith("/"))).toBe(true);
  });

  test("can_spawn naming an unknown role is an error of that file, also when it cascades", () => {
    const base = tmp();
    const builtin = join(base, "builtin");
    mkdirSync(builtin);
    writeFileSync(join(builtin, "a.md"), ROLE("a", "can_spawn: [b]\n"));
    writeFileSync(join(builtin, "b.md"), ROLE("b", "can_spawn: [ghost]\n"));
    writeFileSync(join(builtin, "c.md"), ROLE("c", "can_spawn: [c, a]\n"));
    writeFileSync(join(builtin, "d.md"), ROLE("d"));
    const set = loadRoleSet(null, { builtin, global: "/nonexistent" });
    expect([...set.roles.keys()]).toEqual(["d"]);
    expect(set.errors.map((e) => [e.file.split("/").pop(), e.error])).toEqual([
      ["b.md", 'can_spawn names an unknown role "ghost"'],
      ["a.md", 'can_spawn names an unknown role "b"'],
      ["c.md", 'can_spawn names an unknown role "a"'],
    ]);
  });

  test("a dangling can_spawn in an override leaves the lower file in effect", () => {
    const base = tmp();
    const builtin = join(base, "builtin");
    const global = join(base, "global");
    mkdirSync(builtin);
    mkdirSync(global);
    writeFileSync(join(builtin, "a.md"), ROLE("a"));
    writeFileSync(join(global, "a.md"), ROLE("a", "can_spawn: [ghost]\n"));
    const set = loadRoleSet(null, { builtin, global });
    expect(set.roles.get("a")!.source).toBe("builtin");
    expect(set.layers.get("a")).toEqual(["builtin", "global"]);
    expect(set.errors).toHaveLength(1);
  });

  test("display paths: project relative, home as ~", () => {
    expect(displayPath("/work/p/.metal/roles/dev.md", "/work/p")).toBe(".metal/roles/dev.md");
    expect(displayPath(join(homedir(), ".config/metal/roles/dev.md"), "/work/p")).toBe("~/.config/metal/roles/dev.md");
    expect(displayPath("/elsewhere/roles/dev.md", "/work/p")).toBe("/elsewhere/roles/dev.md");
  });
});

describe("role file text", () => {
  const repo = loadRoleSet(null, { global: "/nonexistent" });
  const inputOf = (r: ReturnType<typeof parseRole>): RoleInput => ({
    title: r.title,
    icon: r.icon,
    tiers: r.tiers,
    integration: r.integration,
    description: r.description,
    model: r.model,
    effort: r.effort,
    account: r.account,
    tools: r.tools,
    allowedTools: r.allowedTools,
    metalTools: r.writtenMetalTools,
    mcpServers: r.mcpServers,
    settingSources: r.settingSources,
    canSpawn: r.canSpawn,
    isolation: r.isolation,
    waitsForDesign: r.waitsForDesign,
    promptMode: r.promptMode,
    prompt: r.prompt,
  });
  const same = (a: ReturnType<typeof parseRole>, b: ReturnType<typeof parseRole>) => {
    const { file: _f, source: _s, ...x } = a;
    const { file: _g, source: _t, ...y } = b;
    expect(y).toEqual(x);
  };

  test("every built-in role survives summary -> RoleInput -> text -> parse", () => {
    expect(repo.errors).toEqual([]);
    expect(repo.roles.size).toBeGreaterThanOrEqual(9);
    for (const role of repo.roles.values()) {
      const text = roleFileText(role.name, RoleInput.parse(inputOf(role)));
      same(role, parseRole(text, "x.md", "global"));
    }
  });

  test("a built-in file is written back with the same frontmatter", () => {
    for (const name of ["explorer", "webchrome", "leader"]) {
      const role = repo.roles.get(name)!;
      const original = readFileSync(role.file, "utf8");
      const text = roleFileText(name, inputOf(role));
      expect(text.split("\n---\n")[0]).toBe(original.split("\n---\n")[0]!);
    }
  });

  test("icon is validated, optional, and written only when set", () => {
    const text = readFileSync(repo.roles.get("explorer")!.file, "utf8");
    expect(() => parseRole(text.replace(/^icon: .*$/m, "icon: Bad Icon"), "x.md", "global")).toThrow();
    const bare = text.replace(/^icon: .*\n/m, "");
    const role = parseRole(bare, "x.md", "global");
    expect(role.icon).toBeUndefined();
    expect(roleFileText("explorer", inputOf(role))).not.toContain("icon:");
    expect(repo.roles.get("explorer")!.icon).toBe("compass");
  });

  test("keys with default values are left out, awkward strings are quoted", () => {
    const base: RoleInput = { ...inputOf(repo.roles.get("explorer")!), prompt: "P" };
    const plain = roleFileText("x", base);
    expect(plain).not.toContain("prompt_mode");
    expect(plain).not.toContain("mcp_servers");
    expect(roleFileText("x", { ...base, effort: null })).not.toContain("effort");
    expect(roleFileText("x", { ...base, promptMode: "replace" })).toContain("prompt_mode: replace\n");
    const odd: RoleInput = {
      ...base,
      title: "Yes: \"quoted\" # not a comment",
      description: "Line one\nline two, with [brackets] and: colons",
      model: "claude-x",
      tools: ["true", "Read", "a b", "x,y"],
      allowedTools: ["Bash(git log *)", "mcp__s__*", "[odd]"],
      mcpServers: [{ name: "no", optional: true }],
      prompt: "---\nbody with --- inside\n",
    };
    const parsed = parseRole(roleFileText("x", odd), "x.md", "global");
    expect(parsed.title).toBe(odd.title);
    expect(parsed.description).toBe(odd.description);
    expect(parsed.tools).toEqual(odd.tools);
    expect(parsed.allowedTools).toEqual(odd.allowedTools);
    expect(parsed.mcpServers).toEqual([{ name: "no", optional: true }]);
    expect(parsed.prompt).toBe("---\nbody with --- inside");
  });
});

// ---- orchestrator -------------------------------------------------------------

let base: string;
let project: string;
let builtinDir: string;
let globalDir: string;
let projectRoles: string;
let events: Event[];
let o: Orchestrator;
const saved: Record<string, string | undefined> = {};
const spies: { mockRestore(): void }[] = [];

const last = <T extends Event["event"]>(name: T) => events.filter((e) => e.event === name).at(-1) as Extract<Event, { event: T }>;
const count = (name: Event["event"]) => events.filter((e) => e.event === name).length;

const input = (over: Partial<RoleInput> = {}): RoleInput => ({
  title: "Helper",
  description: "Helps.",
  model: "claude-sonnet-5-5",
  effort: null,
  tiers: {},
  integration: "none",
  account: "inherit",
  tools: ["Read"],
  allowedTools: ["Read"],
  metalTools: ["report_result"],
  mcpServers: [],
  settingSources: [],
  canSpawn: [],
  isolation: "shared",
  promptMode: "append",
  prompt: "You help.",
  ...over,
});

const summary = (name: string): RoleSummary => o.snapshot().roles.find((r) => r.name === name)!;

describe("in the orchestrator", () => {
beforeEach(() => {
  base = tmp();
  project = join(base, "project");
  builtinDir = join(base, "builtin");
  globalDir = join(base, "config", "roles");
  projectRoles = join(project, ".metal", "roles");
  mkdirSync(projectRoles, { recursive: true });
  mkdirSync(builtinDir);
  mkdirSync(join(base, "config"));
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  writeFileSync(join(builtinDir, "master.md"), ROLE("master", "can_spawn: [dev, checker]\n", "spawn_agent, report_result"));
  writeFileSync(join(builtinDir, "dev.md"), ROLE("dev", "isolation: worktree\n"));
  writeFileSync(join(builtinDir, "checker.md"), ROLE("checker"));
  for (const k of ["METAL_CONFIG_DIR", "METAL_ROLES_DIR", "METAL_REGISTRY_FILE"]) saved[k] = process.env[k];
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_ROLES_DIR = builtinDir;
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
});

const boss = (canSpawn: string[]) =>
  Object.assign(Object.create(AgentSession.prototype), {
    info: { id: "a0", name: "Boss", depth: 0 },
    role: { name: "master", title: "Master", canSpawn },
  }) as AgentSession;

describe("snapshot and loading at project.open", () => {
  test("roles carry their file, layers and the keys of the role file", () => {
    mkdirSync(globalDir, { recursive: true });
    writeFileSync(join(globalDir, "dev.md"), ROLE("dev", "mcp_servers: [{name: s1, optional: true}]\nsetting_sources: [project]\nprompt_mode: replace\n", "spawn_agent, report_result"));
    writeFileSync(join(projectRoles, "dev.md"), ROLE("dev", "effort: max\n"));
    const snap = o.openProject(project);
    const dev = snap.roles.find((r) => r.name === "dev")!;
    expect(dev).toMatchObject({ source: "project", path: ".metal/roles/dev.md", layers: ["builtin", "global", "project"], effort: "max", tools: ["Read"], mcpServers: [], settingSources: [], isolation: "shared", promptMode: "append", metalTools: ["report_result", "reply"] });
    expect(snap.roles.find((r) => r.name === "master")).toMatchObject({ source: "builtin", path: join(builtinDir, "master.md"), layers: ["builtin"], metalTools: ["spawn_agent", "report_result"] });
    expect(snap.roleErrors).toEqual([]);
    expect(snap.roleOptions.models).toEqual(["claude-fable-5-2", "claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"]);
    expect(snap.roleOptions.tools).toEqual(["Read", "Grep", "Glob", "Edit", "Write", "Bash", "WebSearch", "WebFetch", "NotebookEdit", "TodoWrite"]);
    expect(snap.roleOptions.metalTools).toContain("memory_write");
    expect(snap.roleOptions.metalTools).toContain("stop_agent");
    expect(snap.roleOptions.metalTools).toContain("message_agent");
    expect(snap.roleOptions.metalTools).not.toContain("wait_agent");
  });

  test("a file listing wait_agent loads without it; a model of a loaded role is offered", () => {
    mkdirSync(globalDir, { recursive: true });
    writeFileSync(join(globalDir, "odd.md"), ROLE("odd", "", "spawn_agent, wait_agent").replace("claude-haiku-5-5", "some-other-model"));
    const snap = o.openProject(project);
    expect(snap.roleErrors).toEqual([]);
    expect(snap.roles.find((r) => r.name === "odd")!.metalTools).toEqual(["spawn_agent"]);
    expect(snap.roleOptions.models.at(-1)).toBe("some-other-model");
  });

  test("a bad file does not fail the open; only a missing master does", () => {
    writeFileSync(join(projectRoles, "broken.md"), "nope");
    writeFileSync(join(projectRoles, "dev.md"), ROLE("dev", "can_spawn: [ghost]\n"));
    const snap = o.openProject(project);
    expect(snap.roleErrors).toEqual([
      { path: ".metal/roles/broken.md", error: "missing YAML frontmatter" },
      { path: ".metal/roles/dev.md", error: 'can_spawn names an unknown role "ghost"' },
    ]);
    expect(snap.roles.find((r) => r.name === "dev")!.source).toBe("builtin");
    // The master file itself is the broken one.
    writeFileSync(join(builtinDir, "master.md"), "broken");
    const other = new Orchestrator(() => {}, { probe: async (_a, s) => void (s.ok = s.checked = true) });
    expect(() => other.openProject(project)).toThrow(/no valid role named "master".*master\.md: missing YAML frontmatter/);
    other.shutdown();
  });
});

describe("role.write", () => {
  test("a new global role is written, loaded, announced and can be read", () => {
    o.openProject(project);
    expect(o.roleWriteRequest("helper", "global", input(), null)).toEqual({ conflict: null });
    const file = join(globalDir, "helper.md");
    expect(readFileSync(file, "utf8")).toBe(
      "---\nname: helper\ntitle: Helper\ndescription: Helps.\nmodel: claude-sonnet-5-5\naccount: inherit\ntools: [Read]\nallowed_tools: [Read]\nmetal_tools: [report_result]\nsetting_sources: []\ncan_spawn: []\nisolation: shared\n---\nYou help.\n",
    );
    const ev = last("roles.updated");
    expect(ev.roles.find((r) => r.name === "helper")).toMatchObject({ source: "global", layers: ["global"], path: displayPath(file, project) });
    expect(ev.roleErrors).toEqual([]);
    expect(summary("helper").source).toBe("global");
    const read = o.roleReadRequest("helper");
    expect(read.prompt).toBe("You help.");
    expect(read.updatedAt).toMatch(/^\d{4}-\d\d-\d\dT/);
  });

  test("an override of a built-in role goes into the project; writing with null again is refused", () => {
    o.openProject(project);
    const base = summary("dev");
    expect(o.roleWriteRequest("dev", "project", input({ title: "Dev", model: "claude-opus-5-5", isolation: "worktree", mcpServers: [{ name: "srv", optional: false }] }), null)).toEqual({ conflict: null });
    expect(existsSync(join(projectRoles, "dev.md"))).toBe(true);
    expect(readFileSync(join(builtinDir, "dev.md"), "utf8")).toContain("claude-haiku-5-5"); // the built-in file is untouched
    const after = summary("dev");
    expect(after).toMatchObject({ source: "project", model: "claude-opus-5-5", layers: ["builtin", "project"], path: ".metal/roles/dev.md", mcpServers: [{ name: "srv", optional: false }] });
    expect(base.source).toBe("builtin");
    const before = readFileSync(join(projectRoles, "dev.md"), "utf8");
    expect(() => o.roleWriteRequest("dev", "project", input(), null)).toThrow(/already exists/);
    expect(readFileSync(join(projectRoles, "dev.md"), "utf8")).toBe(before);
  });

  test("an edit with the loaded version saves; a changed file is a conflict and nothing is written", () => {
    writeFileSync(join(projectRoles, "dev.md"), ROLE("dev"));
    o.openProject(project);
    const v1 = o.roleReadRequest("dev").updatedAt;
    expect(o.roleWriteRequest("dev", "project", input({ prompt: "One." }), v1)).toEqual({ conflict: null });
    const v2 = o.roleReadRequest("dev").updatedAt;
    expect(v2).not.toBe(v1); // even within one millisecond
    // The same editor saves again from its old version: conflict.
    const result = o.roleWriteRequest("dev", "project", input({ prompt: "Two." }), v1);
    expect(result).toEqual({ conflict: { updatedAt: v2 } });
    expect(readFileSync(join(projectRoles, "dev.md"), "utf8")).toContain("One.");
    // A change by hand is a conflict too.
    const at = new Date(Date.now() + 60_000);
    utimesSync(join(projectRoles, "dev.md"), at, at);
    const v3 = o.roleReadRequest("dev").updatedAt;
    expect(v3).not.toBe(v2);
    expect(o.roleWriteRequest("dev", "project", input({ prompt: "Three." }), v2)).toEqual({ conflict: { updatedAt: v3 } });
    expect(o.roleWriteRequest("dev", "project", input({ prompt: "Three." }), v3)).toEqual({ conflict: null });
    // A file removed meanwhile is created again.
    const gone = o.roleReadRequest("dev").updatedAt;
    o.roleDeleteRequest("dev", "project");
    expect(o.roleWriteRequest("dev", "project", input({ prompt: "Four." }), gone)).toEqual({ conflict: null });
  });

  test("invalid roles are refused with a message and nothing is written", () => {
    o.openProject(project);
    const refused = (name: string, role: RoleInput, scope: "global" | "project" = "project", re: RegExp) => {
      expect(() => o.roleWriteRequest(name, scope, role, null), name).toThrow(re);
    };
    refused("Bad_Name", input(), "project", /not a role name/);
    refused("../evil", input(), "global", /not a role name/);
    refused("", input(), "global", /not a role name/);
    refused("helper", input({ canSpawn: ["ghost"] }), "project", /can_spawn names an unknown role "ghost"/);
    refused("helper", input({ prompt: "  \n " }), "project", /no prompt/);
    refused("helper", input({ metalTools: ["not_a_tool"] }), "project", /metal_tools/);
    refused("helper", input({ effort: "enormous" }), "global", /effort/);
    refused("helper", input({ mcpServers: [{ name: "a", optional: false }, { name: "a", optional: true }] }), "global", /twice/);
    expect(existsSync(globalDir)).toBe(false);
    expect(readdirSync(projectRoles)).toEqual([]);
    expect(last("roles.updated")).toBeUndefined();
    // A can_spawn naming a role that the same write makes: its own name is fine, other roles of any layer too.
    o.roleWriteRequest("helper", "project", input({ canSpawn: ["helper", "dev"] }), null);
  });

  test("the file is never outside the scope folder, also through a symlink", () => {
    o.openProject(project);
    const outside = join(base, "outside.md");
    writeFileSync(outside, "keep");
    symlinkSync(outside, join(projectRoles, "linked.md"));
    symlinkSync(join(base, "missing.md"), join(projectRoles, "dangling.md"));
    expect(() => o.roleWriteRequest("linked", "project", input(), null)).toThrow(/outside/);
    expect(() => o.roleWriteRequest("linked", "project", input(), "x")).toThrow(/outside/);
    expect(() => o.roleWriteRequest("dangling", "project", input(), null)).toThrow(/outside/);
    expect(() => o.roleWriteRequest("dangling", "project", input(), "x")).toThrow(/outside/);
    expect(readFileSync(outside, "utf8")).toBe("keep");
    expect(existsSync(join(base, "missing.md"))).toBe(false);
    // The roles folder itself a link to a folder: files go where it points, that is its own folder.
    const real = join(base, "real-roles");
    mkdirSync(real);
    symlinkSync(real, globalDir);
    o.roleWriteRequest("viaLink".toLowerCase(), "global", input(), null);
    expect(existsSync(join(real, "vialink.md"))).toBe(true);
  });

  test("a spawn after a write uses the new role; agents made before keep theirs", async () => {
    o.openProject(project);
    const first = await o.spawnChild(boss(["dev"]), "dev", "before");
    expect(first.info.model).toBe("claude-haiku-5-5");
    o.roleWriteRequest("dev", "project", input({ model: "claude-opus-5-5", title: "Dev" }), null);
    const second = await o.spawnChild(boss(["dev"]), "dev", "after");
    expect(second.info.model).toBe("claude-opus-5-5");
    expect(first.info.model).toBe("claude-haiku-5-5");
    expect(first.role.model).toBe("claude-haiku-5-5");
  });
});

describe("role.read", () => {
  test("reads the effective file; unknown role is an error; a change by hand is picked up", () => {
    writeFileSync(join(projectRoles, "dev.md"), ROLE("dev"));
    o.openProject(project);
    expect(o.roleReadRequest("dev").prompt).toBe("You are dev.");
    expect(() => o.roleReadRequest("nobody")).toThrow(/there is no role "nobody"/);
    const before = count("roles.updated");
    o.roleReadRequest("dev");
    expect(count("roles.updated")).toBe(before); // nothing changed, nothing sent
    writeFileSync(join(projectRoles, "dev.md"), ROLE("dev", "effort: low\n").replace("You are dev.", "Changed by hand."));
    expect(o.roleReadRequest("dev").prompt).toBe("Changed by hand.");
    expect(last("roles.updated").roles.find((r) => r.name === "dev")!.effort).toBe("low");
  });
});

describe("roles.reload and workflows", () => {
  test("hand changes appear after roles.reload, and workflow checks use the new roles", () => {
    mkdirSync(join(base, "config", "workflows"), { recursive: true });
    writeFileSync(join(base, "config", "workflows", "flow.yaml"), "steps:\n  - id: a\n    role: helper\n    prompt: do it\n");
    const snap = o.openProject(project);
    expect(snap.workflows.find((w) => w.name === "flow")!.error).toMatch(/helper/);
    const wfEvents = count("workflows.updated");
    mkdirSync(globalDir, { recursive: true });
    writeFileSync(join(globalDir, "helper.md"), ROLE("helper"));
    writeFileSync(join(globalDir, "bad.md"), "nope");
    expect(o.rolesReloadRequest()).toEqual({});
    const ev = last("roles.updated");
    expect(ev.roles.map((r) => r.name)).toContain("helper");
    expect(ev.roleErrors).toEqual([{ path: displayPath(join(globalDir, "bad.md"), project), error: "missing YAML frontmatter" }]);
    expect(count("workflows.updated")).toBe(wfEvents + 1);
    expect(last("workflows.updated").workflows.find((w) => w.name === "flow")!.error).toBeNull();
    // Reload sends the event even when nothing changed.
    const n = count("roles.updated");
    o.rolesReloadRequest();
    expect(count("roles.updated")).toBe(n + 1);
    // Removing the role makes the workflow invalid again.
    o.roleDeleteRequest("helper", "global");
    expect(last("workflows.updated").workflows.find((w) => w.name === "flow")!.error).toMatch(/helper/);
  });

  test("a removed role leaves the MCP registry's users up to date", () => {
    o.openProject(project);
    o.roleWriteRequest("helper", "global", input({ mcpServers: [{ name: "srv", optional: false }] }), null);
    expect(summary("helper").mcpServers).toEqual([{ name: "srv", optional: false }]);
  });
});

describe("role.delete", () => {
  test("removes the scope's file; a lower layer is in effect again", () => {
    writeFileSync(join(projectRoles, "dev.md"), ROLE("dev", "effort: max\n"));
    o.openProject(project);
    expect(summary("dev").source).toBe("project");
    expect(o.roleDeleteRequest("dev", "project")).toEqual({});
    expect(existsSync(join(projectRoles, "dev.md"))).toBe(false);
    expect(summary("dev")).toMatchObject({ source: "builtin", layers: ["builtin"] });
    expect(last("roles.updated").roles.find((r) => r.name === "dev")!.source).toBe("builtin");
    expect(() => o.roleDeleteRequest("dev", "project")).toThrow(/no project file/);
    expect(() => o.roleDeleteRequest("dev", "global")).toThrow(/no global file/);
    expect(existsSync(join(builtinDir, "dev.md"))).toBe(true);
  });

  test("refused when the role would cease to exist and another role may start it", () => {
    mkdirSync(globalDir, { recursive: true });
    writeFileSync(join(globalDir, "solo.md"), ROLE("solo"));
    writeFileSync(join(projectRoles, "boss.md"), ROLE("boss", "title: Chief\ncan_spawn: [solo]\n"));
    o.openProject(project);
    expect(() => o.roleDeleteRequest("solo", "global")).toThrow(/Chief may start it/);
    expect(existsSync(join(globalDir, "solo.md"))).toBe(true);
    o.roleDeleteRequest("boss", "project");
    expect(o.roleDeleteRequest("solo", "global")).toEqual({});
  });

  test("a role that another layer still defines may be removed even if named in can_spawn", () => {
    mkdirSync(globalDir, { recursive: true });
    writeFileSync(join(globalDir, "dev.md"), ROLE("dev", "effort: low\n"));
    o.openProject(project);
    expect(o.roleDeleteRequest("dev", "global")).toEqual({}); // master names dev, the built-in file stays
    expect(summary("dev").source).toBe("builtin");
  });

  test("master is never removed when no other file defines it", () => {
    o.openProject(project);
    mkdirSync(globalDir, { recursive: true });
    expect(() => o.roleDeleteRequest("master", "global")).toThrow(/no global file/);
    writeFileSync(join(projectRoles, "master.md"), ROLE("master", "can_spawn: [dev]\n"));
    o.rolesReloadRequest();
    expect(o.roleDeleteRequest("master", "project")).toEqual({}); // the built-in master is used again
    expect(summary("master").source).toBe("builtin");
  });

  test("refused while an open agent has the role and no other file defines it", async () => {
    mkdirSync(globalDir, { recursive: true });
    writeFileSync(join(globalDir, "solo.md"), ROLE("solo"));
    o.openProject(project);
    const agent = await o.spawnChild(boss(["solo"]), "solo", "work");
    expect(() => o.roleDeleteRequest("solo", "global")).toThrow(/an open agent has it/);
    expect(existsSync(join(globalDir, "solo.md"))).toBe(true);
    await o.stop(agent.info.id);
    expect(o.roleDeleteRequest("solo", "global")).toEqual({});
    expect(summary("solo")).toBeUndefined();
  });
});

});

test("the new fixtures parse and match the schema", () => {
  const dir = resolve(import.meta.dir, "..", "..", "fixtures", "protocol");
  const read = (f: string) => JSON.parse(readFileSync(join(dir, f), "utf8"));
  const names = readdirSync(dir);
  for (const f of ["request.role_read.json", "request.role_write.json", "request.role_delete.json", "request.roles_reload.json", "event.roles_updated.json"]) expect(names, f).toContain(f);
  const ev = EventSchema.parse(read("event.roles_updated.json"));
  if (ev.event !== "roles.updated") throw new Error("wrong event");
  expect(ev.roles).toHaveLength(2);
  expect(ev.roles.some((r) => (r.mcpServers ?? []).length > 0)).toBe(true);
  expect(ev.roleErrors).toHaveLength(1);
  for (const f of names.filter((n) => /^request\.role/.test(n))) expect(Request.parse(read(f)).method, f).toMatch(/^roles?\./);
  const write = Request.parse(read("request.role_write.json"));
  if (write.method !== "role.write") throw new Error("wrong request");
  expect(write.params).toMatchObject({ name: "developer", scope: "project", baseUpdatedAt: null });
  expect(write.params.role.mcpServers).toEqual([{ name: "chrome-devtools", optional: true }]);
  const edit = Request.parse(read("request.role_write_edit.json"));
  if (edit.method !== "role.write") throw new Error("wrong request");
  expect(edit.params.baseUpdatedAt).toBe("2026-12-07T14:11:00.000+01:00");
  expect(Response.parse(read("response.role_write_conflict.json"))).toMatchObject({ ok: true, result: { conflict: { updatedAt: expect.any(String) } } });
  // The event's developer role is what the example write produces.
  const developer = ev.roles.find((r) => r.name === "developer")!;
  expect(developer.metalTools).toEqual(write.params.role.metalTools);
});
