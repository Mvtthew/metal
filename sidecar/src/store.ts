// Append-only record of a project's runs in <project>/.metal/state.db.
// The orchestrator keeps live state in memory; this file is what survives a restart.
import { Database } from "bun:sqlite";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import type { ArtifactAccessRow, ArtifactRow } from "./artifacts";
import type { ScreenshotRegionRow, ScreenshotRow } from "./screenshots";
import type { AccessRow, NoteVersionRow } from "./memory";
import type { AgentEvent, AgentInfo, Approval, Message, QueuedMessage, Question, ToolDetail, WorkflowRun } from "./protocol";
import { ensureMetalGitignore } from "./status";
import type { StoredTask } from "./tasks";
import type { ReviewRow } from "./workflow";

/** A worktree the sidecar made. Kept across runs; whether it still exists is checked against git. */
export interface WorktreeRow {
  branch: string;
  path: string;
  base: string;
  agent: string;
  runId: string;
  agentId: string;
  /** The project's HEAD commit the worktree was created at; lines are counted from it. Null or missing for a row from before it was recorded. */
  forkSha?: string | null;
  /** Epoch ms when the folder was removed to save disk (A1); the branch and this row are kept so a reopen can make the folder again. Null or missing: the folder exists. */
  removedAt?: number | null;
  /** The commit the worktree was at when its folder was removed; the branch is made again from it when it was deleted meanwhile. */
  headSha?: string | null;
  /** Top-level untracked paths the project's setup command created (`dir/` for a folder): they never make the worktree dirty and do not count as lines. */
  setupPaths?: string[];
  /** For a package worktree: the feature branch it was cut from and is merged into. Null or missing: none. */
  parent?: string | null;
  /** "feature" for the worktree a Leader owns; missing means "agent". */
  kind?: "agent" | "feature";
  /** Set by `mergeInto`: the branch was merged into its feature branch, or that merge hit a conflict. */
  integrated?: "merged" | "conflict" | null;
}

function parseSetupPaths(text: string): string[] {
  try {
    const v = JSON.parse(text);
    return Array.isArray(v) ? v.filter((p): p is string => typeof p === "string") : [];
  } catch {
    return [];
  }
}

/** The number in a run id: 7 for "run-7". */
export function runNumber(runId: string): number {
  const n = Number(runId.slice(4));
  return Number.isInteger(n) ? n : 0;
}

/**
 * Ids of agents were `a<n>` and restarted at 1 in every run. They are `a<run>.<n>` now. A stored id without a dot
 * belongs to the run it was stored in and is presented with that run's number. This is the only place that maps them;
 * stored rows are not rewritten.
 */
export function presentAgentId(id: string, runId: string): string;
export function presentAgentId(id: string | null, runId: string): string | null;
export function presentAgentId(id: string | null, runId: string): string | null {
  if (id === null || id.includes(".")) return id;
  const m = /^a(\d+)$/.exec(id);
  return m ? `a${runNumber(runId)}.${m[1]}` : id;
}

/** What a resume needs and AgentInfo does not hold. Stored with the agent, never sent to the app. */
export interface ResumeData {
  persistent: boolean;
  reportsItems: boolean;
  /** Input not delivered yet (kept while paused or interrupted, held before the start), in the form it is sent to the session. */
  pending: string[];
  /** The agent called `wait`: what for, whether it gave minutes, the minutes waited and the epoch time (ms) it ends. Absent: not waiting. */
  waiting?: { reason: string; timed: boolean; span: number; expiresMs: number } | null;
  /** Background commands that ran (or died with the session) when the agent was saved: a resume tells the agent they are lost. */
  lostBackground?: string[];
  /** How the worktree of an ended agent went away, when it was removed under it (see `AgentSession.worktreeEnd`). Absent: it was not. */
  worktreeEnd?: "empty" | "merged" | "discarded" | null;
}

/** An agent row of an earlier run, ids mapped. */
export interface StoredAgent {
  info: AgentInfo;
  resume: ResumeData | null;
}

export interface StoredWorkflowRun {
  run: WorkflowRun;
  results: Record<string, string>;
  /** The items each source step reported (the last report), by step id. Not part of the wire shape. */
  reported: Record<string, string[]>;
}

/** The most text kept of one tool call's input or result. */
export const TOOL_TEXT_CAP = 256 * 1024;

/** `text` cut to `cap` bytes of UTF-8 (never in the middle of a character); `cut` says whether anything was lost. */
export function capText(text: string, cap = TOOL_TEXT_CAP): { text: string; cut: boolean } {
  if (Buffer.byteLength(text) <= cap) return { text, cut: false };
  return { text: Buffer.from(text).subarray(0, cap).toString("utf8").replace(/\uFFFD+$/, ""), cut: true };
}

/** A stored event row from before the 1.1.0 fields existed gets their defaults. */
export function normalizeEvent(e: AgentEvent): AgentEvent {
  return { ...e, blockId: e.blockId ?? null, callId: e.callId ?? null, attachments: e.attachments ?? [] };
}

/** A stored agent row from before the 1.1.0 fields existed gets their defaults; a stale-role flag does not outlive the sidecar. */
export function normalizeInfo(i: AgentInfo): AgentInfo {
  return { ...i, nowSince: i.nowSince ?? null, roleStale: false };
}

/** Rows read by one query of an iterator. */
const PAGE_ROWS = 500;

/** The counter that keeps the highest task id ever stored, so a deleted task's id is not issued again. */
export const TASK_COUNTER = "task_id";

export interface CleanupRow {
  id: string;
  at: number;
  runId: string | null;
  trigger: string;
  mode: string;
  trashed: number;
  changed: number;
  savedChars: number;
  undoneAt: number | null;
}

/** One note a cleanup wrote; `before` is null when the cleanup created it. */
export interface CleanupChangeRow {
  cleanupId: string;
  scope: "shared" | "role";
  role: string | null;
  path: string;
  before: string | null;
  after: string;
}

export interface TrashRow {
  id: string;
  kind: "note" | "artifact" | "screenshot";
  scope: "shared" | "role" | null;
  role: string | null;
  path: string;
  body: string | null;
  size: number;
  deletedAt: number;
  by: string;
  reason: string;
  cleanupId: string | null;
  meta: string | null;
}

export interface PinRow {
  kind: "note" | "artifact";
  scope: "shared" | "role" | null;
  role: string | null;
  path: string;
}

export class Store {
  private db: Database;
  private run: { id: string; number: number };
  /** The highest message seq that was stored when the project was opened: the messages above it were written by this sidecar. */
  private openMessageSeq = -1;

