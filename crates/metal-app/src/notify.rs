//! Mac notifications: what raises one, what retracts one, and what a click opens. The decisions are
//! pure and unit tested; [`Notifier`] is the thin layer that talks to the platform.
//!
//! macOS shows notifications only from a signed app bundle (`scripts/bundle.sh`). Outside one,
//! [`Notifier`] never calls the platform.

use std::collections::BTreeSet;

use gpui_kit::*;
use metal_protocol as proto;
use proto::{AgentStatus, ApprovalStatus, CleanupSettings, CleanupTrigger, Event, NotificationKey, Notifications, QuestionStatus, RunStatus, StepStatus};

/// The identifier and name the system shows the app under.
pub const APP_ID: &str = "dev.metal.Metal";
pub const APP_NAME: &str = "Metal";

/// Longest body of an approval and of a question, in characters.
const APPROVAL_BODY_MAX: usize = 120;
const QUESTION_BODY_MAX: usize = 160;
/// Longest title or body of the other kinds.
const OTHER_MAX: usize = 160;

/// True when the executable runs from an app bundle, which the notification centre requires.
pub fn in_bundle() -> bool {
    std::env::current_exe().is_ok_and(|path| path_in_bundle(&path.to_string_lossy()))
}

fn path_in_bundle(path: &str) -> bool {
    path.contains(".app/Contents/MacOS/")
}

/// One notification to post.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub tag: String,
    pub title: String,
    pub body: String,
}

/// What an event changes in the notification centre.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub post: Vec<Note>,
    /// Tags to retract. May name notifications that were never posted.
    pub dismiss: Vec<String>,
}

/// What the app knew before the event.
pub struct Known<'a> {
    pub agents: &'a [proto::AgentInfo],
    pub approvals: &'a [proto::Approval],
    pub questions: &'a [proto::Question],
    pub accounts: &'a [proto::AccountState],
    pub runs: &'a [proto::WorkflowRun],
}

/// Puts text on one line and cuts it to at most `max` characters, ending in an ellipsis when cut.
pub fn clip(text: &str, max: usize) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= max {
        return one_line;
    }
    let mut out: String = one_line.chars().take(max.saturating_sub(1)).collect();
    out.truncate(out.trim_end().len());
    out.push('\u{2026}');
    out
}

/// What `event` raises and retracts, given the state before it. Notifications are raised only
/// while the window is not `active` and their switch is on; retracting does not depend on either.
pub fn decide(known: &Known, event: &Event, switches: &Notifications, active: bool, cleanup: &CleanupSettings) -> Plan {
    let mut plan = Plan::default();
    let mut raise = |key: NotificationKey, note: Note| {
        if !active && switches.get(key) {
            plan.post.push(note);
        }
    };
    let mut dismiss = Vec::new();
    match event {
        Event::ApprovalRequested { approval } | Event::ApprovalResolved { approval } => {
            let tag = format!("approval:{}", approval.id);
            if approval.status == ApprovalStatus::Pending {
                let was_pending = known.approvals.iter().any(|a| a.id == approval.id && a.status == ApprovalStatus::Pending);
                if !was_pending {
                    let body = if approval.summary.trim().is_empty() { approval.tool.clone() } else { format!("{}: {}", approval.tool, approval.summary) };
                    raise(
                        NotificationKey::Approval,
                        Note { tag, title: clip(&format!("{} needs your approval", approval.agent_name), OTHER_MAX), body: clip(&body, APPROVAL_BODY_MAX) },
                    );
                }
            } else {
                dismiss.push(tag);
            }
        }
        Event::QuestionAsked { question } | Event::QuestionAnswered { question } => {
            let tag = format!("question:{}", question.id);
            if question.status == QuestionStatus::Pending {
                let was_pending = known.questions.iter().any(|q| q.id == question.id && q.status == QuestionStatus::Pending);
                if !was_pending {
                    raise(
                        NotificationKey::Question,
                        Note { tag, title: clip(&format!("{} asks you", question.agent_name), OTHER_MAX), body: clip(&question.text, QUESTION_BODY_MAX) },
                    );
                }
            } else {
                dismiss.push(tag);
            }
        }
        Event::AccountUpdated { account } => {
            let tag = format!("account:{}", account.name);
            let was_paused = known.accounts.iter().any(|a| a.name == account.name && a.paused);
            if account.paused && !was_paused {
                raise(NotificationKey::Limit, Note { tag, title: clip(&format!("Account {} is paused", account.name), OTHER_MAX), body: account_body(account) });
            } else if !account.paused {
                dismiss.push(tag);
            }
        }
        Event::WorkflowUpdated { run } => {
            let before = known.runs.iter().find(|r| r.id == run.id);
            // Gates: one notification per gate that starts waiting, retracted once it is answered.
            for step in &run.steps {
                let waiting = run.status == RunStatus::Running && step.status == StepStatus::Gate;
                let tag = format!("gate:{}:{}", run.id, step.id);
                if waiting {
                    let was_waiting = before.is_some_and(|b| b.status == RunStatus::Running && b.steps.iter().any(|s| s.id == step.id && s.status == StepStatus::Gate));
                    if !was_waiting {
                        raise(NotificationKey::Gate, Note { tag, title: clip(&format!("{} waits for you", run.name), OTHER_MAX), body: clip(&step.title, OTHER_MAX) });
                    }
                } else {
                    dismiss.push(tag);
                }
            }
            // A top-level run that was running and is now done or failed. A stopped run raises nothing.
            let finished = matches!(run.status, RunStatus::Done | RunStatus::Failed);
            if finished && run.parent_run_id.is_none() && before.is_some_and(|b| b.status == RunStatus::Running) {
                let verb = if run.status == RunStatus::Done { "finished" } else { "failed" };
                let mut body = format!("Run {}", run.number);
                if let Some(note) = run.note.as_deref().filter(|n| !n.trim().is_empty()) {
                    body.push_str(": ");
                    body.push_str(note);
                }
                raise(
                    NotificationKey::Run,
                    Note { tag: format!("run:{}", run.id), title: clip(&format!("{} {verb}", run.name), OTHER_MAX), body: clip(&body, OTHER_MAX) },
                );
            }
        }
        Event::AgentUpdated { agent } => {
            let before = known.agents.iter().find(|a| a.id == agent.id);
            let went_idle = agent.parent_id.is_none()
                && agent.status == AgentStatus::Idle
                && before.is_some_and(|b| b.status == AgentStatus::Running);
            if went_idle && !has_open_descendant(known.agents, agent) && !has_pending(known) {
                raise(
                    NotificationKey::Run,
                    Note { tag: "master".into(), title: "Master is waiting for you".into(), body: clip(&agent.now, OTHER_MAX) },
                );
            }
        }
        Event::CleanupFinished { trigger: CleanupTrigger::Auto, mode, trashed, changed, saved_chars, .. } => {
            if !active && cleanup.notify {
                if let Some(body) = crate::view::memory::cleanup::cleanup_counts(*mode, *trashed, *changed, *saved_chars) {
                    plan.post.push(Note { tag: "cleanup".into(), title: "Cleanup finished".into(), body: clip(&body, OTHER_MAX) });
                }
            }
        }
        _ => {}
    }
    plan.dismiss = dismiss;
    plan
}

