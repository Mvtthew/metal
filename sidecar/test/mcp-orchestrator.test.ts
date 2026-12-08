import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { isPreApproved } from "../src/permissions";
import type { Event, Hold } from "../src/protocol";
import { MemorySecretStore, secretAccount } from "../src/secrets";
import { FakeSessions } from "./mcp-fakes";

let base: string;
let project: string;
let saved: string | undefined;
let sessions: FakeSessions;
let secrets: MemorySecretStore;
let events: Event[];
let started: { agent: string; text: string | null; from: string }[];
let o: Orchestrator;
const spies: { mockRestore(): void }[] = [];

const ROLE = (name: string, extra: string) =>
  `---\nname: ${name}\nmodel: claude-haiku-5-5\ntools: [Read]\nmetal_tools: [report_result]\n${extra}---\nYou are ${name}.\n`;

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-mcpo-"));
  project = join(base, "project");
  mkdirSync(join(project, ".metal", "roles"), { recursive: true });
  mkdirSync(join(base, "config", "registry"), { recursive: true });
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  writeFileSync(
    join(base, "config", "registry", "mcp.toml"),
    '[servers.github]\ntype="http"\nurl="https://example/mcp"\nauth="browser"\n[servers.pg]\ntype="stdio"\ncommand="npx"\nsecret_env=["DATABASE_URL"]\n',
  );
  const roles = join(project, ".metal", "roles");
  writeFileSync(join(roles, "worker.md"), ROLE("worker", "mcp_servers: [{name: github}]\n"));
  writeFileSync(join(roles, "soft.md"), ROLE("soft", 'mcp_servers: [{name: github, optional: true}]\nallowed_tools: ["mcp__github__*"]\n'));
  writeFileSync(join(roles, "ghosty.md"), ROLE("ghosty", "mcp_servers: [{name: not-in-registry}]\n"));
  writeFileSync(join(roles, "plain.md"), ROLE("plain", ""));
  const master = readFileSync(join(import.meta.dir, "..", "..", "roles", "master.md"), "utf8").replace("isolation: shared", "isolation: shared\nmcp_servers: [{name: github}]");
  writeFileSync(join(roles, "master.md"), master);
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml"); // keep the repo's built-in registry out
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
    role: { name: "master", title: "Master", canSpawn: ["worker", "soft", "ghosty", "plain"] },
  }) as AgentSession;

async function open() {
  o.openProject(project);
  await Bun.sleep(5); // the background check at open
  await o.mcp.settled();
}

/** The open holds; resolved ones are kept too, see mcp-edit.test.ts. */
const holds = () => o.snapshot().holds.filter((h) => h.status === "open");
const lastHolds = (): Hold[] => {
  const e = events.filter((x) => x.event === "holds.updated").at(-1);
  if (e?.event !== "holds.updated") throw new Error("no holds.updated");
  return e.holds.filter((h) => h.status === "open");
};
const tick = () => Bun.sleep(15);

async function signIn() {
  const { authUrl } = await o.mcpConnect("github", "me");
  expect(authUrl).toContain("authorize");
  sessions.signIn("github");
  await o.mcp.settled();
  await tick();
}

test("project.open checks every server in the background and sends mcp.updated; the snapshot lists the registry", async () => {
  const snap = o.openProject(project);
  expect(snap.mcp.map((s) => s.name)).toEqual(["github", "pg"]);
  expect(snap.mcp[0]!.usedBy.map((u) => `${u.role}${u.optional ? "?" : ""}`).sort()).toEqual(["master", "soft?", "worker"]);
  expect(snap.holds).toEqual([]);
  expect(sessions.opened).toHaveLength(0); // not yet: the check runs after the snapshot
  await Bun.sleep(5);
  await o.mcp.settled();
  const github = o.snapshot().mcp.find((s) => s.name === "github")!;
  expect(github.connections[0]).toMatchObject({ account: "me", state: "needs_login" });
  expect(o.snapshot().mcp.find((s) => s.name === "pg")!.connections[0]).toMatchObject({ state: "not_set_up", missingSecrets: ["DATABASE_URL"] });
  const updates = events.filter((e) => e.event === "mcp.updated");
  expect(updates.length).toBeGreaterThan(1);
  expect(updates.some((e) => e.event === "mcp.updated" && e.servers[0]!.connections[0]!.state === "checking")).toBe(true);
});

test("a required server that is not connected holds the agent; connect releases it and it starts", async () => {
  await open();
  const child = await o.spawnChild(parent(), "worker", "do the thing");
  expect(child.info).toMatchObject({ status: "held", role: "worker", name: "Worker #1" });
  expect(child.info.now).toBe("waits for MCP server github (me account)");
  expect(holds()).toHaveLength(1);
  expect(holds()[0]).toMatchObject({ agentId: child.info.id, agentName: "Worker #1", server: "github", account: "me" });
  expect(holds()[0]!.reason).toBe("Worker #1 needs github, which has no sign-in for the me account.");
  expect(lastHolds()).toHaveLength(1);
  expect(started).toEqual([]);
  // Held agents take no slot.
  expect(o.snapshot().accounts[0]).toMatchObject({ active: 0, queued: 0 });

  await signIn();
  expect(holds()).toEqual([]);
  expect(lastHolds()).toEqual([]);
  expect(started).toEqual([{ agent: "Worker #1", text: "do the thing", from: "Master" }]);
  // The same agent object, not a new one: the run is not restarted.
  expect([...o.snapshot().agents].filter((a) => a.role === "worker")).toHaveLength(1);
});

