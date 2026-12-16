//! The Registry screen: MCP servers, how each account is connected, and what the user can do
//! about it. The pure parts come first and are unit tested.

use super::registry_edit::{builtin_note, overrides_text, remove_prompt, remove_scope};
use super::*;
use crate::ui::components::{Btn, BtnKind, BtnSize, ConfirmTone, IconBtn, TagKind, card, confirmation, empty_state, mono_font, section_label, tag};
use crate::ui::glyph::{Status, glyph};
use crate::ui::theme::tokens;
use crate::ui::{AreaScreen, Column, DataTable, HeaderSpec, KvList, MenuEntry, MenuOption, Select, declare_header, is_narrow, modal};
use proto::{Hold, HoldStatus, McpAuth, McpConnState, McpConnection, McpConnectResult, McpKind, McpServer, McpSource, McpUse};

/// How many tool names the detail pane lists before it says "+N".
const MAX_TOOLS: usize = 6;
/// The widest the server list gets; the detail pane gets the rest.
const LIST_WIDTH: f32 = 560.;
/// An account column of the list.
const ACCOUNT_WIDTH: f32 = 118.;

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

/// The glyph a state of a connection is drawn with: connected runs, a missing login holds, a missing secret
/// queues (dashed), a check starts, a failure errors, and what was never checked idles.
pub fn state_status(state: McpConnState) -> Status {
    match state {
        McpConnState::Connected => Status::Running,
        McpConnState::NeedsLogin => Status::Held,
        McpConnState::NotSetUp => Status::Queued,
        // The design draws no "waiting for sign-in"; it is the same open arc as a check that is running.
        McpConnState::Checking | McpConnState::Connecting => Status::Starting,
        McpConnState::Failing => Status::Error,
        McpConnState::Unknown => Status::Idle,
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

/// The sign-in as the detail pane lists it.
pub fn auth_summary(server: &McpServer) -> String {
    match server.auth {
        McpAuth::None => "None".into(),
        McpAuth::Browser => "Browser (OAuth), per account".into(),
        McpAuth::Token => "A token in a header, per account".into(),
        McpAuth::Secret => "Secret environment values, per account".into(),
    }
}

/// The roles that use a server under its name in the list: "Explorer (required), Leader"; "\u{2014}" when none does.
pub fn used_by_line(used_by: &[McpUse]) -> String {
    if used_by.is_empty() {
        return "\u{2014}".into();
    }
    used_by.iter().map(|u| if u.optional { u.title.clone() } else { format!("{} (required)", u.title) }).collect::<Vec<_>>().join(", ")
}

/// The Tools column: how many tools the last check found; "\u{2014}" before the first one.
pub fn tools_cell(server: &McpServer) -> String {
    if server.tools.is_empty() { "\u{2014}".into() } else { server.tools.len().to_string() }
}

/// The first `max` tool names and how many were left out.
pub fn clip_tools(tools: &[String], max: usize) -> (&[String], usize) {
    let shown = tools.len().min(max);
    (&tools[..shown], tools.len() - shown)
}

/// The tag of a role in "Used by": what happens to its agents when the server is not connected.
pub fn policy_tag(optional: bool) -> (&'static str, TagKind) {
    if optional { ("Optional", TagKind::Neutral) } else { ("Required \u{b7} missing holds the agent", TagKind::Amber) }
}

/// "checked 14:10" with the clock part of the time as the sidecar sent it.
pub fn checked_text(connection: &McpConnection) -> Option<String> {
    let time = connection.checked_at.as_deref()?;
    let clock = resume_time::clock(time);
    (!clock.is_empty()).then(|| format!("checked {clock}"))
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

    pub(super) fn check_mcp(&mut self, server: Option<&str>, cx: &mut Context<Self>) {
        let command = Command::McpCheck { server: server.map(str::to_string), account: None };
        self.mcp_call(command, server.unwrap_or(""), None, false, cx);
    }

    /// "Test" on one account: checks the server for that account only.
    fn check_mcp_account(&mut self, server: &str, account: &str, cx: &mut Context<Self>) {
        let command = Command::McpCheck { server: Some(server.to_string()), account: Some(account.to_string()) };
        self.mcp_call(command, server, Some(account), false, cx);
    }

    fn reconnect_mcp(&mut self, server: &str, cx: &mut Context<Self>) {
        self.mcp_call(Command::McpReconnect { server: server.into() }, server, None, false, cx);
    }

    /// Sends what is typed in a secret box, then empties the box. The value is never logged.
    pub(super) fn save_secret(&mut self, server: &str, account: &str, key: &str, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn select_server(&mut self, name: String, cx: &mut Context<Self>) {
        self.touch_recent(super::palette::recent::SERVER, &name, &name);
        self.mcp_selected = Some(name);
        cx.notify();
    }

    /// What the header of the Tool servers screen holds: Check all, the import and Add server.
    fn declare_servers_header(&self, narrow: bool, cx: &mut Context<Self>) {
        let mut spec = HeaderSpec::new();
        if narrow {
            spec = spec
                .action(IconBtn::new("mcp-check-all", "refresh-cw", "Check all (\u{2318}R)").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.check_mcp(None, cx))))
                .action(IconBtn::new("mcp-import", "download", "Import from Claude profiles\u{2026}").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_import(cx))));
        } else {
            spec = spec
                .action(
                    Btn::new("mcp-check-all", "Check all")
                        .kind(BtnKind::Ghost)
                        .icon("refresh-cw")
                        .key("\u{2318}R")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.check_mcp(None, cx))),
                )
                .action(
                    Btn::new("mcp-import", "Import from Claude profiles\u{2026}")
                        .kind(BtnKind::Ghost)
                        .icon("download")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_import(cx))),
                );
        }
        spec = spec.action(
            Btn::new("mcp-add", "Add server")
                .kind(BtnKind::Primary)
                .icon("plus")
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_add_form(window, cx))),
        );
        declare_header(cx, spec);
    }

    /// A state as glyph and word, both in the colour of its status.
    fn state_cell(state: McpConnState, cx: &App) -> AnyElement {
        let t = tokens(cx);
        let status = state_status(state);
        h_flex()
            .gap(px(6.))
            .items_center()
            .child(glyph(status, 14., cx))
            .child(div().truncate().text_size(px(12.)).text_color(t.status(status)).child(state_label(state)))
            .into_any_element()
    }

    /// The list: one row per server, one state column per account.
    fn render_server_list(&self, selected: Option<&str>, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let accounts = account_columns(&self.mcp);
        let mut heads = vec![Column::new("Server", 150.).grow(), Column::new("Tools", 46.), Column::new("Sign-in", 70.)];
        heads.extend(accounts.iter().map(|a| Column::new(a.clone(), ACCOUNT_WIDTH)));
        let names: Vec<String> = self.mcp.iter().map(|s| s.name.clone()).collect();
        let view = cx.entity();
        let mut table = DataTable::new("mcp-table", heads)
            .row_height(46.)
            .selected(selected.and_then(|name| names.iter().position(|n| n == name)))
            .on_row_click(move |ix, _, cx| {
                if let Some(name) = names.get(ix) {
                    let name = name.clone();
                    view.update(cx, |this, cx| this.select_server(name, cx));
                }
            });
        for server in &self.mcp {
            let mut cells: Vec<AnyElement> = vec![
                v_flex()
                    .min_w_0()
                    .child(div().truncate().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(server.name.clone()))
                    .child(div().truncate().text_size(px(11.)).text_color(t.mu).child(used_by_line(&server.used_by)))
                    .into_any_element(),
                div().text_size(px(12.)).text_color(t.tx2).child(tools_cell(server)).into_any_element(),
                div().text_size(px(12.)).text_color(t.tx2).child(auth_label(server.auth)).into_any_element(),
            ];
            for account in &accounts {
                cells.push(match connection_for(server, account) {
                    Some(c) => Self::state_cell(c.state, cx),
                    None => div().text_size(px(12.)).text_color(t.fa).child("\u{2014}").into_any_element(),
                });
            }
            table = table.row(cells);
        }
        div().px(px(18.)).py(px(14.)).child(table).into_any_element()
    }

    /// What the user can do for one account, below its state line.
    fn render_account_actions(&self, server: &McpServer, connection: &McpConnection, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = tokens(cx);
        account_actions(server, connection)
            .into_iter()
            .filter(|action| *action != Action::SignOut)
            .map(|action| match action {
                Action::Connect => {
                    let (name, account) = (server.name.clone(), connection.account.clone());
                    let host = host_of(&server.address);
                    h_flex()
                        .gap(px(10.))
                        .items_center()
                        .child(
                            Btn::new(SharedString::from(format!("mcp-connect-{}-{}", server.name, connection.account)), "Connect")
                                .kind(BtnKind::NeedsYou)
                                .size(BtnSize::Small)
                                .icon("globe")
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.connect_mcp(&name, &account, cx))),
                        )
                        .children(host.map(|host| div().text_size(px(11.5)).text_color(t.mu).child(format!("Opens {host} in your browser"))))
                        .into_any_element()
                }
                Action::SetSecret(key) => {
                    let target = (server.name.clone(), connection.account.clone(), key.clone());
                    let input = self.secret_inputs.get(&target).cloned();
                    h_flex()
                        .gap(px(8.))
                        .items_center()
                        .child(div().flex_none().text_size(px(11.5)).font_family(mono_font(cx)).text_color(t.mu).child(key.clone()))
                        .when_some(input, |row, input| row.child(div().w(px(220.)).min_w_0().child(Input::new(&input).mask_toggle())))
                        .child(Btn::new(SharedString::from(format!("mcp-save-{}-{}-{}", target.0, target.1, target.2)), "Save").size(BtnSize::Small).on_click(
                            cx.listener(move |this, _: &ClickEvent, window, cx| this.save_secret(&target.0, &target.1, &target.2, window, cx)),
                        ))
                        .into_any_element()
                }
                Action::SignOut => div().into_any_element(),
            })
            .collect()
    }

    /// One account of the open server as a card: state, last check, the agents it holds, and the buttons.
    fn render_server_account(&self, server: &McpServer, c: &McpConnection, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let error = self.mcp_errors.get(&(server.name.clone(), Some(c.account.clone()))).cloned();
        let attention = match c.state {
            McpConnState::NeedsLogin | McpConnState::NotSetUp => Some(t.amb_line),
            McpConnState::Failing => Some(t.red_line),
            _ => None,
        };
        let held: Vec<String> = self
            .holds
            .iter()
            .filter(|h| hold_is_open(h) && h.server == server.name && h.account == c.account)
            .map(|h| format!("{} is held until this connects.", h.agent_name))
            .collect();
        let detail: Vec<String> = c.detail.iter().cloned().chain(held).collect();
        let sign_out = account_actions(server, c).contains(&Action::SignOut);
        let (name_a, name_b, account_a, account_b) = (server.name.clone(), server.name.clone(), c.account.clone(), c.account.clone());
        card(cx)
            .px(px(14.))
            .py(px(10.))
            .when_some(attention, |d, color| d.border_color(color))
            .child(
                v_flex()
                    .gap(px(6.))
                    .child(
                        h_flex()
                            .gap(px(10.))
                            .items_center()
                            .flex_wrap()
                            .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(c.account.clone()))
                            .child(Self::state_cell(c.state, cx))
                            .children(checked_text(c).map(|text| div().text_size(px(11.5)).text_color(t.mu).child(text)))
                            .child(div().flex_1())
                            .when(sign_out, |r| {
                                r.child(Btn::new(SharedString::from(format!("mcp-signout-{}-{}", server.name, c.account)), "Sign out").kind(BtnKind::Ghost).size(BtnSize::Small).on_click(
                                    cx.listener(move |this, _: &ClickEvent, _, cx| this.sign_out_mcp(&name_a, &account_a, cx)),
                                ))
                            })
                            .child(
                                Btn::new(SharedString::from(format!("mcp-test-{}-{}", server.name, c.account)), "Test")
                                    .kind(BtnKind::Ghost)
                                    .size(BtnSize::Small)
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.check_mcp_account(&name_b, &account_b, cx))),
                            ),
                    )
                    .children(detail.into_iter().map(|text| div().text_size(px(11.5)).text_color(t.mu).child(text)))
                    .children(error.map(|error| div().text_size(px(11.5)).text_color(t.red).child(error)))
                    .children(self.render_account_actions(server, c, cx)),
            )
            .into_any_element()
    }

    fn render_server_detail(&self, server: &McpServer, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let (source_icon, source_name) = match server.source {
            McpSource::Builtin => ("package", source_label(server.source)),
            McpSource::Global => ("globe", source_label(server.source)),
            McpSource::Project => ("folder-open", "This project"),
        };
        let (check_name, reconnect_name, edit_name) = (server.name.clone(), server.name.clone(), server.name.clone());
        let removable = remove_scope(server.source).map(|_| server.name.clone());
        let (shown, more) = clip_tools(&server.tools, MAX_TOOLS);
        let chips: Vec<AnyElement> = shown
            .iter()
            .map(|tool| div().px(px(7.)).h(px(20.)).flex().items_center().rounded(px(5.)).border_1().border_color(t.line2).bg(t.s2).text_size(px(11.)).font_family(mono.clone()).text_color(t.tx2).child(tool.clone()).into_any_element())
            .chain((more > 0).then(|| div().text_size(px(11.)).text_color(t.mu).child(format!("+{more}")).into_any_element()))
            .collect();
        let uses: Vec<AnyElement> = server
            .used_by
            .iter()
            .map(|u| {
                let (text, kind) = policy_tag(u.optional);
                h_flex()
                    .gap(px(8.))
                    .items_center()
                    .child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(t.tx).child(u.title.clone()))
                    .child(tag(text, kind, None, cx))
                    .into_any_element()
            })
            .collect();
        let server_error = self.mcp_errors.get(&(server.name.clone(), None)).cloned();
        let mut kv = KvList::new().label_width(96.).row("Address", div().font_family(mono.clone()).text_size(px(12.)).child(server.address.clone())).row("Sign-in", auth_summary(server));
        if !server.path.is_empty() {
            kv = kv.row("Defined in", div().font_family(mono.clone()).text_size(px(12.)).text_color(t.tx2).child(server.path.clone()));
        }
        v_flex()
            .gap(px(12.))
            .px(px(18.))
            .py(px(14.))
            .child(
                h_flex()
                    .gap(px(8.))
                    .items_center()
                    .flex_wrap()
                    .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).text_color(t.tx).child(server.name.clone()))
                    .child(tag(kind_label(server.kind), TagKind::Neutral, None, cx))
                    .child(tag(source_name, TagKind::Neutral, Some(source_icon), cx))
                    .child(div().flex_1())
                    .child(
                        Btn::new("mcp-edit", "Edit")
                            .size(BtnSize::Small)
                            .disabled(self.reading_server(&server.name))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_edit(edit_name.clone(), cx))),
                    )
                    .children(removable.map(|name| {
                        Btn::new("mcp-remove", "Remove\u{2026}")
                            .kind(BtnKind::Destructive)
                            .size(BtnSize::Small)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_remove_server(name.clone(), cx)))
                    })),
            )
            .when(server.source == McpSource::Builtin, |col| col.child(div().text_size(px(11.5)).text_color(t.mu).child(builtin_note())))
            .children(overrides_text(&server.layers).map(|text| div().text_size(px(11.5)).text_color(t.mu).child(text)))
            .child(kv)
            .child(section(
                "Accounts".into(),
                if server.connections.is_empty() {
                    div().text_size(px(12.)).text_color(t.mu).child("No accounts yet.").into_any_element()
                } else {
                    v_flex().gap(px(8.)).children(server.connections.iter().map(|c| self.render_server_account(server, c, cx))).into_any_element()
                },
                cx,
            ))
            .child(section(
                "Used by".into(),
                if uses.is_empty() {
                    div().text_size(px(12.)).text_color(t.mu).child("No role uses it yet. A role lists the servers it needs in its own editor.").into_any_element()
                } else {
                    v_flex().gap(px(6.)).children(uses).into_any_element()
                },
                cx,
            ))
            .child(section(
                if server.tools.is_empty() { "Tools it adds".into() } else { format!("Tools it adds \u{b7} {}", server.tools.len()) },
                if chips.is_empty() {
                    div().text_size(px(12.)).text_color(t.mu).child("None until it connects.").into_any_element()
                } else {
                    h_flex().flex_wrap().gap(px(5.)).items_center().children(chips).into_any_element()
                },
                cx,
            ))
            .child(
                h_flex()
                    .gap(px(8.))
                    .flex_wrap()
                    .child(
                        Btn::new("mcp-test", "Test connection")
                            .icon("refresh-cw")
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.check_mcp(Some(&check_name), cx))),
                    )
                    .child(
                        Btn::new("mcp-reconnect", "Reconnect running agents")
                            .icon("zap")
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.reconnect_mcp(&reconnect_name, cx))),
                    ),
            )
            .children(server_error.map(|error| div().text_size(px(11.5)).text_color(t.red).child(error)))
            .child(div().text_size(px(11.5)).text_color(t.fa).child("Tokens and secrets stay in the macOS Keychain. Role files only hold the server\u{2019}s name."))
            .into_any_element()
    }

    /// The confirmation of "Remove\u{2026}": says which file loses the entry and which roles use the server.
    fn render_remove_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let server = self.mcp.iter().find(|s| self.confirm_remove_for(&s.name))?;
        let scope = remove_scope(server.source)?;
        let name = server.name.clone();
        let dialog = confirmation(
            ConfirmTone::Destructive,
            remove_prompt(&server.name, scope),
            remove_body(server),
            vec![
                Btn::new("mcp-remove-no", "Cancel").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_remove_server(cx))).into_any_element(),
                Btn::new("mcp-remove-yes", "Remove")
                    .kind(BtnKind::ConfirmDestructive)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_server(name.clone(), scope, cx)))
                    .into_any_element(),
            ],
            cx,
        );
        Some(modal("mcp-remove-scrim", dialog, cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_remove_server(cx)), cx).into_any_element())
    }

    pub(super) fn render_registry(&self, window_width: f32, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let narrow = is_narrow(self.shell.window_width);
        self.declare_servers_header(narrow, cx);
        let selected = selected_server(&self.mcp, self.mcp_selected.as_deref());
        let body: AnyElement = if let Some(form) = self.render_registry_form(cx) {
            // The form takes the whole centre; the list and the detail step aside until it closes.
            div().id("mcp-form-scroll").flex_1().min_w_0().h_full().overflow_y_scroll().track_scroll(&self.scrolls.handle(format!("mcp-form/{}", self.mcp_selected.as_deref().unwrap_or("new")))).child(div().max_w(px(820.)).px(px(18.)).py(px(14.)).child(form)).into_any_element()
        } else if self.mcp.is_empty() {
            let action = h_flex()
                .gap(px(8.))
                .child(Btn::new("mcp-empty-add", "Add server").kind(BtnKind::Primary).icon("plus").on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_add_form(window, cx))))
                .child(Btn::new("mcp-empty-import", "Import from Claude profiles\u{2026}").kind(BtnKind::Ghost).icon("download").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_import(cx))))
                .into_any_element();
            div()
                .flex()
                .flex_1()
                .items_start()
                .justify_center()
                .p(px(40.))
                .child(empty_state(
                    "plug",
                    "No tool servers yet",
                    "MCP servers give agents extra tools. Add one, or import the ones you already use in a Claude profile; each is checked per account before any agent starts. \"Check all\" reads the files again.",
                    Some(action),
                    cx,
                ))
                .into_any_element()
        } else {
            let detail = match selected {
                Some(server) => self.render_server_detail(server, cx),
                None => div().into_any_element(),
            };
            let area = AreaScreen::new("servers").scrolls(&self.scrolls, "servers").pane_scroll(&self.scrolls, "detail", format!("servers/detail/{}", selected.map(|s| s.name.as_str()).unwrap_or(""))).narrow(narrow).detail(detail);
            if narrow {
                let current = selected.map(|s| s.name.clone()).unwrap_or_else(|| "No server".into());
                let (view, shown) = (cx.entity(), selected.map(|s| s.name.clone()));
                let names: Vec<String> = self.mcp.iter().map(|s| s.name.clone()).collect();
                area.list(0., div())
                    .picker(Select::new("mcp-picker", current).width(330.).menu(move || {
                        names
                            .iter()
                            .map(|name| {
                                let (view, pick) = (view.clone(), name.clone());
                                MenuEntry::item(MenuOption::new(name.clone()).icon("plug").checked(shown.as_deref() == Some(name.as_str())).on_click(move |_, _, cx| {
                                    view.update(cx, |this, cx| this.select_server(pick.clone(), cx));
                                }))
                            })
                            .collect()
                    }))
                    .into_any_element()
            } else {
                area.list(list_width(window_width - memory::SIDE_PANES, accounts_count(&self.mcp)), self.render_server_list(selected.map(|s| s.name.as_str()), cx)).into_any_element()
            }
        };
        let _ = t;
        v_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .w_full()
            .child(div().flex().flex_1().min_h_0().w_full().child(body))
            .children(self.render_registry_import(cx))
            .children(self.render_registry_leave(cx))
            .children(self.render_remove_dialog(cx))
            .into_any_element()
    }
}

