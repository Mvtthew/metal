// The global ledger ~/.config/metal/usage.db (respects METAL_CONFIG_DIR). Every project window's sidecar copies its
// own rows into it, so "All projects", the account-wide limit share and the pause history work across windows.
// Everything in it is derived or account-level: a project's own state.db stays the source of truth, a sync is
// idempotent, and a failure to open or write the ledger is a warning, never a reason to stop a turn.
import { Database } from "bun:sqlite";
import { mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { configRoot } from "./env";
import { strayRunFix } from "./store";

export const LEDGER_FILE = "usage.db";

/** The columns of `usage_turns` that are copied. */
const TURN_COLS = [
  "result_uuid", "run_id", "agent_id", "agent_name", "role", "account", "workflow", "workflow_run", "model", "canonical_model", "at", "day",
  "input", "output", "cache_read", "cache_write", "cache_write_1h", "web_search", "sdk_cost_micro", "sdk_basis", "duration_ms", "kind", "turn_n",
];
const COMMIT_COLS = ["hash", "kind", "run_id", "agent_id", "agent_name", "role", "branch", "at", "day", "added", "removed", "files", "subject", "is_merge"];
const EDIT_COLS = ["run_id", "agent_id", "agent_name", "role", "path", "added", "removed", "at", "day"];

const LIMIT_SAMPLE_DAYS = 30;

export function ledgerPath(): string {
  return join(configRoot(), LEDGER_FILE);
}

export class Ledger {
  readonly db: Database;

  constructor(readonly path = ledgerPath()) {
    mkdirSync(dirname(path), { recursive: true });
    this.db = new Database(path);
    this.db.exec(`
      PRAGMA journal_mode = WAL;
      PRAGMA busy_timeout = 2000;
      CREATE TABLE IF NOT EXISTS turns (
        project TEXT NOT NULL, src_id INTEGER NOT NULL,
        ${TURN_COLS.map((c) => `${c} ${/^(result_uuid|run_id|agent_id|agent_name|role|account|workflow|workflow_run|model|canonical_model|day|sdk_basis|kind)$/.test(c) ? "TEXT" : "INTEGER"}`).join(", ")},
        UNIQUE (project, src_id)
      );
      CREATE INDEX IF NOT EXISTS turns_day ON turns (day);
      CREATE INDEX IF NOT EXISTS turns_at ON turns (at);
      CREATE TABLE IF NOT EXISTS runs (project TEXT NOT NULL, run_id TEXT NOT NULL, title TEXT, started_at TEXT NOT NULL, PRIMARY KEY (project, run_id));
      CREATE TABLE IF NOT EXISTS sync (project TEXT NOT NULL, tbl TEXT NOT NULL, last_id INTEGER NOT NULL, PRIMARY KEY (project, tbl));
      CREATE TABLE IF NOT EXISTS limit_samples (account TEXT NOT NULL, kind TEXT NOT NULL, at INTEGER NOT NULL, percent REAL NOT NULL, PRIMARY KEY (account, kind, at));
      CREATE TABLE IF NOT EXISTS limit_pauses (id INTEGER PRIMARY KEY AUTOINCREMENT, project TEXT NOT NULL, account TEXT NOT NULL, window TEXT NOT NULL,
        reason TEXT NOT NULL, started_at INTEGER NOT NULL, resumes_at INTEGER, ended_at INTEGER);
      CREATE TABLE IF NOT EXISTS line_commits (
        project TEXT NOT NULL, hash TEXT NOT NULL, kind TEXT NOT NULL, run_id TEXT, agent_id TEXT, agent_name TEXT, role TEXT, branch TEXT,
        at INTEGER NOT NULL, day TEXT NOT NULL, added INTEGER NOT NULL, removed INTEGER NOT NULL, files INTEGER NOT NULL, subject TEXT NOT NULL, is_merge INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (project, hash)
      );
      CREATE TABLE IF NOT EXISTS line_edits (
        project TEXT NOT NULL, src_id INTEGER NOT NULL, run_id TEXT NOT NULL, agent_id TEXT NOT NULL, agent_name TEXT NOT NULL, role TEXT NOT NULL,
        path TEXT NOT NULL, added INTEGER NOT NULL, removed INTEGER NOT NULL, at INTEGER NOT NULL, day TEXT NOT NULL,
        UNIQUE (project, src_id)
      );
    `);
    this.db.query("DELETE FROM limit_samples WHERE at < ?").run(Date.now() - LIMIT_SAMPLE_DAYS * 86_400_000);
  }

  close() {
    this.db.close();
  }

  private lastId(project: string, tbl: string): number {
    const r = this.db.query("SELECT last_id FROM sync WHERE project = ? AND tbl = ?").get(project, tbl) as { last_id: number } | null;
    return r?.last_id ?? 0;
  }

  /**
   * Copies what the project's database has and the ledger has not: usage rows and line edits by their integer id, line
   * commits by row number, and every run (start and title; a title can be set after the first copy). Safe to repeat.
   */
  sync(project: string, source: Database) {
    const tx = this.db.transaction(() => {
      const copy = (tbl: string, ledgerTbl: string, cols: string[], idCol: string, keyed: boolean) => {
        let last = this.lastId(project, tbl);
        for (;;) {
          const rows = source.query(`SELECT ${idCol} AS src_id, ${cols.join(", ")} FROM ${tbl} WHERE ${idCol} > ? ORDER BY ${idCol} LIMIT 2000`).all(last) as Record<string, unknown>[];
          if (rows.length === 0) break;
          const insert = this.db.query(
            `INSERT OR IGNORE INTO ${ledgerTbl} (project, ${keyed ? "src_id, " : ""}${cols.join(", ")}) VALUES ($project, ${keyed ? "$src_id, " : ""}${cols.map((c) => `$${c}`).join(", ")})`,
          );
          for (const r of rows) {
            const params: Record<string, any> = { $project: project };
            if (keyed) params.$src_id = r.src_id;
            for (const c of cols) params[`$${c}`] = r[c] ?? null;
            insert.run(params);
          }
          last = rows[rows.length - 1]!.src_id as number;
        }
        this.db.query("INSERT OR REPLACE INTO sync (project, tbl, last_id) VALUES (?, ?, ?)").run(project, tbl, last);
      };
      copy("usage_turns", "turns", TURN_COLS, "id", true);
      copy("line_edits", "line_edits", EDIT_COLS, "id", true);
      copy("line_commits", "line_commits", COMMIT_COLS, "rowid", false);
      // Rows a stray run held (see strayRunFix) were moved in the project's database: the copies follow.
      const agentRuns = (source.query("SELECT DISTINCT run_id FROM agents").all() as { run_id: string }[]).map((r) => r.run_id);
      if (agentRuns.length > 0) {
        const list = agentRuns.map((r) => `'${r.replace(/'/g, "''")}'`).join(", ");
        for (const table of ["turns", "line_edits", "line_commits"]) this.db.query(strayRunFix(table, list, "project = ? AND ")).run(project);
      }
      for (const r of source.query("SELECT id, title, started_at FROM runs").all() as { id: string; title: string | null; started_at: string }[]) {
        this.db.query("INSERT OR REPLACE INTO runs (project, run_id, title, started_at) VALUES (?, ?, ?, ?)").run(project, r.id, r.title, r.started_at);
      }
    });
    tx();
  }

  recordSample(account: string, kind: string, at: number, percent: number) {
    this.db.query("INSERT OR REPLACE INTO limit_samples (account, kind, at, percent) VALUES (?, ?, ?, ?)").run(account, kind, at, percent);
  }

  startPause(project: string, account: string, window: string, reason: string, startedAt: number, resumesAt: number | null): number {
    const r = this.db
      .query("INSERT INTO limit_pauses (project, account, window, reason, started_at, resumes_at) VALUES (?, ?, ?, ?, ?, ?)")
      .run(project, account, window, reason, startedAt, resumesAt);
    return Number(r.lastInsertRowid);
  }

  endPause(id: number, endedAt: number) {
    this.db.query("UPDATE limit_pauses SET ended_at = ? WHERE id = ? AND ended_at IS NULL").run(endedAt, id);
  }

  /** Pauses of this project that a sidecar that died left open are closed. */
  closeOpenPauses(project: string, at: number) {
    this.db.query("UPDATE limit_pauses SET ended_at = ? WHERE project = ? AND ended_at IS NULL").run(at, project);
  }

  /** Every project the ledger holds rows of. */
  projects(): string[] {
    const rows = this.db.query("SELECT project FROM turns UNION SELECT project FROM runs UNION SELECT project FROM line_commits UNION SELECT project FROM line_edits").all() as { project: string }[];
    return rows.map((r) => r.project).sort();
  }
}
