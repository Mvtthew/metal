//! The index of the palette: what the window knows, turned into items. [`Facts`] is the state of the
//! window as the palette needs it, borrowed from `AppView` for the length of one keystroke, so this
//! file and the commands can be tested with crafted states and no window.

use metal_protocol as proto;
use proto::{AccountState, AgentInfo, AgentStatus, Artifact, GitBranch, GitSummary, LinesLive, McpServer, Note, NoteScope, RoleSummary, RunStatus, SearchHit, SearchKind, Task, TaskStatus, WorkflowDef, WorkflowRun};

use super::super::figures::{CodeBadge, code_badge, code_badge_text};
use super::super::memory::{newest_access, time_label};
use super::super::registry::{auth_label, connection_for, host_of, state_label, state_status};
use super::super::settings::{NOTIFICATION_SWITCHES, SettingsTab, rows as limit_rows};
use super::super::shell::Route;
use super::super::workflows::{run_glyph, run_status_label, run_title, waits_at_gate};
use super::rank::{Action, Group, IconSpec, Item, words};
use super::recent::{self, RecentItem};
use crate::resume_time;
use crate::ui::glyph::{Status, agent_word};

/// The state of the window as the palette reads it.
pub struct Facts<'a> {
    pub now: i64,
    pub route: Route,
    /// The run panel sits beside the centre (a wide window).
    pub docked: bool,
    pub sidebar_collapsed: bool,
    pub run_panel_shown: bool,
    pub can_back: bool,
    pub can_forward: bool,
    pub agents: &'a [AgentInfo],
    /// The agent the keys ⌥⌘P, ⌘. and ⇧⌘⌫ act on: the one open in the Agent tab, else Master.
    pub command_agent: Option<&'a str>,
    /// Everything that waits for the user.
    pub needs: usize,
    pub pending_approvals: usize,
    pub accounts: &'a [AccountState],
    pub tasks: &'a [Task],
    pub notes: &'a [Note],
    pub artifacts: &'a [Artifact],
    pub workflows: &'a [WorkflowDef],
    pub runs: &'a [WorkflowRun],
    pub roles: &'a [RoleSummary],
    pub mcp: &'a [McpServer],
    pub branches: &'a [GitBranch],
    pub git: Option<&'a GitSummary>,
    pub staged: usize,
    /// The reason a fetch, pull or push cannot start now (one is running).
    pub remote_busy: Option<&'static str>,
    /// The branch "Open pull request" is about, when it has commits.
    pub pr_branch: Option<String>,
    pub recents: &'a [RecentItem],
    pub current_project: &'a str,
    pub recent_projects: &'a [String],
    pub open_tasks: usize,
    pub to_merge: usize,
    pub reviews: usize,
    /// Screenshots waiting for a decision.
    pub screenshots_pending: usize,
    /// Mockups waiting for a decision.
    pub designs_pending: usize,
    pub lines: Option<&'a LinesLive>,
    pub graph_shown: bool,
    /// The screen on show has a Save that does something.
    pub can_save: bool,
    /// ⌘E would edit the note on show.
    pub notes_editable: bool,
    /// There is a session to leave: a Master in view or an agent of the run that is open.
    pub can_new_session: bool,
    /// How many background tasks the run has.
    pub background_tasks: usize,
    /// A project is open and no cleanup is running.
    pub cleanup_available: bool,
}

impl Facts<'_> {
    /// True when the folder is a git repository.
    pub fn has_repo(&self) -> bool {
        self.git.is_some_and(|g| g.repo)
    }

    pub fn done_tasks(&self) -> usize {
        self.tasks.iter().filter(|t| t.status == TaskStatus::Done).count()
    }
}

fn epoch(iso: &str) -> Option<i64> {
    resume_time::parse_iso(iso).map(|t| t.epoch)
}

fn first_chars(text: &str, n: usize) -> String {
    text.trim().chars().take(n).collect()
}

fn writer_line(writers: &[proto::Access], fallback_time: &str, now: i64) -> String {
    match newest_access(writers) {
        Some(w) => format!("{} \u{b7} {}", w.name, time_label(&w.time, now)),
        None => format!("Written outside Metal \u{b7} {}", time_label(fallback_time, now)),
    }
}

