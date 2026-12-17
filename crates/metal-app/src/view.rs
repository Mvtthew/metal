//! The state of a project window and its traffic with the sidecar. The window itself is built from
//! `shell` (routes, widths, navigation), `chrome` (header, notices, layout), `sidebar`, `master`,
//! `runpanel`, `needs` and `usage`, and the screens of the other files.

use std::collections::{HashMap, HashSet};

use gpui_kit::component::{
    ActiveTheme as _,
    h_flex,
    input::{Input, InputEvent, InputState, TextareaState},
    text::TextView,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol as proto;
use proto::{AgentStatus, ApprovalDecision, ApprovalStatus, Command, QuestionStatus};

use crate::notify;
use crate::resume_time;
use crate::sidecar::Sidecar;
use crate::ui::components::{seg_group, seg_item};
use shell::{Route, Shell};

mod background;
pub(crate) mod chat;
mod chat_ui;
mod chrome;
mod designs;
mod figure_views;
pub(crate) mod figures;
mod graph;
mod master;
pub(crate) mod memory;
mod needs;
mod palette;
mod registry;
mod registry_edit;
mod reports;
mod roles;
pub(crate) mod settings;
pub(crate) mod shell;
mod sidebar;
mod timeline;
mod usage;
mod runpanel;
mod screenshots;
mod screen_state;
pub(crate) mod scroll;
mod session;
mod shortcuts;
mod workflows;

/// A forced appearance for this process (`METAL_APPEARANCE`); the system setting is then ignored.
pub struct AppearanceOverride(pub component::ThemeMode);

impl Global for AppearanceOverride {}

/// Reads `METAL_APPEARANCE`: `light` or `dark` force that appearance, anything else means none.
pub fn parse_appearance(value: Option<&str>) -> Option<component::ThemeMode> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "light" => Some(component::ThemeMode::Light),
        "dark" => Some(component::ThemeMode::Dark),
        _ => None,
    }
}

/// Applies the forced appearance if there is one, else the system's. Then maps the design tokens onto the widget theme.
pub fn sync_appearance(window: Option<&mut Window>, cx: &mut App) {
    if let Some(forced) = cx.try_global::<AppearanceOverride>().map(|o| o.0) {
        component::Theme::change(forced, window, cx);
    } else {
        component::Theme::sync_system_appearance(window, cx);
    }
    crate::ui::theme::apply(cx);
}

/// Markdown with the kit's theme style, except that a code block's top padding is 20 px.
/// The kit gives a block with a language label 28 px, which leaves a large gap above the code.
/// The kit folds this style onto the theme's, so only the padding changes.
pub(crate) fn markdown(id: impl Into<ElementId>, text: impl Into<SharedString>) -> TextView {
    let style = component::text::TextViewStyle::default().code_block(StyleRefinement::default().pt(px(20.)));
    TextView::markdown(id, text).style(style)
}

