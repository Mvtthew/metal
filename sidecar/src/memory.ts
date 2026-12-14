// Shared notes and role memory: plain markdown files under <project>/.metal/memory.
//   shared/**/*.md            notes for every agent
//   roles/<role>/**/*.md      what the next agent of that role should know
// The files may be edited and committed by hand. This module is pure file work; who read or wrote
// a note is kept in the store and joined in by `buildNotes`.
import { existsSync, lstatSync, mkdirSync, readdirSync, readFileSync, realpathSync, statSync, utimesSync, writeFileSync } from "node:fs";
import { dirname, isAbsolute, join, relative, resolve } from "node:path";
import type { PinRow } from "./store";
import { localTime, type Access, type Note, type NoteScope, type NoteVersion } from "./protocol";

export const MAX_PATH_CHARS = 200;
export const MAX_NOTE_CHARS = 100_000;
export const MAX_SEARCH_NOTES = 50;
export const MAX_MATCH_LINES = 3;
/** Role memory up to this many characters in total goes into an agent's first message in full. */
export const INJECT_LIMIT_CHARS = 6000;

const ROLE_NAME = /^[a-z][a-z0-9-]*$/;

export function memoryRoot(project: string): string {
  return join(project, ".metal", "memory");
}

export function validateNotePath(path: string): string {
  if (typeof path !== "string" || !path) throw new Error("the note path is empty");
  if (path.length > MAX_PATH_CHARS) throw new Error(`the note path is longer than ${MAX_PATH_CHARS} characters`);
  if (path.includes("\0") || path.includes("\\")) throw new Error("the note path has a character that is not allowed");
  if (path.startsWith("/") || /^[a-zA-Z]:/.test(path)) throw new Error("the note path must be relative to the notes folder, not absolute");
  if (!path.endsWith(".md")) throw new Error("the note path must end in .md");
  for (const segment of path.split("/")) {
    if (segment === "") throw new Error("the note path has an empty part");
    if (segment === "..") throw new Error("the note path must not contain ..");
    if (segment.startsWith(".")) throw new Error("no part of the note path may start with a dot");
  }
  return path;
}

export function validateRoleName(role: string | null | undefined): string {
  if (!role || !ROLE_NAME.test(role)) throw new Error(`"${role ?? ""}" is not a role name`);
  return role;
}

/** The folder of a scope. For scope `role` the role is required. */
export function scopeDir(project: string, scope: NoteScope, role: string | null): string {
  return scope === "shared" ? join(memoryRoot(project), "shared") : join(memoryRoot(project), "roles", validateRoleName(role));
}

/** The absolute file of a note, checked to stay inside its scope folder (also through symlinks that exist). */
export function resolveNote(project: string, scope: NoteScope, role: string | null, path: string): string {
  validateNotePath(path);
  const dir = resolve(scopeDir(project, scope, role));
  const file = resolve(dir, path);
  if (!isInside(dir, file)) throw new Error("the note path leads outside the notes folder");
  // A symlink inside the folder must not lead out of it either: check the deepest part that exists.
  let probe = file;
  while (probe !== dir && !existsSync(probe)) probe = dirname(probe);
  if (existsSync(probe) && existsSync(dir)) {
    const real = realpathSync(probe);
    const realDir = realpathSync(dir);
    if (real !== realDir && !isInside(realDir, real)) throw new Error("the note path leads outside the notes folder");
  }
  return file;
}

function isInside(dir: string, file: string): boolean {
  const rel = relative(dir, file);
  return rel !== "" && !rel.startsWith("..") && !isAbsolute(rel);
}