/// The word of an agent's status for the palette (lowercase, as its other status words): "waiting", "ended without a report".
fn status_text(agent: &AgentInfo) -> String {
    agent_word(agent).to_lowercase()
}

/// "+214 −38".
pub fn lines_text(added: u64, removed: u64) -> String {
    format!("+{added} \u{2212}{removed}")
}

// ---- the items ---------------------------------------------------------------------------------

fn agent_item(a: &AgentInfo, f: &Facts) -> Item {
    let detail = if !a.now.trim().is_empty() { a.now.trim().to_string() } else if !a.task.trim().is_empty() { first_chars(&a.task, 80) } else { status_text(a) };
    let mut item = Item::new(Group::Agents, format!("agent:{}", a.id), &a.name, IconSpec::Status(Status::from(a.status)), Action::Agent(a.id.clone()))
        .secondary([a.role.clone(), a.now.clone(), first_chars(&a.task, 80), a.branch.clone().unwrap_or_default(), a.account.clone(), status_text(a)])
        .detail(detail)
        .time(a.created_at.as_deref().and_then(epoch));
    item.open = a.status.is_open();
    item.waiting = a.status == AgentStatus::NeedsApproval;
    item.recent_detail = Some(format!("agent \u{b7} {}", status_text(a)));
    let _ = f;
    item
}

fn note_item(n: &Note, f: &Facts) -> Item {
    let key = recent::note_key(n.scope, n.role.as_deref(), &n.path);
    let title = match (n.scope, n.role.as_deref()) {
        (NoteScope::Role, Some(role)) => format!("{role}/{}", n.path),
        _ => n.path.clone(),
    };
    let kind = if n.scope == NoteScope::Role { "role note" } else { "shared note" };
    let mut item = Item::new(Group::Notes, format!("note:{key}"), title, IconSpec::Icon("sticky-note"), Action::Note { scope: n.scope, role: n.role.clone(), path: n.path.clone() })
        .secondary(n.writers.iter().map(|w| w.name.clone()).chain([n.role.clone().unwrap_or_default(), kind.to_string(), n.title.clone()]))
        .detail(writer_line(&n.writers, &n.updated_at, f.now))
        .time(epoch(&n.updated_at));
    item.recent_detail = Some(format!("{kind} \u{b7} {}", time_label(&n.updated_at, f.now)));
    item
}

fn artifact_item(a: &Artifact, f: &Facts) -> Item {
    let mut item = Item::new(Group::Notes, format!("artifact:{}", a.name), &a.name, IconSpec::Icon("package"), Action::Artifact(a.name.clone()))
        .secondary(a.writers.iter().map(|w| w.name.clone()).chain(["artifact".to_string()]))
        .detail(writer_line(&a.writers, &a.updated_at, f.now))
        .time(epoch(&a.updated_at));
    let who = newest_access(&a.writers).map(|w| w.name.clone()).unwrap_or_default();
    item.recent_detail = Some(format!("artifact \u{b7} {who} \u{b7} {}", time_label(&a.updated_at, f.now)).replace("artifact \u{b7}  \u{b7}", "artifact \u{b7}"));
    item
}

fn task_status_label(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Todo => "To do",
        TaskStatus::Doing => "Doing",
        TaskStatus::Blocked => "Blocked",
        TaskStatus::Done => "Done",
    }
}

fn task_item(t: &Task) -> Item {
    let status = task_status_label(t.status);
    let detail = match t.owner.as_deref() {
        Some(owner) => format!("{status} \u{b7} {owner}"),
        None => status.to_string(),
    };
    Item::new(Group::Tasks, format!("task:{}", t.id), &t.title, IconSpec::Icon("square-kanban"), Action::Task(t.id))
        .secondary([t.detail.clone().unwrap_or_default(), t.owner.clone().unwrap_or_default(), status.to_string()])
        .detail(detail)
        .time(epoch(&t.updated_at))
}

fn workflow_item(w: &WorkflowDef) -> Item {
    let detail = match &w.error {
        Some(_) => "invalid file".to_string(),
        None => first_chars(&w.description, 80),
    };
    Item::new(Group::Workflows, format!("workflow:{}", w.name), &w.name, IconSpec::Icon("workflow"), Action::Workflow(w.name.clone()))
        .secondary([w.description.clone(), "workflow".to_string()])
        .detail(detail)
}

