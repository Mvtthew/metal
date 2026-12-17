//! The shell of a project window (design/redesign/spec/screens.md section 1): the routes, their
//! shortcuts, the widths of the panels, what is stored in `.metal/ui.toml`, the one time format,
//! the Crew split and the navigation (guarded, with history). The window itself is drawn in
//! `chrome.rs`, `sidebar.rs`, `master.rs` and `runpanel.rs`; this file holds the logic they share.
//!
//! The pure parts come first and are unit tested.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol as proto;
use proto::{AccountState, AgentInfo, AgentStatus, Command};
use serde::{Deserialize, Serialize};

use super::memory::Tab;
use super::{AppView, resume_time};

// ---- sizes (screens.md 1.1, 1.8, 1.11, 1.12) -------------------------------------------------

/// Width of the sidebar in its full form.
pub const SIDEBAR_WIDTH: f32 = 252.;
/// Width of the sidebar as a strip.
pub const STRIP_WIDTH: f32 = 56.;
/// Below this window width the sidebar is a strip and the run panel opens as a sheet.
pub const NARROW_BELOW: f32 = 1180.;
/// Least and greatest width a panel can be dragged to.
pub const PANEL_MIN: f32 = 200.;
pub const PANEL_MAX: f32 = 520.;
/// Default width of the run panel on the Run tab and on the Agent tab.
pub const RUN_PANEL_WIDTH: f32 = 340.;
pub const AGENT_PANEL_WIDTH: f32 = 430.;
/// Width of the run panel when it opens as a sheet.
pub const SHEET_WIDTH: f32 = 330.;
/// Heights of the page header and of the run strip.
pub const HEADER_HEIGHT: f32 = 54.;
pub const STRIP_HEIGHT: f32 = 32.;
/// The top row of the sidebar leaves room for the traffic lights the system draws.
pub const TRAFFIC_LIGHTS_HEIGHT: f32 = 34.;

// ---- routes ----------------------------------------------------------------------------------

/// Everything the centre of the window can show. The first twelve are the places of the sidebar and
/// the Go menu; Graph and Timeline are the full-width versions of two run panel tabs; Past is the
/// Crew list of agents that are no longer running; Agent is the Agent tab as a full-width view.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Route {
    Master,
    NeedsYou,
    Tasks,
    Notes,
    Designs,
    Screenshots,
    Code,
    Workflows,
    Usage,
    Roles,
    Servers,
    Settings,
    Graph,
    Timeline,
    Past,
    Agent,
}

impl Route {
    /// The places of the Go menu, in order.
    pub const GO: [Route; 12] = [
        Route::Master,
        Route::NeedsYou,
        Route::Tasks,
        Route::Notes,
        Route::Designs,
        Route::Screenshots,
        Route::Code,
        Route::Workflows,
        Route::Usage,
        Route::Roles,
        Route::Servers,
        Route::Settings,
    ];

    /// The title of the header and the name in the menus.
    pub fn title(self) -> &'static str {
        match self {
            Route::Master => "Master",
            Route::NeedsYou => "Needs you",
            Route::Tasks => "Tasks",
            Route::Notes => "Notes & artifacts",
            Route::Designs => "Designs",
            Route::Screenshots => "Screenshots",
            Route::Code => "Code",
            Route::Workflows => "Workflows",
            Route::Usage => "Usage",
            Route::Roles => "Roles",
            Route::Servers => "Tool servers",
            Route::Settings => "Settings",
            Route::Graph => "Graph",
            Route::Timeline => "Timeline",
            Route::Past => "Crew \u{b7} past agents",
            Route::Agent => "Agent",
        }
    }

    /// The Lucide icon of the area.
    pub fn icon(self) -> &'static str {
        match self {
            Route::Master => "bot",
            Route::NeedsYou => "inbox",
            Route::Tasks => "square-kanban",
            Route::Notes => "book-open",
            Route::Designs => "square-pen",
            Route::Screenshots => "image",
            Route::Code => "git-branch",
            Route::Workflows => "workflow",
            Route::Usage => "chart-column",
            Route::Roles => "users",
            Route::Servers => "plug",
            Route::Settings => "sliders-horizontal",
            Route::Graph => "network",
            Route::Timeline => "chart-gantt",
            Route::Past => "users",
            Route::Agent => "bot",
        }
    }

    /// The key binding, in GPUI's notation.
    pub fn keystroke(self) -> Option<&'static str> {
        Some(match self {
            Route::Past | Route::Agent => return None,
            Route::Master => "cmd-1",
            Route::NeedsYou => "cmd-2",
            Route::Tasks => "cmd-3",
            Route::Notes => "cmd-4",
            Route::Designs => "ctrl-cmd-d",
            Route::Screenshots => "ctrl-cmd-s",
            Route::Code => "cmd-5",
            Route::Workflows => "cmd-6",
            Route::Usage => "cmd-7",
            Route::Roles => "cmd-8",
            Route::Servers => "cmd-9",
            Route::Settings => "cmd-,",
            Route::Graph => "ctrl-cmd-g",
            Route::Timeline => "ctrl-cmd-t",
        })
    }

    /// The key as shown on screen.
    pub fn key_hint(self) -> &'static str {
        match self {
            Route::Master => "\u{2318}1",
            Route::NeedsYou => "\u{2318}2",
            Route::Tasks => "\u{2318}3",
            Route::Notes => "\u{2318}4",
            Route::Designs => "\u{2303}\u{2318}D",
            Route::Screenshots => "\u{2303}\u{2318}S",
            Route::Code => "\u{2318}5",
            Route::Workflows => "\u{2318}6",
            Route::Usage => "\u{2318}7",
            Route::Roles => "\u{2318}8",
            Route::Servers => "\u{2318}9",
            Route::Settings => "\u{2318},",
            Route::Graph => "\u{2303}\u{2318}G",
            Route::Timeline => "\u{2303}\u{2318}T",
            Route::Past | Route::Agent => "",
        }
    }

    /// True for the three areas that the old Memory screen was split into.
    pub fn is_memory(self) -> bool {
        matches!(self, Route::Tasks | Route::Notes | Route::Code)
    }

    /// True for the routes that keep the Master row of the sidebar lit: the Master screen, the
    /// full-width Graph and Timeline, the Past agents and an agent in full view.
    pub fn is_master_side(self) -> bool {
        matches!(self, Route::Master | Route::Graph | Route::Timeline | Route::Past | Route::Agent)
    }

    /// The route that shows a tab of the old Memory screen.
    pub fn for_tab(tab: Tab) -> Route {
        match tab {
            Tab::Tasks => Route::Tasks,
            Tab::Worktrees => Route::Code,
            Tab::Shared | Tab::Role | Tab::Artifacts => Route::Notes,
        }
    }
}

/// Something the user can ask for with a key or a menu item. The shortcuts of system.md section 8
/// that exist as functions of the app.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShellCmd {
    Go(Route),
    Back,
    Forward,
    ToggleSidebar,
    ToggleRunPanel,
    FocusMaster,
    /// "New session": stops Master and the agents of this run (after asking) and leaves the centre empty. No key.
    NewSession,
    PauseResume,
    Interrupt,
    Stop,
    AllowOnce,
    AlwaysAllow,
    Deny,
    Save,
    New,
    EditNote,
    Reload,
    /// ⌘−, ⌘= and ⇧⌘0 while the graph is on screen.
    GraphZoomOut,
    GraphZoomIn,
    GraphFit,
    /// ⌘K: search and commands.
    Palette,
    /// ⌘/: the list of shortcuts.
    Shortcuts,
    /// ⌘F: puts the cursor in the filter box of the screen, when it has one.
    Find,
}