test("after the release the agent goes through the concurrency gate", async () => {
  await open();
  const child = await o.spawnChild(parent(), "worker", "task");
  o.limits.maxConcurrent = 0;
  await signIn();
  expect(holds()).toEqual([]);
  expect(child.info.status).toBe("queued");
  expect(child.info.now).toContain("waits for a slot");
  expect(started).toEqual([]);
  o.limits.maxConcurrent = 1;
  o.limitsChanged();
  expect(started.map((s) => s.agent)).toEqual(["Worker #1"]);
});

test("stopping a held agent removes its holds, and a later sign-in starts nothing", async () => {
  await open();
  const a = await o.spawnChild(parent(), "worker", "one");
  const b = await o.spawnChild(parent(), "worker", "two");
  expect(holds().map((h) => h.agentName)).toEqual(["Worker #1", "Worker #2"]);
  o.stop(a.info.id);
  expect(a.info.status).toBe("stopped");
  expect(holds().map((h) => h.agentName)).toEqual(["Worker #2"]);
  expect(lastHolds().map((h) => h.agentName)).toEqual(["Worker #2"]);
  await a.finished;
  await signIn();
  expect(started.map((s) => s.agent)).toEqual(["Worker #2"]);
  expect(b.info.status).toBe("held"); // start is faked, so the status is untouched
});

test("messages sent to a held agent are kept for the start", async () => {
  await open();
  const child = await o.spawnChild(parent(), "worker", "task");
  o.sendToAgent(child.info.id, "also check the tests");
  // The user's message waits in the queue; its `user` line is recorded when it is delivered at the start.
  expect(child.events).toEqual([]);
  expect(child.queueItems().map((i) => i.text)).toEqual(["also check the tests"]);
  expect(child.info.status).toBe("held");
});

test("a required server that is not in the registry holds the agent too", async () => {
  await open();
  const child = await o.spawnChild(parent(), "ghosty", "task");
  expect(child.info.status).toBe("held");
  expect(holds()[0]!.reason).toBe("Ghosty #1 needs not-in-registry, which is not in the MCP registry.");
});

test("a role without servers is not held and costs no session", async () => {
  await open();
  const before = sessions.opened.length;
  const child = await o.spawnChild(parent(), "plain", "task");
  expect(child.info.status).toBe("starting");
  expect(sessions.opened.length).toBe(before);
  expect(started).toHaveLength(1);
});

test("a stale connected state is checked again before the decision; a fresh one is not", async () => {
  await open();
  sessions.needsAuth.clear(); // github works for this account now, but the stored state still says needs_login
  const a = await o.spawnChild(parent(), "worker", "one");
  expect(a.info.status).toBe("starting"); // the pre-flight check found it connected
  expect(holds()).toEqual([]);
  const opened = sessions.opened.length;
  const b = await o.spawnChild(parent(), "worker", "two");
  expect(b.info.status).toBe("starting");
  expect(sessions.opened.length).toBe(opened); // connected and younger than 5 minutes: no new check
});

test("an optional server that is not connected is left out and the first message says so", async () => {
  await open();
  const soft = await o.spawnChild(parent(), "soft", "task");
  expect(soft.info.status).toBe("starting");
  expect(holds()).toEqual([]);
  expect(soft.firstMessage("task")).toBe('task\n\nNote: the MCP server "github" is not available in this session.');
  const opts = (soft as any).buildOptions();
  expect(Object.keys(opts.mcpServers)).toEqual(["metal"]);
});

test("a connected server is passed to the session next to metal; its tools follow the role's rules", async () => {
  await open();
  await signIn();
  const soft = await o.spawnChild(parent(), "soft", "task");
  expect(soft.firstMessage("task")).toBe("task");
  const opts = (soft as any).buildOptions();
  expect(Object.keys(opts.mcpServers).sort()).toEqual(["github", "metal"]);
  expect(opts.mcpServers.github).toEqual({ type: "http", url: "https://example/mcp" });
  // soft has a matching allowed_tools rule, worker has none: its calls go to the inbox.
  expect(isPreApproved(o.rulesFor(soft.role), "mcp__github__get_file", {}, project)).toBe(true);
  const worker = await o.spawnChild(parent(), "worker", "task");
  expect(isPreApproved(o.rulesFor(worker.role), "mcp__github__get_file", {}, project)).toBe(false);
  expect(Object.keys((worker as any).buildOptions().mcpServers).sort()).toEqual(["github", "metal"]);
  expect((worker as any).buildOptions().allowedTools).not.toContain("mcp__github__get_file");
});

