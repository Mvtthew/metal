import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Orchestrator } from "../src/orchestrator";
import { DEFAULT_CLEANUP_SETTINGS, readCleanupSettingsFile } from "../src/cleanup-settings";
import { Request, type Event } from "../src/protocol";

// The config folder is a temp one, so these tests never touch ~/.config/metal.
let base: string;
let project: string;
let settings: string;
let saved: string | undefined;

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-cleanup-"));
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

test("all three switches are on by default, with and without a project", () => {
  const o = make();
  expect(o.snapshot().cleanupSettings).toEqual({ auto: true, optimize: true, notify: true });
  expect(o.openProject(project).cleanupSettings).toEqual(DEFAULT_CLEANUP_SETTINGS);
  o.shutdown();
});

test("cleanup.settings_set writes the file, emits the event, and is read again at start", () => {
  const events: Event[] = [];
  const o = make(events);
  o.openProject(project);
  expect(o.setCleanupSetting("optimize", false)).toEqual({});
  const updated = events.filter((e) => e.event === "cleanup.settings_updated");
  expect(updated).toHaveLength(1);
  const e = updated[0]!;
  if (e.event !== "cleanup.settings_updated") throw new Error("unreachable");
  expect(e.settings).toEqual({ auto: true, optimize: false, notify: true });
  expect(o.snapshot().cleanupSettings.optimize).toBe(false);
  expect(readFileSync(settings, "utf8")).toBe("[cleanup]\nauto = true\noptimize = false\nnotify = true\n");
  o.setCleanupSetting("notify", false);
  o.shutdown();

  const again = make();
  expect(again.openProject(project).cleanupSettings).toEqual({ auto: true, optimize: false, notify: false });
  again.shutdown();
});

test("the file keeps [limits], [notifications] and other lines", () => {
  writeFileSync(settings, "# my settings\n[limits]\nmax_concurrent = 2\n\n[notifications]\nrun = false\n\n[other]\nx = 1\n");
  const o = make();
  o.openProject(project);
  o.setCleanupSetting("auto", false);
  o.setLimit("global", "maxDepth", null, 3);
  o.setNotification("gate", false);
  o.setCleanupSetting("notify", false);
  const text = readFileSync(settings, "utf8");
  const parsed = Bun.TOML.parse(text) as any;
  expect(text.startsWith("# my settings\n")).toBe(true);
  expect(parsed.limits).toEqual({ max_concurrent: 2, max_depth: 3 });
  expect(parsed.other).toEqual({ x: 1 });
  expect(parsed.notifications).toEqual({ question: true, approval: true, gate: false, limit: true, run: false });
  expect(parsed.cleanup).toEqual({ auto: false, optimize: true, notify: false });
  expect((text.match(/\[cleanup\]/g) ?? []).length).toBe(1);
  expect(o.snapshot().limits.maxConcurrent).toBe(2);
  o.shutdown();
});

test("an unknown key or a non-boolean value is an error naming the file", () => {
  writeFileSync(settings, "[cleanup]\nauto = true\nsound = true\n");
  expect(() => readCleanupSettingsFile(settings)).toThrow(/settings\.toml: \[cleanup\] unknown key "sound"/);
  writeFileSync(settings, "[cleanup]\nnotify = 1\n");
  expect(() => readCleanupSettingsFile(settings)).toThrow(/notify must be true or false/);
});

test("the notifications and limits readers ignore a [cleanup] table", () => {
  writeFileSync(settings, "[cleanup]\nauto = false\n[limits]\nmax_depth = 2\n");
  const o = make();
  const snap = o.openProject(project);
  expect(snap.notifications).toEqual({ question: true, approval: true, gate: true, limit: true, run: true });
  expect(snap.limits.maxDepth).toBe(2);
  expect(snap.cleanupSettings.auto).toBe(false);
  o.shutdown();
});

test("cleanup.settings_set validates against the protocol", () => {
  expect(Request.safeParse({ id: 1, method: "cleanup.settings_set", params: { key: "auto", value: false } }).success).toBe(true);
  expect(Request.safeParse({ id: 1, method: "cleanup.settings_set", params: { key: "sound", value: false } }).success).toBe(false);
  expect(Request.safeParse({ id: 1, method: "cleanup.settings_set", params: { key: "auto", value: null } }).success).toBe(false);
});
