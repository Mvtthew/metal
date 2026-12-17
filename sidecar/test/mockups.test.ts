import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { parseRole, roleFileText } from "../src/roles";
import { Store } from "../src/store";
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
  writeFileSync(join(roles, "boss.md"), ROLE("boss", "can_spawn: [checker]\n"));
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
    role: { name: "boss", title: "Boss", canSpawn: ["checker"] },
  }) as AgentSession;

const last = <T extends Event["event"]>(name: T) => events.filter((e) => e.event === name).at(-1) as Extract<Event, { event: T }>;
const html = () => {
  const f = join(base, "m.html");
  writeFileSync(f, "<html><body>hi</body></html>");
  return f;
};

async function worker() {
  o.openProject(project);
  const a = await o.spawnChild(boss(), "checker", "x");
  spies.push(spyOn(a, "receive").mockImplementation(() => {}));
  spies.push(spyOn(o as any, "resumeForMessage").mockImplementation(() => {}));
  const t = o.taskCreateRequest("ui", "").id;
  return { a, t };
}

const region = (text: string) => ({ x: 0.1, y: 0.2, w: 0.2, h: 0.3, text });

test("submit stores a mockup row with both files; the second submit of a screen is version 2", async () => {
  const { a, t } = await worker();
  const msg = await o.mockupSubmit(a, { screen: "settings/billing", html: html(), title: "Billing", taskIds: [t] });
  expect(msg).toContain("version 1");
  expect(msg).toContain("is on the Designs page.");
  const item = last("screenshots.updated").screenshots[0]!;
  expect(item.kind).toBe("mockup");
  expect(item.taskIds).toEqual([t]);
  expect(item.status).toBe("pending");
  expect(item.path.startsWith(join(project, ".metal", "designs"))).toBe(true);
  expect(item.htmlPath!.endsWith(".html")).toBe(true);
  expect(existsSync(item.path)).toBe(true);
  expect(readFileSync(item.htmlPath!, "utf8")).toContain("hi");
  expect(readFileSync(join(project, ".metal", "designs", ".gitignore"), "utf8")).toBe("*\n");
  expect(runs.at(-1)!.some((x) => x.startsWith("file://"))).toBe(true);
  expect(await o.mockupSubmit(a, { screen: "settings/billing", html: html(), title: "Billing", taskIds: [t] })).toContain("version 2");
});

test("bad html, bad task id and a capture failure are refused and leave nothing behind", async () => {
  const { a, t } = await worker();
  const txt = join(base, "x.txt");
  writeFileSync(txt, "x");
  await expect(o.mockupSubmit(a, { screen: "a", html: txt, title: "t", taskIds: [t] })).rejects.toThrow();
  await expect(o.mockupSubmit(a, { screen: "a", html: join(base, "no.html"), title: "t", taskIds: [t] })).rejects.toThrow();
  await expect(o.mockupSubmit(a, { screen: "a", html: html(), title: "t", taskIds: [999] })).rejects.toThrow("no task #999");
  const o2 = o as any;
  const run = o2.opts.run;
  o2.opts.run = async () => ({ code: 1, stdout: "", stderr: "boom" });
  await expect(o.mockupSubmit(a, { screen: "a", html: html(), title: "t", taskIds: [t] })).rejects.toThrow();
  o2.opts.run = run;
  expect(o.snapshot().screenshots).toHaveLength(0);
  const dir = join(project, ".metal", "designs", o2.store.runId);
  expect(existsSync(dir) ? readdirSync(dir) : []).toEqual([]);
});

