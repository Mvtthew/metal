// The project's task board. Pure logic; the orchestrator persists each change and tells the app.
import { localTime, type Task, type TaskDesign, type TaskStatus, type Tier } from "./protocol";
import type { ScreenshotRow } from "./screenshots";

export const MAX_TITLE_CHARS = 200;
export const MAX_TEXT_CHARS = 4000;
export const MAX_FILES = 40;

export interface Person {
  /** The agent id; null for the user. */
  id: string | null;
  name: string;
}

/** A task as stored: the owner's id is only valid in the run that set it. */
export interface StoredTask {
  task: Task;
  ownerRun: string | null;
  /** The user skipped the design of this task (stored column design_skipped). */
  designSkipped?: boolean;
}

/**
 * The design state of a task. `none` without needs_design; `skipped` after "Skip design"; `approved` when mockups list the
 * task and the latest version of each of their screens is approved; otherwise `required`.
 */
export function designState(task: { id: number; needsDesign: boolean; designSkipped?: boolean }, mockupRows: readonly ScreenshotRow[]): TaskDesign {
  if (!task.needsDesign) return "none";
  if (task.designSkipped) return "skipped";
  const mockups = mockupRows.filter((r) => r.kind === "mockup");
  const screens = new Set(mockups.filter((r) => r.taskIds.includes(task.id)).map((r) => r.screen));
  if (!screens.size) return "required";
  for (const screen of screens) {
    let latest: ScreenshotRow | undefined;
    for (const r of mockups) if (r.screen === screen && (!latest || r.createdAt >= latest.createdAt)) latest = r;
    if (latest?.status !== "approved") return "required";
  }
  return "approved";
}

/** What is missing for a task in state `required`, for the refusal text. */
export function designMissing(task: { id: number }, mockupRows: readonly ScreenshotRow[]): string {
  const mockups = mockupRows.filter((r) => r.kind === "mockup");
  const screens = new Set(mockups.filter((r) => r.taskIds.includes(task.id)).map((r) => r.screen));
  if (!screens.size) return "no mockups submitted yet";
  let pending = 0;
  let rejected = 0;
  for (const screen of screens) {
    let latest: ScreenshotRow | undefined;
    for (const r of mockups) if (r.screen === screen && (!latest || r.createdAt >= latest.createdAt)) latest = r;
    if (latest?.status === "pending") pending++;
    else if (latest?.status === "rejected") rejected++;
  }
  return `${pending} to review, ${rejected} rejected`;
}

export interface TaskPatch {
  status?: TaskStatus;
  /** Undefined: leave it; null: no owner; otherwise the new owner. */
  owner?: Person | null;
  /** Undefined: leave it; "" or null clears it. */
  note?: string | null;
  title?: string;
  detail?: string | null;
  /** The owner is left alone, also when the task moves to `doing` without one (a change by the user). */
  keepOwner?: boolean;
  /** Ids of tasks that must be done first. */
  needs?: number[];
  /** Files or folders (ending in /) the task owns. */
  files?: string[];
  /** Undefined: leave it; null clears it. */
  tier?: Tier | null;
  /** Undefined: leave it. */
  needsDesign?: boolean;
}

function limit(label: string, text: string, max: number): string {
  if (text.length > max) throw new Error(`the ${label} is longer than ${max} characters`);
  return text;
}

function cleanFiles(files: string[]): string[] {
  const out: string[] = [];
  for (const f of files) {
    let e = f.trim();
    while (e.startsWith("./")) e = e.slice(2);
    if (e && !out.includes(e)) out.push(e);
  }
  if (out.length > MAX_FILES) throw new Error(`files has more than ${MAX_FILES} entries`);
  return out;
}

/** The entries of `a` that collide with `b`: equal, or one is a folder (ends in /) that the other starts with. */
export function filesOverlap(a: string[], b: string[]): string[] {
  const na = cleanFiles(a);
  const nb = cleanFiles(b);
  return na.filter((x) => nb.some((y) => x === y || (y.endsWith("/") && x.startsWith(y)) || (x.endsWith("/") && y.startsWith(x))));
}

export class TaskBoard {
  private items = new Map<number, StoredTask>();
  private next = 1;

  /** The runs of this process: a task keeps its owner while the owner's run is one of them (a New session starts another). */
  private runs = new Set<string>();

  /** The rows of the screenshots table (mockups among them); the design state of a task is computed from them. */
  mockupRows: () => readonly ScreenshotRow[] = () => [];

