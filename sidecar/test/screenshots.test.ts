import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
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
  `---\nname: ${name}\nmodel: claude-haiku-5-5\ntools: [Read]\nmetal_tools: [report_result, screenshot_submit, screenshot_url, screenshot_window, screenshot_list]\n${extra}---\nYou are ${name}.\n`;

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

async function worker() {
  o.openProject(project);
  const a = await o.spawnChild(boss(), "checker", "x");
  spies.push(spyOn(a, "receive").mockImplementation(() => {}));
  spies.push(spyOn(o as any, "resumeForMessage").mockImplementation(() => {}));
  return a;
}

const region = { x: 0.1, y: 0.2, w: 2, h: 0.3, text: "logo is off" };

test("submit copies the file, writes .gitignore, emits and shows in the snapshot", async () => {
  const a = await worker();
  const msg = await o.screenshotSubmit(a, { path: png, screen: "settings/billing" });
  expect(msg).toContain("Submitted");
  const item = last("screenshots.updated").screenshots[0]!;
  expect(item.status).toBe("pending");
  expect(item.width).toBe(1);
  expect(item.height).toBe(1);
  expect(item.title).toBe("settings/billing");
  expect(item.path.startsWith(join(project, ".metal", "screenshots"))).toBe(true);
  expect(readFileSync(item.path).equals(PNG_1X1)).toBe(true);
  expect(readFileSync(join(project, ".metal", "screenshots", ".gitignore"), "utf8")).toBe("*\n");
  expect(o.snapshot().screenshots.map((s) => s.id)).toEqual([item.id]);
  expect(o.screenshotList(a)).toContain("settings/billing");
});

test("a text file, a missing file and a bad screen key are refused", async () => {
  const a = await worker();
  const txt = join(base, "x.txt");
  writeFileSync(txt, "hello");
  expect(() => o.screenshotSubmit(a, { path: txt, screen: "a" })).toThrow();
  expect(() => o.screenshotSubmit(a, { path: join(base, "nope.png"), screen: "a" })).toThrow();
  expect(() => o.screenshotSubmit(a, { path: png, screen: "../a" })).toThrow();
  expect(o.snapshot().screenshots).toHaveLength(0);
});

test("wait: true holds until a rejection, and the item's waiting flag follows", async () => {
  const a = await worker();
  const p = o.screenshotSubmit(a, { path: png, screen: "home", wait: true }) as Promise<string>;
  let done: string | null = null;
  void p.then((t) => (done = t));
  const id = last("screenshots.updated").screenshots[0]!.id;
  expect(last("screenshots.updated").screenshots[0]!.waiting).toBe(true);
  await Bun.sleep(10);
  expect(done).toBeNull();
  o.screenshotReviewRequest(id, "reject", "too dark", [region]);
  const text = await p;
  expect(text).toContain("too dark");
  expect(text).toContain("logo is off");
  const item = last("screenshots.updated").screenshots[0]!;
  expect(item.waiting).toBe(false);
  expect(item.status).toBe("rejected");
  expect(item.regions[0]!.w).toBe(1); // clamped
  expect((a.receive as any).mock.calls).toHaveLength(0);
});

test("a rejection without wait goes to the open agent, else to the master", async () => {
  const a = await worker();
  await o.screenshotSubmit(a, { path: png, screen: "home" });
  const id = last("screenshots.updated").screenshots[0]!.id;
  o.screenshotReviewRequest(id, "reject", "bad", []);
  expect((a.receive as any).mock.calls).toHaveLength(1);

  await o.screenshotSubmit(a, { path: png, screen: "home" });
  const id2 = last("screenshots.updated").screenshots[0]!.id;
  Object.defineProperty(a, "isOpen", { value: false });
  const master = { isOpen: true, receive: () => {} } as any;
  const recv = spyOn(master, "receive");
  (o as any).master = master;
  o.screenshotReviewRequest(id2, "reject", "worse", []);
  expect(recv).toHaveBeenCalledTimes(1);
  expect(recv.mock.calls[0]![1]).toContain("worse");
  expect(recv.mock.calls[0]![1]).toContain(a.info.name);
  (o as any).master = null;
});

