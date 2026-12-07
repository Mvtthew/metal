import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { McpManager } from "../src/mcp-manager";
import { parseRole, type Role } from "../src/roles";
import { MemorySecretStore, secretAccount } from "../src/secrets";
import { FakeSessions } from "./mcp-fakes";

const REGISTRY = `
[servers.github]
type = "http"
url = "https://example/mcp"
auth = "browser"

[servers.tracker]
type = "http"
url = "https://tracker.example/mcp"
auth = "token"

[servers.pg]
type = "stdio"
command = "npx"
args = ["pg-mcp"]
secret_env = ["DATABASE_URL"]

[servers.plain]
type = "stdio"
command = "node"
`;

let base: string;
let project: string;
let saved: string | undefined;
let sessions: FakeSessions;
let secrets: MemorySecretStore;
let changes: number;
let signedIn: string[];
let manager: McpManager;
const accounts = [
  { name: "personal", configDir: "/p" },
  { name: "work", configDir: "/w" },
];
const dev: Role = parseRole("---\nname: dev\ntitle: Dev\nmodel: m\nmcp_servers: [{name: github}, {name: pg, optional: true}]\n---\nP\n", "dev.md", "project");

const state = (server: string, account: string) => manager.list().find((s) => s.name === server)!.connections.find((c) => c.account === account)!;

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-mcpm-"));
  project = join(base, "project");
  mkdirSync(join(project, ".metal"), { recursive: true });
  mkdirSync(join(base, "config", "registry"), { recursive: true });
  writeFileSync(join(base, "config", "registry", "mcp.toml"), REGISTRY);
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml"); // keep the repo's built-in registry out
  sessions = new FakeSessions();
  secrets = new MemorySecretStore();
  changes = 0;
  signedIn = [];
  manager = new McpManager({
    accounts: () => accounts,
    roles: () => [dev],
    project: () => project,
    secrets,
    sessions,
    onChange: () => (changes += 1),
    onSignedIn: (s, a) => signedIn.push(`${s}@${a}`),
    log: () => {},
    timing: { pollMs: 1, checkTimeoutMs: 60, connectPollMs: 5, connectTimeoutMs: 150 },
  });
  manager.reload();
});

afterEach(() => {
  manager.shutdown();
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
});

test("the list shows the registry with usedBy and unknown states", () => {
  const list = manager.list();
  expect(list.map((s) => s.name)).toEqual(["github", "tracker", "pg", "plain"]);
  expect(list[0]!.usedBy).toEqual([{ role: "dev", title: "Dev", optional: false }]);
  expect(list[2]!.usedBy).toEqual([{ role: "dev", title: "Dev", optional: true }]);
  expect(list[0]!.connections.map((c) => [c.account, c.state, c.checkedAt])).toEqual([
    ["personal", "unknown", null],
    ["work", "unknown", null],
  ]);
});

test("a check maps statuses; a missing secret is not_set_up without a session", async () => {
  sessions.needsAuth.add("github");
  sessions.script.set("plain", () => ({ status: "failed", error: "spawn node ENOENT" }));
  await manager.check("work", null);
  expect(state("github", "work")).toMatchObject({ state: "needs_login", detail: "No sign-in stored for this account." });
  expect(state("github", "work").checkedAt).toMatch(/^\d{4}-\d\d-\d\dT.*[+-]\d\d:\d\d$/);
  expect(state("plain", "work")).toMatchObject({ state: "failing", detail: "spawn node ENOENT" });
  expect(state("tracker", "work")).toMatchObject({ state: "not_set_up", missingSecrets: ["Authorization"], checkedAt: expect.any(String) });
  expect(state("pg", "work")).toMatchObject({ state: "not_set_up", missingSecrets: ["DATABASE_URL"] });
  // Only the two servers without a missing secret went into the session, and only for that account.
  expect(sessions.opened).toHaveLength(1);
  expect(sessions.opened[0]!.account).toBe("work");
  expect(Object.keys(sessions.opened[0]!.servers).sort()).toEqual(["github", "plain"]);
  expect(sessions.closed).toBe(1);
  expect(state("github", "personal").state).toBe("unknown");
});

