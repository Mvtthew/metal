import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { ProjectStatus, STATUS_FILE, StatusWriter, atomicWrite, deriveState, ensureMetalGitignore, type RunState, type Scheduler, type StatusData } from "../src/status";
import { Store } from "../src/store";

// `<project>/.metal/status.json`: the state derivation, the atomic write, the throttle, the heartbeat, the last write, the .gitignore line.

let base: string;
let project: string;

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-status-"));
  project = join(base, "project");
  mkdirSync(join(project, ".metal"), { recursive: true });
});

/** A clock and timers that only move when the test says. */
function clock() {
  let now = Date.parse("2026-12-07T22:00:00+01:00");
  let seq = 0;
  const timers = new Map<number, { at: number; every: number | null; fn: () => void }>();
  const sched: Scheduler = {
    after: (ms, fn) => (timers.set(++seq, { at: now + ms, every: null, fn }), seq),
    every: (ms, fn) => (timers.set(++seq, { at: now + ms, every: ms, fn }), seq),
    cancel: (h) => void timers.delete(h as number),
  };
  return {
    sched,
    now: () => now,
    pending: () => timers.size,
    advance(ms: number) {
      const end = now + ms;
      for (;;) {
        const due = [...timers.entries()].filter(([, t]) => t.at <= end).sort((a, b) => a[1].at - b[1].at || a[0] - b[0])[0];
        if (!due) break;
        const [id, t] = due;
        now = t.at;
        if (t.every !== null) t.at += t.every;
        else timers.delete(id);
        t.fn();
      }
      now = end;
    },
  };
}

const run = (over: Partial<NonNullable<StatusData["run"]>> = {}): NonNullable<StatusData["run"]> => ({ id: "run-7", number: 7, startedAt: "2026-12-07T21:52:00.000+01:00", openAgents: 2, runningAgents: 1, waiting: 0, pausedAccounts: [], ...over });
const read = (): ProjectStatus => ProjectStatus.parse(JSON.parse(readFileSync(join(project, ".metal", STATUS_FILE), "utf8")));

function writer(data: () => StatusData, c = clock(), extra: Record<string, unknown> = {}) {
  const logs: string[] = [];
  const w = new StatusWriter({ project, gather: data, scheduler: c.sched, now: c.now, log: (_l, m) => logs.push(m), ...extra });
  return { w, c, logs };
}

test("state derivation, every combination, in priority order", () => {
  const cases: { final: boolean; open: number; running: number; waiting: number; paused: string[]; state: RunState }[] = [];
  for (const final of [false, true])
    for (const open of [0, 3])
      for (const running of [0, 1])
        for (const waiting of [0, 2])
          for (const paused of [[], ["work"]]) {
            const state: RunState = final && open > 0 ? "interrupted" : paused.length && open > 0 ? "paused" : waiting > 0 ? "needs_you" : running > 0 ? "running" : "idle";
            cases.push({ final, open, running, waiting, paused, state });
          }
  expect(cases).toHaveLength(32);
  for (const c of cases) expect(deriveState({ final: c.final, openAgents: c.open, runningAgents: c.running, waiting: c.waiting, pausedAccounts: c.paused })).toBe(c.state);
  // The design's own example: a paused account while approvals wait shows paused.
  expect(deriveState({ final: false, openAgents: 10, runningAgents: 3, waiting: 2, pausedAccounts: ["work"] })).toBe("paused");
  // A paused account with nothing open does not pause the run.
  expect(deriveState({ final: false, openAgents: 0, runningAgents: 0, waiting: 0, pausedAccounts: ["work"] })).toBe("idle");
  expect(deriveState({ final: true, openAgents: 0, runningAgents: 0, waiting: 0, pausedAccounts: [] })).toBe("idle");
});