test("reviewing twice throws; delete moves it to the trash and restore brings it back", async () => {
  const a = await worker();
  await o.screenshotSubmit(a, { path: png, screen: "home", reference: png });
  const shot = last("screenshots.updated").screenshots[0]!;
  expect(shot.referencePath).toBeTruthy();
  o.screenshotReviewRequest(shot.id, "approve", null, []);
  expect(() => o.screenshotReviewRequest(shot.id, "approve", null, [])).toThrow();
  o.screenshotDeleteRequest(shot.id);
  expect(last("screenshots.updated").screenshots).toHaveLength(0);
  expect(existsSync(shot.path)).toBe(false);
  const t = last("trash.updated").trash.find((x) => x.kind === "screenshot")!;
  expect(t.path).toBe(shot.id);
  expect(o.trashRestoreRequest([t.id]).restored).toBe(1);
  const back = last("screenshots.updated").screenshots[0]!;
  expect(back.id).toBe(shot.id);
  expect(back.status).toBe("approved");
  expect(existsSync(back.path)).toBe(true);
  expect(existsSync(back.referencePath!)).toBe(true);
});

test("the screenshot tools register when the role lists them", async () => {
  const a = await worker();
  const tools = ((a as any).metalServer().instance as any)._registeredTools as Record<string, { handler: (x: any, c: any) => Promise<any>; annotations?: any }>;
  expect(Object.keys(tools)).toContain("screenshot_submit");
  expect(tools.screenshot_list!.annotations?.readOnlyHint).toBe(true);
  const r = await tools.screenshot_submit!.handler({ path: png, screen: "home" }, {});
  expect(r.content[0].text).toContain("Submitted");
  const bad = await tools.screenshot_submit!.handler({ path: png, screen: "/x" }, {});
  expect(bad.isError).toBe(true);
});

const pendingApproval = () => events.filter((e) => e.event === "approval.requested").at(-1) as Extract<Event, { event: "approval.requested" }> | undefined;
const shots = () => o.snapshot().screenshots;
const hasImage = (r: { text: string; image?: string }) => expect(r.image).toBe(PNG_1X1.toString("base64"));

test("screenshotUrl stores a screenshot with source url and returns the image", async () => {
  const a = await worker();
  const r = await o.screenshotUrl(a, { url: "https://example.com/pricing", screen: "site/pricing", width: 1000 });
  expect(r.text).toContain("Submitted");
  hasImage(r);
  expect(shots()).toHaveLength(1);
  expect(shots()[0]!.source).toBe("url");
  expect(shots()[0]!.title).toBe("example.com/pricing");
  expect(runs[0]).toContain("--window-size=1000,800");
  await expect(o.screenshotUrl(a, { url: "javascript:1", screen: "x" })).rejects.toThrow();
  expect(shots()).toHaveLength(1);
});

test("the capture tools return an image block", async () => {
  const a = await worker();
  const tools = ((a as any).metalServer().instance as any)._registeredTools as Record<string, { handler: (x: any, c: any) => Promise<any> }>;
  const r = await tools.screenshot_url!.handler({ url: "http://localhost:1/", screen: "home" }, {});
  expect(r.content[0].text).toContain("Submitted");
  expect(r.content[1]).toEqual({ type: "image", data: PNG_1X1.toString("base64"), mimeType: "image/png" });
  const bad = await tools.screenshot_url!.handler({ url: "ftp://x/", screen: "home" }, {});
  expect(bad.isError).toBe(true);
});