fn run_state_text(run: &WorkflowRun) -> String {
    if waits_at_gate(run) {
        "waiting at gate".into()
    } else if run.status == RunStatus::Running && run.paused {
        "paused".into()
    } else {
        run_status_label(run.status).to_lowercase()
    }
}

fn run_item(r: &WorkflowRun) -> Item {
    let mut item = Item::new(Group::Workflows, format!("run:{}", r.id), run_title(r), IconSpec::Status(run_glyph(r)), Action::Run(r.id.clone()))
        .secondary([run_state_text(r), first_chars(&r.input, 80), r.started_by.name.clone(), "run".to_string()])
        .detail(run_state_text(r))
        .time(epoch(&r.started_at));
    item.open = r.status == RunStatus::Running;
    item.recent_detail = Some(format!("run \u{b7} {}", run_state_text(r)));
    item
}

fn role_item(r: &RoleSummary) -> Item {
    Item::new(Group::Roles, format!("role:{}", r.name), &r.title, IconSpec::Icon(crate::ui::icons::static_icon_name(r.icon.as_deref().unwrap_or("")).unwrap_or(crate::ui::icons::DEFAULT_ROLE_ICON)), Action::Role(r.name.clone()))
        .secondary([r.name.clone(), r.description.clone(), r.model.clone(), r.source.clone()])
        .detail(format!("{} \u{b7} {}", r.model, r.source))
}

/// "needs login on work": the first account whose connection is not fine; else the server's kind.
fn server_state(s: &McpServer) -> String {
    match s.connections.iter().find(|c| !matches!(c.state, proto::McpConnState::Connected | proto::McpConnState::Unknown)) {
        Some(c) => format!("{} on {}", state_label(c.state).trim_end_matches('\u{2026}').to_lowercase(), c.account),
        None if s.connections.iter().any(|c| c.state == proto::McpConnState::Connected) => "connected".into(),
        None => "not checked".into(),
    }
}

fn server_item(s: &McpServer) -> Item {
    let state = server_state(s);
    let mut item = Item::new(Group::Servers, format!("server:{}", s.name), &s.name, IconSpec::Icon("plug"), Action::Server(s.name.clone()))
        .secondary([host_of(&s.address).unwrap_or_default(), s.tools.join(" "), auth_label(s.auth).to_string()])
        .detail(state.clone());
    item.recent_detail = Some(format!("tool server \u{b7} {state}"));
    let _ = (connection_for, state_status);
    item
}

fn branch_item(b: &GitBranch) -> Item {
    let detail = match (&b.lines, &b.agent_name) {
        (Some(l), _) => lines_text(u64::from(l.added), u64::from(l.removed)),
        (None, Some(agent)) => agent.clone(),
        _ => b.last_commit.subject.clone(),
    };
    Item::new(Group::CodeSettings, format!("branch:{}", b.name), &b.name, IconSpec::Icon("git-branch"), Action::Branch(b.name.clone()))
        .secondary([b.agent_name.clone().unwrap_or_default(), b.last_commit.subject.clone(), "branch".to_string()])
        .detail(detail)
}

fn limit_key_name(key: proto::LimitKey) -> &'static str {
    match key {
        proto::LimitKey::MaxDepth => "maxDepth",
        proto::LimitKey::MaxConcurrent => "maxConcurrent",
        proto::LimitKey::MaxConcurrentByAccount => "maxConcurrentByAccount",
        proto::LimitKey::FanOutApproval => "fanOutApproval",
        proto::LimitKey::PauseAtPercent => "pauseAtPercent",
        proto::LimitKey::AsksPerPair => "asksPerPair",
        proto::LimitKey::AskTimeoutMinutes => "askTimeoutMinutes",
        proto::LimitKey::MaxWaitMinutes => "maxWaitMinutes",
        proto::LimitKey::NoteBudgetChars => "noteBudgetChars",
        proto::LimitKey::NoteUnreadRuns => "noteUnreadRuns",
        proto::LimitKey::CleanupUnreadDays => "cleanupUnreadDays",
        proto::LimitKey::TrashDays => "trashDays",
    }
}

