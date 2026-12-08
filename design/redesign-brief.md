# Metal: redesign brief

You are redesigning the whole interface of Metal, a Mac desktop app. The current interface works but its owner does not like it. Keep every function listed below; the layout, navigation and visual style are all open.

Some functions are marked **new**. They do not exist in the app yet, so there is no current screen to improve: design them from the description.

## What Metal is

Metal shows and drives a tree of Claude Code agents working on one project folder. The user talks to one agent, Master. Master starts other agents (Leader, Developer, Reviewer and so on), and they start more. Each agent has a role that fixes its model, its tools and what it may do without asking. The user watches the work, answers when an agent needs them, and reads what the agents produce.

There is one user: a single developer on their own Mac, who built the app and uses it daily. There are no teams, no sharing, no sign-up and no onboarding. The user is technical, so file paths, branch names and tool names are welcome where they carry information.

A typical session: open a project, tell Master what to do, then mostly watch. For long stretches the user is doing something else and looks over only when something needs them. Two questions matter more than any others, and the design should answer both at a glance from any screen:

1. What is every agent doing right now?
2. Does anything need me?

## What is wrong today

The current design is a standard Mac layout: a toolbar across the top, a text-only source list of nine screens on the left, the active screen in the middle, the Master chat fixed at 320 pt on the right of every screen, and a status bar at the bottom. It uses a widget library's default theme with one blue accent. The user's complaints:

- **It looks plain and dated.** Stock widgets, default theme, no character. Empty states are single grey sentences.
- **Layout and navigation are poor.** Nine flat screens in three vague groups (Run, Knowledge, Configure). One screen, "Memory", hides five unrelated things behind tabs: shared notes, role notes, the task board, artifacts and git worktrees. The toolbar holds the project name, an account tag, the screen title, a subtitle sentence and per-screen controls in one wrapping row. The Master chat cannot be collapsed or resized and takes a third of a small window, including on Settings. Master also appears a second time as the first row of the agent tree.
- **It is too dense.** Long forms, a read-only tool matrix buried under the role editor, tables and detail panes that stack awkwardly at the default window size (1360 by 860).
- **Agent activity is hard to follow.** Six of the eleven agent statuses share the same grey and differ only by a word. The live view is a tree of names plus a raw event log for one agent at a time. The graph is a static diagram without zoom. Things waiting for the user are shown in seven places, none of them prominent.

Smaller problems to fix along the way: the same idea is worded differently on different screens (scope is "Global | This project", "Global | Only this project" and "Only this project | Global"; delete is "Remove" and "Remove this file"); button sizes are mixed in one row; destructive actions such as Stop are not marked as such; every text input for talking to an agent is a single line; time formats vary; errors appear only as one red line in the status bar that cannot be dismissed; there are no icons apart from disclosure arrows; there is no search (see "Search and commands") and almost no keyboard support.

## Direction

- Rethink freely. Group functions by what the user is doing, not by the current nine screens.
- Dark appearance is the main design. Deliver a light variant too; the app follows the system setting.
- It should feel like a tool with its own identity, built for watching live work: closer to a well-made developer tool than to a stock settings app. It still has to behave like a Mac app (window, menu bar, standard shortcuts).
- Status must be readable without reading words: give each agent status its own distinguishable treatment using more than colour.
- "Needs you" is the one thing that may interrupt. Everything else should be calm.
- Use icons throughout: navigation, statuses, kinds of item, and actions. A status icon always comes with a colour or a word.
- Use subtle motion to show that the work is live: a status changing, a new item arriving, a number counting up, a panel opening.
- Numbers are part of the picture. Tokens, estimated cost, limit use and lines changed are live figures the user wants in view during a run.

## Constraints