/// Every key binding of the shell: keystroke and what it does.
pub fn bindings() -> Vec<(&'static str, ShellCmd)> {
    let mut all: Vec<(&'static str, ShellCmd)> = Route::GO.iter().chain([Route::Graph, Route::Timeline].iter()).filter_map(|r| r.keystroke().map(|k| (k, ShellCmd::Go(*r)))).collect();
    all.extend([
        ("cmd-[", ShellCmd::Back),
        ("cmd-]", ShellCmd::Forward),
        ("cmd-0", ShellCmd::ToggleSidebar),
        ("alt-cmd-0", ShellCmd::ToggleRunPanel),
        ("cmd-l", ShellCmd::FocusMaster),
        ("alt-cmd-p", ShellCmd::PauseResume),
        ("cmd-.", ShellCmd::Interrupt),
        ("shift-cmd-backspace", ShellCmd::Stop),
        ("cmd-enter", ShellCmd::AllowOnce),
        ("alt-cmd-enter", ShellCmd::AlwaysAllow),
        ("cmd-backspace", ShellCmd::Deny),
        ("cmd-s", ShellCmd::Save),
        ("cmd-n", ShellCmd::New),
        ("cmd-e", ShellCmd::EditNote),
        ("cmd-r", ShellCmd::Reload),
        ("cmd--", ShellCmd::GraphZoomOut),
        ("cmd-=", ShellCmd::GraphZoomIn),
        ("shift-cmd-0", ShellCmd::GraphFit),
        ("cmd-k", ShellCmd::Palette),
        ("cmd-/", ShellCmd::Shortcuts),
        ("cmd-f", ShellCmd::Find),
    ]);
    all
}

// ---- widths ------------------------------------------------------------------------------------

/// How the sidebar is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SidebarMode {
    Full,
    Strip,
}

/// The strip shows below 1180 pt of window width, or when the user collapsed the sidebar.
pub fn sidebar_mode(window_width: f32, collapsed: bool) -> SidebarMode {
    if collapsed || window_width < NARROW_BELOW { SidebarMode::Strip } else { SidebarMode::Full }
}

/// Whether the run panel sits beside the centre (true) or opens as a sheet over it (false).
pub fn run_panel_docked(window_width: f32) -> bool {
    window_width >= NARROW_BELOW
}

/// A dragged panel width kept between 200 and 520 (the ends snap).
pub fn clamp_panel(width: f32) -> f32 {
    if width.is_nan() { PANEL_MIN } else { width.clamp(PANEL_MIN, PANEL_MAX) }
}

/// The width of the sidebar on screen.
pub fn sidebar_width(mode: SidebarMode, chosen: Option<f32>) -> f32 {
    match mode {
        SidebarMode::Strip => STRIP_WIDTH,
        SidebarMode::Full => chosen.map_or(SIDEBAR_WIDTH, clamp_panel),
    }
}

/// The tabs of the run panel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RunTab {
    Run,
    Agent,
    Graph,
    Timeline,
}

impl RunTab {
    pub const ALL: [RunTab; 4] = [RunTab::Run, RunTab::Agent, RunTab::Graph, RunTab::Timeline];

    pub fn label(self) -> &'static str {
        match self {
            RunTab::Run => "Run",
            RunTab::Agent => "Agent",
            RunTab::Graph => "Graph",
            RunTab::Timeline => "Timeline",
        }
    }
}

/// The width of the run panel: what the user dragged it to, else 340 on the Run tab and 430 on the
/// Agent tab (the dragged width replaces both). Graph and Timeline use the Run width.
pub fn run_panel_width(chosen: Option<f32>, tab: RunTab) -> f32 {
    match chosen {
        Some(width) => clamp_panel(width),
        None if tab == RunTab::Agent => AGENT_PANEL_WIDTH,
        None => RUN_PANEL_WIDTH,
    }
}

// ---- what is stored in .metal/ui.toml --------------------------------------------------------

/// One panel as stored: its width when the user dragged it, and whether it is collapsed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelPrefs {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    pub collapsed: bool,
}

/// The sizes and collapsed state of the panels of a project window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPrefs {
    pub sidebar: PanelPrefs,
    pub run_panel: PanelPrefs,
    /// What the user opened last, for the palette (newest first, at most twelve).
    pub recent: Vec<super::palette::recent::RecentItem>,
}

impl UiPrefs {
    /// The text of `ui.toml`.
    pub fn to_toml(&self) -> String {
        toml::to_string(self).unwrap_or_default()
    }

    /// Reads the text of `ui.toml`. A file that cannot be read gives the defaults, and a width
    /// outside 200 to 520 is brought back into it.
    pub fn from_toml(text: &str) -> UiPrefs {
        let mut prefs: UiPrefs = toml::from_str(text).unwrap_or_default();
        for panel in [&mut prefs.sidebar, &mut prefs.run_panel] {
            panel.width = panel.width.filter(|w| w.is_finite()).map(clamp_panel);
        }
        prefs.recent.truncate(super::palette::recent::KEEP);
        prefs
    }
}

/// `<project>/.metal/ui.toml`.
pub fn ui_file(project: &str) -> PathBuf {
    Path::new(project).join(".metal").join("ui.toml")
}

/// The stored preferences of a project; the defaults when there is no file.
pub fn load_prefs(project: &str) -> UiPrefs {
    std::fs::read_to_string(ui_file(project)).map(|text| UiPrefs::from_toml(&text)).unwrap_or_default()
}

/// Writes the preferences of a project.
pub fn save_prefs(project: &str, prefs: &UiPrefs) -> std::io::Result<()> {
    let file = ui_file(project);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(file, prefs.to_toml())
}

// ---- time (build.md: one time format) --------------------------------------------------------

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The one time format of the app: the clock ("14:03") for today, "6 Dec 14:03" for another day of
/// this year, "30 Nov 2025" for an older one. `None` for a time that cannot be read.
pub fn time_label(iso: &str, now: i64) -> Option<String> {
    let at = resume_time::parse_iso(iso)?;
    let clock = format!("{:02}:{:02}", at.hour, at.minute);
    let month = MONTHS[(at.month - 1) as usize];
    Some(if resume_time::is_today(now, &at) {
        clock
    } else if resume_time::year_at(now, at.offset) == at.year {
        format!("{} {month} {clock}", at.day)
    } else {
        format!("{} {month} {}", at.day, at.year)
    })
}

/// A length of time: "4 min", "2 h 15 min", "2 h"; under a minute "under 1 min".
pub fn duration_label(seconds: i64) -> String {
    let minutes = seconds.max(0) / 60;
    match (minutes / 60, minutes % 60) {
        (0, 0) => "under 1 min".into(),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// When a limit resets, short: the clock today ("01:10"), else the weekday and clock ("Mon 09:00").
pub fn reset_short(resets_at: &str, now: i64) -> Option<String> {
    let at = resume_time::parse_iso(resets_at)?;
    let clock = format!("{:02}:{:02}", at.hour, at.minute);
    Some(if resume_time::is_today(now, &at) { clock } else { format!("{} {clock}", resume_time::weekday_name(&at)) })
}

/// "Run #7" for the sidecar run id "run-7".
pub fn run_label(run: &str) -> String {
    let digits: String = run.chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
    if digits.is_empty() { run.to_string() } else { format!("Run #{digits}") }
}

/// The name of a usage window: "5-hour", "Week", else the library's wording.
pub fn window_label(kind: &str) -> String {
    match kind {
        "session" => "5-hour".into(),
        "weekly_all" => "Week".into(),
        other => other.replace('_', " "),
    }
}

// ---- the run ---------------------------------------------------------------------------------

/// What the run panel says about the current run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunInfo {
    /// "Run #7".
    pub label: String,
    /// The start of its first agent, ISO.
    pub started: Option<String>,
}

/// The run the run panel names: the run the sidecar is in (`current`, from its usage figures, the same run those figures
/// cover), else the newest run of the agents (the run of the last agent); and when its first agent started.
pub fn current_run_info(agents: &[AgentInfo], current: Option<&str>) -> Option<RunInfo> {
    let run = current.or_else(|| agents.last()?.run.as_deref())?;
    let started = agents
        .iter()
        .filter(|a| a.run.as_deref() == Some(run))
        .filter_map(|a| a.created_at.as_deref())
        .filter_map(|t| resume_time::parse_iso(t).map(|at| (at.epoch, t)))
        .min_by_key(|(epoch, _)| *epoch)
        .map(|(_, t)| t.to_string());
    Some(RunInfo { label: run_label(run), started })
}

/// The Master the Master screen shows: the newest top agent, unless it is over (done, stopped or failed) and belongs to
/// an earlier run than the one the sidecar is in (`run`, from its usage figures). That is a finished session: its
/// conversation is under Crew > Past, and the centre starts empty again, as after "New session", after a reopen whose
/// Master was finished, or in a new project. An open or interrupted Master is shown too: the sidecar continues its run
/// when it opens the project, so it is of the run in `run` (a sidecar before that change left it in an earlier run).
/// Sending to it resumes it. Without a
/// run (an old sidecar) the newest top agent is shown as before.
pub fn current_master<'a>(agents: &'a [AgentInfo], run: Option<&str>) -> Option<&'a AgentInfo> {
    let last = agents.iter().rev().find(|a| a.parent_id.is_none())?;
    match (run, last.run.as_deref()) {
        (Some(current), Some(of)) if !last.status.is_open() && of != current => None,
        _ => Some(last),
    }
}

