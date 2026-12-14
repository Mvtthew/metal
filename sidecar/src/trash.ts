// Restorable trash for notes and artifacts: rows in the store, artifact files under `.metal/trash/artifacts/<id>`.
import { copyFileSync, existsSync, lstatSync, mkdirSync, readdirSync, renameSync, rmdirSync, rmSync, unlinkSync } from "node:fs";
import { dirname, isAbsolute, join, relative, resolve } from "node:path";
import { artifactsRoot, resolveArtifact } from "./artifacts";
import { readNote, resolveNote, scopeDir, writeNote } from "./memory";
import type { NoteScope } from "./protocol";
import type { Store, TrashRow } from "./store";

export type TrashMeta = { by: string; reason: string; cleanupId?: string | null; now?: number };

export function trashRoot(project: string): string {
  return join(project, ".metal", "trash");
}

function artifactTrashFile(project: string, id: string): string {
  return join(trashRoot(project), "artifacts", id);
}

function removeEmptyParents(start: string, root: string): void {
  const base = resolve(root);
  for (let dir = start; dir !== base; dir = dirname(dir)) {
    const rel = relative(base, dir);
    if (rel === "" || rel.startsWith("..") || isAbsolute(rel)) break;
    try {
      if (readdirSync(dir).length) break;
      rmdirSync(dir);
    } catch {
      break;
    }
  }
}

function moveFile(from: string, to: string): void {
  mkdirSync(dirname(to), { recursive: true });
  try {
    renameSync(from, to);
  } catch (e: any) {
    if (e?.code !== "EXDEV") throw e;
    copyFileSync(from, to);
    unlinkSync(from);
  }
}

export function trashNote(project: string, store: Store, scope: NoteScope, role: string | null, path: string, meta: TrashMeta): TrashRow {
  const body = readNote(project, scope, role, path);
  const file = resolveNote(project, scope, role, path);
  const row: TrashRow = {
    id: crypto.randomUUID(), kind: "note", scope, role: scope === "role" ? role : null, path, body, size: Buffer.byteLength(body),
    deletedAt: meta.now ?? Date.now(), by: meta.by, reason: meta.reason, cleanupId: meta.cleanupId ?? null, meta: null,
  };
  store.addTrash(row);
  unlinkSync(file);
  removeEmptyParents(dirname(file), scopeDir(project, scope, role));
  store.setPin({ kind: "note", scope, role: row.role, path }, false);
  return row;
}

export function trashArtifact(project: string, store: Store, name: string, meta: TrashMeta): TrashRow {
  const file = resolveArtifact(project, name);
  let st;
  try {
    st = lstatSync(file);
  } catch {
    throw new Error(`there is no artifact "${name}"`);
  }
  if (!st.isFile()) throw new Error(`there is no artifact "${name}"`);
  const info = store.allArtifacts().find((a) => a.name === name);
  const id = crypto.randomUUID();
  moveFile(file, artifactTrashFile(project, id));
  removeEmptyParents(dirname(file), artifactsRoot(project));
  const row: TrashRow = {
    id, kind: "artifact", scope: null, role: null, path: name, body: null, size: st.size, deletedAt: meta.now ?? Date.now(),
    by: meta.by, reason: meta.reason, cleanupId: meta.cleanupId ?? null,
    meta: JSON.stringify({ kind: info?.kind ?? "other", createdAt: info?.createdAt ?? Math.floor(st.birthtimeMs || st.mtimeMs) }),
  };
  store.addTrash(row);
  store.deleteArtifact(name);
  store.setPin({ kind: "artifact", scope: null, role: null, path: name }, false);
  return row;
}

export function restoreTrash(project: string, store: Store, id: string): TrashRow {
  const row = store.getTrash(id);
  if (!row) throw new Error("not in trash");
  if (row.kind === "note") {
    const scope = row.scope as NoteScope;
    if (existsSync(resolveNote(project, scope, row.role, row.path))) throw new Error(`${row.path} already exists`);
    writeNote(project, scope, row.role, row.path, row.body ?? "");
  } else {
    const target = resolveArtifact(project, row.path);
    if (existsSync(target)) throw new Error(`${row.path} already exists`);
    const from = artifactTrashFile(project, id);
    if (!existsSync(from)) throw new Error(`the file of "${row.path}" is gone from the trash`);
    moveFile(from, target);
    const m = row.meta ? JSON.parse(row.meta) : {};
    store.saveArtifact({ name: row.path, kind: m.kind ?? "other", createdAt: m.createdAt ?? Date.now() });
  }
  store.removeTrash(id);
  return row;
}

function drop(project: string, store: Store, row: TrashRow): void {
  if (row.kind === "artifact") rmSync(artifactTrashFile(project, row.id), { force: true });
  store.removeTrash(row.id);
}

export function purgeTrash(project: string, store: Store, before: number): number {
  const rows = store.trashBefore(before);
  for (const r of rows) drop(project, store, r);
  return rows.length;
}

export function emptyTrash(project: string, store: Store): number {
  const rows = store.allTrash();
  for (const r of rows) drop(project, store, r);
  return rows.length;
}
