// Screenshots: images an agent submits for the user to approve or reject. Files live under
// <project>/.metal/screenshots/<runId>/<id>.<ext> (and <id>.ref.<ext> for the reference); the rows are in the store.
import { closeSync, copyFileSync, existsSync, mkdirSync, openSync, readFileSync, readSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { sniffImage } from "./attachments";
import { localTime, type Screenshot, type ScreenshotKind, type ScreenshotSource, type ScreenshotStatus } from "./protocol";

/** One screenshot is at most this big (10 MB). */
export const MAX_SCREENSHOT_BYTES = 10 * 1024 * 1024;
export const MAX_SCREEN_CHARS = 120;

const SEGMENT = /^[A-Za-z0-9._-]+$/;
const EXT: Record<string, string> = { "image/png": "png", "image/jpeg": "jpg", "image/webp": "webp" };

export interface ScreenshotRow {
  id: string;
  runId: string;
  agentId: string;
  agent: string;
  screen: string;
  title: string;
  note: string;
  /** File name relative to the run folder. */
  file: string;
  refFile: string | null;
  width: number;
  height: number;
  source: ScreenshotSource;
  status: ScreenshotStatus;
  verdictNote: string;
  createdAt: number;
  decidedAt: number | null;
  kind: ScreenshotKind;
  /** Mockups: the HTML file name in the designs run folder. */
  htmlFile: string | null;
  taskIds: number[];
}

export interface ScreenshotRegionRow {
  screenshotId: string;
  x: number;
  y: number;
  w: number;
  h: number;
  text: string;
}

export function screenshotsRoot(project: string): string {
  return join(project, ".metal", "screenshots");
}

export function screenshotRunDir(project: string, runId: string): string {
  return join(screenshotsRoot(project), runId);
}

export function designsRoot(project: string): string {
  return join(project, ".metal", "designs");
}

export function designRunDir(project: string, runId: string): string {
  return join(designsRoot(project), runId);
}

/** Makes the run folder for mockups, with the .gitignore in the root. */
export function ensureDesignRunDir(project: string, runId: string): string {
  const dir = designRunDir(project, runId);
  mkdirSync(dir, { recursive: true });
  const ignore = join(designsRoot(project), ".gitignore");
  if (!existsSync(ignore)) writeFileSync(ignore, "*\n");
  return dir;
}

export function validateScreen(key: string): string {
  if (typeof key !== "string" || !key) throw new Error("the screen key is empty");
  if (key.length > MAX_SCREEN_CHARS) throw new Error(`the screen key is longer than ${MAX_SCREEN_CHARS} characters`);
  for (const segment of key.split("/")) {
    if (segment === "") throw new Error("the screen key has an empty part (no leading, trailing or double /)");
    if (segment === "." || segment === "..") throw new Error("the screen key must not contain . or .. parts");
    if (segment.startsWith(".")) throw new Error("no part of the screen key may start with a dot");
    if (!SEGMENT.test(segment)) throw new Error("the screen key may only use letters, digits, dots, dashes and underscores, with / between parts");
  }
  return key;
}

function head(path: string, n: number): Buffer {
  const fd = openSync(path, "r");
  try {
    const buf = Buffer.alloc(n);
    const read = readSync(fd, buf, 0, n, 0);
    return buf.subarray(0, read);
  } finally {
    closeSync(fd);
  }
}

/** Checks the source and copies it into the run folder as `<id><suffix>.<ext>`. Returns the file name relative to the run folder. */
export function storeImage(project: string, runId: string, id: string, sourcePath: string, suffix = ""): string {
  if (!existsSync(sourcePath)) throw new Error(`the file ${sourcePath} does not exist`);
  const st = statSync(sourcePath);
  if (!st.isFile()) throw new Error(`${sourcePath} is not a regular file`);
  if (st.size > MAX_SCREENSHOT_BYTES) throw new Error(`${sourcePath} is ${(st.size / 1024 / 1024).toFixed(1)} MB, more than the 10 MB limit`);
  const type = sniffImage(head(sourcePath, 16));
  const ext = type ? EXT[type] : undefined;
  if (!ext) throw new Error(`${sourcePath} is not a PNG, JPEG or WebP image`);
  const dir = screenshotRunDir(project, runId);
  mkdirSync(dir, { recursive: true });
  const ignore = join(screenshotsRoot(project), ".gitignore");
  if (!existsSync(ignore)) writeFileSync(ignore, "*\n");
  const file = `${id}${suffix}.${ext}`;
  copyFileSync(sourcePath, join(dir, file));
  return file;
}

export function removeImage(project: string, runId: string, file: string): void {
  rmSync(join(screenshotRunDir(project, runId), file), { force: true });
}

/** Width and height from the PNG header or a JPEG start-of-frame marker; 0 and 0 when unknown (also WebP). */
export function imageSize(path: string): { width: number; height: number } {
  const none = { width: 0, height: 0 };
  try {
    const b = readFileSync(path);
    if (b.length >= 24 && b[0] === 0x89 && b[1] === 0x50) return { width: b.readUInt32BE(16), height: b.readUInt32BE(20) };
    if (b.length > 4 && b[0] === 0xff && b[1] === 0xd8) {
      let i = 2;
      while (i + 9 < b.length) {
        if (b[i] !== 0xff) {
          i++;
          continue;
        }
        const m = b[i + 1]!;
        if (m === 0xff) {
          i++;
          continue;
        }
        if (m >= 0xc0 && m <= 0xcf && m !== 0xc4 && m !== 0xc8 && m !== 0xcc) return { height: b.readUInt16BE(i + 5), width: b.readUInt16BE(i + 7) };
        if (m === 0xd8 || (m >= 0xd0 && m <= 0xd7) || m === 0x01) {
          i += 2;
          continue;
        }
        i += 2 + b.readUInt16BE(i + 2);
      }
    }
  } catch {
    // unknown size
  }
  return none;
}

/** The wire list, newest first. */
export function buildScreenshots(project: string, rows: ScreenshotRow[], regions: ScreenshotRegionRow[], waitingIds: ReadonlySet<string>): Screenshot[] {
  const byId = new Map<string, ScreenshotRegionRow[]>();
  for (const g of regions) {
    const list = byId.get(g.screenshotId);
    if (list) list.push(g);
    else byId.set(g.screenshotId, [g]);
  }
  return [...rows]
    .sort((a, b) => b.createdAt - a.createdAt)
    .map((r) => {
      const mockup = r.kind === "mockup";
      const dir = mockup ? designRunDir(project, r.runId) : screenshotRunDir(project, r.runId);
      const s: Screenshot = {
        id: r.id,
        runId: r.runId,
        agentId: r.agentId,
        agent: r.agent,
        screen: r.screen,
        title: r.title,
        note: r.note,
        path: join(dir, r.file),
        width: r.width,
        height: r.height,
        source: r.source,
        status: r.status,
        verdictNote: r.verdictNote,
        regions: (byId.get(r.id) ?? []).map(({ x, y, w, h, text }) => ({ x, y, w, h, text })),
        waiting: waitingIds.has(r.id),
        createdAt: localTime(new Date(r.createdAt)),
        kind: r.kind,
        taskIds: r.taskIds,
      };
      if (mockup && r.htmlFile) s.htmlPath = join(dir, r.htmlFile);
      if (r.refFile) s.referencePath = join(dir, r.refFile);
      if (r.decidedAt !== null) s.decidedAt = localTime(new Date(r.decidedAt));
      return s;
    });
}

const pct = (v: number) => `${Math.round(v * 100)}`;

export function formatRegions(regions: readonly { x: number; y: number; w: number; h: number; text: string }[]): string[] {
  return regions.map((g) => `  area ${pct(g.x)},${pct(g.y)},${pct(g.w)},${pct(g.h)} (x,y,w,h in % of the image): ${g.text}`);
}

/** Plain text for the agent: one line per screenshot, with the verdict and marked areas when rejected. */
export function formatScreenshots(list: Screenshot[]): string {
  if (!list.length) return "No screenshots submitted yet.";
  const lines: string[] = [];
  for (const s of list) {
    lines.push(`${s.id} | ${s.screen} | ${s.title} | ${s.status}`);
    if (s.status === "rejected") {
      if (s.verdictNote) lines.push(`  note: ${s.verdictNote}`);
      lines.push(...formatRegions(s.regions));
    }
  }
  return lines.join("\n");
}
