//! Background tasks and "restart with current role settings" (Metal 1.1.0).
//!
//! The header carries a button with a count while the run has background tasks (a dev server, a
//! `sleep` an agent started); it opens a popover that lists them, each with two icon buttons: stop it
//! and tell the agent, or kill it without telling. A restart is the same session started again with the
//! role as it is now; the confirmation says what ends with the session.
//!
//! The pure parts come first and are unit tested.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol as proto;
use proto::{AgentInfo, BackgroundTask, Command};

use super::shell::{HEADER_HEIGHT, duration_label, names_list};
use super::{AppView, resume_time};
use crate::ui::components::{Btn, BtnKind, ConfirmTone, IconBtn, TagKind, confirmation, mono_font, tag};
use crate::ui::feedback::{PopoverConfirm, modal};
use crate::ui::theme::tokens;

/// Width of the popover.
pub const POPOVER_WIDTH: f32 = 360.;

/// How long a row says "stopping…" after a click before it offers the buttons again. The next
/// `background.changed` removes the row; when the request failed, the buttons come back after this.
pub const STOPPING_SECONDS: i64 = 10;

/// The tooltip of the "role changed" tag.
pub const ROLE_CHANGED_TIP: &str = "The role was edited after this agent started. Restart it to apply.";

// ---- pure parts ------------------------------------------------------------------------------------

/// How long a task has run: "4 min", "2 h 15 min", "under 1 min". Empty when the start is unreadable.
pub fn running_label(started_at: &str, now: i64) -> String {
    match resume_time::parse_iso(started_at) {
        Some(at) => duration_label(now - at.epoch),
        None => String::new(),
    }
}

/// The text of the count chip on the header button.
pub fn chip_text(count: usize) -> String {
    if count > 99 { "99+".into() } else { count.to_string() }
}

/// The first non-empty line of a description, so a command with a here-document stays one line.
pub fn first_line(text: &str) -> String {
    text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string()
}

/// The background tasks of one agent.
#[derive(Debug, PartialEq)]
pub struct AgentTasks<'a> {
    pub agent_id: &'a str,
    /// The agent's name; its id when the agent is not known.
    pub name: String,
    /// Oldest first.
    pub tasks: Vec<&'a BackgroundTask>,
}

/// The tasks grouped by agent. Agents come in the order of the Crew list (Master first); an agent that
/// is not in the list comes last, by id. Within an agent the oldest task is first.
pub fn by_agent<'a>(tasks: &'a [BackgroundTask], agents: &[AgentInfo]) -> Vec<AgentTasks<'a>> {
    let position = |id: &str| agents.iter().position(|a| a.id == id).unwrap_or(usize::MAX);
    let mut ids: Vec<&str> = Vec::new();
    for task in tasks {
        if !ids.contains(&task.agent_id.as_str()) {
            ids.push(&task.agent_id);
        }
    }
    ids.sort_by(|a, b| position(a).cmp(&position(b)).then_with(|| a.cmp(b)));
    ids.into_iter()
        .map(|id| {
            let mut mine: Vec<&BackgroundTask> = tasks.iter().filter(|t| t.agent_id == id).collect();
            mine.sort_by(|a, b| started(a).cmp(&started(b)).then_with(|| a.task_id.cmp(&b.task_id)));
            let name = agents.iter().find(|a| a.id == id).map_or_else(|| id.to_string(), |a| a.name.clone());
            AgentTasks { agent_id: id, name, tasks: mine }
        })
        .collect()
}

fn started(task: &BackgroundTask) -> i64 {
    resume_time::parse_iso(&task.started_at).map_or(i64::MAX, |t| t.epoch)
}

/// Whether "stopping…" is still shown for a task asked to stop at `asked`.
pub fn is_stopping(asked: Option<i64>, now: i64) -> bool {
    asked.is_some_and(|at| now - at < STOPPING_SECONDS)
}

/// A restart applies to an agent that is open.
pub fn can_restart(agent: &AgentInfo) -> bool {
    agent.status.is_open()
}

