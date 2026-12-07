// Workflows: files that name steps (agent steps and approval gates) and which steps need which.
// This file is pure: parsing and validation of a file, the decisions of the engine, and the texts
// built from a run. The orchestrator (workflow-runs.ts) does the side effects.
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { noteUpdatedAt } from "./memory";
import { displayPath, flowList, scalar } from "./roles";
import type { AgentStatus, Workflow, WorkflowEdit, WorkflowEditStep, WorkflowItem, WorkflowReview, WorkflowRun, WorkflowRunStep, WorkflowSource, WorkflowStepDef, WorkflowStepStatus } from "./protocol";

export const MAX_STEPS = 50;
export const MAX_CHANGES = 100;
/** Length of a step's result in the protocol copy of a run. */
export const WIRE_RESULT_CHARS = 2000;
/** Length of a result in the message of a later step and in the output of workflow_run. */
export const MESSAGE_RESULT_CHARS = 8000;
/** Most items a source step may report, and the longest item. */
export const MAX_ITEMS = 20;
export const MAX_ITEM_CHARS = 500;

const NAME = /^[A-Za-z0-9_-]+$/;
const TOP_KEYS = ["description", "steps"];
const STEP_KEYS = ["id", "title", "role", "prompt", "needs", "gate", "in_worktree_of", "for_each", "workflow"];
/** Most levels of child runs below a top-level run; a child that would be deeper is refused when it would start. */
export const MAX_RUN_DEPTH = 3;

// ---- parsing and validation -------------------------------------------------

export type ParsedWorkflow = { ok: true; description: string; steps: WorkflowStepDef[] } | { ok: false; error: string };

const isMap = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

/** Turns the text of a workflow file into steps, or one line saying where the first problem is. `roles` are the names of the loaded roles. */
export function parseWorkflow(text: string, roles: ReadonlySet<string>): ParsedWorkflow {
  const fail = (error: string): ParsedWorkflow => ({ ok: false, error });
  let raw: unknown;
  try {
    raw = Bun.YAML.parse(text);
  } catch (e) {
    return fail(`not valid YAML: ${(e as Error).message.split("\n")[0]!.replace(/^YAML Parse error:\s*/, "")}`);
  }
  if (!isMap(raw)) return fail("the file must be a YAML mapping with a description and a steps list");
  for (const key of Object.keys(raw)) if (!TOP_KEYS.includes(key)) return fail(`unknown key "${key}" (allowed: ${TOP_KEYS.join(", ")})`);
  if (raw.description !== undefined && raw.description !== null && typeof raw.description !== "string") return fail("description: must be text");
  const description = ((raw.description as string | null | undefined) ?? "").trim();
  if (!Array.isArray(raw.steps)) return fail("steps: must be a list of steps");
  if (raw.steps.length < 1 || raw.steps.length > MAX_STEPS) return fail(`steps: needs 1 to ${MAX_STEPS} steps, found ${raw.steps.length}`);

  // First pass: the shape of each step.
  const steps: WorkflowStepDef[] = [];
  for (const [i, item] of raw.steps.entries()) {
    const at = `steps[${i}]`;
    if (!isMap(item)) return fail(`${at}: must be a mapping with an id and a role, a workflow or a gate`);
    for (const key of Object.keys(item)) if (!STEP_KEYS.includes(key)) return fail(`${at}: unknown key "${key}" (allowed: ${STEP_KEYS.join(", ")})`);
    const id = typeof item.id === "number" ? String(item.id) : typeof item.id === "string" ? item.id : ""; // checkSteps says what is wrong with the id
    if (item.title !== undefined && item.title !== null && typeof item.title !== "string") return fail(`${at}.title: must be text`);
    const title = typeof item.title === "string" && item.title.trim() ? item.title.trim() : id;
    if (item.prompt !== undefined && item.prompt !== null && typeof item.prompt !== "string") return fail(`${at}.prompt: must be text`);
    const prompt = typeof item.prompt === "string" ? item.prompt.trim() : "";
    let needs: string[] = [];
    if (item.needs !== undefined && item.needs !== null) {
      if (!Array.isArray(item.needs) || item.needs.some((n) => typeof n !== "string" && typeof n !== "number")) return fail(`${at}.needs: must be a list of step ids`);
      needs = [...new Set(item.needs.map(String))];
    }
    if (item.in_worktree_of !== undefined && item.in_worktree_of !== null && typeof item.in_worktree_of !== "string") return fail(`${at}.in_worktree_of: must be a step id`);
    const worktreeOf = typeof item.in_worktree_of === "string" ? item.in_worktree_of : null;
    if (item.for_each !== undefined && item.for_each !== null && typeof item.for_each !== "string" && typeof item.for_each !== "number") return fail(`${at}.for_each: must be a step id`);
    const each = item.for_each === undefined || item.for_each === null ? null : String(item.for_each);
    if (item.workflow !== undefined && item.workflow !== null && typeof item.workflow !== "string") return fail(`${at}.workflow: must be a workflow name`);
    const child = typeof item.workflow === "string" ? item.workflow.trim() : null;
    if (item.gate !== undefined && item.gate !== null) {
      if (each !== null) return fail(`${at}.for_each: a gate cannot run once per item`);
      if (item.gate !== "approval") return fail(`${at}.gate: only "approval" is known`);
      if (item.role !== undefined && item.role !== null) return fail(`${at}.role: a gate has no role`);
      if (child !== null) return fail(`${at}.workflow: a gate runs no workflow`);
      if (worktreeOf !== null) return fail(`${at}.in_worktree_of: a gate has no agent`);
      steps.push({ id, title, kind: "gate", role: null, prompt, needs, inWorktreeOf: null, forEach: null, workflow: null });
    } else if (child !== null) {
      if (item.role !== undefined && item.role !== null) return fail(`${at}.role: a step has either a role or a workflow`);
      steps.push({ id, title, kind: "workflow", role: null, prompt, needs, inWorktreeOf: worktreeOf, forEach: each, workflow: child });
    } else {
      const role = typeof item.role === "string" && item.role.trim() ? item.role.trim() : null;
      steps.push({ id, title, kind: "agent", role, prompt, needs, inWorktreeOf: worktreeOf, forEach: each, workflow: null });
    }
  }
  const bad = checkSteps(steps, roles, false);
  if (bad) return fail(bad);
  return { ok: true, description, steps: withForEachNeeds(steps) };
}