/// "3 running · 1 paused": the agents of a run by state, only the states that are present.
pub fn agents_breakdown(agents: &[AgentInfo]) -> String {
    let count = |f: fn(AgentStatus) -> bool| agents.iter().filter(|a| f(a.status)).count();
    let parts = [
        (count(|s| matches!(s, AgentStatus::Running | AgentStatus::Starting)), "running"),
        (count(|s| s == AgentStatus::Queued), "queued"),
        (count(|s| s == AgentStatus::Held), "held"),
        (count(|s| s == AgentStatus::Paused), "paused"),
        (count(|s| s == AgentStatus::Interrupted), "interrupted"),
    ];
    let text: Vec<String> = parts.iter().filter(|(n, _)| *n > 0).map(|(n, word)| format!("{n} {word}")).collect();
    if text.is_empty() { "none running".into() } else { text.join(" \u{b7} ") }
}

// ---- the Crew --------------------------------------------------------------------------------

/// A group of the Past list: trees of one outcome.
#[derive(Debug)]
pub struct PastGroup<'a> {
    pub title: &'static str,
    /// Agents in tree order, newest tree first.
    pub agents: Vec<&'a AgentInfo>,
}

/// The agents of the Crew, split.
#[derive(Debug)]
pub struct Crew<'a> {
    /// The tree of the current run, in tree order. Done agents stay here until the run's Master is closed.
    pub live: Vec<&'a AgentInfo>,
    /// The trees of earlier runs and of a closed run, by outcome: Interrupted, Finished, Stopped, Failed.
    pub past: Vec<PastGroup<'a>>,
}

impl Crew<'_> {
    /// How many agents the Past list holds.
    pub fn past_count(&self) -> usize {
        self.past.iter().map(|g| g.agents.len()).sum()
    }
}

/// Splits the agents. A tree is Live while its top agent (a Master) is open, except that an
/// interrupted Master of an earlier run is Past; the current Master stays Live even when
/// interrupted. A tree whose Master is done, stopped or failed is Past.
pub fn crew_split(all: &[AgentInfo]) -> Crew<'_> {
    fn walk<'a>(all: &'a [AgentInfo], parent: &str, out: &mut Vec<&'a AgentInfo>) {
        for agent in all.iter().filter(|a| a.parent_id.as_deref() == Some(parent)) {
            out.push(agent);
            walk(all, &agent.id, out);
        }
    }
    let current = all.iter().rev().find(|a| a.parent_id.is_none()).map(|a| a.id.as_str());
    let roots: Vec<&AgentInfo> = all.iter().filter(|a| a.parent_id.is_none()).collect();
    let is_live = |a: &AgentInfo| match a.status {
        AgentStatus::Interrupted => Some(a.id.as_str()) == current,
        status => status.is_open(),
    };
    let mut live = Vec::new();
    for root in roots.iter().filter(|r| is_live(r)) {
        live.push(*root);
        walk(all, &root.id, &mut live);
    }
    let mut past = Vec::new();
    for (status, title) in [
        (AgentStatus::Interrupted, "Interrupted"),
        (AgentStatus::Done, "Finished"),
        (AgentStatus::Stopped, "Stopped"),
        (AgentStatus::Error, "Failed"),
    ] {
        let mut agents = Vec::new();
        for root in roots.iter().rev().filter(|r| !is_live(r) && r.status == status) {
            agents.push(*root);
            walk(all, &root.id, &mut agents);
        }
        if !agents.is_empty() {
            past.push(PastGroup { title, agents });
        }
    }
    Crew { live, past }
}

/// The live rows below Master, split into agents still open and agents that ended.
#[derive(Debug)]
pub struct LiveRows<'a> {
    pub active: Vec<&'a AgentInfo>,
    pub finished: Vec<&'a AgentInfo>,
    /// How many of the finished agents ended in an error.
    pub failed: usize,
}

/// Splits the live rows by `AgentStatus::is_open`, keeping the order.
pub fn live_split<'a>(live: &[&'a AgentInfo]) -> LiveRows<'a> {
    let (active, finished): (Vec<&AgentInfo>, Vec<&AgentInfo>) = live.iter().copied().partition(|a| a.status.is_open());
    let failed = finished.iter().filter(|a| a.status == AgentStatus::Error).count();
    LiveRows { active, finished, failed }
}

// ---- the billing guard -----------------------------------------------------------------------

/// What the accounts' billing check found, for the shield of the sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Guard {
    /// No account has been checked yet.
    Checking,
    /// Every checked account runs on a subscription login without an API key.
    Passed(Vec<String>),
    /// These accounts failed, each with its reason.
    Failed(Vec<(String, String)>),
}

/// The state of the billing guard from the accounts alone (it does not depend on an agent having started).
pub fn guard(accounts: &[AccountState]) -> Guard {
    let checked: Vec<&AccountState> = accounts.iter().filter(|a| a.checked).collect();
    if checked.is_empty() {
        return Guard::Checking;
    }
    let failed: Vec<(String, String)> =
        checked.iter().filter(|a| !a.ok).map(|a| (a.name.clone(), a.problem.clone().unwrap_or_else(|| "the billing check failed".into()))).collect();
    if failed.is_empty() { Guard::Passed(checked.iter().map(|a| a.name.clone()).collect()) } else { Guard::Failed(failed) }
}

/// "personal and work", "a, b and c".
pub fn names_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

// ---- history -----------------------------------------------------------------------------------

/// The places visited, for ⌘[ and ⌘].
#[derive(Debug, Default, PartialEq)]
pub struct NavHistory {
    back: Vec<Route>,
    forward: Vec<Route>,
}