- **Built in Rust with GPUI**, not web technology. Available: flex layout, text, borders, rounded corners, solid fills, shadows, simple vector paths on a canvas (used for the graph), scrolling, tooltips, dropdown menus, markdown rendering, and widgets for buttons, inputs, text areas, selects, switches and tags. Custom components are fine and already exist (segmented control, chips, cards, diff view, progress bars). Avoid designs that depend on blur effects, complex gradients or video.
- **Motion.** Short transitions only: a state change, a panel collapsing, an item entering a list, a figure updating. Nothing loops to draw attention, except one cue for "needs you". Respect the system "Reduce motion" setting. Specify each animation (what moves, duration, easing) so that it can be built.
- **Icons.** One consistent set that can be bundled as SVG. The widget library ships the Lucide set, so prefer it. List every icon used and what it stands for.
- Fonts: the system UI font and a monospaced font. Suggest another typeface only if it can be bundled.
- Window: minimum 1000 by 600, default 1360 by 860. Each project has its own window; several can be open. Design for the default size first and show how each layout narrows to the minimum.
- All times are local time. Pick one set of time formats and use it everywhere.
- Usage runs on flat-fee subscriptions only, so nothing is billed per token. Any money figure is an estimate of what the same tokens would cost at per-token API prices, and must be labelled as an estimate wherever it appears.

## Everything the app does

This is the complete list of functions. All of it must have a place in the new design. The names in brackets are where each thing sits today, for reference only.

### Projects and windows

- A welcome window when the app starts without a project: "Open Project…" and a list of recent projects (folder name and path).
- One window per project. Menu bar: Quit, Open Project, Open Recent, Close Window. Shortcuts today are only Cmd-Q, Cmd-O and Cmd-W; propose a fuller set, including moving between areas and Cmd-comma for settings.

### Talking to Master [right sidebar, every screen]

- A chat with Master: the user's messages, Master's replies as markdown, one-line summaries of Master's tool calls, and errors.
- Master's status and a one-line "what it is doing now".
- A message box. Today it is a single line; it should allow long, multi-line messages.
- Empty state before the first message. A note when Master was interrupted by the app closing; sending a message continues it.

### Panels (new)