test("secrets are filled into the session config and tools are kept", async () => {
  await secrets.set(secretAccount("work", "tracker", "Authorization"), "tok-1");
  await secrets.set(secretAccount("work", "pg", "DATABASE_URL"), "postgres://x");
  await manager.check("work", ["tracker", "pg"]);
  const cfg = sessions.opened[0]!.servers as any;
  expect(cfg.tracker.headers).toEqual({ Authorization: "Bearer tok-1" });
  expect(cfg.pg.env).toEqual({ DATABASE_URL: "postgres://x" });
  expect(state("tracker", "work").state).toBe("connected");
  expect(manager.list().find((s) => s.name === "tracker")!.tools).toEqual(["tracker_tool"]);
});

test("the state is checking while a check runs, and the check is shared", async () => {
  let release!: () => void;
  const gate = new Promise<void>((r) => (release = r));
  sessions.script.set("plain", (call) => (call === 1 ? { status: "pending" } : {}));
  const origOpen = sessions.open.bind(sessions);
  sessions.open = async (a, s) => {
    await gate;
    return origOpen(a, s);
  };
  const first = manager.check("work", ["plain"]);
  expect(state("plain", "work").state).toBe("checking");
  const second = manager.check("work", ["plain"]);
  release();
  await Promise.all([first, second]);
  expect(state("plain", "work").state).toBe("connected");
  expect(sessions.opened).toHaveLength(1);
});

test("servers still pending after the timeout are failing", async () => {
  sessions.script.set("plain", () => ({ status: "pending" }));
  await manager.check("work", ["plain"]);
  expect(state("plain", "work")).toMatchObject({ state: "failing" });
  expect(state("plain", "work").detail).toMatch(/No answer within/);
  expect(sessions.closed).toBe(1);
});

test("a session that cannot open marks the servers failing, and a secret value never appears in the detail", async () => {
  await secrets.set(secretAccount("work", "pg", "DATABASE_URL"), "super-secret-url");
  sessions.openError = new Error("boom super-secret-url boom");
  await manager.check("work", ["pg"]);
  const c = state("pg", "work");
  expect(c.state).toBe("failing");
  expect(c.detail).toContain("boom");
  expect(c.detail).not.toContain("super-secret-url");
  expect(JSON.stringify(manager.list())).not.toContain("super-secret-url");
});

test("needs-auth on a token server is failing, not needs_login", async () => {
  await secrets.set(secretAccount("work", "tracker", "Authorization"), "tok");
  sessions.needsAuth.add("tracker");
  await manager.check("work", ["tracker"]);
  expect(state("tracker", "work")).toMatchObject({ state: "failing", detail: "The server did not accept the token." });
});

test("unknown server and unknown account are errors", async () => {
  await expect(manager.check("work", ["nope"])).rejects.toThrow(/unknown MCP server "nope"/);
  await expect(manager.check("nope", null)).rejects.toThrow(/unknown account/);
  expect(() => manager.validate("nope", null)).toThrow();
});

test("secret.set validates the key, stores the value and checks the server again", async () => {
  await expect(manager.setSecret("pg", "work", "WRONG", "v")).rejects.toThrow(/"WRONG" is not a secret of pg. Its secrets: DATABASE_URL/);
  await expect(manager.setSecret("github", "work", "Authorization", "v")).rejects.toThrow(/Its secrets: none/);
  await expect(manager.setSecret("nope", "work", "K", "v")).rejects.toThrow(/unknown MCP server/);
  await expect(manager.setSecret("pg", "nope", "DATABASE_URL", "v")).rejects.toThrow(/unknown account/);
  await expect(manager.setSecret("pg", "work", "DATABASE_URL", "bad\nvalue")).rejects.toThrow(/printable ASCII/);
  expect(secrets.entries.size).toBe(0);

  await manager.setSecret("pg", "work", "DATABASE_URL", "postgres://x");
  expect(secrets.entries.get("work/pg/DATABASE_URL")).toBe("postgres://x");
  await manager.settled();
  expect(state("pg", "work").state).toBe("connected");
  expect(state("pg", "personal").state).toBe("unknown");

  await manager.setSecret("pg", "work", "DATABASE_URL", null);
  await manager.settled();
  expect(secrets.entries.size).toBe(0);
  expect(state("pg", "work")).toMatchObject({ state: "not_set_up", missingSecrets: ["DATABASE_URL"] });
});