/// The open agents that use a role.
pub fn agents_using_role<'a>(agents: &'a [AgentInfo], role: &str) -> Vec<&'a AgentInfo> {
    agents.iter().filter(|a| a.role == role && can_restart(a)).collect()
}

/// "1 running agent uses this role", "3 running agents use this role".
pub fn role_users_text(n: usize) -> String {
    if n == 1 { "1 running agent uses this role".into() } else { format!("{n} running agents use this role") }
}

/// What a restart does, as the confirmation tells it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RestartPlan {
    /// The agents that restart (open ones only), in the order asked.
    pub names: Vec<String>,
    /// The background tasks that end with their sessions: the description, and the agent's name.
    pub tasks: Vec<(String, String)>,
}

/// What restarting these agents does: only open agents restart; their background tasks end with them.
pub fn restart_plan(ids: &[String], agents: &[AgentInfo], tasks: &[BackgroundTask]) -> RestartPlan {
    let open: Vec<&AgentInfo> = ids.iter().filter_map(|id| agents.iter().find(|a| &a.id == id)).filter(|a| can_restart(a)).collect();
    let mut ending = Vec::new();
    for agent in &open {
        let mut mine: Vec<&BackgroundTask> = tasks.iter().filter(|t| t.agent_id == agent.id).collect();
        mine.sort_by(|a, b| started(a).cmp(&started(b)).then_with(|| a.task_id.cmp(&b.task_id)));
        ending.extend(mine.into_iter().map(|t| (first_line(&t.description), agent.name.clone())));
    }
    RestartPlan { names: open.iter().map(|a| a.name.clone()).collect(), tasks: ending }
}

impl RestartPlan {
    /// Nothing to restart.
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// "Restart Master?" or "Restart 3 agents?".
    pub fn title(&self) -> String {
        match self.names.as_slice() {
            [one] => format!("Restart {one}?"),
            many => format!("Restart {} agents?", many.len()),
        }
    }

    /// What happens to the turn, the conversation and the role.
    pub fn lines(&self) -> Vec<String> {
        match self.names.as_slice() {
            [one] => vec![format!("The current turn of {one} will be interrupted. The conversation is kept, and the agent goes on with its role as it is now.")],
            many => vec![format!(
                "The current turns of {} will be interrupted. The conversations are kept, and the agents go on with their roles as they are now.",
                names_list(&many.iter().take(6).cloned().collect::<Vec<_>>()) + &if many.len() > 6 { format!(" and {} more", many.len() - 6) } else { String::new() }
            )],
        }
    }

    /// The sentence before the list of tasks; `None` when none end.
    pub fn tasks_lead(&self) -> Option<&'static str> {
        (!self.tasks.is_empty()).then_some(if self.tasks.len() == 1 { "This background task ends with the session:" } else { "These background tasks end with the session:" })
    }

    /// One line per task; with several agents the agent's name follows.
    pub fn task_lines(&self) -> Vec<String> {
        let several = self.names.len() > 1;
        self.tasks.iter().map(|(description, agent)| if several { format!("{description} ({agent})") } else { description.clone() }).collect()
    }
}

// ---- state -----------------------------------------------------------------------------------------

/// The background tasks of the run and what the window shows of them.
#[derive(Default)]
pub struct State {
    tasks: Vec<BackgroundTask>,
    /// The popover is open.
    open: bool,
    /// Changes whenever the popover opens or closes, so an old refresh loop ends.
    epoch: u64,
    /// Tasks asked to stop (agent id, task id) and when (epoch seconds).
    stopping: HashMap<(String, String), i64>,
    /// The agents a confirmation waits to restart.
    restart: Option<Vec<String>>,
}

impl State {
    /// Replaces the list (the whole run, from the snapshot or `background.changed`).
    pub fn set_tasks(&mut self, tasks: Vec<BackgroundTask>) {
        self.stopping.retain(|(agent, task), _| tasks.iter().any(|t| &t.agent_id == agent && &t.task_id == task));
        if tasks.is_empty() && self.open {
            self.open = false;
            self.epoch += 1;
        }
        self.tasks = tasks;
    }

