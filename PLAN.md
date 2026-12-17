# Metal: plan and progress

A Mac app (Rust, GPUI) that shows and drives a tree of Claude Code agents. A master session is always visible, agents have role-based tool lists, and their messages, shared memory and workflows are visible. Single-developer use only, never shared. All usage runs on flat-fee subscriptions, never on per-token API billing.

Last updated: 2026-12-17 (twenty-ninth session). M2 to M6 are done. The whole UI was redesigned (direction "Desk") and new functions were added: usage and cost, lines changed, git tools, the ⌘K palette, motion and "New session". Version 1.0.0 was released on 2026-12-08; the current version is 1.9.0 (see "Next session: start here").

## Status

| Milestone | State |
|---|---|
| Requirements survey | Done |
| M0 spikes A to E (SDK behaviour) | Done, findings below |
| M0 Rust install and GPUI version pin | Done. A blank window titled "Metal" builds and opens |
| M1 design prototype | Done. Second version (native macOS layout) approved on 2026-12-07 as the first version of the UI |
| M2 thin slice | Done on 2026-12-07. Acceptance passed through the app on the personal account; one Master turn ran on the work account (Claude Team, no API key) |
| M3 messaging and guardrails | Done on 2026-12-07. Questions, guardrails, the timeline, the settings screen, MCP and all nine roles. The new roles were run through the driver only, not through the window |
| M4 memory | Done on 2026-12-07. Notes with History, role memory, task board, worktree isolation and artifacts (see "M4 progress"); small gaps listed there |
| M5 workflows | Done on 2026-12-07. First slice: files, engine, gates, tools, Workflows screen. Second slice: `for_each`, workflows written by agents, editing of steps that have not started, pause and resume, sub-workflows (see "M5 progress"; small gaps listed there) |
| M6 editors and resume | Built on 2026-12-07, all six parts: restart and resume of agents and of workflow runs, role catalogue and editor, workflow editor, Mac notifications, multiple project windows (see "M6 progress"). A real notification and the welcome window were seen from the bundle on 2026-12-08 |
| 1.1.0, chat improvements | Done on 2026-12-08. See "Decided on 2026-12-08 (1.1.0, chat)" |
| 1.2.0, non-blocking agents | Done on 2026-12-08. See "Decided on 2026-12-08 (non-blocking agents)" |
| Redesign and 1.0.0 | Done on 2026-12-08. Design "Desk" built in three rounds (design system and shell; every screen; new backend functions), verified on demo data and in one real session. See "Next session: start here" |

The repository holds:

