//! The main window: toolbar, source list, agent tree and detail, inbox, timeline, memory, settings, Master chat, status bar.

use std::collections::{HashMap, HashSet};

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, TitleBar,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    tag::Tag,
    text::TextView,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol as proto;
use proto::{AgentStatus, ApprovalDecision, ApprovalStatus, Command, EventKind, QuestionStatus};

use crate::notify;
use crate::resume_time;
use crate::sidecar::Sidecar;

mod graph;
mod memory;
mod registry;
mod registry_edit;
mod roles;
pub(crate) mod settings;
mod timeline;
mod workflows;

/// The blue of the approved design: running agents, the user's messages, primary buttons.
fn accent(cx: &App) -> Hsla {
    if cx.theme().is_dark() { rgb(0x3b8cf5).into() } else { rgb(0x0a64d6).into() }
}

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

/// Applies the forced appearance if there is one, else the system's. Then applies the brand.
pub fn sync_appearance(window: Option<&mut Window>, cx: &mut App) {
    if let Some(forced) = cx.try_global::<AppearanceOverride>().map(|o| o.0) {
        component::Theme::change(forced, window, cx);
    } else {
        component::Theme::sync_system_appearance(window, cx);
    }
    apply_brand(cx);
}

/// Applies the design's accent to the widget theme. Call after every theme change.
pub fn apply_brand(cx: &mut App) {
    let accent = accent(cx);
    let theme = component::Theme::global_mut(cx);
    theme.primary = accent;
    theme.primary_hover = accent.opacity(0.9);
    theme.primary_active = accent.opacity(0.8);
    theme.primary_foreground = white();
    // Buttons read their own tokens, not `primary`.
    theme.button_primary_foreground = white();
    theme.tokens.button_primary = accent.into();
    theme.tokens.button_primary_hover = accent.opacity(0.9).into();
    theme.tokens.button_primary_active = accent.opacity(0.8).into();
    theme.tokens.button_primary_foreground = white().into();
    cx.refresh_windows();
}

/// Markdown with the kit's theme style, except that a code block's top padding is 20 px.
/// The kit gives a block with a language label 28 px, which leaves a large gap above the code.
/// The kit folds this style onto the theme's, so only the padding changes.
pub(crate) fn markdown(id: impl Into<ElementId>, text: impl Into<SharedString>) -> TextView {
    let style = component::text::TextViewStyle::default().code_block(StyleRefinement::default().pt(px(20.)));
    TextView::markdown(id, text).style(style)
}

/// One button of a segmented control. The caller adds `on_click` unless the button is disabled.
fn seg_item(id: impl Into<ElementId>, label: String, active: bool, disabled: bool, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let (on, hover, muted) = (theme.background, theme.list_hover, theme.muted_foreground);
    div()
        .id(id)
        .px_2p5()
        .py_0p5()
        .rounded_md()
        .text_xs()
        .when(active, |d| d.bg(on))
        .when(disabled, |d| d.text_color(muted).opacity(0.6))
        .when(!disabled, |d| d.cursor_pointer().when(!active, |d| d.hover(move |s| s.bg(hover))))
        .child(label)
}