impl NavHistory {
    /// The user went from `from` to `to`; going forward again is no longer possible.
    pub fn visit(&mut self, from: Route, to: Route) {
        if from == to {
            return;
        }
        self.back.push(from);
        if self.back.len() > 50 {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    pub fn back_target(&self) -> Option<Route> {
        self.back.last().copied()
    }

    pub fn forward_target(&self) -> Option<Route> {
        self.forward.last().copied()
    }

    /// The user went back from `from`.
    pub fn went_back(&mut self, from: Route) {
        self.back.pop();
        self.forward.push(from);
    }

    /// The user went forward from `from`.
    pub fn went_forward(&mut self, from: Route) {
        self.forward.pop();
        self.back.push(from);
    }
}

// ---- state -------------------------------------------------------------------------------------

/// A panel edge being dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    Sidebar { start_x: f32, start_width: f32 },
    RunPanel { start_x: f32, start_width: f32 },
}

/// What the shell of one project window remembers.
pub struct Shell {
    pub prefs: UiPrefs,
    pub run_tab: RunTab,
    /// The run panel is open as a sheet (narrow windows).
    pub sheet_open: bool,
    /// The Crew list shows Past instead of Live.
    pub crew_past: bool,
    /// Runs (by the id of their Master) whose "Finished" group of the Live Crew list is open.
    pub finished_open: HashSet<String>,
    pub history: NavHistory,
    /// The last width of the window, set when it is drawn.
    pub window_width: f32,
    pub drag: Option<Drag>,
    /// Keys of notices the user dismissed.
    pub dismissed: HashSet<String>,
    /// The tab of Notes & artifacts shown last.
    pub notes_tab: Tab,
    /// The waiting item the narrow tray shows.
    pub tray_ix: usize,
    /// The agent whose "Stop…" waits for a yes.
    pub stop_confirm: Option<String>,
    /// "New session" waits for a yes.
    pub new_session_confirm: bool,
    pub focus: FocusHandle,
    /// The composer takes focus when the Master screen is next drawn.
    pub focus_composer: bool,
    /// The Agent tab shows the task instead of the activity.
    pub agent_task_tab: bool,
    /// The placeholders last put in the two composers.
    pub placeholders: (String, String),
    /// The Crew list takes the keys ↑ ↓ and Space while it has focus; this is its row cursor.
    pub crew_focus: FocusHandle,
    /// Left button went down on a window bar and no control took it: the next move drags the window.
    pub window_move_armed: bool,
    pub crew_cursor: Option<String>,
    /// The scroll of the Crew list, so the arrow keys can bring the cursor row into view.
    pub crew_scroll: ScrollHandle,
    /// The Crew list has the focus (set while the window is drawn).
    pub crew_active: bool,
    /// The list of shortcuts (⌘/) is open.
    pub shortcuts_open: bool,
    /// The screen last drawn, how often it changed, and where the switch animation is.
    pub area_route: Route,
    pub area_gen: usize,
    pub area_phase: crate::ui::motion::Phase,
    /// Waiting items: the count last drawn (the sidebar count pops when it grows), the entering phase
    /// of each card by id, the items of the last frame and the ones that were just resolved.
    pub needs_seen: Option<usize>,
    pub needs_gen: usize,
    pub pop: crate::ui::motion::Phase,
    pub card_phases: HashMap<String, crate::ui::motion::Phase>,
    pub needs_prev: Vec<super::needs::NeedItem>,
    pub leaving: Vec<super::needs::Leaving>,
    /// The height each card had when it was last drawn, by place and id (a leaving card collapses from it).
    pub heights: std::rc::Rc<std::cell::RefCell<HashMap<String, f32>>>,
    /// The entering phase of each agent: as a Crew row and as a node of the graph.
    pub agent_phases: HashMap<String, crate::ui::motion::Phase>,
    pub node_phases: HashMap<String, crate::ui::motion::Phase>,
    /// The zoom of the graph as drawn this frame (it eases to the zoom the buttons set).
    pub graph_z: f32,
}

impl Shell {
    pub fn new(project: &str, focus: FocusHandle, crew_focus: FocusHandle) -> Self {
        Self {
            prefs: load_prefs(project),
            run_tab: RunTab::Run,
            sheet_open: false,
            crew_past: false,
            finished_open: HashSet::new(),
            history: NavHistory::default(),
            window_width: 1360.,
            drag: None,
            dismissed: HashSet::new(),
            notes_tab: Tab::Shared,
            tray_ix: 0,
            stop_confirm: None,
            new_session_confirm: false,
            crew_focus,
            window_move_armed: false,
            focus,
            focus_composer: false,
            agent_task_tab: false,
            placeholders: (String::new(), String::new()),
            crew_cursor: None,
            crew_scroll: ScrollHandle::new(),
            crew_active: false,
            shortcuts_open: false,
            area_route: Route::Master,
            area_gen: 0,
            area_phase: crate::ui::motion::Phase::DONE,
            needs_seen: None,
            needs_gen: 0,
            pop: crate::ui::motion::Phase::DONE,
            card_phases: HashMap::new(),
            needs_prev: Vec::new(),
            leaving: Vec::new(),
            heights: Default::default(),
            agent_phases: HashMap::new(),
            node_phases: HashMap::new(),
            graph_z: 1.,
        }
    }

    pub fn sidebar_mode(&self) -> SidebarMode {
        sidebar_mode(self.window_width, self.prefs.sidebar.collapsed)
    }

    /// Whether the run panel is on screen beside the centre (Master screen, docked, not collapsed).
    pub fn run_panel_visible(&self, route: Route) -> bool {
        route == Route::Master && run_panel_docked(self.window_width) && !self.prefs.run_panel.collapsed
    }

    /// Whether the run panel is on screen as a sheet.
    pub fn sheet_visible(&self, route: Route) -> bool {
        route == Route::Master && !run_panel_docked(self.window_width) && self.sheet_open
    }
}

// ---- navigation and commands -------------------------------------------------------------------

/// How a change of route is recorded in the history.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Nav {
    Visit,
    Back,
    Forward,
}

impl AppView {
    /// Shows a route. Every screen change goes through here, so the unsaved-changes guard of the
    /// role, workflow and server editors (and of the note editor) always asks first. Returns true
    /// when the route is shown (or was already), false when a guard asked the user instead.
    pub(super) fn open_screen(&mut self, route: Route, cx: &mut Context<Self>) -> bool {
        self.go(route, Nav::Visit, cx)
    }

    fn go(&mut self, route: Route, nav: Nav, cx: &mut Context<Self>) -> bool {
        let from = self.route;
        if !self.roles_may_leave_for(route, cx) || !self.workflows_may_leave_for(route, cx) || !self.registry_may_leave_for(route, cx) {
            cx.notify();
            return false;
        }
        let mut target = route;
        if route.is_memory() {
            // The areas of the old Memory screen share the note editor's guard, which asks
            // from the tab on screen; until the user answers, that tab stays.
            let tab = match route {
                Route::Tasks => Tab::Tasks,
                Route::Code => Tab::Worktrees,
                _ if self.memory_tab().is_notes_area() => self.memory_tab(),
                _ => self.shell.notes_tab,
            };
            self.memory_goto(tab, cx);
            // When the editor asked first, its tab stays on screen and so does its area.
            target = if self.memory_tab() == tab { route } else { Route::for_tab(self.memory_tab()) };
            if self.memory_tab().is_notes_area() {
                self.shell.notes_tab = self.memory_tab();
            }
        }
        let opened_memory = target.is_memory() && !from.is_memory();
        if target == Route::Past {
            self.shell.crew_past = true;
        }
        if target == Route::Agent && self.selected_agent().is_none() {
            return false;
        }
        self.set_screen(target);
        if opened_memory {
            self.memory_opened();
        }
        if target != Route::Master {
            self.shell.sheet_open = false;
        }
        match nav {
            Nav::Visit => self.shell.history.visit(from, target),
            Nav::Back if from != target => self.shell.history.went_back(from),
            Nav::Forward if from != target => self.shell.history.went_forward(from),
            _ => {}
        }
        self.screen_opened(target, cx);
        target == route
    }

    /// Opens an agent in the run panel: the Master screen with the Agent tab, the panel shown.
    pub(super) fn show_agent(&mut self, agent_id: String, cx: &mut Context<Self>) {
        if !self.open_screen(Route::Master, cx) {
            return;
        }
        let name = self.agents.iter().find(|a| a.id == agent_id).map(|a| a.name.clone()).unwrap_or_else(|| agent_id.clone());
        self.touch_recent(super::palette::recent::AGENT, &agent_id, &name);
        self.select_agent(agent_id);
        self.shell.run_tab = RunTab::Agent;
        self.show_run_panel(cx);
    }

