//! The command registry of the palette (round3.md 4f): what `>` lists, when each command applies and
//! what it runs. The keys shown are taken from the shell's own tables, and a test holds them to it.

use metal_protocol::{AgentStatus, RunStatus};

use super::super::memory::code::CodeTab;
use super::super::shell::{Route, ShellCmd};
use super::super::workflows::{can_resume_run, can_stop_run, pause_run_label, run_title};
use super::index::Facts;
use super::rank::{Action, Group, IconSpec, Item};
use crate::ui::glyph::Status;

/// What a command does when it runs.
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    /// A command of the shell: the key, the menu item and the palette do the same.
    Shell(ShellCmd),
    CodeTab(CodeTab),
    NewTask,
    ClearDone,
    PauseResumeAgent(String),
    InterruptAgent(String),
    StopAgent(String),
    RestartAgent(String),
    ShowBackground,
    PauseAll,
    AllowOnce,
    AlwaysAllow,
    Deny,
    RunWorkflow(String),
    StopRun(String),
    PauseRun(String),
    ResumeRun(String),
    ResumeAccount(String),
    CheckServers,
    ReloadRoles,
    CleanupAll,
    OptimizeNotes,
    Commit,
    Push,
    Pull,
    Fetch,
    NewBranch,
    OpenPr(String),
    Switch(String),
    ExportUsage,
    OpenProject,
    OpenRecent(String),
    CloseWindow,
}

/// Whether a command is offered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Applicable {
    Yes,
    /// Not listed.
    No,
    /// Listed grey, with this reason instead of its description.
    Disabled(String),
}

/// One command of the fixed table.
pub struct Spec {
    pub id: &'static str,
    pub title: &'static str,
    pub group: Group,
    pub icon: &'static str,
    pub keywords: &'static str,
    /// The key as shown; `None` when it has none.
    pub keys: Option<&'static str>,
    pub description: &'static str,
    pub cmd: Cmd,
    pub enabled: fn(&Facts) -> Applicable,
}

fn always(_: &Facts) -> Applicable {
    Applicable::Yes
}

fn yes_if(condition: bool) -> Applicable {
    if condition { Applicable::Yes } else { Applicable::No }
}

fn run_panel_has_a_place(f: &Facts) -> Applicable {
    yes_if(f.route.is_master_side() || !f.docked)
}

fn approval_waits(f: &Facts) -> Applicable {
    yes_if(f.pending_approvals > 0)
}

fn done_tasks_exist(f: &Facts) -> Applicable {
    yes_if(f.done_tasks() > 0)
}

fn repository(f: &Facts) -> Applicable {
    yes_if(f.has_repo())
}

fn commit_enabled(f: &Facts) -> Applicable {
    match (f.has_repo(), f.staged) {
        (false, _) => Applicable::No,
        (true, 0) => Applicable::Disabled("nothing is staged".into()),
        _ => Applicable::Yes,
    }
}

fn remote_action(f: &Facts, offered: bool) -> Applicable {
    match (f.has_repo() && offered, f.remote_busy) {
        (false, _) => Applicable::No,
        (true, Some(reason)) => Applicable::Disabled(reason.into()),
        (true, None) => Applicable::Yes,
    }
}

fn push_enabled(f: &Facts) -> Applicable {
    remote_action(f, f.git.is_some_and(|g| g.ahead > 0))
}

fn pull_enabled(f: &Facts) -> Applicable {
    remote_action(f, f.git.is_some_and(|g| g.upstream.is_some()))
}

fn fetch_enabled(f: &Facts) -> Applicable {
    remote_action(f, f.git.is_some_and(|g| g.remote.is_some()))
}

fn can_save(f: &Facts) -> Applicable {
    yes_if(f.can_save)
}

fn can_edit_note(f: &Facts) -> Applicable {
    yes_if(f.notes_editable)
}

fn graph_on_screen(f: &Facts) -> Applicable {
    yes_if(f.graph_shown)
}

fn back_possible(f: &Facts) -> Applicable {
    yes_if(f.can_back)
}

fn forward_possible(f: &Facts) -> Applicable {
    yes_if(f.can_forward)
}

fn several_running(f: &Facts) -> Applicable {
    yes_if(f.agents.iter().filter(|a| a.status == AgentStatus::Running).count() >= 2)
}

fn session_to_leave(f: &Facts) -> Applicable {
    yes_if(f.can_new_session)
}

fn background_tasks_exist(f: &Facts) -> Applicable {
    yes_if(f.background_tasks > 0)
}

fn cleanup_possible(f: &Facts) -> Applicable {
    yes_if(f.cleanup_available)
}

fn open_pr(f: &Facts) -> Applicable {
    yes_if(f.has_repo() && f.pr_branch.is_some())
}

