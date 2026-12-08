# Round 3: new backend functions (protocol specification)

Status: specification for two implementers working in parallel from this file, one in `sidecar/` and one in `crates/`. Nothing here is implemented. Sources read for it: `design/redesign/spec/build.md` ("Round 3"), `design/redesign-brief.md`, `design/redesign/spec/screens.md` (sections 1, 3.17 to 3.20, 3.25, 3.33, 6, 7), `design/redesign/spec/system.md` (section 8), `sidecar/src/protocol.ts`, `crates/metal-protocol/src/lib.rs`, `sidecar/src/store.ts`, `sidecar/src/agent.ts`, `sidecar/src/worktree.ts`, `sidecar/src/orchestrator.ts`, `sidecar/src/guard.ts`, `sidecar/src/main.ts`, the SDK type definitions in `sidecar/node_modules/@anthropic-ai/claude-agent-sdk/` (version 0.3.337), `PLAN.md`, and the app files named in part f of each section.

The five parts: 1 usage and cost, 2 code changes (lines), 3 git, 4 search and commands (the ⌘K palette), 5 welcome window status. Each has the sub-sections a (what the user sees), b (data and storage), c (wire shapes), d (fixtures), e (edge cases), f (app), g (tests). Section 6 splits the work into three batches. Section 7 lists the questions that are the owner's, each with a default.

## 0. Conventions and decisions that hold for all five parts

### 0.1 Where the fixtures are, and why not in `fixtures/protocol/`

The new fixtures are in **`design/redesign/spec/round3-fixtures/`**, not in `fixtures/protocol/`. Reason: both sides enumerate the whole directory. `crates/metal-protocol/src/lib.rs` (`fixtures()`, tests `every_fixture_parses` and `requests_round_trip_to_the_same_json`) parses every `*.json` in `fixtures/protocol/` as a `Request`, or through `parse_line` as a response or event, and a `request.*` file that the `Command` enum does not know fails. `sidecar/test/env-roles.test.ts` ("every protocol fixture parses") does the same with `readdirSync` and the zod `Request`, `Response` and `Event` schemas. Adding the files before the types exist would turn both suites red.

**Move step.** Each batch (section 6) starts with the same step: when the types of that batch exist on both sides, `git mv` that batch's fixtures from `round3-fixtures/` into `fixtures/protocol/` (names unchanged), and add their names to the two "required fixtures" lists (`sidecar/test/` has one per round; the Rust side uses `by_name(...)`). The batch table in section 6 says which files belong to which batch. Files in `round3-fixtures/files/` are not protocol lines (they are files on disk or data files); they go to `fixtures/protocol/files/`, a sub-folder that neither enumeration enters (`read_dir` entries without a `.json` extension are skipped on the Rust side and `readdirSync(...).filter(endsWith(".json"))` skips a directory name). Their own tests read them by explicit path.

`response.snapshot.round3.json` is `response.snapshot.json` plus the new snapshot keys of section 0.5. It is a separate file because the existing snapshot fixture must not change in this task. In the first batch the implementers fold it into `response.snapshot.json` (replace the old file; the extra keys are optional when parsing, so every older assertion on the snapshot still holds).

### 0.2 Wire conventions that the new shapes follow (read from `protocol.ts` and `lib.rs`)

- One JSON object per line. Request: `{ "id": n, "method": "x.y", "params": {...} }`. Response: `{ "id": n, "ok": true, "result": ... }` or `{ "id": n, "ok": false, "error": "one sentence" }`. Event: `{ "event": "x.y", ... }`. Errors are plain sentences the app can show in a dismissible notice; there is no error code. Requests run concurrently (`main.ts` starts each line without waiting).
- Method and event names are lower case, dot separated, `<noun>.<verb>` (`worktree.merge`, `mcp.secret.set`, `usage.updated` follows `account.updated`).
- Field names are camelCase. Enumerations are lower snake_case strings. Every nullable field is sent as `null`, never left out, and a request fixture includes every key (the Rust round trip test compares the re-serialised request with the fixture byte for byte as JSON).
- A key the sidecar always sends but older fixtures may omit is documented "always sent; optional when parsing" (zod `.optional()`, Rust `#[serde(default)]`). All new keys on existing types (`Snapshot`, `Worktree`) are of this kind, so the existing fixtures keep parsing.
- **Times** are local ISO 8601 with the UTC offset from `localTime()` (`2026-12-07T22:06:40.000+01:00`), never UTC, never epoch numbers (PLAN.md: all times local, decided 2026-12-07). Inside SQLite the sidecar stores epoch milliseconds (`at INTEGER`, as `note_access` does) and converts with `localTime(new Date(at))` when it sends.
- **Dates** (a day of a report) are the local calendar date `YYYY-MM-DD`, a plain string, not a time. The `day` column is computed once, when the row is written, in the computer's time zone at that moment, so history does not move when the zone changes. Weeks start on Monday, months on the 1st. A bucket is named by its first day.
- **Money.** Every money figure on the wire is `costUsd`, a JSON number in US dollars rounded to 4 decimals, **an estimate of what the same tokens would cost at per-token API prices**. The app labels it "≈$" and "est." wherever it shows it (the strip already has the tooltip "Estimate at per-token API prices"). Nothing is billed per token; all usage runs on the flat-fee subscriptions, and the billing guard (apiKeySource must be `none`) is untouched by anything in this round.
- **Tokens** are integers. The four kinds, as in the API: `input` (uncached input), `output` (thinking tokens are already inside it), `cacheRead`, `cacheWrite` (cache creation). The design's "Tokens in" is `input + cacheRead + cacheWrite`; "cached" is `cacheRead`; "tokens" of one agent in the Crew list ("412k") is `input + output + cacheRead + cacheWrite`. Both sides use one helper for these sums (section 1f).
- **Ids.** Agent ids are `a<run>.<n>` (`a7.6`), runs `run-7`, workflow runs `w3`, as in `store.ts`. Agents of earlier runs that still carry the old form `a1` keep it (it is what the snapshot presents).
- **Pushed versus asked.** Live figures are pushed as events and are also inside the snapshot, so a window that connects late or reconnects needs no request. Reports, git data, search and prices are requests.
- **Serial git.** All git commands that change a repository run through one queue per repository (the existing `WorktreeManager.serial` generalised, section 3b). Reads use `--no-optional-locks` and run beside it.
- Every new request is dispatched in `sidecar/src/main.ts` like the others and validated by the zod `Request` union; a bad request is answered `bad request: ...`.

### 0.3 The decisions in one table

| # | Decision | Section |
|---|---|---|
| D1 | Tokens come from `modelUsage` of the SDK result message (cumulative per `query()` call), recorded as a delta per turn and per model. `usage` of the result is not used because it covers the main loop only. | 1b |
| D2 | Cost is **computed from a price table at query time** (a data file the user can edit, three layers like the registry). Editing a price changes old figures too. The SDK's own `costUSD` is stored next to it as a cross-check and as the fallback for a model the table does not know. | 1b |
| D3 | Live figures during a turn come from the assistant messages' `usage` (main loop only) as a provisional overlay that the authoritative result replaces. | 1b |
| D4 | Figures are stored per project in `state.db`, and mirrored by a sync into one **global ledger** `~/.config/metal/usage.db` (respects `METAL_CONFIG_DIR`) for the "All projects" scope and account-wide limit figures. | 1b |
| D5 | Lines of an agent with its own worktree: `git diff --numstat` of the worktree against the merge base with its base branch (net, committed plus uncommitted). Lines of an agent in the shared checkout: counted from its successful Edit and Write tool calls. The user's own changes are shown separately and are **not** in the run total. | 2b |
| D6 | History of lines is the sum over **commits** (churn, recorded once per commit hash) plus the shared-checkout edits; uncommitted lines are only in the live figures. | 2b |
| D7 | Git runs in the sidecar with an argument array and the `git()` helper of `worktree.ts`. Never `--force`, never `-f`, never `--hard`, never deletes a branch; discard only through a request that names the paths; writes are refused in a worktree an agent works in. | 3b |
| D8 | Push and pull request are in, with a confirmation each; pull is fast-forward only; the pull request goes through `gh` when installed, otherwise an error says so. | 3b, 7 |
| D9 | Palette search is split: **titles, names and metadata are searched in the app** over state it already holds, **stored text** (transcripts, messages, note and artifact bodies) **in the sidecar**, one `search.query` request. | 4b |
| D10 | Welcome status is a small file `<project>/.metal/status.json` that the sidecar keeps current; the welcome window reads it without a sidecar. | 5b |

### 0.4 Index of the new wire names

| Name | Direction | Pushed or asked | How often | Part |
|---|---|---|---|---|
| `usage.updated` | event | pushed | at most 1 per second, only when the value changed, first change at once | 1 |
| `lines.updated` | event | pushed | at most 1 per 5 seconds, only when changed | 2 |
| `git.updated` | event | pushed | when the summary or a watched folder changed: poll every 15 s (5 s while an agent runs or the Code area is open), and at once after a git write | 2, 3 |
| `Snapshot.usage`, `.lines`, `.git`; `Worktree` additions | in existing messages | with `snapshot`, `hello`, `project.open`, `worktrees.updated` | as those | 1, 2, 3 |
| `usage.report`, `usage.export`, `usage.prices`, `lines.report` | request | asked | when a screen opens, a control changes, and every 60 s while the Usage or Report screen is visible | 1, 2 |
| `git.status`, `git.diff`, `git.show`, `git.log`, `git.branches` | request | asked | when a view opens, its selection changes, or `git.updated.changed` names it | 3 |
| `git.stage`, `git.unstage`, `git.commit`, `git.discard`, `git.switch`, `git.branch.create`, `git.fetch`, `git.pull`, `git.push`, `git.pr`, `git.refresh` | request | asked | on the user's action | 3 |
| `search.query` | request | asked | 150 ms after the last keystroke of the palette | 4 |
| `<project>/.metal/status.json` | file | not on the wire | on change (at most every 2 s), heartbeat every 30 s, at close | 5 |

### 0.5 Changes to existing types

- `Snapshot` gains three keys, always sent, optional when parsing: `usage: UsageLive`, `lines: LinesLive`, `git: GitSummary` (shapes in sections 1c, 2c, 3c). Example: `round3-fixtures/response.snapshot.round3.json`.
- `Worktree` gains `files`, `added`, `removed` (the figure of section 2) and `unmergedCommits` (hash, short hash and subject of the commits that are not in the base, newest first, at most 10; `ahead` still counts all). All four always sent, optional when parsing (Rust: `#[serde(default)]`; `files`, `added`, `removed` default 0, `unmergedCommits` default empty). They feed the "4 files · +214 −38" cell and the remove dialog ("You will lose: 2 commits not merged into main: ..."). Example: `event.worktrees_updated.lines.json`.
- The `result` agent event (`AgentEvent.kind = "result"`) text changes from `turn finished` / `interrupted` to `Turn 6 · 41k tokens · 1m 12s` (and `Turn 6 interrupted · 12k tokens`); the shapes do not change (section 1b "per turn"). `sidecar/test/` has assertions on the old text; update them.
- `AgentInfo`, `AccountState` and the other types do not change.

---

## 1. Usage and cost

### 1a. What the user sees

Every "—" that the Round 2 screens show for tokens and cost becomes a figure. The **Run tab** of the run panel (`runpanel.rs`) shows "Tokens in" (`1.71M`, sub-line `118k out · 1.32M cached`), "Cost estimate" (`≈$11.40`, sub-line `API prices · you pay flat`), the small bar chart "Tokens per minute" (16 bars, the last one labelled "142k now") and "Tokens by agent" (the five largest agents, Master excluded). The **Agent tab** shows four figures for the agent: Tokens (`288k`, `262k in · 26k out`), Cost est. (`≈$2.61`), Lines (section 2) and Limit share (`9%`, `personal 5-h`), and the activity log gets a turn line `Turn 6 · 41k tokens · 1m 12s`. The **run strip** at the bottom of every area screen shows `1.71M in · 118k out`, `≈$11.40 est.` with the estimate tooltip. The **sidebar Crew** list shows the agent's tokens at the right of each row (`412k`). The **Past** list and its aside show tokens and `≈$0.84 est.`; the **workflow run** page shows "Tokens 612k, ≈$4.90 est." and the graph nodes show their agent's tokens. The **Usage screen** (`usage.rs`, DUsage) becomes the report: five stat cards, tokens per day by account (stacked columns), limit use over time with pause marks (line chart), largest runs and agents, breakdown by role, account, model, workflow or project, "Paused at a limit", a small "Prices" card that names the price file and lists models without a price, and Export CSV. Everything that is money says "estimate"; the Usage header already reads "Every cost here is an estimate at per-token API prices. Your subscriptions are flat-fee; nothing is billed per token."

### 1b. Where the data comes from and how it is stored

**What the SDK provides** (read in `sidecar/node_modules/@anthropic-ai/claude-agent-sdk/sdk.d.ts`, version 0.3.337; nothing below is assumed):

- `SDKResultSuccess` (line 6627) and `SDKResultError` (line 6524), type `'result'`, both have: `duration_ms: number`, `duration_api_ms: number`, `num_turns: number`, `total_cost_usd: number`, `usage: NonNullableUsage`, `modelUsage: Record<string, ModelUsage>`, `uuid: UUID`, `session_id: string`, optional `result_index?: number`. The doc comments say: `total_cost_usd` is the "Cumulative estimated cost in USD for this query() call ... cumulative across turns in streaming-input sessions — each result carries the running total so far, so read the latest result rather than summing across results ... a resumed or forked session continues from the total its transcript saved, when it has one ... An estimate, not a billing statement." `usage` is "MAIN AGENT LOOP ONLY — excludes Task subagent, sidechain, and auxiliary model calls, and is per-turn in streaming-input sessions. Prefer modelUsage for token/cost accounting." `modelUsage` is "Per-model totals for every model call made through the query pipeline during this query() call — main loop, Task subagents, sidechains, and internal calls such as compaction ... Cumulative across turns in streaming-input sessions: each result carries the running total so far, so read the latest result rather than summing across results."
- `ModelUsage` (line 1604): `inputTokens: number`, `outputTokens: number`, `thinkingTokens?: number` (already inside `outputTokens`), `cacheReadInputTokens: number`, `cacheCreationInputTokens: number`, `cacheCreationEphemeral5mInputTokens?: number` and `cacheCreationEphemeral1hInputTokens?: number` (both already inside `cacheCreationInputTokens`; they "can add up to less than cacheCreationInputTokens"; the SDK prices the remainder at the 5-minute rate), `webSearchRequests: number`, `costUSD: number`, `contextWindow: number`, `maxOutputTokens: number`, `canonicalModel?: string`, `provider?: string`, `costBasis?: 'list' | 'managed' | 'unknown'` (`'unknown'` means "no pricing row and no built-in price matched the model ID, so costUSD is a guess at the default model's rate").
- `NonNullableUsage` is `BetaUsage` with the nulls removed (`@anthropic-ai/sdk/resources/beta/messages/messages.d.ts:6246`): `input_tokens`, `output_tokens`, `cache_creation_input_tokens`, `cache_read_input_tokens`, `cache_creation: { ephemeral_5m_input_tokens, ephemeral_1h_input_tokens }`, `server_tool_use: { web_search_requests, web_fetch_requests }`.
- `SDKAssistantMessage` (line 4041): `type: 'assistant'`, `message: BetaMessage` (with `id`, `model`, `content`, `usage: BetaUsage`), `parent_tool_use_id: string | null`, `uuid`, `session_id`. `agent.ts` already ignores assistant messages with a `parent_tool_use_id` (a subagent's own calls).

**Consequences (D1).**

1. The unit of record is the **result message**, one per turn. Because `modelUsage` is cumulative for the `query()` call, the sidecar keeps a cursor per agent (`usage_cursor`, below) and records the **difference** to the previous result. The cursor is stored, not held in memory: after a restart `agent.ts` reopens the session with `options.resume = sessionId` (agent.ts line 691) and the SDK then "continues from the total its transcript saved, when it has one", so the first result after a resume already contains the earlier turns; without the stored cursor those would be counted twice.
2. The delta rule, per model key `m` in the result's `modelUsage` and per field `f` in `inputTokens, outputTokens, cacheReadInputTokens, cacheCreationInputTokens, cacheCreationEphemeral1hInputTokens, webSearchRequests, costUSD`: if every field of `cur[m]` is `>=` the cursor's, `d[f] = cur[m][f] - prev[m][f]`; if any is smaller (a `/clear`, or a resumed session whose transcript carried no total), the model's cursor is treated as zero and `d = cur[m]`. A model not in the cursor has `prev = 0`. After recording, the cursor is replaced by `cur`. Rows whose `d` is all zero are not written. Known limit: if a resumed session starts from zero but its first result already exceeds the old cursor, the delta undercounts by the old cursor (at most one agent's earlier total). The first live verification (section 6, batch 1) checks which of the two happens and PLAN.md records the answer.
3. Subagent (Task tool) and compaction tokens are inside `modelUsage`, so they are attributed to the agent that ran the session; they are not separate Metal agents.
4. A turn that failed (`SDKResultError`) also has `modelUsage` and is recorded the same way.

