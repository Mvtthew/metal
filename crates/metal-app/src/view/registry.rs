//! The Registry screen: MCP servers, how each account is connected, and what the user can do
//! about it. The pure parts come first and are unit tested.

use super::*;
use super::registry_edit::{builtin_note, overrides_text, remove_prompt, remove_scope};
use proto::{Hold, HoldStatus, McpAuth, McpConnState, McpConnection, McpConnectResult, McpKind, McpServer, McpSource, McpUse};

/// How many tool names the detail pane lists before it says "N more".
const MAX_TOOLS: usize = 8;

// ---- pure logic ---------------------------------------------------------------

pub fn state_label(state: McpConnState) -> &'static str {
    match state {
        McpConnState::Unknown => "Not checked",
        McpConnState::Checking => "Checking\u{2026}",
        McpConnState::Connected => "Connected",
        McpConnState::NeedsLogin => "Needs login",
        McpConnState::Connecting => "Waiting for sign-in\u{2026}",
        McpConnState::NotSetUp => "Not set up",
        McpConnState::Failing => "Failing",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Warning,
    Muted,
}

pub fn state_tone(state: McpConnState) -> Tone {
    match state {
        McpConnState::Connected | McpConnState::Connecting => Tone::Normal,
        McpConnState::NeedsLogin | McpConnState::Failing => Tone::Warning,
        McpConnState::Unknown | McpConnState::Checking | McpConnState::NotSetUp => Tone::Muted,
    }
}

pub fn auth_label(auth: McpAuth) -> &'static str {
    match auth {
        McpAuth::None => "None",
        McpAuth::Browser => "Browser",
        McpAuth::Token => "Token",
        McpAuth::Secret => "Secret",
    }
}

pub fn kind_label(kind: McpKind) -> &'static str {
    match kind {
        McpKind::Http => "HTTP",
        McpKind::Sse => "SSE",
        McpKind::Stdio => "Local command",
    }
}

pub fn source_label(source: McpSource) -> &'static str {
    match source {
        McpSource::Builtin => "Built-in",
        McpSource::Global => "Global",
        McpSource::Project => "Project",
    }
}

/// The sign-in in one sentence.
pub fn auth_sentence(server: &McpServer) -> String {
    let keys = server.secret_keys.join(", ");
    match server.auth {
        McpAuth::None => "No sign-in needed.".into(),
        McpAuth::Browser => "Browser sign-in, once per account.".into(),
        McpAuth::Token => match server.secret_keys.as_slice() {
            [key] => format!("A token you paste once. Stored in the Keychain and sent as the {key} header."),
            _ => "A token you paste once. Stored in the Keychain and sent as a header.".into(),
        },
        McpAuth::Secret => match server.secret_keys.as_slice() {
            [] => "A local command. Its secrets come from the Keychain as environment values.".into(),
            [key] => format!("A local command. {key} comes from the Keychain as an environment value."),
            _ => format!("A local command. {keys} come from the Keychain as environment values."),
        },
    }
}

/// The role titles that use a server, or "No role yet".
pub fn used_by_text(used_by: &[McpUse]) -> String {
    if used_by.is_empty() {
        return "No role yet".into();
    }
    used_by.iter().map(|u| u.title.as_str()).collect::<Vec<_>>().join(", ")
}

/// "31 tools" once the server has been connected to; nothing before that.
pub fn tool_count_text(server: &McpServer) -> Option<String> {
    match server.tools.len() {
        0 => None,
        1 => Some("1 tool".into()),
        n => Some(format!("{n} tools")),
    }
}

/// The first `max` tool names and how many were left out.
pub fn clip_tools(tools: &[String], max: usize) -> (&[String], usize) {
    let shown = tools.len().min(max);
    (&tools[..shown], tools.len() - shown)
}

pub fn policy_text(optional: bool) -> &'static str {
    if optional {
        "Optional: the agent starts without it and is told so."
    } else {
        "Required: the spawn is held and you get an inbox item."
    }
}

/// "Checked 14:10" with the clock part of the time as the sidecar sent it.
pub fn checked_text(connection: &McpConnection) -> Option<String> {
    let time = connection.checked_at.as_deref()?;
    let clock = resume_time::clock(time);
    (!clock.is_empty()).then(|| format!("Checked {clock}"))
}

/// What the user can do for one account of one server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Start the browser sign-in.
    Connect,
    /// Paste the value of this Keychain entry.
    SetSecret(String),
    /// Remove the sign-in or the stored secrets.
    SignOut,
}

pub fn account_actions(server: &McpServer, connection: &McpConnection) -> Vec<Action> {
    let mut out = Vec::new();
    if server.auth == McpAuth::Browser && connection.state == McpConnState::NeedsLogin {
        out.push(Action::Connect);
    }
    // A masked field for every secret the account lacks, whatever the state; only while a check or a sign-in runs the list is not final.
    let settled = !matches!(connection.state, McpConnState::Checking | McpConnState::Connecting);
    if settled && matches!(server.auth, McpAuth::Token | McpAuth::Secret) {
        out.extend(connection.missing_secrets.iter().cloned().map(Action::SetSecret));
    }
    // Something is stored when the browser sign-in works, or when a secret is not among the missing ones.
    let stored = match server.auth {
        McpAuth::None => false,
        McpAuth::Browser => connection.state == McpConnState::Connected,
        McpAuth::Token | McpAuth::Secret => {
            connection.state == McpConnState::Connected || server.secret_keys.iter().any(|k| !connection.missing_secrets.contains(k))
        }
    };
    if stored {
        out.push(Action::SignOut);
    }
    out
}

