import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import type { Event } from "../src/protocol";

// The config folder is a temp one, so these tests never touch ~/.config/metal.
let base: string;
let project: string;
let saved: string | undefined;

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-orch-"));
  project = join(base, "project");
  mkdirSync(project);
  mkdirSync(join(base, "config"));
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml"); // keep the repo's built-in registry out
});

afterEach(() => {
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
});

test("limits.set writes the file, merges, and sends limits.updated", () => {
  const events: Event[] = [];
  const o = new Orchestrator((e) => events.push(e), { probe: async (_a, state) => void Object.assign(state, { ok: true, checked: true }) });
  const snap = o.openProject(project);
  expect(snap.limitLayers).toEqual({ global: {}, project: {} });
  expect(snap.messages).toEqual([]);

  o.setLimit("global", "maxConcurrent", null, 2);
  o.setLimit("project", "maxConcurrent", null, 1);
  o.setLimit("project", "maxConcurrentByAccount", "me", 4);
  const updated = events.filter((e) => e.event === "limits.updated");
  expect(updated).toHaveLength(3);
  const last = updated[2]!;
  if (last.event !== "limits.updated") throw new Error("unreachable");
  expect(last.limits.maxConcurrent).toBe(1);
  expect(last.limits.maxConcurrentByAccount).toEqual({ me: 4 });
  expect(last.limitLayers).toEqual({ global: { maxConcurrent: 2 }, project: { maxConcurrent: 1, maxConcurrentByAccount: { me: 4 } } });
  expect(readFileSync(join(base, "config", "settings.toml"), "utf8")).toBe("[limits]\nmax_concurrent = 2\n");

  // Clearing the project value lets the global one show through.
  o.setLimit("project", "maxConcurrent", null, null);
  expect(o.snapshot().limits.maxConcurrent).toBe(2);
  expect(o.snapshot().limitLayers.project).toEqual({ maxConcurrentByAccount: { me: 4 } });

  expect(() => o.setLimit("project", "maxDepth", null, 0)).toThrow(/whole number/);
  expect(() => o.setLimit("global", "maxConcurrentByAccount", null, 1)).toThrow(/account/);
  expect(updated).toHaveLength(3);
  o.shutdown();
});

test("a project limit needs an open project", () => {
  const o = new Orchestrator(() => {});
  expect(() => o.setLimit("project", "maxDepth", null, 2)).toThrow(/open a project/);
  o.setLimit("global", "asksPerPair", null, 2);
  expect(o.snapshot().limits.asksPerPair).toBe(2);
  o.shutdown();
});

test("questions and approvals reach the message log", async () => {
  const events: Event[] = [];
  const o = new Orchestrator((e) => events.push(e), { probe: async (_a, state) => void Object.assign(state, { ok: true, checked: true }) });
  o.openProject(project);
  const agent = Object.assign(Object.create(AgentSession.prototype), { info: { id: "a2", name: "Explorer #1", cwd: project }, role: { title: "Explorer", name: "explorer", allowedTools: [] } });

  o.askQuestion(agent, { kind: "user" }, "Which\nfile?");
  const q = events.find((e) => e.event === "question.asked");
  if (q?.event !== "question.asked") throw new Error("no question");
  o.answerQuestion(q.question.id, "README.md"); // the (fake) asker cannot receive the answer; the log has it

  const decision = o.requestApproval(agent, "Bash", { command: "cargo tree" });
  const ap = events.find((e) => e.event === "approval.requested");
  if (ap?.event !== "approval.requested") throw new Error("no approval");
  o.resolveApproval(ap.approval.id, "allow_always");
  expect(await decision).toBe("allow");

  const lines = o.snapshot().messages.map((m) => `${m.seq} ${m.from} > ${m.to} [${m.kind}] ${m.text}`);
  expect(lines).toEqual([
    "0 Explorer #1 > You [you] Question: Which file?",
    "1 You > Explorer #1 [you] README.md",
    "2 Explorer #1 > You [you] Approval needed: Bash: cargo tree",
    "3 You > Explorer #1 [you] Allowed always for role: Bash: cargo tree",
  ]);
  const logged = events.filter((e) => e.event === "message.logged");
  expect(logged).toHaveLength(4);
  expect(o.snapshot().messages[0]).toMatchObject({ fromId: "a2", toId: null });
  expect(o.snapshot().messages[1]).toMatchObject({ fromId: null, toId: "a2" });
  o.shutdown();
});

test("one Always releases the other waiting calls the new rule allows, and the rule survives a restart", async () => {
  const events: Event[] = [];
  const o = new Orchestrator((e) => events.push(e), { probe: async (_a, state) => void Object.assign(state, { ok: true, checked: true }) });
  o.openProject(project);
  const mk = (id: string) => Object.assign(Object.create(AgentSession.prototype), { info: { id, name: id, cwd: project }, role: { title: "Explorer", name: "explorer", allowedTools: [] } });
  const first = o.requestApproval(mk("a1"), "Bash", { command: "git fetch origin" });
  const sibling = o.requestApproval(mk("a2"), "Bash", { command: "git fetch --all" });
  const other = o.requestApproval(mk("a3"), "Bash", { command: "git log" });
  const pending = () => events.filter((e) => e.event === "approval.requested").map((e) => (e as any).approval.id as string);
  const [id1] = pending();
  o.resolveApproval(id1!, "allow_always");
  expect(await first).toBe("allow");
  expect(await sibling).toBe("allow");
  expect(events.filter((e) => e.event === "approval.resolved")).toHaveLength(2);
  o.resolveApproval(pending()[2]!, "deny");
  expect(await other).toBe("deny");
  expect((o as any).runtimeRules.get("explorer")).toEqual(["Bash(git fetch)", "Bash(git fetch *)"]);
  o.shutdown();

  const again = new Orchestrator(() => {}, { probe: async (_a, state) => void Object.assign(state, { ok: true, checked: true }) });
  again.openProject(project);
  expect((again as any).runtimeRules.get("explorer")).toEqual(["Bash(git fetch)", "Bash(git fetch *)"]);
  again.shutdown();
});
