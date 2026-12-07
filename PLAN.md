# Metal: plan and progress

A Mac app (Rust, GPUI) that shows and drives a tree of Claude Code agents. A master session is always visible, agents have role-based tool lists, and their messages, shared memory and workflows are visible. Single-developer use only, never shared. All usage runs on flat-fee subscriptions, never on per-token API billing.

Last updated: 2026-12-07. M2 and M3 are done; M4 is in progress (notes, tasks and worktrees built; artifacts left).

## Status

| Milestone | State |
|---|---|
| Requirements survey | Done |
| M0 spikes A to E (SDK behaviour) | Done, findings below |
| M0 Rust install and GPUI version pin | Done. A blank window titled "Metal" builds and opens |
| M1 design prototype | Done. Second version (native macOS layout) approved on 2026-12-07 as the first version of the UI |
| M2 thin slice | Done on 2026-12-07. Acceptance passed through the app on the personal account; one Master turn ran on the work account (Claude Team, no API key) |
| M3 messaging and guardrails | Done on 2026-12-07. Questions, guardrails, the timeline, the settings screen, MCP and all nine roles. The new roles were run through the driver only, not through the window |
| M4 memory | In progress. Notes, role memory, task board and worktree isolation done on 2026-12-07 (see "M4 progress"). Artifacts not started |
| M5 workflows | Not started |
| M6 editors and resume | Not started |

The repository holds:

- this file;
- `sidecar/`, a Bun project with the spike scripts in `sidecar/spikes/`;
- the Cargo workspace (`Cargo.toml`, `crates/metal-app`, `crates/metal-protocol`) with the blank-window proof;
- `design/`, the sources of the prototype. `bun design/src/build.mjs` assembles the nine screens from one shared window shell (`design/src/shell.css`, `build.mjs`) and one file per screen in `design/src/screens/`. It writes to `design/project/`.

## Next session: start here

State at the end of the sixth session on 2026-12-07: the first M4 slice is built and was run through the window, followed by a round of fixes (approvals, save conflicts, outside changes; see "M4 progress"). Everything is committed (fourth commit). Typing "continue" means: build the artifacts slice of M4 (`artifact_put`, `artifact_get`, `artifact_list`, the index with writer and readers, the Artifacts tab of the Memory screen), then close the M4 gaps below.

1. **M4, artifacts next.** Then the M4 gaps listed at the end of "M4 progress".
   - Working method (user's request, 2026-12-07): design and spec on the main thread, implementation by Sonnet subagents, to save session usage. What worked for the timeline slice: write the new protocol shapes as fixtures first, then one agent for `sidecar/` and one for `crates/` in parallel, then a Haiku agent that drives the real window on a scratch project whose `.metal/roles/` copies set the cheapest model.
2. Accounts need no file: without `~/.config/metal/accounts.toml` the sidecar uses `~/.claude` as "personal" and `~/.claude-work` as "work". A project picks one with `account = "work"` in `.metal/project.toml`.
3. **Known gaps, in order:**
   - Roles: Planner and Reviewer have never run. The prompt changes made after the live runs (one plain command per Bash call for Developer and Tester, no re-check of a clear result for Master, no dictated shell commands for Leader) were not run again. The allow lists cover cargo, bun, npm, go and pytest only; a Python project without pytest asks for every `python3` call.
   - The Registry screen does not show where a server comes from, so the built-in `chrome-devtools` appears without explanation; add a "Built-in" source label to the detail pane.
   - Closed runs in the tree: two stopped Masters are both named "Master" and differ only by their children; add the start time or the first message. The chevron is small. Newest-first order inside a group was built after the last look at the window.
   - Agents from earlier runs are not listed when the app starts again (resume belongs to M6).
   - Clipping of long inline code in Activity rows and truncation of a long Tools line were built but no run produced text long enough to show them.
   - The sidebar has only Agents and Inbox; the other screens of the design come with their milestones.
   - Timeline and Settings leave out what has nothing behind it yet: the link to the graph, the "wait cycles refused" count, Mac notifications, and changing the default account (shown as text).
   - Never pressed in the window: a stepper in Global scope (it writes `~/.config/metal/settings.toml`, which does not exist yet); covered by unit tests on temp folders only. Light appearance of the two new screens was not looked at.
   - Registry: servers are added by editing `mcp.toml` by hand; "Add server", "Edit", "Import from a profile" and the "Plugins and skills" card are not built. A held spawn has no "Start without it" or "Cancel spawn" button (stop the agent instead) and released holds are not kept as "Resolved".
   - MCP, not exercised: a real provider and token refresh; whether a running agent sees a server's tools after `reconnectMcpServer`; "Reconnect running agents" through the app; a sign-in on the work account; the 5 minute connect timeout. The layout fixes made after the window check (table widths, account rows, one-line working folder) were not looked at in the window.
   - `mcp.updated` carries the whole list, so a start-up check sends about six events in two seconds; the app does not coalesce them.
   - The SDK warns that `canUseTool` is not called for the `mcp__metal__*` tools, because they are plain `allowedTools` entries. Harmless: the spawn guard runs inside the tool handler.

How to drive the window without a person: System Events `click at` does nothing in this app. Clicks through accessibility elements work, and so does the small mouse helper kept in the session scratchpad during the run (rebuild it if needed). `screencapture -l <window id>` captures the window. A synthetic click needs a press of about 250 ms and a mouse move first; a 60 ms press is sometimes ignored. Window screenshots are 2x, so halve their coordinates.

Checks: `cargo build -p metal-app`, `cargo test -p metal-app -p metal-protocol`, and in `sidecar/`: `bunx tsc --noEmit -p .` and `bun test test/`. All four are clean, including the spike file.

## Decided on 2026-12-07

- **Design.** The second version of the prototype (https://claude.ai/artifact/QBzAbHTPihA32jBbjNMAW9) is approved as the first version of the UI: top toolbar, left source list, Master chat as the right sidebar, bottom status bar, light by default. The first version (dark, dense, top navigation) was rejected.
- **GPUI source.** `gpui-kit 0.12.0` from crates.io, pinned exactly, is accepted. It pulls in `gpui-pre 0.3.15`, a GPUI snapshot republished by the widget library's maintainer, not by Zed.
- **MCP login** through the SDK's untyped `mcpAuthenticate` call and the **billing check order** (probe session per account, then a check on each agent's init message) are accepted.

- **Times.** Every time shown in the app is in the computer's local time (user's decision, 2026-12-07). The sidecar sends all times, including `resumesAt` and the usage `resetsAt`, through `localTime()` (local ISO time with the UTC offset); the app shows the clock part as it is. The resume time of a paused account is a countdown in the status bar ("resumes in 2 h 15 min", refreshed every 30 seconds) with the exact local time in a tooltip on hover (`crates/metal-app/src/resume_time.rs`, tests with `cargo test -p metal-app`).

