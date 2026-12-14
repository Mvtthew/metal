# Metal: plan and progress

A Mac app (Rust, GPUI) that shows and drives a tree of Claude Code agents. A master session is always visible, agents have role-based tool lists, and their messages, shared memory and workflows are visible. Single-developer use only, never shared. All usage runs on flat-fee subscriptions, never on per-token API billing.

Last updated: 2026-12-10 (nineteenth session). M2 to M6 are done. The whole UI was redesigned (direction "Desk") and new functions were added: usage and cost, lines changed, git tools, the ⌘K palette, motion and "New session". Version 1.0.0 was released on 2026-12-08; the current version is 1.5.6 (see "Next session: start here").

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

Twenty-third session, 2026-12-14: version 1.5.6, three layout fixes. (1) The meter rows of the run panel's account card (`progress_row` in `crates/metal-app/src/ui/components.rs`) give the value a fixed 108 pt column, so the bars of all rows are the same width. (2) `resize_gutter` no longer takes 6 pt of layout: it is an absolute strip laid over the panel edge (`left`/`right` set in `render_window`, `view/chrome.rs`), so the centre header line, the run strip and the run panel meet the sidebar and panel borders with no gap; `centre_w` lost its two 6 pt allowances. (3) The sidebar footer line runs the full sidebar width (`render_sidebar_footer`, negative side margin). Built, the Rust tests pass. Seen on demo data on the Master screen, dark, panel open; not seen: dragging the two gutters, the strip sidebar, a third meter row, light appearance. Not bundled.

Twenty-second session, 2026-12-14: version 1.5.5. The run strip is always shown: it moved out of the centre column and sits under the centre and the run panel together (`render_window` in `crates/metal-app/src/view/chrome.rs`); its "Show run panel" button shows only while the panel is closed (`render_run_strip(panel_shown, …)`); the narrow-window sheet now reaches the window bottom. Seen on demo data on the Master screen, dark, panel open and closed; not seen: the other screens, the sheet, light appearance. Not bundled.

Twenty-first session, 2026-12-14: version 1.5.4 (sidecar only, 911 sidecar tests pass). The narrow "Always" rules of 1.5.3 failed in run 31 of `~/Praca/MonoAlpha` (58 requests in 20 minutes): agents write commands the matcher cannot read (`B=…; git grep $B`, loops, heredocs, subshells, `curl`, `kill`), so a stored prefix rule did not apply to the next command. The user chose: "Always" stores the whole tool for the role (`Bash(**)`; the whole server for an MCP tool), per project, across restarts (`ruleForAlways` in `sidecar/src/permissions.ts`). Storing and the release of waiting requests stay as in 1.5.3. Leftover prefix rules from 1.5.3 in `always_rules` are harmless. Still open: a screen to list and delete stored rules.

Twentieth session, 2026-12-14: version 1.5.3, token usage and approvals (sidecar and role files only; 919 sidecar tests pass). Measured: 76% of the tokens spent on this repository went to Sonnet implementer runs of 100 to 240 requests, 87% of it file reading. Done: `CLAUDE.md` (checks, map of large files, reading rules), `.claude/settings.json` (lockfiles not readable), this file cut from 131 KB (history in `docs/history/`), three rules in `roles/leader.md`, `planner.md`, `reviewer.md` (one step per Developer, paste the plan step, re-review only the changes). **"Needs you", sidecar only (not seen in the window):** "Always" rules are now stored per project and role (`always_rules` in `state.db`, loaded in `openProject`), one "Always" releases the waiting requests of the same role that it covers (`resolveApproval`), and the saved rule is narrow (`ruleForAlways` in `sidecar/src/permissions.ts`): a command prefix for Bash (`Bash(git fetch)` and `Bash(git fetch *)`), the server for an MCP tool, the folder for file tools; nothing is saved for `rm`, `git push`, wrappers such as `xargs` and `env`, a bare multi-command tool, or the home folder. **Not done, next:** the card still reads "Always for <Role>" and does not show the rule or the reason; no screen lists or deletes stored rules (`deleteAlwaysRule` exists); the matcher still rejects `> /dev/null` with a space, `timeout` and `$(...)`; `mcp__shortcut__*` is not in `~/.config/metal/roles/shortcut.md`. Then compaction for every long-lived role and `artifact_get` by section. The plan with the measurements is `~/.claude/plans/i-want-to-reduce-zippy-dream-of-63e25091-396b-43d8-a35a-ccaa4d279492.md`.

