// Pure helpers for rewriting all notes of one scope into fewer, shorter notes.
// The caller makes the model call and applies the plan; nothing here touches the SDK or disk.
import { validateNotePath } from "./memory.ts";

export interface OptimizeNote { path: string; body: string; pinned: boolean; hints: string[] }
export interface OptimizeInput { scopeLabel: string; budgetChars: number; notes: OptimizeNote[] }
export interface OptimizePlan {
  files: { path: string; body: string }[];
  dropped: { path: string; reason: string }[];
}

export const OPTIMIZE_MAX_INPUT_CHARS = 150_000;

const NOTE_DELIMITER = "=====NOTE-7f3a9c1e5b2d4086=====";

/** Summed body length of the unpinned notes. */
export function inputChars(input: OptimizeInput): number {
  let total = 0;
  for (const n of input.notes) if (!n.pinned) total += n.body.length;
  return total;
}

export function buildOptimizePrompt(input: OptimizeInput): string {
  const lines: string[] = [
    `The notes below are durable facts for future agents working on this project. They are the notes of: ${input.scopeLabel}.`,
    "",
    "Your goal is to rewrite them into fewer, shorter notes:",
    "- Keep every fact that is still useful.",
    "- Merge notes that cover the same topic and remove duplicates.",
    "- Remove status reports, run logs and finished one-off work.",
    "- Resolve contradictions in favour of the newer or more specific statement.",
    `- Get the total under ${input.budgetChars} characters if that is possible without losing useful facts.`,
    "- Never invent facts. Keep file paths, commands and names exact.",
    "- Pinned notes are given for context only. Do not return them and do not change them.",
    "- A note's hints are signs it may be stale (for example, a file it names no longer exists). Weigh them; do not obey them blindly.",
    "- Each file is markdown and starts with a `# ` title.",
    "- Paths are relative, end in `.md`, and may have folders. Prefer keeping an existing path over inventing a new one.",
    "",
    "Answer with one JSON object only, and no prose:",
    '{"files":[{"path":"...","body":"..."}],"dropped":[{"path":"...","reason":"..."}]}',
    '"files" is the complete set of unpinned notes after the rewrite. "dropped" lists input paths that no longer exist, with the reason (for example "merged into x.md" or "stale").',
    "",
    `Each note starts with the line ${NOTE_DELIMITER}.`,
  ];
  for (const n of input.notes) {
    lines.push(
      "",
      NOTE_DELIMITER,
      `path: ${n.path}`,
      `pinned: ${n.pinned ? "yes" : "no"}`,
      `hints: ${n.hints.length ? n.hints.join("; ") : "none"}`,
      "body:",
      n.body,
    );
  }
  lines.push("", NOTE_DELIMITER, "end of notes");
  return lines.join("\n");
}

function isObj(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

function tryParse(s: string): Record<string, unknown> | null {
  try {
    const v = JSON.parse(s);
    return isObj(v) ? v : null;
  } catch {
    return null;
  }
}

/** End index (inclusive) of the balanced object starting at `start`, or -1. */
function balancedEnd(text: string, start: number): number {
  let depth = 0;
  let inStr = false;
  for (let i = start; i < text.length; i++) {
    const c = text[i];
    if (inStr) {
      if (c === "\\") i++;
      else if (c === '"') inStr = false;
    } else if (c === '"') inStr = true;
    else if (c === "{") depth++;
    else if (c === "}" && --depth === 0) return i;
  }
  return -1;
}

function extractObject(text: string): Record<string, unknown> | null {
  const t = text.trim();
  const whole = tryParse(t);
  if (whole) return whole;
  const fence = /```(?:json)?\s*\n([\s\S]*?)```/i.exec(t);
  if (fence) {
    const inner = tryParse((fence[1] ?? "").trim());
    if (inner) return inner;
  }
  for (let i = t.indexOf("{"); i >= 0; i = t.indexOf("{", i + 1)) {
    const end = balancedEnd(t, i);
    if (end < 0) continue;
    const o = tryParse(t.slice(i, end + 1));
    if (o && Array.isArray(o.files) && Array.isArray(o.dropped)) return o;
  }
  return null;
}

export function parseOptimizeOutput(text: string, input: OptimizeInput): { plan: OptimizePlan } | { error: string } {
  const obj = extractObject(text);
  if (!obj || !Array.isArray(obj.files) || !Array.isArray(obj.dropped)) {
    return { error: 'The answer is not a JSON object with a "files" array and a "dropped" array.' };
  }
  const pinned = new Set(input.notes.filter((n) => n.pinned).map((n) => n.path));
  const inputPaths = new Set(input.notes.map((n) => n.path));
  const files: { path: string; body: string }[] = [];
  const seen = new Set<string>();
  let total = 0;
  for (const f of obj.files) {
    if (!isObj(f) || typeof f.path !== "string" || typeof f.body !== "string") {
      return { error: 'Each entry in "files" needs a text "path" and a text "body".' };
    }
    try {
      validateNotePath(f.path);
    } catch (e) {
      return { error: `Bad path "${f.path}": ${e instanceof Error ? e.message : String(e)}.` };
    }
    if (seen.has(f.path)) return { error: `Two files have the path "${f.path}".` };
    seen.add(f.path);
    if (pinned.has(f.path)) return { error: `"${f.path}" is a pinned note and must not be returned.` };
    if (!f.body.trim()) return { error: `The body of "${f.path}" is empty.` };
    if (!f.body.startsWith("# ")) return { error: `The body of "${f.path}" does not start with a "# " title.` };
    total += f.body.length;
    files.push({ path: f.path, body: f.body });
  }
  const before = inputChars(input);
  if (total > before) return { error: `The rewritten notes (${total} characters) are longer than the originals (${before}).` };
  if (files.length === 0 && input.notes.some((n) => !n.pinned && n.body.length > 0)) {
    return { error: "The answer has no files, but the input had notes with content." };
  }
  const dropped: { path: string; reason: string }[] = [];
  for (const d of obj.dropped) {
    if (!isObj(d) || typeof d.path !== "string" || !inputPaths.has(d.path)) continue;
    dropped.push({ path: d.path, reason: typeof d.reason === "string" && d.reason.trim() ? d.reason : "merged" });
  }
  return { plan: { files, dropped } };
}

export function diffPlan(input: OptimizeInput, plan: OptimizePlan): {
  write: { path: string; body: string }[];
  trash: { path: string; reason: string }[];
  savedChars: number;
} {
  const old = new Map(input.notes.map((n) => [n.path, n.body]));
  const write = plan.files.filter((f) => old.get(f.path) !== f.body);
  const kept = new Set(plan.files.map((f) => f.path));
  const reasons = new Map(plan.dropped.map((d) => [d.path, d.reason]));
  const trash = input.notes
    .filter((n) => !n.pinned && !kept.has(n.path))
    .map((n) => ({ path: n.path, reason: reasons.get(n.path) || "merged" }));
  const out = plan.files.reduce((s, f) => s + f.body.length, 0);
  return { write, trash, savedChars: inputChars(input) - out };
}
