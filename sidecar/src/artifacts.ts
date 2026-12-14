// Artifacts: files that agents hand to each other by name, so long content is not pasted into
// messages. Plain files under <project>/.metal/artifacts (meant for git). This module is pure file
// work; who wrote and who read each one is kept in the store and joined in by `buildArtifacts`.
import { existsSync, lstatSync, mkdirSync, readdirSync, readFileSync, realpathSync, rmdirSync, statSync, unlinkSync, writeFileSync } from "node:fs";
import { dirname, isAbsolute, join, relative, resolve } from "node:path";
import { localTime, type Artifact, type ArtifactKind } from "./protocol";
import { latestPerName } from "./memory";
import type { PinRow } from "./store";

export const MAX_NAME_CHARS = 120;
/** The most an agent may put into one artifact, in UTF-8 bytes (1 MB). */
export const MAX_ARTIFACT_BYTES = 1_000_000;
/** The most `artifact_get` returns in one call, in characters. */
export const GET_LIMIT_CHARS = 20_000;
/** The most `artifact.read` returns to the app, in characters. */
export const READ_LIMIT_CHARS = 200_000;
export const MAX_LISTED_NAMES = 10;

const SEGMENT = /^[A-Za-z0-9._-]+$/;

export function artifactsRoot(project: string): string {
  return join(project, ".metal", "artifacts");
}

export function validateArtifactName(name: string): string {
  if (typeof name !== "string" || !name) throw new Error("the artifact name is empty");
  if (name.length > MAX_NAME_CHARS) throw new Error(`the artifact name is longer than ${MAX_NAME_CHARS} characters`);
  if (name.startsWith("/")) throw new Error("the artifact name must be relative to the artifacts folder, not absolute");
  for (const segment of name.split("/")) {
    if (segment === "") throw new Error("the artifact name has an empty part");
    if (segment === "." || segment === "..") throw new Error("the artifact name must not contain . or .. parts");
    if (segment.startsWith(".")) throw new Error("no part of the artifact name may start with a dot");
    if (!SEGMENT.test(segment)) throw new Error("the artifact name may only use letters, digits, dots, dashes and underscores, with / between folders");
  }
  return name;
}

function isInside(dir: string, file: string): boolean {
  const rel = relative(dir, file);
  return rel !== "" && !rel.startsWith("..") && !isAbsolute(rel);
}

/** The absolute file of an artifact, checked to stay inside the artifacts folder (also through symlinks that exist). */
export function resolveArtifact(project: string, name: string): string {
  validateArtifactName(name);
  const dir = resolve(artifactsRoot(project));
  const file = resolve(dir, name);
  if (!isInside(dir, file)) throw new Error("the artifact name leads outside the artifacts folder");
  let probe = file;
  while (probe !== dir && !existsSync(probe)) probe = dirname(probe);
  if (existsSync(probe) && existsSync(dir)) {
    const real = realpathSync(probe);
    const realDir = realpathSync(dir);
    if (real !== realDir && !isInside(realDir, real)) throw new Error("the artifact name leads outside the artifacts folder");
  }
  return file;
}

/** `.diff` and `.patch` are diffs; everything else is `other`. */
export function guessKind(name: string): ArtifactKind {
  return /\.(diff|patch)$/i.test(name) ? "diff" : "other";
}

export interface ArtifactFile {
  name: string;
  size: number;
  mtimeMs: number;
  /** The file's birth time, or its modification time where the file system has none. */
  createdMs: number;
}

function walk(dir: string, prefix: string, out: ArtifactFile[]) {
  let names: string[];
  try {
    names = readdirSync(dir).sort();
  } catch {
    return;
  }
  for (const entry of names) {
    if (entry.startsWith(".")) continue;
    const file = join(dir, entry);
    const name = prefix ? `${prefix}/${entry}` : entry;
    let st;
    try {
      st = lstatSync(file); // symlinks are skipped
    } catch {
      continue;
    }
    if (st.isDirectory()) {
      walk(file, name, out);
      continue;
    }
    if (!st.isFile()) continue;
    try {
      validateArtifactName(name); // a file that could not be asked for by name is not listed
    } catch {
      continue;
    }
    out.push({ name, size: st.size, mtimeMs: st.mtimeMs, createdMs: st.birthtimeMs > 0 ? st.birthtimeMs : st.mtimeMs });
  }
}

/** Every file under the artifacts folder. Empty when the folder does not exist. */
export function scanArtifacts(project: string): ArtifactFile[] {
  const out: ArtifactFile[] = [];
  walk(artifactsRoot(project), "", out);
  return out;
}

export function readArtifactText(project: string, name: string): string {
  const file = resolveArtifact(project, name);
  if (!existsSync(file) || !statSync(file).isFile()) {
    const names = scanArtifacts(project).map((f) => f.name);
    const shown = names.slice(0, MAX_LISTED_NAMES);
    const more = names.length > shown.length ? ` (and ${names.length - shown.length} more)` : "";
    throw new Error(`there is no artifact "${name}". ${shown.length ? `Existing artifacts: ${shown.join(", ")}${more}.` : "There are no artifacts yet."}`);
  }
  return readFileSync(file, "utf8");
}

export interface Written {
  size: number;
  mtimeMs: number;
  /** The file's creation time: its birth time when it existed before, else now. */
  createdMs: number;
}