/// The rounded tray around [`seg_item`]s.
fn seg_group(items: Vec<AnyElement>, cx: &App) -> Div {
    h_flex().gap_0p5().p_0p5().rounded_lg().bg(cx.theme().secondary).children(items)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Screen {
    Agents,
    Graph,
    Inbox,
    Timeline,
    Memory,
    Workflows,
    Registry,
    Roles,
    Settings,
}

pub struct AppView {
    sidecar: Option<Sidecar>,
    project: String,
    default_account: Option<String>,
    /// Asks the router refused because of a wait cycle, since the sidecar started.
    wait_cycles_refused: u64,
    /// Request id of the `project.account.set` the Settings screen waits for.
    account_pending: Option<u64>,
    /// The last error of the default-account row.
    settings_error: Option<String>,
    agents: Vec<proto::AgentInfo>,
    events: HashMap<String, Vec<proto::AgentEvent>>,
    approvals: Vec<proto::Approval>,
    questions: Vec<proto::Question>,
    /// One answer box per pending question, by question id. Created in `render`, dropped once the question is no longer pending.
    question_inputs: HashMap<String, Entity<InputState>>,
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
    /// Requests the Registry waits for, by request id.
    mcp_pending: HashMap<u64, registry::McpCall>,
    /// The last error of a Registry action, by server and account (`None`: the whole server).
    mcp_errors: HashMap<(String, Option<String>), String>,
    /// One masked box per missing secret, by server, account and secret name.
    secret_inputs: HashMap<(String, String, String), Entity<InputState>>,
    /// Keeps the Enter handler of each secret box alive.
    secret_subs: HashMap<(String, String, String), Subscription>,
    settings_scope: settings::Scope,
    screen: Screen,
    selected: Option<String>,
    /// The last problem reported by the sidecar, shown in the status bar until the next one.
    notice: Option<String>,
    master_input: Entity<InputState>,
    agent_input: Entity<InputState>,
    master_scroll: ScrollHandle,
    agent_scroll: ScrollHandle,
    /// Groups of closed agents the user has opened in the tree. They start collapsed.
    expanded_groups: Vec<AgentStatus>,
    /// Agents whose events were asked for with `agent.events` (answered or on the way). The events
    /// of an agent from an earlier run are not streamed, so the first look at it requests them.
    events_requested: HashSet<String>,
    /// Request id of each `agent.events` call in flight, with the agent it is for.
    events_pending: HashMap<u64, String>,
    /// Which Mac notifications the user wants.
    notifications: proto::Notifications,
    /// Posts the Mac notifications and knows whether the window is in front.
    notifier: notify::Notifier,
    _subs: Vec<Subscription>,
}

impl AppView {
    pub fn new(project: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let master_input = cx.new(|cx| InputState::new(window, cx).placeholder("Message Master"));
        let agent_input = cx.new(|cx| InputState::new(window, cx).placeholder("Message this agent directly"));
        let subs = vec![
            cx.subscribe_in(&master_input, window, |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.send_to_master(window, cx);
                }
            }),
            cx.subscribe_in(&agent_input, window, |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.send_to_selected(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| sync_appearance(Some(window), cx)),
            cx.observe_window_activation(window, |this, window, cx| this.notifier.window_activity(window.is_window_active(), cx)),
        ];

        let mut notice = None;
        let sidecar = match Sidecar::start() {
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
                    if this.accounts.iter().any(|a| a.checked && a.paused && a.resumes_at.is_some()) || this.workflows.has_running() {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        let notifier = notify::Notifier::new(window.is_window_active(), notify::project_key(&project), crate::windows::folder_name(&project));
        Self {
            sidecar,
            project,
            default_account: None,
            wait_cycles_refused: 0,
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
            mcp_pending: HashMap::new(),
            mcp_errors: HashMap::new(),
            secret_inputs: HashMap::new(),
            secret_subs: HashMap::new(),
            settings_scope: settings::Scope::Global,
            screen: Screen::Agents,
            graph_scope: graph::Scope::Open,
            selected: None,
            notice,
            master_input,
            agent_input,
            master_scroll: ScrollHandle::new(),
            agent_scroll: ScrollHandle::new(),
            // Interrupted agents wait for the user, so their group starts open; the closed ones start collapsed.
            expanded_groups: vec![AgentStatus::Interrupted],
            events_requested: HashSet::new(),
            events_pending: HashMap::new(),
            notifications: proto::Notifications::default(),
            notifier,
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
                if let Some(agent_id) = u64::try_from(response.id).ok().and_then(|id| self.events_pending.remove(&id)) {
                    self.finish_events_call(agent_id, response);
                    cx.notify();
                    return;
                }
                if u64::try_from(response.id).ok().is_some_and(|id| self.account_pending == Some(id)) {
                    self.account_pending = None;
                    self.settings_error = (!response.ok).then(|| response.error.unwrap_or_else(|| "The request failed.".into()));
                    cx.notify();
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
        if !self.has_project {
            self.settings_scope = settings::Scope::Global;
        }
        self.default_account = snapshot.default_account;
        self.wait_cycles_refused = snapshot.wait_cycles_refused;
        self.agents = snapshot.agents;
        self.approvals = snapshot.approvals;
        self.questions = snapshot.questions;
        self.accounts = snapshot.accounts;
        self.messages = snapshot.messages;
        self.mcp = snapshot.mcp;
        self.holds = snapshot.holds;
        self.registry.retain_holds(&self.holds);
        self.limits = snapshot.limits;
        self.limit_layers = snapshot.limit_layers;
        self.notifications = snapshot.notifications;
        self.apply_memory_snapshot(snapshot.notes, snapshot.tasks, snapshot.artifacts, snapshot.worktrees);
        self.workflows.set_roles(snapshot.roles.clone());
        self.apply_role_options(snapshot.role_options);
        self.apply_roles(snapshot.roles, snapshot.role_errors);
        self.workflows.apply_snapshot(snapshot.workflows, snapshot.workflow_runs);
        self.timeline_scroll.scroll_to_bottom();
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
        merge_events(list, stored);
        if self.selected.as_deref() == Some(agent_id.as_str()) {
            self.agent_scroll.scroll_to_bottom();
        }
        if self.master().is_some_and(|m| m.id == agent_id) {
            self.master_scroll.scroll_to_bottom();
        }
    }

    /// Opens an agent in the detail and loads its events when they were not seen yet.
    fn select_agent(&mut self, agent_id: String) {
        self.request_events(&agent_id);
        self.selected = Some(agent_id);
        self.agent_scroll.scroll_to_bottom();
    }

    fn on_event(&mut self, event: proto::Event, cx: &App) {
        // Decided on what was known before the event; retracting does not wait for the window.
        let plan = notify::decide(
            &notify::Known {
                agents: &self.agents,
                approvals: &self.approvals,
                questions: &self.questions,
                accounts: &self.accounts,
                runs: self.workflows.runs(),
            },
            &event,
            &self.notifications,
            self.notifier.active,
        );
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
            proto::Event::AgentUpdated { agent } => self.upsert_agent(agent),
            proto::Event::AgentEvent { entry } => {
                let is_master = self.master().is_some_and(|m| m.id == entry.agent_id);
                let is_selected = self.selected.as_deref() == Some(entry.agent_id.as_str());
                self.events.entry(entry.agent_id.clone()).or_default().push(entry);
                if is_master {
                    self.master_scroll.scroll_to_bottom();
                }
                if is_selected {
                    self.agent_scroll.scroll_to_bottom();
                }
            }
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
                // Keep the list at the bottom only when the user is there already.
                let follow = self.timeline_at_bottom();
                match self.messages.iter_mut().find(|m| m.seq == message.seq) {
                    Some(existing) => *existing = message,
                    None => self.messages.push(message),
                }
                if follow {
                    self.timeline_scroll.scroll_to_bottom();
                }
            }
            proto::Event::LimitsUpdated { limits, limit_layers } => {
                self.limits = limits;
                self.limit_layers = limit_layers;
            }
            proto::Event::NotificationsUpdated { notifications } => self.notifications = notifications,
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
            proto::Event::TaskUpdated { task } => self.upsert_task(task),
            proto::Event::TasksRemoved { ids } => self.remove_tasks(&ids),
            proto::Event::ProjectUpdated { default_account } => {
                self.default_account = default_account;
                self.settings_error = None;
            }
            proto::Event::RouterUpdated { wait_cycles_refused } => self.wait_cycles_refused = wait_cycles_refused,
            proto::Event::WorktreesUpdated { worktrees } => self.set_worktrees(worktrees),
            proto::Event::WorkflowsUpdated { workflows } => self.workflows.set_workflows(workflows),
            proto::Event::WorkflowUpdated { run } => self.workflows.upsert_run(run),
            proto::Event::RolesUpdated { roles, role_errors } => {
                self.workflows.set_roles(roles.clone());
                self.apply_roles(roles, role_errors);
            }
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
        self.agents.iter().rev().find(|a| a.parent_id.is_none())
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

    /// Creates the answer box of every pending question that has none and drops the boxes of the others.
    /// Needs a window, so it runs at the start of `render` rather than when the event arrives.
    fn sync_question_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pending: Vec<String> = self.pending_questions().map(|q| q.id.clone()).collect();
        self.question_inputs.retain(|id, _| pending.contains(id));
        self.question_subs.retain(|id, _| pending.contains(id));
        for id in pending {
            if self.question_inputs.contains_key(&id) {
                continue;
            }
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Your answer"));
            let question_id = id.clone();
            let sub = cx.subscribe_in(&input, window, move |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.answer_question(question_id.clone(), window, cx);
                }
            });
            self.question_inputs.insert(id.clone(), input);
            self.question_subs.insert(id, sub);
        }
    }

    /// Agents in tree order: each agent is followed by the agents it started.
    /// `closed` picks the trees whose top agent has that status; `None` picks the open ones that are not interrupted.
    fn tree(&self, closed: Option<AgentStatus>) -> Vec<&proto::AgentInfo> {
        agent_tree(&self.agents, closed)
    }

    fn project_name(&self) -> String {
        self.project.rsplit('/').find(|s| !s.is_empty()).unwrap_or("No project").to_string()
    }

    // ---- actions -----------------------------------------------------------

    fn send_to_master(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.master_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.request(Command::MasterSend { text });
        self.master_input.update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn send_to_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.agent_input.read(cx).value().trim().to_string();
        let Some(agent) = self.selected_agent() else { return };
        if text.is_empty() || !agent.status.is_open() {
            return;
        }
        let agent_id = agent.id.clone();
        self.request(Command::AgentSend { agent_id, text });
        self.agent_input.update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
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

    fn status_color(status: AgentStatus, cx: &App) -> Hsla {
        let theme = cx.theme();
        match status {
            AgentStatus::Starting | AgentStatus::Running => accent(cx),
            AgentStatus::NeedsApproval | AgentStatus::Held => theme.warning,
            AgentStatus::Error => theme.danger,
            AgentStatus::Queued | AgentStatus::Paused | AgentStatus::Interrupted | AgentStatus::Idle | AgentStatus::Done | AgentStatus::Stopped => theme.muted_foreground,
        }
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let (title, subtitle) = match self.screen {
            Screen::Agents => ("Agents", agents_subtitle(&self.agents)),
            Screen::Graph => ("Agent graph", "Who spawned whom, and who is talking".to_string()),
            Screen::Inbox => ("Inbox", "Approvals, questions, held spawns and gates".to_string()),
            Screen::Registry => ("Registry", "MCP servers, checked per account".to_string()),
            Screen::Timeline => ("Timeline", "Who wrote to whom in this run".to_string()),
            Screen::Memory => ("Memory", "Notes, tasks, artifacts and worktrees of this project".to_string()),
            Screen::Workflows => ("Workflows", "Runs and the library of workflow files".to_string()),
            Screen::Roles => ("Roles", self.roles_subtitle()),
            Screen::Settings => ("Settings", "Accounts, usage and limits".to_string()),
        };
        // The bar grows past its usual height when the controls do not fit one line and wrap.
        TitleBar::new().h_auto().min_h(px(34.)).child(
            h_flex()
                .flex_1()
                .min_w_0()
                .flex_wrap()
                .gap_x_3()
                .gap_y_1()
                .py_1()
                .items_center()
                .child(div().flex_shrink_0().whitespace_nowrap().font_weight(FontWeight::SEMIBOLD).child(self.project_name()))
                .when_some(self.default_account.clone(), |row, account| row.child(Tag::secondary().small().child(account)))
                .child(div().flex_shrink_0().whitespace_nowrap().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(div().flex_shrink_0().whitespace_nowrap().text_xs().text_color(muted).child(subtitle))
                .when(self.screen == Screen::Graph, |row| row.child(self.render_graph_scope(cx)))
                .when(self.screen == Screen::Timeline, |row| row.child(self.render_timeline_filter(cx)))
                .when(self.screen == Screen::Memory, |row| row.child(self.render_memory_tabs(cx)))
                .when(self.screen == Screen::Roles, |row| row.child(self.render_roles_actions(cx)))
                .when(self.screen == Screen::Settings, |row| row.child(self.render_settings_scope(cx))),
        )
    }

    fn render_nav_item(&self, id: &'static str, label: &'static str, screen: Screen, badge: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (active, hover, warning) = (theme.list_active, theme.list_hover, theme.warning);
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_between()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .when(self.screen == screen, |d| d.bg(active))
            .hover(move |s| s.bg(hover))
            .child(label)
            .when(badge > 0, |d| d.child(div().text_xs().text_color(warning).child(badge.to_string())))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_screen(screen, cx)))
    }

    /// Shows a screen from the source list. Roles asks first when its editor holds unsaved changes.
    fn open_screen(&mut self, screen: Screen, cx: &mut Context<Self>) {
        if !self.roles_may_leave_for(screen, cx) || !self.workflows_may_leave_for(screen, cx) || !self.registry_may_leave_for(screen, cx) {
            cx.notify();
            return;
        }
        let opened_memory = screen == Screen::Memory && self.screen != Screen::Memory;
        self.set_screen(screen);
        if opened_memory {
            self.memory_opened();
        }
        if screen == Screen::Timeline {
            self.timeline_scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    /// Opens what a clicked notification is about. Another screen may refuse while an editor holds
    /// unsaved changes; the window is in front either way.
    pub fn open_notification(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = notify::target_of(tag) else { return };
        match target {
            notify::Target::Inbox => self.open_screen(Screen::Inbox, cx),
            notify::Target::Settings => self.open_screen(Screen::Settings, cx),
            notify::Target::Run(run_id) => {
                self.open_screen(Screen::Workflows, cx);
                if self.screen == Screen::Workflows && self.workflows.runs().iter().any(|r| r.id == run_id) {
                    self.select_pick(workflows::Pick::Run(run_id), window, cx);
                }
            }
            notify::Target::Master => {
                self.open_screen(Screen::Agents, cx);
                if self.screen == Screen::Agents {
                    if let Some(master) = self.master().map(|m| m.id.clone()) {
                        self.select_agent(master);
                    }
                }
            }
        }
        cx.notify();
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (bg, border, muted) = (theme.sidebar, theme.sidebar_border, theme.muted_foreground);
        let pending = self.pending_count();
        v_flex()
            .w(px(200.))
            .flex_none()
            .h_full()
            .p_2()
            .gap_1()
            .bg(bg)
            .border_r_1()
            .border_color(border)
            .child(div().px_2().pt_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("Run"))
            .child(self.render_nav_item("nav-agents", "Agents", Screen::Agents, 0, cx))
            .child(self.render_nav_item("nav-graph", "Graph", Screen::Graph, 0, cx))
            .child(self.render_nav_item("nav-inbox", "Inbox", Screen::Inbox, pending, cx))
            .child(self.render_nav_item("nav-timeline", "Timeline", Screen::Timeline, 0, cx))
            .child(div().px_2().pt_2().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("Knowledge"))
            .child(self.render_nav_item("nav-memory", "Memory", Screen::Memory, 0, cx))
            .child(self.render_nav_item("nav-workflows", "Workflows", Screen::Workflows, self.workflows.badge_count(), cx))
            .child(div().px_2().pt_2().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("Configure"))
            .child(self.render_nav_item("nav-roles", "Roles", Screen::Roles, 0, cx))
            .child(self.render_nav_item("nav-registry", "Registry", Screen::Registry, 0, cx))
            .child(self.render_nav_item("nav-settings", "Settings", Screen::Settings, 0, cx))
            .child(div().flex_1())
            .child(div().px_2().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("Project"))
            .child(div().px_2().pb_1().text_sm().child(self.project_name()))
    }

    fn render_tree(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted, active, hover) = (theme.border, theme.muted_foreground, theme.list_active, theme.list_hover);
        let now = resume_time::now_epoch();
        let row = |agent: &proto::AgentInfo, show_created: bool| {
                let color = Self::status_color(agent.status, cx);
                let id = agent.id.clone();
                let selected = self.selected.as_deref() == Some(agent.id.as_str());
                // The creation time tells two rows of the same name apart (every Master of an earlier run is "Master").
                let created = show_created.then(|| created_label(agent.created_at.as_deref(), now)).flatten();
                div()
                    .id(SharedString::from(format!("agent-{}", agent.id)))
                    .pl(px(8. + 18. * agent.depth as f32))
                    .pr_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .when(selected, |d| d.bg(active))
                    .hover(move |s| s.bg(hover))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().size(px(8.)).flex_none().rounded_full().bg(color))
                            .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(agent.name.clone()))
                            .when_some(created, |row, created| row.child(div().flex_none().text_xs().text_color(muted).child(created)))
                            .child(div().flex_none().text_xs().text_color(color).child(agent.status.label())),
                    )
                    .child(div().pl_4().text_xs().text_color(muted).truncate().child(agent.now.clone()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.select_agent(id.clone());
                        cx.notify();
                    }))
                    .into_any_element()
        };
        let rows: Vec<AnyElement> = self.tree(None).into_iter().map(|a| row(a, false)).collect();
        // Interrupted runs, then closed ones, one collapsible group per outcome.
        let mut groups: Vec<AnyElement> = Vec::new();
        for (status, title) in [
            (AgentStatus::Interrupted, "Interrupted"),
            (AgentStatus::Done, "Finished"),
            (AgentStatus::Stopped, "Stopped"),
            (AgentStatus::Error, "Failed"),
        ] {
            let agents = self.tree(Some(status));
            if agents.is_empty() {
                continue;
            }
            let open = self.expanded_groups.contains(&status);
            let runs = agents.iter().filter(|a| a.parent_id.is_none()).count();
            groups.push(
                h_flex()
                    .id(title)
                    .gap_1()
                    .mt_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).small().flex_none())
                    .child(div().flex_1().child(title))
                    .child(runs.to_string())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        match this.expanded_groups.iter().position(|s| *s == status) {
                            Some(ix) => drop(this.expanded_groups.remove(ix)),
                            None => this.expanded_groups.push(status),
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if open {
                groups.extend(agents.into_iter().map(|a| row(a, a.parent_id.is_none())));
            }
        }
        let empty = rows.is_empty() && groups.is_empty();
        v_flex()
            .w(px(290.))
            .flex_none()
            .h_full()
            .border_r_1()
            .border_color(border)
            .child(div().px_3().pt_3().pb_1().font_weight(FontWeight::SEMIBOLD).child("Agents"))
            .child(
                div()
                    .id("tree")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_1()
                    .children(rows)
                    .children(groups)
                    .when(empty, |d| d.child(div().px_2().py_2().text_sm().text_color(muted).child("No agents yet. Send Master a message to start."))),
            )
    }

    fn render_field(label: &'static str, value: String, muted: Hsla) -> impl IntoElement {
        v_flex()
            .flex_1()
            .min_w_0()
            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(label))
            .child(div().text_sm().child(value))
    }

    /// Like [`Self::render_field`] for a path: one line, the start cut off so the end stays visible,
    /// the whole path in a tooltip.
    fn render_path_field(label: &'static str, path: String, muted: Hsla) -> impl IntoElement {
        let shown = elide_start(&path, PATH_CHARS);
        v_flex()
            .flex_1()
            .min_w_0()
            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(label))
            .child(
                div()
                    .id("working-folder")
                    .text_sm()
                    .whitespace_nowrap()
                    .truncate()
                    .child(shown)
                    .tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx)),
            )
    }

    fn render_event(entry: &proto::AgentEvent, ix: usize, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let (label, color) = match entry.kind {
            EventKind::User => ("message", accent(cx)),
            EventKind::Assistant => ("says", theme.foreground),
            EventKind::Tool => ("tool", theme.muted_foreground),
            EventKind::ToolResult => ("result", theme.muted_foreground),
            EventKind::System => ("system", theme.muted_foreground),
            EventKind::Result => ("turn", theme.muted_foreground),
            EventKind::Error => ("error", theme.danger),
        };
        let time = resume_time::clock(&entry.time);
        let text = match &entry.from {
            Some(from) => format!("{from}: {}", entry.text),
            None => entry.text.clone(),
        };
        h_flex()
            .id(("event", ix))
            .gap_2()
            .items_start()
            .py_1()
            .child(div().w(px(40.)).flex_none().text_xs().text_color(theme.muted_foreground).child(time))
            .child(div().w(px(52.)).flex_none().text_xs().text_color(color).child(label))
            .child(div().flex_1().min_w_0().overflow_hidden().text_sm().map(|d| match entry.kind {
                EventKind::Assistant | EventKind::User => d.child(markdown(("event-md", ix), text)),
                _ => d.child(text),
            }))
            .into_any_element()
    }

    fn render_approval_actions(&self, approval: &proto::Approval, prefix: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |label: &'static str, decision: ApprovalDecision, cx: &mut Context<Self>| {
            let id = approval.id.clone();
            Button::new(SharedString::from(format!("{prefix}-{label}-{}", approval.id)))
                .small()
                .label(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.resolve(id.clone(), decision, cx)))
        };
        h_flex()
            .gap_2()
            .child(button("Allow once", ApprovalDecision::Allow, cx).primary())
            .child(button("Always for role", ApprovalDecision::AllowAlways, cx))
            .child(button("Deny", ApprovalDecision::Deny, cx))
    }

    /// The answer box and button of a pending question.
    fn render_question_actions(&self, question: &proto::Question, prefix: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let id = question.id.clone();
        h_flex()
            .gap_2()
            .when_some(self.question_inputs.get(&question.id), |row, input| row.child(div().flex_1().child(Input::new(input))))
            .child(
                Button::new(SharedString::from(format!("{prefix}-answer-{}", question.id)))
                    .primary()
                    .small()
                    .label("Answer")
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.answer_question(id.clone(), window, cx))),
            )
    }

    /// The buttons of a hold: connect now when the sign-in is missing, start the agent without the
    /// server, stop the spawn, and a way to the Registry.
    fn render_hold_actions(&self, hold: &proto::Hold, prefix: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let (server, account) = (hold.server.clone(), hold.account.clone());
        let can_connect = registry::hold_can_connect(hold, &self.mcp);
        let (skip_hold, skip_agent) = (hold.id.clone(), hold.agent_id.clone());
        let (cancel_hold, cancel_agent) = (hold.id.clone(), hold.agent_id.clone());
        h_flex()
            .gap_2()
            .flex_wrap()
            .when(can_connect, |row| {
                row.child(
                    Button::new(SharedString::from(format!("{prefix}-hold-connect-{}", hold.id)))
                        .primary()
                        .small()
                        .label("Connect now")
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.connect_mcp(&server, &account, cx))),
                )
            })
            .child(
                Button::new(SharedString::from(format!("{prefix}-hold-skip-{}", hold.id)))
                    .small()
                    .label("Start without it")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.skip_hold(&skip_hold, &skip_agent, cx))),
            )
            .child(
                Button::new(SharedString::from(format!("{prefix}-hold-cancel-{}", hold.id)))
                    .small()
                    .label("Cancel spawn")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.cancel_hold(&cancel_hold, &cancel_agent, cx))),
            )
            .child({
                let server = hold.server.clone();
                Button::new(SharedString::from(format!("{prefix}-hold-registry-{}", hold.id)))
                    .small()
                    .label("Open Registry")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.mcp_selected = Some(server.clone());
                        this.set_screen(Screen::Registry);
                        cx.notify();
                    }))
            })
    }

    /// The error of a hold button, under the card.
    fn render_hold_error(&self, hold: &proto::Hold, cx: &App) -> Option<Div> {
        self.hold_error(hold).map(|error| div().text_xs().text_color(cx.theme().danger).child(error))
    }

    fn render_detail(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, warning) = (theme.border, theme.muted_foreground, theme.warning);
        let Some(agent) = self.selected_agent() else {
            return div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .justify_center()
                .px_4()
                .text_color(muted)
                .child(div().w_full().min_w_0().text_center().child("Select an agent to see what it is doing."))
                .into_any_element();
        };
        let color = Self::status_color(agent.status, cx);
        let open = agent.status.is_open();
        let events: Vec<AnyElement> = self
            .events
            .get(&agent.id)
            .map(|list| list.iter().enumerate().map(|(ix, e)| Self::render_event(e, ix, cx)).collect())
            .unwrap_or_default();
        let approval = self.pending_approvals().find(|a| a.agent_id == agent.id).cloned();
        let question = self.pending_questions().find(|q| q.agent_id == agent.id).cloned();
        let hold = self.open_holds().find(|h| h.agent_id == agent.id).cloned();
        let interrupted = agent.status == AgentStatus::Interrupted;
        let (interrupt_id, stop_id, pause_id, resume_id) = (agent.id.clone(), agent.id.clone(), agent.id.clone(), agent.id.clone());
        let (pause_label, pause_enabled) = pause_button(agent.status);
        let parent = agent
            .parent_id
            .as_ref()
            .and_then(|id| self.agents.iter().find(|a| &a.id == id))
            .map(|a| a.name.clone())
            .unwrap_or_else(|| "you".into());
        let model = match &agent.effort {
            Some(effort) => format!("{} · {effort} effort", agent.model),
            None => agent.model.clone(),
        };

        v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .child(
                v_flex()
                    .p_3()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(agent.name.clone()))
                            .child(div().text_sm().text_color(color).child(agent.status.label()))
                            .child(div().flex_1())
                            // An interrupted agent has no session: it can be resumed or stopped, not paused or interrupted.
                            .when(interrupted, |row| {
                                row.child(Button::new("resume").primary().small().label("Resume").on_click(cx.listener(
                                    move |this, _: &ClickEvent, _, cx| {
                                        this.request(Command::AgentResume { agent_id: resume_id.clone() });
                                        cx.notify();
                                    },
                                )))
                            })
                            .when(!interrupted, |row| {
                                row.child(Button::new("pause").small().label(pause_label).disabled(!pause_enabled).on_click(cx.listener(
                                    move |this, _: &ClickEvent, _, cx| {
                                        let agent_id = pause_id.clone();
                                        this.request(pause_command(agent_id, pause_label));
                                        cx.notify();
                                    },
                                )))
                                .child(
                                    Button::new("interrupt").small().label("Interrupt").disabled(agent.status != AgentStatus::Running).on_click(
                                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                                            this.request(Command::AgentInterrupt { agent_id: interrupt_id.clone() });
                                            cx.notify();
                                        }),
                                    ),
                                )
                            })
                            .child(Button::new("stop").small().label("Stop").disabled(!open).on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| {
                                    this.request(Command::AgentStop { agent_id: stop_id.clone() });
                                    cx.notify();
                                },
                            ))),
                    )
                    .when(interrupted, |col| col.child(div().text_sm().text_color(muted).child("Interrupted when the app closed.")))
                    .child(
                        v_flex()
                            .gap_2()
                            .p_3()
                            .rounded_lg()
                            .border_1()
                            .border_color(border)
                            .child(
                                h_flex()
                                    .gap_3()
                                    .child(Self::render_field("Role", agent.role.clone(), muted))
                                    .child(Self::render_field("Spawned by", parent, muted))
                                    .child(Self::render_field("Account", agent.account.clone(), muted)),
                            )
                            .child(
                                h_flex()
                                    .gap_3()
                                    .child(Self::render_field("Model", model, muted))
                                    .child(Self::render_path_field("Working folder", agent.cwd.clone(), muted))
                                    .child(Self::render_field("Depth", agent.depth.to_string(), muted)),
                            )
                            .when_some(agent.branch.clone(), |card, branch| {
                                card.child(h_flex().gap_3().child(Self::render_field("Branch", branch, muted)))
                            })
                            .when_some(workflows::agent_workflow_line(agent, self.workflows.runs()), |card, line| {
                                card.child(div().min_w_0().text_sm().child(line))
                            }),
                    )
                    // A long task must not push the activity and the message box out of the window.
                    .child(div().truncate().child(Self::render_field("Tools", agent.tools.join(", "), muted)))
                    .child(
                        v_flex()
                            .gap_1()
                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("Task"))
                            .child(
                                div()
                                    .id("task")
                                    .max_h(px(110.))
                                    .overflow_y_scroll()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(border)
                                    .text_sm()
                                    .child(markdown("task-md", agent.task.clone())),
                            ),
                    ),
            )
            .child(div().px_3().pb_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("Activity"))
            .child(
                div()
                    .id("activity")
                    .flex_1()
                    .min_h(px(120.))
                    .overflow_y_scroll()
                    .track_scroll(&self.agent_scroll)
                    .px_3()
                    .pt_1()
                    .children(events),
            )
            .when_some(approval, |col, approval| {
                col.child(
                    v_flex()
                        .mx_3()
                        .mb_2()
                        .p_3()
                        .gap_2()
                        .rounded_lg()
                        .border_1()
                        .border_color(warning)
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(warning).child("Waiting for your approval"))
                        .child(div().text_sm().child(approval.summary.clone()))
                        .child(div().text_sm().text_color(muted).child(approval.reason.clone()))
                        .child(self.render_approval_actions(&approval, "detail", cx)),
                )
            })
            .when_some(question, |col, question| {
                col.child(
                    v_flex()
                        .mx_3()
                        .mb_2()
                        .p_3()
                        .gap_2()
                        .rounded_lg()
                        .border_1()
                        .border_color(warning)
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(warning).child("Waiting for your answer"))
                        .child(div().text_sm().child(markdown(SharedString::from(format!("detail-question-md-{}", question.id)), question.text.clone())))
                        .child(self.render_question_actions(&question, "detail", cx)),
                )
            })
            .when_some(hold, |col, hold| {
                col.child(
                    v_flex()
                        .mx_3()
                        .mb_2()
                        .p_3()
                        .gap_2()
                        .rounded_lg()
                        .border_1()
                        .border_color(warning)
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(warning).child("Held until an MCP server connects"))
                        .child(div().text_sm().text_color(muted).child(hold.reason.clone()))
                        .child(self.render_hold_actions(&hold, "detail", cx))
                        .when_some(self.render_hold_error(&hold, cx), |col, error| col.child(error)),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .p_3()
                    .border_t_1()
                    .border_color(border)
                    .child(div().flex_1().child(Input::new(&self.agent_input).disabled(!open)))
                    .child(Button::new("send-agent").primary().small().label("Send").disabled(!open).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| this.send_to_selected(window, cx),
                    ))),
            )
            .into_any_element()
    }

    fn render_inbox(&self, cx: &mut Context<Self>) -> AnyElement {
        enum Waiting<'a> {
            Approval(&'a proto::Approval),
            Question(&'a proto::Question),
            Hold(&'a proto::Hold),
            Gate(&'a proto::WorkflowRun, &'a proto::StepRun),
        }
        let theme = cx.theme();
        let (border, muted, warning) = (theme.border, theme.muted_foreground, theme.warning);
        // Approvals and questions in one list, oldest first. The sort is stable, so equal times keep their arrival order.
        let mut pending: Vec<(&str, Waiting)> = self
            .pending_approvals()
            .map(|a| (a.time.as_str(), Waiting::Approval(a)))
            .chain(self.pending_questions().map(|q| (q.time.as_str(), Waiting::Question(q))))
            .chain(self.open_holds().map(|h| (h.time.as_str(), Waiting::Hold(h))))
            .chain(workflows::waiting_gates(self.workflows.runs()).into_iter().map(|(r, s)| (s.started_at.as_deref().unwrap_or(r.started_at.as_str()), Waiting::Gate(r, s))))
            .collect();
        pending.sort_by(|a, b| a.0.cmp(b.0));
        let open_agent = |id: String, agent_id: String, cx: &mut Context<Self>| {
            Button::new(SharedString::from(format!("open-{id}"))).small().ghost().label("Open agent").on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.select_agent(agent_id.clone());
                    this.set_screen(Screen::Agents);
                    cx.notify();
                },
            ))
        };
        let cards: Vec<AnyElement> = pending
            .iter()
            .map(|(_, item)| match item {
                Waiting::Approval(approval) => v_flex()
                    .p_3()
                    .gap_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().text_xs().text_color(warning).child("Approval"))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(approval.agent_name.clone())),
                    )
                    .child(div().child(approval.summary.clone()))
                    .child(div().text_sm().text_color(muted).child(approval.reason.clone()))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(self.render_approval_actions(approval, "inbox", cx))
                            .child(div().flex_1())
                            .child(open_agent(approval.id.clone(), approval.agent_id.clone(), cx)),
                    )
                    .into_any_element(),
                Waiting::Question(question) => v_flex()
                    .p_3()
                    .gap_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().text_xs().text_color(warning).child("Question"))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(question.agent_name.clone()))
                            .child(div().text_xs().text_color(muted).child(question.time.get(11..16).unwrap_or(&question.time).to_string())),
                    )
                    .child(div().child(markdown(SharedString::from(format!("inbox-question-md-{}", question.id)), question.text.clone())))
                    .child(self.render_question_actions(question, "inbox", cx))
                    .child(h_flex().child(div().flex_1()).child(open_agent(question.id.clone(), question.agent_id.clone(), cx)))
                    .into_any_element(),
                Waiting::Gate(run, step) => self.render_gate_card(run, step, cx),
                Waiting::Hold(hold) => v_flex()
                    .p_3()
                    .gap_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().text_xs().text_color(warning).child("Held spawn"))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(hold.agent_name.clone()))
                            .child(div().text_xs().text_color(muted).child(resume_time::clock(&hold.time))),
                    )
                    .child(div().child(hold.reason.clone()))
                    .child(div().text_sm().text_color(muted).child("Checked before start, so the agent has not begun its task."))
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .items_start()
                            .child(self.render_hold_actions(hold, "inbox", cx))
                            .child(div().flex_1())
                            .child(open_agent(hold.id.clone(), hold.agent_id.clone(), cx)),
                    )
                    .when_some(self.render_hold_error(hold, cx), |col, error| col.child(error))
                    .into_any_element(),
            })
            .collect();

        // Resolved approvals and questions, newest first.
        let mut resolved: Vec<(&str, String, Option<&'static str>)> = Vec::new();
        for a in self.approvals.iter().filter(|a| a.status != ApprovalStatus::Pending) {
            resolved.push((a.time.as_str(), resolved_approval_line(a), resolved_approval_reason(a.status)));
        }
        for q in self.questions.iter().filter(|q| q.status != QuestionStatus::Pending) {
            let line = match (&q.status, &q.answer) {
                (QuestionStatus::Answered, Some(answer)) => format!("Answered {}: {} \u{2192} {answer}", q.agent_name, q.text),
                (QuestionStatus::Answered, None) => format!("Answered {}: {}", q.agent_name, q.text),
                _ => format!("Expired {}: {}", q.agent_name, q.text),
            };
            resolved.push((q.time.as_str(), line, None));
        }
        for h in self.holds.iter().filter(|h| !registry::hold_is_open(h)) {
            resolved.push((h.resolved_at.as_deref().unwrap_or(h.time.as_str()), registry::resolved_hold_line(h), None));
        }
        resolved.reverse();
        resolved.sort_by(|a, b| b.0.cmp(a.0));
        let history: Vec<AnyElement> = resolved
            .into_iter()
            .take(20)
            .map(|(_, line, reason)| {
                v_flex()
                    .child(div().text_sm().text_color(muted).truncate().child(line))
                    .when_some(reason, |col, reason| col.child(div().text_xs().text_color(muted).truncate().child(reason)))
                    .into_any_element()
            })
            .collect();
        let empty = cards.is_empty();
        div()
            .id("inbox")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .p_4()
            .child(
                v_flex()
                    .gap_3()
                    .child(div().text_color(muted).child("The asking agent waits. The others keep working."))
                    .children(cards)
                    .when(empty, |col| {
                        col.child(div().p_4().rounded_lg().border_1().border_color(border).text_color(muted).child("Nothing is waiting for you."))
                    })
                    .when(!history.is_empty(), |col| {
                        col.child(div().pt_2().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("Resolved")).children(history)
                    }),
            )
            .into_any_element()
    }

    fn render_master(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (bg, border, muted, info, card) = (theme.sidebar, theme.sidebar_border, theme.muted_foreground, accent(cx), theme.background);
        let master = self.master();
        let status = master.map(|m| m.status);
        let now = master.map(|m| m.now.clone()).unwrap_or_else(|| "not started".into());
        let bubbles: Vec<AnyElement> = master
            .and_then(|m| self.events.get(&m.id))
            .map(|list| {
                list.iter()
                    .enumerate()
                    .filter_map(|(ix, e)| match e.kind {
                        EventKind::User => Some(
                            h_flex()
                                .id(("m", ix))
                                .justify_end()
                                .child(div().max_w(px(250.)).px_3().py_1().rounded_xl().bg(info).text_color(white()).text_sm().child(e.text.clone()))
                                .into_any_element(),
                        ),
                        EventKind::Assistant => Some(
                            h_flex()
                                .id(("m", ix))
                                .child(div().max_w(px(270.)).px_3().py_1().rounded_xl().bg(card).border_1().border_color(border).text_sm().child(markdown(("m-md", ix), e.text.clone())))
                                .into_any_element(),
                        ),
                        EventKind::Tool => Some(div().id(("m", ix)).px_1().text_xs().text_color(muted).truncate().child(e.text.clone()).into_any_element()),
                        EventKind::Error => Some(div().id(("m", ix)).px_1().text_xs().text_color(cx.theme().danger).child(e.text.clone()).into_any_element()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let empty = bubbles.is_empty();
        let dot = status.map(|s| Self::status_color(s, cx)).unwrap_or(muted);
        v_flex()
            .w(px(320.))
            .flex_none()
            .h_full()
            .bg(bg)
            .border_l_1()
            .border_color(border)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(border)
                    .child(div().size(px(8.)).flex_none().rounded_full().bg(dot))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Master"))
                    .child(div().flex_1().min_w_0().truncate().text_xs().text_color(muted).child(now)),
            )
            .child(
                div()
                    .id("master-chat")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.master_scroll)
                    .p_3()
                    .child(v_flex().gap_2().children(bubbles).when(empty, |col| {
                        col.child(div().text_sm().text_color(muted).child("Tell Master what you want done. It starts other agents when the work needs them."))
                    })),
            )
            .when(status == Some(AgentStatus::Interrupted), |col| {
                col.child(
                    div()
                        .px_3()
                        .py_1()
                        .border_t_1()
                        .border_color(border)
                        .text_xs()
                        .text_color(muted)
                        .child("Interrupted when the app closed. Send a message to continue."),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .p_3()
                    .border_t_1()
                    .border_color(border)
                    .child(div().flex_1().child(Input::new(&self.master_input)))
                    .child(
                        Button::new("send-master")
                            .primary()
                            .small()
                            .label("Send")
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.send_to_master(window, cx))),
                    ),
            )
    }

    fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (bg, border, muted, warning, danger) = (theme.title_bar, theme.border, theme.muted_foreground, theme.warning, theme.danger);
        let running = self.agents.iter().filter(|a| matches!(a.status, AgentStatus::Running | AgentStatus::Starting)).count();
        let pending = self.pending_count();
        let usage: Vec<AnyElement> = self
            .accounts
            .iter()
            .filter(|a| a.checked)
            .map(|a| {
                if a.paused {
                    // "personal paused · <reason> · resumes in 2 h 15 min", the exact time in a tooltip.
                    let mut text = format!("{} paused", a.name);
                    if a.queued > 0 {
                        text.push_str(&format!(" · {} queued", a.queued));
                    }
                    if let Some(reason) = &a.pause_reason {
                        text.push_str(&format!(" · {reason}"));
                    }
                    let countdown = a.resumes_at.as_deref().and_then(|t| resume_time::describe(t, resume_time::now_epoch()));
                    let account = a.name.clone();
                    return h_flex()
                        .gap_2()
                        .items_center()
                        .min_w_0()
                        .child(div().min_w_0().max_w(px(520.)).truncate().text_color(warning).child(text))
                        .when_some(countdown, |row, (countdown, exact)| {
                            row.child(
                                h_flex()
                                    .flex_none()
                                    .gap_1()
                                    .text_color(warning)
                                    .child("·")
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("resumes-{}", a.name)))
                                            .child(countdown)
                                            .tooltip(move |window, cx| Tooltip::new(exact.clone()).build(window, cx)),
                                    ),
                            )
                        })
                        .child(
                            Button::new(SharedString::from(format!("resume-{}", a.name)))
                                .xsmall()
                                .label("Resume")
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.resume_account(account.clone(), cx))),
                        )
                        .into_any_element();
                }
                let session = a.usage.iter().find(|u| u.kind == "session").map(|u| format!("{:.0}%", u.percent));
                let text = match (&a.problem, session) {
                    (Some(problem), _) => format!("{}: blocked, {problem}", a.name),
                    (None, Some(pct)) => format!("{} {pct}", a.name),
                    (None, None) => a.name.clone(),
                };
                let text = if a.queued > 0 { format!("{text} · {} running · {} queued", a.active, a.queued) } else { text };
                div().text_color(if a.ok { muted } else { danger }).child(text).into_any_element()
            })
            .collect();
        let billing = billing_text(&self.accounts);
        h_flex()
            .h(px(26.))
            .flex_none()
            .px_3()
            .gap_4()
            .items_center()
            .text_xs()
            .bg(bg)
            .border_t_1()
            .border_color(border)
            .child(div().text_color(muted).child(format!("{running} running")))
            .when(pending > 0, |row| {
                row.child(
                    div()
                        .id("status-inbox")
                        .cursor_pointer()
                        .text_color(warning)
                        .child(format!("{pending} need you"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.set_screen(Screen::Inbox);
                            cx.notify();
                        })),
                )
            })
            .when_some(self.notice.clone(), |row, notice| row.child(div().flex_1().min_w_0().truncate().text_color(danger).child(notice)))
            .child(div().flex_1())
            .children(usage)
            .child(div().text_color(muted).child(billing))
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_question_inputs(window, cx);
        self.sync_secret_inputs(window, cx);
        self.sync_workflow_inputs(window, cx);
        self.sync_roles(window, cx);
        self.sync_registry(window, cx);
        let background = cx.theme().background;
        let foreground = cx.theme().foreground;
        let center = match self.screen {
            Screen::Agents => h_flex().flex_1().min_w_0().min_h_0().h_full().child(self.render_tree(cx)).child(self.render_detail(cx)).into_any_element(),
            Screen::Graph => self.render_graph(cx),
            Screen::Inbox => self.render_inbox(cx),
            Screen::Timeline => self.render_timeline(cx),
            Screen::Memory => {
                let size = window.viewport_size();
                self.render_memory(f32::from(size.width), f32::from(size.height), cx)
            }
            Screen::Workflows => {
                let size = window.viewport_size();
                self.render_workflows(f32::from(size.width), f32::from(size.height), cx)
            },
            Screen::Registry => self.render_registry(f32::from(window.viewport_size().width), cx),
            Screen::Roles => {
                let size = window.viewport_size();
                self.render_roles(f32::from(size.width), f32::from(size.height), cx)
            }
            Screen::Settings => self.render_settings(cx),
        };
        v_flex()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .child(self.render_toolbar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(self.render_sidebar(cx))
                    .child(center)
                    .child(self.render_master(cx)),
            )
            .child(self.render_status_bar(cx))
    }
}