pub struct AppView {
    sidecar: Option<Sidecar>,
    project: String,
    default_account: Option<String>,
    /// Request id of the `project.account.set` the Settings screen waits for.
    account_pending: Option<u64>,
    /// The last error of the default-account row.
    settings_error: Option<String>,
    agents: Vec<proto::AgentInfo>,
    events: HashMap<String, Vec<proto::AgentEvent>>,
    approvals: Vec<proto::Approval>,
    questions: Vec<proto::Question>,
    /// One answer box per pending question, by question id. Created in `render`, dropped once the question is no longer pending.
    question_inputs: HashMap<String, Entity<TextareaState>>,
    /// Keeps the Enter handler of each answer box alive; removed together with the box.
    question_subs: HashMap<String, Subscription>,
    accounts: Vec<proto::AccountState>,
    messages: Vec<proto::Message>,
    /// The merged limits the sidecar enforces.
    limits: proto::Limits,
    /// What the global and the project settings file set, not merged.
    limit_layers: proto::LimitLayers,
    /// True once the sidecar reports an open project.
    has_project: bool,
    timeline_filter: timeline::Filter,
    timeline_scroll: ScrollHandle,
    /// Which agents of the run the Graph screen draws.
    graph_scope: graph::Scope,
    /// Notes, tasks, artifacts and worktrees, and what the Memory screen shows of them.
    memory: memory::State,
    /// The workflow library and the runs, and what the Workflows screen shows of them.
    workflows: workflows::State,
    /// The role catalogue and the editor of the Roles screen.
    roles: roles::State,
    /// MCP servers of the registry, with their state per account.
    mcp: Vec<proto::McpServer>,
    /// The server form, the profile import and the hold buttons of the Registry.
    registry: registry_edit::State,
    /// Agents that wait for an MCP server, open holds first, then the newest resolved ones.
    holds: Vec<proto::Hold>,
    /// The server shown in the Registry detail pane; the first one when `None` or gone.
    mcp_selected: Option<String>,
    /// Screenshots the agents handed over for review, newest first as the sidecar sends them.
    screenshots: Vec<proto::Screenshot>,
    /// The screenshot chosen on the Screenshots screen.
    screenshot_selected: Option<String>,
    /// The comment box of the Screenshots review bar, made on the first frame.
    screenshot_note: Option<Entity<gpui_kit::component::input::TextareaState>>,
    screenshot_note_sub: Option<Subscription>,
    /// The screenshot the comment box was last cleared for.
    screenshot_note_for: Option<String>,
    /// Review and delete requests in flight: request id to screenshot id.
    screenshot_pending: HashMap<u64, String>,
    /// Position of the before / after divider, 0 to 1.
    screenshot_slider: f32,
    /// The comment box is emptied at the next frame (after a successful verdict).
    screenshot_note_clear: bool,
    screenshot_error: Option<String>,
    /// Region notes being drawn for the screenshot in `screenshot_regions_for`.
    screenshot_regions: Vec<screenshots::RegionDraft>,
    screenshot_regions_for: Option<String>,
    /// Rectangles drawn but without an input yet (made in `sync_screenshot_input`).
    screenshot_regions_new: Vec<(f32, f32, f32, f32)>,
    /// Requests the Registry waits for, by request id.
    mcp_pending: HashMap<u64, registry::McpCall>,
    /// The last error of a Registry action, by server and account (`None`: the whole server).
    mcp_errors: HashMap<(String, Option<String>), String>,
    /// One masked box per missing secret, by server, account and secret name.
    secret_inputs: HashMap<(String, String, String), Entity<InputState>>,
    /// Keeps the Enter handler of each secret box alive.
    secret_subs: HashMap<(String, String, String), Subscription>,
    route: Route,
    /// Sizes and state of the panels, the Crew mode, the history and the notices the user dismissed.
    shell: Shell,
    selected: Option<String>,
    /// The last problem reported by the sidecar, shown as a dismissible notice until the next one.
    notice: Option<String>,
    /// `METAL_DEMO=1`: the sample of `demo.rs` stands in for the sidecar (the header says so).
    demo: bool,
    /// Master's composer: Return sends, Shift-Return adds a line.
    master_input: Entity<TextareaState>,
    /// The box under an agent: Cmd-Return sends.
    agent_input: Entity<TextareaState>,
    master_scroll: ScrollHandle,
    /// Scroll handles kept per agent, panel and screen, so a list keeps its place while it is not drawn.
    scrolls: scroll::ScrollStore,
    /// Streamed replies, opened rows, queues, pending images and the scroll follow of the two chats.
    chat: chat_ui::ChatState,
    /// The screen the last frame drew. A box focused on a screen that has just gone (the filter of
    /// Notes or the Timeline) must not keep the keyboard: shortcuts reach the window through the focus.
    last_route: Route,
    /// A transcript line the palette opened: the agent and the `seq` the Activity list is scrolled to
    /// as soon as the list holds it.
    agent_focus_seq: std::cell::RefCell<Option<(String, u32)>>,
    /// Agents whose events were asked for with `agent.events` (answered or on the way). The events
    /// of an agent from an earlier run are not streamed, so the first look at it requests them.
    events_requested: HashSet<String>,
    /// Request id of each `agent.events` call in flight, with the agent it is for.
    events_pending: HashMap<u64, String>,
    /// Tokens and cost estimates of the run and its agents (round 3); `None` until the sidecar sends them.
    usage: Option<proto::UsageLive>,
    /// Lines changed by the run, by agent and branch.
    lines: Option<proto::LinesLive>,
    /// The project folder's branch and how far it is from its remote.
    git: Option<proto::GitSummary>,
    /// Free space where the worktrees are; `None` until the sidecar sends it.
    disk: Option<proto::DiskState>,
    /// The project's worktree setup command, whether it is approved and how it last ran.
    worktree_setup: Option<proto::WorktreeSetup>,
    /// The controls and the answers of the Usage screen and the Code report.
    reports: reports::ReportState,
    /// Which Mac notifications the user wants.
    notifications: proto::Notifications,
    /// The cleanup switches of Settings.
    cleanup_settings: proto::CleanupSettings,
    /// Posts the Mac notifications and knows whether the window is in front.
    notifier: notify::Notifier,
    /// Background tasks of the run, their popover and the restart confirmation.
    background: background::State,
    /// The ⌘K palette, while it is open.
    palette: Option<palette::PaletteState>,
    /// When the palette started to close (ms on the motion clock): it stays drawn, inert, while it fades out.
    palette_closing: Option<f64>,
    /// `search.query` requests in flight, by request id, with the search id they carry. Kept apart from
    /// the palette so that an answer arriving after it closed is dropped, not shown as a notice.
    palette_pending: HashMap<u64, u32>,
    _subs: Vec<Subscription>,
}

