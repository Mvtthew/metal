# Metal redesign "Desk": screens and shell specification

Source: the artboards in `design/redesign/` (page `r2`: files `D*`; light `L*`; narrow `N*`; map `DeskMap`), `canvas.json` notes, and `design/redesign-brief.md`. Tokens, components, icons, motion and keys are specified elsewhere (`SysTokens`, `SysComponents*`, `SysIcons`, `SysMotion`, `SysKeys`, `Statuses`, `Glyph`, and `spec/system.md`); this file only repeats a value where a screen depends on it. All sizes are the artboard pixels (= pt in the app). All colours are the hex/rgba found in the files (dark values; the light map is in section 4). Everything written here was read from the files; where the design does not say, the text says "not specified".

Conventions used below:
- "Header" = the 54 pt page header of the centre column (section 1.5).
- "Run strip" = the 32 pt bottom strip (section 1.8).
- A status glyph is the 14x14 box with a shape (see section 1.2.1); its tooltip is the status name.
- Names of agents and roles are shown as accent-coloured links (#A5B4FC, weight 500) wherever they appear in running text.
- The artboards clip all content (overflow hidden) and draw no scrollbars. Scrolling is therefore inferred: lists, chat, logs and long forms must scroll inside their own pane. The only scroll behaviour the design states is: the task board scrolls sideways at 1000 pt (columns keep 236 pt).

---

## 0. Building blocks that recur (read once)

| Block | Exact values found |
|---|---|
| Page background | #16151A; text #ECEAF0; secondary text #A6A2B0; tertiary/labels #8C8897; body text in cards #D6D3DE |
| Panel background (sidebar, run panel, asides, run strip) | #111015, separated from neighbours by a 1 pt line #26242D |
| Card | bg #1D1C22, border 1 pt #26242D, radius 10, padding 10x12 (stat cards 9x11) |
| Needs-you card | bg #1F1C16, border 1 pt rgba(251,191,36,0.55), radius 12, padding 11x12 (full Needs-you screen: 12x14) |
| Selected row / active nav | bg #34365A (border rgba(165,180,252,0.5) on list rows that have a border) |
| Line / divider | #26242D (strong: #34313D) |
| Button (28 high; 24 high "small") | padding 0 10, radius 7, 12 pt, gap 6. Primary: bg+border #A5B4FC, text #14162B, weight 600. Secondary: bg #25242B, border #34313D. Ghost: transparent, transparent border. Needs-you action (Allow once, Connect now, Approve): bg+border #FBBF24. Destructive: bg rgba(248,113,113,0.08), border rgba(248,113,113,0.45), text #F87171, weight 600, label ends with an ellipsis when it opens a confirmation ("Stop…", "Remove…", "Discard changes…"). Solid destructive (only inside a confirmation dialog): bg+border #F87171, text #FFFFFF |
| Icon button | 28x28 (24x24 small), radius 7, icon colour #A6A2B0, aria-label always set |
| Segmented control (`role=tablist` or `radiogroup`) | padding 2, bg #1D1C22, border 1 pt #26242D, radius 8; item height 26 (22 small, 24 in radiogroups), padding 0 11, radius 6; selected item bg #2E2C36, weight 600, text #ECEAF0; others #A6A2B0 |
| Underlined tabs (inside the agent panel) | row gap 18, bottom border #26242D; active tab has a 2 pt #A5B4FC underline, padding-bottom 8 |
| Tag | height 20, padding 0 7, radius 5, 11 pt weight 500. Neutral: bg #25242B border #34313D. Accent: bg #2A2B45 border rgba(165,180,252,0.5). Amber: bg rgba(251,191,36,0.07) border rgba(251,191,36,0.55). Green: bg+border rgba(74,222,128,0.09), text #4ADE80. Red: bg rgba(248,113,113,0.08) border rgba(248,113,113,0.45). Violet: bg rgba(167,139,250,0.08) border rgba(167,139,250,0.45) |
| Notice (`role=status`) | row, padding 7 8 7 11, gap 10, radius 10, 12.5 pt; leading icon, text, 0..2 text buttons (24 high), 24x24 dismiss "x" (aria-label "Dismiss"). Kinds: info bg #2A2B45 / border rgba(165,180,252,0.5) (icon info); error bg rgba(248,113,113,0.08) / rgba(248,113,113,0.45) (icon circle-alert); paused bg rgba(167,139,250,0.08) / rgba(167,139,250,0.45) (pause); warning bg rgba(251,191,36,0.07) / rgba(251,191,36,0.55) (triangle-alert); success bg+border rgba(74,222,128,0.09) (check or shield-check) |
| Dialog (`role=dialog`) | bg #1D1C22, border #34313D, radius 14, shadow 0 24px 60px rgba(0,0,0,0.55), padding 18 18 14, gap 12. Leading 34x34 tile radius 10 tinted rgba(248,113,113,0.08) (destructive) or rgba(251,191,36,0.07) (warning); title 14.5 bold; body 12.5 #D6D3DE; buttons right-aligned (Cancel secondary, confirm solid destructive). Scrim: rgba(8,7,10,0.6), covers only the centre content area (below the header, above the run strip), z 5; the palette's scrim covers the whole window |
| Input | height 30, padding 0 9, bg #1D1C22, border 1 pt #2C2A33, radius 7; textarea same colours, padding 7x9, 12.5 pt, line-height 1.5, no resize handle; dark inset variant bg #141317 (used for "answer" and code) |
| Switch | 30x18, radius 9; on: bg+border #A5B4FC with a 12 pt knob #14162B; off: bg #2E2C36 border #34313D knob #A6A2B0 |
| Select | a 30 high button: label + chevron-down, bg #1D1C22 border #2C2A33 radius 7 |
| Checkbox | 15x15, radius 4: unchecked border 1.5 pt #34313D; checked bg #A5B4FC with check; partly checked bg #A5B4FC with a minus |
| Progress/usage bar | track #2E2C36, fill #A5B4FC (account over limit: #A78BFA), height 4 (strip), 5 (run panel), 6 (Settings, lists), 8 (breakdowns); radius = height |
| Code / path chips | 'SF Mono', Menlo, ui-monospace; inline chip bg #25242B radius 4 padding 0 4, size 0.92 em; code block bg #141317 border #2C2A33 radius 6 11.5 pt |
| Figures | mono; stat value 19 pt weight 500; additions #4ADE80, removals #F87171 |
| Diff lines | added bg rgba(74,222,128,0.09), removed bg rgba(248,113,113,0.09), hunk header bg #25242B; gutter columns 36+36 (two line numbers) + 14 for the +/- sign |
| Page header icon tile | 30x30, radius 9, bg #25242B, icon colour #A5B4FC |

Area icons (Lucide, from `SysIcons`): Master `bot`, Needs you `inbox`, Tasks `square-kanban`, Notes and artifacts `book-open`, Code `git-branch`, Workflows `workflow`, Usage `chart-column`, Roles `users`, Tool servers `plug`, Settings `sliders-horizontal`, run graph `network`, timeline `chart-gantt`.

---

## 1. The shell

### 1.1 Window
- Default 1360 x 860, minimum 1000 x 600. The artboard draws a 12 pt corner radius and the three traffic-light dots (12 pt: #FF5F57, #FEBC2E, #28C840) inside the sidebar's top row. At 1000 pt they are 10 pt. When the sidebar is hidden they sit in the centre header (NMasterCollapsed). Whether the real window uses an inset title bar is not specified.
- Font: system UI font (artboards declare `-apple-system, BlinkMacSystemFont, Inter, system-ui`), base size 13 pt; monospace `'SF Mono', Menlo, ui-monospace`.
- Three columns in one row: **sidebar** (252, fixed) | **centre** (flex, min-width 0) | **right panel** (340 / 430 on Master screens; absent on the area screens). No bottom status bar exists any more.

### 1.2 Sidebar (`nav`, aria-label "Sidebar"), 252 wide, full height
Container: flex column, padding 14 10 10, gap 10 between blocks, bg #111015, right border 1 pt #26242D. Blocks, top to bottom, exactly in this order:

1. **Window row** (padding 0 4, gap 8): 3 traffic-light dots, then (margin-left auto) icon button "Hide sidebar (⌘0)" (28x28, icon panel-left).
2. **Project switcher** (button, flex column, padding 4 8, radius 8, no border): line 1 project name "harbor" (15 pt bold) + chevron-down (13 pt, #A6A2B0); line 2 mono 11 pt #8C8897 "~/code/harbor · main ↑2" (folder path, current branch, commits ahead of remote). What it opens (project list / Open Recent) is not specified.
3. **Search box** (button, height 30, padding 0 9, bg #1D1C22, border #2C2A33, radius 8, 12 pt, text #8C8897): icon search, "Search or run…", right-aligned key chip "⌘K" (bg #25242B border #34313D radius 4, 10.5 pt). Opens the palette.
4. **Master row** (nav item, height 28, padding 0 8, gap 9, radius 7, 12.5 pt): icon bot, "Master", right side: Master's status glyph + "⌘1" (10.5 pt #8C8897). Active state bg #34365A, weight 600, text #ECEAF0. (Master is therefore not repeated in the Crew tree.)
5. **Needs you block** (flex column, gap 4):
   - Header link: amber (#FBBF24) 11 pt bold UPPERCASE, letter-spacing .06 em, padding 2x6, radius 6, with a 7 pt diamond (rotated square) marker, text "Needs you", the waiting count right-aligned (mono), then "⌘2" in #8C8897 weight 400. When it is the open area, bg rgba(251,191,36,0.07).
   - Up to **3** item cards (buttons, padding 6 8, gap 8, radius 8, bg rgba(251,191,36,0.07), border 1 pt rgba(251,191,36,0.55)): kind icon + two lines: "Developer #1 · approval" (12 pt, weight 600) / "cargo add governor@0.6" (11 pt #D6D3DE, one line, ellipsis). Kind icons: approval `shield-alert`, question `message-circle-question`, held spawn `unplug`, gate `door-open`. Text pattern for the 3 seen: "<agent> · approval" / "<agent> · question" / "<agent> · held". Gate cards' label in the sidebar is not drawn.
   - Overflow line: "1 more in Needs you" (link, padding 0 8) when more than 3.
   - Empty state: the header link becomes a check icon + "Needs you" + the words "nothing waiting"; no cards.
   - Clicking a card opens the item in Needs you / on its agent (target not drawn; the card's content suggests Needs-you).
6. **Work block** (flex column, gap 1): label "Work" (11 pt bold #8C8897, padding 0 6 3), then five items in this order, each height 28, icon + label (#D6D3DE, 12.5 pt) + right-aligned badge (#8C8897 11 pt):

   | Order | Label | Badge shown (live run) | Badge (empty project) |
   |---|---|---|---|
   | 1 | Tasks | 6 (open tasks; "Done" excluded is implied by 6 = 2+3+1) | 0 |
   | 2 | Notes & artifacts | none | none |
   | 3 | Code | "+351" green and "−50" red (run's lines changed) | "clean" |
   | 4 | Workflows | tag "1 to review" (neutral tag, height 18-20; the count of workflows needing review) | same |
   | 5 | Usage | none | none |

   Keyboard hints are not drawn on these items; `SysKeys` and the palette give ⌘3 Tasks, ⌘4 Notes and artifacts, ⌘5 Code, ⌘6 Workflows, ⌘7 Usage.
7. **Crew block** (flex column, gap 1): header row "Crew" (11 pt bold #8C8897) + total count "10" (weight 500) + right-aligned segmented text "Live · Past" (the active word #ECEAF0 weight 600). Live mode lists the tree, one row per agent (height 24, padding 0 6, radius 6, 12 pt): status glyph (14), role icon (14, #8C8897), name, optional amber 6 pt dot (the agent has a waiting item), tokens right-aligned (10.5 pt #8C8897, "412k"). Indentation = depth: padding-left 6 for the top child (Leader #1), 20 for its children, 34 for grandchildren (Tester #1 under Developer #2). The selected agent row has bg #34365A (Developer #2 in DAgent). Rows in the live run: Leader #1 (idle, 412k, amber dot), Planner #1 (done 96k), Explorer #1 (done 58k), Developer #1 (needs approval, 206k, amber dot), Developer #2 (running, 288k), Tester #1 (paused, 74k, nested), Reviewer #1 (queued, 0), WebSearch #1 (running, 31k), WebChrome #1 (error, 22k). Empty: a dashed box (1 pt dashed #34313D, padding 10) with "Agents Master starts line up here, nested under whoever started them." and count 0.
   - **Past mode** (DPast): list grouped by outcome with small group labels "Interrupted · 1", "Finished · 3", "Stopped · 1", "Failed · 1" (group header padding 5 6 1); rows show glyph, name, and the start time at the right instead of tokens ("Fri 4 Dec 18:12", "21:57").
   - In DMasterStates the Crew shows other statuses (Leader #1, Developer #2, Tester #1 interrupted; Explorer #2 held with amber dot and "0"; Developer #1 stopped 206k) while the count stays 10.
8. **Spacer** (flex 1).
9. **Footer** (row gap 4, top border 1 pt #26242D, padding-top): icon buttons 32x30 radius 7: "Roles (⌘8)" icon users, "Tool servers (⌘9)" icon plug, "Settings (⌘,)" icon sliders-horizontal; then right-aligned the billing-guard indicator: shield-check + "Billing guard" in #4ADE80 11 pt, tooltip "Billing guard: passed on personal and work". Active footer item: bg #34365A. Failure state (red, names the account and reason) is described in text on DSettings only: "its agents stay queued, the sidebar shield turns red, and a notice names the account and the reason".

#### 1.2.1 Status shapes (as drawn; the glyph spec is `Statuses`/`Glyph`)
14x14 box, centred shape: Running = 8 pt green disc #4ADE80 with 3 pt halo rgba(74,222,128,0.22); Idle = 6 pt ring #94A3B8; Done = check mark #7FB9A0; Needs approval = 8 pt rotated square (diamond) #FBBF24; Paused = two bars #A78BFA; Queued = dashed ring #8B95A5; Starting = ring #4ADE80; Error = triangle #F87171; Interrupted = half-disc (10x5 dome) #F472B6; Held = 6 pt rounded square outline #FB923C; Stopped = 8 pt square #64748B.

### 1.3 Centre column on the Master screens (DMaster, DMasterEmpty, DMasterStates, DAgent)
Flex column, in order:

1. **Header** (`header`), height 54, padding 0 14 0 18, gap 10, bottom border #26242D:
   - tile 30x30 with bot icon;
   - title block: line 1 "Master" (15 pt bold) + status glyph + status word in the status colour (12 pt weight 500: "Running", "Idle", "Interrupted"); line 2 one-line "now" (12 pt #A6A2B0, ellipsis): "Watching Leader #1 · Developer #2 is editing src/limits/store.rs"; empty: "Ready for your first message"; interrupted: "Metal quit at 23:48 yesterday during Master's turn";
   - model chip (padding 2x7, border #34313D, radius 6, 11 pt #A6A2B0): "opus · high · personal" (model · effort · account);
   - icon buttons 28x28: "Pause Master" (pause), "Interrupt Master (⌘.)" (circle-slash), "Toggle run panel (⌥⌘0)" (panel-right). There is no Stop for Master and no Resume state drawn.
2. **Notices** (optional, stacked, `flex none`, padding 12 18, gap 8, bottom border): see DMasterStates (section 3).
3. **Needs-you tray** (optional): grid of 2 equal columns, padding 12 18, gap 12, bg #16151A, bottom border #26242D. Each cell is a Needs-you card; one per waiting item. Seen: approval and question. Approval card: row 1: status glyph + agent link + "wants approval" + spacer + "waiting 2m 10s" (live timer); the call in a code block `Bash(cargo add governor@0.6 --features dashmap)`; one-line reason "Developer pre-approves `cargo build *`, `cargo test *` and `git *`. Adding a dependency isn't on that list."; buttons: **Allow once** (amber, with "⌘↵" hint), **Always for Developer** (secondary), spacer, **Deny** (outlined #34313D). Question card: glyph + "Leader #1" link + "asks you" + spacer + "5m 02s"; markdown text "Requests without an API key: limit them per IP (60/min), or reject them with **401**?"; textarea (2 rows, placeholder "Your answer… long answers are fine. ⌘↵ sends"); no Send button is drawn. Held-spawn and gate cards exist only on the full Needs-you screen. How the tray lays out 3+ items is not shown.
4. **Conversation** (flex 1, padding 16 18, gap 14, 13.5 pt): see 1.4.
5. **Composer** (padding 0 18 16): box padding 10 12, gap 8, bg #1D1C22, border 1 pt #34313D, radius 14; textarea (3 rows, 13.5 pt, no border, placeholder "Reply to Master…"); footer row: hint "⌘↵ send · ↵ new line · @ mention an agent · ⌘L focus" (11 pt #8C8897), spacer, primary **Send** button (28 high, arrow-up icon). Empty project placeholder: "e.g. Add per-key rate limiting to the public API, counters in Redis, with tests…". Interrupted state placeholder: "Send a message to continue Master's turn…".

### 1.4 Conversation content (Master)
- User message: right-side bubble, max width 520, bg #2A2B45, radius 14 14 4 14, padding 9x13, label "You · 21:52" (11 pt #8C8897), markdown with inline code chips.
- Master message: no bubble, max width 620, label "Master · 21:53" (11 pt #8C8897), markdown (numbered list, inline code, agent links, account names as code chips e.g. `work`).
- Tool-call summary lines: "↳ read_file docs/api.md", "↳ spawn_agent Leader #1 · Leader · opus · high" (11.5 pt #A6A2B0, mono for tool name implied).
- Inline error notice (dismissible, max width 620): "WebChrome #1 failed: localhost:8080/docs refused the connection." + button "Open agent" + dismiss.
- System line: "System · 00:02 Explorer #2 is held: tool server `linear` needs sign-in on `work`. It's in Needs you."
- Interrupted marker: a horizontal rule with centred interrupted glyph + "Interrupted · Metal quit at 23:48".
- Waiting row: "↳ ask_agent Tester #1 · "status of limits:: integration run?"" then "↳ waiting for reply …".
- Empty (DMasterEmpty): centred block, padding 0 56: 48x48 tile (bot, 24 pt icon, radius 14), title "What should Master do in harbor?" (24 pt bold, letter-spacing −0.01 em), body "Describe the change you want. Master plans it, starts a Leader and the agents the work needs, and reports back here. Anything that needs you appears above this conversation and in the sidebar, and nowhere else is loud." (14 pt #A6A2B0, max width 540, line-height 1.55), then 4 info chips (height 20, radius 5): "Default account: personal" (icon user), "9 roles · 1 in this project", "4 tool servers connected" (plug), "3 workflows" (workflow).

### 1.5 Page header on the area screens
Same container as 1.3 item 1 (height 54, padding 0 16 0 18, gap 10, bottom border) but: icon tile of the area; title (15 pt bold) + one-line subtitle (12 pt #A6A2B0); flex spacer; then the area's controls (segmented control for its tabs, filter, primary action). There is no model chip and no Pause/Interrupt. Two screens have a "Back to Master ⌘1" ghost button (arrow-left icon) instead; editors and the workflow run/step pages have a 28x28 "Back" icon button (arrow-left) before the tile. Area screens do **not** show the Master chat, the tray or the run panel (only the run strip), see 1.9.

### 1.6 Right panel on the Master screens (`aside`, aria-label "Run panel")
- Width **340** (Run tab). Bg #111015, left border #26242D, overflow hidden. Header row height 54 (46 when shown as a sheet), padding 0 12 0 14, gap 8, bottom border: segmented control with four tabs **Run · Agent · Graph · Timeline** (selected bg #2E2C36), spacer, icon button "Hide run panel (⌥⌘0)" (panel-right). With the Agent tab selected the panel is **430** wide and the header gains an icon button "Open as full view" (maximize-2) before the hide button and the hide button is labelled "Hide panel (⌥⌘0)".
- Body (flex 1, padding 14, gap 14), **Run tab**, top to bottom:
  1. Row: "Run #7 · started 21:52" (11 pt #8C8897) … "14m 20s" (elapsed, mono). Empty: "No run yet" … "—".
  2. 2x2 grid of stat cards (gap 8; label 11 pt #8C8897, value mono 19 pt, sub-line 11 pt #A6A2B0): **Tokens in** "1.71M" / "118k out · 1.32M cached"; **Cost estimate** "≈$11.40" / "API prices · you pay flat"; **Lines changed** "+351" (green) "−50" (red) / "9 files · 3 branches"; **Agents** "10" / "3 running · 1 paused". Empty: 0 / "0 out · 0 cached"; "≈$0.00"; "+0 −0 / no changes yet"; "0 / Master is idle".
  3. **Tokens per minute**: label left, "142k now" right (mono); bar chart 46 high, 16 bars (21:52 to 22:07, one per minute), gap 2, bars #338ced with 3 pt top radius, baseline 1 pt #34313D, tooltip per bar "21:52 · 12k tokens"; under it the start and end times (10 pt mono: "21:52", "22:06").
  4. **Accounts** (label 11 pt bold uppercase #8C8897): one card per account (padding 9x11; the paused one has border rgba(167,139,250,0.45)). Name bold + plan ("Max", "Team") + right "6 running · 0 queued". Rows "5-hour" and "Week": label (44), bar (5 pt), value (110): "62% · 01:10" (percent · reset time), "41% · Mon 09:00". Paused account ("work"): name + paused glyph + "Paused at 5-hour limit"; row: countdown "34:12" (tooltip "Resumes at 22:40:00") + "until 22:40 · 1 queued · 1 paused"; Week row 77% with violet fill; row: secondary small button **Resume now** (play icon) + "Metal never switches accounts".
  5. **Tokens by agent**: 4 rows (largest first, Master excluded): glyph, name (92 wide), bar 6 pt #338ced on #2E2C36 (width relative to the largest), figure right (38 wide): Leader #1 412k (100%), Developer #2 288k (69%), Developer #1 206k (50%), Planner #1 96k (23%).
  6. Empty state only: a green success notice at the bottom "Billing guard passed on both accounts: subscription login, no API key."
- **Agent tab** (DAgent): see section 3.4.
- **Graph and Timeline tabs**: content in the panel is not drawn. The full-width versions are DGraph and DTimeline.
- Collapsed state (run panel hidden): see 1.8 and 1.10. Resize handle: see 1.11.

### 1.7 What is the same on every screen, what changes
| Region | Same | Changes |
|---|---|---|
| Sidebar (252) | All blocks, order, widths, search box, Crew tree, footer, billing-guard indicator | Which item has the active background (Master / Needs you / one Work item / one footer icon / a Crew row); counts, cards and Crew rows are live data; Crew Live or Past; Needs-you empty state; collapsed (1.10) |
| Header (54) | Height, padding, tile + title + subtitle pattern | Everything inside: Master has status, model chip, Pause, Interrupt; each area has its own tabs and actions |
| Run strip (32) | On every screen that has no run panel on screen (all area screens, Graph, Timeline, Needs you, palette backdrop excluded) | Nothing changes between screens (same figures) |
| Right panel | Master screens only | Width 340 / 430; tab content; on area screens an area-specific aside (330 to 400) replaces it, or none |
| Composer / tray | Master screens only | Tray appears only while something waits |

On the area screens no Master chat is on screen: opening an area replaces the centre (DeskMap: "Opening any other area slides it over the centre; Esc or ⌘1 returns to Master").

### 1.8 Run strip (`div`, 32 high)
Shown at the bottom of the centre whenever the run panel is not visible: every area screen at 1360 (DTasks, DNotes, DChanges, DGraph, DNeeds ... DLimits) and every 1000 pt screen. Container: row, height 32, padding 0 10 0 16, gap 16, bg #111015, top border 1 pt #26242D, 11.5 pt #A6A2B0. Items left to right:
1. Master link (goes to Master): status glyph + "Master" bold + "now" text (max width 330, ellipsis: "Watching Leader #1 · Developer #2 editing store.rs") + key chip "⌘1".
2. Spacer.
3. Tokens: "1.71M in · 118k out" (numbers #ECEAF0).
4. Cost and lines: "≈$11.40 est." (tooltip "Estimate at per-token API prices"), "+351" (#4ADE80) "−50" (#F87171).
5. Per account: "personal" + 44x4 bar + "62%"; for a paused account: "work" in #A78BFA, paused glyph, countdown "34:12" (tooltip "Resumes at 22:40:00").
6. Icon button 24x24 "Show run panel (⌥⌘0)" (panel-right).
At 1000 pt the strip drops Master's "now" and the "out" tokens; all other figures stay. The Needs-you count is **not** in the strip; it is in the sidebar (or, with the sidebar hidden, in the header button "N need you").

### 1.9 Where the Master chat goes when an area is open
Not drawn on any area screen. The only routes back are the sidebar "Master" row, ⌘1, the strip's Master link, and the "Back to Master ⌘1" button on Graph/Timeline.

### 1.10 Collapsed panels
- **Sidebar hidden (⌘0, aria "Hide sidebar (⌘0)" / "Show sidebar (⌘0)")**: in NMasterCollapsed the sidebar disappears entirely; the centre header (48 high, padding 0 12 0 14) starts with the three 10 pt dots, then a "Show sidebar (⌘0)" icon button (panel-left) followed by the word "Master", the status glyph, a one-line now ("Watching Leader #1", flex 1), an amber button **"2 need you"** (height 26, padding 0 10, bg #FBBF24 with a 6 pt dark square #1A1300 marker) and the run-panel toggle (28x28 with bg #25242B border #34313D = pressed). `SysComponents2` instead defines a collapsed panel as a **52 pt strip**: toggle button (28x28 bg #25242B border #34313D), a 30 pt amber circle with the count (bg #FBBF24, text #1A1300, weight 800) and status glyphs underneath. The two are not the same (see section 7).
- **Run panel hidden (⌥⌘0)**: the centre gets the run strip (1.8) and nothing else changes. In DeskMap's text the figures instead move into the centre header; the screens show the strip.
- **Narrow auto-collapse (< 1180 pt)**: see 1.11.

### 1.11 Narrowing to 1000 x 600 (canvas note "How layouts narrow (below 1180 pt wide)" plus NMaster, NMasterCollapsed, NTasks, NChanges, NRoles)
- **Sidebar becomes a 56 pt strip** (`nav` aria "Sidebar (compact)", padding 12 0 10, gap 6, bg #111015, right border #26242D), content top to bottom: 3 dots (10 pt, gap 4); amber 32x32 round button with the count (aria "2 items need you (⌘2)", bg #FBBF24); icon buttons 36x32 (radius 7) for Master, Tasks, Notes (aria "Notes"), Code, Workflows, Usage (active = bg #34365A); a 24x1 divider (#26242D); one status glyph per agent in tree order (rows 16 high, tooltip = agent name; 9 glyphs); spacer; icon buttons 36x30 for Roles and Settings. The compact strip has **no Tool servers icon, no project switcher, no search box, no billing-guard indicator, no Crew tokens**.
- **Run panel** stops pushing the centre; it opens as a sheet over the centre (absolute, right 0, top 48 (below the header), bottom 32 (above the strip), width 330, header 46, shadow 0 24px 60px rgba(0,0,0,0.55), z 4), toggled with ⌥⌘0. Default state at 1000 is closed, with the run strip visible.
- **Needs-you tray** shows one card at a time: a row above it "1 of 2 waiting" (11 pt) with icon buttons "Previous" (chevron-left) and "Next (⌘])" (chevron-right) (24x24); the card is full width. Tray padding 10 16, gap 6.
- **Header**: Master keeps status + one-line now; chip shows "opus · high" (no account); buttons the same. Header height stays 54 (48 when the sidebar is hidden).
- **Chat** padding 12 16; composer padding 0 16 10.
- **Three-pane views fold the first pane into a picker above the second**: Code/Changes (NChanges): the 240 pt "Where" list becomes a 32 high select (bg #1D1C22 border #34313D) at the top of the 270 pt file column, text "Project folder · You · main"; the header drops the subtitle and the branch chip, keeps the 4 tabs and a "Push 2" secondary button; Roles (NRoles): the 260 pt role list becomes a 330 pt select "Developer · This project · overrides global" in a row with the "Unsaved" tag and "Remove override…"; the editor gets a 150 pt section index (General, Files and settings, System prompt, Tools, Runs without asking, Orchestration, Tool servers) and the two tabs are named "Roles" and "Matrix"; Effort becomes a select (110 wide); Save becomes a primary "Save ⌘S" button in the header.
- **Task board** scrolls sideways; each column keeps 236 pt wide (gap 10, padding 14 18 18); a 5 pt horizontal scroll indicator (track #25242B, thumb #34313D, 78% wide) sits under the board. The header drops its subtitle and the three owner tabs, and "Add task ⌘N" becomes a 28x28 primary icon button (aria "Add task (⌘N)").
- **Run strip** loses "now" and "out".
- Header subtitles are dropped on all narrow area screens.
- Widths between 1180 and 1360 are not specified (the design only gives the breakpoint).

### 1.12 Panel resize and collapse handles (SysComponents2, also in the brief)
- Gutter between panels: 6 pt wide, cursor col-resize; on hover a 2 pt #A5B4FC line appears 2 pt from the left of the gutter; drag between **200 and 520**; double-click resets to the default width; width snaps to 200 or 520 at the ends (SysMotion). The gutters are not drawn on the full screens; the screens show default widths: sidebar 252, run panel 340, agent panel 430, area asides 320 to 400.
- Collapse buttons: sidebar "Hide sidebar (⌘0)" (panel-left, in the sidebar window row, then "Show sidebar (⌘0)" in the header), run panel "Hide run panel (⌥⌘0)" / "Show run panel (⌥⌘0)" / "Toggle run panel (⌥⌘0)" (panel-right). Each panel remembers width and state per project (brief); how it is stored is not specified.

### 1.13 Empty, error and paused shell states
- **New project (DMasterEmpty)**: Master Idle; no tray; empty-state conversation; Needs you "nothing waiting"; Tasks 0; Code "clean"; Crew 0 with dashed hint; run panel zeros; green notice for the billing guard.
- **Interrupted, error, paused account (DMasterStates)**: three stacked notices at the top of the centre (section 3.3).
- **Error status**: status glyph = triangle in #F87171; background errors are notices (dismissible), not a status bar.
- **Paused account**: violet; shows in the run panel account card, the strip, the Crew/agent states (Paused), and as a notice.

---

## 2. Navigation map (DeskMap, plus what the screens add)

### 2.1 Always present (DeskMap "always" cards)
- **Sidebar · ⌘0**: project switcher, ⌘K, the Needs-you list (every waiting item, newest first), the Crew tree with tokens, then Work areas and Setup icons. Collapsed: a 52 pt strip of status glyphs with the Needs-you count on top (screens show 56 pt: section 1.11).
- **Master · the centre, always**: the conversation is home. Waiting items are pinned in a tray above it until answered; errors land in the stream as dismissible notices. Opening any other area slides it over the centre; Esc or ⌘1 returns to Master.
- **Run panel · ⌥⌘0**: tabs Run · Agent · Graph · Timeline: live tokens, ≈ cost est., lines, accounts with pause countdown and Resume. Collapsed, the figures move into the centre header (screens: the run strip).

### 2.2 The twelve areas (DeskMap cards)
| Area (card title) | Where / shortcut on the card | What lives in it (card text) |
|---|---|---|
| Master | centre · ⌘1 | Chat: messages, markdown replies, tool-call lines, errors; status and "now" in the header; three-line box that grows, ⌘↵ sends, @ mentions an agent; waiting tray above the chat; interrupted-by-quit note, sending continues |
| Crew & agent | sidebar + Agent tab | Crew tree (status glyph, name, tokens, Needs-you dot); click opens the Agent tab: fields, figures, activity, Task; Pause/Resume, Interrupt, Stop…, message box; its waiting item answered in place; past agents: filter at the foot of Crew |
| Graph & Timeline | Run panel tabs · ⌘⇧G / ⌘⇧T on the card (SysKeys: ⌃⌘G / ⌃⌘T) | small in the panel; ⤢ pops either out over the centre; Graph: spawn and peer links, counts, zoom, fit, Open / All; Timeline: kinds with counts, busiest pairs; loop-guard figures and link to Limits |
| Needs you | sidebar · ⌘I on the card (SysKeys and the screens: ⌘2) | approvals, questions, held spawns, gates as cards; each answers in place and links to its agent or run; full list with the last 20 resolved and outcomes; Dock badge and Mac notifications |
| Tasks | Work · ⌘2 on the card (screens/SysKeys: ⌘3) | board To do · Doing · Blocked · Done with counts; drag between columns, add, edit, remove; owner and the agent's note on each card; Clear done… asks first |
| Notes & artifacts | Work · ⌘3 on the card (⌘4) | Shared notes · Role notes · Artifacts; note: readers, edit, changed-meanwhile choice; history 50 versions, diffs, Restore in editor; artifact: content, size, maker, readers, Remove… |
| Code | Work · ⌘4 on the card (⌘5) | changes by worktree with ± per file and diff; stage hunks, commit, Discard… states the loss; history per branch, commits linked to agents; worktrees: Merge, Remove… · branch, push, pull, PR; code report: lines over time, runs → commits |
| Workflows | Work · ⌘5 on the card (⌘6) | library: this project or global, invalid marked; Needs review count in the sidebar; runs, child runs nested; run as a step graph; step detail and gate; editor as a graph |
| Usage | Work · ⌘6 on the card (⌘7) | live figures by agent, role, account, model; report by day, week, month and by project, role, model, workflow; largest runs and agents; limit pauses; Export CSV |
| Roles | sidebar foot (⌘8) | list with source and load errors, Reload; editor in sections; New · Override here · Remove…; permission matrix as its own tab, editable per cell |
| Tool servers | sidebar foot (⌘9) | state per account, roles using it; Connect, secret to Keychain, Sign out; Test, Reconnect running agents, Edit, Remove…; Add · Import from Claude profiles · Check all |
| Settings & app | ⌘, · menu bar | accounts, billing guard, pausing, default account; limits with a "This project" override, notifications; welcome window, one window per project; ⌘K palette: recent items, kinds, commands |

The shortcuts on the DeskMap cards (⌘I, ⌘2 to ⌘6, ⌘⇧G/T) are the Round 1 numbering; the screens, the palette and `SysKeys` use ⌘1 Master, ⌘2 Needs you, ⌘3 Tasks, ⌘4 Notes and artifacts, ⌘5 Code, ⌘6 Workflows, ⌘7 Usage, ⌘8 Roles, ⌘9 Tool servers, ⌘, Settings. Use the latter.

### 2.3 Every function of the brief and where it lives now
| Brief function | Lives in |
|---|---|
| Welcome window, recent projects, Open Project… | Welcome window (DWelcome); Open Project… ⌘O also in the palette (App group) |
| One window per project, menu bar, shortcuts | Menu bar and shortcuts in `SysKeys`; project switcher at the top of the sidebar; Window menu "one item per open project" |
| Talk to Master, status and "now", multi-line box, empty state, interrupted note | Master (centre): header, conversation, composer, DMasterEmpty, DMasterStates |
| Panels: resize, collapse, remembered; collapsed state shows Master status and waiting items | Sidebar ⌘0, run panel ⌥⌘0, gutters (1.12), collapsed sidebar strip/header button "N need you", run strip (status of Master, accounts, figures) |
| Agents: tree, status, "now" | Sidebar Crew tree (status glyph, name, tokens); Master header "now"; agent "now" in the Agent tab and graph nodes |
| Past agents grouped Interrupted / Finished / Stopped / Failed | Sidebar Crew "Past" mode; DPast list (full screen) |
| Agent fields, activity log, message box | Run panel Agent tab (DAgent); "Open as full view" |
| Pause/Resume, Interrupt, Stop, resume after quit | Agent tab buttons; Master header buttons; DMasterStates notice "Resume all 3"; DPast aside Resume / Stop…; palette commands |
| Run counts (total, running, queued, held, paused, interrupted) | Run panel "Agents 10 · 3 running · 1 paused" card; sidebar Crew count; statuses by glyph. Counts for queued, held, interrupted are not shown as numbers on Run (only running and paused) |
| Agent graph, Open/All, node click, zoom, fit | DGraph (full centre view); panel tab "Graph" |
| Timeline, filters with counts, busiest pairs, loop guard | DTimeline; panel tab "Timeline" |
| Things that need the user (4 kinds), links to agent/run, last 20 resolved, count visible everywhere | Master tray; sidebar Needs-you block (count + 3 cards); Needs you screen (DNeeds, DNeedsEmpty); agent panel (own item); narrow strip count; Dock badge (text on DNeedsEmpty); Mac notifications (DLimits) |
| Task board | Tasks (DTasks, DTasksEdit) |
| Notes: list, one note, edit, conflict, history, restore | Notes & artifacts → Shared notes (DNotes, DNoteConflict, DNoteHistory). Role notes tab: no screen |
| Artifacts | Notes & artifacts → Artifacts (DArtifact) |
| Worktrees (Merge, Remove) | Code → Worktrees (DWorktrees) |
| Git: changes, history, stage, commit, discard, branches, remote, PR | Code → Changes (DChanges), History (DHistory) |
| Code changes: live figures; history and report | Live: sidebar Code badge, run panel Lines card, run strip, agent panel Lines card, graph nodes; report: Code → Report (DCodeReport) |
| Workflows: library, review, runs, one run, one step, editor | Workflows (DWfLibrary, DWfRun, DWfStep, DWfEditor); review count in sidebar badge "1 to review" |
| Roles list, editor, new / override / remove, permission matrix | Roles (DRoles), Roles → Permission matrix (DMatrix) |
| Tool servers: list, one server, add/edit, import, check all | Tool servers (DServers, DServerEdit, DServerImport) |
| Accounts, usage, billing guard, pausing, resume now | Settings → Accounts (DSettings); run panel Accounts; strip; sidebar billing-guard indicator |
| Limits (global + project override) and Mac notifications | Settings → Limits (DLimits) incl. notification switches |
| Usage and cost: live figures, report, export | Run panel and strip (live); Usage (DUsage) incl. Export CSV |
| Search and commands | Palette (DPalette), sidebar search box, ⌘K |
| Shared patterns (status, scope wording, unsaved, changed on disk, destructive confirm, errors, empty states, links, time) | `Statuses`, `SysComponents2`; applied on DTasksEdit, DNoteConflict, DWfEditor, DWorktrees, DArtifact, DMasterStates etc. |

---

## 3. Screens (page r2), one section each

Each section: **Purpose**, **Layout**, **Content**, **Controls**, **States**, **Code**. "Shell" means section 1 applies unchanged (252 sidebar, header 54, run strip 32 unless stated).

### 3.1 Master — live run (DMaster, 1360x860)
- **Purpose**: home screen during a run; the conversation with Master with the run panel on the right.
- **Layout**: sidebar 252 | centre (header 54, tray, conversation, composer) | run panel 340. No run strip. Nav: Master row active.
- **Content**: exactly sections 1.2 to 1.6 with the live values: Needs you 2 (Developer #1 approval `cargo add governor@0.6`; Leader #1 question "No API key: per IP or reject?"); Tasks 6; Code +351 −50; Workflows "1 to review"; Crew 10; Master Running "Watching Leader #1 · Developer #2 is editing src/limits/store.rs", chip "opus · high · personal"; tray with the approval and the question; conversation: You 21:52 (rate-limiting request), Master 21:53 (plan 1 to 3 run by Leader #1, two tool lines), Master 22:02 (work reached its 5-hour limit; Tester #1 paused, Reviewer #1 queued; "I won't switch accounts. They resume at 22:40, or resume `work` now from the run panel."), error notice WebChrome #1 failed; run panel Run tab as in 1.6.
- **Controls**: Allow once ⌘↵, Always for Developer, Deny; answer textarea (⌘↵ sends); Send; Pause Master; Interrupt Master ⌘.; Toggle run panel ⌥⌘0; notice "Open agent", dismiss; every agent name is a link; account "Resume now"; tab switch Run/Agent/Graph/Timeline.
- **States shown**: busy, two waiting items, one error notice, one paused account (violet).
- **Code**: replaces `view.rs` `render_master` (fixed 320 pt right chat), `render_toolbar`, `render_status_bar`, `render_sidebar`; restructure.

### 3.2 Master — new project, nothing running (DMasterEmpty)
- **Purpose**: first run in a project.
- **Layout**: as 3.1 without tray; conversation area replaced by the centred empty state (1.4).
- **Content/differences**: Master "Idle" with glyph, "Ready for your first message"; sidebar Needs you "nothing waiting" with check icon, Tasks 0, Code "clean", Workflows still "1 to review", Crew 0 with the dashed hint; composer placeholder "e.g. Add per-key rate limiting…"; run panel "No run yet", zeros, accounts personal Max "0 running" 4% / 22%, work Team "0 running" 18% (23:30) / 30%; Tokens per minute shows 16 flat 2% bars titled "3k tokens" (a placeholder floor: see section 7); green notice "Billing guard passed on both accounts: subscription login, no API key."
- **Code**: `view.rs` empty state replaced; restyle + restructure.

### 3.3 Master — interrupted, error, paused account (DMasterStates)
- **Purpose**: shows the three notice kinds and the app-closed continuation.
- **Layout**: shell with run panel; no tray (even though the sidebar still shows 1 waiting item); notices container (padding 12 18, gap 8, bottom border) holds three notices:
  1. **Info (interrupted)**: "Master was interrupted when Metal quit (Sun 6 Dec 23:48). Sending a message continues its turn where it stopped. Leader #1, Developer #2 and Tester #1 were interrupted too." Buttons: "Resume all 3" (play icon), "Review in Crew" (ghost), dismiss.
  2. **Error**: "Background process: `git worktree add .metal/worktrees/dev-3` failed — branch `agent/dev-3-docs` already exists. Explorer #2 was not started." Buttons: "Open Code", "Copy details" (copy icon), dismiss.
  3. **Paused (violet)**: "`work` is paused at its weekly limit until Mon 09:00. 2 agents on `work` stay queued; Metal won't move them to `personal`." Buttons: "Resume work now", dismiss.
- **Content**: header Master "Interrupted" (glyph half-disc, #F472B6 word) "Metal quit at 23:48 yesterday during Master's turn"; conversation: Master 23:41 message, tool line "↳ ask_agent Tester #1 · "status of limits:: integration run?"" and "↳ waiting for reply …", an interrupted divider "Interrupted · Metal quit at 23:48", System 00:02 line about Explorer #2 held. Composer holds draft text "Carry on. Skip the docs page for now, I'll write it." with placeholder "Send a message to continue Master's turn…". Sidebar Needs you 1 (Developer #1 approval); Crew rows as in 1.2 item 7.
- **Code**: notices replace the single status-bar error line in `view.rs`; the interrupted note exists in `render_master` (line 1467 area); restructure.

### 3.4 Agent detail — Developer #2 (DAgent)
- **Purpose**: one agent in the run panel while Master stays in the centre.
- **Layout**: as 3.1 but the right panel is the **Agent tab, 430 wide**; header has no panel-toggle button; Developer #2 row in Crew selected (bg #34365A). Tray and chat unchanged.
- **Panel header**: tabs Run · **Agent** · Graph · Timeline; icon buttons "Open as full view" (maximize-2) and "Hide panel (⌥⌘0)". aria-label of the aside "Agent Developer #2".
- **Panel body** (padding 14, gap 12):
  1. Row: glyph + "Developer #2" + "Running"; spacer; small buttons **Pause** (pause icon), icon button "Interrupt current turn (⌘.)" (circle-slash), destructive **Stop…** (circle-stop).
  2. Line: "**Developer** role · sonnet · high · personal · started by **Leader #1** at 21:57 · depth 2" (role and parent are links).
  3. "now": pencil icon "Editing `src/limits/store.rs` — INCR + EXPIRE in one MULTI".
  4. 4 stat cards in a row (gap 6, padding 8x10): **Tokens** "288k" / "262k in · 26k out"; **Cost est.** "≈$2.61" / "API prices"; **Lines** "+214 −38" / "4 files"; **Limit share** "9%" / "personal 5-h".
  5. Definition list (label column 70): **Branch** `agent/dev-2-redis-store` "from main · own worktree"; **Folder** `.metal/worktrees/dev-2`; **Workflow** "none — started directly by Leader #1"; **Tools** "Read, Edit, Write, Grep, Glob, Bash, write_note, read_note, ask_agent, ask_user +3".
  6. Underlined tabs: **Activity** (active) · **Task** · **Changes +214 −38**. Only Activity is drawn.
  7. Activity log (gap 8): rows of time (56, mono "21:58:04"), kind tag (44 wide, border; the "message" tag is accent) and text. Kinds shown: message ("From Leader #1: build the Redis store behind `trait CounterStore`; Developer #1 owns the middleware."), tool ("Read src/limits/mod.rs", "write_note notes/dev-conventions.md", "Edit src/limits/store.rs +88 −12"), says ("Using one MULTI so the counter and its expiry can't drift apart."), turn ("Turn 6 · 41k tokens · 1m 12s"). The kinds result, system, error are not drawn.
  8. Message box: textarea 2 rows, placeholder "Message Developer #2 directly… (⌘↵ sends)", 32x32 send icon button (aria "Send to Developer #2").
- **States**: a waiting item of the shown agent is "answerable right there" per the brief, but Developer #2 has none; only DPast's aside shows a held card (3.5). Where an approval would sit inside the Agent tab is not specified.
- **Code**: replaces `render_detail` (`view.rs` 1038) and the Agents tree/detail split; restructure; figures new.

### 3.5 Crew — past, interrupted and held agents (DPast)
- **Purpose**: full-width list of agents that are no longer running.
- **Layout**: sidebar in Past mode | centre | aside 400 (padding 16, bg #111015). No run panel; run strip present. Header: tile `users`, title "Crew · past agents", subtitle "Agents of this project that are no longer running, newest first", segmented control **Live 10 / Past 6** (Past active), ghost button "Filter" (filter icon). Nav: Master row stays active-looking (Past agent row selected in the sidebar).
- **List** (padding 6 18): groups with a glyph label and count: **Interrupted 1**, **Finished 3**, **Stopped 1**, **Failed 1**. Row: height 36, grid columns 140 / 100 / 1fr / 120 / 60 / 56 (name with glyph, role, last note, start time, tokens, lines), bg #1D1C22 border #26242D (selected: bg #34365A border rgba(165,180,252,0.5)). Rows: Developer #3 · Developer · "Metal quit mid-turn · branch agent/dev-3-docs" · Fri 4 Dec 18:12 · 91k · +40; Planner #1 · "Handed plan.md to Leader #1" · 21:57 · 96k; Explorer #1 · "Mapped tower layers in src/http/" · 21:55 · 58k; Reviewer #2 · "Approved agent/dev-1-pagination" · Fri 4 Dec 17:40 · 133k; Tester #2 · "Stopped by you after 3 failed runs" · Thu 3 Dec 11:05 · 210k; WebChrome #1 · "localhost:8080/docs refused the connection" · 22:03 · 22k.
- **Aside** (selected Developer #3): glyph + "Developer #3 · Interrupted · Developer · sonnet · high · work · started by Leader #2 · Fri 4 Dec 17:51"; info notice "Metal quit at 18:12 while this agent was mid-turn. Its worktree and branch are untouched: 1 file with uncommitted changes."; buttons **Resume** (primary, play icon) and destructive **Stop…**; list: Branch `agent/dev-3-docs`; Last turn "Editing `docs/api.md` · +40"; Tokens "91k · ≈$0.84 est.". Then a label "Held agent, for comparison" and a held Needs-you card: glyph held + "Explorer #2 · Held" + "since 00:02 · Needs tool server" + text "`linear`, which is **required** for Explorer and needs sign-in on `work`."; buttons **Connect now** (globe icon, amber), "Start without it", "Cancel spawn" (ghost), link "linear server settings →".
- **States**: interrupted selected; held shown as sample.
- **Code**: the grouped list in `view.rs` `render_tree` (lines 838-844, collapsible groups) → restructure; held card from `render_hold_actions`.

### 3.6 Run graph — zoom and fit (DGraph)
- **Purpose**: who started whom, with message counts, as a pannable canvas.
- **Layout**: sidebar | centre only (no panel); run strip present. Header: tile `network`, title "Run #7 · Graph", subtitle "Who started whom, and how many messages passed on each link", spacer, segmented control **Open agents / All this run**, ghost "Back to Master ⌘1" (arrow-left). Nav: Master row stays highlighted.
- **Canvas** (flex 1, bg #16151A with a 20 pt radial dot grid in #34313D, overflow hidden, panning): tree layout, Master at the top (168 wide), Leader #1 below, children row beneath, grandchild (Tester #1) below Developer #2. Spawn links: 2 pt lines #34313D with orthogonal routing. Peer (message-only) links: 2 pt dashed rgba(165,180,252,0.5). A count badge sits on each link (padding 0 6, bg #1D1C22, border #34313D, radius 8, 10 pt): 6, 2, 2, 4, 11, 1, 2, 2, 3 and a dashed accent badge "5 peer".
- **Nodes** (bg #1D1C22, border #34313D, radius 10, padding 7x9, width 150 to 170): line 1 glyph + name (+ amber "YOU" tag when it waits for the user); line 2 "Status · now" (e.g. "Running · watching Leader #1", "Idle · asking you about API keys", "Approval · cargo add governor@0.6", "Queued · waits for work", "Error · localhost refused", "Paused · work at limit"); line 3 "model · tokens · +lines −lines" (e.g. "sonnet · 288k · +214 −38", "opus · high 640k"). Border colour: amber rgba(251,191,36,0.55) when waiting, red rgba(248,113,113,0.45) for error, #A5B4FC for the selected node (Developer #2), #34313D otherwise. Done nodes (Planner #1, Explorer #1) are compact (150 wide, glyph + name only).
- **Floating controls**: bottom-left legend box (padding 6x10, bg #1D1C22, border #26242D, radius 8): solid line "started", dashed "messages only", then "11 messages on the link · Double-click a node to open it · drag to pan"; bottom-right zoom box: "Zoom out (⌘−)" (minus), "100%" (44 wide), "Zoom in (⌘=)" (plus), a divider, ghost "Fit ⇧⌘0" (scan icon). Selected-node popover (250 wide, padding 10x12, bg #1D1C22 border #26242D radius 10): glyph + "Developer #2", close x, "Links: Leader #1 (11), Tester #1 (3), Developer #1 (5, messages only)", buttons "Open agent" (secondary small) and "Pause" (ghost small).
- **States**: Open agents scope shown; "All this run" not drawn. Zoom 100%.
- **Code**: extends `view/graph.rs` (tree of cards + canvas/PathBuilder edges already exist): restyle; zoom, fit, pan, "Open/All" parity are new function; node figures (tokens, lines) need new data.

### 3.7 Run timeline — filters, pairs, loop guard (DTimeline)
- **Purpose**: every message of the run, who talks most, and loop-guard figures.
- **Layout**: sidebar | centre (list pane flex + aside 330, padding 16, gap 16) | strip. Header: tile `chart-gantt`, "Run #7 · Timeline", subtitle "Every message of this run, newest first", ghost "Back to Master ⌘1".
- **List pane**: row (padding 12 18) with segmented control **All 48 · Spawns 10 · Results 3 · Asks 9 · With you 4 · Memory 6** (the Asks filter also covers replies) and an input "Filter by agent or text" (200 wide); table card (bg #1D1C22, border #26242D) rows height 34, grid 64 / 120 / 14 / 120 / 84 / 1fr = time (mono "22:06:02") + sender, chevron, receiver, kind tag with icon, one-line text. Kind tags: spawn (accent, plus icon), reply and ask (neutral; arrow-up and message-circle-question icons), result (green, check), you (amber, users icon), memory (violet, file-text), artifact (neutral, package). Rows seen (newest first): reply Developer #2 → Leader #1 "Store compiles; MULTI keeps INCR and EXPIRE together."; you Developer #1 → You "Approval: Bash(cargo add governor@0.6 --features dashmap)"; reply WebSearch #1 → Developer #1; ask Developer #1 → WebSearch #1 "Does governor support a keyed limiter without a global lock?"; result WebChrome #1 → Leader #1 "Failed: localhost:8080/docs refused the connection"; you Leader #1 → You "Requests without an API key: per IP, or reject with 401?"; memory Developer #2 → notes "notes/dev-conventions.md — key scheme rl:{key}:{window}"; spawn Leader #1 → Tester #1 "Tester · sonnet · medium · on work"; artifact Planner #1 → Leader #1 "plan.md · 4 steps · 3.1 KB"; spawn Leader #1 → Developer #2 and #1; spawn Master → Leader #1 "Leader · opus · high".
- **Aside**: "Who talks most" (label) with 5 rows: label (176) "Leader #1 ↔ Developer #2", bar 6 pt #338ced (width relative), count (20): 11, 5 (Developer #1 ↔ WebSearch #1), 6 (Master ↔ Leader #1), 4 (Leader #1 ↔ Developer #1), 3 (Developer #2 ↔ Tester #1). "Loop guard · Asks used per agent pair, out of 5 allowed.": rows "Developer #1 → WebSearch #1" bar 60% amber #FBBF24 "3/5"; "Leader #1 → Developer #2" 40% accent "2/5"; "Developer #2 → Tester #1" 20% "1/5". Two cards: "Wait cycles refused · 2 · A waits on B waits on A"; "An ask waits · 10 min · then expires". Link "Change limits in Settings →".
- **Code**: extends `view/timeline.rs` (filters, pair counts, loop guard text exist; per-pair "x/5" list is new, today only the maximum is shown); restyle + restructure.

### 3.8 Needs you — four kinds waiting (DNeeds)
- **Purpose**: full list of what waits for the user, with answers in place, and the resolved history.
- **Layout**: sidebar (Needs-you header active, count 4, 3 cards + "1 more in Needs you") | centre list (padding 16 18, gap 12) | aside 330 (padding 16). Header: tile `inbox`, "Needs you", subtitle "The asking agent waits; everything else keeps working", segmented control **Waiting 4 / Resolved**, ghost "Notification settings" (bell icon). Run strip present.
- **Cards** (amber): 
  1. Approval: as the tray card (3.1).
  2. Question: as the tray card; textarea 3 rows; no send button.
  3. Held spawn (padding 12x14): icon `unplug` "Held spawn · Explorer #2 couldn't start" + "since 00:02"; text "Leader #1 started Explorer #2, which requires tool server `linear`. On `work`, linear says **needs login**."; buttons **Connect now** (globe, amber), "Start without it", "Cancel spawn" (outlined), spacer, link "linear settings".
  4. Gate: icon `door-open` "Gate · release-check #15 · step 4 of 6" + "since 21:40"; quoted gate text in a #25242B box "Approve the changelog before tagging v0.14.0. Reviewer #3 wrote `CHANGELOG.md` (12 entries). Check the breaking-change note about the `X-RateLimit-*` headers."; textarea "Optional note for the run…" (1 row); buttons **Approve** (amber, check) and **Reject** (outlined, x), spacer, ghost "Open run ›".
- **Aside "Last 20 resolved"** ("9 shown"): rows (padding 9 0, bottom border) with outcome tag + agent/run + time, then one line: Allowed once (Developer #2, 21:59, `Bash(redis-cli ping)`); Answered (Leader #1, 21:56, "Use the API key as the limiter key."); Denied (red; Developer #1, 21:54, `Bash(rm -rf target/)`); Connected (Explorer #1, 21:54, "github on personal"); Approved (release-check #14, Fri 4 Dec 16:20, "Gate · "Tag v0.13.2""); Expired (clock icon, neutral; Tester #2, Thu 3 Dec 10:51, "Question unanswered for 10 min"); Cancelled (neutral; WebChrome #2, Thu 3 Dec 10:12, "Held spawn · chrome-devtools"); Started without (neutral; Explorer #4, Wed 2 Dec 15:30, "sentry not connected"); Always for role (green; Tester, Wed 2 Dec 15:02, `Bash(cargo nextest run *)`). Outcome tags: green for allow/answered/connected/approved; red for denied; neutral for expired/cancelled/started without.
- **States**: four kinds waiting; Resolved tab content equals the aside (not drawn separately). Rejected gates and "Rejected" outcome tag are not drawn.
- **Code**: replaces `render_inbox` (`view.rs` 1249) and its action builders (`render_approval_actions`, `render_question_actions`, `render_hold_actions`); restructure; gate card actions exist in `workflows.rs`.

### 3.9 Needs you — nothing waiting (DNeedsEmpty)
- Same shell; header subtitle "Nothing is waiting", tab "Waiting 0"; sidebar block shows check icon + "nothing waiting". Centre: 52x52 dashed (1.5 pt #34313D) tile with the inbox icon, title "Nothing needs you", text "When an agent wants a tool its role doesn't pre-approve, asks you a question, can't start because a tool server isn't connected, or a workflow reaches a gate, it waits here, and the sidebar and the Dock badge show the count." Aside "Last 20 resolved · 9 shown" unchanged.
- **Code**: empty branch of `render_inbox`; restyle.

### 3.10 ⌘K palette — three states (DPalette)
- **Purpose**: search everything and run commands. Shown as three 410 x 560 panels side by side on a full-window scrim (rgba(8,7,10,0.6), z 5, padding 40 30, gap 24) over a Master screen (only its sidebar and header are drawn). Where the single palette sits in the real window is not specified (width 410 only).
- **Panel**: bg #1D1C22, border #34313D, radius (as dialog), `role=dialog` aria "Search and commands". Input row height 50 (search icon, input, "esc" key chip); list (padding 4 8) with group labels (padding 9 8 3, 11 pt #8C8897) and rows height 32 (padding 0 8, gap 9; selected bg #34365A) = icon (or status glyph) + title + secondary text (flex 1, #A6A2B0) + optional key chip; footer row height 32 (top border) with key hints.
- **State 1 "Empty query: recent items"**: group Recent: Developer #1 (glyph needs approval, "agent · needs approval"); plan.md (package, "artifact · Planner #1 · 21:58"); notes/dev-conventions.md (sticky-note... file icon, "shared note · 22:07"); release-check #15 (workflow, "run · waiting at gate"); linear (plug, "tool server · needs login on work"). Group Go to: Master ⌘1; Needs you "2 waiting" ⌘2; Tasks ⌘3; Code ⌘5. Footer "↑↓ move · ↵ open · ⇥ next kind".
- **State 2 "Typed query: grouped by kind"** (query "redis"): Agents (Developer #2 "editing src/limits/store.rs — Redis store"; Tester #1 "integration tests against Redis"); Activity (file-text icon, "Developer #2 · 22:03", "…counter and its expiry can't drift apart" · MULTI"); Notes and artifacts (notes/redis-local-setup.md "Tester #1 · 21:59"; dev-2-store.diff "mentions redis 14×"); Tasks ("Redis counter store behind CounterStore", "Doing"); Code and settings (agent/dev-2-redis-store "+214 −38"; "Tool server postgres-local" "not Redis, but close"). Footer "↑↓ move · ↵ open · ⌘↵ open beside · 9 of 23".
- **State 3 "Command mode: actions"** (prefix ">" and query "stop"): Agents (Stop Developer #2… "asks first, says what is lost" ⇧⌘⌫; Stop WebSearch #1…; Interrupt Developer #2 "ends the current turn only" ⌘.); Runs (Stop release-check #15… "workflow run"; Pause every agent in this run ⌥⌘P); App (Open Project… ⌘O; Hide sidebar ⌘0; Hide run panel ⌥⌘0). Footer "↑↓ move · ↵ run · ⌫ on empty: back to search".
- Kinds searched (brief) vs drawn: agents, activity, notes, artifacts, tasks, branches, tool servers are drawn; workflows/runs (recent only), roles, settings are listed by the brief but have no typed-query sample. Commands drawn: stop, interrupt, pause run, open project, hide sidebar, hide run panel; "start a workflow", "go to an area" are not drawn.
- **Code**: new: no code yet. Needs a search index and action registry (section 6).

### 3.11 Tasks — board, dragging a card (DTasks)
- **Purpose**: four-column task board; agents and the user move tasks.
- **Layout**: sidebar (Tasks active) | centre | strip. Header: tile `square-kanban`, "Tasks", "Agents add and move tasks as they work; you can too", segmented **All owners / Mine / Unassigned**, primary **Add task ⌘N** (plus). Board: row, padding 16 18, gap 12, four equal columns (min-width 0), each bg #111015 border #26242D radius 10 padding 10 gap 8; column header row height 24: name + count: **To do 2**, **Doing 3**, **Blocked 1**, **Done 14** (+ ghost "Clear…" with trash icon in Done).
- **Card** (bg #1D1C22, border #26242D, radius 10, padding 9x10, gap 6): title (12.5 pt) + grip-vertical icon (drag handle); note line with sticky-note icon (agent's note); owner row: status glyph + agent link, spacer, time ("21:58") or "Unassigned". Cards: To do: "Add X-RateLimit-* headers to responses" (note "Starts after governor lands", Developer #1, 21:58), "Load test with k6 at 2× peak" (Unassigned, 21:59). Doing: "Redis counter store behind CounterStore" ("MULTI for INCR + EXPIRE done; adding TTL jitter", Developer #2, 22:03), "Keyed limiter middleware" ("Waiting for approval to add governor", Developer #1, 22:05). Blocked: "Integration tests against Redis" ("work account paused until 22:40", Tester #1 paused glyph, 22:01). Done (newest first): "Pick a limiter crate" (WebSearch #1), "Write plan.md" (Planner #1), "Map the middleware stack in src/http" (Explorer #1), link "11 more · newest 20 kept".
- **Dragging state**: the dragged card "Document limits in docs/api.md" (details "Header names, the 429 body, per-key vs per-IP.", Unassigned 21:56) floats at 250 wide with a tag "Drop in Doing · Esc cancels" (move icon, accent tag); its origin in To do is replaced by a 92 high dashed placeholder (1.5 pt dashed rgba(165,180,252,0.5), bg #2A2B45); the target column (Doing) has bg #2A2B45 and border rgba(165,180,252,0.5) with a 6 pt #A5B4FC insertion bar after the last card. SysMotion: lifted card tilts −1.5° with a large shadow.
- **Narrow**: see 1.11. 
- **Code**: `view/memory.rs` Tab::Tasks (board with column menu to move); becomes its own screen; restyle + restructure; drag and drop is new.

### 3.12 Tasks — edit a task, clear done (DTasksEdit)
- **Layout**: board narrower (padding 16 14 16 18, gap 10) + **edit aside 360** (padding 14 16, gap 12, aria "Edit task"). The selected card ("Document limits in docs/api.md", now in To do column which shows 3) has border #A5B4FC. Blocked column empty: dashed box "Nothing blocked. An agent moves its task here when it can't continue, with a note saying why."
- **Edit form**: title row "Edit task" + amber tag "Unsaved" + close x; **Title** input (value "Document limits in docs/api.md"); **Details (markdown)** textarea ("Header names, the 429 body, per-key vs per-IP. - `X-RateLimit-Limit`, `-Remaining`, `-Reset` - `Retry-After` on 429 - Wait for Leader #1's answer on anonymous calls"); two selects **Owner** ("Unassigned") and **Column** ("To do"); **Note from the agent** (read-only; "No note yet. The owner writes one as it works."); footer: destructive **Remove…** (trash), spacer, **Cancel**, primary **Save ⌘S**.
- **Clear done popover** (absolute, top 44, right 372, z 6; 340 wide dialog): tile trash, title "Clear 14 done tasks?", "They are removed from the board for everyone, agents included. The tasks' notes and owners go with them; nothing in git changes." Buttons Cancel, solid red "Clear 14 tasks". The "Clear…" button in the Done header is the pressed state (bg #25242B border #34313D).
- **Remove task** confirmation is not drawn (only the button).
- **Code**: `memory.rs` task editor; restyle.

### 3.13 Notes — list and one note (DNotes)
- **Layout**: sidebar (Notes & artifacts active) | centre: list 300 (padding 10 gap 2, right border) + note view (padding 16 22 gap 12) | strip. Header: tile `book-open`, "Notes & artifacts", "What agents write for each other. Only agents create notes; you can edit them", segmented **Shared notes 12 / Role notes 7 / Artifacts 9**, input "Filter…" (160).
- **List**: label row "Newest first" + 12; rows (padding 9x10, gap 3, selected bg #34365A with border): path (12.5 pt), "Developer #2 · 22:00" (writer, time), eye icon + reader count at right: notes/dev-conventions.md (Developer #2, 22:00, 3), notes/limits-decisions.md (Leader #1, 21:58, 6), notes/redis-local-setup.md (Tester #1, 21:59, 2), notes/http-layers.md (Explorer #1, 21:55, 4), notes/release-steps.md (Reviewer #3, Fri 4 Dec 16:02, 5), notes/error-codes.md (Developer #4, Thu 3 Dec 09:40, 7), notes/ci-flakes.md (Tester #2, Wed 2 Dec 14:12, 3). Footer hint (info icon): "Notes are created by agents with `write_note`. You can edit, restore or read them here."
- **Note view**: title row: path (bold) + tag "Shared" + spacer + secondary **History 12** (history icon) + primary **Edit ⌘E** (square-pen). "Written by" row: glyph + "Developer #2 at 22:00:58 · version 12 · 1.2 KB". "Read by" chips (padding 2x8 bg #25242B border #26242D with glyph, name, time): Developer #1 22:01, Tester #1 22:02, Leader #1 22:03. Divider. Rendered markdown: "Dev conventions for rate limiting" bullets (Redis keys `rl:{api_key}:{window_start}`, window 60 s; one `MULTI` for `INCR` + `EXPIRE`; never call Redis on the request path without a 50 ms timeout; return `429` with `Retry-After`; body `{"error":"rate_limited"}`; "Open: Anonymous calls: per IP or 401 — Leader #1 asked the user at 22:01").
- **States**: reading. Role notes list and Artifacts tab: Artifacts in 3.16; Role notes not drawn.
- **Code**: `memory.rs` Tab::Shared / Tab::Role (list, viewer); restructure.

### 3.14 Notes — editing, changed meanwhile (DNoteConflict)
- Same list; note pane in edit mode: title + amber tag "Editing · unsaved" (square-pen icon) + **Cancel** + primary **Save ⌘S**; a full-height textarea "Note text" (value is the note markdown). Over it a dialog (aria "Note changed while you were editing", 720 wide, scrim over the centre content): warning tile (triangle-alert), "This note changed while you were editing"; text "Developer #2 saved version 13 at 22:07:14. Both versions changed the `Open` section."; two columns of code boxes (bg #141317): **Yours (unsaved)** (lines "## Open", "+ Anonymous calls: per IP, 60/min.", "+ Decided by me, 22:08.") and **Theirs · Developer #2 saved at 22:07:14** ("## Open", red "- Anonymous calls: per IP or 401 …", "+ TTL jitter: ±5 s on EXPIRE to", "+ spread key expiry."). Buttons: destructive **Overwrite with mine**, spacer, **Keep theirs**, primary **Back to editing**.
- **Code**: `memory.rs` has the editor and conflict (MemoryConflict in protocol); restyle.

### 3.15 Notes — history and diff (DNoteHistory)
- Left pane 280 (instead of the note list): back button "Back to note" (arrow-left) + "History · 13 of 50 kept"; version rows (padding 8x10): "v13" (28) + "Developer #2 · 22:07 · +2 −1"; v12 (selected) Developer #2 22:00 +4 −0; v11 Leader #1 21:58 +1 −1; v10 You 21:57 +3 −2; v9 Developer #2 Fri 4 Dec 17:31 +6 −0; v8 Explorer #3 Fri 4 Dec 16:50 +2 −4; v7 Developer #4 Thu 3 Dec 09:40 +11 −0.
- Right pane: title "notes/dev-conventions.md · v12 by Developer #2 · 22:00:58", segmented **Changes from v11 / Whole text**, primary **Restore in editor** (undo-2 icon); info notice "Restoring opens this version in the editor. Nothing is saved until you press Save, and the current version stays in history."; diff box (padding 6 0, bg #1D1C22 border #26242D): line number (40) + sign + text, added lines green, with context lines; footer "4 lines added, 0 removed. Versions older than the 50 newest are dropped."
- **Code**: `memory.rs` history (`HistoryView`, line diff, `history_list_max_height`) exists; restyle.

### 3.16 Artifacts — one artifact, remove (DArtifact)
- **Layout**: header as 3.13 with **Artifacts 9** active; list 300: rows (padding 9x10, gap 4): package icon + name + kind tag (diff: green; plan: accent; report and other: neutral) and "Developer #2 · 22:06 · 48 KB": dev-2-store.diff, plan.md (Planner #1 21:58 3.1 KB), http-layers-report.md (Explorer #1 21:55 6.4 KB), governor-notes.md (WebSearch #1 22:04 2.2 KB), bench-baseline.json (other; Tester #2 Fri 4 Dec 17:12 18 KB), review-dev-1-pagination.md (Reviewer #2 Fri 4 Dec 17:40 4.0 KB), CHANGELOG-draft.md (other; Reviewer #3 Fri 4 Dec 16:20 2.9 KB).
- **Detail**: name + kind tag, spacer, secondary **Copy** (copy icon), destructive **Remove…**; "Made by" Developer #2 "at 22:06:02 · 48 KB · 1,212 lines · read by Leader #1, Reviewer #1"; content in a diff-styled block ("@@ -1,6 +1,41 @@ src/limits/store.rs", Rust lines; markdown artifacts render as markdown, others plain text, per brief); info notice "Showing the first 400 of 1,212 lines. Long artifacts are cut here to keep the app responsive." + ghost "Open whole file".
- **Remove dialog** (440 wide): "Remove dev-2-store.diff?" "Agents that ask for it by name will get "not found". Leader #1 and Reviewer #1 have read it; what they already read stays in their context. The changes themselves stay on branch `agent/dev-2-redis-store`." Buttons Cancel, solid red **Remove artifact**.
- **Code**: `memory.rs` Tab::Artifacts; restyle; "Open whole file" and "Copy" not in the current app (unverified); the diff-style rendering of a .diff artifact is new.

### 3.17 Code — changes, stage and commit (DChanges)
- **Layout**: sidebar (Code active) | centre: three panes: **Where** 240 | **Files + commit** 300 | **Diff** flex | strip. Header: tile `git-branch`, "Code", "Whose changes are whose: yours in the project folder, each agent's in its own worktree", segmented **Changes / History / Worktrees / Report** (shared by 3.17 to 3.20), branch chip (height 28, padding 0 9, border #34313D: git-branch icon, "main", "↑2 ↓0 origin", chevron-down), ghost **Pull** (download), secondary **Push 2** (upload; the 2 = commits ahead).
- **Where**: label "Where"; rows (padding 9x10): **Project folder** (folder-open) with a 20 pt avatar "Y" "You · main" "+12 −3" (selected); `agent/dev-1-limiter` (git-branch) glyph needs-approval "Developer #1" "+96 −12"; `agent/dev-2-redis-store` glyph running "Developer #2" "+214 −38"; `agent/dev-3-docs` glyph interrupted "Developer #3 · interrupted" "+40".
- **Files + commit**: row "Your changes · main" + ghost "Stage all"; file rows (padding 7x8, gap 8): checkbox (partly checked / checked / unchecked), status letter (M, M, A in 12 wide), path + "+8 −2": `src/http/mod.rs` (partly staged, selected), `Cargo.toml` +1 (staged), `docs/api.md` +3 −1 (unstaged, A). Divider. Commit textarea "Commit message" (value "Wire RateLimitLayer into the public router Limits only /v1/*; health checks stay open."), footer "2 files, 1 hunk staged · as you" + primary **Commit ⌘↵** (git-commit-horizontal). Bottom: destructive **Discard changes…** (undo-2).
- **Diff**: header row "src/http/mod.rs +8 −2" + segmented **Unified / Split** (22 high); hunks: header bar `@@ -14,9 +14,15 @@ pub fn router(state: AppState) -> Router` with small buttons **Stage hunk** (plus) and ghost **Discard hunk…**; lines with two numbers and +/- sign; second hunk `@@ -41,3 +47,5 @@ mod tests`.
- **States**: partial staging shown; the discard confirmation is not drawn (text must state what is lost, per brief); worktree views (an agent's changes) use the same layout (Where selects the worktree); staging in an agent's worktree is not specified.
- **Narrow**: NChanges (1.11).
- **Code**: new: no code yet (worktrees exist in `memory.rs` Tab::Worktrees; `diff view` component exists in the widget kit). Needs git status/diff/stage/commit/discard (section 6).

### 3.18 Code — history, branches and remote (DHistory)
- **Layout**: header as 3.17 with History tab active. Left 250 "Branches" + ghost "New branch" (plus): rows `main` ("You · ↑2 ↓0"), `agent/dev-2-redis-store` (selected; "Developer #2 · +5 on main"), `agent/dev-1-limiter` ("Developer #1 · +2 on main"), `agent/dev-3-docs` ("Developer #3 · +2 · not merged"), `release/0.13` ("You · tag v0.13.2"). Centre (padding 14 18): title "agent/dev-2-redis-store" + "5 commits ahead of main · worktree in use by Developer #2", primary **Open pull request** (git-pull-request). Commit table (card; rows height 44, grid 72 / 1fr / 150 / 120 / 90): short hash (mono) | message + accent tag "run #7" | author (glyph + agent link, or avatar "Y" You) | time | "+14 −3". Rows: a41c9e2 "Add TTL jitter to keep keys from expiring together" (Developer #2, 22:07, +14 −3); 7fd03b1 "RedisStore: INCR + EXPIRE in one MULTI" (22:05, +88 −12); c2e8810 "Rename window_secs to window across limits" (You, 22:04, +6 −6); 19b77aa "Add CounterStore trait and in-memory test store" (22:01, +71 −0); e0a52d4 "Scaffold src/limits module" (21:59, +35 −17); 3b1f6c0 "Merge pagination for /v1/events" (You, Fri 4 Dec 17:52, +212 −40); 88d0e41 "Cursor pagination for /v1/events" (Developer #1, tag "run #6", Fri 4 Dec 17:30, +198 −36).
- **Branch popover** (300 wide, bg #1D1C22 border #34313D, padding 6, opened from the branch chip): input "Switch to branch…"; group Local: `main` (check, "current"), `release/0.13`, `fix/cors-preflight` ("3 days"); divider; "Create branch from main…" (plus); note "Agent branches are switched in their own worktrees, not here."
- **Code**: new: no code yet.

### 3.19 Code — worktrees, remove (DWorktrees)
- **Layout**: header as 3.17 with Worktrees active; table card full width: header row (padding 8x14; grid 1.3fr / 170 / 70 / 1.2fr / 150 / 170) **Branch · Agent · Base · State · Changes** (actions column unlabelled); rows height ~52: `agent/dev-2-redis-store` | glyph running "Developer #2" | main | tags "In use" (accent) "Uncommitted" (amber) "Not merged" (neutral) | "4 files · +214 −38" | **Merge** (secondary small, git-merge, disabled; tooltip "Unavailable while Developer is using it") **Remove…** (destructive small, disabled; tooltip "Unavailable while in use"). `agent/dev-1-limiter` | Developer #1 | main | "In use", "Uncommitted" | "3 files · +96 −12" | disabled likewise. `agent/dev-3-docs` (selected) | Developer #3 interrupted | main | "Uncommitted", "Not merged" | "1 file · +40 · 2 commits" | Merge disabled (tooltip "Commit or discard the uncommitted change first"), Remove… enabled. `agent/dev-1-pagination` | "Developer #1 (run #6)" done | main | green "Merged", "clean" | — | **Remove** (no ellipsis: nothing is lost).
- **Remove dialog** (480 wide, aria "Remove worktree agent/dev-3-docs?"): "This deletes the folder `.metal/worktrees/dev-3` and the branch. **You will lose:** • uncommitted changes to `docs/api.md` (+40 lines) • 2 commits not merged into main: "Document 429 responses", "Add limits table"". Buttons Cancel, solid red **Remove worktree and branch**.
- **Code**: extends `memory.rs` Tab::Worktrees (branch, agent, base, state, ahead, dirty, merge, remove with `force` exist in the protocol: `worktree.merge`, `worktree.remove`); restyle; "4 files · +214 −38" and the listing of lost commits need new data.

### 3.20 Code — lines changed report (DCodeReport)
- **Layout**: header as 3.17 with Report active. Body grid 1.6fr / 1fr (padding 16 18, gap 14). Left card: "Lines changed · last 7 days" + segmented **Day / Week / Month** + select (project "harbor", 130 wide); legend "Added 2,721" (green square) "Removed 840" (red square) "Bars above the line add, below remove · hover for exact figures"; diverging bar chart 190 high, 7 columns (Tue 1 to Mon 7) gap 6: green bars above a 2 pt baseline (#34313D), red below at 0.6 scale; tooltips "Tue 1: +420 −130" … "Mon 7: +351 −50" (Wed +610 −220, Thu +280 −90, Fri +940 −310, Sat +1 −0, Sun +120 −40); x labels. Right column cards: **By role · 7 days** bars: Developer +2,210 −640 (#338ced), Tester +320 −90 (#e76624), You +151 −84 (#00a888), Reviewer +40 −26 (#d28e05); **Live · this run** (run #7): Developer #2 +214 −38, Developer #1 +96 −12, Tester #1 +41 −0 (all #338ced) and a line "Branches: dev-2-redis-store +214 −38 · dev-1-limiter +96 −12 · main (you) +12 −3"; **Runs and the commits they produced** (row height 34, grid 20 / 130 / 1fr / 130 / 150 / 100): run #7 "Rate limiting" today 21:52 "4 commits" +351 −50; run #6 "Cursor pagination" Fri 4 Dec 16:05 "6 commits · merged" +1,140 −402; release-check #14 "Workflow" Fri 4 Dec 15:30 "1 commit · tag v0.13.2" +38 −4; run #5 "CORS preflight fix" Thu 3 Dec 10:10 "2 commits · not merged" +96 −21.
- Not drawn: Week and Month states; by-agent history (only the live run is by agent); by project beyond the project select.
- **Code**: new: no code yet.

### 3.21 Workflows — library and review (DWfLibrary)
- **Layout**: sidebar (Workflows active; badge "1 to review") | centre list (padding 16 18, gap 8) | aside 320 "Runs · live and recent" (padding 14 10, bg #111015). Header: tile `workflow`, "Workflows", "Saved sequences of steps: agents, gates and other workflows", segmented **Library 6 / Runs 2 live**, primary **New workflow** (plus).
- **Review card** (top, bg #1D1C22, border rgba(165,180,252,0.5), padding 12x14): tags "Needs review · dep-bump" (accent, eye icon), "This project" (folder-open); text "changed by Leader #1 at 21:40 · can't run until you approve"; diff box (bg #141317): "+ step 3 · Tester · "Run cargo deny check and fail on new advisories"" and "~ step 2 · prompt: "bump patch versions only" → "bump patch and minor versions""; buttons **Approve** (primary, check), **Approve and run** (secondary, play), spacer, destructive **Reject…** (x) with the note "Reject puts back the version you approved on Thu 3 Dec".
- Label "Library · this project and global". **Workflow cards** (padding 10x12): row: name (bold) + scope tag ("This project" with folder-open, "Global" with globe) + description + status fragment ("#15 waiting at gate", "#3 running · step 2 of 5", "#8 running in feature-branch #3", "#22 done Fri 4 Dec", "never run") + secondary small **Run…** (play) + icon buttons "Edit" (square-pen), "Duplicate" (copy), "More: Remove…" (ellipsis). Second row: step chips (bot icon for agent steps, door-open for gates, workflow for nested) joined by chevrons: release-check: Collect › Changelog › Review ×n › Approve (gate) › Tag; feature-branch: Plan › Develop › Review › Test › pr-open (workflow); dep-bump: Bump › Test › cargo deny; pr-open: Describe › Open PR; docs-sync: Scan › Fix. The release-check card is expanded to start a run: dashed top border, input "What should this run work on?" (value "v0.14.0 — rate limiting"), primary **Start run ⌘↵** (play), ghost Cancel.
- **Invalid file** card (border rgba(248,113,113,0.45)): triangle-alert + "nightly-audit.yaml" + red tag "Invalid" + "Line 14: unknown key `for_each_form`. Did you mean `for_each_from`?" + ghost **Open file** + destructive small **Remove…**.
- **Runs aside** rows (padding 8x10): glyph + "release-check #15" + amber tag "needs you" + "step 4 of 6 · waiting at gate" + "You · 21:30"; feature-branch #3 (running, "step 2 of 5 · Develop", "Leader #2 · 21:44"); child run "↳ dep-bump #8" indented 28 ("step 1 of 3 · Bump", "feature-branch #3"); release-check #14 (done "done in 41m", "You · Fri 4 Dec 15:30"); nightly-audit #2 (error "failed at step 2", "Schedule · Fri 4 Dec 03:00"); feature-branch #2 (stopped "stopped by you", Thu 3 Dec 10:10); docs-sync #1 (interrupted "interrupted when Metal quit", Wed 2 Dec 18:40).
- **Code**: `view/workflows.rs` (library, runs, review, start) → restructure (the existing list view becomes cards + runs aside); step-chip row and nested rows restyle.

### 3.22 Workflows — one run at a gate (DWfRun)
- **Layout**: no aside; centre: step-graph canvas (height 270, border #26242D, overflow visible) + lower area (padding 14 18, gap 14). Header: "Back" (arrow-left), tile `workflow`, title "release-check #15", subtitle "Started by you at 21:30 · 36m 12s · step 4 of 6", spacer, ghost **Pause** (pause), destructive **Stop…** (circle-stop), secondary **Add step** (plus).
- **Graph**: step cards (width 190; 160 for the last; padding 8x10; bg #1D1C22 border #34313D radius 10): row "1" + icon + title; row status glyph + state text; line of detail. Steps: 1 Collect changes (Done · 2m 10s; "Explorer · since tag v0.13.2"); 2 Write changelog (Done · 6m 02s; "Reviewer #3 · CHANGELOG.md"); 3 Review per crate (Running · 3 of 4 items; "Reviewer · for each crate from 1") with a 4-segment progress bar (3 filled #7FB9A0, 1 #2E2C36); 4 Approve changelog (gate; amber border; "Waiting at gate"; "needs you since 21:40"); 5 Tag and push (Not started, hollow ring #8C8997; "Developer · works in worktree of 1"); 2b Bench limits (Skipped, chevron; "only when crates/limits changed"). Connectors 2 pt #34313D.
- **Step menu popover** (210 wide, padding 5): Edit step… ↵ (selected), Add a gate before, Add step after, Remove step… ⌫, note "Only steps that haven't started can change."
- **Lower area**: 4 figure cards: **Progress** "3 / 6" steps done; **Running for** "36m 12s" since 21:30; **Tokens** "612k" "≈$4.90 est."; **Lines** "+38 −4" "CHANGELOG.md". Then two columns: the gate card (amber, as in Needs you: "Step 4 · Approve changelog", tag "Waiting at gate", since 21:40, gate text, textarea "Optional note…", **Approve** amber, **Reject**) and **Changes to this run** (5): 22:05 You added step 2b "Bench limits" after step 2; 21:52 Reviewer #3 finished step 2 · CHANGELOG.md, 12 entries; 21:46 You paused the run; 21:47 You resumed the run; 21:30 You started the run with "v0.14.0 — rate limiting".
- **Code**: `workflows.rs` run view (steps as a list/cards, Pause/Resume/Stop, Add step, change log) → restructure to a graph; tokens/cost/lines new.

### 3.23 Workflows — one step (DWfStep)
- Same header and graph as 3.22 with step 3 selected (border #A5B4FC). Below (padding 14 18, gap 14): left card (flex 1.2): "3 · Review per crate" + glyph "Running · 3 of 4" + secondary small **Pause step**; definition list (label column 120): Kind "Agent · Reviewer role"; Depends on "2 · Write changelog"; For each item from "1 · result field `crates` (4 items)"; Runs in "the worktree of step 1 · `wf/release-check-15`". "Items" table (rows height 32, grid 120 / 20 / 1fr / 110 / 60): harbor-http Done "Approved" Reviewer #4 3m 40s; harbor-store Done "Approved with 2 nits" Reviewer #5 4m 12s; harbor-cli Done "Approved" Reviewer #6 1m 58s; harbor-limits Running "Reviewing src/limits/store.rs" Reviewer #7 2m 31s. Right card (flex 1): "Prompt" (box #25242B: "Review the changes in {item} since `v0.13.2`. Approve, or list blocking issues with file and line. Keep nits separate."), "Note from the agents" ("harbor-store: two nits on naming, not blocking. harbor-limits still in review."), "Result" ("Appears when all 4 items finish.").
- A step that has not started (edit/remove/add gate) uses the popover in 3.22; a gate step approve/reject is in the run card; editing a step form is not drawn on this page.
- **Code**: `workflows.rs` step detail; restyle + restructure.

### 3.24 Workflows — editor, unsaved and changed on disk (DWfEditor)
- **Layout**: header: Back, tile, title "Edit workflow · release-check", subtitle "Steps are a graph: drag from a step's right edge to make another depend on it", spacer, amber tag **Unsaved**, **Cancel**, primary **Save ⌘S**. Then a warning notice (changed on disk): "release-check.yaml changed on disk while you were editing (21:50, by Leader #1: added a step "Notify #releases")." with buttons **Keep my version**, **Load the file's version**, **Compare**, dismiss. Then a row (padding 12 18 0, gap 14): **Name** input (220), **Saved in** segmented **This project / Global**, **Description** input (420). Then canvas + aside 380.
- **Canvas** (border #26242D, drag to pan, "⇧⌘0 fit"): step cards (190) with a hollow state ring: 1 Collect changes "Agent · Explorer" "since the last tag"; 2 Write changelog "Agent · Reviewer" "after 1"; 3 Review per crate (selected) "Agent · Reviewer · ×n" "for each crate from 1"; 2b Bench limits "Agent · Tester" "after 2"; buttons "Add step", "Add gate", "Add workflow"; caption "4 of 6 steps shown · drag to pan · ⇧⌘0 fit".
- **Step form aside** (380, padding 14 16, gap 11): "Step 3" + destructive small **Remove step…**; **Kind** segmented Agent / Gate / Workflow; **Title** "Review per crate"; **Role** select "Reviewer" + **Works in the worktree of** select "1 · Collect changes"; **Prompt** textarea ("Review the changes in {item} since {last_tag}. Approve, or list blocking issues with file and line. Keep nits separate."); **Depends on** chip "2 · Write changelog" (x) + ghost "Add"; **For each item from** select "1 · result field "crates"". Gate and workflow forms (gate text, workflow picker) are not drawn.
- Not drawn: the "leave with unsaved changes" dialog (see `SysComponents2`), the Compare view.
- **Code**: `view/workflow_editor.rs` (row of cards with Move left/right; draft held in the app; same rules as run edits) → restructure to graph; the on-disk-change handling exists in principle (conflict) but its UI is new.

### 3.25 Usage and cost report (DUsage)
- **Layout**: sidebar (Usage active) | centre (padding 14 18, gap 12) | strip. Header: tile `chart-column`, "Usage", "Every cost here is an estimate at per-token API prices. Your subscriptions are flat-fee; nothing is billed per token", segmented **Day / Week / Month**, select "Last 14 days", select "All projects", secondary **Export CSV** (download).
- **Row 1**: five stat cards: Tokens in "48.2M" "14 days · 61% cached"; Tokens out "3.9M" "8.1% of in"; Cached "29.4M" "read from cache"; Cost estimate "≈$412" "at API prices · not billed"; Limit pauses "3" "work ×2 · personal ×1".
- **Row 2**: left card (flex 1.25) "Tokens per day by account · in + out, millions": stacked columns for 14 days (24 Nov to 7 Dec; x labels 24..30, 1..7), 150 high, colours personal #338ced (31.6M) and work #e76624 (20.5M) with a legend; right card (flex 1) "5-hour limit use · today" with segmented **5-hour / Week**, legend "personal 62%", "work 100% · paused", SVG line chart 470x150 (12:00 to 22:06): personal line #338ced, work line #e76624, dashed red limit line (top, label "limit"), violet shaded band from 22:01 (rgba(167,139,250,0.08)), dot and label "work paused 22:01" (#A78BFA); x labels 12:00, 17:00, 22:06.
- **Row 3**: left card (1.25) "Largest runs and agents" (rows height 30, grid 130 / 120 / 1fr / 50 / 44): run #6 harbor "Cursor pagination" 9.1M ≈$78; run #7 harbor "Rate limiting · live" 1.8M ≈$11; feature-branch #2 tidepool "Search index rebuild" 6.4M ≈$52; Developer #1 "harbor · run #6" "largest agent" 3.2M ≈$29. Right card (1): "Breakdown" with select "by role" (dimensions beyond role: account, model, workflow, project are not drawn) bars: Developer 21.4M ≈$171, Leader 9.8M ≈$96, Reviewer 7.2M ≈$70, Tester 5.1M ≈$31, Master 4.6M ≈$38, Other roles 4.0M ≈$6 (#338ced). Last card "Paused at a limit" rows: work 5-hour today 22:01 → 22:40; work week Sun 29 Nov 18:20 → Mon 30 Nov 09:00; personal 5-hour Fri 4 Dec 14:05 → 15:12 (each with a paused glyph).
- **Code**: new: no code yet (today `settings.rs` shows only percent per window). Needs all of section 6 "tokens/cost/history".

### 3.26 Roles — list and editor (DRoles)
- **Layout**: sidebar (Roles footer icon active) | centre: role list 260 (padding 8) + editor (flex; padding 14 18; two columns gap 22: left flexible, right 390) | strip. Header: tile `users`, "Roles", "A project role overrides a global one of the same name; a global one overrides a built-in", segmented **Roles / Permission matrix**, ghost **Reload ⌘R** (refresh-cw), primary **New role…** (plus).
- **List** (rows height 30, padding 0 8, selected bg #34365A; each row starts with the role's icon): group "This project": **Developer** "sonnet · high" with sub-label "overrides global"; group "Global": **Tester-rust** "sonnet · medium" ("your role"), **Developer** "sonnet · medium" ("overridden here"); group "Built-in": Master opus·high, Leader opus·high, Explorer haiku·low, Planner sonnet·medium, Reviewer opus·high, Tester sonnet·medium, WebChrome sonnet·low, WebSearch haiku·low. Failed file card (red): triangle-alert "roles/qa.toml didn't load · Line 7: effort `ultra` isn't one of default, low, medium, high, xhigh, max."
- **Editor header**: "Developer" + tag "This project · overrides the global Developer · roles/developer.toml" (folder-open) + amber **Unsaved** + spacer + destructive **Remove override…** (trash) + **Cancel** + primary **Save ⌘S**.
- **Left column**: **Title** input; **Icon** row under Title (the current icon and a picker of the bundled role icons); **Description other agents see** textarea ("Writes and edits code in its own worktree; runs builds and tests."); **Model** radiogroup with icons: fable (scroll), opus (mountain), sonnet (feather, selected), haiku (zap); **Effort** radiogroup: default (circle-dot), low, medium, high (selected), xhigh, max (flame) with signal icons; **Account** radiogroup: "Project default (personal)" (selected), personal (user icon), work (briefcase; tooltip "Paused at its 5-hour limit until 22:40"); **Files**: Shared checkout (folder), Own worktree (git-fork, selected), No files (ban); **Project settings loaded**: None / "The project's `.claude/settings.json`" (selected); **System prompt** with segmented **Added to default / Replaces default** and a textarea.
- **Right column**: **Tools** chips (checked = accent chip with check): Read, Edit, Write, Grep, Glob, Bash selected; WebFetch, NotebookEdit not; **Runs without asking** removable chips (height 22): `Bash(cargo build *)`, `Bash(cargo test *)`, `Bash(cargo fmt)`, `Bash(git *)`, `Bash(redis-cli ping)` + input (250) "Add a pattern, e.g. Bash(cargo nextest *)"; **Orchestration** 2-col checkboxes: Start agents (off), Ask the user, Write notes, Read notes, Ask other agents, Hand over artifacts (on); **May start** "Nothing — Start agents is off for this role."; **Tool servers** rows: plug icon, name (110), segmented Required/Optional, x remove: github (Required), postgres-local (Optional); ghost "Add server".
- **Code**: `view/roles.rs` (catalogue, editor, matrix) → restructure (editor already has most fields); restyle.

### 3.27 Roles — permission matrix (DMatrix)
- **Layout**: header as 3.26 with Permission matrix active, plus segmented **All roles / This project**. Body (padding 16 18, gap 14): legend row: 20 pt solid accent square with check "Allowed without asking"; half-filled outlined square "Partly pre-approved"; outlined square with "?" "Asks first"; short dash "Not available". Table card: header row grid 150 / 92 / 11 x 1fr: **Role · Source · Read files · Edit files · Shell · Web · github · linear · sentry · postgres · Start agents · Ask user · Write notes**; rows height 42. Values (Y allowed, P partly, ? asks, - none):

  | Role (source) | Read | Edit | Shell | Web | github | linear | sentry | postgres | Start agents | Ask user | Write notes |
  |---|---|---|---|---|---|---|---|---|---|---|---|
  | Master (built-in) | Y | ? | ? | ? | - | - | - | - | Y | Y | Y |
  | Leader (built-in) | Y | ? | ? | - | ? | ? | - | - | Y | Y | Y |
  | Explorer (built-in) | Y | - | P | - | Y | Y | - | - | - | Y | Y |
  | Planner (built-in) | Y | - | - | - | Y | - | - | - | - | Y | Y |
  | Developer (this project) | Y | Y | P | - | ? | - | - | ? | - | Y | Y |
  | Reviewer (built-in) | Y | - | P | - | Y | - | - | - | - | Y | Y |
  | Tester (built-in) | Y | ? | P | - | - | - | - | ? | - | Y | Y |
  | Tester-rust (global) | Y | ? | Y | - | - | - | - | - | - | Y | Y |
  | WebChrome (built-in) | Y | - | - | Y | - | - | - | - | - | Y | Y |
  | WebSearch (built-in) | Y | - | - | Y | - | - | - | - | - | - | Y |

- **Cell editor popover** (330 wide, bg #1D1C22 border #34313D, padding 12x14): title "Developer · Shell" + close; radiogroup **Allowed / Partly (selected) / Asks / None**; label "Pre-approved patterns" with chips `cargo build *`, `cargo test *`, `git *`, "+2"; ghost "Edit in role" (square-pen), primary **Save**. Header note: "Click a cell to change it; changes save to that role's file."
- **Code**: `roles.rs` matrix (read-only today: `MatrixRow`, `MATRIX_LEGEND`) → restyle; editing per cell is new function.

### 3.28 Tool servers — list and one server (DServers)
- **Layout**: sidebar (Tool servers footer icon active) | centre: list card 560 (padding 14 0 14 18) + detail (flex, padding 14 18, gap 12) | strip. Header: tile `plug`, "Tool servers", "MCP servers give agents extra tools; each is checked per account before any agent starts", ghost **Check all** (refresh-cw), ghost **Import from Claude profiles…** (download), primary **Add server** (plus).
- **List** (card; header row grid 1fr / 46 / 70 / 130 / 130: **Server · Tools · Sign-in · personal · work**): rows (padding 4x12): name + sub-line "roles using it · tools · sign-in" in the first column; connection cells = status glyph + word. Rows: github ("Explorer, Developer, Reviewer"; 26; Browser; connected / connected); linear (selected; "Explorer (required), Leader"; 14; Browser; connected / needs login); sentry ("Developer"; 9; Token; connected / not set up); postgres-local ("Developer, Tester"; 6; Secret; connected / connected); chrome-devtools ("WebChrome (required)"; 21; None; checking / checking); figma ("—"; 11; Browser; failing / not checked). Glyph mapping used: connected = Running; needs login = Held; not set up = Queued (dashed); checking = Starting; failing = Error; not checked = Idle. The brief's 7th state "waiting for sign-in" is not drawn.
- **Detail (linear)**: name + tags "HTTP" and "Global" (globe) + secondary small **Edit** + destructive small **Remove…**; list: Address `https://mcp.linear.app/sse`; Sign-in "Browser (OAuth), per account"; Defined in `~/.config/metal/servers.toml`. "Accounts" cards: personal: "Connected" + "checked 21:52" + ghost **Sign out**, **Test**; work (amber border): "Needs login" + "checked 00:02 · The token from Sun 29 Nov expired. Explorer #2 is held until this connects." + amber **Connect** (globe; "Opens linear.app in your browser"). "Used by": Explorer (amber tag "Required · missing holds the agent"), Leader (neutral tag "Optional"). "Tools it adds · 14": chips list_issues, get_issue, create_issue, update_issue, list_projects, search, "+8". Buttons: **Test connection** (refresh-cw), **Reconnect running agents** (zap).
- **Code**: `view/registry.rs`; restyle + restructure (list becomes table + detail pane).

### 3.29 Tool servers — add or edit (DServerEdit)
- Two form cards side by side (flex 1 each, padding 16 18), each is one state of the edit form:
  1. "Edit sentry" + amber **Unsaved** + Cancel + primary **Save ⌘S**; **Name** (180) "sentry"; **Saved in** segmented This project / Global; **Type** segmented **Remote · HTTP** (selected) / Remote · SSE / Local command; **Address** `https://mcp.sentry.dev/mcp`; **Sign-in** radiogroup None (ban) / Browser (globe) / **Token in a header** (key-round, selected); **Header name** (170) "Authorization", **Prefix** (110) "Bearer "; "Token, per account · stored in the macOS Keychain": personal (masked "••••••••••••••••", ghost **Replace**), work (empty input, red border #F87171, "Paste token", message "Required for work").
  2. "Edit postgres-local" + Cancel + Save; **Type** Local command selected; **Command** `npx`; **Arguments** chips `-y`, `@modelcontextprotocol/server-postgres`, `postgres://localhost/harbor_dev` + ghost Add; **Environment values** rows (name 170, value 80, x) `PGCONNECT_TIMEOUT` = 5 + ghost "Add value"; **Secret environment values · names only here, values in the Keychain**: `PGPASSWORD` with green tags "set on personal" and "set on work" (lock icon).
- Not drawn: the "Add server" empty form, a master-detail frame around the forms, the Sign-in = Browser form, SSE.
- **Code**: `view/registry_edit.rs` (server form); restyle.

### 3.30 Tool servers — import from Claude profiles (DServerImport)
- **Layout**: header "Tool servers" / "MCP servers give agents extra tools", ghost "Import from Claude profiles…", primary "Add server"; over the centre a scrim with two dialogs side by side (gap 28, padding-top 40): **Import servers** (480 wide): "Import from Claude profiles · Servers found in each account's Claude configuration. Already added servers are hidden." Group "personal · ~/.claude": chrome-devtools (checked; "Local command · no sign-in"), figma (checked; "HTTP · browser sign-in after import"), acme-internal (unchecked/disabled; "Local command · Can't import: runs ~/work/bin/mcp-wrap.sh, outside this Mac user's home folder rules"); group "work · ~/.claude-work": datadog (checked; "HTTP · token in a header · you'll paste the token"), okta-mcp (disabled; "HTTP · Can't import: its sign-in uses a client secret Claude Desktop encrypts"); footer "3 selected" + Cancel + primary **Import 3**. Second dialog (420 wide, "then, after Import:") **Imported 3 servers**: chrome-devtools (glyph running; "Imported · connected on personal and work"), figma (held glyph; "Imported · needs sign-in on personal"), datadog (queued glyph; "Imported · not set up on work: paste the token"), each with ghost **Open**; primary **Done**.
- **Code**: `registry_edit.rs` import list and result; restyle.

### 3.31 Settings — accounts, billing guard, pausing (DSettings)
- **Layout**: sidebar (Settings footer icon active) | centre (padding 16 18, gap 14) | strip. Header: tile `sliders-horizontal`, "Settings", "Applies to this Mac. Limits can be overridden for one project", segmented **Accounts / Limits / Notifications / Log** (Accounts active).
- **Content**: success notice "Billing guard: passed. Every agent's session reports a subscription login and no API key. This check is always on; an agent that fails it never starts." Two account cards (grid 2, padding 16x18): **personal** (tag "Claude Max", glyph running "Active"): Config folder `~/.claude`; Billing check shield-check "Passed · subscription login, no API key"; Agents "6 running · 0 queued"; bars "5-hour" 62% "resets 01:10", "Week" 41% "resets Mon 14 Dec 09:00". **work** (violet border; tag "Claude Team"; glyph paused "Paused"): violet band (padding 10x12) with countdown "34:12" (tooltip "Resumes at 22:40:00"), "Reached its 5-hour limit at 22:01. Resumes at 22:40. 1 agent paused, 1 queued. Metal never moves them to another account." + secondary **Resume now** (play); Config folder `~/.claude-work`; Billing check Passed; Agents "0 running · 1 queued · 1 paused"; bars 5-hour 100% resets 22:40, Week 77% resets Mon 14 Dec 09:00 (violet fills). Then two cards: "Default account for harbor · Agents use it unless their role names another account." with select "personal" (180); "Billing guard states": Checking (starting glyph), Passed (running glyph), An account failed (error glyph) + text "When an account fails, its agents stay queued, the sidebar shield turns red, and a notice names the account and the reason, e.g. "work: ANTHROPIC_API_KEY is set in ~/.zshrc"."
- Not drawn: the failed state of an account card, the Log tab.
- **Code**: `view/settings.rs` (accounts and usage bars, default account, limits); restructure into tabs; restyle.

### 3.32 Settings — limits and notifications (DLimits)
- **Layout**: same header with **Limits** active (note: the Notifications panel is drawn on this tab too). Info notice "Changes apply immediately to new agents and asks. Running agents keep the limits they started with." Two cards: Limits table (flex 1.5; header grid 1fr / 170 / 250: **Limit · Global · This project (harbor)**) and Notifications (flex 1).
- **Limits rows** (padding 11x14; label + sub-line; Global = stepper (28 high, border #2C2A33: minus, value, plus); This project = switch + stepper when overridden, switch off with "Uses global"): "Agents running at once, per account · More wait in the queue." global "personal 6 · work 4", project override on "personal 8"; "How deep agents may start agents · Master is depth 0." 3, uses global; "Children one parent may have open · Starting more asks you first." 5, uses global; "Stop starting new agents at · Usage of the 5-hour window." "90 %", override on "80 %"; "Asks between one pair of agents · Then the ask is refused (loop guard)." 5, uses global; "Minutes an ask waits for a reply · Then it expires." 10, uses global.
- **Notifications card**: "Mac notifications · Only when the window isn't in front. Clicking one opens the item." Switches: An agent asks a question (on), A tool needs approval (on), A workflow reaches a gate (on), An account reaches its limit or is paused (on), A run finishes or fails (off). Preview banner (padding 10x12, bg #25242B, border #34313D): bot tile "Metal · harbor / Leader #1 asks: Requests without an API key: per IP, or 401? / now · click to answer".
- **Code**: `settings.rs` limits (layers: global + project exist: `LimitLayers`, `PartialLimits`) and notification switches (`notify.rs`, `Notifications`); restyle + restructure.

### 3.33 Welcome window (DWelcome, 860x560)
- **Layout**: row, two panes. Left 330 (padding 22x26, gap 14, right border #26242D): three 12 pt traffic-light dots; 64x64 tile (network icon) + "Metal" + "Open a project folder to watch and drive its agents. Each project gets its own window."; primary **Open Project… ⌘O** (32 high, folder-open icon); spacer; footer "Or drop a folder on this window · v0.9.2". Right (flex 1, padding 22x14): row "Recent projects" + spacer + input "Filter" (150); rows (padding 8x10, gap 10; first selected bg #34365A): folder-open icon, name + path (two lines), right "time · status": harbor `~/code/harbor` "today 22:06 · run #7 · work paused"; tidepool `~/code/tidepool` "Fri 4 Dec · idle"; metal `~/code/metal` "Thu 3 Dec · idle"; dotfiles `~/dotfiles` "18 Nov · idle"; rfc-limits `~/notes/rfc-limits` "2 Nov · idle".
- **Code**: extends `welcome.rs` (button and recents list exist; `recent.rs` stores only paths); restyle; filter, drop, last-open time and run state are new.

---

## 4. Light variants (L*)

Files: LMaster, LAgent, LNeeds, LTasks, LUsage (1360x860). I compared each against its dark original element by element (tag tree, text, every size, padding, radius and weight): **there is no difference other than colour** (and generated element ids). Same layout, widths, labels, states (LTasks keeps the drag state; LNeeds keeps four waiting items). Only five screens exist in light; all others must be derived. Hex mapping found (dark → light):

| Role | Dark | Light |
|---|---|---|
| Page / centre bg | #16151A | #F7F6F9 |
| Sidebar, run panel, asides, strip bg | #111015 | #EEECF2 |
| Card / input bg | #1D1C22 | #FFFFFF |
| Chip / secondary button bg | #25242B | #F3F1F6 |
| Segmented selected | #2E2C36 | #E8E5EF |
| Dark inset (code, answer box) | #141317 | #F4F2F7 |
| Selected row / active nav | #34365A | #DCE0FB |
| Accent tint (user bubble, info notice) | #2A2B45 | #E7E9FC |
| Amber card bg | #1F1C16 | #FFF8EA |
| Lines | #26242D / #2C2A33 / #34313D | #E4E1EA / #D2CEDB / #D5D1DD |
| Text primary / body / secondary / tertiary | #ECEAF0 / #D6D3DE / #A6A2B0 / #8C8897 | #1B1A21 / #2E2C36 / #5C5869 / #6B6777 |
| Accent (links, primary button, fills) | #A5B4FC | #4F5BD5 (text on accent: #14162B → #FFFFFF); accent text #B9BEEA → #3D47B3 |
| Running / success | #4ADE80 | #16A34A (also #15803D in text) |
| Needs you / amber | #FBBF24 | #F59E0B fills, #D97706 / #A15C07 text and borders (border rgba(251,191,36,0.55) → rgba(217,119,6,0.55); tint rgba(251,191,36,0.07) → rgba(245,158,11,0.10)) |
| Paused / violet | #A78BFA | #7C3AED (#6D28D9 in text) |
| Error / red | #F87171 | #B91C1C text, #DC2626 fills (tint rgba(248,113,113,0.08) → rgba(220,38,38,0.06); border 0.45 → rgba(220,38,38,0.40)) |
| Done | #7FB9A0 | #0F766E |
| Idle / Queued | #94A3B8 / #8B95A5 | #64748B / #6B7280 |
| Success tint | rgba(74,222,128,0.09) | rgba(22,163,74,0.10); halo rgba(74,222,128,0.22) → rgba(22,163,74,0.20) |
| Chart categorical | #338ced / #e76624 | #257DE0 / #F47230 |
| Info border | rgba(165,180,252,0.5) | rgba(79,91,213,0.45) |
| Violet border / tint | rgba(167,139,250,0.45) / 0.08 | rgba(109,40,217,0.35) / 0.06 |
| Shadow | rgba(0,0,0,0.55) | rgba(30,28,40,0.25) |
| Traffic lights, "need you" button text | unchanged (#FF5F57, #FEBC2E, #28C840, #1A1300) | same |
| Switch knob on | #14162B | #FFFFFF |

Interrupted (#F472B6), Held (#FB923C) and Stopped (#64748B) have no light sample (those states are not on any light screen). Window follows the system appearance (brief); nothing about switching is drawn.

---

## 5. Design area → current code

Files in `crates/metal-app/src` (sizes: view.rs 1947 lines; memory.rs 2925; workflows.rs 3613; roles.rs 2006; registry.rs 1036 and registry_edit.rs 1578; settings.rs 815; timeline.rs 472; graph.rs 583; workflow_editor.rs 1459; welcome.rs 76). Data comes through `crates/metal-protocol/src/lib.rs`.

| Design area | Existing code | Change |
|---|---|---|
| Window shell: sidebar, header, run strip, panels, collapse/resize, 1000 pt narrowing | `view.rs` (`Screen` enum with 9 screens, `render_toolbar`, `render_sidebar`/`render_nav_item`, `render_status_bar`, fixed-320 `render_master`) | **Restructure** (new layout, panel state per project, narrow mode); status bar content moves to run strip/sidebar |
| Master chat, composer, notices | `view.rs` `render_master` | **Restructure** (centre, multi-line composer exists? the current box is single-line; growing 3-line box is new) + restyle |
| Crew tree, Live/Past | `view.rs` `render_tree` (groups Interrupted/Finished/Stopped/Failed exist) | **Restructure** (moves into sidebar; tokens column new) |
| Agent panel | `view.rs` `render_detail`, `render_event`, `render_field` | **Restructure** (becomes a panel tab; figures, tabs Activity/Task/Changes new) |
| Needs you (tray, list, resolved) | `view.rs` `render_inbox`, `render_*_actions`, hold actions; gate actions in `workflows.rs` | **Restructure** (tray in Master, sidebar block, resolved aside) |
| Graph | `view/graph.rs` | **Restyle**; zoom, fit, pan, node figures **new function** |
| Timeline | `view/timeline.rs` (filters, pairs, loop guard figures) | **Restyle + restructure**; per-pair "x/5" list **new function** |
| Palette ⌘K | none | **New** |
| Tasks | `view/memory.rs` `Tab::Tasks` | **Restructure** (own screen) + restyle; drag and drop **new function** |
| Notes (shared, role), history, conflict | `memory.rs` `Tab::Shared`, `Tab::Role`, history diff, conflict | **Restructure** (merged with Artifacts) + restyle |
| Artifacts | `memory.rs` `Tab::Artifacts` | **Restructure** + restyle (diff styling, copy new) |
| Worktrees | `memory.rs` `Tab::Worktrees`, protocol `worktree.merge/remove` | **Restructure** (moved under Code) + restyle |
| Code: changes, stage, commit, discard, history, branches, remote, PR | none | **New** |
| Code report | none | **New** |
| Workflows library, runs, review, run, step | `view/workflows.rs` | **Restructure** (cards, runs aside, step graph) |
| Workflow editor | `view/workflow_editor.rs` | **Restructure** (graph with drag-to-depend; cards + Move left/right today) |
| Usage and cost | `settings.rs` (percent bars only) | **New** (report, charts, export) |
| Roles list/editor | `view/roles.rs` | **Restructure** (sections, narrow picker) + restyle |
| Permission matrix | `roles.rs` matrix (read-only) | **Restyle**; editing per cell **new function** |
| Tool servers list/detail | `view/registry.rs` | **Restyle + restructure** |
| Server form, import | `view/registry_edit.rs` | **Restyle** |
| Settings: accounts, limits, notifications | `view/settings.rs`, `notify.rs` | **Restructure** (tabs; Log tab new) + restyle |
| Welcome | `welcome.rs`, `recent.rs` | **Restyle**; filter, drop, per-project last-open info **new function** |
| Notices (dismissible errors) | status bar text in `view.rs` | **New function** (stacking, dismiss) |
| Panel/layout persistence per project | `windows.rs` (window management) | **New function** |

---

## 6. New backend data the design needs

(Current protocol has: agent info incl. status, branch, now, task; usage percent per account window with reset, pause state and counts; worktrees with ahead/dirty; messages; approvals/questions/holds; notes/artifacts/tasks; workflows; roles; MCP servers; limits and notification settings.)

1. **Tokens**: in, out, cached per agent, run, account, role, model, workflow; tokens per minute series (run panel chart); per-turn tokens and duration (activity "Turn 6 · 41k tokens · 1m 12s"); tokens by agent ranking. Shown on: run panel, run strip, sidebar Crew (per agent "412k"), Agent tab, graph nodes, workflow run (Tokens 612k), Past list, Usage.
2. **Cost estimate** (≈$, from a per-model price table) per agent, run, step, day, role: run panel, strip, Agent tab, Past aside ("≈$0.84 est."), workflow run, Usage (all breakdowns, largest runs).
3. **Limit share per agent** ("9% personal 5-h"): Agent tab.
4. **Usage history**: tokens per day by account (14 days, week, month), limit use over time within a window (line chart with pause marks), pause history (account, window, start → end), counts of limit pauses, largest runs and agents across projects, breakdown by role/account/model/workflow/project, CSV export: Usage. Cross-project aggregation (project select "All projects", tidepool run rows) needs a store that spans windows.
5. **Lines changed**: added, removed and files changed per agent, per branch, per run, project folder (user) and whole run; per day/week/month; by role, by project; run → commits; sidebar Code badge, run panel, strip, agent panel, graph nodes, Code report, worktree rows, Past list. Whether user commits count in the run total is not defined.
6. **Git working-tree data**: changed files of the project folder and of each worktree with status letter and ± per file, staged / partly staged state, hunks, unified/split diff, stage and unstage file or hunk, commit with message (author = user), discard file/hunk with the list of what is lost: Code → Changes.
7. **Commit history** per branch: hash, message, author (agent id or user), time, ± lines, run tag; branch list with ahead-of-base counts, last-commit age, tags; current branch with ahead/behind of the remote ("main ↑2 ↓0 origin", project switcher "main ↑2"); switch branch, create branch, push, pull, open pull request (via gh or URL): Code → History/Changes headers.
8. **Worktree extras**: per-worktree files-changed count and ± lines, commits not merged with their subjects (for the remove confirmation), "Merged · clean" state, Remove for clean merged branches: Worktrees.
9. **Search index and command registry**: agents, activity text, notes, artifacts (with content match counts "mentions redis 14×"), tasks, workflows/runs, roles, tool servers, settings, branches; recent items per project; command list with enabled state and shortcuts: palette.
10. **Loop-guard per pair**: asks used per ordered pair out of the limit (today only the maximum is computed): Timeline aside.
11. **Needs-you ages and resolved log** ("waiting 2m 10s"; last 20 resolved with outcome kinds incl. Always for role, Started without, Expired): Needs you (resolved log exists in part in `render_inbox`; confirm completeness). Dock badge count (platform).
12. **Per-agent past data**: last-turn summary ("Editing docs/api.md · +40"), uncommitted file count for interrupted agents, tokens, lines, time started: Past list/aside.
13. **Run-level data**: run number and start time ("Run #7 · started 21:52"), elapsed, counts by status; step durations, per-item results and outcomes, run change log with actor, run tokens/cost/lines: Run panel, workflow run/step.
14. **Welcome data per project**: last opened time and last run state ("run #7 · work paused"), app version string: Welcome (recent list stores paths only).
15. **Panel layout per project** (widths, collapsed flags): shell.
16. **Tool-server extras**: tool count and tool names per server, "Used by" per role with required/optional (exists), last-checked time and error text per account (exists in part), "waiting for sign-in" state, secret presence per account (`set on personal`): Tool servers.
17. **Account/Settings extras**: plan names ("Max", "Team"), Log tab content (background-process log), per-account counts of running/queued/paused: Settings.
18. **Workflow run starters**: "Schedule" as a starter of a run (nightly-audit #2): not a function in the brief.
19. **Role/notes extras**: role notes list with readers/history (Role notes tab not drawn).

---

## 7. Unclear or inconsistent in the design

1. **Shortcuts**: DeskMap (Round 1 numbering) says Needs you ⌘I, Tasks ⌘2 … Usage ⌘6, Graph/Timeline ⌘⇧G/⌘⇧T; `SysKeys`, the palette and the sidebar give ⌘2 Needs you, ⌘3 Tasks, ⌘4 Notes, ⌘5 Code, ⌘6 Workflows, ⌘7 Usage, ⌘8 Roles, ⌘9 Tool servers, ⌃⌘G / ⌃⌘T. The sidebar shows hints only for Master (⌘1) and Needs you (⌘2), not for the Work items.
2. **Collapsed sidebar**: 52 pt strip (DeskMap, SysComponents2: toggle, 30 pt count circle, glyphs) vs the 56 pt compact strip (canvas note, NMaster: icons + glyphs) vs NMasterCollapsed (no strip at all; header button "N need you"). The compact strip omits Tool servers and the billing guard; manual hide at 1360 is not drawn.
3. **Run panel collapsed**: DeskMap says figures move into the centre header; every screen shows a 32 pt bottom strip instead. On Master at 1360 with the panel hidden nothing is drawn (strip assumed). Area screens at 1360 never show a run panel, so "run panel open" means Master screens only; whether the panel is remembered per screen is not specified.
4. **Graph and Timeline**: panel tabs "Graph" and "Timeline" have no drawn content; the full views keep "Master" as active nav item; how to reach them from the sidebar/panel (⤢ pop-out per DeskMap, ⌃⌘G/T per SysKeys) is not drawn; the Agent tab has "Open as full view" but the Run tab does not.
5. **Panel widths differ**: run panel 340 (Run tab), 430 (Agent tab), 330 sheet (narrow); header 54 vs 46. Area asides 320, 330, 360, 380, 400. Gutters/handles are not drawn on any full screen.
6. **DMasterStates**: sidebar says Needs you 1 (Developer #1 approval) while Developer #1 is "Stopped" and the tray is absent; held Explorer #2 (amber dot) is not counted; the paused notice says "weekly limit until Mon 09:00" while the run panel and strip say "Paused at 5-hour limit… until 22:40"; the run panel still shows the live values of the other state (Running figures, 14m 20s) while Master is interrupted.
7. **Triple presentation of waiting items**: sidebar cards (max 3 + "1 more"), centre tray (2-column grid; layout for 3+ not drawn), Needs-you screen. Question cards have no Send button (⌘↵ only); gate and held cards are never shown in the tray.
8. **Needs you screen**: tab "Resolved" and the always-visible "Last 20 resolved" aside duplicate each other; "9 shown" of 20.
9. **Past vs Live**: Done agents (Planner #1, Explorer #1) appear in the live tree and in Past "Finished"; counts Live 10 / Past 6 (1+3+1+1) overlap; DPast is titled "past, interrupted and held agents" but held agents are shown only as a "for comparison" card. Crew sidebar Past mode shows only start time; filter at the foot of Crew (DeskMap) is the header "Filter" button on DPast.
10. **Run panel "Tokens by agent"** lists only 4 agents and excludes Master (640k, the largest); graph node shows Master 640k. Sums: 1.71M in + 118k out = 1.83M equals the sum of agent figures.
11. **Lines**: sidebar/run strip total +351 −50 equals Developer #1 + #2 + Tester #1 (96+214+41, 12+38+0) and excludes the user's "+12 −3" on main; "3 branches" counts Tester #1's but the Where list and Worktrees list have no Tester branch (it has dev-1, dev-2, dev-3). Whether user commits belong to the run total is not specified.
12. **Timeline** counts: All 48 vs the filters' sum 32; artifact messages have no filter chip; "Asks 9" also covers replies; header says "newest first".
13. **Workflow run data**: header "step 4 of 6" while 3/6 steps done with step 3 running and step 4 waiting at the gate (parallel branches are implied but not explained); gate "needs you since 21:40" predates step 2's completion at 21:52; change log is not chronological (22:05, 21:52, 21:46, 21:47, 21:30); "Reviewer #3" wrote the changelog but the step prompt says role Reviewer; run list "Runs 2 live" tab in the header while the Runs aside is always visible, so the Runs tab content is not drawn; "Schedule" starter ("nightly-audit #2 · Schedule") is not in the brief.
14. **Tool servers import**: lists chrome-devtools and figma although "already added servers are hidden" and both exist in the list. State "waiting for sign-in" missing; no screen for entering a secret for a "Secret" server (only token in the edit form, secret env names in the local form); sign-in naming differs (list: Browser / Token / Secret / None; form: "Token in a header").
15. **Settings**: tab "Log" has no screen; a "Notifications" tab exists but the notification switches are drawn on the Limits tab; DSettings says "Claude Max", the panel says "Max".
16. **Missing confirmations/dialogs** (only the pattern exists in `SysComponents2`): Stop… (agent, run), Discard changes… (Code), Reject workflow, Remove override… (Roles; brief wants it to say what is used instead), Remove task, leave-with-unsaved-changes for editors, Compare in the changed-on-disk notice.
17. **Not drawn**: Role notes tab and role-note history; Agent tab "Task" and "Changes" tabs; activity kinds result/system/error; Workflows step form for gates and nested workflows; Usage Week/Month states and breakdown by account/model/workflow/project; Code report Week/Month; palette entries for workflows, runs, roles, settings, "start a workflow", "go to an area"; Pause/Resume toggle state in Master header (shows Pause only); where the single palette appears in the window (drawn three times side by side).
18. **Ellipsis convention** is applied by label ("Remove…", "Stop…", "Discard changes…") but "Remove" without ellipsis for a merged clean worktree and "Resume all 3", "Overwrite with mine" (destructive style, no ellipsis, inside a dialog) differ.
19. **Time formats** seen: "21:57" (today), "Fri 4 Dec 18:12", "Fri 4 Dec" (Welcome), "18 Nov" / "2 Nov" (Welcome, no weekday), "today 22:06" (Welcome), "Mon 09:00" (run panel) vs "Mon 14 Dec 09:00" (Settings), "22:40:00" (tooltips), countdown "34:12", durations "2m 10s", "14m 20s", "41m". The one rule is not stated in these screens (see `SysTokens`).
20. **Graph canvas** background is a radial-gradient dot grid (brief: avoid complex gradients); it can be painted as dots.
21. **Header tile icons**: Crew past uses `users` (same as Roles); Graph/Timeline highlight Master in the sidebar although the title is "Run #7 · …".
22. **Empty run panel chart**: DMasterEmpty draws 16 bars at 2% titled "3k tokens" for a project with no run (should be zero).
23. **Window frame**: traffic lights are painted inside the design's sidebar; the real window chrome (inset title bar vs native) is not specified.
24. **Account naming in Master header chip** ("opus · high · personal") vs narrow ("opus · high"); model "fable" appears in the Roles model control (scroll icon) but not elsewhere.
