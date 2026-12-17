//! The ⌘K palette (round3.md part 4, screens.md 3.10): one box that finds agents, what they said,
//! notes, artifacts, tasks, workflows, roles, tool servers, branches and settings, and runs the
//! commands of the app. This file holds the state of the open palette, the keys and the drawing; the
//! pure parts are beside it: `rank` (folding, scoring, grouping), `index` (what the window knows, as
//! items), `commands` (the registry) and `recent` (what was opened last).
//!
//! Titles, names and metadata are searched in the app, over what the window already holds. The text of
//! transcripts, messages, notes and artifacts is searched by the sidecar (`search.query`), 150 ms
//! after the last keystroke; its answer is merged in without moving the selected row, which is
//! tracked by key.

use std::cell::Cell;
use std::time::Duration;

use gpui_kit::component::input::{IndentInline, Input, InputEvent, InputState, MoveDown, MoveUp, OutdentInline};
use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol as proto;
use proto::{AgentStatus, ApprovalDecision, Command, SearchHit, SearchKind, SearchResult};

use self::commands::Cmd;
use self::index::Facts;
use self::rank::{Action, COMMAND_ORDER, Group, IconSpec, Item, Mode, PER_GROUP, Ranked, TYPED_ORDER};
use super::memory::code::CodeTab;
use super::shell::{Route, RunTab, ShellCmd, run_panel_docked};
use super::{AppView, resume_time};
use crate::ui::components::key_hint;
use crate::ui::feedback::modal;
use crate::ui::glyph::glyph;
use crate::ui::icons::icon;
use crate::ui::theme::tokens;

mod commands;
pub(in crate::view) use commands::display_keys;
mod index;
pub(super) mod rank;
pub(in crate::view) mod recent;

/// Width of the panel; narrower windows shrink it to the window less 24 pt on each side.
const WIDTH: f32 = 520.;
/// Distance of its top edge from the top of the window.
const TOP: f32 = 72.;
const INPUT_HEIGHT: f32 = 50.;
const ROW_HEIGHT: f32 = 32.;
const FOOTER_HEIGHT: f32 = 32.;
const MAX_HEIGHT: f32 = 560.;
/// The wait after the last keystroke before the sidecar is asked.
const DEBOUNCE_MS: u64 = 150;
/// The shortest query that is sent to the sidecar.
const MIN_REMOTE_CHARS: usize = 2;
/// How many hits are asked for.
const REMOTE_LIMIT: u32 = 30;
/// The grey note under the list when the stored text could not be searched.
const REMOTE_NOTE: &str = "Searching stored text needs the project to be open";

// ---- what the sidecar answered ---------------------------------------------------------------------

/// The hits of the sidecar for the latest query, and which search they belong to. Pure.
#[derive(Default)]
struct Remote {
    /// The id of the latest search sent; an answer for another id is dropped.
    latest: u32,
    /// The folded words of the query of that search.
    asked: String,
    hits: Vec<SearchHit>,
    /// The folded words the hits are for.
    for_query: String,
    partial: bool,
    failed: bool,
}

impl Remote {
    fn normalize(query: &str) -> String {
        rank::words(query).join(" ")
    }

    /// A new search starts: its id.
    fn begin(&mut self, query: &str) -> u32 {
        self.latest += 1;
        self.asked = Self::normalize(query);
        self.latest
    }

    /// An answer. False when it is for an earlier search.
    fn accept(&mut self, result: SearchResult) -> bool {
        if result.search_id != self.latest {
            return false;
        }
        self.hits = result.hits;
        self.for_query = self.asked.clone();
        self.partial = result.partial;
        self.failed = false;
        true
    }

    /// The search `id` failed: the note under the list, the hits of an earlier query dropped.
    fn fail(&mut self, id: u32) {
        if id == self.latest {
            self.hits.clear();
            self.for_query.clear();
            self.partial = false;
            self.failed = true;
        }
    }

    /// No search is wanted any more (the query is short, or in command mode): earlier answers are stale.
    fn reset(&mut self) {
        self.latest += 1;
        self.hits.clear();
        self.for_query.clear();
        self.partial = false;
        self.failed = false;
    }

    /// The hits that answer `query`; none while the answer to it has not come.
    fn hits_for(&self, query: &str) -> &[SearchHit] {
        if !self.hits.is_empty() && self.for_query == Self::normalize(query) { &self.hits } else { &[] }
    }
}

// ---- the state of an open palette ------------------------------------------------------------------

pub struct PaletteState {
    input: Entity<InputState>,
    _sub: Subscription,
    /// What the box holds; changes of it are noticed from the input's events.
    text: String,
    /// The key of the selected row. `None` or gone: the first row that can be opened.
    selected: Option<String>,
    remote: Remote,
    debounce: Option<Task<()>>,
    scroll: ScrollHandle,
    /// Bring the selected row into view at the next frame.
    scroll_to_selected: Cell<bool>,
    /// The projects of the Open Recent menu, read when the palette opens.
    projects: Vec<String>,
}