  constructor(projectDir: string) {
    const dir = join(projectDir, ".metal");
    mkdirSync(dir, { recursive: true });
    ensureMetalGitignore(dir);
    this.db = new Database(join(dir, "state.db"));
    this.db.exec(`
      PRAGMA journal_mode = WAL;
      CREATE TABLE IF NOT EXISTS runs (id TEXT PRIMARY KEY, started_at TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS agents (run_id TEXT NOT NULL, id TEXT NOT NULL, data TEXT NOT NULL, PRIMARY KEY (run_id, id));
      CREATE TABLE IF NOT EXISTS events (run_id TEXT NOT NULL, agent_id TEXT NOT NULL, seq INTEGER NOT NULL, data TEXT NOT NULL, PRIMARY KEY (run_id, agent_id, seq));
      CREATE TABLE IF NOT EXISTS approvals (run_id TEXT NOT NULL, id TEXT NOT NULL, data TEXT NOT NULL, PRIMARY KEY (run_id, id));
      CREATE TABLE IF NOT EXISTS questions (run_id TEXT NOT NULL, id TEXT NOT NULL, data TEXT NOT NULL, PRIMARY KEY (run_id, id));
      CREATE TABLE IF NOT EXISTS messages (run_id TEXT NOT NULL, seq INTEGER NOT NULL, data TEXT NOT NULL, PRIMARY KEY (run_id, seq));
      -- The ones below belong to the project, not to one run.
      CREATE TABLE IF NOT EXISTS note_access (scope TEXT NOT NULL, role TEXT NOT NULL, path TEXT NOT NULL, kind TEXT NOT NULL, run_id TEXT NOT NULL, agent_id TEXT, agent TEXT NOT NULL, at INTEGER NOT NULL);
      CREATE INDEX IF NOT EXISTS note_access_note ON note_access (scope, role, path);
      CREATE TABLE IF NOT EXISTS note_versions (scope TEXT NOT NULL, role TEXT NOT NULL, path TEXT NOT NULL, at INTEGER NOT NULL, run_id TEXT NOT NULL, agent_id TEXT, agent TEXT NOT NULL, body TEXT NOT NULL);
      CREATE INDEX IF NOT EXISTS note_versions_note ON note_versions (scope, role, path);
      CREATE TABLE IF NOT EXISTS capture_apps (app TEXT PRIMARY KEY, allowed_at INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS always_rules (role TEXT NOT NULL, rule TEXT NOT NULL, created_at INTEGER NOT NULL, PRIMARY KEY (role, rule));
      CREATE TABLE IF NOT EXISTS artifacts (name TEXT PRIMARY KEY, kind TEXT NOT NULL, created_at INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS artifact_access (name TEXT NOT NULL, kind TEXT NOT NULL, run_id TEXT NOT NULL, agent_id TEXT, agent TEXT NOT NULL, at INTEGER NOT NULL);
      CREATE INDEX IF NOT EXISTS artifact_access_name ON artifact_access (name);
      CREATE TABLE IF NOT EXISTS screenshots (
        id TEXT PRIMARY KEY, run_id TEXT NOT NULL, agent_id TEXT NOT NULL, agent TEXT NOT NULL, screen TEXT NOT NULL, title TEXT NOT NULL,
        note TEXT NOT NULL, file TEXT NOT NULL, ref_file TEXT, width INTEGER NOT NULL, height INTEGER NOT NULL, source TEXT NOT NULL,
        status TEXT NOT NULL, verdict_note TEXT NOT NULL, created_at INTEGER NOT NULL, decided_at INTEGER,
        kind TEXT NOT NULL DEFAULT 'screenshot', html_file TEXT, task_ids TEXT NOT NULL DEFAULT '[]'
      );
      CREATE TABLE IF NOT EXISTS screenshot_regions (screenshot_id TEXT NOT NULL, x REAL NOT NULL, y REAL NOT NULL, w REAL NOT NULL, h REAL NOT NULL, text TEXT NOT NULL);
      CREATE INDEX IF NOT EXISTS screenshot_regions_id ON screenshot_regions (screenshot_id);
      CREATE TABLE IF NOT EXISTS tasks (id INTEGER PRIMARY KEY, owner_run TEXT, data TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS counters (name TEXT PRIMARY KEY, value INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS workflow_runs (number INTEGER PRIMARY KEY, id TEXT NOT NULL, status TEXT NOT NULL, data TEXT NOT NULL, results TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS workflow_reviews (name TEXT PRIMARY KEY, hash TEXT NOT NULL, by TEXT NOT NULL, agent_id TEXT NOT NULL, time TEXT NOT NULL, is_new INTEGER NOT NULL, previous TEXT);
      CREATE TABLE IF NOT EXISTS tool_calls (
        run_id TEXT NOT NULL, agent_id TEXT NOT NULL, call_id TEXT NOT NULL, tool TEXT NOT NULL,
        input TEXT NOT NULL, result TEXT, is_error INTEGER NOT NULL DEFAULT 0, truncated INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (run_id, agent_id, call_id)
      );
      CREATE INDEX IF NOT EXISTS tool_calls_call ON tool_calls (agent_id, call_id);
      -- Messages the user sent to an agent that could not take them yet (see AgentSession.queue); one row per agent with a non-empty queue.
      CREATE TABLE IF NOT EXISTS queued_messages (agent_id TEXT PRIMARY KEY, data TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS worktrees (branch TEXT PRIMARY KEY, path TEXT NOT NULL, base TEXT NOT NULL, agent TEXT NOT NULL, run_id TEXT NOT NULL, agent_id TEXT NOT NULL);
      -- Usage (see usage.ts). One row per recorded turn and model; cost is not stored, only the SDK's own cost per row.
      CREATE TABLE IF NOT EXISTS usage_turns (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        result_uuid TEXT,
        run_id TEXT NOT NULL,
        agent_id TEXT NOT NULL,
        agent_name TEXT NOT NULL,
        role TEXT NOT NULL,
        account TEXT NOT NULL,
        workflow TEXT,
        workflow_run TEXT,
        model TEXT NOT NULL,
        canonical_model TEXT,
        at INTEGER NOT NULL,
        day TEXT NOT NULL,
        input INTEGER NOT NULL, output INTEGER NOT NULL,
        cache_read INTEGER NOT NULL, cache_write INTEGER NOT NULL,
        cache_write_1h INTEGER NOT NULL DEFAULT 0,
        web_search INTEGER NOT NULL DEFAULT 0,
        sdk_cost_micro INTEGER,
        sdk_basis TEXT,
        duration_ms INTEGER,
        kind TEXT NOT NULL DEFAULT 'turn',
        turn_n INTEGER NOT NULL DEFAULT 0,
        UNIQUE (result_uuid, model)
      );
      CREATE INDEX IF NOT EXISTS usage_turns_day ON usage_turns (day);
      CREATE INDEX IF NOT EXISTS usage_turns_agent ON usage_turns (agent_id);
      CREATE INDEX IF NOT EXISTS usage_turns_run ON usage_turns (run_id);
      CREATE TABLE IF NOT EXISTS usage_cursor (agent_id TEXT PRIMARY KEY, turns INTEGER NOT NULL, models TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS usage_minutes (run_id TEXT NOT NULL, minute INTEGER NOT NULL, tokens INTEGER NOT NULL, PRIMARY KEY (run_id, minute));
      -- Lines changed (see lines.ts).
      CREATE TABLE IF NOT EXISTS line_commits (
        hash TEXT PRIMARY KEY, kind TEXT NOT NULL,
        run_id TEXT, agent_id TEXT, agent_name TEXT, role TEXT, branch TEXT,
        at INTEGER NOT NULL, day TEXT NOT NULL,
        added INTEGER NOT NULL, removed INTEGER NOT NULL, files INTEGER NOT NULL,
        subject TEXT NOT NULL, is_merge INTEGER NOT NULL DEFAULT 0
      );
      CREATE INDEX IF NOT EXISTS line_commits_day ON line_commits (day);
      CREATE TABLE IF NOT EXISTS line_edits (
        id INTEGER PRIMARY KEY AUTOINCREMENT, run_id TEXT NOT NULL, agent_id TEXT NOT NULL, agent_name TEXT NOT NULL, role TEXT NOT NULL,
        path TEXT NOT NULL, added INTEGER NOT NULL, removed INTEGER NOT NULL, at INTEGER NOT NULL, day TEXT NOT NULL
      );
      CREATE TABLE IF NOT EXISTS line_stats (
        branch TEXT PRIMARY KEY, run_id TEXT NOT NULL, agent_id TEXT NOT NULL, agent_name TEXT NOT NULL, role TEXT NOT NULL, base TEXT NOT NULL,
        added INTEGER NOT NULL, removed INTEGER NOT NULL, files INTEGER NOT NULL, commits INTEGER NOT NULL, updated_at INTEGER NOT NULL, final INTEGER NOT NULL DEFAULT 0
      );
      CREATE TABLE IF NOT EXISTS trash (
        id TEXT PRIMARY KEY, kind TEXT NOT NULL, scope TEXT, role TEXT NOT NULL DEFAULT '', path TEXT NOT NULL, body TEXT, size INTEGER NOT NULL,
        deleted_at INTEGER NOT NULL, by TEXT NOT NULL, reason TEXT NOT NULL, cleanup_id TEXT, meta TEXT
      );
      CREATE TABLE IF NOT EXISTS pins (
        kind TEXT NOT NULL, scope TEXT NOT NULL DEFAULT '', role TEXT NOT NULL DEFAULT '', path TEXT NOT NULL, PRIMARY KEY (kind, scope, role, path)
      );
      CREATE TABLE IF NOT EXISTS cleanups (
        id TEXT PRIMARY KEY, at INTEGER NOT NULL, run_id TEXT, trigger TEXT NOT NULL, mode TEXT NOT NULL, trashed INTEGER NOT NULL,
        changed INTEGER NOT NULL, saved_chars INTEGER NOT NULL, undone_at INTEGER
      );
      CREATE TABLE IF NOT EXISTS cleanup_changes (
        cleanup_id TEXT NOT NULL, scope TEXT NOT NULL, role TEXT NOT NULL DEFAULT '', path TEXT NOT NULL, before TEXT, after TEXT NOT NULL
      );
    `);
    const runColumns = this.db.query("PRAGMA table_info(runs)").all() as { name: string }[];
    if (!runColumns.some((c) => c.name === "title")) this.db.exec("ALTER TABLE runs ADD COLUMN title TEXT");
    const columns = this.db.query("PRAGMA table_info(workflow_runs)").all() as { name: string }[];
    if (!columns.some((c) => c.name === "reported")) this.db.exec("ALTER TABLE workflow_runs ADD COLUMN reported TEXT NOT NULL DEFAULT '{}'");
    const worktreeColumns = this.db.query("PRAGMA table_info(worktrees)").all() as { name: string }[];
    if (!worktreeColumns.some((c) => c.name === "fork_sha")) this.db.exec("ALTER TABLE worktrees ADD COLUMN fork_sha TEXT");
    for (const [name, def] of [["removed_at", "INTEGER"], ["head_sha", "TEXT"], ["setup_paths", "TEXT"], ["parent", "TEXT"], ["kind", "TEXT"], ["integrated", "TEXT"]] as const) {
      if (!worktreeColumns.some((c) => c.name === name)) this.db.exec(`ALTER TABLE worktrees ADD COLUMN ${name} ${def}`);
    }
    const shotColumns = this.db.query("PRAGMA table_info(screenshots)").all() as { name: string }[];
    for (const [name, def] of [["kind", "TEXT NOT NULL DEFAULT 'screenshot'"], ["html_file", "TEXT"], ["task_ids", "TEXT NOT NULL DEFAULT '[]'"]] as const) {
      if (!shotColumns.some((c) => c.name === name)) this.db.exec(`ALTER TABLE screenshots ADD COLUMN ${name} ${def}`);
    }
    const taskColumns = this.db.query("PRAGMA table_info(tasks)").all() as { name: string }[];
    for (const name of ["needs_design", "design_skipped"]) {
      if (!taskColumns.some((c) => c.name === name)) this.db.exec(`ALTER TABLE tasks ADD COLUMN ${name} INTEGER NOT NULL DEFAULT 0`);
    }
    const statColumns = this.db.query("PRAGMA table_info(line_stats)").all() as { name: string }[];
    if (!statColumns.some((c) => c.name === "stale")) {
      this.db.exec("ALTER TABLE line_stats ADD COLUMN stale INTEGER NOT NULL DEFAULT 0");
      // Figures written before the lines were counted from the fork commit may be wrong: they are sent as stale until measured again.
      this.db.exec("UPDATE line_stats SET stale = 1");
    }
    for (const [name, def] of [["count_from", "TEXT"], ["banked_added", "INTEGER NOT NULL DEFAULT 0"], ["banked_removed", "INTEGER NOT NULL DEFAULT 0"], ["banked_files", "INTEGER NOT NULL DEFAULT 0"], ["bank_moves", "INTEGER NOT NULL DEFAULT 0"]] as const) {
      if (!statColumns.some((c) => c.name === name)) this.db.exec(`ALTER TABLE line_stats ADD COLUMN ${name} ${def}`);
    }
    repairStrayRuns(this.db);
    this.run = this.pickRun();
    this.openMessageSeq = this.maxMessageSeq();
  }

