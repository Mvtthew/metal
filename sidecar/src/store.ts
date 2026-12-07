// Append-only record of a project's runs in <project>/.metal/state.db.
// The orchestrator keeps live state in memory; this file is what survives a restart.
import { Database } from "bun:sqlite";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AccessRow } from "./memory";
import type { AgentEvent, AgentInfo, Approval, Message, Question } from "./protocol";
import type { StoredTask } from "./tasks";

/** A worktree the sidecar made. Kept across runs; whether it still exists is checked against git. */
export interface WorktreeRow {
  branch: string;
  path: string;
  base: string;
  agent: string;
  runId: string;
  agentId: string;
}

export class Store {
  private db: Database;
  readonly runId: string;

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
      -- The three below belong to the project, not to one run.
      CREATE TABLE IF NOT EXISTS note_access (scope TEXT NOT NULL, role TEXT NOT NULL, path TEXT NOT NULL, kind TEXT NOT NULL, run_id TEXT NOT NULL, agent_id TEXT, agent TEXT NOT NULL, at INTEGER NOT NULL);
      CREATE INDEX IF NOT EXISTS note_access_note ON note_access (scope, role, path);
      CREATE TABLE IF NOT EXISTS tasks (id INTEGER PRIMARY KEY, owner_run TEXT, data TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS worktrees (branch TEXT PRIMARY KEY, path TEXT NOT NULL, base TEXT NOT NULL, agent TEXT NOT NULL, run_id TEXT NOT NULL, agent_id TEXT NOT NULL);
    `);
    const n = (this.db.query("SELECT COUNT(*) AS n FROM runs").get() as { n: number }).n;
    this.runId = `run-${n + 1}`;
    this.db.query("INSERT INTO runs (id, started_at) VALUES (?, ?)").run(this.runId, new Date().toISOString());
  }

  saveAgent(agent: AgentInfo) {
    this.db.query("INSERT OR REPLACE INTO agents (run_id, id, data) VALUES (?, ?, ?)").run(this.runId, agent.id, JSON.stringify(agent));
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

  saveTask(stored: StoredTask) {
    this.db.query("INSERT OR REPLACE INTO tasks (id, owner_run, data) VALUES (?, ?, ?)").run(stored.task.id, stored.ownerRun, JSON.stringify(stored.task));
  }

  loadTasks(): StoredTask[] {
    const rows = this.db.query("SELECT owner_run, data FROM tasks ORDER BY id").all() as { owner_run: string | null; data: string }[];
    return rows.map((r) => ({ task: JSON.parse(r.data), ownerRun: r.owner_run }));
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
    return rows.map((r) => ({ branch: r.branch, path: r.path, base: r.base, agent: r.agent, runId: r.run_id, agentId: r.agent_id }));
  }

  close() {
    this.db.close();
  }
}