/// For a question event: a line saying whether `plan` (what `decide` returned for it) raises a notification, and
/// if it does not, why. `None` for any other event. The app writes it to stderr, so a notification that never
/// arrived can be traced: the reason is one of "window active", "switch off", "already pending", "not pending".
pub fn question_outcome(known: &Known, event: &Event, switches: &Notifications, active: bool, plan: &Plan) -> Option<String> {
    let (Event::QuestionAsked { question } | Event::QuestionAnswered { question }) = event else {
        return None;
    };
    let tag = format!("question:{}", question.id);
    let what = format!("question {} of {} ({:?})", question.id, question.agent_name, question.status);
    let outcome = if question.status != QuestionStatus::Pending {
        format!("not raised, not pending (retracts {tag})")
    } else if known.questions.iter().any(|q| q.id == question.id && q.status == QuestionStatus::Pending) {
        "not raised, already pending".to_string()
    } else if plan.post.iter().any(|n| n.tag == tag) {
        "raised".to_string()
    } else if active {
        "not raised, window active".to_string()
    } else if !switches.get(NotificationKey::Question) {
        "not raised, switch off".to_string()
    } else {
        "not raised, for no reason the decision knows".to_string()
    };
    Some(format!("{what}: {outcome}"))
}

fn account_body(account: &proto::AccountState) -> String {
    let mut parts = Vec::new();
    if let Some(reason) = account.pause_reason.as_deref().map(|r| r.trim().trim_end_matches('.')).filter(|r| !r.is_empty()) {
        parts.push(reason.to_string());
    }
    if account.queued > 0 {
        parts.push(format!("{} agent{} queued", account.queued, if account.queued == 1 { "" } else { "s" }));
    }
    clip(&parts.join(". "), OTHER_MAX)
}

fn has_pending(known: &Known) -> bool {
    known.approvals.iter().any(|a| a.status == ApprovalStatus::Pending) || known.questions.iter().any(|q| q.status == QuestionStatus::Pending)
}

/// True when an agent below `master` (a child, its children and so on) is still open.
fn has_open_descendant(agents: &[proto::AgentInfo], master: &proto::AgentInfo) -> bool {
    let mut parents = vec![master.id.as_str()];
    let mut next = 0;
    while next < parents.len() {
        let parent = parents[next];
        next += 1;
        for child in agents.iter().filter(|a| a.parent_id.as_deref() == Some(parent) && a.id != master.id) {
            if child.status.is_open() {
                return true;
            }
            if !parents.contains(&child.id.as_str()) {
                parents.push(child.id.as_str());
            }
        }
    }
    false
}

/// What a click on a notification opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// An approval or a question.
    Inbox,
    /// A run of Workflows, selected.
    Run(String),
    Settings,
    /// The Master in Agents.
    Master,
}