/** Writes the whole file (an existing one is replaced). Refuses more than 1 MB. */
export function writeArtifact(project: string, name: string, content: string): Written {
  if (typeof content !== "string") throw new Error("the artifact content must be text");
  const bytes = Buffer.byteLength(content, "utf8");
  if (bytes > MAX_ARTIFACT_BYTES) throw new Error(`the artifact is ${bytes} bytes, more than the 1 MB limit (${MAX_ARTIFACT_BYTES} bytes). Split it into several artifacts`);
  const file = resolveArtifact(project, name);
  let created = Date.now();
  try {
    const st = statSync(file);
    if (!st.isFile()) throw new Error(`"${name}" is a folder, not a file`);
    created = st.birthtimeMs > 0 ? st.birthtimeMs : st.mtimeMs;
  } catch (e) {
    if ((e as NodeJS.ErrnoException).code !== "ENOENT") throw e;
  }
  mkdirSync(dirname(file), { recursive: true });
  resolveArtifact(project, name); // the folders now exist: a symlink made meanwhile must not lead out
  writeFileSync(file, content);
  const st = statSync(file);
  return { size: st.size, mtimeMs: st.mtimeMs, createdMs: Math.floor(created) };
}

/** Deletes the file of an artifact, then the folders it leaves empty inside the artifacts folder (never the folder itself). */
export function deleteArtifactFile(project: string, name: string): void {
  const file = resolveArtifact(project, name);
  let st;
  try {
    st = lstatSync(file);
  } catch {
    throw new Error(`there is no artifact "${name}"`);
  }
  if (!st.isFile()) throw new Error(`there is no artifact "${name}"`);
  unlinkSync(file);
  const root = resolve(artifactsRoot(project));
  for (let dir = dirname(file); dir !== root && isInside(root, dir); dir = dirname(dir)) {
    try {
      if (readdirSync(dir).length) break;
      rmdirSync(dir);
    } catch {
      break;
    }
  }
}

/** A page of `text` for `artifact_get`. When more remains, the last line says how much and which offset comes next. */
export function pageText(text: string, offset = 0, limit = GET_LIMIT_CHARS): string {
  if (!Number.isInteger(offset) || offset < 0) throw new Error("offset must be a whole number, 0 or more");
  if (!Number.isInteger(limit) || limit < 1) throw new Error("limit must be a whole number, 1 or more");
  const take = Math.min(limit, GET_LIMIT_CHARS);
  if (offset > 0 && offset >= text.length) throw new Error(`offset ${offset} is past the end: the artifact has ${text.length} characters`);
  const end = Math.min(text.length, offset + take);
  const page = text.slice(offset, end);
  if (end >= text.length) return page;
  return `${page}\n[${text.length - end} more characters remain. Call artifact_get again with offset ${end} to continue.]`;
}

/** The body for the app: at most 200 000 characters. */
export function clipForApp(text: string): { body: string; truncated: boolean } {
  return text.length > READ_LIMIT_CHARS ? { body: text.slice(0, READ_LIMIT_CHARS), truncated: true } : { body: text, truncated: false };
}

// ---- the index -------------------------------------------------------------

export interface ArtifactRow {
  name: string;
  kind: ArtifactKind;
  createdAt: number;
}

export interface ArtifactAccessRow {
  name: string;
  kind: "read" | "write";
  runId: string;
  agentId: string | null;
  agent: string;
  at: number;
}

/** The wire list, newest `updatedAt` first. Index rows without a file are ignored; files without a row get a guessed kind and no writers. */
export function buildArtifacts(files: ArtifactFile[], rows: ArtifactRow[], access: ArtifactAccessRow[], currentRun: string, pins: PinRow[] = []): Artifact[] {
  const pinned = new Set(pins.filter((p) => p.kind === "artifact").map((p) => p.path));
  const rowOf = new Map(rows.map((r) => [r.name, r]));
  const byName = new Map<string, ArtifactAccessRow[]>();
  for (const a of access) {
    const list = byName.get(a.name);
    if (list) list.push(a);
    else byName.set(a.name, [a]);
  }
  return files
    .map((f) => {
      const row = rowOf.get(f.name);
      const mine = byName.get(f.name) ?? [];
      return {
        mtimeMs: f.mtimeMs,
        artifact: {
          name: f.name,
          kind: row?.kind ?? guessKind(f.name),
          size: f.size,
          createdAt: localTime(new Date(row?.createdAt ?? f.createdMs)),
          updatedAt: localTime(new Date(f.mtimeMs)),
          writers: latestPerName(mine.filter((r) => r.kind === "write"), currentRun),
          readers: latestPerName(mine.filter((r) => r.kind === "read"), currentRun),
          pinned: pinned.has(f.name),
        } satisfies Artifact,
      };
    })
    .sort((a, b) => b.mtimeMs - a.mtimeMs || a.artifact.name.localeCompare(b.artifact.name))
    .map((x) => x.artifact);
}

/** One line per artifact for `artifact_list`. */
export function formatArtifacts(list: Artifact[]): string {
  if (!list.length) return "No artifacts yet.";
  return list.map((a) => `${a.name} | ${a.kind} | by ${a.writers[0]?.name ?? "someone outside Metal"} | ${a.size} bytes | updated ${a.updatedAt}`).join("\n");
}