/// The account columns of the table: every account that appears in a server, in first-seen order.
pub fn account_columns(servers: &[McpServer]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for connection in servers.iter().flat_map(|s| &s.connections) {
        if !out.contains(&connection.account) {
            out.push(connection.account.clone());
        }
    }
    out
}

pub fn connection_for<'a>(server: &'a McpServer, account: &str) -> Option<&'a McpConnection> {
    server.connections.iter().find(|c| c.account == account)
}

/// The server shown in the detail pane: the chosen one, or the first when none is chosen or the
/// chosen one is gone.
pub fn selected_server<'a>(servers: &'a [McpServer], chosen: Option<&str>) -> Option<&'a McpServer> {
    chosen.and_then(|name| servers.iter().find(|s| s.name == name)).or_else(|| servers.first())
}

/// True when the hold's server is not signed in for the hold's account, so "Connect" makes sense.
pub fn hold_can_connect(hold: &Hold, servers: &[McpServer]) -> bool {
    servers
        .iter()
        .find(|s| s.name == hold.server)
        .and_then(|s| connection_for(s, &hold.account))
        .is_some_and(|c| c.state == McpConnState::NeedsLogin)
}

/// True while the agent still waits; a resolved hold stays in the list as history.
pub fn hold_is_open(hold: &Hold) -> bool {
    hold.status == HoldStatus::Open
}

/// The history line of a resolved hold, with the local clock time it ended at.
pub fn resolved_hold_line(hold: &Hold) -> String {
    let text = match hold.status {
        HoldStatus::Connected => format!("Connected: {} for {}", hold.server, hold.agent_name),
        HoldStatus::Skipped => format!("Started without {}: {}", hold.server, hold.agent_name),
        HoldStatus::Cancelled => format!("Cancelled: {} was stopped while waiting for {}", hold.agent_name, hold.server),
        HoldStatus::Open => return hold.reason.clone(),
    };
    match hold.resolved_at.as_deref().map(resume_time::clock).filter(|c| !c.is_empty()) {
        Some(clock) => format!("{text} \u{b7} {clock}"),
        None => text,
    }
}

/// Width in pixels a table column needs for its longest text, at about 7.5 px a character.
/// Pixels per character of table text; 7.5 cut "Connected" to "Connec..." in the window.
const CHAR_WIDTH: f32 = 8.5;
/// Added to every column: "Connected" fits on one line at 100 px and not at 78.
const CELL_SLACK: f32 = 24.;

pub fn column_width<'a>(texts: impl IntoIterator<Item = &'a str>) -> f32 {
    let longest = texts.into_iter().map(|t| t.chars().count()).max().unwrap_or(0);
    (longest as f32 * CHAR_WIDTH).ceil() + CELL_SLACK
}

/// The widest "Used by" column gets before long role lists are cut.
const MAX_USED_BY_WIDTH: f32 = 150.;
/// The widest an account's state column gets in the stacked table; a longer state wraps to a second line.
const MAX_STATE_WIDTH_STACKED: f32 = 124.;

/// Width of an account's state column: as wide as the longest state word or account name; in the stacked
/// table the word gets room for its letters first, up to [`MAX_STATE_WIDTH_STACKED`].
pub fn state_column_width<'a>(texts: impl IntoIterator<Item = &'a str>, stacked: bool) -> f32 {
    let width = column_width(texts);
    if stacked { width.min(MAX_STATE_WIDTH_STACKED) } else { width }
}

/// Width of the "Used by" column.
pub fn used_by_width<'a>(texts: impl IntoIterator<Item = &'a str>) -> f32 {
    column_width(texts).min(MAX_USED_BY_WIDTH)
}

/// Everything that waits for the user: pending approvals, pending questions and open holds.
pub fn waiting_count(approvals: usize, questions: usize, holds: usize) -> usize {
    approvals + questions + holds
}

/// The sign-in address, if it is one the app may hand to the browser (http or https only).
pub fn safe_auth_url(url: &str) -> Option<&str> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    ((lower.starts_with("https://") || lower.starts_with("http://")) && !url.contains(char::is_whitespace)).then_some(url)
}

// ---- state and requests ---------------------------------------------------------

/// A request to the sidecar whose answer the Registry waits for.
#[derive(Clone, Debug)]
pub struct McpCall {
    pub server: String,
    /// `None` for requests about the whole server.
    pub account: Option<String>,
    /// True for `mcp.connect`: the result holds an address to open.
    pub connect: bool,
}

impl AppView {
    fn mcp_call(&mut self, command: Command, server: &str, account: Option<&str>, connect: bool, cx: &mut Context<Self>) {
        let key = (server.to_string(), account.map(str::to_string));
        self.mcp_errors.remove(&key);
        if let Some(id) = self.request(command) {
            self.mcp_pending.insert(id, McpCall { server: key.0, account: key.1, connect });
        }
        cx.notify();
    }

    pub(super) fn connect_mcp(&mut self, server: &str, account: &str, cx: &mut Context<Self>) {
        let command = Command::McpConnect { server: server.into(), account: account.into() };
        self.mcp_call(command, server, Some(account), true, cx);
    }

