# Metal

A Mac app (Rust, GPUI) that shows and drives a tree of Claude Code agents. A Bun/TypeScript sidecar (`sidecar/`) runs the agents through the Agent SDK. State, decisions and the next step are in `PLAN.md`; history is in `docs/history/`.

## The four checks

Run them through the `runner` agent, never on the main thread.

- `cargo build -p metal-app`
- `cargo test -p metal-app -p metal-protocol`
- in `sidecar/`: `bunx tsc --noEmit -p .`
- in `sidecar/`: `bun test test/` (one file while working: `bun test test/<name>.test.ts`)

Bundle: `scripts/bundle.sh --release`.

## Reading rules

The source files are large. Grep for the symbol, then read a range. Do not read these whole:

| File | Lines | Holds |
|---|---|---|
| `sidecar/src/orchestrator.ts` | 4,100 | runs, agents, spawning, approvals, workflows, limits |
| `crates/metal-protocol/src/lib.rs` | 4,300 | every message between app and sidecar (mirror: `sidecar/src/protocol.ts`) |
| `crates/metal-app/src/view/workflows.rs` | 2,800 | Workflows screen |
| `crates/metal-app/src/view/roles.rs` | 2,750 | role catalogue and editor |
| `sidecar/src/agent.ts` | 2,400 | one agent session: SDK options, prompt suffix, hooks, compaction |
| `crates/metal-app/src/demo.rs` | 2,050 | demo data (`METAL_DEMO=1`) |

Never read `Cargo.lock`, `sidecar/bun.lock`, `target/`, `node_modules/` or `fixtures/protocol/` (grep a fixture by name if a test needs it).

## Where things are

- Sidecar: `permissions.ts` (rule matching), `store.ts` (SQLite, `.metal/state.db`), `roles.ts` (role files, three layers), `memory.ts` (notes), `artifacts.ts`, `tasks.ts`, `workflow.ts` and `workflow-runs.ts`, `usage*.ts` and `prices.ts` (ledger and cost), `lines.ts` (lines changed), `worktree*.ts`, `mcp*.ts`, `git*.ts`.
- App views, `crates/metal-app/src/view/`: one file per screen (`needs.rs`, `chat.rs`, `graph.rs`, `timeline.rs`, `runpanel.rs`, `settings.rs`, `usage.rs`, `memory/`, `palette/`), `shell.rs` and `sidebar.rs` for the frame, `ui/` for shared components.
- Roles: `roles/*.md` (built in), then `~/.config/metal/roles`, then `<project>/.metal/roles`; the last one wins.
- Design: `design/redesign/spec/` (`system.md` tokens and components, `screens.md`, `round3.md`). These are 70 to 140 KB each: grep for the screen's heading and read that section.

## Working here

- Implementation goes to the `implementer` agent, one module or screen per brief, with files and symbols named.
- When a session stops, replace the "Next session: start here" note in `PLAN.md` with the current one and move the old note to `docs/history/sessions.md`. Keep `PLAN.md` under 20 KB.
- A protocol change touches `crates/metal-protocol/src/lib.rs`, `sidecar/src/protocol.ts` and the fixtures together.
