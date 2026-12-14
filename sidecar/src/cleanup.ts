// Pure decisions for the "Clean up" action. No I/O: the caller gathers the data and applies the plan.

const DAY_MS = 86_400_000;

export interface CleanupNote {
  scope: "shared" | "role";
  role: string | null;
  path: string;
  body: string;
  pinned: boolean;
  lastAccessAt: number | null;
  runsSinceAccess: number;
}
export interface NoteRules {
  now: number;
  unreadRuns: number;
  unreadDays: number;
}
export const DEFAULT_NOTE_RULES = { unreadRuns: 20, unreadDays: 14 };

type NoteId = { scope: "shared" | "role"; role: string | null; path: string };

export interface NotePlan {
  trash: { scope: "shared" | "role"; role: string | null; path: string; reason: string }[];
  rewrite: { scope: "shared" | "role"; role: string | null; path: string; body: string }[];
}

export function noteKey(n: NoteId): string {
  return `${n.scope}\u0000${n.role ?? ""}\u0000${n.path}`;
}

export function isUnreadStale(n: CleanupNote, rules: NoteRules): boolean {
  if (n.pinned || n.lastAccessAt === null) return false;
  return rules.now - n.lastAccessAt > rules.unreadDays * DAY_MS && n.runsSinceAccess >= rules.unreadRuns;
}

function normBody(body: string): string {
  return body.replace(/\r\n?/g, "\n").trim();
}

function isFence(line: string): boolean {
  return /^\s*(```|~~~)/.test(line);
}

function dedupeLines(body: string): string {
  const lines = body.split(/\r?\n/);
  const seen = new Set<string>();
  const out: string[] = [];
  let fenced = false;
  let removed = false;
  for (const line of lines) {
    if (isFence(line)) {
      fenced = !fenced;
      out.push(line);
      continue;
    }
    if (!fenced) {
      const t = line.trim();
      if (t.length >= 20 && !t.startsWith("#") && !t.startsWith("|")) {
        if (seen.has(t)) {
          removed = true;
          continue;
        }
        seen.add(t);
      }
    }
    out.push(line);
  }
  if (!removed) return body;
  // Collapse runs of 3+ blank lines to 2 (outside fences).
  const res: string[] = [];
  let blanks = 0;
  fenced = false;
  for (const line of out) {
    if (isFence(line)) fenced = !fenced;
    if (!fenced && line.trim() === "") {
      blanks++;
      if (blanks > 2) continue;
    } else {
      blanks = 0;
    }
    res.push(line);
  }
  return res.join("\n");
}

export function planNoteCleanup(notes: CleanupNote[], rules: NoteRules): NotePlan {
  const plan: NotePlan = { trash: [], rewrite: [] };
  const done = new Set<string>();
  const trash = (n: CleanupNote, reason: string) => {
    plan.trash.push({ scope: n.scope, role: n.role, path: n.path, reason });
    done.add(noteKey(n));
  };

  // 1. Empty.
  for (const n of notes) {
    if (!n.pinned && n.body.trim() === "") trash(n, "empty");
  }

  // 2. Duplicates within the same scope and role.
  const groups = new Map<string, CleanupNote[]>();
  for (const n of notes) {
    const body = normBody(n.body);
    if (body === "") continue;
    const g = `${n.scope}\u0000${n.role ?? ""}\u0000${body}`;
    const list = groups.get(g);
    if (list) list.push(n);
    else groups.set(g, [n]);
  }
  for (const list of groups.values()) {
    if (list.length < 2) continue;
    const sorted = [...list].sort((a, b) => {
      if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
      const aa = a.lastAccessAt ?? -Infinity;
      const ba = b.lastAccessAt ?? -Infinity;
      if (aa !== ba) return ba > aa ? 1 : -1;
      if (a.path.length !== b.path.length) return a.path.length - b.path.length;
      return a.path < b.path ? -1 : a.path > b.path ? 1 : 0;
    });
    const keep = sorted[0] as CleanupNote;
    for (const n of sorted.slice(1)) {
      if (!n.pinned && !done.has(noteKey(n))) trash(n, `duplicate of ${keep.path}`);
    }
  }

  // 3. Unread and stale.
  for (const n of notes) {
    if (done.has(noteKey(n))) continue;
    if (isUnreadStale(n, rules)) trash(n, `not read for ${n.runsSinceAccess} runs`);
  }

  // 4. Repeated lines in survivors.
  for (const n of notes) {
    if (n.pinned || done.has(noteKey(n))) continue;
    const body = dedupeLines(n.body);
    if (body !== n.body) plan.rewrite.push({ scope: n.scope, role: n.role, path: n.path, body });
  }
  return plan;
}

export function missingPaths(body: string, exists: (path: string) => boolean): string[] {
  const found = new Set<string>();
  const missing: string[] = [];
  let fenced = false;
  for (const line of body.split(/\r?\n/)) {
    if (isFence(line)) {
      fenced = !fenced;
      continue;
    }
    if (fenced) continue;
    for (const m of line.matchAll(/(?<!`)`([^`\n]+)`(?!`)/g)) {
      const p = (m[1] ?? "").replace(/:\d+(?:-\d+)?$/, "");
      if (!p.includes("/") || /\s/.test(p) || p.includes("*")) continue;
      if (p.includes("://") || p.startsWith("/") || p.startsWith("~")) continue;
      if (!/\.[A-Za-z]{1,5}$/.test(p)) continue;
      if (found.has(p)) continue;
      found.add(p);
      if (!exists(p)) missing.push(p);
    }
  }
  return missing;
}

export interface CleanupArtifact {
  name: string;
  kind: "plan" | "report" | "diff" | "other";
  pinned: boolean;
  lastAccessAt: number | null;
  lastWriteRunId: string | null;
}
export interface ArtifactRules {
  now: number;
  unreadDays: number;
  activeRunIds: string[];
}
export const DEFAULT_ARTIFACT_RULES = { unreadDays: 14 };

export function isScratch(a: { name: string; kind: string }): boolean {
  return a.kind === "diff" || a.kind === "other" || a.name.startsWith("results/");
}

export function planArtifactCleanup(
  list: CleanupArtifact[],
  rules: ArtifactRules,
): { name: string; reason: string }[] {
  const out: { name: string; reason: string }[] = [];
  for (const a of list) {
    if (a.pinned) continue;
    if (isScratch(a) && a.lastWriteRunId !== null && !rules.activeRunIds.includes(a.lastWriteRunId)) {
      out.push({ name: a.name, reason: "scratch from a finished run" });
      continue;
    }
    if (a.lastAccessAt !== null && rules.now - a.lastAccessAt > rules.unreadDays * DAY_MS) {
      const d = Math.floor((rules.now - a.lastAccessAt) / DAY_MS);
      out.push({ name: a.name, reason: `not used for ${d} days` });
    }
  }
  return out;
}
