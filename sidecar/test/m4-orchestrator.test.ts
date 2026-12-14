import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { Event as EventSchema, Snapshot, type Event } from "../src/protocol";
import { git } from "../src/worktree";

let base: string;
let project: string;
let saved: string | undefined;
let events: Event[];
let started: { agent: string; text: string | null; message: string | null }[];
let o: Orchestrator;
const spies: { mockRestore(): void }[] = [];

const ROLE = (name: string, extra = "") =>
  `---\nname: ${name}\nmodel: claude-haiku-5-5\ntools: [Read]\nmetal_tools: [report_result, memory_read, memory_write, memory_search, memory_delete, artifact_put, artifact_get, artifact_list, task_create, task_update, task_list]\n${extra}---\nYou are ${name}.\n`;

/** Polls until `f` is true. `again` runs every 300 ms of waiting (a file watcher can miss a change made right after it started, when the machine is busy). */
async function until(what: string, f: () => boolean, again?: () => void, ms = 3000) {
  const end = Date.now() + ms;
  let next = Date.now() + 300;
  while (!f()) {
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    if (again && Date.now() >= next) {
      again();
      next = Date.now() + 300;
    }
    await Bun.sleep(5);
  }
}

async function g(cwd: string, ...args: string[]) {
  const r = await git(cwd, ["-c", "user.name=Test", "-c", "user.email=test@example.com", ...args]);
  if (r.code !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr}`);
  return r.stdout;
}

async function gitProject() {
  await g(project, "init", "-b", "main");
  await g(project, "config", "user.name", "Test");
  await g(project, "config", "user.email", "test@example.com");
  writeFileSync(join(project, "a.txt"), "one\n");
  await g(project, "add", "a.txt");
  await g(project, "commit", "-m", "first");
}

function makeOrchestrator() {
  events = [];
  return new Orchestrator((e) => events.push(e), {
    watch: { worktreePollMs: 50, notesDebounceMs: 30 },
    disk: { size: async () => null }, // folder sizes come in later and send the list again: tested in worktree-cleanup.test.ts
    worktrees: { idleInspectMs: 0 }, // the 60 s reuse of a look at an idle worktree is tested in worktree.test.ts and waiting.test.ts
    probe: async (_a, state) => {
      state.ok = true;
      state.checked = true;
    },
  });
}

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-m4-"));
  project = join(base, "project");
  mkdirSync(join(project, ".metal", "roles"), { recursive: true });
  mkdirSync(join(base, "config"));
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  const roles = join(project, ".metal", "roles");
  writeFileSync(join(roles, "dev.md"), ROLE("dev", "isolation: worktree\n"));
  writeFileSync(join(roles, "checker.md"), ROLE("checker"));
  writeFileSync(join(roles, "boss.md"), ROLE("boss", "can_spawn: [dev, checker]\n"));
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml");
  started = [];
  spies.push(
    spyOn(AgentSession.prototype, "start").mockImplementation(function (this: AgentSession, text: string | null, _from: string) {
      started.push({ agent: this.info.name, text, message: text === null ? null : this.firstMessage(text) });
    }),
  );
  o = makeOrchestrator();
});

afterEach(() => {
  // Everything the orchestrator sent, and its snapshot, matches the wire schema.
  for (const e of events) EventSchema.parse(e);
  Snapshot.parse(o.snapshot());
  o.shutdown();
  for (const s of spies.splice(0)) s.mockRestore();
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
});

const boss = () =>
  Object.assign(Object.create(AgentSession.prototype), {
    info: { id: "a0", name: "Boss", depth: 0 },
    role: { name: "boss", title: "Boss", canSpawn: ["dev", "checker"] },
  }) as AgentSession;

const agent = (id: string, name: string, role: string, title: string) =>
  Object.assign(Object.create(AgentSession.prototype), { info: { id, name }, role: { name: role, title, metalTools: [] } }) as AgentSession;

const last = <T extends Event["event"]>(name: T) => events.filter((e) => e.event === name).at(-1) as Extract<Event, { event: T }>;

// ---- notes -----------------------------------------------------------------

test("an agent's write is on disk, tracked, logged as a memory message and sent as memory.updated", () => {
  const snap = o.openProject(project);
  expect(snap.notes).toEqual([]);
  expect(last("memory.updated").notes).toEqual([]); // sent once at open
  const dev = agent("a4", "Dev #1", "dev", "Dev");
  expect(o.memoryWrite(dev, "shared", "decisions/auth.md", "# Auth\nuse the keychain\n")).toContain("Saved decisions/auth.md");
  expect(readFileSync(join(project, ".metal/memory/shared/decisions/auth.md"), "utf8")).toContain("keychain");
  const note = last("memory.updated").notes[0]!;
  expect(note).toMatchObject({ scope: "shared", role: null, path: "decisions/auth.md", title: "Auth" });
  expect(note.writers).toMatchObject([{ agentId: "a4", name: "Dev #1" }]);
  expect(note.readers).toEqual([]);
  expect(o.snapshot().messages.at(-1)).toMatchObject({ fromId: "a4", from: "Dev #1", toId: null, to: "Shared notes", kind: "memory", text: "decisions/auth.md" });

  // A role write goes to the writer's own role folder.
  o.memoryWrite(dev, "role", "cmd.md", "# Cmd\n");
  expect(existsSync(join(project, ".metal/memory/roles/dev/cmd.md"))).toBe(true);
  expect(o.snapshot().messages.at(-1)).toMatchObject({ to: "Dev memory" });

  // Reading records the reader and sends the list; the user's own read does not.
  const reader = agent("a5", "Checker #1", "checker", "Checker");
  expect(o.memoryRead(reader, "shared", "decisions/auth.md")).toContain("keychain");
  expect(last("memory.updated").notes.find((n) => n.path === "decisions/auth.md")!.readers).toMatchObject([{ agentId: "a5", name: "Checker #1" }]);
  const before = events.length;
  expect(o.memoryReadRequest("shared", null, "decisions/auth.md").body).toContain("keychain");
  expect(events.length).toBe(before);
  // A role's memory is not reachable by another role: its scope is always the caller's own folder.
  expect(() => o.memoryRead(reader, "role", "cmd.md")).toThrow(/no note/);
  expect(() => o.memoryRead(reader, "shared", "../x.md")).toThrow();
  expect(() => o.memoryWrite(reader, "shared", "/etc/x.md", "x")).toThrow();
});

test("memory.search sees shared notes and the caller's role memory, and records no reads", () => {
  o.openProject(project);
  const dev = agent("a4", "Dev #1", "dev", "Dev");
  const other = agent("a5", "Checker #1", "checker", "Checker");
  o.memoryWrite(dev, "shared", "x.md", "# X\nKeychain\n");
  o.memoryWrite(dev, "role", "mine.md", "# Mine\nkeychain too\n");
  o.memoryWrite(other, "role", "theirs.md", "# Theirs\nkeychain also\n");
  const out = o.memorySearch(dev, "keychain", undefined);
  expect(out).toContain("[shared] x.md");
  expect(out).toContain("[role] mine.md");
  expect(out).not.toContain("theirs.md");
  expect(o.memorySearch(dev, "keychain", "shared")).not.toContain("mine.md");
  expect(o.snapshot().notes.every((n) => n.readers.length === 0)).toBe(true);
});

test("the user's read and write: write is recorded as You and logged as from You", () => {
  o.openProject(project);
  expect(o.memoryWriteRequest("shared", null, "conventions/errors.md", "# Errors\n", null)).toEqual({ conflict: null });
  expect(o.memoryWriteRequest("role", "developer", "b.md", "# B\n", null)).toEqual({ conflict: null });
  const notes = o.snapshot().notes;
  expect(notes.map((n) => `${n.scope}/${n.role}/${n.path}`)).toEqual(["shared/null/conventions/errors.md", "role/developer/b.md"]);
  expect(notes[0]!.writers).toMatchObject([{ agentId: null, name: "You" }]);
  expect(o.snapshot().messages.map((m) => `${m.from}>${m.to} ${m.kind} ${m.text}`)).toEqual(["You>Shared notes memory conventions/errors.md", "You>Developer memory memory b.md"]);
  expect(() => o.memoryWriteRequest("role", null, "b.md", "x", null)).toThrow(/role name/);
  expect(() => o.memoryWriteRequest("role", "nonesuch", "b.md", "x", null)).toThrow(/no role "nonesuch"/);
  expect(() => o.memoryReadRequest("role", "nonesuch", "b.md")).toThrow(/no role "nonesuch"/);
  expect(o.memoryReadRequest("role", "developer", "b.md").body).toBe("# B\n");
});

test("accesses of earlier runs stay, with no agent id; hand-made files appear", () => {
  o.openProject(project);
  o.memoryWrite(agent("a4", "Dev #1", "dev", "Dev"), "shared", "x.md", "# X\n");
  o.shutdown();
  writeFileSync(join(project, ".metal/memory/shared/by-hand.md"), "# By hand\n");
  o = makeOrchestrator();
  const notes = o.openProject(project).notes;
  expect(notes.map((n) => n.path)).toEqual(["by-hand.md", "x.md"]);
  expect(notes[1]!.writers).toMatchObject([{ agentId: null, name: "Dev #1" }]);
  expect(notes[0]!.writers).toEqual([]);
});

test("role memory goes into the first message and counts as read; a shared-notes line is added", async () => {
  mkdirSync(join(project, ".metal/memory/roles/checker"), { recursive: true });
  writeFileSync(join(project, ".metal/memory/roles/checker/cmd.md"), "# Commands\nrun bun test\n");
  mkdirSync(join(project, ".metal/memory/shared"), { recursive: true });
  writeFileSync(join(project, ".metal/memory/shared/a.md"), "# A\n");
  o.openProject(project);
  const child = await o.spawnChild(boss(), "checker", "check it");
  expect(child.info.status).not.toBe("held");
  expect(started).toHaveLength(1);
  const m = started[0]!.message!;
  expect(m.startsWith("check it\n\n")).toBe(true);
  expect(m).toContain("## Checker memory");
  expect(m).toContain("run bun test");
  expect(m).toContain("There is 1 shared note in this project. Use memory_search");
  const note = last("memory.updated").notes.find((n) => n.role === "checker")!;
  expect(note.readers).toMatchObject([{ name: "Checker #1" }]);
});

// ---- artifacts -------------------------------------------------------------

test("artifact_put: on disk, tracked, logged as an artifact message, sent as artifacts.updated; the kind is guessed and kept", () => {
  const snap = o.openProject(project);
  expect(snap.artifacts).toEqual([]);
  expect(last("artifacts.updated").artifacts).toEqual([]); // sent once at open
  const dev = agent("a4", "Dev #1", "dev", "Dev");
  expect(o.artifactPut(dev, "dev-1.diff", "--- a\n+++ b\n", undefined)).toBe("Saved artifact dev-1.diff (12 bytes). Pass this name to others instead of the content.");
  expect(readFileSync(join(project, ".metal/artifacts/dev-1.diff"), "utf8")).toBe("--- a\n+++ b\n");
  const a = last("artifacts.updated").artifacts[0]!;
  expect(a).toMatchObject({ name: "dev-1.diff", kind: "diff", size: 12 });
  expect(a.writers).toMatchObject([{ agentId: "a4", name: "Dev #1" }]);
  expect(a.readers).toEqual([]);
  expect(o.snapshot().messages.at(-1)).toMatchObject({ fromId: "a4", from: "Dev #1", toId: null, to: "Artifacts", kind: "artifact", text: "dev-1.diff" });

  // A kind given wins; an overwrite without one keeps the stored kind, and by another agent too.
  o.artifactPut(dev, "reports/x.md", "# X", "report");
  expect(last("artifacts.updated").artifacts.find((x) => x.name === "reports/x.md")!.kind).toBe("report");
  const other = agent("a5", "Checker #1", "checker", "Checker");
  o.artifactPut(other, "reports/x.md", "# X2", undefined);
  const x = last("artifacts.updated").artifacts.find((n) => n.name === "reports/x.md")!;
  expect(x.kind).toBe("report");
  expect(x.writers.map((w) => w.name)).toEqual(["Checker #1", "Dev #1"]);
  o.artifactPut(other, "reports/x.md", "# X3", "plan");
  expect(last("artifacts.updated").artifacts.find((n) => n.name === "reports/x.md")!.kind).toBe("plan");

  // Refused: bad names, too large.
  expect(() => o.artifactPut(dev, "../x.md", "x", undefined)).toThrow();
  expect(() => o.artifactPut(dev, "big.txt", "a".repeat(1_000_001), undefined)).toThrow(/1 MB/);
  expect(existsSync(join(project, ".metal/artifacts/big.txt"))).toBe(false);
});

test("artifact_get pages, records the reader and sends the list; artifact_list names who made it", () => {
  o.openProject(project);
  const dev = agent("a4", "Dev #1", "dev", "Dev");
  const reader = agent("a5", "Checker #1", "checker", "Checker");
  expect(o.artifactList(reader)).toBe("No artifacts yet.");
  o.artifactPut(dev, "plan.md", "p".repeat(25_000), "plan");
  const page = o.artifactGet(reader, "plan.md", undefined, undefined);
  expect(page.startsWith("p".repeat(20_000) + "\n[5000 more characters remain")).toBe(true);
  expect(page).toContain("offset 20000");
  expect(last("artifacts.updated").artifacts[0]!.readers).toMatchObject([{ agentId: "a5", name: "Checker #1" }]);
  expect(o.artifactGet(reader, "plan.md", 20_000, 100_000)).toBe("p".repeat(5000));
  expect(o.artifactList(reader)).toMatch(/^plan\.md \| plan \| by Dev #1 \| 25000 bytes \| updated /);
  expect(() => o.artifactGet(reader, "nope.md", undefined, undefined)).toThrow(/Existing artifacts: plan\.md/);
  expect(() => o.artifactGet(reader, "../x", undefined, undefined)).toThrow();
});

test("the user's artifact.read is a read by You, cut at 200 000 characters", () => {
  o.openProject(project);
  const dev = agent("a4", "Dev #1", "dev", "Dev");
  o.artifactPut(dev, "a.md", "# A\n", undefined);
  const before = events.filter((e) => e.event === "artifacts.updated").length;
  expect(o.artifactReadRequest("a.md")).toEqual({ body: "# A\n", truncated: false });
  expect(events.filter((e) => e.event === "artifacts.updated").length).toBe(before + 1);
  expect(last("artifacts.updated").artifacts[0]!.readers).toMatchObject([{ agentId: null, name: "You" }]);
  writeFileSync(join(project, ".metal/artifacts/long.txt"), "x".repeat(200_001));
  const r = o.artifactReadRequest("long.txt");
  expect(r.truncated).toBe(true);
  expect(r.body).toHaveLength(200_000);
  expect(() => o.artifactReadRequest("missing.md")).toThrow(/no artifact/);
});

test("hand-made files are listed without writers; deleted ones drop out; earlier runs keep their accesses", () => {
  o.openProject(project);
  const dev = agent("a4", "Dev #1", "dev", "Dev");
  o.artifactPut(dev, "kept.md", "# K", undefined);
  o.artifactPut(dev, "gone.md", "# G", undefined);
  o.shutdown();
  writeFileSync(join(project, ".metal/artifacts/by-hand.patch"), "x");
  rmSync(join(project, ".metal/artifacts/gone.md"));
  o = makeOrchestrator();
  const list = o.openProject(project).artifacts;
  expect(list.map((a) => a.name).sort()).toEqual(["by-hand.patch", "kept.md"]);
  expect(list.find((a) => a.name === "by-hand.patch")).toMatchObject({ kind: "diff", writers: [] });
  expect(list.find((a) => a.name === "kept.md")!.writers).toMatchObject([{ agentId: null, name: "Dev #1" }]);
});

test("the artifacts watcher sends outside changes once, and nothing for the sidecar's own writes", async () => {
  o.openProject(project);
  await Bun.sleep(50);
  const count = () => events.filter((e) => e.event === "artifacts.updated").length;
  const start = count();
  const file = join(project, ".metal/artifacts/hand.md");
  writeFileSync(file, "# Hand\n");
  await Bun.sleep(400);
  expect(count()).toBe(start + 1);
  expect(last("artifacts.updated").artifacts.map((a) => a.name)).toEqual(["hand.md"]);
  o.artifactPut(agent("a4", "Dev #1", "dev", "Dev"), "own.md", "x", undefined);
  await Bun.sleep(400);
  expect(count()).toBe(start + 2);
  rmSync(file);
  await Bun.sleep(400);
  expect(count()).toBe(start + 3);
  expect(last("artifacts.updated").artifacts.map((a) => a.name)).toEqual(["own.md"]);
  o.shutdown();
  const n = events.length;
  writeFileSync(join(project, ".metal/artifacts/late.md"), "x");
  await Bun.sleep(200);
  expect(events.length).toBe(n);
});

test("the first message says how many artifacts exist, when the role has artifact_list", async () => {
  o.openProject(project);
  await o.spawnChild(boss(), "checker", "first"); // none yet
  expect(started[0]!.message).not.toContain("artifact");
  o.artifactPut(agent("a4", "Dev #1", "dev", "Dev"), "a.md", "x", undefined);
  o.artifactPut(agent("a4", "Dev #1", "dev", "Dev"), "b.md", "x", undefined);
  await o.spawnChild(boss(), "checker", "second");
  expect(started[1]!.message).toContain("2 artifacts exist; artifact_list shows them.");
});

// ---- tasks -----------------------------------------------------------------

test("tasks: create, update, list, events, owner rules and persistence across runs", async () => {
  o.openProject(project);
  const lead = agent("a1", "Boss", "boss", "Boss");
  const dev = await o.spawnChild(boss(), "checker", "x"); // an agent of this run, so it can own tasks
  const devId = dev.info.id;
  expect(o.taskCreate(lead, { title: "Token storage", detail: "keychain" })).toBe("Created task #1.");
  expect(last("task.updated").task).toMatchObject({ id: 1, status: "todo", owner: null, createdBy: "Boss" });
  expect(o.taskCreate(dev, { title: "Docs", owner: "me" })).toBe("Created task #2.");
  expect(last("task.updated").task).toMatchObject({ ownerId: devId, owner: "Checker #1" }); // "me" is the caller
  expect(() => o.taskCreate(lead, { title: "x", owner: "user" })).toThrow(/no agent "user"/);
  expect(() => o.taskCreate(lead, { title: "x", owner: "none" })).toThrow(/no agent "none"/);
  expect(() => o.taskCreate(lead, { title: "x", owner: "a99" })).toThrow(/no agent "a99"/);

  o.taskUpdate(dev, { id: 1, status: "doing" });
  expect(last("task.updated").task).toMatchObject({ status: "doing", ownerId: devId, owner: "Checker #1" });
  o.taskUpdate(dev, { id: 1, status: "blocked", note: "waits for the decision" });
  o.taskUpdate(lead, { id: 2, owner: "none" });
  expect(last("task.updated").task).toMatchObject({ id: 2, owner: null, ownerId: null });
  o.taskUpdate(dev, { id: 2, owner: "me" });
  expect(last("task.updated").task).toMatchObject({ id: 2, ownerId: devId });
  o.taskUpdate(lead, { id: 2, owner: devId });
  expect(last("task.updated").task).toMatchObject({ ownerId: devId });
  expect(() => o.taskUpdate(lead, { id: 7, status: "done" })).toThrow(/no task 7/);
  expect(o.taskList(lead, "blocked")).toBe(`#1 [blocked] (Checker #1 ${devId}) Token storage - waits for the decision`);
  expect(o.snapshot().tasks.map((t) => t.id)).toEqual([1, 2]);

  // The next run sees the tasks. The owner was open at shutdown, so it is interrupted and keeps its id; once it is stopped the task has the name only.
  o.shutdown();
  o = makeOrchestrator();
  const tasks = o.openProject(project).tasks;
  expect(tasks).toHaveLength(2);
  expect(tasks[0]).toMatchObject({ id: 1, owner: "Checker #1", ownerId: devId, status: "blocked" });
  o.stop(devId);
  expect(o.snapshot().tasks[0]).toMatchObject({ id: 1, owner: "Checker #1", ownerId: null, status: "blocked" });
  expect(o.taskCreate(lead, { title: "third" })).toBe("Created task #3.");
});

