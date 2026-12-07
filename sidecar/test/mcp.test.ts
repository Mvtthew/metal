import { describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  buildSdkServer,
  holdReason,
  loadRegistry,
  missingRequired,
  parseRegistry,
  planPreflight,
  PREFLIGHT_MAX_AGE_MS,
  readSecrets,
  redactSecrets,
  secretKeys,
  serverAddress,
  type ConnView,
} from "../src/mcp";
import { parseRole } from "../src/roles";
import { checkSecretValue, MemorySecretStore, secretAccount, securityQuote } from "../src/secrets";

const GLOBAL = `
[servers.github]
type = "http"
url = "https://example/mcp"
auth = "browser"

[servers.tracker]
type = "sse"
url = "https://tracker.example/sse"
auth = "token"

[servers.pg]
type = "stdio"
command = "npx"
args = ["pg-mcp", "--readonly"]
env = { PGHOST = "localhost" }
secret_env = ["DATABASE_URL"]

[servers.plain]
type = "stdio"
command = "node"
`;

describe("registry parsing", () => {
  const servers = parseRegistry(GLOBAL, "mcp.toml", "global");
  const by = (n: string) => servers.find((s) => s.name === n)!;

  test("wire auth, secret keys and address", () => {
    expect(by("github").auth).toBe("browser");
    expect(secretKeys(by("github"))).toEqual([]);
    expect(by("tracker").auth).toBe("token");
    expect(by("tracker").header).toBe("Authorization");
    expect(by("tracker").headerPrefix).toBe("Bearer ");
    expect(secretKeys(by("tracker"))).toEqual(["Authorization"]);
    expect(by("pg").auth).toBe("secret");
    expect(secretKeys(by("pg"))).toEqual(["DATABASE_URL"]);
    expect(serverAddress(by("pg"))).toBe("npx pg-mcp --readonly");
    expect(by("plain").auth).toBe("none");
    expect(secretKeys(by("plain"))).toEqual([]);
    expect(serverAddress(by("github"))).toBe("https://example/mcp");
  });

  test("a custom header and prefix", () => {
    const [s] = parseRegistry('[servers.x]\ntype="http"\nurl="https://a.b/mcp"\nauth="token"\nheader="X-Api-Key"\nheader_prefix=""\n', "f", "global");
    expect(secretKeys(s!)).toEqual(["X-Api-Key"]);
    expect(buildSdkServer(s!, { "X-Api-Key": "abc" })).toEqual({ type: "http", url: "https://a.b/mcp", headers: { "X-Api-Key": "abc" } });
  });

  test("an empty file or no servers is an empty registry", () => {
    expect(parseRegistry("", "f", "global")).toEqual([]);
  });

  const bad = (toml: string, pattern: RegExp) => expect(() => parseRegistry(toml, "the-file.toml", "global")).toThrow(pattern);

  test("unknown keys are errors that name the file", () => {
    bad('[servers.a]\ntype="http"\nurl="https://a.b"\ncolour="red"\n', /the-file\.toml.*colour/s);
    bad('[servers.a]\ntype="http"\nurl="https://a.b"\n[extra]\nx=1\n', /the-file\.toml.*extra/s);
    bad("this is not toml [", /the-file\.toml/);
  });

  test("inconsistent entries", () => {
    bad('[servers.a]\ntype="http"\n', /the-file\.toml: servers\.a: a http server needs "url"/);
    bad('[servers.a]\ntype="stdio"\n', /needs "command"/);
    bad('[servers.a]\ntype="stdio"\ncommand="x"\nurl="https://a.b"\n', /"url" is not allowed for a stdio server/);
    bad('[servers.a]\ntype="http"\nurl="https://a.b"\ncommand="x"\n', /"command" is only for a stdio server/);
    bad('[servers.a]\ntype="http"\nurl="https://a.b"\nheader="X"\n', /only for auth = "token"/);
    bad('[servers.a]\ntype="http"\nurl="file:///etc/passwd"\n', /http or https/);
    bad('[servers.a]\ntype="http"\nurl="https://a.b"\nauth="magic"\n', /auth/);
    bad('[servers.a]\ntype="stdio"\ncommand="x"\nenv={A="1"}\nsecret_env=["A"]\n', /both "env" and "secret_env"/);
  });

  test("the name metal is reserved", () => {
    bad('[servers.metal]\ntype="stdio"\ncommand="x"\n', /reserved/);
  });

  test("billing variables and the config directory are refused in env and secret_env", () => {
    for (const name of ["ANTHROPIC_API_KEY", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_OAUTH_TOKEN", "AWS_PROFILE", "CLAUDE_CONFIG_DIR"]) {
      bad(`[servers.a]\ntype="stdio"\ncommand="x"\nenv={${name}="v"}\n`, new RegExp(name));
      bad(`[servers.a]\ntype="stdio"\ncommand="x"\nsecret_env=["${name}"]\n`, new RegExp(name));
    }
  });
});

describe("registry layering", () => {
  test("project overrides global by name; missing files are empty", () => {
    const base = mkdtempSync(join(tmpdir(), "metal-reg-"));
    const root = join(base, "config");
    const project = join(base, "project");
    expect(loadRegistry(project, root)).toEqual([]);
    mkdirSync(join(root, "registry"), { recursive: true });
    mkdirSync(join(project, ".metal"), { recursive: true });
    writeFileSync(join(root, "registry", "mcp.toml"), '[servers.a]\ntype="http"\nurl="https://global/mcp"\n[servers.b]\ntype="stdio"\ncommand="b"\n');
    expect(loadRegistry(project, root).map((s) => `${s.name}:${s.source}`)).toEqual(["a:global", "b:global"]);
    writeFileSync(join(project, ".metal", "mcp.toml"), '[servers.a]\ntype="http"\nurl="https://project/mcp"\n[servers.c]\ntype="stdio"\ncommand="c"\n');
    const merged = loadRegistry(project, root);
    expect(merged.map((s) => `${s.name}:${s.source}`)).toEqual(["a:project", "b:global", "c:project"]);
    expect(merged[0]!.url).toBe("https://project/mcp");
  });
});

describe("secrets", () => {
  test("the in-memory store", async () => {
    const s = new MemorySecretStore();
    expect(await s.get("a")).toBeNull();
    await s.set("a", "v");
    expect(await s.get("a")).toBe("v");
    await s.delete("a");
    await s.delete("a");
    expect(await s.get("a")).toBeNull();
  });

  test("security -i quoting handles spaces, quotes and a backslash", () => {
    expect(securityQuote("plain")).toBe('"plain"');
    expect(securityQuote('a b "q" back\\slash')).toBe('"a b \\"q\\" back\\\\slash"');
  });

  test("values the Keychain cannot round-trip are refused, without echoing them", () => {
    checkSecretValue("a b \"c\" d\\e 'f' $g");
    for (const bad of ["line\nbreak", "tab\tx", "ünï"]) {
      try {
        checkSecretValue(bad);
        throw new Error("accepted");
      } catch (e) {
        expect((e as Error).message).not.toContain(bad);
        expect((e as Error).message).toMatch(/printable ASCII/);
      }
    }
  });

  test("readSecrets finds values and lists missing keys; the Keychain account is account/server/key", async () => {
    const store = new MemorySecretStore();
    const [pg] = parseRegistry('[servers.pg]\ntype="stdio"\ncommand="x"\nsecret_env=["A","B"]\n', "f", "global");
    await store.set(secretAccount("work", "pg", "A"), "va");
    expect(secretAccount("work", "pg", "A")).toBe("work/pg/A");
    expect(await readSecrets(store, "work", pg!)).toEqual({ values: { A: "va" }, missing: ["B"] });
    expect(await readSecrets(store, "personal", pg!)).toEqual({ values: {}, missing: ["A", "B"] });
  });

  test("redactSecrets", () => {
    expect(redactSecrets("failed with token abc123 here", ["abc123"])).toBe("failed with token *** here");
  });
});

describe("SDK server config", () => {
  const servers = parseRegistry(GLOBAL, "f", "global");
  const by = (n: string) => servers.find((s) => s.name === n)!;

  test("http with a token header, stdio with env and secrets, plain http", () => {
    expect(buildSdkServer(by("github"), {})).toEqual({ type: "http", url: "https://example/mcp" });
    expect(buildSdkServer(by("tracker"), { Authorization: "tok" })).toEqual({
      type: "sse",
      url: "https://tracker.example/sse",
      headers: { Authorization: "Bearer tok" },
    });
    expect(buildSdkServer(by("pg"), { DATABASE_URL: "postgres://u:p@h/db" })).toEqual({
      type: "stdio",
      command: "npx",
      args: ["pg-mcp", "--readonly"],
      env: { PGHOST: "localhost", DATABASE_URL: "postgres://u:p@h/db" },
    });
    expect(buildSdkServer(by("plain"), {})).toEqual({ type: "stdio", command: "node", args: [], env: {} });
  });
});

describe("role mcp_servers", () => {
  const role = (extra: string) => parseRole(`---\nname: dev\nmodel: m\n${extra}---\nPrompt.\n`, "dev.md", "project");
  test("defaults to none; optional defaults to false", () => {
    expect(role("").mcpServers).toEqual([]);
    expect(role("mcp_servers: [{name: github}, {name: pg, optional: true}]\n").mcpServers).toEqual([
      { name: "github", optional: false },
      { name: "pg", optional: true },
    ]);
  });
  test("unknown server names are not an error; other mistakes are", () => {
    expect(role("mcp_servers: [{name: not-in-any-registry}]\n").mcpServers).toHaveLength(1);
    expect(() => role("mcp_servers: [github]\n")).toThrow();
    expect(() => role("mcp_servers: [{name: a, optinal: true}]\n")).toThrow();
    expect(() => role("mcp_servers: [{name: a}, {name: a}]\n")).toThrow(/twice/);
  });
});

describe("pre-flight decision", () => {
  const NOW = 1_000_000_000;
  const view = (state: ConnView["state"], ageMs: number | null = 1000, extra: Partial<ConnView> = {}): ConnView => ({
    state,
    detail: null,
    missingSecrets: [],
    checkedAtMs: ageMs === null ? null : NOW - ageMs,
    ...extra,
  });
  const registered = new Set(["github", "pg"]);
  const uses = [
    { name: "github", optional: false },
    { name: "pg", optional: true },
    { name: "ghost", optional: false },
  ];

  test("a fresh connected required server needs no check; stale, other states and never-checked do", () => {
    const plan = (v: Record<string, ConnView | undefined>) => planPreflight(uses, registered, (n) => v[n], NOW);
    expect(plan({ github: view("connected"), pg: view("connected") })).toEqual({ toCheck: [], unknown: ["ghost"] });
    expect(plan({ github: view("connected", PREFLIGHT_MAX_AGE_MS + 1) }).toCheck).toEqual(["github", "pg"]);
    expect(plan({ github: view("needs_login"), pg: view("failing") }).toCheck).toEqual(["github"]);
    expect(plan({}).toCheck).toEqual(["github", "pg"]);
  });

  test("missing required servers get one sentence each; optional ones never hold", () => {
    const v: Record<string, ConnView | undefined> = { github: view("needs_login"), pg: view("failing") };
    const missing = missingRequired("Developer #1", "work", uses, registered, (n) => v[n]);
    expect(missing).toEqual([
      { server: "github", reason: "Developer #1 needs github, which has no sign-in for the work account." },
      { server: "ghost", reason: "Developer #1 needs ghost, which is not in the MCP registry." },
    ]);
    v.github = view("connected");
    expect(missingRequired("Developer #1", "work", uses, registered, (n) => v[n]).map((m) => m.server)).toEqual(["ghost"]);
  });

  test("hold sentences by state", () => {
    expect(holdReason("A", "s", "w", true, view("not_set_up", 1, { missingSecrets: ["K1", "K2"] }))).toBe("A needs s, which still lacks K1, K2 for the w account.");
    expect(holdReason("A", "s", "w", true, view("failing", 1, { detail: "boom" }))).toBe("A needs s, which is not answering for the w account (boom).");
    expect(holdReason("A", "s", "w", true, view("connecting"))).toContain("sign-in for the w account is not finished");
    expect(holdReason("A", "s", "w", true, undefined)).toBe("A needs s, which is not connected for the w account.");
  });
});
