// Round A: registry writer, import from a profile, resolved holds and hold.skip.
import { afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { AgentSession } from "../src/agent";
import { inputToServer, loadRegistry, parseRegistry, profileFile, profileImport, registryToml, serverToInput } from "../src/mcp";
import { Orchestrator } from "../src/orchestrator";
import { Event as EventSchema, Hold, Request, Response, Snapshot, type Event, type McpServerInput } from "../src/protocol";
import { MemorySecretStore, secretAccount } from "../src/secrets";
import { FakeSessions } from "./mcp-fakes";

const remote = (extra: Partial<McpServerInput> = {}): McpServerInput => ({ type: "http", url: "https://tracker.example.dev/mcp", auth: "browser", header: null, headerPrefix: null, command: null, args: [], env: {}, secretEnv: [], ...extra });
const local = (extra: Partial<McpServerInput> = {}): McpServerInput => ({ type: "stdio", url: null, auth: "none", header: null, headerPrefix: null, command: "npx", args: ["-y", "example-mcp@1.2.3"], env: {}, secretEnv: [], ...extra });

describe("registryToml", () => {
  test("round trips every shape through parseRegistry and leaves defaults out", () => {
    const servers = [
      inputToServer("browser-one", remote(), "global", "f"),
      inputToServer("sse-token", remote({ type: "sse", auth: "token", header: "Authorization", headerPrefix: "Bearer " }), "global", "f"),
      inputToServer("custom", remote({ auth: "token", header: "X-Api-Key", headerPrefix: "" }), "global", "f"),
      inputToServer("open", remote({ auth: "none" }), "global", "f"),
      inputToServer("pg", local({ env: { LOG_LEVEL: 'a "quoted" \\ value\twith\nbreaks' }, secretEnv: ["DATABASE_URL"], args: ["--flag", 'x"y'] }), "global", "f"),
      inputToServer("bare", local({ args: [] }), "global", "f"),
    ];
    const text = registryToml(servers);
    expect(text).toContain('[servers.sse-token]\ntype = "sse"\nurl = "https://tracker.example.dev/mcp"\nauth = "token"\n');
    expect(text).not.toMatch(/header = "Authorization"|header_prefix = "Bearer |auth = "none"|args = \[\]/);
    expect(text.endsWith("\n")).toBe(true);
    const back = parseRegistry(text, "f", "global");
    expect(back.map((s) => s.name)).toEqual(servers.map((s) => s.name));
    for (let i = 0; i < servers.length; i++) expect(back[i]).toEqual(servers[i]!);
    expect(back.find((s) => s.name === "pg")!.env.LOG_LEVEL).toBe('a "quoted" \\ value\twith\nbreaks');
    expect(registryToml([])).toBe("");
  });

  test("serverToInput is the inverse of inputToServer", () => {
    for (const input of [remote(), remote({ auth: "token", header: "Authorization", headerPrefix: "Bearer " }), remote({ auth: "token", header: "X-K", headerPrefix: "" }), local({ env: { A: "b" }, secretEnv: ["C"] })]) {
      const [s] = parseRegistry(registryToml([inputToServer("x", input, "global", "f")]), "f", "global");
      expect(serverToInput(s!)).toEqual(input);
    }
  });
});

describe("profile entries", () => {
  test("the file is inside the config dir, or ~/.claude.json for the default ~/.claude", () => {
    expect(profileFile("/x/work", "/home/u")).toBe("/x/work/.claude.json");
    expect(profileFile("/home/u/.claude", "/home/u")).toBe("/home/u/.claude.json");
    expect(profileFile("/home/u/.claude-work", "/home/u")).toBe("/home/u/.claude-work/.claude.json");
  });

  test("mapping of stdio, http with and without a header, and the problems", () => {
    const stdio = profileImport("ex", { command: "npx", args: ["-y", "x"], env: { TOKEN: "s3cret-value", OTHER: "o" } });
    expect(stdio).toMatchObject({ kind: "stdio", address: "npx -y x", secretKeys: ["TOKEN", "OTHER"], problem: null, secrets: { TOKEN: "s3cret-value", OTHER: "o" } });
    expect(stdio.input).toMatchObject({ type: "stdio", env: {}, secretEnv: ["TOKEN", "OTHER"] });
    expect(profileImport("a", { type: "http", url: "https://a.b/mcp" }).input).toMatchObject({ auth: "browser" });
    const bearer = profileImport("b", { type: "sse", url: "https://a.b/mcp", headers: { authorization: "Bearer tok-1" } });
    expect(bearer.input).toMatchObject({ type: "sse", auth: "token", header: "Authorization", headerPrefix: "Bearer " });
    expect(bearer.secrets).toEqual({ Authorization: "tok-1" });
    const plain = profileImport("c", { type: "http", url: "https://a.b/mcp", headers: { Authorization: "Basic abc" } });
    expect(plain.input).toMatchObject({ headerPrefix: "" });
    expect(plain.secrets).toEqual({ Authorization: "Basic abc" });
    expect(profileImport("d", { type: "http", url: "https://a.b/mcp", headers: { Authorization: "Bearer x", "X-Org": "1", "X-Two": "2" } }).problem).toBe("has headers Metal cannot store: X-Org, X-Two");
    expect(profileImport("my server", { command: "x" }).problem).toBe('"my server" is not a valid server name');
    expect(profileImport("metal", { command: "x" }).problem).toMatch(/reserved/);
    expect(profileImport("e", { type: "ws", url: "ws://x" }).problem).toMatch(/type "ws"/);
    expect(profileImport("f", { type: "http", url: "ftp://x" }).problem).toMatch(/http or https/);
    expect(profileImport("g", { command: "x", env: { ANTHROPIC_API_KEY: "k-123" } }).problem).toMatch(/ANTHROPIC_API_KEY/);
    expect(profileImport("g", { command: "x", env: { ANTHROPIC_API_KEY: "k-123" } }).problem).not.toContain("k-123");
    expect(profileImport("h", { command: "x", env: { A: "two\nlines" } }).problem).toMatch(/Keychain/);
    expect(profileImport("h", { command: "x", env: { A: "two\nlines" } }).problem).not.toContain("two");
    expect(profileImport("i", "nope").problem).toBeTruthy();
  });
});

// ---- the orchestrator ---------------------------------------------------------------

let base: string;
let project: string;
let globalFile: string;
let projectFile: string;
let builtinFile: string;
let saved: string | undefined;
let sessions: FakeSessions;
let secrets: MemorySecretStore;
let events: Event[];
let started: { agent: string; text: string | null; from: string }[];
let o: Orchestrator;
const spies: { mockRestore(): void }[] = [];

const ROLE = (name: string, extra: string) => `---\nname: ${name}\nmodel: claude-haiku-5-5\ntools: [Read]\nmetal_tools: [report_result]\n${extra}---\nYou are ${name}.\n`;
const GLOBAL = '[servers.github]\ntype="http"\nurl="https://example/mcp"\nauth="browser"\n\n[servers.pg]\ntype="stdio"\ncommand="npx"\nsecret_env=["DATABASE_URL"]\n';

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-mcpedit-"));
  project = join(base, "project");
  mkdirSync(join(project, ".metal", "roles"), { recursive: true });
  mkdirSync(join(base, "config", "registry"), { recursive: true });
  globalFile = join(base, "config", "registry", "mcp.toml");
  projectFile = join(project, ".metal", "mcp.toml");
  builtinFile = join(base, "builtin-mcp.toml");
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  writeFileSync(globalFile, GLOBAL);
  writeFileSync(builtinFile, '[servers.chrome]\ntype="stdio"\ncommand="npx"\nargs=["chrome-mcp"]\n');
  const roles = join(project, ".metal", "roles");
  writeFileSync(join(roles, "worker.md"), ROLE("worker", "mcp_servers: [{name: github}]\n"));
  writeFileSync(join(roles, "second.md"), ROLE("second", "mcp_servers: [{name: github}, {name: pg, optional: true}]\n"));
  writeFileSync(join(roles, "plain.md"), ROLE("plain", "mcp_servers: [{name: chrome, optional: true}]\n"));
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = builtinFile;
  sessions = new FakeSessions();
  sessions.needsAuth.add("github");
  secrets = new MemorySecretStore();
  events = [];
  started = [];
  spies.push(
    spyOn(AgentSession.prototype, "start").mockImplementation(function (this: AgentSession, text: string | null, from: string) {
      started.push({ agent: this.info.name, text, from });
    }),
  );
  o = new Orchestrator((e) => events.push(e), {
    probe: async (_a, state) => {
      state.ok = true;
      state.checked = true;
    },
    mcp: { secrets, sessions, timing: { pollMs: 1, checkTimeoutMs: 50, connectPollMs: 5, connectTimeoutMs: 5000 } },
    watch: { mcpDebounceMs: 0 },
  });
});