    fn sign_out_mcp(&mut self, server: &str, account: &str, cx: &mut Context<Self>) {
        let command = Command::McpSignout { server: server.into(), account: account.into() };
        self.mcp_call(command, server, Some(account), false, cx);
    }

    fn check_mcp(&mut self, server: Option<&str>, cx: &mut Context<Self>) {
        let command = Command::McpCheck { server: server.map(str::to_string), account: None };
        self.mcp_call(command, server.unwrap_or(""), None, false, cx);
    }

    fn reconnect_mcp(&mut self, server: &str, cx: &mut Context<Self>) {
        self.mcp_call(Command::McpReconnect { server: server.into() }, server, None, false, cx);
    }

    /// Sends what is typed in a secret box, then empties the box. The value is never logged.
    fn save_secret(&mut self, server: &str, account: &str, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.secret_inputs.get(&(server.to_string(), account.to_string(), key.to_string())).cloned() else { return };
        let value = input.read(cx).value().trim().to_string();
        if value.is_empty() {
            return;
        }
        let command = Command::McpSecretSet {
            server: server.into(),
            account: account.into(),
            key: key.into(),
            value: Some(proto::Secret::new(value)),
        };
        self.mcp_call(command, server, Some(account), false, cx);
        input.update(cx, |input, cx| input.set_value("", window, cx));
    }

    /// Handles the answer to a request made by [`Self::mcp_call`].
    pub(super) fn finish_mcp_call(&mut self, call: McpCall, response: proto::Response, cx: &mut Context<Self>) {
        let key = (call.server.clone(), call.account.clone());
        if !response.ok {
            let error = response.error.unwrap_or_else(|| "The request failed.".into());
            if call.server.is_empty() {
                // "Check all" has no server to show the error under.
                self.notice = Some(error);
            } else {
                self.mcp_errors.insert(key, error);
            }
            return;
        }
        if call.connect {
            match serde_json::from_value::<McpConnectResult>(response.result) {
                Ok(result) => match safe_auth_url(&result.auth_url) {
                    Some(url) => cx.open_url(url),
                    None => {
                        self.mcp_errors.insert(key, "The sign-in address is not a web address, so it was not opened.".into());
                    }
                },
                Err(_) => {
                    self.mcp_errors.insert(key, "The sidecar answered without a sign-in address.".into());
                }
            }
        }
    }