/** Each for_each step also needs the step it repeats over. */
export function withForEachNeeds<T extends Pick<WorkflowStepDef, "needs" | "forEach">>(steps: readonly T[]): T[] {
  return steps.map((s) => (s.forEach && !s.needs.includes(s.forEach) ? { ...s, needs: [s.forEach, ...s.needs] } : s));
}

/**
 * The checks every step list passes, in a workflow file and in an edited run: ids, roles, prompts,
 * gates, needs, for_each, in_worktree_of, cycles. Returns one line, or null when the list is fine.
 * Pure: it changes nothing. `byTitle` names steps by their title (an edit) instead of `steps[i]` (a file).
 */
export function checkSteps(steps: readonly WorkflowStepDef[], roles: ReadonlySet<string>, byTitle: boolean): string | null {
  if (byTitle && steps.length > MAX_STEPS) return `A run has at most ${MAX_STEPS} steps.`;
  const titleOf = new Map(steps.map((s) => [s.id, s.title]));
  const ref = (id: string) => (byTitle ? (titleOf.get(id) ?? `"${id}"`) : `"${id}"`);
  const bad = (i: number, field: string, text: string) => (byTitle ? `${steps[i]!.title}: ${text}` : `steps[${i}].${field}: ${text}`);
  const seen = new Set<string>();
  for (const [i, s] of steps.entries()) {
    if (!NAME.test(s.id)) return bad(i, "id", "needs letters, digits, - and _ only");
    if (seen.has(s.id)) return bad(i, "id", `"${s.id}" is used twice`);
    seen.add(s.id);
    if (s.kind === "gate") {
      if (s.role !== null) return bad(i, "role", "a gate has no role");
      if (s.workflow) return bad(i, "workflow", "a gate runs no workflow");
      if (s.inWorktreeOf !== null) return bad(i, "in_worktree_of", "a gate has no agent");
      if (s.forEach) return bad(i, "for_each", "a gate cannot run once per item");
    } else if (s.kind === "workflow") {
      if (s.role !== null) return bad(i, "role", "a step has either a role or a workflow");
      if (!s.workflow) return bad(i, "workflow", "a workflow step needs the name of a workflow");
      if (!NAME.test(s.workflow)) return bad(i, "workflow", `"${s.workflow}" is not a workflow name`);
      if (s.inWorktreeOf !== null) return bad(i, "in_worktree_of", "a workflow step has no agent of its own");
    } else {
      if (s.workflow) return bad(i, "workflow", "a step has either a role or a workflow");
      if (!s.role) return bad(i, "role", "an agent step needs a role (or gate: approval, or workflow)");
      if (!roles.has(s.role)) return bad(i, "role", `there is no role "${s.role}"`);
      if (!s.prompt.trim()) return bad(i, "prompt", "an agent step needs a prompt");
    }
  }

  // References between steps.
  const byId = new Map(steps.map((s) => [s.id, s]));
  for (const [i, s] of steps.entries()) {
    const source = s.forEach ?? null;
    if (source === null) continue;
    if (source === s.id) return bad(i, "for_each", `"${s.id}" cannot name itself`);
    const named = byId.get(source);
    if (!named) return bad(i, "for_each", `no step named "${source}"`);
    if (named.kind === "workflow") return bad(i, "for_each", `${ref(source)} is a workflow step, which reports no items`);
    if (named.kind !== "agent") return bad(i, "for_each", `${ref(source)} is a gate, not an agent step`);
    if (named.forEach) return bad(i, "for_each", `${ref(source)} has for_each itself, so it reports no items`);
    if (s.inWorktreeOf !== null) return bad(i, "for_each", "a for_each step cannot use in_worktree_of");
  }
  const needsOf = withForEachNeeds(steps);
  for (const [i, s] of needsOf.entries()) {
    for (const n of s.needs) {
      if (n === s.id) return bad(i, "needs", `${ref(n)} cannot need itself`);
      if (!byId.has(n)) return bad(i, "needs", `no step named "${n}"`);
    }
  }
  const cycle = findCycle(needsOf);
  if (cycle) return byTitle ? `Steps need each other in a circle: ${cycle.map(ref).join(" -> ")}` : `steps: ${cycle.join(" -> ")} need each other in a circle`;
  for (const [i, s] of steps.entries()) {
    const target = s.inWorktreeOf;
    if (target === null) continue;
    const step = byId.get(target);
    if (!step) return bad(i, "in_worktree_of", `no step named "${target}"`);
    if (step.kind === "workflow") return bad(i, "in_worktree_of", `${ref(target)} is a workflow step, which has no agent of its own`);
    if (step.kind !== "agent") return bad(i, "in_worktree_of", `${ref(target)} is a gate, not an agent step`);
    if (step.forEach) return bad(i, "in_worktree_of", `${ref(target)} is a for_each step, which has one agent per item`);
    if (!ancestors(needsOf, s.id).has(target)) return bad(i, "in_worktree_of", `${byTitle ? "it" : ref(s.id)} does not depend on ${ref(target)} (add it to needs)`);
  }
  return null;
}


/** The ids on a loop of `needs`, with the first one repeated at the end; null when there is none. */
export function findCycle(steps: readonly Pick<WorkflowStepDef, "id" | "needs">[]): string[] | null {
  const byId = new Map(steps.map((s) => [s.id, s]));
  const state = new Map<string, "open" | "done">();
  const path: string[] = [];
  const visit = (id: string): string[] | null => {
    if (state.get(id) === "done") return null;
    if (state.get(id) === "open") return [...path.slice(path.indexOf(id)), id];
    state.set(id, "open");
    path.push(id);
    for (const n of byId.get(id)?.needs ?? []) {
      const c = visit(n);
      if (c) return c;
    }
    path.pop();
    state.set(id, "done");
    return null;
  };
  for (const s of steps) {
    const c = visit(s.id);
    if (c) return c;
  }
  return null;
}

/** Every step the step needs, directly or through other steps. */
export function ancestors(steps: readonly Pick<WorkflowStepDef, "id" | "needs">[], id: string): Set<string> {
  const byId = new Map(steps.map((s) => [s.id, s]));
  const out = new Set<string>();
  const stack = [...(byId.get(id)?.needs ?? [])];
  while (stack.length) {
    const n = stack.pop()!;
    if (out.has(n)) continue;
    out.add(n);
    stack.push(...(byId.get(n)?.needs ?? []));
  }
  return out;
}

