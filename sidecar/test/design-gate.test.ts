import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { parseRole, roleFileText } from "../src/roles";
import { Store } from "../src/store";
import { designState } from "../src/tasks";
import { restoreTrash, trashScreenshot } from "../src/trash";
import type { ScreenshotRow } from "../src/screenshots";
import { Event as EventSchema, Snapshot, type Event } from "../src/protocol";

let base: string;
let project: string;
let saved: string | undefined;
let events: Event[];
let o: Orchestrator;
let png: string;
let runs: string[][] = [];
const spies: { mockRestore(): void }[] = [];

const ROLE = (name: string, extra = "") =>
  `---\nname: ${name}\nmodel: claude-haiku-5-5\ntools: [Read]\nmetal_tools: [report_result, screenshot_submit, screenshot_url, screenshot_window, screenshot_list, mockup_submit, mockup_wait, mockup_list]\n${extra}---\nYou are ${name}.\n`;

const PNG_1X1 = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==", "base64");

function makeOrchestrator() {
  events = [];
  runs = [];
  return new Orchestrator((e) => events.push(e), {
    watch: { worktreePollMs: 50, notesDebounceMs: 30 },
    disk: { size: async () => null },
    worktrees: { idleInspectMs: 0 },
    run: async (cmd) => {
      runs.push(cmd);
      if (cmd[0] === "osascript") {
        const list = [{ id: 7, app: "Safari", title: "Docs", layer: 0, w: 800, h: 600 }, { id: 8, app: "Notes", title: "n", layer: 0, w: 800, h: 600 }];
        return { code: 0, stdout: JSON.stringify(list), stderr: "" };
      }
      const out = cmd.find((a) => a.startsWith("--screenshot="))?.slice(13) ?? cmd.at(-1)!;
      writeFileSync(out, PNG_1X1);
      return { code: 0, stdout: "", stderr: "" };
    },
    probe: async (_a, state) => {
      state.ok = true;
      state.checked = true;
    },
  });
}

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-shots-"));
  project = join(base, "project");
  mkdirSync(join(project, ".metal", "roles"), { recursive: true });
  mkdirSync(join(base, "config"));
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  const roles = join(project, ".metal", "roles");
  writeFileSync(join(roles, "checker.md"), ROLE("checker"));
  writeFileSync(join(roles, "boss.md"), ROLE("boss", "can_spawn: [checker, dev, plain]\n"));
  writeFileSync(join(roles, "dev.md"), ROLE("dev", "waits_for_design: true\n"));
  writeFileSync(join(roles, "plain.md"), ROLE("plain"));
  png = join(base, "shot.png");
  writeFileSync(png, PNG_1X1);
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_CHROME = "/fake/chrome";
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml");
  spies.push(spyOn(AgentSession.prototype, "start").mockImplementation(function () {}));
  o = makeOrchestrator();
});

afterEach(() => {
  for (const e of events) EventSchema.parse(e);
  Snapshot.parse(o.snapshot());
  o.shutdown();
  for (const s of spies.splice(0)) s.mockRestore();
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
  delete process.env.METAL_CHROME;
});

const boss = () =>
  Object.assign(Object.create(AgentSession.prototype), {
    info: { id: "a0", name: "Boss", depth: 0 },
    role: { name: "boss", title: "Boss", canSpawn: ["checker", "dev", "plain"] },
  }) as AgentSession;

const last = <T extends Event["event"]>(name: T) => events.filter((e) => e.event === name).at(-1) as Extract<Event, { event: T }>;
const html = () => {
  const f = join(base, "m.html");
  writeFileSync(f, "<html><body>hi</body></html>");
  return f;
};
const row = (o: Partial<ScreenshotRow>): ScreenshotRow => ({
  id: "x", runId: "r", agentId: "a1", agent: "A", screen: "s", title: "", note: "", file: "x.png", refFile: null, width: 1, height: 1, source: "file",
  status: "pending", verdictNote: "", createdAt: 1, decidedAt: null, kind: "mockup", htmlFile: "x.html", taskIds: [1], ...o,
});
const T = { id: 1, needsDesign: true };

test("designState cases", () => {
  expect(designState({ id: 1, needsDesign: false }, [])).toBe("none");
  expect(designState(T, [])).toBe("required");
  expect(designState(T, [row({ taskIds: [2], status: "approved" })])).toBe("required");
  expect(designState(T, [row({})])).toBe("required");
  expect(designState(T, [row({ status: "rejected", createdAt: 1 }), row({ id: "y", status: "approved", createdAt: 2 })])).toBe("approved");
  expect(designState(T, [row({ status: "approved", createdAt: 1 }), row({ id: "y", status: "rejected", createdAt: 2 })])).toBe("required");
  expect(designState(T, [row({ screen: "a", status: "approved" }), row({ id: "y", screen: "b" })])).toBe("required");
  expect(designState({ ...T, designSkipped: true }, [row({})])).toBe("skipped");
  expect(designState({ id: 1, needsDesign: false, designSkipped: true }, [])).toBe("none");
});