test("fixtures parse, and their state is the one the derivation gives", () => {
  const dir = resolve(import.meta.dir, "..", "..", "fixtures", "protocol", "files");
  const open = ProjectStatus.parse(JSON.parse(readFileSync(join(dir, "project_status.json"), "utf8")));
  const interrupted = ProjectStatus.parse(JSON.parse(readFileSync(join(dir, "project_status.interrupted.json"), "utf8")));
  const idle = ProjectStatus.parse(JSON.parse(readFileSync(join(dir, "project_status.idle.json"), "utf8")));
  expect(open.run!.state).toBe(deriveState({ final: false, ...open.run! }));
  expect(open.run!.state).toBe("paused");
  expect(interrupted.run!.state).toBe(deriveState({ final: true, ...interrupted.run! }));
  expect(interrupted.windowOpen).toBe(false);
  expect(idle.run).toBeNull();
  // What the writer writes has the same keys, in the same order, as the fixtures.
  const c = clock();
  const { w } = writer(() => ({ run: run({ openAgents: 10, runningAgents: 3, waiting: 2, pausedAccounts: ["work"] }), branch: "main", ahead: 2 }), c);
  w.open();
  const written = JSON.parse(readFileSync(join(project, ".metal", STATUS_FILE), "utf8"));
  expect(Object.keys(written)).toEqual(Object.keys(JSON.parse(readFileSync(join(dir, "project_status.json"), "utf8"))));
  expect(Object.keys(written.run)).toEqual(Object.keys(open.run!));
  w.close();
});

test("open writes at once with openedAt and windowOpen; the path is canonical; times are local ISO", () => {
  const { w } = writer(() => ({ run: null, branch: null, ahead: 0 }));
  w.open();
  const s = read();
  expect(s).toMatchObject({ version: 1, run: null, branch: null, ahead: 0, windowOpen: true, projectPath: join(require("node:fs").realpathSync(base), "project") });
  expect(s.openedAt).toMatch(/^2026-12-07T\d\d:\d\d:00\.000[+-]\d\d:\d\d$/);
  expect(s.updatedAt).toBe(s.openedAt!);
  expect(readdirSync(join(project, ".metal")).filter((f) => f.startsWith(STATUS_FILE))).toEqual([STATUS_FILE]); // no temporary file left
});

test("throttle: ten changes in 100 ms are one write; a change that changed nothing writes nothing; two seconds between writes", () => {
  let data: StatusData = { run: run(), branch: "main", ahead: 0 };
  const { w, c } = writer(() => data);
  w.open();
  expect(w.writes).toBe(1);
  data = { ...data, ahead: 1 };
  for (let i = 0; i < 10; i++) {
    w.changed();
    c.advance(10);
  }
  expect(w.writes).toBe(1); // still waiting: the first write was less than two seconds ago
  c.advance(2000);
  expect(w.writes).toBe(2);
  expect(read().ahead).toBe(1);
  // Same content: the timer fires, nothing is written.
  w.changed();
  c.advance(5000);
  expect(w.writes).toBe(2);
  // After a quiet time a change goes out after the short coalescing delay, not after two seconds.
  data = { ...data, branch: "dev" };
  w.changed();
  w.changed();
  c.advance(199);
  expect(w.writes).toBe(2);
  c.advance(2);
  expect(w.writes).toBe(3);
  expect(read().branch).toBe("dev");
  // A change before the window is open, or after it closed, is ignored.
  w.close();
  w.changed();
  expect(c.pending()).toBe(0);
});

test("heartbeat: updatedAt moves every 30 seconds with nothing changed", () => {
  const { w, c } = writer(() => ({ run: run(), branch: "main", ahead: 0 }));
  w.open();
  const first = read().updatedAt;
  c.advance(29_000);
  expect(read().updatedAt).toBe(first);
  c.advance(1_000);
  const second = read().updatedAt;
  expect(Date.parse(second) - Date.parse(first)).toBe(30_000);
  c.advance(60_000);
  expect(Date.parse(read().updatedAt) - Date.parse(second)).toBe(60_000);
  expect(read().openedAt).toBe(first);
  w.close();
  expect(c.pending()).toBe(0); // no timer outlives the window
});

test("close: the last write says windowOpen false, interrupted with agents open, idle without", () => {
  let data: StatusData = { run: run({ openAgents: 3, runningAgents: 0 }), branch: "main", ahead: 0 };
  const a = writer(() => data);
  a.w.open();
  expect(read().run!.state).toBe("idle");
  a.w.close();
  expect(read()).toMatchObject({ windowOpen: false, run: { state: "interrupted", openAgents: 3 } });
  a.w.close(); // twice is harmless
  data = { run: run({ openAgents: 0, runningAgents: 0 }), branch: null, ahead: 0 };
  const b = writer(() => data);
  b.w.open();
  b.w.close();
  expect(read()).toMatchObject({ windowOpen: false, run: { state: "idle" } });
  // Never opened: nothing is written.
  rmFile();
  const never = writer(() => data);
  never.w.close();
  expect(existsSync(join(project, ".metal", STATUS_FILE))).toBe(false);
});