// ---- editing the steps of a run ------------------------------------------------

/** A step id made from a title: lowercase, other characters as "-", at most 30 characters, "step" when nothing is left; "-2", "-3"... when taken. */
export function slugId(title: string, taken: ReadonlySet<string>): string {
  const base = title.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+/, "").slice(0, 30).replace(/-+$/, "") || "step";
  if (!taken.has(base)) return base;
  for (let n = 2; ; n++) if (!taken.has(`${base}-${n}`)) return `${base}-${n}`;
}

export type EditResult = { ok: true; steps: WorkflowRunStep[]; stepId: string; change: string } | { ok: false; error: string };

const trimmedOrNull = (s: string | null | undefined): string | null => s?.trim() || null;

/** What an edit says about a step that is not pending; running and gate steps get "has already started". */
const NOT_PENDING: Partial<Record<WorkflowRunStep["status"], string>> = {
  skipped: "was skipped",
  failed: "has failed",
  stopped: "was stopped",
  done: "is already done",
};

/**
 * Applies the user's edit to the steps of a run. Pure: the list passed in is not changed; steps the edit does not touch
 * come back as the same objects. `reported` are the ids of the steps whose agents have reported items.
 */
export function applyEdit(
  steps: readonly WorkflowRunStep[],
  edit: WorkflowEdit,
  ctx: {
    roles: ReadonlySet<string>;
    reported: ReadonlySet<string>;
    /** The names of the valid workflows of the library, and the name of this run's own workflow: a `workflow` step must name another one of them. Not checked when absent. */
    workflows?: ReadonlySet<string>;
    own?: string;
  },
): EditResult {
  const fail = (error: string): EditResult => ({ ok: false, error });
  const pending = (id: string): WorkflowRunStep | string => {
    const s = steps.find((x) => x.id === id);
    if (!s) return `This run has no step "${id}".`;
    return s.status === "pending" ? s : `${s.title} ${NOT_PENDING[s.status] ?? "has already started"}.`;
  };
  const taken = new Set(steps.map((s) => s.id));
  /** The def a form describes, or one line saying what is missing. */
  const fromForm = (e: WorkflowEditStep, id: string): WorkflowStepDef | string => {
    const title = e.title.trim();
    if (!title) return "A step needs a title.";
    return {
      id,
      title,
      kind: e.kind,
      role: trimmedOrNull(e.role),
      prompt: e.prompt.trim(),
      needs: [...new Set(e.needs)],
      inWorktreeOf: trimmedOrNull(e.inWorktreeOf),
      forEach: trimmedOrNull(e.forEach),
      workflow: trimmedOrNull(e.workflow),
    };
  };
  /** The checks of a workflow file, then the one rule that only a run has. `changed` is the step the edit made or changed. */
  const finish = (next: WorkflowRunStep[], stepId: string, change: string, changed?: WorkflowRunStep): EditResult => {
    const bad = checkSteps(next, ctx.roles, true);
    if (bad) return fail(bad);
    if (changed?.kind === "workflow" && ctx.workflows) {
      if (changed.workflow === ctx.own) return fail(`${changed.title}: ${changed.workflow} is this run's own workflow.`);
      if (!ctx.workflows.has(changed.workflow!)) return fail(`${changed.title}: there is no valid workflow named "${changed.workflow}".`);
    }
    const source = changed?.forEach ? next.find((s) => s.id === changed.forEach) : undefined;
    if (changed && source && source.status !== "pending" && !ctx.reported.has(source.id)) {
      const why: Partial<Record<WorkflowRunStep["status"], string>> = {
        skipped: `${source.title} was skipped, so it reports no items.`,
        failed: `${source.title} failed without reporting items.`,
        stopped: `${source.title} was stopped without reporting items.`,
      };
      return fail(why[source.status] ?? `${source.title} has already started without being asked for items.`);
    }
    return { ok: true, steps: next, stepId, change };
  };
  const blank = (def: WorkflowStepDef): WorkflowRunStep => ({ ...withForEachNeeds([def])[0]!, status: "pending", items: null, agentIds: [], childRunIds: [], startedAt: null, endedAt: null, result: null, note: null, paused: false });

  switch (edit.op) {
    case "add": {
      const given = trimmedOrNull(edit.step.id);
      if (given !== null && taken.has(given)) return fail(`The id "${given}" is already used by another step.`);
      const def = fromForm(edit.step, given ?? slugId(edit.step.title, taken));
      if (typeof def === "string") return fail(def);
      const added = blank(def);
      return finish([...steps, added], added.id, `You added step ${added.title}`, added);
    }
    case "update": {
      const old = pending(edit.stepId);
      if (typeof old === "string") return fail(old);
      if (edit.step.kind !== old.kind) return fail(`${old.title} is ${old.kind === "gate" ? "an approval gate" : old.kind === "workflow" ? "a workflow step" : "an agent step"}; its kind cannot change.`);
      const def = fromForm(edit.step, old.id);
      if (typeof def === "string") return fail(def);
      const changed: WorkflowRunStep = { ...old, ...withForEachNeeds([def])[0]! };
      return finish(steps.map((s) => (s === old ? changed : s)), old.id, `You changed step ${changed.title}`, changed);
    }
    case "gate_before": {
      const target = pending(edit.stepId);
      if (typeof target === "string") return fail(target);
      const title = `Approve before ${target.title}`;
      const gate = blank({ id: slugId(title, taken), title, kind: "gate", role: null, prompt: "", needs: [...target.needs], inWorktreeOf: null, forEach: null, workflow: null });
      const held: WorkflowRunStep = { ...target, needs: target.forEach ? [target.forEach, gate.id] : [gate.id] };
      const next = steps.flatMap((s) => (s === target ? [gate, held] : [s]));
      return finish(next, gate.id, `You added an approval gate before ${target.title}`);
    }
    case "remove": {
      const gone = pending(edit.stepId);
      if (typeof gone === "string") return fail(gone);
      const repeating = steps.find((s) => s.forEach === gone.id);
      if (repeating) return fail(`${repeating.title} repeats over it`);
      const using = steps.find((s) => s.inWorktreeOf === gone.id);
      if (using) return fail(`${using.title} works in its worktree`);
      const next = steps
        .filter((s) => s !== gone)
        .map((s) => (s.needs.includes(gone.id) ? { ...s, needs: [...new Set(s.needs.flatMap((n) => (n === gone.id ? gone.needs : [n])))] } : s));
      return finish(next, gone.id, `You removed step ${gone.title}`);
    }
  }
}