**Per turn (activity line).** On each result the sidecar writes the `result` agent event with the text `Turn <n> · <tokens> tokens · <duration>`, where `<n>` is `usage_cursor.turns` after incrementing, `<tokens>` the sum of the four kinds over the delta rows (formatted like the Crew figure, `41k`), and `<duration>` is `duration_ms` formatted like the app's durations (`1m 12s`; build.md: "4 min" style is for long spans, this one keeps seconds as the design shows). An interrupted turn reads `Turn 6 interrupted · 12k tokens`. The pause path that records nothing today (agent.ts "The turn the pause stopped: nothing to show") still records the usage row but writes no event.

**Live overlay during a turn (D3).** A result arrives only when a turn ends, which can be minutes away. For the counting-up figures, `AgentSession.handle` on a top-level `assistant` message reads `m.message.id` and `m.message.usage` and keeps, per agent, `live: Map<messageId, {input, output, cacheRead, cacheWrite}>` taking the maximum of each field per id (one API response can arrive as several assistant messages with the same id; the maximum avoids counting it twice. Verify on the first live run: log `message.id` and `usage` of one turn). The overlay is main loop only; subagent tokens appear when the result replaces it. `usageLive()` adds the overlay of every agent with a turn in progress to the stored totals and marks that agent `live: true`. When the result arrives the overlay of that agent is dropped and the authoritative rows are written, so the figure can step up (subagent tokens) or down by a small amount. If an agent ends without a result (`settle` with an empty `reported` after a kill, a stop in the middle of a turn) and its overlay is not empty, the sidecar writes one row with `kind = 'partial'` from the overlay, so a stopped agent is not shown with zero. The overlay of an agent that is only interrupted is not flushed (its result still arrives).

**Tokens per minute (run panel chart).** `usage_minutes(run_id, minute, tokens)` where `minute` is epoch minutes. Each overlay increment adds its tokens to the current minute. When a result arrives, `delta_total - overlay_total` (can be negative) is added to the minute of the result. The sum over minutes therefore equals the sum over turns. The wire sends the last 60 minutes of the current run that have a non-zero sum (clamped at 0 for display), each as `{ minute: <local ISO time of the start of the minute>, tokens }`; the app draws the last 16 minutes and pads with empty bars.

**Tables.** All in `<project>/.metal/state.db`, created with `CREATE TABLE IF NOT EXISTS` in the `Store` constructor like the others (the file already follows this pattern; the new `runs.title` column is added with the `PRAGMA table_info` check that `workflow_runs.reported` uses).

```sql
CREATE TABLE IF NOT EXISTS usage_turns (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  result_uuid TEXT UNIQUE,              -- SDKResultMessage.uuid; NULL for kind = 'partial'
  run_id TEXT NOT NULL,                 -- "run-7"
  agent_id TEXT NOT NULL,               -- "a7.6" (the presented id)
  agent_name TEXT NOT NULL,             -- "Developer #2"
  role TEXT NOT NULL,                   -- AgentInfo.role, "developer"
  account TEXT NOT NULL,                -- AgentInfo.account at the time
  workflow TEXT,                        -- workflow name when the agent works for a run, else NULL
  workflow_run TEXT,                    -- "w3"
  model TEXT NOT NULL,                  -- the key of ModelUsage as the SDK sent it
  canonical_model TEXT,                 -- ModelUsage.canonicalModel
  at INTEGER NOT NULL,                  -- epoch ms of the result
  day TEXT NOT NULL,                    -- local date of `at`
  input INTEGER NOT NULL, output INTEGER NOT NULL,
  cache_read INTEGER NOT NULL, cache_write INTEGER NOT NULL,
  cache_write_1h INTEGER NOT NULL DEFAULT 0,    -- part of cache_write
  web_search INTEGER NOT NULL DEFAULT 0,
  sdk_cost_micro INTEGER,               -- delta of ModelUsage.costUSD in micro-USD; NULL for 'partial'
  sdk_basis TEXT,                       -- ModelUsage.costBasis
  duration_ms INTEGER,
  kind TEXT NOT NULL DEFAULT 'turn'     -- 'turn' | 'partial'
);
CREATE INDEX IF NOT EXISTS usage_turns_day ON usage_turns (day);
CREATE INDEX IF NOT EXISTS usage_turns_agent ON usage_turns (agent_id);
CREATE INDEX IF NOT EXISTS usage_turns_run ON usage_turns (run_id);
CREATE TABLE IF NOT EXISTS usage_cursor (agent_id TEXT PRIMARY KEY, turns INTEGER NOT NULL, models TEXT NOT NULL);
  -- models: JSON { "<model key>": { i, o, cr, cw, cw1h, ws, cost } } = the last cumulative ModelUsage, cost in micro-USD
CREATE TABLE IF NOT EXISTS usage_minutes (run_id TEXT NOT NULL, minute INTEGER NOT NULL, tokens INTEGER NOT NULL, PRIMARY KEY (run_id, minute));
-- and: ALTER TABLE runs ADD COLUMN title TEXT   (see below)
```

`runs.title`: the first line of the first user message to Master in that run, cut to 60 characters, set once by `sendToMaster` when the run's first message goes out. It names runs in "Largest runs" and "Runs and the commits they produced". `NULL` shows as `Run #7`. `runs.started_at` is stored as UTC ISO text today (`new Date().toISOString()`); the wire always converts it with `localTime(new Date(started_at))`.

Cost is **not** stored (only `sdk_cost_micro`). It is computed at query time from the tokens, so a price edit applies to history and an unknown model gets priced as soon as its row is added (D2). Aggregation always groups by model first (in SQL: `GROUP BY <dimension>, model`), prices each group in code, and sums, which is exact because cost is linear in the token counts.

**Price table (data file).** Three layers, lowest first, merged by model name, the same layering as the tool-server registry (`registry/mcp.toml`, `~/.config/metal/registry/mcp.toml`, `.metal/mcp.toml`): `registry/prices.toml` in the repository (or `METAL_PRICES_FILE`), `~/.config/metal/prices.toml` (respects `METAL_CONFIG_DIR`), `<project>/.metal/prices.toml`. Format, with a worked example in `round3-fixtures/files/prices.example.toml`:

```toml
web_search_per_1k = 10.0            # optional, USD per 1000 web search requests
[models."claude-sonnet-5-5"]
input = 3.0                         # USD per million tokens; required
output = 15.0                       # required
cache_read = 0.3                    # optional, default input x 0.1
cache_write_5m = 3.75               # optional, default input x 1.25
cache_write_1h = 6.0                # optional, default input x 2
[aliases]
sonnet = "claude-sonnet-5-5"        # role files use short names
```

Rules: unknown keys, negative or non-numeric values make that file invalid; an invalid file is skipped as a whole, a `log` event of level `warn` names the file and the line, and the lower layers still apply (the loader of `mcp.ts` is the model). The file is re-read when its modification time changes (checked at most once per second while figures are computed) and on `usage.prices`. The shipped values in `registry/prices.toml` are filled by the developer from the current Anthropic price list; the example file's numbers are illustrative and are what the fixtures use. **The owner checks the shipped values** (question 2 in section 7).

Model lookup, for a row's `canonical_model ?? model` (and the alias table first): (1) exact name; (2) the longest row name that is a prefix of it (so `claude-sonnet-5-5-20261101` and `claude-sonnet-5-5[1m]` find `claude-sonnet-5-5`); (3) none.

**Estimate formula** (per row, then summed; `P` is the price row, all prices USD per million tokens):

```
costUsd = ( input · P.input
          + output · P.output
          + cacheRead · P.cacheRead
          + (cacheWrite − cacheWrite1h) · P.cacheWrite5m
          + cacheWrite1h · P.cacheWrite1h ) / 1 000 000
          + webSearch · webSearchPer1k / 1000
```

Cache writes of unknown lifetime (the part of `cacheCreationInputTokens` that neither TTL field accounts for) are priced at the 5-minute rate, as the SDK does. Known limits, stated in the Prices card: it does not model a different price for very long prompts (the SDK type mentions a `longPrompt` row for some models), fast mode, or data-residency surcharges; the total can therefore be a little low.

**Unknown models.** A row whose model has no price row is priced by its stored `sdk_cost_micro` when `sdk_basis` is `list` or `managed`; those tokens are counted as priced. When `sdk_basis` is `unknown` or the row has no SDK cost (a `partial` row), it is **not priced**: its tokens are in every token figure, its cost is 0, and its token count is added to `unpricedTokens`. `UsageTotals.costUsd` is then a lower bound; the app shows `≈$11.40+` with the tooltip "Includes no price for N tokens of <models>. Add a row to prices.toml." `costUsd` is `null` only when every token of the figure is unpriced and there is at least one. `usage.prices` lists unpriced models with their token counts and, when available, the SDK's own number, so the owner sees what to add.

**Cross-check.** After each recorded turn, for rows priced from the table, the sidecar compares the table's cost with the SDK's `costUSD` delta of the same rows; when the table value differs from the SDK value by more than 10% over at least 1M tokens of that model since the sidecar started, one `log` event of level `warn` says `price of <model> may be out of date: estimate $A, SDK list price $B`. It is shown once per model and sidecar run.

**Limit share per agent.** The Agent tab shows `9%` with `personal 5-h`. Metal does not receive per-agent limit use from the SDK; the account's own percent is in `AccountState.usage`. The sidecar estimates the share as: for the account's `session` window (start = its `resetsAt` minus 5 hours; when `resetsAt` is unknown, the last 5 hours), `share = percent_of_account_window × cost(agent in window) / cost(all agents of that account in window, every project, from the ledger)`; with the token sum instead of cost when no row of the window is priced. It is `null` when the account has no `session` usage reading or the agent has no turn in the window. It is an estimate and the tooltip says so ("Estimated share of personal's 5-hour limit, in proportion to token cost").

**Pauses and limit use over time (account-level, ledger only).** Account usage is shared by every project window, so these two tables live only in the ledger:

```sql
CREATE TABLE IF NOT EXISTS limit_samples (account TEXT NOT NULL, kind TEXT NOT NULL, at INTEGER NOT NULL, percent REAL NOT NULL, PRIMARY KEY (account, kind, at));
CREATE TABLE IF NOT EXISTS limit_pauses (id INTEGER PRIMARY KEY AUTOINCREMENT, project TEXT NOT NULL, account TEXT NOT NULL, window TEXT NOT NULL,
  reason TEXT NOT NULL, started_at INTEGER NOT NULL, resumes_at INTEGER, ended_at INTEGER);
```

A sample is written in `Orchestrator.rateLimit` whenever a window's percent changes (the code already compares with the previous value: `existing.percent === percent`), with the window `kind` (`session`, `weekly_all`); samples older than 30 days are deleted at startup. A pause row is written in `pauseChanged` when a pause starts (`window` = the window that crossed the threshold, from `PauseTracker.usage` which already knows `over.kind`, or the `rateLimitType` of a `rejected` event; add a `window` field to `PauseInfo`) and closed (`ended_at`) when it resumes, by the timer, by `account.resume`, or at sidecar start for a row left open by a dead sidecar of the same project (closed at `updatedAt` of its status file, else at start time).

**The global ledger (D4).** `~/.config/metal/usage.db` (SQLite, WAL, `busy_timeout = 2000`, opened lazily; a failure to open or write is a `log` warn and never blocks a turn). Tables: `turns` (the `usage_turns` columns plus `project TEXT NOT NULL`, `src_id INTEGER NOT NULL`, `UNIQUE (project, src_id)`), `runs` (`project`, `run_id`, `title`, `started_at`), `sync` (`project`, `last_id`), plus `limit_samples`, `limit_pauses` and, for section 2, `line_commits`/`line_edits` with the same two extra columns. A **sync** copies project rows with `id > last_id` after every batch of writes (at most once per 5 seconds, and at project open and close); because it is derived and idempotent a failed sync is repaired by the next one. Several project windows each run their own sidecar and their own sync; SQLite's locking is enough for this write rate. Scope `project` queries use `state.db`, scope `all` queries use the ledger. Account-wide figures (limit share, pauses, limit series) always use the ledger.

**Caching.** Totals for the live event are kept in memory per agent and updated on each write (`usageLive()` is arithmetic over a Map, no query), so the 1-per-second event costs nothing. Reports are computed on request and not cached (a 14-day report is one grouped query over indexed columns).

**When it is recorded (summary).** Result message: `usage_turns` rows, cursor, minute correction, `result` event text, `usage.updated`. Assistant message: overlay and minute increment. Agent settled without a result: `partial` row. `rateLimit`: `limit_samples`. `pauseChanged`: `limit_pauses`. First user message of a run: `runs.title`.

### 1c. Wire shapes

Shapes in zod-like notation (`protocol.ts` style). Rust mirrors them with the same camelCase names (`#[serde(rename_all = "camelCase")]`), `Option<T>` for nullable, `Vec<T>` for arrays.

```ts
UsageTotals = { input: int, output: int, cacheRead: int, cacheWrite: int,
                costUsd: number | null,      // estimate in USD, 4 decimals; null: nothing priced
                unpricedTokens: int,         // tokens (all four kinds) of models without a price
                turns: int }

LimitShare  = { account: string, window: "session" | "weekly_all", percent: number }   // whole percent, estimate

UsageLive = {
  asOf: string,                                  // local time of the computation
  run: { id: string, number: int, startedAt: string | null, totals: UsageTotals },   // the sidecar run, e.g. run-7
  agents: [{ agentId: string, totals: UsageTotals, live: bool, limitShare: LimitShare | null }],
  byRole:    [{ key: string, totals: UsageTotals }],      // this run, largest first
  byModel:   [{ key: string, totals: UsageTotals }],
  byAccount: [{ key: string, totals: UsageTotals }],
  workflows: [{ runId: string, totals: UsageTotals, lines: LinesFigure | null }],   // workflow runs of this project, newest 20
  perMinute: [{ minute: string, tokens: int }],           // up to 60, oldest first
}
```

`UsageLive.agents` in the **snapshot** lists every agent of the snapshot that has a recorded turn (all runs, so Past rows have figures; an agent with no entry has no turn yet, the app shows `0`). In the **`usage.updated` event** it lists only agents of the current run whose figures changed since the last event; the app replaces those entries and keeps the rest. All other keys of the event are whole values. `live` is true while the figure includes an overlay.

