# Metal: plan and progress

A Mac app (Rust, GPUI) that shows and drives a tree of Claude Code agents. A master session is always visible, agents have role-based tool lists, and their messages, shared memory and workflows are visible. Single-developer use only, never shared. All usage runs on flat-fee subscriptions, never on per-token API billing.

Last updated: 2026-12-08 (thirteenth session). M2 to M6 are done. The whole UI was redesigned (direction "Desk") and new functions were added: usage and cost, lines changed, git tools, the ⌘K palette, motion and "New session". Version 1.0.0 is released, pushed and installed in `/Applications`.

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

Sixteenth session, 2026-12-09: version 1.4.0, built on 1.3.0 (commit 4fe3fcb). Built, the four checks clean, committed and bundled (`target/Metal.app`). Late instructions and result batching were seen live on Haiku (about 35 model calls, scratch project); worktree cleanup and the setup hook are covered by tests only; no real auto-compaction was run. The window was looked at on demo data (`METAL_DEMO=1`, plus `METAL_DEMO_LOW_DISK=1` and `METAL_DEMO_SETUP=1`), dark and partly light: the Worktrees tab (total, "Kept" sizes and reasons, "Removed (N)"), the low-disk and setup notices, the "Worktree setup" card in Settings and the "Context" row render. Known gaps: notes in the Past agents list are cut at 9 to 20 characters beside the detail pane; a long setup command in the notice was not tried; the 1.3.0 gaps below remain. What it changed is in "Decided on 2026-12-09 (1.4.0)" below. Next: a real task on 1.4.0.

Fifteenth session, 2026-12-09: version 1.3.0, the fixes from the first large real run (run 14 in `~/Praca/MonoAlpha`, 238 agents). Built, the four checks clean, seen through the driver on Haiku (about 48 turns on a scratch project); committed, NOT bundled. The window was looked at on demo data (dark, partly light): waiting, "Ended without a report", "reopened ×N", "Reopen and send", the Task row, stale "~" marks, the "You" card and the new Settings row render; not seen again after the last edit: the Past list row ("No report" in amber, time column 80). Known gaps: the run row under "Runs and the commits they produced" has no "~"; the sidebar crew row cuts the name beside the "role changed" tag; Graph and Timeline were not looked at. What it changed is in "Decided on 2026-12-09 (1.3.0)" below; 1.4.0 is planned there too. The approved plan is `~/.claude/plans/first-real-world-task-agile-patterson-of-6cfa408a-758a-4db8-a507-b6d406e2b8b4.md`. The rules for reporting, waiting, reopening and tasks now live in the shared suffix (`AgentSession.prompt()` in `sidecar/src/agent.ts`), so they reach overridden roles; the matching bullets were removed from `roles/*.md` and from the user's files in `~/.config/metal/roles` (no backup was made of those). Next: bundle 1.3.0 if the user asks, a real task on it, then 1.4.0.

### Decided on 2026-12-09 (1.4.0)

- **Worktree cleanup.** A worktree with no open agent is removed when it is clean and its HEAD is an ancestor of the base or in any remote-tracking branch. Only the folder goes; the branch and the row stay (`removed_at`, `head_sha`, state `removed`), and a reopen or `in_worktree_of` recreates the folder at the same path (branch recreated from `head_sha` if it was deleted). A clean worktree with no commits ahead keeps the 1.3.0 path (branch and row deleted). Checked on close (inside the 5 s result race) and in the 60 s idle look. `reconcile` also runs on refresh; a folder deleted by hand is marked removed if its branch exists.
- **Sizes and low disk.** `du -sk` outside the git queue, at most every 5 min per tree (`sidecar/src/disk.ts`). Below 1 GB free (`LOW_DISK_BYTES`) the app shows a notice and a start that needs a new worktree stays queued with "waits: low disk space"; a reopen that must recreate a folder is refused with a message.
- **Setup hook.** `[worktree] setup = "…"` in `.metal/project.toml`, run with `sh -c` in a new or restored worktree (`METAL_PROJECT_DIR`, `METAL_WORKTREE_DIR`, 10 min timeout), outside the git queue. Runs only when approved: sha256 of project path + command in `<config>/worktree-setup.json`; a changed command needs a new approval. The agent's start note says whether it ran, failed or was not approved; failure does not block the agent. Top-level untracked paths it creates are stored (`setup_paths`) and ignored by dirty checks and line counts.
- **Late instructions.** A text message for a working agent (from `message_agent` or the user) is handed over at its next tool batch through the SDK's `PostToolBatch` hook (`additionalContext`), then removed from the inbox. Results, notes, questions and messages with images still wait for turn end. Spike `scratchpad/spikes/e8.ts`: the hook fires for built-in and in-process MCP tools and the text reaches the model in the same turn.
- **Master cost.** Auto-compact at about 120k tokens: `settings.autoCompactWindow = 153_000` (the threshold is the window minus 33k; minimum window 100k; `MASTER_COMPACT_TOKENS` is a constant, not a setting). `PreCompact` returns `{systemMessage}` as compact instructions (checked with a manual `/compact` only). Child results for an idle Master are batched for 5 s (`RESULT_BATCH_MS`). Result cut for Master 1500 → 1000 characters, head 1200 → 600. `AgentInfo.contextTokens` (input + cache read + cache creation of the last assistant message) shown as "Context 84k", amber above 150k.
- **Known limits.** Removing a large folder holds the git queue until done. A timed-out hook kills the shell and its direct children only. The setup result is not kept across a sidecar restart. No real auto-compaction was run. The event list has no "delivered mid-turn" mark.

### Decided on 2026-12-09 (1.3.0)

- **Why agents were closed early.** A child's result waited for its worktree close-out behind the 5 s worktree poll; in the gap the parent had no open work, was nudged and closed, and the late results were abandoned. Now: `openWork` counts a child until its result is delivered; the closing note is raced against 5 s; an ended agent keeps unread input (`ResumeData.pending`) and its senders are told; idle worktrees are inspected at most every 60 s and the lines measure runs outside the git queue.
- **Results are labelled**: `[Result from X (reported | ended without a report | failed | stopped)]`, `AgentInfo.ending`. The spawner decides what happens next; Metal reopens nothing itself.
- **Reopening.** `message_agent` on an ended child, `ask_agent` to an own ended child, and the user's message to a closed agent reopen it through SDK `resume` (works after a full close, and from another cwd; checked by spike). Same id and name, `AgentInfo.reopened`. A removed worktree folder is restored from its branch; one removed as empty is made fresh from the current HEAD; a merged or force-removed branch is refused with the reason. A reopen waits up to 10 s for the previous result to reach the parent.
- **Waiting.** A background Bash command is open work ("waiting for background: …"); the CLI starts a turn by itself when it ends (spike), which Metal accounts for and which the cap cannot hold back. New tool `wait(reason, minutes?)`, implied by `report_result`; limit `maxWaitMinutes` (120); 20 timer wakes with nothing done end the agent unreported. Waits survive a restart, background commands do not (the resume message says so).
- **Cap.** Wakes are gated (`tryWake` → `mayWake`), wake entries go before starts, the running spawner is counted, so a child starts when its spawner's turn ends. Master is counted, never gated.
- **Tasks.** `spawn_agent(task_id)`: doing at start, done on a report, blocked with a note otherwise, doing again on reopen; hand edits win. Task ids are never reissued (`counters` table).
- **Lines.** Counted from the worktree's fork commit (`worktrees.fork_sha`) with a reflog rule (`countBase` in `sidecar/src/lines.ts`): a reset, checkout or pull onto foreign commits moves the base past them; pushed work is banked before a move. A merged or deleted worktree keeps its figure; a failed measure marks it stale ("~"); rows from before 1.3.0 show as stale. Only reflog-own commits are credited to agents; the user's commits are a separate "You" figure. Limits: sharers of a folder are credited to its owner; true merges of foreign work are marked stale.
- **Seen live on Haiku:** tasks created and linked without steering by a fresh Master, cap 2 held, background wake, `wait` with a timer, reopen after a report and after a stop (by the user and by Master), +3 after a reset onto a foreign branch. **Not seen live:** an unreported ending and its label; Leaders and Developers (Master always chose General purpose); `stop_agent` then `message_agent` from an agent; a restart with a waiting agent; a Master resumed from an older session creating tasks (it did not under the earlier wording; the wording was then made unconditional and not re-run).
- **1.4.0, decided, not built:** remove a finished agent's worktree folder when clean and merged or pushed (branch kept, restore on reopen), sizes and a low-disk warning; a per-project worktree setup hook (`[worktree] setup` in `.metal/project.toml`, approved once); messages to a busy agent at its next tool call (`PostToolBatch` hook, needs a spike); Master's token cost (auto-compact near 120k with a `PreCompact` hint, batching results, shorter result head, context size in the UI).

Fourteenth session, 2026-12-08: version 1.1.0, the chat improvements asked for after the first real run (run 7 in `~/Praca/MonoAlpha`). Later the same day, version 1.2.0: non-blocking agents, slim Master, General purpose and the run-only Timeline ("Decided on 2026-12-08 (non-blocking agents)"); built, tested, seen through the driver on Haiku, pushed. `/Applications/Metal.app` is the 1.2.0 release build. The user's global role files in `~/.config/metal/roles` (master, leader, developer, planner, reviewer, tester) were rebuilt from the 1.2.0 built-in files with the user's edits carried over; the old ones are in `~/.config/metal/roles-backup-2026-12-08`. A built-in role change does not reach a role the user has overridden. Typing "continue" means: ask the user what comes next, offering (a) the "Not seen live" list, (b) the "Not built" list, (c) the older gaps below. What 1.1.0 added is in "Decided on 2026-12-08 (1.1.0, chat)".

