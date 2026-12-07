// Append-only record of a project's runs in <project>/.metal/state.db.
// The orchestrator keeps live state in memory; this file is what survives a restart.
import { Database } from "bun:sqlite";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentEvent, AgentInfo, Approval, Message, Question } from "./protocol";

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

  close() {
    this.db.close();
  }
}