```ts
// request: usage.report
{ from: "YYYY-MM-DD", to: "YYYY-MM-DD",                  // inclusive, local dates
  bucket: "day" | "week" | "month",
  scope: "project" | "all",
  account: string | null,                                 // null: every account
  stack: "account" | "role" | "model",                    // what the columns of `series` are split by
  breakdown: "role" | "account" | "model" | "workflow" | "project",
  limitKind: "session" | "weekly_all", limitHours: int } // window of the limit chart, ending now (12 or 168)
// result: UsageReport
{ from, to, bucket, scope, account: string | null,
  totals: UsageTotals,
  series: [{ start: "YYYY-MM-DD", key: string } & UsageTotals],      // one point per bucket and stack key; empty buckets are left out
  limitSeries: [{ account: string, window: string, pauseAtPercent: number, points: [{ time: string, percent: number }] }],  // at most 120 points each
  breakdown: [{ key: string, label: string, totals: UsageTotals }],  // every group, largest first, at most 50
  largestRuns:   [{ project: string, projectName: string, runId: string, number: int, title: string | null, startedAt: string | null, live: bool, totals: UsageTotals }],   // 10
  largestAgents: [{ project: string, projectName: string, runId: string, agentId: string, name: string, role: string, totals: UsageTotals }],                                // 10
  pauses: [{ account: string, window: string, startedAt: string, endedAt: string | null, reason: string }],   // newest first, at most 50, range-limited
  pauseCount: int,                                                   // all in the range, also past the 50
  projects: [{ path: string, name: string }],                        // projects known to the ledger (for the select)
  accounts: string[] }
```

```ts
// request: usage.export    result: { path: string, rows: int, bytes: int }
{ from, to, scope, account: string | null, granularity: "day" | "turn", path: string, overwrite: bool }
// request: usage.prices    result:
{ files: [{ layer: "builtin" | "global" | "project", path: string, exists: bool }],
  models: [{ model: string, input: number, output: number, cacheRead: number, cacheWrite5m: number, cacheWrite1h: number, layer: string, tokensSeen: int }],
  aliases: [{ alias: string, model: string }], webSearchPer1k: number,
  unpriced: [{ model: string, tokens: int, sdkCostUsd: number | null }] }
// event: usage.updated   { event: "usage.updated", usage: UsageLive }   (agents: changed ones of the current run only)
```

**Report pagination.** None needed: the report is aggregated and each list has a fixed cap stated above. `granularity: "turn"` exports can be large, which is why `usage.export` writes a file instead of returning text.

**CSV (export).** Written by the sidecar to the absolute `path` the app got from its save dialog. The path must end in `.csv`, its folder must exist, and the file must not exist unless `overwrite` is true (the dialog already asked); otherwise the request fails with a sentence. UTF-8, `\n` line ends, comma separated, a field with a comma, quote or newline is quoted with doubled quotes, no BOM. Money is the estimate with 4 decimals, empty when unpriced, and the last column says `yes`/`no`. `granularity: "day"` columns (example: `files/usage_export.example.csv`): `date,project,account,role,model,workflow,turns,input_tokens,output_tokens,cache_read_tokens,cache_write_tokens,cost_usd_estimate,priced`, one row per day, project, account, role, model and workflow. `granularity: "turn"` columns: `time,project,run,agent,role,account,model,workflow,input_tokens,output_tokens,cache_read_tokens,cache_write_tokens,cost_usd_estimate,priced,kind`, one row per recorded turn row, `time` local ISO.

**Throttling.** `usage.updated` is sent at most once per second per sidecar: a change sets a dirty flag and a 1000 ms trailing timer sends the whole `usage` value if the serialised value differs from the last one sent; nothing is sent while nothing changes (idle project: no traffic). The first change after silence is sent at once (leading edge) so a finished turn shows immediately. `perMinute` changes only when a minute passes or tokens arrive, so it rides on the same event.

### 1d. Fixtures (all in `round3-fixtures/`; batch 1 unless noted)

