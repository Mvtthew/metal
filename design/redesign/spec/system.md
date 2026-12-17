# Metal design system: build specification

Extracted from the "Round 2 · System" artboards in `design/redesign/` and cross-checked against `DMaster.dc.html` (dark) and `LMaster.dc.html` (light). Sources: `SysTokens`, `SysComponents`, `SysComponents2`, `SysIcons`, `SysMotion`, `SysKeys`, `Statuses`, `Glyph` (all `*.dc.html`).

Conventions used in this file:

- "pt" and "px" are the same thing in the design (the artboards are 1:1 CSS pixels; the design text says "pt"). Treat every number as GPUI logical pixels.
- Token names (`bg`, `s1`, `ac` ...) are the design's own names. Dark is the main appearance. Light "follows the system setting". Same names in both.
- The component sheets (`SysComponents`, `SysComponents2`) are drawn in dark only. Light values for components are derived from the token names, and where `LMaster` shows a real light value that is not a plain token, it is listed as "observed in LMaster".
- Anything the design does not give is marked "not specified".
- Round 1 files (Main, Console*, Desk*, Atlas*) are old directions and are not used here, except that `Statuses` and `Glyph` live on that page and are the status source.

Artboard sizes (from `canvas.json`): all Round 2 screens 1360 x 860; Welcome window 860 x 560; 1000 x 600 variants (`N*`) for the minimum size. System sheets are 1360 wide.

---

## 1. Colour tokens

### 1.1 Token table

| Token | Dark | Light | Used for |
|---|---|---|---|
| `bg` | `#16151A` | `#F7F6F9` | Window background; centre area |
| `side` | `#111015` | `#EEECF2` | Sidebar, panels (run panel), run strip |
| `s1` | `#1D1C22` | `#FFFFFF` | Cards, inputs, menus, dialogs, surface 1 |
| `s2` | `#25242B` | `#F3F1F6` | Raised, hover, code chip, secondary button fill, key cap fill, tag fill |
| `s3` | `#2E2C36` | `#E8E5EF` | Selected segment, tracks (bars, meters), switch off track |
| `line` | `#26242D` | `#E4E1EA` | Hairline borders (cards, panels, dividers, segmented container) |
| `line2` | `#34313D` | `#D5D1DD` | Strong borders: buttons, menus, dialogs, key caps, tags |
| `inp` | `#2C2A33` | `#D2CEDB` | Input borders (text input, select, stepper, textarea) |
| `tx` | `#ECEAF0` | `#1B1A21` | Primary text |
| `tx2` | `#D6D3DE` | `#2E2C36` | Secondary text (nav labels, dialog body, tag text, context diff text) |
| `mu` | `#A6A2B0` | `#5C5869` | Muted text, labels, ghost button text, icons at rest |
| `fa` | `#8C8897` | `#6B6777` | Faint text: times, counts, eyebrow labels, gutters |
| `ac` | `#A5B4FC` | `#4F5BD5` | Accent: links, focus, primary button fill, selected tab underline, switch on, bars |
| `acOn` | `#14162B` | `#FFFFFF` | Text and icons on accent fill |
| `acTint` | `#2A2B45` | `#E7E9FC` | Your messages (chat bubble), info notices, info tag fill, focus ring fill on inputs |
| `sel` | `#34365A` | `#DCE0FB` | Selected row, hovered menu item |
| `amb` | `#FBBF24` | `#F59E0B` | Needs you: fill (button, count chip, pill, card border base) |
| `ambTx` | `#FBBF24` | `#A15C07` | Needs you: text and icons on the page |
| `ambCard` | `#1F1C16` | `#FFF8EA` | Needs-you card ground |
| `red` | `#F87171` | `#C42B2B` | Destructive, error |
| `add` | `#4ADE80` | `#15803D` | Lines added |
| `dele` | `#F87171` | `#B91C1C` | Lines removed |
| `vio` | `#A78BFA` | `#6D28D9` | Paused account (text, meter fill, border) |

### 1.2 Status colours (one row each; glyph shapes in section 4)

| Status | Dark | Light |
|---|---|---|
| Queued | `#8B95A5` | `#6B7280` |
| Held | `#FB923C` | `#EA580C` |
| Starting | `#4ADE80` | `#16A34A` |
| Running | `#4ADE80` | `#16A34A` |
| Idle | `#94A3B8` | `#64748B` |
| Needs approval | `#FBBF24` | `#D97706` |
| Paused | `#A78BFA` | `#7C3AED` |
| Interrupted | `#F472B6` | `#DB2777` |
| Done | `#7FB9A0` | `#0F766E` |
| Error | `#F87171` | `#DC2626` |
| Stopped | `#64748B` | `#475569` |

Note from the sheet: starting and running share green; shape tells them apart. "Light values are darkened to keep 3:1 against white."

### 1.3 Chart series (fixed order, never cycled)

| Slot | Name in design | Dark | Light |
|---|---|---|---|
| 1 | personal | `#338ced` | `#257de0` |
| 2 | work | `#e76624` | `#f47230` |
| 3 | - | `#00a888` | `#00b894` |
| 4 | - | `#d28e05` | `#f2a600` |
| 5 | - | `#e24d8b` | `#ee7fac` |
| 6 | - | `#9887ef` | `#6a4ce2` |

Checked for colour-vision separation on both surfaces (worst adjacent delta-E 11.1 dark, 11.8 light). In light, slots 2 to 5 sit under 3:1 contrast, so charts always carry a legend with values. Green and red stay reserved for added/removed lines; amber for Needs you. (Note: light slot 2 `#f47230` is lighter than dark slot 2 `#e76624`; see section 9.)

### 1.4 Derived and extra colours that appear in components or screens but are not named tokens

These are used by the design; there is no token name for them. Suggest adding tokens.

| Value (dark / light) | Where | Note |
|---|---|---|
| `#141317` / `#F4F2F7` | Code block (command in a Needs-you card): fill, with 1px `inp` border, radius 6 | Observed in DMaster and LMaster. Not in the token sheet |
| `#B9BEEA` / `#3D47B3` | Text and icon on `acTint` (info tag text, info notice icon, "You · 21:52" label in the user bubble) | Not in the token sheet |
| `#1A1300` / `#1A1300` | Text on amber fill (Needs-you button, count chip, pill), same in both appearances | Not in the token sheet |
| `#FFFFFF` | Text on the solid red "confirm destructive" button | Light version of that button not drawn |
| `rgba(251,191,36,0.07)` / observed light `rgba(245,158,11,0.10)` | Needs-you tint (card in sidebar, "Waiting at gate" tag, amber notice) | |
| `rgba(251,191,36,0.55)` / observed light `rgba(217,119,6,0.55)` | Needs-you border (cards, tag, notice) | Light border base is the status amber `#D97706` |
| `rgba(248,113,113,0.08)` and border `rgba(248,113,113,0.45)` / observed light `rgba(220,38,38,0.06)` and `rgba(220,38,38,0.40)` | Destructive button, Invalid tag, error notice | |
| `rgba(167,139,250,0.08)` and border `rgba(167,139,250,0.45)` / observed light border `rgba(109,40,217,0.35)` | Paused tag, paused notice, work account card border | |
| `rgba(74,222,128,0.09)` (fill and border) | "Merged" tag, success notice; diff added row background | Light value not drawn |
| `rgba(248,113,113,0.09)` | Diff removed row background | Light value not drawn |
| `rgba(74,222,128,0.22)` / observed light `rgba(22,163,74,0.20)` | Running glyph halo | |
| `rgba(167,139,250,0.08)` | Chart "paused" band behind the work line | |
| `rgba(8,7,10,0.6)` | Overlay behind the palette (DPalette); sheet says "60% overlay" | Colour is only in the screen file |
| `rgba(0,0,0,0.55)` | Shadow colour of dialogs | |
| `rgba(0,0,0,0.4)` | Shadow colour of menus | |
| `#FF5F57`, `#FEBC2E`, `#28C840` | Fake macOS traffic lights drawn at the top of the sidebar | Native in the app; not design colours |

### 1.5 Cross-check: token sheet versus DMaster and LMaster

Method: every colour literal in the inline styles of `DMaster.dc.html` (261 occurrences) was paired by position with the same position in `LMaster.dc.html` (identical structure, also 261), and counted.

Most used colours in DMaster (count): `#8C8897` 38 (fa), `#A6A2B0` 35 (mu), `#ECEAF0` 25 (tx), `#338CED` 20 (chart slot 1), `#26242D` 12 (line), `#1D1C22` 11 (s1), `#25242B` 11 (s2), `#FBBF24` 11 (amber), `#4ADE80` 9, `#2E2C36` 9 (s3), `#A5B4FC` 9 (ac), `#A78BFA` 8, `#34313D` 7, `#D6D3DE` 7, `rgba(74,222,128,0.22)` 5, `#2C2A33` 4.

Findings:

- Every DMaster colour that is a token matches the dark value in the token sheet exactly. Every dark-to-light pair in LMaster matches the light value in the token sheet. No token disagrees.
- One dark value maps to several light values by role, which is why the sheet has more tokens in light than visually distinct darks. Pairs seen in LMaster:
  - `#FBBF24` becomes `#A15C07` (text, ambTx) 5x, `#F59E0B` (fill, amb) 5x, `#D97706` (status Needs approval glyph) 3x.
  - `#4ADE80` becomes `#16A34A` (Running status glyph, bars, text) 7x and `#15803D` (add, lines added) 2x.
  - `#F87171` becomes `#B91C1C` (dele) 2x, `#DC2626` (Error status glyph) 1x, `#C42B2B` (red) 1x.
  - `#A78BFA` becomes `#7C3AED` (Paused status) 5x and `#6D28D9` (vio) 3x.
  - `#D6D3DE` becomes `#2E2C36` (tx2).