test("sign-out of a token or secret server deletes the entries; browser clears the sign-in; none is an error", async () => {
  await manager.setSecret("tracker", "work", "Authorization", "tok");
  await manager.setSecret("tracker", "personal", "Authorization", "other");
  await manager.settled();
  expect(state("tracker", "work").state).toBe("connected");
  await manager.signOut("tracker", "work");
  await manager.settled();
  expect(secrets.entries.has("work/tracker/Authorization")).toBe(false);
  expect(secrets.entries.has("personal/tracker/Authorization")).toBe(true);
  expect(state("tracker", "work").state).toBe("not_set_up");

  sessions.needsAuth.add("github");
  sessions.signIn("github");
  await manager.signOut("github", "work");
  await manager.settled();
  expect(sessions.cleared).toEqual(["github"]);
  expect(state("github", "work").state).toBe("needs_login");

  await expect(manager.signOut("plain", "work")).rejects.toThrow(/no sign-in or secret/);
});

test("connect: only for browser servers; returns the address; state connecting, then connected", async () => {
  await expect(manager.connect("tracker", "work")).rejects.toThrow(/does not use a browser sign-in/);
  sessions.needsAuth.add("github");
  await manager.check("work", ["github"]);
  expect(state("github", "work").state).toBe("needs_login");

  const a = await manager.connect("github", "work");
  expect(a.authUrl).toBe("http://localhost:1/authorize?code=x");
  expect(state("github", "work").state).toBe("connecting");
  // A second connect while waiting returns the same address and opens nothing new.
  const openedBefore = sessions.opened.length;
  expect((await manager.connect("github", "work")).authUrl).toBe(a.authUrl);
  expect(sessions.opened.length).toBe(openedBefore);
  expect(sessions.authCalls).toBe(1);
  // A check does not disturb a sign-in in progress.
  await manager.check("work", ["github"]);
  expect(state("github", "work").state).toBe("connecting");

  const closedBefore = sessions.closed;
  sessions.signIn("github");
  await manager.settled();
  expect(state("github", "work")).toMatchObject({ state: "connected", detail: null });
  expect(sessions.closed).toBeGreaterThan(closedBefore);
  expect(signedIn).toEqual(["github@work"]);
  expect(manager.list().find((s) => s.name === "github")!.tools).toEqual(["github_tool"]);
});

test("connect that is not finished in time goes back to needs_login", async () => {
  sessions.needsAuth.add("github");
  await manager.connect("github", "work");
  await manager.settled();
  expect(state("github", "work")).toMatchObject({ state: "needs_login" });
  expect(state("github", "work").detail).toMatch(/not finished within/);
  expect(signedIn).toEqual([]);
  // After that a new connect starts a new sign-in.
  await manager.connect("github", "work");
  expect(sessions.authCalls).toBe(2);
});

test("connect without an address, for an unknown server or account, and when already signed in", async () => {
  sessions.needsAuth.add("github");
  sessions.authUrl = null;
  await expect(manager.connect("github", "work")).rejects.toThrow(/no sign-in address/);
  expect(state("github", "work").state).toBe("failing");
  await expect(manager.connect("nope", "work")).rejects.toThrow(/unknown MCP server/);
  await expect(manager.connect("github", "nope")).rejects.toThrow(/unknown account/);
  sessions.needsAuth.clear();
  await expect(manager.connect("github", "work")).rejects.toThrow(/already signed in/);
  expect(state("github", "work").state).toBe("connected");
});

test("reload forgets the state of a server whose definition changed", async () => {
  await manager.check("work", ["plain"]);
  expect(state("plain", "work").state).toBe("connected");
  writeFileSync(join(base, "config", "registry", "mcp.toml"), REGISTRY.replace('command = "node"', 'command = "bun"'));
  manager.reload();
  expect(state("plain", "work").state).toBe("unknown");
});

test("a bad registry file throws and keeps the old registry", () => {
  writeFileSync(join(project, ".metal", "mcp.toml"), "[servers.x]\ntype = 'http'\n");
  expect(() => manager.reload()).toThrow(/mcp\.toml.*url/s);
  expect(manager.list().map((s) => s.name)).toEqual(["github", "tracker", "pg", "plain"]);
});

test("a secret set while a check is running is not lost to that check's older read", async () => {
  let release!: () => void;
  const gate = new Promise<void>((r) => (release = r));
  const read = secrets.get.bind(secrets);
  let first = true;
  secrets.get = async (a) => {
    const v = await read(a); // the value as it was when the check looked
    if (first) {
      first = false;
      await gate;
    }
    return v;
  };
  const running = manager.check("work", ["pg"]);
  await Bun.sleep(2);
  await manager.setSecret("pg", "work", "DATABASE_URL", "postgres://x");
  release();
  await running;
  await manager.settled();
  expect(state("pg", "work").state).toBe("connected");
});