## M2 progress

- Sidecar (`sidecar/src/`): wire protocol, env allowlist, role loader, permission matcher, SQLite store, agent session, orchestrator, stdio loop. Typecheck is clean and the unit tests pass.
- Roles: `roles/master.md`, `roles/explorer.md`.
- `bun sidecar/scripts/drive.ts <project> "<message>"` drives the sidecar without the app. Verified on a scratch project with the cheapest model: Master started an Explorer, a shell command outside the Explorer's pre-approved list went through the approval round trip, the result came back to Master, and the personal account passed the billing check.
- `fixtures/protocol/*.json` are parsed by tests on both sides; `crates/metal-protocol` mirrors `sidecar/src/protocol.ts`.
- `crates/metal-app`: window with toolbar, source list (Agents, Inbox), agent tree and detail, Master chat, status bar.
- Also verified from the command line: denying an approval (the agent carries on and reports the denial), "always for role" approval, and a message sent to the Explorer while it worked (it followed the instruction).
- Fixed on the way: an agent hung when a message reached it mid-run, because the CLI folds such a message into the running turn and reports one result for two messages.
- The window was checked from four screenshots taken by the user (dark appearance): layout matches the design, no overlap or clipping. A greeting to Master worked through the app, as did Stop and starting a new Master.
- The acceptance scenario passed through the app on 2026-12-07 (personal account, cheapest model): Master and Explorer live in the tree, the approval in the Inbox and in the agent's detail, Allow lets the agent continue, a message sent to the Explorer mid-run was followed, the result reached Master, and the status bar showed usage and "Subscription billing · no API key". Run the app with `cargo run -p metal-app -- <project folder>`.
- Fixed from that run: agent text renders as markdown; primary buttons are blue (buttons read `theme.tokens.button_primary`, not `theme.primary`); a long task no longer pushes Activity and the message box out of the window; an agent that waits for approval stays "needs approval" when a message reaches it; closed top-level agents sit in collapsible groups per outcome (Finished, Stopped, Failed), collapsed by default, as decided by the user on 2026-12-07.
- Work account checked from the command line on 2026-12-07: a Master turn on `~/.claude-work` passed the billing check (plan "Claude Team").
- Agents get the PATH of the login shell, so tools such as cargo are found when the app is started from Finder.

## M3 progress

- Questions, done on 2026-12-07. Metal tools `ask_user`, `ask_parent`, `ask_agent`, `reply`, `wait_agent`; routing in `sidecar/src/router.ts` (10 minute timeout, wait cycles refused, 5 questions per pair of agents).
- A spawner blocked in `spawn_agent` cannot see new input, so a question addressed to it ends that call early with the question; it answers with `reply` and calls `wait_agent` to get the result. `wait_agent` comes with `spawn_agent` automatically.
- A question to an agent whose role has no `reply` tool is refused.
- Protocol: `Question`, events `question.asked` and `question.answered`, request `question.answer`, `questions` in the snapshot.
- App: questions share the Inbox with approvals, with an answer field on the card and in the asking agent's detail; the badge and "need you" count both.
- Verified: agent-to-agent through the driver, agent-to-user through the app window. Explorer has `ask_parent` and `ask_user`; Master has `ask_agent`, `reply`, `wait_agent` and, by the user's decision on 2026-12-07, `ask_user`, so it can raise a question in the Inbox as well as talk in the chat. Master's `ask_user` was added after the last run and has not been exercised.
- Not exercised live: timeout, the budget, cycle refusal (unit tests only), and `drive.ts --answer`.
- Guardrails, done on 2026-12-07. Pure logic in `sidecar/src/guard.ts` (17 unit tests), wiring in `orchestrator.ts`.
  - Limits: `max_depth` 4, `max_concurrent` 3 (per account, `[limits.max_concurrent_by_account]` overrides), `fan_out_approval` 4, `pause_at_percent` 85. Read from `[limits]` in `~/.config/metal/settings.toml`, overridden key by key by `.metal/project.toml`. An unknown key is an error.
  - Queue: a spawn over the cap is created at once with status `queued` and starts first in, first out when a slot frees. A slot is held by an open agent that is starting, running or waiting for approval; a spawner waiting for its child holds none, so a deep tree cannot deadlock. The cap gates starts only, so the count can briefly exceed it when a spawner wakes. Master never queues.
  - Fan-out: a spawn that would give the spawner `fan_out_approval` or more open children raises an ordinary approval (tool `spawn_agent`). "Always for role" lifts the check for that role for the rest of the run. The check runs inside the `spawn_agent` handler, so no `PreToolUse` hook was needed.
  - Pause: an account pauses when a usage window reaches `pause_at_percent` or a `rate_limit_event` is `rejected`. New spawns queue, running agents continue. An agent whose turn fails under a `rejected` pause stays open as idle and gets a "continue" message on resume. Resume is automatic at the reset time or manual through `account.resume` (the Resume button in the status bar), which holds off the threshold until that reset.
  - Protocol: status `queued`; `paused`, `pauseReason`, `resumesAt`, `active`, `queued` on the account; `limits` in the snapshot; request `account.resume`.
  - Found on the way: the CLI ran several `spawn_agent` calls of one message one after another, so agents never ran side by side. `spawn_agent` and `wait_agent` are now marked `readOnlyHint`, which makes the calls run at the same time.
  - Verified live through the driver (cap 1, fan-out 2, cheapest model): three parallel spawns, two fan-out approvals, the second and third Explorer created early and started one at a time, results back to Master.
  - Not exercised live: both pause paths, the automatic and manual resume, the parked agent, "always for role" for fan-out, a denied fan-out, stopping or messaging a queued agent. The driver now prints the status at creation, the approval reason and the account counts, but was not run again after that change.
  - Seen in the window on 2026-12-07 (scratch project with `pause_at_percent = 1`, cap 1, fan-out 2): paused account with reason, countdown, tooltip with the local time and Resume button; the countdown going down by itself; queued Explorers in the tree and the queued count in the toolbar; the fan-out card with its reason; Resume draining the queue one at a time. Fixed after that run and not seen again: the pause no longer leaves a red notice in the status bar, and the paused text includes the queued count.
  - Small gap from that run: in the agent detail the top Activity row is cut off right under the "Activity" label while it scrolls.