function rmFile() {
  require("node:fs").rmSync(join(project, ".metal", STATUS_FILE), { force: true });
}

test("an unwritable place only logs, once, and never throws", () => {
  const gone = join(base, "no-such-project");
  const logs: string[] = [];
  const c = clock();
  const w = new StatusWriter({ project: gone, gather: () => ({ run: null, branch: null, ahead: 0 }), scheduler: c.sched, now: c.now, log: (_l, m) => logs.push(m) });
  w.open();
  w.changed();
  c.advance(60_000);
  w.close();
  expect(logs).toHaveLength(1);
  expect(logs[0]).toContain("status file not written");
  expect(existsSync(gone)).toBe(false); // the folder is not made for it
  // A gather that throws is the same.
  const bad = writer(() => {
    throw new Error("boom");
  });
  expect(() => bad.w.open()).not.toThrow();
  expect(bad.logs).toHaveLength(1);
});

test("the write is atomic: a reader in another process never sees a partial or missing file", async () => {
  const target = join(project, ".metal", STATUS_FILE);
  writeFileSync(target, "{}");
  const script = join(base, "reader.ts");
  writeFileSync(
    script,
    `import { readFileSync } from "node:fs";
const file = process.argv[2]!;
const end = Date.now() + Number(process.argv[3]);
let reads = 0, bad = 0;
while (Date.now() < end) {
  reads++;
  try { JSON.parse(readFileSync(file, "utf8")); } catch { bad++; }
}
console.log(JSON.stringify({ reads, bad }));
`,
  );
  const reader = Bun.spawn(["bun", script, target, "1500"], { stdout: "pipe", stderr: "pipe" });
  const big = "x".repeat(200_000);
  const stop = Date.now() + 1400;
  let writes = 0;
  while (Date.now() < stop) {
    atomicWrite(target, JSON.stringify({ n: writes++, pad: big }));
    await Bun.sleep(0);
  }
  const out = JSON.parse(await new Response(reader.stdout).text());
  expect(writes).toBeGreaterThan(10);
  expect(out.reads).toBeGreaterThan(10);
  expect(out.bad).toBe(0);
  // A failed write removes its temporary file and leaves the old file.
  expect(() => atomicWrite(join(base, "missing-dir", "x.json"), "{}")).toThrow();
  expect(JSON.parse(readFileSync(target, "utf8")).pad).toBe(big);
  expect(readdirSync(join(project, ".metal")).filter((f) => f.endsWith(".tmp"))).toEqual([]);
});

test(".gitignore: created with the line, appended to an old file once, left alone when complete", () => {
  const dir = join(base, "fresh");
  mkdirSync(dir);
  ensureMetalGitignore(dir);
  expect(readFileSync(join(dir, ".gitignore"), "utf8")).toBe("state.db*\nworktrees/\ntrash/\nstatus.json*\n");
  ensureMetalGitignore(dir);
  expect(readFileSync(join(dir, ".gitignore"), "utf8")).toBe("state.db*\nworktrees/\ntrash/\nstatus.json*\n");
  // An existing file from an older version, without a final newline.
  const old = join(base, "old");
  mkdirSync(old);
  writeFileSync(join(old, ".gitignore"), "state.db*\nworktrees/");
  ensureMetalGitignore(old);
  ensureMetalGitignore(old);
  expect(readFileSync(join(old, ".gitignore"), "utf8")).toBe("state.db*\nworktrees/\ntrash/\nstatus.json*\n");
  // The user's own lines stay.
  const own = join(base, "own");
  mkdirSync(own);
  writeFileSync(join(own, ".gitignore"), "mine/\n");
  ensureMetalGitignore(own);
  expect(readFileSync(join(own, ".gitignore"), "utf8")).toBe("mine/\nstate.db*\nworktrees/\ntrash/\nstatus.json*\n");
  // The store does it when it opens the project.
  const stored = join(base, "stored");
  mkdirSync(join(stored, ".metal"), { recursive: true });
  writeFileSync(join(stored, ".metal", ".gitignore"), "state.db*\nworktrees/\n");
  new Store(stored).close();
  expect(readFileSync(join(stored, ".metal", ".gitignore"), "utf8")).toContain("status.json*\n");
  // A folder that cannot be written does not throw here.
  expect(() => ensureMetalGitignore(join(base, "nowhere"))).not.toThrow();
});