Nineteenth session, 2026-12-10: version 1.5.2, the known defects. The four checks are clean (616 + 63 Rust tests, 909 sidecar tests). Seen on demo data (debug build, dark, 1440 wide). Committed, pushed, bundled with `--release` and copied to `/Applications/Metal.app`; the release build itself was not opened.
- **Lines report.** `LinesRun.stale` (new protocol field) marks a run of the open project with a stale `line_stats` row; the run row in Code draws "~". Runs of other projects are never marked (`line_stats` is not in the ledger). `merged` is now worked out in each run's own project folder, so the all-projects report has it; null when the folder is gone or has no commit.
- **Rebase.** In a branch reflog a rebase is one entry, `rebase (finish): refs/heads/X onto <sha>` (checked on git 2.54; `pull --rebase <args> (finish)` likewise); `branchBase` reads it as a move to `<sha>`, stale if the sha cannot be read. `reflogKind` now accepts the arguments git writes after `pull --rebase` (it read those entries as a true merge before). `repair()` writes `stale`.
- **Layout.** Graph card: three fixed line boxes (16, 15, 14 pt times zoom), `C_NODE_H` 52 → 58. Agent tab: tiles at least 90 pt wide, in two pairs that wrap together (2 × 2 below about 406 pt of panel, never 3 and 1), the button rows wrap. Past list: role, tokens and lines columns are left out while the detail pane is open. Sidebar crew row: an amber `refresh-cw` icon with the tooltip "Role changed" instead of the tag.
- **Pulse.** The ring is static while no window of the app is active (`ring_is_static`, `cx.active_window()`); the activation observer redraws. The still ring (also the Reduce motion one) is now the SVG outline 2 pt out (`RING_SPREAD_STATIC`); the box shadow it was drew as a filled shape cut by the row.
- **Notifications.** Each question event prints why a notification was or was not raised (`metal: notification: …`, `question_outcome` in `notify.rs`); `Notifier`'s bookkeeping is split from the platform calls and tested. Found: any activation of the window, also by a click on a notification, dismisses every posted notification, which may be the "second question did not arrive" case; left as it is. GPUI has no public call to ask for notification permission at start, so the first post can still race the prompt.
- **Seen on demo data:** whole descenders on graph cards at 40% to 200% (run panel and full-width graph); the Agent tab at 430, 383, 344, 300 and 250 pt; "Stop…" on its own row at 250 pt; the Past list with the pane open (the whole note of the "No report" agent); the crew row icon and its tooltip; "~" on run 7 only in Code, Report; the still ring in the background on the sidebar chip, the strip chip and an Activity row. **Not seen:** the Past list with the pane closed (the demo always selects a past agent); the working row of the Master chat; light appearance; anything on a real project.
- **Pulse CPU, not settled.** The debug build on demo data idles at 5 to 6% whatever the motion setting (cause not looked for; the demo ticks). The pulse added about 3 to 4 points with the window active and about 1 in the background. Measure on a release build with a quiet project.
- **Still open:** the generic notification icon (two bundles registered under `dev.metal.Metal`; unregister the `target` copy, then `killall usernoted NotificationCenter`, only with the user's go-ahead).

## History

Moved out of this file on 2026-12-14 to keep it short. Open them only for the section you need (grep the heading first):

- `docs/history/sessions.md`: the notes of sessions 15 to 18;
- `docs/history/decisions.md`: every "Decided on …" section (1.1.0 to 1.4.0, non-blocking agents, approvals);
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

## Spike findings

Run on SDK 0.3.337 with the bundled CLI 2.1.337 and Bun 1.4.3, about 30 short turns in total. "Tested" means observed in a script in `sidecar/spikes/`. "Docs" means read only.

### Accounts and billing (tested)

- Two concurrent sessions in one process, one per `CLAUDE_CONFIG_DIR`, both worked and reported different accounts. Stable over two runs.
- Every session reported `apiKeySource: "none"`.
- Usage is readable for both accounts, including Team:
  - `rate_limit_event` arrives on every model turn, with five-hour and seven-day utilisation as a 0 to 1 fraction. Part of its shape is not in the type definitions.
  - `/usage` sent as a prompt costs no model turn and returns session, weekly and model-scoped percentages with reset times.
  - An experimental control request returns the same numbers. Its name says it may change.

### Session control (tested)

- Streaming input: two messages answered in one session with shared context.
- `interrupt()` works. The turn ends with an error-type result, and the session continues. Treat that result as a normal outcome.
- `resume` works after the host process is killed. The CLI child exits on its own within about 2 seconds.
- An in-process MCP tool that blocks for 150 seconds completed. Longer waits are untested. The limit is set by `createSdkMcpServer({timeout})` or `MCP_TOOL_TIMEOUT` (docs).
- Effort is `options.effort` with `low | medium | high | xhigh | max`. Confirmed taking effect for `low`.
- The built-in subagent tool is listed as `Task`. `disallowedTools: ["Task"]` removes it. Disallow both `Task` and `Agent`.

### Approvals (tested, changes the design)

- `canUseTool` alone does not see every tool call. `echo hi` ran without the callback firing; `touch <file>` did fire it. Allow and deny both work, and the callback can wait 20 seconds.
- A `PreToolUse` hook that returns `permissionDecision: "ask"` makes the callback fire for every call.
- Consequence: each role gets a `PreToolUse` hook that asks for anything outside its pre-approved list. The inbox is fed by `canUseTool`.

### MCP servers (tested unless marked)

- `query.mcpServerStatus()` and the init message report each server as `connected`, `failed`, `needs-auth`, `pending` or `disabled`.
- A working stdio server goes `pending` then `connected` in about 1.5 seconds. A missing command gives `failed` with the error text.
- With `settingSources: []`, three claude.ai connectors still loaded. `strictMcpConfig: true` removed them. Always set it.
- Pre-flight: open the session, poll `mcpServerStatus()` until nothing is `pending`, then send the first prompt.
- Static credentials work: `headers` reach an HTTP server, `env` reaches a stdio server.
- Browser sign-in (tested against a local fake OAuth server, no model turns):
  - A server passed in code that supports client registration reports `needs-auth` before any prompt. One that does not support it reports `failed`.
  - `mcpAuthenticate(name)` returns an `authUrl` and a localhost callback port. Opening that URL and letting the browser hit the callback moves the status to `connected` with no further call.
  - `mcpSubmitOAuthCallbackUrl(name, url)` also completes it, followed by `reconnectMcpServer(name)`.
  - A fresh session with the same server name and URL in the same profile is `connected` at once, so one Connect per server and account is enough.
  - `mcpClearAuth(name)` signs out and removes the client registration.
  - Sign-ins are stored inside the CLI's one credentials entry for the profile, not as separate Keychain entries.
  - These three methods are untyped and undocumented. Not tested: a real provider and token refresh.
- Connect flow for the app: a short session in the target profile calls `mcpAuthenticate`, the app opens `authUrl`, polls the status, and calls `reconnectMcpServer` on running agents.
- Static tokens stay the fallback: the app stores the token in the Keychain and passes it in `headers`.
- Running sessions: `setMcpServers` adds and removes servers, `reconnectMcpServer` retries after a login, `toggleMcpServer` disables and enables.

### Plugins and skills (tested)

- `plugins: [{type: 'local', path}]` loads a plugin, and its skills appear in the session.
- No option loads a bare skills folder. Consequence: the sidecar packs each role's skills into one local plugin folder.
- With clean settings, 20 bundled skills and 5 built-in plugins still load. `settings: {disableBundledSkills: true}` removes the bundled skills. Removing the built-in plugins is not solved yet.

### Chrome (docs)

- The SDK has no Chrome option. The CLI `--chrome` flag is reachable through `extraArgs` but undocumented for SDK use, and enabling it writes a native-messaging file. Not run.
- Consequence: build the WebChrome role on a stdio browser MCP server (`chrome-devtools-mcp` or `@playwright/mcp`). Treat `--chrome` as an experiment.
- The prototype shows `chrome-devtools` as a server that needs a browser login. That is sample data to show the Connect flow; the real server will be a local command.

### Rust and GPUI (tested)

- rustc and cargo 1.100.1, installed with rustup. That is exactly the documented minimum for the UI crates, so there is no headroom; add a `rust-toolchain.toml` when M2 starts.
- Pinned from crates.io: `gpui-kit = "=0.12.0"` (brings `gpui-component 0.12.0` and `gpui-pre 0.3.15`), `serde = "=1.0.229"`, `serde_json = "=1.0.157"`. App code imports `gpui_kit::*`, not `gpui::*`.
- A clean build took 86 seconds including downloads. The blank window opened without errors. `target/` is 3.4 GB and is git-ignored.
- The UI crates require macOS 15 or later. A newer `gpui-pre` exists but must only be bumped together with `gpui-kit`.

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

- Plan limits assume "ordinary, individual usage". Whether many parallel agents count is unconfirmed, so the concurrency caps default to 3 per account and are configurable. The work account is under Commercial Terms, so employer rules may apply.
- The SDK surface changes often, and two things the design uses are unstable or untyped (the usage control request, part of `rate_limit_event`). The sidecar pins the SDK version.
- Sessions write routine state into the profile directories (`~/.claude`, `~/.claude-work`) even with clean settings.