  constructor(
    private runId: string,
    stored: StoredTask[] = [],
    /** True for an agent of an earlier run that is not closed: a task it owns keeps its owner. */
    private keepOwner: (agentId: string) => boolean = () => false,
    /** The highest task id ever issued (the store's counter): ids of deleted tasks are not issued again. */
    highWater = 0,
  ) {
    this.runs.add(runId);
    this.next = Math.max(this.next, highWater + 1);
    for (const s of stored) {
      s.task.needs ??= [];
      s.task.files ??= [];
      this.items.set(s.task.id, s);
      this.next = Math.max(this.next, s.task.id + 1);
    }
  }

  /** The tasks as sent to the app: an owner from an earlier run keeps its name but loses its id, unless that agent is not closed. */
  list(status?: TaskStatus): Task[] {
    return [...this.items.values()]
      .filter((s) => !status || s.task.status === status)
      .sort((a, b) => a.task.id - b.task.id)
      .map((s) => this.wire(s));
  }

  get(id: number): Task | undefined {
    const s = this.items.get(id);
    return s ? this.wire(s) : undefined;
  }

  has(id: number): boolean {
    return this.items.has(id);
  }

  stored(id: number): StoredTask {
    return this.items.get(id)!;
  }

  /** The tasks in `needs` that are not done yet; a deleted task counts as met. */
  unmetNeeds(id: number): Task[] {
    const s = this.items.get(id);
    if (!s) return [];
    return s.task.needs.flatMap((n) => {
      const d = this.items.get(n);
      return d && d.task.status !== "done" ? [this.wire(d)] : [];
    });
  }

  /** The `todo` tasks that list `id` in `needs` and have no unmet need left. */
  freedBy(id: number): Task[] {
    return [...this.items.values()]
      .filter((s) => s.task.status === "todo" && s.task.needs.includes(id) && this.unmetNeeds(s.task.id).length === 0)
      .sort((a, b) => a.task.id - b.task.id)
      .map((s) => this.wire(s));
  }