// ---- worktrees -------------------------------------------------------------

test("a project that is not a git repository: the agent works in the project folder with a note and a warning", async () => {
  o.openProject(project);
  const child = await o.spawnChild(boss(), "dev", "change it");
  await until("the agent to start", () => started.length === 1);
  expect(started).toHaveLength(1);
  expect(child.info).toMatchObject({ cwd: project, branch: null });
  expect(started[0]!.message).toContain("not a git repository");
  const warn = events.find((e) => e.event === "log" && e.level === "warn" && e.message.includes("no worktree"));
  expect(warn).toBeDefined();
  expect(o.snapshot().worktrees).toEqual([]);
});

test("a developer gets a worktree on metal/<run>/<role>-<n>; the list is sent; a clean one is removed when it closes", async () => {
  await gitProject();
  await o.openProject(project) && (await o.ready());
  expect(last("worktrees.updated").worktrees).toEqual([]);
  const child = await o.spawnChild(boss(), "dev", "change it");
  await Bun.sleep(300);
  const branch = "metal/run-1/dev-1";
  const path = join(project, ".metal", "worktrees", "run-1-dev-1");
  expect(child.info).toMatchObject({ cwd: path, branch });
  expect(started).toHaveLength(1);
  expect(started[0]!.message).not.toContain("not a git repository");
  expect(existsSync(join(path, "a.txt"))).toBe(true);
  expect(o.snapshot().worktrees).toEqual([{ branch, path, base: "main", agentId: child.info.id, agent: "Dev #1", state: "active", ahead: 0, dirty: false, files: 0, added: 0, removed: 0, unmergedCommits: [], forkSha: expect.stringMatching(/^[0-9a-f]{40}$/) }]);
  expect(last("worktrees.updated").worktrees).toHaveLength(1);

  // It stops without changing anything: the worktree and branch go, and the spawner is told.
  child.stop("done");
  const result = await child.finished;
  expect(result).toContain("had no commits and no changes, so it was removed");
  expect(existsSync(path)).toBe(false);
  await until("the list without it", () => last("worktrees.updated").worktrees.length === 0); // the result no longer waits for the list
  expect((await g(project, "branch", "--list", branch)).trim()).toBe("");
});