/// The fixed commands, in no particular order (the groups and the titles order them on screen).
/// Per agent, workflow, run, account, branch and project commands are made by [`commands`].
pub static SPECS: &[Spec] = &[
    Spec { id: "back", title: "Back", group: Group::CmdGoTo, icon: "arrow-left", keywords: "previous screen history", keys: Some("\u{2318}["), description: "", cmd: Cmd::Shell(ShellCmd::Back), enabled: back_possible },
    Spec { id: "forward", title: "Forward", group: Group::CmdGoTo, icon: "chevron-right", keywords: "next screen history", keys: Some("\u{2318}]"), description: "", cmd: Cmd::Shell(ShellCmd::Forward), enabled: forward_possible },
    Spec { id: "focus-master", title: "Focus Master\u{2019}s message box", group: Group::CmdPanels, icon: "bot", keywords: "message write chat composer", keys: Some("\u{2318}L"), description: "", cmd: Cmd::Shell(ShellCmd::FocusMaster), enabled: always },
    Spec { id: "pause-all", title: "Pause every agent in this run", group: Group::CmdAgents, icon: "pause", keywords: "stop running all", keys: None, description: "sends Pause to each running agent", cmd: Cmd::PauseAll, enabled: several_running },
    Spec { id: "new-session", title: "New session", group: Group::CmdAgents, icon: "plus", keywords: "start over fresh reset master clear stop agents", keys: None, description: "stops Master and the open agents; asks first", cmd: Cmd::Shell(ShellCmd::NewSession), enabled: session_to_leave },
    Spec { id: "show-background", title: "Show background tasks", group: Group::CmdAgents, icon: "terminal", keywords: "background processes running tasks", keys: None, description: "lists what agents left running; stop or kill them", cmd: Cmd::ShowBackground, enabled: background_tasks_exist },
    Spec { id: "allow-once", title: "Allow once", group: Group::CmdNeeds, icon: "check", keywords: "approve approval permission", keys: Some("\u{2318}\u{21b5}"), description: "the oldest waiting approval", cmd: Cmd::AllowOnce, enabled: approval_waits },
    Spec { id: "always-allow", title: "Always allow for this role", group: Group::CmdNeeds, icon: "shield-check", keywords: "approve approval permission", keys: Some("\u{2325}\u{2318}\u{21b5}"), description: "the oldest waiting approval", cmd: Cmd::AlwaysAllow, enabled: approval_waits },
    Spec { id: "deny", title: "Deny", group: Group::CmdNeeds, icon: "ban", keywords: "refuse reject approval permission", keys: Some("\u{2318}\u{232b}"), description: "the oldest waiting approval", cmd: Cmd::Deny, enabled: approval_waits },
    Spec { id: "new-task", title: "New task", group: Group::CmdTasks, icon: "plus", keywords: "add task board", keys: Some("\u{2318}N"), description: "", cmd: Cmd::NewTask, enabled: always },
    Spec { id: "clear-done", title: "Clear done tasks\u{2026}", group: Group::CmdTasks, icon: "trash-2", keywords: "remove finished tasks", keys: None, description: "asks first", cmd: Cmd::ClearDone, enabled: done_tasks_exist },
    Spec { id: "check-servers", title: "Check all tool servers", group: Group::CmdTools, icon: "refresh-cw", keywords: "mcp servers connection", keys: Some("\u{2318}R"), description: "", cmd: Cmd::CheckServers, enabled: always },
    Spec { id: "reload-roles", title: "Reload roles", group: Group::CmdTools, icon: "refresh-cw", keywords: "role files", keys: Some("\u{2318}R"), description: "reads the role folders again", cmd: Cmd::ReloadRoles, enabled: always },
    Spec { id: "cleanup-all", title: "Clean up notes and artifacts", group: Group::CmdTools, icon: "trash-2", keywords: "cleanup clean duplicates stale memory trash", keys: None, description: "removes duplicates, stale notes and old artifacts; restorable from the trash", cmd: Cmd::CleanupAll, enabled: cleanup_possible },
    Spec { id: "optimize-notes", title: "Optimize all notes", group: Group::CmdTools, icon: "zap", keywords: "optimize merge shorten memory cleanup", keys: None, description: "a small model merges and shortens the notes; can be undone", cmd: Cmd::OptimizeNotes, enabled: cleanup_possible },
    Spec { id: "commit", title: "Commit staged changes", group: Group::CmdCode, icon: "git-commit-horizontal", keywords: "git", keys: None, description: "uses the message in the commit box", cmd: Cmd::Commit, enabled: commit_enabled },
    Spec { id: "push", title: "Push", group: Group::CmdCode, icon: "upload", keywords: "git remote", keys: None, description: "asks first", cmd: Cmd::Push, enabled: push_enabled },
    Spec { id: "pull", title: "Pull", group: Group::CmdCode, icon: "download", keywords: "git remote", keys: None, description: "fast-forward only; asks first", cmd: Cmd::Pull, enabled: pull_enabled },
    Spec { id: "fetch", title: "Fetch", group: Group::CmdCode, icon: "refresh-cw", keywords: "git remote", keys: None, description: "asks first", cmd: Cmd::Fetch, enabled: fetch_enabled },
    Spec { id: "new-branch", title: "New branch\u{2026}", group: Group::CmdCode, icon: "git-branch", keywords: "git create", keys: None, description: "", cmd: Cmd::NewBranch, enabled: repository },
    Spec { id: "export-usage", title: "Export usage as CSV\u{2026}", group: Group::CmdUsage, icon: "download", keywords: "tokens cost report csv", keys: None, description: "", cmd: Cmd::ExportUsage, enabled: always },
    Spec { id: "save", title: "Save", group: Group::CmdEditing, icon: "check", keywords: "write", keys: Some("\u{2318}S"), description: "", cmd: Cmd::Shell(ShellCmd::Save), enabled: can_save },
    Spec { id: "edit-note", title: "Edit note", group: Group::CmdEditing, icon: "square-pen", keywords: "write notes", keys: Some("\u{2318}E"), description: "", cmd: Cmd::Shell(ShellCmd::EditNote), enabled: can_edit_note },
    Spec { id: "zoom-in", title: "Graph zoom in", group: Group::CmdEditing, icon: "plus", keywords: "bigger network", keys: Some("\u{2318}="), description: "", cmd: Cmd::Shell(ShellCmd::GraphZoomIn), enabled: graph_on_screen },
    Spec { id: "zoom-out", title: "Graph zoom out", group: Group::CmdEditing, icon: "minus", keywords: "smaller network", keys: Some("\u{2318}\u{2212}"), description: "", cmd: Cmd::Shell(ShellCmd::GraphZoomOut), enabled: graph_on_screen },
    Spec { id: "zoom-fit", title: "Graph zoom to fit", group: Group::CmdEditing, icon: "scan", keywords: "fit whole network", keys: Some("\u{21e7}\u{2318}0"), description: "", cmd: Cmd::Shell(ShellCmd::GraphFit), enabled: graph_on_screen },
    Spec { id: "open-project", title: "Open Project\u{2026}", group: Group::CmdApp, icon: "folder-open", keywords: "folder window", keys: Some("\u{2318}O"), description: "", cmd: Cmd::OpenProject, enabled: always },
    Spec { id: "close-window", title: "Close window", group: Group::CmdApp, icon: "x", keywords: "quit project", keys: Some("\u{2318}W"), description: "agents are interrupted and can resume", cmd: Cmd::CloseWindow, enabled: always },
];