/// A titled block of the detail pane.
fn section(title: String, content: AnyElement, cx: &App) -> Div {
    v_flex().gap(px(6.)).child(section_label(title, cx)).child(content)
}

/// The host a sign-in opens in the browser, from the server's address; `None` for a command.
pub fn host_of(address: &str) -> Option<String> {
    let url = safe_auth_url(address)?;
    let rest = url.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    let host = host.split(':').next().unwrap_or(host);
    (!host.is_empty()).then(|| host.to_string())
}

/// The body of the "Remove" confirmation: the file that loses the entry and the roles that name the server.
pub fn remove_body(server: &McpServer) -> String {
    let file = if server.path.is_empty() { "The registry file".to_string() } else { server.path.clone() };
    let mut text = format!("The entry for {} is deleted from {file}.", server.name);
    let required: Vec<&str> = server.used_by.iter().filter(|u| !u.optional).map(|u| u.title.as_str()).collect();
    let optional: Vec<&str> = server.used_by.iter().filter(|u| u.optional).map(|u| u.title.as_str()).collect();
    if !required.is_empty() {
        text.push_str(&format!(" {} require it: their agents are held until a server with this name is added again.", required.join(", ")));
    }
    if !optional.is_empty() {
        text.push_str(&format!(" {} start without it.", optional.join(", ")));
    }
    if server.used_by.is_empty() {
        text.push_str(" No role uses it.");
    }
    text
}