    /// Creates a masked box for every secret an account still lacks and drops the others. Needs a
    /// window, so it runs at the start of `render`.
    pub(super) fn sync_secret_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut needed: Vec<(String, String, String)> = Vec::new();
        for server in &self.mcp {
            for connection in &server.connections {
                for action in account_actions(server, connection) {
                    if let Action::SetSecret(key) = action {
                        needed.push((server.name.clone(), connection.account.clone(), key));
                    }
                }
            }
        }
        self.secret_inputs.retain(|key, _| needed.contains(key));
        self.secret_subs.retain(|key, _| needed.contains(key));
        for key in needed {
            if self.secret_inputs.contains_key(&key) {
                continue;
            }
            let input = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(key.2.clone()));
            let target = key.clone();
            let sub = cx.subscribe_in(&input, window, move |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.save_secret(&target.0, &target.1, &target.2, window, cx);
                }
            });
            self.secret_inputs.insert(key.clone(), input);
            self.secret_subs.insert(key, sub);
        }
    }

    // ---- rendering ----------------------------------------------------------------

    fn tone_color(tone: Tone, cx: &App) -> Hsla {
        let theme = cx.theme();
        match tone {
            Tone::Normal => theme.foreground,
            Tone::Warning => theme.warning,
            Tone::Muted => theme.muted_foreground,
        }
    }

    fn render_server_table(&self, servers: &[McpServer], selected: Option<&str>, stacked: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, active, hover) = (theme.border, theme.muted_foreground, theme.list_active, theme.list_hover);
        let columns = account_columns(servers);
        // The Server column takes the free width; the others are as wide as their longest text.
        let auth_width = column_width(servers.iter().map(|s| auth_label(s.auth)).chain(["Sign-in"]));
        let account_widths: Vec<f32> = columns
            .iter()
            .map(|account| {
                let labels = servers.iter().filter_map(|s| connection_for(s, account)).map(|c| state_label(c.state));
                state_column_width(labels.chain([account.as_str()]), stacked)
            })
            .collect();
        let used_text: Vec<String> = servers.iter().map(|s| used_by_text(&s.used_by)).collect();
        let used_width = used_by_width(used_text.iter().map(String::as_str).chain(["Used by"]));
        let head = |label: String| div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(label);
        let header = h_flex()
            .gap_2()
            .px_2()
            .py_1p5()
            .child(head("Server".into()).flex_1().min_w_0())
            .child(head("Sign-in".into()).w(px(auth_width)).flex_none())
            .children(columns.iter().zip(&account_widths).map(|(c, w)| head(c.clone()).w(px(*w)).flex_none().truncate()))
            // Stacked, the table is narrow and the detail below names the roles, so the column is left out.
            .when(!stacked, |h| h.child(head("Used by".into()).w(px(used_width)).flex_none()));
        let rows: Vec<AnyElement> = servers
            .iter()
            .enumerate()
            .map(|(ix, server)| {
                let name = server.name.clone();
                let is_selected = selected == Some(server.name.as_str());
                h_flex()
                    .id(("mcp-row", ix))
                    .gap_2()
                    .px_2()
                    .py_1p5()
                    .rounded_md()
                    .items_start()
                    .cursor_pointer()
                    .when(is_selected, |d| d.bg(active))
                    .hover(move |s| s.bg(hover))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().font_weight(FontWeight::MEDIUM).child(server.name.clone()))
                            .when_some(tool_count_text(server), |col, count| col.child(div().truncate().text_xs().text_color(muted).child(count))),
                    )
                    .child(div().w(px(auth_width)).flex_none().child(auth_label(server.auth)))
                    .children(columns.iter().zip(&account_widths).map(|(account, width)| {
                        // Stacked, a state word that does not fit wraps; it is never cut.
                        let cell = div().w(px(*width)).flex_none().when(!stacked, |d| d.truncate());
                        match connection_for(server, account) {
                            Some(c) => cell.text_color(Self::tone_color(state_tone(c.state), cx)).child(state_label(c.state)),
                            None => cell.text_color(muted).child("\u{2014}"),
                        }
                    }))
                    .when(!stacked, |row| row.child(div().w(px(used_width)).flex_none().truncate().text_color(muted).child(used_text[ix].clone())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.mcp_selected = Some(name.clone());
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        v_flex().p_1().rounded_lg().border_1().border_color(border).child(header).children(rows).into_any_element()
    }

    fn render_empty_registry(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted) = (theme.border, theme.muted_foreground);
        v_flex()
            .p_4()
            .gap_2()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .child(div().font_weight(FontWeight::MEDIUM).child("No MCP servers yet"))
            .child(div().text_sm().text_color(muted).child("Add a server here, or import the ones you already use in a Claude profile."))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("mcp-empty-add")
                            .small()
                            .primary()
                            .label("Add server")
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_add_form(window, cx))),
                    )
                    .child(Button::new("mcp-empty-import").small().label("Import from a profile").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_import(cx))))
                    .child(Button::new("mcp-reread").small().label("Read the files again").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.check_mcp(None, cx)))),
            )
            .into_any_element()
    }

    /// What the user can do for one account, below its state line.
    fn render_account_actions(&self, server: &McpServer, connection: &McpConnection, cx: &mut Context<Self>) -> Vec<AnyElement> {
        account_actions(server, connection)
            .into_iter()
            .map(|action| match action {
                Action::Connect => {
                    let (name, account) = (server.name.clone(), connection.account.clone());
                    h_flex()
                        .child(
                            Button::new(SharedString::from(format!("mcp-connect-{}-{}", server.name, connection.account)))
                                .primary()
                                .small()
                                .label("Connect")
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.connect_mcp(&name, &account, cx))),
                        )
                        .into_any_element()
                }
                Action::SetSecret(key) => {
                    let target = (server.name.clone(), connection.account.clone(), key.clone());
                    let input = self.secret_inputs.get(&target).cloned();
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().flex_none().text_xs().text_color(cx.theme().muted_foreground).child(key.clone()))
                        .when_some(input, |row, input| row.child(div().flex_1().min_w_0().child(Input::new(&input).mask_toggle())))
                        .child(
                            Button::new(SharedString::from(format!("mcp-save-{}-{}-{}", target.0, target.1, target.2)))
                                .small()
                                .label("Save")
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.save_secret(&target.0, &target.1, &target.2, window, cx)
                                })),
                        )
                        .into_any_element()
                }
                Action::SignOut => {
                    let (name, account) = (server.name.clone(), connection.account.clone());
                    h_flex()
                        .child(
                            Button::new(SharedString::from(format!("mcp-signout-{}-{}", server.name, connection.account)))
                                .small()
                                .label("Sign out")
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.sign_out_mcp(&name, &account, cx))),
                        )
                        .into_any_element()
                }
            })
            .collect()
    }

    fn render_server_detail(&self, server: &McpServer, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, danger) = (theme.border, theme.muted_foreground, theme.danger);
        let mono = theme.mono_font_family.clone();
        let heading = |text: &'static str| div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(text);

        let connections: Vec<AnyElement> = server
            .connections
            .iter()
            .map(|c| {
                let error = self.mcp_errors.get(&(server.name.clone(), Some(c.account.clone()))).cloned();
                v_flex()
                    .gap_1()
                    // Line 1: account, state and time of the last check; wraps instead of clipping.
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_x_2()
                            .items_baseline()
                            .child(div().font_weight(FontWeight::MEDIUM).child(c.account.clone()))
                            .child(div().text_color(Self::tone_color(state_tone(c.state), cx)).child(state_label(c.state)))
                            .when_some(checked_text(c), |row, text| row.child(div().text_xs().text_color(muted).child(text))),
                    )
                    // Line 2: the detail text, then any error of the last action.
                    .when_some(c.detail.clone(), |col, detail| col.child(div().text_xs().text_color(muted).child(detail)))
                    .when_some(error, |col, error| col.child(div().text_xs().text_color(danger).child(error)))
                    // Line 3: the actions.
                    .child(v_flex().gap_1().children(self.render_account_actions(server, c, cx)))
                    .into_any_element()
            })
            .collect();

        let policy: Vec<AnyElement> = server
            .used_by
            .iter()
            .map(|u| {
                v_flex()
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(u.title.clone()))
                    .child(div().text_sm().child(policy_text(u.optional)))
                    .into_any_element()
            })
            .collect();

        let (shown, more) = clip_tools(&server.tools, MAX_TOOLS);
        let tag = |text: String| Tag::secondary().small().child(div().font_family(mono.clone()).text_xs().child(text));
        let tools: Vec<AnyElement> = shown
            .iter()
            .map(|t| tag(t.clone()).into_any_element())
            .chain((more > 0).then(|| div().text_xs().text_color(muted).child(format!("{more} more")).into_any_element()))
            .collect();

        let (check_name, reconnect_name, edit_name) = (server.name.clone(), server.name.clone(), server.name.clone());
        let warning = cx.theme().warning;
        let remove = remove_scope(server.source).map(|scope| {
            let name = server.name.clone();
            if self.confirm_remove_for(&server.name) {
                let yes_name = name.clone();
                v_flex()
                    .gap_1()
                    .child(div().text_sm().text_color(warning).child(remove_prompt(&name, scope)))
                    .child(
                        h_flex()
                            .gap_1()
                            .child(Button::new("mcp-remove-yes").xsmall().danger().label("Remove").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_server(yes_name.clone(), scope, cx))))
                            .child(Button::new("mcp-remove-no").xsmall().label("Cancel").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_remove_server(cx)))),
                    )
                    .into_any_element()
            } else {
                Button::new("mcp-remove")
                    .small()
                    .label("Remove")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_remove_server(name.clone(), cx)))
                    .into_any_element()
            }
        });
        let server_error = self.mcp_errors.get(&(server.name.clone(), None)).cloned();
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(server.name.clone()))
                    .child(Tag::secondary().small().child(kind_label(server.kind)))
                    .child(Tag::secondary().small().child(source_label(server.source)))
                    .child(div().flex_1())
                    .child(
                        Button::new("mcp-edit")
                            .xsmall()
                            .label("Edit")
                            .disabled(self.reading_server(&server.name))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_edit(edit_name.clone(), cx))),
                    ),
            )
            .when(server.source == McpSource::Builtin, |col| col.child(div().text_xs().text_color(muted).child(builtin_note())))
            .when_some(overrides_text(&server.layers), |col, text| col.child(div().text_xs().text_color(muted).child(text)))
            .child(
                v_flex()
                    .child(heading("Address"))
                    .child(div().text_sm().font_family(mono.clone()).child(server.address.clone()))
                    .when(!server.path.is_empty(), |col| col.child(div().text_xs().text_color(muted).font_family(mono.clone()).child(server.path.clone()))),
            )
            .child(v_flex().child(heading("Sign-in")).child(div().child(auth_sentence(server))))
            .child(
                v_flex()
                    .p_3()
                    .gap_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .child(heading("Connection per account"))
                    .children(connections)
                    .when(server.connections.is_empty(), |c| c.child(div().text_sm().text_color(muted).child("No accounts yet."))),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(heading("If it is not connected when a role needs it"))
                    .children(policy)
                    .when(server.used_by.is_empty(), |c| c.child(div().text_sm().text_color(muted).child("No role uses it yet."))),
            )
            .child(
                v_flex().gap_1().child(heading("Tools it adds")).child(if tools.is_empty() {
                    div().text_sm().text_color(muted).child("None until it connects").into_any_element()
                } else {
                    h_flex().flex_wrap().gap_1().children(tools).into_any_element()
                }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("mcp-test")
                            .small()
                            .label("Test connection")
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.check_mcp(Some(&check_name), cx))),
                    )
                    .child(
                        Button::new("mcp-reconnect")
                            .small()
                            .label("Reconnect running agents")
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.reconnect_mcp(&reconnect_name, cx))),
                    )
                    .when_some(remove, |row, remove| row.child(remove)),
            )
            .when_some(server_error, |col, error| col.child(div().text_xs().text_color(danger).child(error)))
            .child(div().text_xs().text_color(muted).child("Tokens and secrets stay in the macOS Keychain. Role files only hold the server's name."))
            .into_any_element()
    }

    pub(super) fn render_registry(&self, window_width: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted) = (theme.border, theme.muted_foreground);
        let selected = selected_server(&self.mcp, self.mcp_selected.as_deref());
        // The form or the import panel takes the main part, and the detail pane steps aside.
        let panel = self.render_registry_form(cx).or_else(|| self.render_registry_import(cx));
        let panel_open = panel.is_some();
        let main = match panel {
            Some(panel) => v_flex().child(panel),
            None => v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .gap_2()
                        .items_baseline()
                        .flex_wrap()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child("MCP servers"))
                        .child(div().text_xs().text_color(muted).child("Checked per account, before any agent starts"))
                        .child(div().flex_1())
                        .when(!self.mcp.is_empty(), |row| {
                            row.child(
                                Button::new("mcp-check-all")
                                    .xsmall()
                                    .label("Check all")
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.check_mcp(None, cx))),
                            )
                        })
                        .child(Button::new("mcp-import").xsmall().label("Import from a profile").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_import(cx))))
                        .child(
                            Button::new("mcp-add")
                                .xsmall()
                                .label("Add server")
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_add_form(window, cx))),
                        ),
                )
                .child(if self.mcp.is_empty() {
                    self.render_empty_registry(cx)
                } else {
                    self.render_server_table(&self.mcp, selected.map(|s| s.name.as_str()), table_is_narrow(window_width), cx)
                }),
        };
        if registry_is_stacked(window_width) {
            // The table takes the full width and the detail goes below it; the screen scrolls as one.
            return div()
                .id("registry-stacked")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scroll()
                .child(
                    v_flex()
                        .w_full()
                        .child(div().w_full().min_w_0().p_4().child(main))
                        .when_some(selected.filter(|_| !panel_open), |col, server| {
                            col.child(div().w_full().min_w_0().p_4().border_t_1().border_color(border).child(self.render_server_detail(server, cx)))
                        }),
                )
                .into_any_element();
        }
        h_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_start()
            .child(div().id("registry-main").flex_1().min_w_0().h_full().overflow_y_scroll().p_4().child(main))
            .when_some(selected.filter(|_| !panel_open), |row, server| {
                row.child(
                    div()
                        .id("registry-detail")
                        .w(px(DETAIL_WIDTH))
                        .flex_none()
                        .h_full()
                        .overflow_y_scroll()
                        .p_4()
                        .border_l_1()
                        .border_color(border)
                        .child(self.render_server_detail(server, cx)),
                )
            })
            .into_any_element()
    }
}