test("Master is held too, keeps what the user sends meanwhile, and starts with the first message", async () => {
  await open();
  const info = await o.sendToMaster("first question");
  expect(info.status).toBe("held");
  expect(holds()[0]).toMatchObject({ agentName: "Master", server: "github" });
  const second = await o.sendToMaster("second question");
  expect(second.id).toBe(info.id); // the same Master, not another one
  expect(o.snapshot().agents.filter((a) => a.role === "master")).toHaveLength(1);
  expect(started).toEqual([]);
  await signIn();
  expect(started).toEqual([{ agent: "Master", text: "first question", from: "you" }]);
  expect(((o as any).master as any).queueItems().map((i: any) => i.text)).toEqual(["second question"]);
});

test("a hold is released by any check, and a failing check keeps it", async () => {
  await open();
  const child = await o.spawnChild(parent(), "worker", "task");
  sessions.script.set("github", () => ({ status: "failed", error: "ECONNREFUSED" }));
  o.mcpCheck("github", "me");
  await o.mcp.settled();
  expect(holds()).toHaveLength(1);
  sessions.script.clear();
  sessions.needsAuth.clear();
  o.mcpCheck("github", null);
  await o.mcp.settled();
  await tick();
  expect(holds()).toEqual([]);
  expect(started.map((s) => s.agent)).toEqual(["Worker #1"]);
  expect(child.info.status).toBe("held");
});

test("requests: names are validated, secret.set checks the key, signout and reconnect", async () => {
  await open();
  expect(() => o.mcpCheck("nope", null)).toThrow(/unknown MCP server/);
  expect(() => o.mcpCheck(null, "nope")).toThrow(/unknown account/);
  expect(o.mcpCheck(null, null)).toBeNull();
  await o.mcp.settled();
  await expect(o.mcpConnect("pg", "me")).rejects.toThrow(/does not use a browser sign-in/);
  await expect(o.mcpSecretSet("pg", "me", "NOPE", "v")).rejects.toThrow(/not a secret of pg/);
  expect(await o.mcpSecretSet("pg", "me", "DATABASE_URL", "postgres://u:p@h/db")).toBeNull();
  await o.mcp.settled();
  expect(o.snapshot().mcp.find((s) => s.name === "pg")!.connections[0]!.state).toBe("connected");
  expect(secrets.entries.get(secretAccount("me", "pg", "DATABASE_URL"))).toBe("postgres://u:p@h/db");
  expect(JSON.stringify(events)).not.toContain("postgres://u:p@h/db");
  expect(await o.mcpSignOut("pg", "me")).toBeNull();
  await o.mcp.settled();
  expect(secrets.entries.size).toBe(0);
  expect(await o.mcpReconnect("pg")).toBeNull();
  await expect(o.mcpReconnect("nope")).rejects.toThrow(/unknown MCP server/);
});

test("reconnect and the automatic reconnect after a sign-in reach the open sessions that have the server", async () => {
  await open();
  await signIn();
  const soft = await o.spawnChild(parent(), "soft", "task");
  const calls: string[] = [];
  (soft as any).q = { reconnectMcpServer: async (n: string) => void calls.push(n) };
  await o.mcpReconnect("github");
  expect(calls).toEqual(["github"]);
  // A sign-in of another account does nothing to it; one for its own account reconnects.
  (o as any).reconnectAgents("github", "other");
  (o as any).reconnectAgents("github", "me");
  await tick();
  expect(calls).toEqual(["github", "github"]);
});

test("mcp.updated: quick changes with a delay give one event with the last state; none after shutdown", async () => {
  o.shutdown();
  events = [];
  o = new Orchestrator((e) => events.push(e), {
    probe: async (_a, state) => {
      state.ok = true;
      state.checked = true;
    },
    mcp: { secrets, sessions, timing: { pollMs: 1, checkTimeoutMs: 50, connectPollMs: 5, connectTimeoutMs: 5000 } },
    watch: { mcpDebounceMs: 40 },
  });
  const changed = () => (o as unknown as { mcpChanged(): void }).mcpChanged();
  const updates = () => events.filter((e) => e.event === "mcp.updated");
  changed();
  changed();
  changed();
  expect(updates()).toHaveLength(0);
  await Bun.sleep(80);
  expect(updates()).toHaveLength(1);
  const e = updates()[0]!;
  expect(e.event === "mcp.updated" && e.servers).toEqual(o.mcp.list());
  changed();
  o.shutdown();
  await Bun.sleep(80);
  expect(updates()).toHaveLength(1);
});

test("agents write commits and pull requests without a Claude attribution trailer", async () => {
  await open();
  const soft = await o.spawnChild(parent(), "soft", "task");
  expect((soft as any).buildOptions().settings).toEqual({ attribution: { commit: "", pr: "" } });
});