afterEach(() => {
  o.shutdown();
  for (const s of spies.splice(0)) s.mockRestore();
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
});

const parent = () =>
  Object.assign(Object.create(AgentSession.prototype), {
    info: { id: "a0", name: "Master", depth: 0 },
    role: { name: "master", title: "Master", canSpawn: ["worker", "second", "plain"] },
  }) as AgentSession;

async function open() {
  o.openProject(project);
  await Bun.sleep(5);
  await o.mcp.settled();
}

const tick = () => Bun.sleep(15);
const mcpUpdates = () => events.filter((e) => e.event === "mcp.updated");
const holds = () => o.snapshot().holds;
const bump = (file: string) => {
  const t = new Date(Date.now() + 60_000);
  utimesSync(file, t, t); // a version the editor has not seen
};

describe("registry writer", () => {
  test("a new entry is added to the whole file, mcp.updated goes out, layers and path show", async () => {
    await open();
    const before = mcpUpdates().length;
    expect(o.mcpWriteRequest("example-local", "global", local({ env: { LOG_LEVEL: "warn" }, secretEnv: ["EXAMPLE_TOKEN"] }), null)).toEqual({ conflict: null });
    const text = readFileSync(globalFile, "utf8");
    expect(text).toContain('[servers.github]'); // the other entries stay
    expect(text).toContain('[servers.example-local]\ntype = "stdio"\ncommand = "npx"\nargs = ["-y", "example-mcp@1.2.3"]\nenv = { LOG_LEVEL = "warn" }\nsecret_env = ["EXAMPLE_TOKEN"]\n');
    expect(parseRegistry(text, "f", "global").map((s) => s.name)).toEqual(["github", "pg", "example-local"]);
    expect(mcpUpdates().length).toBeGreaterThan(before);
    const listed = o.snapshot().mcp.find((s) => s.name === "example-local")!;
    expect(listed).toMatchObject({ source: "global", layers: ["global"], path: globalFile, auth: "secret", secretKeys: ["EXAMPLE_TOKEN"] });
    const last = mcpUpdates().at(-1)!;
    expect(last.event === "mcp.updated" && last.servers.some((s) => s.name === "example-local")).toBe(true);
  });

  test("a project entry creates .metal/mcp.toml; layers lists every layer that defines the name, lowest first", async () => {
    await open();
    expect(o.mcpWriteRequest("github", "project", remote({ url: "https://project.example/mcp" }), null)).toEqual({ conflict: null });
    o.mcpWriteRequest("chrome", "global", local({ args: ["g"] }), null);
    o.mcpWriteRequest("chrome", "project", local({ args: ["p"] }), null);
    const by = (n: string) => o.snapshot().mcp.find((s) => s.name === n)!;
    expect(by("github")).toMatchObject({ source: "project", layers: ["global", "project"], path: projectFile, address: "https://project.example/mcp" });
    expect(by("chrome")).toMatchObject({ source: "project", layers: ["builtin", "global", "project"], path: projectFile });
    expect(by("pg")).toMatchObject({ source: "global", layers: ["global"], path: globalFile });
    expect(loadRegistry(project, join(base, "config"), builtinFile).find((s) => s.name === "chrome")!.layers).toEqual(["builtin", "global", "project"]);
  });

  test("an edit needs the file's version; another version is a conflict and writes nothing; every write changes the version", async () => {
    await open();
    o.mcpWriteRequest("tracker", "global", remote(), null);
    const v1 = o.mcpReadRequest("tracker");
    expect(v1).toMatchObject({ scope: "global", server: remote() });
    expect(v1.updatedAt).toMatch(/^\d{4}-\d\d-\d\dT.*[+-]\d\d:\d\d$/);
    expect(o.mcpWriteRequest("tracker", "global", remote({ auth: "token", header: "Authorization", headerPrefix: "Bearer " }), v1.updatedAt)).toEqual({ conflict: null });
    const v2 = o.mcpReadRequest("tracker");
    expect(v2.updatedAt).not.toBe(v1.updatedAt); // even in the same millisecond
    expect(v2.server.auth).toBe("token");
    // The same base again is stale now.
    const after = readFileSync(globalFile, "utf8");
    expect(o.mcpWriteRequest("tracker", "global", remote({ url: "https://other.example/mcp" }), v1.updatedAt)).toEqual({ conflict: { updatedAt: v2.updatedAt! } });
    expect(readFileSync(globalFile, "utf8")).toBe(after);
    // A hand edit of another server of the file is a conflict too: the version is the whole file's.
    bump(globalFile);
    const c = o.mcpWriteRequest("tracker", "global", remote(), v2.updatedAt);
    expect(c.conflict).not.toBeNull();
    expect(c.conflict!.updatedAt).not.toBe(v2.updatedAt);
    expect(readFileSync(globalFile, "utf8")).toBe(after);
    expect(o.mcpWriteRequest("tracker", "global", remote(), c.conflict!.updatedAt)).toEqual({ conflict: null });
  });

  test("a new entry (base null) is refused when the file has the name", async () => {
    await open();
    expect(() => o.mcpWriteRequest("github", "global", remote(), null)).toThrow(/github is already in .*mcp\.toml: open it to change it/);
    // The name in another layer is fine: it overrides.
    expect(o.mcpWriteRequest("github", "project", remote(), null)).toEqual({ conflict: null });
  });

  test("an invalid entry or name writes nothing and the message has no file path", async () => {
    await open();
    const before = readFileSync(globalFile, "utf8");
    const refused = (name: string, input: McpServerInput, pattern: RegExp, scope: "global" | "project" = "global") => {
      let message = "";
      try {
        o.mcpWriteRequest(name, scope, input, null);
      } catch (e) {
        message = (e as Error).message;
      }
      expect(message).toMatch(pattern);
      expect(message).not.toContain(base);
    };
    refused("x", remote({ url: "ftp://a.b" }), /http or https/);
    refused("x", remote({ url: null }), /needs "url"/);
    refused("x", local({ command: null }), /needs "command"/);
    refused("x", local({ env: { A: "1" }, secretEnv: ["A"] }), /both/);
    refused("x", local({ env: { ANTHROPIC_API_KEY: "k" } }), /ANTHROPIC_API_KEY/);
    refused("x", remote({ auth: "token", header: "bad header" }), /not a valid header name/);
    refused("my server", remote(), /not a valid server name/);
    refused("metal", remote(), /reserved/);
    expect(readFileSync(globalFile, "utf8")).toBe(before);
    expect(existsSync(projectFile)).toBe(false);
    expect(mcpUpdates().filter((e) => e.event === "mcp.updated" && e.servers.some((s) => s.name === "x"))).toEqual([]);
  });

  test("a file that is not valid is an error naming it, and is not overwritten", async () => {
    await open();
    writeFileSync(globalFile, "this is not toml [");
    expect(() => o.mcpWriteRequest("x", "global", remote(), null)).toThrow(/mcp\.toml/);
    expect(readFileSync(globalFile, "utf8")).toBe("this is not toml [");
  });

  test("the built-in file is never written: editing a built-in server writes a copy to the global file", async () => {
    await open();
    const builtin = readFileSync(builtinFile, "utf8");
    const read = o.mcpReadRequest("chrome");
    expect(read).toMatchObject({ scope: "builtin", updatedAt: null, server: local({ args: ["chrome-mcp"] }) });
    expect(o.mcpWriteRequest("chrome", "global", { ...read.server, args: ["chrome-mcp", "--isolated"] }, read.updatedAt)).toEqual({ conflict: null });
    expect(readFileSync(builtinFile, "utf8")).toBe(builtin);
    expect(o.snapshot().mcp.find((s) => s.name === "chrome")).toMatchObject({ source: "global", layers: ["builtin", "global"], address: "npx chrome-mcp --isolated" });
    // Even when the global file is the built-in one.
    process.env.METAL_CONFIG_DIR = join(base, "elsewhere");
    process.env.METAL_REGISTRY_FILE = join(base, "elsewhere", "registry", "mcp.toml");
    expect(() => o.mcpWriteRequest("y", "global", remote(), null)).toThrow(/built-in registry is never written/);
  });

  test("a symbolic link that leads out of the folder is refused", async () => {
    await open();
    const outside = join(base, "outside.toml");
    writeFileSync(outside, "");
    mkdirSync(join(project, ".metal"), { recursive: true });
    symlinkSync(outside, projectFile);
    expect(() => o.mcpWriteRequest("y", "project", remote(), null)).toThrow(/outside its folder/);
    expect(readFileSync(outside, "utf8")).toBe("");
  });

  test("read: an unknown server is an error", async () => {
    await open();
    expect(() => o.mcpReadRequest("nope")).toThrow(/unknown MCP server/);
  });
});