test("committed work is kept and reported; in_worktree_of puts a checker in that folder; merge and remove through the requests", async () => {
  await gitProject();
  o.openProject(project);
  await o.ready();
  const dev = await o.spawnChild(boss(), "dev", "change it");
  await Bun.sleep(300);
  const wt = dev.info.cwd;
  writeFileSync(join(wt, "b.txt"), "two\n");
  await g(wt, "add", "b.txt");
  await g(wt, "commit", "-m", "add b");

  // A checker started in the developer's worktree: same folder and branch, and the developer's folder is not removed under it.
  const checker = await o.spawnChild(boss(), "checker", "check b", dev.info.id);
  await Bun.sleep(30);
  expect(checker.info).toMatchObject({ cwd: wt, branch: dev.info.branch });
  expect(started.map((s) => s.agent)).toEqual(["Dev #1", "Checker #1"]);
  await expect(o.spawnChild(boss(), "checker", "x", "a99")).rejects.toThrow(/no agent "a99"/);
  await expect(o.spawnChild(boss(), "checker", "x", "a0")).rejects.toThrow(/no agent "a0"/);

  dev.stop("done");
  const result = await dev.finished;
  expect(result).toContain(`Worktree: branch ${dev.info.branch}, 1 commit ahead of main, no uncommitted changes`);
  expect(result).toContain(`in_worktree_of "${dev.info.id}"`);
  // Still used by the checker: active, not removable, not mergeable.
  await until("the list after the close", () => o.snapshot().worktrees[0]?.ahead === 1); // the result no longer waits for the list
  expect(o.snapshot().worktrees[0]).toMatchObject({ state: "active", ahead: 1 });
  await expect(o.worktreeMerge(dev.info.branch!)).rejects.toThrow(/still working/);
  checker.stop("done");
  await checker.finished;
  await until("the list after the checker closed", () => o.snapshot().worktrees[0]?.state === "unmerged"); // a sharer's close does not wait for the list
  expect(o.snapshot().worktrees[0]).toMatchObject({ state: "unmerged", ahead: 1, dirty: false, agentId: dev.info.id });
  expect(existsSync(wt)).toBe(true);

  // A spawn into a worktree that is gone is refused.
  await expect(o.worktreeRemove(dev.info.branch!, false)).rejects.toThrow(/not merged/);
  expect(await o.worktreeMerge(dev.info.branch!)).toBeNull();
  expect(readFileSync(join(project, "b.txt"), "utf8")).toBe("two\n");
  expect(o.snapshot().worktrees).toEqual([]);
  expect(existsSync(wt)).toBe(false);
  expect(last("worktrees.updated").worktrees).toEqual([]);
  await expect(o.spawnChild(boss(), "checker", "x", dev.info.id)).rejects.toThrow(/removed/);
});