/// Reads a tag made by [`decide`].
pub fn target_of(tag: &str) -> Option<Target> {
    if tag == "master" {
        return Some(Target::Master);
    }
    let (kind, rest) = tag.split_once(':')?;
    match kind {
        "approval" | "question" if !rest.is_empty() => Some(Target::Inbox),
        "gate" => rest.split(':').next().filter(|id| !id.is_empty()).map(|id| Target::Run(id.to_string())),
        "run" if !rest.is_empty() => Some(Target::Run(rest.to_string())),
        "account" if !rest.is_empty() => Some(Target::Settings),
        _ => None,
    }
}

/// Length of the project key in a tag.
const KEY_LEN: usize = 10;

/// A short, stable key of a project's canonical path (FNV-1a, 40 bits, hex). It names the window
/// in the tags of its notifications, so a click reaches the right window.
pub fn project_key(path: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in path.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{:0KEY_LEN$x}", hash & 0xff_ffff_ffff)
}

/// The tag the system sees: the project key in front of a tag made by [`decide`].
pub fn prefixed_tag(key: &str, tag: &str) -> String {
    format!("{key}:{tag}")
}

/// Splits a tag made by [`prefixed_tag`] into the project key and the tag of [`decide`].
pub fn split_tag(tag: &str) -> Option<(&str, &str)> {
    let (key, rest) = tag.split_once(':')?;
    let is_key = key.len() == KEY_LEN && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    (is_key && !rest.is_empty()).then_some((key, rest))
}

/// The title as shown: with several project windows open it starts with the project's name.
pub fn titled(project: &str, title: &str, several_windows: bool) -> String {
    if several_windows { clip(&format!("{project}: {title}"), OTHER_MAX) } else { title.to_string() }
}

/// One call to the platform.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Op {
    Show(SystemNotification),
    Dismiss(String),
}

/// Posts and retracts the notifications of one window and remembers which are showing. Does nothing
/// outside an app bundle. The bookkeeping ([`Notifier::plan_ops`], [`Notifier::activity_ops`]) is separate from the
/// platform calls, so it is tested without posting.
pub struct Notifier {
    /// True while the window is in front.
    pub active: bool,
    enabled: bool,
    /// Key and name of the window's project.
    key: String,
    project: String,
    /// The tags as the system sees them.
    posted: BTreeSet<String>,
}

impl Notifier {
    pub fn new(active: bool, key: String, project: String) -> Self {
        Self { active, enabled: in_bundle(), key, project, posted: BTreeSet::new() }
    }

    /// Posts and retracts what `plan` says.
    pub fn apply(&mut self, plan: Plan, cx: &App) {
        if !self.enabled {
            if !plan.post.is_empty() {
                eprintln!("metal: notification: not posted, the app does not run from a bundle: {}", plan.post.iter().map(|n| n.tag.as_str()).collect::<Vec<_>>().join(", "));
            }
            return;
        }
        let several = cx.try_global::<crate::windows::OpenProjects>().is_some_and(|open| open.project_count() > 1);
        for op in self.plan_ops(plan, several) {
            match op {
                Op::Dismiss(tag) => cx.dismiss_system_notification(&tag).detach(),
                Op::Show(notification) => cx.show_system_notification(notification),
            }
        }
    }

    /// The platform calls for `plan`, and the tags remembered as showing. A tag is dismissed only if it was posted.
    fn plan_ops(&mut self, plan: Plan, several_windows: bool) -> Vec<Op> {
        let mut ops = Vec::new();
        for tag in plan.dismiss {
            let tag = prefixed_tag(&self.key, &tag);
            if self.posted.remove(&tag) {
                ops.push(Op::Dismiss(tag));
            }
        }
        for note in plan.post {
            let tag = prefixed_tag(&self.key, &note.tag);
            self.posted.insert(tag.clone());
            ops.push(Op::Show(SystemNotification {
                tag: tag.into(),
                title: titled(&self.project, &note.title, several_windows).into(),
                body: note.body.into(),
                actions: Vec::new(),
            }));
        }
        ops
    }

    /// The window came to the front or went behind. In front, everything showing is retracted.
    pub fn window_activity(&mut self, active: bool, cx: &App) {
        for tag in self.activity_ops(active) {
            if self.enabled {
                cx.dismiss_system_notification(&tag).detach();
            }
        }
    }