/// How many account columns the list has.
fn accounts_count(servers: &[McpServer]) -> usize {
    account_columns(servers).len()
}

/// The width of the list pane in a centre of this width: what the columns need, at most 560, and
/// at most 55% of the centre so the detail keeps room.
pub fn list_width(centre_width: f32, accounts: usize) -> f32 {
    let wanted = 36. + 150. + 46. + 70. + accounts as f32 * ACCOUNT_WIDTH;
    wanted.min(LIST_WIDTH).min((centre_width * 0.55).max(380.))
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::{
        Action, account_actions, account_columns, auth_label, auth_summary, checked_text, clip_tools, hold_can_connect, hold_is_open, host_of, kind_label, list_width, policy_tag, remove_body,
        safe_auth_url, selected_server, source_label, state_label, state_status, tools_cell, used_by_line, waiting_count,
    };
    use crate::ui::components::TagKind;
    use crate::ui::glyph::Status;
    use core::prelude::v1::test;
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
    fn states_have_the_wording_of_the_design() {
        use McpConnState::*;
        let labels = [Unknown, Checking, Connected, NeedsLogin, Connecting, NotSetUp, Failing].map(state_label);
        assert_eq!(
            labels,
            ["Not checked", "Checking\u{2026}", "Connected", "Needs login", "Waiting for sign-in\u{2026}", "Not set up", "Failing"]
        );
        // The glyphs of the design: connected runs, needs login holds, not set up queues, checking starts.
        assert_eq!(
            [Connected, NeedsLogin, NotSetUp, Checking, Failing, Unknown, Connecting].map(state_status),
            [Status::Running, Status::Held, Status::Queued, Status::Starting, Status::Error, Status::Idle, Status::Starting]
        );
        assert_eq!([McpAuth::None, McpAuth::Browser, McpAuth::Token, McpAuth::Secret].map(auth_label), ["None", "Browser", "Token", "Secret"]);
        assert_eq!([McpKind::Http, McpKind::Sse, McpKind::Stdio].map(kind_label), ["HTTP", "SSE", "Local command"]);
        assert_eq!([McpSource::Builtin, McpSource::Global, McpSource::Project].map(source_label), ["Built-in", "Global", "Project"]);
    }

    #[test]
    fn sign_in_is_summarised_for_the_detail() {
        let mut s = server("a", McpAuth::Browser, &[], vec![]);
        assert_eq!(auth_summary(&s), "Browser (OAuth), per account");
        s.auth = McpAuth::Token;
        assert_eq!(auth_summary(&s), "A token in a header, per account");
        s.auth = McpAuth::Secret;
        assert_eq!(auth_summary(&s), "Secret environment values, per account");
        s.auth = McpAuth::None;
        assert_eq!(auth_summary(&s), "None");
    }

    #[test]
    fn roles_tools_and_policy() {
        let uses = vec![
            McpUse { role: "explorer".into(), title: "Explorer".into(), optional: false },
            McpUse { role: "leader".into(), title: "Leader".into(), optional: true },
        ];
        assert_eq!(used_by_line(&uses), "Explorer (required), Leader");
        assert_eq!(used_by_line(&[]), "\u{2014}");
        assert_eq!(policy_tag(false), ("Required \u{b7} missing holds the agent", TagKind::Amber));
        assert_eq!(policy_tag(true), ("Optional", TagKind::Neutral));

        let mut s = server("a", McpAuth::None, &[], vec![]);
        assert_eq!(tools_cell(&s), "\u{2014}");
        s.tools = (0..14).map(|i| format!("t{i}")).collect();
        assert_eq!(tools_cell(&s), "14");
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
        assert_eq!(checked_text(&c).as_deref(), Some("checked 14:10"));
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
    fn a_resolved_hold_is_no_longer_open() {
        let mut h = hold();
        assert!(hold_is_open(&h));
        h.status = HoldStatus::Connected;
        h.resolved_at = Some("2026-12-07T14:06:10.000+01:00".into());
        assert!(!hold_is_open(&h));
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
    fn only_web_addresses_are_opened() {
        assert_eq!(safe_auth_url("https://a.dev/authorize?x=1"), Some("https://a.dev/authorize?x=1"));
        assert_eq!(safe_auth_url(" http://localhost:53124/cb "), Some("http://localhost:53124/cb"));
        assert_eq!(safe_auth_url("file:///etc/passwd"), None);
        assert_eq!(safe_auth_url("javascript:alert(1)"), None);
        assert_eq!(safe_auth_url("https://a.dev/x y"), None);
        assert_eq!(safe_auth_url(""), None);
    }

    #[test]
    fn the_host_of_a_sign_in_is_named_under_connect() {
        assert_eq!(host_of("https://mcp.linear.app/sse").as_deref(), Some("mcp.linear.app"));
        assert_eq!(host_of("http://localhost:53124/cb?x=1").as_deref(), Some("localhost"));
        assert_eq!(host_of("https://user@example.dev/mcp").as_deref(), Some("example.dev"));
        assert_eq!(host_of("npx -y example"), None);
        assert_eq!(host_of("file:///etc"), None);
    }

    #[test]
    fn the_remove_confirm_names_the_file_and_the_roles() {
        let mut s = server("sentry", McpAuth::Token, &[], vec![]);
        assert_eq!(remove_body(&s), "The entry for sentry is deleted from /home/me/.config/metal/registry/mcp.toml. No role uses it.");
        s.used_by = vec![
            McpUse { role: "developer".into(), title: "Developer".into(), optional: false },
            McpUse { role: "tester".into(), title: "Tester".into(), optional: true },
        ];
        let body = remove_body(&s);
        assert!(body.contains("Developer require it: their agents are held until a server with this name is added again."), "{body}");
        assert!(body.ends_with("Tester start without it."), "{body}");
    }

    #[test]
    fn the_list_leaves_room_for_the_detail() {
        assert_eq!(list_width(1100., 2), 538.);
        assert_eq!(list_width(1100., 5), 560.);
        assert_eq!(list_width(800., 2), 440.);
        assert_eq!(list_width(500., 2), 380.);
    }
}