/// The settings the palette finds: the limits, the notifications and the account rows, by the
/// label the Settings screen writes.
pub fn setting_items(accounts: &[AccountState]) -> Vec<Item> {
    let setting = |key: String, title: &str, keys: Vec<String>, tab: SettingsTab| {
        Item::new(Group::CodeSettings, format!("setting:{key}"), title, IconSpec::Icon("sliders-horizontal"), Action::Setting(tab))
            .secondary(keys.into_iter().chain([tab.label().to_string(), "setting".to_string()]))
            .detail(format!("Settings \u{b7} {}", tab.label()))
    };
    let mut out = vec![setting("maxConcurrent".into(), "Agents running at once", vec!["maxConcurrent".into()], SettingsTab::Limits)];
    for row in limit_rows(accounts) {
        let key = match &row.account {
            Some(account) => format!("{}:{account}", limit_key_name(row.key)),
            None => limit_key_name(row.key).to_string(),
        };
        out.push(setting(key, &row.label, vec![limit_key_name(row.key).to_string()], SettingsTab::Limits));
    }
    for (key, label) in NOTIFICATION_SWITCHES {
        out.push(setting(format!("notify:{key:?}"), label, vec!["notification".into()], SettingsTab::Notifications));
    }
    out.push(setting("default-account".into(), "Default account", vec![], SettingsTab::Accounts));
    out.push(setting("billing-guard".into(), "Billing guard", vec!["subscription".into(), "api key".into()], SettingsTab::Accounts));
    out.push(setting("accounts".into(), "Accounts", vec!["personal".into(), "work".into()], SettingsTab::Accounts));
    out
}

/// What an area says after its name: "2 waiting", "6 open", "+351 −50", "1 to review".
pub fn area_detail(route: Route, f: &Facts) -> String {
    match route {
        Route::NeedsYou if f.needs > 0 => format!("{} waiting", f.needs),
        Route::NeedsYou => "nothing waiting".into(),
        Route::Tasks => format!("{} open", f.open_tasks),
        Route::Code => match code_badge(f.lines, f.to_merge, f.git.map_or(0, |g| g.dirty)) {
            CodeBadge::Lines { added, removed, .. } => lines_text(added, removed),
            other => code_badge_text(&other).unwrap_or_default(),
        },
        Route::Workflows if f.reviews > 0 => format!("{} to review", f.reviews),
        Route::Designs if f.designs_pending > 0 => format!("{} to review", f.designs_pending),
        Route::Screenshots if f.screenshots_pending > 0 => format!("{} to review", f.screenshots_pending),
        _ => String::new(),
    }
}

/// The areas in the order the empty palette lists them: Master, Needs you, Tasks, Code, then the others.
pub const GO_ORDER: [Route; 12] = [Route::Master, Route::NeedsYou, Route::Tasks, Route::Code, Route::Notes, Route::Designs, Route::Screenshots, Route::Workflows, Route::Usage, Route::Roles, Route::Servers, Route::Settings];

pub fn go_items(f: &Facts, group: Group) -> Vec<Item> {
    GO_ORDER
        .iter()
        .map(|route| {
            let mut item = Item::new(group, format!("go:{route:?}"), route.title(), IconSpec::Icon(route.icon()), Action::Go(*route)).keys(Some(route.key_hint())).detail(area_detail(*route, f));
            item.secondary = vec!["go to".into(), "area".into()];
            item
        })
        .collect()
}

/// Everything the window knows that a typed query can find, before any text is compared.
pub fn local_items(f: &Facts) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    out.extend(f.agents.iter().map(|a| agent_item(a, f)));
    out.extend(f.notes.iter().map(|n| note_item(n, f)));
    out.extend(f.artifacts.iter().map(|a| artifact_item(a, f)));
    out.extend(f.tasks.iter().map(task_item));
    out.extend(f.workflows.iter().map(workflow_item));
    out.extend(f.runs.iter().map(run_item));
    out.extend(f.roles.iter().map(role_item));
    out.extend(f.mcp.iter().map(server_item));
    out.extend(f.branches.iter().map(branch_item));
    out.extend(setting_items(f.accounts));
    out.extend(go_items(f, Group::Areas));
    let recent_keys: Vec<String> = f.recents.iter().map(|r| item_key(&r.kind, &r.key)).collect();
    for item in &mut out {
        item.recent = recent_keys.contains(&item.key);
    }
    out
}

