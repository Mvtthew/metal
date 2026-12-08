# Redesign: build plan and decisions

The design is the "Desk" direction. Sources, in order of authority:

1. `design/redesign/spec/system.md` (tokens, status set, components, icons, motion, keys)
2. `design/redesign/spec/screens.md` (shell and every screen)
3. the artboards `design/redesign/D*.dc.html`, `L*`, `N*`, `Sys*` when a spec is silent

## Decisions where the design disagrees with itself

- The screens and SysKeys win over DeskMap (shortcuts ⌘1 to ⌘9, ⌃⌘G, ⌃⌘T).
- Collapsed sidebar strip: 56 pt. It appears below 1180 pt window width, or when the user collapses the sidebar at any width. ⌘0 toggles between full and strip; there is no fully hidden state.
- Live figure size 19. Palette radius 14. Radius 6 is a real step (small controls). Use the sizes the screens draw, not only the scale on the token sheet.
- Input height 30, buttons 24/28/32, segmented option 26, stepper 28.
- Focus: accent border plus a 2 px acTint ring.
- No bottom status bar. Area screens have the 32 pt run strip at the bottom; the Master screen has the run panel instead, and when its run panel is hidden the Master screen shows the run strip too.
- Run panel widths: 340 on the Run tab, 430 on the Agent tab, as defaults; the user's resized width (200 to 520) replaces both once set.
- A waiting item is shown in the sidebar (up to 3 cards), in the Master tray, and on the Needs you screen. All three act on the same state.
- A question card gets a "Send" button (the design forgot it); ⌘↵ also sends.
- Done agents are shown under Live until the run's Master is closed, and under Past after that.
- One time format: clock "14:03" for today, "6 Dec 14:03" for other days of this year, "30 Nov 2025" for older; durations "4 min", "2 h 15 min".
- Wording: scope is "Global | This project"; delete is "Remove"; conflict buttons are "Overwrite with mine" and "Load the file's version".
- Not drawn in the design, built from the confirmation pattern in system.md: Stop, Discard, Reject, Remove, and leaving with unsaved changes.
- Fonts: system UI font and system mono. Nothing bundled.

## Rounds

### Round 1: foundation and shell (app only, no new backend)

**1a. Design system in code** (new files under `crates/metal-app/src/ui/`):

- `theme.rs`: every colour token of system.md section 1 for dark and light as a `Tokens` struct, selected by the current appearance, readable from any render function. Also map the tokens onto the widget library's theme (background, foreground, border, accent, primary, secondary, muted, danger, warning, success, sidebar, list hover and active, title bar, radius) so library widgets match. This replaces `apply_brand` in `view.rs`.
- `icons.rs`: the 89 Lucide icons of system.md section 6 as bundled SVG files under `assets/icons/`, registered with the app's asset source, and one function to render an icon by name at a size and colour.
- `glyph.rs`: the status glyph of system.md section 4 for every agent status, plus run, step and server statuses, drawn with vector paths at 10, 12 and 14 pt.
- `components.rs`: buttons (primary, default, ghost, destructive; 24/28/32), tag, card, section label, list row, segmented control and tabs, notice (info, warning, error, success; dismissible), confirmation strip, empty state (icon, title, text, action), live figure, bar and progress, key hint, resize gutter, scope switch. Move `seg_item` and `seg_group` from `view.rs` here.
- A gallery screen reachable only with `METAL_GALLERY=1`, showing every component, glyph and icon in the current appearance, for checking against SysTokens and SysComponents.

**1b. Shell** (`view.rs` and a new `view/shell.rs`), as screens.md section 1:

- Sidebar 252: project switcher, search box (opens nothing yet, shows "⌘K"), Master row, NEEDS YOU cards, WORK items, CREW tree with Live and Past, footer with Roles, Tool servers, Settings and the billing guard indicator. Strip form at 56.
- Header 54 with the per-screen title, subtitle, tabs and actions that are in the toolbar today.
- Master as the centre screen: notices, Needs-you tray, chat, multi-line composer (⏎ sends, ⇧⏎ new line).
- Run panel on the Master screen with tabs Run, Agent, Graph, Timeline. Run tab shows what exists today (counts, accounts with usage bars, pause countdown and Resume now); figures that need new backend data show "—". Agent tab is the current agent detail. Graph and Timeline tabs host the current graph and timeline views; ⌃⌘G and ⌃⌘T open them full width.
- Run strip 32 on area screens.
- The status bar and the old toolbar and source list are removed. Errors become dismissible notices.
- Areas and routes: Master ⌘1, Needs you ⌘2, Tasks ⌘3, Notes & artifacts ⌘4, Code ⌘5 (worktrees only until round 3), Workflows ⌘6, Usage ⌘7 (accounts and usage bars only until round 3), Roles ⌘8, Tool servers ⌘9, Settings ⌘,. The Memory screen is split: its tabs become Tasks, Notes & artifacts and Code.
- Resizable and collapsible sidebar and run panel (⌘0, ⌥⌘0; gutters 6 pt, 200 to 520, double-click resets), stored per project in `.metal/ui.toml`.
- Menu bar and shortcuts of system.md section 8, for every command that exists.
- Existing screens keep their content in this round; they only move into the new shell and pick up the theme.

### Round 2: screens

One implementer per file group, restyled and restructured to screens.md section 3: Needs you; agent detail and Past; graph (zoom and fit) and timeline; tasks (drag and drop); notes and artifacts; workflows (library, run, step, editor); roles and the matrix; tool servers; settings; welcome window; narrow layouts; motion.

### Round 3: new functions (sidecar, protocol and app)

Fixtures first, then sidecar and app in parallel:

- Usage: tokens in, out and cached per turn from the SDK result messages, stored in SQLite; cost estimate from a price table; per agent, run, account, role and model; per-minute series; history and report; CSV export.
- Code changes: lines added and removed per agent, branch and run; report.
- Git: status, diff, stage, commit, discard; log; branches; ahead and behind; push, pull, pull request.
- ⌘K palette: index over agents, messages, notes, artifacts, tasks, workflows, roles, servers, settings; commands; recents.
- Welcome window: last-open time and run state per project.

## Checks after every step

`cargo build -p metal-app`, `cargo test -p metal-app -p metal-protocol`, and in `sidecar/`: `bunx tsc --noEmit -p .` and `bun test test/`. Then a look at the window against the artboards.
