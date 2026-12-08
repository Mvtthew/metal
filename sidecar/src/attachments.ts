// Images attached to a message: checked by their first bytes, copied into <project>/.metal/attachments/<run>/ and read as base64 at delivery.
import { closeSync, copyFileSync, existsSync, mkdirSync, openSync, readFileSync, readSync, rmSync, statSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import type { Attachment } from "./protocol";

/** One image is at most this big. */
export const MAX_ATTACHMENT_BYTES = 5 * 1024 * 1024;
/** A message carries at most this many images. */
export const MAX_ATTACHMENTS = 10;

/** The media type of an image by its first bytes (PNG, JPEG, GIF, WebP); null for anything else. The extension is never trusted. */
export function sniffImage(b: Uint8Array): string | null {
  const is = (at: number, ...bytes: number[]) => bytes.every((v, i) => b[at + i] === v);
  if (b.length >= 8 && is(0, 0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a)) return "image/png";
  if (b.length >= 3 && is(0, 0xff, 0xd8, 0xff)) return "image/jpeg";
  if (b.length >= 6 && (is(0, 0x47, 0x49, 0x46, 0x38, 0x37, 0x61) || is(0, 0x47, 0x49, 0x46, 0x38, 0x39, 0x61))) return "image/gif";
  if (b.length >= 12 && is(0, 0x52, 0x49, 0x46, 0x46) && is(8, 0x57, 0x45, 0x42, 0x50)) return "image/webp";
  return null;
}

/** A file name that is safe to put after an id in a path. */
function safeName(name: string): string {
  const clean = name.replace(/[^\w.\- ]+/g, "_").replace(/^\.+/, "_");
  return clean.slice(-80) || "image";
}

/** The first bytes of a file. */
function head(path: string, n: number): Uint8Array {
  const fd = openSync(path, "r");
  try {
    const buf = Buffer.alloc(n);
    const read = readSync(fd, buf, 0, n, 0);
    return buf.subarray(0, read);
  } finally {
    closeSync(fd);
  }
}

/**
 * Checks every file (it exists, is a PNG, JPEG, GIF or WebP by its bytes, is at most 5 MB; at most 10 files) and only then copies
 * them into `<project>/.metal/attachments/<runId>/<id>-<name>`. Throws one error naming the first file that fails; nothing is
 * copied in that case. `newId` makes the id of each copy.
 */
export function prepareAttachments(paths: readonly string[], project: string, runId: string, newId: () => string): Attachment[] {
  if (paths.length === 0) return [];
  if (paths.length > MAX_ATTACHMENTS) throw new Error(`at most ${MAX_ATTACHMENTS} images can be attached to one message (got ${paths.length})`);
  const checked = paths.map((path) => {
    const name = basename(path);
    if (!existsSync(path)) throw new Error(`attachment ${name}: the file does not exist`);
    const st = statSync(path);
    if (!st.isFile()) throw new Error(`attachment ${name}: not a file`);
    if (st.size > MAX_ATTACHMENT_BYTES) throw new Error(`attachment ${name}: ${(st.size / 1024 / 1024).toFixed(1)} MB is more than the 5 MB limit`);
    const mediaType = sniffImage(head(path, 16));
    if (!mediaType) throw new Error(`attachment ${name}: not a PNG, JPEG, GIF or WebP image`);
    return { path, name, mediaType };
  });
  const dir = join(project, ".metal", "attachments", runId);
  mkdirSync(dir, { recursive: true });
  // The images belong to this machine and this run: the folder ignores itself, so a commit never picks them up.
  const ignore = join(project, ".metal", "attachments", ".gitignore");
  if (!existsSync(ignore)) writeFileSync(ignore, "*\n");
  const copies: string[] = [];
  try {
    return checked.map((c) => {
      const copy = join(dir, `${newId()}-${safeName(c.name)}`);
      copyFileSync(c.path, copy);
      copies.push(copy);
      return { path: copy, name: c.name, mediaType: c.mediaType };
    });
  } catch (e) {
    for (const c of copies) rmSync(c, { force: true });
    throw new Error(`attachments not copied: ${(e as Error).message}`);
  }
}

/** The content blocks of a message: the text (left out when empty) and one base64 image block per attachment that can still be read. */
export function messageContent(text: string, attachments: readonly Attachment[]): unknown[] {
  const blocks: unknown[] = [];
  if (text !== "") blocks.push({ type: "text", text });
  for (const a of attachments) {
    try {
      const data = readFileSync(a.path).toString("base64");
      blocks.push({ type: "image", source: { type: "base64", media_type: a.mediaType, data } });
    } catch {
      blocks.push({ type: "text", text: `[The image ${a.name} could not be read.]` });
    }
  }
  return blocks;
}