// ---- agent-written files and their review -----------------------------------

/** The names agents give to the workflows they write. A hand-made file may use more (see `NAME`). */
export const AGENT_WORKFLOW_NAME = /^[a-z0-9][a-z0-9-]{0,39}$/;

/** One line saying what is wrong with a name for a new workflow, or null when it is fine. */
export function checkWorkflowName(name: string): string | null {
  return AGENT_WORKFLOW_NAME.test(name) ? null : `"${name}" is not a good workflow name: use 1 to 40 lowercase letters, digits and - , starting with a letter or digit.`;
}

/** The names workflow_read accepts: any name a file in the library can have. */
export const isReadableName = (name: string): boolean => NAME.test(name);

/** What is kept in state.db for a workflow an agent wrote and the user has not accepted. */
export interface ReviewRow {
  name: string;
  /** Hash of the text the agent wrote. */
  hash: string;
  by: string;
  agentId: string;
  time: string;
  isNew: boolean;
  /** The text before the agent's first write that is still in review; null for a file the agent made. */
  previous: string | null;
}

export const textHash = (text: string): string => createHash("sha256").update(text).digest("hex");

/** The review a workflow shows: set while the file's text is the one the agent wrote. `text` is the project file, null when there is none. */
export function reviewOf(row: ReviewRow | undefined, text: string | null): WorkflowReview | null {
  if (!row || text === null || textHash(text) !== row.hash) return null;
  return { by: row.by, agentId: row.agentId, time: row.time, isNew: row.isNew };
}

/** Names whose row no longer matches the file: it was changed by hand or removed, so it is the user's now. */
export function staleReviews(rows: readonly ReviewRow[], textOf: (name: string) => string | null): string[] {
  return rows.filter((r) => reviewOf(r, textOf(r.name)) === null).map((r) => r.name);
}

/**
 * The row for an agent's write. While the workflow is already in review the oldest `previous` (the
 * last text the user accepted) and the first write's `isNew` stay; `current` is the file before this write.
 */
export function nextReview(existing: ReviewRow | undefined, w: { name: string; text: string; by: string; agentId: string; time: string; current: string | null }): ReviewRow {
  const previous = existing ? existing.previous : w.current;
  return { name: w.name, hash: textHash(w.text), by: w.by, agentId: w.agentId, time: w.time, isNew: existing ? existing.isNew : w.current === null, previous };
}

/** What the file format is, for the descriptions of workflow_create and workflow_update. */
export function workflowFormat(roles: readonly string[]): string {
  return [
    "File format (YAML): `description` (text) and `steps` (1 to 50). Each step has `id` (letters, digits, - and _), optional `title`, and either `role` plus `prompt` (an agent step) or `gate: approval` (waits for the user; `prompt` is then the text shown to them).",
    "Optional per step: `needs` (list of step ids that must be done first; steps with no unmet needs run in parallel), `in_worktree_of` (id of an earlier step whose agent works on its own git branch: this step's agent works in that folder), `for_each` (id of an earlier agent step that reports items: this step then runs once per item, one agent each).",
    "A step can run another workflow of the library as a child run instead of an agent: `workflow: <name>` in place of `role` (`prompt` is then optional extra input; it may have `needs` and `for_each`, not `in_worktree_of`); the child's results come back as the step's result.",
    "A step's agent gets its prompt, the run's input and the results of the steps it needs. Unknown keys, unknown ids and circular needs are refused.",
    `Roles that exist: ${roles.join(", ") || "none"}.`,
    "Example:",
    "description: Find, fix, check.",
    "steps:",
    "  - {id: find, role: explorer, prompt: List the files with lint warnings.}",
    "  - {id: ok, gate: approval, needs: [find], prompt: Check the list.}",
    "  - {id: fix, role: developer, prompt: Fix the warnings in the file named as the item., needs: [ok], for_each: find}",
    "  - {id: test, role: tester, prompt: Run the checks., needs: [fix]}",
  ].join("\n");
}

// ---- writing -----------------------------------------------------------------

/**
 * The steps of an editor's structure as the loader reads them back: text trimmed, empty role / workflow / worktree / for_each
 * as null, the title the id when empty, needs without repeats and with the `for_each` step first (where the loader puts it).
 */
export function normalizeDefSteps(steps: readonly WorkflowStepDef[]): WorkflowStepDef[] {
  return steps.map((s) => {
    const forEach = trimmedOrNull(s.forEach);
    const id = s.id.trim();
    const needs = [...new Set([...(forEach ? [forEach] : []), ...s.needs.map((n) => n.trim())])];
    return { id, title: s.title.trim() || id, kind: s.kind, role: trimmedOrNull(s.role), prompt: s.prompt.trim(), needs, inWorktreeOf: trimmedOrNull(s.inWorktreeOf), forEach, workflow: trimmedOrNull(s.workflow) };
  });
}

/** A text value after `key: `: plain or double-quoted on one line, or a literal block (`|-`) when it has several lines. `quoted` never uses a block. */
function textValue(text: string, indent: number, quoted: boolean): string {
  if (!text.includes("\n")) return quoted ? JSON.stringify(text) : scalar(text, false);
  const blockSafe = !quoted && !/[\r\x00-\x08\x0b-\x1f\x7f]/.test(text) && !text.split("\n").some((l) => l !== "" && l.trim() === "") && text === text.trim();
  if (!blockSafe) return JSON.stringify(text);
  return `|-\n${text.split("\n").map((l) => (l === "" ? "" : " ".repeat(indent) + l)).join("\n")}`;
}

/**
 * The text of a workflow file from its structure (see `normalizeDefSteps`): `description`, then `steps` in block
 * style, one mapping per step with keys in the order id, title (when it differs from the id), role / gate / workflow,
 * prompt, needs (a flow list; the `for_each` step is left out, the loader adds it), for_each, in_worktree_of.
 * `quoted` writes every free text on one line in double quotes (the fallback when a block would not read back).
 */