/// How many characters of a path the agent detail shows.
const PATH_CHARS: usize = 26;

/// `path` cut to `max` characters by dropping the start, which is replaced by an ellipsis.
fn elide_start(path: &str, max: usize) -> String {
    let count = path.chars().count();
    if count <= max {
        return path.to_string();
    }
    let tail: String = path.chars().skip(count - (max - 1)).collect();
    format!("\u{2026}{tail}")
}

/// The history line of a resolved approval: "Allowed for", "Denied for" or "Cancelled for" the agent.
fn resolved_approval_line(a: &proto::Approval) -> String {
    let verdict = match a.status {
        ApprovalStatus::Allowed => "Allowed",
        ApprovalStatus::Cancelled => "Cancelled",
        ApprovalStatus::Denied | ApprovalStatus::Pending => "Denied",
    };
    format!("{verdict} for {}: {}", a.agent_name, a.summary)
}

/// The reason line under a resolved approval; only a cancelled one has one.
fn resolved_approval_reason(status: ApprovalStatus) -> Option<&'static str> {
    (status == ApprovalStatus::Cancelled).then_some("The agent was stopped before you answered.")
}

/// The right-hand text of the status bar: what the accounts' billing check found, from the accounts alone
/// (it does not depend on an agent having started).
fn billing_text(accounts: &[proto::AccountState]) -> &'static str {
    let mut checked = accounts.iter().filter(|a| a.checked).peekable();
    if checked.peek().is_none() {
        "Checking account\u{2026}"
    } else if checked.all(|a| a.ok) {
        "Subscription billing · no API key"
    } else {
        "An account failed the billing check"
    }
}