describe("delete", () => {
  test("removes the entry, an empty file stays as an empty file, keychain entries are left alone", async () => {
    await open();
    await secrets.set(secretAccount("me", "pg", "DATABASE_URL"), "postgres://secret-1");
    o.mcpWriteRequest("only", "project", remote(), null);
    expect(o.mcpDeleteRequest("only", "project")).toEqual({});
    expect(readFileSync(projectFile, "utf8")).toBe("");
    expect(o.snapshot().mcp.some((s) => s.name === "only")).toBe(false);
    // pg is optional for `second`; no role requires it.
    expect(o.mcpDeleteRequest("pg", "global")).toEqual({});
    expect(parseRegistry(readFileSync(globalFile, "utf8"), "f", "global").map((s) => s.name)).toEqual(["github"]);
    expect(secrets.entries.get(secretAccount("me", "pg", "DATABASE_URL"))).toBe("postgres://secret-1");
    expect(() => o.mcpDeleteRequest("pg", "global")).toThrow(/there is no global entry/);
  });

  test("refused, naming the roles, when nothing else defines the name and a role requires it", async () => {
    await open();
    expect(() => o.mcpDeleteRequest("github", "global")).toThrow(/github would no longer exist, and (Worker, Second|Second, Worker) require it/);
    expect(parseRegistry(readFileSync(globalFile, "utf8"), "f", "global").map((s) => s.name)).toContain("github");
    // Allowed once another layer defines it.
    o.mcpWriteRequest("github", "project", remote(), null);
    expect(o.mcpDeleteRequest("github", "global")).toEqual({});
    expect(o.snapshot().mcp.find((s) => s.name === "github")).toMatchObject({ source: "project", layers: ["project"] });
    expect(() => o.mcpDeleteRequest("github", "project")).toThrow(/would no longer exist/); // nothing else defines it now
  });
});