async function setup() {
  o.openProject(project);
  const a = await o.spawnChild(boss(), "checker", "x");
  spies.push(spyOn(a, "receive").mockImplementation(() => {}));
  spies.push(spyOn(o as any, "resumeForMessage").mockImplementation(() => {}));
  const t = Number(/#(\d+)/.exec(o.taskCreate(boss(), { title: "ui", needs_design: true }))![1]);
  return { a, t };
}
const design = (t: number) => o.snapshot().tasks.find((x) => x.id === t)!.design;
const shots = () => last("screenshots.updated").screenshots;

test("a task_create with needs_design shows in the snapshot; task_update can turn it off", async () => {
  const { t } = await setup();
  expect(o.snapshot().tasks.find((x) => x.id === t)).toMatchObject({ needsDesign: true, design: "required" });
  expect(o.taskList(boss(), undefined)).toContain("design required");
  o.taskUpdate(boss(), { id: t, needs_design: false });
  expect(o.snapshot().tasks.find((x) => x.id === t)).toMatchObject({ needsDesign: false, design: "none" });
});

test("a role that waits for design is refused for a task without approved mockups; others are not", async () => {
  const { a, t } = await setup();
  await expect(o.spawnChild(boss(), "dev", "build", undefined, t)).rejects.toThrow(/task #\d+ waits for design approval \(no mockups submitted yet\); it starts when the user approves the mockups on the Designs page/);
  await o.mockupSubmit(a, { screen: "one", html: html(), title: "One", taskIds: [t] });
  expect(design(t)).toBe("required");
  expect(last("task.updated").task).toMatchObject({ id: t, design: "required" });
  await expect(o.spawnChild(boss(), "dev", "build", undefined, t)).rejects.toThrow(/1 to review, 0 rejected/);
  await expect(o.spawnChild(boss(), "dev", "build")).rejects.toThrow(new RegExp(`pass task_id: tasks #${t} wait for design approval, and a Dev without a task`));
  const p = (await o.spawnChild(boss(), "plain", "x", undefined, t)) as AgentSession;
  expect(p.info.taskId).toBe(t);
});

test("approval opens the gate; a new pending version closes it again", async () => {
  const { a, t } = await setup();
  await o.mockupSubmit(a, { screen: "one", html: html(), title: "One", taskIds: [t] });
  o.screenshotReviewRequest(shots()[0]!.id, "reject", "no", []);
  await expect(o.spawnChild(boss(), "dev", "build", undefined, t)).rejects.toThrow(/0 to review, 1 rejected/);
  await o.mockupSubmit(a, { screen: "one", html: html(), title: "One", taskIds: [t] });
  const newest = shots().find((s) => s.status === "pending")!;
  o.screenshotReviewRequest(newest.id, "approve", null, []);
  expect(design(t)).toBe("approved");
  expect(last("task.updated").task).toMatchObject({ id: t, design: "approved" });
  await o.mockupSubmit(a, { screen: "one", html: html(), title: "One", taskIds: [t] });
  expect(design(t)).toBe("required");
  const pend = shots().find((s) => s.status === "pending")!;
  o.screenshotReviewRequest(pend.id, "approve", null, []);
  const d = (await o.spawnChild(boss(), "dev", "build", undefined, t)) as AgentSession;
  expect(d.info.taskId).toBe(t);
});

test("design.skip opens the gate, skips pending mockups and releases the wait", async () => {
  const { a, t } = await setup();
  await o.mockupSubmit(a, { screen: "one", html: html(), title: "One", taskIds: [t] });
  const wait = o.mockupWait(a) as Promise<string>;
  expect(() => o.designSkipRequest(999)).toThrow(/no task/);
  o.designSkipRequest(t);
  expect(await wait).toBe(`The user skipped the design for task #${t}. Stop and report.`);
  expect(shots()[0]!.status).toBe("skipped");
  expect(design(t)).toBe("skipped");
  expect(last("task.updated").task).toMatchObject({ id: t, design: "skipped" });
  const d = (await o.spawnChild(boss(), "dev", "build", undefined, t)) as AgentSession;
  expect(d.info.taskId).toBe(t);
});

test("a mockup shared with a task that still needs design stays pending after a skip; a non-waiting owner gets a message", async () => {
  const { a, t } = await setup();
  const t2 = Number(/#(\d+)/.exec(o.taskCreate(boss(), { title: "ui2", needs_design: true }))![1]);
  await o.mockupSubmit(a, { screen: "one", html: html(), title: "One", taskIds: [t, t2] });
  o.designSkipRequest(t);
  expect(shots()[0]!.status).toBe("pending");
  o.designSkipRequest(t2);
  expect(shots()[0]!.status).toBe("skipped");
  expect((a.receive as any).mock.calls.length).toBe(1);
});

test("mockup: uses the approved PNG as the reference, and says so when none is approved", async () => {
  const { a, t } = await setup();
  const store = (o as any).store as Store;
  const msg = await o.screenshotSubmit(a, { path: png, screen: "real", mockup: "one" });
  expect(msg).toContain("No approved mockup of one");
  expect(store.allScreenshots().find((r) => r.screen === "real")!.refFile).toBeNull();
  await o.mockupSubmit(a, { screen: "one", html: html(), title: "One", taskIds: [t] });
  o.screenshotReviewRequest(shots()[0]!.id, "approve", null, []);
  const ok = await o.screenshotSubmit(a, { path: png, screen: "real2", mockup: "one" });
  expect(ok).not.toContain("No approved mockup");
  expect(store.allScreenshots().find((r) => r.screen === "real2")!.refFile).not.toBeNull();
});

test("a mockup goes to the trash with its HTML and comes back", async () => {
  const { a, t } = await setup();
  const store = (o as any).store as Store;
  await o.mockupSubmit(a, { screen: "one", html: html(), title: "One", taskIds: [t] });
  const m = store.allScreenshots().find((r) => r.kind === "mockup")!;
  const dir = join(project, ".metal", "designs", m.runId);
  const trashed = trashScreenshot(project, store, m.id, { by: "you", reason: "deleted" });
  expect(existsSync(join(dir, m.file))).toBe(false);
  expect(existsSync(join(dir, m.htmlFile!))).toBe(false);
  restoreTrash(project, store, trashed.id);
  expect(existsSync(join(dir, m.file))).toBe(true);
  expect(existsSync(join(dir, m.htmlFile!))).toBe(true);
  expect(store.getScreenshot(m.id)!.kind).toBe("mockup");
});