test("dirty work is kept after the agent closes, and worktree.remove with force discards it", async () => {
  await gitProject();
  o.openProject(project);
  await o.ready();
  const dev = await o.spawnChild(boss(), "dev", "change it");
  await Bun.sleep(300);
  writeFileSync(join(dev.info.cwd, "wip.txt"), "wip");
  dev.stop("done");
  const result = await dev.finished;
  expect(result).toContain("UNCOMMITTED changes");
  await until("the list after the close", () => o.snapshot().worktrees[0]?.state === "dirty"); // the result no longer waits for the list
  expect(o.snapshot().worktrees[0]).toMatchObject({ state: "dirty", dirty: true });
  await expect(o.worktreeMerge(dev.info.branch!)).rejects.toThrow(/uncommitted/);
  await expect(o.worktreeRemove(dev.info.branch!, false)).rejects.toThrow(/uncommitted/);
  expect(await o.worktreeRemove(dev.info.branch!, true)).toBeNull();
  expect(o.snapshot().worktrees).toEqual([]);
  expect(existsSync(dev.info.cwd)).toBe(false);
});

test("a worktree of an earlier run is listed with no agent id after the project is opened again", async () => {
  await gitProject();
  o.openProject(project);
  await o.ready();
  const dev = await o.spawnChild(boss(), "dev", "change it");
  await Bun.sleep(300);
  writeFileSync(join(dev.info.cwd, "wip.txt"), "wip");
  dev.stop("done"); // a closed agent: its worktree stays, with no agent id in the next run
  await dev.finished;
  o.shutdown();
  await Bun.sleep(50);
  o = makeOrchestrator();
  o.openProject(project);
  await o.ready();
  expect(o.snapshot().worktrees).toMatchObject([{ branch: "metal/run-1/dev-1", agentId: null, agent: "Dev #1", state: "dirty" }]);
  expect(last("worktrees.updated").worktrees).toHaveLength(1);
});