describe("import", () => {
  const PROFILE = {
    mcpServers: {
      "example-local": { command: "npx", args: ["-y", "example-mcp@1.2.3"], env: { EXAMPLE_TOKEN: "env-secret-value-1" } },
      github: { type: "http", url: "https://example/mcp" },
      "my server": { type: "http", url: "https://x.example.dev/mcp" },
      remote: { type: "http", url: "https://r.example/mcp", headers: { Authorization: "Bearer header-secret-value-2" } },
      multi: { type: "http", url: "https://m.example/mcp", headers: { "X-A": "a-secret-3", "X-B": "b" } },
    },
    projects: { "/some/project": { mcpServers: { hidden: { command: "nope" } } } },
  };

  test("list: per account, only names of secrets, exists and problems; no value anywhere in the result", async () => {
    await open();
    writeFileSync(join(base, ".claude.json"), JSON.stringify(PROFILE));
    const r = o.mcpImportListRequest();
    expect(r.profiles.map((p) => p.account)).toEqual(["me"]);
    const by = (n: string) => r.profiles[0]!.servers.find((s) => s.name === n)!;
    expect(r.profiles[0]!.servers.map((s) => s.name)).toEqual(["example-local", "github", "my server", "remote", "multi"]); // the project entry is ignored
    expect(by("example-local")).toEqual({ name: "example-local", kind: "stdio", address: "npx -y example-mcp@1.2.3", secretKeys: ["EXAMPLE_TOKEN"], exists: false, problem: null });
    expect(by("github")).toMatchObject({ kind: "http", exists: true, problem: null });
    expect(by("my server").problem).toBe('"my server" is not a valid server name');
    expect(by("remote").secretKeys).toEqual(["Authorization"]);
    expect(by("multi").problem).toMatch(/has headers Metal cannot store: X-A, X-B/);
    const json = JSON.stringify(r);
    for (const v of ["env-secret-value-1", "header-secret-value-2", "a-secret-3"]) expect(json).not.toContain(v);
  });

  test("list: a badly named entry still reports its kind and address; unknown only when the type cannot be told", () => {
    expect(profileImport("my server", { command: "npx", args: ["-y", "x"], env: { T: "env-secret-value-1" } })).toMatchObject({ kind: "stdio", address: "npx -y x", problem: '"my server" is not a valid server name' });
    expect(profileImport("my server", { type: "sse", url: "https://x.example.dev/mcp", headers: { Authorization: "Bearer header-secret-value-2" } })).toMatchObject({ kind: "sse", address: "https://x.example.dev/mcp" });
    expect(profileImport("ok", { type: "http", url: "https://x.example.dev/mcp", headers: { "X-A": "a-secret-3" } })).toMatchObject({ kind: "http", address: "https://x.example.dev/mcp" });
    expect(profileImport("my server", { command: "x", env: { A: "two\nlines" } })).toMatchObject({ kind: "stdio", address: "x" });
    expect(profileImport("my server", { type: "ws", url: "ws://x" })).toMatchObject({ kind: "unknown", address: "" });
    expect(profileImport("my server", "nope")).toMatchObject({ kind: "unknown", address: "" });
    const all = JSON.stringify(profileImport("my server", { command: "npx", env: { T: "env-secret-value-1" } }).address);
    expect(all).not.toContain("env-secret-value-1");
  });

  test("list: the real result for a stdio entry with env, an http entry without headers and an account without a profile file", async () => {
    await open();
    (o as unknown as { accounts: Map<string, { name: string; configDir: string }> }).accounts.set("gone", { name: "gone", configDir: join(base, "gone") }); // its profile file does not exist
    writeFileSync(
      join(base, ".claude.json"),
      JSON.stringify({ mcpServers: { "example-local": { command: "npx", args: ["-y", "example-mcp@1.2.3"], env: { EXAMPLE_TOKEN: "env-secret-value-1" } }, github: { type: "http", url: "https://example/mcp" } } }),
    );
    const r = o.mcpImportListRequest();
    const json = JSON.stringify(r);
    if (process.env.PRINT_IMPORT_LIST) console.log(json);
    expect(json).not.toContain("env-secret-value-1");
    expect(r.profiles.map((p) => p.account)).toEqual(["me", "gone"]);
    expect(r.profiles[1]!.servers).toEqual([]);
    expect(r.profiles[0]!.servers).toEqual([
      { name: "example-local", kind: "stdio", address: "npx -y example-mcp@1.2.3", secretKeys: ["EXAMPLE_TOKEN"], exists: false, problem: null },
      { name: "github", kind: "http", address: "https://example/mcp", secretKeys: [], exists: true, problem: null },
    ]);
    // The answer as the sidecar sends it, through the response schema.
    expect(Response.parse({ id: 1, ok: true, result: r })).toMatchObject({ ok: true });
  });

  test("list: a missing, unreadable or odd profile file is an empty list", async () => {
    await open();
    expect(o.mcpImportListRequest()).toEqual({ profiles: [{ account: "me", servers: [] }] });
    writeFileSync(join(base, ".claude.json"), "{ not json");
    expect(o.mcpImportListRequest().profiles[0]!.servers).toEqual([]);
    writeFileSync(join(base, ".claude.json"), JSON.stringify({ mcpServers: [1, 2] }));
    expect(o.mcpImportListRequest().profiles[0]!.servers).toEqual([]);
  });

  test("import: the file gets names only, the store gets the values, problems and duplicates are skipped, one reload", async () => {
    await open();
    writeFileSync(join(base, ".claude.json"), JSON.stringify(PROFILE));
    const updatesBefore = mcpUpdates().length;
    const r = await o.mcpImportRequest("me", ["example-local", "github", "my server", "remote", "multi", "ghost", "remote"], "global");
    expect(r.imported).toEqual(["example-local", "remote"]);
    expect(r.skipped).toEqual([
      { name: "github", reason: expect.stringMatching(/already in .*mcp\.toml/) },
      { name: "my server", reason: '"my server" is not a valid server name' },
      { name: "multi", reason: expect.stringMatching(/X-A, X-B/) },
      { name: "ghost", reason: "not in the me profile" },
    ]);
    const text = readFileSync(globalFile, "utf8");
    for (const v of ["env-secret-value-1", "header-secret-value-2"]) expect(text).not.toContain(v);
    expect(text).toContain('secret_env = ["EXAMPLE_TOKEN"]');
    expect(text).toContain('[servers.remote]\ntype = "http"\nurl = "https://r.example/mcp"\nauth = "token"\n');
    expect(secrets.entries.get(secretAccount("me", "example-local", "EXAMPLE_TOKEN"))).toBe("env-secret-value-1");
    expect(secrets.entries.get(secretAccount("me", "remote", "Authorization"))).toBe("header-secret-value-2");
    expect(secrets.entries.size).toBe(2);
    expect(o.snapshot().mcp.map((s) => s.name)).toEqual(expect.arrayContaining(["example-local", "remote"]));
    expect(mcpUpdates().length).toBeGreaterThan(updatesBefore);
    await o.mcp.settled();
    const wire = JSON.stringify([events, r, o.snapshot()]);
    for (const v of ["env-secret-value-1", "header-secret-value-2"]) expect(wire).not.toContain(v);
    // The same names again are skipped: they are in the file now.
    const again = await o.mcpImportRequest("me", ["example-local"], "global");
    expect(again).toEqual({ imported: [], skipped: [{ name: "example-local", reason: expect.stringMatching(/already in/) }] });
  });

  test("import into the project file; an unknown account is an error; a Keychain failure is reported without the value", async () => {
    await open();
    writeFileSync(join(base, ".claude.json"), JSON.stringify(PROFILE));
    await expect(o.mcpImportRequest("nobody", ["remote"], "global")).rejects.toThrow(/unknown account/);
    spies.push(
      spyOn(secrets, "set").mockImplementation(async () => {
        throw new Error("Keychain write failed (security exit 1)");
      }),
    );
    const r = await o.mcpImportRequest("me", ["remote"], "project");
    expect(r.imported).toEqual([]);
    expect(r.skipped[0]!.reason).toMatch(/added to the registry, but its secrets were not stored \(Keychain write failed/);
    expect(JSON.stringify(r)).not.toContain("header-secret-value-2");
    expect(readFileSync(projectFile, "utf8")).toContain("[servers.remote]");
    expect(readFileSync(projectFile, "utf8")).not.toContain("header-secret-value-2");
  });
});

describe("holds", () => {
  async function held(role = "worker") {
    await open();
    return o.spawnChild(parent(), role, "do the thing");
  }
  const signIn = async () => {
    await o.mcpConnect("github", "me");
    sessions.signIn("github");
    await o.mcp.settled();
    await tick();
  };
  const last = () => {
    const e = events.filter((x) => x.event === "holds.updated").at(-1);
    if (e?.event !== "holds.updated") throw new Error("no holds.updated");
    return e.holds;
  };

  test("open holds carry status open and no resolvedAt", async () => {
    const a = await held();
    expect(holds()).toHaveLength(1);
    expect(holds()[0]).toMatchObject({ agentId: a.info.id, status: "open", resolvedAt: null });
  });

  test("hold.skip starts the agent without the server and the first message says so, although the role requires it", async () => {
    const a = await held();
    expect(o.holdSkipRequest(a.info.id)).toEqual({});
    await tick();
    expect(started).toEqual([{ agent: "Worker #1", text: "do the thing", from: "Master" }]);
    expect(a.firstMessage("do the thing")).toBe('do the thing\n\nNote: the MCP server "github" is not available in this session.');
    expect(Object.keys((a as any).buildOptions().mcpServers)).toEqual(["metal"]);
    expect(holds()).toHaveLength(1);
    expect(holds()[0]).toMatchObject({ agentId: a.info.id, server: "github", status: "skipped", resolvedAt: expect.any(String) });
    expect(last()).toEqual(holds());
    // No open hold now: a second skip is an error.
    expect(() => o.holdSkipRequest(a.info.id)).toThrow(/is not waiting for an MCP server/);
    expect(() => o.holdSkipRequest("nope")).toThrow(/not waiting/);
    // A later sign-in changes nothing.
    await signIn();
    expect(started).toHaveLength(1);
    expect(holds()[0]!.status).toBe("skipped");
  });

  test("hold.skip goes through the concurrency gate like a release", async () => {
    const a = await held();
    o.limits.maxConcurrent = 0;
    o.holdSkipRequest(a.info.id);
    await tick();
    expect(a.info.status).toBe("queued");
    expect(started).toEqual([]);
    o.limits.maxConcurrent = 1;
    o.limitsChanged();
    expect(started.map((s) => s.agent)).toEqual(["Worker #1"]);
    expect(a.firstMessage("x")).toContain('"github" is not available');
  });

  test("a paused held agent that is skipped starts without the server when it is resumed", async () => {
    const a = await held();
    await o.pauseAgent(a.info.id);
    o.holdSkipRequest(a.info.id);
    await tick();
    expect(started).toEqual([]);
    await o.resumeAgent(a.info.id);
    await tick();
    expect(started.map((s) => s.agent)).toEqual(["Worker #1"]);
    expect(a.firstMessage("x")).toContain('"github" is not available');
  });

  test("all open holds of the agent are skipped together; an optional server is noted as before", async () => {
    await open();
    const a = await o.spawnChild(parent(), "second", "task");
    expect(holds().map((h) => h.server)).toEqual(["github"]);
    o.holdSkipRequest(a.info.id);
    await tick();
    expect(a.firstMessage("task")).toBe('task\n\nNote: the MCP server "github" is not available in this session.\n\nNote: the MCP server "pg" is not available in this session.');
  });

  test("a hold released by a connection is kept as connected; a stopped agent's hold as cancelled", async () => {
    await open();
    const a = await o.spawnChild(parent(), "worker", "one");
    const b = await o.spawnChild(parent(), "worker", "two");
    o.stop(b.info.id);
    expect(holds().map((h) => `${h.agentName}:${h.status}`)).toEqual(["Worker #1:open", "Worker #2:cancelled"]);
    expect(holds()[1]!.resolvedAt).toEqual(expect.any(String));
    await b.finished;
    await signIn();
    expect(started.map((s) => s.agent)).toEqual(["Worker #1"]);
    expect(holds().map((h) => `${h.agentName}:${h.status}`)).toEqual(["Worker #1:connected", "Worker #2:cancelled"]); // newest first
    expect(last()).toEqual(holds());
    expect(a.firstMessage("x")).toBe("x"); // connected: no note
  });

  test("open holds come first, then resolved ones newest first; at most 20 resolved are kept", async () => {
    await open();
    const stopped: string[] = [];
    for (let i = 0; i < 23; i++) {
      const a = await o.spawnChild(parent(), "worker", `t${i}`);
      stopped.push(a.info.name);
      o.stop(a.info.id);
    }
    const open1 = await o.spawnChild(parent(), "worker", "open");
    const list = holds();
    expect(list).toHaveLength(21);
    expect(list[0]).toMatchObject({ agentName: open1.info.name, status: "open" });
    expect(list.slice(1).every((h) => h.status === "cancelled")).toBe(true);
    expect(list.slice(1).map((h) => h.agentName)).toEqual(stopped.slice(3).reverse());
    expect(last()).toHaveLength(21);
  });

  test("shutdown does not turn open holds into resolved ones", async () => {
    const a = await held();
    o.shutdown();
    expect(holds().filter((h) => h.status !== "open")).toEqual([]);
    expect(events.filter((e) => e.event === "holds.updated").flatMap((e) => (e.event === "holds.updated" ? e.holds : [])).filter((h) => h.status !== "open")).toEqual([]);
    expect(a.info.id).toBeTruthy();
  });
});

describe("fixtures", () => {
  const dir = resolve(import.meta.dir, "..", "..", "fixtures", "protocol");
  const read = (f: string) => JSON.parse(readFileSync(join(dir, f), "utf8"));
  test("the new fixtures exist and parse", () => {
    const names = readdirSync(dir);
    const requests: [string, string][] = [
      ["request.mcp_read.json", "mcp.read"],
      ["request.mcp_write.json", "mcp.write"],
      ["request.mcp_write_edit.json", "mcp.write"],
      ["request.mcp_delete.json", "mcp.delete"],
      ["request.mcp_import_list.json", "mcp.import.list"],
      ["request.mcp_import.json", "mcp.import"],
      ["request.hold_skip.json", "hold.skip"],
    ];
    for (const [f, method] of requests) {
      expect(names, f).toContain(f);
      expect(Request.parse(read(f)).method as string).toBe(method);
    }
    for (const f of ["response.mcp_read.json", "response.mcp_write.json", "response.mcp_write_conflict.json", "response.mcp_import_list.json", "response.mcp_import.json"]) {
      expect(names, f).toContain(f);
      expect(Response.parse(read(f)).ok).toBe(true);
    }
    const write = Request.parse(read("request.mcp_write.json"));
    if (write.method !== "mcp.write") throw new Error("wrong request");
    expect(write.params).toMatchObject({ name: "example-local", scope: "global", baseUpdatedAt: null });
    expect(write.params.server.secretEnv).toEqual(["EXAMPLE_TOKEN"]);
    // The example write is what the writer accepts, and the read of a server gives its input back.
    expect(parseRegistry(registryToml([inputToServer(write.params.name, write.params.server, "global", "f")]), "f", "global")).toHaveLength(1);
    const readResult = (Response.parse(read("response.mcp_read.json")) as { result: { server: McpServerInput } }).result;
    expect(readResult.server).toEqual(remote({ auth: "token", header: "Authorization", headerPrefix: "Bearer " }));
    const ev = EventSchema.parse(read("event.holds_updated.json"));
    if (ev.event !== "holds.updated") throw new Error("wrong event");
    expect(ev.holds.map((h) => h.status)).toEqual(["open", "skipped"]);
    expect(ev.holds[0]!.resolvedAt).toBeNull();
    expect(Hold.parse(ev.holds[1]).resolvedAt).toEqual(expect.any(String));
    const mcp = EventSchema.parse(read("event.mcp_updated.json"));
    if (mcp.event !== "mcp.updated") throw new Error("wrong event");
    expect(mcp.servers.map((s) => s.layers.at(-1))).toEqual(mcp.servers.map((s) => s.source));
    expect(mcp.servers.every((s) => s.path.endsWith("mcp.toml"))).toBe(true);
    const snap = Snapshot.parse(read("response.snapshot.json").result);
    expect(snap.holds.every((h) => ["open", "connected", "skipped", "cancelled"].includes(h.status))).toBe(true);
    const list = (Response.parse(read("response.mcp_import_list.json")) as { result: { profiles: { servers: { secretKeys: string[]; problem: string | null }[] }[] } }).result;
    expect(list.profiles[0]!.servers[2]!.problem).toBeTruthy();
  });
});