    /// Makes the run panel visible (docked, or as a sheet in a narrow window).
    pub(super) fn show_run_panel(&mut self, cx: &mut Context<Self>) {
        if run_panel_docked(self.shell.window_width) {
            if self.shell.prefs.run_panel.collapsed {
                self.shell.prefs.run_panel.collapsed = false;
                self.save_ui_prefs();
            }
        } else {
            self.shell.sheet_open = true;
        }
        cx.notify();
    }

    /// Opens Master's message box ("Focus Master's message box", ⌘L).
    pub(super) fn focus_master_composer(&mut self, cx: &mut Context<Self>) {
        if self.open_screen(Route::Master, cx) {
            self.shell.focus_composer = true;
        }
        cx.notify();
    }

    /// ⌘0: the sidebar between full and strip.
    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        let collapsed = &mut self.shell.prefs.sidebar.collapsed;
        *collapsed = !*collapsed;
        self.save_ui_prefs();
        cx.notify();
    }

    /// ⌥⌘0: the run panel shown or hidden (a sheet in a narrow window).
    pub(super) fn toggle_run_panel(&mut self, cx: &mut Context<Self>) {
        if run_panel_docked(self.shell.window_width) {
            let collapsed = &mut self.shell.prefs.run_panel.collapsed;
            *collapsed = !*collapsed;
            self.save_ui_prefs();
        } else {
            self.shell.sheet_open = !self.shell.sheet_open;
        }
        cx.notify();
    }

    /// Writes `.metal/ui.toml`. Without a project (and in demo mode) the preferences stay in memory.
    pub(super) fn save_ui_prefs(&self) {
        if !self.has_project || self.demo {
            return;
        }
        if let Err(error) = save_prefs(&self.project, &self.shell.prefs) {
            eprintln!("metal: could not write {}: {error}", ui_file(&self.project).display());
        }
    }

    /// The Master screen's run panel tab to show (the Agent tab needs an agent).
    pub(super) fn set_run_tab(&mut self, tab: RunTab, cx: &mut Context<Self>) {
        self.shell.run_tab = tab;
        cx.notify();
    }

    /// Runs a command of a key or a menu item.
    pub(super) fn run_command(&mut self, cmd: ShellCmd, window: &mut Window, cx: &mut Context<Self>) {
        // While the palette is open it owns the keys: the global bindings (⌘↵, ⌘⌫ ...) would otherwise
        // reach the screen underneath, or hide the key from the palette's text box.
        if self.palette_open() && self.palette_command(cmd, window, cx) {
            return;
        }
        let waiting = super::needs::waiting_total(&self.needs());
        match cmd {
            ShellCmd::Palette => self.open_palette(window, cx),
            ShellCmd::Shortcuts => {
                self.shell.shortcuts_open = !self.shell.shortcuts_open;
                cx.notify();
            }
            ShellCmd::Find => self.find_in_view(window, cx),
            ShellCmd::Go(Route::Graph) => {
                // The same shortcut again returns to Master.
                let route = if self.route == Route::Graph { Route::Master } else { Route::Graph };
                self.open_screen(route, cx);
            }
            ShellCmd::Go(Route::Timeline) => {
                let route = if self.route == Route::Timeline { Route::Master } else { Route::Timeline };
                self.open_screen(route, cx);
            }
            ShellCmd::Go(route) => {
                self.open_screen(route, cx);
            }
            ShellCmd::Back | ShellCmd::Forward => {
                // Inside the Needs-you tray of a narrow window the same keys step through the cards.
                let narrow_tray = self.route == Route::Master && !run_panel_docked(self.shell.window_width) && waiting > 1;
                if narrow_tray && matches!(cmd, ShellCmd::Forward) {
                    self.shell.tray_ix = (self.shell.tray_ix + 1) % waiting;
                } else if narrow_tray {
                    self.shell.tray_ix = (self.shell.tray_ix + waiting - 1) % waiting;
                } else if cmd == ShellCmd::Back {
                    if let Some(target) = self.shell.history.back_target() {
                        self.go(target, Nav::Back, cx);
                    }
                } else if let Some(target) = self.shell.history.forward_target() {
                    self.go(target, Nav::Forward, cx);
                }
                cx.notify();
            }
            ShellCmd::ToggleSidebar => self.toggle_sidebar(cx),
            ShellCmd::ToggleRunPanel => self.toggle_run_panel(cx),
            ShellCmd::FocusMaster => self.focus_master_composer(cx),
            ShellCmd::NewSession => self.new_session(cx),
            ShellCmd::PauseResume => {
                if let Some(agent) = self.command_agent() {
                    self.pause_or_resume(&agent, cx);
                }
            }
            ShellCmd::Interrupt => {
                if let Some(agent) = self.command_agent() {
                    self.request(Command::AgentInterrupt { agent_id: agent.id });
                    cx.notify();
                }
            }
            ShellCmd::Stop => {
                if let Some(agent) = self.command_agent().filter(|a| a.status.is_open() && a.parent_id.is_some()) {
                    self.shell.stop_confirm = Some(agent.id);
                    cx.notify();
                }
            }
            ShellCmd::AllowOnce if self.route == Route::Code => self.commit_from_key(window, cx),
            ShellCmd::AllowOnce if self.send_from_key(window, cx) => {}
            ShellCmd::AllowOnce | ShellCmd::AlwaysAllow | ShellCmd::Deny => self.answer_first_approval(cmd, cx),
            ShellCmd::Save => match self.route {
                Route::Tasks => self.save_task_command(cx),
                Route::Roles => self.roles_save_command(cx),
                Route::Workflows => self.workflow_save_command(cx),
                Route::Servers => self.registry_save_command(cx),
                Route::Notes => self.save_note(cx),
                _ => {}
            },
            ShellCmd::New => match self.route {
                Route::Tasks => self.new_task(window, cx),
                Route::Roles => self.roles_new_command(cx),
                Route::Workflows => self.new_workflow(window, cx),
                Route::Servers => self.open_add_form(window, cx),
                _ => {}
            },
            ShellCmd::EditNote => {
                if self.route == Route::Notes {
                    self.edit_note(window, cx);
                }
            }
            ShellCmd::Reload => match self.route {
                Route::Roles => self.reload_roles(cx),
                Route::Servers => self.check_mcp(None, cx),
                _ => {}
            },
            ShellCmd::GraphZoomOut | ShellCmd::GraphZoomIn | ShellCmd::GraphFit => {
                if self.graph_shown() {
                    self.graph_zoom(cmd, cx);
                }
            }
        }
    }

    /// True while the graph is on screen: full width, or in the run panel.
    pub(super) fn graph_shown(&self) -> bool {
        self.route == Route::Graph
            || (self.route == Route::Master && self.shell.run_tab == RunTab::Graph && (self.shell.run_panel_visible(Route::Master) || self.shell.sheet_visible(Route::Master)))
    }

    /// Esc, from the window's key handler once no dialog had a use for it: cancels a task being dragged.
    /// Returns true when it did something.
    pub(super) fn escape_idle(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if cx.has_active_drag() {
            cx.stop_active_drag(window);
            self.cancel_task_drag();
            cx.notify();
            return true;
        }
        // The run panel as a sheet closes like a popover.
        if self.shell.sheet_visible(self.route) {
            self.shell.sheet_open = false;
            cx.notify();
            return true;
        }
        false
    }

    /// "Back" of a page that has one (the agent in full view, a run, an editor): to the screen before it,
    /// else to Master.
    pub(super) fn go_back_or_master(&mut self, cx: &mut Context<Self>) {
        match self.shell.history.back_target() {
            Some(target) => self.go(target, Nav::Back, cx),
            None => self.open_screen(Route::Master, cx),
        };
    }

    /// Opens the agent of the Agent tab as a full-width view.
    pub(super) fn open_agent_full(&mut self, cx: &mut Context<Self>) {
        self.open_screen(Route::Agent, cx);
    }

    /// The agent a command of the Agent menu is about: the one open in the Agent tab on the Master
    /// screen, otherwise Master.
    pub(super) fn command_agent(&self) -> Option<AgentInfo> {
        let on_agent_tab = self.route == Route::Master && self.shell.run_tab == RunTab::Agent;
        let agent = if on_agent_tab { self.selected_agent() } else { None };
        agent.or_else(|| self.master()).cloned()
    }

    /// Pause, or resume when the agent is paused.
    pub(super) fn pause_or_resume(&mut self, agent: &AgentInfo, cx: &mut Context<Self>) {
        let (label, enabled) = super::pause_button(agent.status);
        if enabled {
            self.request(super::pause_command(agent.id.clone(), label));
            cx.notify();
        }
    }

    /// ⌘↵, ⌥⌘↵ and ⌘⌫ on the oldest waiting approval, while the cards are on screen.
    /// ⌘↵ with the cursor in a message box: sends it. The shell binds ⌘↵ for approvals and a global
    /// binding beats the text box's own, so the box never sees the key (see `commit_from_key`).
    /// Returns whether a box took the key; if none did, the key allows the first approval.
    fn send_from_key(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let question = self.question_inputs.iter().find(|(_, input)| input.focus_handle(cx).is_focused(window)).map(|(id, _)| id.clone());
        if let Some(id) = question {
            self.answer_question(id, window, cx);
            return true;
        }
        if self.master_input.focus_handle(cx).is_focused(window) {
            self.send_to_master(window, cx);
            return true;
        }
        if self.agent_input.focus_handle(cx).is_focused(window) {
            self.send_to_selected(window, cx);
            return true;
        }
        false
    }

    fn answer_first_approval(&mut self, cmd: ShellCmd, cx: &mut Context<Self>) {
        if !matches!(self.route, Route::Master | Route::NeedsYou) {
            return;
        }
        let Some(approval) = self.pending_approvals().min_by(|a, b| a.time.cmp(&b.time)).map(|a| a.id.clone()) else { return };
        let decision = match cmd {
            ShellCmd::AllowOnce => proto::ApprovalDecision::Allow,
            ShellCmd::AlwaysAllow => proto::ApprovalDecision::AllowAlways,
            _ => proto::ApprovalDecision::Deny,
        };
        self.resolve(approval, decision, cx);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use core::prelude::v1::test;
    use metal_protocol::AgentInfo;

    fn agent(id: &str, parent: Option<&str>, status: AgentStatus) -> AgentInfo {
        AgentInfo {
            seq: None,
            id: id.into(),
            parent_id: parent.map(str::to_string),
            role: "developer".into(),
            name: id.into(),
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
            now_since: None,
            role_stale: false,
            ending: None,
            waiting: None,
            reopened: 0,
            context_tokens: None,
            task_id: None,
            tier: None,
        }
    }

    #[test]
    fn the_route_table_has_one_key_per_place() {
        let keys: Vec<&str> = Route::GO.iter().map(|r| r.keystroke().unwrap()).collect();
        assert_eq!(keys, ["cmd-1", "cmd-2", "cmd-3", "cmd-4", "ctrl-cmd-d", "ctrl-cmd-s", "cmd-5", "cmd-6", "cmd-7", "cmd-8", "cmd-9", "cmd-,"]);
        let hints: Vec<&str> = Route::GO.iter().map(|r| r.key_hint()).collect();
        assert_eq!(hints, ["\u{2318}1", "\u{2318}2", "\u{2318}3", "\u{2318}4", "\u{2303}\u{2318}D", "\u{2303}\u{2318}S", "\u{2318}5", "\u{2318}6", "\u{2318}7", "\u{2318}8", "\u{2318}9", "\u{2318},"]);
        let titles: Vec<&str> = Route::GO.iter().map(|r| r.title()).collect();
        assert_eq!(titles, ["Master", "Needs you", "Tasks", "Notes & artifacts", "Designs", "Screenshots", "Code", "Workflows", "Usage", "Roles", "Tool servers", "Settings"]);
        assert_eq!(Route::Graph.keystroke(), Some("ctrl-cmd-g"));
        assert_eq!(Route::Timeline.keystroke(), Some("ctrl-cmd-t"));
        // Past agents and the agent in full view are reached from the sidebar and the panel, with no key.
        assert_eq!((Route::Past.keystroke(), Route::Agent.keystroke()), (None, None));
        assert_eq!(Route::Past.title(), "Crew \u{b7} past agents");
        assert_eq!(Route::Past.icon(), "users");
    }

    #[test]
    fn every_route_has_an_icon_of_the_set() {
        let all = Route::GO.iter().chain([Route::Graph, Route::Timeline, Route::Past, Route::Agent].iter());
        for route in all {
            assert!(crate::ui::icons::icon_svg(route.icon()).is_some(), "{route:?}");
        }
        assert_eq!(Route::Notes.icon(), "book-open");
        assert_eq!(Route::Servers.icon(), "plug");
    }

    #[test]
    fn the_shortcuts_are_unique_and_cover_the_shell() {
        let all = bindings();
        let keys: HashSet<&str> = all.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys.len(), all.len(), "a keystroke is bound twice");
        for (keys, cmd) in [
            ("cmd-0", ShellCmd::ToggleSidebar),
            ("alt-cmd-0", ShellCmd::ToggleRunPanel),
            ("ctrl-cmd-g", ShellCmd::Go(Route::Graph)),
            ("ctrl-cmd-t", ShellCmd::Go(Route::Timeline)),
            ("cmd-l", ShellCmd::FocusMaster),
            ("cmd-.", ShellCmd::Interrupt),
            ("alt-cmd-p", ShellCmd::PauseResume),
            ("shift-cmd-backspace", ShellCmd::Stop),
            ("cmd-[", ShellCmd::Back),
            ("cmd-]", ShellCmd::Forward),
            ("cmd--", ShellCmd::GraphZoomOut),
            ("cmd-=", ShellCmd::GraphZoomIn),
            ("shift-cmd-0", ShellCmd::GraphFit),
            ("cmd-s", ShellCmd::Save),
            ("cmd-n", ShellCmd::New),
            ("cmd-e", ShellCmd::EditNote),
            ("cmd-r", ShellCmd::Reload),
            ("cmd-k", ShellCmd::Palette),
            ("cmd-/", ShellCmd::Shortcuts),
            ("cmd-f", ShellCmd::Find),
        ] {
            assert!(all.contains(&(keys, cmd)), "{keys}");
        }
        for route in Route::GO {
            assert!(all.contains(&(route.keystroke().unwrap(), ShellCmd::Go(route))));
        }
    }

    #[test]
    fn memory_areas_map_to_the_tabs_and_back() {
        assert_eq!(Route::for_tab(Tab::Tasks), Route::Tasks);
        assert_eq!(Route::for_tab(Tab::Worktrees), Route::Code);
        for tab in [Tab::Shared, Tab::Role, Tab::Artifacts] {
            assert_eq!(Route::for_tab(tab), Route::Notes);
            assert!(tab.is_notes_area());
        }
        assert!(!Tab::Tasks.is_notes_area() && !Tab::Worktrees.is_notes_area());
        assert!(Route::Tasks.is_memory() && Route::Notes.is_memory() && Route::Code.is_memory());
        assert!(!Route::Master.is_memory() && !Route::Workflows.is_memory());
        assert!(Route::Graph.is_master_side() && Route::Timeline.is_master_side() && Route::Past.is_master_side() && Route::Agent.is_master_side() && !Route::Usage.is_master_side());
    }

    #[test]
    fn the_sidebar_is_a_strip_below_1180_or_when_collapsed() {
        assert_eq!(sidebar_mode(1360., false), SidebarMode::Full);
        assert_eq!(sidebar_mode(1180., false), SidebarMode::Full);
        assert_eq!(sidebar_mode(1179.9, false), SidebarMode::Strip);
        assert_eq!(sidebar_mode(1000., false), SidebarMode::Strip);
        assert_eq!(sidebar_mode(1600., true), SidebarMode::Strip);
        assert!(run_panel_docked(1180.) && !run_panel_docked(1100.));
        assert_eq!(sidebar_width(SidebarMode::Strip, Some(300.)), 56.);
        assert_eq!(sidebar_width(SidebarMode::Full, None), 252.);
        assert_eq!(sidebar_width(SidebarMode::Full, Some(300.)), 300.);
    }

    #[test]
    fn panel_widths_are_clamped_between_200_and_520() {
        assert_eq!(clamp_panel(100.), 200.);
        assert_eq!(clamp_panel(200.), 200.);
        assert_eq!(clamp_panel(333.), 333.);
        assert_eq!(clamp_panel(520.), 520.);
        assert_eq!(clamp_panel(900.), 520.);
        assert_eq!(clamp_panel(f32::NAN), 200.);
        assert_eq!(sidebar_width(SidebarMode::Full, Some(10.)), 200.);
        assert_eq!(sidebar_width(SidebarMode::Full, Some(999.)), 520.);
    }

    #[test]
    fn the_run_panel_defaults_by_tab_until_the_user_resizes_it() {
        assert_eq!(run_panel_width(None, RunTab::Run), 340.);
        assert_eq!(run_panel_width(None, RunTab::Agent), 430.);
        assert_eq!(run_panel_width(None, RunTab::Graph), 340.);
        assert_eq!(run_panel_width(Some(300.), RunTab::Run), 300.);
        assert_eq!(run_panel_width(Some(300.), RunTab::Agent), 300.);
        assert_eq!(run_panel_width(Some(700.), RunTab::Agent), 520.);
    }

    #[test]
    fn ui_toml_round_trips() {
        let prefs = UiPrefs {
            sidebar: PanelPrefs { width: Some(280.), collapsed: true },
            run_panel: PanelPrefs { width: None, collapsed: false },
            recent: vec![
                crate::view::palette::recent::RecentItem { kind: "agent".into(), key: "a7.6".into(), title: "Developer #2".into(), at: 1_796_677_000 },
                crate::view::palette::recent::RecentItem { kind: "note".into(), key: "shared:notes/x.md".into(), title: "notes/x.md".into(), at: 1_796_676_000 },
            ],
        };
        let text = prefs.to_toml();
        assert!(text.contains("[sidebar]") && text.contains("[run_panel]"), "{text}");
        assert_eq!(UiPrefs::from_toml(&text), prefs);
        // The panels are still read when the list of recent items is empty, and an old file has none.
        let plain = UiPrefs { recent: Vec::new(), ..prefs.clone() };
        assert_eq!(UiPrefs::from_toml(&plain.to_toml()), plain);
        assert_eq!(UiPrefs::from_toml("[sidebar]\nwidth = 300.0\n").recent, Vec::new());
        // More than twelve are cut to the newest twelve.
        let many = UiPrefs { recent: (0..20).map(|n| crate::view::palette::recent::RecentItem { kind: "run".into(), key: format!("w{n}"), title: String::new(), at: n }).collect(), ..UiPrefs::default() };
        assert_eq!(UiPrefs::from_toml(&many.to_toml()).recent.len(), 12);
        assert_eq!(UiPrefs::from_toml(&UiPrefs::default().to_toml()), UiPrefs::default());
    }

    #[test]
    fn ui_toml_survives_bad_input() {
        assert_eq!(UiPrefs::from_toml(""), UiPrefs::default());
        assert_eq!(UiPrefs::from_toml("this is not toml ["), UiPrefs::default());
        // Unknown keys are ignored, missing ones default, and widths come back into range.
        let prefs = UiPrefs::from_toml("future = 1\n[sidebar]\nwidth = 50.0\n[run_panel]\nwidth = 9999.0\ncollapsed = true\n");
        assert_eq!(prefs.sidebar, PanelPrefs { width: Some(200.), collapsed: false });
        assert_eq!(prefs.run_panel, PanelPrefs { width: Some(520.), collapsed: true });
    }

    #[test]
    fn ui_toml_is_stored_in_the_project_and_read_back() {
        let dir = std::env::temp_dir().join(format!("metal-ui-toml-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let project = dir.to_string_lossy().into_owned();
        assert_eq!(load_prefs(&project), UiPrefs::default());
        let prefs = UiPrefs { sidebar: PanelPrefs { width: Some(300.), collapsed: false }, run_panel: PanelPrefs { width: Some(410.), collapsed: true }, recent: Vec::new() };
        save_prefs(&project, &prefs).unwrap();
        assert!(dir.join(".metal/ui.toml").is_file());
        assert_eq!(load_prefs(&project), prefs);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn times_use_one_format() {
        // 2026-12-07T15:20:00Z
        let now = 1_796_656_800;
        assert_eq!(time_label("2026-12-07T14:03:00.000+01:00", now).as_deref(), Some("14:03"));
        assert_eq!(time_label("2026-12-06T09:30:00.000+01:00", now).as_deref(), Some("6 Dec 09:30"));
        assert_eq!(time_label("2026-01-02T23:59:00.000+01:00", now).as_deref(), Some("2 Jan 23:59"));
        assert_eq!(time_label("2025-11-30T09:30:00.000+01:00", now).as_deref(), Some("30 Nov 2025"));
        assert_eq!(time_label("yesterday", now), None);
        assert_eq!(duration_label(0), "under 1 min");
        assert_eq!(duration_label(59), "under 1 min");
        assert_eq!(duration_label(4 * 60), "4 min");
        assert_eq!(duration_label(60 * 60), "1 h");
        assert_eq!(duration_label(2 * 3600 + 15 * 60), "2 h 15 min");
        assert_eq!(duration_label(-5), "under 1 min");
        assert_eq!(reset_short("2026-12-07T17:05:00.000+01:00", now).as_deref(), Some("17:05"));
        assert_eq!(reset_short("2026-12-10T08:00:00.000+01:00", now).as_deref(), Some("Thu 08:00"));
    }

    #[test]
    fn the_master_in_view_is_the_newest_unless_it_is_over_and_of_an_earlier_run() {
        let top = |id: &str, status: AgentStatus, run: &str| {
            let mut a = agent(id, None, status);
            a.run = Some(run.into());
            a
        };
        let live = [top("a1", AgentStatus::Stopped, "run-6"), top("a2", AgentStatus::Idle, "run-7")];
        assert_eq!(current_master(&live, Some("run-7")).map(|a| a.id.as_str()), Some("a2"));
        // After a New session the sidecar is in run-8: a Master that is over belongs to the past, the centre starts empty.
        let over = [top("a1", AgentStatus::Done, "run-6"), top("a2", AgentStatus::Stopped, "run-7")];
        assert!(current_master(&over, Some("run-8")).is_none());
        // A Master that is over but of this run stays in view, as it always did.
        assert_eq!(current_master(&over, Some("run-7")).map(|a| a.id.as_str()), Some("a2"));
        // An interrupted Master of an earlier run is the one the next message resumes: it stays in view.
        let quit = [top("a1", AgentStatus::Interrupted, "run-7")];
        assert_eq!(current_master(&quit, Some("run-8")).map(|a| a.id.as_str()), Some("a1"));
        // Its children are no Master; without a run (an older sidecar) nothing changes.
        assert_eq!(current_master(&over, None).map(|a| a.id.as_str()), Some("a2"));
        assert!(current_master(&[], Some("run-8")).is_none());
    }

    #[test]
    fn the_run_is_named_and_dated_from_its_agents() {
        assert_eq!(run_label("run-7"), "Run #7");
        assert_eq!(run_label("run-12"), "Run #12");
        assert_eq!(run_label("main"), "main");
        assert_eq!(window_label("session"), "5-hour");
        assert_eq!(window_label("weekly_all"), "Week");
        assert_eq!(window_label("weekly_opus"), "weekly opus");
        assert_eq!(current_run_info(&[], None), None);
        let mut a = agent("a1", None, AgentStatus::Done);
        a.run = Some("run-6".into());
        a.created_at = Some("2026-12-06T10:00:00.000+01:00".into());
        let mut b = agent("a2", None, AgentStatus::Idle);
        b.run = Some("run-7".into());
        b.created_at = Some("2026-12-07T10:00:00.000+01:00".into());
        let mut c = agent("a3", Some("a2"), AgentStatus::Running);
        c.run = Some("run-7".into());
        c.created_at = Some("2026-12-07T09:50:00.000+01:00".into());
        let info = current_run_info(&[a.clone(), b.clone(), c.clone()], None).unwrap();
        assert_eq!(info.label, "Run #7");
        assert_eq!(info.started.as_deref(), Some("2026-12-07T09:50:00.000+01:00"));
        // The label follows the run the figures are of: the sidecar's run, not the run of the last agent.
        let of_six = current_run_info(&[a.clone(), b.clone(), c.clone()], Some("run-6")).unwrap();
        assert_eq!((of_six.label.as_str(), of_six.started.as_deref()), ("Run #6", Some("2026-12-06T10:00:00.000+01:00")));
        let none_yet = current_run_info(&[a, b, c], Some("run-8")).unwrap();
        assert_eq!((none_yet.label.as_str(), none_yet.started), ("Run #8", None));
    }

    #[test]
    fn the_run_breakdown_names_only_the_states_that_exist() {
        assert_eq!(agents_breakdown(&[]), "none running");
        let all = [AgentStatus::Running, AgentStatus::Starting, AgentStatus::Paused, AgentStatus::Done, AgentStatus::Queued, AgentStatus::Held, AgentStatus::Interrupted]
            .map(|s| agent("x", None, s));
        assert_eq!(agents_breakdown(&all), "2 running \u{b7} 1 queued \u{b7} 1 held \u{b7} 1 paused \u{b7} 1 interrupted");
        assert_eq!(agents_breakdown(&all[3..4]), "none running");
    }

    fn ids(list: &[&AgentInfo]) -> Vec<String> {
        list.iter().map(|a| a.id.clone()).collect()
    }

    #[test]
    fn done_agents_stay_live_until_their_master_is_closed() {
        let all = [
            agent("m1", None, AgentStatus::Idle),
            agent("l1", Some("m1"), AgentStatus::Running),
            agent("p1", Some("l1"), AgentStatus::Done),
            agent("e1", Some("m1"), AgentStatus::Error),
        ];
        let crew = crew_split(&all);
        assert_eq!(ids(&crew.live), ["m1", "l1", "p1", "e1"]);
        assert!(crew.past.is_empty());
        // The Master is closed: the whole tree is Past, under the outcome of its Master.
        let closed = [
            agent("m1", None, AgentStatus::Done),
            agent("l1", Some("m1"), AgentStatus::Done),
            agent("p1", Some("l1"), AgentStatus::Done),
        ];
        let crew = crew_split(&closed);
        assert!(crew.live.is_empty());
        assert_eq!(crew.past.len(), 1);
        assert_eq!(crew.past[0].title, "Finished");
        assert_eq!(ids(&crew.past[0].agents), ["m1", "l1", "p1"]);
        assert_eq!(crew.past_count(), 3);
    }

    #[test]
    fn past_groups_come_in_order_newest_tree_first() {
        let all = [
            agent("m1", None, AgentStatus::Stopped),
            agent("m2", None, AgentStatus::Error),
            agent("m3", None, AgentStatus::Done),
            agent("c3", Some("m3"), AgentStatus::Done),
            agent("m4", None, AgentStatus::Done),
            agent("m5", None, AgentStatus::Interrupted),
            agent("m6", None, AgentStatus::Idle),
        ];
        let crew = crew_split(&all);
        assert_eq!(ids(&crew.live), ["m6"]);
        let titles: Vec<&str> = crew.past.iter().map(|g| g.title).collect();
        assert_eq!(titles, ["Interrupted", "Finished", "Stopped", "Failed"]);
        assert_eq!(ids(&crew.past[0].agents), ["m5"]);
        assert_eq!(ids(&crew.past[1].agents), ["m4", "m3", "c3"]);
    }

    #[test]
    fn only_the_current_master_stays_live_when_interrupted() {
        let all = [
            agent("m1", None, AgentStatus::Interrupted),
            agent("c1", Some("m1"), AgentStatus::Interrupted),
            agent("m2", None, AgentStatus::Interrupted),
            agent("c2", Some("m2"), AgentStatus::Interrupted),
        ];
        let crew = crew_split(&all);
        assert_eq!(ids(&crew.live), ["m2", "c2"]);
        assert_eq!(ids(&crew.past[0].agents), ["m1", "c1"]);
    }

    #[test]
    fn live_split_by_status() {
        let all = [
            agent("a", Some("m"), AgentStatus::Done),
            agent("b", Some("m"), AgentStatus::Interrupted),
            agent("c", Some("a"), AgentStatus::Error),
            agent("d", Some("m"), AgentStatus::Stopped),
            agent("e", Some("m"), AgentStatus::Error),
        ];
        let refs: Vec<&AgentInfo> = all.iter().collect();
        let split = live_split(&refs);
        let ids = |v: &[&AgentInfo]| v.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&split.active), ["b"]);
        assert_eq!(ids(&split.finished), ["a", "c", "d", "e"]);
        assert_eq!(split.failed, 2);
    }

    #[test]
    fn live_split_nothing_finished() {
        let all = [agent("a", Some("m"), AgentStatus::Interrupted)];
        let refs: Vec<&AgentInfo> = all.iter().collect();
        let split = live_split(&refs);
        assert_eq!(split.active.len(), 1);
        assert!(split.finished.is_empty());
        assert_eq!(split.failed, 0);
    }

    fn account(name: &str, checked: bool, ok: bool, problem: Option<&str>) -> AccountState {
        AccountState {
            name: name.into(),
            config_dir: "/".into(),
            plan: None,
            ok,
            checked,
            problem: problem.map(str::to_string),
            usage: vec![],
            paused: false,
            pause_reason: None,
            resumes_at: None,
            active: 0,
            queued: 0,
        }
    }

    #[test]
    fn the_billing_guard_reads_the_accounts_alone() {
        assert_eq!(guard(&[]), Guard::Checking);
        assert_eq!(guard(&[account("a", false, true, None)]), Guard::Checking);
        assert_eq!(guard(&[account("personal", true, true, None), account("work", true, true, None)]), Guard::Passed(vec!["personal".into(), "work".into()]));
        assert_eq!(
            guard(&[account("personal", true, true, None), account("work", true, false, Some("ANTHROPIC_API_KEY is set"))]),
            Guard::Failed(vec![("work".into(), "ANTHROPIC_API_KEY is set".into())])
        );
        // An unchecked account does not count against the others.
        assert_eq!(guard(&[account("a", false, false, None), account("b", true, true, None)]), Guard::Passed(vec!["b".into()]));
        assert_eq!(names_list(&["personal".into(), "work".into()]), "personal and work");
        assert_eq!(names_list(&["a".into(), "b".into(), "c".into()]), "a, b and c");
        assert_eq!(names_list(&["a".into()]), "a");
    }

    #[test]
    fn history_goes_back_and_forward() {
        let mut h = NavHistory::default();
        assert_eq!(h.back_target(), None);
        h.visit(Route::Master, Route::Tasks);
        h.visit(Route::Tasks, Route::Tasks);
        h.visit(Route::Tasks, Route::Roles);
        assert_eq!(h.back_target(), Some(Route::Tasks));
        h.went_back(Route::Roles);
        assert_eq!(h.back_target(), Some(Route::Master));
        assert_eq!(h.forward_target(), Some(Route::Roles));
        h.went_forward(Route::Tasks);
        assert_eq!(h.back_target(), Some(Route::Tasks));
        assert_eq!(h.forward_target(), None);
        // A new visit drops what could be gone forward to.
        h.went_back(Route::Roles);
        h.visit(Route::Tasks, Route::Usage);
        assert_eq!(h.forward_target(), None);
    }
}