    /// How many tasks run.
    pub fn count(&self) -> usize {
        self.tasks.len()
    }
}

// ---- the window ------------------------------------------------------------------------------------

impl AppView {
    /// Opens the popover and keeps it fresh (the running times, the "stopping…" rows) while it is open.
    pub(super) fn open_background(&mut self, cx: &mut Context<Self>) {
        if self.background.tasks.is_empty() {
            return;
        }
        self.background.open = true;
        self.background.epoch += 1;
        let epoch = self.background.epoch;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                let keep = this.update(cx, |this, cx| {
                    let live = this.background.open && this.background.epoch == epoch;
                    if live {
                        cx.notify();
                    }
                    live
                });
                if !keep.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn close_background(&mut self, cx: &mut Context<Self>) {
        if self.background.open {
            self.background.open = false;
            self.background.epoch += 1;
            cx.notify();
        }
    }

    /// Asks the sidecar to end a task; the row says "stopping…" until `background.changed` drops it.
    fn stop_background_task(&mut self, agent_id: String, task_id: String, notify: bool, cx: &mut Context<Self>) {
        if self.request(Command::BackgroundStop { agent_id: agent_id.clone(), task_id: task_id.clone(), notify }).is_some() {
            self.background.stopping.insert((agent_id, task_id), resume_time::now_epoch());
        }
        cx.notify();
    }

    /// The header's button with the count and its popover; `None` while the run has no background task.
    pub(super) fn background_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let count = self.background.count();
        if count == 0 {
            return None;
        }
        let t = tokens(cx);
        let mono = mono_font(cx);
        let open = self.background.open;
        let button = IconBtn::new("background-tasks", "terminal", "Background tasks").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            if this.background.open { this.close_background(cx) } else { this.open_background(cx) }
        }));
        let button = if open { button.secondary() } else { button };
        let chip = div()
            .absolute()
            .top(px(-3.))
            .right(px(-3.))
            .flex()
            .items_center()
            .justify_center()
            .min_w(px(15.))
            .h(px(15.))
            .px(px(3.))
            .rounded_full()
            .bg(t.ac)
            .text_color(t.ac_on)
            .font_family(mono)
            .text_size(px(10.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(chip_text(count));
        let trigger = div().relative().child(button).child(chip);
        let dialog = open.then(|| self.render_background_popover(cx));
        Some(PopoverConfirm::new("background-popover", trigger, cx.listener(|this, _: &ClickEvent, _, cx| this.close_background(cx))).width(POPOVER_WIDTH).dialog(dialog).into_any_element())
    }

    fn render_background_popover(&self, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let now = resume_time::now_epoch();
        let groups = by_agent(&self.background.tasks, &self.agents);
        let mut rows: Vec<AnyElement> = Vec::new();
        for group in &groups {
            for task in &group.tasks {
                let key = (task.agent_id.clone(), task.task_id.clone());
                let stopping = is_stopping(self.background.stopping.get(&key).copied(), now);
                let full: SharedString = task.description.trim().to_string().into();
                let name = group.name.clone();
                let suffix = format!("{}-{}", task.agent_id, task.task_id);
                let controls = if stopping {
                    div().flex_none().text_size(px(11.5)).text_color(t.mu).child("stopping\u{2026}").into_any_element()
                } else {
                    let (a1, k1) = (task.agent_id.clone(), task.task_id.clone());
                    let (a2, k2) = (task.agent_id.clone(), task.task_id.clone());
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(2.))
                        .child(
                            IconBtn::new(SharedString::from(format!("bg-stop-{suffix}")), "circle-stop", format!("Stop and tell {name}"))
                                .small()
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.stop_background_task(a1.clone(), k1.clone(), true, cx))),
                        )
                        .child(
                            IconBtn::new(SharedString::from(format!("bg-kill-{suffix}")), "ban", "Kill without telling")
                                .small()
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.stop_background_task(a2.clone(), k2.clone(), false, cx))),
                        )
                        .into_any_element()
                };
                let tip = full.clone();
                rows.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(14.))
                        .py(px(7.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(1.))
                                .child(
                                    div()
                                        .id(SharedString::from(format!("bg-desc-{suffix}")))
                                        .min_w_0()
                                        .truncate()
                                        .font_family(mono.clone())
                                        .text_size(px(12.))
                                        .text_color(t.tx)
                                        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                                        .child(first_line(&task.description)),
                                )
                                .child(div().min_w_0().truncate().text_size(px(11.5)).text_color(t.mu).child(format!("{} \u{b7} {}", group.name, running_label(&task.started_at, now)))),
                        )
                        .child(controls)
                        .into_any_element(),
                );
            }
        }
        div()
            .flex()
            .flex_col()
            .rounded(px(14.))
            .border_1()
            .border_color(t.line2)
            .bg(t.s1)
            .overflow_hidden()
            .child(div().px(px(14.)).pt(px(12.)).pb(px(6.)).text_size(px(13.5)).font_weight(FontWeight::BOLD).text_color(t.tx).child("Background tasks"))
            .child(div().id("background-rows").flex().flex_col().max_h(px(320.)).overflow_y_scroll().pb(px(6.)).children(rows))
    }

    // ---- restart ---------------------------------------------------------------------------------

    /// Asks before restarting these agents with the role settings as they are now.
    pub(super) fn ask_restart(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let plan = restart_plan(&ids, &self.agents, &self.background.tasks);
        if plan.is_empty() {
            return;
        }
        self.background.restart = Some(ids);
        cx.notify();
    }

    fn cancel_restart(&mut self, cx: &mut Context<Self>) {
        self.background.restart = None;
        cx.notify();
    }

    fn confirm_restart(&mut self, cx: &mut Context<Self>) {
        let Some(ids) = self.background.restart.take() else { return };
        let open: Vec<String> = ids.into_iter().filter(|id| self.agents.iter().any(|a| &a.id == id && can_restart(a))).collect();
        for id in open {
            self.request(Command::AgentRestart { agent_id: id });
        }
        self.clear_restart_offer();
        cx.notify();
    }

    /// The restart control of one agent (an icon button), `None` when it is not open.
    pub(super) fn restart_button(&self, id: impl Into<ElementId>, agent: &AgentInfo, tip: String, small: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !can_restart(agent) {
            return None;
        }
        let agent_id = agent.id.clone();
        let button = IconBtn::new(id, "refresh-cw", tip);
        let button = if small { button.small() } else { button };
        Some(button.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_restart(vec![agent_id.clone()], cx))).into_any_element())
    }

    /// The restart confirmation, over the centre.
    pub(super) fn render_restart_confirmation(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ids = self.background.restart.clone()?;
        let plan = restart_plan(&ids, &self.agents, &self.background.tasks);
        if plan.is_empty() {
            return None;
        }
        let t = tokens(cx);
        let mono = mono_font(cx);
        let body = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(plan.lines().into_iter().map(|line| div().child(line)))
            .children(plan.tasks_lead().map(|lead| {
                div().flex().flex_col().gap(px(3.)).child(div().child(lead)).children(
                    plan.task_lines().into_iter().map(|line| div().min_w_0().truncate().font_family(mono.clone()).text_size(px(12.)).text_color(t.tx).child(line)),
                )
            }));
        let dialog = confirmation(
            ConfirmTone::Action("refresh-cw"),
            plan.title(),
            body,
            vec![
                Btn::new("restart-cancel", "Cancel").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_restart(cx))).into_any_element(),
                Btn::new("restart-confirm", "Restart")
                    .kind(BtnKind::Primary)
                    .icon("refresh-cw")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.confirm_restart(cx)))
                    .into_any_element(),
            ],
            cx,
        );
        let cancel = cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_restart(cx));
        Some(modal("restart-scrim", dialog, cancel, cx).top(px(HEADER_HEIGHT)).into_any_element())
    }

    /// Restarts the open agents that use `role`, after one confirmation (the Roles screen's notice).
    pub(super) fn ask_restart_role_users(&mut self, role: &str, cx: &mut Context<Self>) {
        let ids = agents_using_role(&self.agents, role).into_iter().map(|a| a.id.clone()).collect();
        self.ask_restart(ids, cx);
    }
}