  /** The run the sidecar is in: the latest run when its Master is still resumable, else a new one (also after each "New session"). */
  get runId(): string {
    return this.run.id;
  }

  get runNumber(): number {
    return this.run.number;
  }

  /**
   * A run belongs to a session, not to an app launch. The latest run is continued when its Master (the newest root agent of
   * the role `master`) is not closed: it was open when the app quit, so it comes back interrupted and can be resumed. It is also
   * reused when nothing was ever stored in it (an open that sent nothing). Otherwise (its Master is done, stopped or failed)
   * a new, empty run starts: opening the project shows no session, and the next message starts a Master in it.
   */
  private pickRun(): { id: string; number: number } {
    // A run without any agent (left by a start that sent nothing) does not count as the session: the run of the newest agent does.
    const withAgents = this.db.query("SELECT run_id FROM agents").all() as { run_id: string }[];
    const newest = withAgents.map((r) => r.run_id).sort((a, b) => runNumber(b) - runNumber(a))[0];
    if (newest && this.hasResumableMaster(newest)) return { id: newest, number: runNumber(newest) };
    const latest = this.db.query("SELECT id FROM runs ORDER BY CAST(SUBSTR(id, 5) AS INTEGER) DESC LIMIT 1").get() as { id: string } | null;
    if (latest && this.isUnused(latest.id)) return { id: latest.id, number: runNumber(latest.id) };
    return this.insertRun();
  }

  /** The newest root Master stored in the run is neither done, failed nor stopped. */
  private hasResumableMaster(runId: string): boolean {
    const rows = this.db.query("SELECT id, data FROM agents WHERE run_id = ?").all(runId) as { id: string; data: string }[];
    let newest: { order: number; closed: boolean } | null = null;
    for (const r of rows) {
      let info: AgentInfo;
      try {
        info = JSON.parse(r.data) as AgentInfo;
      } catch {
        continue;
      }
      if (info.role !== "master" || info.parentId) continue;
      const order = agentOrder(presentAgentId(info.id, runId));
      if (!newest || order > newest.order) newest = { order, closed: info.status === "done" || info.status === "error" || info.status === "stopped" };
    }
    return newest !== null && !newest.closed;
  }