- Timeline and settings, done on 2026-12-07.
  - Message log: `Message` (`seq`, `time`, `fromId`, `from`, `toId`, `to`, `kind`, `text` clipped to 300 characters), kinds `spawn`, `result`, `ask`, `reply`, `you`. The orchestrator logs one at each send, spawn (also a queued one), result, ask, reply, ask timeout, question to and answer from the user, and approval opened and resolved. Refused asks are not logged. Stored in a `messages` table; `messages` in the snapshot and event `message.logged`.
  - Two more limits: `asks_per_pair` (5) and `ask_timeout_minutes` (10). The router reads them live; a question already waiting keeps its timeout.
  - `limits.set { scope, key, account, value }` sets one key in the global or the project file (`value: null` removes it), reloads, calls `limitsChanged()` and sends `limits.updated`. The snapshot carries `limitLayers` (what each file sets) next to the merged `limits`. The file rewrite (`guard.ts` `rewriteLimitsToml`) replaces only the `[limits]` sections and keeps the rest of the file; the result is parsed before it is written.
  - App: `view/timeline.rs` (filters with counts, rows, "Who talks to whom", loop guard) and `view/settings.rs` (accounts and usage, billing guard, project section, limit steppers per scope with "Use global"). Pure parts have unit tests.
  - Seen in the window (dark, scratch project, cheapest model): a Master and Explorer run filled the timeline with `you`, `spawn` and `result`; the Spawns filter and footer; "Change limits" opening Settings; in project scope + on Spawn depth wrote `max_depth = 5` next to the existing key and "Use global" removed it again.
  - Fixed from that run and seen again in the window: the kind tag no longer wraps inside itself, pair labels wrap instead of being cut, the billing guard text wraps inside its card, and the timeline text drops under the other columns when the card is narrow. The Results and With you filters were seen with the right rows and footer.

## M4 progress

- Notes, tasks and worktrees, done on 2026-12-07. Fixtures first, then one Sonnet agent per side, then a Haiku agent on the window.
- Notes. Shared notes in `.metal/memory/shared/**/*.md`, role memory in `.metal/memory/roles/<role>/**/*.md`; plain files, meant for git. Code: `sidecar/src/memory.ts`.
  - Tools `memory_read`, `memory_write`, `memory_search` (all nine roles). Role scope always means the caller's own role. A write logs a timeline message of kind `memory`.
  - Reads and writes are recorded in a project-wide `note_access` table (kept across runs); the user's edit is recorded as "You". `Note` carries `writers` and `readers`.
  - At start an agent gets its role's notes in its first message (full text up to 6000 characters, otherwise the list) and a line with the number of shared notes.
  - Requests `memory.read`, `memory.write`; event `memory.updated` (whole list); `notes` in the snapshot.
- Tasks. Project-wide `tasks` table. Tools `task_create` (master, leader, planner), `task_update`, `task_list` (all). Status `todo`, `doing`, `blocked`, `done`. Owner `"me"` is the calling agent; a task is owned by an agent or nobody. Event `task.updated`; `tasks` in the snapshot. The board is read-only for the user.
- Worktrees. `sidecar/src/worktree.ts`. A role with `isolation: worktree` (Developer) gets branch `metal/<run>/<role>-<n>` in `.metal/worktrees/<run>-<role>-<n>`, made from the project's HEAD when the agent starts; `AgentInfo.branch` arrives in the `agent.updated` after `agent.created`. No git repository or no commit: shared folder, with a warning.
  - `spawn_agent` takes `in_worktree_of: <agent id>`, so a Tester or Reviewer runs in a Developer's folder. The spawner's result gets a line with branch, commits ahead and that id.
  - States: `active` (any open agent uses it), `dirty`, `unmerged`. A clean worktree with nothing ahead is removed with its branch, also at project open. Unmerged or uncommitted work is never removed automatically.
  - Merging is the user's: `worktree.merge` (`git merge --no-ff` into the project folder; refused when active, dirty, the project has uncommitted tracked changes or is not on the base; a conflict is aborted) and `worktree.remove { force }`. Event `worktrees.updated`; `worktrees` in the snapshot. Agents never merge.