- this file;
- `sidecar/`, a Bun project with the spike scripts in `sidecar/spikes/`;
- the Cargo workspace (`Cargo.toml`, `crates/metal-app`, `crates/metal-protocol`) with the blank-window proof;
- `design/src/`, the sources of the first prototype (superseded; `bun design/src/build.mjs` assembles it into `design/project/`);
- `design/redesign-brief.md`, the brief the current design answers; `design/redesign/`, the finished design as HTML artboards (`*.dc.html`, `canvas.json`; source: https://claude.ai/code/artifact/edd8423f-a50c-4421-ae2c-d058112884b5); `design/redesign/spec/`, the build specs: `build.md` (plan and decisions), `system.md` (tokens, components, icons, motion, keys), `screens.md` (shell and every screen), `round2-brief.md`, `round3.md` (protocol of the new functions);
- `assets/icons/`, the 89 Lucide icons; `registry/prices.toml`, optional price rows for the cost estimate.

## Next session: start here

Thirty-first session, 2026-12-17: version 1.9.1, role icons, short agent names, and a scroll fix for the Agent tab. Committed and pushed; **not bundled, no real run.** Looked at on demo data: icons in Crew rows, the Agent tab, feed labels, graph nodes, the Roles list, the Icon row and the palette; the scroll returns to the end, and a part-way position is kept, on the demo's short feeds. The plan is in `~/.claude/plans/i-want-to-add-fluffy-grove-of-46779543-27c8-42ff-82b9-5002ecf06feb.md`.
- **Role icon.** `icon:` in the role file (a Lucide name, shape checked by the strict `Frontmatter` in `roles.ts`), optional `icon` on `RoleSummary` and `RoleInput` on both protocol sides, new fixture `request.role_write_icon.json`. All 11 built-ins have one. The app resolves it from `AgentInfo.role` with `role_icon` / `static_icon_name` in `ui/icons.rs` (fallback `user`); `AppView::role_icon_of` is in `view/sidebar.rs`. 16 new SVGs from lucide-static 1.94.0; `ROLE_ICONS` (28) feeds the Icon row under Title in the role editor.
- **Where it shows.** Crew row (after the status glyph), graph node and popover, run panel (agent title, past rows, past aside), chat label, palette role items, role catalogue rows and editor header.
- **Names.** `spawn_agent` takes an optional `name`; `cleanName` (3 words, 32 characters) and `uniqueName` (" 2", " 3" within the run) in `orchestrator.ts`. Without one the agent starts as `Role #n` and `nameAgent` asks Haiku through the new `oneShot` helper (15 s, usage id `system:name:<uuid>`), then renames with `agent.updated`; `GENERIC`, the role title, an error or a timeout leave the name. `AgentInfo.seq` holds the number; `childByName` also accepts `Role #n` and the id, and the results file keeps `-<n>.md`. Persistent agents are not renamed. `nameAgent` is off when `opts.probe` is set or `NODE_ENV` is `test`; tests inject `opts.nameAgent`.
- **Scroll.** `ScrollStore` (`view/scroll.rs`) records per key whether a list was at its end when left; `select_agent` (`view.rs`) records it for the agent being left and scrolls to the bottom on return. The cause was read from the code, not reproduced: the stored offset is in pixels and goes stale while the agent is hidden.
- **Checks:** build clean, 664 + 67 Rust tests and 1,070 sidecar tests pass, `tsc` clean.
- **Known gaps:** a feed left part-way up still restores by pixel offset; switching Run/Graph/Timeline and back is unchanged; only one demo agent has a short name (the other `Role #n` names are referenced by string in `demo_usage.rs`, `demo_git.rs` and tests); messages and approvals written before a rename keep the old name; `sec_general` has no read-only handling, so neither has the icon grid; `m4-orchestrator.test.ts` failed intermittently in one agent's runs (worktree timing) and passed in the full run, baseline not checked.
- **Next:** bundle, then one real run: spawn two developers, expect a supplied or generated name within a second or two, " 2" on a duplicate, and `message_agent` with the old `Developer #n` still reaching the child; check the Agent tab scroll by switching between a long and a short agent. Still open from session 30: one real run with a small UI task through the design gate.

## History

Moved out of this file on 2026-12-14 to keep it short. Open them only for the section you need (grep the heading first):

- `docs/history/sessions.md`: the notes of earlier sessions;
- `docs/history/decisions.md`: every "Decided on …" section (1.1.0 to 1.4.0, non-blocking agents, approvals);
- `docs/history/spikes.md`: the spike findings (SDK behaviour, plan limits, measured facts);
- `docs/history/progress.md`: "M2 progress" to "M6 progress", with the known gaps of each milestone.

The four checks, the map of the large files and the reading rules are in `CLAUDE.md`.

## Decisions from the survey

| Topic | Decision |
|---|---|
| Runtime | Rust GPUI app plus one TypeScript sidecar on Bun running `@anthropic-ai/claude-agent-sdk` |
| Agents | Every agent is its own SDK session, spawned through an app tool. The built-in subagent tool is disabled in all roles |
| Messaging | Work goes down the spawn tree, results go up. Any agent can also ask any running agent, its spawner or the user. All messages pass through the sidecar and are logged |
| Memory | Shared markdown notes, structured task board, private memory per role, artifact handoffs by reference |
| Workflows | Declarative graph files, written by the user or created by agents through a tool, run by the sidecar |
| Roles | Global library with per-project override. First set: Master, Leader, Explorer, Planner, Developer, Reviewer, Tester, WebChrome, WebSearch |
| Effort | Reasoning effort level is set per role |
| Config inheritance | Clean by default. A role opts in to project or user settings |
| Account | Project default, role or spawn can override. On a limit: pause and tell the user, never switch accounts automatically |
| Guardrails | Max depth, max concurrent per account with a visible queue, per-role spawn rights, usage meter per account, approval for large fan-out. All caps are edited in the app (global, with per-project override) and apply without a restart |
| Role extensions | MCP servers, plugins and skills are chosen per role in the role editor, from registries the app manages |
| MCP auth | Servers are connected in the app ahead of time, so an agent never stalls on a login. Spawning checks the role's servers first |
| Approvals | Roles pre-approve routine tools. Everything else goes to one inbox in the app |
| Isolation | Per role. Writer roles default to their own git worktree and branch |
| Persistence | Everything saved and resumable |
| Projects | One master per project. Several projects can be open |
| Run control | Approval gates, pause/resume/stop at run, branch or agent level, editing of steps not yet started, Mac notifications |
| Design | Clickable prototype of all main screens, dense dark editor style, approved before any GPUI code |
| Build order | Thin slice end to end first, then one capability at a time |
| Scope | One developer on their own machine. No distribution, no multi-user features, no login flow in the app |

## Architecture

```
GPUI app (Rust)  <-- NDJSON over stdio, JSON-RPC style -->  Sidecar (Bun, TypeScript)
  views, input, notifications                                 role loader, spawn guard, message router,
  no agent logic                                              approvals, memory, workflow engine, SQLite
                                                              one SDK query() per agent --> claude CLI
```

- The app starts the sidecar as a child process. The sidecar owns all state. The app renders events and sends commands.
- One sidecar process serves both accounts (confirmed by spike A).
- Each agent is one `query()` with streaming input, so the user and other agents can message it while it runs.
- Role to SDK options: `systemPrompt`, `tools`, `allowedTools`, `disallowedTools`, `mcpServers`, `plugins`, `settingSources`, `strictMcpConfig`, `model`, `effort`, `cwd`, `env`, `canUseTool`, `hooks`, `resume`.
- In-process MCP server `metal` (`createSdkMcpServer`), with tools filtered by role:
  - `spawn_agent`, `stop_agent`, `message_agent`, `agent_status`, `report_result`
  - `ask_agent`, `ask_parent`, `ask_user`, `reply`
  - `memory_read`, `memory_write`, `memory_search`
  - `task_create`, `task_update`, `task_list`
  - `artifact_put`, `artifact_get`, `artifact_list`
  - `workflow_create`, `workflow_update`, `workflow_status`
- Spawn guard checks, in order: role spawn rights, depth cap, fan-out approval threshold, MCP pre-flight, account pause state, concurrency cap (else queue).
- Ask routing: a question reaches the target as a tagged message (at once when it is idle, else at its turn end). The ask call returns at once; the answer, or a "No answer" note after the timeout, reaches the asker the same way. The router enforces an ask budget per agent pair.

### Billing guard (hard requirement)

- The sidecar builds each agent's `env` from an allowlist (`PATH`, `HOME`, `TMPDIR`, `LANG`, `USER`, `SHELL`, `CLAUDE_CONFIG_DIR`). The TypeScript `env` option replaces the whole environment, so no API key or provider variable can leak in.
- Check `apiKeySource` in the `system` init message. It must be `none`. `accountInfo()` does not carry that field; it gives `subscriptionType` ("Claude Max", "Claude Team") and `apiProvider` ("firstParty").
- The init message only arrives after the first prompt is sent, and no call made before a prompt carries `apiKeySource` (tested). Start sequence:
  1. Per account, at app start and then periodically: a throwaway probe session with the same `env` sends `/usage`. That costs no model turn and returns init (`apiKeySource`) and the usage report. If the key source is not `none`, the account is blocked for spawning.
  2. Per agent: open the session, send no prompt, call `accountInfo()` and poll `mcpServerStatus()` as the pre-check.
  3. Send the task. Check `apiKeySource` on every init message and close the session if it is not `none`.
- Do not send `/usage` inside a work session: it adds 470 to 690 prompt tokens of unrelated text to the agent's context (tested).
- At startup, warn if either profile's settings contain `apiKeyHelper`. Never use `--bare`.

### Storage

- Global: `~/.config/metal/roles/*.md`, `workflows/*.yaml`, `accounts.toml`, `settings.toml`, `registry/`. No secrets in any of them.
- Per project: `.metal/roles/`, `.metal/workflows/`, `.metal/memory/shared/`, `.metal/memory/roles/<role>/`, `.metal/artifacts/` (suitable for git); `.metal/state.db` and `.metal/worktrees/` (ignored).
- `state.db` (SQLite through `bun:sqlite`): runs, agents, events, messages, approvals, tasks, artifact index with writer and readers, workflow runs.
- Secrets for MCP servers: macOS Keychain only.

### Role file

Markdown with YAML frontmatter. The body is the system prompt.

```yaml
name: developer
model: claude-opus-5-5
effort: high                # low | medium | high | xhigh | max
account: inherit            # inherit | personal | work
tools: [Read, Edit, Write, Bash, Grep, Glob]
allowed_tools: [Read, Grep, Glob, Edit, Write, "Bash(cargo *)"]
mcp_servers: [{name: github, optional: false}]
plugins: []
skills: []
metal_tools: [ask_parent, ask_agent, memory_read, memory_write, task_update, artifact_put, report_result]
setting_sources: [project]
can_spawn: []
isolation: worktree         # worktree | shared
```

Workflow file: `steps[]` with `id`, `role`, `prompt`, `needs[]`, optional `gate: approval`, optional `for_each`. Only steps that have not started can be edited during a run.

Starting spawn rights: Master spawns Leader, Explorer, Planner, WebSearch, WebChrome. Leader spawns Explorer, Planner, Developer, Reviewer, Tester, WebSearch. Other roles spawn nothing.

### Repository layout (planned)

```
Cargo.toml                    workspace
crates/metal-app/             GPUI app
crates/metal-protocol/        serde types for commands and events
sidecar/                      Bun project (exists, spikes only so far)
  src/protocol.ts             zod schemas, source of truth for the wire format
  src/roles.ts  spawn.ts  router.ts  approvals.ts  memory.ts  workflow.ts  accounts.ts  store.ts
  src/tools/                  the `metal` MCP server tools
fixtures/protocol/*.json      sample messages parsed by both sides in tests
roles/                        the nine default roles
```

## Milestones

**M0. Prerequisites and spikes.** Done.

**M1. Design.** Second version published. Iterate on your comments, then freeze colours, type and layout as the GPUI theme.

**M2. Thin slice.** Protocol crate and fixtures. Sidecar with role loader, billing guard, Master session and `spawn_agent` for one child. GPUI window with master chat, live tree, agent transcript and input, approvals inbox. `state.db` event log.

**M3. Messaging and guardrails.** `ask_*` and `reply`, questions inbox, message timeline. Depth and concurrency caps with queue, fan-out approval, usage meter and pause on limit, settings screen. MCP registry, Keychain secrets, Connect flow and spawn pre-flight. All nine roles.

**M4. Memory.** Notes, role memory, task board, artifacts, with the browser view and read/write tracking. Worktree isolation with cleanup that asks before removing unmerged work.

**M5. Workflows.** Engine, gates, agent-authored workflows, run tracker, editing of pending steps, pause/resume/stop at all three levels.

**M6. Editors and resume.** Role catalogue and editor, workflow editor, full restart and resume, Mac notifications, multiple project windows.

## Verification

- Sidecar: `bun test` for the spawn guard, router cycle detection, workflow engine, role merging and the env allowlist. One test sets `ANTHROPIC_API_KEY` in the parent environment and asserts the agent environment does not contain it.
- Protocol: Rust and TypeScript tests both parse every file in `fixtures/protocol/`.
- Billing, each milestone: start one agent per account and confirm the init message reports no API key source.
- M2 acceptance: in a scratch repository, ask the master to have an Explorer summarise the code. The tree shows both agents live, a non-approved tool call appears in the inbox and proceeds after approval, and a message typed to the Explorer reaches it mid-run.
- MCP pre-flight: spawn a role whose server has no login. The spawn is held with an inbox item and starts after Connect without restarting the run.
- Later milestones: one scripted scenario each (sibling ask, limit pause with a lowered threshold, gated workflow, quit and resume).

## Risks

- Plan limits assume "ordinary, individual usage". Whether many parallel agents count is unconfirmed, so the concurrency caps are configurable (default 8 per account since 1.8.0; it was 3). The work account is under Commercial Terms, so employer rules may apply.
- The SDK surface changes often, and two things the design uses are unstable or untyped (the usage control request, part of `rate_limit_event`). The sidecar pins the SDK version.
- Sessions write routine state into the profile directories (`~/.claude`, `~/.claude-work`) even with clean settings.