  /** Nothing was stored for the run: no agent, no message, no usage. */
  private isUnused(runId: string): boolean {
    const has = (table: string) => this.db.query(`SELECT 1 FROM ${table} WHERE run_id = ? LIMIT 1`).get(runId) !== null;
    return !(has("agents") || has("messages") || has("usage_turns"));
  }

  /** The highest number after the last dot in the stored ids of a run (`ap2.7` and `q2.7` give 7); 0 without any. */
  highestId(table: "approvals" | "questions", runId: string): number {
    const rows = this.db.query(`SELECT id FROM ${table} WHERE run_id = ?`).all(runId) as { id: string }[];
    return rows.reduce((n, r) => Math.max(n, Number(r.id.slice(r.id.lastIndexOf(".") + 1)) || 0), 0);
  }

  private insertRun(): { id: string; number: number } {
    const n = (this.db.query("SELECT MAX(CAST(SUBSTR(id, 5) AS INTEGER)) AS n FROM runs").get() as { n: number | null }).n ?? 0;
    const run = { id: `run-${n + 1}`, number: n + 1 };
    this.db.query("INSERT INTO runs (id, started_at) VALUES (?, ?)").run(run.id, new Date().toISOString());
    return run;
  }

  /** Ends the current run and starts the next one: what is written from now on belongs to it. The earlier run stays as it was. */
  startRun(): { id: string; number: number } {
    this.run = this.insertRun();
    return this.run;
  }

  /** The database, for the usage and lines modules that keep their own tables in it. */
  get database(): Database {
    return this.db;
  }

  /** Names the run after the first line of the first message to Master (cut to 60 characters). Only the first call of a run has an effect. */
  setRunTitleOnce(text: string) {
    const title = (text.split("\n").find((l) => l.trim() !== "") ?? "").trim().slice(0, 60);
    if (title) this.db.query("UPDATE runs SET title = ? WHERE id = ? AND title IS NULL").run(title, this.runId);
  }

  /** The start of a run (UTC ISO text as stored) and its title; null for a run that is not stored. */
  runRow(runId: string): { startedAt: string; title: string | null } | null {
    const r = this.db.query("SELECT started_at, title FROM runs WHERE id = ?").get(runId) as { started_at: string; title: string | null } | null;
    return r ? { startedAt: r.started_at, title: r.title } : null;
  }

  /** Every run of the project: id, start and title. */
  allRuns(): { id: string; startedAt: string; title: string | null }[] {
    const rows = this.db.query("SELECT id, started_at, title FROM runs").all() as { id: string; started_at: string; title: string | null }[];
    return rows.map((r) => ({ id: r.id, startedAt: r.started_at, title: r.title }));
  }

  /** The row stays with the run that created the agent, also when a later run resumes it. */
  saveAgent(agent: AgentInfo, resume?: ResumeData) {
    this.db
      .query("INSERT OR REPLACE INTO agents (run_id, id, data) VALUES (?, ?, ?)")
      .run(agent.run ?? this.runId, agent.id, JSON.stringify(resume ? { ...agent, resume } : agent));
  }

  private agentRow(runId: string, data: string): StoredAgent {
    const raw = JSON.parse(data);
    const { resume, ...rest } = raw;
    const info = rest as AgentInfo;
    info.id = presentAgentId(info.id, runId);
    info.parentId = presentAgentId(info.parentId ?? null, runId);
    info.run = info.run ?? runId;
    info.createdAt = info.createdAt ?? null;
    return { info: normalizeInfo(info), resume: resume ?? null };
  }

  /** Runs that have stored agents, newest first. The current run is among them when it continues one. */
  private storedRuns(): string[] {
    const rows = this.db.query("SELECT DISTINCT run_id FROM agents").all() as { run_id: string }[];
    return rows.map((r) => r.run_id).sort((a, b) => runNumber(b) - runNumber(a));
  }

  /**
   * The agents of the `runs` most recent runs that have any (the current one too, when it continues a run), oldest first, then the ancestors of those that
   * are in older runs. A row stored with an old id and one stored with a new id for the same agent are one agent.
   */
  loadAgents(runs: number): StoredAgent[] {
    const found = new Map<string, StoredAgent>();
    const add = (runId: string, data: string, id: string) => {
      const a = this.agentRow(runId, data);
      // Prefer the row written with the new id: it is the later one.
      if (!found.has(a.info.id) || id.includes(".")) found.set(a.info.id, a);
    };
    const query = this.db.query("SELECT id, data FROM agents WHERE run_id = ?");
    for (const run of this.storedRuns().slice(0, runs)) for (const r of query.all(run) as { id: string; data: string }[]) add(run, r.data, r.id);
    for (;;) {
      const missing = [...found.values()].map((a) => a.info.parentId).find((p): p is string => p !== null && !found.has(p));
      if (!missing) break;
      const row = this.loadAgent(missing);
      if (!row) break;
      found.set(row.info.id, row);
    }
    return [...found.values()].sort((a, b) => agentOrder(a.info.id) - agentOrder(b.info.id));
  }

  private loadAgent(id: string): StoredAgent | null {
    const m = /^a(\d+)\.(\d+)$/.exec(id);
    if (!m) return null;
    const run = `run-${m[1]}`;
    const r = this.db.query("SELECT data FROM agents WHERE run_id = ? AND id IN (?, ?) ORDER BY id DESC").get(run, id, `a${m[2]}`) as { data: string } | null;
    return r ? this.agentRow(run, r.data) : null;
  }

  /** The stored events of an agent (every run it had events in), in order, with the agent id as it is presented. */
  eventsOf(agentId: string): AgentEvent[] {
    const m = /^a(\d+)\.(\d+)$/.exec(agentId);
    const rows = (
      m
        ? this.db.query("SELECT data FROM events WHERE agent_id = ? OR (run_id = ? AND agent_id = ?) ORDER BY seq").all(agentId, `run-${m[1]}`, `a${m[2]}`)
        : this.db.query("SELECT data FROM events WHERE agent_id = ? ORDER BY seq").all(agentId)
    ) as { data: string }[];
    return rows.map((r) => normalizeEvent({ ...(JSON.parse(r.data) as AgentEvent), agentId }));
  }

  /**
   * Every stored transcript line of every run, newest first (by insertion), read in pages of `PAGE_ROWS` so no statement stays
   * open between the turns of the event loop. Ids are presented like `eventsOf` does. For the palette search.
   */
  *iterateEvents(): Generator<AgentEvent> {
    const page = this.db.query("SELECT rowid AS rid, run_id, agent_id, data FROM events WHERE rowid < ? ORDER BY rowid DESC LIMIT ?");
    let before = Number.MAX_SAFE_INTEGER;
    for (;;) {
      const rows = page.all(before, PAGE_ROWS) as { rid: number; run_id: string; agent_id: string; data: string }[];
      for (const r of rows) {
        let e: AgentEvent;
        try {
          e = JSON.parse(r.data) as AgentEvent;
        } catch {
          continue; // an unreadable row is not a hit
        }
        yield normalizeEvent({ ...e, agentId: presentAgentId(r.agent_id, r.run_id) });
      }
      if (rows.length < PAGE_ROWS) return;
      before = rows[rows.length - 1]!.rid;
    }
  }