// ---- the metal tools ---------------------------------------------------------

test("the memory, task and worktree tools are registered per role and call the host; errors come back as error text", async () => {
  o.openProject(project);
  const master = await o.spawnChild(boss(), "dev", "x");
  const registered = (s: AgentSession) => ((s as any).metalServer().instance as any)._registeredTools as Record<string, { handler: (a: any, x: any) => Promise<any>; annotations?: any }>;
  const tools = registered(master);
  expect(Object.keys(tools).sort()).toEqual(["artifact_get", "artifact_list", "artifact_put", "memory_delete", "memory_read", "memory_search", "memory_write", "report_result", "task_create", "task_list", "task_update", "wait"]);
  expect(tools.artifact_get!.annotations?.readOnlyHint).toBe(true);
  expect(tools.artifact_list!.annotations?.readOnlyHint).toBe(true);
  expect(tools.artifact_put!.annotations?.readOnlyHint).toBeUndefined();
  expect(tools.memory_read!.annotations?.readOnlyHint).toBe(true);
  expect(tools.memory_search!.annotations?.readOnlyHint).toBe(true);
  expect(tools.task_list!.annotations?.readOnlyHint).toBe(true);
  expect(tools.memory_write!.annotations?.readOnlyHint).toBeUndefined();

  const text = (r: any) => r.content[0].text as string;
  expect(text(await tools.memory_write!.handler({ path: "a.md", content: "# A\nhello\n" }, {}))).toContain("Saved a.md");
  expect(text(await tools.memory_read!.handler({ path: "a.md" }, {}))).toContain("hello");
  expect(text(await tools.memory_search!.handler({ query: "hello" }, {}))).toContain("[shared] a.md");
  const bad = await tools.memory_read!.handler({ scope: "shared", path: "../x.md" }, {});
  expect(bad.isError).toBe(true);
  expect(text(bad)).toContain("memory_read failed");
  expect(text(await tools.memory_delete!.handler({ path: "a.md" }, {}))).toContain("Deleted a.md");
  expect((await tools.memory_delete!.handler({ path: "a.md" }, {})).isError).toBe(true);
  expect(text(await tools.artifact_list!.handler({}, {}))).toBe("No artifacts yet.");
  expect(text(await tools.artifact_put!.handler({ name: "plan.md", content: "# P\nstep one\n", kind: "plan" }, {}))).toBe("Saved artifact plan.md (13 bytes). Pass this name to others instead of the content.");
  expect(text(await tools.artifact_get!.handler({ name: "plan.md" }, {}))).toContain("step one");
  expect(text(await tools.artifact_list!.handler({}, {}))).toContain("plan.md | plan | by Dev #1");
  const noArt = await tools.artifact_get!.handler({ name: "nope.md" }, {});
  expect(noArt.isError).toBe(true);
  expect(text(noArt)).toContain("plan.md");
  expect((await tools.artifact_put!.handler({ name: "../x", content: "x" }, {})).isError).toBe(true);
  expect(text(await tools.task_create!.handler({ title: "t" }, {}))).toBe("Created task #1.");
  expect(text(await tools.task_update!.handler({ id: 1, status: "doing" }, {}))).toContain("owner Dev #1");
  expect(text(await tools.task_list!.handler({}, {}))).toContain("#1 [doing]");
  expect((await tools.task_update!.handler({ id: 5, status: "done" }, {})).isError).toBe(true);
});