export function workflowFileText(description: string, steps: readonly WorkflowStepDef[], quoted = false): string {
  const lines = [`description: ${textValue(description.trim(), 2, quoted)}`, steps.length ? "steps:" : "steps: []"];
  for (const s of steps) {
    const own: string[] = [`id: ${scalar(s.id, false)}`];
    if (s.title !== s.id) own.push(`title: ${textValue(s.title, 6, quoted || s.title.includes("\n"))}`);
    if (s.kind === "gate") own.push("gate: approval");
    if (s.role !== null) own.push(`role: ${scalar(s.role, false)}`);
    if (s.workflow) own.push(`workflow: ${scalar(s.workflow, false)}`);
    if (s.prompt) own.push(`prompt: ${textValue(s.prompt, 6, quoted)}`);
    const needs = s.needs.filter((n) => n !== s.forEach);
    if (needs.length) own.push(`needs: ${flowList(needs)}`);
    if (s.forEach) own.push(`for_each: ${scalar(s.forEach, false)}`);
    if (s.inWorktreeOf !== null) own.push(`in_worktree_of: ${scalar(s.inWorktreeOf, false)}`);
    own.forEach((l, i) => lines.push(`${i === 0 ? "  - " : "    "}${l}`));
  }
  return `${lines.join("\n")}\n`;
}

// ---- the library ------------------------------------------------------------

/** The folder of the project's workflows. */
export function projectWorkflowsDir(project: string): string {
  return join(project, ".metal", "workflows");
}

function readLayer(dir: string, source: WorkflowSource, roles: ReadonlySet<string>, project: string | null, reviews?: ReadonlyMap<string, ReviewRow>): Workflow[] {
  if (!existsSync(dir)) return [];
  const out: Workflow[] = [];
  for (const file of readdirSync(dir).filter((f) => f.endsWith(".yaml")).sort()) {
    const name = file.slice(0, -".yaml".length);
    const full = join(dir, file);
    let updatedAt: string | null = null;
    try {
      updatedAt = noteUpdatedAt(statSync(full).mtimeMs);
    } catch {
      // unreadable: no version
    }
    const where = { updatedAt, path: displayPath(full, project) };
    const bad = (error: string, review: WorkflowReview | null = null): Workflow => ({ name, source, description: "", steps: [], error, review, ...where });
    if (!NAME.test(name)) {
      out.push(bad("the file name may have letters, digits, - and _ only"));
      continue;
    }
    let text: string;
    try {
      text = readFileSync(full, "utf8");
    } catch (e) {
      out.push(bad(`could not read the file: ${(e as Error).message.split("\n")[0]}`));
      continue;
    }
    const review = reviews ? reviewOf(reviews.get(name), text) : null;
    const parsed = parseWorkflow(text, roles);
    out.push(parsed.ok ? { name, source, description: parsed.description, steps: parsed.steps, error: null, review, ...where } : bad(parsed.error, review));
  }
  return out;
}

/** The text of the project's file of that name, or null when there is none. */
export function readProjectWorkflow(projectDir: string, name: string): string | null {
  try {
    return readFileSync(join(projectWorkflowsDir(projectDir), `${name}.yaml`), "utf8");
  } catch {
    return null;
  }
}

/** The files of each folder, read and parsed, not yet checked against each other. */
export type WorkflowLayers = Record<WorkflowSource, Workflow[]>;

export function readLayers(globalDir: string, projectDir: string | null, roles: ReadonlySet<string>, reviews?: ReadonlyMap<string, ReviewRow>): WorkflowLayers {
  return { global: readLayer(globalDir, "global", roles, projectDir), project: projectDir ? readLayer(projectWorkflowsDir(projectDir), "project", roles, projectDir, reviews) : [] };
}

/** One entry per name, the project file replacing the global one (valid or not), sorted by name; each carries the folders that hold a file of its name. */
export function mergeLayers(layers: WorkflowLayers): Workflow[] {
  const byName = new Map<string, Workflow>();
  for (const source of ["global", "project"] as const) for (const w of layers[source]) byName.set(w.name, w);
  const held = (name: string) => (["global", "project"] as const).filter((source) => layers[source].some((w) => w.name === name));
  return [...byName.values()].sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0)).map((w) => ({ ...w, layers: held(w.name) }));
}

/**
 * The global folder, then the project folder; a project file replaces the global one of the same name, valid or not.
 * Sorted by name. `reviews` are the stored rows of files agents wrote: a project file whose text still matches one shows it.
 */
export function loadWorkflows(globalDir: string, projectDir: string | null, roles: ReadonlySet<string>, reviews?: ReadonlyMap<string, ReviewRow>): Workflow[] {
  return checkLibrary(mergeLayers(readLayers(globalDir, projectDir, roles, reviews)));
}

/**
 * The second pass over a loaded library (a file is checked alone, so only now are the names of its workflow steps
 * known): a workflow that names one that does not exist or is invalid, or that would run itself directly or
 * through others, is marked invalid with `error`. Pure: the list passed in is not changed.
 */
export function checkLibrary(library: readonly Workflow[]): Workflow[] {
  const list = [...library];
  const index = (name: string) => list.findIndex((w) => w.name === name);
  const invalidate = (i: number, error: string) => {
    list[i] = { ...list[i]!, description: "", steps: [], error };
  };
  const stepAt = (w: Workflow, target: string) => w.steps.findIndex((s) => s.kind === "workflow" && s.workflow === target);
  for (let changed = true; changed; ) {
    changed = false;
    // Names of workflows that do not exist or are invalid.
    const broken: [number, string][] = [];
    for (const [i, w] of list.entries()) {
      if (w.error) continue;
      for (const [k, s] of w.steps.entries()) {
        if (s.kind !== "workflow") continue;
        const target = list[index(s.workflow!)];
        if (!target) broken.push([i, `steps[${k}].workflow: no workflow named "${s.workflow}"`]);
        else if (target.error) broken.push([i, `steps[${k}].workflow: workflow "${s.workflow}" is not valid`]);
        else continue;
        break;
      }
    }
    for (const [i, error] of broken) invalidate(i, error);
    if (broken.length) {
      changed = true;
      continue;
    }
    // Loops: a valid workflow that can reach itself.
    const loops: [number, string][] = [];
    for (const [i, w] of list.entries()) {
      if (w.error) continue;
      const path = pathBack(list, w.name);
      if (path) loops.push([i, `steps[${stepAt(w, path[1]!)}].workflow: ${w.name} would run itself (${path.join(" > ")})`]);
    }
    for (const [i, error] of loops) invalidate(i, error);
    if (loops.length) changed = true;
  }
  return list;
}

