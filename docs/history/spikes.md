# Metal: spike findings

Moved from `PLAN.md` on 2026-12-17 to keep it short.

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