/// The key of the item a recent entry stands for.
pub fn item_key(kind: &str, key: &str) -> String {
    format!("{kind}:{key}")
}

/// The Recent group of the empty query: the entries that still exist, in the order they were
/// opened, at most eight.
pub fn recent_items(f: &Facts, locals: &[Item]) -> Vec<Item> {
    let found = |r: &RecentItem| locals.iter().find(|i| i.key == item_key(&r.kind, &r.key));
    recent::shown(f.recents, |r| found(r).is_some())
        .into_iter()
        .filter_map(|r| {
            let mut item = found(r)?.clone();
            item.group = Group::Recent;
            item.key = format!("recent:{}", item.key);
            item.recent = true;
            if let Some(detail) = item.recent_detail.clone() {
                item.detail = detail;
            }
            Some(item)
        })
        .collect()
}

// ---- hits from the sidecar -----------------------------------------------------------------------

/// The items of a `search.query` answer. A hit on a note or an artifact that the app lists by name
/// as well is merged into that item instead (it gets the mention count); the others are added.
pub fn merge_hits(mut local: Vec<Item>, hits: &[SearchHit], query: &str, now: i64) -> Vec<Item> {
    let word = words(query).into_iter().next().unwrap_or_default();
    for hit in hits {
        let time = hit.time.as_deref().and_then(epoch);
        let when = hit.time.as_deref().map(|t| time_label(t, now)).unwrap_or_default();
        let who = hit.agent_name.clone().unwrap_or_default();
        let mut item = match hit.kind {
            SearchKind::Activity => {
                let Some(agent_id) = hit.agent_id.clone() else { continue };
                let seq = hit.seq.unwrap_or(0);
                Item::new(Group::Activity, format!("activity:{agent_id}:{seq}"), &hit.title, IconSpec::Icon("file-text"), Action::Activity { agent_id, seq })
                    .detail(format!("{when} \u{b7} {}", plain_text(&hit.snippet)))
            }
            SearchKind::Message => {
                let seq = hit.seq.unwrap_or(0);
                Item::new(Group::Activity, format!("message:{seq}"), &hit.title, IconSpec::Icon("chart-gantt"), Action::Message { seq }).detail(format!("{when} \u{b7} {}", plain_text(&hit.snippet)))
            }
            SearchKind::Note => {
                let (Some(scope), Some(path)) = (hit.scope, hit.path.clone()) else { continue };
                let key = recent::note_key(scope, hit.role.as_deref(), &path);
                Item::new(Group::Notes, format!("note:{key}"), &hit.title, IconSpec::Icon("sticky-note"), Action::Note { scope, role: hit.role.clone(), path }).detail(body_detail(hit, &word, &who, &when))
            }
            SearchKind::Artifact => {
                let Some(path) = hit.path.clone() else { continue };
                Item::new(Group::Notes, format!("artifact:{path}"), &hit.title, IconSpec::Icon("package"), Action::Artifact(path)).detail(body_detail(hit, &word, &who, &when))
            }
        };
        item.time = time;
        item.remote = true;
        if matches!(hit.kind, SearchKind::Note | SearchKind::Artifact) {
            if let Some(existing) = local.iter_mut().find(|i| i.key == item.key) {
                // Found by name already; it keeps its place and learns how often the text mentions the query.
                if hit.count > 1 {
                    existing.detail = item.detail;
                }
                continue;
            }
        }
        local.push(item);
    }
    local
}