/** The shortest chain of workflow steps from the workflow back to itself ("a", "b", "a"), or null. */
function pathBack(list: readonly Workflow[], start: string): string[] | null {
  const next = (name: string) => [...new Set((list.find((w) => w.name === name)?.steps ?? []).filter((s) => s.kind === "workflow").map((s) => s.workflow!))];
  const queue: string[][] = [[start]];
  const seen = new Set<string>();
  while (queue.length) {
    const path = queue.shift()!;
    for (const n of next(path[path.length - 1]!)) {
      if (n === start) return [...path, n];
      if (seen.has(n)) continue;
      seen.add(n);
      queue.push([...path, n]);
    }
  }
  return null;
}

// ---- engine decisions -------------------------------------------------------

export interface StepView {
  id: string;
  kind: "agent" | "gate" | "workflow";
  needs: readonly string[];
  status: WorkflowStepStatus;
  /** The user paused the step: it does not start while set (not for gates). */
  paused?: boolean;
}

export interface Decision {
  /** Pending steps that cannot run because a step they need did not finish. Dependants of those are listed too. */
  skip: string[];
  /** Agent and workflow steps whose needs are all done. */
  start: string[];
  /** Gates whose needs are all done. */
  openGates: string[];
  /** Set when, after these changes, no step is running, at a gate or able to start. */
  over: "done" | "failed" | null;
}

const FINISHED: readonly WorkflowStepStatus[] = ["done", "failed", "skipped", "stopped"];
const BROKEN: readonly WorkflowStepStatus[] = ["failed", "skipped", "stopped"];

/**
 * What to do next, given the steps and their states. Pure: it changes nothing. While the run is paused no step
 * starts and no gate opens; a paused step does not start. Steps that cannot run because a need broke are still
 * skipped, and a run with a paused step that is pending is not over.
 */
export function decide(steps: readonly StepView[], opts: { runPaused?: boolean } = {}): Decision {
  const status = new Map(steps.map((s) => [s.id, s.status]));
  const skip: string[] = [];
  for (let changed = true; changed; ) {
    changed = false;
    for (const s of steps) {
      if (status.get(s.id) !== "pending") continue;
      if (s.needs.some((n) => BROKEN.includes(status.get(n)!))) {
        status.set(s.id, "skipped");
        skip.push(s.id);
        changed = true;
      }
    }
  }
  const start: string[] = [];
  const openGates: string[] = [];
  for (const s of steps) {
    if (status.get(s.id) !== "pending" || !s.needs.every((n) => status.get(n) === "done")) continue;
    if (opts.runPaused || (s.kind !== "gate" && s.paused)) continue;
    (s.kind === "gate" ? openGates : start).push(s.id);
    status.set(s.id, s.kind === "gate" ? "gate" : "running");
  }
  let over: Decision["over"] = null;
  if ([...status.values()].every((st) => FINISHED.includes(st))) over = [...status.values()].every((st) => st === "done") ? "done" : "failed";
  return { skip, start, openGates, over };
}

// ---- pause and resume --------------------------------------------------------

/** The agent states that a pause reaches; an agent that is idle, paused or closed is left alone. */
const PAUSABLE_AGENT: readonly AgentStatus[] = ["running", "needs_approval", "queued", "held", "starting"];

/** Why a step cannot be paused or resumed, or null: only an agent or workflow step that has not finished. */
export function stepPauseError(step: Pick<WorkflowRunStep, "title" | "kind" | "status">): string | null {
  const finished = step.status === "done" || step.status === "failed" || step.status === "skipped" || step.status === "stopped";
  if (finished) return `${step.title} has already finished.`;
  return step.kind === "gate" ? "A gate already waits for you." : null;
}

/**
 * The running agent and workflow steps whose agents and child runs a pause or resume reaches. `stepId` null is the whole run: a run pause reaches
 * every running step, a run resume the running steps that are not paused themselves. A step pause or resume reaches
 * that step when it is running (a pending step has no agents).
 */
export function pauseScope(steps: readonly Pick<WorkflowRunStep, "id" | "kind" | "status" | "paused">[], stepId: string | null, op: "pause" | "resume"): string[] {
  const running = steps.filter((s) => s.kind !== "gate" && s.status === "running");
  if (stepId !== null) return running.filter((s) => s.id === stepId).map((s) => s.id);
  return running.filter((s) => op === "pause" || !s.paused).map((s) => s.id);
}

/**
 * The agents a pause pauses: the ones that are running, waiting for approval, queued, held or starting. Agents that
 * are not open yet come first: pausing a running one frees its slot, which would start a queued agent that is about to be paused.
 */
export function agentsToPause(agents: readonly { id: string; status: AgentStatus }[]): string[] {
  const rank = (s: AgentStatus) => (s === "queued" || s === "held" ? 0 : s === "starting" ? 1 : 2);
  return agents
    .filter((a) => PAUSABLE_AGENT.includes(a.status))
    .map((a, i) => ({ a, i }))
    .sort((x, y) => rank(x.a.status) - rank(y.a.status) || x.i - y.i)
    .map(({ a }) => a.id);
}

/** The agents a resume resumes: every paused one, also one the user paused by itself, and one that was interrupted when the app closed. */
export function agentsToResume(agents: readonly { id: string; status: AgentStatus }[]): string[] {
  return agents.filter((a) => a.status === "paused" || a.status === "interrupted").map((a) => a.id);
}

/** A flag that no longer means anything is cleared: a finished step is not paused, a run that has ended is not paused. Changes the run in place. */
export function clearEndedPauses(run: WorkflowRun): void {
  for (const s of run.steps) if (s.paused && (s.status === "done" || s.status === "failed" || s.status === "skipped" || s.status === "stopped")) s.paused = false;
  if (run.paused && run.status !== "running") run.paused = false;
}

