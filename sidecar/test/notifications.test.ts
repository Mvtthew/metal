import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Orchestrator } from "../src/orchestrator";
import { DEFAULT_NOTIFICATIONS, readNotificationsFile } from "../src/notifications";
import { Request, type Event } from "../src/protocol";

// The config folder is a temp one, so these tests never touch ~/.config/metal.
let base: string;
let project: string;
let settings: string;
let saved: string | undefined;

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-notif-"));
  project = join(base, "project");
  mkdirSync(project);
  mkdirSync(join(base, "config"));
  settings = join(base, "config", "settings.toml");
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml");
});

afterEach(() => {
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
});

const make = (events: Event[] = []) => new Orchestrator((e) => events.push(e), { probe: async (_a, state) => void Object.assign(state, { ok: true, checked: true }) });

test("all five switches are on by default, with and without a project", () => {
  const o = make();
  expect(o.snapshot().notifications).toEqual({ question: true, approval: true, gate: true, limit: true, run: true });
  expect(o.openProject(project).notifications).toEqual(DEFAULT_NOTIFICATIONS);
  o.shutdown();
});

test("notifications.set writes the file, emits notifications.updated, and is read again at start", () => {
  const events: Event[] = [];
  const o = make(events);
  o.openProject(project);
  expect(o.setNotification("gate", false)).toEqual({});
  const updated = events.filter((e) => e.event === "notifications.updated");
  expect(updated).toHaveLength(1);
  const e = updated[0]!;
  if (e.event !== "notifications.updated") throw new Error("unreachable");
  expect(e.notifications).toEqual({ question: true, approval: true, gate: false, limit: true, run: true });
  expect(o.snapshot().notifications.gate).toBe(false);
  expect(readFileSync(settings, "utf8")).toBe("[notifications]\nquestion = true\napproval = true\ngate = false\nlimit = true\nrun = true\n");
  o.setNotification("gate", true);
  o.setNotification("run", false);
  o.shutdown();

  const again = make();
  expect(again.openProject(project).notifications).toEqual({ question: true, approval: true, gate: true, limit: true, run: false });
  again.shutdown();
});

test("the file keeps [limits] and other lines, in either order of writes", () => {
  writeFileSync(settings, "# my settings\n[limits]\nmax_concurrent = 2\n\n[other]\nx = 1\n");
  const o = make();
  o.openProject(project);
  o.setNotification("limit", false);
  o.setLimit("global", "maxDepth", null, 3);
  o.setNotification("run", false);
  const text = readFileSync(settings, "utf8");
  const parsed = Bun.TOML.parse(text) as any;
  expect(text.startsWith("# my settings\n")).toBe(true);
  expect(parsed.limits).toEqual({ max_concurrent: 2, max_depth: 3 });
  expect(parsed.other).toEqual({ x: 1 });
  expect(parsed.notifications).toEqual({ question: true, approval: true, gate: true, limit: false, run: false });
  expect((text.match(/\[notifications\]/g) ?? []).length).toBe(1);
  expect(o.snapshot().limits.maxConcurrent).toBe(2);
  o.shutdown();
});

test("an unknown key or a non-boolean value is an error naming the file", () => {
  writeFileSync(settings, "[notifications]\nquestion = true\nsound = true\n");
  expect(() => readNotificationsFile(settings)).toThrow(/settings\.toml: \[notifications\] unknown key "sound"/);
  expect(() => make().openProject(project)).toThrow(/unknown key "sound"/);
  writeFileSync(settings, "[notifications]\nrun = 1\n");
  expect(() => readNotificationsFile(settings)).toThrow(/run must be true or false/);
});

test("notifications.set validates against the protocol", () => {
  expect(Request.safeParse({ id: 1, method: "notifications.set", params: { key: "gate", value: false } }).success).toBe(true);
  expect(Request.safeParse({ id: 1, method: "notifications.set", params: { key: "sound", value: false } }).success).toBe(false);
  expect(Request.safeParse({ id: 1, method: "notifications.set", params: { key: "gate", value: null } }).success).toBe(false);
});