/// Width of the detail pane beside the table.
const DETAIL_WIDTH: f32 = 320.;
/// The server table is not worth less than this; narrower, the detail goes below it.
const MIN_TABLE_WIDTH: f32 = 560.;

/// Whether the detail pane stacks below the table, in a window of this width: what is left of the
/// window beside Master's chat, the source list and the detail pane would be less than the table needs.
/// Whether the table, already on its own row, is still too narrow for the "Used by" column.
pub fn table_is_narrow(window_width: f32) -> bool {
    window_width - memory::SIDE_PANES < MIN_TABLE_WIDTH
}

pub fn registry_is_stacked(window_width: f32) -> bool {
    window_width - memory::SIDE_PANES - DETAIL_WIDTH < MIN_TABLE_WIDTH
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::{
        Action, Tone, registry_is_stacked, table_is_narrow, account_actions, account_columns, auth_label, auth_sentence, checked_text, clip_tools, hold_can_connect, kind_label,
        source_label,
        column_width, state_column_width, used_by_width, hold_is_open, policy_text, resolved_hold_line, safe_auth_url, selected_server, state_label, state_tone, tool_count_text, used_by_text, waiting_count,
    };
    use metal_protocol::{Hold, HoldStatus, McpAuth, McpConnState, McpConnection, McpKind, McpServer, McpSource, McpUse};

    fn connection(account: &str, state: McpConnState) -> McpConnection {
        McpConnection { account: account.into(), state, detail: None, checked_at: None, missing_secrets: vec![] }
    }

    fn server(name: &str, auth: McpAuth, keys: &[&str], connections: Vec<McpConnection>) -> McpServer {
        McpServer {
            name: name.into(),
            source: McpSource::Global,
            kind: McpKind::Http,
            address: "https://example.dev/mcp".into(),
            auth,
            secret_keys: keys.iter().map(|k| k.to_string()).collect(),
            tools: vec![],
            used_by: vec![],
            connections,
            layers: vec![McpSource::Global],
            path: "/home/me/.config/metal/registry/mcp.toml".into(),
        }
    }

    #[test]
    fn the_detail_stacks_when_the_table_would_get_less_than_560() {
        // window - sidebar and Master (520) - detail (320) < 560 below 1400.
        assert!(registry_is_stacked(1000.));
        // The default 1360 px window stacks too: beside the detail the table would get 520 px, and the
        // server name was cut to "chr..." there once the state columns were wide enough for their words.
        assert!(registry_is_stacked(1360.));
        assert!(!registry_is_stacked(1400.));
        assert!(table_is_narrow(1000.));
        assert!(!table_is_narrow(1360.));
    }

    #[test]
    fn states_have_the_wording_of_the_design() {
        use McpConnState::*;
        let labels = [Unknown, Checking, Connected, NeedsLogin, Connecting, NotSetUp, Failing].map(state_label);
        assert_eq!(
            labels,
            ["Not checked", "Checking\u{2026}", "Connected", "Needs login", "Waiting for sign-in\u{2026}", "Not set up", "Failing"]
        );
        assert_eq!(state_tone(NeedsLogin), Tone::Warning);
        assert_eq!(state_tone(Failing), Tone::Warning);
        assert_eq!(state_tone(NotSetUp), Tone::Muted);
        assert_eq!(state_tone(Unknown), Tone::Muted);
        assert_eq!(state_tone(Connected), Tone::Normal);
        assert_eq!([McpAuth::None, McpAuth::Browser, McpAuth::Token, McpAuth::Secret].map(auth_label), ["None", "Browser", "Token", "Secret"]);
        assert_eq!([McpKind::Http, McpKind::Sse, McpKind::Stdio].map(kind_label), ["HTTP", "SSE", "Local command"]);
        assert_eq!([McpSource::Builtin, McpSource::Global, McpSource::Project].map(source_label), ["Built-in", "Global", "Project"]);
    }

    #[test]
    fn sign_in_sentences() {
        let mut s = server("a", McpAuth::Browser, &[], vec![]);
        assert_eq!(auth_sentence(&s), "Browser sign-in, once per account.");
        s.auth = McpAuth::Token;
        s.secret_keys = vec!["Authorization".into()];
        assert_eq!(auth_sentence(&s), "A token you paste once. Stored in the Keychain and sent as the Authorization header.");
        s.auth = McpAuth::Secret;
        s.secret_keys = vec!["DATABASE_URL".into()];
        assert_eq!(auth_sentence(&s), "A local command. DATABASE_URL comes from the Keychain as an environment value.");
        s.secret_keys = vec!["A".into(), "B".into()];
        assert_eq!(auth_sentence(&s), "A local command. A, B come from the Keychain as environment values.");
        s.auth = McpAuth::None;
        assert_eq!(auth_sentence(&s), "No sign-in needed.");
    }

    #[test]
    fn roles_tools_and_policy() {
        let uses = vec![
            McpUse { role: "developer".into(), title: "Developer".into(), optional: false },
            McpUse { role: "reviewer".into(), title: "Reviewer".into(), optional: true },
        ];
        assert_eq!(used_by_text(&uses), "Developer, Reviewer");
        assert_eq!(used_by_text(&[]), "No role yet");
        assert_eq!(policy_text(false), "Required: the spawn is held and you get an inbox item.");
        assert_eq!(policy_text(true), "Optional: the agent starts without it and is told so.");

        let mut s = server("a", McpAuth::None, &[], vec![]);
        assert_eq!(tool_count_text(&s), None);
        s.tools = vec!["one".into()];
        assert_eq!(tool_count_text(&s).as_deref(), Some("1 tool"));
        s.tools = (0..31).map(|i| format!("t{i}")).collect();
        assert_eq!(tool_count_text(&s).as_deref(), Some("31 tools"));
    }

    #[test]
    fn tool_lists_are_clipped() {
        let tools: Vec<String> = (0..12).map(|i| format!("t{i}")).collect();
        let (shown, more) = clip_tools(&tools, 8);
        assert_eq!((shown.len(), more), (8, 4));
        let (shown, more) = clip_tools(&tools[..8], 8);
        assert_eq!((shown.len(), more), (8, 0));
        let (shown, more) = clip_tools(&tools[..3], 8);
        assert_eq!((shown.len(), more), (3, 0));
        assert_eq!(clip_tools(&[], 8), (&[][..], 0));
    }

    #[test]
    fn check_time_is_the_clock_part() {
        let mut c = connection("work", McpConnState::Connected);
        assert_eq!(checked_text(&c), None);
        c.checked_at = Some("2026-12-07T14:10:00.000+01:00".into());
        assert_eq!(checked_text(&c).as_deref(), Some("Checked 14:10"));
        c.checked_at = Some("".into());
        assert_eq!(checked_text(&c), None);
    }

    #[test]
    fn browser_servers_offer_connect_only_when_login_is_missing() {
        let s = server("github", McpAuth::Browser, &[], vec![]);
        assert_eq!(account_actions(&s, &connection("work", McpConnState::NeedsLogin)), [Action::Connect]);
        assert_eq!(account_actions(&s, &connection("work", McpConnState::Connected)), [Action::SignOut]);
        for state in [McpConnState::Unknown, McpConnState::Checking, McpConnState::Connecting, McpConnState::Failing] {
            assert_eq!(account_actions(&s, &connection("work", state)), [], "{state:?}");
        }
    }

    #[test]
    fn secret_servers_ask_for_each_missing_value() {
        let s = server("db", McpAuth::Secret, &["URL", "KEY"], vec![]);
        let mut c = connection("work", McpConnState::NotSetUp);
        c.missing_secrets = vec!["URL".into(), "KEY".into()];
        assert_eq!(account_actions(&s, &c), [Action::SetSecret("URL".into()), Action::SetSecret("KEY".into())]);
        // One value is stored: it can be removed, the other one is still asked for.
        c.missing_secrets = vec!["KEY".into()];
        assert_eq!(account_actions(&s, &c), [Action::SetSecret("KEY".into()), Action::SignOut]);
        // All stored and working.
        c.missing_secrets = vec![];
        c.state = McpConnState::Connected;
        assert_eq!(account_actions(&s, &c), [Action::SignOut]);
        // Stored but failing: still removable.
        c.state = McpConnState::Failing;
        assert_eq!(account_actions(&s, &c), [Action::SignOut]);
    }

    #[test]
    fn a_missing_secret_gets_a_field_in_every_state_but_checking_and_connecting() {
        let s = server("local", McpAuth::Secret, &["EXAMPLE_TOKEN"], vec![]);
        for auth in [McpAuth::Secret, McpAuth::Token] {
            let s = McpServer { auth, ..s.clone() };
            for state in [McpConnState::Unknown, McpConnState::Connected, McpConnState::NeedsLogin, McpConnState::NotSetUp, McpConnState::Failing] {
                let mut c = connection("work", state);
                c.missing_secrets = vec!["EXAMPLE_TOKEN".into()];
                assert!(account_actions(&s, &c).contains(&Action::SetSecret("EXAMPLE_TOKEN".into())), "{auth:?} {state:?}");
            }
            for state in [McpConnState::Checking, McpConnState::Connecting] {
                let mut c = connection("work", state);
                c.missing_secrets = vec!["EXAMPLE_TOKEN".into()];
                assert!(!account_actions(&s, &c).iter().any(|a| matches!(a, Action::SetSecret(_))), "{state:?}");
            }
        }
    }

    #[test]
    fn servers_without_sign_in_offer_nothing() {
        let s = server("local", McpAuth::None, &[], vec![]);
        assert_eq!(account_actions(&s, &connection("work", McpConnState::Connected)), []);
    }

    #[test]
    fn columns_follow_the_accounts_in_first_seen_order() {
        let a = server("a", McpAuth::None, &[], vec![connection("personal", McpConnState::Unknown), connection("work", McpConnState::Unknown)]);
        let b = server("b", McpAuth::None, &[], vec![connection("work", McpConnState::Unknown), connection("extra", McpConnState::Unknown)]);
        assert_eq!(account_columns(&[a, b]), ["personal", "work", "extra"]);
        assert!(account_columns(&[]).is_empty());
    }

    #[test]
    fn the_first_server_is_selected_by_default() {
        let a = server("a", McpAuth::None, &[], vec![]);
        let b = server("b", McpAuth::None, &[], vec![]);
        let all = [a, b];
        assert_eq!(selected_server(&all, None).map(|s| s.name.as_str()), Some("a"));
        assert_eq!(selected_server(&all, Some("b")).map(|s| s.name.as_str()), Some("b"));
        assert_eq!(selected_server(&all, Some("gone")).map(|s| s.name.as_str()), Some("a"));
        assert!(selected_server(&[], Some("a")).is_none());
    }

    fn hold() -> Hold {
        Hold {
            id: "h1".into(),
            agent_id: "a3".into(),
            agent_name: "Developer #1".into(),
            server: "github".into(),
            account: "work".into(),
            reason: "no sign-in".into(),
            time: "2026-12-07T14:11:00.000+01:00".into(),
            status: HoldStatus::Open,
            resolved_at: None,
        }
    }

    #[test]
    fn resolved_holds_read_as_history_lines_with_the_clock() {
        let mut h = hold();
        assert!(hold_is_open(&h));
        assert_eq!(resolved_hold_line(&h), "no sign-in");
        h.status = HoldStatus::Connected;
        h.resolved_at = Some("2026-12-07T14:06:10.000+01:00".into());
        assert!(!hold_is_open(&h));
        assert_eq!(resolved_hold_line(&h), "Connected: github for Developer #1 \u{b7} 14:06");
        h.status = HoldStatus::Skipped;
        assert_eq!(resolved_hold_line(&h), "Started without github: Developer #1 \u{b7} 14:06");
        h.status = HoldStatus::Cancelled;
        assert_eq!(resolved_hold_line(&h), "Cancelled: Developer #1 was stopped while waiting for github \u{b7} 14:06");
        h.resolved_at = None;
        assert_eq!(resolved_hold_line(&h), "Cancelled: Developer #1 was stopped while waiting for github");
    }

    #[test]
    fn a_hold_offers_connect_only_while_login_is_missing() {
        let mut s = server("github", McpAuth::Browser, &[], vec![connection("personal", McpConnState::Connected), connection("work", McpConnState::NeedsLogin)]);
        assert!(hold_can_connect(&hold(), std::slice::from_ref(&s)));
        s.connections[1].state = McpConnState::Connecting;
        assert!(!hold_can_connect(&hold(), std::slice::from_ref(&s)));
        s.connections[1].state = McpConnState::NeedsLogin;
        s.name = "other".into();
        assert!(!hold_can_connect(&hold(), &[s]));
        assert!(!hold_can_connect(&hold(), &[]));
    }

    #[test]
    fn holds_count_as_waiting() {
        assert_eq!(waiting_count(1, 2, 3), 6);
        assert_eq!(waiting_count(0, 0, 0), 0);
    }

    #[test]
    fn columns_are_as_wide_as_their_longest_text() {
        assert_eq!(column_width(["Needs login", "Connected"]), column_width(["Needs login"]));
        assert!(column_width(["Waiting for sign-in\u{2026}"]) > column_width(["Needs login"]));
        assert_eq!(column_width([]), 24.);
    }

    #[test]
    fn state_words_get_room_and_long_ones_wrap_in_the_stacked_table() {
        // "Connected" was cut at 69 px and broke inside the word at 78; it fits at 100.
        assert!(column_width(["Connected"]) >= 100.);
        assert_eq!(state_column_width(["Connected"], true), column_width(["Connected"]));
        assert_eq!(state_column_width(["Connected"], false), column_width(["Connected"]));
        // Stacked, a long state stops growing and wraps between its words.
        assert_eq!(state_column_width(["Waiting for sign-in\u{2026}"], true), 124.);
        assert!(state_column_width(["Waiting for sign-in\u{2026}"], false) > 124.);
        assert_eq!(used_by_width(["Developer, WebChecker, Reviewer, Tester"]), 150.);
        assert_eq!(used_by_width(["Dev"]), column_width(["Dev"]));
    }

    #[test]
    fn only_web_addresses_are_opened() {
        assert_eq!(safe_auth_url("https://a.dev/authorize?x=1"), Some("https://a.dev/authorize?x=1"));
        assert_eq!(safe_auth_url(" http://localhost:53124/cb "), Some("http://localhost:53124/cb"));
        assert_eq!(safe_auth_url("file:///etc/passwd"), None);
        assert_eq!(safe_auth_url("javascript:alert(1)"), None);
        assert_eq!(safe_auth_url("https://a.dev/x y"), None);
        assert_eq!(safe_auth_url(""), None);
    }
}