- App: `view/memory.rs`, sidebar item "Memory" under "Knowledge". Tabs Shared notes, Role memory, Tasks, Worktrees (Worktrees is an addition to the approved design). A worktree is a two-line row (branch with Merge and Remove, then "Developer #1 · from main · Not merged · 1 commit ahead"); a six-column table did not fit between the sidebar and the Master chat. Notes have Edit with Save and Cancel. Timeline has the Memory filter. Agent detail shows the branch.
- Seen in the window (dark, scratch git project, cheapest model): the four tabs with counts; a note's body and its "Written by" / "Read by"; Edit and Save writing the file and adding "You"; the task board in four columns at 1360 and two per row at 1000; a Master, Leader, Developer run with the branch in the Developer's detail, the task owned by "Developer #1" and done; Remove asking "Remove 1 unmerged commit?" and Cancel; Merge making the merge commit and removing worktree and branch (twice); the Memory filter with the user's edit; the worktree row at 1360 and 1000; a worktree with an uncommitted file after a restart ("Uncommitted changes · 1 commit ahead", Merge disabled); a forced Remove after "Remove 1 unmerged commit and uncommitted changes?", which left `main` untouched. A Leader started two Testers after the Developer in that run.
- Gaps:
  - Artifacts (tools, index, tab) and note History are not built.
  - Not exercised live: role memory at start with existing notes, whether the Testers the Leader started were given `in_worktree_of` (not looked at), a project without git, a merge conflict, leftovers cleaned at open (unit tests cover them). Planner and Reviewer have still never run.
  - Light appearance of the Memory screen was not looked at. The Edit button does not take keyboard focus.
  - The user cannot add or move tasks. Done tasks from all runs accumulate on the board.