  /**
   * Every stored message, newest first in the order `loadMessages` uses (runs by number, then seq), paged by run and seq.
   * `stored` is the seq as stored; `earlierRank` counts the messages the app holds as earlier ones from the newest (0, 1, ...):
   * those of the current run stored when the project was opened (a run this sidecar continues). -1 for the ones written since,
   * -2 for the ones of another run: the app holds only the current run's messages.
   */
  *iterateMessages(): Generator<{ message: Message; stored: number; earlierRank: number }> {
    const runs = (this.db.query("SELECT DISTINCT run_id FROM messages").all() as { run_id: string }[]).map((r) => r.run_id).sort((a, b) => runNumber(b) - runNumber(a));
    const page = this.db.query("SELECT seq, data FROM messages WHERE run_id = ? AND seq < ? ORDER BY seq DESC LIMIT ?");
    let rank = 0;
    for (const run of runs) {
      let before = Number.MAX_SAFE_INTEGER;
      for (;;) {
        const rows = page.all(run, before, PAGE_ROWS) as { seq: number; data: string }[];
        for (const r of rows) {
          let m: Message;
          try {
            m = JSON.parse(r.data) as Message;
          } catch {
            continue;
          }
          const current = run === this.runId;
          const mine = current && r.seq > this.openMessageSeq;
          yield { message: { ...m, fromId: presentAgentId(m.fromId, run), toId: presentAgentId(m.toId, run) }, stored: r.seq, earlierRank: mine ? -1 : current ? rank++ : -2 };
        }
        if (rows.length < PAGE_ROWS) break;
        before = rows[rows.length - 1]!.seq;
      }
    }
  }

  /** The name of every stored agent by its presented id (every run). */
  agentNames(): Map<string, string> {
    const rows = this.db.query("SELECT run_id, id, json_extract(data, '$.name') AS name FROM agents").all() as { run_id: string; id: string; name: string | null }[];
    const names = new Map<string, string>();
    for (const r of rows) if (r.name) names.set(presentAgentId(r.id, r.run_id), r.name);
    return names;
  }

  /** The highest stored seq of an agent's events; 0 without any. */
  maxEventSeq(agentId: string): number {
    const m = /^a(\d+)\.(\d+)$/.exec(agentId);
    const r = (
      m
        ? this.db.query("SELECT MAX(seq) AS n FROM events WHERE agent_id = ? OR (run_id = ? AND agent_id = ?)").get(agentId, `run-${m[1]}`, `a${m[2]}`)
        : this.db.query("SELECT MAX(seq) AS n FROM events WHERE agent_id = ?").get(agentId)
    ) as { n: number | null };
    return r.n ?? 0;
  }

  saveEvent(entry: AgentEvent) {
    this.db
      .query("INSERT OR REPLACE INTO events (run_id, agent_id, seq, data) VALUES (?, ?, ?, ?)")
      .run(this.runId, entry.agentId, entry.seq, JSON.stringify(entry));
  }

  /** A tool call as the model made it: the input is saved at once, the result when it arrives (`finishToolCall`). */
  saveToolCall(agentId: string, callId: string, tool: string, input: string) {
    const c = capText(input);
    this.db
      .query("INSERT OR REPLACE INTO tool_calls (run_id, agent_id, call_id, tool, input, result, is_error, truncated) VALUES (?, ?, ?, ?, ?, NULL, 0, ?)")
      .run(this.runId, agentId, callId, tool, c.text, c.cut ? 1 : 0);
  }

  /** The result of a call `saveToolCall` stored. A result with no stored call (the call predates the table) is ignored. */
  finishToolCall(agentId: string, callId: string, result: string, isError: boolean) {
    const c = capText(result);
    this.db
      .query("UPDATE tool_calls SET result = ?, is_error = ?, truncated = truncated OR ? WHERE agent_id = ? AND call_id = ? AND run_id = ?")
      .run(c.text, isError ? 1 : 0, c.cut ? 1 : 0, agentId, callId, this.runId);
  }

  toolCall(agentId: string, callId: string): ToolDetail | null {
    const r = this.db.query("SELECT tool, input, result, is_error, truncated FROM tool_calls WHERE agent_id = ? AND call_id = ? ORDER BY rowid DESC LIMIT 1").get(agentId, callId) as
      | { tool: string; input: string; result: string | null; is_error: number; truncated: number }
      | null;
    return r ? { tool: r.tool, input: r.input, result: r.result, isError: r.is_error === 1, truncated: r.truncated === 1 } : null;
  }

  /** Replaces the waiting messages of an agent; an empty list removes the row. */
  saveQueue(agentId: string, items: readonly QueuedMessage[]) {
    if (items.length === 0) this.db.query("DELETE FROM queued_messages WHERE agent_id = ?").run(agentId);
    else this.db.query("INSERT OR REPLACE INTO queued_messages (agent_id, data) VALUES (?, ?)").run(agentId, JSON.stringify(items));
  }

  /** The waiting messages of every agent that has some, by agent id. */
  loadQueues(): Map<string, QueuedMessage[]> {
    const rows = this.db.query("SELECT agent_id, data FROM queued_messages").all() as { agent_id: string; data: string }[];
    const out = new Map<string, QueuedMessage[]>();
    for (const r of rows) {
      try {
        out.set(r.agent_id, JSON.parse(r.data) as QueuedMessage[]);
      } catch {
        // an unreadable row waits for nobody
      }
    }
    return out;
  }

  saveApproval(approval: Approval) {
    this.db.query("INSERT OR REPLACE INTO approvals (run_id, id, data) VALUES (?, ?, ?)").run(this.runId, approval.id, JSON.stringify(approval));
  }

  saveAlwaysRule(role: string, rule: string) {
    this.db.query("INSERT OR IGNORE INTO always_rules (role, rule, created_at) VALUES (?, ?, ?)").run(role, rule, Date.now());
  }

  deleteAlwaysRule(role: string, rule: string) {
    this.db.query("DELETE FROM always_rules WHERE role = ? AND rule = ?").run(role, rule);
  }

  /** The rules the user allowed "always" per role, oldest first. */
  alwaysRules(): Map<string, string[]> {
    const out = new Map<string, string[]>();
    const rows = this.db.query("SELECT role, rule FROM always_rules ORDER BY created_at, rowid").all() as { role: string; rule: string }[];
    for (const r of rows) out.set(r.role, [...(out.get(r.role) ?? []), r.rule]);
    return out;
  }

  /** Apps whose windows agents may capture without asking ("allow always"); the key is the lower-cased name without ".app". */
  allowCaptureApp(app: string) {
    this.db.query("INSERT OR IGNORE INTO capture_apps (app, allowed_at) VALUES (?, ?)").run(app, Date.now());
  }

  revokeCaptureApp(app: string) {
    this.db.query("DELETE FROM capture_apps WHERE app = ?").run(app);
  }

  captureApps(): string[] {
    return (this.db.query("SELECT app FROM capture_apps ORDER BY allowed_at, rowid").all() as { app: string }[]).map((r) => r.app);
  }

  saveQuestion(question: Question) {
    this.db.query("INSERT OR REPLACE INTO questions (run_id, id, data) VALUES (?, ?, ?)").run(this.runId, question.id, JSON.stringify(question));
  }

  saveMessage(message: Message) {
    this.db.query("INSERT OR REPLACE INTO messages (run_id, seq, data) VALUES (?, ?, ?)").run(this.runId, message.seq, JSON.stringify(message));
  }