/// What the palette shows for the current text.
struct View {
    mode: Mode,
    /// The query without the `>`, trimmed.
    query: String,
    ranked: Ranked,
    partial: bool,
    failed: bool,
}

impl AppView {
    // ---- opening and closing -------------------------------------------------------------------------

    pub(super) fn palette_open(&self) -> bool {
        self.palette.is_some() && self.palette_closing.is_none()
    }

    /// ⌘K, the sidebar's search box, Go > Search. A second ⌘K closes it.
    pub(super) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            if self.palette_closing.take().is_some() {
                // It was still fading out: take it back.
                if let Some(state) = self.palette.as_ref() {
                    state.input.update(cx, |input, cx| input.focus(window, cx));
                }
                cx.notify();
            } else {
                self.close_palette(window, cx);
            }
            return;
        }
        self.palette_closing = None;
        self.shell.shortcuts_open = false;
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search everything, or type > for commands"));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => this.palette_changed(window, cx),
            InputEvent::PressEnter { secondary, .. } => this.palette_activate(*secondary, window, cx),
            _ => {}
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let projects = if self.demo { Vec::new() } else { crate::recent::config_dir().map(|dir| crate::recent::load(&dir)).unwrap_or_default() };
        self.palette = Some(PaletteState {
            input,
            _sub: sub,
            text: String::new(),
            selected: None,
            remote: Remote::default(),
            debounce: None,
            scroll: ScrollHandle::new(),
            scroll_to_selected: Cell::new(false),
            projects,
        });
        // The branches of a repository are searched by name; ask for them once, the answer is kept.
        if self.git.as_ref().is_some_and(|g| g.repo) && self.code_branches_list().is_empty() {
            self.request_branches();
        }
        cx.notify();
    }

    pub(super) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_none() || self.palette_closing.is_some() {
            return;
        }
        window.focus(&self.shell.focus, cx);
        if crate::ui::motion::reduced(cx) {
            self.palette = None;
            cx.notify();
            return;
        }
        // It fades out first: drawn and inert until the timer takes it away (a new frame is asked for
        // while it is on its way).
        self.palette_closing = Some(crate::ui::motion::now_ms(cx));
        let wait = Duration::from_millis(crate::ui::motion::spec::DIALOG.ms as u64 + 20);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| {
                if this.palette_closing.take().is_some() {
                    this.palette = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Esc: in command mode with something typed it clears the query, else it closes.
    fn palette_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.palette.as_ref() else { return };
        let (mode, query) = rank::mode_of(&state.text);
        if mode == Mode::Commands && !query.is_empty() {
            self.palette_set_text(">", window, cx);
        } else {
            self.close_palette(window, cx);
        }
    }

    fn palette_set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = self.palette.as_ref() {
            let text = text.to_string();
            state.input.update(cx, |input, cx| input.set_value(text, window, cx));
            // Setting the value from code may not raise a change event; read it now (a repeat is a no-op).
            self.palette_changed(window, cx);
        }
    }

    /// The shell commands that reach the window while the palette is open. They are bound globally,
    /// so a key such as ⌘↵ never gets to the box; the palette takes what it needs and swallows the rest.
    pub(super) fn palette_command(&mut self, cmd: ShellCmd, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match cmd {
            ShellCmd::Palette => self.close_palette(window, cx),
            // ⌘↵: open beside.
            ShellCmd::AllowOnce => self.palette_activate(true, window, cx),
            // ⌘⌫ in a text box deletes to the start of the line.
            ShellCmd::Deny => self.palette_set_text("", window, cx),
            _ => {}
        }
        true
    }

    // ---- the text ----------------------------------------------------------------------------------

    fn palette_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette_closing.is_some() {
            return;
        }
        let Some(state) = self.palette.as_mut() else { return };
        let text = state.input.read(cx).value().to_string();
        if text == state.text {
            return;
        }
        state.text = text.clone();
        state.selected = None;
        state.scroll_to_selected.set(true);
        let (mode, query) = rank::mode_of(&text);
        if mode == Mode::Typed && query.chars().count() >= MIN_REMOTE_CHARS {
            let id = state.remote.begin(query);
            let query = query.to_string();
            state.debounce = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(DEBOUNCE_MS)).await;
                let _ = this.update_in(cx, |this, _, cx| this.palette_send_search(id, query, cx));
            }));
        } else {
            state.debounce = None;
            state.remote.reset();
        }
        cx.notify();
    }

    /// Asks the sidecar for the stored text. A failure shows no notice, only the grey line.
    fn palette_send_search(&mut self, id: u32, query: String, cx: &mut Context<Self>) {
        let Some(state) = self.palette.as_mut() else { return };
        if state.remote.latest != id {
            return;
        }
        let command = Command::SearchQuery { query, kinds: vec![SearchKind::Activity, SearchKind::Message, SearchKind::Note, SearchKind::Artifact], limit: REMOTE_LIMIT, search_id: id };
        match self.sidecar.as_mut().map(|s| s.send(command)) {
            Some(request) => {
                self.palette_pending.insert(request, id);
            }
            None => {
                if let Some(state) = self.palette.as_mut() {
                    state.remote.fail(id);
                }
            }
        }
        cx.notify();
    }

    /// True when the response is the answer to a search of the palette.
    pub(super) fn palette_wants(&self, response_id: i64) -> bool {
        u64::try_from(response_id).is_ok_and(|id| self.palette_pending.contains_key(&id))
    }

    /// The answer to `search.query`: merged when it is for the latest search, dropped otherwise.
    pub(super) fn palette_finish(&mut self, response: proto::Response, cx: &mut Context<Self>) {
        let Some(search_id) = u64::try_from(response.id).ok().and_then(|id| self.palette_pending.remove(&id)) else { return };
        // The palette may have been closed since; the answer is then dropped, errors included.
        let Some(state) = self.palette.as_mut() else { return };
        if response.ok {
            if let Ok(result) = serde_json::from_value::<SearchResult>(response.result) {
                state.remote.accept(result);
            } else {
                state.remote.fail(search_id);
            }
        } else {
            state.remote.fail(search_id);
        }
        cx.notify();
    }

    // ---- what is shown -----------------------------------------------------------------------------

    /// Everything the palette reads from the window, for one keystroke or one frame.
    fn palette_facts<'a>(&'a self, state: &'a PaletteState, cx: &App) -> Facts<'a> {
        let docked = run_panel_docked(self.shell.window_width);
        let command_id = self.command_agent().map(|a| a.id);
        let command_agent = command_id.and_then(|id| self.agents.iter().find(|a| a.id == id)).map(|a| a.id.as_str());
        let git = self.git.as_ref();
        Facts {
            now: resume_time::now_epoch(),
            route: self.route,
            docked,
            sidebar_collapsed: self.shell.prefs.sidebar.collapsed,
            run_panel_shown: if docked { !self.shell.prefs.run_panel.collapsed } else { self.shell.sheet_open },
            can_back: self.shell.history.back_target().is_some(),
            can_forward: self.shell.history.forward_target().is_some(),
            agents: &self.agents,
            command_agent,
            needs: self.needs().len(),
            pending_approvals: self.pending_approvals().count(),
            accounts: &self.accounts,
            tasks: self.memory_tasks(),
            notes: self.memory_notes(),
            artifacts: self.memory_artifacts(),
            workflows: self.workflow_defs(),
            runs: self.workflows.runs(),
            roles: self.role_list(),
            mcp: &self.mcp,
            branches: self.code_branches_list(),
            git,
            staged: git.map_or(0, |g| g.staged as usize),
            remote_busy: self.remote_busy(),
            pr_branch: self.code_pr_branch(),
            recents: &self.shell.prefs.recent,
            current_project: &self.project,
            recent_projects: &state.projects,
            open_tasks: self.open_task_count(),
            to_merge: self.worktrees_with_work(),
            reviews: self.workflows.reviews_waiting(),
            screenshots_pending: super::screenshots::pending_count(&self.screenshots, super::screenshots::ReviewPage::Screenshots),
            designs_pending: super::screenshots::pending_count(&self.screenshots, super::screenshots::ReviewPage::Designs),
            lines: self.lines.as_ref(),
            graph_shown: self.graph_shown(),
            can_save: self.palette_can_save(cx),
            notes_editable: self.route == Route::Notes && self.note_editable(),
            can_new_session: self.can_new_session(),
            background_tasks: self.background.count(),
            cleanup_available: self.has_project && !self.cleanup_is_busy(),
        }
    }

    /// ⌘S would save something on the screen on show.
    fn palette_can_save(&self, cx: &App) -> bool {
        match self.route {
            Route::Tasks => self.task_form_savable(cx),
            Route::Roles => self.roles_save_enabled(cx),
            Route::Workflows => self.workflow_unsaved(cx),
            Route::Servers => self.registry_unsaved(cx),
            Route::Notes => self.editor_unsaved(cx),
            _ => false,
        }
    }

    /// The rows for the current text.
    fn palette_view(&self, cx: &App) -> Option<View> {
        let state = self.palette.as_ref()?;
        let facts = self.palette_facts(state, cx);
        let (mode, query) = rank::mode_of(&state.text);
        let now = facts.now;
        let (ranked, partial) = match mode {
            Mode::Empty => {
                let locals = index::local_items(&facts);
                let mut items = index::recent_items(&facts, &locals);
                items.extend(index::go_items(&facts, Group::GoTo));
                (rank::keep_order(items, &[Group::Recent, Group::GoTo]), false)
            }
            Mode::Typed => {
                let items = index::merge_hits(index::local_items(&facts), state.remote.hits_for(query), query, now);
                (rank::rank(items, query, &TYPED_ORDER, PER_GROUP, now), state.remote.partial && !state.remote.hits_for(query).is_empty())
            }
            Mode::Commands => (rank::rank_commands(commands::commands(&facts), query, &COMMAND_ORDER, now), false),
        };
        let failed = state.remote.failed && mode == Mode::Typed;
        Some(View { mode, query: query.to_string(), ranked, partial, failed })
    }

    /// The index of the selected row: the one with the selected key, else the first that can open.
    fn palette_selected_ix(&self, ranked: &Ranked) -> Option<usize> {
        let state = self.palette.as_ref()?;
        state.selected.as_deref().and_then(|key| ranked.position(key)).or_else(|| ranked.step_from(None, 1))
    }

    // ---- keys ---------------------------------------------------------------------------------------

    fn palette_select(&mut self, ix: Option<usize>, ranked: &Ranked, cx: &mut Context<Self>) {
        let key = ix.and_then(|ix| ranked.rows().nth(ix)).map(|i| i.key.clone());
        if let Some(state) = self.palette.as_mut() {
            state.selected = key;
            state.scroll_to_selected.set(true);
        }
        cx.notify();
    }

    /// ↑ and ↓.
    fn palette_move(&mut self, step: i32, cx: &mut Context<Self>) {
        if self.palette_closing.is_some() {
            return;
        }
        let Some(view) = self.palette_view(cx) else { return };
        let next = view.ranked.step_from(self.palette_selected_ix(&view.ranked), step);
        self.palette_select(next, &view.ranked, cx);
    }

    /// ⇥ and ⇧⇥.
    fn palette_jump(&mut self, step: i32, cx: &mut Context<Self>) {
        if self.palette_closing.is_some() {
            return;
        }
        let Some(view) = self.palette_view(cx) else { return };
        let next = view.ranked.jump_group(self.palette_selected_ix(&view.ranked), step);
        self.palette_select(next, &view.ranked, cx);
    }

    /// ↵ (and a click) opens or runs the selected row; `beside` is ⌘↵.
    fn palette_activate(&mut self, beside: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette_closing.is_some() {
            return;
        }
        let Some(view) = self.palette_view(cx) else { return };
        let Some(item) = self.palette_selected_ix(&view.ranked).and_then(|ix| view.ranked.rows().nth(ix)).cloned() else { return };
        self.palette_run(item, beside, view.query, window, cx);
    }

    fn palette_click(&mut self, key: String, beside: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette_closing.is_some() {
            return;
        }
        let Some(view) = self.palette_view(cx) else { return };
        let Some(item) = view.ranked.rows().find(|i| i.key == key).cloned() else { return };
        self.palette_run(item, beside, view.query, window, cx);
    }

    // ---- running a row --------------------------------------------------------------------------------

    /// Closes the palette and does what the row says. The screens' own guards (unsaved changes) run
    /// as they do for a click in the sidebar.
    fn palette_run(&mut self, item: Item, beside: bool, query: String, window: &mut Window, cx: &mut Context<Self>) {
        if item.disabled.is_some() {
            return;
        }
        self.close_palette(window, cx);
        match item.action {
            Action::Agent(id) => self.palette_open_agent(id, beside, cx),
            Action::Activity { agent_id, seq } => {
                self.shell.agent_task_tab = false;
                *self.agent_focus_seq.borrow_mut() = u32::try_from(seq).ok().map(|seq| (agent_id.clone(), seq));
                self.palette_open_agent(agent_id, beside, cx);
            }
            Action::Message { .. } => {
                if self.open_screen(Route::Timeline, cx) {
                    self.timeline_filter = super::timeline::Filter::All;
                    let filter = self.timeline_query_box(cx);
                    filter.update(cx, |f, cx| {
                        f.set_text(&query);
                        cx.notify();
                    });
                }
            }
            Action::Note { scope, role, path } => self.open_note(scope, role, path, cx),
            Action::Artifact(name) => self.open_artifact(name, cx),
            Action::Task(id) => {
                if self.open_screen(Route::Tasks, cx) {
                    self.request_task_form(super::memory::TaskNext::Edit(id), window, cx);
                }
            }
            Action::Workflow(name) => self.palette_open_library(name, cx),
            Action::Run(id) => self.palette_open_run(id, cx),
            Action::Role(name) => {
                if self.open_screen(Route::Roles, cx) {
                    self.select_role(name, cx);
                }
            }
            Action::Server(name) => {
                if self.open_screen(Route::Servers, cx) {
                    self.select_server(name, cx);
                }
            }
            Action::Branch(name) => {
                if self.open_screen(Route::Code, cx) {
                    self.set_code_tab(CodeTab::History, cx);
                    self.select_history_ref(name, cx);
                }
            }
            Action::Setting(tab) => {
                if self.open_screen(Route::Settings, cx) {
                    super::screen_state::with(cx, |s| s.settings_tab = tab);
                }
            }
            Action::Go(route) => {
                self.open_screen(route, cx);
            }
            Action::Command(cmd) => self.palette_run_command(cmd, window, cx),
        }
        cx.notify();
    }

    /// An agent: a live one in the run panel's Agent tab, a finished one in the Past list. ⌘↵ leaves the
    /// screen where it is and only turns the run panel to the agent.
    fn palette_open_agent(&mut self, id: String, beside: bool, cx: &mut Context<Self>) {
        let Some(agent) = self.agents.iter().find(|a| a.id == id).cloned() else { return };
        // The Past list holds the trees of earlier runs; a finished agent of the current run is still in
        // the live Crew and opens in the run panel like a click on its row.
        let in_past = super::shell::crew_split(&self.agents).past.iter().any(|g| g.agents.iter().any(|a| a.id == agent.id));
        if in_past {
            if self.open_screen(Route::Past, cx) {
                self.touch_recent(recent::AGENT, &agent.id, &agent.name);
                self.select_agent(agent.id);
            }
        } else if beside {
            self.touch_recent(recent::AGENT, &agent.id, &agent.name);
            self.select_agent(agent.id);
            self.shell.run_tab = RunTab::Agent;
            self.show_run_panel(cx);
        } else {
            self.show_agent(agent.id, cx);
        }
    }

    /// Answers the oldest waiting approval, wherever the user is.
    fn palette_answer(&mut self, decision: ApprovalDecision, cx: &mut Context<Self>) {
        let Some(id) = self.pending_approvals().min_by(|a, b| a.time.cmp(&b.time)).map(|a| a.id.clone()) else { return };
        self.resolve(id, decision, cx);
    }

    fn palette_run_command(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        match cmd {
            Cmd::Shell(ShellCmd::Go(route)) => {
                self.open_screen(route, cx);
            }
            Cmd::Shell(shell) => self.run_command(shell, window, cx),
            Cmd::CodeTab(tab) => {
                if self.open_screen(Route::Code, cx) {
                    self.set_code_tab(tab, cx);
                }
            }
            Cmd::NewTask => {
                if self.open_screen(Route::Tasks, cx) {
                    self.request_task_form(super::memory::TaskNext::New, window, cx);
                }
            }
            Cmd::ClearDone => {
                if self.open_screen(Route::Tasks, cx) {
                    self.ask_clear_done(cx);
                }
            }
            Cmd::PauseResumeAgent(id) => {
                if let Some(agent) = self.agents.iter().find(|a| a.id == id).cloned() {
                    self.pause_or_resume(&agent, cx);
                }
            }
            Cmd::InterruptAgent(agent_id) => {
                self.request(Command::AgentInterrupt { agent_id });
            }
            Cmd::StopAgent(id) => {
                self.shell.stop_confirm = Some(id);
            }
            Cmd::RestartAgent(id) => self.ask_restart(vec![id], cx),
            Cmd::ShowBackground => self.open_background(cx),
            Cmd::PauseAll => {
                let running: Vec<String> = self.agents.iter().filter(|a| a.status == AgentStatus::Running).map(|a| a.id.clone()).collect();
                for agent_id in running {
                    self.request(Command::AgentPause { agent_id });
                }
            }
            Cmd::AllowOnce => self.palette_answer(ApprovalDecision::Allow, cx),
            Cmd::AlwaysAllow => self.palette_answer(ApprovalDecision::AllowAlways, cx),
            Cmd::Deny => self.palette_answer(ApprovalDecision::Deny, cx),
            Cmd::RunWorkflow(name) => self.palette_start_row(name, cx),
            Cmd::StopRun(id) => self.palette_stop_run(id, cx),
            Cmd::PauseRun(id) => self.palette_pause_run(id, false, cx),
            Cmd::ResumeRun(id) => self.palette_pause_run(id, true, cx),
            Cmd::ResumeAccount(account) => {
                self.request(Command::AccountResume { account });
            }
            Cmd::CheckServers => {
                if self.open_screen(Route::Servers, cx) {
                    self.check_mcp(None, cx);
                }
            }
            Cmd::CleanupAll => {
                if self.open_screen(Route::Notes, cx) {
                    self.run_cleanup(proto::CleanupTarget::All, None, proto::CleanupMode::Clean, None, cx);
                }
            }
            Cmd::OptimizeNotes => {
                if self.open_screen(Route::Notes, cx) {
                    self.run_cleanup(proto::CleanupTarget::All, None, proto::CleanupMode::Optimize, None, cx);
                }
            }
            Cmd::ReloadRoles => {
                if self.open_screen(Route::Roles, cx) {
                    self.reload_roles(cx);
                }
            }
            Cmd::Commit => {
                if self.open_screen(Route::Code, cx) {
                    self.set_code_tab(CodeTab::Changes, cx);
                    self.commit_or_ask_for_message(cx);
                }
            }
            Cmd::Push => self.palette_code(cx, |this, cx| this.ask_push(cx)),
            Cmd::Pull => self.palette_code(cx, |this, cx| this.ask_pull(cx)),
            Cmd::Fetch => self.palette_code(cx, |this, cx| this.ask_fetch(cx)),
            Cmd::NewBranch => self.palette_code(cx, |this, cx| this.open_create_branch(cx)),
            Cmd::OpenPr(branch) => self.palette_code(cx, move |this, cx| this.open_pull_request(branch, cx)),
            Cmd::Switch(name) => self.palette_code(cx, move |this, cx| this.ask_switch(name, cx)),
            Cmd::ExportUsage => {
                if self.open_screen(Route::Usage, cx) {
                    self.export_usage(cx);
                }
            }
            Cmd::OpenProject => crate::windows::pick_project(cx),
            Cmd::OpenRecent(path) => crate::windows::open_project(&path, cx),
            Cmd::CloseWindow => window.remove_window(),
        }
    }

    /// Shows the Code area, then does `then` (a command that asks its question there).
    fn palette_code(&mut self, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, &mut Context<Self>)) {
        if self.open_screen(Route::Code, cx) {
            then(self, cx);
        }
    }

    /// Notes an item the user opened, for the palette's Recent. Demo mode keeps them in memory.
    pub(super) fn touch_recent(&mut self, kind: &str, key: &str, title: &str) {
        recent::touch(&mut self.shell.prefs.recent, kind, key, title, resume_time::now_epoch());
        self.save_ui_prefs();
    }

    // ---- ⌘F and the Crew keys -------------------------------------------------------------------------

    /// ⌘F: the cursor goes into the filter box of the screen on show (Notes & artifacts, Timeline).
    pub(super) fn find_in_view(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let target = match self.route {
            Route::Notes => self.notes_filter_box(),
            Route::Timeline => Some(self.timeline_query_box(cx)),
            _ => None,
        };
        if let Some(filter) = target {
            filter.update(cx, |f, cx| {
                f.request_focus();
                cx.notify();
            });
        }
    }

    // ---- drawing ---------------------------------------------------------------------------------------

    /// The icon or the status glyph at the left of a row.
    fn palette_icon(&self, spec: IconSpec, dim: bool, cx: &App) -> AnyElement {
        let t = tokens(cx);
        let inner = match spec {
            IconSpec::Icon(name) => icon(name, 15., if dim { t.fa } else { t.mu }).into_any_element(),
            IconSpec::Status(status) => glyph(status, 14., cx).into_any_element(),
        };
        div().flex_none().w(px(18.)).flex().items_center().justify_center().child(inner).into_any_element()
    }

    /// Text with the words of the query marked.
    fn palette_text(text: &str, words: &[String], cx: &App) -> AnyElement {
        let t = tokens(cx);
        let ranges = rank::byte_ranges(text, &rank::match_ranges(text, words));
        if ranges.is_empty() {
            return text.to_string().into_any_element();
        }
        let style = HighlightStyle { color: Some(t.ac), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() };
        StyledText::new(text.to_string()).with_highlights(ranges.into_iter().map(|r| (r, style))).into_any_element()
    }

    fn render_palette_row(&self, item: &Item, ix: usize, selected: bool, words: &[String], cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let disabled = item.disabled.is_some();
        let key = item.key.clone();
        let hover_key = item.key.clone();
        let detail = if item.detail.is_empty() { None } else { Some(Self::palette_text(&item.detail, words, cx)) };
        div()
            .id(("palette-row", ix))
            .flex()
            .items_center()
            .gap(px(9.))
            .h(px(ROW_HEIGHT))
            .px(px(8.))
            .rounded(px(7.))
            .text_size(px(13.))
            .text_color(t.tx)
            .when(selected, move |d| d.bg(t.sel))
            .when(disabled, |d| d.opacity(0.55))
            .when(!disabled, |d| d.cursor_pointer())
            .child(self.palette_icon(item.icon, disabled, cx))
            .child(div().flex_none().max_w(px(280.)).truncate().font_weight(FontWeight::MEDIUM).child(Self::palette_text(&item.title, words, cx)))
            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(t.tx2).children(detail))
            .children(item.keys.clone().map(|keys| key_hint(keys, cx)))
            .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
                if let Some(state) = this.palette.as_mut() {
                    if state.selected.as_deref() != Some(hover_key.as_str()) {
                        state.selected = Some(hover_key.clone());
                        cx.notify();
                    }
                }
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                let beside = event.modifiers().platform;
                this.palette_click(key.clone(), beside, window, cx);
            }))
            .into_any_element()
    }

    /// The palette over the window, when it is open.
    pub(super) fn render_palette(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.palette.as_ref()?;
        let view = self.palette_view(cx)?;
        let t = tokens(cx);
        let words = rank::words(&view.query);
        let selected_ix = self.palette_selected_ix(&view.ranked);
        let width = WIDTH.min(f32::from(window.viewport_size().width) - 48.).max(280.);
        // A short window: the panel ends 24 pt above the bottom edge (the list scrolls).
        let max_height = MAX_HEIGHT.min(f32::from(window.viewport_size().height) - TOP - 24.).max(INPUT_HEIGHT + FOOTER_HEIGHT + ROW_HEIGHT * 2.);

        // Group labels and rows are the children of the list; `child_ix` is where the selected row is.
        let mut children: Vec<AnyElement> = Vec::new();
        let mut row_ix = 0;
        let mut selected_child = 0;
        for group in &view.ranked.groups {
            children.push(div().px(px(8.)).pt(px(9.)).pb(px(3.)).text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(t.mu).child(group.group.label().to_uppercase()).into_any_element());
            for item in &group.items {
                let selected = selected_ix == Some(row_ix);
                if selected {
                    selected_child = children.len();
                }
                children.push(self.render_palette_row(item, row_ix, selected, &words, cx));
                row_ix += 1;
            }
        }
        if children.is_empty() {
            let text = match view.mode {
                Mode::Commands => "No command matches".to_string(),
                _ => format!("Nothing matches \u{201c}{}\u{201d}", view.query),
            };
            children.push(div().h(px(64.)).flex().items_center().justify_center().text_size(px(12.5)).text_color(t.fa).child(text).into_any_element());
        }
        if state.scroll_to_selected.replace(false) {
            state.scroll.scroll_to_item(if selected_ix.is_some() { selected_child } else { 0 });
        }

        let search = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(INPUT_HEIGHT))
            .px(px(16.))
            .border_b_1()
            .border_color(t.line)
            .child(icon("search", 16., t.mu))
            .child(div().flex_1().min_w_0().child(Input::new(&state.input).appearance(false).bordered(false).px(px(0.)).py(px(0.)).h(px(30.)).text_size(px(14.5)).text_color(t.tx)))
            .child(key_hint("esc", cx));
        let list = div()
            .id("palette-list")
            .flex()
            .flex_col()
            .px(px(8.))
            .py(px(4.))
            .max_h(px(max_height - INPUT_HEIGHT - FOOTER_HEIGHT))
            .overflow_y_scroll()
            .track_scroll(&state.scroll)
            .children(children);
        let note = view.failed.then(|| div().px(px(16.)).py(px(6.)).text_size(px(11.5)).text_color(t.fa).child(REMOTE_NOTE));
        let footer = div()
            .flex()
            .items_center()
            .h(px(FOOTER_HEIGHT))
            .px(px(16.))
            .border_t_1()
            .border_color(t.line)
            .text_size(px(11.5))
            .text_color(t.fa)
            .child(rank::footer(view.mode, view.ranked.shown(), view.ranked.total, view.partial));

        let panel = div()
            .id("palette")
            .key_context("Palette")
            .flex()
            .flex_col()
            .w(px(width))
            .max_h(px(max_height))
            .rounded(px(14.))
            .border_1()
            .border_color(t.line2)
            .bg(t.s1)
            .overflow_hidden()
            // The text box would use these keys to move its caret or insert an indent; the palette
            // takes them first.
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                this.palette_move(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                this.palette_move(1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, _, cx| {
                this.palette_jump(1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, _, cx| {
                this.palette_jump(-1, cx);
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(search)
            .child(list)
            .children(note)
            .child(footer);

        let view_entity = cx.entity();
        Some(
            modal("palette-scrim", panel, move |_, window, cx| view_entity.update(cx, |this, cx| this.palette_escape(window, cx)), cx)
                .items_start()
                .pt(px(TOP))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, window, cx| this.close_palette(window, cx)))
                // Closing: the whole layer fades out (the scrim and the panel together).
                .when_some(self.palette_closing, |d, start| {
                    let spec = crate::ui::motion::spec::DIALOG;
                    let p = ((crate::ui::motion::now_ms(cx) - start) / f64::from(spec.ms)).clamp(0., 1.) as f32;
                    d.opacity(1. - crate::ui::motion::Curve::EaseIn.sample(p))
                })
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::index::fixtures::{NOW, agent, facts};
    use super::*;
    use core::prelude::v1::test;
    use proto::{AgentStatus, NoteScope};

    fn result(id: u32, query: &str, hits: Vec<SearchHit>) -> SearchResult {
        SearchResult { query: query.into(), search_id: id, took_ms: 3, partial: false, truncated: false, hits }
    }

    fn hit(path: &str) -> SearchHit {
        SearchHit {
            kind: SearchKind::Note,
            agent_id: None,
            agent_name: Some("Tester #1".into()),
            seq: None,
            time: Some("2026-12-07T21:59:00.000+01:00".into()),
            title: path.into(),
            snippet: "x".into(),
            count: 6,
            scope: Some(NoteScope::Shared),
            role: None,
            path: Some(path.into()),
        }
    }

    #[test]
    fn an_answer_for_an_older_search_is_dropped() {
        let mut remote = Remote::default();
        let first = remote.begin("red");
        let second = remote.begin("redis");
        assert!(!remote.accept(result(first, "red", vec![hit("a.md")])));
        assert!(remote.hits_for("redis").is_empty());
        assert!(remote.accept(result(second, "redis", vec![hit("notes/redis.md")])));
        assert_eq!(remote.hits_for("redis").len(), 1);
        // The words are compared folded: case and spacing do not matter, another query gets nothing.
        assert_eq!(remote.hits_for("  REDIS ").len(), 1);
        assert!(remote.hits_for("redi").is_empty());
    }

    #[test]
    fn a_new_keystroke_hides_the_hits_of_the_old_query_until_the_new_answer_comes() {
        let mut remote = Remote::default();
        let id = remote.begin("redis");
        remote.accept(result(id, "redis", vec![hit("a.md")]));
        remote.begin("redis st");
        assert!(remote.hits_for("redis st").is_empty());
        remote.reset();
        assert!(remote.hits_for("redis").is_empty() && !remote.failed);
    }

    #[test]
    fn a_failed_search_leaves_a_note_and_the_local_results() {
        let mut remote = Remote::default();
        let id = remote.begin("redis");
        remote.fail(id - 1);
        assert!(!remote.failed, "an older search failing says nothing");
        remote.fail(id);
        assert!(remote.failed && remote.hits.is_empty());
        let next = remote.begin("redis s");
        let ok = remote.accept(result(next, "redis s", vec![]));
        assert!(ok && !remote.failed);
    }

    #[test]
    fn merging_the_answer_does_not_move_the_selected_row() {
        let agents = [agent("a7.6", "Developer #2", "developer", AgentStatus::Running, Some("a7.2")), agent("a7.7", "Developer #3", "developer", AgentStatus::Running, Some("a7.2"))];
        let f = Facts { agents: &agents, ..facts() };
        let before = rank::rank(index::local_items(&f), "developer", &TYPED_ORDER, PER_GROUP, NOW);
        let selected = before.rows().nth(1).map(|i| i.key.clone()).unwrap();
        // The answer brings an activity line, a group that comes after the agents: the selected agent stays where it was.
        let mut line = hit("x");
        line.kind = SearchKind::Activity;
        line.agent_id = Some("a7.6".into());
        line.seq = Some(4);
        line.scope = None;
        line.path = None;
        line.title = "Developer #2 says".into();
        let after = rank::rank(index::merge_hits(index::local_items(&f), &[line], "developer", NOW), "developer", &TYPED_ORDER, PER_GROUP, NOW);
        assert_eq!(after.position(&selected), before.position(&selected));
        assert_eq!(after.shown(), before.shown() + 1);
        // An answer that adds a row above the selected one moves its index but not its key.
        let mut note = hit("developer-notes.md");
        note.count = 2;
        let with_note = rank::rank(index::merge_hits(index::local_items(&f), &[note], "developer", NOW), "developer", &TYPED_ORDER, PER_GROUP, NOW);
        assert_eq!(with_note.rows().find(|i| i.key == selected).map(|i| i.key.clone()), Some(selected));
    }

    #[test]
    fn the_footer_counts_what_is_shown_of_what_matched() {
        let agents: Vec<_> = (0..8).map(|n| agent(&format!("a{n}"), &format!("Developer #{n}"), "developer", AgentStatus::Running, Some("m"))).collect();
        let f = Facts { agents: &agents, ..facts() };
        let r = rank::rank(index::local_items(&f), "developer", &TYPED_ORDER, PER_GROUP, NOW);
        assert_eq!((r.shown(), r.total), (5, 8));
        assert!(rank::footer(Mode::Typed, r.shown(), r.total, false).ends_with("5 of 8"));
    }
}