/// The amber "role changed" tag with its tooltip.
pub fn role_changed_tag(id: impl Into<ElementId>, cx: &App) -> AnyElement {
    tag("role changed", TagKind::Amber, None, cx).id(id).tooltip(|window, cx| Tooltip::new(ROLE_CHANGED_TIP).build(window, cx)).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use proto::AgentStatus;

    const NOW: i64 = 1_796_656_800; // 2026-12-07T15:20:00Z

    fn task(agent: &str, id: &str, description: &str, started_at: &str) -> BackgroundTask {
        BackgroundTask { agent_id: agent.into(), task_id: id.into(), description: description.into(), task_type: Some("local_bash".into()), started_at: started_at.into() }
    }

    fn agent(id: &str, name: &str, role: &str, status: AgentStatus) -> AgentInfo {
        AgentInfo {
            seq: None,
            id: id.into(),
            parent_id: None,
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
    fn the_running_time_reads_like_the_rest_of_the_app() {
        assert_eq!(running_label("2026-12-07T16:16:00.000+01:00", NOW), "4 min");
        assert_eq!(running_label("2026-12-07T14:05:00.000+01:00", NOW), "2 h 15 min");
        assert_eq!(running_label("2026-12-07T16:19:40.000+01:00", NOW), "under 1 min");
        // A start in the future (clock drift) does not go negative.
        assert_eq!(running_label("2026-12-07T16:30:00.000+01:00", NOW), "under 1 min");
        assert_eq!(running_label("yesterday", NOW), "");
    }

    #[test]
    fn the_chip_stops_at_99() {
        assert_eq!((chip_text(1).as_str(), chip_text(99).as_str(), chip_text(100).as_str()), ("1", "99", "99+"));
    }

    #[test]
    fn a_description_is_cut_to_its_first_line() {
        assert_eq!(first_line("bun run dev"), "bun run dev");
        assert_eq!(first_line("\n  cat <<EOF\nbody\nEOF"), "cat <<EOF");
        assert_eq!(first_line(""), "");
    }

    #[test]
    fn tasks_are_grouped_by_agent_in_crew_order_and_the_oldest_comes_first() {
        let agents = [agent("a1", "Master", "master", AgentStatus::Idle), agent("a2", "Developer #1", "developer", AgentStatus::Running)];
        let tasks = [
            task("a2", "t2", "later", "2026-12-07T16:18:00.000+01:00"),
            task("a9", "t9", "stranger", "2026-12-07T16:00:00.000+01:00"),
            task("a1", "t1", "first of master", "2026-12-07T16:10:00.000+01:00"),
            task("a2", "t3", "earlier", "2026-12-07T16:05:00.000+01:00"),
            task("a1", "t0", "unreadable time", "soon"),
        ];
        let groups = by_agent(&tasks, &agents);
        let shape: Vec<(&str, &str, Vec<&str>)> = groups.iter().map(|g| (g.agent_id, g.name.as_str(), g.tasks.iter().map(|t| t.task_id.as_str()).collect())).collect();
        assert_eq!(shape, [("a1", "Master", vec!["t1", "t0"]), ("a2", "Developer #1", vec!["t3", "t2"]), ("a9", "a9", vec!["t9"])]);
        assert!(by_agent(&[], &agents).is_empty());
    }

    #[test]
    fn stopping_holds_for_ten_seconds() {
        assert!(is_stopping(Some(NOW), NOW + 9));
        assert!(!is_stopping(Some(NOW), NOW + 10));
        assert!(!is_stopping(None, NOW));
    }

    #[test]
    fn only_open_agents_restart() {
        for (status, open) in [(AgentStatus::Running, true), (AgentStatus::Idle, true), (AgentStatus::Paused, true), (AgentStatus::Done, false), (AgentStatus::Stopped, false), (AgentStatus::Error, false)] {
            assert_eq!(can_restart(&agent("a", "A", "developer", status)), open);
        }
        let agents = [agent("a1", "Developer #1", "developer", AgentStatus::Running), agent("a2", "Developer #2", "developer", AgentStatus::Done), agent("a3", "Tester #1", "tester", AgentStatus::Idle)];
        let names: Vec<&str> = agents_using_role(&agents, "developer").iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Developer #1"]);
    }

    #[test]
    fn the_notice_counts_the_agents_that_use_the_role() {
        assert_eq!(role_users_text(1), "1 running agent uses this role");
        assert_eq!(role_users_text(3), "3 running agents use this role");
    }

    #[test]
    fn the_confirmation_says_what_is_interrupted_kept_and_ended() {
        let agents = [agent("a1", "Master", "master", AgentStatus::Running), agent("a2", "Developer #2", "developer", AgentStatus::Done)];
        let tasks = [task("a1", "t1", "bun run dev", "2026-12-07T16:06:00.000+01:00"), task("a2", "t2", "sleep 600", "2026-12-07T16:18:00.000+01:00")];
        let plan = restart_plan(&["a1".into(), "a2".into()], &agents, &tasks);
        assert_eq!(plan.title(), "Restart Master?");
        assert_eq!(plan.lines(), ["The current turn of Master will be interrupted. The conversation is kept, and the agent goes on with its role as it is now."]);
        assert_eq!(plan.tasks_lead(), Some("This background task ends with the session:"));
        assert_eq!(plan.task_lines(), ["bun run dev"]);
        // An agent that is over is left out, with its tasks.
        assert!(restart_plan(&["a2".into()], &agents, &tasks).is_empty());
    }

    #[test]
    fn several_agents_are_named_and_their_tasks_say_whose_they_are() {
        let agents = [agent("a1", "Developer #1", "developer", AgentStatus::Running), agent("a2", "Developer #2", "developer", AgentStatus::Idle)];
        let tasks = [task("a2", "t2", "sleep 600 # wait for CI", "2026-12-07T16:18:00.000+01:00"), task("a1", "t1", "bun run dev", "2026-12-07T16:06:00.000+01:00")];
        let plan = restart_plan(&["a1".into(), "a2".into()], &agents, &tasks);
        assert_eq!(plan.title(), "Restart 2 agents?");
        assert!(plan.lines()[0].starts_with("The current turns of Developer #1 and Developer #2 will be interrupted."));
        assert_eq!(plan.tasks_lead(), Some("These background tasks end with the session:"));
        assert_eq!(plan.task_lines(), ["bun run dev (Developer #1)", "sleep 600 # wait for CI (Developer #2)"]);
        let none = restart_plan(&["a1".into()], &agents, &[]);
        assert_eq!((none.tasks_lead(), none.task_lines().len()), (None, 0));
    }

    #[test]
    fn a_new_list_forgets_the_rows_that_were_asked_to_stop_and_closes_an_empty_popover() {
        let mut state = State::default();
        state.set_tasks(vec![task("a1", "t1", "x", "2026-12-07T16:06:00.000+01:00"), task("a1", "t2", "y", "2026-12-07T16:07:00.000+01:00")]);
        state.stopping.insert(("a1".into(), "t1".into()), NOW);
        state.stopping.insert(("a1".into(), "t2".into()), NOW);
        state.open = true;
        state.set_tasks(vec![task("a1", "t2", "y", "2026-12-07T16:07:00.000+01:00")]);
        assert_eq!(state.stopping.len(), 1);
        assert!(state.open);
        assert_eq!(state.count(), 1);
        state.set_tasks(vec![]);
        assert!(!state.open && state.stopping.is_empty());
    }
}