test("mockup_wait resolves only when every pending mockup is decided, with numbered comments, and sends no message", async () => {
  const { a, t } = await worker();
  await o.mockupSubmit(a, { screen: "one", html: html(), title: "One", taskIds: [t] });
  await o.mockupSubmit(a, { screen: "two", html: html(), title: "Two", taskIds: [t] });
  const [two, one] = last("screenshots.updated").screenshots.map((s) => s.id);
  const p = o.mockupWait(a) as Promise<string>;
  let done: string | null = null;
  void p.then((x) => (done = x));
  o.screenshotReviewRequest(one!, "reject", "too dark", [region("logo is off"), region("button too small")]);
  await Bun.sleep(10);
  expect(done).toBeNull();
  o.screenshotReviewRequest(two!, "approve", null, []);
  const text = await p;
  expect(text).toContain("Screen one");
  expect(text).toContain("note: too dark");
  expect(text).toContain("1. area");
  expect(text).toContain("2. area");
  expect(text).toContain("button too small");
  expect(text).toContain("Revise the rejected");
  expect((a.receive as any).mock.calls).toHaveLength(0);
  // nothing pending now: mockup_wait answers at once with the latest verdicts
  expect(await o.mockupWait(a)).toContain("Screen two");
});

test("a rejection while the owner is not waiting still reaches it as a message", async () => {
  const { a, t } = await worker();
  await o.mockupSubmit(a, { screen: "one", html: html(), title: "One", taskIds: [t] });
  const id = last("screenshots.updated").screenshots[0]!.id;
  o.screenshotReviewRequest(id, "reject", "no", []);
  expect((a.receive as any).mock.calls).toHaveLength(1);
});

test("releaseMockupWaits ends a wait with the given text", async () => {
  const { a, t } = await worker();
  await o.mockupSubmit(a, { screen: "one", html: html(), title: "One", taskIds: [t] });
  const p = o.mockupWait(a) as Promise<string>;
  o.releaseMockupWaits([a.info.id], "skipped");
  expect(await p).toBe("skipped");
});

test("screenshot_list leaves mockups out and mockup_list shows the latest per screen with comments", async () => {
  const { a, t } = await worker();
  await o.mockupSubmit(a, { screen: "one", html: html(), title: "One", taskIds: [t] });
  await o.screenshotSubmit(a, { path: png, screen: "home" });
  expect(o.screenshotList(a)).toContain("home");
  expect(o.screenshotList(a)).not.toContain("one");
  const id = last("screenshots.updated").screenshots.find((s) => s.kind === "mockup")!.id;
  o.screenshotReviewRequest(id, "reject", "n", [region("fix this")]);
  await o.mockupSubmit(a, { screen: "one", html: html(), title: "One", taskIds: [t] });
  const list = o.mockupList();
  expect(list.match(/^one \|/gm)).toHaveLength(1);
  expect(list).toContain("version 2");
  expect(o.mockupList(t)).toContain("one");
  expect(o.mockupList(t + 5)).toBe("No mockups yet.");
});

test("waits_for_design parses and round-trips through the role writer", () => {
  const text = "---\nname: dev\nmodel: claude-haiku-5-5\nwaits_for_design: true\n---\nP\n";
  const role = parseRole(text, "dev.md", "project");
  expect(role.waitsForDesign).toBe(true);
  expect(parseRole("---\nname: x\nmodel: claude-haiku-5-5\n---\nP\n", "x.md", "project").waitsForDesign).toBe(false);
  const input: any = { ...role, metalTools: role.writtenMetalTools };
  expect(roleFileText("dev", input)).toContain("waits_for_design: true");
  expect(roleFileText("dev", { ...input, waitsForDesign: false })).not.toContain("waits_for_design");
});

test("guidance: a designer is told about mockup_submit and mockup_wait, a builder about the approved mockups", async () => {
  const { a } = await worker();
  const guide = (tools: string[]) => {
    const fake = Object.assign(Object.create(AgentSession.prototype), { role: { metalTools: tools } }) as any;
    return fake.mockupGuidance() as string;
  };
  expect(guide(["mockup_submit", "mockup_wait"])).toContain("only through mockup_submit");
  expect(guide(["mockup_submit", "mockup_wait"])).toContain("mockup_wait returns");
  expect(guide(["mockup_list"])).toContain(".metal/designs/");
  expect(guide([])).toBe("");
  const tools = ((a as any).metalServer().instance as any)._registeredTools as Record<string, any>;
  expect(Object.keys(tools)).toEqual(expect.arrayContaining(["mockup_submit", "mockup_wait", "mockup_list"]));
  expect(tools.mockup_list.annotations?.readOnlyHint).toBe(true);
});