| File | What it shows |
|---|---|
| `response.snapshot.round3.json` | Snapshot with `usage`, `lines`, `git` and extended `worktrees` |
| `event.usage_updated.json` | A `usage.updated` with two live agents of run-7 (Developer #2, WebSearch #1) |
| `request.usage_report.json`, `response.usage_report.json` | 14-day report, scope `all`, stacked by account, breakdown by role, with two limit series, three pauses (one open), largest runs and agents |
| `request.usage_export.json`, `response.usage_export.json` | CSV export to a path |
| `request.usage_prices.json`, `response.usage_prices.json` | Effective prices, aliases, and one unpriced model (`claude-fable-5-2`) |
| `files/prices.example.toml` | The price file format |
| `files/usage_export.example.csv` | The day-granularity CSV, including an unpriced row |
| `event.worktrees_updated.lines.json` | `Worktree` with `files`, `added`, `removed`, `unmergedCommits` |

In the fixture run-7 the nine agents' tokens sum to the run total, and `byRole`, `byModel`, `byAccount` sum to the same figure; the numbers (≈1.83M tokens) follow the design's sample. The prices used are the illustrative ones of `prices.example.toml`.

### 1e. Edge cases

- **Agent stopped or interrupted mid-turn.** Pause and interrupt: the result still arrives and is recorded normally. Stop, or a failure with no result: the overlay is flushed as a `partial` row. A sidecar that is killed loses only the turn in progress of each running agent (the overlay was in memory); everything up to the last completed turn is in SQLite (rows are written in the same transaction as the cursor, at the moment the result arrives).
- **Restart of the sidecar.** All totals are rebuilt from `usage_turns` at project open (`SELECT ... GROUP BY agent_id, model` for the snapshot's agents, one query), the cursor is read when an agent is resumed, and the minute series continues. Figures therefore survive. `run.number` continues from `runs`.
- **A result replayed.** `result_uuid UNIQUE` makes a repeated insert a no-op (the cursor transaction is skipped too).
- **Unknown model, no price row, SDK says `costBasis: 'unknown'`.** Counted in tokens, not priced, flagged (above). **Model aliases**: role files say `opus`; `AgentInfo.model` may be an alias or a full id; `modelUsage` keys are what the API served. Pricing uses the key (or `canonicalModel`), never `AgentInfo.model`; only the overlay uses `AgentInfo.model` through the alias table.
- **Several project windows.** Each sidecar records its own project; the ledger sync merges. "All projects" in the Usage select uses the ledger; a project that was never opened with this version is absent from it. The same account used from two windows shows its percent in both (existing behaviour) and its `limitShare` uses ledger rows of both windows.
- **"work" versus "personal".** Every row carries its account. The report's `account` parameter filters; `stack: "account"` is the default chart. A role that names another account than the project default (existing feature) is recorded under the account the agent actually ran on (`AgentInfo.account`). An account that is renamed later keeps its old rows under the old name.
- **No token data** (a sidecar from before this round, or a project with no turn yet): `Snapshot.usage` absent or its totals zero. The app shows `—` for an absent `usage` key and `0` for a present one with no entry.
- **A write fails** (disk full, locked ledger): `log` warn, the turn continues, the figure is kept in memory until the next successful write.

### 1f. What the app does with it

State: `AppView` (`crates/metal-app/src/view.rs`) keeps `usage: Option<UsageLive>`, replaced from the snapshot and merged from `usage.updated` as described above; `usage_report: Option<UsageReport>` plus its parameters; `prices: Option<UsagePrices>`. New pure module `crates/metal-app/src/view/figures.rs` (tested) holds all formatting so no screen formats numbers itself:

- `tokens_short(n)`: below 1000 `842`; below 10 000 one decimal `9.4k`; below 1 000 000 whole thousands `412k`; below 10M two decimals `1.71M`; below 1B one decimal `48.2M`; then `1.2B`.
- `tokens_in(t) = input + cacheRead + cacheWrite`, `tokens_all(t) = tokens_in + output`.
- `cost_short(t)`: `≈$0.84`, `≈$11.40`, `≈$412`, `≈$1,240` (cents below $100, whole dollars from $100 up, thousands separator), `≈$<0.01` for a positive value below one cent, `≈$0.00` for exactly zero, a trailing `+` when `unpricedTokens > 0`, `≈$—` when `costUsd` is `None` and tokens exist. The tooltip is always "Estimate at per-token API prices; you pay a flat fee." plus the unpriced sentence when it applies.

Views that change, and what replaces each "—":

| View (file) | Replaces | By |
|---|---|---|
| `view/runpanel.rs` `render_run_tab` | "Tokens in", "Cost estimate" (lines 160 to 161) | `usage.run.totals`; empty project `0 / 0 out · 0 cached`, `≈$0.00` |
| `view/runpanel.rs` `render_run_tab` | missing "Tokens per minute" and "Tokens by agent" blocks | bar chart from `perMinute` (16 bars, tooltip `21:52 · 12k tokens`, label `142k now` = the last non-empty minute) and the five largest `agents` of the run, Master excluded |
| `view/runpanel.rs` agent tab figures (line 463 to 470) | Tokens, Cost est., Limit share | the agent's `totals` and `limitShare` (`—` when null) |
| `view/runpanel.rs` activity log | | the `result` event text already contains the turn line |
| `view/runpanel.rs` strip (lines 647 to 649) | `— in · — out`, `≈$— est.` | `1.71M in · 118k out`, `≈$11.40 est.` (narrow: `1.71M in` only) |
| `view/runpanel.rs` Past aside (line 822 "Tokens") | `—` | `91k · ≈$0.84 est.` |
| `view/sidebar.rs` Crew rows | none today | right-aligned `tokens_all` in 10.5 pt `fa` (screens.md 1.2 item 7) |
| `view/workflow_run.rs` (lines 289 to 290) | Tokens, Lines | `workflows[runId]` totals and lines; `—` when the run has no entry |
| `view/graph.rs` nodes | | tokens under the name |
| `view/usage.rs` | the five `dash()` cards and the closing empty state | the full report (below) |
| `view/settings.rs` | nothing | none |

Usage screen (`usage.rs`, DUsage): header controls Day/Week/Month, range select (Last 14 days by default; 7, 14, 30, 90), project select (This project / All projects, from `projects`), account select (All accounts / each), `Export CSV` opening the platform save dialog (`gpui` path prompt) then `usage.export`. Row 1 stat cards: Tokens in (`tokens_in`, sub-line `14 days · 61% cached`), Tokens out (`8.1% of in`), Cached, Cost estimate (`≈$412`, `at API prices · not billed`), Limit pauses (`pauseCount`, `work ×2 · personal ×1`). Row 2: stacked columns of `series` (colour per stack key from a fixed palette: first account #338ced, second #e76624, then the chart tokens of the design; roles and models use the same palette in order), and the limit line chart with the dashed `pauseAtPercent` line and violet band over each pause that overlaps the window. Row 3: largest runs and agents (title or `Run #7`, project name when scope is `all`), the breakdown card with a select over the five dimensions (`bars` of `tokens_all`, `cost_short` at the right; more than 6 groups: the rest folds into "Other"), "Paused at a limit" from `pauses` (open pause shows `→ resumes 22:40` from the matching `AccountState.resumes_at`), and the Prices card (`usage.prices`: file path with an "Open file" ghost button that opens the global file, creating it with a commented template when missing; the unpriced list). The existing account cards and the "Paused now" figure stay. The report is requested when the screen opens and when a control changes, and refreshed every 60 seconds while the screen is visible; a request in flight is not repeated. A range with no data shows the empty state "No usage recorded in this range" (icon `chart-column`) naming the cause ("Metal records tokens when an agent finishes a turn").

Demo mode (`demo.rs`, `demo_server.rs`): `demo.rs` builds `UsageLive` from the nine agents of its run (the numbers of the fixture, keyed by the demo's agent ids `a14` to `a26`; the sample has 13 agents and a different cast, so the demo implementer re-derives figures from the same split rule: output 6.5%, cacheRead 72%, cacheWrite 8%), a `UsageReport` for 14 days, pauses and prices; `demo_server.rs` answers `usage.report`, `usage.export` (refused with the demo notice), `usage.prices`, and keeps `perMinute` moving (appends the current minute every call of the 60-second tick; no randomness other than a fixed table).

### 1g. Tests

Sidecar (new `sidecar/test/usage.test.ts`, `usage-prices.test.ts`, `usage-ledger.test.ts`; the existing `restart.test.ts` pattern with `spyOn(AgentSession.prototype, "openSession")` supplies a fake session that emits hand-written `result` and `assistant` messages shaped as quoted above):

1. Delta: two results with cumulative `modelUsage` give two rows whose sum is the second result; a model appearing late; a cumulative that drops (reset) records the full value; a result with every field unchanged writes nothing; the same `uuid` twice writes once.
2. Resume: record a turn, close the store, open a new `Store` and a new agent with the same id, emit a result whose cumulative includes the old total, assert only the new part is recorded; then the same with a result below the cursor.
3. Overlay: assistant messages with the same `message.id` and growing usage count once; a result replaces the overlay and `Σ usage_minutes == Σ usage_turns` tokens; a settled agent with an overlay and no result writes one `partial` row; an interrupted one does not.
4. Prices: exact, prefix (`-20261101`, `[1m]`), alias, layer override, invalid file skipped with a warn, mtime reload; the formula against a hand-computed row including 1h cache writes and web searches; unknown model with `costBasis` `list` priced by SDK cost, with `unknown` unpriced and `unpricedTokens` set, `costUsd` null when nothing is priced; a price edit changes an old row's cost.
5. Report: a store with rows over 20 days and two accounts, `bucket` day, week (Monday) and month; `stack`, `breakdown` by each dimension, `account` filter, range edges inclusive, `pauseCount` beyond 50; the largest lists ordered; `scope: all` against a ledger holding two projects.
6. Limit share: arithmetic from a fixed ledger; `null` without a reading.
7. Export: both granularities; quoting; refuses an existing file without `overwrite`, a relative path, a wrong extension, a missing folder.
8. Throttle: 50 assistant messages in one tick give at most 2 `usage.updated` events (leading and trailing); no event when nothing changed.
9. Ledger: sync is idempotent, survives a second project, a locked or unwritable ledger only logs.
10. Fixtures: every file of table 1d parses with the zod schemas and the example request round trips; `Σ agents == run.totals`.

App (`cargo test -p metal-app -p metal-protocol`): `figures.rs` tables of inputs and outputs for every rule of 1f; merge of `usage.updated` into `UsageLive` (replace changed agents, keep others, keep older runs' agents); the Run tab, strip, Agent tab and Past aside produce the expected strings for the demo sample and for an empty one; `usage.rs` pure helpers (stack colour assignment, "Other" folding, range to `from`/`to`, percent cached); the Rust protocol tests parse each fixture of 1d, assert key fields, and round trip the requests and events.

---

## 2. Code changes (lines added and removed)

### 2a. What the user sees

A figure `+351 −50` (green and red, mono, U+2212 for the minus) says how many lines the agents of this run added and removed. It is on the sidebar's **Code** item (`+351 −50`; `clean` when the run changed nothing and nothing is waiting to merge), in the run panel's **Lines changed** card (`+351 −50`, sub-line `9 files · 2 branches`; empty `+0 −0 · no changes yet`), in the **run strip** (`+351 −50`), in the **Agent tab** (`Lines +214 −38`, `4 files`), on **graph nodes**, on the **workflow run** page (`Lines +38 −4`), in the **Past** list (a column) and on the **Worktrees** rows (`4 files · +214 −38`). The **Code → Report** tab (DCodeReport) shows lines per day, week or month as diverging bars, by role, the live run by agent and branch, and "Runs and the commits they produced". The **Code → Changes** tab (section 3) shows the same numbers per file.

### 2b. Where the data comes from and how it is stored

**Two sources, chosen per agent by one rule (D5).** If `AgentInfo.branch` is not null, the agent works in a git worktree (its own, or the one it was started in with `in_worktree_of`), and its lines are the worktree's. If it is null, the agent works in the shared project folder and its lines are counted from its own tool calls. A figure carries `source: "git" | "edits" | "mixed"` so the app can say how it was measured.

**Worktree agents (source `git`).** For a worktree row `{ branch, path, base }` (existing `WorktreeRow`), the figure is the **net change of the branch against where it left its base**, committed and uncommitted together:

```
mb      = git merge-base <base> <branch>                  (cwd: project; falls back to HEAD of the project when <base> no longer exists)
tracked = git -c core.quotepath=off diff --numstat -z --no-renames --no-ext-diff <mb>      (cwd: worktree; compares the working tree with mb, so staged and unstaged tracked changes and the commits are all in it)
untracked = git ls-files --others --exclude-standard -z      (cwd: worktree), minus paths for which isJunkPath() is true
```

`tracked` yields `added\tremoved\tpath` records (`-\t-\tpath` for a binary file: counted as a changed file with 0 lines, `binary: true`). Each untracked text file counts all its lines as added (the number of `\n`, plus one if the last line has none; a NUL byte in the first 8000 bytes makes it binary; files over 1 MB and the 2001st and later untracked files are counted as one file with 0 lines). `files` is the number of distinct paths in `tracked` and `untracked`. `commits` is `Worktree.ahead` (already computed). The figure is **net**, so churn inside the branch (write 100 lines, delete 60) shows as +40; it is what a merge would bring and equals the "+214 −38" of the Changes view. A worktree is only recomputed when its tree is dirty or its HEAD changed since the last computation (`git rev-parse HEAD`), which keeps the poll cheap.

A worktree can be used by several agents (Tester or Reviewer started with `in_worktree_of`). The lines belong to the agent that owns the worktree row (`WorktreeRow.agentId`, the Developer); the others get no figure from it. This is stated in the Agent tab line "Lines in Developer #2's worktree" for agents whose `branch` is not their own.

**Shared-checkout agents (source `edits`).** There is no per-agent attribution in a folder several agents and the user share, because git cannot tell who wrote a line. The method, and its limits, honestly:

- The sidecar counts what each agent's **successful Edit and Write tool calls** changed. In `AgentSession.handle`, a top-level assistant `tool_use` block with `name` `Edit` (input `FileEditInput` of `sdk-tools.d.ts`: `file_path`, `old_string`, `new_string`, `replace_all?`) or `Write` (`FileWriteInput`: `file_path`, `content`) is remembered by `block.id`; when the matching `tool_result` (`tool_use_id`) arrives with `is_error` false, one row is stored in `line_edits`. `NotebookEdit` and every shell command are not counted.
- For `Edit`: `{added, removed}` = a line diff of `old_string` against `new_string` (longest common subsequence on lines; when either side has more than 5000 lines, `added = lines(new)`, `removed = lines(old)`), times the number of occurrences of `old_string` in the file when `replace_all` is true (the file is read when the `tool_use` is seen). For `Write`: if the file existed when the `tool_use` was seen (read then, at most 1 MB), a line diff of its old content against `content`; otherwise `added = lines(content)`, `removed = 0`. Paths outside the project folder are ignored.
- Limits: it counts what the agent **asked** to change, not what ends in the tree. An edit later reverted counts twice; a change made by `Bash` (a formatter, `sed`, `git checkout`, code generation) is not counted; two agents editing one line are both credited. The numbers are therefore approximate. They are never attributed to anyone from `git status` of the shared folder.
- `files` = number of distinct paths among the agent's counted edits.

**The project folder (the user's changes).** `projectFolder` is `git diff --numstat -z HEAD` of the project folder plus its untracked files, counted like a worktree's. It is the folder's state, not the user's alone: when a shared-checkout agent is working, its edits are in it. The Changes view therefore labels it "Project folder", names the agents that have worked in the folder this run, and marks each file an agent's counted edits touched (`GitFile.agents`, section 3). The **user's changes are not part of the run total** (decision for question 3 in section 7): `run` sums agents only. The report treats commits made in the project folder that no agent branch owns as role "you".

**The run total.** `run.added/removed` = sum over this run's agents of their figures; `run.files` = number of distinct paths over all of them (a path edited by two agents counts once; branch paths are repository-relative, edit paths are made relative to the project folder); `run.commits` = sum of `commits`; `run.branches` = number of worktrees that have a figure. `source` is `"git"`, `"edits"` or `"mixed"`.

**Surviving the end of a worktree.** A merged or removed worktree vanishes from git, but its lines stay in the run's figures and in the report. `line_stats` keeps the last computed figure per branch; `WorktreeManager.merge` and `remove` call a hook **before** they act that recomputes and stores the figure with `final = 1`. A worktree removed by the automatic cleanup (clean and empty) has a zero figure by definition.

**History (D6).** The report needs a time axis, which a net diff does not have. The sidecar therefore records every commit once:

```sql
CREATE TABLE IF NOT EXISTS line_commits (
  hash TEXT PRIMARY KEY, kind TEXT NOT NULL,         -- 'agent' | 'user'
  run_id TEXT, agent_id TEXT, agent_name TEXT, role TEXT, branch TEXT,
  at INTEGER NOT NULL, day TEXT NOT NULL,            -- author time, local date at recording
  added INTEGER NOT NULL, removed INTEGER NOT NULL, files INTEGER NOT NULL,
  subject TEXT NOT NULL, is_merge INTEGER NOT NULL DEFAULT 0 );
CREATE INDEX IF NOT EXISTS line_commits_day ON line_commits (day);
CREATE TABLE IF NOT EXISTS line_edits (
  id INTEGER PRIMARY KEY AUTOINCREMENT, run_id TEXT NOT NULL, agent_id TEXT NOT NULL, agent_name TEXT NOT NULL, role TEXT NOT NULL,
  path TEXT NOT NULL, added INTEGER NOT NULL, removed INTEGER NOT NULL, at INTEGER NOT NULL, day TEXT NOT NULL );
CREATE TABLE IF NOT EXISTS line_stats (
  branch TEXT PRIMARY KEY, run_id TEXT NOT NULL, agent_id TEXT NOT NULL, agent_name TEXT NOT NULL, role TEXT NOT NULL, base TEXT NOT NULL,
  added INTEGER NOT NULL, removed INTEGER NOT NULL, files INTEGER NOT NULL, commits INTEGER NOT NULL, updated_at INTEGER NOT NULL, final INTEGER NOT NULL DEFAULT 0 );
```

Commits are collected by `git log --no-merges --numstat --no-renames --format=%x1e%H%x1f%aI%x1f%s <mb>..<branch>` for each agent branch (on every lines refresh; `INSERT OR IGNORE` by hash, so each commit is recorded once, with the day it was made) and, for the user, on the project's current branch for commits of the last 30 days that no agent branch owns and whose author e-mail equals `git config user.email` (a commit already recorded as an agent commit is never recorded again, so a branch merged with `--no-ff` does not count twice; Metal only merges with `--no-ff`, which keeps the hashes). The history therefore counts **committed churn** (sum of the commits' own added and removed lines), while the live figures are the net change; an uncommitted line is only in the live figures. The report page says so in one line of small text. A commit made in a shared checkout by an agent is recorded as the user's (known limit). Lines of shared-checkout agents enter the history from `line_edits` on the day of the edit (churn, by role of the agent).

**When it is refreshed.** On the same trigger as the worktree list (the 5-second poll while worktrees exist, `turnEnded`, after `worktree.merge`/`remove`/`git.*` writes), plus a refresh when an edit row is stored (coalesced). `lines.updated` is sent at most once per 5 seconds and only when the serialised value changed. The poll for the project folder shares the git summary poll of section 3. Ledger sync (`line_commits`, `line_edits`, `runs`) follows section 1b.

### 2c. Wire shapes

```ts
LinesFigure = { added: int, removed: int, files: int, commits: int, source: "git" | "edits" | "mixed" }

LinesLive = {
  asOf: string,
  run: { added: int, removed: int, files: int, commits: int, branches: int, source: "git" | "edits" | "mixed" },
  agents:   [{ agentId: string, branch: string | null, figure: LinesFigure }],      // only agents with a non-zero figure
  branches: [{ branch: string, agentId: string | null, agentName: string, base: string, figure: LinesFigure }],
  projectFolder: { branch: string | null, figure: LinesFigure },                     // branch null when HEAD is detached or there is no repository
}
// event: lines.updated   { event: "lines.updated", lines: LinesLive }

// request: lines.report
{ from: "YYYY-MM-DD", to: "YYYY-MM-DD", bucket: "day" | "week" | "month", scope: "project" | "all", groupBy: "role" | "agent" | "project" }
// result
{ from, to, bucket, scope,
  totals:  { added: int, removed: int, commits: int },
  buckets: [{ start: "YYYY-MM-DD", added: int, removed: int, commits: int }],      // every bucket of the range, zeros included, oldest first
  groups:  [{ key: string, label: string, added: int, removed: int, commits: int }], // largest first, at most 50; the user is key "you"
  runs:    [{ project: string, projectName: string, runId: string, number: int, title: string | null, startedAt: string | null,
              commits: int, added: int, removed: int, merged: int | null }],       // newest first, at most 20
  projects: [{ path: string, name: string }] }
```

`merged` is the number of the run's commits that are reachable from the project's current branch (`git merge-base --is-ancestor <hash> HEAD`, evaluated for at most 200 commits; `null` when the scope is `all` or the repository is missing). The design's "tag v0.13.2" and "merged" labels in the run list are built from `merged`/`commits`; tags are not provided in round 3. **Pagination:** buckets are bounded by the range (at most 366 days), groups by 50, runs by 20; no cursor.

`Worktree` and `Snapshot` extensions are in section 0.5.

### 2d. Fixtures

| File | Batch | What it shows |
|---|---|---|
| `event.lines_updated.json` | 1 | run +351 −50, 9 files, 2 branches, `mixed`; two worktree agents (`git`) and Tester #1 (`edits`, `branch: null`); `projectFolder` +14 −3 |
| `request.lines_report.json`, `response.lines_report.json` | 1 | 7 daily buckets, groups by role including "you", three runs |
| `event.worktrees_updated.lines.json` | 1 | the `Worktree` additions |

### 2e. Edge cases

- **No git repository.** `LinesLive.run` is all zero with `source: "edits"` when shared-checkout agents edited files (their counts do not need git), `projectFolder.branch` is null and its figure zero; nothing is recorded in `line_commits`; the report shows only edits. The Code area shows "This folder is not a git repository" (section 3e).
- **Detached HEAD in the project.** Worktrees made then have `base` = short commit id (existing behaviour); `merge-base <short id> <branch>` works. `projectFolder.branch` is null.
- **Base branch deleted or rewound.** Falls back to `merge-base HEAD <branch>`; when that fails too, the figure is not updated and the last stored `line_stats` is kept.
- **Huge diffs.** Counting uses `numstat`, which is cheap for any size; untracked files over 1 MB count as a file with no lines; more than 2000 changed files: the first 2000 paths are listed in `files` counts, and the figure's `files` is capped at 2000 (the app writes `2000+`). A command that does not finish in 15 seconds is killed; the figure is kept as it was and one `log` warn is sent per worktree per sidecar run.
- **Binary files.** Counted as a changed file with 0 lines.
- **Agent stopped mid-turn.** Its worktree figure stays (`line_stats` is not deleted); edits already counted stay.
- **Restart.** `line_stats`, `line_commits`, `line_edits` are in SQLite; `LinesLive` is rebuilt at project open from them plus one recomputation of the worktrees that still exist; figures of agents from earlier runs appear in `agents` only for the snapshot's agents (the Past list), `run` is the current run only.
- **Several windows.** Each sidecar tracks its own project; the ledger carries `line_commits` and `line_edits` for scope `all`.
- **"work" versus "personal".** Lines do not depend on the account. A role report groups by `role`; there is no account split.
- **A commit in an agent's worktree made by the user** (Changes view, section 3): recorded with `kind = 'user'` and the agent's branch; the report counts it under "you".

### 2f. What the app does with it

State: `AppView.lines: Option<LinesLive>` (snapshot, then `lines.updated`), `lines_report: Option<LinesReport>`. Pure helper `lines_label(added, removed)` in `figures.rs` (`+351 −50`, thousands separator from 10 000: `+12,400`; `files` capped text `2000+`). Replace: `sidebar.rs` line 158 to 160 (Code badge: if `run.added + run.removed > 0` the green and red figure; else existing `N to merge`; else `clean`), `runpanel.rs` 167 (Lines changed card, sub-line `"{files} files · {branches} branches"`, singular forms; empty `no changes yet`), the strip (line 649), the Agent tab Lines figure (looked up in `agents`, `—` when the agent has no entry and is `Running`, `+0 −0` when idle with no entry), `workflow_run.rs` 290, graph nodes, the Past list and aside, `view/memory/code.rs` `changes_text` (the Worktrees cell becomes `4 files · +214 −38 · 5 commits` from the `Worktree` fields; no `—`), and the **Report** tab. The Report tab (new `view/memory/code_report.rs`, tab already declared as `CodeTab::Report`, `is_ready` becomes true): header segmented Day/Week/Month, project select; the diverging bar chart from `buckets` (green above a 2 pt baseline, red below at the same scale, tooltips `Tue 1: +420 −130`, the whole range is x labels), cards "By role" (bars from `groups`, `you` coloured #00a888), "Live · this run" (from `LinesLive.agents` by agent and `branches`, plus "You" from `projectFolder`), and "Runs and the commits they produced" (from `runs`; the status text `4 commits`, `6 commits · merged` when `merged == commits`, `2 commits · not merged` when `merged == 0`, `3 of 6 merged` otherwise, empty `merged` omitted). The report is requested when the tab opens and on control change.

### 2g. Tests

Sidecar (`sidecar/test/lines.test.ts`, scratch git repositories as in `worktree.test.ts`): `diffCounts(old, new)` on small cases and the 5000-line fallback; Edit and Write tool-call counting through a fake session (success counts, `is_error` does not, `replace_all` multiplies, a file outside the project is ignored, Write over an existing file diffs); worktree figure on a repository with one commit ahead, one staged change, one unstaged change, one untracked file, one junk file (`__pycache__`), one binary file: assert the exact numbers and `files`; a clean worktree gives zeros and is not recomputed (spy on the git call); merge then `final` figure survives; `line_commits` records each hash once across refreshes and across a `--no-ff` merge; user commit attribution by e-mail; report buckets (day, week from Monday, month), `merged` through `--is-ancestor`; no repository gives zeros without throwing; fixtures parse.

App: `lines_label` and the badge rules (all four states), the Past/Worktrees strings, merging of `lines.updated`, the report's bar scale (zero range, one huge day), the run status text of the report, fixtures parse and round trip.

---

## 3. Git: status, diff, stage, commit, discard, log, branches, remote

### 3a. What the user sees

**Code → Changes** (DChanges): three panes. "Where" lists the project folder (labelled "You", with the agents that worked in it) and each agent worktree with its agent, status glyph and `+214 −38`. The middle pane lists the changed files of the selected place with a checkbox (checked = staged, partly checked = partly staged), the status letter (M, A, D, R, `?`) and `+8 −2`, "Stage all", the commit message box with `Commit ⌘↵` and the footer `2 files, 1 hunk staged · as you`, and `Discard changes…`. The right pane shows the diff (Unified or Split) with `Stage hunk` and `Discard hunk…` on each hunk bar. In a worktree that an agent is working in, the files and diff are shown but every button that changes anything is disabled with the tooltip from `writeBlockedReason`. **Code → History** (DHistory): the branch list on the left (`main You · ↑2 ↓0`, agent branches with their agent and `+5 on main`), the commits of the selected branch in the centre (hash, message, run tag, author as agent link or "You", time, `+14 −3`), `New branch`, `Open pull request`. The header chip `main ↑2 ↓0 origin` opens the branch popover (switch, create), next to ghost `Pull` and secondary `Push 2`. The **sidebar** project line reads `~/code/harbor · main ↑2`. **Worktrees** (DWorktrees) gets the lines column and the list of lost commits in the remove dialog; Merge and Remove keep their rules.

### 3b. Where the data comes from, exact commands, safety

All git runs in the sidecar through one new module `sidecar/src/git.ts` that re-exports `git()` of `worktree.ts` (argument array, environment without `GIT_*`, `LC_ALL=C`, `GIT_TERMINAL_PROMPT=0`; add `GIT_SSH_COMMAND=ssh -o BatchMode=yes` unless the user's environment sets it, so a missing passphrase fails instead of waiting for a terminal that does not exist, and `GH_PROMPT_DISABLED=1`, `NO_COLOR=1` for `gh`) and adds: a timeout (local commands 20 s, `status` and `diff` 15 s, commands that talk to a remote 60 s; on timeout the process is killed and the error says `timed out after N s`), an output cap (stdout is read up to 4 MiB for status and log and 1 MiB for diffs; past the cap the process is killed and the result is flagged truncated), and the **repository queue**: `WorktreeManager.serial` becomes `GitQueue`, one per project repository, shared by `WorktreeManager` and the new service, so a `git.commit` never races a `worktree.merge` or the merge-base reads. Commands that change anything go through the queue; reads (`status`, `diff`, `log`, `for-each-ref`, `rev-list`) use `--no-optional-locks` and run beside it. The git binary is the user's (`git` on PATH; Apple's git 2.39 is the baseline, so nothing below needs a newer one); `gh` is searched in PATH plus `/opt/homebrew/bin` and `/usr/local/bin` (an app started from Finder has a minimal PATH; `sidecar.rs` does the same for `bun`).

**Targets.** Every request names where it acts with `branch: string | null`: `null` is the project folder; a string is the `Worktree.branch` of an agent worktree. A name that is not a known worktree is an error (`there is no worktree for branch X`, the existing sentence).

**Commands, per request** (`<t>` is the target's folder; `--` ends options, and every path is passed as `:(literal)<path>`):

| Request | Git command |
|---|---|
| `git.status` | `git --no-optional-locks status --porcelain=v2 --branch -z --untracked-files=all` in `<t>`; then `git diff --numstat -z HEAD` (against the empty tree `4b825dc642cb6eb9a060e54bf8d69288fbee4904` in a repository with no commit) for the per-file figures; untracked files counted like section 2; `git rev-parse --git-path MERGE_HEAD` (and `rebase-merge`, `rebase-apply`, `CHERRY_PICK_HEAD`, `REVERT_HEAD`) to set `operation`; for a worktree, `git rev-list --count <base>..HEAD` for `aheadOfBase` |
| `git.diff` | unstaged: `git diff --no-color --no-ext-diff --no-renames -U<context> -- :(literal)<path>`; staged: the same with `--cached`; commit: `git show --no-color --no-ext-diff --no-renames --format= -U<context> <hash> -- :(literal)<path>`; an untracked file: `git diff --no-index --no-color -U<context> -- /dev/null <path>` (exit code 1 means "differs" and is success) |
| `git.show` | `git show --no-color --no-renames --numstat --format=%H%x1f%an%x1f%aI%x1f%P%x1f%s%x1f%b <hash>` |
| `git.stage` | whole file: `git add -A -- :(literal)<path>` (this also stages a deletion); one hunk: the hunk is cut from `git diff` (unstaged side) and applied with `git apply --cached --recount -` on stdin |
| `git.unstage` | whole file: `git restore --staged -- :(literal)<path>` (in a repository with no commit: `git rm --cached -q --`); one hunk: from the staged side, `git apply --cached --reverse --recount -` |
| `git.commit` | `git commit -F - --cleanup=whitespace` with the message on stdin (`#` lines are kept; markdown headings survive). Hooks run as the user's git would run them; `--no-verify` is never used; `--amend` is not offered. The request fails with `nothing is staged` when the index equals HEAD |
| `git.discard` | tracked file with changes: `git restore --source=HEAD --staged --worktree -- :(literal)<path>`; staged new file: `git rm -f -q -- :(literal)<path>` (removes it); untracked file: unlink the file after checking it is listed by `git ls-files --others --exclude-standard`, resolves inside the folder (realpath, no symlink out) and is not a directory; one hunk: `git apply --reverse --recount -` of the unstaged hunk |
| `git.log` | `git log --no-color --format=%x1e%H%x1f%an%x1f%aI%x1f%P%x1f%s --numstat --no-renames -n <limit+1> --skip <n> <head> [^<base>]` |
| `git.branches` | `git for-each-ref --format=%(refname:short)%1f%(objectname:short)%1f%(upstream:short)%1f%(upstream:track,nobracket)%1f%(committerdate:iso-strict)%1f%(subject) refs/heads` and `git worktree list --porcelain` for the folders; `git rev-list --count <base>..<branch>` for agent branches |
| `git.switch` | `git switch <name>` (never `-f`, `-C`, `--discard-changes`, `--detach`) |
| `git.branch.create` | `git check-ref-format --branch <name>`, then `git switch -c <name> [<from>]` |
| `git.fetch` | `git fetch --prune <remote>` |
| `git.pull` | `git fetch <remote>` then `git merge --ff-only @{upstream}` (never `git pull`, never rebase, never a merge commit) |
| `git.push` | `git push` when the branch has an upstream; otherwise `git push -u <remote> <branch>` when there is exactly one remote, or one named `origin`; otherwise an error asking the user to configure one |
| `git.pr` | `gh --version`, `gh auth status`, push as above when the branch is not on the remote or is ahead, `gh pr view <branch> --json url -q .url` (an existing pull request is returned with `existed: true`), else `gh pr create --head <branch> --base <base> --title <title> --body-file - [--draft]` with the body on stdin |
| `git.refresh` | recompute the summary and the poll fingerprints now (like `worktrees.refresh`) |

`<remote>` is the remote of the branch's upstream, else the only remote, else `origin`. `<context>` is 3 by default, at most 20.

**Safety rules (D7, binding).**

1. The sidecar never runs `--force`, `--force-with-lease`, `-f` (except `git rm -f` on a file the user is discarding, above), `--hard`, `reset`, `clean`, `rebase`, `cherry-pick`, `stash`, `branch -D`, `push --delete`, `push --tags`, `push --mirror` or `--all`, `gc`, `worktree remove` (that stays in `worktree.remove`), `config` writes, or anything with `-c` that changes behaviour (the existing test helper's `-c user.name` is for tests only). `git.switch` and `git.branch.create` are the only commands that move HEAD of the project folder.
2. **Never touch a branch an agent is working in.** A request that would change the index, the working tree or HEAD of a worktree whose branch `inUse` is true (an open agent has it as its folder: the existing `WorktreeManager` `inUse` callback) is refused with `<Agent> is working in <branch>. Metal changes nothing there while an agent works in it.` This covers `git.stage`, `git.unstage`, `git.commit`, `git.discard`, `git.pull` and `git.switch` on that target. `git.fetch` only updates remote refs and is not affected. `git.push` and `git.pr` only read the worktree and are allowed on an active branch (the design offers "Open pull request" for a branch whose agent is working). Reads are always allowed. In the project folder there is always at least Master (shared checkout), so the rule does not apply to it; instead `git.switch` is refused while an open agent has an `Edit` or `Write` tool call in flight (between its `tool_use` and its `tool_result`), and the app asks first when any agent is open in the folder (see the confirmation table below).
3. **Discard only on an explicit request that names the paths** (and hunks). There is no "discard all" request. Every path must appear in a fresh `git status` of the target at the moment of the request, otherwise the request fails with `<path> has no changes to discard (the list was out of date). Nothing was discarded.` and **nothing** is discarded (all paths are checked before the first one is touched). The result lists what was thrown away.
4. A hunk request carries `diffHash`, the hash returned by `git.diff` for that path and side. The sidecar recomputes the diff, and when the hash differs fails with `<path> changed since you looked at it. Reload the diff.`
5. Pull is fast-forward only (error text in the table below); push never rewrites the remote; a push that the remote rejects is an error with git's reason, never retried.
6. Pull request: `gh` only. If `gh` is not found: `The GitHub CLI (gh) is not installed. Install it from https://cli.github.com, or push the branch and open the pull request on the website.` If `gh auth status` fails: `gh is not signed in. Run "gh auth login" in a terminal.` Metal never reads or stores a GitHub token. A remote that is not GitHub gets gh's own error text.
7. Paths: relative, no `..`, no leading `/` or `:`; the sidecar rejects others with `bad path`. Branch names for `branch.create` must pass `check-ref-format` and must not start with `metal/` (reserved for agent branches).
8. Nothing here touches the billing guard or an API key; git and `gh` use the user's own credentials.

**Who needs confirmation in the app (the app asks, the sidecar never prompts).**

| Action | Confirmation |
|---|---|
| Stage, unstage, stage all, stage hunk | none |
| Commit | none (the message box is the intent; empty message disables the button) |
| Discard file, discard hunk, discard changes | always: the dialog of screens.md section 0 ("Dialog"), tinted amber, lists each path with `+3 −1` and says untracked files are deleted for good: `You will lose: docs/api.md (+3 −1), notes.txt (new file, 12 lines, deleted)`; button `Discard` solid red |
| Switch branch | none when the folder has no uncommitted changes and no agent is open in it; otherwise a confirmation strip: `Master and Leader #1 work in this folder. Their files change under them when you switch.` and, if dirty, git's own refusal text is shown if it cannot carry the changes over |
| Create branch | none |
| Fetch | none |
| Pull | none (fast-forward only) |
| Push | confirmation strip `Push 2 commits to origin/main?` with the commit subjects (first 3); `Push` |
| Open pull request | the dialog is the confirmation: title, body, draft switch, `base`, the text `Pushes <branch> to origin first.` when needed; `Open pull request` |
| Merge worktree, remove worktree | unchanged (existing); the remove dialog now lists lost commits from `Worktree.unmergedCommits` and lost files from `Worktree.files/added/removed` |

**How errors come back.** A refused or failed action is `{ ok: false, error }` with one sentence in the user's terms (table below); the app shows it as a dismissible error notice in the Code area, keeps the view as it was, and re-requests `git.status`. Nothing returns partial success except `git.discard` (which is all-or-nothing before it starts, then reports per-path failures it could not predict, such as a file locked by another process) and `git.stage` / `git.unstage` with several items (items are applied in order; the first failure stops and the error names the item; the result of the requests before it stands and the app re-reads the status).

| git said (match on stderr, `LC_ALL=C`) | Sentence the sidecar sends |
|---|---|
| `not a git repository` | `This folder is not a git repository.` |
| `Please tell me who you are` / `empty ident` | `git does not know who you are. Set user.name and user.email (git config --global ...), then commit again.` |
| `non-fast-forward`, `[rejected]`, `fetch first` on push | `push rejected: <upstream> has commits you do not have. Pull first (Metal never forces a push). git said: <first line>` |
| `Not possible to fast-forward`, `diverging` | `cannot fast-forward: <branch> and <upstream> have both moved. Merge or rebase in a terminal; Metal only fast-forwards.` |
| `would be overwritten by checkout` / `Your local changes` on switch | `Switching would overwrite your uncommitted changes in: <files>. Commit or discard them first.` |
| `no upstream`, `has no upstream branch` | `<branch> has no upstream and there is more than one remote. Set one with: git push -u <remote> <branch>` |
| `Could not resolve host`, `unable to access`, `Connection timed out`, `Permission denied (publickey)` | `Could not reach <remote>: <first line of git's message>` |
| `pre-commit hook` failure (non-zero exit of `git commit` with hook output) | `The commit was stopped by a hook: <last 3 lines of the hook's output>` |
| a timeout | `<command> timed out after <n> s and was stopped.` |
| anything else | `git <command> failed: <first line of stderr, or "exit <code>">` |

**Summary and polling.** `GitSummary` describes the **project folder**. It is computed at project open, after every git write request, after `worktree.merge`/`remove`, and by a poll: every 15 seconds normally, every 5 seconds while any agent is running or a `git.status`/`git.refresh` arrived in the last 60 seconds (the Code area is open). The poll runs `git status --porcelain=v2 --branch -z --untracked-files=no` (cheap, tracked files only) and reads `FETCH_HEAD` mtime; the full status with untracked files is computed only on `git.status`. A fingerprint (the summary as JSON plus `HEAD` of every worktree and the output hash of each dirty worktree's status) is compared with the last one; `git.updated` is sent only when it differs, with `changed` listing the targets (`null` for the project folder, branch names for worktrees) whose fingerprint changed, so the open view knows to re-request `git.status`. There is **no automatic `git fetch`**: ahead/behind of the remote is as of the last fetch, shown in the summary as `fetchedAt` (question 6).

### 3c. Wire shapes

```ts
GitSummary = {
  repo: bool, reason: string | null,            // repo false: reason is the sentence for the empty state
  branch: string | null,                        // null: detached or no repository
  detached: bool, head: string | null,          // short hash; null in an empty repository
  upstream: string | null,                      // "origin/main"
  ahead: int, behind: int,                      // against upstream; 0 when there is none
  remote: string | null,                        // the remote used for push and pull ("origin"); null when there is none
  dirty: int,                                   // changed files in the project folder, tracked only
  staged: int,
  operation: "merge" | "rebase" | "cherry-pick" | "revert" | null,
  fetchedAt: string | null,                     // local time of the last fetch (FETCH_HEAD mtime)
  ghInstalled: bool }

GitFile = { path: string, oldPath: string | null,
            index: string, worktree: string,    // porcelain letters; "" for none: M A D R C T U ?  ("?" only in `worktree`, with index "")
            added: int, removed: int, binary: bool,
            agents: string[] }                  // names of shared-checkout agents whose counted edits touched the file this run (project folder only)

GitStatus = {
  branch: string | null,                        // the target of the request: null = project folder, else the worktree branch
  repo: bool, reason: string | null,
  current: string | null,                       // branch checked out there; null when detached
  detached: bool, head: string | null,
  upstream: string | null, ahead: int, behind: int,
  base: string | null, aheadOfBase: int,        // worktrees only (base from the worktree row)
  operation: "merge" | "rebase" | "cherry-pick" | "revert" | null,
  files: GitFile[],                             // sorted by path, at most 2000
  totalFiles: int, truncated: bool,
  workingAgents: [{ agentId: string, name: string }],   // open agents whose folder is this target
  canWrite: bool, writeBlockedReason: string | null }   // false in a worktree an agent works in, with no repository, in the middle of an operation

GitHunk = { index: int, header: string, oldStart: int, oldLines: int, newStart: int, newLines: int, section: string,
            lines: [{ kind: "context" | "add" | "del" | "noeol", old: int | null, new: int | null, text: string }] }
GitDiff = { branch: string | null, path: string, oldPath: string | null, side: "unstaged" | "staged" | "commit", commit: string | null,
            binary: bool, added: int, removed: int, truncated: bool, tooLarge: bool,
            hash: string,                       // 12 hex characters of the sha1 of the raw diff text: the `diffHash` of hunk requests
            notice: string | null, hunks: GitHunk[] }

GitItem = { path: string, hunk: int | null, diffHash: string | null }     // hunk null: the whole file; diffHash required when hunk is set
GitCommit = { hash: string, short: string, subject: string, author: string, authorKind: "agent" | "user",
              agentId: string | null, agentName: string | null, runId: string | null,
              time: string, added: int, removed: int, files: int, merge: bool }
GitBranch = { name: string, current: bool, upstream: string | null, ahead: int, behind: int,
              aheadOfBase: int | null, base: string | null,                  // set for agent branches only
              agentId: string | null, agentName: string | null, worktreePath: string | null, inUse: bool,
              lastCommit: { short: string, subject: string, time: string }, lines: { added: int, removed: int } | null }
```

| Request (params) | Result |
|---|---|
| `git.status` `{ branch }` | `GitStatus` (no repository is a result with `repo: false`, not an error) |
| `git.diff` `{ branch, path, side, commit: string \| null, context: int }` | `GitDiff` |
| `git.show` `{ branch, hash }` | `{ commit: GitCommit, body: string, files: GitFile[], truncated: bool }` |
| `git.stage` `{ branch, items: GitItem[] }` | `GitStatus` (after) |
| `git.unstage` `{ branch, items }` | `GitStatus` |
| `git.commit` `{ branch, message }` | `{ commit: GitCommit, status: GitStatus }` |
| `git.discard` `{ branch, items }` | `{ discarded: int, failed: [{ path, error }], lost: [{ path, added, removed }], status: GitStatus }` |
| `git.log` `{ ref: string, base: string \| null, limit: int, cursor: string \| null }` | `{ ref, head: string, base: string \| null, commits: GitCommit[], nextCursor: string \| null }` |
| `git.branches` `{}` | `{ current: string \| null, detached: bool, remotes: string[], branches: GitBranch[], truncated: bool }` (local branches, at most 100: current first, then agent branches by last commit, then the rest by last commit) |
| `git.switch` `{ name }` | `{ summary: GitSummary }` |
| `git.branch.create` `{ name, from: string \| null }` | `{ summary }` |
| `git.fetch` `{}` | `{ summary }` |
| `git.pull` `{}` | `{ outcome: "up_to_date" \| "fast_forward", commits: int, summary }` |
| `git.push` `{ branch: string \| null }` | `{ pushed: int, upstream: string, setUpstream: bool, summary }` |
| `git.pr` `{ branch, base, title, body, draft }` | `{ url: string, existed: bool, pushed: bool }` |
| `git.refresh` `{}` | `null` |

Events: `{ event: "git.updated", summary: GitSummary, changed: (string | null)[] }`. Also `worktrees.updated` carries the new `Worktree` fields (section 0.5).

**Diff limits (truncation rules).** The sidecar reads at most 1 MiB of diff text and at most 2000 lines of hunks; a line longer than 2000 characters is cut with `…`. Past either limit `truncated` is true, `tooLarge` is true when the file exceeded 1 MiB, the hunks end at the last complete hunk or at the line cap, `added`/`removed` still carry the true totals from `numstat`, and `notice` says `Showing the first 2000 of 48210 changed lines. Open the file in an editor to see the rest.` A binary file has `binary: true`, no hunks and `notice: "Binary file: not shown."`. A hunk request on a truncated diff is refused (`diffHash` is of the cut text, so it never matches a stage of a hunk past the cut: the hunk simply does not exist).

**Log pagination.** `limit` defaults to 50 and is at most 200. `cursor` is opaque (`<head hash>:<skip>`); the first request sends `null`, the answer's `head` pins the history so later pages of a log that is gaining commits stay consistent, and `nextCursor` is `null` on the last page. `base` set lists only commits in `ref` that are not in `base` (`^base`); the sidecar never walks past a commit limit of 5000 per request chain. Commit attribution: `agentId`, `agentName`, `runId` come from `line_commits` (section 2); a commit not found there on an agent branch is attributed to the worktree's agent; any other commit is `authorKind: "user"` with null ids. `author` is the git author name, never the e-mail.

### 3d. Fixtures (batch 2)

| File | What it shows |
|---|---|
| `request.git_status.json`, `response.git_status.json` | Project folder: main `↑2 ↓0 origin`, three files (staged, partly staged, unstaged), Leader #1 marked on a file |
| `request.git_status.worktree.json`, `response.git_status.worktree.json` | An active agent worktree: `canWrite: false` with the reason, an untracked file and a binary file |
| `response.git_status.no_repo.json`, `response.git_status.detached.json` | Empty states |
| `request.git_diff.json`, `response.git_diff.json` | Two hunks of `src/http/mod.rs`, `hash` for hunk requests |
| `response.git_diff.binary.json`, `response.git_diff.truncated.json` | The two limits |
| `request.git_show.json`, `response.git_show.json` | One commit with its files |
| `request.git_stage.json` (a file and a hunk), `response.git_stage.json`, `request.git_unstage.json`, `response.git_unstage.json` | |
| `request.git_commit.json`, `response.git_commit.json` | Commit and the status after it |
| `request.git_discard.json`, `response.git_discard.json` | What was lost |
| `request.git_log.json`, `response.git_log.json`, `request.git_log.next.json`, `response.git_log.page.json` | Agent branch ahead of `main`; second page with `nextCursor` |
| `request.git_branches.json`, `response.git_branches.json` | Current, two agent branches (in use), an interrupted agent's branch, a release branch |
| `request.git_switch.json`, `response.git_switch.json`, `request.git_branch_create.json`, `response.git_branch_create.json` | |
| `request.git_fetch.json`, `response.git_fetch.json`, `request.git_pull.json`, `response.git_pull.json`, `request.git_push.json`, `response.git_push.json`, `request.git_pr.json`, `response.git_pr.json`, `request.git_refresh.json` | Remote actions |
| `event.git_updated.json` | Summary plus `changed: [null, "metal/run-7/developer-2"]` |
| `response.error.git_push_rejected.json`, `response.error.git_pull_diverged.json`, `response.error.gh_missing.json`, `response.error.git_branch_in_use.json`, `response.error.git_discard_unlisted.json` | The sentences of the table in 3b, as error responses |

`GitSummary`, `Snapshot.git`, the `git.updated` event and the summary poll belong to **batch 1** (the sidebar's project line and the Code badge need them, and the poll shares the lines refresh); every request of this section is **batch 2**. The fixtures keep their numbers consistent with section 1d: `projectFolder` of `lines.updated` (+14 −3, 3 files) equals the sum of the three files of `response.git_status.json`.

### 3e. Edge cases

- **No git repository.** `git.status` returns `repo: false`, `reason: "This folder is not a git repository."`, `canWrite: false`; `GitSummary.repo` false. The Code area shows one empty state ("This folder is not a git repository. Agents work in the folder itself and Metal cannot show changes or history. Run `git init` and make a first commit to turn this on.") on Changes and History; Worktrees shows its existing empty state; the sidebar project line shows only the folder; the Code badge uses the edits figure only. Every other git request in such a folder is an error with the same sentence. An **empty repository** (no commit): `repo: true`, `head: null`, `branch` is the unborn branch name (`git symbolic-ref --short HEAD`), diff against the empty tree, `git.log` returns no commits, worktree creation is already refused by `hasCommit` (existing).
- **Detached HEAD.** `current: null`, `detached: true`, `head` set; the chip reads `HEAD a1b2c3d (detached)`; commit works; push and pull are disabled (`canWrite` stays true, the actions check `branch`); `git.push` fails with `HEAD is detached. Switch to a branch to push.`; the branch popover can switch.
- **No remote.** `remote: null`, `upstream: null`; Pull, Push and Open pull request are hidden and a one-line hint `No remote configured` replaces them in the header; `git.push`, `git.pull`, `git.fetch`, `git.pr` fail with `This repository has no remote. Add one with: git remote add origin <url>`.
- **No upstream but a remote.** Push sets it (`setUpstream: true`) when `<remote>` is unambiguous. Behind/ahead show `—`.
- **Merge, rebase or cherry-pick in progress** (`operation` set): all writes except `git.discard`'s read-only checks are refused with `A <operation> is in progress. Finish or abort it in a terminal first.`; the Changes view shows the files with their `U` state and a warning notice.
- **Huge diff, binary file, huge file list.** See the truncation rules and the 2000-file cap (`truncated: true`; the list says `2000 of 5310 files`).
- **Agent stopped or interrupted mid-turn.** Its worktree is not `inUse` (interrupted agents hold no folder: `WorktreeManager.inUse` is false once the agent is not open), so the user can stage, commit or discard there (screens.md 3.5 "1 file with uncommitted changes"). The commit is the user's (`authorKind: "user"`), in the agent's branch.
- **Restart of the sidecar.** Nothing git-related is kept in memory that matters; summary, status and logs are recomputed. `line_commits` persists.
- **Several project windows.** Each sidecar has its own queue; two windows on the same repository can still race on a git lock. A lock error (`index.lock`) is reported as `git is busy in this folder (another git command is running). Try again.` and never retried silently.
- **"work" versus "personal".** Not relevant to git; the commit identity is the user's git config. The activity of agents on either account is attributed by `line_commits.agent_id`.
- **Case and unicode paths.** `-z` output and `core.quotepath=off` are used everywhere; paths are UTF-8 strings.

### 3f. What the app does with it

State in `AppView`: `git: Option<GitSummary>` (snapshot, then `git.updated`), `code: CodeState` with the selected place (`None` = project folder, or a branch), the last `GitStatus` per place visited, the selected file and side, the `GitDiff` of the selection, the commit message draft (kept per place until committed), `branches: Option<GitBranches>`, the history of the selected branch with its cursor. Requests are made when a view opens or its selection changes and again when `git.updated.changed` names the place being shown (the app does not poll). Writes show a disabled button with a spinner label until the answer arrives; the answer's `GitStatus` replaces the stored one.

Views (`crates/metal-app/src/view/memory/code.rs` becomes a directory of files; the existing pure logic stays in `code.rs`):

| File | Content |
|---|---|
| `view/memory/code.rs` | `CodeTab`, header (segmented tabs, branch chip, Pull, Push `N`), Worktrees tab; `is_ready()` true for all four tabs; `empty_text` strings of Changes, History and Report removed except the no-repository one |
| `view/memory/code_changes.rs` (new) | Where list, file list with checkboxes and `Stage all`, commit box with `⌘↵`, `Discard changes…`, diff pane (Unified and Split from `GitDiff`, hunk bars with `Stage hunk` and `Discard hunk…`), disabled states from `canWrite` |
| `view/memory/code_history.rs` (new) | Branch list, commit table, `New branch`, `Open pull request` dialog, branch popover (switch input, create) |
| `view/memory/code_report.rs` (new) | Section 2f |
| `view/sidebar.rs` | Project line `~/code/harbor · main ↑2` from `GitSummary` (`main ↑2 ↓1`, detached `a1b2c3d`, no repository: folder only); Code badge (section 2f) |
| `view/shell.rs` | `ShellCmd` gets `CommitStaged` (⌘↵ in the commit box only, not a global binding), nothing else new here; palette commands in section 4 |

Rules the views follow: a checkbox is checked when `index` is not empty and `worktree` is empty, partly checked when both are set, unchecked otherwise (an untracked `?` file is unchecked); clicking toggles by `git.stage` or `git.unstage` of the whole file; hunk buttons send `GitItem { path, hunk, diffHash }` with the `hash` of the diff on screen. The footer `2 files, 1 hunk staged · as you` counts files with `index` set and, from the staged-side diff of the selected file, hunks. The status letter shown is the `index` letter when it is set and `worktree` is empty, otherwise the `worktree` letter; an untracked file shows `?` in the colour of an added file. The diff pane's file header `src/http/mod.rs +10 −2` uses `GitDiff.added/removed`. Agent names in `GitFile.agents` and `GitCommit.agentName` are accent links to the agent (existing `agent link` helper). Time cells use the existing `time_label`. A `GitCommit.runId` of `run-7` is shown as the accent tag `run #7`. The `Worktrees` tab keeps its tags and Merge/Remove rules and adds the changes cell; its remove dialog lists `unmergedCommits` subjects and the file count.

Demo mode: `demo.rs` gets a `GitSummary` (`main ↑2`), one `GitStatus` for the folder (the three files of the fixture) and one for `metal/run-7/developer-2` (`canWrite: false`), diffs for each file (the two hunks of the fixture for `src/http/mod.rs`, generated small hunks for the others), the log of the agent branch and of `main`, the branch list, and the worktree additions. `demo_server.rs` makes stage, unstage, commit and discard mutate the sample list (a commit appends a `GitCommit` to the log and clears the staged files; `ahead` grows by one), refuses push, pull, fetch, switch, create and `git.pr` with the demo notice, and answers `git.status`, `git.diff`, `git.log`, `git.branches`, `git.show` from the sample.

### 3g. Tests

Sidecar (`sidecar/test/git.test.ts`, helper copied from `worktree.test.ts`: `mkdtemp`, `git init -b main`, local identity; remote tests use a second bare repository `git init --bare` in the temp folder as `origin`): status parsing from `porcelain=v2` for modified, staged, both, added, deleted, renamed, untracked, unmerged, unborn branch, detached, with a path containing spaces, a quote and non-ASCII; `ahead/behind` against the bare remote after a commit and after a commit pushed from a second clone; `operation` during a conflicted merge; diff parsing (hunk header numbers, `noeol`, two hunks, a new file, a deleted file, a 3000-line file hitting the cap, a binary file); stage one hunk of two, unstage it, `diffHash` mismatch refused; commit with a multi-line message containing `#` lines and a hook that fails (message in the error) and one that passes; nothing staged; discard a modified file, a staged new file, an untracked file, a file outside the list (nothing discarded, error), a path with `..`, a symlink out of the folder; refuse all writes in a worktree reported `inUse`, allow them when not, and allow push there; log pagination across three pages with a moving head, base exclusion, attribution from `line_commits`; branches with upstream track parsing; switch refusing with dirty overwrite, create with an invalid name and a `metal/` name; pull fast-forward and diverged (error text); push to the bare remote, rejected push (second clone ahead), `-u` with one remote, error with two remotes and no upstream; `gh` through a stub script earlier in `PATH`: missing (no `gh` on PATH), not signed in (stub exits 1 on `auth status`), existing pull request, create; timeout (a stub `git` that sleeps, with the timeout injected as a constructor option so the test does not wait 20 s); summary poll emits `git.updated` only on change; a request in a folder with no repository; none of the forbidden flags of rule 1 ever reach the runner (a spy on `git()` asserting argument arrays over the whole suite).

App: checkbox and letter rules, footer counts, diff line numbering for Unified and Split, hunk selection to `GitItem`, `canWrite` disabling and tooltips, the confirmation texts (discard list, switch with agents open, push with commit subjects), error notice routing, branch chip text for every `GitSummary` state, history table rows from the fixtures, `time_label` use, fixtures parse and round trip, demo server mutations.

---

## 4. Search and commands (the ⌘K palette)

### 4a. What the user sees

⌘K (also the sidebar's "Search or run…" box, and Go → Search) opens one palette centred over the window on a 60% scrim (system.md 8, DPalette): a 50 pt input row (`search` icon, the field with the placeholder "Search everything, or type > for commands", an `esc` key cap), a list with group labels and 32 pt rows (icon or status glyph, title, grey secondary text, optional key cap), a 32 pt footer with the key hints. Width **520** (the design draws three 410 pt panels side by side to show three states; one real palette is a little wider so titles fit; maximum height 560, at most 14 rows visible, centred horizontally, its top edge 72 pt below the window top, narrower than 560 windows shrink to the window width minus 48). Three states as drawn: **empty query** shows `Recent` (up to 8 items opened before: an agent, an artifact, a note, a workflow run, a tool server) and `Go to` (Master ⌘1, Needs you with its count `2 waiting` ⌘2, Tasks ⌘3, Code ⌘5, then the other areas); **a typed query** shows results grouped by kind with the icon of the kind, at most 5 per group, in the order Agents, Activity, Notes and artifacts, Tasks, Workflows and runs, Roles, Tool servers, Code and settings (branches, settings), and the footer `↑↓ move · ↵ open · ⌘↵ open beside · 9 of 23` (shown of total); **command mode** (the query starts with `>`) shows actions with their key caps and the footer `↑↓ move · ↵ run · ⌫ on empty: back to search`. Everything works by keyboard: ↑ and ↓ move, ↵ opens or runs, ⇥ jumps to the first row of the next kind and ⇧⇥ to the previous, Esc closes (the first Esc in command mode with a non-empty query clears it), ⌘↵ opens "beside": an agent opens in the run panel's Agent tab while the current screen stays; for every other kind it is the same as ↵. Selecting a result records it in Recent.

### 4b. Where search runs, and why (D9)

**Two places, merged in the app.**

- **In the app, synchronously on every keystroke, over state the window already holds:** agents (name, role, `now`, task, branch), tasks (title, detail, status), workflows and workflow runs, roles, tool servers, note and artifact **names and paths**, branches (from the last `git.branches`), settings entries, areas, commands, recents, waiting items. The data is small (hundreds of rows), already in `AppView`, changes constantly and must respond in under 16 ms; a round trip to the sidecar would be slower, would need the sidecar to mirror live UI state (status, selection, waiting items), and would add nothing.
- **In the sidecar, over data the app does not hold:** the **text of agent activity** (every run's transcripts in `events`, which the app loads one agent at a time), **messages** (`messages`, the app keeps only the newest), and the **bodies of notes and artifacts** (files on disk; the app has only their names). One request, `search.query`, started 150 ms after the last keystroke when the query is at least 2 characters and not in command mode. Its answer is merged into the groups Activity (activity and message hits) and Notes and artifacts (body hits, with the match count: `mentions redis 14×`). The app ignores an answer whose `searchId` is not the latest. Local results are shown at once; remote ones arrive within about 50 ms for a normal project and are inserted without moving the selection (a selected row is tracked by key, not by position).

How the sidecar searches: a **scan in code, not SQL `LIKE` and not FTS5**. Unicode case-insensitive matching (`toLocaleLowerCase`) needs code (SQLite `LIKE` is ASCII only); the volume is small for one person's project (transcript lines are clipped to 400 characters, messages to 300, notes and artifacts are files of at most 1 MB); a scan with a budget is simple, has nothing to backfill and nothing to keep in step. Implementation: `store.iterateEvents()` and `iterateMessages()` over `SELECT ... ORDER BY rowid DESC` with bun:sqlite's `.iterate()` (newest first), test each row's text in JS, stop at the per-kind cap or after **250 ms** (`partial: true`); every 500 rows the loop checks whether a newer `searchId` has arrived and returns early; note and artifact bodies are read through a small cache keyed by path and mtime, matches counted by occurrences. The query is split on whitespace; every word must occur (AND), case and accents folded with `normalize("NFD")` stripping combining marks on both sides. If measured on a 100 000-event database the scan exceeds 250 ms, the stated upgrade is an FTS5 table filled on insert; do not build it now.

### 4c. Wire shapes

```ts
// request: search.query
{ query: string,                                     // at least 2 characters after trimming, otherwise an empty result
  kinds: ("activity" | "message" | "note" | "artifact")[],
  limit: int,                                        // total hits, at most 50; each kind gets at most ceil(limit / kinds.length)
  searchId: int }                                    // chosen by the app, echoed back
// result
{ query: string, searchId: int, tookMs: int, partial: bool, truncated: bool,
  hits: [{ kind: "activity" | "message" | "note" | "artifact",
           agentId: string | null,                   // activity: the agent whose transcript it is; message: the sender; note/artifact: the last writer's id when in this run
           agentName: string | null,                 // also set for a writer from an earlier run ("Tester #1") and "You"
           seq: int | null,                          // activity: AgentEvent.seq; message: Message.seq
           time: string | null,                      // local time of the line, or the file's last change
           title: string,                            // "Developer #2 says", "Leader #1 to Developer #2 (spawn)", the note path, the artifact name
           snippet: string,                          // at most 160 characters around the first match, with "…" at a cut end; the app highlights the query words itself
           count: int,                               // occurrences in the item (1 for lines, the body count for notes and artifacts)
           scope: "shared" | "role" | null, role: string | null,   // notes
           path: string | null }] }                  // notes: Note.path; artifacts: Artifact.name
```

`partial` is true when the 250 ms budget or a newer search stopped the scan; `truncated` when more hits existed than `limit`. Order within a kind: activity and messages newest first, notes and artifacts by `count` descending then newest. There is **no pagination**: a palette shows a handful; the user refines the query. No event: search is only asked for. Recents, the command list and the index of local items are not on the wire.

### 4d. Fixtures (batch 3)

`request.search_query.json`, `response.search_query.json` (one hit of each kind, the note with `count: 6`, the artifact with `count: 14`).

### 4e. Edge cases

- **No project open / sidecar starting:** the palette works with local items; the content groups are empty and a one-line grey note under the list says "Searching stored text needs the project to be open" only if the request errored.
- **A huge transcript history:** the budget and the per-kind cap bound the work; `partial: true` shows `+` after the count in the footer (`9 of 23+`).
- **Accents and case:** `Zażółć` is found by `zazolc`; the match highlight in the app uses the same folding on the snippet.
- **Query shorter than 2 characters:** no `search.query` is sent, local matching still runs (one letter ranks prefix matches only).
- **Several windows:** each window searches its own project only; "open a project" appears as commands (`Open recent project: tidepool`), not as results.
- **Agent stopped or its transcript from an earlier run:** found like any other (transcripts are kept); opening it selects the agent in the Past list and its Agent tab at that `seq`.
- **"work" versus "personal":** not a search dimension; account names are matched in an agent's secondary text.
- **Restart:** nothing is kept in memory; the app rebuilds its index when the snapshot arrives.
- **Wire error:** `search.query` failing never shows a notice; the palette shows the local results only.

### 4f. What the app does with it

New `crates/metal-app/src/view/palette.rs` (pure parts first, as the other view files are laid out) and a thin render part; `view/shell.rs`: `ShellCmd::Palette` bound to `cmd-k` (also in the Go menu as "Search", system.md 8.2), `AppView.palette: Option<PaletteState>`; the sidebar search box (`sidebar.rs` line 105 to 120) and the strip's search icon open it. `ui/components.rs` gets the palette row and group label if the existing list row does not fit. Esc is handled by the palette first.

**The index** (rebuilt on demand from `AppView`; no persistence): one `Item { kind, key, title, secondary: Vec<String>, icon_or_status, time, run: Action }` per:

| Kind (group) | Source | Title | Secondary fields searched | Opens |
|---|---|---|---|---|
| Agent | `agents` | name | role, `now`, first 80 characters of the task, branch, account, status label | `open_agent` (Agent tab or Past aside) |
| Activity, message | `search.query` | the hit's title | snippet | the agent with the transcript scrolled to `seq`; messages open the Timeline filtered to the message |
| Note, artifact | `notes`, `artifacts` (names) and `search.query` (bodies) | path or name | writers, role, kind | Notes area with the item selected |
| Task | `tasks` | title | detail, owner, status | Tasks with the card selected |
| Workflow, run | `workflows`, `workflow_runs` | `name` or `name #N` | description, status, input | Workflows library or the run |
| Role | `roles` | title | name, description, model, source | Roles with the role selected |
| Tool server | `mcp` | name | address host, tool names, auth | Tool servers with it selected |
| Branch | last `git.branches` (requested when the palette opens and the repository exists; cached for the life of the palette) | branch name | agent name, last commit subject | Code → History with the branch selected |
| Setting | static table in `palette.rs`: the seven limits (`maxConcurrent` "Agents running at once", `maxDepth`, `fanOutApproval`, `pauseAtPercent`, `asksPerPair`, `askTimeoutMinutes`, per-account caps), the five notifications, "Default account", "Billing guard", "Accounts" | the label as the Settings screen writes it | the key name | Settings with that section focused |
| Go to | `Route::GO` | `Route::title()` | | the route; secondary shows live counts (`2 waiting`, `6 open`, `+351 −50`, `1 to review`) |
| Command | the registry below | the verb phrase | keywords | runs it |

**Ranking.** The query is lower-cased and split on whitespace; **every word must match** the item (title or a secondary field), otherwise the item is dropped. A word's score against a field is: 100 whole field equal to the word, 80 field starts with it, 65 a word inside the field starts with it (word boundaries: space, `/`, `-`, `_`, `.`, `#`, `:`), 45 contains it, 20 the letters occur in order inside a title of at most 60 characters (a subsequence, only for words of 3 or more letters), 0 otherwise; matches in a secondary field are multiplied by 0.6. An item's score is the mean over words of the best field score for each, plus bonuses: +10 an open agent (a live one outranks a finished one with the same text), +8 updated within the last hour, +6 an item that is in Recent, +4 a waiting agent (status needs approval). Order inside a group: score descending, then recency, then title. Group order is fixed (above). **With an empty query**: Recent in recorded order, then Go to in area order. **Command mode** ranks the same way over the command title and keywords, and shows all applicable commands (alphabetical inside the group order) when nothing follows the `>`.

**Recents.** Stored in `.metal/ui.toml` next to the panel sizes (`UiPrefs` gains `recent: Vec<RecentItem>` with `kind`, `key`, `title`, `at`; the existing `from_toml` already tolerates missing keys): at most 12, newest first, one entry per `(kind, key)`, recorded when the palette opens an item and when the UI opens an agent, note, artifact, workflow run or tool server by other means (a single `AppView::touch_recent(kind, key, title)` called from `open_agent`, the note and artifact selection setters, the run opener and the server selection). An entry whose item no longer exists is dropped when shown. Demo mode keeps them in memory (the existing rule of `save_ui_prefs`).

**The command registry** (`palette.rs`, one table of `Command { id, title, group, icon, keywords, keys: Option<&'static str>, enabled: fn(&AppView) -> Applicable }` where `Applicable` is `Yes`, `No` (hidden) or `Disabled(reason)` (shown grey with the reason as secondary text)). Shortcut hints are **taken from `shell::bindings()` and `Route::key_hint()`** (a unit test asserts every `keys` text equals the binding's display form, so the palette cannot drift from the keymap). The list, from the design (DPalette command state), `system.md` section 8 and `shell.rs`:

| Group | Command | Keys | Applies when |
|---|---|---|---|
| Go to | Master, Needs you, Tasks, Notes and artifacts, Code, Workflows, Usage, Roles, Tool servers, Settings | ⌘1 to ⌘9, ⌘, | always |
| Go to | Back, Forward | ⌘[, ⌘] | history has a target |
| Go to | Graph, Timeline | ⌃⌘G, ⌃⌘T | always |
| Go to | Code: Changes, History, Worktrees, Report | none | always |
| Panels | Hide or Show sidebar | ⌘0 | always |
| Panels | Hide or Show run panel | ⌥⌘0 | Master side screens or narrow window |
| Panels | Focus Master's message box | ⌘L | always |
| Agents | Pause or Resume `<agent>` | ⌥⌘P for the selected agent only | per open agent that is not Master-stopped; one row per agent; resume when paused |
| Agents | Interrupt `<agent>` ("ends the current turn only") | ⌘. for the selected agent | agent is running or needs approval |
| Agents | Stop `<agent>`… ("asks first, says what is lost") | ⇧⌘⌫ for the selected agent | agent is open and not Master (existing rule of `ShellCmd::Stop`) |
| Agents | Pause every agent in this run | none (the design's ⌥⌘P hint conflicts with "Pause or resume selected agent" in `SysKeys` and `shell.rs`; the keymap wins) | at least two agents are running; sends `agent.pause` to each |
| Needs you | Allow once, Always for role, Deny | ⌘↵, ⌥⌘↵, ⌘⌫ | an approval waits (acts on the oldest, like the shortcuts) |
| Workflows | Run workflow `<name>`… | none | one per valid workflow; opens the run form with the input box (`workflow.start`) |
| Workflows | Stop run `<name #N>`…, Pause run, Resume run | none | one per running run; Stop asks first |
| Accounts | Resume `<account>` now | none | the account is paused (`account.resume`) |
| Tasks | New task, Clear done tasks… | ⌘N | none / at least one done task |
| Tool servers and roles | Check all tool servers, Reload roles | ⌘R on that screen | always |
| Code | Commit staged changes, Push, Pull, Fetch, New branch…, Open pull request…, Switch to `<branch>` | none | repository exists; Push when `ahead > 0`; Commit when something is staged; Open pull request when a branch with commits is selected |
| Usage | Export usage as CSV… | none | always |
| Editing | Save, Edit note, Graph zoom in, out and fit | ⌘S, ⌘E, ⌘=, ⌘−, ⇧⌘0 | the screen supports it (the same conditions as `run_command`) |
| App | Open Project…, Open recent project `<name>`, Close window | ⌘O, none, ⌘W | always (recent: not the current project) |

A command runs through `AppView::run_command` or the function behind the same menu item, so palette, key and menu behave the same. A destructive command (Stop, Clear done, Remove) opens the same confirmation as its button; the palette closes first.

Demo mode: `demo_server.rs` answers `search.query` over the sample's transcripts, messages and notes with the same folding rules (a function shared with the real palette's local matcher is not needed; the demo uses a simple substring scan) and `git.branches` from the sample.

### 4g. Tests

Sidecar (`sidecar/test/search.test.ts`): folding (accents, case, Polish letters), AND of words, per-kind caps, newest first, snippet window and ellipsis, the 250 ms budget (a fake clock or a store with 200 000 rows under a test timeout), a newer `searchId` stopping an older scan, notes with several occurrences and role notes, artifacts of nested paths, a note changed on disk picked up by the mtime cache, an empty or one-letter query; fixtures parse.

App (`palette.rs`, no window needed): ranking table (each score step; AND semantics; secondary multiplier; bonuses; stable order), group order and caps with the `shown of total` text, `>` mode switching and ⌫ back, ⇥ next kind, recents (cap, dedupe, drop missing, ordering), every command's applicability for crafted `AppView` states, the keys of the registry equal to `shell::bindings()` and `Route::key_hint()`, merging remote hits without moving the selected key, discarding a stale `searchId`, fixtures parse and round trip.

---

## 5. Welcome window: last-open time and run state per project

### 5a. What the user sees

In the welcome window (screens.md 3.33, `welcome.rs`) each recent project row shows, at the right, `time · status`: `22:06 · run #7 · work paused`, `4 Dec 18:12 · run #6 · interrupted`, `4 Dec 11:40 · idle`, `18 Nov 2025 · idle`. The time is the project's last activity (clock `14:03` for today, `6 Dec 14:03` for another day of this year, `30 Nov 2025` for an older one; build.md's single time format, which supersedes the design's `today 22:06` and `Fri 4 Dec`). The status words: `idle`, `run #7 · 3 running`, `run #7 · 2 need you`, `run #7 · work paused` (or `personal and work paused`), `run #6 · interrupted`. A project that has never been opened with this version shows no right-hand text. The filter, the folder drop, the version line and "Open Project…" stay as they are.

### 5b. Where the data comes from and how it is stored (D10)

The welcome window runs **with no sidecar** (a sidecar is one process per project window), so the data must be readable from disk by the app. The project's sidecar keeps a small file **`<project>/.metal/status.json`**; the app reads it with `std::fs` for each recent path. The app writes nothing new (`recent.json` stays a JSON array of paths; `recent.rs` and its tests are untouched).

- **Written by:** the sidecar, `sidecar/src/status.ts`, atomically (write `status.json.tmp` in the same folder, then `rename`), never throwing (a failure is a `log` warn once).
- **When:** at `project.open` (sets `openedAt`, `windowOpen: true`), whenever one of the fields below changes (coalesced to at most one write per 2 seconds), every 30 seconds as a heartbeat while the window is open (refreshes `updatedAt`), and at shutdown (`windowOpen: false`, final counts; `run.state` is `interrupted` when agents were still open, as they are saved as interrupted, otherwise `idle`).
- **What:** the file `files/project_status.json`:

```ts
ProjectStatus = {
  version: 1,
  projectPath: string,                       // canonical folder path
  openedAt: string | null,                   // local time the sidecar opened the project
  updatedAt: string,                         // local time of this write; the "last open time" shown
  run: null | { id: string, number: int, startedAt: string | null,
                state: "idle" | "running" | "needs_you" | "paused" | "interrupted",
                openAgents: int, runningAgents: int, waiting: int, pausedAccounts: string[] },
  branch: string | null, ahead: int,         // from GitSummary
  windowOpen: bool }
```

`run.state` is derived by one function in the sidecar (and mirrored for the app's staleness rule): `interrupted` when the file is the final write and agents were open; else `paused` when any account is paused and the run has open agents; else `needs_you` when `waiting > 0` (pending approvals, questions, open holds, gates); else `running` when `runningAgents > 0`; else `idle`. `run` is `null` before any agent exists in the project. Priority in the design's own example (a paused account while approvals wait) shows the paused phrase.

- **Fixtures** (`round3-fixtures/files/`, move to `fixtures/protocol/files/`): `project_status.json` (open window, paused account), `project_status.interrupted.json` (closed with agents open), `project_status.idle.json` (never ran).
- **`.gitignore`:** `Store` already writes `.metal/.gitignore` with `state.db*` and `worktrees/` when the file does not exist; add `status.json*` there, and append the line to an existing `.gitignore` of `.metal/` that lacks it (the file is machine-specific and must not be committed).
- **Fallback without the file** (a project last opened with an older version): `last activity = mtime of .metal/state.db`, status `idle`; with neither, no right-hand text.
- **Stale file** (the sidecar died without its shutdown write): the app treats `windowOpen: true` with `updatedAt` older than 90 seconds (three missed heartbeats) as closed, with state `interrupted` when `openAgents > 0`, else `idle`. If a window of that project is open in this app (the app knows its open windows), the live state wins and the file is not read.

### 5c. Wire

None. The file is the interface. No request, no event. (Reason: the data is needed when no sidecar runs, so a protocol message could not carry it; making the app launch a sidecar per recent project to ask it would cost ten processes and their startup.)

### 5d. Fixtures

The three files of 5b.

### 5e. Edge cases

- **No git repository / detached HEAD / no remote:** `branch` is null or `ahead` 0; nothing else changes. The welcome row does not show git state in round 3 (the fields are there for a later row `main ↑2`).
- **Agent stopped mid-turn, sidecar restarted:** the final write says `interrupted` (agents are marked interrupted on close, existing behaviour); the next open overwrites the file.
- **Restart of the sidecar:** the file survives; `openedAt` is the new open.
- **Several project windows:** each project has its own file; two sidecars never write the same file (one window per project; opening the same folder again focuses the window).
- **The project folder is read-only or `.metal/` cannot be written:** no file; fallback applies.
- **Work account paused:** `pausedAccounts: ["work"]`, shown `work paused`; the account names are the ones in `AccountState.name`.
- **Folder gone:** `recent::load` already drops it; no change.
- **A file from a newer version** (`version` ≠ 1): ignored (fallback).
- **Time zone changed:** times are local ISO with their own offset; the app converts as it does for every time (`time_label`).

### 5f. What the app does with it

New `crates/metal-app/src/project_status.rs` (pure, like `recent.rs`): `ProjectStatus` (serde, camelCase, `#[serde(default)]` on every field after `version`), `read(project_path) -> Option<ProjectStatus>`, `describe(status, now_epoch, windows_open) -> StatusLine { time: Option<String>, text: String }` implementing the staleness rule, the phrases of 5a and `time_label`. `welcome.rs`: `Welcome::new` reads the statuses of the recent paths into `Vec<(path, Option<StatusLine>)>` and again when the window becomes active (a window activation observer, as `observe_window_appearance` is used now); each row's right column (`div().flex_none()`, 11 pt, `fa` colour, the status phrase in the status colour: running green, needs you amber, paused violet, interrupted pink, idle grey) is added to `list_row`, so the folder icon, name and path stay as they are; at the narrow breakpoint (< 700 pt) the status moves under the path. `view/sidebar.rs` project dropdown items may show the same line later; not in round 3. Demo mode: with `METAL_DEMO=1` and `METAL_WELCOME=1` the welcome window lists the five sample projects of the design (harbor, tidepool, metal, dotfiles, rfc-limits) with statuses built by `demo.rs` (paths need not exist; they are not canonicalised in this mode).

### 5g. Tests

Sidecar (`sidecar/test/status.test.ts`): the state derivation for every combination (priority order), atomic write (no partial file visible: write in a loop while another reader parses), throttle (ten changes in 100 ms produce one write), heartbeat with a fake timer, final write at shutdown with agents open, `.gitignore` creation and append, an unwritable folder only logs, fixtures parse.

App: `describe` for each state and for stale and missing files, `time_label` cases (today, this year, older), version mismatch, broken JSON, `welcome.rs` row text with the demo list and with an empty list, the filter still matches, fixtures parse into `ProjectStatus` and re-serialise to the same JSON.

---

## 6. Implementation batches

Three batches, each ending in something that can be used and looked at. In every batch the first step on both sides is the **move step** of section 0.1 for that batch's fixtures, then types, then the work in parallel (sidecar and app agree on the shapes only through the fixtures and section 1c to 5c; neither side needs the other to run its own tests, because the app is exercised through demo mode and the sidecar through fake sessions and scratch repositories).

| Batch | Fixture files that move to `fixtures/protocol/` |
|---|---|
| 1 | `response.snapshot.round3.json` (replaces `response.snapshot.json`), `event.usage_updated.json`, `event.lines_updated.json`, `event.git_updated.json`, `event.worktrees_updated.lines.json`, `request.usage_report.json`, `response.usage_report.json`, `request.usage_export.json`, `response.usage_export.json`, `request.usage_prices.json`, `response.usage_prices.json`, `request.lines_report.json`, `response.lines_report.json`; to `fixtures/protocol/files/`: `prices.example.toml`, `usage_export.example.csv` |
| 2 | every `request.git_*.json`, `response.git_*.json` and `response.error.*.json` |
| 3 | `request.search_query.json`, `response.search_query.json`; to `fixtures/protocol/files/`: `project_status.json`, `project_status.interrupted.json`, `project_status.idle.json` |

### Batch 1: usage, cost and lines (the numbers become real)

Usable result: tokens, the cost estimate and lines changed are live in the run panel, the strip, the Crew list, the Agent tab, the Past list, the workflow run page and the sidebar Code badge; the Usage screen is the full report with CSV export; Code → Report shows lines over time; the sidebar shows `main ↑2`. All of it survives a restart.

Sidecar work list:
1. `protocol.ts`: `UsageTotals`, `LimitShare`, `UsageLive`, `UsageReport`, `UsagePrices`, `LinesFigure`, `LinesLive`, `LinesReport`, `GitSummary`, the `Worktree` additions, the three `Snapshot` keys, events `usage.updated`, `lines.updated`, `git.updated`, requests `usage.report`, `usage.export`, `usage.prices`, `lines.report`; `main.ts` dispatch.
2. `prices.ts` and `registry/prices.toml`: three-layer loader, validation, mtime reload, lookup (exact, prefix, alias), the formula, unknown-model rules, the SDK cross-check warning.
3. `usage.ts` and `store.ts`: tables and the `runs.title` column, delta rule with the stored cursor, overlay and minute table, `partial` rows, `usageLive()` with the 1 s throttle, report queries (all five breakdowns, three buckets, both scopes), CSV, limit share, `limit_samples` and `limit_pauses` hooks in `rateLimit` and `pauseChanged` (and `window` on `PauseInfo`), the `result` event text; `usage-ledger.ts` (open, sync, scope `all`).
4. `agent.ts`: result handler and assistant-usage handler, `tool_use`/`tool_result` capture for Edit and Write; `orchestrator.ts`: wiring, snapshot keys, `runs.title`, shutdown flush.
5. `lines.ts`: `diffCounts`, numstat and untracked counting, the tracker (worktree figures with the dirty-or-HEAD-changed rule, edit figures, run total), `line_commits`, `line_edits`, `line_stats`, `final` figures before merge and remove, `lines.report`, `lines.updated` throttle; `Worktree` extras in `worktree.ts` (`files`, `added`, `removed`, `unmergedCommits`).
6. `git.ts` (minimal): re-export of `git()`, `GitQueue` replacing `WorktreeManager.serial`, summary computation, `ghInstalled` detection, the 5 s / 15 s poll, `git.updated`, `Snapshot.git`.
7. Tests of 1g and 2g; fixture tests.

App work list:
1. `metal-protocol/src/lib.rs`: the types, `Command` variants for the four requests, `Event` variants, `Snapshot` and `Worktree` additions with `#[serde(default)]`, parse and round trip tests for the batch's fixtures.
2. `view.rs`: state, event merging (`usage.updated` replaces the changed agents only), requests for reports; `view/figures.rs` with its tests.
3. `runpanel.rs` (Run tab cards, tokens per minute, tokens by agent, Agent tab figures, strip, Past aside), `sidebar.rs` (Crew tokens, Code badge, project line), `workflow_run.rs`, `graph.rs`.
4. `usage.rs` (report, controls, export through the save dialog, Prices card), `view/memory/code_report.rs`, `code.rs` (Report tab ready, Worktrees cell and the lost-commits list in the remove dialog).
5. `demo.rs`, `demo_server.rs`: usage, lines, summary, report, prices, worktree extras, the moving minute series.
6. Tests of 1g and 2g.

Verified **without a model turn**: all unit tests above (fake sessions emit hand-written `result` and `assistant` messages in the SDK's shape; scratch git repositories for lines; a temp `METAL_CONFIG_DIR` for ledger and prices); demo mode shows every screen with the new figures, light and dark, at 1360 and 1000 wide; the real sidecar started on a scratch git project with no agent shows the empty states (`0`, `≈$0.00`, `clean`, `main`); the CSV and the report from a hand-built `state.db`.

Needs **one live run** (cheapest model through `METAL_MODEL_OVERRIDE`, personal account, Master plus one Developer in a scratch git project, two or three turns; keep it short): (1) record the real `modelUsage` of a result and check the field names against the quoted types; (2) check that assistant messages repeat a `message.id` and what their `usage` holds, and tune the overlay if not; (3) compare our estimate with `total_cost_usd` and with the price rows (the 10% rule); (4) quit the app during a turn and resume the agent to see whether the first result after a resume carries the old total (record the answer in PLAN.md); (5) a real Edit and Write counted for a shared-checkout agent, and the worktree figure of the Developer after a commit. The window itself is then looked at once against the artboards.

### Batch 2: git (Code becomes a working area)

Usable result: Code → Changes (stage, unstage, hunks, commit, discard with confirmation), History (log, branches, switch, create), the header chip with fetch, pull and push, "Open pull request", the diff pane, worktree lists with lines and lost-commit lists; palette commands for them arrive in batch 3.

Sidecar work list:
1. `protocol.ts` (the shapes of 3c, 16 requests) and `main.ts` dispatch.
2. `git.ts` (full): runner with timeout and output caps, `status` (v2 parser, numstat, untracked counting, operation detection, `canWrite`), `diff` (parser, limits, `diffHash`, untracked and commit diffs), `show`, `stage`/`unstage` (file and hunk through `git apply`), `commit` (stdin message, hooks, errors), `discard` (all-paths-first check, restore/rm/unlink, hunk reverse), `log` with cursor and attribution from `line_commits`, `branches`, `switch`, `branch.create`, `fetch`, `pull` (ff only), `push`, `pr` through `gh`, `refresh`; the error table of 3b; the rule checks of 3b (in-use refusal, bad paths, `metal/` names, `operation` refusal).
3. `orchestrator.ts`: the git service wiring; `git.updated` also after every write; the in-flight Edit/Write guard for `git.switch`; extras for `Worktree` already in batch 1.
4. Tests of 3g (with a bare remote and a stub `gh`).

App work list:
1. `lib.rs`: types and the 16 `Command` variants; tests for the batch's fixtures.
2. `view/memory/code_changes.rs`, `code_history.rs`, header and branch popover in `code.rs`, the discard, switch, push and pull-request dialogs (confirmation pattern of screens.md), the error notices, the commit box, state per place.
3. Sidebar project line from `GitSummary` (already in batch 1), `ShellCmd` for the commit box only.
4. `demo.rs`, `demo_server.rs`: sample status, diffs, log, branches, mutations.
5. Tests of 3g.

Verified **without a model turn**: the whole sidecar side in scratch repositories with a local bare `origin` and a stub `gh` script; the real app against the real sidecar on a scratch project with no agent: open Code, stage a hunk, commit, discard a file, switch and create a branch, push to the bare remote, fetch and pull a commit made from a second clone, error notices for a rejected push, a diverged pull and a missing `gh`; demo mode for the layouts at 1360 and 1000 wide, dark and light.

Needs **one live run**: a Developer on its own worktree showing `canWrite: false` while it works and every write refused with the sentence, the file list changing as it edits (the `git.updated` and re-request loop), a stopped agent's worktree then committed by the user, and a Leader in the shared checkout marking a file in `GitFile.agents`. Real `git push` to GitHub and `gh pr create` are **not** run by an agent: the owner tries them once on a scratch repository (question 1).

### Batch 3: palette and welcome status

Usable result: ⌘K finds and runs everything from anywhere; the welcome window shows when each project was last open and what its run was doing.

Sidecar work list:
1. `protocol.ts` (`search.query`), `main.ts`, `search.ts` (scan with budget and cancellation, folding, snippets, notes and artifact bodies with the mtime cache), `store.ts` iterators.
2. `status.ts`: writer with atomic rename, state derivation, throttle, heartbeat, shutdown write, `.gitignore` line; wired from `orchestrator.ts` at open, on change and at shutdown.
3. Tests of 4g and 5g.

App work list:
1. `lib.rs`: `search.query` command, result types, fixture tests.
2. `view/palette.rs` (index, ranking, command registry, recents, rendering, keyboard), `shell.rs` (`ShellCmd::Palette`, `cmd-k`, Go menu item), `sidebar.rs` (search box opens it), `ui/components.rs` (rows if needed), `UiPrefs.recent`.
3. `project_status.rs`, `welcome.rs` rows, `demo.rs` sample projects.
4. Tests of 4g and 5g.

Verified **without a model turn**: all of it. The palette in demo mode over the full sample (all three states, light and dark, 1360 and 1000 wide, keyboard only); command applicability for crafted states; the welcome window on scratch folders holding the three status fixtures; the real sidecar writing `status.json` on a scratch project (open, heartbeat, close). Optional single live check: after one real Master turn, `search.query` finds a phrase of its transcript and `status.json` shows `running` then `idle`.

---

## 7. Open questions for the owner

Only decisions that are the owner's. Each has a default so work proceeds without an answer.

1. **Should push and pull request exist in the first version at all?** They send work off the machine. Default: **yes**, both included, each behind a confirmation, push never forced, pull fast-forward only, pull requests only through `gh` (with a clear error when it is missing). If the answer is no, drop `git.fetch`, `git.pull`, `git.push` and `git.pr` and the header buttons; nothing else changes (about a tenth of batch 2).
2. **Are the shipped prices right?** The developer fills `registry/prices.toml` from the published Anthropic price list for `claude-opus-5-5`, `claude-sonnet-5-5`, `claude-haiku-5-5` and `claude-fable-5-2` (the models the roles and the sidecar name); the example numbers in the fixtures are not the real ones. Default: ship the filled file, rely on the 10% cross-check against the SDK's own `costUSD` to warn when a row is stale, and treat the figures as estimates everywhere. The owner glances at the four rows once.
3. **Do the user's own changes count in the run's lines total?** Default: **no**. The run total (`+351 −50`) is the agents' work; the user's changes in the project folder are shown beside it in Code → Changes and as "You" in the report. (This settles design note 7.11.)
4. **A shared usage ledger file** `~/.config/metal/usage.db` that every project window writes to, so "All projects", the account-wide limit share and the pause history work across windows. Default: **yes**. The alternative is per-project figures only (no "All projects", no cross-window limit share).
5. **How long to keep usage rows, commit records and transcripts?** Default: **keep everything** (a usage row is about 200 bytes per turn and model; limit samples are kept 30 days; transcripts are kept as today). A "delete history older than N days" control is not part of round 3.
6. **Automatic `git fetch`** to keep "behind" current? It makes network calls and may ask for credentials in the background. Default: **no**; fetch happens when the user presses Fetch or Pull, and the chip shows when it last happened.
7. **Discarding an untracked file deletes it for good** (it is not in git, so it cannot be restored). Default: allowed behind the confirmation that lists the file and its line count; the alternative is moving it to the macOS Trash, which needs a helper call and is not in round 3.

---

## 8. Where this specification departs from the design, in one place

- Palette width 520 instead of 410 (the design draws three states side by side); "Tool servers" are their own group, not under "Code and settings"; "Pause every agent in this run" has no key (design: ⌥⌘P, which `SysKeys` and `shell.rs` give to "Pause or resume selected agent").
- Times in the welcome list and everywhere follow build.md's one format (`22:06`, `4 Dec 18:12`, `30 Nov 2025`), not `today 22:06`.
- Lines are net per branch live and churn per commit in history (stated on the report page); the run total excludes the user's changes; tags (`tag v0.13.2`) are not provided.
- Branch names are the real ones (`metal/run-7/developer-2`), not the design's `agent/dev-2-redis-store`.
- The "Merged · clean" worktree row of DWorktrees cannot occur: a clean merged worktree is removed automatically by the existing cleanup.
- Limit share per agent is an estimate in proportion to token cost (the SDK gives no per-agent limit use).
- The sidebar's `+351 −50` and `main ↑2` need no run panel; `3 branches` of the design sample becomes the real count of worktrees with changes.