test("screenshotWindow asks first, stores with source window once allowed", async () => {
  const a = await worker();
  const p = o.screenshotWindow(a, { app: "safari", screen: "native/safari" });
  await Bun.sleep(5);
  expect(runs).toHaveLength(0);
  const ap = pendingApproval()!.approval;
  expect(ap.summary).toBe('Capture a window of "safari"');
  expect(shots()).toHaveLength(0);
  o.resolveApproval(ap.id, "allow");
  const r = await p;
  hasImage(r);
  expect(shots()).toHaveLength(1);
  expect(shots()[0]!.source).toBe("window");
  expect(shots()[0]!.title).toBe("safari window");
  expect(runs.at(-1)!.slice(0, 5)).toEqual(["/usr/sbin/screencapture", "-x", "-o", "-l", "7"]);
});

test("a denied window capture stores nothing", async () => {
  const a = await worker();
  const p = o.screenshotWindow(a, { app: "Safari", screen: "s" });
  await Bun.sleep(5);
  o.resolveApproval(pendingApproval()!.approval.id, "deny");
  await expect(p).rejects.toThrow("did not allow");
  expect(shots()).toHaveLength(0);
  expect(runs).toHaveLength(0);
});

test("allow once asks again; allow always is per app, stored, and adds no rule", async () => {
  const a = await worker();
  const ask = async (app: string, decision: "allow" | "allow_always") => {
    const before = events.filter((e) => e.event === "approval.requested").length;
    const p = o.screenshotWindow(a, { app, screen: "s" });
    await Bun.sleep(5);
    const n = events.filter((e) => e.event === "approval.requested").length;
    if (n > before) o.resolveApproval(pendingApproval()!.approval.id, decision);
    await p;
    return n - before;
  };
  expect(await ask("Safari", "allow")).toBe(1);
  expect(await ask("Safari", "allow_always")).toBe(1);
  expect(await ask("Safari.app", "allow")).toBe(0);
  expect(await ask("Notes", "allow")).toBe(1);
  expect(await ask("Notes", "allow_always")).toBe(1);
  expect(await ask("notes", "allow")).toBe(0);
  expect(shots()).toHaveLength(6);
  expect(new Store(project).captureApps()).toEqual(["safari", "notes"]);
  expect(new Store(project).alwaysRules().size).toBe(0);
  o.shutdown();
  o = makeOrchestrator();
  o.openProject(project);
  const b = await o.spawnChild(boss(), "checker", "y");
  spies.push(spyOn(b, "receive").mockImplementation(() => {}));
  const before = events.filter((e) => e.event === "approval.requested").length;
  await o.screenshotWindow(b, { app: "Safari", screen: "s" });
  expect(events.filter((e) => e.event === "approval.requested").length).toBe(before);
});

test("the shared prompt tells an agent with screenshot tools to use them", async () => {
  const a = await worker();
  const p = (a as any).prompt() as string;
  expect(p).toContain("put it on the user's Screenshots page");
  expect(p).toContain("screenshot_submit for an image file");
});

test("the shared prompt for a role with only screenshot_list points to the agent that does the visual work", async () => {
  const roles = join(project, ".metal", "roles");
  writeFileSync(join(roles, "lister.md"), ROLE("lister").replace(/metal_tools: .*/, "metal_tools: [report_result, screenshot_list]"));
  o.openProject(project);
  const a = await o.spawnChild(Object.assign(boss(), { role: { name: "boss", title: "Boss", canSpawn: ["lister"] } }), "lister", "x");
  const p = (a as any).prompt() as string;
  expect(p).toContain("have the agent that did the visual work submit it");
  expect(p).not.toContain("screenshot_submit for an image file");
});

test("the shared prompt for a role without screenshot tools does not mention the Screenshots page", async () => {
  const roles = join(project, ".metal", "roles");
  writeFileSync(join(roles, "plain.md"), ROLE("plain").replace(/metal_tools: .*/, "metal_tools: [report_result]"));
  o.openProject(project);
  const a = await o.spawnChild(Object.assign(boss(), { role: { name: "boss", title: "Boss", canSpawn: ["plain"] } }), "plain", "x");
  expect((a as any).prompt() as string).not.toContain("Screenshots page");
});
