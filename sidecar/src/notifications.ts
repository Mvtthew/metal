// Mac notification switches: the `[notifications]` table of ~/.config/metal/settings.toml.
// Global only, no project layer. Writing keeps every other line of the file (`[limits]` included).
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { globalLimitsFile } from "./guard";
import { NotificationKey, type Notifications } from "./protocol";

export const DEFAULT_NOTIFICATIONS: Notifications = { question: true, approval: true, gate: true, limit: true, run: true };

export function globalNotificationsFile(): string {
  return globalLimitsFile();
}

/** Reads one `[notifications]` table over the defaults. Throws an error naming the file and the key. */
export function parseNotificationsTable(raw: unknown, file: string): Notifications {
  const out: Notifications = { ...DEFAULT_NOTIFICATIONS };
  if (raw === undefined) return out;
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) throw new Error(`${file}: [notifications] must be a table`);
  for (const [key, value] of Object.entries(raw as Record<string, unknown>)) {
    const k = NotificationKey.safeParse(key);
    if (!k.success) throw new Error(`${file}: [notifications] unknown key "${key}"`);
    if (typeof value !== "boolean") throw new Error(`${file}: [notifications] ${key} must be true or false (got ${JSON.stringify(value)})`);
    out[k.data] = value;
  }
  return out;
}

export function readNotificationsFile(file: string): Notifications {
  if (!existsSync(file)) return { ...DEFAULT_NOTIFICATIONS };
  let parsed: { notifications?: unknown };
  try {
    parsed = Bun.TOML.parse(readFileSync(file, "utf8")) as { notifications?: unknown };
  } catch (e) {
    throw new Error(`${file}: ${(e as Error).message}`);
  }
  return parseNotificationsTable(parsed.notifications, file);
}

export function applyNotification(current: Notifications, key: NotificationKey, value: boolean): Notifications {
  if (!NotificationKey.safeParse(key).success) throw new Error(`unknown notification "${key}"`);
  return { ...current, [key]: value };
}

export function notificationsToml(n: Notifications): string {
  return `[notifications]\n${NotificationKey.options.map((k) => `${k} = ${n[k]}`).join("\n")}\n`;
}

const NOTIFICATIONS_HEADER = /^\s*\[notifications(\]|\.)/;
const ANY_HEADER = /^\s*\[/;

/** Replaces the `[notifications]` section of a settings file, keeping every other line. */
export function rewriteNotificationsToml(text: string, n: Notifications): string {
  const kept: string[] = [];
  let inside = false;
  for (const line of text.split("\n")) {
    if (ANY_HEADER.test(line)) inside = NOTIFICATIONS_HEADER.test(line);
    if (!inside) kept.push(line);
  }
  let rest = kept.join("\n").trimEnd();
  if (rest) rest += "\n";
  const add = notificationsToml(n);
  return rest ? `${rest}\n${add}` : add;
}

/** Writes the switches into a settings file, keeping its other content. Creates the file and its folder. */
export function writeNotificationsFile(file: string, n: Notifications) {
  const before = existsSync(file) ? readFileSync(file, "utf8") : "";
  const after = rewriteNotificationsToml(before, n);
  if (after === before) return;
  try {
    parseNotificationsTable((Bun.TOML.parse(after) as { notifications?: unknown }).notifications, file);
  } catch (e) {
    throw new Error(`could not rewrite ${file}: ${(e as Error).message}`);
  }
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, after);
}
