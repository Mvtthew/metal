//! "New session": the Master header's button, the palette's command and the Agent menu's item all
//! run [`ShellCmd::NewSession`](super::shell::ShellCmd). The sidecar does the work in one request
//! (`session.new`: stops Master and the open agents of the run, children before parents, with what
//! waits on them, and starts the next run). This file decides when the command applies, what the
//! confirmation says and what the window does around the request.
//!
//! The pure parts come first and are unit tested.

use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol as proto;
use proto::{AgentInfo, Approval, ApprovalStatus, Command, Hold, Question, QuestionStatus, RunStatus, WorkflowRun};

use super::registry::hold_is_open;
use super::shell::{Route, crew_split, current_master, names_list};
use super::workflows::{run_title, waiting_gates};
use super::AppView;
use crate::ui::components::{Btn, BtnKind, ConfirmTone, confirmation};
use crate::ui::feedback::modal;
use super::shell::HEADER_HEIGHT;

/// How many names the confirmation lists before it says "and N more".
pub const NAMES_SHOWN: usize = 6;

/// What a New session stops, as the confirmation tells it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reset {
    /// The open or interrupted agents of the session, Master first, then the others in tree order.
    pub agents: Vec<String>,
    /// The workflow runs that are running or interrupted and were started by those agents: they stop with them.
    pub runs: Vec<String>,
    /// What waits for the user from those agents and ends with them.
    pub approvals: usize,
    pub questions: usize,
    pub holds: usize,
    /// Gates of the runs above.
    pub gates: usize,
}

/// The agents a New session stops: the Live crew (the tree of the current Master, an interrupted one
/// included) without the ones that are over.
pub fn session_agents(agents: &[AgentInfo]) -> Vec<&AgentInfo> {
    crew_split(agents).live.into_iter().filter(|a| a.status.is_open()).collect()
}

/// What stops and what ends with it, from the state the window holds.
pub fn plan(agents: &[AgentInfo], runs: &[WorkflowRun], approvals: &[Approval], questions: &[Question], holds: &[Hold]) -> Reset {
    let open = session_agents(agents);
    let ids: Vec<&str> = open.iter().map(|a| a.id.as_str()).collect();
    let mine = |id: &str| ids.contains(&id);
    let stopping: Vec<WorkflowRun> = runs
        .iter()
        .filter(|r| matches!(r.status, RunStatus::Running | RunStatus::Interrupted) && r.parent_agent_id.as_deref().is_some_and(mine))
        .cloned()
        .collect();
    Reset {
        agents: open.iter().map(|a| a.name.clone()).collect(),
        runs: stopping.iter().map(run_title).collect(),
        approvals: approvals.iter().filter(|a| a.status == ApprovalStatus::Pending && mine(&a.agent_id)).count(),
        questions: questions.iter().filter(|q| q.status == QuestionStatus::Pending && mine(&q.agent_id)).count(),
        holds: holds.iter().filter(|h| hold_is_open(h) && mine(&h.agent_id)).count(),
        gates: waiting_gates(&stopping).len(),
    }
}

/// "A, B and C"; past `NAMES_SHOWN` names, "A, B, C, D, E, F and 3 more".
pub fn list_with_more(names: &[String]) -> String {
    if names.len() <= NAMES_SHOWN {
        return names_list(names);
    }
    format!("{} and {} more", names[..NAMES_SHOWN].join(", "), names.len() - NAMES_SHOWN)
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl Reset {
    /// True when something is open: the command asks first.
    pub fn is_open(&self) -> bool {
        !self.agents.is_empty()
    }

    /// "This stops Master." or "This stops 8 open agents: Master, Leader #1, ... and 2 more."
    pub fn stops_line(&self) -> String {
        match self.agents.as_slice() {
            [] => String::new(),
            [one] => format!("This stops {one}."),
            all => format!("This stops {} open agents: {}.", all.len(), list_with_more(all)),
        }
    }

    /// What happens to the workflow runs of those agents: they stop with them. Nothing is said when there are none.
    pub fn runs_line(&self) -> Option<String> {
        match self.runs.as_slice() {
            [] => None,
            [one] => Some(format!("The workflow run {one} will be stopped too.")),
            many => Some(format!("The workflow runs {} will be stopped too.", list_with_more(many))),
        }
    }

    /// What waits for the user from those agents and ends with them. Nothing is said when nothing waits.
    pub fn waiting_line(&self) -> Option<String> {
        let parts: Vec<String> = [
            (self.approvals, "approval", "approvals"),
            (self.questions, "question", "questions"),
            (self.holds, "held start", "held starts"),
            (self.gates, "gate", "gates"),
        ]
        .into_iter()
        .filter(|(n, _, _)| *n > 0)
        .map(|(n, one, many)| plural(n, one, many))
        .collect();
        (!parts.is_empty()).then(|| format!("What waits for you from them ends with them: {}.", names_list(&parts)))
    }

    /// The one line about what stays.
    pub const KEPT_LINE: &'static str = "The session moves to Past with its transcripts and usage; tasks, notes, artifacts, worktrees and git state are not touched.";

    /// The lines of the confirmation, in order.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![self.stops_line()];
        lines.extend(self.runs_line());
        lines.extend(self.waiting_line());
        lines.push(Self::KEPT_LINE.to_string());
        lines
    }
}