// ---- wired into the orchestrator ------------------------------------------------------------------------------------

const ROLE = `---\nname: master\nmodel: claude-haiku-5-5\ntools: [Read]\nmetal_tools: [report_result, reply]\n---\nYou are master.\n`;
let saved: string | undefined;
const spies: { mockRestore(): void }[] = [];
const all: Orchestrator[] = [];

async function waitFor<T>(what: string, f: () => T | undefined | false, ms = 3000): Promise<T> {
  const end = Date.now() + ms;
  for (;;) {
    const v = f();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await Bun.sleep(5);
  }
}

function orchestrator() {
  mkdirSync(join(project, ".metal", "roles"), { recursive: true });
  mkdirSync(join(base, "config", "workflows"), { recursive: true });
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  writeFileSync(join(project, ".metal", "roles", "master.md"), ROLE);
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml");
  spies.push(
    spyOn(AgentSession.prototype as any, "openSession").mockImplementation(() => ({
      [Symbol.asyncIterator]: () => ({ next: () => new Promise<never>(() => {}) }),
      close() {},
      interrupt: async () => {},
    })),
  );
  const o = new Orchestrator(() => {}, { status: { coalesceMs: 10, minIntervalMs: 0, heartbeatMs: 60 }, probe: async (_a, state) => void ((state.ok = true), (state.checked = true)) });
  all.push(o);
  return o;
}

afterEach(() => {
  for (const o of all.splice(0)) o.shutdown();
  for (const s of spies.splice(0)) s.mockRestore();
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
});

test("the orchestrator writes status.json at open, on change, on heartbeat, and at shutdown", async () => {
  const o = orchestrator();
  o.openProject(project);
  const opened = read();
  expect(opened).toMatchObject({ version: 1, run: null, windowOpen: true });
  expect(opened.openedAt).not.toBeNull();
  // The heartbeat moves updatedAt with nothing changing.
  await waitFor("heartbeat", () => read().updatedAt !== opened.updatedAt);
  expect(read().openedAt).toBe(opened.openedAt);
  // An agent appears: the file follows.
  await o.sendToMaster("hello");
  const running = (await waitFor("run in the file", () => read().run))!;
  expect(running).toMatchObject({ id: "run-1", number: 1, openAgents: 1 });
  expect(running!.startedAt).toMatch(/^\d{4}-\d\d-\d\dT/);
  // An approval waits: needs you (the account is not paused).
  const master = (o as any).agents.get("a1.1") as AgentSession;
  const pending = o.requestApproval(master, "Bash", { command: "ls" });
  const waiting = (await waitFor("waiting in the file", () => read().run!.waiting === 1 && read().run))!;
  expect(waiting!.state).toBe("needs_you");
  // A paused account while an agent is open: paused.
  (o as any).accountState.get("me").paused = true;
  (o as any).emit({ event: "account.updated", account: (o as any).accountState.get("me") });
  await waitFor("paused in the file", () => read().run!.state === "paused" && read().run!.pausedAccounts);
  expect(read().run!.pausedAccounts).toEqual(["me"]);
  // Shutdown: agents were open, so the last write says interrupted and the window closed.
  o.shutdown();
  all.pop();
  expect(await pending).toBe("deny");
  const last = read();
  expect(last.windowOpen).toBe(false);
  expect(last.run).toMatchObject({ state: "interrupted", openAgents: 1 });
  // Nothing writes after it.
  const stamp = last.updatedAt;
  await Bun.sleep(150);
  expect(read().updatedAt).toBe(stamp);
  expect(readFileSync(join(project, ".metal", ".gitignore"), "utf8")).toContain("status.json*");
});

test("a project that never ran: shutdown leaves run null and windowOpen false", async () => {
  const o = orchestrator();
  o.openProject(project);
  o.shutdown();
  all.pop();
  expect(read()).toMatchObject({ run: null, windowOpen: false });
});