// ---- saving a note against a newer version ----------------------------------

const noteAt = (path: string) => o.snapshot().notes.find((n) => n.path === path)!.updatedAt;

test("updatedAt is the same until the file changes, and every write changes it, also within a millisecond", () => {
  o.openProject(project);
  const dev = agent("a4", "Dev #1", "dev", "Dev");
  o.memoryWrite(dev, "shared", "x.md", "# X\n");
  const first = noteAt("x.md");
  expect(noteAt("x.md")).toBe(first);
  let previous = first;
  for (let i = 0; i < 20; i++) {
    o.memoryWrite(dev, "shared", "x.md", `# X\n${i}\n`);
    expect(noteAt("x.md")).not.toBe(previous);
    previous = noteAt("x.md");
  }
});

test("saving with the matching base works and the next save needs the new version", () => {
  o.openProject(project);
  o.memoryWriteRequest("shared", null, "n.md", "# N\n", null);
  const v1 = noteAt("n.md");
  expect(o.memoryWriteRequest("shared", null, "n.md", "# N\none\n", v1)).toEqual({ conflict: null });
  const v2 = noteAt("n.md");
  expect(v2).not.toBe(v1);
  expect(o.memoryWriteRequest("shared", null, "n.md", "# N\ntwo\n", v1).conflict).toMatchObject({ body: "# N\none\n", updatedAt: v2, writer: "You" });
  expect(readFileSync(join(project, ".metal/memory/shared/n.md"), "utf8")).toBe("# N\none\n");
});

test("a save after an agent wrote is a conflict naming the agent; nothing is written", () => {
  o.openProject(project);
  const dev = agent("a4", "Dev #2", "dev", "Dev");
  o.memoryWrite(dev, "shared", "n.md", "# N\nold\n");
  const base = noteAt("n.md");
  o.memoryWrite(dev, "shared", "n.md", "# N\nagent version\n");
  const messages = o.snapshot().messages.length;
  const r = o.memoryWriteRequest("shared", null, "n.md", "# N\nuser version\n", base);
  expect(r.conflict).toEqual({ body: "# N\nagent version\n", updatedAt: noteAt("n.md"), writer: "Dev #2" });
  expect(readFileSync(join(project, ".metal/memory/shared/n.md"), "utf8")).toBe("# N\nagent version\n");
  expect(o.snapshot().messages.length).toBe(messages);
  // The same save with the version from the conflict goes through.
  expect(o.memoryWriteRequest("shared", null, "n.md", "# N\nmerged\n", r.conflict!.updatedAt)).toEqual({ conflict: null });
});

test("a save after a change by hand is a conflict from someone outside Metal", async () => {
  o.openProject(project);
  o.memoryWriteRequest("shared", null, "n.md", "# N\n", null);
  const base = noteAt("n.md");
  await Bun.sleep(20);
  writeFileSync(join(project, ".metal/memory/shared/n.md"), "# N\nby hand\n");
  const r = o.memoryWriteRequest("shared", null, "n.md", "# N\nuser\n", base);
  expect(r.conflict).toMatchObject({ body: "# N\nby hand\n", writer: "Someone outside Metal" });
  expect(readFileSync(join(project, ".metal/memory/shared/n.md"), "utf8")).toBe("# N\nby hand\n");
  // A note nobody in Metal ever wrote is "someone outside Metal" too.
  writeFileSync(join(project, ".metal/memory/shared/h.md"), "# H\n");
  expect(o.memoryWriteRequest("shared", null, "h.md", "x", "2000-01-01T00:00:00.000+00:00").conflict!.writer).toBe("Someone outside Metal");
});

test("a null base overwrites, and a note deleted meanwhile is recreated", () => {
  o.openProject(project);
  const dev = agent("a4", "Dev #2", "dev", "Dev");
  o.memoryWrite(dev, "shared", "n.md", "# N\nagent\n");
  expect(o.memoryWriteRequest("shared", null, "n.md", "# N\nmine\n", null)).toEqual({ conflict: null });
  expect(readFileSync(join(project, ".metal/memory/shared/n.md"), "utf8")).toBe("# N\nmine\n");
  const base = noteAt("n.md");
  rmSync(join(project, ".metal/memory/shared/n.md"));
  expect(o.memoryWriteRequest("shared", null, "n.md", "# N\nagain\n", base)).toEqual({ conflict: null });
  expect(readFileSync(join(project, ".metal/memory/shared/n.md"), "utf8")).toBe("# N\nagain\n");
  expect(() => o.memoryWriteRequest("shared", null, "../x.md", "x", base)).toThrow();
});