/// Whether there is a session to leave: a Master in view (open, interrupted or over, of this run) or an agent of the run
/// that is still open. A brand-new project has neither, and neither has one that a New session just cleared.
pub fn can_reset(agents: &[AgentInfo], run: Option<&str>) -> bool {
    current_master(agents, run).is_some() || !session_agents(agents).is_empty()
}

impl AppView {
    /// What a New session would stop now.
    pub(super) fn session_plan(&self) -> Reset {
        plan(&self.agents, self.workflows.runs(), &self.approvals, &self.questions, &self.holds)
    }

    /// The command applies when there is a session to leave: a Master in view (open, interrupted or over)
    /// or an agent of the run that is still open. A brand-new project has neither.
    pub(super) fn can_new_session(&self) -> bool {
        can_reset(&self.agents, self.current_run())
    }

    /// The command: asks first when something is open, otherwise only clears the centre. Always from the Master screen.
    pub(super) fn new_session(&mut self, cx: &mut Context<Self>) {
        if !self.can_new_session() || !self.open_screen(Route::Master, cx) {
            return;
        }
        if self.session_plan().is_open() {
            self.shell.new_session_confirm = true;
        } else {
            self.reset_session(cx);
        }
        cx.notify();
    }

    /// Sends the request and leaves the composer ready; the stopped agents and the new run arrive as events.
    pub(super) fn reset_session(&mut self, cx: &mut Context<Self>) {
        self.shell.new_session_confirm = false;
        self.request(Command::SessionNew {});
        self.selected = None;
        self.shell.focus_composer = true;
        cx.notify();
    }