- Every side panel (navigation, Master's chat, any list or detail pane) can be resized by dragging its edge and collapsed, by a control and by a shortcut. Each remembers its width and state per project.
- Show the collapsed state of each. When Master's chat is collapsed, Master's status and anything waiting for the user stay visible.

### Agents [Agents screen]

An agent has: a name (such as "Developer #2"), a role, a parent (another agent or the user), a status, an account, a model and effort level, a working folder, a depth in the tree, a git branch if it has its own worktree, the workflow step it works for if any, its list of tools, its task (markdown), and a one-line "now".

The eleven statuses: queued, held, starting, running, idle, needs approval, paused, interrupted, done, error, stopped.

- The tree of live agents under Master, with status and "now" for each.
- Past agents, grouped as Interrupted, Finished, Stopped and Failed, with their start time.
- For one agent: all the fields above; its activity log (timed entries of kind message, says, tool, result, system, turn and error, with text as markdown, and messages from other agents marked with the sender); and a box to message the agent directly.
- Actions on an agent: Pause or Resume, Interrupt (stops the current turn), Stop (ends the agent). An agent interrupted by the app closing can be resumed or stopped.
- Whatever that agent is waiting on from the user is answerable right there (see "Things that need the user").
- Counts for the run: agents in total, running, queued, held, paused, interrupted.

### Agent graph [Graph screen]

- A diagram of who started whom, with the number of messages passed on each link, and separate links between agents that exchanged messages without being parent and child.
- A switch between open agents only and all agents of this run.
- Each node shows name and status. Clicking one opens that agent.
- Not built yet but wanted: zoom and zoom-to-fit.

### Timeline [Timeline screen]

- Every message of the run in order: time, sender, receiver, kind and a one-line text. Kinds: spawn, result, ask, reply, you (to or from the user), memory (a note written) and artifact (a file handed over).
- Filters by kind, each with a count: All, Spawns, Results, Asks, With you, Memory.
- A summary of which pairs talk most, with counts.
- Loop guard figures: asks used per agent pair out of the allowed number, wait cycles refused, how long an ask waits for a reply, and a link to change these limits.

The tree, the graph and the timeline are three views of the same live run. Consider whether they belong together.

### Things that need the user [Inbox screen, plus panels in the agent detail]

Four kinds of item. The asking agent waits while the others keep working.

- **Approval.** An agent wants to use a tool that its role does not pre-approve, or wants to start more agents at once than the limit allows. Shows the agent, a summary of the call and the reason. Answers: Allow once, Always for role, Deny.
- **Question.** An agent asks the user something (markdown). The user types an answer, which may be long.
- **Held spawn.** An agent could not start because a tool server it requires is not connected. Shows the agent, the server and the reason. Answers: Connect now (when a sign-in is missing), Start without it, Cancel spawn, and a way to open that server's settings.
- **Gate.** A workflow run has reached a step that needs approval. Shows the run, the step and the gate's text. Answers: Approve or Reject, with an optional note, and a way to open the run.

Also:

- Each item links to its agent or run.
- A list of the last 20 resolved items with their outcome (allowed, denied, cancelled, answered and the answer, expired, connected, started without, cancelled).
- A count of waiting items, visible from everywhere.
- Mac notifications when the window is not in front (see "Settings").

### Task board [Memory screen, Tasks tab]

- Four columns: To do, Doing, Blocked, Done, each with a count. Done shows the newest 20 and can be cleared, with a confirmation.
- A task has a title, details, an owner (an agent, or unassigned) and a note from the agent working on it.
- Agents add and move tasks. The user can also add, edit, move and remove them. Moving is by a menu today; drag and drop would be welcome.

### Notes [Memory screen, Shared notes and Role memory tabs]

Agents write notes for each other. Two sets: notes shared by all agents of the project, and notes private to one role that persist across runs.

- A list: path, last writer, time, how many agents read it. Newest first.
- One note: its text, who wrote it and when, who read it and when.
- The user can edit a note. If the note changed meanwhile, the user sees both versions and chooses: overwrite with mine, keep theirs, or go back to editing.
- History: up to 50 versions with writer and time; for each, either the changes from the previous version (added and removed lines) or the whole text; and "Restore in editor".
- The user cannot create notes; only agents do.

### Artifacts [Memory screen, Artifacts tab]

Files that agents hand to each other by name: plans, reports, diffs and others.

- A list: name, kind, time, who made it.
- One artifact: name, kind, size, the content (markdown rendered, anything else as plain text, long files cut with a note), who made it, who read it. It can be removed, with a confirmation.

### Git (new, except worktrees) [Memory screen, Worktrees tab]

A Developer agent works on its own git branch in its own folder (a worktree). Agents commit, and so does the user, so every view here must make clear whose changes are whose.

- **Worktrees** (exists today). A list: branch, the agent, the base branch, state (in use, uncommitted changes, not merged) and a summary of changes. Actions: Merge (unavailable while an agent uses it or it has uncommitted changes) and Remove (unavailable while in use; asks for confirmation when work would be lost, stating what).
- **Changes.** The changed files of the project folder and of each agent's worktree, with lines added and removed per file and a readable diff.
- **History.** The commits of each branch: message, time, lines added and removed, and the agent that made it, linked to that agent.
- **Stage, commit, discard.** The user stages files or parts of files, writes a commit message and commits. Discarding changes asks for confirmation and states what will be lost.
- **Branches and remote.** The current branch, how far it is ahead of and behind its remote, switch branch, create branch, push, pull, and open a pull request.

### Code changes (new)

- Live figures: lines added, lines removed and files changed, for each agent, each branch and the whole run. Visible during a run without opening the git views.
- History and report: lines added and removed over time (by day, week and month), by agent, role and project, and which runs produced which commits.

### Workflows [Workflows screen]

A workflow is a saved sequence of steps. A step is one of: an agent of a given role with a prompt; an approval gate; or another workflow. A step can depend on other steps, repeat for each item of a list, and work in the worktree of another step.

- **Library.** Workflows saved for this project or globally. Each shows name, where it is saved, description and steps. Actions: Run (with a text input for the run), Edit, Duplicate, Remove. A file that cannot be read is marked invalid.
- **Review.** A workflow written or changed by an agent is marked "Needs review" and cannot run until the user approves it. The user can approve, approve and run, or reject (which deletes it or puts back the previous version). The count of workflows needing review is shown in navigation.
- **Runs.** Running and recent runs: name, run number, current step out of the total, who started it, status (running, paused, interrupted, done, failed, stopped), and whether it waits for the user. Runs started by another run are shown under their parent.
- **One run.** Its steps with a state each (not started, queued, running, needs you, held, paused, interrupted, waiting at a gate, done with duration, failed, skipped, stopped), progress through repeated items, and how long it has run. Actions: Pause, Resume, Stop, Add step. A link to the parent run if there is one. A log of changes made to the run.
- **One step.** Kind, what it depends on, where it runs, its prompt, the agents working on it (links to each), its repeated items with status and outcome, its note and result (markdown). A gate is approved or rejected here too. A step that has not started can be edited, removed, or given an approval gate before it. A running step can be paused.
- **Editor.** Name, where it is saved (this project or global), description, and the steps, which can be added, edited, reordered and removed. Each step has: kind, title, role, workflow, prompt or gate text, dependencies, "for each item from", and "works in the worktree of". Save and Cancel. Leaving with unsaved changes asks first. If the file changed on disk meanwhile, the user chooses between their version and the file's.

Today the steps are a row of cards and reordering is by "Move left" and "Move right" buttons. A workflow is a graph of dependent steps; show it as one if that reads better.

### Roles [Roles screen]

Nine roles ship with the app: Master, Leader, Explorer, Planner, Developer, Reviewer, Tester, WebChrome and WebSearch. The user can change them and add their own, saved globally or for one project. A project role overrides a global one of the same name, and a global one overrides a built-in.

- A list of roles: title, model, effort, and where it comes from (built-in, global, this project). Role files that failed to load are listed with the error. Reload.
- A role's settings:
  - title, and the description other agents see when choosing whom to start;
  - model, effort (default, low, medium, high, xhigh, max), account (the project's default or a named one);
  - files: shared checkout, own worktree, or no files;
  - which project settings are loaded: none or the project's;
  - the system prompt (long text), either added to the default prompt or replacing it;
  - the tools it has;
  - the commands it may run without asking (a list of patterns such as `Bash(git log *)`);
  - the orchestration tools it has (start agents, ask the user, write notes and so on);
  - which roles it may start;
  - which tool servers it uses, each marked required or optional.
- New role (name, scope), override a role for this project, save, and remove a user's role file (which says what will be used instead). Unsaved-change and changed-on-disk handling as in the workflow editor.
- **Permission matrix.** Every role against every tool group (read files, edit files, shell, web, each tool server, start agents, ask the user, write notes). Each cell is one of: allowed without asking, asks first, partly pre-approved, not available. This is the clearest picture of who can do what. Today it is read-only and sits under the editor; it deserves better.

### Tool servers [Registry screen]

MCP servers give agents extra tools. Each is checked per account before any agent starts.

- A list: name, number of tools, type of sign-in (none, browser, token, secret), connection state for each account, and which roles use it. States: not checked, checking, connected, needs login, waiting for sign-in, not set up, failing.
- One server: kind (HTTP, SSE or local command), where it is defined (built-in, global, project), address, sign-in method, and per account: state, when it was last checked, error details, and the actions Connect (opens the browser), enter a secret (masked field, stored in the macOS Keychain) and Sign out. For each role that uses it, whether it is required (a missing connection holds the agent) or optional. The tools it adds. Actions: Test connection, Reconnect running agents, Edit, Remove.
- Add or edit a server: name, scope, type; for a remote server its address and sign-in (none, browser, or a token in a header with header name and prefix); for a local command its command, arguments, environment values and the names of secret environment values.
- Import servers from the user's Claude profiles: a list per account with checkboxes, what each needs, and the reason when one cannot be imported; then a result for each.
- Check all.

### Accounts, usage and limits [Settings screen and status bar]

There are usually two accounts, "personal" and "work". Each project has a default account, and a role can name another.

- For each account: name, plan, its configuration folder, whether the billing check passed (a subscription login with no API key), any problem, usage bars (the 5-hour window and the week, each with a percent and reset time), and how many agents are running and queued on it.
- **Billing guard.** An agent starts only if its session reports a subscription login and no API key. Always on. Its state is shown at all times: checking, passed, or an account failed.
- **Pausing.** When an account reaches its limit, its agents pause; the app never switches account by itself. A paused account shows the reason, a countdown to when it resumes with the exact time on hover, the number of queued agents, and a "Resume" button to resume manually now.
- Always visible today in the status bar: the number of running agents, the number of items needing the user, each account's usage percent and pause state, the billing guard state, and the latest error from the background process.
- The project's default account (a choice).
- **Limits**, each set globally with an optional override for one project, applied immediately:
  - agents running at once, per account;
  - how deep agents may start agents;
  - how many agents one parent may have open before the user must approve;
  - the usage percent at which new agents stop starting;
  - asks allowed between one pair of agents;
  - minutes an ask waits for a reply.
- **Mac notifications**, shown when the window is not in front, with a switch each: an agent asks a question; a tool needs approval; a workflow reaches a gate; an account reaches its limit or is paused; a run finishes or fails. Clicking a notification opens the item.

### Usage and cost (new)

Today the app shows only each account's percent of its limit. Add:

- Live figures: tokens in, tokens out and cached tokens; the estimated cost; and the percent of each account's 5-hour and weekly limit. For the whole run, and for each agent, role, account and model.
- A compact form of the run's totals that is always visible, and each agent's figures in the agent view.
- History and report: by day, week and month; by project, account, role, model and workflow; the largest runs and agents; when accounts were paused at their limit; export of the figures.
- This area needs charts. Choose the chart forms and their colours for both appearances.

### Search and commands (new)

- One palette, opened with Cmd-K from anywhere.
- It finds: agents, messages and activity, notes, artifacts, tasks, workflows and runs, roles, tool servers and settings.
- It runs actions: pause or stop an agent, open a project, start a workflow, go to an area, collapse a panel.
- Results are grouped by kind, each with the icon of its kind. It works by keyboard alone. With an empty query it shows recent items.

### Shared patterns

Design each of these once and reuse it everywhere:

- a status indicator for agents, runs, steps and server connections;
- the scope choice between "global" and "this project", with one wording;
- unsaved changes when leaving an editor;
- a file that changed on disk during editing;
- confirmation of a destructive action, stating what will be lost;
- errors and notices, which the user can dismiss;
- empty states, which say what will appear and what causes it;
- names of agents and roles as links to them;
- time stamps.

## What to deliver

Work in two rounds.

**Round 1: directions.** Two or three different directions, each showing the same three things in dark appearance at 1360 by 860:

1. the main view during a live run, with about eight agents in mixed states, one approval and one question waiting, and one account paused at its limit. It includes the live figures for tokens, estimated cost, limit use and lines changed;
2. the same view with the side panels collapsed;
3. the same view with nothing running (a new project);
4. the search and command palette open over the main view;
5. the navigation model: where every function in this brief lives, as a labelled map.

For each direction, say in a few sentences what it favours and what it gives up. Stop there and wait for a choice.

**Round 2: the chosen direction in full.**

- Every function in this brief, in dark, with the states that matter: empty, busy, waiting for the user, error, paused, and unsaved changes.
- The light variant of the main views.
- How each layout narrows to 1000 by 600.
- The welcome window.
- Design tokens: colours for both appearances, including one per status; type sizes and weights; spacing; radii.
- The new areas in full: the usage and cost report, the code changes report, the git views, and the palette.
- A component sheet: buttons including destructive ones, inputs, the status indicator, tags, cards, list rows, tabs or segmented controls, menus, the confirmation pattern, notices, empty states, live figures, charts, the diff view, and the panel resize and collapse handles.
- The icon list.
- The motion specification.
- Proposed keyboard shortcuts.

Use realistic content: role names from this brief, plausible tasks, branch names, file paths and tool calls. Do not use placeholder text.
