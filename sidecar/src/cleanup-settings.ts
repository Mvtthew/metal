// Automatic cleanup switches: the `[cleanup]` table of ~/.config/metal/settings.toml.
// Global only, no project layer. Writing keeps every other line of the file (`[limits]` included).
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { globalLimitsFile } from "./guard";
import { CleanupSettingKey, type CleanupSettings } from "./protocol";

export const DEFAULT_CLEANUP_SETTINGS: CleanupSettings = { auto: true, optimize: true, notify: true };

export function globalCleanupSettingsFile(): string {
  return globalLimitsFile();
}

/** Reads one `[cleanup]` table over the defaults. Throws an error naming the file and the key. */
export function parseCleanupSettingsTable(raw: unknown, file: string): CleanupSettings {
  const out: CleanupSettings = { ...DEFAULT_CLEANUP_SETTINGS };
  if (raw === undefined) return out;
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) throw new Error(`${file}: [cleanup] must be a table`);
  for (const [key, value] of Object.entries(raw as Record<string, unknown>)) {
    const k = CleanupSettingKey.safeParse(key);
    if (!k.success) throw new Error(`${file}: [cleanup] unknown key "${key}"`);
    if (typeof value !== "boolean") throw new Error(`${file}: [cleanup] ${key} must be true or false (got ${JSON.stringify(value)})`);
    out[k.data] = value;
  }
  return out;
}

export function readCleanupSettingsFile(file: string): CleanupSettings {
  if (!existsSync(file)) return { ...DEFAULT_CLEANUP_SETTINGS };
  let parsed: { cleanup?: unknown };
  try {
    parsed = Bun.TOML.parse(readFileSync(file, "utf8")) as { cleanup?: unknown };
  } catch (e) {
    throw new Error(`${file}: ${(e as Error).message}`);
  }
  return parseCleanupSettingsTable(parsed.cleanup, file);
}

export function applyCleanupSetting(current: CleanupSettings, key: CleanupSettingKey, value: boolean): CleanupSettings {
  if (!CleanupSettingKey.safeParse(key).success) throw new Error(`unknown cleanup setting "${key}"`);
  return { ...current, [key]: value };
}

export function cleanupSettingsToml(n: CleanupSettings): string {
  return `[cleanup]\n${CleanupSettingKey.options.map((k) => `${k} = ${n[k]}`).join("\n")}\n`;
}

const CLEANUP_SETTINGS_HEADER = /^\s*\[cleanup(\]|\.)/;
const ANY_HEADER = /^\s*\[/;

/** Replaces the `[cleanup]` section of a settings file, keeping every other line. */
export function rewriteCleanupSettingsToml(text: string, n: CleanupSettings): string {
  const kept: string[] = [];
  let inside = false;
  for (const line of text.split("\n")) {
    if (ANY_HEADER.test(line)) inside = CLEANUP_SETTINGS_HEADER.test(line);
    if (!inside) kept.push(line);
  }
  let rest = kept.join("\n").trimEnd();
  if (rest) rest += "\n";
  const add = cleanupSettingsToml(n);
  return rest ? `${rest}\n${add}` : add;
}

/** Writes the switches into a settings file, keeping its other content. Creates the file and its folder. */
export function writeCleanupSettingsFile(file: string, n: CleanupSettings) {
  const before = existsSync(file) ? readFileSync(file, "utf8") : "";
  const after = rewriteCleanupSettingsToml(before, n);
  if (after === before) return;
  try {
    parseCleanupSettingsTable((Bun.TOML.parse(after) as { cleanup?: unknown }).cleanup, file);
  } catch (e) {
    throw new Error(`could not rewrite ${file}: ${(e as Error).message}`);
  }
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, after);
}
