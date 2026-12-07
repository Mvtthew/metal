// Append-only record of a project's runs in <project>/.metal/state.db.
// The orchestrator keeps live state in memory; this file is what survives a restart.
import { Database } from "bun:sqlite";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ArtifactAccessRow, ArtifactRow } from "./artifacts";
import type { AccessRow, NoteVersionRow } from "./memory";
import type { AgentEvent, AgentInfo, Approval, Message, Question, WorkflowRun } from "./protocol";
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

export class Store {
  private db: Database;
  readonly runId: string;
  readonly runNumber: number;

  constructor(projectDir: string) {
    const dir = join(projectDir, ".metal");
    mkdirSync(dir, { recursive: true });
    const ignore = join(dir, ".gitignore");
    if (!existsSync(ignore)) writeFileSync(ignore, "state.db*\nworktrees/\n");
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
      CREATE TABLE IF NOT EXISTS artifacts (name TEXT PRIMARY KEY, kind TEXT NOT NULL, created_at INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS artifact_access (name TEXT NOT NULL, kind TEXT NOT NULL, run_id TEXT NOT NULL, agent_id TEXT, agent TEXT NOT NULL, at INTEGER NOT NULL);
      CREATE INDEX IF NOT EXISTS artifact_access_name ON artifact_access (name);
      CREATE TABLE IF NOT EXISTS tasks (id INTEGER PRIMARY KEY, owner_run TEXT, data TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS workflow_runs (number INTEGER PRIMARY KEY, id TEXT NOT NULL, status TEXT NOT NULL, data TEXT NOT NULL, results TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS workflow_reviews (name TEXT PRIMARY KEY, hash TEXT NOT NULL, by TEXT NOT NULL, agent_id TEXT NOT NULL, time TEXT NOT NULL, is_new INTEGER NOT NULL, previous TEXT);
      CREATE TABLE IF NOT EXISTS worktrees (branch TEXT PRIMARY KEY, path TEXT NOT NULL, base TEXT NOT NULL, agent TEXT NOT NULL, run_id TEXT NOT NULL, agent_id TEXT NOT NULL);
    `);
    const columns = this.db.query("PRAGMA table_info(workflow_runs)").all() as { name: string }[];
    if (!columns.some((c) => c.name === "reported")) this.db.exec("ALTER TABLE workflow_runs ADD COLUMN reported TEXT NOT NULL DEFAULT '{}'");
    const n = (this.db.query("SELECT COUNT(*) AS n FROM runs").get() as { n: number }).n;
    this.runId = `run-${n + 1}`;
    this.runNumber = n + 1;
    this.db.query("INSERT INTO runs (id, started_at) VALUES (?, ?)").run(this.runId, new Date().toISOString());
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
    return { info, resume: resume ?? null };
  }

  private earlierRuns(): string[] {
    const rows = this.db.query("SELECT DISTINCT run_id FROM agents WHERE run_id != ?").all(this.runId) as { run_id: string }[];
    return rows.map((r) => r.run_id).sort((a, b) => runNumber(b) - runNumber(a));
  }

  /**
   * The agents of the `runs` most recent earlier runs that have any, oldest first, then the ancestors of those that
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
    for (const run of this.earlierRuns().slice(0, runs)) for (const r of query.all(run) as { id: string; data: string }[]) add(run, r.data, r.id);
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
    return rows.map((r) => ({ ...(JSON.parse(r.data) as AgentEvent), agentId }));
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

  saveApproval(approval: Approval) {
    this.db.query("INSERT OR REPLACE INTO approvals (run_id, id, data) VALUES (?, ?, ?)").run(this.runId, approval.id, JSON.stringify(approval));
  }

  saveQuestion(question: Question) {
    this.db.query("INSERT OR REPLACE INTO questions (run_id, id, data) VALUES (?, ?, ?)").run(this.runId, question.id, JSON.stringify(question));
  }

  saveMessage(message: Message) {
    this.db.query("INSERT OR REPLACE INTO messages (run_id, seq, data) VALUES (?, ?, ?)").run(this.runId, message.seq, JSON.stringify(message));
  }

  /** The `limit` newest messages of every run, oldest first, ids mapped. */
  loadMessages(limit: number): Message[] {
    const rows = this.db
      .query("SELECT run_id, data FROM messages ORDER BY CAST(SUBSTR(run_id, 5) AS INTEGER) DESC, seq DESC LIMIT ?")
      .all(limit) as { run_id: string; data: string }[];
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
    this.db.query("INSERT OR REPLACE INTO tasks (id, owner_run, data) VALUES (?, ?, ?)").run(stored.task.id, stored.ownerRun, JSON.stringify(stored.task));
  }

  deleteTask(id: number) {
    this.db.query("DELETE FROM tasks WHERE id = ?").run(id);
  }

  loadTasks(): StoredTask[] {
    const rows = this.db.query("SELECT owner_run, data FROM tasks ORDER BY id").all() as { owner_run: string | null; data: string }[];
    return rows.map((r) => {
      const task = JSON.parse(r.data) as StoredTask["task"];
      if (r.owner_run) task.ownerId = presentAgentId(task.ownerId, r.owner_run);
      return { task, ownerRun: r.owner_run };
    });
  }

  saveWorktree(w: WorktreeRow) {
    this.db
      .query("INSERT OR REPLACE INTO worktrees (branch, path, base, agent, run_id, agent_id) VALUES (?, ?, ?, ?, ?, ?)")
      .run(w.branch, w.path, w.base, w.agent, w.runId, w.agentId);
  }

  deleteWorktree(branch: string) {
    this.db.query("DELETE FROM worktrees WHERE branch = ?").run(branch);
  }

  loadWorktrees(): WorktreeRow[] {
    const rows = this.db.query("SELECT branch, path, base, agent, run_id, agent_id FROM worktrees").all() as any[];
    return rows.map((r) => ({ branch: r.branch, path: r.path, base: r.base, agent: r.agent, runId: r.run_id, agentId: presentAgentId(r.agent_id as string, r.run_id) }));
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

/** Sort key of an agent id `a<run>.<n>`: creation order. */
function agentOrder(id: string): number {
  const m = /^a(\d+)\.(\d+)$/.exec(id);
  return m ? Number(m[1]) * 1_000_000 + Number(m[2]) : Number.MAX_SAFE_INTEGER;
}