/// Agents in tree order: each agent is followed by the agents it started. `closed` picks the trees whose top
/// agent has that status, newest first; `None` picks the open ones, interrupted agents having a group of their own.
fn agent_tree(all: &[proto::AgentInfo], closed: Option<AgentStatus>) -> Vec<&proto::AgentInfo> {
    fn walk<'a>(all: &'a [proto::AgentInfo], parent: Option<&str>, out: &mut Vec<&'a proto::AgentInfo>) {
        for agent in all.iter().filter(|a| a.parent_id.as_deref() == parent) {
            out.push(agent);
            walk(all, Some(&agent.id), out);
        }
    }
    let mut out = Vec::with_capacity(all.len());
    let mut roots: Vec<&proto::AgentInfo> = all
        .iter()
        .filter(|a| a.parent_id.is_none() && closed.map_or(a.status.is_open() && a.status != AgentStatus::Interrupted, |s| a.status == s))
        .collect();
    if closed.is_some() {
        roots.reverse(); // newest run first
    }
    for root in roots {
        out.push(root);
        walk(all, Some(&root.id), &mut out);
    }
    out
}

/// Puts the stored events of an agent in front of the ones that streamed in while the request was on its way.
fn merge_events(list: &mut Vec<proto::AgentEvent>, stored: Vec<proto::AgentEvent>) {
    let last = stored.iter().map(|e| e.seq).max();
    let newer: Vec<proto::AgentEvent> = list.drain(..).filter(|e| last.is_none_or(|last| e.seq > last)).collect();
    *list = stored;
    list.extend(newer);
}