    /// The header's button: the default style (the confirmation carries the weight), disabled with nothing to leave.
    pub(super) fn new_session_button(&self, cx: &mut Context<Self>) -> AnyElement {
        Btn::new("new-session", "New session")
            .kind(BtnKind::Default)
            .icon("plus")
            .disabled(!self.can_new_session())
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.new_session(cx)))
            .into_any_element()
    }

    /// The confirmation, over the centre.
    pub(super) fn render_new_session_confirmation(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.shell.new_session_confirm {
            return None;
        }
        let reset = self.session_plan();
        let body = div().flex().flex_col().gap(px(8.)).children(reset.lines().into_iter().map(|line| div().child(line)));
        let dialog = confirmation(
            ConfirmTone::Action("plus"),
            "Start a new session?",
            body,
            vec![
                Btn::new("new-session-cancel", "Cancel")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.shell.new_session_confirm = false;
                        cx.notify();
                    }))
                    .into_any_element(),
                Btn::new("new-session-confirm", "Stop and start new session")
                    .kind(BtnKind::Primary)
                    .icon("plus")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.reset_session(cx)))
                    .into_any_element(),
            ],
            cx,
        );
        let cancel = cx.listener(|this, _: &ClickEvent, _, cx| {
            this.shell.new_session_confirm = false;
            cx.notify();
        });
        Some(modal("new-session-scrim", dialog, cancel, cx).top(px(HEADER_HEIGHT)).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use proto::{AgentStatus, StepKind, StepStatus};

    fn agent(id: &str, name: &str, parent: Option<&str>, status: AgentStatus, run: &str) -> AgentInfo {
        AgentInfo {
            seq: None,
            id: id.into(),
            parent_id: parent.map(str::to_string),
            role: if parent.is_none() { "master" } else { "developer" }.into(),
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
            run: Some(run.into()),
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

    fn session() -> Vec<AgentInfo> {
        vec![
            agent("a1", "Master", None, AgentStatus::Idle, "run-7"),
            agent("a2", "Leader #1", Some("a1"), AgentStatus::Running, "run-7"),
            agent("a3", "Planner #1", Some("a2"), AgentStatus::Done, "run-7"),
            agent("a4", "Developer #1", Some("a2"), AgentStatus::NeedsApproval, "run-7"),
            agent("a5", "Tester #1", Some("a2"), AgentStatus::Paused, "run-7"),
        ]
    }

    fn run_of(id: &str, number: u32, status: RunStatus, parent: &str) -> WorkflowRun {
        let mut run: WorkflowRun = serde_json::from_value(serde_json::json!({
            "id": id, "number": number, "name": "release-check", "status": "running", "input": "", "startedBy": { "agentId": null, "name": "you" },
            "parentAgentId": parent, "startedAt": "2026-12-07T14:00:00.000+01:00", "endedAt": null, "note": null, "steps": [], "changes": []
        }))
        .unwrap();
        run.status = status;
        run
    }

    fn approval(id: &str, agent_id: &str, status: ApprovalStatus) -> Approval {
        Approval { id: id.into(), agent_id: agent_id.into(), agent_name: "x".into(), tool: "Bash".into(), summary: "cargo tree".into(), reason: String::new(), time: String::new(), status }
    }

    fn question(id: &str, agent_id: &str, status: QuestionStatus) -> Question {
        Question { id: id.into(), agent_id: agent_id.into(), agent_name: "x".into(), text: "Per IP?".into(), time: String::new(), status, answer: None }
    }

    #[test]
    fn the_session_is_the_live_crew_without_the_agents_that_are_over() {
        let agents = session();
        let names: Vec<&str> = session_agents(&agents).iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Master", "Leader #1", "Developer #1", "Tester #1"]);
    }

    #[test]
    fn a_closed_master_leaves_nothing_to_stop() {
        let mut agents = session();
        for a in &mut agents {
            a.status = AgentStatus::Stopped;
        }
        assert!(!plan(&agents, &[], &[], &[], &[]).is_open());
        assert!(!plan(&[], &[], &[], &[], &[]).is_open());
    }

    #[test]
    fn an_interrupted_master_and_what_it_started_are_the_session() {
        let mut agents = session();
        for a in &mut agents {
            if a.status != AgentStatus::Done {
                a.status = AgentStatus::Interrupted;
            }
        }
        assert_eq!(plan(&agents, &[], &[], &[], &[]).agents, ["Master", "Leader #1", "Developer #1", "Tester #1"]);
    }

    #[test]
    fn the_confirmation_names_master_and_the_open_agents_with_their_count() {
        let reset = plan(&session(), &[], &[], &[], &[]);
        assert_eq!(reset.stops_line(), "This stops 4 open agents: Master, Leader #1, Developer #1 and Tester #1.");
        let alone = plan(&[agent("a1", "Master", None, AgentStatus::Idle, "run-7")], &[], &[], &[], &[]);
        assert_eq!(alone.stops_line(), "This stops Master.");
    }

    #[test]
    fn past_six_names_it_says_and_n_more() {
        let names: Vec<String> = (1..=9).map(|n| format!("Agent {n}")).collect();
        assert_eq!(list_with_more(&names), "Agent 1, Agent 2, Agent 3, Agent 4, Agent 5, Agent 6 and 3 more");
        assert_eq!(list_with_more(&names[..6]), "Agent 1, Agent 2, Agent 3, Agent 4, Agent 5 and Agent 6");
        let mut agents = vec![agent("a1", "Master", None, AgentStatus::Idle, "run-7")];
        agents.extend((2..=10).map(|n| agent(&format!("a{n}"), &format!("Developer #{n}"), Some("a1"), AgentStatus::Running, "run-7")));
        let line = plan(&agents, &[], &[], &[], &[]).stops_line();
        assert_eq!(line, "This stops 10 open agents: Master, Developer #2, Developer #3, Developer #4, Developer #5, Developer #6 and 4 more.");
    }

    #[test]
    fn a_running_workflow_run_of_the_session_is_said_to_stop_too() {
        let agents = session();
        let runs = [run_of("w15", 15, RunStatus::Running, "a1"), run_of("w14", 14, RunStatus::Done, "a1"), run_of("w9", 9, RunStatus::Running, "a99"), run_of("w16", 16, RunStatus::Interrupted, "a2")];
        let reset = plan(&agents, &runs, &[], &[], &[]);
        assert_eq!(reset.runs, ["release-check #15", "release-check #16"]);
        assert_eq!(reset.runs_line().as_deref(), Some("The workflow runs release-check #15 and release-check #16 will be stopped too."));
        let one = plan(&agents, &runs[..1], &[], &[], &[]);
        assert_eq!(one.runs_line().as_deref(), Some("The workflow run release-check #15 will be stopped too."));
        assert_eq!(plan(&agents, &runs[1..3], &[], &[], &[]).runs_line(), None);
    }

    #[test]
    fn what_waits_for_the_user_from_these_agents_is_counted_and_the_rest_is_left_out() {
        let agents = session();
        let mut run = run_of("w15", 15, RunStatus::Running, "a1");
        let mut gate: proto::StepRun = serde_json::from_value(serde_json::json!({
            "id": "g", "title": "Approve", "kind": "gate", "prompt": "", "needs": [], "status": "gate", "agentIds": [], "childRunIds": [], "startedAt": "2026-12-07T14:01:00.000+01:00",
            "endedAt": null, "result": null, "note": null, "paused": false, "role": null, "workflow": null, "items": null, "forEach": null
        }))
        .unwrap_or_else(|e| panic!("{e}"));
        gate.kind = StepKind::Gate;
        gate.status = StepStatus::Gate;
        run.steps.push(gate);
        let approvals = [approval("ap1", "a4", ApprovalStatus::Pending), approval("ap2", "a4", ApprovalStatus::Allowed), approval("ap3", "a99", ApprovalStatus::Pending)];
        let questions = [question("q1", "a2", QuestionStatus::Pending), question("q2", "a2", QuestionStatus::Pending), question("q3", "a2", QuestionStatus::Answered)];
        let reset = plan(&agents, std::slice::from_ref(&run), &approvals, &questions, &[]);
        assert_eq!((reset.approvals, reset.questions, reset.holds, reset.gates), (1, 2, 0, 1));
        assert_eq!(reset.waiting_line().as_deref(), Some("What waits for you from them ends with them: 1 approval, 2 questions and 1 gate."));
        assert_eq!(plan(&agents, &[], &[], &[], &[]).waiting_line(), None);
    }

    #[test]
    fn the_command_applies_with_a_session_and_not_in_a_new_project_or_after_it_was_cleared() {
        assert!(!can_reset(&[], None));
        assert!(!can_reset(&[], Some("run-7")));
        let live = session();
        assert!(can_reset(&live, Some("run-7")));
        // Master closed, nothing else open: no confirmation, but the centre can still be cleared.
        let mut over = session();
        for a in &mut over {
            a.status = AgentStatus::Stopped;
        }
        assert!(can_reset(&over, Some("run-7")));
        assert!(!plan(&over, &[], &[], &[], &[]).is_open());
        // The sidecar went on to run-8: the finished session is under Past and there is nothing to leave.
        assert!(!can_reset(&over, Some("run-8")));
        // An interrupted Master of an earlier run is still the one Master in view.
        let mut quit = session();
        for a in &mut quit {
            a.status = AgentStatus::Interrupted;
        }
        assert!(can_reset(&quit, Some("run-8")));
    }

    #[test]
    fn the_dialog_says_in_one_line_what_stays() {
        let reset = plan(&session(), &[], &[], &[], &[]);
        let lines = reset.lines();
        assert_eq!(lines.first().map(String::as_str), Some("This stops 4 open agents: Master, Leader #1, Developer #1 and Tester #1."));
        assert_eq!(lines.last().map(String::as_str), Some(Reset::KEPT_LINE));
        assert!(Reset::KEPT_LINE.contains("Past") && Reset::KEPT_LINE.contains("worktrees") && !Reset::KEPT_LINE.contains('\n'));
        assert_eq!(lines.len(), 2);
    }
}