impl AppView {
    pub fn new(project: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (master_input, agent_input, mut subs) = Self::new_composers(window, cx);
        subs.push(cx.observe_window_appearance(window, |_, window, cx| sync_appearance(Some(window), cx)));
        subs.push(cx.observe_window_activation(window, |this, window, cx| {
            // A change of "Reduce motion" in System Settings is picked up when the app comes back.
            crate::ui::motion::refresh(cx);
            // The breathing rings stand still while no window of the app is active; the chips are drawn again to switch.
            cx.notify();
            this.notifier.window_activity(window.is_window_active(), cx)
        }));

        let mut notice = None;
        let demo = crate::demo::enabled() && project == crate::demo::PROJECT;
        let started = if demo { Ok(Sidecar::demo(|stream| crate::demo_server::handler(resume_time::now_epoch(), stream))) } else { Sidecar::start() };
        let sidecar = match started {
            Ok((mut sidecar, lines)) => {
                sidecar.send(Command::ProjectOpen { path: project.clone() });
                cx.spawn(async move |this, cx| {
                    while let Ok(line) = lines.recv().await {
                        if this.update(cx, |this, cx| this.on_line(&line, cx)).is_err() {
                            break;
                        }
                    }
                    let _ = this.update(cx, |this, cx| {
                        this.notice = Some("The sidecar process has stopped.".into());
                        this.sidecar = None;
                        cx.notify();
                    });
                })
                .detach();
                Some(sidecar)
            }
            Err(error) => {
                notice = Some(error);
                None
            }
        };

        // Repaint every 30 s while an account is paused with a resume time or a workflow runs, so the
        // countdown and the running time stay current. Started once here; it ends when the view is dropped.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(30)).await;
                let alive = this.update(cx, |this, cx| {
                    if this.accounts.iter().any(|a| a.checked && a.paused && a.resumes_at.is_some()) || this.workflows.has_running() || this.pending_count() > 0 {
                        cx.notify();
                    }
                    this.refresh_reports(cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        let project_for_shell = project.clone();
        let notifier = notify::Notifier::new(window.is_window_active(), notify::project_key(&project), crate::windows::folder_name(&project));
        Self {
            sidecar,
            project,
            default_account: None,
            account_pending: None,
            settings_error: None,
            agents: Vec::new(),
            events: HashMap::new(),
            approvals: Vec::new(),
            questions: Vec::new(),
            question_inputs: HashMap::new(),
            question_subs: HashMap::new(),
            accounts: Vec::new(),
            messages: Vec::new(),
            limits: proto::Limits::default(),
            limit_layers: proto::LimitLayers::default(),
            has_project: false,
            timeline_filter: timeline::Filter::All,
            timeline_scroll: ScrollHandle::new(),
            memory: memory::State::default(),
            workflows: workflows::State::default(),
            roles: roles::State::default(),
            mcp: Vec::new(),
            registry: registry_edit::State::default(),
            holds: Vec::new(),
            mcp_selected: None,
            screenshots: Vec::new(),
            screenshot_selected: None,
            screenshot_note: None,
            screenshot_note_sub: None,
            screenshot_note_for: None,
            screenshot_pending: HashMap::new(),
            screenshot_slider: 0.5,
            screenshot_note_clear: false,
            screenshot_error: None,
            screenshot_regions: Vec::new(),
            screenshot_regions_for: None,
            screenshot_regions_new: Vec::new(),
            mcp_pending: HashMap::new(),
            mcp_errors: HashMap::new(),
            secret_inputs: HashMap::new(),
            secret_subs: HashMap::new(),
            route: Route::Master,
            shell: Shell::new(&project_for_shell, cx.focus_handle(), cx.focus_handle()),
            graph_scope: graph::Scope::Open,
            selected: None,
            notice,
            demo,
            master_input,
            agent_input,
            master_scroll: ScrollHandle::new(),
            scrolls: scroll::ScrollStore::new(),
            chat: chat_ui::ChatState::default(),
            last_route: Route::Master,
            agent_focus_seq: std::cell::RefCell::new(None),
            events_requested: HashSet::new(),
            events_pending: HashMap::new(),
            usage: None,
            lines: None,
            git: None,
            disk: None,
            worktree_setup: None,
            reports: reports::ReportState::default(),
            notifications: proto::Notifications::default(),
            cleanup_settings: proto::CleanupSettings::default(),
            notifier,
            background: background::State::default(),
            palette: None,
            palette_closing: None,
            palette_pending: HashMap::new(),
            _subs: subs,
        }
    }

    // ---- sidecar traffic ---------------------------------------------------

    /// Sends a request and returns its id, or `None` when the sidecar is not running.
    fn request(&mut self, command: Command) -> Option<u64> {
        match self.sidecar.as_mut() {
            Some(sidecar) => Some(sidecar.send(command)),
            None => {
                self.notice = Some("The sidecar is not running.".into());
                None
            }
        }
    }

    fn on_line(&mut self, line: &str, cx: &mut Context<Self>) {
        match proto::parse_line(line) {
            Ok(proto::Incoming::Response(response)) => {
                if self.palette_wants(response.id) {
                    self.palette_finish(response, cx);
                    return;
                }
                if let Some(agent_id) = u64::try_from(response.id).ok().and_then(|id| self.events_pending.remove(&id)) {
                    self.finish_events_call(agent_id, response);
                    cx.notify();
                    return;
                }
                if self.finish_tool_detail(response.id, &response) {
                    cx.notify();
                    return;
                }
                if u64::try_from(response.id).ok().is_some_and(|id| self.account_pending == Some(id)) {
                    self.account_pending = None;
                    self.settings_error = (!response.ok).then(|| response.error.unwrap_or_else(|| "The request failed.".into()));
                    cx.notify();
                    return;
                }
                if let Some(id) = u64::try_from(response.id).ok() {
                    if let Some(shot_id) = self.screenshot_pending.remove(&id) {
                        if response.ok && self.screenshot_note_for.as_deref() == Some(shot_id.as_str()) {
                            self.screenshot_note_clear = true;
                        }
                        self.screenshot_error = (!response.ok).then(|| response.error.unwrap_or_else(|| "The request failed.".into()));
                        cx.notify();
                        return;
                    }
                }
                if let Some(call) = self.take_report_call(response.id) {
                    self.finish_report_call(call, response, cx);
                    return;
                }
                let memory_call = self.take_memory_call(response.id);
                let workflow_call = if memory_call.is_some() { None } else { self.take_workflow_call(response.id) };
                let roles_call = if memory_call.is_some() || workflow_call.is_some() { None } else { self.take_roles_call(response.id) };
                let registry_call = if memory_call.is_some() || workflow_call.is_some() || roles_call.is_some() { None } else { self.take_registry_call(response.id) };
                let call = if memory_call.is_some() || workflow_call.is_some() || roles_call.is_some() || registry_call.is_some() {
                    None
                } else {
                    u64::try_from(response.id).ok().and_then(|id| self.mcp_pending.remove(&id))
                };
                if let Some(call) = memory_call {
                    self.finish_memory_call(call, response);
                } else if let Some(call) = workflow_call {
                    self.finish_workflow_call(call, response);
                } else if let Some(call) = roles_call {
                    self.finish_roles_call(call, response);
                } else if let Some(call) = registry_call {
                    self.finish_registry_call(call, response);
                } else if let Some(call) = call {
                    self.finish_mcp_call(call, response, cx);
                } else if !response.ok {
                    self.notice = Some(response.error.unwrap_or_else(|| "request failed".into()));
                } else if response.result.get("roles").is_some() {
                    if let Ok(snapshot) = serde_json::from_value::<proto::Snapshot>(response.result) {
                        self.apply_snapshot(snapshot);
                    }
                }
            }
            Ok(proto::Incoming::Event(event)) => self.on_event(event, cx),
            Err(error) => self.notice = Some(format!("unreadable line from the sidecar: {error}")),
        }
        cx.notify();
    }

    fn apply_snapshot(&mut self, snapshot: proto::Snapshot) {
        self.has_project = snapshot.project.is_some();
        if let Some(project) = snapshot.project {
            self.project = project;
        }
        self.default_account = snapshot.default_account;
        self.agents = snapshot.agents;
        self.approvals = snapshot.approvals;
        self.questions = snapshot.questions;
        self.accounts = snapshot.accounts;
        self.messages = snapshot.messages;
        timeline::trim_messages(&mut self.messages, timeline::MAX_TIMELINE_MESSAGES);
        self.mcp = snapshot.mcp;
        self.holds = snapshot.holds;
        self.screenshots = snapshot.screenshots;
        self.screenshot_selected = screenshots::kept_selection(self.screenshot_selected.as_deref(), &self.screenshots);
        self.registry.retain_holds(&self.holds);
        self.limits = snapshot.limits;
        self.limit_layers = snapshot.limit_layers;
        self.notifications = snapshot.notifications;
        self.cleanup_settings = snapshot.cleanup_settings;
        self.set_trash(snapshot.trash);
        self.apply_memory_snapshot(snapshot.notes, snapshot.tasks, snapshot.artifacts, snapshot.worktrees);
        self.workflows.set_roles(snapshot.roles.clone());
        self.apply_role_options(snapshot.role_options);
        self.apply_roles(snapshot.roles, snapshot.role_errors);
        self.workflows.apply_snapshot(snapshot.workflows, snapshot.workflow_runs);
        self.usage = snapshot.usage;
        self.lines = snapshot.lines;
        self.git = snapshot.git;
        self.set_disk(snapshot.disk);
        self.worktree_setup = snapshot.worktree_setup;
        self.chat.set_queues(snapshot.queues);
        self.background.set_tasks(snapshot.background_tasks);
        self.timeline_to_newest();
        // Master's chat is in view from the start, and an interrupted Master of an earlier run has no streamed events.
        if let Some(master) = self.master().map(|m| m.id.clone()) {
            self.request_events(&master);
        }
    }

    /// Asks for the stored events of an agent once; the answer fills the activity and Master's chat.
    fn request_events(&mut self, agent_id: &str) {
        if !self.events_requested.insert(agent_id.to_string()) {
            return;
        }
        match self.request(Command::AgentEvents { agent_id: agent_id.to_string() }) {
            Some(id) => {
                self.events_pending.insert(id, agent_id.to_string());
            }
            None => {
                self.events_requested.remove(agent_id);
            }
        }
    }

    fn finish_events_call(&mut self, agent_id: String, response: proto::Response) {
        let stored = response.ok.then(|| serde_json::from_value::<Vec<proto::AgentEvent>>(response.result).ok()).flatten();
        let Some(stored) = stored else {
            // Try again at the next look.
            self.events_requested.remove(&agent_id);
            self.notice = Some(response.error.unwrap_or_else(|| "The sidecar answered without the events of the agent.".into()));
            return;
        };
        let list = self.events.entry(agent_id.clone()).or_default();
        let was_empty = list.is_empty();
        merge_events(list, stored);
        if self.selected.as_deref() == Some(agent_id.as_str()) && !self.agent_focus_pending(&agent_id) && (was_empty || self.near_end(chat_ui::ChatKind::Agent)) {
            self.agent_scroll_for(&agent_id).scroll_to_bottom();
        }
        if self.master().is_some_and(|m| m.id == agent_id) && (was_empty || self.near_end(chat_ui::ChatKind::Master)) {
            self.master_scroll.scroll_to_bottom();
        }
    }

    /// Opens an agent in the detail and loads its events when they were not seen yet.
    fn select_agent(&mut self, agent_id: String) {
        self.request_events(&agent_id);
        let changed = self.selected.as_deref() != Some(agent_id.as_str());
        if changed && let Some(previous) = self.selected.clone() {
            // Its offset is in pixels and is not updated while it is hidden: remember that it was at the end.
            self.scrolls.set_at_end(format!("agent:{previous}"), self.near_end(chat_ui::ChatKind::Agent));
        }
        if !self.agent_focus_pending(&agent_id) {
            *self.agent_focus_seq.borrow_mut() = None;
            let key = format!("agent:{agent_id}");
            let (handle, created) = self.scrolls.handle_new(key.clone());
            if created || (changed && self.scrolls.was_at_end(key)) {
                handle.scroll_to_bottom();
            }
        }
        if changed {
            self.chat.reset_follow(chat_ui::ChatKind::Agent);
        }
        self.selected = Some(agent_id);
    }

    /// The palette asked for a line of this agent's transcript: the list must not jump to the bottom.
    fn agent_focus_pending(&self, agent_id: &str) -> bool {
        self.agent_focus_seq.borrow().as_ref().is_some_and(|(id, _)| id == agent_id)
    }

    fn on_event(&mut self, event: proto::Event, cx: &mut Context<Self>) {
        // Decided on what was known before the event; retracting does not wait for the window.
        let known = notify::Known {
            agents: &self.agents,
            approvals: &self.approvals,
            questions: &self.questions,
            accounts: &self.accounts,
            runs: self.workflows.runs(),
        };
        let plan = notify::decide(&known, &event, &self.notifications, self.notifier.active, &self.cleanup_settings);
        // A question that raised nothing leaves a line saying why (stderr), so a missing notification can be traced.
        if let Some(line) = notify::question_outcome(&known, &event, &self.notifications, self.notifier.active, &plan) {
            eprintln!("metal: notification: {line}");
        }
        self.notifier.apply(plan, cx);
        match event {
            proto::Event::AgentCreated { agent } => {
                // Show the first spawned agent as soon as it exists; Master has its own pane.
                if agent.parent_id.is_some() && self.selected.is_none() {
                    self.selected = Some(agent.id.clone());
                }
                // A new agent's events all arrive as events; there is nothing stored to ask for.
                self.events_requested.insert(agent.id.clone());
                self.upsert_agent(agent);
            }
            proto::Event::AgentUpdated { agent } => {
                self.on_agent_status(&agent, cx);
                self.upsert_agent(agent);
            }
            proto::Event::AgentEvent { entry } => self.on_agent_event(entry, cx),
            proto::Event::ApprovalRequested { approval } | proto::Event::ApprovalResolved { approval } => {
                match self.approvals.iter_mut().find(|a| a.id == approval.id) {
                    Some(existing) => *existing = approval,
                    None => self.approvals.push(approval),
                }
            }
            proto::Event::QuestionAsked { question } | proto::Event::QuestionAnswered { question } => {
                match self.questions.iter_mut().find(|q| q.id == question.id) {
                    Some(existing) => *existing = question,
                    None => self.questions.push(question),
                }
            }
            proto::Event::AccountUpdated { account } => {
                match self.accounts.iter_mut().find(|a| a.name == account.name) {
                    Some(existing) => *existing = account,
                    None => self.accounts.push(account),
                }
            }
            proto::Event::MessageLogged { message } => {
                // Keep the newest message in view only when the user is at the top already.
                let follow_full = is_at_top_of(&self.timeline_scroll);
                let follow_panel = is_at_top_of(&self.scrolls.handle(timeline::PANEL_KEY));
                match self.messages.iter_mut().find(|m| m.seq == message.seq) {
                    Some(existing) => *existing = message,
                    None => self.messages.push(message),
                }
                timeline::trim_messages(&mut self.messages, timeline::MAX_TIMELINE_MESSAGES);
                if follow_full {
                    self.timeline_scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
                }
                if follow_panel {
                    self.scrolls.handle(timeline::PANEL_KEY).set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
                }
            }
            proto::Event::LimitsUpdated { limits, limit_layers } => {
                self.limits = limits;
                self.limit_layers = limit_layers;
            }
            proto::Event::NotificationsUpdated { notifications } => self.notifications = notifications,
            proto::Event::CleanupSettingsUpdated { settings } => self.cleanup_settings = settings,
            proto::Event::McpUpdated { servers } => {
                self.mcp = servers;
                // An error stays until the account is connected or the user tries again.
                let mcp = &self.mcp;
                self.mcp_errors.retain(|(server, account), _| {
                    let connected = account.as_deref().is_some_and(|account| {
                        mcp.iter().find(|s| &s.name == server).and_then(|s| registry::connection_for(s, account)).is_some_and(|c| c.state == proto::McpConnState::Connected)
                    });
                    !connected
                });
            }
            proto::Event::HoldsUpdated { holds } => {
                self.registry.retain_holds(&holds);
                self.holds = holds;
            }
            proto::Event::MemoryUpdated { notes } => self.set_notes(notes),
            proto::Event::ArtifactsUpdated { artifacts } => self.set_artifacts(artifacts),
            proto::Event::ScreenshotsUpdated { screenshots } => self.set_screenshots(screenshots, cx),
            proto::Event::TrashUpdated { trash } => self.set_trash(trash),
            proto::Event::CleanupFinished { id, trigger, mode, trashed, changed, saved_chars, .. } => {
                if trigger == proto::CleanupTrigger::Auto {
                    self.set_auto_cleanup(id, mode, trashed, changed, saved_chars);
                }
            }
            proto::Event::TaskUpdated { task } => self.upsert_task(task),
            proto::Event::TasksRemoved { ids } => self.remove_tasks(&ids),
            proto::Event::ProjectUpdated { default_account } => {
                self.default_account = default_account;
                self.settings_error = None;
            }
            proto::Event::RouterUpdated { .. } => {} // the figure is always 0: nothing waits for an answer any more
            proto::Event::WorktreesUpdated { worktrees } => self.set_worktrees(worktrees),
            proto::Event::UsageUpdated { usage } => {
                // A new run (a new session) starts with an empty Timeline: the sidecar says so by naming it here.
                if figures::run_changed(self.usage.as_ref(), &usage) {
                    self.messages.clear();
                }
                self.usage = Some(figures::merge_usage(self.usage.take(), usage));
            }
            proto::Event::LinesUpdated { lines } => self.lines = Some(lines),
            proto::Event::DiskUpdated { disk } => self.set_disk(Some(disk)),
            proto::Event::WorktreeSetupUpdated { setup } => self.worktree_setup = Some(setup),
            proto::Event::GitUpdated { summary, changed } => {
                self.git = Some(summary);
                self.git_changed(&changed);
            }
            proto::Event::WorkflowsUpdated { workflows } => self.workflows.set_workflows(workflows),
            proto::Event::WorkflowUpdated { run } => self.workflows.upsert_run(run),
            proto::Event::RolesUpdated { roles, role_errors } => {
                self.workflows.set_roles(roles.clone());
                self.apply_roles(roles, role_errors);
            }
            proto::Event::AgentDelta { agent_id, block_id, text } => self.on_delta(agent_id, block_id, text, cx),
            proto::Event::AgentQueue { agent_id, items } => self.chat.set_queue(agent_id, items),
            proto::Event::BackgroundChanged { tasks } => self.background.set_tasks(tasks),
            proto::Event::Log { level, message } => {
                if level != proto::LogLevel::Info {
                    self.notice = Some(message);
                }
            }
        }
    }

    fn upsert_agent(&mut self, agent: proto::AgentInfo) {
        match self.agents.iter_mut().find(|a| a.id == agent.id) {
            Some(existing) => *existing = agent,
            None => self.agents.push(agent),
        }
    }

    // ---- derived state -----------------------------------------------------

    fn master(&self) -> Option<&proto::AgentInfo> {
        shell::current_master(&self.agents, self.current_run())
    }

    /// The run of the session on show (the run panel's title and the graph's): none while there is no Master in view.
    fn run_info(&self) -> Option<shell::RunInfo> {
        self.master().and_then(|_| shell::current_run_info(&self.agents, self.current_run()))
    }

    /// The run the sidecar is in, from the usage figures; `None` before the first of them.
    fn current_run(&self) -> Option<&str> {
        self.usage.as_ref().map(|u| u.run.id.as_str())
    }

    fn selected_agent(&self) -> Option<&proto::AgentInfo> {
        let id = self.selected.as_deref()?;
        self.agents.iter().find(|a| a.id == id)
    }

    fn pending_approvals(&self) -> impl Iterator<Item = &proto::Approval> {
        self.approvals.iter().filter(|a| a.status == ApprovalStatus::Pending)
    }

    /// The holds whose agent still waits; the resolved ones are history.
    fn open_holds(&self) -> impl Iterator<Item = &proto::Hold> {
        self.holds.iter().filter(|h| registry::hold_is_open(h))
    }

    fn pending_questions(&self) -> impl Iterator<Item = &proto::Question> {
        self.questions.iter().filter(|q| q.status == QuestionStatus::Pending)
    }

    /// Everything that waits for the user: approvals, questions, held spawns and workflow gates.
    fn pending_count(&self) -> usize {
        registry::waiting_count(self.pending_approvals().count(), self.pending_questions().count(), self.open_holds().count() + self.workflows.gates_waiting())
    }

    fn project_name(&self) -> String {
        self.project.rsplit('/').find(|s| !s.is_empty()).unwrap_or("No project").to_string()
    }

    // ---- actions -----------------------------------------------------------

    fn send_to_master(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send_composer(chat_ui::ChatKind::Master, false, window, cx);
    }

    fn send_to_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send_composer(chat_ui::ChatKind::Agent, false, window, cx);
    }

    fn answer_question(&mut self, question_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.question_inputs.get(&question_id).cloned() else { return };
        let text = input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.request(Command::QuestionAnswer { question_id, text });
        input.update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn resume_account(&mut self, account: String, cx: &mut Context<Self>) {
        self.request(Command::AccountResume { account });
        cx.notify();
    }

    fn resolve(&mut self, approval_id: String, decision: ApprovalDecision, cx: &mut Context<Self>) {
        self.request(Command::ApprovalResolve { approval_id, decision });
        cx.notify();
    }

    // ---- rendering ---------------------------------------------------------

    /// Opens what a clicked notification is about. Another screen may refuse while an editor holds
    /// unsaved changes; the window is in front either way.
    pub fn open_notification(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = notify::target_of(tag) else { return };
        match target {
            notify::Target::Inbox => {
                self.open_screen(Route::NeedsYou, cx);
            }
            notify::Target::Settings => {
                self.open_screen(Route::Settings, cx);
            }
            notify::Target::Run(run_id) => {
                if self.open_screen(Route::Workflows, cx) && self.workflows.runs().iter().any(|r| r.id == run_id) {
                    self.select_pick(workflows::Pick::Run(run_id), window, cx);
                }
            }
            notify::Target::Master => {
                self.open_screen(Route::Master, cx);
            }
        }
        cx.notify();
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::ui::feedback::begin_frame(window, cx);
        self.sync_question_inputs(window, cx);
        self.sync_screenshot_input(window, cx);
        self.sync_secret_inputs(window, cx);
        self.sync_workflow_inputs(window, cx);
        self.sync_roles(window, cx);
        self.sync_registry(window, cx);
        self.sync_composers(window, cx);
        self.ensure_chat_clock(cx);
        self.sync_code_inputs(window, cx);
        // Keys and menu items reach the window through the focused element; keep one focused.
        if window.focused(cx).is_none() || self.route != self.last_route {
            window.focus(&self.shell.focus, cx);
        }
        self.last_route = self.route;
        self.render_window(window, cx)
    }
}

/// Puts the stored events of an agent in front of the ones that streamed in while the request was on its way.
fn merge_events(list: &mut Vec<proto::AgentEvent>, stored: Vec<proto::AgentEvent>) {
    let last = stored.iter().map(|e| e.seq).max();
    let newer: Vec<proto::AgentEvent> = list.drain(..).filter(|e| last.is_none_or(|last| e.seq > last)).collect();
    *list = stored;
    list.extend(newer);
}

/// The detail's Pause button: "Resume" in its place for a paused agent, otherwise "Pause",
/// enabled while the agent is running, waiting for an approval, queued, held or starting. An
/// idle agent holds no turn to pause, and a closed one is over.
fn pause_button(status: AgentStatus) -> (&'static str, bool) {
    match status {
        AgentStatus::Paused => ("Resume", true),
        AgentStatus::Running | AgentStatus::NeedsApproval | AgentStatus::Queued | AgentStatus::Held | AgentStatus::Starting => ("Pause", true),
        AgentStatus::Idle | AgentStatus::Interrupted | AgentStatus::Done | AgentStatus::Error | AgentStatus::Stopped => ("Pause", false),
    }
}

/// The request behind the button with that label.
fn pause_command(agent_id: String, label: &str) -> Command {
    if label == "Resume" {
        Command::AgentResume { agent_id }
    } else {
        Command::AgentPause { agent_id }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::{merge_events, pause_button, parse_appearance, pause_command};
    use gpui_kit::component::ThemeMode;
    use metal_protocol::AgentStatus;

    #[test]
    fn appearance_override_accepts_only_light_and_dark() {
        assert_eq!(parse_appearance(Some("light")), Some(ThemeMode::Light));
        assert_eq!(parse_appearance(Some("dark")), Some(ThemeMode::Dark));
        assert_eq!(parse_appearance(Some(" Dark ")), Some(ThemeMode::Dark));
        assert_eq!(parse_appearance(Some("")), None);
        assert_eq!(parse_appearance(Some("auto")), None);
        assert_eq!(parse_appearance(None), None);
    }

    #[test]
    fn the_pause_button_follows_the_status() {
        for status in [AgentStatus::Running, AgentStatus::NeedsApproval, AgentStatus::Queued, AgentStatus::Held, AgentStatus::Starting] {
            assert_eq!(pause_button(status), ("Pause", true), "{status:?}");
        }
        assert_eq!(pause_button(AgentStatus::Paused), ("Resume", true));
        for status in [AgentStatus::Idle, AgentStatus::Done, AgentStatus::Error, AgentStatus::Stopped] {
            assert_eq!(pause_button(status), ("Pause", false), "{status:?}");
        }
        assert_eq!(pause_command("a2".into(), "Pause"), metal_protocol::Command::AgentPause { agent_id: "a2".into() });
        assert_eq!(pause_command("a2".into(), "Resume"), metal_protocol::Command::AgentResume { agent_id: "a2".into() });
    }

    fn event(seq: u32) -> metal_protocol::AgentEvent {
        metal_protocol::AgentEvent {
            agent_id: "a7.1".into(),
            seq,
            time: "2026-12-07T14:00:00.000+01:00".into(),
            kind: metal_protocol::EventKind::Assistant,
            text: String::new(),
            tool: None,
            from: None,
            block_id: None,
            call_id: None,
            attachments: vec![],
        }
    }

    #[test]
    fn stored_events_come_first_and_streamed_ones_are_not_doubled() {
        let mut list = vec![event(3), event(4)];
        merge_events(&mut list, vec![event(1), event(2), event(3)]);
        assert_eq!(list.iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 2, 3, 4]);
        let mut list = vec![event(1)];
        merge_events(&mut list, vec![]);
        assert_eq!(list.len(), 1);
    }
}

fn is_at_top_of(handle: &ScrollHandle) -> bool {
    timeline::is_at_top(f32::from(handle.offset().y))
}