/** One line for the note of a failed run: the steps that failed or were rejected. */
export function failureNote(steps: readonly Pick<WorkflowRunStep, "title" | "kind" | "status">[]): string {
  const failed = steps.filter((s) => s.status === "failed");
  if (failed.length === 0) return "A step did not finish";
  return failed.map((s) => (s.kind === "gate" ? `${s.title} was rejected` : `${s.title} failed`)).join("; ");
}

// ---- texts ------------------------------------------------------------------

/** The text cut to `max` characters, with a note saying so. */
export function cutWithNote(text: string, max: number): string {
  return text.length <= max ? text : `${text.slice(0, max)}\n[cut: ${text.length} characters, the first ${max} are shown]`;
}

/** The protocol copy of a result: at most `WIRE_RESULT_CHARS` characters. */
export function wireResult(text: string): string {
  return text.length <= WIRE_RESULT_CHARS ? text : `${text.slice(0, WIRE_RESULT_CHARS - 1)}…`;
}

/**
 * The agent steps whose results a step gets: those it needs, and, where it needs a gate, the ones
 * that gate needs (a gate has no result of its own), in the order of the file.
 */
export function resultSources(steps: readonly Pick<WorkflowStepDef, "id" | "kind" | "needs">[], id: string): string[] {
  const byId = new Map(steps.map((s) => [s.id, s]));
  const found = new Set<string>();
  const visit = (stepId: string) => {
    for (const n of byId.get(stepId)?.needs ?? []) {
      const s = byId.get(n);
      if (!s) continue;
      if (s.kind === "gate") visit(n);
      else found.add(n);
    }
  };
  visit(id);
  return steps.filter((s) => found.has(s.id)).map((s) => s.id);
}

/**
 * The first message of a step's agent: the prompt, the item it is for (a for_each step), the run's
 * input, and the results of the steps before it. A step whose items others use ends with the
 * instruction to report them (`reportFor`: the titles of those steps).
 */
export function stepMessage(
  prompt: string,
  input: string,
  before: readonly { title: string; result: string }[],
  opts: { item?: { index: number; total: number; text: string }; reportFor?: readonly string[] } = {},
): string {
  const parts = [prompt.trim()];
  if (opts.item) parts.push(`## Item ${opts.item.index} of ${opts.item.total}\n${opts.item.text}`);
  if (input.trim()) parts.push(`## Input for this run\n${input.trim()}`);
  if (before.length) parts.push(resultsSection(before));
  if (opts.reportFor?.length) parts.push(itemsSection(opts.reportFor));
  return parts.join("\n\n");
}

/** The results of the steps before a step, as a step's agent and a child run get them. */
export function resultsSection(before: readonly { title: string; result: string }[]): string {
  return `## Results of the steps before this one\n${before.map((b) => `### ${b.title}\n${cutWithNote(b.result, MESSAGE_RESULT_CHARS)}`).join("\n\n")}`;
}

/**
 * The input of a child run: the parent run's input, the workflow step's prompt (when it has one), the item
 * (a for_each step), and the results of the steps the workflow step needs.
 */
export function childRunInput(
  parentInput: string,
  prompt: string,
  before: readonly { title: string; result: string }[],
  item?: { index: number; total: number; text: string },
): string {
  const parts = [parentInput.trim(), prompt.trim()];
  if (item) parts.push(`## Item ${item.index} of ${item.total}\n${item.text}`);
  if (before.length) parts.push(resultsSection(before));
  return parts.filter(Boolean).join("\n\n");
}

/**
 * The result of a child run that is done: for each step no other step of the run needs and that is done with a
 * result, "### <Title>\n<result>", joined by blank lines; one such step gives just its result. `results` are the
 * full texts by step id; a step without one falls back to the cut copy in the run.
 */
export function leafResults(steps: readonly Pick<WorkflowRunStep, "id" | "title" | "needs" | "status" | "result">[], results: ReadonlyMap<string, string>): string {
  const needed = new Set(steps.flatMap((s) => s.needs));
  const leaves = steps
    .filter((s) => !needed.has(s.id) && s.status === "done")
    .map((s) => ({ title: s.title, text: results.get(s.id) ?? s.result ?? "" }))
    .filter((l) => l.text.trim() !== "");
  if (leaves.length === 1) return leaves[0]!.text;
  return leaves.map((l) => `### ${l.title}\n${l.text}`).join("\n\n");
}

/** What a workflow step does, for the status texts: "runs fix-one as w4, w5" ("runs fix-one" before a child exists). */
export const runsText = (step: Pick<WorkflowRunStep, "workflow" | "childRunIds">): string => `runs ${step.workflow}${step.childRunIds?.length ? ` as ${step.childRunIds.join(", ")}` : ""}`;

/** The child workflow a workflow step may start now, or the note for the step that fails. `library` is the library as it is now. */
export function childWorkflow(library: readonly Workflow[], name: string): { ok: true; workflow: Workflow } | { ok: false; note: string } {
  const w = library.find((x) => x.name === name);
  if (!w) return { ok: false, note: `There is no workflow named "${name}".` };
  if (w.error) return { ok: false, note: `Workflow ${name} is not valid: ${w.error}` };
  if (w.review) return { ok: false, note: `Workflow ${name} is waiting for your approval.` };
  return { ok: true, workflow: w };
}

/** The last part of a source step's first message: report the items with report_items. */
export function itemsSection(forEachTitles: readonly string[]): string {
  return `## Items to report\nBefore you finish, call report_items with one short string per item: what a later step (${forEachTitles.join(", ")}) should handle one at a time. Then give your usual result. An empty list means there is nothing to do.`;
}

/** The items a source agent reports, checked: trimmed texts, or one line saying what to fix. */
export function checkItems(items: readonly string[]): { ok: true; items: string[] } | { ok: false; error: string } {
  if (items.length > MAX_ITEMS) return { ok: false, error: `${items.length} items is too many: group them into at most ${MAX_ITEMS}.` };
  const out: string[] = [];
  for (const [i, raw] of items.entries()) {
    const text = raw.trim();
    if (!text) return { ok: false, error: `Item ${i + 1} is empty: give each item a short text.` };
    if (text.length > MAX_ITEM_CHARS) return { ok: false, error: `Item ${i + 1} has ${text.length} characters: shorten it to at most ${MAX_ITEM_CHARS}.` };
    const same = out.indexOf(text);
    if (same >= 0) return { ok: false, error: `Items ${same + 1} and ${i + 1} are the same: list each item once.` };
    out.push(text);
  }
  return { ok: true, items: out };
}