1. **What the app is now.**
   - Layout: sidebar (project, search, Master, Needs you, work areas, crew with Live and Past, footer), Master in the centre with the Needs-you tray and a multi-line composer, run panel on the right (Run, Agent, Graph, Timeline), a run strip on the other screens. Dark first; light follows the system. Below 1180 pt the sidebar is a 56 pt strip and the run panel a sheet.
   - Areas and keys: Master ⌘1, Needs you ⌘2, Tasks ⌘3, Notes & artifacts ⌘4, Code ⌘5, Workflows ⌘6, Usage ⌘7, Roles ⌘8, Tool servers ⌘9, Settings ⌘,; ⌘K palette; ⌘/ shortcut sheet; ⌘0 and ⌥⌘0 panels. The binding table is `shell::bindings()` in `crates/metal-app/src/view/shell.rs`.
   - Code: `crates/metal-app/src/ui/` is the design system (theme, icons, glyph, components, forms, layout, data, charts, feedback, motion, gallery). `view/` holds the shell (`shell.rs`, `chrome.rs`, `sidebar.rs`, `master.rs`, `runpanel.rs`, `needs.rs`, `session.rs`, `palette.rs`) and one file or folder per area (`memory/` holds tasks, notes, artifacts and the Code area).
   - Usage and cost: tokens and the SDK's own cost per turn and model (`sidecar/src/usage.ts`, tables `usage_turns`, `usage_cursor`, `usage_minutes`); a price row in `registry/prices.toml` overrides the SDK's cost; every money figure is an estimate. History of all projects is mirrored to `~/.config/metal/usage.db`.
   - Lines changed: from git for agents with a worktree, counted from the worktree's fork commit (see 1.3.0 above); counted from Edit and Write calls for agents in the shared checkout (approximate). The run total counts agents only; the user's commits are a separate figure.
   - Git (`sidecar/src/git.ts`, `git-tools.ts`): argument arrays only, never force, reset, clean or branch deletion; writes refused in a worktree an agent works in; pull is fast-forward only; push sends one named branch; pull request through `gh`; no automatic fetch; discard of untracked files allowed behind a confirmation that lists them.
   - Runs: a run belongs to a session, not to an app launch. Reopening with a resumable Master continues its run. A new run starts with a new Master or with "New session" (`session.new`: stops Master and the run's open agents, deepest first, and the run's workflow runs).
   - Welcome window: reads `.metal/status.json`, which the sidecar keeps current with a 30 s heartbeat; older than 90 s with a window open reads as interrupted.
   - Agent commits carry no `Co-Authored-By` trailer.