- The screens use colours that the token sheet does not name: `#141317`/`#F4F2F7`, `#B9BEEA`/`#3D47B3`, `#1A1300`, the traffic-light colours, and the tint/border rgba values in 1.4.
- Dark values of several light-mode roles are equal (amb = ambTx, red = dele = Error status, add = Running status, vio = Paused status in dark). In light they differ. Implement the colour roles separately, not by reusing one value.
- The Statuses and Glyph artboards are dark only, even though Statuses says "Round 2 adds the light-appearance colours". The light status colours exist only in the token sheet (1.2) and in LMaster.

---

## 2. Typography

### 2.1 Families (font decision)

- UI font: the system UI font (SF Pro). The design's own words: "system UI font (SF Pro) and SF Mono" and "No bundled typeface needed."
- Font stack written in every artboard: `-apple-system, BlinkMacSystemFont, Inter, system-ui, sans-serif`. Inter is only a fallback used so the artboards render in a browser (the artboards load Inter 400/500/600/700 from Google Fonts). In the app: system font, no bundled typeface.
- Monospace: `'SF Mono', Menlo, ui-monospace, monospace`.
- Key caps (kbd) use the UI font, not mono.
- Heading weight 800 appears only on the artboard titles (`h1`, 24px, letter-spacing -0.01em) and on the count chip numeral; it is not part of the app type scale.

### 2.2 Type scale (from SysTokens)

| Name | Size / weight | Line-height | Used for |
|---|---|---|---|
| Display | 24 / 700 | not specified | Empty-state heading on Master ("What should Master do in harbor?", letter-spacing -0.01em in DMasterEmpty). DSettings also draws one 24 px mono countdown ("34:12") |
| Title | 15 / 700 | not specified | Panel and screen titles (header "Master", agent name "Developer #2", project name "harbor" in the sidebar); empty-state titles use 15 / 600 |
| Section | 13 / 700 | not specified | Card and section heading ("Tokens per day by account") |
| Chat | 13.5 / 400 | 1.5 (observed in the chat column) | Master's replies and yours |
| Body | 13 / 400 | not specified | Default text in lists and forms |
| Small | 12 / 400 | not specified | Secondary lines, tags, button labels |
| Caption | 11.5 / 400 | 1.45 (observed for help text) | Help text under fields |
| EYEBROW | 11 / 700 | not specified | Section labels, upper case, letter-spacing +0.06em |
| Mono | 11 to 12.5 | not specified | Branch names, times, commands, counts, code |
| Figure | 19 / 500 | not specified | Live figures ("1.71M", "≈$11.40"); tabular mono so counting numbers do not jitter |

Sizes in use that are not in that scale (observed; implement as listed):

| Size / weight | Where |
|---|---|
| 12.5 / 400 (600 when selected in nav) | Sidebar nav rows, text inputs, textarea, select, menu items, notices, tabs in a panel, palette rows, checkbox labels, links in running text |
| 12 / 500 | Status words next to a glyph; link names |
| 12 / 600 or 700 | Button labels: Primary 600, Needs you 700, destructive 600 |
| 13 / 600 or 400 | Large button (32) label is 13 |
| 14.5 / 700 | Dialog title (confirmation, unsaved, changed on disk) |
| 15 / 600 | Empty-state title |
| 10.5 | Key caps; crew-row counts and right-hand words; "waiting 2m 10s"; mono counts |
| 10 | Mono chart axis labels ("21:52"); chart label "limit" |
| 11.5 mono | Command block, diff, run strip figures |
| 0.92em mono | Inline code inside prose (background `s2`, radius 4, padding 0 4) |
| 18 mono | Paused-account countdown "34:12" |
| 19 mono / 500 | Live figures in screens (the Figure step). The component sheet draws them at 20 / 500 (see section 9) |
| 20 / 500 mono | Live figures on the component sheet |
| 13 / 800 | Count numeral in the Needs-you count chip (28x28 round); 30x30 chip in the collapsed strip |

Where each text style appears (from DMaster):

- Header: title 15/700, status word 12/500 in the status colour, subtitle 12 `mu`, model chip mono 11 `mu` ("opus · high · personal").
- Eyebrow labels: 11/700 `fa`, uppercase, +0.06em ("Work", "Crew", "Run #7 · started 21:52", "Accounts", "Tokens by agent"). The "Needs you" eyebrow uses amber text.
- Chat name and time lines: 11 `fa` ("Master · 21:53"); user bubble label 11 `#B9BEEA`.
- Tool-call lines in chat: mono 11 `fa`, prefixed with "↳".
- Counts and times: mono 10.5 or 11 `fa`/`mu`.
- Field label: 11.5 / 500 `mu`; field error: 11 `red`.

### 2.3 Monospace use

Mono is used for: branch and path names, times and durations, commands and code (Bash lines, diff), token counts and all live figures, secrets (password field, 12px), numeric steppers (value 12), sidebar counts, "+351 / −50" line figures, chart axis labels, model chip, tool-call lines, inline code in prose. Figures use tabular digits (design: "tabular mono").

Time and number formatting (from SysTokens, "local time, 24-hour, everywhere"):

| Kind | Format |
|---|---|
| Today | `22:06`; seconds in logs: `22:06:02` |
| This week | `Fri 4 Dec 17:40` |
| This year | `18 Nov` |
| Older | `2 Nov 2025` |
| Durations | `45s`, `14m 20s`, `2h 05m`, `3d 4h` |
| Countdowns | `34:12`, exact time on hover |
| Relative | only "waiting 2m 10s" and "since 21:40" |

---

## 3. Spacing, radii, borders, shadows, fixed dimensions

### 3.1 Spacing scale ("2 pt steps")

| Step | Meaning in the sheet |
|---|---|
| 2 | icon to text in tags (see note in section 9: the tag itself uses gap 4) |
| 4 | tight stacks |
| 6 | buttons in a row |
| 8 | default gap |
| 10 | list padding |
| 12 | card gaps |
| 14 | section gaps, panel padding |
| 18 | page gutter |
| 24 | empty states |

Spacing values observed in DMaster that are off this scale: gaps 1, 5, 7, 9; paddings 5, 7, 9, 11, 13, 16 (for example the sidebar nav row gap 9, needs-you card padding 11 12, figure card padding 9 11, user bubble padding 9 13). Gap tallies in DMaster: 6px x34, 8px x15, 5px x7, 7px x7, 1px x6, 9px x6, 10px x4, 4px x3, 2px x3, 14px x2, 12px x1. Padding values most used: `0 4px`, `0 6px 0 20px` (child crew row), `0 8px`, `0 10px` (button), `9px 11px`, `10px 12px`, `0 11px` (segmented option).

### 3.2 Radii

| Value | Name in sheet | Observed use |
|---|---|---|
| 4 | kbd | Key cap, inline code, checkbox |
| 5 | tags | Tag, colour swatches on sheet |
| 7 | controls | Buttons, inputs, select, stepper, sidebar nav row, palette row (menu items use 6) |
| 8 | rows | Segmented container, search field in sidebar, project button |
| 10 | small cards | Figure card, menu, notice, empty-state inner tiles, diff container, panel-resize demo, status tile in the motion sheet is 12 |
| 12 | cards | Cards, needs-you card, account card, panels in the sheets |
| 14 | dialogs | Dialog (420 wide); composer wrapper; palette in the screens (DPalette uses 14) |
| 16 | palette | Token sheet says palette = 16; empty-state icon tile uses 16 |

Radii in the screens that the sheet does not list: 6 (crew row, segmented option, code block, menu item, model chip; 24x in DMaster), 9 (header icon tile 30x30, count pill), 3 (top corners of sparkline and chart bars: `3px 3px 0 0`; stacked chart bars use 4 on the top end), 1 (diamond, square, tick glyph corners), 50% (dots, round chips), `14px 14px 4px 14px` (user chat bubble), 15 (30x30 collapsed-strip count chip), 9 (switch, 30x18).

### 3.3 Borders

| Item | Width / colour |
|---|---|
| Cards, panels, dividers | 1px `line` |
| Buttons (secondary, outline), menus, dialogs, key caps, tags | 1px `line2` |
| Inputs | 1px `inp`; focused 1px `ac` plus `0 0 0 2px acTint`; error 1px `red` |
| Needs-you card | 1px `rgba(251,191,36,0.55)` (light `rgba(217,119,6,0.55)`) |
| Selected tab (in-panel tabs) | 2px `ac` underline, 1px `line` rule under the tab row |
| Empty-state icon tile | 1.5px dashed `line2` |
| Checkbox | 1.5px (`ac` when on, `line2` when off) |
| Focus (all controls) | 2 pt `ac` ring with 2 pt offset |
| Panel edge | 1px `line` on the inner edge of sidebar and run panel; run strip has 1px `line` on its top |

### 3.4 Shadows and elevation

| Level | Spec |
|---|---|
| Flat | Cards and panels: border only, no shadow |
| Menu | Menus and popovers: "shadowS" plus `line2` border. The sheet names it `shadowS`; the value drawn on the menu sample is `0 8px 24px rgba(0,0,0,0.4)` |
| Dialog | Dialogs and the palette: shadow `0 24px 60px rgba(0,0,0,0.55)` plus a 60% overlay (`rgba(8,7,10,0.6)` in DPalette) |
| Focus | 2 pt accent ring, 2 pt offset |
| Input focus (drawn on sheet) | border `ac` and `0 0 0 2px acTint` |
| Running halo | `0 0 0 3px rgba(74,222,128,0.22)` (light `rgba(22,163,74,0.20)`) |
| Needs-you count ring | `0 0 0 Npx rgba(251,191,36,a)`, N and a from the motion table (section 7) |
| Pill glow (Statuses sheet) | `0 0 0 4px rgba(251,191,36,0.16)` |
| Dragged task card | "large shadow", tilt -1.5 degrees; value not specified |

### 3.5 Fixed dimensions