    /// The tags to retract when the window becomes `active` (all that showed); none when it goes behind.
    fn activity_ops(&mut self, active: bool) -> Vec<String> {
        self.active = active;
        if active { std::mem::take(&mut self.posted).into_iter().collect() } else { Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::{BTreeSet, Known, Note, Notifier, Op, Plan, Target, clip, decide, path_in_bundle, question_outcome, prefixed_tag, project_key, split_tag, target_of, titled};
    use metal_protocol::{self as proto, CleanupSettings, CleanupTrigger, 
        AccountState, AgentInfo, AgentStatus, Approval, ApprovalStatus, Event, Notifications, Question, QuestionStatus, RunStatus, StartedBy, StepKind,
        StepRun, StepStatus, WorkflowRun,
    };

    fn on() -> Notifications {
        Notifications::default()
    }

    fn off() -> Notifications {
        Notifications { question: false, approval: false, gate: false, limit: false, run: false }
    }

    fn approval(id: &str, status: ApprovalStatus) -> Approval {
        Approval {
            id: id.into(),
            agent_id: "a1".into(),
            agent_name: "Reader".into(),
            tool: "Bash".into(),
            summary: "git push origin main".into(),
            reason: "".into(),
            time: "12:00".into(),
            status,
        }
    }

    fn question(id: &str, status: QuestionStatus) -> Question {
        Question { id: id.into(), agent_id: "a1".into(), agent_name: "Reader".into(), text: "Which branch?".into(), time: "12:00".into(), status, answer: None }
    }

    fn account(name: &str, paused: bool) -> AccountState {
        AccountState {
            name: name.into(),
            config_dir: "/x".into(),
            plan: None,
            ok: true,
            checked: true,
            problem: None,
            usage: vec![],
            paused,
            pause_reason: paused.then(|| "usage 90%.".to_string()),
            resumes_at: None,
            active: 0,
            queued: 0,
        }
    }

    fn agent(id: &str, parent: Option<&str>, status: AgentStatus) -> AgentInfo {
        AgentInfo {
            seq: None,
            id: id.into(),
            parent_id: parent.map(String::from),
            role: "master".into(),
            name: "Master".into(),
            status,
            account: "work".into(),
            model: "m".into(),
            effort: None,
            cwd: "/".into(),
            depth: 0,
            task: "".into(),
            now: "Waiting for your next message".into(),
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

    fn step(id: &str, kind: StepKind, status: StepStatus) -> StepRun {
        StepRun {
            id: id.into(),
            title: format!("Step {id}"),
            kind,
            role: None,
            prompt: "".into(),
            needs: vec![],
            in_worktree_of: None,
            for_each: None,
            items: None,
            workflow: None,
            child_run_ids: vec![],
            status,
            agent_ids: vec![],
            started_at: None,
            ended_at: None,
            result: None,
            note: None,
            paused: false,
        }
    }

    fn run(id: &str, status: RunStatus, steps: Vec<StepRun>) -> WorkflowRun {
        WorkflowRun {
            id: id.into(),
            number: 3,
            name: "review".into(),
            status,
            input: "".into(),
            started_by: StartedBy { agent_id: None, name: "You".into() },
            parent_agent_id: None,
            parent_run_id: None,
            parent_step_id: None,
            parent_item: None,
            started_at: "2026-12-07T10:00:00.000+01:00".into(),
            ended_at: None,
            note: None,
            steps,
            changes: vec![],
            paused: false,
        }
    }

    const NONE: Known<'static> = Known { agents: &[], approvals: &[], questions: &[], accounts: &[], runs: &[] };

    fn posted(plan: &Plan) -> Vec<&str> {
        plan.post.iter().map(|n| n.tag.as_str()).collect()
    }

    #[test]
    fn approval_row() {
        let event = Event::ApprovalRequested { approval: approval("p1", ApprovalStatus::Pending) };
        let plan = decide(&NONE, &event, &on(), false, &CleanupSettings::default());
        assert_eq!(
            plan.post,
            vec![Note { tag: "approval:p1".into(), title: "Reader needs your approval".into(), body: "Bash: git push origin main".into() }]
        );
        assert!(decide(&NONE, &event, &on(), true, &CleanupSettings::default()).post.is_empty(), "window in front");
        assert!(decide(&NONE, &event, &off(), false, &CleanupSettings::default()).post.is_empty(), "switched off");
        let known = [approval("p1", ApprovalStatus::Pending)];
        assert!(decide(&Known { approvals: &known, ..NONE }, &event, &on(), false, &CleanupSettings::default()).post.is_empty(), "already known");
    }

    #[test]
    fn approval_body_is_one_line_of_at_most_120_characters() {
        let mut a = approval("p1", ApprovalStatus::Pending);
        a.summary = format!("line one\nline two {}", "x".repeat(300));
        let plan = decide(&NONE, &Event::ApprovalRequested { approval: a }, &on(), false, &CleanupSettings::default());
        let body = &plan.post[0].body;
        assert!(!body.contains('\n'));
        assert_eq!(body.chars().count(), 120);
        assert!(body.starts_with("Bash: line one line two x") && body.ends_with('\u{2026}'));
    }

    #[test]
    fn question_row() {
        let event = Event::QuestionAsked { question: question("q1", QuestionStatus::Pending) };
        let plan = decide(&NONE, &event, &on(), false, &CleanupSettings::default());
        assert_eq!(plan.post, vec![Note { tag: "question:q1".into(), title: "Reader asks you".into(), body: "Which branch?".into() }]);
        assert!(decide(&NONE, &event, &on(), true, &CleanupSettings::default()).post.is_empty());
        assert!(decide(&NONE, &event, &off(), false, &CleanupSettings::default()).post.is_empty());
        let known = [question("q1", QuestionStatus::Pending)];
        assert!(decide(&Known { questions: &known, ..NONE }, &event, &on(), false, &CleanupSettings::default()).post.is_empty());
        // A switch of another kind does not silence it.
        let only_approval = Notifications { question: false, ..on() };
        assert!(decide(&NONE, &event, &only_approval, false, &CleanupSettings::default()).post.is_empty());
        let mut long = question("q2", QuestionStatus::Pending);
        long.text = "w ".repeat(200);
        let plan = decide(&NONE, &Event::QuestionAsked { question: long }, &on(), false, &CleanupSettings::default());
        assert_eq!(plan.post[0].body.chars().count(), 160);
    }

    fn notifier() -> Notifier {
        Notifier { active: false, enabled: true, key: "k1".into(), project: "harbor".into(), posted: BTreeSet::new() }
    }

    fn shown(ops: &[Op]) -> Vec<&str> {
        ops.iter().filter_map(|op| if let Op::Show(n) = op { Some(n.tag.as_ref()) } else { None }).collect()
    }

    /// What the app does on a question event: decide on what was known, then apply the plan.
    fn ask(notifier: &mut Notifier, known: &[Question], id: &str) -> Vec<Op> {
        let event = Event::QuestionAsked { question: question(id, QuestionStatus::Pending) };
        let plan = decide(&Known { questions: known, ..NONE }, &event, &on(), notifier.active, &CleanupSettings::default());
        notifier.plan_ops(plan, false)
    }

    #[test]
    fn two_questions_in_a_row_are_two_posts_with_two_tags() {
        let mut n = notifier();
        let first = ask(&mut n, &[], "q1");
        let second = ask(&mut n, &[question("q1", QuestionStatus::Pending)], "q2");
        assert_eq!(shown(&first), vec!["k1:question:q1"]);
        assert_eq!(shown(&second), vec!["k1:question:q2"]);
        assert_eq!(n.posted.len(), 2);
    }

    #[test]
    fn activating_the_window_retracts_every_tag_and_a_later_question_posts_again() {
        let mut n = notifier();
        ask(&mut n, &[], "q1");
        ask(&mut n, &[question("q1", QuestionStatus::Pending)], "q2");
        let mut tags = n.activity_ops(true);
        tags.sort();
        assert_eq!(tags, vec!["k1:question:q1".to_string(), "k1:question:q2".to_string()]);
        assert!(n.active && n.posted.is_empty());
        // In front a question raises nothing, and nothing is left to retract.
        assert!(ask(&mut n, &[], "q3").is_empty());
        assert!(n.activity_ops(true).is_empty());
        // Behind again: the next question is posted.
        assert!(n.activity_ops(false).is_empty());
        assert!(!n.active);
        assert_eq!(shown(&ask(&mut n, &[], "q4")), vec!["k1:question:q4"]);
    }

    #[test]
    fn answering_retracts_only_what_was_posted() {
        let mut n = notifier();
        ask(&mut n, &[], "q1");
        let answered = |id: &str| Plan { post: Vec::new(), dismiss: vec![format!("question:{id}")] };
        assert!(n.plan_ops(answered("q9"), false).is_empty());
        assert_eq!(n.plan_ops(answered("q1"), false), vec![Op::Dismiss("k1:question:q1".into())]);
        assert!(n.posted.is_empty());
    }

    #[test]
    fn a_question_event_says_why_it_raised_nothing() {
        let asked = Event::QuestionAsked { question: question("q1", QuestionStatus::Pending) };
        let outcome = |known: &Known, event: &Event, switches: &Notifications, active: bool| {
            let plan = decide(known, event, switches, active, &CleanupSettings::default());
            question_outcome(known, event, switches, active, &plan).unwrap()
        };
        assert!(outcome(&NONE, &asked, &on(), false).ends_with("raised"));
        assert!(outcome(&NONE, &asked, &on(), true).ends_with("window active"));
        assert!(outcome(&NONE, &asked, &off(), false).ends_with("switch off"));
        let known = [question("q1", QuestionStatus::Pending)];
        assert!(outcome(&Known { questions: &known, ..NONE }, &asked, &on(), false).ends_with("already pending"));
        let answered = Event::QuestionAnswered { question: question("q1", QuestionStatus::Answered) };
        assert!(outcome(&NONE, &answered, &on(), false).contains("not pending"));
        // Other events are not logged.
        let other = Event::AccountUpdated { account: account("work", true) };
        assert!(question_outcome(&NONE, &other, &on(), false, &Plan::default()).is_none());
    }

    #[test]
    fn gate_row() {
        let waiting = run("w1", RunStatus::Running, vec![step("s1", StepKind::Agent, StepStatus::Done), step("g1", StepKind::Gate, StepStatus::Gate)]);
        let event = Event::WorkflowUpdated { run: waiting.clone() };
        let before = [run("w1", RunStatus::Running, vec![step("s1", StepKind::Agent, StepStatus::Running), step("g1", StepKind::Gate, StepStatus::Pending)])];
        let plan = decide(&Known { runs: &before, ..NONE }, &event, &on(), false, &CleanupSettings::default());
        assert_eq!(plan.post, vec![Note { tag: "gate:w1:g1".into(), title: "review waits for you".into(), body: "Step g1".into() }]);
        // A run seen for the first time with a waiting gate counts as new.
        assert_eq!(posted(&decide(&NONE, &event, &on(), false, &CleanupSettings::default())), vec!["gate:w1:g1"]);
        assert!(decide(&Known { runs: &before, ..NONE }, &event, &on(), true, &CleanupSettings::default()).post.is_empty());
        assert!(decide(&Known { runs: &before, ..NONE }, &event, &off(), false, &CleanupSettings::default()).post.is_empty());
        let known = [waiting];
        assert!(decide(&Known { runs: &known, ..NONE }, &event, &on(), false, &CleanupSettings::default()).post.is_empty(), "already waiting");
    }

    #[test]
    fn limit_row() {
        let mut paused = account("work", true);
        paused.queued = 2;
        let event = Event::AccountUpdated { account: paused.clone() };
        let before = [account("work", false)];
        let plan = decide(&Known { accounts: &before, ..NONE }, &event, &on(), false, &CleanupSettings::default());
        assert_eq!(plan.post, vec![Note { tag: "account:work".into(), title: "Account work is paused".into(), body: "usage 90%. 2 agents queued".into() }]);
        assert!(decide(&Known { accounts: &before, ..NONE }, &event, &on(), true, &CleanupSettings::default()).post.is_empty());
        assert!(decide(&Known { accounts: &before, ..NONE }, &event, &off(), false, &CleanupSettings::default()).post.is_empty());
        let known = [paused.clone()];
        assert!(decide(&Known { accounts: &known, ..NONE }, &event, &on(), false, &CleanupSettings::default()).post.is_empty(), "already paused");
        paused.queued = 1;
        assert_eq!(decide(&Known { accounts: &before, ..NONE }, &Event::AccountUpdated { account: paused.clone() }, &on(), false, &CleanupSettings::default()).post[0].body, "usage 90%. 1 agent queued");
        paused.queued = 0;
        assert_eq!(decide(&Known { accounts: &before, ..NONE }, &Event::AccountUpdated { account: paused }, &on(), false, &CleanupSettings::default()).post[0].body, "usage 90%");
    }

    #[test]
    fn run_row() {
        let running = [run("w1", RunStatus::Running, vec![])];
        let mut done = run("w1", RunStatus::Done, vec![]);
        done.note = Some("All steps passed".into());
        let event = Event::WorkflowUpdated { run: done.clone() };
        let plan = decide(&Known { runs: &running, ..NONE }, &event, &on(), false, &CleanupSettings::default());
        assert_eq!(plan.post, vec![Note { tag: "run:w1".into(), title: "review finished".into(), body: "Run 3: All steps passed".into() }]);
        let failed = decide(&Known { runs: &running, ..NONE }, &Event::WorkflowUpdated { run: run("w1", RunStatus::Failed, vec![]) }, &on(), false, &CleanupSettings::default());
        assert_eq!((failed.post[0].title.as_str(), failed.post[0].body.as_str()), ("review failed", "Run 3"));
        assert!(decide(&Known { runs: &running, ..NONE }, &event, &on(), true, &CleanupSettings::default()).post.is_empty());
        assert!(decide(&Known { runs: &running, ..NONE }, &event, &off(), false, &CleanupSettings::default()).post.is_empty());
        let known = [done];
        assert!(decide(&Known { runs: &known, ..NONE }, &event, &on(), false, &CleanupSettings::default()).post.is_empty(), "already finished");
        assert!(decide(&NONE, &event, &on(), false, &CleanupSettings::default()).post.is_empty(), "never seen running");
    }

    #[test]
    fn stopped_interrupted_and_child_runs_raise_nothing() {
        let running = [run("w1", RunStatus::Running, vec![])];
        for status in [RunStatus::Stopped, RunStatus::Interrupted] {
            let plan = decide(&Known { runs: &running, ..NONE }, &Event::WorkflowUpdated { run: run("w1", status, vec![]) }, &on(), false, &CleanupSettings::default());
            assert!(plan.post.is_empty(), "{status:?}");
        }
        let mut child = run("w2", RunStatus::Done, vec![]);
        child.parent_run_id = Some("w1".into());
        let running_child = [run("w2", RunStatus::Running, vec![])];
        assert!(decide(&Known { runs: &running_child, ..NONE }, &Event::WorkflowUpdated { run: child }, &on(), false, &CleanupSettings::default()).post.is_empty());
    }

    #[test]
    fn master_row() {
        let running = [agent("m1", None, AgentStatus::Running)];
        let event = Event::AgentUpdated { agent: agent("m1", None, AgentStatus::Idle) };
        let plan = decide(&Known { agents: &running, ..NONE }, &event, &on(), false, &CleanupSettings::default());
        assert_eq!(plan.post, vec![Note { tag: "master".into(), title: "Master is waiting for you".into(), body: "Waiting for your next message".into() }]);
        assert!(decide(&Known { agents: &running, ..NONE }, &event, &on(), true, &CleanupSettings::default()).post.is_empty());
        assert!(decide(&Known { agents: &running, ..NONE }, &event, &off(), false, &CleanupSettings::default()).post.is_empty());
        let idle = [agent("m1", None, AgentStatus::Idle)];
        assert!(decide(&Known { agents: &idle, ..NONE }, &event, &on(), false, &CleanupSettings::default()).post.is_empty(), "already idle");
        // Master was not running before: nothing.
        let queued = [agent("m1", None, AgentStatus::Starting)];
        assert!(decide(&Known { agents: &queued, ..NONE }, &event, &on(), false, &CleanupSettings::default()).post.is_empty());
        // The run switch gates it.
        let no_run = Notifications { run: false, ..on() };
        assert!(decide(&Known { agents: &running, ..NONE }, &event, &no_run, false, &CleanupSettings::default()).post.is_empty());
    }

    #[test]
    fn master_waits_for_open_children_and_pending_requests() {
        let event = Event::AgentUpdated { agent: agent("m1", None, AgentStatus::Idle) };
        let mut agents = vec![agent("m1", None, AgentStatus::Running), agent("c1", Some("m1"), AgentStatus::Done), agent("c2", Some("c1"), AgentStatus::Running)];
        assert!(decide(&Known { agents: &agents, ..NONE }, &event, &on(), false, &CleanupSettings::default()).post.is_empty(), "a grandchild is still open");
        agents[2].status = AgentStatus::Done;
        assert_eq!(posted(&decide(&Known { agents: &agents, ..NONE }, &event, &on(), false, &CleanupSettings::default())), vec!["master"]);
        // An open agent of an earlier Master does not count.
        agents.push(agent("old", None, AgentStatus::Interrupted));
        agents.push(agent("oldchild", Some("old"), AgentStatus::Interrupted));
        assert_eq!(posted(&decide(&Known { agents: &agents, ..NONE }, &event, &on(), false, &CleanupSettings::default())), vec!["master"]);
        let approvals = [approval("p1", ApprovalStatus::Pending)];
        assert!(decide(&Known { agents: &agents, approvals: &approvals, ..NONE }, &event, &on(), false, &CleanupSettings::default()).post.is_empty());
        let questions = [question("q1", QuestionStatus::Pending)];
        assert!(decide(&Known { agents: &agents, questions: &questions, ..NONE }, &event, &on(), false, &CleanupSettings::default()).post.is_empty());
        let answered = [approval("p1", ApprovalStatus::Allowed)];
        assert_eq!(posted(&decide(&Known { agents: &agents, approvals: &answered, ..NONE }, &event, &on(), false, &CleanupSettings::default())), vec!["master"]);
        // A child agent going idle is not Master.
        let child = Event::AgentUpdated { agent: agent("c1", Some("m1"), AgentStatus::Idle) };
        assert!(decide(&Known { agents: &agents, ..NONE }, &child, &on(), false, &CleanupSettings::default()).post.is_empty());
    }

    #[test]
    fn answered_things_are_retracted_whatever_the_switches() {
        for resolved in [ApprovalStatus::Allowed, ApprovalStatus::Denied, ApprovalStatus::Cancelled] {
            let plan = decide(&NONE, &Event::ApprovalResolved { approval: approval("p1", resolved) }, &off(), true, &CleanupSettings::default());
            assert_eq!(plan.dismiss, vec!["approval:p1"]);
            assert!(plan.post.is_empty());
        }
        for status in [QuestionStatus::Answered, QuestionStatus::Expired] {
            assert_eq!(decide(&NONE, &Event::QuestionAnswered { question: question("q1", status) }, &on(), false, &CleanupSettings::default()).dismiss, vec!["question:q1"]);
        }
        // A pending one retracts nothing.
        assert!(decide(&NONE, &Event::ApprovalRequested { approval: approval("p1", ApprovalStatus::Pending) }, &on(), false, &CleanupSettings::default()).dismiss.is_empty());
        assert!(decide(&NONE, &Event::QuestionAsked { question: question("q1", QuestionStatus::Pending) }, &on(), false, &CleanupSettings::default()).dismiss.is_empty());
        // An account that resumes.
        assert_eq!(decide(&NONE, &Event::AccountUpdated { account: account("work", false) }, &on(), false, &CleanupSettings::default()).dismiss, vec!["account:work"]);
        assert!(decide(&NONE, &Event::AccountUpdated { account: account("work", true) }, &on(), false, &CleanupSettings::default()).dismiss.is_empty());
    }

    #[test]
    fn answered_gates_are_retracted() {
        let answered = run("w1", RunStatus::Running, vec![step("g1", StepKind::Gate, StepStatus::Done), step("g2", StepKind::Gate, StepStatus::Gate)]);
        let plan = decide(&NONE, &Event::WorkflowUpdated { run: answered }, &off(), true, &CleanupSettings::default());
        assert_eq!(plan.dismiss, vec!["gate:w1:g1"]);
        // A run that ends takes its gates with it.
        let stopped = run("w1", RunStatus::Stopped, vec![step("g1", StepKind::Gate, StepStatus::Stopped)]);
        assert_eq!(decide(&NONE, &Event::WorkflowUpdated { run: stopped }, &on(), false, &CleanupSettings::default()).dismiss, vec!["gate:w1:g1"]);
    }

    #[test]
    fn tags_name_their_target() {
        assert_eq!(target_of("approval:p1"), Some(Target::Inbox));
        assert_eq!(target_of("question:q1"), Some(Target::Inbox));
        assert_eq!(target_of("gate:w1:g1"), Some(Target::Run("w1".into())));
        assert_eq!(target_of("run:w2"), Some(Target::Run("w2".into())));
        assert_eq!(target_of("account:work"), Some(Target::Settings));
        assert_eq!(target_of("master"), Some(Target::Master));
        for bad in ["", "gate", "gate:", "run:", "approval:", "other:1", "masters"] {
            assert_eq!(target_of(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn project_keys_are_short_stable_and_differ_by_path() {
        let a = project_key("/Users/me/a");
        assert_eq!(a.len(), 10);
        assert!(a.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(a, project_key("/Users/me/a"));
        assert_ne!(a, project_key("/Users/me/b"));
        // The FNV-1a offset basis, cut to 40 bits.
        assert_eq!(project_key(""), "e484222325");
    }

    #[test]
    fn prefixed_tags_parse_back_into_key_and_tag() {
        let key = project_key("/Users/me/a");
        for tag in ["approval:p1", "question:q1", "gate:w1:g1", "run:w2", "account:work", "master"] {
            let prefixed = prefixed_tag(&key, tag);
            assert_eq!(split_tag(&prefixed), Some((key.as_str(), tag)), "{tag}");
            assert!(target_of(split_tag(&prefixed).unwrap().1).is_some(), "{tag}");
        }
        // A tag without a key is not taken for one, whatever its kind.
        for bare in ["approval:p1", "master", "gate:w1:g1", "", "run:", ":x", "0cbf29ce4:x", "0cbf29ce48zz:x", "ZZZZZZZZZZ:x"] {
            assert_eq!(split_tag(bare), None, "{bare:?}");
        }
        assert_eq!(split_tag(&format!("{key}:")), None);
    }

    #[test]
    fn titles_name_the_project_only_with_several_windows() {
        assert_eq!(titled("api", "Explorer asks you", false), "Explorer asks you");
        assert_eq!(titled("api", "Explorer asks you", true), "api: Explorer asks you");
        assert_eq!(titled("api", &"x".repeat(400), true).chars().count(), 160);
    }

    #[test]
    fn clipping_keeps_one_line_and_the_limit() {
        assert_eq!(clip("short", 10), "short");
        assert_eq!(clip("a \n b\t c", 10), "a b c");
        assert_eq!(clip("abcdefghij", 10), "abcdefghij");
        assert_eq!(clip("abcdefghijk", 10), "abcdefghi\u{2026}");
        assert_eq!(clip("abcd efghijk", 5), "abcd\u{2026}");
        assert_eq!(clip(&"\u{e9}".repeat(30), 20).chars().count(), 20);
        assert_eq!(clip("", 5), "");
    }

    #[test]
    fn bundle_paths() {
        assert!(path_in_bundle("/Users/me/metal/target/Metal.app/Contents/MacOS/Metal"));
        assert!(!path_in_bundle("/Users/me/metal/target/debug/metal-app"));
        assert!(!path_in_bundle("/Users/me/Metal.app/Contents/Resources/x"));
    }

    fn cleanup_finished(trigger: CleanupTrigger, trashed: u64, changed: u64, saved: u64) -> Event {
        Event::CleanupFinished { id: "c1".into(), trigger, mode: proto::CleanupMode::Clean, run_id: None, trashed, changed, saved_chars: saved }
    }

    #[test]
    fn automatic_cleanup_notifies_only_with_changes_switch_on_and_window_behind() {
        let all = CleanupSettings::default();
        let event = cleanup_finished(CleanupTrigger::Auto, 3, 1, 4200);
        let plan = decide(&NONE, &event, &off(), false, &all);
        assert_eq!(posted(&plan), vec!["cleanup"]);
        assert_eq!(plan.post[0].title, "Cleanup finished");
        assert!(plan.post[0].body.starts_with("3 moved to trash, 1 shortened"), "{}", plan.post[0].body);
        assert!(decide(&NONE, &cleanup_finished(CleanupTrigger::Manual, 3, 1, 4200), &on(), false, &all).post.is_empty(), "manual");
        assert!(decide(&NONE, &event, &on(), false, &CleanupSettings { notify: false, ..all }).post.is_empty(), "switch off");
        assert!(decide(&NONE, &cleanup_finished(CleanupTrigger::Auto, 0, 0, 0), &on(), false, &all).post.is_empty(), "nothing changed");
        assert!(decide(&NONE, &event, &on(), true, &all).post.is_empty(), "window in front");
    }
}