2. **Looking at the UI without the sidecar.** `METAL_DEMO=1 cargo run -p metal-app` opens a sample project "harbor" with every state (`src/demo.rs`, `demo_server.rs`, `demo_usage.rs`, `demo_git.rs`); `METAL_WELCOME=1` the welcome window alone; `METAL_GALLERY=1` the component gallery with a Motion section; `METAL_APPEARANCE=light|dark`; `METAL_REDUCE_MOTION=1`.
3. **Working method (user's request, 2026-12-07, used again on 2026-12-08):** design and spec on the main thread, implementation by Sonnet subagents. Protocol shapes as fixtures first, one agent for `sidecar/` and one for `crates/` in parallel, then the four checks, then a visual pass on demo data, then real runs with `METAL_MODEL_OVERRIDE=claude-haiku-5-5` on a scratch project. Several screen developers can work in one tree if each owns its files and waits out build errors in other files. Ask the user before any launch of the app or any model turn; they said "pause before live tests" on 2026-12-07 and gave the go-ahead step by step. Do not `git stash` while a window agent is building.
4. **Not seen live:** an approval card in the new tray; a worktree turning read-only while an agent works in it; the notification for a waiting gate; a real GitHub push; `gh` (not installed on this machine); a real pause at a limit with the new Usage screen; the work account with the new figures; real CSV export. Motion: the answered-card collapse, glyph cross-fade, counting figures and drag lift were never captured in frames, nor anything in light appearance.
5. **Known defects:** notifications show a generic icon (bundle and icon file are right; probably a stale Notification Center cache from two copies of the app; try `killall usernoted NotificationCenter`). The "needs you" pulse costs about 1.5% CPU while something waits (0% otherwise). One of two question notifications did not arrive in the verification session; cause unknown. In the lines report for all projects the "merged" figure is empty.
6. **Not built:** the review diff of a workflow an agent changed; zoom on the workflow editor canvas; the "Schedule" starter; changing a task's owner; a commit-details view; per-cell editing in the role matrix; "Replace" for a stored token and name/value rows for environment values; `@` mention in the composer; Enter on a graph node; a key for "Pause every agent"; the Dock badge for waiting items (unchecked); the Settings "Log" tab; the "Plugins and skills" card for tool servers.
7. Accounts need no file: without `~/.config/metal/accounts.toml` the sidecar uses `~/.claude` as "personal" and `~/.claude-work` as "work". A project picks one with `account = "work"` in `.metal/project.toml`, or from Settings.
8. **Older gaps that still stand:**
   - Tool servers: import takes only the user-scope `mcpServers` of a profile and treats every env value as a secret. A file saved from the app loses its comments.
   - Tasks: the user's move of an unowned task to Doing leaves it unowned.
   - Graph: two agents running side by side and a dashed message edge between two agents that are not parent and child were seen on demo data only.
   - The driver does not print the message an agent gets on resume, so "You were paused by the user" was not seen in a live pass.
   - Settings: the "Checked today: N sessions. Blocked: 0." line of the billing guard is left out.
   - A held spawn's "Connect now" was not seen with a server that can connect; released holds are kept for the sidecar's lifetime only, 20 at most.
   - MCP, not exercised: a real provider and token refresh; whether a running agent sees a server's tools after `reconnectMcpServer`; "Reconnect running agents" through the app; a sign-in on the work account; the 5 minute connect timeout.
   - The SDK warns that `canUseTool` is not called for the `mcp__metal__*` tools, because they are plain `allowedTools` entries. Harmless: the spawn guard runs inside the tool handler.

How to drive the window without a person: System Events `click at` does nothing in this app. Clicks through accessibility elements work, and so does a small CoreGraphics mouse helper (rebuild it in the scratchpad if needed). `screencapture -l <window id>` captures the window. A synthetic click needs a press of about 250 ms and a mouse move first. Window screenshots are 2x, so halve their coordinates. Keystrokes go through System Events once the app is frontmost. GPUI traps met in the redesign: `line_clamp` does not work; an anchored popover needs a second frame for its anchor; a global key binding takes a key before a focused text box sees it (⌘↵ did, twice); there is no scale or rotate on elements; in test modules use explicit imports and `use core::prelude::v1::test;`.

Checks: `cargo build -p metal-app`, `cargo test -p metal-app -p metal-protocol`, and in `sidecar/`: `bunx tsc --noEmit -p .` and `bun test test/`. All four were clean at 1.4.0 (zero warnings, 603 + 63 Rust tests, 901 sidecar tests). Bundle: `scripts/bundle.sh --release` writes `target/Metal.app`; the version comes from `[workspace.package]` in `Cargo.toml`.

## Decided on 2026-12-07

- **Design.** The second version of the prototype (https://claude.ai/artifact/QBzAbHTPihA32jBbjNMAW9) was approved as the first version of the UI: top toolbar, left source list, Master chat as the right sidebar, bottom status bar, light by default. The first version (dark, dense, top navigation) was rejected. **Superseded on 2026-12-08** by the redesign "Desk" (see "Decided on 2026-12-08").
- **GPUI source.** `gpui-kit 0.12.0` from crates.io, pinned exactly, is accepted. It pulls in `gpui-pre 0.3.15`, a GPUI snapshot republished by the widget library's maintainer, not by Zed.
- **MCP login** through the SDK's untyped `mcpAuthenticate` call and the **billing check order** (probe session per account, then a check on each agent's init message) are accepted.

- **Times.** Every time shown in the app is in the computer's local time (user's decision, 2026-12-07). The sidecar sends all times, including `resumesAt` and the usage `resetsAt`, through `localTime()` (local ISO time with the UTC offset); the app shows the clock part as it is. The resume time of a paused account is a countdown ("resumes in 2 h 15 min"; since the redesign on the account's notice, the run panel and Settings, no longer in a status bar), refreshed every 30 seconds) with the exact local time in a tooltip on hover (`crates/metal-app/src/resume_time.rs`, tests with `cargo test -p metal-app`).

## Decided on 2026-12-08

- **Redesign.** The user disliked the first UI (plain, poor navigation, too dense, agent activity hard to follow) and chose a free rethink, dark first. Of three directions the user's design agent produced, "Desk" (conversation-first) was built. Where the design contradicts itself, `design/redesign/spec/build.md` records the decision taken.
- **Additions the user asked for:** subtle animations, icons, resizable and collapsible panels, token, limit and cost figures with history and a report, lines added and removed with a report, git tools, an always-available search.
- **Cost** is an API-equivalent estimate. No price table is shipped: the SDK's reported cost is used unless the user adds rows to `registry/prices.toml`.
- **Git:** push, pull and pull request exist in the first version, each behind a confirmation; discard may delete untracked files after a confirmation that lists them; the run's lines total counts agents only; fetch is manual.
- **"New session"** as a header button, palette entry and Agent menu item, without a shortcut.
- **A run belongs to a session**, not to an app launch.
- **Usage history** is kept forever and mirrored to `~/.config/metal/usage.db`.
- **Fewer approval prompts** (the user's complaint after run 7 in MonoAlpha: 39 prompts, all read-only shell commands of the Planner). Changes in `sidecar/src/permissions.ts`, replacing the earlier rule that pipes and `cd` always go to the Inbox:
  - A shell command is pre-approved when every stage of every part is: parts are joined by `;`, `&&` or `||`, stages by a pipe (`splitPipelines`). `2>/dev/null`, `2>&1` and `>/dev/null` as their own word are ignored. A part that is only `cd <existing folder inside the agent's folder>` needs no rule and moves the parts after it. Still to the Inbox: loops, `$(...)`, `NAME=value`, other redirects, `xargs`, `find`.
  - New argument checks: `grep` (paths inside the folder, no pattern file), `sed` (only `sed -n 10,20p file`), `sort`, `uniq`, `cut`, `tr` (only as filters of standard input), `git … --output` refused. A path with `*` or `?` is expanded and every match must lead inside the folder.
  - Planner, Explorer, Reviewer, Developer and Tester got the same read-only list (git read commands, `ls`, `wc`, `cat`, `head`, `tail`, `grep`, `sed -n`, the filters, `echo`, `pwd`, `stat`, `file`). The user's global `planner.md` and `developer.md` in `~/.config/metal/roles` were given the same list; a bare `cat, find` there never worked (a rule needs the form `Bash(cat *)`).
  - **"Always for this role" allows the whole tool** (the user's choice: "tool use", not the exact command): the rule `Tool(**)`, for Bash every command. It lasts as long as the sidecar runs. Before, it stored the exact command and nothing at all for a compound one.
  - Agents run with `CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR=1`, so the shell returns to the agent's folder after every command and the check reads relative paths from the right place. The agent prompt lists the commands that run without waiting and tells it to use Read, Grep and Glob first (`shellGuidance` in `agent.ts`).
  - Shipped as 1.0.1. Not seen live yet. Replay of run 7's Planner transcript: 73 of 81 shell calls pre-approved.

## Decided on 2026-12-08 (non-blocking agents)

Cause: in MonoAlpha run 11 Master sat inside `spawn_agent` for minutes and could not be reached; the Leader did the same. Decided with the user from a survey of the plan file:

- **No tool call waits for another agent.** `spawn_agent` returns "Started X (id ...)". `wait_agent` is removed; old role files that list it load without it. `stop_agent`, `message_agent`, `agent_status` come with `spawn_agent`.
- **Results are messages.** `[Result from X]` wakes an idle parent; a busy parent gets it at its turn end, never mid-turn. Everything waiting (inbox, queued user messages) goes out as one message. Inbox (`AgentSession.inbox`, `receive`) is saved with the other pending input, so it survives a restart; an agent parked by a usage limit keeps it until the reset.
- **Finishing.** A non-Master agent finishes only through `report_result`. A turn that ends with no report and nothing open is nudged once, then closed with its last message ("finished without a report"). `report_result` is refused, with names, while its agents or workflow runs are open. A parent that fails or is stopped stops its open children.
- **Asks** return at once; answers and timeouts arrive as messages (`[Answer to qN from X]`, `[No answer to qN from X]`). Two agents may ask each other. On app close each open asker gets a "closed before an answer came" note.
- **Workflows.** `workflow_run` returns the run id; the report arrives as `[Workflow run wN ended]`, also for a run continued after a restart. `workflow_status` lost `wait`.
- **Master** has no file tools or Bash, effort medium, delegates everything, may start General purpose. A result longer than 1,500 characters is cut to about 1,200 plus the name of a saved artifact `results/<id>-<role>-<n>.md` (run reports `results/run-wN.md`); if the artifact cannot be written the first 20,000 characters go instead. Other parents get full results.
- **New role `general-purpose`** (Sonnet, medium, file tools, Bash and web, own worktree, may start an Explorer) for small self-contained changes and chores; Master and Leader may start it.
- **Timeline** shows only the current run's newest 1,000 messages (`MAX_TIMELINE_MESSAGES`, sidecar and app); a new session empties it (the app clears its list when `usage.updated` names a new run). Earlier rows stay in the database and in search.
- The wait-cycle card of the timeline is gone; the wire field `waitCyclesRefused` stays at 0.
- Users' user-level or project roles that still name `wait_agent` keep working; Master's and Leader's files in `~/.config/metal/roles` that override the built-in ones need the new text by hand.

Seen through a long-running copy of the driver (scratch git project, every role on Haiku through `METAL_MODEL_OVERRIDE`, an empty `METAL_CONFIG_DIR`, about 45 turns): Master with no file tools starting an Explorer to read a file; `spawn_agent` returning at once and Master idle while the child ran; Master answering the user in a second while a Leader worked; results waking Master; Leader to Developer, then Reviewer and Tester side by side in the Developer's worktree, then `report_result`; General purpose on its own branch for a README chore; a 6,170-character Explorer report cut for Master with `results/a1.10-explorer-4.md` saved and read by `artifact_get`; `ask_parent` returning at once and the answer waking the idle Explorer; `message_agent` and `stop_agent`; one nudge (an Explorer that answered in plain text, then reported); an empty message list after `session.new`. Found: General purpose ran `git switch -c` inside its worktree although its prompt says not to switch branch.

Not seen live: General purpose starting an Explorer; a refused `report_result`; an async `workflow_run` report; `ask_user` from Master; the Timeline reset and its 1,000 cap in the window; anything of this change in the app window.

## Decided on 2026-12-08 (1.1.0, chat)

The user's eight requests after run 7, plus "compact more by default". Their choices: Enter while the agent is busy queues; the typewriter uses real streaming; attachments are images only.

- **Streaming and typewriter.** The sidecar sets `includePartialMessages` and sends `agent.delta {agentId, blockId, text}` (about 30 a second, never stored). `blockId` is the API message id plus the block index; the finished `agent.event` carries the same id and replaces the stream. The app reveals text at an even pace (`motion::typewriter_step`), closes open markdown marks while typing, and shows history and Reduce motion at once.
- **Working row.** Last row of a chat while the agent works: breathing ring, `AgentInfo.now`, time since `nowSince`.
- **Compact rows** (`view/chat.rs` `build_rows`, pure and tested; `view/chat_ui.rs` state). Only an agent's own messages are full. A tool call and its result are one two-line row paired by `callId`; three or more in a row fold; system, result and other agents' messages are one line; the user's messages cut at 8 lines. A click expands; a tool row fetches `agent.toolDetail` (full input and result from the `tool_calls` table, 256 KiB cap each).
- **Queue.** A user message to an agent that cannot take it now waits in a queue held in the sidecar (`queued_messages` table, `agent.queue` event, in the snapshot), editable and removable from a tray above the composer. It is delivered when the turn ends; the `user` event is recorded at delivery, so a bubble means delivered. `now: true` (⌥↵, "Interrupt and send") and `queue.sendNow` interrupt the turn first. Reason for holding it in the sidecar: the spike showed no SDK `priority` value interrupts a running tool, and a pushed message is folded into the running turn.
- **Images.** PNG, JPEG, GIF, WebP, at most 10 per message and 5 MB each, by paperclip, drop or paste (TIFF and BMP from the clipboard are converted with `sips`). The sidecar checks magic bytes, copies into `.metal/attachments/<run>/` (own `.gitignore`), and sends base64 image blocks.
- **Background tasks.** From the SDK's `background_tasks_changed` and `task_started` with `is_backgrounded` (a slow foreground command also reports `task_started`, with the flag false). Header button with a count on every screen; popover with "Stop and tell <agent>" and "Kill without telling" (`background.stop`, `q.stopTask`). The second is not fully silent: the agent is not woken, but sees the task as killed at its next turn. Closing a session (stop, restart, quit) kills its background tasks.
- **Scrolling.** The chat follows new content only within 120 pt of the end, with an animated scroll; otherwise a "New message" pill counts replies, errors and other agents' messages.
- **Restart with current role settings** (`agent.restart`): closes the one session and resumes it by session id through the app-restart path, with the role, model, tools and effort re-read and the system prompt preset given `snapshot: false` (without it a resumed session keeps its recorded prompt). `AgentInfo.roleStale` drives a "role changed" tag; the Roles screen offers "Restart them" after a save. An agent with agents still open is told their results will arrive as messages. Under a model override a model-only role change does not show as stale.
- **Seen live** (Haiku, scratch project, about 28 turns): all of the above in the Master chat; compact rows and the working row for one Explorer in the Agent tab.
- **Not seen:** streaming text in the Agent tab; a dropped file; an image file copied in Finder and pasted; the Roles screen notice after a save; the look of an error-result row.
- **Known defects:** a restart leaves an empty "Turn N · 0 tokens" row; "Kill without telling" adds a "background task stopped by you" system row to the chat (not sent to the agent); Master shows "Interrupted · Metal quit" after a relaunch even if it was idle at quit; single newlines in an agent's reply collapse because replies are rendered as markdown; the built-in Master role has no file tools or Bash since 2026-12-08 (later), so it has no shell use or background tasks.
- Spikes: `sidecar/spikes/e1-partial.ts` to `e5-priority.ts`.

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

- Questions, done on 2026-12-07. Metal tools `ask_user`, `ask_parent`, `ask_agent`, `reply`; routing in `sidecar/src/router.ts` (10 minute timeout, 5 questions per pair of agents; the wait-cycle refusal was removed on 2026-12-08, since nothing waits any more).
- Since 2026-12-08 `ask_*` return at once and the answer, or a "No answer" note, reaches the asker as a message (see "Decided on 2026-12-08 (non-blocking agents)"). `wait_agent` is gone; `stop_agent`, `message_agent` and `agent_status` come with `spawn_agent`.
- A question to an agent whose role has no `reply` tool is refused.
- Protocol: `Question`, events `question.asked` and `question.answered`, request `question.answer`, `questions` in the snapshot.
- App: questions share the Inbox with approvals, with an answer field on the card and in the asking agent's detail; the badge and "need you" count both.
- Verified: agent-to-agent through the driver, agent-to-user through the app window. Explorer has `ask_parent` and `ask_user`; Master has `ask_agent`, `reply` and, by the user's decision on 2026-12-07, `ask_user`, so it can raise a question in the Inbox as well as talk in the chat. Master's `ask_user` was added after the last run and has not been exercised.
- Not exercised live: timeout, the budget, cycle refusal (unit tests only), and `drive.ts --answer`.
- Guardrails, done on 2026-12-07. Pure logic in `sidecar/src/guard.ts` (17 unit tests), wiring in `orchestrator.ts`.
  - Limits: `max_depth` 4, `max_concurrent` 3 (per account, `[limits.max_concurrent_by_account]` overrides), `fan_out_approval` 4, `pause_at_percent` 85. Read from `[limits]` in `~/.config/metal/settings.toml`, overridden key by key by `.metal/project.toml`. An unknown key is an error.
  - Queue: a spawn over the cap is created at once with status `queued` and starts first in, first out when a slot frees. A slot is held by an open agent that is starting, running or waiting for approval; a spawner waiting for its child holds none, so a deep tree cannot deadlock. The cap holds for wakes too (changed on 2026-12-09, after 15 agents ran against a cap of 8): an idle agent that gets input starts a turn only through `AgentSession.tryWake` / `Orchestrator.mayWake`; when no slot is free it stays idle ("has input, waits for a slot") with a wake entry in the queue, ahead of new starts, and `refresh` wakes it. A spawner counts while its turn runs, so a child starts when the spawner's turn ends. A user message to an idle non-Master agent is gated the same way. Master is counted but never gated: its wakes and the user's messages to it always go through. Paused agents, usage-limit parking and an account pause (which holds back starts, not wakes) are unchanged.
  - Fan-out: a spawn that would give the spawner `fan_out_approval` or more open children raises an ordinary approval (tool `spawn_agent`). "Always for role" lifts the check for that role for the rest of the run. The check runs inside the `spawn_agent` handler, so no `PreToolUse` hook was needed.
  - Pause: an account pauses when a usage window reaches `pause_at_percent` or a `rate_limit_event` is `rejected`. New spawns queue, running agents continue. An agent whose turn fails under a `rejected` pause stays open as idle and gets a "continue" message on resume. Resume is automatic at the reset time or manual through `account.resume` (the Resume button in the status bar), which holds off the threshold until that reset.
  - Protocol: status `queued`; `paused`, `pauseReason`, `resumesAt`, `active`, `queued` on the account; `limits` in the snapshot; request `account.resume`.
  - Found on the way: the CLI ran several `spawn_agent` calls of one message one after another, so agents never ran side by side. `spawn_agent` is marked `readOnlyHint`, which makes the calls run at the same time.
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
  - Note History: built in the eighth session, see "Note History" below.
  - The items not exercised live were run in the eighth session, see "Live runs of the M4 gaps" below.
  - Light appearance of the Memory screen was not looked at. The Edit button does not take keyboard focus.
  - The user cannot add or move tasks. Done tasks from all runs accumulate on the board.

- Fixes after the first slice, done on 2026-12-07 and seen in the window (dark, same scratch project):
  - Permission matcher (`sidecar/src/permissions.ts`). Shell operators are found by a scanner that knows quotes, so a quoted `<noreply@…>` in a commit message no longer counts as redirection; substitution inside double quotes and everything outside quotes still fail the match. `git -C <path> …` counts as `git …` only when the path is the agent's own folder or inside it. `cat`, `head`, `tail`, `od`, `wc` and `ls` are pre-approved only when every path argument resolves inside the agent's folder (no `~`, `, wildcards, or symlinks that lead out); this also tightened the old `ls *` and `wc *` rules. Other pre-approved Bash rules have no path check.
  - Tester, Reviewer and Developer: read-only rules added (`cat`, `head`, `tail`, `od`, `git rev-list`, `git worktree list`) and prompt lines (work in the folder you were started in, no `-C`, no `cd`; Developer commits with one `-m` and no co-author line). A Master, Leader, Developer, Tester run then needed 0 approvals (9 before).
  - Save conflict. `memory.write` carries `baseUpdatedAt` and answers `{ conflict }`; on a conflict nothing is written. `updatedAt` is the file's mtime in milliseconds and every sidecar write moves it. The app shows a notice above the editor when the note changes underneath, and on Save a panel with "Their version", "Your version" and "Overwrite with mine", "Keep theirs", "Back to editing". A change made by hand is named "Someone outside Metal".
  - Unsaved text: Cancel, another note or another Memory tab ask "Discard your changes to <path>?"; another sidebar screen keeps the editor.
  - Outside changes. The sidecar watches `.metal/memory` (300 ms debounce) and rechecks worktrees every 5 seconds while any exist; the app sends `worktrees.refresh` when the Worktrees tab opens. Neither removes a worktree. Seen: a note edited and a note created by hand within 2 seconds; an uncommitted file and an extra commit in a worktree within 10 seconds.
  - Not looked at: long text scrolling inside the conflict blocks; the conflict with an agent as the other writer (unit test only); these screens at the 1000 width and in light appearance.

- Artifacts, done on 2026-12-07 (seventh session). Fixtures first, one Sonnet agent per side, a Haiku agent on the window.
  - Files in `.metal/artifacts/<name>` (plain files, meant for git). Names: up to 120 characters, parts of letters, digits, `.`, `-`, `_` joined by `/`, no part starting with a dot; a symlink that leads out is refused. Code: `sidecar/src/artifacts.ts`; tables `artifacts` and `artifact_access` in `state.db`.
  - Tools for all nine roles: `artifact_put { name, content, kind? }` (whole file, overwrite allowed, 1 000 000 bytes at most), `artifact_get { name, offset?, limit? }` (20 000 characters per call, with the next offset in the result), `artifact_list`. Kinds `plan`, `report`, `diff`, `other`; without a kind `.diff` and `.patch` are diffs and an overwrite keeps the stored kind. A put logs a timeline message of kind `artifact`.
  - Protocol: `Artifact` (`name`, `kind`, `size`, `createdAt`, `updatedAt`, `writers`, `readers`), `artifacts` in the snapshot, event `artifacts.updated` (whole list), request `artifact.read` answering `{ body, truncated }` (200 000 characters at most). The user's read is recorded as "You", unlike notes.
  - The folder is watched (300 ms debounce). A file put there by hand is listed with no writers ("Added outside Metal"); one whose name breaks the rules is not listed. When a file is gone its index row and access history are deleted.
  - An agent whose role has `artifact_list` gets "<n> artifacts exist; artifact_list shows them." in its first message. Start notes are no longer shown in the user's own message in the Master chat; they still show in a child's first message.
  - App: tab Artifacts between Tasks and Worktrees, in the list-and-detail layout of the notes (a change from the five-column table of the design, which does not fit). Read-only. `.md` renders as markdown, anything else as monospace text. The body is fetched again only when the selection or `updatedAt` changes. Timeline counts `artifact` under the Memory filter.
  - Seen in the window (dark, scratch git project, cheapest model): five tabs with counts; two hand-made files; a long name truncated; markdown and plain bodies; "Read by You" after opening; an appended line showing within about 3 seconds; a new `.diff` with its tag; the selected file deleted and the pane emptied; a Master run that put and got `plan-test.md` with no approval, then "Made by Master", "Read by You, Master" and two `artifact` rows in the Timeline.
  - Fixed after that run and seen in the window: the title bar of every screen grows and wraps instead of being a fixed 34 px, so at 1000 wide the Memory tabs drop to a second line and none is clipped (one line at 1360; Agents, Timeline and Settings looked at in both widths); the detail of a hand-made file says "Added outside Metal"; the user's first message no longer shows the start notes.
  - Gaps: the Memory filter with `artifact` rows was not looked at (the Timeline shows the current run only, and the second look was a new run); light appearance not looked at; at 1000 wide the wrapped tab row starts indented under the title, and the Agents empty state "Select an agent to see what it is doing." is cut off at the column edge; in rendered markdown the language label of a code block sits far right with a gap above the code; the list is newest first, so a changed artifact jumps to the top; paging of `artifact_get`, the size limit and an agent reading another agent's artifact were not exercised live (unit tests only); no way to delete an artifact from the app.

- Note History, done on 2026-12-07 (eighth session). Fixtures first, one Sonnet agent per side, a Haiku agent on the window.
  - Table `note_versions` in `state.db` (project-wide, kept across runs): one row with the whole body per change, at most 50 per note, oldest dropped. A body equal to the latest stored one is never stored again. Versions stay when the file is deleted, so a note made again at the same path continues its history.
  - Authors: the agent for `memory_write`, "You" for the user's save, "Someone outside Metal" (timed by the file's mtime) for a change found by the watcher or at project open; the last also gives a note without versions its first one. The sidecar stores its own version right after writing, so the watcher's rescan adds nothing. An outside edit that an agent or the user overwrites before the watcher saw it is not back-filled.
  - Protocol: request `memory.history { scope, role, path }` answering `{ versions: [{ time, agentId, name, size, body }] }`, newest first. Not recorded as a read. `agentId` is null for versions from earlier runs.
  - App (`view/memory.rs`): "History" next to Edit (hidden while the editor is open). The view has the path, "Back to note", a scrolling list of versions (author, time, size, "Current" on the newest when its body is the note's body), then the picked version's body in monospace. "Restore in editor" on any other version opens the editor with that text; nothing is written until Save, so conflict and discard work as before. The list is fetched again when the note's `updatedAt` changes and keeps the selection.
  - Seen in the window (dark, scratch git project, cheapest model, 1360 and 1000 wide): the first version of a hand-made note; "You" after Edit and Save; an outside append showing within 4 seconds; Restore and Save making a fourth version; Restore then Cancel asking to discard; history on a role note; a note written by Master with "Master" as the author and no approval.
  - Gaps: light appearance not looked at; choosing another note while History is open not tried (the lists had one note each); no diff between versions; the cap of 50 and a deleted-then-recreated note are covered by unit tests only.

- Live runs of the M4 gaps, 2026-12-07 (eighth session, every role on the cheapest model, scratch projects):
  - Through the driver: a role note reached an Explorer in its first message with no read call (the Haiku Explorer still said it had "not been told", so the mechanism works and the model's trust in the note is weak); Leader, Developer, Tester and Reviewer with the Tester and Reviewer running in the Developer's worktree folder (the `in_worktree_of` argument itself is cut from the stored spawn text, the folder is the evidence) and the Leader reporting branch and commits ahead; Reviewer's first run (verdict "approve"); Planner's first run, storing `plans/verbose.md`, which Master read with `artifact_get`; a project without git (warning logged, Developer in the project folder, no worktree); at open a recorded clean worktree removed and one with a commit ahead kept. A worktree made by hand with no row in `state.db` is left alone, on purpose.
  - In the window: a conflicting merge shows "merging <branch> into main has conflicts. The merge was aborted and the project folder is unchanged." under the row, with the project clean and worktree and branch kept; the Timeline's Memory filter shows only `artifact` and `memory` rows; picking another note closes History.
  - Found: Python left an untracked `__pycache__/` in the worktree, which makes it "Uncommitted changes" and disables Merge in a project without a `.gitignore` (Developer and Tester prompts now tell them to leave `git status` clean; not run again). Approvals in these runs: 6 in the build run (`python3 -c …`, `grep`, a compound `git diff; git log; git status`), 1 each for a compound git command and a `stat`. At 1000 wide the Memory tabs wrap to a line that starts at the left edge (fine); the code block's language label still sits far right above the code.
  - Still not exercised: the artifact size limit and paging of `artifact_get`; the conflict panel with an agent as the other writer; light appearance of every screen built since M3.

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

## M5 progress

- First slice, done on 2026-12-07 (eighth session). Fixtures first, one Sonnet agent per side, Haiku agents on the driver and the window.
- Files. `.metal/workflows/<name>.yaml` (source `project`) overrides `~/.config/metal/workflows/<name>.yaml` (`global`) by name. Keys: `description`, `steps[]` with `id`, `title`, `role`, `prompt`, `needs`, `gate: approval`, `in_worktree_of`. Unknown keys, cycles, unknown needs or roles, more than 50 steps are errors; an invalid file is listed with its error. Read at project open and on `workflows.refresh`; the project folder is watched. Parsed with Bun's built-in YAML. Code: `sidecar/src/workflow.ts` (pure: validation, `decide`, message texts), `workflow-runs.ts` (runs, gates, stop, persistence).
- Runs. A run copies the steps at start. A step starts when all its needs are done; independent steps run in parallel. Step states `pending`, `running`, `gate`, `done`, `failed`, `skipped`, `stopped`; run states `running`, `done`, `failed`, `stopped`. A step is skipped as soon as one of its needs failed, was skipped or stopped; other branches go on.
  - Step agents are children of the run's parent: the agent that called `workflow_run`, or the open Master for a start by the user (without one `workflow.start` fails with "Start a Master first: a workflow's agents run under it."; a Master exists only after the first message to it). They go through the depth cap, pause, queue, MCP holds and worktrees, but not through the parent's spawn rights or the fan-out approval; they do count as the parent's open children for its own later spawns.
  - A step's first message is its prompt, the run's input, and the results of the agent steps it needs, looking through gates (8000 characters each). The protocol copy of a result is cut to 2000.
  - A gate waits for `workflow.gate { runId, stepId, approve, note }` and holds no slot. `workflow.stop` stops running agents and marks the rest stopped. A run stops when its parent agent closes. A run found `running` at project open becomes `stopped` with "Interrupted: Metal was closed".
  - Tables for runs in `state.db`; run ids `w<n>` count per project. Events `workflows.updated` (whole library) and `workflow.updated` (one whole run, with `changes`, its log of at most 100 lines). Snapshot: `workflows`, `workflowRuns` (20 newest); agents carry `workflowRun` and `workflowStep`.
- Tools for Master and Leader: `workflow_list`, `workflow_run { name, input? }` (returns the run id at once; the report reaches the caller as a message when the run ends), `workflow_status { run_id }`. Their first message says how many workflows exist.
- Driver: `drive.ts --workflow <name>` starts a run as the user with the message as the input (it first sends Master a throwaway message so one exists); `--gate approve|reject` answers gates at once, also for runs an agent started.
- App: `view/workflows.rs`, sidebar item "Workflows" after Memory with a badge for waiting gates. List groups Running, Recent, Library; a library entry shows its steps, an input field and Run; a run shows a status tag, Stop run, step cards that wrap (accent border running, dashed for a waiting gate and for not started), the picked step's detail (role, needs, "Runs in", prompt, agents, note, result), Approve and Reject with a note on a waiting gate, and "Changes to this run" newest first. Gates are also Inbox cards with "Open run" and count in the Inbox badge and "need you". An agent's detail has "Workflow: <name> · run <n> · step <title>". The Agents empty-state text now wraps.
- Seen through the driver (cheapest model, scratch git projects): approved gate with all four steps done, Developer on its branch, Tester in that worktree, the Developer's message holding the input and the Explorer's result; rejected gate (later steps skipped, no Developer, run failed "Approve plan was rejected"); Master running the workflow by tool with no approval for `workflow_run`; `bad` refused with `steps[1].needs: no step named "nope"` and a non-YAML file listed as invalid; a run cut off by killing the driver marked stopped at the next open.
- Seen in the window (dark, 1360 and 1000 wide): the empty state; the library appearing after the files were made; the error for an invalid file; "Start a Master first"; a run from Run to Done with the gate approved from its detail with a note; badges, "1 need you" and the Inbox card with "Open run" landing on the gate; the Explorer's "Workflow:" line; a rejected run; Stop run during Explore and at a gate. During these runs the personal account reached 85% of its session window and the status bar showed the pause with Resume.
- Gaps:
  - Not seen: whether the Tester's message held the Developer's result (the driver cuts lines; unit test only). For the rest see the fixes below.
  - The driver logs a gate answer as "gate approve reject: sent".
- Fixes after the first slice, done on 2026-12-07 (user's request):
  - No Master needed. `workflow.start` with no Master open creates one that is idle ("waiting for a message", no model session, no turn spent) and runs the workflow under it; the first input to it (the user's message or a step agent's question) opens its session. An unknown or invalid workflow name creates none. `drive.ts --workflow` no longer sends a throwaway message.
  - Generated files. Every agent gets `PYTHONDONTWRITEBYTECODE=1`. Untracked files that are only caches (`__pycache__`, `.pytest_cache`, `.mypy_cache`, `.ruff_cache` folders, `*.pyc`, `.DS_Store`; `isJunkPath` in `worktree.ts`) do not make a worktree dirty, so they do not block Merge, and such a worktree is removed with force only when nothing but those files is left. Developer and Tester are told to leave caches alone and not to `rm` them.
  - `python3 *` and `python *` are pre-approved for Developer and Tester (my choice, told to the user; like `pytest`). Compound commands still go to the Inbox; `rm` is not pre-approved; Reviewer has no new rule.
  - App: errors under Run, Stop run and the gate buttons clear when another entry or step is picked, the field is edited, the screen is left or the run changes. Below about 1088 wide the Workflows list scrolls in a box of at most a third of the pane. `METAL_APPEARANCE=light|dark` at start forces the appearance for that process (for window checks).
  - Seen in the window in light appearance: every screen (Agents, Inbox, Timeline, the five Memory tabs with History and Edit, Workflows, Registry, Settings) with no defect found; Run with no Master starting the run with an idle Master and an empty Master chat.
  - Seen in the window after that (scratch project with `pause_at_percent = 95`, usage reading 88%): the idle Master answering a first "hello" as the same Master; a whole Explore, Build, Test run with no approval besides the gate; `__pycache__` and `.DS_Store` put into the worktree leaving the row clean, then Merge making the merge commit and removing worktree and branch; the Inbox gate card and the run view at 1000 wide with nothing clipped; two Explorers of a parallel workflow running together and the step after them; a step whose agent was stopped while it waited for an approval ("Explorer #2 was stopped (stopped by the user)"), its dependant skipped ("Waits failed"), the run Failed and under Recent, the pending approval and badges cleared.
  - Small leftovers, fixed on 2026-12-07 (user's request):
    - Approval status `cancelled`: a pending approval (tool or fan-out) whose agent stops, fails or closes before the user answers is resolved as cancelled, not denied (`cancelApprovals` in `orchestrator.ts`). The Inbox says "Cancelled for <agent>: <summary>" and "The agent was stopped before you answered." A stopped agent's question to the user was already expired correctly.
    - Usage at open: the project's default account is checked in the background at `project.open` with the existing local `/usage` probe (no model turn; cached 10 minutes, so the first agent does not probe again), and the pause threshold applies to what it finds. The status bar says "Checking account…" until then.
    - A running step's card on the Workflows screen follows its agents: "Needs you", "Held", "Queued" (muted border) or "Running" (`running_state` in `view/workflows.rs`). Built after the window showed a queued step as "Running"; not looked at again in the window.
    - Seen in the window (scratch project, `max_concurrent = 1`, `METAL_CONFIG_DIR` pointing at a scratch folder, usage 91 to 92%): "personal 91%" in the status bar two seconds after open with no agent; a global workflow listed as "Global · 1 step"; a Planner step held for an MCP server with its Inbox card, cleared by Stop run; one Explorer holding the only slot at an approval while the other stayed "queued, waits for a slot: personal 1 of 1 running", both stopped by Stop run; "Cancelled for Explorer #1: Bash: sleep 300"; Master running a workflow by tool, answering the step agent's `ask_parent` with `reply`, waiting again with `workflow_status` and reporting the result.
  - Still not seen: a stale error clearing on the Workflows screen (could not be produced by hand; unit tests); the Agents empty state at 1000 wide; the new step state words in the window.
- Second slice, part 1, done on 2026-12-07 (ninth session): `for_each`.
  - File: `for_each: <step id>` on an agent step; the named step is added to `needs`. Errors: on a gate; naming no step, itself, a gate or another `for_each` step; together with `in_worktree_of`; another step's `in_worktree_of` naming a `for_each` step. So "build per item, then test in that item's worktree" is not possible yet (it wants sub-workflows).
  - Items: tool `report_items { items }`, in no role's list; the engine gives it to the agent of a step that another step repeats over (`reportsItems` on the agent spec) and adds "## Items to report" to its first message. At most 20 items of at most 500 characters, no duplicates; an empty list is allowed. A source step that finishes without the call fails with "Finished without calling report_items".
  - Running: one agent per item, started together under the run's parent; the queue and the concurrency cap throttle them. Each gets "## Item i of n". Zero items: done at once with note "No items". The step is done when all items are, else failed with "K of N items failed" (or "did not finish" when one was stopped); the other items still finish. Its result is the done items' results under "### Item i: text". Item results are stored under `<step id>#<index>`.
  - Protocol: `forEach` on the step, `items` on the run step (`WorkflowItem`: `index`, `text`, `status`, `agentId`, `result`, `note`), `workflowItem` on the agent. All optional when parsing.
  - App: "For each item from <title>" in the library and on the card, "K of N items done", an Items section in the step's detail, "· item i of n" on the agent's Workflow line.
  - Seen through the driver (three Explorers, cheapest model): 3 items reported, the three item agents running side by side, Sum getting the per-item results and reporting 6; a zero-item run. Seen in the window (dark, 1360 and 1000 wide): all of the above. Not seen: a failed or stopped item, and a source step that does not report (unit tests only).
- Second slice, part 2, done on 2026-12-07 (ninth session): workflows written by agents.
  - Tools for Master and Leader: `workflow_read { name }` (the file's text), `workflow_create { name, yaml }` (project file; refused when one exists; may override a global one), `workflow_update { name, yaml }` (project files only). The yaml is validated first; nothing is written when it is invalid. The tool descriptions carry the file format. No approval for the calls. A write logs a timeline message (kind `artifact`, target "Workflows").
  - Review: a file an agent wrote is in review until the user accepts it. Table `workflow_reviews` keeps the hash of the written text, the agent, the time, `isNew` and the text from before (the oldest one across several writes). `Workflow.review` is `{ by, agentId, time, isNew }` while the file still has that hash; a hand edit or removal drops the row, because the user's edit makes it theirs.
  - `workflow.review { name, approve }`: approve drops the row; reject deletes a new file or puts back the text from before. Run by the user counts as approval. `workflow_run` by an agent on a workflow in review raises an Inbox approval ("Run workflow <name>", "<by> wrote this workflow and you have not approved it yet."); Allow approves it for every agent waiting on it; Deny returns "The user did not approve workflow <name>." Rejected or rewritten meanwhile: the waiting call returns an error.
  - App: "Needs review" tag (such workflows first in Library), a notice ("Written by <by> at HH:MM. Not run yet." or "Changed by …"), Approve, Reject with a caption of what it does, "Approve and run"; the Workflows badge counts workflows in review with the waiting gates. A done step with zero items no longer shows "No agent yet" or an empty Result box.
  - Seen through the driver: Master writing a `for_each` workflow, the list showing it in review, the approval allowed, the run done and the review cleared; then `workflow_read`, `workflow_update` to three steps, the approval denied and no run started. One extra approval came up: an Explorer ran a compound `find …; ls` command.
  - Seen in the window (dark, 1360 and 1000 wide): the badge and tag for a changed workflow, "Changed by Master at 11:21.", Reject putting the two-step file back; a workflow written from the Master chat shown as "Written by Master at 11:25. Not run yet." with "Deletes the file"; "Approve and run" clearing the review and the run ending Done with "2 of 2 items done"; the Timeline row "Master created workflow count-lines".
  - Fixed from that look and seen again in dark and light: the kit's filled warning tag had yellow text on a yellow fill in dark, so all four warning tags on the Workflows screen are now outlined, and the Library row's tag is as wide as its text. In light the amber is pale on white, like the app's other warning text.
  - Not seen: Approve alone (without a run) in the window; the Inbox card for an agent's `workflow_run` in the window (driver only); a reject or rewrite while an agent waits, and a hand edit dropping the review (unit tests only); the Leader using the tools.
- Also in the ninth session: removed the empty stray file `crates/metal-app/src/view/orkflows.rs`.
- Second slice, part 3, done on 2026-12-07 (ninth session): editing steps that have not started.
  - Request `workflow.edit { runId, edit }`, from the user only, result `{ stepId }`. Edits: `add` (a null id becomes a slug of the title), `update` (a pending step; the id and kind stay), `gate_before` (a gate "Approve before <title>" that takes over the step's needs), `remove` (steps that needed it inherit its needs; refused when another step repeats over it or works in its worktree).
  - The run must be running and the step pending. The new step list passes the same checks as a file (`checkSteps` in `workflow.ts`, now also used by `parseWorkflow`), and `forEach` may only name a step that is pending or has reported items. An invalid edit changes nothing. After an edit: a change line ("You added step …"), save, decide again (a new step with its needs done starts at once).
  - App: "Add step" next to "Stop run"; "Edit step", "Add approval gate before" and "Remove" on a pending step; a form in the detail pane (kind, title, role from the snapshot's roles, prompt, Needs toggles, "For each item from", "Works in the worktree of"). An error keeps the form open; picking another step or run closes it; it closes when the edited step starts.
  - Seen in the window (dark, gate-first workflow on a scratch project): the buttons only on pending steps; an edited prompt reaching the agent ("edited", and Sum answering "EDITED"); an added step running after its need ("extra"); a gate added before Sum and removed again with Sum's needs restored; a cycle refused with "Steps need each other in a circle: Look -> Extra -> Look" and the form kept; the form at 1000 wide; no edit buttons on the finished run.
  - Fixed after that look, not seen again: no prompt box in the detail of a step with an empty prompt; a lower Prompt field so Save and Cancel are less often below the fold.
  - Open: the window agent reported that after scrolling the form, small wheel steps did not scroll back up to the step cards (only a large one did); this came from synthetic scroll events and was not confirmed by hand. Naming a skipped step in "For each item from" is refused with the wrong reason ("has already started without being asked for items"). Not seen: an added step starting at once because its needs were already done, and `forEach` or a worktree set through the form (unit tests only).
- Second slice, part 4, done on 2026-12-07 (ninth session): pause and resume.
  - Agent: status `paused`, requests `agent.pause` and `agent.resume`. A running agent's turn is interrupted (pending approvals are cancelled) and it holds no slot; a queued or held one stays unopened. Resume goes through the queue like a start, then sends "You were paused by the user. Continue where you stopped." (plus a hint that agents it started are still open and their results will arrive as messages). A message from the user resumes it with that message; results and answers from other agents are kept in the orchestrator and delivered on resume. Children are not touched. `agent.interrupt` is unchanged.
  - Workflow: `workflow.pause` and `workflow.resume { runId, stepId }`, `stepId: null` for the run; `paused` on the run and on each step. A paused pending step does not start when its needs are done; a paused running step has all its agents paused (every item agent of a `for_each` step). A paused run starts no step and opens no gate, and its running agents are paused; a waiting gate can still be answered. Resume of a run leaves steps that are paused themselves. Stop works on a paused run. Change lines "You paused the run" and so on.
  - App: "paused" in the tree, Pause or Resume next to Interrupt and Stop in the agent's detail, "· N paused" in the Agents toolbar; "Pause run" / "Resume run", a "Paused" tag by the run's status, "Pause step" / "Resume step", the card word "Paused".
  - Seen in the window against the real SDK (dark, scratch project, a step that waits 60 seconds): a run paused within a second with 0 running, nothing moving for 20 seconds, resumed and Done; a pending step held past its needs for 15 seconds and started by "Resume step"; an agent paused and resumed from its detail; a message to a paused agent resuming it while the paused run still held the next step; Stop on a paused run.
  - Fixed after that look, not seen again: the agent's log showed the SDK's text for the stopped tool call as an `error` line after "paused by you"; it is now a plain line "stopped by the pause".
  - Open: while a run is paused, a step's detail still offers "Pause step" (it sets the step's own flag, which then survives the run's resume); the wording could say so. Not seen: pause of a queued or held agent, a resume that queues under a full cap, a kept child result delivered on resume, pause of a `for_each` step's item agents (unit tests only).
  - Learned on the way: the agent tool refuses a standalone `sleep 60`, so slow test steps use `python3 -c "import time; time.sleep(60)"`. A step whose agent ends its turn saying it could not do the task is still Done: a step's outcome is the agent's turn ending, not what it says.
- Second slice, part 5, done on 2026-12-07 (ninth session): sub-workflows.
  - File: a step with `workflow: <name>` in place of `role` (kind `workflow`) runs that workflow as a child run; `prompt` is optional. It may have `needs` and `for_each`, not `in_worktree_of`; it cannot be a `for_each` source. After the library is loaded a second pass marks a workflow invalid when it names a missing or invalid one, or would run itself ("loop-a would run itself (loop-a > loop-b > loop-a)"). At most 3 levels of child runs.
  - Running: the child is a normal run with `parentRunId`, `parentStepId`, `parentItem`, the same parent agent. Its input is the parent's input, the step's prompt, the item, and the results of the steps the step needs. A `for_each` workflow step starts one child run per item (items carry `runId`); this gives a chain of steps per item, with `in_worktree_of` inside the child. The step's result is the child's leaf results (steps no other step needs; this does not look through gates). A failed child fails the step ("Run w5 failed: …"); a child in review, missing or invalid fails the step without starting. Stop and pause go down to children; a child can be stopped or paused alone. `workflow.edit` takes `workflow` on a step. The snapshot holds the 20 newest top-level runs with all their children, parents first.
  - App: child runs indented under their parent's row; "Runs workflow <name>" on the card with the child's progress; "Runs" with "Open run" in the step's detail; "Part of <parent> · run n · step <Title>" with "Open parent run" in a child; "Workflow" as a third kind in the step form.
  - Seen through the driver (scratch project: `count-all` running `count-one` per file): 2 items, two child runs side by side, each with Count then Parity, Sum getting the children's results and reporting 5, the driver ending with the top run; `loop-a` and `loop-b` listed as invalid and a start of `loop-a` refused with no agent.
  - Seen in the window (dark, scratch project): `loop-a` and `loop-b` as "Invalid file" with the reason; children indented under the parent in Recent and Running; the step's card and detail with Runs, "Open run", and Items showing "Run 2" / "Run 3"; "Part of count-all · run 1 · step Count each file · item 1" and "Open parent run"; a gate inside a child in the Inbox and the badges; the form with kind Workflow (count-all, count-one, inner offered; not the run's own workflow or the invalid ones), a workflow step added and removed; Pause of the parent pausing the child's agent; Stop of the paused parent stopping the child and its agent.
  - Fixed after that look, not seen again: a workflow step whose child runs are paused reads "Paused"; a paused run shows only the "Paused" tag; Add step, Pause run and Stop run sit in one group; the form's prompt label for a workflow step is "Extra input for the workflow (optional)"; the item index has a fixed width.
  - Not seen: Resume of a paused parent with a child (the click hit Stop; unit tests only); children under a run while it is still running with `for_each`; a failed child. Not exercised at all: a child created while its parent step is paused; the nesting limit live.
- M5 is done. What the survey listed and is still missing: Mac notifications (with the Timeline and Settings leftovers in "Known gaps") shown under their parent run (they would also allow a chain of steps per item).

## M6 progress

- Part 1, done on 2026-12-07 (tenth session): restart and resume of agents.
  - Status `interrupted`: an agent that was open when the sidecar ended (shutdown or crash) has no live session and can be resumed or stopped. `AgentInfo` has `run` and `createdAt`.
  - Ids carry the run number: `a7.1`, `ap7.1`, `q7.1`, `h7.1`. Rows stored before the change are presented as `a<run>.<n>` through one mapping in `store.ts` (`presentAgentId`); old rows are not rewritten. Messages loaded at start are renumbered 0, 1, 2… and new ones continue after them.
  - At `openProject` the sidecar loads the agents of the 20 most recent runs that have any and the 500 most recent messages. Events of an earlier agent are read from the store by `agent.events`; the app asks for them the first time an agent's detail opens. Open approvals and questions are not restored (they are cancelled at shutdown), nor are "always for role" rules, the account pause override and the question budgets.
  - Resume: `agent.resume`, `agent.send` or `master.send` on an interrupted agent reopens it with the SDK option `resume` and its stored session id, through the MCP hold, the cap and the queue, together with its interrupted descendants. An agent that never opened a session starts fresh with its task; a Master that never opened one goes back to idle. A child result that arrives while the parent is still interrupted is stored and delivered on the parent's resume. The first message says the app was restarted, that a running command was cut off and should be run again if its result is needed, and adds the hint about open agents when children are open. `master.send` starts a new Master only when the newest one is closed.
  - A stored agent whose role or account is gone is listed as `error` with the reason. An interrupted agent keeps its worktree in use (merge and remove are refused until it is stopped) and its tasks keep their owner.
  - App: group "Interrupted" above the closed groups, expanded; "Interrupted when the app closed." with Resume and Stop in the detail; the note above the Master chat input; "· N interrupted" in the toolbar; the creation time after the name of top-level rows in the groups.
  - Driver: `--resume <agentId>`, and a listing of the interrupted agents at start.
  - Verified live through the driver (cheapest model): an Explorer cut off in the middle of a command and its Master both came back interrupted, `--resume` of the Master resumed both with their ids and sessions, the result reached Master. Seen in the window (dark): the group, the detail, the chat note, Resume from the window, a quit with an approval pending (both agents interrupted after reopening, Inbox empty), Stop on an interrupted Master (it and its interrupted child went to Stopped), no processes left after Cmd-Q.
  - Not exercised live: the reworded first message (changed after the driver run; unit tests only), a resume that queues under a full cap or is held for an MCP server, a kept child result delivered to a parent resumed later, resume by sending a message, a crash (kill -9) in place of a clean quit, an agent with a worktree, rows stored before the id change, light appearance.

- Part 2, done on 2026-12-07 (tenth session): continuing an interrupted workflow run.
  - Run status `interrupted`: a run that was running when the sidecar ended keeps its steps, items and `paused` flags as stored, with `endedAt` null. Runs stopped by the old code ("Interrupted: Metal was closed") stay stopped.
  - `workflow.resume { runId, stepId: null }` rebuilds the live run from the store (results, and the items an agent reported, now stored in a `reported` column) and goes on: finished steps are kept, a running step re-attaches to its interrupted agent and resumes it, a running step whose agent is closed or unknown starts again with a new agent, a waiting gate stays waiting, child runs are resumed with their parent, a paused step keeps its agents interrupted until "Resume step". On a child run it resumes the top-most interrupted ancestor. Refused when the agent that started the run has ended.
  - Runs and agents resume together: resuming an agent resumes the interrupted runs it or its descendants started; resuming a step agent resumes its run. The parent agent of a top-level run is told to call `workflow_status` with wait.
  - `workflow.stop` on an interrupted run ends it as stopped with its interrupted agents and child runs; stopping the agent that started it does the same. `workflow.pause`, `workflow.gate`, `workflow.edit` and a step resume are refused until the run is resumed. A wait on an interrupted run returns at once with a report saying so.
  - App: the run is listed under Running with the tag "Interrupted"; its detail has "Interrupted when the app closed.", "Resume run" and "Stop run" and no other buttons; its gate makes no Inbox card; a step whose agents are all interrupted reads "Interrupted".
  - Driver: `--resume-run <runId>`, and interrupted runs in the start-up listing.
  - Verified live through the driver (cheapest model, four steps with a gate, ended in the middle of step two's command): run and step agent interrupted in the store, `--resume-run` resumed the agent under its id, it ran the command again, the gate was approved, the run ended done. Seen in the window (dark): the tag, the detail and its two buttons, an empty Inbox, "Resume run", the approval of the resumed agent's command in the Inbox, the gate approved from the window, the run done (the last two confirmed from the store, the agent's final report did not arrive), no processes left.
  - Not exercised live: a `for_each` step, a sub-workflow, a paused step, the step started again after its agent was lost, Stop of an interrupted run, the refusals, resume of a run through its Master, the "Interrupted" step label (built after the window check). Unit tests cover them except the label in the window.
  - Driving the window: the content of this window maps at about 1.61 screenshot pixels per point on this display, not 2; measure it from the window size before clicking.

- Part 3, done on 2026-12-07 (tenth session): role catalogue and editor.
  - Loader: a role file that cannot be loaded is skipped and listed (`roleErrors`); the lower layer's role of that name stays in effect; the project opens as long as a valid `master` is left.
  - Protocol: `RoleSummary` carries tools, allowedTools, metalTools, mcpServers, settingSources, isolation, promptMode, path and layers; snapshot `roleOptions` (models, tools, metalTools) and `roleErrors`; event `roles.updated`; requests `role.read` (prompt and version), `role.write { name, scope, role, baseUpdatedAt }` (conflict check as for notes), `role.delete { name, scope }`, `roles.reload`.
  - Writes: the sidecar builds the file from the form (keys in the built-in files' order, defaults left out), validates it with the loader before writing, never writes to the built-in folder. Saving a built-in role writes a global copy to `~/.config/metal/roles/`; "Override in this project" writes `.metal/roles/`. A delete is refused when it would leave a `can_spawn` entry or an open agent without its role, or remove the last `master`. Every write, delete and reload re-reads the roles, the MCP "used by" lists and the workflow library. Agents already created keep their role.
  - App: screen "Roles" under "Configure": list with model, effort and source; editor with Title, Description, the five dropdowns, the prompt with its mode, toggle chips for tools, orchestration tools, "May spawn" and MCP servers (with "optional"), pre-approved patterns one per line; "New role" with name and scope; "Remove this file"; "Reload"; "Could not be loaded"; a fixed strip under the toolbar for errors, the discard prompt and conflicts.
  - Differs from the prototype: every group is editable; Title, Description, Remove and Reload were added; "Plugins and skills" is left out (the role format has no such keys); the matrix "Which role has which tool" has one row per role and one column per tool group (the prototype has roles as columns, which did not fit and did not scroll sideways).
  - Seen in the window (dark, 1360, started with `METAL_CONFIG_DIR` set to a scratch folder so the real `~/.config/metal` was not written): the list, the editor, a changed effort and tool saved as a global copy with a correct file, a project override, both removed again, a new project role, a refused name, a broken file listed after Reload, the discard prompt, the transposed matrix.
  - Open: at a window about 1000 wide the editor pane is about 250 pt and the screen is not usable (chips cut at the card's edge, matrix headers collapse). A long MCP server name is cut in the matrix header. The "Tools" label sits lower than "Pre-approved" in the new-role form. Not exercised: a conflict (file changed on disk while editing), the refusals of delete, a spawn with a changed role against the real SDK (unit test only), light appearance.
  - For window checks of anything that writes global settings or roles: start the app with `METAL_CONFIG_DIR=<scratch folder>`.

- Part 4, done on 2026-12-07 (tenth session): workflow editor.
  - The prototype has no editor for a definition (only the run tracker and a "New workflow" button), so the design is Claude's: the library detail of the Workflows screen gets "Edit", "Duplicate" and "Remove this file", and "New workflow" sits under the list.
  - Protocol: `Workflow` carries `updatedAt`, `path`, `layers`; requests `workflow.write { name, scope, workflow: { description, steps }, baseUpdatedAt }` (conflict as for roles) and `workflow.delete { name, scope }`.
  - Sidecar: builds the YAML from the structure (block style, a multi-line prompt as a block scalar, defaults left out), validates it with `parseWorkflow` and `checkLibrary` before writing, refuses a new file over an existing one. A project write or delete clears the review of that name; a project delete also cancels the approvals waiting on it; a global write leaves the project file's review alone. A delete is refused while another workflow runs it and no lower layer remains. A file written by hand loses its comments and formatting when saved from the app.
  - App (`crates/metal-app/src/view/workflow_editor.rs`): a draft held in the app until Save; Description; step cards with Edit, "Add approval gate before", Move left and right, Remove (the last two rules mirror the run edit ops); "Add step"; the step form is shared with the run's pending steps (`FormSpec`, `StepLike`) and leaves out choices that would make a cycle; Save and Cancel in the editor header; the fixed strip for the error, the discard prompt and the conflict (one at a time); new workflows default to the project.
  - Seen in the window (dark, 1360 and 1100, `METAL_CONFIG_DIR` on a scratch folder): a workflow of an agent step, a gate and a `for_each` step built through the form and saved as a correct file, move, gate before, remove, a refused remove, the discard prompt, a conflict with Overwrite, Duplicate, an edit of a global workflow, removal, the cycle error from the sidecar.
  - Not seen (built after the window check, tests only): the cycle-free choices, the refused Remove in the strip, the single strip, the id on edit-mode cards. Not exercised: a `workflow:` step and `in_worktree_of` through the form, editing a workflow that waits for review, the refused delete, running a workflow saved from the editor, light appearance.

- Part 5, done on 2026-12-07 (tenth session): Mac notifications.
  - gpui-pre posts system notifications only from an app bundle with a bundle identifier; with `cargo run` the call does nothing. `scripts/bundle.sh [--release]` builds `target/Metal.app` (identifier `dev.metal.Metal`) and signs it ad hoc. Start it with `open target/Metal.app --args <project folder>`. The bundle works only while this checkout stays where it is: the sidecar path is fixed at compile time.
  - Switches: snapshot `notifications { question, approval, gate, limit, run }`, request `notifications.set { key, value }`, event `notifications.updated`; stored in `[notifications]` of `~/.config/metal/settings.toml`, global only, all on by default.
  - App (`crates/metal-app/src/notify.rs`): a pure `decide` gives what to post and what to dismiss for each event; posted only while the window is not active and only in a bundle. Raised by: a new pending approval, a new question to the user, a step that starts waiting at a gate, an account that becomes paused, a top-level run that ends done or failed, and the Master going from running to idle with no open descendants and nothing pending ("Master is waiting for you", under the `run` switch; the prototype has no option for it). A run stopped by the user, an interrupted run and an MCP hold raise nothing. Resolving the item or activating the window dismisses. A click activates the app and opens the Inbox, the run, Settings or the Master through `open_screen`.
  - Settings: the card "Mac notifications" with the prototype's five labels and, outside a bundle, a note with the bundle command.
  - Seen in the window (dark, `cargo run`, scratch config): the card, a switch turned off and on with `settings.toml` following. `scripts/bundle.sh` was run once; the bundle's signature and Info.plist verify.
  - Not seen: any real notification, the permission prompt, a click on one, dismissal. The decision logic has 13 unit tests; the platform layer has none.

- Part 6, done on 2026-12-07 (tenth session): multiple project windows.
  - One sidecar per window; the sidecar still refuses a second project. So `max_concurrent` and the account pause are per window: two windows on one account each have their own cap and pause state.
  - `crates/metal-app/src/windows.rs`: the global list of open project windows, the actions and menus ("Metal" with Quit; "File" with "Open Project…" Cmd-O, "Open Recent", "Close Window" Cmd-W), the folder picker, start-up planning. Every folder argument opens a window; a bad one is skipped with a line on stderr; a folder already open comes to the front. With no argument the bundle shows the welcome window (`welcome.rs`: "Open Project…" and the recent list); from a terminal the working folder opens as before. The window title is the folder's name.
  - `recent.rs`: `recent.json` in the config folder (`METAL_CONFIG_DIR` respected), newest first, at most 10; the first file the app writes itself.
  - Closing a window ends its sidecar (the notification click handler now holds only a weak handle to the view; `Sidecar` reaps its child on drop).
  - Notifications: tags carry a key of the project path so a click finds its window; with more than one project window the title starts with the project's name.
  - Seen in the window (dark, `cargo run`, scratch config): two windows from two arguments with two sidecars, a third through Cmd-O and the picker, Open Recent on an open project bringing it forward, Cmd-W ending that window's sidecar within 5 s with a clean store, a cancelled picker, a skipped bad argument, no processes left after Cmd-Q.
  - Not seen (bundle only): the welcome window, notification routing between two windows. With `cargo run` the first menu is titled "metal-app", not "Metal". Not exercised: agents running in two windows at once, a project reopened while its earlier sidecar is still shutting down.

- Small fixes, done on 2026-12-07 (eleventh session; the user chose the small fixes from the gap lists, with the bundle checks first). One Sonnet agent per side, the sidecar one in a git worktree so the bundle under test kept its sidecar.
  - Permissions (`sidecar/src/permissions.ts`), a change to an earlier rule, approved by the user with the plan: a Bash command whose parts are joined only by `;` or `&&` is pre-approved when every part is pre-approved on its own (each by any rule, path check included). Still to the Inbox: a pipe, `||`, a single `&`, a redirect, a newline, substitution, an empty part, and any compound with a part that starts with `cd`, `pushd`, `popd`, `export`, `eval`, `exec`, `source`, `.` or `NAME=value`. `splitSegments` does the split; a lone command is matched as before.
  - Allow lists. Developer and Tester: `make`, `uv run`, `node`, `bun run`, `bunx`, `npm run`, `pnpm` and `yarn` test and run, `swift build` and `swift test`, `git blame`, `git ls-files`, `pwd`, `which`. Reviewer: `git ls-files`, `pwd`. Explorer: `cat`, `head`, `tail`, `git show`, `git blame`, `git ls-files`, `pwd`. All four: `stat` and `file`, path-checked like `cat` (`file` with `-f` or `-m` is never approved). No rule for `grep`, `rg` or `find`: the prompts say to use the Grep and Glob tools. The Developer and Tester prompts now say a compound passes only when every part is approved.
  - `mcp.updated` is sent at most once per 200 ms with the latest list (`opts.watch.mcpDebounceMs`, 0 sends at once); holds are still released at once.
  - A run edit that names a skipped, failed, stopped or done step gives the right reason ("was skipped, so it reports no items." and so on). The driver logs `gate approved: step "<id>" (sent)`.
  - App: "Built-in", "Global" or "Project" tag in the Registry detail; larger chevron on the tree's groups; top padding and `min_h_0` for the Activity list; `markdown()` in `view.rs` used for every markdown view, with 20 px above a code block (also for blocks without a language label, which had 14); artifacts listed by name; no "Pause step" while the run itself is paused; the Agents empty state takes the full width so it wraps.
  - Seen through the driver (scratch project, cheapest model): `git status; git log --oneline -3` ran with no approval, `git log --oneline | head -1` raised one.
  - Seen in the window (dark, scratch project, no model turn; 1360 wide, 1000 for the empty state and 600 high for Activity): the "Built-in" tag (on the line under the name, beside the kind tag); a gap under "Activity" and no overlap when scrolled; the empty state on two lines; `a-plan.md` before `b-notes.md` after the second changed; no "Pause step" on a paused run and "Resume step" for a step paused on its own (a gate-first workflow run needs no model session); the code block's first line about 20 pt under the block's top (worked out from the label's place, the block has no visible border), label clear of the code.
  - The group chevron was first a larger text glyph, which stayed tiny in the window; it is now the kit's `Icon` (`ChevronRight` / `ChevronDown`, small), seen flipping on click with title and count on one line.
  - Left alone: the SDK warning about `canUseTool` and the `mcp__metal__*` tools.

- Twelfth session, done on 2026-12-07 (the user chose all four batches from the gap lists plus a short live pass). Three rounds, each with fixtures and a spec first, one Sonnet agent per side, the four checks, a Haiku agent on the window; then the live pass.
  - Registry editing (`sidecar/src/mcp.ts`, `crates/metal-app/src/view/registry_edit.rs`). Requests `mcp.read { name }`, `mcp.write { name, scope, server, baseUpdatedAt }` (answers `{ conflict }`; the version is the whole file's), `mcp.delete { name, scope }` (refused when no other layer defines the name and a role requires it). The sidecar serializes the whole file (`registryToml`), validates it with `parseRegistry` before writing and never writes the built-in file; editing a built-in server writes a global copy. `McpServer` carries `layers` and `path`. App: "Add server" and "Import from a profile" in the header, Edit and Remove in the detail, a form modelled on the Roles editor with the conflict strip.
  - Import. `mcp.import.list` reads the top-level `mcpServers` of each account profile's `.claude.json` and answers names, kinds and addresses, never a value. `mcp.import { account, names, scope }` writes the entries and puts every env value and the Authorization header into the Keychain for that account; a remote entry without headers becomes `auth = "browser"`. An entry the registry would refuse is listed with its problem and cannot be picked.
  - Holds. `Hold` has `status` (`open`, `connected`, `skipped`, `cancelled`) and `resolvedAt`; the 20 newest resolved ones stay listed for the sidecar's lifetime. `hold.skip { agentId }` starts a held agent without the missing servers and its first message says each is unavailable. App: "Connect now", "Start without it", "Cancel spawn" (the existing `agent.stop`), "Open Registry", "Open agent"; resolved holds in the Inbox's resolved list. Only open holds count for the badge.
  - Bundle. `scripts/make-icon.sh` runs `scripts/icon.swift` (CoreGraphics: blue rounded square with the Agents glyph in white) and writes `assets/Metal.icns`, which is committed; `scripts/bundle.sh` copies it and sets `CFBundleIconFile`. The welcome window draws "Metal" in its title bar.
  - Tasks. `task.create { title, detail }`, `task.update { id, title, detail, status, note }` (null leaves a field), `task.delete { id }`, `tasks.clear_done`; event `tasks.removed { ids }`. The author is "You"; each logs a `memory` line in the Timeline. App: "Add task", and on each card a status menu, Edit and Remove; "Clear done" on the Done column.
  - Artifacts. `artifact.delete { name }` removes the file, its index rows and empty parent folders. App: Remove with a confirm in the detail.
  - History diff (app only, `view/memory.rs`): `line_diff` (own LCS, none above 2000 lines) and `collapse_diff`; "Changes" (default) and "Whole text"; the oldest version reads "First version".
  - Default account. `project.account.set { account }` rewrites only the top-level `account` line of `.metal/project.toml` (`setAccountToml` in `guard.ts`), probes the new account and sends `project.updated`. Agents already open, an idle Master included, keep their account. App: a menu button in Settings.
  - Refusal count: `waitCyclesRefused` in the snapshot and in `router.updated`, per sidecar process; "Wait cycles refused: N" in the Timeline's Loop guard card.
  - Narrow windows: Roles stacks its list above the editor below 1270 px and its matrix keeps the role column fixed while the tool columns scroll; Registry puts the detail below the table below 1400 px, so also at the default 1360 (a change from the approved side-by-side layout there: beside the detail the table got 520 px and either the state words or the server name were cut), and leaves out the "Used by" column below about 1080 px. Table columns are estimated at 8.5 px a character plus 24 (`column_width`).
  - Graph (app only, `view/graph.rs`): sidebar item under Agents; the current run's agents as a tidy tree (`layout`), solid elbow lines for spawns with the pair's message count in a pill, dashed lines for pairs that are not parent and child, "Open agents" / "All in this run", a click opening the agent's detail; "See it on the graph" in the Timeline. Lines are painted with `canvas` and `PathBuilder`.
  - Seen in the window (dark, scratch projects and config, 1360 and 1000 wide): a server added, edited, in conflict, removed, with the files correct; import of two servers with the secret only in the Keychain (entry deleted afterwards); the forms at 1000; a held Explorer started with "Start without it" (the unavailable line in its first message) and one cancelled, both in the resolved list; tasks added, moved, edited, removed and cleared; an artifact removed; the diff of three versions and "Whole text"; the account menu writing `project.toml` and keeping a hand-written comment and `[limits]`; the refusal line; Roles stacked at 1000; Registry at 1000, 1360 and 1500 with nothing cut but the server name at 1000 ("chrome-devt..."); the Graph with Master and two Explorers, the toggle, the click and the link.
  - Live pass through the driver (Haiku on every role): a Master, Leader, Developer, Tester build run with the result back and 3 approvals, all for `; echo "exit=$?"` appended to a test command; a paused account with a queued Explorer drained by `--resume-account`, with no second pause; a `for_each` run with three child runs killed mid-step and resumed with `--resume-run` under the old ids, sum 6; cap 1 with an Explorer paused (the other took the slot), resumed into the queue and finished after it.
  - Fixed from the live pass: a new agent's number continues after the highest one of its role in the run's tree (the counter was lost at a restart, so a second "Explorer #1" appeared); Tester and Developer are told to run a test command on its own and not to append `echo $?` (not run again); driver flags `--resume-account <s>`, `--pause "<role>=<s>"`, `--unpause <s>`, `--skip-holds`.
  - Also: the worktree poll test accepts a poll that lands between a `git add` and the commit (it failed once under load).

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