  private checkNeeds(id: number | null, needs: number[]): number[] {
    const out = [...new Set(needs)];
    for (const n of out) {
      if (n === id) throw new Error(`task #${n} cannot need itself`);
      if (!this.items.has(n)) throw new Error(`needs: there is no task #${n}`);
    }
    if (id !== null) {
      // A cycle: following needs from any of the new needs leads back to `id`.
      const walk = (from: number, path: number[]): number[] | null => {
        if (from === id) return [...path, id];
        for (const n of this.items.get(from)?.task.needs ?? []) {
          if (n !== id && path.includes(n)) continue;
          const r = walk(n, [...path, from]);
          if (r) return r;
        }
        return null;
      };
      for (const n of out) {
        const r = walk(n, []);
        if (r) throw new Error(`needs would make a cycle: ${r.map((x) => `#${x}`).join(" -> ")}`);
      }
    }
    return out;
  }

  create(input: { title: string; detail?: string | null; owner?: Person | null; createdBy: string; needs?: number[]; files?: string[]; tier?: Tier | null; needsDesign?: boolean }): Task {
    const title = limit("title", input.title.trim(), MAX_TITLE_CHARS);
    if (!title) throw new Error("the title is empty");
    const detail = input.detail?.trim() ? limit("detail", input.detail.trim(), MAX_TEXT_CHARS) : null;
    const needs = this.checkNeeds(null, input.needs ?? []);
    const files = cleanFiles(input.files ?? []);
    const now = localTime();
    const task: Task = {
      id: this.next++,
      title,
      detail,
      status: "todo",
      ownerId: input.owner?.id ?? null,
      owner: input.owner?.name ?? null,
      createdBy: input.createdBy,
      note: null,
      createdAt: now,
      updatedAt: now,
      needs,
      files,
      design: "none",
      needsDesign: input.needsDesign === true,
      ...(input.tier ? { tier: input.tier } : {}),
    };
    const stored: StoredTask = { task, ownerRun: task.ownerId ? this.runId : null };
    this.items.set(task.id, stored);
    return this.wire(stored);
  }

  /**
   * Applies a change. Moving a task to `doing` while it has no owner (and the patch names none)
   * makes `caller` the owner.
   */
  update(id: number, patch: TaskPatch, caller: Person): Task {
    const s = this.items.get(id);
    if (!s) throw new Error(`there is no task ${id}`);
    const t = { ...s.task };
    if (patch.title !== undefined) {
      t.title = limit("title", patch.title.trim(), MAX_TITLE_CHARS);
      if (!t.title) throw new Error("the title is empty");
    }
    if (patch.detail !== undefined) t.detail = patch.detail?.trim() ? limit("detail", patch.detail.trim(), MAX_TEXT_CHARS) : null;
    if (patch.note !== undefined) t.note = patch.note?.trim() ? limit("note", patch.note.trim(), MAX_TEXT_CHARS) : null;
    if (patch.needs !== undefined) t.needs = this.checkNeeds(id, patch.needs);
    if (patch.files !== undefined) t.files = cleanFiles(patch.files);
    if (patch.tier !== undefined) t.tier = patch.tier;
    if (patch.needsDesign !== undefined) t.needsDesign = patch.needsDesign;
    let ownerRun = s.ownerRun;
    if (patch.owner !== undefined) {
      t.ownerId = patch.owner?.id ?? null;
      t.owner = patch.owner?.name ?? null;
      ownerRun = t.ownerId ? this.runId : null;
    }
    if (patch.status !== undefined) {
      t.status = patch.status;
      if (patch.status === "doing" && t.owner === null && !patch.keepOwner) {
        t.ownerId = caller.id;
        t.owner = caller.name;
        ownerRun = caller.id ? this.runId : null;
      }
    }
    t.updatedAt = localTime();
    const stored: StoredTask = { task: t, ownerRun, designSkipped: s.designSkipped };
    this.items.set(id, stored);
    return this.wire(stored);
  }

  /** A New session started the run `runId`: tasks made from now on are owned in it, and the ones made earlier keep their owners. */
  startRun(runId: string) {
    this.runId = runId;
    this.runs.add(runId);
  }

  /** Removes a task. An unknown id is an error. Other tasks keep it in `needs`; a deleted need counts as met. */
  delete(id: number): void {
    if (!this.items.delete(id)) throw new Error(`there is no task ${id}`);
  }

  /** Removes every task with status `done`; returns their ids, ascending. */
  clearDone(): number[] {
    const ids = [...this.items.values()].filter((s) => s.task.status === "done").map((s) => s.task.id).sort((a, b) => a - b);
    for (const id of ids) this.items.delete(id);
    return ids;
  }

  private wire(s: StoredTask): Task {
    const keep = s.task.ownerId !== null && ((s.ownerRun !== null && this.runs.has(s.ownerRun)) || this.keepOwner(s.task.ownerId));
    const design = designState({ id: s.task.id, needsDesign: s.task.needsDesign === true, designSkipped: s.designSkipped }, this.mockupRows());
    return { ...s.task, ownerId: keep ? s.task.ownerId : null, needsDesign: s.task.needsDesign === true, design };
  }

  /** The user skipped the design of the task. */
  skipDesign(id: number): Task {
    const s = this.items.get(id);
    if (!s) throw new Error(`there is no task #${id}`);
    s.designSkipped = true;
    return this.wire(s);
  }
}

/** The compact text list `task_list` returns. */
/** `linked` maps a task id to the name of the open agent started for it (spawn_agent task_id). */
export function formatTasks(tasks: Task[], linked: ReadonlyMap<number, string> = new Map()): string {
  if (!tasks.length) return "No tasks.";
  const status = new Map(tasks.map((t) => [t.id, t.status]));
  return tasks
    .map((t) => {
      const extra: string[] = [];
      if (t.needs?.length) extra.push(`needs ${t.needs.map((n) => `#${n}${status.has(n) && status.get(n) !== "done" ? " (waits)" : ""}`).join(", ")}`);
      if (t.tier && t.tier !== "normal") extra.push(`tier ${t.tier}`);
      if (t.design && t.design !== "none") extra.push(`design ${t.design}`);
      if (t.files?.length) extra.push(`files ${t.files.slice(0, 5).join(", ")}${t.files.length > 5 ? ` +${t.files.length - 5}` : ""}`);
      return `#${t.id} [${t.status}] ${t.owner ? `(${t.owner}${t.ownerId ? ` ${t.ownerId}` : ""}) ` : ""}${t.title}${t.note ? ` - ${t.note}` : ""}${extra.length ? ` {${extra.join("; ")}}` : ""}${linked.has(t.id) ? ` [agent: ${linked.get(t.id)}]` : ""}`;
    })
    .join("\n");
}