/// `[text](url)` and `![alt](url)` become `text` and `alt`.
fn strip_links(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' || (chars[i] == '!' && chars.get(i + 1) == Some(&'[')) {
            let open = if chars[i] == '!' { i + 1 } else { i };
            if let Some(close) = chars[open + 1..].iter().position(|c| *c == ']').map(|p| p + open + 1) {
                if chars.get(close + 1) == Some(&'(') {
                    if let Some(end) = chars[close + 2..].iter().position(|c| *c == ')').map(|p| p + close + 2) {
                        out.extend(&chars[open + 1..close]);
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// The text of a snippet without markdown: no heading marks, quote marks, list bullets, emphasis,
/// code ticks or link targets (`[docs](https://x)` reads `docs`). A snippet is one line; the marks
/// that open a line are taken off its start and the lone ones in the middle too. `snake_case`
/// and dashes in a sentence stay as they are.
pub fn plain_text(snippet: &str) -> String {
    let mut words: Vec<&str> = snippet.split_whitespace().collect();
    // What opens a line: a quote, a heading, a bullet or a number, a task box; in any order.
    while let Some(first) = words.first() {
        let mark = first.chars().all(|c| c == '>') || first.chars().all(|c| c == '#') || matches!(*first, "-" | "*" | "+" | "\u{2022}" | "[ ]" | "[x]" | "[X]") || (first.ends_with(['.', ')']) && first.len() > 1 && first[..first.len() - 1].chars().all(|c| c.is_ascii_digit()));
        if !mark || words.len() == 1 {
            break;
        }
        words.remove(0);
    }
    let joined = words
        .into_iter()
        .filter(|w| !(w.chars().all(|c| c == '>') || (w.len() <= 6 && w.chars().all(|c| c == '#')) || *w == "*"))
        .collect::<Vec<_>>()
        .join(" ");
    let joined = strip_links(&joined);
    let chars: Vec<char> = joined.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let prev = i.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(i + 1).copied();
        let keep = match c {
            '`' | '~' => false,
            '*' => prev.is_some_and(char::is_whitespace) && next.is_none_or(char::is_whitespace),
            '_' => prev.is_some_and(char::is_alphanumeric) && next.is_some_and(char::is_alphanumeric),
            _ => true,
        };
        if keep {
            out.push(c);
        }
    }
    out
}

fn body_detail(hit: &SearchHit, word: &str, who: &str, when: &str) -> String {
    if hit.count > 1 {
        format!("mentions {word} {}\u{d7}", hit.count)
    } else if who.is_empty() {
        when.to_string()
    } else {
        format!("{who} \u{b7} {when}")
    }
}

#[cfg(test)]
pub(super) mod fixtures {
    //! A small crafted window for the tests of the palette.
    use super::*;

    pub fn agent(id: &str, name: &str, role: &str, status: AgentStatus, parent: Option<&str>) -> AgentInfo {
        AgentInfo {
            seq: None,
            id: id.into(),
            parent_id: parent.map(str::to_string),
            role: role.into(),
            name: name.into(),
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
            run: Some("run-7".into()),
            created_at: Some("2026-12-07T21:52:00.000+01:00".into()),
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

    /// Epoch of 2026-12-07T22:10:00+01:00.
    pub const NOW: i64 = 1_796_677_800;

    pub fn facts() -> Facts<'static> {
        Facts {
            now: NOW,
            route: Route::Master,
            docked: true,
            sidebar_collapsed: false,
            run_panel_shown: true,
            can_back: false,
            can_forward: false,
            agents: &[],
            command_agent: None,
            needs: 0,
            pending_approvals: 0,
            accounts: &[],
            tasks: &[],
            notes: &[],
            artifacts: &[],
            workflows: &[],
            runs: &[],
            roles: &[],
            mcp: &[],
            branches: &[],
            git: None,
            staged: 0,
            remote_busy: None,
            pr_branch: None,
            recents: &[],
            current_project: "/Users/me/harbor",
            recent_projects: &[],
            open_tasks: 0,
            to_merge: 0,
            reviews: 0,
            screenshots_pending: 0,
            designs_pending: 0,
            lines: None,
            graph_shown: false,
            can_save: false,
            notes_editable: false,
            can_new_session: true,
            background_tasks: 0,
            cleanup_available: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::{NOW, agent, facts};
    use super::*;
    use crate::view::palette::rank::{COMMAND_ORDER, PER_GROUP, TYPED_ORDER, rank};
    use core::prelude::v1::test;

    fn note(path: &str, writer: &str) -> Note {
        Note {
            scope: NoteScope::Shared,
            role: None,
            path: path.into(),
            title: path.into(),
            size: 10,
            updated_at: "2026-12-07T21:59:00.000+01:00".into(),
            writers: vec![proto::Access { agent_id: None, name: writer.into(), time: "2026-12-07T21:59:00.000+01:00".into() }],
            readers: vec![],
            pinned: false,
            stale: false,
        }
    }

    fn hit(kind: SearchKind, path: Option<&str>, count: u32) -> SearchHit {
        SearchHit {
            kind,
            agent_id: Some("a7.6".into()),
            agent_name: Some("Developer #2".into()),
            seq: Some(41),
            time: Some("2026-12-07T22:03:00.000+01:00".into()),
            title: path.unwrap_or("Developer #2 says").into(),
            snippet: "Using one MULTI so the counter can't drift".into(),
            count,
            scope: matches!(kind, SearchKind::Note).then_some(NoteScope::Shared),
            role: None,
            path: path.map(str::to_string),
        }
    }

    #[test]
    fn snippets_show_plain_text() {
        assert_eq!(plain_text("## Status after an hour"), "Status after an hour");
        assert_eq!(plain_text("> **Developer #2** has the `Redis` store"), "Developer #2 has the Redis store");
        assert_eq!(plain_text("- [x] ship it"), "ship it");
        assert_eq!(plain_text("3. rename `limits_store` first"), "rename limits_store first");
        assert_eq!(plain_text("see [the docs](https://example.com/a_b) and ![logo](x.png) now"), "see the docs and logo now");
        assert_eq!(plain_text("\u{2026}uses *one* MULTI and ~~two~~ __three__ \u{2014} fine"), "\u{2026}uses one MULTI and two three \u{2014} fine");
        assert_eq!(plain_text("a lone ## mark and snake_case - dash"), "a lone mark and snake_case - dash");
        assert_eq!(plain_text("plain text"), "plain text");
        assert_eq!(plain_text("##"), "");
        assert_eq!(plain_text(""), "");
    }

    #[test]
    fn agents_are_found_by_name_role_and_what_they_do() {
        let mut dev = agent("a7.6", "Developer #2", "developer", AgentStatus::Running, Some("a7.2"));
        dev.now = "editing src/limits/store.rs \u{2014} Redis store".into();
        let tester = agent("a7.7", "Tester #1", "tester", AgentStatus::NeedsApproval, Some("a7.2"));
        let agents = [dev, tester];
        let f = Facts { agents: &agents, ..facts() };
        let r = rank(local_items(&f), "store.rs", &TYPED_ORDER, PER_GROUP, NOW);
        let titles: Vec<&str> = r.rows().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Developer #2"]);
        assert_eq!(r.groups[0].items[0].detail, "editing src/limits/store.rs \u{2014} Redis store");
        // A word of the status finds the waiting one, and it carries the waiting bonus flag.
        let r = rank(local_items(&f), "needs approval", &TYPED_ORDER, PER_GROUP, NOW);
        assert_eq!(r.rows().next().map(|i| (i.title.as_str(), i.waiting, i.open)), Some(("Tester #1", true, true)));
    }

    #[test]
    fn notes_artifacts_tasks_and_roles_are_indexed_by_their_names() {
        let notes = [note("notes/redis-local-setup.md", "Tester #1")];
        let f = Facts { notes: &notes, open_tasks: 3, ..facts() };
        let r = rank(local_items(&f), "redis", &TYPED_ORDER, PER_GROUP, NOW);
        assert_eq!(r.groups[0].group, Group::Notes);
        assert_eq!(r.groups[0].items[0].detail, "Tester #1 \u{b7} 21:59");
        assert_eq!(r.groups[0].items[0].key, "note:shared:notes/redis-local-setup.md");
    }

    #[test]
    fn the_empty_palette_lists_recent_items_that_still_exist_then_the_areas() {
        let agents = [agent("a7.6", "Developer #2", "developer", AgentStatus::NeedsApproval, Some("a7.2"))];
        let recents = [
            RecentItem { kind: "agent".into(), key: "a7.6".into(), title: "Developer #2".into(), at: 5 },
            RecentItem { kind: "agent".into(), key: "gone".into(), title: "Gone".into(), at: 4 },
        ];
        let f = Facts { agents: &agents, recents: &recents, needs: 2, open_tasks: 6, ..facts() };
        let locals = local_items(&f);
        let recent = recent_items(&f, &locals);
        assert_eq!(recent.len(), 1);
        assert_eq!((recent[0].group, recent[0].detail.as_str(), recent[0].key.as_str()), (Group::Recent, "agent \u{b7} needs approval", "recent:agent:a7.6"));
        let go = go_items(&f, Group::GoTo);
        let titles: Vec<&str> = go.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(&titles[..4], ["Master", "Needs you", "Tasks", "Code"]);
        assert_eq!(go[1].detail, "2 waiting");
        assert_eq!(go[1].keys.as_deref(), Some("\u{2318}2"));
        assert_eq!(go[2].detail, "6 open");
        assert_eq!(go.len(), 12);
        // The items that were opened before rank above others with the same text.
        let r = rank(locals, "developer", &TYPED_ORDER, PER_GROUP, NOW);
        assert!(r.rows().next().is_some_and(|i| i.recent));
    }

    #[test]
    fn a_typed_area_name_finds_the_area() {
        let f = facts();
        let r = rank(local_items(&f), "usage", &TYPED_ORDER, PER_GROUP, NOW);
        assert_eq!(r.groups[0].group, Group::Areas);
        assert_eq!(r.groups[0].items[0].action, Action::Go(Route::Usage));
        assert_eq!(COMMAND_ORDER.len(), 12);
    }

    #[test]
    fn settings_are_found_by_label_and_by_key_name() {
        let f = facts();
        let by_label = rank(local_items(&f), "billing guard", &TYPED_ORDER, PER_GROUP, NOW);
        assert_eq!(by_label.groups[0].group, Group::CodeSettings);
        assert_eq!(by_label.groups[0].items[0].action, Action::Setting(SettingsTab::Accounts));
        let by_key = rank(local_items(&f), "askTimeoutMinutes", &TYPED_ORDER, PER_GROUP, NOW);
        assert_eq!(by_key.groups[0].items[0].title, "Minutes an ask waits for a reply");
        let notify = rank(local_items(&f), "workflow reaches", &TYPED_ORDER, PER_GROUP, NOW);
        assert_eq!(notify.groups[0].items[0].action, Action::Setting(SettingsTab::Notifications));
        let running = rank(local_items(&f), "running at once", &TYPED_ORDER, PER_GROUP, NOW);
        assert_eq!(running.groups[0].items[0].title, "Agents running at once");
    }

    #[test]
    fn a_body_hit_on_a_note_the_app_lists_joins_it_and_other_hits_are_added() {
        let notes = [note("notes/redis-local-setup.md", "Tester #1")];
        let f = Facts { notes: &notes, ..facts() };
        let local = local_items(&f);
        let n = local.len();
        let hits = [
            hit(SearchKind::Activity, None, 1),
            hit(SearchKind::Note, Some("notes/redis-local-setup.md"), 6),
            hit(SearchKind::Artifact, Some("dev-2-store.diff"), 14),
        ];
        let merged = merge_hits(local, &hits, "Redis", NOW);
        // The activity line and the artifact are new; the note is the one already listed.
        assert_eq!(merged.len(), n + 2);
        let note_item = merged.iter().find(|i| i.key == "note:shared:notes/redis-local-setup.md").unwrap();
        assert_eq!(note_item.detail, "mentions redis 6\u{d7}");
        assert!(!note_item.remote);
        let artifact = merged.iter().find(|i| i.key == "artifact:dev-2-store.diff").unwrap();
        assert_eq!((artifact.remote, artifact.detail.as_str(), artifact.group), (true, "mentions redis 14\u{d7}", Group::Notes));
        let activity = merged.iter().find(|i| i.key == "activity:a7.6:41").unwrap();
        assert_eq!(activity.group, Group::Activity);
        assert!(activity.detail.starts_with("22:03 \u{b7} Using one MULTI"));
        // A line that matched once says who and when instead of a count.
        let once = merge_hits(Vec::new(), &[hit(SearchKind::Note, Some("n.md"), 1)], "x", NOW);
        assert_eq!(once[0].detail, "Developer #2 \u{b7} 22:03");
    }

    #[test]
    fn a_hit_that_cannot_open_anything_is_left_out() {
        let mut broken = hit(SearchKind::Activity, None, 1);
        broken.agent_id = None;
        let mut no_path = hit(SearchKind::Note, None, 1);
        no_path.path = None;
        assert!(merge_hits(Vec::new(), &[broken, no_path], "x", NOW).is_empty());
    }
}