- Fixes after the first slice, done on 2026-12-07 and seen in the window (dark, same scratch project):
  - Permission matcher (`sidecar/src/permissions.ts`). Shell operators are found by a scanner that knows quotes, so a quoted `<noreply@…>` in a commit message no longer counts as redirection; substitution inside double quotes and everything outside quotes still fail the match. `git -C <path> …` counts as `git …` only when the path is the agent's own folder or inside it. `cat`, `head`, `tail`, `od`, `wc` and `ls` are pre-approved only when every path argument resolves inside the agent's folder (no `~`, `# Metal: plan and progress

A Mac app (Rust, GPUI) that shows and drives a tree of Claude Code agents. A master session is always visible, agents have role-based tool lists, and their messages, shared memory and workflows are visible. Single-developer use only, never shared. All usage runs on flat-fee subscriptions, never on per-token API billing.

Last updated: 2026-12-07. M2 and M3 are done; M4 is in progress (notes, tasks and worktrees built; artifacts left).

## Status

| Milestone | State |
|---|---|
| Requirements survey | Done |
| M0 spikes A to E (SDK behaviour) | Done, findings below |
| M0 Rust install and GPUI version pin | Done. A blank window titled "Metal" builds and opens |
| M1 design prototype | Done. Second version (native macOS layout) approved on 2026-12-07 as the first version of the UI |
| M2 thin slice | Done on 2026-12-07. Acceptance passed through the app on the personal account; one Master turn ran on the work account (Claude Team, no API key) |
| M3 messaging and guardrails | Done on 2026-12-07. Questions, guardrails, the timeline, the settings screen, MCP and all nine roles. The new roles were run through the driver only, not through the window |
| M4 memory | In progress. Notes, role memory, task board and worktree isolation done on 2026-12-07 (see "M4 progress"). Artifacts not started |
| M5 workflows | Not started |
| M6 editors and resume | Not started |

The repository holds:

- this file;
- `sidecar/`, a Bun project with the spike scripts in `sidecar/spikes/`;
- the Cargo workspace (`Cargo.toml`, `crates/metal-app`, `crates/metal-protocol`) with the blank-window proof;
- `design/`, the sources of the prototype. `bun design/src/build.mjs` assembles the nine screens from one shared window shell (`design/src/shell.css`, `build.mjs`) and one file per screen in `design/src/screens/`. It writes to `design/project/`.

## Next session: start here

State at the end of the sixth session on 2026-12-07: the first M4 slice is built and was run through the window, followed by a round of fixes (approvals, save conflicts, outside changes; see "M4 progress"). Everything is committed (fourth commit). Typing "continue" means: build the artifacts slice of M4 (`artifact_put`, `artifact_get`, `artifact_list`, the index with writer and readers, the Artifacts tab of the Memory screen), then close the M4 gaps below.

1. **M4, artifacts next.** Then the M4 gaps listed at the end of "M4 progress".
   - Working method (user's request, 2026-12-07): design and spec on the main thread, implementation by Sonnet subagents, to save session usage. What worked for the timeline slice: write the new protocol shapes as fixtures first, then one agent for `sidecar/` and one for `crates/` in parallel, then a Haiku agent that drives the real window on a scratch project whose `.metal/roles/` copies set the cheapest model.
2. Accounts need no file: without `~/.config/metal/accounts.toml` the sidecar uses `~/.claude` as "personal" and `~/.claude-work` as "work". A project picks one with `account = "work"` in `.metal/project.toml`.
3. **Known gaps, in order:**
   - Roles: Planner and Reviewer have never run. The prompt changes made after the live runs (one plain command per Bash call for Developer and Tester, no re-check of a clear result for Master, no dictated shell commands for Leader) were not run again. The allow lists cover cargo, bun, npm, go and pytest only; a Python project without pytest asks for every `python3` call.
   - The Registry screen does not show where a server comes from, so the built-in `chrome-devtools` appears without explanation; add a "Built-in" source label to the detail pane.
   - Closed runs in the tree: two stopped Masters are both named "Master" and differ only by their children; add the start time or the first message. The chevron is small. Newest-first order inside a group was built after the last look at the window.
   - Agents from earlier runs are not listed when the app starts again (resume belongs to M6).
   - Clipping of long inline code in Activity rows and truncation of a long Tools line were built but no run produced text long enough to show them.
   - The sidebar has only Agents and Inbox; the other screens of the design come with their milestones.
   - Timeline and Settings leave out what has nothing behind it yet: the link to the graph, the "wait cycles refused" count, Mac notifications, and changing the default account (shown as text).
   - Never pressed in the window: a stepper in Global scope (it writes `~/.config/metal/settings.toml`, which does not exist yet); covered by unit tests on temp folders only. Light appearance of the two new screens was not looked at.
   - Registry: servers are added by editing `mcp.toml` by hand; "Add server", "Edit", "Import from a profile" and the "Plugins and skills" card are not built. A held spawn has no "Start without it" or "Cancel spawn" button (stop the agent instead) and released holds are not kept as "Resolved".
   - MCP, not exercised: a real provider and token refresh; whether a running agent sees a server's tools after `reconnectMcpServer`; "Reconnect running agents" through the app; a sign-in on the work account; the 5 minute connect timeout. The layout fixes made after the window check (table widths, account rows, one-line working folder) were not looked at in the window.
   - `mcp.updated` carries the whole list, so a start-up check sends about six events in two seconds; the app does not coalesce them.
   - The SDK warns that `canUseTool` is not called for the `mcp__metal__*` tools, because they are plain `allowedTools` entries. Harmless: the spawn guard runs inside the tool handler.

How to drive the window without a person: System Events `click at` does nothing in this app. Clicks through accessibility elements work, and so does the small mouse helper kept in the session scratchpad during the run (rebuild it if needed). `screencapture -l <window id>` captures the window. A synthetic click needs a press of about 250 ms and a mouse move first; a 60 ms press is sometimes ignored. Window screenshots are 2x, so halve their coordinates.

Checks: `cargo build -p metal-app`, `cargo test -p metal-app -p metal-protocol`, and in `sidecar/`: `bunx tsc --noEmit -p .` and `bun test test/`. All four are clean, including the spike file.

## Decided on 2026-12-07

- **Design.** The second version of the prototype (https://claude.ai/artifact/QBzAbHTPihA32jBbjNMAW9) is approved as the first version of the UI: top toolbar, left source list, Master chat as the right sidebar, bottom status bar, light by default. The first version (dark, dense, top navigation) was rejected.
- **GPUI source.** `gpui-kit 0.12.0` from crates.io, pinned exactly, is accepted. It pulls in `gpui-pre 0.3.15`, a GPUI snapshot republished by the widget library's maintainer, not by Zed.
- **MCP login** through the SDK's untyped `mcpAuthenticate` call and the **billing check order** (probe session per account, then a check on each agent's init message) are accepted.

- **Times.** Every time shown in the app is in the computer's local time (user's decision, 2026-12-07). The sidecar sends all times, including `resumesAt` and the usage `resetsAt`, through `localTime()` (local ISO time with the UTC offset); the app shows the clock part as it is. The resume time of a paused account is a countdown in the status bar ("resumes in 2 h 15 min", refreshed every 30 seconds) with the exact local time in a tooltip on hover (`crates/metal-app/src/resume_time.rs`, tests with `cargo test -p metal-app`).

## M2 progress

- Sidecar (`sidecar/src/`): wire protocol, env allowlist, role loader, permission matcher, SQLite store, agent session, orchestrator, stdio loop. Typecheck is clean and the unit tests pass.
- Roles: `roles/master.md`, `roles/explorer.md`.
- `bun sidecar/scripts/drive.ts <project> "<message>"` drives the sidecar without the app. Verified on a scratch project with the cheapest model: Master started an Explorer, a shell command outside the Explorer's pre-approved list went through the approval round trip, the result came back to Master, and the personal account passed the billing check.
- `fixtures/protocol/*.json` are parsed by tests on both sides; `crates/metal-protocol` mirrors `sidecar/src/protocol.ts`.
- `crates/metal-app`: window with toolbar, source list (Agents, Inbox), agent tree and detail, Master chat, status bar.
- Also verified from the command line: denying an approval (the agent carries on and reports the denial), "always for role" approval, and a message sent to the Explorer while it worked (it followed the instruction).
- Fixed on the way: an agent hung when a message reached it mid-run, because the CLI folds such a message into the running turn and reports one result for two messages.
- The window was checked from four screenshots taken by the user (dark appearance): layout matches the design, no overlap or clipping. A greeting to Master worked through the app, as did Stop and starting a new Master.
- The acceptance scenario passed through the app on 2026-12-07 (personal account, cheapest model): Master and Explorer live in the tree, the approval in the Inbox and in the agent's detail, Allow lets the agent continue, a message sent to the Explorer mid-run was followed, the result reached Master, and the status bar showed usage and "Subscription billing · no API key". Run the app with `cargo run -p metal-app -- <project folder>`.
- Fixed from that run: agent text renders as markdown; primary buttons are blue (buttons read `theme.tokens.button_primary`, not `theme.primary`); a long task no longer pushes Activity and the message box out of the window; an agent that waits for approval stays "needs approval" when a message reaches it; closed top-level agents sit in collapsible groups per outcome (Finished, Stopped, Failed), collapsed by default, as decided by the user on 2026-12-07.
- Work account checked from the command line on 2026-12-07: a Master turn on `~/.claude-work` passed the billing check (plan "Claude Team").
- Agents get the PATH of the login shell, so tools such as cargo are found when the app is started from Finder.

## M3 progress

- Questions, done on 2026-12-07. Metal tools `ask_user`, `ask_parent`, `ask_agent`, `reply`, `wait_agent`; routing in `sidecar/src/router.ts` (10 minute timeout, wait cycles refused, 5 questions per pair of agents).
- A spawner blocked in `spawn_agent` cannot see new input, so a question addressed to it ends that call early with the question; it answers with `reply` and calls `wait_agent` to get the result. `wait_agent` comes with `spawn_agent` automatically.
- A question to an agent whose role has no `reply` tool is refused.
- Protocol: `Question`, events `question.asked` and `question.answered`, request `question.answer`, `questions` in the snapshot.
- App: questions share the Inbox with approvals, with an answer field on the card and in the asking agent's detail; the badge and "need you" count both.
- Verified: agent-to-agent through the driver, agent-to-user through the app window. Explorer has `ask_parent` and `ask_user`; Master has `ask_agent`, `reply`, `wait_agent` and, by the user's decision on 2026-12-07, `ask_user`, so it can raise a question in the Inbox as well as talk in the chat. Master's `ask_user` was added after the last run and has not been exercised.
- Not exercised live: timeout, the budget, cycle refusal (unit tests only), and `drive.ts --answer`.
- Guardrails, done on 2026-12-07. Pure logic in `sidecar/src/guard.ts` (17 unit tests), wiring in `orchestrator.ts`.
  - Limits: `max_depth` 4, `max_concurrent` 3 (per account, `[limits.max_concurrent_by_account]` overrides), `fan_out_approval` 4, `pause_at_percent` 85. Read from `[limits]` in `~/.config/metal/settings.toml`, overridden key by key by `.metal/project.toml`. An unknown key is an error.
  - Queue: a spawn over the cap is created at once with status `queued` and starts first in, first out when a slot frees. A slot is held by an open agent that is starting, running or waiting for approval; a spawner waiting for its child holds none, so a deep tree cannot deadlock. The cap gates starts only, so the count can briefly exceed it when a spawner wakes. Master never queues.
  - Fan-out: a spawn that would give the spawner `fan_out_approval` or more open children raises an ordinary approval (tool `spawn_agent`). "Always for role" lifts the check for that role for the rest of the run. The check runs inside the `spawn_agent` handler, so no `PreToolUse` hook was needed.
  - Pause: an account pauses when a usage window reaches `pause_at_percent` or a `rate_limit_event` is `rejected`. New spawns queue, running agents continue. An agent whose turn fails under a `rejected` pause stays open as idle and gets a "continue" message on resume. Resume is automatic at the reset time or manual through `account.resume` (the Resume button in the status bar), which holds off the threshold until that reset.
  - Protocol: status `queued`; `paused`, `pauseReason`, `resumesAt`, `active`, `queued` on the account; `limits` in the snapshot; request `account.resume`.
  - Found on the way: the CLI ran several `spawn_agent` calls of one message one after another, so agents never ran side by side. `spawn_agent` and `wait_agent` are now marked `readOnlyHint`, which makes the calls run at the same time.
  - Verified live through the driver (cap 1, fan-out 2, cheapest model): three parallel spawns, two fan-out approvals, the second and third Explorer created early and started one at a time, results back to Master.
  - Not exercised live: both pause paths, the automatic and manual resume, the parked agent, "always for role" for fan-out, a denied fan-out, stopping or messaging a queued agent. The driver now prints the status at creation, the approval reason and the account counts, but was not run again after that change.
  - Seen in the window on 2026-12-07 (scratch project with `pause_at_percent = 1`, cap 1, fan-out 2): paused account with reason, countdown, tooltip with the local time and Resume button; the countdown going down by itself; queued Explorers in the tree and the queued count in the toolbar; the fan-out card with its reason; Resume draining the queue one at a time. Fixed after that run and not seen again: the pause no longer leaves a red notice in the status bar, and the paused text includes the queued count.
  - Small gap from that run: in the agent detail the top Activity row is cut off right under the "Activity" label while it scrolls.

- Timeline and settings, done on 2026-12-07.
  - Message log: `Message` (`seq`, `time`, `fromId`, `from`, `toId`, `to`, `kind`, `text` clipped to 300 characters), kinds `spawn`, `result`, `ask`, `reply`, `you`. The orchestrator logs one at each send, spawn (also a queued one), result, ask, reply, ask timeout, question to and answer from the user, and approval opened and resolved. Refused asks are not logged. Stored in a `messages` table; `messages` in the snapshot and event `message.logged`.
  - Two more limits: `asks_per_pair` (5) and `ask_timeout_minutes` (10). The router reads them live; a question already waiting keeps its timeout.
  - `limits.set { scope, key, account, value }` sets one key in the global or the project file (`value: null` removes it), reloads, calls `limitsChanged()` and sends `limits.updated`. The snapshot carries `limitLayers` (what each file sets) next to the merged `limits`. The file rewrite (`guard.ts` `rewriteLimitsToml`) replaces only the `[limits]` sections and keeps the rest of the file; the result is parsed before it is written.
  - App: `view/timeline.rs` (filters with counts, rows, "Who talks to whom", loop guard) and `view/settings.rs` (accounts and usage, billing guard, project section, limit steppers per scope with "Use global"). Pure parts have unit tests.
  - Seen in the window (dark, scratch project, cheapest model): a Master and Explorer run filled the timeline with `you`, `spawn` and `result`; the Spawns filter and footer; "Change limits" opening Settings; in project scope + on Spawn depth wrote `max_depth = 5` next to the existing key and "Use global" removed it again.
  - Fixed from that run and seen again in the window: the kind tag no longer wraps inside itself, pair labels wrap instead of being cut, the billing guard text wraps inside its card, and the timeline text drops under the other columns when the card is narrow. The Results and With you filters were seen with the right rows and footer.

## M4 progress

- Notes, tasks and worktrees, done on 2026-12-07. Fixtures first, then one Sonnet agent per side, then a Haiku agent on the window.
- Notes. Shared notes in `.metal/memory/shared/**/*.md`, role memory in `.metal/memory/roles/<role>/**/*.md`; plain files, meant for git. Code: `sidecar/src/memory.ts`.
  - Tools `memory_read`, `memory_write`, `memory_search` (all nine roles). Role scope always means the caller's own role. A write logs a timeline message of kind `memory`.
  - Reads and writes are recorded in a project-wide `note_access` table (kept across runs); the user's edit is recorded as "You". `Note` carries `writers` and `readers`.
  - At start an agent gets its role's notes in its first message (full text up to 6000 characters, otherwise the list) and a line with the number of shared notes.
  - Requests `memory.read`, `memory.write`; event `memory.updated` (whole list); `notes` in the snapshot.
- Tasks. Project-wide `tasks` table. Tools `task_create` (master, leader, planner), `task_update`, `task_list` (all). Status `todo`, `doing`, `blocked`, `done`. Owner `"me"` is the calling agent; a task is owned by an agent or nobody. Event `task.updated`; `tasks` in the snapshot. The board is read-only for the user.
- Worktrees. `sidecar/src/worktree.ts`. A role with `isolation: worktree` (Developer) gets branch `metal/<run>/<role>-<n>` in `.metal/worktrees/<run>-<role>-<n>`, made from the project's HEAD when the agent starts; `AgentInfo.branch` arrives in the `agent.updated` after `agent.created`. No git repository or no commit: shared folder, with a warning.
  - `spawn_agent` takes `in_worktree_of: <agent id>`, so a Tester or Reviewer runs in a Developer's folder. The spawner's result gets a line with branch, commits ahead and that id.
  - States: `active` (any open agent uses it), `dirty`, `unmerged`. A clean worktree with nothing ahead is removed with its branch, also at project open. Unmerged or uncommitted work is never removed automatically.
  - Merging is the user's: `worktree.merge` (`git merge --no-ff` into the project folder; refused when active, dirty, the project has uncommitted tracked changes or is not on the base; a conflict is aborted) and `worktree.remove { force }`. Event `worktrees.updated`; `worktrees` in the snapshot. Agents never merge.
- App: `view/memory.rs`, sidebar item "Memory" under "Knowledge". Tabs Shared notes, Role memory, Tasks, Worktrees (Worktrees is an addition to the approved design). A worktree is a two-line row (branch with Merge and Remove, then "Developer #1 · from main · Not merged · 1 commit ahead"); a six-column table did not fit between the sidebar and the Master chat. Notes have Edit with Save and Cancel. Timeline has the Memory filter. Agent detail shows the branch.
- Seen in the window (dark, scratch git project, cheapest model): the four tabs with counts; a note's body and its "Written by" / "Read by"; Edit and Save writing the file and adding "You"; the task board in four columns at 1360 and two per row at 1000; a Master, Leader, Developer run with the branch in the Developer's detail, the task owned by "Developer #1" and done; Remove asking "Remove 1 unmerged commit?" and Cancel; Merge making the merge commit and removing worktree and branch (twice); the Memory filter with the user's edit; the worktree row at 1360 and 1000; a worktree with an uncommitted file after a restart ("Uncommitted changes · 1 commit ahead", Merge disabled); a forced Remove after "Remove 1 unmerged commit and uncommitted changes?", which left `main` untouched. A Leader started two Testers after the Developer in that run.
- Gaps:
  - Artifacts (tools, index, tab) and note History are not built.
  - Not exercised live: role memory at start with existing notes, whether the Testers the Leader started were given `in_worktree_of` (not looked at), a project without git, a merge conflict, leftovers cleaned at open (unit tests cover them). Planner and Reviewer have still never run.
  - Light appearance of the Memory screen was not looked at. The Edit button does not take keyboard focus.
  - The user cannot add or move tasks. Done tasks from all runs accumulate on the board.
, wildcards, or symlinks that lead out); this also tightened the old `ls *` and `wc *` rules. Other pre-approved Bash rules have no path check.
  - Tester, Reviewer and Developer: read-only rules added (`cat`, `head`, `tail`, `od`, `git rev-list`, `git worktree list`) and prompt lines (work in the folder you were started in, no `-C`, no `cd`; Developer commits with one `-m` and no co-author line). A Master, Leader, Developer, Tester run then needed 0 approvals (9 before).
  - Save conflict. `memory.write` carries `baseUpdatedAt` and answers `{ conflict }`; on a conflict nothing is written. `updatedAt` is the file's mtime in milliseconds and every sidecar write moves it. The app shows a notice above the editor when the note changes underneath, and on Save a panel with "Their version", "Your version" and "Overwrite with mine", "Keep theirs", "Back to editing". A change made by hand is named "Someone outside Metal".
  - Unsaved text: Cancel, another note or another Memory tab ask "Discard your changes to <path>?"; another sidebar screen keeps the editor.
  - Outside changes. The sidecar watches `.metal/memory` (300 ms debounce) and rechecks worktrees every 5 seconds while any exist; the app sends `worktrees.refresh` when the Worktrees tab opens. Neither removes a worktree. Seen: a note edited and a note created by hand within 2 seconds; an uncommitted file and an extra commit in a worktree within 10 seconds.
  - Not looked at: long text scrolling inside the conflict blocks; the conflict with an agent as the other writer (unit test only); these screens at the 1000 width and in light appearance.

- MCP, done on 2026-12-07.
  - Registry: `~/.config/metal/registry/mcp.toml`, overridden by server name by `.metal/mcp.toml`. `[servers.<name>]` with `type` (`http`, `sse`, `stdio`); `url`, `auth` (`none`, `browser`, `token`), `header`, `header_prefix` for remote servers; `command`, `args`, `env`, `secret_env` for local ones. Unknown keys, billing variables and the name `metal` are errors. Code: `sidecar/src/mcp.ts` (pure), `mcp-manager.ts` (checks, connect, states), `secrets.ts`.
  - Secrets: macOS Keychain, service `metal-mcp`, account `<account>/<server>/<key>`, written through `security -i` on stdin so the value is not in a process's arguments. Values must be printable ASCII on one line.
  - Check: one short session per account with no prompt, polling `mcpServerStatus()`; run in the background at `project.open` and on `mcp.check`, which also re-reads the files. States: `unknown`, `checking`, `connected`, `needs_login`, `connecting`, `not_set_up`, `failing`.
  - Connect: `mcp.connect` answers `{ authUrl }` and the app opens it; the sidecar keeps the session open and polls for up to 5 minutes. `mcp.secret.set`, `mcp.signout`, `mcp.reconnect` complete the set. Results arrive as `mcp.updated` (whole list).
  - Roles: `mcp_servers: [{name, optional}]`. Connected servers are added to the agent's session; their tools go through approvals unless `allowed_tools` has a rule such as `mcp__github__*`. A missing optional server adds one note line to the agent's first message.
  - Pre-flight: a required server must be `connected` for the agent's account (stored state younger than 5 minutes, else a fresh check). Otherwise the agent is created with status `held` and one `Hold` per server (`holds.updated`); it holds no slot, and goes on through the pause and concurrency gate when the server connects. A Master can be held too.
  - App: `view/registry.rs` (table per account, detail pane, Connect, masked secret fields, Sign out, Test connection, Reconnect running agents, empty state), hold cards in the Inbox and in the agent's detail, status "held", sidebar group "Configure" with Registry and Settings.
  - Verified through the driver and in the window (scratch project, cheapest model, local fake OAuth server, real Keychain): `needs_login` and `not_set_up` at start; a secret saved from the masked field gives `connected`; an Explorer whose role requires the server is held with an Inbox card; Connect releases it, it runs and Master gets the result; Sign out returns both states. No Keychain entry was left.

- Roles, done on 2026-12-07.
  - All nine roles are in `roles/`. Spawn rights as planned: Master starts Leader, Explorer, Planner, WebSearch, WebChrome; Leader starts Explorer, Planner, Developer, Reviewer, Tester, WebSearch; the others start nothing.
  - Models (my choice, change per project in `.metal/roles/`): Master, Planner and Reviewer on Opus; Leader, Developer, Tester and WebChrome on Sonnet; Explorer and WebSearch on Haiku. Only Developer has Edit and Write. All roles use `isolation: shared` or `none`.
  - Each role has a `description` in its frontmatter. It is in `RoleSummary` and the `spawn_agent` tool lists every role the agent may start as `name: description`, so a spawner can choose.
  - Built-in registry layer: `registry/mcp.toml` in the repository (or `METAL_REGISTRY_FILE`), below the global and the project file; `source` is `builtin`. It holds `chrome-devtools`: `npx -y chrome-devtools-mcp@1.15.0 --isolated --no-usage-statistics` (a temporary browser profile with no sign-ins). WebChrome requires it and pre-approves `mcp__chrome-devtools__*`.
  - Bash rules never match a command with `&&`, `;`, a pipe, a redirect or `$(...)` (`permissions.ts`), so such commands always go to the Inbox.
  - Verified through the driver, every role on Haiku, scratch project: Master to Leader to Developer and Tester added a function and the result came back up (9 approvals, all for compound or `python3` commands); WebChrome connected with no hold and no approval, read example.com and left no Chrome process; WebSearch answered with a link.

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
  - `spawn_agent`, `agent_status`, `report_result`
  - `ask_agent`, `ask_parent`, `ask_user`, `reply`
  - `memory_read`, `memory_write`, `memory_search`
  - `task_create`, `task_update`, `task_list`
  - `artifact_put`, `artifact_get`, `artifact_list`
  - `workflow_create`, `workflow_update`, `workflow_status`
- Spawn guard checks, in order: role spawn rights, depth cap, fan-out approval threshold, MCP pre-flight, account pause state, concurrency cap (else queue).
- Ask routing: a question is delivered into the target's input stream as a tagged message. The asker's tool call waits for `reply` with a timeout. The router refuses wait cycles and enforces an ask budget per agent pair.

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