// ---- changes made outside the app ------------------------------------------

const memoryEvents = () => events.filter((e) => e.event === "memory.updated").length;

test("a note made, changed and deleted by hand is sent; the app's own writes cause no second event", async () => {
  o.openProject(project);
  await Bun.sleep(100);
  const start = memoryEvents();
  const file = join(project, ".metal/memory/shared/hand.md");
  mkdirSync(join(project, ".metal/memory/shared"), { recursive: true });
  writeFileSync(file, "# Hand\n");
  await Bun.sleep(400);
  expect(memoryEvents()).toBe(start + 1);
  expect(last("memory.updated").notes.map((n) => n.path)).toEqual(["hand.md"]);
  writeFileSync(file, "# Hand two\n");
  await Bun.sleep(400);
  expect(memoryEvents()).toBe(start + 2);
  expect(last("memory.updated").notes[0]!.title).toBe("Hand two");
  // A write made by the sidecar sends one event, and the watcher adds none.
  o.memoryWriteRequest("shared", null, "own.md", "# Own\n", null);
  o.memoryWrite(agent("a4", "Dev #1", "dev", "Dev"), "shared", "own2.md", "# Own2\n");
  await Bun.sleep(400);
  expect(memoryEvents()).toBe(start + 4);
  // Touching a file without changing the list sends nothing.
  writeFileSync(join(project, ".metal/memory/shared/.scratch"), "x");
  await Bun.sleep(400);
  expect(memoryEvents()).toBe(start + 4);
  rmSync(file);
  await Bun.sleep(400);
  expect(memoryEvents()).toBe(start + 5);
  expect(last("memory.updated").notes.map((n) => n.path)).toEqual(["own.md", "own2.md"]);
});

// ---- note history ----------------------------------------------------------

const history = (path: string, scope: "shared" | "role" = "shared", role: string | null = null) => o.memoryHistoryRequest(scope, role, path).versions;
const rescan = () => (o as unknown as { notesChangedOnDisk(): void }).notesChangedOnDisk();

test("history: a version per write with its author, newest first, no duplicate for an unchanged body", () => {
  o.openProject(project);
  const dev = agent("a4", "Dev #2", "dev", "Dev");
  o.memoryWriteRequest("shared", null, "n.md", "# N\none\n", null);
  o.memoryWrite(dev, "shared", "n.md", "# N\ntwo\n");
  o.memoryWrite(dev, "shared", "n.md", "# N\ntwo\n"); // same body: nothing new
  o.memoryWriteRequest("shared", null, "n.md", "# N\ntwo\n", null); // same body by the user: nothing new
  o.memoryWriteRequest("shared", null, "n.md", "# N\nthree é\n", null);
  const v = history("n.md");
  expect(v.map((x) => [x.agentId, x.name, x.body])).toEqual([
    [null, "You", "# N\nthree é\n"],
    ["a4", "Dev #2", "# N\ntwo\n"],
    [null, "You", "# N\none\n"],
  ]);
  expect(v[0]!.size).toBe(Buffer.byteLength("# N\nthree é\n"));
  expect(v[0]!.size).toBe(o.snapshot().notes[0]!.size);
  expect(v[0]!.time).toBe(o.snapshot().notes[0]!.updatedAt);
  // A conflict writes nothing and so stores nothing.
  const r = o.memoryWriteRequest("shared", null, "n.md", "x", "2000-01-01T00:00:00.000+00:00");
  expect(r.conflict).not.toBeNull();
  expect(history("n.md")).toHaveLength(3);
});

test("history: role memory is separate, an unknown note is empty, a bad path or role is an error, asking is not a read", () => {
  o.openProject(project);
  const dev = agent("a4", "Dev #2", "dev", "Dev");
  o.memoryWrite(dev, "role", "n.md", "# Role\n");
  o.memoryWriteRequest("shared", null, "n.md", "# Shared\n", null);
  expect(history("n.md", "role", "dev").map((x) => x.body)).toEqual(["# Role\n"]);
  expect(history("n.md").map((x) => x.body)).toEqual(["# Shared\n"]);
  expect(history("nothing.md")).toEqual([]);
  expect(() => o.memoryHistoryRequest("shared", null, "../x.md")).toThrow();
  expect(() => o.memoryHistoryRequest("role", "nonesuch", "n.md")).toThrow(/no role "nonesuch"/);
  expect(o.snapshot().notes.every((n) => n.readers.length === 0)).toBe(true);
});

test("history: an edit by hand is a version from someone outside Metal, timed by the file", () => {
  o.openProject(project);
  o.memoryWriteRequest("shared", null, "n.md", "# N\nmine\n", null);
  const file = join(project, ".metal/memory/shared/n.md");
  writeFileSync(file, "# N\nby hand\n");
  utimesSync(file, new Date("2026-01-02T03:04:05.000Z"), new Date("2026-01-02T03:04:05.000Z"));
  rescan();
  rescan(); // nothing more on a second look
  const v = history("n.md");
  expect(v.map((x) => [x.agentId, x.name, x.body])).toEqual([
    [null, "Someone outside Metal", "# N\nby hand\n"],
    [null, "You", "# N\nmine\n"],
  ]);
  expect(Date.parse(v[0]!.time)).toBe(Date.parse("2026-01-02T03:04:05.000Z"));
});

test("history: the sidecar's own writes are not followed by an outside version when the watcher rescans", async () => {
  o.openProject(project);
  o.memoryWriteRequest("shared", null, "u.md", "# U\n", null);
  o.memoryWrite(agent("a4", "Dev #1", "dev", "Dev"), "shared", "a.md", "# A\n");
  o.memoryWrite(agent("a4", "Dev #1", "dev", "Dev"), "role", "r.md", "# R\n");
  await Bun.sleep(400); // the real watcher fires
  rescan();
  expect(history("u.md").map((x) => x.name)).toEqual(["You"]);
  expect(history("a.md").map((x) => x.name)).toEqual(["Dev #1"]);
  expect(history("r.md", "role", "dev").map((x) => x.name)).toEqual(["Dev #1"]);
});