| Thing | Size |
|---|---|
| Window | 1360 x 860 default; 1000 x 600 minimum |
| Sidebar | 252; compact 56; hidden. Collapse demo on the component sheet draws the collapsed strip 52 wide (see section 9) |
| Run panel | 340; agent tab 430; becomes a sheet under 1180 |
| Header | 54 (the run panel's tab row is also 54) |
| Run strip | 32 (bottom strip, `side` fill, 1px `line` top, 11.5 text; seen in DGraph and DChanges, not in DMaster) |
| Controls | 24 small, 28 default, 32 large (buttons). Inputs, select and the sidebar search field are 30 high; stepper 28; segmented option 26 (22 small) inside a 2px padded container, so 32 (28) overall; icon buttons 28 x 28 (24 x 24 for notice dismiss); sidebar footer icon buttons 32 x 30 |
| List rows | 24 crew; 34 tables; 44 commits. Sidebar nav row 28. Menu item 28. Palette row 32, palette footer 32, palette input row 50. |
| Panels (drag) | 200 to 520; width saved per project; snaps to 200 or 520 at the ends |
| Task board column | 236 (narrow layouts) |
| Dialog | 420 wide (confirmation family); palette dialog 410 x 560 |
| Switch | 30 x 18, knob 12 |
| Checkbox | 15 x 15 |
| Tag | height 20 |
| Needs-you pill | height 24 |
| Count chip | 28 x 28 round (30 x 30 in the collapsed strip) |
| Glyph box | 14 x 14 |
| Header icon tile | 30 x 30, radius 9, fill `s2`, icon 17 in `ac` |
| Dialog icon tile | 34 x 34, radius 10, icon 18 |
| Empty-state icon tile | 52 x 52, radius 16, icon 24 |
| Meters | 5 high (account limits), 6 high (tokens by agent), 4 high (run strip), 4px radius |
| Sparkline | 46 high, bars flex 1 with 2 gap |
| Chart | stacked bars 110 high; line chart viewBox 340 x 120 |
| Resize hit strip | 6 wide |
| Panel sidebar inner padding | 14 10 10 (top, sides, bottom), gap 10 |

### 3.6 Icon sizes

Stroke 1.75 at 16 pt and below, 1.5 at 24 pt and above (design text; the empty-state icon at 24 is drawn at 1.6). Sizes in use: 11 to 13 in tags, steppers, chips, inline; 13 to 14 in buttons (13 in small 24, 14 in default 28 and large 32) and icon buttons (14); 15 in sidebar nav, notices and cards; 16 in the bottom sidebar row and compact rail; 17 in the header tile and the icon sheet swatches; 18 in dialog tiles; 24 in empty states; 32 in the welcome window. Status shapes are not icons; they are drawn as fills so they stay crisp at 14 pt.

### 3.7 Narrow layout rules (1000 x 600, from the note on the canvas)

Below 1180 pt wide:

- Sidebar becomes a 56 pt strip: area icons, the Needs-you count and one status glyph per agent.
- The run panel stops pushing the centre and opens as a sheet over it (⌥⌘0).
- The Needs-you tray shows one card at a time with a pager.
- Three-pane views fold their first pane into a picker above the second.
- The task board scrolls sideways; columns keep 236 pt.
- Run strip drops Master's "now" and tokens out; the figures stay.

---

## 4. The status set

### 4.1 Table

The same glyphs mark agents, runs, workflow steps and server connections. Label text is the status word in the status colour (12 / 500 on the component sheet; 13 / 600 in the Statuses sheet). The word is "always one hover away": every glyph carries a tooltip equal to its name (`title`). Order below is the design's order.

| Status (label) | Glyph | Short description given in the design | Dark | Light | Motion |
|---|---|---|---|---|---|
| Queued | Dashed ring | "waiting for a slot" | `#8B95A5` | `#6B7280` | none (status change only) |
| Held | Hollow square | "a tool server is missing" | `#FB923C` | `#EA580C` | none |
| Starting | Open arc | "session coming up" | `#4ADE80` | `#16A34A` | none (no spinner; static arc) |
| Running | Solid dot with halo | "working" | `#4ADE80` | `#16A34A` | none; steady dot with halo, never a spinner |
| Idle | Hollow ring | "waiting on others" | `#94A3B8` | `#64748B` | none |
| Needs approval | Solid diamond | "waiting on you" | `#FBBF24` | `#D97706` | the count chip ring "breathes" (the only loop); the glyph itself is static |
| Paused | Two bars | "you or a limit paused it" | `#A78BFA` | `#7C3AED` | none |
| Interrupted | Half disc | "turn cut short or app quit" | `#F472B6` | `#DB2777` | none |
| Done | Tick | "finished" | `#7FB9A0` | `#0F766E` | none |
| Error | Triangle | "failed" | `#F87171` | `#DC2626` | none |
| Stopped | Solid square | "ended by you" | `#64748B` | `#475569` | none |

All statuses: on change the glyph cross-fades to the new shape and scales 0.85 to 1 over 160 ms, ease-out (reduce motion: instant swap).

Status mapping for other objects (design text):

- Agent: all 11 statuses.
- Run / step: running, paused, interrupted, done; failed = error; stopped; waiting for you = needs approval; queued; held; skipped = chevron; not started = faint ring. (Chevron and the faint ring are not drawn or sized in the design.)
- Server connection: connected = running; checking = starting; needs login and waiting for sign-in = held; not set up and not checked = queued; failing = error.

The Needs-you pill (Statuses sheet): a 24 high pill, radius 12, padding 0 10, fill `amb` `#FBBF24`, text `#1A1300` 11.5 / 700, with a 6 x 6 diamond (rotated square) in `#1A1300` at its left, gap 6, and a `0 0 0 4px rgba(251,191,36,0.16)` glow. Text: "2 need you". The Statuses sheet states: "Needs you is the only loud thing: solid amber, and the only looping motion in the app (a soft ring that breathes every 2.4 s; a static ring under Reduce motion)." Elsewhere in screens a small amber dot (6 px round, `#FBBF24`) appears after the name of a crew row that has something waiting.

### 4.2 Glyph geometry (from Glyph.dc.html)

The glyph lives in a 14 x 14 box (flex, centred, no shrink). All shapes are centred in it. The artboard spans do not set `box-sizing`, so CSS widths are content widths and borders add to them; the numbers below are the resulting outer geometry. Coordinates are in the 14 x 14 box, origin top-left, y down. The artboard also shows them scaled 2.4x on the Statuses sheet (44 x 44 tile).

| Status | Shape and exact geometry | Fill / stroke |
|---|---|---|
| Running | Filled circle, diameter 8 (centre 7,7). Halo: concentric ring, outer diameter 14 (spread 3), colour = status colour at 22% alpha (light: `rgba(22,163,74,0.20)`) | fill status colour |
| Starting | Open ring, outer diameter 10 (6 + 2 x 2 border), stroke 2, centre-line radius 4. The ring is 270 degrees: the CSS right border is transparent and the box is rotated 45 deg clockwise, so the 90 degree gap is the lower-right quadrant (from the 3 o'clock to the 6 o'clock direction). Ends are butt cuts along radial lines. The arc runs from 6 o'clock clockwise through 9 and 12 to 3 o'clock | stroke 2, status colour, no fill |
| Queued | Dashed ring, outer diameter 10 (7 + 2 x 1.5 border), stroke 1.5, centre-line radius 4.25, CSS `dashed` pattern. Dash length and gap are not specified (the browser draws its default dash); pick a pattern that reads as roughly 8 dashes | stroke 1.5 dashed, no fill |
| Idle | Plain ring, outer diameter 10 (6 + 2 x 2), stroke 2, centre-line radius 4 | stroke 2, no fill |
| Held | Hollow square, outer 10 x 10 (6 + 2 x 2), stroke 2, outer corner radius 1, at (2,2) to (12,12) | stroke 2, no fill |
| Needs approval | Solid square 8 x 8, corner radius 1, rotated 45 degrees about the centre, so a diamond with diagonal about 11.3 (points at (7, 1.34), (12.66, 7), (7, 12.66), (1.34, 7)) | fill |
| Paused | Two solid vertical bars, each 3 wide and 9 high with a 2 gap between them: bar 1 x 3 to 6, bar 2 x 8 to 11, both y 2.5 to 11.5. Total 8 x 9. Square ends | fill |
| Interrupted | Half disc (upper semicircle), radius 5: a 10 x 5 box with top corner radius 5 (flat edge at the bottom). Box x 2 to 12, y 3 to 8; the flat side is on y = 8, the arc peaks at y = 3 | fill |
| Done | Tick drawn as an L-shaped border rotated 45 degrees: a 5 x 9 box (3 + 2, 7 + 2) with only the right and bottom borders, each 2 thick, rotated 45 deg clockwise about the box centre, then moved up 2 (margin-top -2). In the 14 box this is a polyline with centre-line points about (2.76, 6.71), (5.59, 9.54), (11.24, 3.88): a short arm of about 4 and a long arm of about 8, stroke 2, butt caps | stroke 2, no fill |
| Error | Upward triangle, base 10 wide (x 2 to 12) and height 9 (y 2.5 to 11.5), apex at (7, 2.5), sharp corners | fill |
| Stopped | Solid square 8 x 8, corner radius 1, at (3,3) to (11,11) | fill |

Notes for drawing: sizes are the geometry at 14 pt and they are meant to be crisp as fills; do not replace with icon-font glyphs. At other sizes scale uniformly (the Statuses sheet uses scale 2.4, the motion sheet 1.9 to 2.2).

Where the glyph is used (observed in DMaster): sidebar rows (Master row, crew rows, indented 20 and 34 for depth), header next to the title with the word ("Running"), needs-you cards, run panel account cards ("Paused at 5-hour limit"), tokens-by-agent rows, run strip, palette rows, collapsed strip.

---

## 5. Components

Common button/input rules: font is the UI font; focus ring 2 pt `ac` with 2 pt offset; pressed state is "1 step darker fill, no movement"; disabled is opacity 0.45 on the whole control; hover is not specified for buttons (list rows and menu items hover to `s2`, see below).

### 5.1 Buttons (heights 24 / 28 / 32; one size per row)

Common: inline-flex, centred, gap 6, padding 0 10, radius 7, border 1px, no wrap. Label 12 (24 and 28) or 13 (32). Icon 13 (24) or 14 (28, 32). Names of the rows as written: Primary, Secondary, Outline, Ghost, Needs you, Destructive, Confirm destructive.

| Variant | Fill | Text | Border | Weight | Light (derived / observed in LMaster) |
|---|---|---|---|---|---|
| Primary | `ac` | `acOn` | 1px `ac` | 600 | `#4F5BD5` fill, `#FFFFFF` text (observed Send) |
| Secondary | `s2` | `tx` | 1px `line2` | 400 | `#F3F1F6`, `#1B1A21`, `#D5D1DD` (observed) |
| Outline | transparent | `tx` | 1px `line2` | 400 | transparent, `#1B1A21`, `#D5D1DD` (observed Deny) |
| Ghost | transparent | `mu` | 1px transparent | 400 | `#5C5869` text (observed) |
| Needs you | `amb` | `#1A1300` | 1px `amb` | 700 | `#F59E0B` fill (observed Allow once), text `#1A1300` |
| Destructive (asks first) | `rgba(248,113,113,0.08)` | `red` | 1px `rgba(248,113,113,0.45)` | 600 | not drawn; use the light `red` with the observed light tint `rgba(220,38,38,0.06)` and border `rgba(220,38,38,0.40)` |
| Confirm destructive | `red` | `#FFFFFF` | 1px `red` | 600 | not drawn |
| Disabled (any) | same as variant, opacity 0.45 | | | | |

Labels and icons fixed by the design:

- Destructive row label: "Stop…" with icon `circle-stop`; confirm row label: "Remove worktree" with icon `circle-stop`.
- Rule (verbatim): "Destructive actions are always red, end in “…” when they ask first, and the confirming button repeats the verb. Focus: 2 pt accent ring. Pressed: 1 step darker fill, no movement."
- Shortcut inside a button: key text 11, opacity 0.7, weight 400, after the label (for example "Save" "⌘S", "Allow once" "⌘↵").

Icon buttons: "always with a tooltip and an accessible name". 28 x 28, padding 0, centred, icon 14, ghost style (`mu` text) or secondary (for Send and More). Examples: Pause (`pause`), Interrupt (`circle-slash`), Panel (`panel-right`), Close (`x`), Send (`arrow-up`, secondary fill), More (`ellipsis`, secondary fill). Notice dismiss: 24 x 24 ghost with `x` 13, accessible name "Dismiss". Other accessible names in DMaster: "Hide sidebar (⌘0)", "Pause Master", "Interrupt Master (⌘.)", "Toggle run panel (⌥⌘0)", "Hide run panel (⌥⌘0)", "Show run panel (⌥⌘0)", "Roles (⌘8)", "Tool servers (⌘9)", "Settings (⌘,)", "Show sidebar".

### 5.2 Text inputs

| State | Spec |
|---|---|
| Default | Height 30, fill `s1`, border 1px `inp`, radius 7, text `tx` 12.5, padding 0 9, no outline. Label above: 11.5 / 500 `mu`, gap 4. Sample width 200. Sample value "release-check" |
| Focused | Border `ac`, plus `0 0 0 2px acTint` |
| Error | Border 1px `red`; helper text under the field, 11 `red`: "Required for work". Sample placeholder "Paste token" |
| Secret (Keychain) | Type password, value `••••••••••`, mono 12. Label text: "Secret (Keychain)" |
| Disabled | not drawn; use opacity 0.45 as for buttons |

Placeholder colour is not specified.

### 5.3 Multi-line composer ("Message box · every agent message is multi-line")

- Rule text on the sheet: "Long messages wrap and grow to 12 lines, then scroll. ⌘↵ sends, ↵ adds a line."
- Textarea: fill `s1`, border 1px `inp`, radius 7, font 12.5, line-height 1.5, padding 7 9, no resize handle, rows 2 on the sheet.
- Master composer (DMaster): wrapper border 1px `line2`, radius 14, fill `s1`, padding 10 12, gap 8; textarea has no border or fill inside it (transparent, padding 0), rows 3, placeholder "Reply to Master…". Footer row gap 10: hint text 11 `fa` "⌘↵ send · ↵ new line · @ mention an agent · ⌘L focus", spacer, primary 28 button "Send" with `arrow-up` 13.
- Answer box in a Needs-you card: textarea rows 2, placeholder and aria label "Your answer… long answers are fine. ⌘↵ sends".

### 5.4 Choice controls

| Control | Spec |
|---|---|
| Select | Button, height 30, width 150 in the sample, fill `s1`, border `inp`, radius 7, text 12.5 `tx`, padding 0 8 0 9, gap 8, `chevron-down` 13 in `mu` at the right. Label "Select"; sample value "sonnet" |
| Stepper | Height 28, border `inp`, radius 7, fill `s1`; minus and plus buttons 24 x 26 (icons `minus` and `plus` at 12, accessible names "Less" and "More"), mono 12 value in a 40 wide centred cell. Label "Stepper"; sample value "5" |
| Switch | 30 x 18, radius 9, 1px border. On: fill and border `ac`, knob 12 round `acOn` at left 14, top 2. Off: fill `s3`, border `line2`, knob `mu` at left 2 |
| Checkbox | 15 x 15, radius 4, border 1.5. On: fill and border `ac`, `check` 11 with stroke 3 in `acOn`. Off: transparent, border `line2`. Some (mixed): drawn with `ac` fill and a `minus` 11 stroke 3 in `acOn`. Labels: "On", "Off", "Some"; label 12.5, gap 7 |
| Button select | Every single-line choice, each option with an icon. Container fill `s1`, border 1px `line`, radius 8, padding 2. Option height 24, padding 0 10, radius 6, gap 5, icon 13, text 12. Selected: fill `s3`, text `tx`, weight 600. Unselected: transparent, text `mu`, weight 400. Role radio group. Samples: "Shared checkout" (`folder`), "Own worktree" (`git-fork`, selected), "No files" (`ban`) |
| Radio button | "Radio buttons only where an option needs a second line to explain it." Not drawn. |
| Rule | "Segmented controls switch views; button selects set values." |

### 5.5 Tags

Height 20, padding 0 7, gap 4, radius 5, 1px border, text 11 / 500, no wrap. Optional leading icon 12.

| Tag (text as written) | Fill | Text | Border | Icon |
|---|---|---|---|---|
| Shared | `s2` | `tx2` | `line2` | none |
| Needs review | `acTint` | `#B9BEEA` | `rgba(165,180,252,0.5)` | `eye` |
| Waiting at gate | `rgba(251,191,36,0.07)` | `#FBBF24` | `rgba(251,191,36,0.55)` | none |
| Invalid | `rgba(248,113,113,0.08)` | `#F87171` | `rgba(248,113,113,0.45)` | none |
| Paused | `rgba(167,139,250,0.08)` | `#A78BFA` | `rgba(167,139,250,0.45)` | none |
| Merged | `rgba(74,222,128,0.09)` | `#4ADE80` | `rgba(74,222,128,0.09)` | none |
| This project | `s2` | `tx2` | `line2` | `folder-open` |
| Global | `s2` | `tx2` | `line2` | `globe` |

Key cap: 10.5 UI font, `mu` text, fill `s2`, 1px `line2` border, radius 4, padding 0 5, line-height 16, no wrap. Samples: "⌘K", "⌥⌘0", "⇧⌘⌫". Pill counters (sidebar "1 to review"): 10.5 `tx` on `s3`, radius 9, padding 1 7.

### 5.6 Cards

- Generic card: fill `s1`, border 1px `line`, radius 12, padding 14 16 (sheet panels); small card (figure card): radius 10, padding 10 12 on the sheet, 9 11 in the run panel.
- Needs-you card (DMaster): fill `ambCard`, border 1px `rgba(251,191,36,0.55)`, radius 12, padding 11 12, internal gap 7. Row: status glyph, agent name as link (`ac`, 12 / 500, no underline), "wants approval" (or "asks you") in amber 12, spacer, wait time mono 10.5 `fa` ("waiting 2m 10s", "5m 02s"). Then the command in a code block (mono 11.5, fill `#141317`, border `inp`, radius 6, padding 5 8) such as "Bash(cargo add governor@0.6 --features dashmap)". Then explanation text 11.5 `mu` with inline code. Then actions row (gap 6): "Allow once" with key hint "⌘↵" (Needs you button, 28), "Always for Developer" (secondary), spacer, "Deny" (outline). Question card: "Leader #1" "asks you", question text 12.5 line-height 1.45, answer box (5.3). Two cards sit in a 2-column grid, gap 12, in a band with padding 12 18 and a bottom `line` rule.
- Sidebar Needs-you card: border 1px `rgba(251,191,36,0.55)`, fill `rgba(251,191,36,0.07)`, radius 8, padding 6 8, `shield-alert` 15 in amber (question cards use `message-circle-question`); title 12 / 600 ("Developer #1 · approval", "Leader #1 · question"); second line mono 10.5 `tx2` or 11 `tx2`.
- Account card (run panel): fill `s1`, radius 12, padding 9 11, border `line`; the paused one has border `rgba(167,139,250,0.45)`.
- Message bubbles: user bubble fill `acTint`, radius `14px 14px 4px 14px`, padding 9 13, max-width 520, right aligned; replies are plain text, max-width 620, gap 6.

### 5.7 List rows

- Crew row: height 24, radius 6, gap 6, text 12; padding left 6 for the root, 20 for a child, 34 for a grandchild, right 6. Content: 14 glyph box, role icon (14, `mu`), name, optional 6 px amber dot, spacer, count in mono 10.5 `fa` ("412k"). Finished rows show the name in `fa` colour. States: rest transparent, hover `s2`, selected `sel`. On the component sheet each row also shows a right-aligned word column 56 wide, 10.5 `fa` ("default", "hover", "selected").
- Section header in crew list: eyebrow "Crew", count in mono, right side "Live · Past" toggle (Live is `tx` 600, Past `fa`).
- "Names of agents and roles are always links": link style `ac`, weight 500, no underline. A link opens the agent in the run panel, or the role in Roles. Sample wording: "Started by Leader #1 · role Developer. A link opens the agent in the run panel, or the role in Roles."
- Sidebar nav row: height 28, padding 0 8, radius 7, gap 9, icon 15, text 12.5. Selected: fill `sel`, text `tx` 600, icon `ac`; others text `tx2` 400, icon `mu`. Right side holds a glyph, a mono count, or "⌘1" key hint 10.5 `fa`.
- Other row heights: 34 in tables, 44 for commits (not drawn on the system sheets).

### 5.8 Tabs and segmented control

- Segmented control (switches a view): container fill `s1`, border 1px `line`, radius 8, padding 2. Option height 26 (22 small), padding 0 11, radius 6, text 12. Selected fill `s3`, text `tx`, weight 600; unselected transparent, `mu`, weight 400. Role tablist. Samples: "Run | Agent | Graph | Timeline" (large), "Day | Week | Month" (small, "Week" selected). In the run panel the large one sits in a 54 high header.
- Tabs inside a panel: row with gap 18 and a 1px `line` bottom rule; each tab text 12.5, padding-bottom 8, margin-bottom -1. Selected: `tx`, 600, 2px `ac` underline; unselected `mu`, 400, 2px transparent. Samples: "Activity", "Task", "Changes".

### 5.9 Scope switch

Row: text "Saved in" (12.5), then a segmented control (size 26) with "This project" and "Global" ("This project" selected), then note 11.5 `fa`: "Never “Only this project” or “Global | This project”." Title of the sample: "Scope choice · one wording everywhere". (The `This project` and `Global` tags use `folder-open` and `globe`.)

### 5.10 Menus

Width 230 on the sample, fill `s1`, border 1px `line2`, radius 10, shadow `0 8px 24px rgba(0,0,0,0.4)`, padding 5, text 12.5. Item: height 28, padding 0 8, radius 6, gap 8, icon 14, label, right-aligned key cap. Hover / highlighted item: fill `sel`. Samples: "Pause" (`pause`, ⌥⌘P, highlighted), "Interrupt turn" (`circle-slash`, ⌘.), "Copy name" (`copy`), "Stop…" (`circle-stop`, ⇧⌘⌫, text `red`). Rules (verbatim): "Destructive items sit last, in red, after a gap. Every item shows its shortcut if it has one." Motion: fades in with a 4 pt slide from its anchor, 120 ms.

### 5.11 Confirmation, unsaved changes, changed on disk (one pattern each)

Shared dialog frame: width 420, fill `s1`, border 1px `line2`, radius 14, shadow `0 24px 60px rgba(0,0,0,0.55)`, padding 18 18 14, gap 12. Top row (gap 12): 34 x 34 icon tile radius 10 with an 18 icon; then title 14.5 / 700 and body 12.5 `tx2` line-height 1.5 (gap 6). Actions row: gap 8, right aligned, 28 high buttons. Rule (verbatim): "A destructive confirmation always lists what will be lost. Esc cancels; ↵ triggers the non-destructive default, never the red button."

| Pattern | Icon tile | Title | Body | Buttons |
|---|---|---|---|---|
| Confirm (destructive) | red tint `rgba(248,113,113,0.08)`, `trash-2` in `red` | "Remove worktree agent/dev-3-docs?" | "Deletes the folder and the branch. **You will lose:** uncommitted changes to `docs/api.md` (+40 lines) and 2 commits not merged into main." (file name in mono 11.5) | "Cancel" (secondary), "Remove worktree and branch" (confirm destructive, `red` fill, white text, 600) |
| Unsaved changes | `acTint`, `square-pen` in `ac` | "Save changes to Developer?" | "You changed the model, the system prompt and 2 allowed commands. If you don’t save, these changes are lost." | Left: "Don’t save" (destructive style); spacer; "Cancel" (secondary); "Save" with key hint "⌘S" (primary, 600). Default (↵) is Save |
| Changed on disk | amber tint `rgba(251,191,36,0.07)`, `triangle-alert` in amber | "release-check.yaml changed on disk" | "Leader #1 saved a new version at 21:50 while you were editing. Choose which version to keep; the other is kept in the workflow’s history." | Left: "Compare" (ghost); spacer; "Load the file’s" (secondary); "Keep mine" (primary, 600) |

Inline variant of changed-on-disk (a notice, 5.12): "**release-check.yaml changed on disk** while you were editing." with buttons "Keep mine" (secondary 24) and "Load file" (ghost 24) and dismiss.

Dialogs open with an overlay fade 0 to 60% and the dialog scaling 0.97 to 1 (160 ms ease-out).

### 5.12 Errors and notices ("dismissible, stacked at the top of the centre, newest first")

Row: flex, gap 10, radius 10, padding 7 8 7 11, text 12.5, text block line-height 1.4 and flexible, icon 15, optional action buttons (ghost 24), and a dismiss button (24 x 24, `x` 13, accessible name "Dismiss"). Role status. Stacked with gap 6. Max width 620 in the centre column.

| Kind | Fill | Border | Icon (colour) | Text as written | Actions |
|---|---|---|---|---|---|
| Info | `acTint` | 1px `rgba(165,180,252,0.5)` | `info` (`#B9BEEA`) | "Restoring opens this version in the editor. Nothing is saved until you press Save." | Dismiss |
| Warning (Needs you tone) | `rgba(251,191,36,0.07)` | `rgba(251,191,36,0.55)` | `triangle-alert` (`#FBBF24`) | "**release-check.yaml changed on disk** while you were editing." | "Keep mine" (secondary), "Load file" (ghost), Dismiss |
| Error | `rgba(248,113,113,0.08)` | `rgba(248,113,113,0.45)` | `circle-alert` (`#F87171`) | "**Background process:** git worktree add failed — branch already exists." | "Copy details" (ghost with `copy` 13), Dismiss |
| Paused account | `rgba(167,139,250,0.08)` | `rgba(167,139,250,0.45)` | `pause` (`#A78BFA`) | "**work** is paused at its 5-hour limit until 22:40." | "Resume now" (ghost), Dismiss |
| Success | `rgba(74,222,128,0.09)` | `rgba(74,222,128,0.09)` | `check` (`#4ADE80`) | "Billing guard passed on both accounts." | none |

Rules (verbatim): "Dismissed notices stay in Settings › Log. Errors keep a Copy details action. Only Needs you uses amber fill." Another observed error in DMaster: "WebChrome #1 failed: localhost:8080/docs refused the connection." with action "Open agent" (ghost) and Dismiss; the agent name is a link and the address is mono 11.5.

### 5.13 Empty states ("say what will appear and what causes it")

Card: fill `s1`, border 1px `line`, radius 12; content centred in a column with gap 10 and padding 24. Icon tile 52 x 52, radius 16, border 1.5 dashed `line2`, icon 24 (stroke 1.6) in `ac`. Title 15 / 600. Text 12.5 `mu`, line-height 1.55, max width 380. Samples:

- `square-kanban`: "Nothing blocked" / "An agent moves its task here when it can’t continue, with a note saying why."
- `package`: "No artifacts yet" / "Plans, reports and diffs that agents hand to each other by name appear here, newest first."

Sample in Master: display 24 / 700 heading "What should Master do in harbor?".

### 5.14 Live figures

- Figure card: fill `s1`, border `line`, radius 10. Label 11 `fa` ("Tokens in", "Cost estimate", "Lines", "Limit"; run panel also "Lines changed", "Agents"). Value mono 500, 20 on the sheet and 19 in the screens, margin-top 2, no wrap. Sub-line 11 `mu`, margin-top 1.
- Sheet samples: Tokens in "1.71M" / "118k out"; Cost estimate "≈$11.40" / "API prices"; Lines "+351" (`add`) "−50" (`dele`) / "9 files"; Limit "62%" / "resets 01:10". Run panel adds: "118k out · 1.32M cached", "API prices · you pay flat", "9 files · 3 branches", "3 running · 1 paused".
- Limit meter row: label 12 `mu` (width 60 on sheet, 44 in the panel), track height 5 `s3` radius 5, fill `ac` (62%); value mono 11 `mu` ("62% · 01:10"). Paused row: fill `vio`/violet `#A78BFA`, value text violet "paused · 34:12".
- Money rule (verbatim): "Any money figure starts with ≈ and ends in “est.” or sits under “Cost estimate”. Figures count up over 400 ms when they change; never more than 4 updates a second."

### 5.15 Charts

- Stacked bars by account: legend dots 10 x 10 radius 3 + label 11.5 `mu` ("personal", "work"); bars share the plot (110 high, gap 4, 1px `line2` baseline); segment gap 2; top segment radius `4px 4px 0 0`; series colours slot 1 and 2 from 1.3. Each bar has a tooltip title like "M: personal 2.2M · work 0.4M".
- Line chart (limit use): viewBox 340 x 120; plot x 5 to 335, baseline y 110 (1px `line2`); limit line at y 10 dashed (4 4), 1px `red`, label "limit" 10 `mu` right aligned at (335,6); series lines 2 wide, round joins and caps; end marker 4 radius circle with 2 `s1` stroke; paused band `rgba(167,139,250,0.08)` x 275 to 340; label "work paused 22:01" 10.5 `vio` right-aligned at x 267, y 26. Aria label: "5-hour limit use today: personal at 62%, work reached 100% at 22:01 and paused".
- Horizontal bars to compare: "tokens by agent" in the run panel: row = glyph, name 12 (92 wide), bar 6 high (`s3` track, slot 1 fill), value mono 11 `mu` right aligned (38 wide), gap 7.
- Sparkline ("Tokens per minute"): 46 high bars, flex 1, gap 2, radius `3px 3px 0 0`, slot 1 at opacity 0.55, latest bar at opacity 1, 1px `line2` baseline; axis labels mono 10 `fa` ("21:52" left, "22:06" right); caption "142k now".
- Rules (verbatim): "No dual axes. Thin marks, 4 pt rounded ends, 2 pt gaps between stacked segments, recessive grid. Every chart has a hover tooltip with exact values and a table view (⌥-click the title)."

### 5.16 Diff view ("unified or split, stage per hunk")

Container border 1px `line`, radius 10, overflow hidden. Hunk header bar: fill `s2`, padding 4 8 4 12, gap 6; hunk text mono 11 `mu` ("@@ -14,9 +14,15 @@ pub fn router"); spacer; buttons 24 high: "Stage hunk" (secondary, `plus` 13) and "Discard hunk…" (ghost). Lines: mono 12, line-height 21; two gutters (old and new line number) each 36 wide, right-aligned, `fa`; sign column 14. Context: `tx2` text, no fill. Removed: fill `rgba(248,113,113,0.09)`, sign "-" and text `red`. Added: fill `rgba(74,222,128,0.09)`, sign "+" and text `add` colour. Unified vs split toggle is not drawn (the title says "unified or split"). Light values for the row fills are not drawn.

### 5.17 Resize and collapse handles

- Resize handle: a 6 wide strip on the panel edge, fill `bg`, cursor `col-resize`; on hover a 2 wide `ac` line at x = 2. Copy: "Hover the edge: a 2 pt accent line and the resize cursor. Drag between 200 and 520. Double-click resets." Panel width saved per project.
- Collapsed panel strip (sample 52 wide, fill `side`, padding-top 10, gap 8): the show-toggle button 28 x 28 (secondary; `panel-left`, "Show sidebar"), a 30 x 30 round amber count chip with "2" (800 weight, `#1A1300`), then live status glyphs. Copy: "Collapsed panels leave a strip with their toggle, the Needs-you count and live status. ⌘0 sidebar · ⌥⌘0 run panel."
- Header buttons: "Hide sidebar (⌘0)" top right of the sidebar; "Toggle run panel (⌥⌘0)" in the header; "Hide run panel (⌥⌘0)" in the run panel header.

### 5.18 Other components seen in the screens

- Palette dialog (DPalette): 410 x 560, fill `s1`, border `line2`, radius 14, shadow as dialog, over a `rgba(8,7,10,0.6)` overlay. Input row 50 high with `search` 17 `mu`, field (30 high, placeholder "Search everything, or type > for commands") and an "esc" key cap. Section labels as eyebrows ("Recent", "Go to"); rows 32 high, radius 7, gap 9, 12.5 text, icon 15 `mu`, name 500 then description `mu`, key hint on the right; selected row `sel`. Footer row 32 high, 1px `line` top, 11 `fa`: "↑↓ move · ↵ open · ⇥ next kind". Three states are shown side by side on the board: "Empty query: recent items", "Typed query: grouped by kind", "Command mode: actions" (the ">" prefix).
- Sidebar (252): project button (name 15 / 700 with `chevron-down` 13, mono 11 `fa` "~/code/harbor · main ↑2"), search button 30 high "Search or run…" with "⌘K", area list, "Needs you" block, "Work" group, "Crew" group, a footer row (1px `line` top, padding-top 8) with icon buttons 32 x 30 for Roles, Tool servers, Settings and, right aligned, "Billing guard" (11, `add` colour, `shield-check` 13, tooltip "Billing guard: passed on personal and work").
- Header (54): icon tile 30 x 30 + title row (15 / 700 + glyph + status word) and subtitle 12 `mu` + model chip + Pause, Interrupt and panel buttons (28 x 28).
- Run panel (340): header with segmented control "Run | Agent | Graph | Timeline" and hide button; body padding 14 gap 14; eyebrow "Run #7 · started 21:52" with duration "14m 20s" mono 11 `mu`; 2 x 2 grid of figure cards (gap 8); sparkline; "Accounts" cards; "Tokens by agent".
- Run strip (32): glyph, bold name "Master" 600, status text, key hint, then figures mono 11.5 ("1.71M in · 118k out", "≈$11.40 est.", "+351 −50", "personal" meter 44 x 4 with "62%", "work" with paused glyph and countdown "34:12"), and a 24 x 24 show-run-panel button.
- Chat column: padding 16 18, gap 14, text 13.5 / 1.5.

---

## 6. Icons

All icons are Lucide, "shipped with the widget library, bundled as SVG". 89 icons on the icon sheet. Stroke 1.75 at 16 pt and below, 1.5 at 24 pt and above; round caps and joins; 24 x 24 viewBox; no fill; colour inherits (`mu` at rest, `tx` on hover or selection, status or `ac` colour when meaning state). "An icon that means a state is always paired with a colour or a word." The sheet draws every icon at 17 pt in a 30 x 30 swatch (radius 8, fill `s2`).

Sizes and screens below were tallied from the SVGs in all Round 2 artboards (system, dark screens, light screens and 1000 x 600 screens). "Sizes used" is `size: count`. Screen names are artboard file names (without `.dc.html`); the index at the end of this file gives their titles. "no round-2 screen draws it" means the icon appears on the icon sheet only.

| Lucide icon | Stands for | Sizes used (pt: count) | Screens (round 2) |
|---|---|---|---|
| `bot` | Master, agents, an agent step | 15: 38, 11: 15, 13: 14, 17: 8, 16: 5, 24: 1, 12: 1 | 41 screens incl. DAgent, DArtifact, DChanges, DCodeReport |
| `inbox` | Needs you | 17: 3, 24: 1, 15: 1 | DNeeds, DNeedsEmpty, DPalette, LNeeds |
| `square-kanban` | Tasks | 15: 39, 17: 4, 16: 4, 24: 1 | 42 screens incl. DAgent, DArtifact, DChanges, DCodeReport |
| `book-open` | Notes and artifacts | 15: 37, 17: 4, 16: 4 | 41 screens incl. DAgent, DArtifact, DChanges, DCodeReport |
| `git-branch` | Code, branches | 15: 39, 13: 9, 17: 5, 16: 4 | 41 screens incl. DAgent, DArtifact, DChanges, DCodeReport |
| `workflow` | Workflows | 15: 38, 17: 4, 16: 4, 12: 2, 13: 1, 11: 1 | 41 screens incl. DAgent, DArtifact, DChanges, DCodeReport |
| `chart-column` | Usage, reports | 15: 37, 16: 4, 17: 2 | 41 screens incl. DAgent, DArtifact, DChanges, DCodeReport |
| `users` | Roles | 16: 41, 17: 4, 12: 3 | 41 screens incl. DAgent, DArtifact, DChanges, DCodeReport |
| `plug` | Tool servers | 16: 37, 17: 3, 13: 2, 12: 1, 15: 1 | 37 screens incl. DAgent, DArtifact, DChanges, DCodeReport |
| `sliders-horizontal` | Settings | 16: 41, 17: 2, 15: 1 | 41 screens incl. DAgent, DArtifact, DChanges, DCodeReport |
| `search` | Search, ⌘K | 14: 37, 17: 2 | 37 screens incl. DAgent, DArtifact, DChanges, DCodeReport |
| `network` | Run graph | 17: 1, 32: 1 | DGraph, DWelcome |
| `chart-gantt` | Timeline | 17: 1 | DTimeline |
| `pause` | Pause | 14: 11, 13: 4, 15: 3 | 13 screens incl. DAgent, DGraph, DMaster, DMasterEmpty |
| `play` | Resume, run | 13: 10, 14: 4 | 7 screens incl. DMaster, DMasterStates, DPast, DSettings |
| `circle-stop` | Stop (destructive) | 14: 8, 13: 4, 15: 3 | 8 screens incl. DAgent, DPalette, DPast, DWfRun |
| `circle-slash` | Interrupt turn | 14: 9, 13: 2, 15: 1 | 10 screens incl. DAgent, DMaster, DMasterEmpty, DMasterStates |
| `shield-alert` | Approval | 15: 35 | 35 screens incl. DAgent, DArtifact, DChanges, DCodeReport |
| `message-circle-question` | Question | 15: 34, 12: 1 | 34 screens incl. DAgent, DArtifact, DChanges, DCodeReport |
| `unplug` | Held spawn | 15: 4 | DNeeds, LNeeds |
| `door-open` | Gate | 15: 3, 13: 3, 14: 3, 12: 1, 11: 1 | DNeeds, DWfEditor, DWfLibrary, DWfRun, DWfStep, LNeeds |
| `shield-check` | Billing guard passed | 13: 39 | 37 screens incl. DAgent, DArtifact, DChanges, DCodeReport |
| `panel-left` | Sidebar | 14: 39, 15: 1 | 39 screens incl. DAgent, DArtifact, DChanges, DCodeReport |
| `panel-right` | Run panel | 13: 35, 14: 14, 15: 1 | 43 screens incl. DAgent, DArtifact, DChanges, DCodeReport |
| `panel-bottom` | Bottom strip | 17 in the icon sheet only | no round-2 screen draws it |
| `arrow-up` | Send | 13: 8, 14: 3, 12: 2 | 10 screens incl. DAgent, DMaster, DMasterEmpty, DMasterStates |
| `x` | Close, dismiss, deny | 13: 19, 12: 7, 14: 6, 11: 5 | 20 screens incl. DAgent, DGraph, DMaster, DMasterStates |
| `check` | Done, allow, approve | 12: 67, 11: 11, 14: 4, 15: 3, 13: 2 | 16 screens incl. DChanges, DHistory, DMasterEmpty, DMatrix |
| `plus` | Add | 14: 13, 12: 13, 13: 11 | 20 screens incl. DChanges, DGraph, DHistory, DLimits |
| `minus` | Zoom out | 12: 9, 11: 3, 14: 1 | DChanges, DGraph, DLimits, NChanges, SysComponents |
| `chevron-down` | Menu, select | 13: 54, 12: 4 | 40 screens incl. DAgent, DArtifact, DChanges, DCodeReport |
| `chevron-right` | Disclosure, link to | 12: 12, 11: 12, 13: 3, 14: 2 | 7 screens incl. DNeeds, DTimeline, DWfLibrary, DWfRun |
| `chevron-left` | Previous | 13: 1 | NMaster |
| `arrow-left` | Back | 14: 6 | DGraph, DNoteHistory, DTimeline, DWfEditor, DWfRun, DWfStep |
| `scan` | Zoom to fit | 14: 1 | DGraph |
| `maximize-2` | Pop out a panel | 14: 2 | DAgent, LAgent |
| `file` | File | 13: 2 | DRoles, NRoles |
| `file-text` | Activity entry | 15: 1 | DPalette |
| `sticky-note` | Note | 12: 20, 15: 2 | DPalette, DTasks, DTasksEdit, DTimeline, LTasks, NTasks |
| `package` | Artifact | 13: 7, 15: 2, 12: 1, 24: 1 | DArtifact, DPalette, DTimeline, SysComponents2 |
| `history` | History | 14: 1 | DNotes |
| `clock` | Expired, waiting | 12: 3 | DNeeds, DNeedsEmpty, LNeeds |
| `trash-2` | Remove, clear | 13: 10, 14: 4, 18: 4 | 11 screens incl. DArtifact, DRoles, DServers, DTasks |
| `square-pen` | Edit | 13: 7, 14: 2, 12: 1, 18: 1 | 7 screens incl. DMatrix, DNoteConflict, DNotes, DServers |
| `copy` | Copy, duplicate | 13: 7, 14: 2 | DArtifact, DMasterStates, DWfLibrary, SysComponents2 |
| `ellipsis` | More actions | 13: 5, 14: 1 | DWfLibrary, SysComponents |
| `grip-vertical` | Drag handle | 14: 35 | DTasks, DTasksEdit, LTasks, NTasks |
| `git-merge` | Merge | 13: 3 | DWorktrees |
| `git-commit-horizontal` | Commit | 14: 1, 13: 1 | DChanges, NChanges |
| `upload` | Push | 14: 5 | DChanges, DCodeReport, DHistory, DWorktrees, NChanges |
| `download` | Pull, import, export | 14: 8 | 8 screens incl. DChanges, DCodeReport, DHistory, DServerImport |
| `git-pull-request` | Pull request | 14: 1 | DHistory |
| `folder-open` | Project, this project | 12: 5, 16: 5, 13: 2, 14: 2, 15: 1 | 8 screens incl. DChanges, DPalette, DRoles, DWelcome |
| `key-round` | Token | 13: 1 | DServerEdit |
| `globe` | Global, browser sign-in | 12: 5, 13: 3, 14: 2 | 7 screens incl. DNeeds, DPast, DServerEdit, DServers |
| `terminal` | Shell, local command | 17 in the icon sheet only | no round-2 screen draws it |
| `refresh-cw` | Reload, check, test | 14: 2, 13: 1 | DRoles, DServers |
| `circle-alert` | Error notice | 15: 8 | 8 screens incl. DAgent, DMaster, DMasterStates, LAgent |
| `triangle-alert` | Warning, invalid file | 15: 3, 18: 2, 13: 1 | DNoteConflict, DRoles, DWfEditor, DWfLibrary, SysComponents2 |
| `info` | Info notice | 15: 6, 12: 1 | 7 screens incl. DArtifact, DLimits, DMasterStates, DNoteHistory |
| `bell` | Notifications | 14: 3 | DNeeds, DNeedsEmpty, LNeeds |
| `gauge` | Limits | 17 in the icon sheet only | no round-2 screen draws it |
| `coins` | Cost estimate | 17 in the icon sheet only | no round-2 screen draws it |
| `diff` | Lines changed | 17 in the icon sheet only | no round-2 screen draws it |
| `layers` | Worktrees | 17 in the icon sheet only | no round-2 screen draws it |
| `repeat` | For each item | 17 in the icon sheet only | no round-2 screen draws it |
| `eye` | Read by, review | 12: 16 | DNoteConflict, DNotes, DWfLibrary, SysComponents |
| `lock` | Keychain secret | 12: 2 | DServerEdit |
| `zap` | Now, reconnect · model: haiku | 13: 5 | DAgent, DRoles, DServers, LAgent, NRoles |
| `filter` | Filter | 14: 1 | DPast |
| `undo-2` | Discard, restore | 14: 2 | DChanges, DNoteHistory |
| `move` | Dragging | 12: 2 | DTasks, LTasks |
| `command` | Commands | 17 in the icon sheet only | no round-2 screen draws it |
| `scroll` | Model: fable | 13: 2 | DRoles, NRoles |
| `mountain` | Model: opus | 13: 2 | DRoles, NRoles |
| `feather` | Model: sonnet | 13: 2 | DRoles, NRoles |
| `circle-dot` | Effort: default | 13: 1 | DRoles |
| `signal-low` | Effort: low | 13: 1 | DRoles |
| `signal-medium` | Effort: medium | 13: 1 | DRoles |
| `signal-high` | Effort: high | 13: 1 | DRoles |
| `signal` | Effort: xhigh | 13: 1 | DRoles |
| `flame` | Effort: max | 13: 1 | DRoles |
| `user` | Account: personal | 13: 2 | DRoles, NRoles |
| `briefcase` | Account: work | 13: 2 | DRoles, NRoles |
| `folder` | Files: shared checkout | 13: 3 | DRoles, NRoles, SysComponents |
| `git-fork` | Files: own worktree | 13: 3 | DRoles, NRoles, SysComponents |
| `ban` | None, no files, not available | 13: 7 | DMatrix, DRoles, DServerEdit, NRoles, SysComponents |
| `contrast` | Partly pre-approved | 13: 1 | DMatrix |
| `circle-help` | Asks first | 13: 1 | DMatrix |

Common size conventions: sidebar nav rows 15; sidebar footer and compact rail 16; header tile 17; default buttons 14 (small 13); icon buttons 14; notice icons 15 (dismiss 13); dialog tiles 18; empty states 24; inside tags 12; steppers 12; welcome window large (network 32 at stroke 1.5).

Icons that appear in the screens but are not on the icon sheet (found inside DPalette rows and similar): none other than the same set (palette uses `package`, `file-text`, `workflow`, `plug`, `bot`, `inbox`, `square-kanban`, `git-branch`).

---

## 7. Motion

Rules (verbatim): "Nothing else loops. No spinners: running is a steady dot with a halo. Motion never delays input. Everything honours the macOS Reduce motion setting, read at launch and on change." Subtitle: "Short transitions only, each buildable with GPUI animations."

| What | What moves | Trigger | Duration | Easing | Reduce motion |
|---|---|---|---|---|---|
| Status change | Glyph cross-fades to the new shape and scales 0.85 to 1 (the outgoing glyph scales down about 0.9 while fading) | Agent / run / step / server status changes | 160 ms | ease-out | Instant swap |
| Needs you (the only loop) | Amber ring around the count grows 0 to 4 pt and fades 0.6 to 0; repeats while anything waits | Anything waiting for you (count above 0) | 2400 ms cycle | ease-in-out | Static 4 pt ring |
| New waiting item | Card slides down 8 pt and fades in; sidebar count pops 1 to 1.12 to 1 | A new item arrives in Needs you | 220 ms (card) / 180 ms (count) | cubic-bezier(.2,.8,.2,1) | Fade only, 120 ms |
| Item resolved | Card collapses its height and fades; resolved row slides into the list | An item is answered, allowed or denied | 200 ms | ease-in | Instant |
| New list item | Row fades in from 4 pt below; others shift down | A row is added to a list | 180 ms | ease-out | Fade only |
| Live figure | Number counts from old to new value; digits are tabular so width holds | A figure changes (tokens, cost, lines, limits) | 400 ms, max 4 updates/s | ease-out | Jump to value |
| Bar or meter | Fill width animates to the new value | A meter or bar value changes | 300 ms | ease-out | Jump |
| Panel collapse / expand | Width animates; content fades out first, then in | Toggle sidebar or run panel | 200 ms (content 120 ms) | cubic-bezier(.3,0,.2,1) | Instant |
| Panel resize | Follows the pointer, no easing; snaps to 200 or 520 at the ends | Dragging the panel edge | live | none ("—") | Same |
| Area switch | Centre content cross-fades; header title slides 6 pt | Switching area (⌘1 to ⌘9 etc.) | 160 ms | ease-out | Cross-fade 100 ms |
| Dialog / palette open | Overlay fades 0 to 60%; dialog scales 0.97 to 1 and fades in | Opening a dialog or ⌘K | 160 ms | ease-out | Fade only |
| Menu | Fades in, 4 pt slide from its anchor | Opening a menu | 120 ms | ease-out | Fade only |
| Drag a task | Lifted card tilts −1.5 degrees with a large shadow; drop slot opens 92 pt | Picking up a task card | 120 ms lift, 180 ms slot | ease-out | No tilt |
| Graph node arrives | Node fades and scales 0.9 to 1; its link draws from parent. Full width draws a top-down tree; the run panel (340) draws an indented tree, one agent per row, and the view refits to show it | A new agent node appears | 240 ms | ease-out | Fade only |
| Message on a link | Count badge on the link ticks up with the figure rule | A message passes between agents | 400 ms | ease-out | Jump |
| Chat streaming | Text appends; view follows only if already at the bottom | Streaming chunks | per chunk | none ("—") | Same |

Storyboards drawn on the sheet (for building the animation):

- Status change, running to needs approval, drawn at 0 / 60 / 100 / 160 ms: running glyph at scale 2.2 and opacity 1 (display scale); at 60 ms running at scale 2.0, opacity 0.5; at 100 ms needs-approval at scale 1.9, opacity 0.6; at 160 ms needs-approval at scale 2.2, opacity 1. (2.2 is just the sheet's magnification, so the new glyph goes from about 0.86 to 1.0 of its size.)
- Needs-you breathing, one cycle drawn at 0 / 600 / 1200 / 2400 ms on a 28 x 28 round amber chip: ring `0 0 0 0px rgba(251,191,36,0.6)`, then `0 0 0 2px` at alpha 0.4, then `0 0 0 4px` at alpha 0.15, then `0 0 0 0px` at alpha 0.

The row for "Needs you" has an amber tint background on the sheet; the other rows are plain.

---

## 8. Keyboard shortcuts and menu bar

Title on the sheet: "Standard Mac shortcuts kept; everything else reachable from ⌘K too".

### 8.1 Shortcuts

| Group | Keys | Action |
|---|---|---|
| Go to | ⌘1 | Master |
| Go to | ⌘2 | Needs you |
| Go to | ⌘3 | Tasks |
| Go to | ⌘4 | Notes and artifacts |
| Go to | ⌘5 | Code |
| Go to | ⌘6 | Workflows |
| Go to | ⌘7 | Usage |
| Go to | ⌘8 | Roles |
| Go to | ⌘9 | Tool servers |
| Go to | ⌘, | Settings |
| Go to | ⌘[ / ⌘] | Back / forward |
| Search and panels | ⌘K | Search and commands |
| Search and panels | ⌘0 | Show or hide sidebar |
| Search and panels | ⌥⌘0 | Show or hide run panel |
| Search and panels | ⌃⌘G | Graph over the centre |
| Search and panels | ⌃⌘T | Timeline over the centre |
| Search and panels | ⌘F | Find in this view |
| Search and panels | ⌘L | Focus Master’s message box |
| Graph | ⌘= / ⌘− | Zoom in / out |
| Graph | ⇧⌘0 | Zoom to fit |
| Graph | Drag the background | Pan (two-finger scroll pans too). The view fits itself when agents arrive or the panel resizes until you pan or zoom; Zoom to fit turns that on again |
| Graph | ↵ | Open selected node |
| Talking and answering | ⌘↵ | Send / answer / Allow once |
| Talking and answering | ↵ | New line in a message |
| Talking and answering | ⌥⌘↵ | Always for this role |
| Talking and answering | ⌘⌫ | Deny |
| Talking and answering | ⌘] / ⌘[ in a card | Next / previous waiting item |
| Talking and answering | @ | Mention an agent |
| Agents | ⌥⌘P | Pause or resume selected agent |
| Agents | ⌘. | Interrupt its current turn |
| Agents | ⇧⌘⌫ | Stop… (asks first) |
| Agents | ↑ ↓ | Move in Crew |
| Agents | Space | Quick look at agent |
| Editing | ⌘S | Save |
| Editing | ⌘E | Edit note |
| Editing | ⌘N | New task / new item in the area |
| Editing | ⌘R | Reload roles · check servers |
| Editing | ⌘Z / ⇧⌘Z | Undo / redo |
| Editing | Esc | Cancel, close dialog |
| App | ⌘O | Open Project… |
| App | ⌘W | Close window |
| App | ⌘Q | Quit (agents are interrupted and can resume) |
| App | ⌘M | Minimise |
| App | ⌃⌘F | Full screen |

Palette keys (DPalette footer): "↑↓ move · ↵ open · ⇥ next kind"; Esc closes ("esc" key cap in the field).

### 8.2 Menu bar

| Menu | Items (as written) |
|---|---|
| Metal | About Metal · Settings… ⌘, · Hide · Quit ⌘Q |
| File | Open Project… ⌘O · Open Recent ▸ · Close Window ⌘W |
| Edit | Undo · Redo · Cut · Copy · Paste · Select All · Find ⌘F |
| View | Sidebar ⌘0 · Run panel ⌥⌘0 · Graph ⌃⌘G · Timeline ⌃⌘T · Zoom in/out/fit · Enter Full Screen |
| Go | Master ⌘1 … Tool servers ⌘9 · Back ⌘[ · Forward ⌘] · Search ⌘K |
| Agent | Pause/Resume ⌥⌘P · Interrupt ⌘. · Stop… ⇧⌘⌫ · Message… ⌘L |
| Window | Minimise ⌘M · Zoom · one item per open project |
| Help | Metal Help · Keyboard Shortcuts ⌘/ |

Items without a shown shortcut (About Metal, Hide, Undo, Redo, Cut, Copy, Paste, Select All, Enter Full Screen, Zoom, Metal Help) take their standard macOS keys; the design shows none for them.

---

## 9. Unclear or inconsistent in the design

1. Figure size: the type sheet says Figure 19 / 500; the component sheet draws live figures at 20 / 500; the screens use 19. This spec uses 19 (screens and type sheet).
2. Palette radius: the token sheet lists 16 for "palette"; the palette dialog in `DPalette` is drawn at 14 (the same as dialogs). The empty-state tile uses 16.
3. Radius 6 is used heavily (24 times in DMaster: crew rows, segmented options, code block, menu items, model chip) but is not in the radius list (4, 5, 7, 8, 10, 12, 14, 16). Also 3, 9 and 15 appear.
4. Type sizes 12.5, 14.5, 10.5, 10, 18 are used widely but are not steps in the type scale. Line-height is only given as ratios in the screens (chat 1.5, help text 1.45, notices 1.4, empty-state body 1.55, dialog body 1.5, diff 21 px, key cap 16 px); no line-height per type step.
5. Spacing: "2 pt steps" scale lists 2, 4, 6, 8, 10, 12, 14, 18, 24 (no 16, 20, 22), while the screens use 1, 5, 7, 9, 11, 13, 16 constantly. The "2" step is described as "icon to text in tags", but the tag drawn on the sheet has gap 4.
6. Control heights: the sheet says 24 / 28 / 32, but text inputs, selects and the sidebar search field are 30, the stepper 28, sidebar footer icon buttons 32 x 30, and segmented options 26 inside a 2 px padded container (32 total) or 22 (28 total).
7. Collapsed sidebar width: tokens say compact 56; the collapse demo on the component sheet draws 52.
8. Focus: the rule says "2 pt accent ring, 2 pt offset"; the focused text input drawn on the sheet is `ac` border plus a 2 px `acTint` ring with no offset. Both are in the design; this spec lists both.
9. Menu shadow: the sheet calls it "shadowS" without a value; the drawn menu uses `0 8px 24px rgba(0,0,0,0.4)`. The destructive menu item is said to come "after a gap", but no divider or gap element is drawn between "Copy name" and "Stop…".
10. Success tag and notice: border alpha equals the fill alpha (`rgba(74,222,128,0.09)`), so the border is invisible; other kinds use 0.45 to 0.55 for the border. Probably a typo; confirm.
11. Light mode is shown for components only through `LMaster`, `LAgent`, `LNeeds`, `LTasks`, `LUsage`; there are no light versions of the destructive confirm button, diff row fills, success notice, or tag fills beyond the values listed in 1.4. White text on the red confirm button (`#F87171` in dark) is low contrast; no light red fill is drawn.
12. `Statuses` and `Glyph` are dark only (the Statuses sheet says Round 2 adds the light colours, which exist only in `SysTokens`).
13. Glyph details not specified: the dash pattern of Queued; the shapes for "skipped = chevron" and "not started = faint ring"; the exact size of those. The Done tick and Interrupted half disc are CSS-box approximations; the geometry in 4.2 is derived from the CSS, not from vector data.
14. Motion: the "Needs you" breathing storyboard goes 0 pt (alpha 0.6) at 0 ms, 2 pt (0.4) at 600 ms, 4 pt (0.15) at 1200 ms, 0 pt (0) at 2400 ms, which would shrink the ring between 1200 and 2400 ms, while the table says "grows 0 to 4 pt and fades 0.6 to 0". Treat as: ring grows 0 to 4 pt while fading 0.6 to 0 across the full 2400 ms cycle, ease-in-out. "Static 4 pt ring" under reduce motion has no alpha given. Counts pop 1 to 1.12 to 1 has no stated split.
15. Hover and pressed values are only given as words ("1 step darker fill, no movement"); no hex values for hover or pressed of any control. Disabled opacity 0.45 comes from the sheet buttons only.
16. Shortcut conflicts and gaps: ⌘[ and ⌘] mean Back / forward but also "Next / previous waiting item" inside a Needs-you card (context dependent); ⌘F is listed as "Find in this view" and in the Edit menu; ⌘↵ means Send, answer and Allow once; Space is "Quick look at agent" in Crew (the graph pans by dragging the background, without a key); ⌘/ (Keyboard Shortcuts) appears only in the menu bar, not in the shortcut list; ⌘L is "Focus Master’s message box" in the list and "Message… ⌘L" in the Agent menu. The list does not state the Edit menu ⌘X / ⌘C / ⌘V / ⌘A; those are standard.
17. Dialog wording: the changed-on-disk dialog button reads "Load the file’s" (looks truncated; the inline notice says "Load file").
18. "Horizontal bars to compare" is named in the chart title but only the run panel version (tokens by agent) is drawn, not on the component sheet; "unified or split" diff toggle is not drawn; radio buttons are described but not drawn.
19. Run strip (32): the only place to see it is in other screens (DGraph, DChanges), not in DMaster.
20. The artboard titles use weight 800 and 24 px; these are presentation chrome, not part of the app scale.
21. Task board column width 236 and narrow-layout rules come from a canvas note, not from a system sheet.

---

## Appendix: artboard index (for the file names used above)

Dark Round 2: DMaster Master live run; DMasterEmpty new project; DMasterStates interrupted, error, paused account; DAgent Agent detail; DPast Crew past; DGraph Run graph; DTimeline Run timeline; DNeeds Needs you; DNeedsEmpty Needs you empty; DPalette ⌘K palette; DTasks Tasks board; DTasksEdit Tasks edit; DNotes Notes; DNoteConflict Notes conflict; DNoteHistory Notes history; DArtifact Artifacts; DChanges Code changes; DHistory Code history; DWorktrees Code worktrees; DCodeReport Code lines report; DWfLibrary Workflows library; DWfRun one run at a gate; DWfStep one step; DWfEditor editor; DUsage Usage and cost; DRoles Roles; DMatrix permission matrix; DServers Tool servers; DServerEdit add or edit; DServerImport import; DSettings Settings accounts; DLimits limits and notifications; DWelcome Welcome window (860 x 560).
Light: LMaster, LAgent, LNeeds, LTasks, LUsage. 1000 x 600: NMaster, NMasterCollapsed, NTasks, NChanges, NRoles.