/// When an agent was created, for the closed groups: the clock, with the date before it when it was not today
/// ("14:03", "6 Dec 14:03", and the year too when it is not this one). `None` for a missing or unreadable time.
fn created_label(created_at: Option<&str>, now: i64) -> Option<String> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let text = created_at?;
    let at = resume_time::parse_iso(text)?;
    let clock = resume_time::clock(text);
    if resume_time::is_today(now, &at) {
        return Some(clock);
    }
    let this_year = resume_time::year_at(now, at.offset);
    let month = MONTHS[(at.month - 1) as usize];
    Some(if this_year == at.year { format!("{} {month} {clock}", at.day) } else { format!("{} {month} {} {clock}", at.day, at.year) })
}

/// The toolbar line of the Agents screen: how many agents, how many run, how many wait.
fn agents_subtitle(agents: &[proto::AgentInfo]) -> String {
    let count = |f: fn(AgentStatus) -> bool| agents.iter().filter(|a| f(a.status)).count();
    let running = count(|s| matches!(s, AgentStatus::Running | AgentStatus::Starting));
    let queued = count(|s| s == AgentStatus::Queued);
    let held = count(|s| s == AgentStatus::Held);
    let paused = count(|s| s == AgentStatus::Paused);
    let interrupted = count(|s| s == AgentStatus::Interrupted);
    let mut subtitle = format!("{} {} · {running} running", agents.len(), if agents.len() == 1 { "agent" } else { "agents" });
    if queued > 0 {
        subtitle.push_str(&format!(" · {queued} queued"));
    }
    if held > 0 {
        subtitle.push_str(&format!(" · {held} held"));
    }
    if paused > 0 {
        subtitle.push_str(&format!(" · {paused} paused"));
    }
    if interrupted > 0 {
        subtitle.push_str(&format!(" · {interrupted} interrupted"));
    }
    subtitle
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
    use super::{agent_tree, agents_subtitle, billing_text, created_label, merge_events, pause_button, pause_command, elide_start, parse_appearance, resolved_approval_line, resolved_approval_reason};
    use gpui_kit::component::ThemeMode;
    use metal_protocol::{AccountState, AgentInfo, AgentStatus, Approval, ApprovalStatus};

    fn agent(status: AgentStatus) -> AgentInfo {
        AgentInfo {
            id: "a".into(),
            parent_id: None,
            role: "developer".into(),
            name: "Developer #1".into(),
            status,
            account: "work".into(),
            model: "sonnet".into(),
            effort: None,
            cwd: "/".into(),
            depth: 0,
            task: String::new(),
            now: String::new(),
            session_id: None,
            tools: vec![],
            branch: None,
            workflow_run: None,
            workflow_step: None,
            workflow_item: None,
            run: None,
            created_at: None,
        }
    }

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
    fn long_paths_keep_their_end() {
        assert_eq!(elide_start("/Users/me/code/app", 26), "/Users/me/code/app");
        let shown = elide_start("/Users/me/Github/metal/crates/metal-app", 20);
        assert_eq!(shown.chars().count(), 20);
        assert!(shown.starts_with('\u{2026}') && shown.ends_with("crates/metal-app"));
    }

    #[test]
    fn toolbar_counts_know_held_agents() {
        assert_eq!(agents_subtitle(&[]), "0 agents · 0 running");
        let all = [AgentStatus::Running, AgentStatus::Starting, AgentStatus::Queued, AgentStatus::Held, AgentStatus::Held, AgentStatus::Done]
            .map(agent);
        assert_eq!(agents_subtitle(&all), "6 agents · 2 running · 1 queued · 2 held");
        assert_eq!(agents_subtitle(&all[..1]), "1 agent · 1 running");
    }

    #[test]
    fn paused_agents_do_not_count_as_running() {
        let all = [AgentStatus::Running, AgentStatus::Paused, AgentStatus::Paused].map(agent);
        assert_eq!(agents_subtitle(&all), "3 agents · 1 running · 2 paused");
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

    fn approval(status: ApprovalStatus) -> Approval {
        Approval {
            id: "ap".into(),
            agent_id: "a".into(),
            agent_name: "Explorer #1".into(),
            tool: "Bash".into(),
            summary: "Bash: cargo tree".into(),
            reason: "Not pre-approved.".into(),
            time: "2026-12-07T09:00:00.000Z".into(),
            status,
        }
    }

    #[test]
    fn resolved_approvals_read_by_verdict() {
        assert_eq!(resolved_approval_line(&approval(ApprovalStatus::Allowed)), "Allowed for Explorer #1: Bash: cargo tree");
        assert_eq!(resolved_approval_line(&approval(ApprovalStatus::Denied)), "Denied for Explorer #1: Bash: cargo tree");
        assert_eq!(resolved_approval_line(&approval(ApprovalStatus::Cancelled)), "Cancelled for Explorer #1: Bash: cargo tree");
        assert_eq!(resolved_approval_reason(ApprovalStatus::Cancelled), Some("The agent was stopped before you answered."));
        assert_eq!(resolved_approval_reason(ApprovalStatus::Denied), None);
        assert_eq!(resolved_approval_reason(ApprovalStatus::Allowed), None);
    }

    fn account(checked: bool, ok: bool) -> AccountState {
        AccountState {
            name: "work".into(),
            config_dir: "/".into(),
            plan: None,
            ok,
            checked,
            problem: None,
            usage: vec![],
            paused: false,
            pause_reason: None,
            resumes_at: None,
            active: 0,
            queued: 0,
        }
    }

    #[test]
    fn billing_text_follows_the_accounts_only() {
        assert_eq!(billing_text(&[]), "Checking account\u{2026}");
        assert_eq!(billing_text(&[account(false, true)]), "Checking account\u{2026}");
        assert_eq!(billing_text(&[account(true, true)]), "Subscription billing · no API key");
        assert_eq!(billing_text(&[account(true, true), account(true, false)]), "An account failed the billing check");
        // An unchecked account does not count against the others.
        assert_eq!(billing_text(&[account(false, false), account(true, true)]), "Subscription billing · no API key");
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
        }
    }

    fn top(id: &str, status: AgentStatus) -> AgentInfo {
        AgentInfo { id: id.into(), status, ..agent(status) }
    }

    #[test]
    fn interrupted_agents_count_apart_from_running_and_paused() {
        let all = [AgentStatus::Running, AgentStatus::Paused, AgentStatus::Interrupted, AgentStatus::Interrupted].map(agent);
        assert_eq!(agents_subtitle(&all), "4 agents · 1 running · 1 paused · 2 interrupted");
        assert_eq!(pause_button(AgentStatus::Interrupted), ("Pause", false));
    }

    #[test]
    fn interrupted_trees_have_their_own_group_newest_first() {
        let child = AgentInfo { parent_id: Some("a6.1".into()), ..top("a6.2", AgentStatus::Done) };
        let all = [top("a6.1", AgentStatus::Interrupted), child, top("a7.1", AgentStatus::Interrupted), top("a8.1", AgentStatus::Running)];
        let ids = |tree: Vec<&AgentInfo>| tree.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(agent_tree(&all, None)), ["a8.1"]);
        assert_eq!(ids(agent_tree(&all, Some(AgentStatus::Interrupted))), ["a7.1", "a6.1", "a6.2"]);
        assert!(agent_tree(&all, Some(AgentStatus::Done)).is_empty());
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

    #[test]
    fn closed_groups_label_the_creation_time() {
        // 2026-12-07T15:20:00Z
        let now = 1_796_656_800;
        assert_eq!(created_label(Some("2026-12-07T14:03:00.000+01:00"), now).as_deref(), Some("14:03"));
        assert_eq!(created_label(Some("2026-12-06T09:30:00.000+01:00"), now).as_deref(), Some("6 Dec 09:30"));
        assert_eq!(created_label(Some("2025-11-30T09:30:00.000+01:00"), now).as_deref(), Some("30 Nov 2025 09:30"));
        assert_eq!(created_label(None, now), None);
        assert_eq!(created_label(Some("yesterday"), now), None);
    }
}