test("history: the watcher records a file changed by hand while the app runs", async () => {
  o.openProject(project);
  mkdirSync(join(project, ".metal/memory/shared"), { recursive: true });
  const hand = join(project, ".metal/memory/shared/hand.md");
  writeFileSync(hand, "# Hand\n");
  await until("the file to be noticed", () => history("hand.md").length > 0, () => writeFileSync(hand, "# Hand\n"));
  expect(history("hand.md").map((x) => [x.name, x.body])).toEqual([["Someone outside Metal", "# Hand\n"]]);
});

test("history: a note that exists when the project opens gets a baseline, once; versions survive its deletion", () => {
  mkdirSync(join(project, ".metal/memory/shared"), { recursive: true });
  writeFileSync(join(project, ".metal/memory/shared/old.md"), "# Old\n");
  o.openProject(project);
  expect(history("old.md").map((x) => [x.agentId, x.name, x.body])).toEqual([[null, "Someone outside Metal", "# Old\n"]]);
  o.shutdown();
  o = makeOrchestrator();
  o.openProject(project); // opened again: still one baseline
  expect(history("old.md")).toHaveLength(1);
  o.memoryWriteRequest("shared", null, "old.md", "# Old\nnew\n", null);
  rmSync(join(project, ".metal/memory/shared/old.md"));
  rescan();
  expect(history("old.md")).toHaveLength(2);
  // Recreated at the same path: the history continues. An agent of an earlier run has no id.
  o.memoryWrite(agent("a4", "Dev #1", "dev", "Dev"), "shared", "old.md", "# Old\nagain\n");
  expect(history("old.md").map((x) => x.name)).toEqual(["Dev #1", "You", "Someone outside Metal"]);
  o.shutdown();
  o = makeOrchestrator();
  o.openProject(project);
  expect(history("old.md").map((x) => x.agentId)).toEqual([null, null, null]);
});

test("history: at most 50 versions are kept, the oldest dropped", () => {
  o.openProject(project);
  for (let i = 1; i <= 55; i++) o.memoryWriteRequest("shared", null, "n.md", `# N\nversion ${i}\n`, null);
  o.memoryWriteRequest("shared", null, "other.md", "# Other\n", null);
  const v = history("n.md");
  expect(v).toHaveLength(50);
  expect(v[0]!.body).toBe("# N\nversion 55\n");
  expect(v.at(-1)!.body).toBe("# N\nversion 6\n");
  expect(history("other.md")).toHaveLength(1);
});

test("the notes watcher stops when the project closes", async () => {
  o.openProject(project);
  await Bun.sleep(50);
  o.shutdown();
  const n = events.length;
  mkdirSync(join(project, ".metal/memory/shared"), { recursive: true });
  writeFileSync(join(project, ".metal/memory/shared/late.md"), "# Late\n");
  await Bun.sleep(200);
  expect(events.length).toBe(n);
});

test("the poll and the refresh show work done outside the app, and never remove anything", async () => {
  await gitProject();
  o.openProject(project);
  await o.ready();
  const dev = await o.spawnChild(boss(), "dev", "change it");
  await Bun.sleep(300);
  const wt = dev.info.cwd;
  writeFileSync(join(wt, "wip.txt"), "wip");
  dev.stop("done");
  await dev.finished;
  await until("the list after the close", () => o.snapshot().worktrees[0]?.state === "dirty"); // the result no longer waits for the list
  expect(o.snapshot().worktrees[0]).toMatchObject({ state: "dirty", ahead: 0, dirty: true });

  // Nothing changed: refresh answers null and sends nothing.
  const sent = () => events.filter((e) => e.event === "worktrees.updated").length;
  const before = sent();
  expect(await o.worktreesRefresh()).toBeNull();
  expect(sent()).toBe(before);

  // A commit made by hand: the poll alone notices it.
  await g(wt, "add", "wip.txt");
  await g(wt, "commit", "-m", "by hand");
  await Bun.sleep(400);
  expect(o.snapshot().worktrees[0]).toMatchObject({ state: "unmerged", ahead: 1, dirty: false });
  // One event, or two when a poll lands between the add and the commit.
  expect(sent()).toBeGreaterThan(before);
  expect(sent()).toBeLessThanOrEqual(before + 2);

  // Another file by hand: refresh notices it at once.
  writeFileSync(join(wt, "more.txt"), "more");
  expect(await o.worktreesRefresh()).toBeNull();
  expect(o.snapshot().worktrees[0]).toMatchObject({ state: "dirty", ahead: 1, dirty: true });
  expect(last("worktrees.updated").worktrees[0]!.dirty).toBe(true);

  // A folder deleted outside the app is marked removed and listed so; its branch stays.
  rmSync(wt, { recursive: true, force: true });
  await o.worktreesRefresh();
  expect(o.snapshot().worktrees.map((w) => [w.branch, w.state])).toEqual([[dev.info.branch!, "removed"]]);
  expect(await g(project, "branch", "--list", dev.info.branch!)).toContain(dev.info.branch!);
});

test("the poll stops when the list is empty and when the project closes", async () => {
  await gitProject();
  o.openProject(project);
  await o.ready();
  expect((o as any).worktreePoll).toBeNull();
  const dev = await o.spawnChild(boss(), "dev", "change it");
  await Bun.sleep(300);
  writeFileSync(join(dev.info.cwd, "wip.txt"), "wip");
  dev.stop("done");
  await dev.finished;
  expect((o as any).worktreePoll).not.toBeNull();
  await o.worktreeRemove(dev.info.branch!, true);
  expect(o.snapshot().worktrees).toEqual([]);
  expect((o as any).worktreePoll).toBeNull();
  // A refresh with nothing listed starts no poll.
  await o.worktreesRefresh();
  expect((o as any).worktreePoll).toBeNull();
});