/** "1 item" or "N items". */
export const itemCount = (n: number): string => (n === 1 ? "1 item" : `${n} items`);

/** The items of a for_each step as they start: one per reported text, none running yet. */
export function newItems(texts: readonly string[]): WorkflowItem[] {
  return texts.map((text, i) => ({ index: i + 1, text, status: "pending", agentId: null, runId: null, result: null, note: null }));
}

/** What a for_each step becomes when none of its items is open any more, with the note of a failure. */
export function itemsOutcome(items: readonly Pick<WorkflowItem, "status">[]): { status: "done" | "failed"; note: string | null } {
  const notDone = items.filter((i) => i.status !== "done").length;
  if (notDone === 0) return { status: "done", note: null };
  const word = items.some((i) => i.status === "stopped") ? "did not finish" : "failed";
  return { status: "failed", note: `${notDone} of ${items.length} items ${word}` };
}

/** The result of a for_each step, which later steps get: each done item's result under its number and text. `results` are the full texts by item index. */
export function itemsResult(items: readonly Pick<WorkflowItem, "index" | "text" | "status">[], results: ReadonlyMap<number, string>): string {
  return items
    .filter((i) => i.status === "done")
    .map((i) => `### Item ${i.index}: ${i.text}\n${results.get(i.index) ?? ""}`)
    .join("\n\n");
}

/** "K of N items done" for a for_each step that has items; "" for any other step. */
export function itemsProgress(step: Pick<WorkflowRunStep, "items">): string {
  const items = step.items;
  if (!items) return "";
  return `${items.filter((i) => i.status === "done").length} of ${items.length} items done`;
}

const withProgress = (step: Pick<WorkflowRunStep, "items">, before: string, after = ""): string => {
  const p = itemsProgress(step);
  return p ? `${before}${p}${after}` : "";
};

/** The result of a run for the agent that called workflow_run: its status, each done agent step's result, notes of the steps that failed. */
export function runReport(run: WorkflowRun, results: ReadonlyMap<string, string>, max = MESSAGE_RESULT_CHARS): string {
  const head = `Workflow ${run.name}, run ${run.id}: ${run.status}${run.note ? ` (${run.note})` : ""}.`;
  const lines = [head];
  for (const s of run.steps) {
    if (s.kind !== "gate" && s.status === "done") lines.push(`\n## ${s.title}${s.kind === "workflow" ? ` (${runsText(s)})` : ""}${withProgress(s, " (", ")")}\n${cutWithNote(results.get(s.id) ?? s.result ?? "", max)}`);
  }
  const notes = run.steps
    .filter((s) => s.status !== "done" && s.status !== "pending" && s.note)
    .map((s) => `- ${s.title} (${s.status}${s.kind === "workflow" ? `, ${runsText(s)}` : ""}${withProgress(s, ", ")}): ${s.note}`);
  if (notes.length) lines.push(`\n## Steps that did not finish\n${notes.join("\n")}`);
  return lines.join("\n");
}

/** The state of a run, step by step; results of done steps are cut to `max` characters. */
export function runStatusText(run: WorkflowRun, results: ReadonlyMap<string, string>, max = WIRE_RESULT_CHARS): string {
  const lines = [`Workflow ${run.name}, run ${run.id}: ${run.status}${run.paused ? ", paused" : ""}${run.note ? ` (${run.note})` : ""}.`];
  for (const s of run.steps) {
    lines.push(`- ${s.title} (${s.id}, ${s.kind === "gate" ? "gate" : s.kind === "workflow" ? runsText(s) : s.role}): ${s.status}${s.paused ? ", paused" : ""}${withProgress(s, ", ")}${s.note ? ` - ${s.note}` : ""}`);
  }
  for (const s of run.steps) {
    if (s.kind !== "gate" && s.status === "done") lines.push(`\n## ${s.title}\n${cutWithNote(results.get(s.id) ?? s.result ?? "", max)}`);
  }
  return lines.join("\n");
}

/** workflow_list: one block per valid workflow; one an agent wrote that the user has not accepted is marked. */
export function workflowListText(workflows: readonly Workflow[]): string {
  const valid = workflows.filter((w) => !w.error);
  if (!valid.length) return "There are no workflows.";
  return valid
    .map((w) => `${w.name} (${w.source})${w.review ? " (waiting for the user's approval)" : ""}${w.description ? `: ${w.description}` : ""}\n  Steps: ${w.steps.map((s) => s.title).join(" > ")}`)
    .join("\n");
}

/** The items of a step that is being stopped: the ones not closed yet become stopped. */
export function stopItems(items: readonly WorkflowItem[]): WorkflowItem[] {
  return items.map((i) => (i.status === "pending" || i.status === "running" ? { ...i, status: "stopped" } : i));
}

/** A run that a closed sidecar left as running is `interrupted`: its steps and pause flags are kept as they were, `endedAt` stays null. */
export function interruptRun(run: WorkflowRun, time: string): WorkflowRun {
  return { ...run, status: "interrupted", changes: [...run.changes, { time, text: "Interrupted when the app closed" }].slice(-MAX_CHANGES) };
}

/** An interrupted run that is stopped: it ends as `stopped` with `note`, and its steps and items that are not closed are stopped. */
export function stopInterruptedRun(run: WorkflowRun, time: string, note: string): WorkflowRun {
  return {
    ...run,
    status: "stopped",
    endedAt: time,
    note,
    paused: false,
    steps: run.steps.map((s) =>
      s.status === "pending" || s.status === "running" || s.status === "gate"
        ? { ...s, status: "stopped", paused: false, endedAt: s.startedAt ? time : null, items: s.items ? stopItems(s.items) : (s.items ?? null) }
        : { ...s, paused: false },
    ),
    changes: [...run.changes, { time, text: note }].slice(-MAX_CHANGES),
  };
}

/** The result a `workflow_run` or `workflow_status` wait gets for a run that is interrupted: it does not block. */
export function interruptedReport(run: WorkflowRun, results: ReadonlyMap<string, string>): string {
  return `${runReport(run, results)}\n\nThe run was interrupted when the app closed and nothing of it is running. It cannot end until the user resumes it from the Workflows screen, so this does not wait. Ask the user to resume it, then call workflow_status with run_id "${run.id}" and wait true.`;
}