// ---- showing the keys --------------------------------------------------------------------------

/// A binding in GPUI's notation as the app shows it: `alt-cmd-0` is `⌥⌘0`, `cmd-enter` is `⌘↵`.
/// The modifiers come in the order of the Mac menus: control, option, shift, command.
pub fn display_keys(keystroke: &str) -> String {
    let (mut ctrl, mut alt, mut shift, mut cmd) = (false, false, false, false);
    let mut rest = keystroke;
    loop {
        if let Some(r) = rest.strip_prefix("ctrl-") {
            ctrl = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("alt-") {
            alt = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("shift-") {
            shift = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("cmd-") {
            cmd = true;
            rest = r;
        } else {
            break;
        }
    }
    let key = match rest {
        "enter" => "\u{21b5}".to_string(),
        "backspace" => "\u{232b}".to_string(),
        "escape" => "\u{238b}".to_string(),
        "tab" => "\u{21e5}".to_string(),
        "-" => "\u{2212}".to_string(),
        other => other.to_uppercase(),
    };
    format!("{}{}{}{}{key}", if ctrl { "\u{2303}" } else { "" }, if alt { "\u{2325}" } else { "" }, if shift { "\u{21e7}" } else { "" }, if cmd { "\u{2318}" } else { "" })
}

// ---- the list ------------------------------------------------------------------------------------

fn item(id: String, title: String, group: Group, icon: IconSpec, keywords: &[&str], keys: Option<&str>, description: &str, cmd: Cmd, applicable: Applicable) -> Option<Item> {
    let disabled = match applicable {
        Applicable::No => return None,
        Applicable::Disabled(reason) => Some(reason),
        Applicable::Yes => None,
    };
    let detail = disabled.clone().unwrap_or_else(|| description.to_string());
    let mut item = Item::new(group, format!("cmd:{id}"), title, icon, Action::Command(cmd)).secondary(keywords.iter().map(|k| k.to_string()).chain([group.label().to_string()])).detail(detail).keys(keys);
    item.disabled = disabled;
    Some(item)
}

/// Every command that applies in this state, fixed and made per agent, workflow, run, account,
/// branch and project. Their order here is not the order on screen; ranking sorts them.
pub fn commands(f: &Facts) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    let mut add = |item: Option<Item>| out.extend(item);

    // Go to.
    for route in Route::GO.iter().chain([Route::Graph, Route::Timeline].iter()) {
        add(item(format!("go:{route:?}"), route.title().to_string(), Group::CmdGoTo, IconSpec::Icon(route.icon()), &["go to", "open", "area"], Some(route.key_hint()), "", Cmd::Shell(ShellCmd::Go(*route)), Applicable::Yes));
    }
    for tab in CodeTab::ALL {
        add(item(format!("code-tab:{}", tab.label()), format!("Code: {}", tab.label()), Group::CmdGoTo, IconSpec::Icon(Route::Code.icon()), &["go to", "git"], None, "", Cmd::CodeTab(tab), Applicable::Yes));
    }

    // Panels.
    add(item(
        "sidebar".into(),
        if f.sidebar_collapsed { "Show sidebar" } else { "Hide sidebar" }.into(),
        Group::CmdPanels,
        IconSpec::Icon("panel-left"),
        &["toggle panel strip"],
        Some("\u{2318}0"),
        "",
        Cmd::Shell(ShellCmd::ToggleSidebar),
        Applicable::Yes,
    ));
    add(item(
        "run-panel".into(),
        if f.run_panel_shown { "Hide run panel" } else { "Show run panel" }.into(),
        Group::CmdPanels,
        IconSpec::Icon("panel-right"),
        &["toggle panel"],
        Some("\u{2325}\u{2318}0"),
        "",
        Cmd::Shell(ShellCmd::ToggleRunPanel),
        run_panel_has_a_place(f),
    ));

    // Agents: one row each.
    for agent in f.agents.iter().filter(|a| a.status.is_open()) {
        let is_target = f.command_agent == Some(agent.id.as_str());
        let status = IconSpec::Status(Status::from(agent.status));
        let (word, enabled) = super::super::pause_button(agent.status);
        let pause = if enabled { Applicable::Yes } else { Applicable::Disabled("it has no turn to pause".into()) };
        add(item(
            format!("pause:{}", agent.id),
            format!("{} {}", if word == "Resume" { "Resume" } else { "Pause" }, agent.name),
            Group::CmdAgents,
            if word == "Resume" { IconSpec::Icon("play") } else { IconSpec::Icon("pause") },
            &[&agent.role],
            is_target.then_some("\u{2325}\u{2318}P"),
            if word == "Resume" { "continues where it stopped" } else { "holds its slot until you resume it" },
            Cmd::PauseResumeAgent(agent.id.clone()),
            pause,
        ));
        add(item(
            format!("interrupt:{}", agent.id),
            format!("Interrupt {}", agent.name),
            Group::CmdAgents,
            status,
            &[&agent.role, "cancel turn"],
            is_target.then_some("\u{2318}."),
            "ends the current turn only",
            Cmd::InterruptAgent(agent.id.clone()),
            yes_if(matches!(agent.status, AgentStatus::Running | AgentStatus::NeedsApproval)),
        ));
        add(item(
            format!("stop:{}", agent.id),
            format!("Stop {}\u{2026}", agent.name),
            Group::CmdAgents,
            IconSpec::Icon("circle-stop"),
            &[&agent.role, "end kill"],
            is_target.then_some("\u{21e7}\u{2318}\u{232b}"),
            "asks first, says what is lost",
            Cmd::StopAgent(agent.id.clone()),
            yes_if(agent.parent_id.is_some()),
        ));
        add(item(
            format!("restart:{}", agent.id),
            format!("Restart {} with current role settings", agent.name),
            Group::CmdAgents,
            IconSpec::Icon("refresh-cw"),
            &[&agent.role, "reload role reset session"],
            None,
            if agent.role_stale { "its role changed since it started; asks first" } else { "interrupts the turn, keeps the conversation; asks first" },
            Cmd::RestartAgent(agent.id.clone()),
            Applicable::Yes,
        ));
    }
    for spec in SPECS {
        let applicable = (spec.enabled)(f);
        add(item(spec.id.into(), spec.title.into(), spec.group, IconSpec::Icon(spec.icon), &[spec.keywords], spec.keys, spec.description, spec.cmd.clone(), applicable));
    }

    // Workflows and their runs.
    for def in f.workflows.iter().filter(|w| w.error.is_none()) {
        add(item(
            format!("run-workflow:{}", def.name),
            format!("Run workflow {}\u{2026}", def.name),
            Group::CmdWorkflows,
            IconSpec::Icon("workflow"),
            &["start", "begin"],
            None,
            "asks what it should work on",
            Cmd::RunWorkflow(def.name.clone()),
            Applicable::Yes,
        ));
    }
    for run in f.runs.iter().filter(|r| matches!(r.status, RunStatus::Running | RunStatus::Interrupted)) {
        let title = run_title(run);
        add(item(format!("stop-run:{}", run.id), format!("Stop run {title}\u{2026}"), Group::CmdWorkflows, IconSpec::Icon("circle-stop"), &["end workflow"], None, "asks first", Cmd::StopRun(run.id.clone()), yes_if(can_stop_run(run))));
        if can_resume_run(run) {
            add(item(format!("resume-run:{}", run.id), format!("Resume run {title}"), Group::CmdWorkflows, IconSpec::Icon("play"), &["continue workflow"], None, "", Cmd::ResumeRun(run.id.clone()), Applicable::Yes));
        } else if let Some(label) = pause_run_label(run) {
            let resume = label == "Resume run";
            let (id, cmd) = if resume { ("resume-run", Cmd::ResumeRun(run.id.clone())) } else { ("pause-run", Cmd::PauseRun(run.id.clone())) };
            add(item(format!("{id}:{}", run.id), format!("{label} {title}"), Group::CmdWorkflows, IconSpec::Icon(if resume { "play" } else { "pause" }), &["workflow"], None, "", cmd, Applicable::Yes));
        }
    }

    // Accounts.
    for account in f.accounts.iter().filter(|a| a.checked && a.paused) {
        add(item(format!("resume-account:{}", account.name), format!("Resume {} now", account.name), Group::CmdAccounts, IconSpec::Icon("play"), &["account limit paused"], None, "starts its queued agents", Cmd::ResumeAccount(account.name.clone()), Applicable::Yes));
    }

    // Code: switching to a branch.
    if f.has_repo() {
        let current = f.git.and_then(|g| g.branch.as_deref());
        for branch in f.branches.iter().filter(|b| Some(b.name.as_str()) != current && !b.in_use) {
            add(item(format!("switch:{}", branch.name), format!("Switch to {}", branch.name), Group::CmdCode, IconSpec::Icon("git-branch"), &["git checkout branch"], None, "", Cmd::Switch(branch.name.clone()), remote_action(f, true).clone()));
        }
        if let Some(branch) = &f.pr_branch {
            add(item(format!("pr:{branch}"), "Open pull request\u{2026}".into(), Group::CmdCode, IconSpec::Icon("git-pull-request"), &["git github"], None, branch, Cmd::OpenPr(branch.clone()), open_pr(f)));
        }
    }

    // App: the other recent projects.
    for path in f.recent_projects.iter().filter(|p| p.as_str() != f.current_project) {
        let name = crate::windows::folder_name(path);
        add(item(format!("recent-project:{path}"), format!("Open recent project: {name}"), Group::CmdApp, IconSpec::Icon("folder-open"), &["window", path], None, "", Cmd::OpenRecent(path.clone()), Applicable::Yes));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::index::fixtures::{NOW, agent, facts};
    use super::super::rank::{COMMAND_ORDER, rank};
    use super::*;
    use crate::view::shell::{Route, bindings};
    use core::prelude::v1::test;
    use metal_protocol::GitSummary;

    fn ids(items: &[Item]) -> Vec<String> {
        items.iter().map(|i| i.key.trim_start_matches("cmd:").to_string()).collect()
    }

    fn has(items: &[Item], id: &str) -> bool {
        items.iter().any(|i| i.key == format!("cmd:{id}"))
    }

    fn git(ahead: u32) -> GitSummary {
        GitSummary {
            repo: true,
            reason: None,
            branch: Some("main".into()),
            detached: false,
            head: Some("abc".into()),
            upstream: Some("origin/main".into()),
            ahead,
            behind: 0,
            remote: Some("origin".into()),
            dirty: 0,
            staged: 0,
            operation: None,
            fetched_at: None,
            gh_installed: true,
        }
    }

    #[test]
    fn background_tasks_are_listed_only_while_there_are_some_and_open_agents_can_restart() {
        assert!(!has(&commands(&facts()), "show-background"));
        assert!(has(&commands(&Facts { background_tasks: 2, ..facts() }), "show-background"));
        let agents = [agent("a1", "Master", "master", AgentStatus::Idle, None), agent("a2", "Developer #1", "developer", AgentStatus::Running, Some("a1")), agent("a3", "Planner #1", "planner", AgentStatus::Done, Some("a1"))];
        let all = commands(&Facts { agents: &agents, ..facts() });
        assert!(has(&all, "restart:a1") && has(&all, "restart:a2") && !has(&all, "restart:a3"));
        let titles: Vec<&str> = all.iter().filter(|i| i.key.starts_with("cmd:restart:")).map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Restart Master with current role settings", "Restart Developer #1 with current role settings"]);
    }

    #[test]
    fn keys_are_shown_the_way_the_menus_show_them() {
        assert_eq!(display_keys("cmd-k"), "\u{2318}K");
        assert_eq!(display_keys("alt-cmd-0"), "\u{2325}\u{2318}0");
        assert_eq!(display_keys("shift-cmd-backspace"), "\u{21e7}\u{2318}\u{232b}");
        assert_eq!(display_keys("ctrl-cmd-g"), "\u{2303}\u{2318}G");
        assert_eq!(display_keys("cmd-enter"), "\u{2318}\u{21b5}");
        assert_eq!(display_keys("alt-cmd-enter"), "\u{2325}\u{2318}\u{21b5}");
        assert_eq!(display_keys("cmd--"), "\u{2318}\u{2212}");
        assert_eq!(display_keys("cmd-,"), "\u{2318},");
        assert_eq!(display_keys("cmd-["), "\u{2318}[");
        assert_eq!(display_keys("shift-cmd-0"), "\u{21e7}\u{2318}0");
    }

    /// The palette cannot drift from the keymap: every key shown on a command that runs a shell
    /// command is the display form of that command's binding.
    #[test]
    fn the_keys_of_the_registry_are_the_keys_of_the_keymap() {
        let table = bindings();
        let shown = |cmd: &ShellCmd| -> Vec<String> { table.iter().filter(|(_, c)| c == cmd).map(|(k, _)| display_keys(k)).collect() };
        for spec in SPECS {
            let (Cmd::Shell(shell), Some(keys)) = (&spec.cmd, spec.keys) else { continue };
            assert!(shown(shell).contains(&keys.to_string()), "{}: {keys} is not the binding of {shell:?}", spec.id);
        }
        // The commands the palette runs through the answer functions show the keys of the answers.
        for (id, cmd) in [("allow-once", ShellCmd::AllowOnce), ("always-allow", ShellCmd::AlwaysAllow), ("deny", ShellCmd::Deny), ("new-task", ShellCmd::New)] {
            let spec = SPECS.iter().find(|s| s.id == id).unwrap();
            assert!(shown(&cmd).contains(&spec.keys.unwrap().to_string()), "{id}");
        }
        for id in ["check-servers", "reload-roles"] {
            let spec = SPECS.iter().find(|s| s.id == id).unwrap();
            assert!(shown(&ShellCmd::Reload).contains(&spec.keys.unwrap().to_string()), "{id}");
        }
        // The keys of the app (open, close) are the ones windows.rs binds.
        assert_eq!(display_keys(crate::windows::OPEN_PROJECT_KEY), SPECS.iter().find(|s| s.id == "open-project").unwrap().keys.unwrap());
        assert_eq!(display_keys(crate::windows::CLOSE_WINDOW_KEY), SPECS.iter().find(|s| s.id == "close-window").unwrap().keys.unwrap());
        // The Go to rows and the panel rows built in `commands`.
        let f = facts();
        let all = commands(&f);
        for route in Route::GO {
            let row = all.iter().find(|i| i.key == format!("cmd:go:{route:?}")).unwrap();
            assert_eq!(row.keys.as_deref(), Some(route.key_hint()));
            assert!(shown(&ShellCmd::Go(route)).contains(&route.key_hint().to_string()));
        }
        for (id, cmd) in [("sidebar", ShellCmd::ToggleSidebar), ("run-panel", ShellCmd::ToggleRunPanel)] {
            let keys = all.iter().find(|i| i.key == format!("cmd:{id}")).and_then(|i| i.keys.clone()).unwrap();
            assert!(shown(&cmd).contains(&keys), "{id}");
        }
        // ⌘K itself is the palette's key.
        assert_eq!(display_keys("cmd-k"), "\u{2318}K");
        // Back and Forward, and the per-agent keys.
        assert!(shown(&ShellCmd::Back).contains(&"\u{2318}[".to_string()));
        assert!(shown(&ShellCmd::PauseResume).contains(&"\u{2325}\u{2318}P".to_string()));
        assert!(shown(&ShellCmd::Interrupt).contains(&"\u{2318}.".to_string()));
        assert!(shown(&ShellCmd::Stop).contains(&"\u{21e7}\u{2318}\u{232b}".to_string()));
        assert!(shown(&ShellCmd::FocusMaster).contains(&"\u{2318}L".to_string()));
    }

    #[test]
    fn the_per_agent_keys_belong_to_the_agent_the_shortcuts_act_on() {
        let agents = [agent("a7.1", "Master", "master", AgentStatus::Idle, None), agent("a7.6", "Developer #2", "developer", AgentStatus::Running, Some("a7.1")), agent("a7.7", "Tester #1", "tester", AgentStatus::Running, Some("a7.1"))];
        let f = Facts { agents: &agents, command_agent: Some("a7.6"), ..facts() };
        let all = commands(&f);
        let keys_of = |id: &str| all.iter().find(|i| i.key == format!("cmd:{id}")).map(|i| i.keys.clone());
        assert_eq!(keys_of("pause:a7.6"), Some(Some("\u{2325}\u{2318}P".into())));
        assert_eq!(keys_of("pause:a7.7"), Some(None));
        assert_eq!(keys_of("interrupt:a7.6"), Some(Some("\u{2318}.".into())));
        assert_eq!(keys_of("stop:a7.6"), Some(Some("\u{21e7}\u{2318}\u{232b}".into())));
        // Master is never stopped from here, and an idle agent has no turn to interrupt or pause.
        assert!(!has(&all, "stop:a7.1"));
        assert!(!has(&all, "interrupt:a7.1"));
        let pause_master = all.iter().find(|i| i.key == "cmd:pause:a7.1").unwrap();
        assert_eq!(pause_master.disabled.as_deref(), Some("it has no turn to pause"));
        assert!(has(&all, "pause-all"));
    }

    #[test]
    fn pause_becomes_resume_for_a_paused_agent_and_closed_agents_have_no_commands() {
        let agents = [agent("a1", "Paused one", "developer", AgentStatus::Paused, Some("m")), agent("a2", "Done one", "developer", AgentStatus::Done, Some("m")), agent("a3", "Waiting", "developer", AgentStatus::NeedsApproval, Some("m"))];
        let f = Facts { agents: &agents, ..facts() };
        let all = commands(&f);
        assert_eq!(all.iter().find(|i| i.key == "cmd:pause:a1").map(|i| i.title.as_str()), Some("Resume Paused one"));
        assert!(all.iter().all(|i| !i.key.ends_with(":a2")));
        assert!(has(&all, "interrupt:a3"));
        assert!(!has(&all, "interrupt:a1"));
        // Two agents running are needed for "pause every agent".
        assert!(!has(&all, "pause-all"));
    }

    #[test]
    fn go_to_commands_and_history() {
        let all = commands(&facts());
        for id in ["go:Master", "go:NeedsYou", "go:Graph", "go:Timeline", "go:Settings", "code-tab:Changes", "code-tab:History", "code-tab:Worktrees", "code-tab:Report"] {
            assert!(has(&all, id), "{id}");
        }
        assert!(!has(&all, "back") && !has(&all, "forward"));
        let f = Facts { can_back: true, can_forward: true, ..facts() };
        let all = commands(&f);
        assert!(has(&all, "back") && has(&all, "forward"));
    }

    #[test]
    fn the_sidebar_and_the_run_panel_say_hide_or_show() {
        let all = commands(&Facts { sidebar_collapsed: true, run_panel_shown: false, ..facts() });
        let title = |id: &str| all.iter().find(|i| i.key == format!("cmd:{id}")).map(|i| i.title.clone());
        assert_eq!(title("sidebar").as_deref(), Some("Show sidebar"));
        assert_eq!(title("run-panel").as_deref(), Some("Show run panel"));
        let all = commands(&facts());
        assert_eq!(all.iter().find(|i| i.key == "cmd:sidebar").unwrap().title, "Hide sidebar");
        assert_eq!(all.iter().find(|i| i.key == "cmd:run-panel").unwrap().title, "Hide run panel");
        // The run panel has no place on an area screen of a wide window.
        let on_tasks = Facts { route: Route::Tasks, docked: true, ..facts() };
        assert!(!has(&commands(&on_tasks), "run-panel"));
        let narrow = Facts { route: Route::Tasks, docked: false, ..facts() };
        assert!(has(&commands(&narrow), "run-panel"));
        let graph = Facts { route: Route::Graph, ..facts() };
        assert!(has(&commands(&graph), "run-panel"));
    }

    #[test]
    fn the_approval_commands_need_an_approval() {
        assert!(!has(&commands(&facts()), "allow-once"));
        let f = Facts { pending_approvals: 1, ..facts() };
        let all = commands(&f);
        assert!(has(&all, "allow-once") && has(&all, "always-allow") && has(&all, "deny"));
    }

    #[test]
    fn workflow_run_and_account_commands_are_made_per_item() {
        use metal_protocol::{StartedBy, StepKind};
        let def = |name: &str, error: Option<&str>| metal_protocol::WorkflowDef {
            name: name.into(),
            source: metal_protocol::WorkflowSource::Project,
            description: String::new(),
            steps: vec![],
            error: error.map(str::to_string),
            review: None,
            updated_at: None,
            path: String::new(),
            layers: vec![],
        };
        let run = |id: &str, status: RunStatus, paused: bool| metal_protocol::WorkflowRun {
            id: id.into(),
            number: 15,
            name: "release-check".into(),
            status,
            input: String::new(),
            started_by: StartedBy { agent_id: None, name: "You".into() },
            parent_agent_id: None,
            parent_run_id: None,
            parent_step_id: None,
            parent_item: None,
            started_at: "2026-12-07T21:30:00.000+01:00".into(),
            ended_at: None,
            note: None,
            steps: vec![],
            changes: vec![],
            paused,
        };
        let _ = StepKind::Gate;
        let workflows = [def("release-check", None), def("broken", Some("bad yaml"))];
        let runs = [run("w1", RunStatus::Running, false), run("w2", RunStatus::Running, true), run("w3", RunStatus::Interrupted, false), run("w4", RunStatus::Done, false)];
        let accounts = [account("work", true), account("personal", false)];
        let f = Facts { workflows: &workflows, runs: &runs, accounts: &accounts, ..facts() };
        let all = commands(&f);
        assert!(has(&all, "run-workflow:release-check") && !has(&all, "run-workflow:broken"));
        assert!(has(&all, "stop-run:w1") && has(&all, "stop-run:w2") && has(&all, "stop-run:w3") && !has(&all, "stop-run:w4"));
        assert!(has(&all, "pause-run:w1") && !has(&all, "resume-run:w1"));
        assert!(has(&all, "resume-run:w2") && !has(&all, "pause-run:w2"));
        assert!(has(&all, "resume-run:w3"));
        assert_eq!(all.iter().find(|i| i.key == "cmd:stop-run:w1").unwrap().title, "Stop run release-check #15\u{2026}");
        assert!(has(&all, "resume-account:work") && !has(&all, "resume-account:personal"));
    }

    fn account(name: &str, paused: bool) -> metal_protocol::AccountState {
        metal_protocol::AccountState { name: name.into(), config_dir: "/".into(), plan: None, ok: true, checked: true, problem: None, usage: vec![], paused, pause_reason: None, resumes_at: None, active: 0, queued: 0 }
    }

    #[test]
    fn task_and_tool_commands() {
        let all = commands(&facts());
        assert!(has(&all, "new-task") && has(&all, "check-servers") && has(&all, "reload-roles") && has(&all, "export-usage"));
        assert!(has(&all, "cleanup-all") && has(&all, "optimize-notes"));
        let busy = commands(&Facts { cleanup_available: false, ..facts() });
        assert!(!has(&busy, "cleanup-all") && !has(&busy, "optimize-notes"));
        assert!(!has(&all, "clear-done"));
        let done = metal_protocol::Task {
            design: Default::default(),
            needs_design: false,
            id: 1,
            title: "x".into(),
            detail: None,
            status: metal_protocol::TaskStatus::Done,
            owner_id: None,
            owner: None,
            created_by: "You".into(),
            note: None,
            created_at: "2026-12-07T21:30:00.000+01:00".into(),
            updated_at: "2026-12-07T21:30:00.000+01:00".into(),
            needs: vec![],
            files: vec![],
            tier: None,
        };
        let tasks = [done];
        assert!(has(&commands(&Facts { tasks: &tasks, ..facts() }), "clear-done"));
    }

    #[test]
    fn code_commands_need_a_repository_and_the_state_they_act_on() {
        assert!(commands(&facts()).iter().all(|i| !matches!(&i.action, Action::Command(Cmd::Push | Cmd::Pull | Cmd::Fetch | Cmd::Commit | Cmd::NewBranch | Cmd::OpenPr(_) | Cmd::Switch(_)))));
        let summary = git(0);
        let f = Facts { git: Some(&summary), ..facts() };
        let all = commands(&f);
        assert!(has(&all, "new-branch") && has(&all, "pull") && has(&all, "fetch"));
        assert!(!has(&all, "push"), "nothing to push");
        assert_eq!(all.iter().find(|i| i.key == "cmd:commit").unwrap().disabled.as_deref(), Some("nothing is staged"));
        let ahead = git(2);
        let staged = Facts { git: Some(&ahead), staged: 2, pr_branch: Some("metal/run-7/developer-2".into()), ..facts() };
        let all = commands(&staged);
        assert!(has(&all, "push") && has(&all, "pr:metal/run-7/developer-2"));
        assert!(all.iter().find(|i| i.key == "cmd:commit").unwrap().disabled.is_none());
        // A fetch, pull or push in flight greys the three.
        let busy = Facts { git: Some(&ahead), remote_busy: Some("a push is running"), ..facts() };
        let all = commands(&busy);
        for id in ["push", "pull", "fetch"] {
            assert_eq!(all.iter().find(|i| i.key == format!("cmd:{id}")).unwrap().disabled.as_deref(), Some("a push is running"), "{id}");
        }
        // No remote: no fetch.
        let mut local_only = git(0);
        local_only.remote = None;
        local_only.upstream = None;
        let all = commands(&Facts { git: Some(&local_only), ..facts() });
        assert!(!has(&all, "fetch") && !has(&all, "pull"));
        let mut no_repo = git(0);
        no_repo.repo = false;
        assert!(!has(&commands(&Facts { git: Some(&no_repo), ..facts() }), "new-branch"));
    }

    #[test]
    fn switching_lists_the_other_branches_that_are_free() {
        let branch = |name: &str, in_use: bool| metal_protocol::GitBranch {
            name: name.into(),
            current: false,
            upstream: None,
            ahead: 0,
            behind: 0,
            ahead_of_base: None,
            base: None,
            agent_id: None,
            agent_name: None,
            worktree_path: None,
            in_use,
            last_commit: metal_protocol::GitLastCommit { short: "a".into(), subject: "s".into(), time: "2026-12-07T21:30:00.000+01:00".into() },
            lines: None,
        };
        let branches = [branch("main", false), branch("feature/x", false), branch("metal/run-7/dev", true)];
        let summary = git(0);
        let f = Facts { git: Some(&summary), branches: &branches, ..facts() };
        let all = commands(&f);
        assert!(has(&all, "switch:feature/x") && !has(&all, "switch:main") && !has(&all, "switch:metal/run-7/dev"));
    }

    #[test]
    fn editing_commands_follow_the_screen() {
        assert!(!has(&commands(&facts()), "save") && !has(&commands(&facts()), "edit-note") && !has(&commands(&facts()), "zoom-in"));
        let f = Facts { can_save: true, notes_editable: true, graph_shown: true, ..facts() };
        let all = commands(&f);
        for id in ["save", "edit-note", "zoom-in", "zoom-out", "zoom-fit"] {
            assert!(has(&all, id), "{id}");
        }
    }

    #[test]
    fn new_session_is_listed_with_a_session_to_leave_and_has_no_key() {
        let all = commands(&facts());
        let found = all.iter().find(|i| i.key == "cmd:new-session").expect("listed");
        assert_eq!((found.title.as_str(), found.group, found.keys.as_deref()), ("New session", Group::CmdAgents, None));
        assert!(found.disabled.is_none());
        assert!(!bindings().iter().any(|(_, cmd)| *cmd == ShellCmd::NewSession), "no keyboard shortcut");
        // A brand-new project, or one just cleared, has nothing to reset: not listed, as the header's button is disabled.
        assert!(!has(&commands(&Facts { can_new_session: false, ..facts() }), "new-session"));
        // It also answers the query a user would type.
        let r = rank(commands(&facts()), "new session", &COMMAND_ORDER, usize::MAX, NOW);
        assert_eq!(ids(&r.rows().cloned().collect::<Vec<_>>()).first().map(String::as_str), Some("new-session"));
    }

    #[test]
    fn the_app_commands_list_the_other_recent_projects() {
        let recent = ["/Users/me/harbor".to_string(), "/Users/me/tidepool".to_string()];
        let f = Facts { recent_projects: &recent, ..facts() };
        let all = commands(&f);
        assert!(has(&all, "open-project") && has(&all, "close-window"));
        assert_eq!(all.iter().find(|i| i.key.starts_with("cmd:recent-project:")).map(|i| i.title.as_str()), Some("Open recent project: tidepool"));
        assert_eq!(all.iter().filter(|i| i.key.starts_with("cmd:recent-project:")).count(), 1);
    }

    #[test]
    fn command_mode_lists_everything_by_group_then_alphabetically_and_filters_by_words() {
        let agents = [agent("a1", "Developer #2", "developer", AgentStatus::Running, Some("m")), agent("a2", "WebSearch #1", "websearch", AgentStatus::Running, Some("m"))];
        let f = Facts { agents: &agents, command_agent: Some("a1"), ..facts() };
        let r = rank(commands(&f), "", &COMMAND_ORDER, usize::MAX, NOW);
        assert_eq!(r.groups[0].group, Group::CmdGoTo);
        let titles: Vec<&str> = r.groups[0].items.iter().map(|i| i.title.as_str()).collect();
        let mut sorted = titles.clone();
        sorted.sort_by_key(|t| super::super::rank::fold(t));
        assert_eq!(titles, sorted);
        let r = rank(commands(&f), "stop", &COMMAND_ORDER, usize::MAX, NOW);
        let found = ids(&r.rows().cloned().collect::<Vec<_>>());
        assert!(found.contains(&"stop:a1".to_string()) && found.contains(&"stop:a2".to_string()));
        assert!(!found.contains(&"interrupt:a1".to_string()), "interrupt says 'ends the current turn only', not stop");
        // Words may be spread over the title and the other fields: "dev stop".
        let r = rank(commands(&f), "stop dev", &COMMAND_ORDER, usize::MAX, NOW);
        // "Restart Developer #1 with current role settings" holds s-t-o-p in order, the weakest kind of match: it comes after the Stop row.
        let found = ids(&r.rows().cloned().collect::<Vec<_>>());
        assert_eq!(found.first().map(String::as_str), Some("stop:a1"));
        assert!(found.iter().all(|id| id == "stop:a1" || id.starts_with("restart:")), "{found:?}");
    }
}