  /** The `limit` newest messages of one run, oldest first, ids mapped. Rows of other runs stay in the database and are not read. */
  loadMessages(limit: number, runId: string): Message[] {
    const rows = this.db.query("SELECT run_id, data FROM messages WHERE run_id = ? ORDER BY seq DESC LIMIT ?").all(runId, limit) as { run_id: string; data: string }[];
    return rows
      .reverse()
      .map((r) => {
        const m = JSON.parse(r.data) as Message;
        return { ...m, fromId: presentAgentId(m.fromId, r.run_id), toId: presentAgentId(m.toId, r.run_id) };
      });
  }

  /** The highest stored message seq of any run; -1 without messages. */
  maxMessageSeq(): number {
    return (this.db.query("SELECT MAX(seq) AS n FROM messages").get() as { n: number | null }).n ?? -1;
  }

  recordAccess(row: AccessRow) {
    this.db
      .query("INSERT INTO note_access (scope, role, path, kind, run_id, agent_id, agent, at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
      .run(row.scope, row.role ?? "", row.path, row.kind, row.runId, row.agentId, row.agent, row.at);
  }

  /** Every recorded read and write, of every run. */
  allAccess(): AccessRow[] {
    const rows = this.db.query("SELECT scope, role, path, kind, run_id, agent_id, agent, at FROM note_access").all() as any[];
    return rows.map((r) => ({ scope: r.scope, role: r.role === "" ? null : r.role, path: r.path, kind: r.kind, runId: r.run_id, agentId: r.agent_id, agent: r.agent, at: r.at }));
  }

  /**
   * Stores a version of a note unless its body equals the latest stored one (then returns false).
   * Keeps at most `keep` per note; the oldest go first.
   */
  addNoteVersion(row: Omit<NoteVersionRow, "runId">, keep: number): boolean {
    const role = row.role ?? "";
    const latest = this.db.query("SELECT body FROM note_versions WHERE scope = ? AND role = ? AND path = ? ORDER BY rowid DESC LIMIT 1").get(row.scope, role, row.path) as { body: string } | null;
    if (latest && latest.body === row.body) return false;
    this.db
      .query("INSERT INTO note_versions (scope, role, path, at, run_id, agent_id, agent, body) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
      .run(row.scope, role, row.path, row.at, this.runId, row.agentId, row.agent, row.body);
    this.db
      .query("DELETE FROM note_versions WHERE scope = ? AND role = ? AND path = ? AND rowid NOT IN (SELECT rowid FROM note_versions WHERE scope = ? AND role = ? AND path = ? ORDER BY rowid DESC LIMIT ?)")
      .run(row.scope, role, row.path, row.scope, role, row.path, keep);
    return true;
  }

  /** The stored versions of one note, newest first. */
  noteVersions(scope: string, role: string | null, path: string): NoteVersionRow[] {
    const rows = this.db.query("SELECT at, run_id, agent_id, agent, body FROM note_versions WHERE scope = ? AND role = ? AND path = ? ORDER BY rowid DESC").all(scope, role ?? "", path) as any[];
    return rows.map((r) => ({ scope: scope as NoteVersionRow["scope"], role, path, at: r.at, runId: r.run_id, agentId: r.agent_id, agent: r.agent, body: r.body }));
  }

  /** Creates the index row of an artifact, or changes its kind (the creation time of an existing row stays). */
  saveArtifact(row: ArtifactRow) {
    this.db
      .query("INSERT INTO artifacts (name, kind, created_at) VALUES (?, ?, ?) ON CONFLICT(name) DO UPDATE SET kind = excluded.kind")
      .run(row.name, row.kind, row.createdAt);
  }

  allArtifacts(): ArtifactRow[] {
    const rows = this.db.query("SELECT name, kind, created_at FROM artifacts").all() as any[];
    return rows.map((r) => ({ name: r.name, kind: r.kind, createdAt: r.created_at }));
  }

  /** Forgets an artifact whose file is gone: its row and its reads and writes. */
  deleteArtifact(name: string) {
    this.db.query("DELETE FROM artifacts WHERE name = ?").run(name);
    this.db.query("DELETE FROM artifact_access WHERE name = ?").run(name);
  }

  saveScreenshot(r: ScreenshotRow) {
    this.db
      .query(
        `INSERT OR REPLACE INTO screenshots (id, run_id, agent_id, agent, screen, title, note, file, ref_file, width, height, source, status, verdict_note, created_at, decided_at, kind, html_file, task_ids)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
      )
      .run(r.id, r.runId, r.agentId, r.agent, r.screen, r.title, r.note, r.file, r.refFile, r.width, r.height, r.source, r.status, r.verdictNote, r.createdAt, r.decidedAt, r.kind, r.htmlFile, JSON.stringify(r.taskIds));
  }

  private screenshotFrom(r: any): ScreenshotRow {
    return {
      id: r.id, runId: r.run_id, agentId: r.agent_id, agent: r.agent, screen: r.screen, title: r.title, note: r.note, file: r.file,
      refFile: r.ref_file ?? null, width: r.width, height: r.height, source: r.source, status: r.status, verdictNote: r.verdict_note,
      createdAt: r.created_at, decidedAt: r.decided_at ?? null,
      kind: r.kind === "mockup" ? "mockup" : "screenshot", htmlFile: r.html_file ?? null, taskIds: parseIds(r.task_ids),
    };
  }

  allScreenshots(): ScreenshotRow[] {
    return (this.db.query("SELECT * FROM screenshots ORDER BY created_at DESC, rowid DESC").all() as any[]).map((r) => this.screenshotFrom(r));
  }

  getScreenshot(id: string): ScreenshotRow | null {
    const r = this.db.query("SELECT * FROM screenshots WHERE id = ?").get(id) as any;
    return r ? this.screenshotFrom(r) : null;
  }

  deleteScreenshot(id: string) {
    this.db.query("DELETE FROM screenshots WHERE id = ?").run(id);
    this.db.query("DELETE FROM screenshot_regions WHERE screenshot_id = ?").run(id);
  }

  setScreenshotRegions(id: string, regions: Omit<ScreenshotRegionRow, "screenshotId">[]) {
    this.db.query("DELETE FROM screenshot_regions WHERE screenshot_id = ?").run(id);
    const ins = this.db.query("INSERT INTO screenshot_regions (screenshot_id, x, y, w, h, text) VALUES (?, ?, ?, ?, ?, ?)");
    for (const g of regions) ins.run(id, g.x, g.y, g.w, g.h, g.text);
  }

  allScreenshotRegions(): ScreenshotRegionRow[] {
    const rows = this.db.query("SELECT screenshot_id, x, y, w, h, text FROM screenshot_regions ORDER BY rowid").all() as any[];
    return rows.map((r) => ({ screenshotId: r.screenshot_id, x: r.x, y: r.y, w: r.w, h: r.h, text: r.text }));
  }

  addTrash(row: TrashRow): void {
    this.db
      .query("INSERT INTO trash (id, kind, scope, role, path, body, size, deleted_at, by, reason, cleanup_id, meta) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)")
      .run(row.id, row.kind, row.scope, row.role ?? "", row.path, row.body, row.size, row.deletedAt, row.by, row.reason, row.cleanupId, row.meta);
  }

  private trashRows(where: string, ...args: (string | number)[]): TrashRow[] {
    const rows = this.db.query(`SELECT * FROM trash ${where} ORDER BY deleted_at DESC, rowid DESC`).all(...args) as any[];
    return rows.map((r) => ({
      id: r.id, kind: r.kind, scope: r.scope, role: r.role === "" ? null : r.role, path: r.path, body: r.body, size: r.size,
      deletedAt: r.deleted_at, by: r.by, reason: r.reason, cleanupId: r.cleanup_id, meta: r.meta,
    }));
  }

  /** Everything in the trash, newest first. */
  allTrash(): TrashRow[] {
    return this.trashRows("");
  }

  getTrash(id: string): TrashRow | null {
    return this.trashRows("WHERE id = ?", id)[0] ?? null;
  }

  removeTrash(id: string): void {
    this.db.query("DELETE FROM trash WHERE id = ?").run(id);
  }

  /** Rows deleted strictly before `at` (milliseconds). */
  trashBefore(at: number): TrashRow[] {
    return this.trashRows("WHERE deleted_at < ?", at);
  }

  trashByCleanup(cleanupId: string): TrashRow[] {
    return this.trashRows("WHERE cleanup_id = ?", cleanupId);
  }

  addCleanup(row: CleanupRow): void {
    this.db
      .query("INSERT INTO cleanups (id, at, run_id, trigger, mode, trashed, changed, saved_chars, undone_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)")
      .run(row.id, row.at, row.runId, row.trigger, row.mode, row.trashed, row.changed, row.savedChars, row.undoneAt);
  }

  getCleanup(id: string): CleanupRow | null {
    const r = this.db.query("SELECT * FROM cleanups WHERE id = ?").get(id) as any;
    if (!r) return null;
    return { id: r.id, at: r.at, runId: r.run_id, trigger: r.trigger, mode: r.mode, trashed: r.trashed, changed: r.changed, savedChars: r.saved_chars, undoneAt: r.undone_at };
  }

  markCleanupUndone(id: string, at: number): void {
    this.db.query("UPDATE cleanups SET undone_at = ? WHERE id = ?").run(at, id);
  }

  addCleanupChange(row: CleanupChangeRow): void {
    this.db
      .query("INSERT INTO cleanup_changes (cleanup_id, scope, role, path, before, after) VALUES (?, ?, ?, ?, ?, ?)")
      .run(row.cleanupId, row.scope, row.role ?? "", row.path, row.before, row.after);
  }

  cleanupChanges(id: string): CleanupChangeRow[] {
    const rows = this.db.query("SELECT * FROM cleanup_changes WHERE cleanup_id = ? ORDER BY rowid").all(id) as any[];
    return rows.map((r) => ({ cleanupId: r.cleanup_id, scope: r.scope, role: r.role === "" ? null : r.role, path: r.path, before: r.before, after: r.after }));
  }

  /** Deletes cleanups older than `before` (milliseconds) with their changes; returns how many. */
  pruneCleanups(before: number): number {
    this.db.query("DELETE FROM cleanup_changes WHERE cleanup_id IN (SELECT id FROM cleanups WHERE at < ?)").run(before);
    return this.db.query("DELETE FROM cleanups WHERE at < ?").run(before).changes;
  }

  setPin(pin: PinRow, pinned: boolean): void {
    const args = [pin.kind, pin.scope ?? "", pin.role ?? "", pin.path];
    if (pinned) this.db.query("INSERT OR IGNORE INTO pins (kind, scope, role, path) VALUES (?, ?, ?, ?)").run(...args);
    else this.db.query("DELETE FROM pins WHERE kind = ? AND scope = ? AND role = ? AND path = ?").run(...args);
  }

  allPins(): PinRow[] {
    const rows = this.db.query("SELECT kind, scope, role, path FROM pins").all() as any[];
    return rows.map((r) => ({ kind: r.kind, scope: r.scope === "" ? null : r.scope, role: r.role === "" ? null : r.role, path: r.path }));
  }

  recordArtifactAccess(row: ArtifactAccessRow) {
    this.db
      .query("INSERT INTO artifact_access (name, kind, run_id, agent_id, agent, at) VALUES (?, ?, ?, ?, ?, ?)")
      .run(row.name, row.kind, row.runId, row.agentId, row.agent, row.at);
  }

  /** Every recorded read and write of artifacts, of every run. */
  allArtifactAccess(): ArtifactAccessRow[] {
    const rows = this.db.query("SELECT name, kind, run_id, agent_id, agent, at FROM artifact_access").all() as any[];
    return rows.map((r) => ({ name: r.name, kind: r.kind, runId: r.run_id, agentId: r.agent_id, agent: r.agent, at: r.at }));
  }

  saveTask(stored: StoredTask) {
    this.db
      .query("INSERT OR REPLACE INTO tasks (id, owner_run, data, needs_design, design_skipped) VALUES (?, ?, ?, ?, ?)")
      .run(stored.task.id, stored.ownerRun, JSON.stringify(stored.task), stored.task.needsDesign ? 1 : 0, stored.designSkipped ? 1 : 0);
    this.raiseCounter(TASK_COUNTER, stored.task.id);
  }

  /** A named high-water mark that must survive deletions, for example the highest task id ever issued (`task_id`). 0 when never set. */
  counter(name: string): number {
    const row = this.db.query("SELECT value FROM counters WHERE name = ?").get(name) as { value: number } | null;
    return row?.value ?? 0;
  }

  /** Raises the counter; a lower value is ignored. */
  raiseCounter(name: string, value: number) {
    this.db.query("INSERT INTO counters (name, value) VALUES (?, ?) ON CONFLICT(name) DO UPDATE SET value = MAX(value, excluded.value)").run(name, value);
  }

  deleteTask(id: number) {
    this.db.query("DELETE FROM tasks WHERE id = ?").run(id);
  }

  loadTasks(): StoredTask[] {
    const rows = this.db.query("SELECT owner_run, data, needs_design, design_skipped FROM tasks ORDER BY id").all() as { owner_run: string | null; data: string; needs_design: number; design_skipped: number }[];
    return rows.map((r) => {
      const task = JSON.parse(r.data) as StoredTask["task"];
      if (r.owner_run) task.ownerId = presentAgentId(task.ownerId, r.owner_run);
      task.needsDesign = r.needs_design === 1;
      return { task, ownerRun: r.owner_run, designSkipped: r.design_skipped === 1 };
    });
  }

  saveWorktree(w: WorktreeRow) {
    this.db
      .query("INSERT OR REPLACE INTO worktrees (branch, path, base, agent, run_id, agent_id, fork_sha, removed_at, head_sha, setup_paths, parent, kind, integrated) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)")
      .run(w.branch, w.path, w.base, w.agent, w.runId, w.agentId, w.forkSha ?? null, w.removedAt ?? null, w.headSha ?? null, w.setupPaths && w.setupPaths.length > 0 ? JSON.stringify(w.setupPaths) : null, w.parent ?? null, w.kind === "feature" ? "feature" : null, w.integrated ?? null);
  }

  deleteWorktree(branch: string) {
    this.db.query("DELETE FROM worktrees WHERE branch = ?").run(branch);
  }

  loadWorktrees(): WorktreeRow[] {
    const rows = this.db.query("SELECT branch, path, base, agent, run_id, agent_id, fork_sha, removed_at, head_sha, setup_paths, parent, kind, integrated FROM worktrees").all() as any[];
    return rows.map((r) => ({
      branch: r.branch,
      path: r.path,
      base: r.base,
      agent: r.agent,
      runId: r.run_id,
      agentId: presentAgentId(r.agent_id as string, r.run_id),
      ...(r.fork_sha ? { forkSha: r.fork_sha as string } : {}),
      ...(typeof r.removed_at === "number" ? { removedAt: r.removed_at as number } : {}),
      ...(r.head_sha ? { headSha: r.head_sha as string } : {}),
      ...(r.setup_paths ? { setupPaths: parseSetupPaths(r.setup_paths as string) } : {}),
      ...(r.parent ? { parent: r.parent as string } : {}),
      ...(r.kind === "feature" ? { kind: "feature" as const } : {}),
      ...(r.integrated === "merged" || r.integrated === "conflict" ? { integrated: r.integrated as "merged" | "conflict" } : {}),
    }));
  }

  /**
   * `results` are the full texts the steps reported (the run keeps them cut to 2000 characters); `reported` the items a
   * source step reported, which a continued run still needs.
   */
  saveWorkflowRun(run: WorkflowRun, results: Record<string, string>, reported: Record<string, string[]> = {}) {
    this.db
      .query("INSERT OR REPLACE INTO workflow_runs (number, id, status, data, results, reported) VALUES (?, ?, ?, ?, ?, ?)")
      .run(run.number, run.id, run.status, JSON.stringify(run), JSON.stringify(results), JSON.stringify(reported));
  }

  /**
   * The `limit` newest top-level runs, newest first, each followed by all its child runs (recursively, children in
   * the order they were made): parents come before their children.
   */
  loadWorkflowRuns(limit: number): StoredWorkflowRun[] {
    const parse = (r: { data: string; results: string; reported: string }): StoredWorkflowRun => ({ run: JSON.parse(r.data), results: JSON.parse(r.results), reported: JSON.parse(r.reported) });
    const tops = this.db
      .query("SELECT data, results, reported FROM workflow_runs WHERE json_extract(data, '$.parentRunId') IS NULL ORDER BY number DESC LIMIT ?")
      .all(limit) as { data: string; results: string; reported: string }[];
    const children = this.db.query("SELECT data, results, reported FROM workflow_runs WHERE json_extract(data, '$.parentRunId') = ? ORDER BY number");
    const out: StoredWorkflowRun[] = [];
    const add = (r: StoredWorkflowRun) => {
      out.push(r);
      for (const c of children.all(r.run.id) as { data: string; results: string; reported: string }[]) add(parse(c));
    };
    for (const t of tops) add(parse(t));
    return out;
  }

  loadWorkflowRun(id: string): StoredWorkflowRun | null {
    const r = this.db.query("SELECT data, results, reported FROM workflow_runs WHERE id = ?").get(id) as { data: string; results: string; reported: string } | null;
    return r ? { run: JSON.parse(r.data), results: JSON.parse(r.results), reported: JSON.parse(r.reported) } : null;
  }

  /** The runs stored as interrupted, oldest first. */
  interruptedWorkflowRuns(): StoredWorkflowRun[] {
    const rows = this.db.query("SELECT data, results, reported FROM workflow_runs WHERE status = 'interrupted' ORDER BY number").all() as { data: string; results: string; reported: string }[];
    return rows.map((r) => ({ run: JSON.parse(r.data), results: JSON.parse(r.results), reported: JSON.parse(r.reported) }));
  }

  /** Gates of running workflow runs that wait for the user's answer (a paused gate is not counted). */
  openGateCount(): number {
    const rows = this.db.query("SELECT data FROM workflow_runs WHERE status = 'running'").all() as { data: string }[];
    let n = 0;
    for (const r of rows) {
      try {
        for (const step of (JSON.parse(r.data) as WorkflowRun).steps) if (step.status === "gate" && !step.paused) n++;
      } catch {
        // an unreadable row waits for nobody
      }
    }
    return n;
  }

  /** The number of the next run: one more than the highest so far. */
  nextWorkflowNumber(): number {
    return ((this.db.query("SELECT MAX(number) AS n FROM workflow_runs").get() as { n: number | null }).n ?? 0) + 1;
  }

  /** Runs stored as running belong to a sidecar that is gone (or is closing). `change` turns each into what is stored instead. Returns how many. */
  interruptWorkflowRuns(change: (run: WorkflowRun) => WorkflowRun): number {
    const rows = this.db.query("SELECT data FROM workflow_runs WHERE status = 'running'").all() as { data: string }[];
    for (const r of rows) {
      const run = change(JSON.parse(r.data));
      this.db.query("UPDATE workflow_runs SET status = ?, data = ? WHERE number = ?").run(run.status, JSON.stringify(run), run.number);
    }
    return rows.length;
  }

  /** A workflow an agent wrote that the user has not accepted; replaces the row of that name. */
  saveWorkflowReview(r: ReviewRow) {
    this.db
      .query("INSERT OR REPLACE INTO workflow_reviews (name, hash, by, agent_id, time, is_new, previous) VALUES (?, ?, ?, ?, ?, ?, ?)")
      .run(r.name, r.hash, r.by, r.agentId, r.time, r.isNew ? 1 : 0, r.previous);
  }

  loadWorkflowReviews(): ReviewRow[] {
    const rows = this.db.query("SELECT name, hash, by, agent_id, time, is_new, previous FROM workflow_reviews ORDER BY name").all() as any[];
    return rows.map((r) => ({ name: r.name, hash: r.hash, by: r.by, agentId: r.agent_id, time: r.time, isNew: r.is_new === 1, previous: r.previous }));
  }

  deleteWorkflowReview(name: string) {
    this.db.query("DELETE FROM workflow_reviews WHERE name = ?").run(name);
  }

  close() {
    this.db.close();
  }
}

/** Tables whose rows carry the run and the agent they were written for. */
const RUN_ROW_TABLES = ["usage_turns", "line_edits", "line_commits", "line_stats", "note_access", "note_versions", "artifact_access"];

/**
 * The SQL that gives rows the run their agent was created in (the `3` of `a3.7`) when they are labelled with a run that has no
 * agent at all. Before a run belonged to a session, a restart opened a run of its own and the resumed Master's rows went into it,
 * while the Master stayed in the run that created it. Rows of a run that has agents are never touched.
 */
export function strayRunFix(table: string, runs: string, scope = ""): string {
  const own = "'run-' || SUBSTR(agent_id, 2, INSTR(agent_id, '.') - 2)";
  return `UPDATE ${table} SET run_id = ${own}
    WHERE ${scope}agent_id GLOB 'a[0-9]*.[0-9]*' AND run_id NOT IN (${runs}) AND ${own} IN (${runs})`;
}

/** Moves the rows of stray runs to the run of their agent (see `strayRunFix`). Idempotent; a no-op on a project that never had one. */
export function repairStrayRuns(db: Database) {
  const runs = "SELECT DISTINCT run_id FROM agents";
  for (const table of RUN_ROW_TABLES) {
    try {
      db.exec(strayRunFix(table, runs));
    } catch {
      // a table that does not exist yet (a project from before it was added) has nothing to repair
    }
  }
}

/** Sort key of an agent id `a<run>.<n>`: creation order. */
function agentOrder(id: string): number {
  const m = /^a(\d+)\.(\d+)$/.exec(id);
  return m ? Number(m[1]) * 1_000_000 + Number(m[2]) : Number.MAX_SAFE_INTEGER;
}

function parseIds(raw: unknown): number[] {
  try {
    const v = JSON.parse(String(raw ?? "[]"));
    return Array.isArray(v) ? v.filter((n) => typeof n === "number") : [];
  } catch {
    return [];
  }
}