/** The first `# ` heading of a note, or the file name without `.md`. */
export function titleOf(path: string, body: string): string {
  for (const line of body.split("\n")) {
    const m = line.match(/^# +(.+?)\s*#*\s*$/);
    if (m) return m[1]!.trim();
  }
  const name = path.split("/").at(-1) ?? path;
  return name.replace(/\.md$/, "");
}

export interface NoteFile {
  scope: NoteScope;
  role: string | null;
  path: string;
  title: string;
  size: number;
  mtimeMs: number;
}

function walk(dir: string, prefix: string, out: { path: string; file: string }[]) {
  let names: string[];
  try {
    names = readdirSync(dir).sort();
  } catch {
    return;
  }
  for (const name of names) {
    if (name.startsWith(".")) continue;
    const file = join(dir, name);
    let st;
    try {
      st = lstatSync(file); // symlinks are skipped
    } catch {
      continue;
    }
    const path = prefix ? `${prefix}/${name}` : name;
    if (st.isDirectory()) walk(file, path, out);
    else if (st.isFile() && name.endsWith(".md") && path.length <= MAX_PATH_CHARS) out.push({ path, file });
  }
}

/** Every note of one scope folder, ordered by path. */
export function scanScope(project: string, scope: NoteScope, role: string | null): NoteFile[] {
  const dir = scopeDir(project, scope, role);
  const found: { path: string; file: string }[] = [];
  walk(dir, "", found);
  const notes: NoteFile[] = [];
  for (const { path, file } of found) {
    try {
      const st = statSync(file);
      notes.push({ scope, role, path, title: titleOf(path, readFileSync(file, "utf8")), size: st.size, mtimeMs: st.mtimeMs });
    } catch {
      // vanished while scanning
    }
  }
  return notes;
}

/** Shared notes first, then each role's notes, roles in name order. */
export function scanNotes(project: string): NoteFile[] {
  const all = scanScope(project, "shared", null);
  const rolesDir = join(memoryRoot(project), "roles");
  let roles: string[] = [];
  try {
    roles = readdirSync(rolesDir).filter((r) => ROLE_NAME.test(r) && statSync(join(rolesDir, r)).isDirectory()).sort();
  } catch {
    // no role memory yet
  }
  for (const role of roles) all.push(...scanScope(project, "role", role));
  return all;
}

export function readNote(project: string, scope: NoteScope, role: string | null, path: string): string {
  const file = resolveNote(project, scope, role, path);
  if (!existsSync(file) || !statSync(file).isFile()) throw new Error(`there is no note "${path}" in ${scope === "shared" ? "the shared notes" : `the ${role} memory`}`);
  return readFileSync(file, "utf8");
}

/** The note's version as the app sees it: the file's modification time in milliseconds, in local ISO form. Stable while the file is unchanged. */
export function noteUpdatedAt(mtimeMs: number): string {
  return localTime(new Date(mtimeMs));
}

/** Writes the note and returns the file's modification time. It always differs (by whole milliseconds) from the one before the write. */
export function writeNote(project: string, scope: NoteScope, role: string | null, path: string, body: string): number {
  if (typeof body !== "string") throw new Error("the note body must be text");
  if (body.length > MAX_NOTE_CHARS) throw new Error(`the note is longer than ${MAX_NOTE_CHARS} characters`);
  const file = resolveNote(project, scope, role, path);
  mkdirSync(dirname(file), { recursive: true });
  // The folders now exist: check again, so a symlinked folder created meanwhile cannot lead out.
  resolveNote(project, scope, role, path);
  let before: number | null = null;
  try {
    before = Math.floor(statSync(file).mtimeMs);
  } catch {
    // a new note
  }
  writeFileSync(file, body);
  let after = statSync(file).mtimeMs;
  // The version string has millisecond resolution: two writes within one millisecond must still differ.
  if (before !== null && Math.floor(after) <= before) {
    const bumped = new Date(before + 1);
    utimesSync(file, bumped, bumped);
    after = statSync(file).mtimeMs;
  }
  return after;
}

export interface NoteConflict {
  body: string;
  updatedAt: string;
  writer: string;
}

export const OUTSIDE_WRITER = "Someone outside Metal";

/**
 * Compares the file on disk with the version the editor started from. Null when the user may save:
 * no base given, the file is gone (a deleted note is recreated), or the version is the same.
 * `lastWrite` is the latest recorded write of the note (name and the file's time right after it).
 */
export function noteConflict(
  project: string,
  scope: NoteScope,
  role: string | null,
  path: string,
  baseUpdatedAt: string | null,
  lastWrite: { name: string; at: number } | null,
): NoteConflict | null {
  if (baseUpdatedAt === null) return null;
  const file = resolveNote(project, scope, role, path);
  let st;
  try {
    st = statSync(file);
  } catch {
    return null;
  }
  if (!st.isFile()) return null;
  const updatedAt = noteUpdatedAt(st.mtimeMs);
  if (updatedAt === baseUpdatedAt) return null;
  const byHand = !lastWrite || Math.floor(st.mtimeMs) > lastWrite.at;
  return { body: readFileSync(file, "utf8"), updatedAt, writer: byHand ? OUTSIDE_WRITER : lastWrite!.name };
}

export interface SearchHit {
  scope: NoteScope;
  role: string | null;
  path: string;
  title: string;
  /** Up to three lines that contain the query, with their 1-based line numbers. */
  lines: { line: number; text: string }[];
}

/** Case-insensitive substring search over path and body. An empty query lists every note. At most 50 notes. */
export function searchNotes(project: string, targets: { scope: NoteScope; role: string | null }[], query: string): { hits: SearchHit[]; total: number } {
  const q = query.trim().toLowerCase();
  const hits: SearchHit[] = [];
  let total = 0;
  for (const t of targets) {
    for (const note of scanScope(project, t.scope, t.role)) {
      let body = "";
      try {
        body = readFileSync(resolveNote(project, t.scope, t.role, note.path), "utf8");
      } catch {
        continue;
      }
      const lines: SearchHit["lines"] = [];
      let matches = q === "" || note.path.toLowerCase().includes(q);
      if (q !== "") {
        const all = body.split("\n");
        for (let i = 0; i < all.length; i++) {
          if (!all[i]!.toLowerCase().includes(q)) continue;
          matches = true;
          if (lines.length < MAX_MATCH_LINES) lines.push({ line: i + 1, text: all[i]!.trim().slice(0, 200) });
        }
      }
      if (!matches) continue;
      total += 1;
      if (hits.length < MAX_SEARCH_NOTES) hits.push({ scope: note.scope, role: note.role, path: note.path, title: note.title, lines });
    }
  }
  return { hits, total };
}

export function formatSearch(result: { hits: SearchHit[]; total: number }, query: string): string {
  if (!result.hits.length) return query.trim() ? `No notes match "${query.trim()}".` : "There are no notes yet.";
  const rows = result.hits.map((h) => {
    const head = `[${h.scope}] ${h.path} - ${h.title}`;
    return [head, ...h.lines.map((l) => `  ${l.line}: ${l.text}`)].join("\n");
  });
  if (result.total > result.hits.length) rows.push(`(${result.total - result.hits.length} more notes not shown; narrow the query)`);
  return rows.join("\n");
}

// ---- who read and wrote ----------------------------------------------------

export interface AccessRow {
  scope: NoteScope;
  role: string | null;
  path: string;
  kind: "read" | "write";
  runId: string;
  agentId: string | null;
  agent: string;
  at: number;
}

/** One entry per name with its latest time, newest first. */
export function latestPerName<R extends Pick<AccessRow, "runId" | "agentId" | "agent" | "at">>(rows: R[], currentRun: string): Access[] {
  const byName = new Map<string, R>();
  for (const r of rows) {
    const seen = byName.get(r.agent);
    if (!seen || r.at >= seen.at) byName.set(r.agent, r);
  }
  return [...byName.values()]
    .sort((a, b) => b.at - a.at || a.agent.localeCompare(b.agent))
    .map((r) => ({ agentId: r.runId === currentRun && r.agentId ? r.agentId : null, name: r.agent, time: localTime(new Date(r.at)) }));
}

const noteKey = (scope: NoteScope, role: string | null, path: string) => `${scope}\0${role ?? ""}\0${path}`;

/** The wire list. Access rows of files that are gone are ignored. */
export function buildNotes(files: NoteFile[], rows: AccessRow[], currentRun: string, pins: PinRow[] = []): Note[] {
  const pinned = new Set(pins.filter((p) => p.kind === "note").map((p) => noteKey(p.scope as NoteScope, p.role, p.path)));
  const byNote = new Map<string, AccessRow[]>();
  for (const r of rows) {
    const k = noteKey(r.scope, r.role, r.path);
    const list = byNote.get(k);
    if (list) list.push(r);
    else byNote.set(k, [r]);
  }
  return files.map((f) => {
    const mine = byNote.get(noteKey(f.scope, f.role, f.path)) ?? [];
    return {
      scope: f.scope,
      role: f.role,
      path: f.path,
      title: f.title,
      size: f.size,
      updatedAt: noteUpdatedAt(f.mtimeMs),
      writers: latestPerName(mine.filter((r) => r.kind === "write"), currentRun),
      readers: latestPerName(mine.filter((r) => r.kind === "read"), currentRun),
      pinned: pinned.has(noteKey(f.scope, f.role, f.path)),
    };
  });
}

// ---- versions ----------------------------------------------------------------

/** At most this many versions are kept of one note; the oldest are dropped. */
export const MAX_NOTE_VERSIONS = 50;

export interface NoteVersionRow {
  scope: NoteScope;
  role: string | null;
  path: string;
  at: number;
  /** The run that stored it; an agent id means something only within its run. */
  runId: string;
  agentId: string | null;
  agent: string;
  body: string;
}

/** The wire form of a stored version. `size` is the byte length, like `Note.size`. */
export function toVersion(r: NoteVersionRow, currentRun: string): NoteVersion {
  return { time: localTime(new Date(r.at)), agentId: r.runId === currentRun ? r.agentId : null, name: r.agent, size: Buffer.byteLength(r.body), body: r.body };
}

/**
 * Reads every note on disk and records a version, attributed to `OUTSIDE_WRITER` and timed by the
 * file's mtime, for each whose body differs from its latest stored version (or has none yet).
 * The store ignores a body equal to the latest, so a note the sidecar wrote itself is not recorded twice.
 * Returns how many versions were added.
 */
export function recordOutsideVersions(project: string, add: (row: Omit<NoteVersionRow, "runId">) => boolean): number {
  let added = 0;
  for (const f of scanNotes(project)) {
    let body: string;
    try {
      body = readFileSync(resolveNote(project, f.scope, f.role, f.path), "utf8");
    } catch {
      continue;
    }
    if (add({ scope: f.scope, role: f.role, path: f.path, at: Math.floor(f.mtimeMs), agentId: null, agent: OUTSIDE_WRITER, body })) added += 1;
  }
  return added;
}

// ---- role memory in the first message --------------------------------------

export interface RoleMemoryEntry {
  path: string;
  title: string;
  body: string;
}

export interface StartMemory {
  /** The text to add to the first message; "" when there is nothing to say. */
  text: string;
  /** Paths whose full text is in `text`: they count as read. */
  injected: string[];
}

/**
 * The block added to an agent's first message: its role's notes in full when they fit, else the
 * list; plus one line about the shared notes. `hasRead` and `hasSearch` say whether the role has
 * the tools the hints name.
 */
export function startMemory(roleTitle: string, entries: RoleMemoryEntry[], sharedCount: number, hasRead: boolean, hasSearch: boolean, limitChars: number = INJECT_LIMIT_CHARS): StartMemory {
  const parts: string[] = [];
  let injected: string[] = [];
  if (entries.length) {
    const total = entries.reduce((n, e) => n + e.body.length, 0);
    if (total <= limitChars) {
      injected = entries.map((e) => e.path);
      parts.push(
        `## ${roleTitle} memory\nNotes earlier ${roleTitle} agents left for this project:\n\n` + entries.map((e) => `### ${e.path}\n${e.body.trim()}`).join("\n\n"),
      );
    } else {
      const list = entries.map((e) => `- ${e.path}: ${e.title}`).join("\n");
      parts.push(`## ${roleTitle} memory\nThere are ${entries.length} role memory notes (too long to include):\n${list}${hasRead ? "\nRead one with memory_read, scope \"role\"." : ""}`);
    }
  }
  if (sharedCount > 0) {
    parts.push(`There ${sharedCount === 1 ? "is 1 shared note" : `are ${sharedCount} shared notes`} in this project.${hasSearch ? " Use memory_search to find what is relevant before you explore from scratch." : ""}`);
  }
  return { text: parts.join("\n\n"), injected };
}
