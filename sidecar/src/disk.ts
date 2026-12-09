// Disk space: the free space of the volume the worktrees live on, and the size of a worktree folder.
import { existsSync, statfsSync } from "node:fs";
import { dirname, join } from "node:path";

/** Below this much free space on the volume of the worktrees, new worktrees are held back and the app shows a warning. */
export const LOW_DISK_BYTES = 1024 * 1024 * 1024;

/** The size of a worktree folder is measured at most this often (and after its agent closed). */
export const SIZE_MEASURE_MS = 5 * 60_000;

/** The folder whose volume holds the worktrees: `.metal/worktrees` when it exists, else the nearest folder above it. */
export function worktreeVolume(project: string): string {
  let dir = join(project, ".metal", "worktrees");
  while (!existsSync(dir) && dirname(dir) !== dir) dir = dirname(dir);
  return dir;
}

/** Free bytes (available to this user) on the volume holding `path`. Null when it cannot be read. */
export function freeBytes(path: string): number | null {
  try {
    const s = statfsSync(path);
    return Number(s.bavail) * Number(s.bsize);
  } catch {
    return null;
  }
}

/** The size of a folder in bytes, from `du -sk`. Asynchronous and outside the git queue. Null when it cannot be measured. */
export async function folderBytes(path: string): Promise<number | null> {
  try {
    const proc = Bun.spawn(["du", "-sk", path], { stdout: "pipe", stderr: "ignore", stdin: "ignore" });
    const [out] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
    const kb = Number(out.trim().split(/\s+/)[0]);
    return Number.isFinite(kb) ? kb * 1024 : null;
  } catch {
    return null;
  }
}

/** "1.4 GB", "230 MB", "12 KB". */
export function sizeText(bytes: number): string {
  const gb = bytes / 1024 ** 3;
  if (gb >= 1) return `${gb.toFixed(1)} GB`;
  const mb = bytes / 1024 ** 2;
  if (mb >= 1) return `${Math.round(mb)} MB`;
  return `${Math.max(1, Math.round(bytes / 1024))} KB`;
}

/** The reason an agent that needs a new worktree waits (its `now` line) and the text of a refusal. */
export function lowDiskNote(freeBytes: number): string {
  return `waits: low disk space (${sizeText(freeBytes)} free). Remove worktrees in the Code screen to free space`;
}
