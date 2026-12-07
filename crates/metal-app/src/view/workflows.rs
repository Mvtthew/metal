//! The Workflows screen: the library of workflow files, the runs, and what the user can do about a
//! run (start, stop, approve or reject a gate) and on a workflow an agent wrote (approve or reject
//! it). The files themselves are edited outside the app.
//! The pure parts come first and are unit tested.

use std::collections::HashMap;

use super::*;
use gpui_kit::component::input::{Textarea, TextareaState};
use proto::{
    AgentInfo, DefStep, EditStep, RoleSummary, WorkflowEdit, WorkflowEdited, RunChange, RunStatus, StepDef, StepKind, StepRun, StepStatus, WorkflowDef, WorkflowItem, WorkflowItemStatus, WorkflowRun,
    WorkflowReview, WorkflowSource, WorkflowStarted,
};

// The editor of library files: draft, pure operations on it and its rendering.
#[path = "workflow_editor.rs"]
mod workflow_editor;

// ---- pure logic ---------------------------------------------------------------

/// Epoch seconds of a time string; 0 when it cannot be read.
fn epoch(time: &str) -> i64 {
    resume_time::parse_iso(time).map_or(0, |t| t.epoch)
}

/// Every gate that waits for the user, with its run: the gates of running runs, oldest first.
pub fn waiting_gates(runs: &[WorkflowRun]) -> Vec<(&WorkflowRun, &StepRun)> {
    let mut gates: Vec<(&WorkflowRun, &StepRun)> = runs
        .iter()
        .filter(|r| r.status == RunStatus::Running)
        .flat_map(|r| r.steps.iter().filter(|s| s.kind == StepKind::Gate && s.status == StepStatus::Gate).map(move |s| (r, s)))
        .collect();
    gates.sort_by_key(|(_, s)| s.started_at.as_deref().map_or(0, epoch));
    gates
}

/// How many gates wait for the user.
pub fn gates_waiting(runs: &[WorkflowRun]) -> usize {
    waiting_gates(runs).len()
}

/// Replaces the run with the same id, or inserts it so the list stays newest first (by start time;
/// a run that starts at the same time as another goes first).
pub fn upsert_run(runs: &mut Vec<WorkflowRun>, run: WorkflowRun) {
    if let Some(existing) = runs.iter_mut().find(|r| r.id == run.id) {
        *existing = run;
        return;
    }
    let started = epoch(&run.started_at);
    let at = runs.iter().position(|r| epoch(&r.started_at) <= started).unwrap_or(runs.len());
    runs.insert(at, run);
}

/// A run that is listed under "Running": it runs, or it was interrupted and waits for the user.
fn is_live(run: &WorkflowRun) -> bool {
    matches!(run.status, RunStatus::Running | RunStatus::Interrupted)
}

/// What the list on the left shows, in three groups. A child run is no row of its own in `running`
/// or `recent`; it is listed under its parent (see [`Groups::descendants`]).
#[derive(Debug)]
pub struct Groups<'a> {
    pub running: Vec<&'a WorkflowRun>,
    pub recent: Vec<&'a WorkflowRun>,
    pub library: Vec<&'a WorkflowDef>,
    /// The direct child runs by parent run id: by step of the parent, then item, then list order.
    children: HashMap<&'a str, Vec<&'a WorkflowRun>>,
}

/// How deep the list nests child runs at most (the sidecar stops at 3; this only guards the loop).
const MAX_NESTING: usize = 8;

impl<'a> Groups<'a> {
    pub fn is_empty(&self) -> bool {
        self.running.is_empty() && self.recent.is_empty() && self.library.is_empty()
    }

    /// The child runs of a run, their children and so on, each with its depth (1 for a direct
    /// child), parents before children.
    pub fn descendants(&self, run_id: &str) -> Vec<(usize, &'a WorkflowRun)> {
        fn walk<'a>(groups: &Groups<'a>, id: &str, depth: usize, out: &mut Vec<(usize, &'a WorkflowRun)>) {
            if depth > MAX_NESTING {
                return;
            }
            for child in groups.children.get(id).into_iter().flatten() {
                out.push((depth, child));
                walk(groups, &child.id, depth + 1, out);
            }
        }
        let mut out = Vec::new();
        walk(self, run_id, 1, &mut out);
        out
    }

    /// Every run the list shows, in the order of the list.
    fn run_entries(&self) -> Vec<&'a WorkflowRun> {
        self.running.iter().chain(&self.recent).flat_map(|r| std::iter::once(*r).chain(self.descendants(&r.id).into_iter().map(|(_, c)| c))).collect()
    }
}

/// Whether an agent wrote the file and the user has not accepted it yet.
pub fn in_review(def: &WorkflowDef) -> bool {
    def.review.is_some()
}

/// How many workflows wait for the user's review.
pub fn reviews_waiting(workflows: &[WorkflowDef]) -> usize {
    workflows.iter().filter(|w| in_review(w)).count()
}

/// What the Workflows badge in the sidebar counts: waiting gates and workflows in review.
pub fn badge_count(workflows: &[WorkflowDef], runs: &[WorkflowRun]) -> usize {
    gates_waiting(runs) + reviews_waiting(workflows)
}

/// The notice above the steps of a workflow in review.
pub fn review_notice(review: &WorkflowReview) -> String {
    let clock = resume_time::clock(&review.time);
    if review.is_new {
        format!("Written by {} at {clock}. Not run yet.", review.by)
    } else {
        format!("Changed by {} at {clock}.", review.by)
    }
}

/// The caption under Reject: what rejecting does to the file.
pub fn reject_caption(review: &WorkflowReview) -> &'static str {
    if review.is_new { "Deletes the file" } else { "Puts back the version before the change" }
}

/// Runs keep the order they are in (newest first); the library keeps its order, except that
/// workflows in review come first.
/// A child run is listed under its parent run; one whose parent is not in the list counts as a
/// run of its own, so it is not lost.
pub fn groups<'a>(workflows: &'a [WorkflowDef], runs: &'a [WorkflowRun]) -> Groups<'a> {
    let is_child = |r: &WorkflowRun| r.parent_run_id.as_deref().is_some_and(|p| runs.iter().any(|o| o.id == p));
    let mut children: HashMap<&str, Vec<&WorkflowRun>> = HashMap::new();
    for run in runs.iter().filter(|r| is_child(r)) {
        children.entry(run.parent_run_id.as_deref().unwrap_or_default()).or_default().push(run);
    }
    for (parent, list) in &mut children {
        let steps = runs.iter().find(|r| r.id == *parent).map(|r| &r.steps);
        let step_ix = |run: &WorkflowRun| steps.and_then(|s| s.iter().position(|s| Some(&s.id) == run.parent_step_id.as_ref())).unwrap_or(usize::MAX);
        list.sort_by_key(|r| (step_ix(r), r.parent_item.unwrap_or(0)));
    }
    Groups {
        running: runs.iter().filter(|r| !is_child(r) && is_live(r)).collect(),
        recent: runs.iter().filter(|r| !is_child(r) && !is_live(r)).collect(),
        library: workflows.iter().filter(|w| in_review(w)).chain(workflows.iter().filter(|w| !in_review(w))).collect(),
        children,
    }
}

/// An entry of the list: a run by id or a library workflow by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Run(String),
    Library(String),
}

/// The entry shown on the right: the chosen one while it is in the list, else the first entry of
/// the list (running runs, recent runs, then the library); a child run counts after its parent.
pub fn selected_pick(groups: &Groups, chosen: Option<&Pick>) -> Option<Pick> {
    let all = || {
        groups
            .run_entries()
            .into_iter()
            .map(|r| Pick::Run(r.id.clone()))
            .chain(groups.library.iter().map(|w| Pick::Library(w.name.clone())))
    };
    chosen.filter(|c| all().any(|p| p == **c)).cloned().or_else(|| all().next())
}

/// Steps that are finished.
pub fn done_steps(run: &WorkflowRun) -> usize {
    run.steps.iter().filter(|s| s.status == StepStatus::Done).count()
}

/// "You" reads as "you" in the middle of a sentence; an agent's name stays as it is.
fn started_by_text(name: &str) -> String {
    if name == "You" { "you".into() } else { name.to_string() }
}

/// A row of "Running": the second line, and whether a gate waits for the user.
pub fn running_line(run: &WorkflowRun) -> (String, bool) {
    let mut line = format!("Run {} \u{b7} step {} of {} \u{b7} started by {}", run.number, done_steps(run), run.steps.len(), started_by_text(&run.started_by.name));
    if run.status == RunStatus::Interrupted {
        line.push_str(" \u{b7} interrupted");
    } else if run.paused {
        line.push_str(" \u{b7} paused");
    }
    // A gate of an interrupted run cannot be answered before the run is resumed.
    let waiting = run.status == RunStatus::Running && run.steps.iter().any(|s| s.status == StepStatus::Gate);
    (line, waiting)
}

/// The row of a child run under its parent: "fix-one · run 5 · running", for a child of a
/// `for_each` step "item 2 · fix-one · run 5 · running".
pub fn child_run_line(run: &WorkflowRun) -> String {
    let status = if run.paused && run.status == RunStatus::Running { "paused".to_string() } else { run_status_label(run.status).to_lowercase() };
    let line = format!("{} \u{b7} run {} \u{b7} {status}", run.name, run.number);
    match run.parent_item {
        Some(item) => format!("item {item} \u{b7} {line}"),
        None => line,
    }
}

/// The line under the header of a child run: "Part of fix-all · run 3 · step Fix one · item 2". `None`
/// for a run that has no parent in the list.
pub fn part_of_line(run: &WorkflowRun, runs: &[WorkflowRun]) -> Option<String> {
    let parent = runs.iter().find(|r| Some(&r.id) == run.parent_run_id.as_ref())?;
    let mut line = format!("Part of {} \u{b7} run {}", parent.name, parent.number);
    if let Some(id) = run.parent_step_id.as_deref() {
        line.push_str(&format!(" \u{b7} step {}", title_of(&parent.steps, id)));
    }
    if let Some(item) = run.parent_item {
        line.push_str(&format!(" \u{b7} item {item}"));
    }
    Some(line)
}

pub fn run_status_label(status: RunStatus) -> &'static str {
    match status {
        RunStatus::Running => "Running",
        RunStatus::Interrupted => "Interrupted",
        RunStatus::Done => "Done",
        RunStatus::Failed => "Failed",
        RunStatus::Stopped => "Stopped",
    }
}

/// The time of a time string: the clock when it is today, else day and month.
fn when(time: &str, now: i64) -> String {
    memory::time_label(time, now)
}

/// A row of "Recent": "Run 3 · Done · 14:09".
pub fn recent_line(run: &WorkflowRun, now: i64) -> String {
    let at = run.ended_at.as_deref().unwrap_or(&run.started_at);
    format!("Run {} \u{b7} {} \u{b7} {}", run.number, run_status_label(run.status), when(at, now))
}

/// A row of "Library".
pub fn library_line(def: &WorkflowDef) -> String {
    if def.error.is_some() {
        return "Invalid file".into();
    }
    let source = match def.source {
        WorkflowSource::Project => "This project",
        WorkflowSource::Global => "Global",
    };
    let n = def.steps.len();
    format!("{source} \u{b7} {n} {}", if n == 1 { "step" } else { "steps" })
}

/// "4 min", "1 h 5 min", "under 1 min".
pub fn duration_text(seconds: i64) -> String {
    let minutes = seconds.max(0) / 60;
    match minutes {
        0 => "under 1 min".into(),
        1..=59 => format!("{minutes} min"),
        _ if minutes % 60 == 0 => format!("{} h", minutes / 60),
        _ => format!("{} h {} min", minutes / 60, minutes % 60),
    }
}

/// The line under the title of a run: how long it runs, or when it ended.
pub fn run_time_line(run: &WorkflowRun, now: i64) -> String {
    match (run.status, run.ended_at.as_deref()) {
        (RunStatus::Interrupted, _) => format!("started {}", when(&run.started_at, now)),
        (RunStatus::Running, _) | (_, None) => format!("running for {}", duration_text(now - epoch(&run.started_at))),
        (_, Some(ended)) => format!("ended {}", when(ended, now)),
    }
}

/// What a step with status `running` really does, by the statuses of its agents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunningState {
    /// The step is paused, or every open agent of it is.
    Paused,
    /// Every open agent of the step is interrupted.
    Interrupted,
    NeedsYou,
    Held,
    Queued,
    Running,
}

pub fn running_state(step: &StepRun, agents: &[AgentInfo], asking: &[&str]) -> RunningState {
    let mine: Vec<&AgentInfo> = step.agent_ids.iter().filter_map(|id| agents.iter().find(|a| a.id == *id)).collect();
    let open: Vec<&&AgentInfo> = mine.iter().filter(|a| a.status.is_open()).collect();
    // A run pause pauses the agents without setting the step's own flag, so they count too.
    if step.paused || (!open.is_empty() && open.iter().all(|a| a.status == AgentStatus::Paused)) {
        RunningState::Paused
    } else if !open.is_empty() && open.iter().all(|a| a.status == AgentStatus::Interrupted) {
        RunningState::Interrupted
    } else if mine.iter().any(|a| a.status == AgentStatus::NeedsApproval || asking.contains(&a.id.as_str())) {
        RunningState::NeedsYou
    } else if mine.iter().any(|a| a.status == AgentStatus::Held) {
        RunningState::Held
    } else if mine.iter().any(|a| a.status == AgentStatus::Queued) {
        RunningState::Queued
    } else {
        RunningState::Running
    }
}

/// The step as its card shows it: a running workflow step whose open child runs are all paused
/// counts as paused itself (its agents work in the children, so none of its own say so). Other
/// steps are shown as they are.
pub fn shown_step<'a>(step: &'a StepRun, runs: &[WorkflowRun]) -> std::borrow::Cow<'a, StepRun> {
    if step.kind == StepKind::Workflow && step.status == StepStatus::Running && !step.paused {
        let open: Vec<&WorkflowRun> = child_runs(step, runs).into_iter().filter(|r| r.status == RunStatus::Running).collect();
        if !open.is_empty() && open.iter().all(|r| r.paused) {
            return std::borrow::Cow::Owned(StepRun { paused: true, ..step.clone() });
        }
    }
    std::borrow::Cow::Borrowed(step)
}

/// Whether the header of a run shows "Paused" in place of its status: only a run that still runs
/// can be paused.
pub fn shows_paused(run: &WorkflowRun) -> bool {
    run.paused && run.status == RunStatus::Running
}

/// The state line of a step card.
///
/// A running step follows its agents: one that needs the user (an approval or an open question)
/// says "Needs you", else one that is held says "Held", else one that is queued says "Queued".
/// A paused step, or one whose open agents are all paused, says "Paused"; so does a pending step
/// the user paused.
/// `asking` holds the ids of the agents with an open question.
pub fn step_state_line(step: &StepRun, agents: &[AgentInfo], asking: &[&str]) -> String {
    match step.status {
        StepStatus::Pending if step.paused => "Paused".into(),
        StepStatus::Pending => "Not started".into(),
        StepStatus::Running => match running_state(step, agents, asking) {
            RunningState::Paused => "Paused",
            RunningState::Interrupted => "Interrupted",
            RunningState::NeedsYou => "Needs you",
            RunningState::Held => "Held",
            RunningState::Queued => "Queued",
            RunningState::Running => "Running",
        }
        .into(),
        StepStatus::Gate => "Waiting for you".into(),
        StepStatus::Done => match (step.started_at.as_deref(), step.ended_at.as_deref()) {
            (Some(start), Some(end)) => format!("Done \u{b7} {}", duration_text(epoch(end) - epoch(start))),
            _ => "Done".into(),
        },
        StepStatus::Failed => "Failed".into(),
        StepStatus::Skipped => "Skipped".into(),
        StepStatus::Stopped => "Stopped".into(),
    }
}

/// A step that finished with an empty list of items: no agent ever worked on it.
pub fn done_without_items(step: &StepRun) -> bool {
    step.status == StepStatus::Done && step.items.as_ref().is_some_and(Vec::is_empty)
}

/// "Runs workflow fix-one", what a workflow step does where an agent step has its role.
fn runs_workflow_text(name: Option<&str>) -> String {
    format!("Runs workflow {}", name.unwrap_or("(none)"))
}

/// The third line of a step card: the agents on the step by name, "You" for a gate, "Runs workflow
/// <name>" for a workflow step. `None` for a
/// step that is done with no items, which has no agent to name.
pub fn step_who(step: &StepRun, agents: &[AgentInfo]) -> Option<String> {
    match step.kind {
        StepKind::Gate => return Some("You".into()),
        StepKind::Workflow => return Some(runs_workflow_text(step.workflow.as_deref())),
        StepKind::Agent => {}
    }
    let names: Vec<&str> = step.agent_ids.iter().filter_map(|id| agents.iter().find(|a| a.id == *id)).map(|a| a.name.as_str()).collect();
    if !names.is_empty() {
        Some(names.join(", "))
    } else if done_without_items(step) {
        None
    } else {
        Some("No agent yet".into())
    }
}

/// What the detail says under "Agents on this step" when no agent worked on the step.
pub fn no_agents_text(step: &StepRun) -> &'static str {
    if step.kind == StepKind::Gate {
        "None. A gate starts no agent."
    } else if step.kind == StepKind::Workflow {
        "None. The agents work in its child runs."
    } else if done_without_items(step) {
        "None"
    } else {
        "None yet"
    }
}

/// The result of a step to show: none when it is missing or only white space.
pub fn result_text(step: &StepRun) -> Option<&str> {
    step.result.as_deref().filter(|r| !r.trim().is_empty())
}

/// The step the detail card shows: the picked one while it is in the run; else the first step that
/// runs or waits for the user; else the first step.
pub fn picked_step<'a>(run: &'a WorkflowRun, chosen: Option<&str>) -> Option<&'a StepRun> {
    chosen
        .and_then(|id| run.steps.iter().find(|s| s.id == id))
        .or_else(|| run.steps.iter().find(|s| matches!(s.status, StepStatus::Running | StepStatus::Gate)))
        .or_else(|| run.steps.first())
}

/// The first field of the step detail: "Role" with "Explorer" or "None (gate)", or "Workflow" with
/// the name of the workflow the step runs.
pub fn kind_field(step: &StepRun) -> (&'static str, String) {
    match (step.kind, step.role.as_deref()) {
        (StepKind::Workflow, _) => ("Workflow", step.workflow.clone().unwrap_or_else(|| "(none)".into())),
        (StepKind::Gate, _) | (_, None) => ("Role", "None (gate)".into()),
        (StepKind::Agent, Some(role)) => ("Role", role.to_string()),
    }
}

/// The line of a library step under its title: its role, "Gate · you", or "Runs workflow <name>".
pub fn def_step_what(step: &StepDef) -> String {
    match (step.kind, step.role.as_deref()) {
        (StepKind::Workflow, _) => runs_workflow_text(step.workflow.as_deref()),
        (StepKind::Gate, _) | (_, None) => "Gate \u{b7} you".to_string(),
        (StepKind::Agent, Some(role)) => role.to_string(),
    }
}

fn title_of<'a>(steps: &'a [StepRun], id: &'a str) -> &'a str {
    steps.iter().find(|s| s.id == id).map_or(id, |s| s.title.as_str())
}

/// The titles of the steps this one waits for, or "Nothing".
pub fn needs_text(run: &WorkflowRun, step: &StepRun) -> String {
    if step.needs.is_empty() {
        return "Nothing".into();
    }
    step.needs.iter().map(|id| title_of(&run.steps, id)).collect::<Vec<_>>().join(", ")
}

/// "The worktree of Build", when the step works in another step's worktree.
pub fn runs_in_text(run: &WorkflowRun, step: &StepRun) -> Option<String> {
    step.in_worktree_of.as_deref().map(|id| format!("The worktree of {}", title_of(&run.steps, id)))
}

/// "For each item from Find files": what a `for_each` step repeats over.
fn for_each_text(source_title: &str) -> String {
    format!("For each item from {source_title}")
}

/// The line of a library step that runs once per item of another step.
pub fn def_for_each_text(def: &WorkflowDef, step: &StepDef) -> Option<String> {
    let id = step.for_each.as_deref()?;
    Some(for_each_text(def.steps.iter().find(|s| s.id == id).map_or(id, |s| s.title.as_str())))
}

/// How many items of the step are done; `None` before the step has items.
pub fn items_done(step: &StepRun) -> Option<(usize, usize)> {
    let items = step.items.as_ref()?;
    Some((items.iter().filter(|i| i.status == WorkflowItemStatus::Done).count(), items.len()))
}

/// The line of a run step card under its state: "2 of 3 items done" once the step has items, else
/// "For each item from Find files". `None` for a step that is not a `for_each` step.
pub fn step_items_line(run: &WorkflowRun, step: &StepRun) -> Option<String> {
    items_progress(step).or_else(|| step.for_each.as_deref().map(|id| for_each_text(title_of(&run.steps, id))))
}

/// "2 of 3 items done" or "No items"; `None` before the step has items.
fn items_progress(step: &StepRun) -> Option<String> {
    match items_done(step)? {
        (_, 0) => Some("No items".into()),
        (done, all) => Some(format!("{done} of {all} items done")),
    }
}

/// The line of a step card under its state. A workflow step shows its child's progress ("step 2 of
/// 4", or "1 of 2 items done" for a `for_each` step); other steps as [`step_items_line`].
pub fn step_progress_line(run: &WorkflowRun, step: &StepRun, runs: &[WorkflowRun]) -> Option<String> {
    if step.kind != StepKind::Workflow {
        return step_items_line(run, step);
    }
    if step.for_each.is_some() {
        return items_progress(step);
    }
    let child = step.child_run_ids.first().and_then(|id| runs.iter().find(|r| r.id == *id))?;
    Some(format!("step {} of {}", done_steps(child), child.steps.len()))
}

/// "For each item from Find files" on the card of a workflow step, which keeps it next to its
/// progress; the other steps show it through [`step_items_line`].
pub fn step_for_each_line(run: &WorkflowRun, step: &StepRun) -> Option<String> {
    let id = step.for_each.as_deref().filter(|_| step.kind == StepKind::Workflow)?;
    Some(for_each_text(title_of(&run.steps, id)))
}

/// The child runs of a workflow step that are in the list, in the step's order.
pub fn child_runs<'a>(step: &StepRun, runs: &'a [WorkflowRun]) -> Vec<&'a WorkflowRun> {
    step.child_run_ids.iter().filter_map(|id| runs.iter().find(|r| r.id == *id)).collect()
}

/// What an item shows where an agent step's item shows its agent: the agent's name, or for an item
/// a child run works on "Run 5".
pub fn item_worker_text(item: &WorkflowItem, agents: &[AgentInfo], runs: &[WorkflowRun]) -> Option<String> {
    if let Some(agent) = item.agent_id.as_deref().and_then(|id| agents.iter().find(|a| a.id == id)) {
        return Some(agent.name.clone());
    }
    let id = item.run_id.as_deref()?;
    Some(format!("Run {}", runs.iter().find(|r| r.id == id).map_or(id.to_string(), |r| r.number.to_string())))
}

/// The step state an item status looks like, for its tag.
fn item_step_status(status: WorkflowItemStatus) -> StepStatus {
    match status {
        WorkflowItemStatus::Pending => StepStatus::Pending,
        WorkflowItemStatus::Running => StepStatus::Running,
        WorkflowItemStatus::Done => StepStatus::Done,
        WorkflowItemStatus::Failed => StepStatus::Failed,
        WorkflowItemStatus::Stopped => StepStatus::Stopped,
    }
}

/// The colour of an item's tag, the same as a step in that state.
pub fn item_tone(status: WorkflowItemStatus) -> Tone {
    card_look(item_step_status(status)).text
}

pub fn item_status_label(status: WorkflowItemStatus) -> &'static str {
    match status {
        WorkflowItemStatus::Pending => "Pending",
        WorkflowItemStatus::Running => "Running",
        WorkflowItemStatus::Done => "Done",
        WorkflowItemStatus::Failed => "Failed",
        WorkflowItemStatus::Stopped => "Stopped",
    }
}

/// The text under an item: its note when it failed or was stopped (else its result), otherwise its
/// result (else its note). Empty text counts as none.
pub fn item_outcome_text(item: &WorkflowItem) -> Option<&str> {
    let (result, note) = (item.result.as_deref(), item.note.as_deref());
    let (first, second) = match item.status {
        WorkflowItemStatus::Failed | WorkflowItemStatus::Stopped => (note, result),
        _ => (result, note),
    };
    first.filter(|t| !t.trim().is_empty()).or(second.filter(|t| !t.trim().is_empty()))
}

/// What a card's colours say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Blue: the accent.
    Accent,
    Warning,
    Danger,
    /// The ordinary border and text colour.
    Plain,
    Muted,
}

/// How a step card looks, after the legend of the design.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardLook {
    pub border: Tone,
    pub dashed: bool,
    /// The colour of the state line.
    pub text: Tone,
    /// The title is muted too.
    pub dim: bool,
}

pub fn card_look(status: StepStatus) -> CardLook {
    let look = |border, dashed, text, dim| CardLook { border, dashed, text, dim };
    match status {
        StepStatus::Pending => look(Tone::Plain, true, Tone::Muted, true),
        StepStatus::Running => look(Tone::Accent, false, Tone::Accent, false),
        StepStatus::Gate => look(Tone::Warning, true, Tone::Warning, false),
        StepStatus::Done => look(Tone::Plain, false, Tone::Muted, false),
        StepStatus::Failed => look(Tone::Danger, false, Tone::Danger, false),
        StepStatus::Skipped | StepStatus::Stopped => look(Tone::Plain, false, Tone::Muted, true),
    }
}

/// The look of a step card, with the agents of a running step taken into account.
pub fn step_look(step: &StepRun, agents: &[AgentInfo], asking: &[&str]) -> CardLook {
    let mut look = card_look(step.status);
    if step.status == StepStatus::Pending && step.paused {
        (look.border, look.text) = (Tone::Muted, Tone::Muted);
    }
    if step.status == StepStatus::Running {
        match running_state(step, agents, asking) {
            RunningState::Paused | RunningState::Interrupted => (look.border, look.text) = (Tone::Muted, Tone::Muted),
            RunningState::NeedsYou | RunningState::Held => look.text = Tone::Warning,
            RunningState::Queued => (look.border, look.text) = (Tone::Muted, Tone::Muted),
            RunningState::Running => {}
        }
    }
    look
}

/// The log of a run, newest first.
pub fn changes_newest_first(run: &WorkflowRun) -> Vec<&RunChange> {
    run.changes.iter().rev().collect()
}

/// The line of the agent detail that says which workflow the agent works for.
pub fn agent_workflow_line(agent: &AgentInfo, runs: &[WorkflowRun]) -> Option<String> {
    let run = runs.iter().find(|r| Some(&r.id) == agent.workflow_run.as_ref())?;
    let mut line = format!("Workflow: {} \u{b7} run {}", run.name, run.number);
    let step = agent.workflow_step.as_deref().and_then(|id| run.steps.iter().find(|s| s.id == id));
    if let Some(step) = step {
        line.push_str(&format!(" \u{b7} step {}", step.title));
    }
    if let Some(item) = agent.workflow_item {
        line.push_str(&format!(" \u{b7} item {item}"));
        if let Some(items) = step.and_then(|s| s.items.as_ref()) {
            line.push_str(&format!(" of {}", items.len()));
        }
    }
    Some(line)
}

/// "feature-build · run 1: Approve plan", the title of a gate card in the Inbox.
pub fn gate_title(run: &WorkflowRun, step: &StepRun) -> String {
    format!("{} \u{b7} run {}: {}", run.name, run.number, step.title)
}

/// Width of the list on the left, and the least width of the detail beside it.
const LIST_WIDTH: f32 = 260.;
const DETAIL_MIN_WIDTH: f32 = 260.;
const PANE_GAP: f32 = 16.;
/// The stacked list never gets shorter than this.
const MIN_STACKED_LIST_HEIGHT: f32 = 140.;

/// Whether the detail no longer fits beside the list, so it wraps below it, in a window of this width.
pub fn list_is_stacked(window_width: f32) -> bool {
    window_width - memory::SIDE_PANES - memory::SCREEN_PADDING < LIST_WIDTH + PANE_GAP + DETAIL_MIN_WIDTH
}

/// Most height the list may take when it is stacked above the detail: a third of the pane, and at
/// least [`MIN_STACKED_LIST_HEIGHT`]. It scrolls inside.
pub fn stacked_list_max_height(window_height: f32) -> f32 {
    ((window_height - memory::WINDOW_CHROME) / 3.).max(MIN_STACKED_LIST_HEIGHT)
}

// ---- editing steps that have not started ------------------------------------------

/// What the step form does: add a step, or change the pending step with this id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormMode {
    Add,
    Edit(String),
}

/// The choices of the step form that are not text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormValues {
    pub kind: StepKind,
    pub role: Option<String>,
    pub needs: Vec<String>,
    pub for_each: Option<String>,
    pub worktree: Option<String>,
    /// The library workflow of a workflow step.
    pub workflow: Option<String>,
}

/// A new agent step: the first role, nothing needed.
pub fn blank_values(roles: &[RoleSummary]) -> FormValues {
    FormValues { kind: StepKind::Agent, role: roles.first().map(|r| r.name.clone()), needs: vec![], for_each: None, worktree: None, workflow: None }
}

/// The values of a step, for "Edit step".
pub fn values_of(step: &StepRun) -> FormValues {
    FormValues {
        kind: step.kind,
        role: step.role.clone(),
        needs: step.needs.clone(),
        for_each: step.for_each.clone(),
        worktree: step.in_worktree_of.clone(),
        workflow: step.workflow.clone(),
    }
}

/// The workflows the "Workflow" row offers: the valid ones of the library other than `own` (the
/// workflow of the run, or the one being edited); the step's current choice is kept even when it
/// is no longer among them.
pub fn workflow_choices(workflows: &[WorkflowDef], own: &str, current: Option<&str>) -> Vec<String> {
    let mut names: Vec<String> = workflows.iter().filter(|w| w.error.is_none() && w.name != own).map(|w| w.name.clone()).collect();
    if let Some(name) = current.filter(|c| !names.iter().any(|n| n == c)) {
        names.push(name.to_string());
    }
    names
}

/// The role names to choose from; the step's own role is kept even when the list lacks it.
pub fn role_choices(roles: &[RoleSummary], current: Option<&str>) -> Vec<String> {
    let mut names: Vec<String> = roles.iter().map(|r| r.name.clone()).collect();
    if let Some(role) = current.filter(|r| !names.iter().any(|n| n == r)) {
        names.push(role.to_string());
    }
    names
}

/// What the step form needs to know of a step, whether it belongs to a run, a library file or a draft.
pub trait StepLike {
    fn step_id(&self) -> &str;
    fn step_kind(&self) -> StepKind;
    /// Whether the step runs once per item of another step.
    fn repeats(&self) -> bool;
}

macro_rules! step_like {
    ($($t:ty),*) => {$(
        impl StepLike for $t {
            fn step_id(&self) -> &str {
                &self.id
            }
            fn step_kind(&self) -> StepKind {
                self.kind
            }
            fn repeats(&self) -> bool {
                self.for_each.is_some()
            }
        }
    )*};
}
step_like!(StepRun, StepDef, DefStep);

/// The steps the "Needs" row offers: every other step.
pub fn need_choices<'a, S: StepLike>(steps: &'a [S], editing: Option<&str>) -> Vec<&'a S> {
    steps.iter().filter(|s| Some(s.step_id()) != editing).collect()
}

/// The steps "For each item from" and "Works in the worktree of" offer: agent steps that are not
/// `for_each` steps themselves, other than the edited one.
pub fn agent_choices<'a, S: StepLike>(steps: &'a [S], editing: Option<&str>) -> Vec<&'a S> {
    steps.iter().filter(|s| s.step_kind() == StepKind::Agent && !s.repeats() && Some(s.step_id()) != editing).collect()
}

impl FormValues {
    /// Turns a need on or off.
    pub fn toggle_need(&mut self, id: &str) {
        match self.needs.iter().position(|n| n == id) {
            Some(ix) => drop(self.needs.remove(ix)),
            None => self.needs.push(id.to_string()),
        }
    }

    /// Chooses the step to repeat over (`None` for no repeat). That step is needed as well.
    pub fn choose_for_each(&mut self, id: Option<&str>) {
        self.for_each = id.map(str::to_string);
        if let Some(id) = id.filter(|id| !self.needs.iter().any(|n| n == id)) {
            self.needs.push(id.to_string());
        }
    }
}

/// What a form of this kind keeps of its values: a gate carries no role, worktree, repeat or
/// workflow; a workflow step carries only the workflow and the repeat; the step to repeat over is
/// always among the needs.
pub struct StepFields {
    pub role: Option<String>,
    pub needs: Vec<String>,
    pub in_worktree_of: Option<String>,
    pub for_each: Option<String>,
    pub workflow: Option<String>,
}

pub fn step_fields(values: &FormValues) -> StepFields {
    let agent = values.kind == StepKind::Agent;
    let repeats = values.kind != StepKind::Gate;
    let mut needs = values.needs.clone();
    let for_each = values.for_each.clone().filter(|_| repeats);
    if let Some(source) = for_each.as_deref().filter(|s| !needs.iter().any(|n| n == s)) {
        needs.insert(0, source.to_string());
    }
    StepFields {
        role: values.role.clone().filter(|_| agent),
        needs,
        in_worktree_of: values.worktree.clone().filter(|_| agent),
        for_each,
        workflow: values.workflow.clone().filter(|_| values.kind == StepKind::Workflow),
    }
}

/// The `edit` of a `workflow.edit` request from the form.
pub fn build_edit(mode: &FormMode, title: &str, prompt: &str, values: &FormValues) -> WorkflowEdit {
    let fields = step_fields(values);
    let step = EditStep {
        id: None,
        title: title.trim().to_string(),
        kind: values.kind,
        role: fields.role,
        prompt: prompt.trim().to_string(),
        needs: fields.needs,
        in_worktree_of: fields.in_worktree_of,
        for_each: fields.for_each,
        workflow: fields.workflow,
    };
    match mode {
        FormMode::Add => WorkflowEdit::Add { step },
        FormMode::Edit(step_id) => WorkflowEdit::Update { step_id: step_id.clone(), step },
    }
}

/// "Add step" is offered while the run runs.
pub fn can_add_step(run: &WorkflowRun) -> bool {
    run.status == RunStatus::Running
}

/// "Edit step" and "Remove": the run runs and the step has not started.
pub fn can_change_step(run: &WorkflowRun, step: &StepRun) -> bool {
    can_add_step(run) && step.status == StepStatus::Pending
}

/// "Add approval gate before": a step that has not started, and not a gate itself (an agent or a
/// workflow step).
pub fn can_gate_before(run: &WorkflowRun, step: &StepRun) -> bool {
    can_change_step(run, step) && step.kind != StepKind::Gate
}

/// "Resume run" of an interrupted run (the same request as the pause button's resume, without a step).
pub fn can_resume_run(run: &WorkflowRun) -> bool {
    run.status == RunStatus::Interrupted
}

/// "Stop run": a run that runs, or one that was interrupted.
pub fn can_stop_run(run: &WorkflowRun) -> bool {
    matches!(run.status, RunStatus::Running | RunStatus::Interrupted)
}

/// The run's pause button: "Pause run", or "Resume run" while it is paused. Only a running run
/// has one.
pub fn pause_run_label(run: &WorkflowRun) -> Option<&'static str> {
    (run.status == RunStatus::Running).then_some(if run.paused { "Resume run" } else { "Pause run" })
}

/// The step's pause button: "Pause step", or "Resume step" while it is paused. Only an agent or
/// workflow step that has not finished, in a running run, has one (a gate that waits cannot be
/// paused; a workflow step pauses its child runs). While the whole run is paused only a step
/// that is itself paused keeps a button ("Resume step").
pub fn pause_step_label(run: &WorkflowRun, step: &StepRun) -> Option<&'static str> {
    let open = matches!(step.status, StepStatus::Pending | StepStatus::Running);
    if run.status != RunStatus::Running || step.kind == StepKind::Gate || !open || (run.paused && !step.paused) {
        return None;
    }
    Some(if step.paused { "Resume step" } else { "Pause step" })
}

/// The request behind a pause button; `step_id` `None` is the whole run.
pub fn pause_command(run_id: String, step_id: Option<String>, resume: bool) -> Command {
    if resume {
        Command::WorkflowResume { run_id, step_id }
    } else {
        Command::WorkflowPause { run_id, step_id }
    }
}

/// Picking a step card of a run closes that run's open form, so the click shows the step.
pub fn step_pick_closes_form(form_run: Option<&str>, picked_run: &str) -> bool {
    form_run == Some(picked_run)
}

/// Whether a form of this mode still makes sense for the run: it runs, and an edited step is
/// there and has not started.
pub fn form_fits(run: &WorkflowRun, mode: &FormMode) -> bool {
    match mode {
        FormMode::Add => can_add_step(run),
        FormMode::Edit(id) => run.steps.iter().find(|s| s.id == *id).is_some_and(|s| can_change_step(run, s)),
    }
}

/// Whose step the form changes: a step of a run, or a step of the draft of a library file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormTarget {
    Run,
    Draft,
}

/// Everything [`AppView::render_form_fields`] shows of a step form.
pub struct FormSpec<'a> {
    pub target: FormTarget,
    pub heading: &'static str,
    pub save_label: &'static str,
    /// Whether the kind can be chosen (a new step).
    pub kind_choice: bool,
    pub values: &'a FormValues,
    pub title: &'a Entity<InputState>,
    pub prompt: &'a Entity<TextareaState>,
    /// The box of the id of a new step, and what is wrong with the id typed in it.
    pub id_box: Option<&'a Entity<InputState>>,
    pub id_problem: Option<&'static str>,
    /// The id of an existing step, shown and not editable.
    pub id_text: Option<String>,
    pub roles: Vec<String>,
    pub first_role: Option<String>,
    pub workflows: Vec<String>,
    pub first_workflow: Option<String>,
    /// Id and title of the steps the "Needs" row offers.
    pub needs: Vec<(String, String)>,
    /// Id and title of the steps "For each item from" and the worktree row offer.
    pub agents: Vec<(String, String)>,
    pub no_needs: &'static str,
    pub busy: bool,
    pub error: Option<String>,
}

// ---- state and requests ---------------------------------------------------------

/// A request to the sidecar whose answer the screen waits for.
#[derive(Clone, Debug)]
pub enum Call {
    Start { name: String },
    Stop { run_id: String },
    /// Pause or resume of a step, or of the run (`step_id` `None`).
    Pause { run_id: String, step_id: Option<String> },
    Gate { run_id: String, step_id: String },
    Review { name: String },
    /// Save or Add step of the form.
    EditForm { run_id: String, mode: FormMode },
    /// "Add approval gate before" (`picks_result`) or "Remove" on a step.
    EditStep { run_id: String, step_id: String, picks_result: bool },
    /// `workflow.write` of the editor.
    Write { name: String, is_new: bool },
    /// `workflow.delete` of "Remove this file".
    Delete { name: String },
}

/// What an error text belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum ErrorKey {
    Start(String),
    Stop(String),
    /// Pause or resume of a step, or of the run (`None`).
    Pause(String, Option<String>),
    Gate(String, String),
    Review(String),
    /// The step form of a run.
    Form(String),
    /// A gate or a removal asked for from a step's detail.
    StepEdit(String, String),
}

/// The open step form: its text boxes and choices. Dropping it drops the change handlers.
struct Form {
    run_id: String,
    mode: FormMode,
    values: FormValues,
    title: Entity<InputState>,
    prompt: Entity<TextareaState>,
    _subs: Vec<Subscription>,
}

#[derive(Default)]
pub struct State {
    workflows: Vec<WorkflowDef>,
    /// Newest first.
    runs: Vec<WorkflowRun>,
    /// What the user picked in the list; the first entry when `None` or gone.
    chosen: Option<Pick>,
    /// The step the user picked, as run id and step id.
    step: Option<(String, String)>,
    /// One "Input for this run" box per valid library workflow, by name. Created in `render`.
    inputs: HashMap<String, Entity<TextareaState>>,
    /// Boxes to empty at the next render, by workflow name.
    clear_inputs: Vec<String>,
    /// One note box per waiting gate, by run id and step id. Created in `render`.
    gate_notes: HashMap<(String, String), Entity<InputState>>,
    /// Keep the change handlers of `inputs` and `gate_notes` alive; dropped with their box.
    input_subs: HashMap<String, Subscription>,
    note_subs: HashMap<(String, String), Subscription>,
    pending: HashMap<u64, Call>,
    errors: HashMap<ErrorKey, String>,
    /// The roles of the project, for the role choice of the step form.
    roles: Vec<RoleSummary>,
    /// The open step form, if any.
    form: Option<Form>,
    /// The editor of library files.
    ed: workflow_editor::EditorState,
}

impl State {
    pub fn apply_snapshot(&mut self, workflows: Vec<WorkflowDef>, runs: Vec<WorkflowRun>) {
        self.set_workflows(workflows);
        self.runs = runs;
        self.sync_form();
    }

    pub fn set_roles(&mut self, roles: Vec<RoleSummary>) {
        self.roles = roles;
    }

    /// The library changed under the editor: it keeps its draft, unless its file is gone.
    fn library_changed(&mut self) {
        self.ed.library_changed(&self.workflows);
    }

    /// Closes the form when it no longer fits its run: the run is over or gone, or the step being
    /// edited has started or is gone. After an edit that started, the detail shows that step.
    fn sync_form(&mut self) {
        let Some(form) = &self.form else { return };
        let run = self.runs.iter().find(|r| r.id == form.run_id);
        if run.is_some_and(|run| form_fits(run, &form.mode)) {
            return;
        }
        let (run_id, mode) = (form.run_id.clone(), form.mode.clone());
        self.form = None;
        self.errors.remove(&ErrorKey::Form(run_id.clone()));
        if let (FormMode::Edit(step_id), Some(_)) = (mode, self.run(&run_id)) {
            self.step = Some((run_id, step_id));
        }
    }

    /// The library changed: the error of a review goes once its workflow is no longer in review.
    pub fn set_workflows(&mut self, workflows: Vec<WorkflowDef>) {
        self.errors.retain(|key, _| !matches!(key, ErrorKey::Review(name) if !workflows.iter().any(|w| w.name == *name && in_review(w))));
        self.workflows = workflows;
        self.library_changed();
    }

    /// A `workflow.updated` event: the run changed, so a stop or gate error of it is stale.
    pub fn upsert_run(&mut self, run: WorkflowRun) {
        self.run_updated(&run.id);
        upsert_run(&mut self.runs, run);
        self.sync_form();
    }

    /// Drops the errors of stopping the run, of resolving its gates and of editing its steps from
    /// their detail.
    fn run_updated(&mut self, run_id: &str) {
        self.errors.retain(|key, _| !matches!(key, ErrorKey::Stop(r) | ErrorKey::Pause(r, _) | ErrorKey::Gate(r, _) | ErrorKey::StepEdit(r, _) if r == run_id));
    }

    /// The user changed the form: its error is stale.
    fn form_edited(&mut self) {
        if let Some(form) = &self.form {
            self.errors.remove(&ErrorKey::Form(form.run_id.clone()));
        }
    }

    /// Changes the choices of the open form.
    fn change_form(&mut self, change: impl FnOnce(&mut FormValues)) {
        if let Some(form) = &mut self.form {
            change(&mut form.values);
        }
        self.form_edited();
    }

    /// The user edited the input box of a library entry.
    fn input_edited(&mut self, name: &str) {
        self.errors.remove(&ErrorKey::Start(name.to_string()));
    }

    /// The user edited the note box of a gate.
    fn note_edited(&mut self, run_id: &str, step_id: &str) {
        self.errors.remove(&ErrorKey::Gate(run_id.to_string(), step_id.to_string()));
    }

    /// Drops every error text: what they belong to is no longer in view.
    pub fn clear_errors(&mut self) {
        self.ed.clear_error();
        self.errors.clear();
    }

    /// Chooses a list entry. The errors go when the entry shown changes.
    fn select(&mut self, pick: Pick) {
        self.ed.close();
        if selected_pick(&groups(&self.workflows, &self.runs), self.chosen.as_ref()).as_ref() != Some(&pick) {
            self.errors.clear();
            self.form = None;
        }
        self.chosen = Some(pick);
    }

    /// Chooses a step of a run. The gate errors of the run go when the step shown changes.
    fn select_step(&mut self, run_id: String, step_id: String) {
        if step_pick_closes_form(self.form.as_ref().map(|f| f.run_id.as_str()), &run_id) {
            self.form = None;
            self.errors.remove(&ErrorKey::Form(run_id.clone()));
        }
        let chosen = self.step.as_ref().filter(|(r, _)| *r == run_id).map(|(_, s)| s.as_str());
        let shown = self.run(&run_id).and_then(|run| picked_step(run, chosen)).map(|s| s.id.as_str());
        if shown != Some(step_id.as_str()) {
            self.errors.retain(|key, _| !matches!(key, ErrorKey::Pause(r, Some(_)) | ErrorKey::Gate(r, _) | ErrorKey::StepEdit(r, _) if *r == run_id));
        }
        self.step = Some((run_id, step_id));
    }

    pub fn has_running(&self) -> bool {
        self.runs.iter().any(|r| r.status == RunStatus::Running)
    }

    pub fn gates_waiting(&self) -> usize {
        gates_waiting(&self.runs)
    }

    /// The number on the Workflows item of the sidebar.
    pub fn badge_count(&self) -> usize {
        badge_count(&self.workflows, &self.runs)
    }

    pub fn runs(&self) -> &[WorkflowRun] {
        &self.runs
    }

    fn run(&self, id: &str) -> Option<&WorkflowRun> {
        self.runs.iter().find(|r| r.id == id)
    }

    fn busy(&self, matches: impl Fn(&Call) -> bool) -> bool {
        self.pending.values().any(matches)
    }
}

impl AppView {
    pub(super) fn sync_workflow_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.workflows;
        // Boxes of workflows that are gone or invalid are dropped; the others are created.
        let valid: Vec<String> = state.workflows.iter().filter(|w| w.error.is_none()).map(|w| w.name.clone()).collect();
        state.inputs.retain(|name, _| valid.contains(name));
        state.input_subs.retain(|name, _| valid.contains(name));
        for name in valid {
            if !state.inputs.contains_key(&name) {
                let input = cx.new(|cx| TextareaState::new(window, cx).placeholder("What should this run work on?"));
                let key = name.clone();
                let sub = cx.subscribe(&input, move |this, _, ev: &InputEvent, cx| {
                    if matches!(ev, InputEvent::Change) {
                        this.workflows.input_edited(&key);
                        cx.notify();
                    }
                });
                state.input_subs.insert(name.clone(), sub);
                state.inputs.insert(name, input);
            }
        }
        for name in std::mem::take(&mut state.clear_inputs) {
            if let Some(input) = state.inputs.get(&name) {
                input.update(cx, |input, cx| input.set_value("", window, cx));
            }
        }
        let gates: Vec<(String, String)> = waiting_gates(&state.runs).into_iter().map(|(r, s)| (r.id.clone(), s.id.clone())).collect();
        state.gate_notes.retain(|key, _| gates.contains(key));
        state.note_subs.retain(|key, _| gates.contains(key));
        for key in gates {
            if !state.gate_notes.contains_key(&key) {
                let input = cx.new(|cx| InputState::new(window, cx).placeholder("Note (optional)"));
                let ids = key.clone();
                let sub = cx.subscribe(&input, move |this, _, ev: &InputEvent, cx| {
                    if matches!(ev, InputEvent::Change) {
                        this.workflows.note_edited(&ids.0, &ids.1);
                        cx.notify();
                    }
                });
                state.note_subs.insert(key.clone(), sub);
                state.gate_notes.insert(key, input);
            }
        }
    }

    pub(super) fn select_pick(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        self.wf_request_leave(workflow_editor::Leave::Pick(pick), window, cx);
    }

    fn pick_step(&mut self, run_id: String, step_id: String, cx: &mut Context<Self>) {
        self.workflows.select_step(run_id, step_id);
        cx.notify();
    }

    /// Opens the Workflows screen on one step of a run (the Inbox's "Open run").
    fn open_run(&mut self, run_id: String, step_id: String, cx: &mut Context<Self>) {
        self.workflows.select(Pick::Run(run_id.clone()));
        self.workflows.select_step(run_id, step_id);
        self.set_screen(Screen::Workflows);
        cx.notify();
    }

    /// Shows a screen. Leaving one clears the error texts of the workflow buttons.
    pub(super) fn set_screen(&mut self, screen: Screen) {
        if self.screen != screen {
            self.workflows.clear_errors();
        }
        self.screen = screen;
    }

    fn open_agent(&mut self, agent_id: String, cx: &mut Context<Self>) {
        self.select_agent(agent_id);
        self.set_screen(Screen::Agents);
        cx.notify();
    }

    /// Sends a request and remembers what it was for; an error text takes the place of the answer
    /// when the sidecar is not running.
    fn workflow_request(&mut self, command: Command, call: Call, key: ErrorKey) {
        self.workflows.errors.remove(&key);
        match self.request(command) {
            Some(id) => {
                self.workflows.pending.insert(id, call);
            }
            None => {
                self.workflows.errors.insert(key, "The sidecar is not running.".into());
            }
        }
    }

    fn start_workflow(&mut self, name: String, cx: &mut Context<Self>) {
        if self.workflows.busy(|c| matches!(c, Call::Start { name: n } if *n == name)) {
            return;
        }
        let input = self.workflows.inputs.get(&name).map(|i| i.read(cx).value().to_string()).unwrap_or_default();
        self.workflow_request(Command::WorkflowStart { name: name.clone(), input }, Call::Start { name: name.clone() }, ErrorKey::Start(name));
        cx.notify();
    }

    fn stop_workflow(&mut self, run_id: String, cx: &mut Context<Self>) {
        if self.workflows.busy(|c| matches!(c, Call::Stop { run_id: r } if *r == run_id)) {
            return;
        }
        self.workflow_request(Command::WorkflowStop { run_id: run_id.clone() }, Call::Stop { run_id: run_id.clone() }, ErrorKey::Stop(run_id));
        cx.notify();
    }

    /// "Pause run" / "Resume run" (`step_id` `None`) and "Pause step" / "Resume step".
    fn pause_workflow(&mut self, run_id: String, step_id: Option<String>, resume: bool, cx: &mut Context<Self>) {
        if self.workflows.busy(|c| matches!(c, Call::Pause { run_id: r, step_id: s } if *r == run_id && *s == step_id)) {
            return;
        }
        let command = pause_command(run_id.clone(), step_id.clone(), resume);
        let key = ErrorKey::Pause(run_id.clone(), step_id.clone());
        self.workflow_request(command, Call::Pause { run_id, step_id }, key);
        cx.notify();
    }

    pub(super) fn resolve_gate(&mut self, run_id: String, step_id: String, approve: bool, cx: &mut Context<Self>) {
        if self.workflows.busy(|c| matches!(c, Call::Gate { run_id: r, step_id: s } if *r == run_id && *s == step_id)) {
            return;
        }
        let note = self
            .workflows
            .gate_notes
            .get(&(run_id.clone(), step_id.clone()))
            .map(|i| i.read(cx).value().trim().to_string())
            .filter(|n| !n.is_empty());
        let command = Command::WorkflowGate { run_id: run_id.clone(), step_id: step_id.clone(), approve, note };
        self.workflow_request(command, Call::Gate { run_id: run_id.clone(), step_id: step_id.clone() }, ErrorKey::Gate(run_id, step_id));
        cx.notify();
    }

    fn review_workflow(&mut self, name: String, approve: bool, cx: &mut Context<Self>) {
        if self.workflows.busy(|c| matches!(c, Call::Review { name: n } if *n == name)) {
            return;
        }
        let command = Command::WorkflowReview { name: name.clone(), approve };
        self.workflow_request(command, Call::Review { name: name.clone() }, ErrorKey::Review(name));
        cx.notify();
    }

    /// Opens the step form in the detail of a running run: empty for a new step, filled for the
    /// pending step being edited.
    fn open_form(&mut self, run_id: String, mode: FormMode, window: &mut Window, cx: &mut Context<Self>) {
        let state = &self.workflows;
        let Some(run) = state.run(&run_id).filter(|run| form_fits(run, &mode)) else { return };
        let (values, title, prompt) = match &mode {
            FormMode::Add => (blank_values(&state.roles), String::new(), String::new()),
            FormMode::Edit(id) => match run.steps.iter().find(|s| s.id == *id) {
                Some(step) => (values_of(step), step.title.clone(), step.prompt.clone()),
                None => return,
            },
        };
        let title_box = cx.new(|cx| InputState::new(window, cx).placeholder("What the step is called"));
        title_box.update(cx, |input, cx| input.set_value(title, window, cx));
        let prompt_box = cx.new(|cx| TextareaState::new(window, cx));
        prompt_box.update(cx, |input, cx| input.set_value(prompt, window, cx));
        let subs = vec![
            cx.subscribe(&title_box, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.workflows.form_edited();
                    cx.notify();
                }
            }),
            cx.subscribe(&prompt_box, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.workflows.form_edited();
                    cx.notify();
                }
            }),
        ];
        self.workflows.errors.remove(&ErrorKey::Form(run_id.clone()));
        self.workflows.form = Some(Form { run_id, mode, values, title: title_box, prompt: prompt_box, _subs: subs });
        cx.notify();
    }

    /// A choice of the open step form changed; `target` says which form.
    fn change_form_values(&mut self, target: FormTarget, cx: &mut Context<Self>, change: impl FnOnce(&mut FormValues)) {
        match target {
            FormTarget::Run => self.workflows.change_form(change),
            FormTarget::Draft => self.change_draft_form(change),
        }
        cx.notify();
    }

    fn save_form_target(&mut self, target: FormTarget, cx: &mut Context<Self>) {
        match target {
            FormTarget::Run => self.save_form(cx),
            FormTarget::Draft => self.apply_draft_form(cx),
        }
    }

    fn close_form_target(&mut self, target: FormTarget, cx: &mut Context<Self>) {
        match target {
            FormTarget::Run => self.close_form(cx),
            FormTarget::Draft => self.close_draft_form(cx),
        }
    }

    fn close_form(&mut self, cx: &mut Context<Self>) {
        if let Some(form) = self.workflows.form.take() {
            self.workflows.errors.remove(&ErrorKey::Form(form.run_id));
        }
        cx.notify();
    }

    /// Sends the form as `workflow.edit`; the form stays open until the sidecar accepts it.
    fn save_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.workflows.form else { return };
        let (run_id, mode) = (form.run_id.clone(), form.mode.clone());
        if self.workflows.busy(|c| matches!(c, Call::EditForm { run_id: r, .. } if *r == run_id)) {
            return;
        }
        let edit = build_edit(&mode, form.title.read(cx).value().as_ref(), form.prompt.read(cx).value().as_ref(), &form.values);
        let command = Command::WorkflowEdit { run_id: run_id.clone(), edit };
        self.workflow_request(command, Call::EditForm { run_id: run_id.clone(), mode }, ErrorKey::Form(run_id));
        cx.notify();
    }

    /// "Add approval gate before" (`gate`) or "Remove" on a pending step.
    fn edit_step(&mut self, run_id: String, step_id: String, gate: bool, cx: &mut Context<Self>) {
        if self.workflows.busy(|c| matches!(c, Call::EditStep { run_id: r, step_id: s, .. } if *r == run_id && *s == step_id)) {
            return;
        }
        let edit = if gate { WorkflowEdit::GateBefore { step_id: step_id.clone() } } else { WorkflowEdit::Remove { step_id: step_id.clone() } };
        let key = ErrorKey::StepEdit(run_id.clone(), step_id.clone());
        let command = Command::WorkflowEdit { run_id: run_id.clone(), edit };
        self.workflow_request(command, Call::EditStep { run_id, step_id, picks_result: gate }, key);
        cx.notify();
    }

    fn refresh_workflows(&mut self, cx: &mut Context<Self>) {
        self.request(Command::WorkflowsRefresh {});
        cx.notify();
    }

    /// The pending call for this request id, if this screen made it.
    pub(super) fn take_workflow_call(&mut self, id: i64) -> Option<Call> {
        u64::try_from(id).ok().and_then(|id| self.workflows.pending.remove(&id))
    }

    /// Handles the answer to a request made by this screen.
    pub(super) fn finish_workflow_call(&mut self, call: Call, response: proto::Response) {
        let error = (!response.ok).then(|| response.error.clone().unwrap_or_else(|| "The request failed.".into()));
        let state = &mut self.workflows;
        match call {
            Call::Start { name } => match error {
                Some(error) => drop(state.errors.insert(ErrorKey::Start(name), error)),
                None => match serde_json::from_value::<WorkflowStarted>(response.result) {
                    Ok(started) => {
                        state.chosen = Some(Pick::Run(started.run_id));
                        state.step = None;
                        state.clear_inputs.push(name);
                    }
                    Err(_) => {
                        state.errors.insert(ErrorKey::Start(name), "The sidecar answered without the id of the run.".into());
                    }
                },
            },
            Call::Stop { run_id } => {
                if let Some(error) = error {
                    state.errors.insert(ErrorKey::Stop(run_id), error);
                }
            }
            Call::Pause { run_id, step_id } => {
                if let Some(error) = error {
                    state.errors.insert(ErrorKey::Pause(run_id, step_id), error);
                }
            }
            Call::Gate { run_id, step_id } => {
                if let Some(error) = error {
                    state.errors.insert(ErrorKey::Gate(run_id, step_id), error);
                }
            }
            Call::Review { name } => {
                if let Some(error) = error {
                    state.errors.insert(ErrorKey::Review(name), error);
                }
            }
            Call::EditForm { run_id, mode } => match error {
                Some(error) => drop(state.errors.insert(ErrorKey::Form(run_id), error)),
                None => match serde_json::from_value::<WorkflowEdited>(response.result) {
                    Ok(edited) => {
                        if state.form.as_ref().is_some_and(|f| f.run_id == run_id && f.mode == mode) {
                            state.form = None;
                        }
                        state.step = Some((run_id, edited.step_id));
                    }
                    Err(_) => {
                        state.errors.insert(ErrorKey::Form(run_id), "The sidecar answered without the id of the step.".into());
                    }
                },
            },
            Call::EditStep { run_id, step_id, picks_result } => match error {
                Some(error) => drop(state.errors.insert(ErrorKey::StepEdit(run_id, step_id), error)),
                None if picks_result => {
                    if let Ok(edited) = serde_json::from_value::<WorkflowEdited>(response.result) {
                        state.step = Some((run_id, edited.step_id));
                    }
                }
                None => {}
            },
            Call::Write { name, is_new } => self.finish_write(name, is_new, error, response.result),
            Call::Delete { name } => self.finish_delete(name, error),
        }
    }

    // ---- rendering ----------------------------------------------------------------

    /// The ids of the agents with an open question for the user.
    fn asking_ids(&self) -> Vec<&str> {
        self.pending_questions().map(|q| q.agent_id.as_str()).collect()
    }

    pub(super) fn card_color(tone: Tone, cx: &App) -> Hsla {
        let theme = cx.theme();
        match tone {
            Tone::Accent => accent(cx),
            Tone::Warning => theme.warning,
            Tone::Danger => theme.danger,
            Tone::Plain => theme.border,
            Tone::Muted => theme.muted_foreground,
        }
    }

    /// The small tag with the state of a step.
    fn step_tag(step: &StepRun, agents: &[AgentInfo], asking: &[&str]) -> Tag {
        let tag = match step_look(step, agents, asking).text {
            Tone::Accent => Tag::primary(),
            Tone::Warning => Tag::warning().outline(),
            Tone::Danger => Tag::danger(),
            Tone::Plain | Tone::Muted => Tag::secondary(),
        };
        tag.small().child(step_state_line(step, agents, asking))
    }

    fn run_tag(status: RunStatus) -> Tag {
        let tag = match status {
            RunStatus::Running => Tag::primary(),
            RunStatus::Interrupted => Tag::warning().outline(),
            RunStatus::Done => Tag::success(),
            RunStatus::Failed => Tag::danger(),
            RunStatus::Stopped => Tag::secondary(),
        };
        tag.small().child(run_status_label(status))
    }

    pub(super) fn render_workflows(&self, window_width: f32, window_height: f32, cx: &mut Context<Self>) -> AnyElement {
        let strip = self.render_editor_strip(cx);
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .w_full()
            .children(strip)
            .child(self.render_workflows_pane(window_width, window_height, cx))
            .into_any_element()
    }

    fn render_workflows_pane(&self, window_width: f32, window_height: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, active, hover, warning, danger) =
            (theme.border, theme.muted_foreground, theme.list_active, theme.list_hover, theme.warning, theme.danger);
        let now = resume_time::now_epoch();
        let state = &self.workflows;
        let groups = groups(&state.workflows, &state.runs);
        let shell = |content: AnyElement| div().id("workflows").flex_1().min_w_0().min_h_0().w_full().overflow_y_scroll().p_4().child(content).into_any_element();

        if groups.is_empty() {
            return shell(
                v_flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div().text_color(muted).child(
                            "No workflows yet. A workflow is a YAML file in .metal/workflows/ of the project or in ~/.config/metal/workflows/.",
                        ),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                Button::new("workflows-new")
                                    .small()
                                    .label("New workflow")
                                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.new_workflow(window, cx))),
                            )
                            .child(
                                Button::new("workflows-refresh")
                                    .small()
                                    .label("Refresh")
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.refresh_workflows(cx))),
                            ),
                    )
                    .into_any_element(),
            );
        }

        let creating = state.ed.creating();
        let picked = selected_pick(&groups, state.chosen.as_ref());
        // While a new workflow is drafted, no entry of the list is the one shown.
        let highlighted = picked.clone().filter(|_| !creating);
        let heading = |text: &'static str| div().flex_none().px_2().pt_1p5().pb_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(text);
        let row = |id: SharedString, selected: bool, pick: Pick, title: String, line: String, line_color: Option<Hsla>, extra: Option<&'static str>, tagged: bool, cx: &mut Context<Self>| {
            v_flex()
                .id(id)
                .flex_none()
                .px_2()
                .py_1p5()
                .rounded_md()
                .cursor_pointer()
                .when(selected, |d| d.bg(active))
                .hover(move |s| s.bg(hover))
                .child(div().min_w_0().text_sm().font_weight(FontWeight::MEDIUM).child(title))
                .child(div().min_w_0().text_xs().text_color(line_color.unwrap_or(muted)).child(line))
                .when_some(extra, |d, text| d.child(div().min_w_0().text_xs().text_color(warning).child(text)))
                .when(tagged, |d| d.child(h_flex().pt_1().child(Tag::warning().outline().small().child("Needs review"))))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.select_pick(pick.clone(), window, cx)))
                .into_any_element()
        };
        // The child runs of a run, indented under its row; one line each.
        let child_rows = |groups: &Groups, run: &WorkflowRun, picked: Option<&Pick>, cx: &mut Context<Self>| -> Vec<AnyElement> {
            groups
                .descendants(&run.id)
                .into_iter()
                .map(|(depth, child)| {
                    let pick = Pick::Run(child.id.clone());
                    div()
                        .id(SharedString::from(format!("wf-run-{}", child.id)))
                        .flex_none()
                        .min_w_0()
                        .pl(px(8. + 14. * depth as f32))
                        .pr_2()
                        .py_1()
                        .rounded_md()
                        .text_xs()
                        .text_color(muted)
                        .cursor_pointer()
                        .when(picked == Some(&pick), |d| d.bg(active))
                        .hover(move |s| s.bg(hover))
                        .child(child_run_line(child))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.select_pick(pick.clone(), window, cx)))
                        .into_any_element()
                })
                .collect()
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        if !groups.running.is_empty() {
            rows.push(heading("Running").into_any_element());
            for run in &groups.running {
                let (line, waiting) = running_line(run);
                let pick = Pick::Run(run.id.clone());
                let selected = highlighted.as_ref() == Some(&pick);
                rows.push(row(format!("wf-run-{}", run.id).into(), selected, pick, run.name.clone(), line, None, waiting.then_some("waiting for you"), false, cx));
                rows.extend(child_rows(&groups, run, highlighted.as_ref(), cx));
            }
        }
        if !groups.recent.is_empty() {
            rows.push(heading("Recent").into_any_element());
            for run in &groups.recent {
                let pick = Pick::Run(run.id.clone());
                let selected = highlighted.as_ref() == Some(&pick);
                rows.push(row(format!("wf-run-{}", run.id).into(), selected, pick, run.name.clone(), recent_line(run, now), None, None, false, cx));
                rows.extend(child_rows(&groups, run, highlighted.as_ref(), cx));
            }
        }
        if !groups.library.is_empty() {
            rows.push(heading("Library").into_any_element());
            for def in &groups.library {
                let pick = Pick::Library(def.name.clone());
                let selected = highlighted.as_ref() == Some(&pick);
                let color = def.error.is_some().then_some(danger);
                rows.push(row(format!("wf-lib-{}", def.name).into(), selected, pick, def.name.clone(), library_line(def), color, None, in_review(def), cx));
            }
        }
        let stacked = list_is_stacked(window_width);
        let list_card = v_flex()
            .id("workflows-list")
            .w(px(LIST_WIDTH))
            .flex_none()
            .when(stacked, |d| d.max_h(px(stacked_list_max_height(window_height))).overflow_y_scroll())
            .p_1()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .children(rows)
            .child(
                h_flex()
                    .flex_none()
                    .flex_wrap()
                    .gap_1p5()
                    .px_2()
                    .pt_2()
                    .pb_1()
                    .child(
                        Button::new("workflows-new")
                            .xsmall()
                            .label("New workflow")
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.new_workflow(window, cx))),
                    )
                    .child(
                        Button::new("workflows-refresh")
                            .xsmall()
                            .label("Refresh")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.refresh_workflows(cx))),
                    ),
            );

        let detail = match &picked {
            _ if creating => Some(self.render_workflow_editor(cx).into_any_element()),
            Some(Pick::Run(id)) => state.run(id).map(|run| self.render_run_detail(run, now, window_height, cx).into_any_element()),
            Some(Pick::Library(name)) if state.ed.is_editing(name) => Some(self.render_workflow_editor(cx).into_any_element()),
            Some(Pick::Library(name)) => {
                state.workflows.iter().find(|w| w.name == *name).map(|def| self.render_library_detail(def, cx).into_any_element())
            }
            None => None,
        };
        shell(h_flex().flex_wrap().items_start().gap_4().child(list_card).children(detail).into_any_element())
    }

    fn render_library_detail(&self, def: &WorkflowDef, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted, danger, warning) = (theme.border, theme.muted_foreground, theme.danger, theme.warning);
        let mono = theme.mono_font_family.clone();
        let name = def.name.clone();
        let busy = self.workflows.busy(|c| matches!(c, Call::Start { name: n } if *n == name));
        let error = self.workflows.errors.get(&ErrorKey::Start(def.name.clone())).cloned();
        let review_error = self.workflows.errors.get(&ErrorKey::Review(def.name.clone())).cloned();
        let reviewing = self.workflows.busy(|c| matches!(c, Call::Review { name: n } if *n == def.name));
        let source = match def.source {
            WorkflowSource::Project => "This project",
            WorkflowSource::Global => "Global",
        };
        let cards: Vec<AnyElement> = def
            .steps
            .iter()
            .enumerate()
            .map(|(ix, step)| {
                let needs = if step.needs.is_empty() {
                    "Nothing".to_string()
                } else {
                    step.needs.iter().map(|id| def.steps.iter().find(|s| s.id == *id).map_or(id.as_str(), |s| s.title.as_str())).collect::<Vec<_>>().join(", ")
                };
                let what = def_step_what(step);
                v_flex()
                    .id(("wf-def-step", ix))
                    .flex_1()
                    .min_w(px(130.))
                    .max_w(px(200.))
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .child(div().min_w_0().font_weight(FontWeight::SEMIBOLD).child(step.title.clone()))
                    .child(div().min_w_0().text_xs().child(what))
                    .child(div().min_w_0().text_xs().text_color(muted).child(format!("Needs: {needs}")))
                    .when_some(def_for_each_text(def, step), |card, text| card.child(div().min_w_0().text_xs().text_color(muted).child(text)))
                    .when(!step.prompt.trim().is_empty(), |card| {
                        card.child(div().w_full().min_w_0().text_xs().text_color(muted).line_clamp(3).text_ellipsis().child(step.prompt.clone()))
                    })
                    .into_any_element()
            })
            .collect();
        let removing = self.workflows.ed.confirm_remove.as_deref() == Some(def.name.as_str());
        let remove_busy = self.workflows.busy(|c| matches!(c, Call::Delete { name: n } if *n == def.name));
        let can_edit = def.error.is_none();

        v_flex()
            .flex_1()
            .min_w(px(260.))
            .gap_3()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .child(div().min_w_0().text_lg().font_weight(FontWeight::SEMIBOLD).child(def.name.clone()))
                    .child(Tag::secondary().small().child(source))
                    .when(in_review(def), |row| row.child(Tag::warning().outline().small().child("Needs review")))
                    .child(div().flex_1())
                    // The buttons stay together: they wrap below the title as one group.
                    .child(
                        h_flex()
                            .flex_none()
                            .flex_wrap()
                            .gap_2()
                            .when(can_edit, |row| {
                                row.child(
                                    Button::new("workflow-edit")
                                        .small()
                                        .label("Edit")
                                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.edit_workflow(window, cx))),
                                )
                                .child(
                                    Button::new("workflow-duplicate")
                                        .small()
                                        .label("Duplicate")
                                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.duplicate_workflow(window, cx))),
                                )
                            })
                            .child(
                                Button::new("workflow-remove-file")
                                    .small()
                                    .label("Remove this file")
                                    .disabled(remove_busy)
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.ask_remove_workflow(cx))),
                            ),
                    ),
            )
            .when(!def.path.is_empty(), |col| col.child(div().min_w_0().text_xs().text_color(muted).font_family(mono).child(def.path.clone())))
            .when(removing, |col| {
                col.child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .items_center()
                        .child(div().min_w_0().text_sm().text_color(warning).child(workflow_editor::remove_text(def)))
                        .child(
                            h_flex()
                                .flex_none()
                                .gap_1()
                                .child(
                                    Button::new("workflow-remove-confirm")
                                        .xsmall()
                                        .danger()
                                        .label("Remove")
                                        .disabled(remove_busy)
                                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.remove_workflow(cx))),
                                )
                                .child(
                                    Button::new("workflow-remove-cancel")
                                        .xsmall()
                                        .label("Cancel")
                                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_remove_workflow(cx))),
                                ),
                        ),
                )
            })
            .when(!def.description.is_empty(), |col| col.child(div().text_sm().text_color(muted).child(def.description.clone())))
            .when_some(def.review.as_ref(), |col, review| {
                let name = def.name.clone();
                let approve = {
                    let name = name.clone();
                    Button::new("workflow-review-approve")
                        .small()
                        .primary()
                        .label("Approve")
                        .disabled(reviewing)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.review_workflow(name.clone(), true, cx)))
                };
                let reject = Button::new("workflow-review-reject")
                    .small()
                    .label("Reject")
                    .disabled(reviewing)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.review_workflow(name.clone(), false, cx)));
                col.child(
                    v_flex()
                        .gap_2()
                        .child(div().text_sm().text_color(warning).child(review_notice(review)))
                        .child(
                            h_flex().flex_wrap().items_start().gap_2().child(approve).child(
                                v_flex().gap_0p5().child(reject).child(div().text_xs().text_color(muted).child(reject_caption(review))),
                            ),
                        )
                        .when_some(review_error, |col, error| col.child(div().text_xs().text_color(danger).child(error))),
                )
            })
            .map(|col| match &def.error {
                Some(error) => col.child(div().text_sm().text_color(danger).child(error.clone())),
                None => col
                    .child(h_flex().flex_wrap().items_stretch().gap_2().children(cards))
                    .child(
                        v_flex()
                            .gap_1()
                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("Input for this run"))
                            .when_some(self.workflows.inputs.get(&def.name), |col, input| col.child(Textarea::new(input).h(px(90.)))),
                    )
                    .child(
                        h_flex().child(
                            Button::new("workflow-run")
                                .primary()
                                .small()
                                .label(if in_review(def) { "Approve and run" } else { "Run" })
                                .disabled(busy)
                                .on_click({
                                    let name = def.name.clone();
                                    cx.listener(move |this, _: &ClickEvent, _, cx| this.start_workflow(name.clone(), cx))
                                }),
                        ),
                    )
                    .when_some(error, |col, error| col.child(div().text_xs().text_color(danger).child(error))),
            })
    }

    fn render_run_detail(&self, run: &WorkflowRun, now: i64, window_height: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, active, background, danger) = (theme.muted_foreground, theme.list_active, theme.background, theme.danger);
        let interrupted = run.status == RunStatus::Interrupted;
        let run_id = run.id.clone();
        let stopping = self.workflows.busy(|c| matches!(c, Call::Stop { run_id: r } if *r == run_id));
        let stop_error = self.workflows.errors.get(&ErrorKey::Stop(run.id.clone())).cloned();
        let pausing = self.workflows.busy(|c| matches!(c, Call::Pause { run_id: r, step_id: None } if *r == run_id));
        let pause_error = self.workflows.errors.get(&ErrorKey::Pause(run.id.clone(), None)).cloned();
        let chosen = self.workflows.step.as_ref().filter(|(r, _)| *r == run.id).map(|(_, s)| s.as_str());
        let picked = picked_step(run, chosen);
        let asking = self.asking_ids();

        let cards: Vec<AnyElement> = run
            .steps
            .iter()
            .enumerate()
            .map(|(ix, step)| {
                let shown = shown_step(step, &self.workflows.runs);
                let look = step_look(&shown, &self.agents, &asking);
                let selected = picked.is_some_and(|p| p.id == step.id);
                let (run_id, step_id) = (run.id.clone(), step.id.clone());
                v_flex()
                    .id(("wf-step", ix))
                    .flex_1()
                    .min_w(px(130.))
                    .max_w(px(200.))
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .border_1()
                    .when(look.dashed, |d| d.border_dashed())
                    .border_color(Self::card_color(look.border, cx))
                    .bg(if selected { active } else { background })
                    .cursor_pointer()
                    .child(div().min_w_0().font_weight(FontWeight::SEMIBOLD).when(look.dim, |d| d.text_color(muted)).child(step.title.clone()))
                    .child(div().min_w_0().text_xs().text_color(match look.text {
                        Tone::Plain => cx.theme().foreground,
                        tone => Self::card_color(tone, cx),
                    }).child(step_state_line(&shown, &self.agents, &asking)))
                    .when_some(step_progress_line(run, step, &self.workflows.runs), |card, text| card.child(div().min_w_0().text_xs().text_color(muted).child(text)))
                    .when_some(step_who(step, &self.agents), |card, who| card.child(div().min_w_0().text_xs().text_color(muted).child(who)))
                    .when_some(step_for_each_line(run, step), |card, text| card.child(div().min_w_0().text_xs().text_color(muted).child(text)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pick_step(run_id.clone(), step_id.clone(), cx)))
                    .into_any_element()
            })
            .collect();

        let changes: Vec<AnyElement> = changes_newest_first(run)
            .into_iter()
            .map(|c| {
                h_flex()
                    .gap_2()
                    .items_start()
                    .child(div().w(px(40.)).flex_none().text_xs().text_color(muted).child(resume_time::clock(&c.time)))
                    .child(div().flex_1().min_w_0().text_sm().child(c.text.clone()))
                    .into_any_element()
            })
            .collect();

        v_flex()
            .flex_1()
            .min_w(px(260.))
            .gap_3()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .child(div().min_w_0().text_lg().font_weight(FontWeight::SEMIBOLD).child(run.name.clone()))
                    .child(div().text_sm().text_color(muted).child(format!("Run {}", run.number)))
                    .when(!shows_paused(run), |row| row.child(Self::run_tag(run.status)))
                    .when(shows_paused(run), |row| row.child(Tag::warning().outline().small().child("Paused")))
                    .child(div().text_sm().text_color(muted).child(run_time_line(run, now)))
                    .child(div().flex_1())
                    // The three buttons stay together: they wrap below the title as one group.
                    .child(h_flex().flex_none().gap_2().when(can_add_step(run), |row| {
                        let run_id = run.id.clone();
                        row.child(
                            Button::new("workflow-add-step")
                                .small()
                                .label("Add step")
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.open_form(run_id.clone(), FormMode::Add, window, cx))),
                        )
                    })
                    .when(can_resume_run(run), |row| {
                        let run_id = run.id.clone();
                        row.child(
                            Button::new("workflow-resume-run")
                                .small()
                                .primary()
                                .label("Resume run")
                                .disabled(pausing)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pause_workflow(run_id.clone(), None, true, cx))),
                        )
                    })
                    .when_some(pause_run_label(run), |row, label| {
                        let (run_id, resume) = (run.id.clone(), run.paused);
                        row.child(
                            Button::new("workflow-pause")
                                .small()
                                .label(label)
                                .disabled(pausing)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pause_workflow(run_id.clone(), None, resume, cx))),
                        )
                    })
                    .when(can_stop_run(run), |row| {
                        let run_id = run.id.clone();
                        row.child(
                            Button::new("workflow-stop")
                                .small()
                                .label("Stop run")
                                .disabled(stopping)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.stop_workflow(run_id.clone(), cx))),
                        )
                    })),
            )
            .when_some(part_of_line(run, &self.workflows.runs).zip(run.parent_run_id.clone()), |col, (line, parent_id)| {
                let step_id = run.parent_step_id.clone();
                col.child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .items_center()
                        .child(div().min_w_0().text_sm().text_color(muted).child(line))
                        .child(Button::new("workflow-open-parent").xsmall().label("Open parent run").on_click(cx.listener(
                            move |this, _: &ClickEvent, window, cx| match &step_id {
                                Some(step_id) => this.open_run(parent_id.clone(), step_id.clone(), cx),
                                None => this.select_pick(Pick::Run(parent_id.clone()), window, cx),
                            },
                        ))),
                )
            })
            .when(interrupted, |col| col.child(div().text_sm().text_color(muted).child("Interrupted when the app closed.")))
            .when_some(run.note.clone(), |col, note| col.child(div().text_sm().child(note)))
            .when_some(stop_error, |col, error| col.child(div().text_xs().text_color(danger).child(error)))
            .when_some(pause_error, |col, error| col.child(div().text_xs().text_color(danger).child(error)))
            .child(h_flex().flex_wrap().items_stretch().gap_2().children(cards))
            .map(|col| match self.workflows.form.as_ref().filter(|f| f.run_id == run.id) {
                Some(form) => col.child(self.render_step_form(run, form, cx)),
                None => col.when_some(picked, |col, step| col.child(self.render_step_detail(run, step, window_height, cx))),
            })
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("Changes to this run"))
                    .children(changes),
            )
    }

    fn render_step_detail(&self, run: &WorkflowRun, step: &StepRun, window_height: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted, fill, danger) = (theme.border, theme.muted_foreground, theme.secondary, theme.danger);
        let mono = theme.mono_font_family.clone();
        let field = |label: &'static str, value: String| {
            v_flex()
                .flex_1()
                .min_w(px(110.))
                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(label))
                .child(div().min_w_0().text_sm().child(value))
        };
        let heading = |text: &'static str| div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(text);
        let max_height = memory::artifact_body_max_height(window_height) * 0.5;

        let agents: Vec<AnyElement> = step
            .agent_ids
            .iter()
            .enumerate()
            .filter_map(|(ix, id)| self.agents.iter().find(|a| a.id == *id).map(|a| (ix, a)))
            .map(|(ix, agent)| {
                let id = agent.id.clone();
                Button::new(("wf-agent", ix))
                    .xsmall()
                    .link()
                    .label(format!("{} \u{b7} {}", agent.name, agent.status.label()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_agent(id.clone(), cx)))
                    .into_any_element()
            })
            .collect();
        let items: Option<Vec<AnyElement>> = step.items.as_ref().map(|items| {
            items
                .iter()
                .map(|item| {
                    let tag = match item_tone(item.status) {
                        Tone::Accent => Tag::primary(),
                        Tone::Warning => Tag::warning().outline(),
                        Tone::Danger => Tag::danger(),
                        Tone::Plain | Tone::Muted => Tag::secondary(),
                    };
                    let worker = item_worker_text(item, &self.agents, &self.workflows.runs);
                    v_flex()
                        .gap_1()
                        .p_2()
                        .rounded_lg()
                        .bg(fill)
                        .child(
                            h_flex()
                                .gap_2()
                                .items_start()
                                .child(div().flex_none().w(px(24.)).text_xs().text_color(muted).child(item.index.to_string()))
                                .child(div().flex_1().min_w_0().text_sm().child(item.text.clone()))
                                .child(tag.small().child(item_status_label(item.status)))
                                .when_some(worker, |row, text| row.child(div().flex_none().text_xs().text_color(muted).child(text))),
                        )
                        .when_some(item_outcome_text(item), |col, text| {
                            let color = if item.status == WorkflowItemStatus::Failed { danger } else { muted };
                            col.child(div().min_w_0().pl_4().text_xs().text_color(color).child(text.to_string()))
                        })
                        .into_any_element()
                })
                .collect()
        });
        let child_list: Vec<AnyElement> = child_runs(step, &self.workflows.runs)
            .into_iter()
            .enumerate()
            .map(|(ix, child)| {
                let id = child.id.clone();
                h_flex()
                    .flex_wrap()
                    .gap_x_3()
                    .items_center()
                    .child(div().min_w_0().text_sm().child(child_run_line(child)))
                    .child(
                        Button::new(("wf-child-run", ix))
                            .xsmall()
                            .link()
                            .label("Open run")
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.select_pick(Pick::Run(id.clone()), window, cx))),
                    )
                    .into_any_element()
            })
            .collect();
        let no_agents = no_agents_text(step);
        let gate_waiting = step.status == StepStatus::Gate && run.status == RunStatus::Running;

        v_flex()
            .gap_3()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .child(div().min_w_0().font_weight(FontWeight::SEMIBOLD).child(step.title.clone()))
                    .child(Self::step_tag(&shown_step(step, &self.workflows.runs), &self.agents, &self.asking_ids()))
                    .child(div().flex_1())
                    .when_some(pause_step_label(run, step), |row, label| {
                        let (run_id, step_id, resume) = (run.id.clone(), step.id.clone(), step.paused);
                        let busy = self.workflows.busy(|c| matches!(c, Call::Pause { run_id: r, step_id: Some(s) } if *r == run_id && *s == step_id));
                        row.child(Button::new("workflow-step-pause").small().label(label).disabled(busy).on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| this.pause_workflow(run_id.clone(), Some(step_id.clone()), resume, cx),
                        )))
                    }),
            )
            .when_some(self.workflows.errors.get(&ErrorKey::Pause(run.id.clone(), Some(step.id.clone()))).cloned(), |col, error| {
                col.child(div().text_xs().text_color(danger).child(error))
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_x_3()
                    .gap_y_2()
                    .child({
                        let (label, value) = kind_field(step);
                        field(label, value)
                    })
                    .child(field("Needs", needs_text(run, step)))
                    .when_some(runs_in_text(run, step), |row, text| row.child(field("Runs in", text))),
            )
            .when(!step.prompt.trim().is_empty(), |col| col.child(
                v_flex().gap_1().child(heading("Prompt")).child(
                    div()
                        .id("wf-prompt")
                        .w_full()
                        .max_h(px(max_height))
                        .overflow_y_scroll()
                        .p_3()
                        .rounded_lg()
                        .bg(fill)
                        .text_sm()
                        .font_family(mono)
                        .child(step.prompt.clone()),
                ),
            ))
            .when(step.kind != StepKind::Workflow, |col| {
                col.child(v_flex().gap_1().child(heading("Agents on this step")).child(if agents.is_empty() {
                    div().text_sm().text_color(muted).child(no_agents).into_any_element()
                } else {
                    h_flex().flex_wrap().gap_x_3().children(agents).into_any_element()
                }))
            })
            .when(step.kind == StepKind::Workflow, |col| {
                col.child(v_flex().gap_1().child(heading("Runs")).child(if child_list.is_empty() {
                    div().text_sm().text_color(muted).child("None yet").into_any_element()
                } else {
                    v_flex().gap_1().children(child_list).into_any_element()
                }))
            })
            .when_some(items, |col, items| {
                col.child(v_flex().gap_1().child(heading("Items")).child(if items.is_empty() {
                    div().text_sm().text_color(muted).child("No items").into_any_element()
                } else {
                    v_flex().gap_1().children(items).into_any_element()
                }))
            })
            .when_some(step.note.clone(), |col, note| col.child(v_flex().gap_1().child(heading("Note")).child(div().text_sm().child(note))))
            .when_some(result_text(step).map(str::to_string), |col, result| {
                col.child(
                    v_flex().gap_1().child(heading("Result")).child(
                        div()
                            .id("wf-result")
                            .w_full()
                            .max_h(px(max_height))
                            .overflow_y_scroll()
                            .p_3()
                            .rounded_lg()
                            .bg(fill)
                            .text_sm()
                            .child(markdown(SharedString::from(format!("wf-result-md-{}-{}", run.id, step.id)), result)),
                    ),
                )
            })
            .when(gate_waiting, |col| col.child(self.render_gate_actions(&run.id, &step.id, "detail", None, cx)))
            .when(can_change_step(run, step), |col| col.child(self.render_step_edit_actions(run, step, cx)))
            .when(!gate_waiting && self.workflows.errors.contains_key(&ErrorKey::Gate(run.id.clone(), step.id.clone())), |col| {
                col.child(div().text_xs().text_color(danger).child(self.workflows.errors[&ErrorKey::Gate(run.id.clone(), step.id.clone())].clone()))
            })
    }

    /// "Edit step", "Add approval gate before" and "Remove" of a step that has not started, and
    /// the last error of the last two.
    fn render_step_edit_actions(&self, run: &WorkflowRun, step: &StepRun, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = cx.theme().danger;
        let busy = self.workflows.busy(|c| matches!(c, Call::EditStep { run_id, step_id, .. } if *run_id == run.id && *step_id == step.id));
        let error = self.workflows.errors.get(&ErrorKey::StepEdit(run.id.clone(), step.id.clone())).cloned();
        let (run_id, step_id) = (run.id.clone(), step.id.clone());
        let edit = {
            let (run_id, step_id) = (run_id.clone(), step_id.clone());
            Button::new("workflow-step-edit")
                .small()
                .label("Edit step")
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.open_form(run_id.clone(), FormMode::Edit(step_id.clone()), window, cx)))
        };
        let gate = {
            let (run_id, step_id) = (run_id.clone(), step_id.clone());
            Button::new("workflow-step-gate")
                .small()
                .label("Add approval gate before")
                .disabled(busy)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.edit_step(run_id.clone(), step_id.clone(), true, cx)))
        };
        let remove = Button::new("workflow-step-remove")
            .small()
            .label("Remove")
            .disabled(busy)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.edit_step(run_id.clone(), step_id.clone(), false, cx)));
        v_flex()
            .gap_2()
            .child(h_flex().flex_wrap().gap_2().child(edit).when(can_gate_before(run, step), |row| row.child(gate)).child(remove))
            .when_some(error, |col, error| col.child(div().text_xs().text_color(danger).child(error)))
    }

    /// The form that takes the place of the step detail: a new step, or the edit of a pending one.
    fn render_step_form(&self, run: &WorkflowRun, form: &Form, cx: &mut Context<Self>) -> impl IntoElement {
        let editing = match &form.mode {
            FormMode::Add => None,
            FormMode::Edit(id) => Some(id.as_str()),
        };
        let titled = |steps: Vec<&StepRun>| steps.into_iter().map(|s| (s.id.clone(), s.title.clone())).collect::<Vec<_>>();
        let spec = FormSpec {
            target: FormTarget::Run,
            heading: if editing.is_some() { "Edit step" } else { "Add step" },
            save_label: if editing.is_some() { "Save" } else { "Add step" },
            kind_choice: editing.is_none(),
            values: &form.values,
            title: &form.title,
            prompt: &form.prompt,
            id_box: None,
            id_text: None,
            id_problem: None,
            roles: role_choices(&self.workflows.roles, form.values.role.as_deref()),
            first_role: self.workflows.roles.first().map(|r| r.name.clone()),
            workflows: workflow_choices(&self.workflows.workflows, &run.name, form.values.workflow.as_deref()),
            first_workflow: workflow_choices(&self.workflows.workflows, &run.name, None).into_iter().next(),
            needs: titled(need_choices(&run.steps, editing)),
            agents: titled(agent_choices(&run.steps, editing)),
            no_needs: "This run has no other steps.",
            busy: self.workflows.busy(|c| matches!(c, Call::EditForm { run_id, .. } if *run_id == run.id)),
            error: self.workflows.errors.get(&ErrorKey::Form(run.id.clone())).cloned(),
        };
        self.render_form_fields(spec, cx)
    }

    /// The fields of a step form, for a step of a run and for a step of a draft.
    pub(super) fn render_form_fields(&self, spec: FormSpec, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted, danger) = (theme.border, theme.muted_foreground, theme.danger);
        let mono = theme.mono_font_family.clone();
        let target = spec.target;
        let values = spec.values;
        let agent = values.kind == StepKind::Agent;
        let workflow = values.kind == StepKind::Workflow;
        let heading = |text: &'static str| div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(text);
        let tray = |items: Vec<AnyElement>, cx: &App| {
            h_flex().flex_wrap().gap_0p5().p_0p5().rounded_lg().bg(cx.theme().secondary).min_w_0().children(items)
        };
        let empty = |text: &'static str| div().text_sm().text_color(muted).child(text).into_any_element();

        let kinds = spec.kind_choice.then(|| {
            let items = [("Agent", StepKind::Agent), ("Approval gate", StepKind::Gate), ("Workflow", StepKind::Workflow)]
                .into_iter()
                .enumerate()
                .map(|(ix, (label, kind))| {
                    let (first_role, first_workflow) = (spec.first_role.clone(), spec.first_workflow.clone());
                    seg_item(("wf-form-kind", ix), label.to_string(), values.kind == kind, false, cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            let (first_role, first_workflow) = (first_role.clone(), first_workflow.clone());
                            this.change_form_values(target, cx, move |v| {
                                v.kind = kind;
                                if kind == StepKind::Agent && v.role.is_none() {
                                    v.role = first_role;
                                }
                                if kind == StepKind::Workflow && v.workflow.is_none() {
                                    v.workflow = first_workflow;
                                }
                            });
                        }))
                        .into_any_element()
                })
                .collect();
            tray(items, cx)
        });

        let role_row = agent.then(|| {
            let items: Vec<AnyElement> = spec
                .roles
                .iter()
                .enumerate()
                .map(|(ix, role)| {
                    let name = role.clone();
                    seg_item(("wf-form-role", ix), role.clone(), values.role.as_deref() == Some(role.as_str()), false, cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            let name = name.clone();
                            this.change_form_values(target, cx, move |v| v.role = Some(name));
                        }))
                        .into_any_element()
                })
                .collect();
            if items.is_empty() { empty("No roles known.") } else { tray(items, cx).into_any_element() }
        });

        let workflow_row = workflow.then(|| {
            let items: Vec<AnyElement> = spec
                .workflows
                .iter()
                .enumerate()
                .map(|(ix, name)| {
                    let picked = name.clone();
                    seg_item(("wf-form-workflow", ix), name.clone(), values.workflow.as_deref() == Some(name.as_str()), false, cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            let picked = picked.clone();
                            this.change_form_values(target, cx, move |v| v.workflow = Some(picked));
                        }))
                        .into_any_element()
                })
                .collect();
            if items.is_empty() { empty("No other valid workflow in the library.") } else { tray(items, cx).into_any_element() }
        });

        let needs: Vec<AnyElement> = spec
            .needs
            .iter()
            .enumerate()
            .map(|(ix, (id, title))| {
                let picked = id.clone();
                seg_item(("wf-form-need", ix), title.clone(), values.needs.contains(id), false, cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let picked = picked.clone();
                        this.change_form_values(target, cx, move |v| v.toggle_need(&picked));
                    }))
                    .into_any_element()
            })
            .collect();

        // A single choice among agent steps, "None" first.
        let single = |prefix: &'static str, current: Option<&str>, for_each: bool, cx: &mut Context<Self>| {
            let mut items: Vec<AnyElement> = vec![];
            let choices = std::iter::once((None, "None".to_string())).chain(spec.agents.iter().map(|(id, title)| (Some(id.clone()), title.clone())));
            for (ix, (id, label)) in choices.enumerate() {
                let active = current == id.as_deref();
                items.push(
                    seg_item((prefix, ix), label, active, false, cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            let id = id.clone();
                            this.change_form_values(target, cx, move |v| {
                                if for_each {
                                    v.choose_for_each(id.as_deref());
                                } else {
                                    v.worktree = id;
                                }
                            });
                        }))
                        .into_any_element(),
                );
            }
            tray(items, cx)
        };
        let for_each_row = (agent || workflow).then(|| single("wf-form-each", values.for_each.as_deref(), true, cx));
        let worktree_row = agent.then(|| single("wf-form-tree", values.worktree.as_deref(), false, cx));

        let field = |label: &'static str, content: AnyElement| v_flex().gap_1().child(heading(label)).child(content);
        v_flex()
            .gap_3()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .child(div().font_weight(FontWeight::SEMIBOLD).child(spec.heading))
            .when_some(kinds, |col, kinds| col.child(field("Kind", kinds.into_any_element())))
            .when_some(spec.id_box, |col, id| {
                col.child(field("Id", Input::new(id).into_any_element()).when_some(spec.id_problem, |col, problem| {
                    col.child(div().text_xs().text_color(danger).child(problem))
                }))
            })
            .when_some(spec.id_text, |col, id| col.child(field("Id", div().text_sm().font_family(mono).child(id).into_any_element())))
            .child(field("Title", Input::new(spec.title).into_any_element()))
            .when_some(role_row, |col, row| col.child(field("Role", row)))
            .when_some(workflow_row, |col, row| col.child(field("Workflow", row)))
            .child(field(
                if agent { "Prompt" } else if workflow { "Extra input for the workflow (optional)" } else { "Text shown at the gate" },
                Textarea::new(spec.prompt).h(px(60.)).into_any_element(),
            ))
            .child(field("Needs", if needs.is_empty() { empty(spec.no_needs) } else { tray(needs, cx).into_any_element() }))
            .when_some(for_each_row, |col, row| col.child(field("For each item from", row.into_any_element())))
            .when_some(worktree_row, |col, row| col.child(field("Works in the worktree of", row.into_any_element())))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Button::new("workflow-form-save")
                            .small()
                            .primary()
                            .label(spec.save_label)
                            .disabled(spec.busy)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.save_form_target(target, cx))),
                    )
                    .child(
                        Button::new("workflow-form-cancel")
                            .small()
                            .label("Cancel")
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.close_form_target(target, cx))),
                    ),
            )
            .when_some(spec.error, |col, error| col.child(div().text_xs().text_color(danger).child(error)))
    }

    /// The note box with Approve and Reject of a waiting gate, and the last error. `extra` is put
    /// after the buttons.
    pub(super) fn render_gate_actions(&self, run_id: &str, step_id: &str, prefix: &str, extra: Option<AnyElement>, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = cx.theme().danger;
        let key = (run_id.to_string(), step_id.to_string());
        let busy = self.workflows.busy(|c| matches!(c, Call::Gate { run_id: r, step_id: s } if *r == key.0 && *s == key.1));
        let error = self.workflows.errors.get(&ErrorKey::Gate(key.0.clone(), key.1.clone())).cloned();
        let button = |label: &'static str, approve: bool, cx: &mut Context<Self>| {
            let (run_id, step_id) = (run_id.to_string(), step_id.to_string());
            Button::new(SharedString::from(format!("{prefix}-gate-{label}-{run_id}-{step_id}")))
                .small()
                .label(label)
                .disabled(busy)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.resolve_gate(run_id.clone(), step_id.clone(), approve, cx)))
        };
        v_flex()
            .gap_2()
            .when_some(self.workflows.gate_notes.get(&key), |col, input| col.child(Input::new(input)))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(button("Approve", true, cx).primary())
                    .child(button("Reject", false, cx))
                    .when_some(extra, |row, extra| row.child(div().flex_1()).child(extra)),
            )
            .when_some(error, |col, error| col.child(div().text_xs().text_color(danger).child(error)))
    }

    /// The Inbox card of a waiting gate.
    pub(super) fn render_gate_card(&self, run: &WorkflowRun, step: &StepRun, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, warning) = (theme.border, theme.muted_foreground, theme.warning);
        let (run_id, step_id) = (run.id.clone(), step.id.clone());
        let open = Button::new(SharedString::from(format!("inbox-gate-open-{}-{}", run.id, step.id)))
            .small()
            .ghost()
            .label("Open run")
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_run(run_id.clone(), step_id.clone(), cx)))
            .into_any_element();
        v_flex()
            .p_3()
            .gap_2()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .child(div().text_xs().text_color(warning).child("Gate"))
                    .child(div().min_w_0().font_weight(FontWeight::SEMIBOLD).child(gate_title(run, step)))
                    .when_some(step.started_at.as_deref(), |row, time| row.child(div().text_xs().text_color(muted).child(resume_time::clock(time)))),
            )
            .child(div().text_sm().text_color(muted).child(step.prompt.clone()))
            .child(self.render_gate_actions(&run.id, &step.id, "inbox", Some(open), cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::{
        agent_workflow_line, badge_count, card_look, done_without_items, in_review, no_agents_text, reject_caption, result_text, review_notice, reviews_waiting,
        def_for_each_text, item_outcome_text, item_status_label, item_tone, items_done, step_items_line, running_state, step_look, RunningState, changes_newest_first, duration_text, gate_title, gates_waiting, groups, library_line, needs_text, picked_step,
        recent_line, run_time_line, running_line, runs_in_text, selected_pick, step_state_line, step_who, upsert_run, waiting_gates, Pick,
        ErrorKey, State, Tone, list_is_stacked, stacked_list_max_height, agent_choices, blank_values, build_edit, can_add_step, can_change_step,
        can_gate_before, can_resume_run, can_stop_run, run_status_label, shown_step, shows_paused, child_run_line, child_runs, def_step_what, item_worker_text, kind_field, part_of_line, step_for_each_line, step_progress_line,
        workflow_choices, form_fits, pause_command, pause_run_label, pause_step_label, step_pick_closes_form, need_choices, role_choices, values_of, FormMode, FormValues,
    };
    use crate::resume_time::parse_iso;
    use metal_protocol::{
        AgentInfo, AgentStatus, Command, RoleSummary, WorkflowEdit, RunChange, RunStatus, StartedBy, StepKind, StepRun, StepStatus, WorkflowDef, WorkflowItem, WorkflowItemStatus,
        WorkflowReview, WorkflowRun, WorkflowSource,
    };

    /// 2026-12-07T15:00:00+01:00
    fn now() -> i64 {
        parse_iso("2026-12-07T15:00:00.000+01:00").unwrap().epoch
    }

    fn at(clock: &str) -> String {
        format!("2026-12-07T{clock}:00.000+01:00")
    }

    fn step(id: &str, kind: StepKind, status: StepStatus) -> StepRun {
        StepRun {
            id: id.into(),
            title: id.to_uppercase(),
            kind,
            role: (kind == StepKind::Agent).then(|| "explorer".to_string()),
            prompt: "Do it.".into(),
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

    fn run(id: &str, number: u32, status: RunStatus, started: &str, steps: Vec<StepRun>) -> WorkflowRun {
        WorkflowRun {
            id: id.into(),
            number,
            name: "feature-build".into(),
            status,
            input: String::new(),
            started_by: StartedBy { agent_id: None, name: "You".into() },
            parent_agent_id: None,
            parent_run_id: None,
            parent_step_id: None,
            parent_item: None,
            started_at: at(started),
            ended_at: None,
            note: None,
            steps,
            changes: vec![],
            paused: false,
        }
    }

    fn def(name: &str, source: WorkflowSource, steps: usize, error: Option<&str>) -> WorkflowDef {
        let steps = (0..steps)
            .map(|i| metal_protocol::StepDef {
                id: format!("s{i}"),
                title: format!("S{i}"),
                kind: StepKind::Agent,
                role: Some("explorer".into()),
                prompt: String::new(),
                needs: vec![],
                in_worktree_of: None,
                for_each: None,
                workflow: None,
            })
            .collect();
        WorkflowDef { name: name.into(), source, description: String::new(), steps, error: error.map(str::to_string), review: None, updated_at: None, path: String::new(), layers: vec![] }
    }

    fn agent(id: &str, name: &str) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            parent_id: None,
            role: "explorer".into(),
            name: name.into(),
            status: AgentStatus::Running,
            account: "work".into(),
            model: "m".into(),
            effort: None,
            cwd: "/".into(),
            depth: 1,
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
    fn the_list_has_three_groups_and_leaves_empty_ones_out() {
        let runs = vec![
            run("w3", 3, RunStatus::Running, "14:30", vec![]),
            run("w2", 2, RunStatus::Done, "14:00", vec![]),
            run("w1", 1, RunStatus::Stopped, "13:00", vec![]),
        ];
        let library = vec![def("a", WorkflowSource::Project, 1, None)];
        let g = groups(&library, &runs);
        assert_eq!((g.running.len(), g.recent.len(), g.library.len()), (1, 2, 1));
        assert_eq!(g.recent[0].id, "w2");
        assert!(!g.is_empty());
        let only_library = groups(&library, &[]);
        assert!(only_library.running.is_empty() && only_library.recent.is_empty());
        assert!(groups(&[], &[]).is_empty());
    }

    #[test]
    fn rows_say_progress_outcome_and_source() {
        let mut gate_run = run("w1", 12, RunStatus::Running, "14:00", vec![
            step("a", StepKind::Agent, StepStatus::Done),
            step("b", StepKind::Gate, StepStatus::Gate),
            step("c", StepKind::Agent, StepStatus::Pending),
        ]);
        gate_run.started_by.name = "Leader #1".into();
        assert_eq!(running_line(&gate_run), ("Run 12 \u{b7} step 1 of 3 \u{b7} started by Leader #1".to_string(), true));
        gate_run.started_by.name = "You".into();
        gate_run.steps[1].status = StepStatus::Running;
        assert_eq!(running_line(&gate_run), ("Run 12 \u{b7} step 1 of 3 \u{b7} started by you".to_string(), false));

        let mut ended = run("w2", 2, RunStatus::Failed, "13:00", vec![]);
        ended.ended_at = Some(at("14:09"));
        assert_eq!(recent_line(&ended, now()), "Run 2 \u{b7} Failed \u{b7} 14:09");
        ended.ended_at = Some("2026-12-02T14:09:00.000+01:00".into());
        assert_eq!(recent_line(&ended, now()), "Run 2 \u{b7} Failed \u{b7} 2 Dec");

        assert_eq!(library_line(&def("a", WorkflowSource::Project, 4, None)), "This project \u{b7} 4 steps");
        assert_eq!(library_line(&def("a", WorkflowSource::Global, 1, None)), "Global \u{b7} 1 step");
        assert_eq!(library_line(&def("a", WorkflowSource::Global, 0, Some("bad"))), "Invalid file");
    }

    #[test]
    fn the_selection_follows_the_pick_and_falls_back_to_the_first_entry() {
        let runs = vec![run("w2", 2, RunStatus::Done, "14:00", vec![]), run("w1", 1, RunStatus::Running, "13:00", vec![])];
        let library = vec![def("a", WorkflowSource::Project, 1, None)];
        let g = groups(&library, &runs);
        // Running runs come first in the list, so the first entry is the running one.
        assert_eq!(selected_pick(&g, None), Some(Pick::Run("w1".into())));
        assert_eq!(selected_pick(&g, Some(&Pick::Run("w2".into()))), Some(Pick::Run("w2".into())));
        assert_eq!(selected_pick(&g, Some(&Pick::Library("a".into()))), Some(Pick::Library("a".into())));
        assert_eq!(selected_pick(&g, Some(&Pick::Run("gone".into()))), Some(Pick::Run("w1".into())));
        assert_eq!(selected_pick(&groups(&[], &[]), None), None);
    }

    #[test]
    fn step_state_lines_use_plain_words() {
        let mut s = step("a", StepKind::Agent, StepStatus::Pending);
        let line = |s: &StepRun| step_state_line(s, &[], &[]);
        assert_eq!(line(&s), "Not started");
        for (status, text) in [
            (StepStatus::Running, "Running"),
            (StepStatus::Gate, "Waiting for you"),
            (StepStatus::Done, "Done"),
            (StepStatus::Failed, "Failed"),
            (StepStatus::Skipped, "Skipped"),
            (StepStatus::Stopped, "Stopped"),
        ] {
            s.status = status;
            assert_eq!(line(&s), text);
        }
        s.status = StepStatus::Done;
        (s.started_at, s.ended_at) = (Some(at("14:00")), Some(at("14:04")));
        assert_eq!(line(&s), "Done \u{b7} 4 min");
        assert_eq!(duration_text(20), "under 1 min");
        assert_eq!(duration_text(3600), "1 h");
        assert_eq!(duration_text(3900), "1 h 5 min");
    }

    #[test]
    fn a_run_says_how_long_it_runs_or_when_it_ended() {
        let mut r = run("w1", 1, RunStatus::Running, "14:36", vec![]);
        assert_eq!(run_time_line(&r, now()), "running for 24 min");
        r.status = RunStatus::Done;
        r.ended_at = Some(at("14:50"));
        assert_eq!(run_time_line(&r, now()), "ended 14:50");
    }

    #[test]
    fn who_names_agents_and_a_gate_says_you() {
        let agents = vec![agent("a2", "Explorer #1"), agent("a3", "Explorer #2")];
        let mut s = step("a", StepKind::Agent, StepStatus::Running);
        assert_eq!(step_who(&s, &agents).as_deref(), Some("No agent yet"));
        s.agent_ids = vec!["a2".into(), "gone".into(), "a3".into()];
        assert_eq!(step_who(&s, &agents).as_deref(), Some("Explorer #1, Explorer #2"));
        let gate = step("g", StepKind::Gate, StepStatus::Gate);
        assert_eq!(step_who(&gate, &agents).as_deref(), Some("You"));
    }

    #[test]
    fn a_step_done_with_no_items_names_no_agent_and_has_no_result() {
        let mut s = step("fix", StepKind::Agent, StepStatus::Done);
        s.for_each = Some("find".into());
        s.items = Some(vec![]);
        s.result = Some("  \n".into());
        assert!(done_without_items(&s));
        assert_eq!(step_who(&s, &[]), None);
        assert_eq!(no_agents_text(&s), "None");
        assert_eq!(result_text(&s), None);
        // Still running with no items yet, or done with items: the old words.
        s.status = StepStatus::Running;
        assert_eq!((step_who(&s, &[]).as_deref(), no_agents_text(&s)), (Some("No agent yet"), "None yet"));
        s.status = StepStatus::Done;
        s.items = Some(vec![item(1, WorkflowItemStatus::Done)]);
        assert_eq!(step_who(&s, &[]).as_deref(), Some("No agent yet"));
        s.items = None;
        assert!(!done_without_items(&s));
        // A real result stays; a missing one is none.
        s.result = Some("Done.".into());
        assert_eq!(result_text(&s), Some("Done."));
        s.result = None;
        assert_eq!(result_text(&s), None);
        assert_eq!(no_agents_text(&step("g", StepKind::Gate, StepStatus::Done)), "None. A gate starts no agent.");
    }

    fn review(by: &str, is_new: bool) -> WorkflowReview {
        WorkflowReview { by: by.into(), agent_id: "a3".into(), time: at("16:10"), is_new }
    }

    fn reviewed(name: &str, is_new: bool) -> WorkflowDef {
        WorkflowDef { review: Some(review("Leader #1", is_new)), ..def(name, WorkflowSource::Project, 1, None) }
    }

    #[test]
    fn a_workflow_in_review_is_listed_first_in_the_library() {
        let library = vec![
            def("a", WorkflowSource::Project, 1, None),
            reviewed("b", true),
            def("c", WorkflowSource::Global, 1, None),
            reviewed("d", false),
        ];
        let names: Vec<&str> = groups(&library, &[]).library.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["b", "d", "a", "c"]);
        assert_eq!((in_review(&library[0]), in_review(&library[1])), (false, true));
        assert_eq!(reviews_waiting(&library), 2);
    }

    #[test]
    fn the_review_notice_and_reject_caption_follow_new_or_changed() {
        assert_eq!(review_notice(&review("Leader #1", true)), "Written by Leader #1 at 16:10. Not run yet.");
        assert_eq!(review_notice(&review("Master", false)), "Changed by Master at 16:10.");
        assert_eq!(reject_caption(&review("Master", true)), "Deletes the file");
        assert_eq!(reject_caption(&review("Master", false)), "Puts back the version before the change");
    }

    #[test]
    fn the_workflows_badge_adds_reviews_to_waiting_gates() {
        let runs = vec![run("w1", 1, RunStatus::Running, "14:00", vec![step("g", StepKind::Gate, StepStatus::Gate)])];
        let library = vec![reviewed("a", true), def("b", WorkflowSource::Project, 1, None), reviewed("c", false)];
        assert_eq!(badge_count(&library, &runs), 3);
        assert_eq!(badge_count(&library, &[]), 2);
        assert_eq!(badge_count(&[], &runs), 1);
        let mut state = State::default();
        state.apply_snapshot(library, runs);
        assert_eq!((state.badge_count(), state.gates_waiting()), (3, 1));
    }

    #[test]
    fn a_review_error_clears_when_the_workflow_leaves_review() {
        let mut state = State::default();
        state.apply_snapshot(vec![reviewed("a", true), reviewed("b", true)], vec![]);
        state.errors.insert(ErrorKey::Review("a".into()), "gone".into());
        state.errors.insert(ErrorKey::Review("b".into()), "other".into());
        state.set_workflows(vec![reviewed("a", true), def("b", WorkflowSource::Project, 1, None)]);
        assert_eq!(state.errors.keys().collect::<Vec<_>>(), [&ErrorKey::Review("a".into())]);
        state.select(Pick::Library("a".into()));
        state.select(Pick::Library("b".into()));
        assert!(state.errors.is_empty());
    }

    #[test]
    fn the_picked_step_is_the_chosen_one_else_the_running_or_gate_step_else_the_first() {
        let r = run("w1", 1, RunStatus::Running, "14:00", vec![
            step("a", StepKind::Agent, StepStatus::Done),
            step("b", StepKind::Gate, StepStatus::Gate),
            step("c", StepKind::Agent, StepStatus::Pending),
        ]);
        assert_eq!(picked_step(&r, None).unwrap().id, "b");
        assert_eq!(picked_step(&r, Some("c")).unwrap().id, "c");
        assert_eq!(picked_step(&r, Some("gone")).unwrap().id, "b");
        let finished = run("w2", 2, RunStatus::Done, "14:00", vec![step("a", StepKind::Agent, StepStatus::Done), step("b", StepKind::Agent, StepStatus::Done)]);
        assert_eq!(picked_step(&finished, None).unwrap().id, "a");
        assert!(picked_step(&run("w3", 3, RunStatus::Done, "14:00", vec![]), None).is_none());
    }

    #[test]
    fn the_detail_names_role_needs_and_worktree() {
        let mut test = step("test", StepKind::Agent, StepStatus::Pending);
        test.title = "Test".into();
        test.needs = vec!["build".into()];
        test.in_worktree_of = Some("build".into());
        let mut build = step("build", StepKind::Agent, StepStatus::Done);
        build.title = "Build".into();
        let gate = step("g", StepKind::Gate, StepStatus::Gate);
        let r = run("w1", 1, RunStatus::Running, "14:00", vec![build.clone(), test.clone(), gate.clone()]);
        assert_eq!(kind_field(&test).1, "explorer");
        assert_eq!(kind_field(&gate).1, "None (gate)");
        assert_eq!(needs_text(&r, &test), "Build");
        assert_eq!(needs_text(&r, &build), "Nothing");
        assert_eq!(runs_in_text(&r, &test).as_deref(), Some("The worktree of Build"));
        assert_eq!(runs_in_text(&r, &build), None);
    }

    #[test]
    fn cards_follow_the_legend() {
        assert_eq!((card_look(StepStatus::Running).border, card_look(StepStatus::Running).dashed), (Tone::Accent, false));
        assert_eq!((card_look(StepStatus::Gate).border, card_look(StepStatus::Gate).dashed), (Tone::Warning, true));
        assert!(card_look(StepStatus::Pending).dashed && card_look(StepStatus::Pending).dim);
        assert_eq!(card_look(StepStatus::Failed).border, Tone::Danger);
        assert!(!card_look(StepStatus::Done).dim && card_look(StepStatus::Skipped).dim && card_look(StepStatus::Stopped).dim);
    }

    #[test]
    fn pause_buttons_follow_the_run_and_the_step() {
        let mut r = run("w1", 1, RunStatus::Running, "14:00", vec![
            step("p", StepKind::Agent, StepStatus::Pending),
            step("r", StepKind::Agent, StepStatus::Running),
            step("g", StepKind::Gate, StepStatus::Gate),
            step("d", StepKind::Agent, StepStatus::Done),
            step("f", StepKind::Agent, StepStatus::Failed),
        ]);
        assert_eq!(pause_run_label(&r), Some("Pause run"));
        let labels = |r: &WorkflowRun| r.steps.iter().map(|s| pause_step_label(r, s)).collect::<Vec<_>>();
        assert_eq!(labels(&r), [Some("Pause step"), Some("Pause step"), None, None, None]);
        r.steps[0].paused = true;
        r.paused = true;
        assert_eq!(pause_run_label(&r), Some("Resume run"));
        // While the run is paused only a paused step keeps a button.
        assert_eq!(labels(&r), [Some("Resume step"), None, None, None, None]);
        // A run that is over has neither button.
        r.status = RunStatus::Stopped;
        assert_eq!(pause_run_label(&r), None);
        assert!(labels(&r).iter().all(Option::is_none));
        assert_eq!(
            pause_command("w1".into(), Some("p".into()), false),
            Command::WorkflowPause { run_id: "w1".into(), step_id: Some("p".into()) }
        );
        assert_eq!(pause_command("w1".into(), None, true), Command::WorkflowResume { run_id: "w1".into(), step_id: None });
    }

    #[test]
    fn a_paused_step_reads_paused_with_a_muted_card() {
        let with = |status: AgentStatus, id: &str| {
            let mut a = agent(id, id);
            a.status = status;
            a
        };
        // A pending step with the flag.
        let mut pending = step("p", StepKind::Agent, StepStatus::Pending);
        assert_eq!(step_state_line(&pending, &[], &[]), "Not started");
        pending.paused = true;
        let look = step_look(&pending, &[], &[]);
        assert_eq!((step_state_line(&pending, &[], &[]).as_str(), look.border, look.text, look.dashed), ("Paused", Tone::Muted, Tone::Muted, true));
        // A running step with the flag, whatever its agents do.
        let mut s = step("a", StepKind::Agent, StepStatus::Running);
        s.agent_ids = vec!["x".into(), "y".into()];
        let mixed = [with(AgentStatus::Paused, "x"), with(AgentStatus::Running, "y")];
        assert_eq!(step_state_line(&s, &mixed, &[]), "Running");
        s.paused = true;
        assert_eq!(step_state_line(&s, &mixed, &[]), "Paused");
        // Without the flag: every open agent paused (a run pause); closed ones do not count.
        s.paused = false;
        let all = [with(AgentStatus::Paused, "x"), with(AgentStatus::Paused, "y")];
        let look = step_look(&s, &all, &[]);
        assert_eq!((step_state_line(&s, &all, &[]).as_str(), look.border, look.text), ("Paused", Tone::Muted, Tone::Muted));
        let one_done = [with(AgentStatus::Paused, "x"), with(AgentStatus::Done, "y")];
        assert_eq!(running_state(&s, &one_done, &[]), RunningState::Paused);
        // No agents, or none open: not paused.
        assert_eq!(running_state(&s, &[], &[]), RunningState::Running);
        let none_open = [with(AgentStatus::Done, "x"), with(AgentStatus::Stopped, "y")];
        assert_eq!(running_state(&s, &none_open, &[]), RunningState::Running);
        // A queued agent beside a paused one is still queued.
        let queued = [with(AgentStatus::Paused, "x"), with(AgentStatus::Queued, "y")];
        assert_eq!(step_state_line(&s, &queued, &[]), "Queued");
        // Only interrupted agents: "Interrupted"; beside a running one it stays "Running".
        let stopped = [with(AgentStatus::Interrupted, "x")];
        assert_eq!(step_state_line(&s, &stopped, &[]), "Interrupted");
        let beside = [with(AgentStatus::Interrupted, "x"), with(AgentStatus::Running, "y")];
        assert_eq!(step_state_line(&s, &beside, &[]), "Running");
    }

    #[test]
    fn a_paused_run_says_so_in_its_line() {
        let mut r = run("w1", 1, RunStatus::Running, "14:00", vec![step("a", StepKind::Agent, StepStatus::Running)]);
        assert_eq!(running_line(&r).0, "Run 1 \u{b7} step 0 of 1 \u{b7} started by you");
        r.paused = true;
        assert_eq!(running_line(&r).0, "Run 1 \u{b7} step 0 of 1 \u{b7} started by you \u{b7} paused");
    }

    #[test]
    fn pause_errors_go_with_the_run_update_and_the_step_shown() {
        let mut state = State::default();
        state.runs = vec![run("w1", 1, RunStatus::Running, "14:00", vec![step("a", StepKind::Agent, StepStatus::Pending), step("b", StepKind::Agent, StepStatus::Pending)])];
        state.step = Some(("w1".into(), "a".into()));
        state.errors.insert(ErrorKey::Pause("w1".into(), None), "run".into());
        state.errors.insert(ErrorKey::Pause("w1".into(), Some("a".into())), "step".into());
        // Picking another step drops the step's error, not the run's.
        state.select_step("w1".into(), "b".into());
        assert!(!state.errors.contains_key(&ErrorKey::Pause("w1".into(), Some("a".into()))));
        assert!(state.errors.contains_key(&ErrorKey::Pause("w1".into(), None)));
        state.errors.insert(ErrorKey::Pause("w1".into(), Some("b".into())), "step".into());
        state.errors.insert(ErrorKey::Pause("w2".into(), None), "other run".into());
        // The run changing drops every pause error of that run only.
        let mut updated = state.runs[0].clone();
        updated.paused = true;
        state.upsert_run(updated);
        assert_eq!(state.errors.keys().collect::<Vec<_>>(), [&ErrorKey::Pause("w2".into(), None)]);
    }

    #[test]
    fn a_running_step_follows_the_statuses_of_its_agents() {
        let with = |status: AgentStatus, id: &str| {
            let mut a = agent(id, id);
            a.status = status;
            a
        };
        let mut s = step("a", StepKind::Agent, StepStatus::Running);
        let state = |s: &StepRun, agents: &[AgentInfo], asking: &[&str]| {
            (step_state_line(s, agents, asking), running_state(s, agents, asking), step_look(s, agents, asking))
        };
        // No agent yet: as today.
        let (line, kind, look) = state(&s, &[], &[]);
        assert_eq!((line.as_str(), kind), ("Running", RunningState::Running));
        assert_eq!((look.border, look.text), (Tone::Accent, Tone::Accent));

        s.agent_ids = vec!["q".into(), "h".into(), "n".into(), "r".into(), "gone".into()];
        let all = vec![
            with(AgentStatus::Queued, "q"),
            with(AgentStatus::Held, "h"),
            with(AgentStatus::NeedsApproval, "n"),
            with(AgentStatus::Running, "r"),
        ];
        // An approval beats held, which beats queued.
        let (line, _, look) = state(&s, &all, &[]);
        assert_eq!((line.as_str(), look.text, look.border), ("Needs you", Tone::Warning, Tone::Accent));
        let (line, _, look) = state(&s, &[all[0].clone(), all[1].clone(), all[3].clone()], &[]);
        assert_eq!((line.as_str(), look.text, look.border), ("Held", Tone::Warning, Tone::Accent));
        let (line, _, look) = state(&s, &[all[0].clone(), all[3].clone()], &[]);
        assert_eq!((line.as_str(), look.text, look.border), ("Queued", Tone::Muted, Tone::Muted));
        // An open question counts like an approval.
        let (line, _, look) = state(&s, &[all[0].clone(), all[3].clone()], &["r"]);
        assert_eq!((line.as_str(), look.text), ("Needs you", Tone::Warning));
        // Starting, running and idle agents, or agents that are not in the list: "Running".
        for status in [AgentStatus::Starting, AgentStatus::Running, AgentStatus::Idle] {
            let (line, _, look) = state(&s, &[with(status, "r")], &[]);
            assert_eq!((line.as_str(), look.border), ("Running", Tone::Accent));
        }
        assert_eq!(state(&s, &[], &[]).0, "Running");
        // Only a running step is affected.
        s.status = StepStatus::Done;
        assert_eq!(state(&s, &all, &["r"]).0, "Done");
        assert_eq!(step_look(&s, &all, &["r"]), card_look(StepStatus::Done));
    }

    #[test]
    fn gates_count_only_in_running_runs() {
        let waiting = |id: &str, status: RunStatus, step_status: StepStatus| run(id, 1, status, "14:00", vec![step("g", StepKind::Gate, step_status)]);
        let runs = vec![
            waiting("w4", RunStatus::Running, StepStatus::Gate),
            waiting("w3", RunStatus::Stopped, StepStatus::Gate),
            waiting("w2", RunStatus::Running, StepStatus::Done),
            run("w1", 1, RunStatus::Running, "14:00", vec![step("a", StepKind::Agent, StepStatus::Gate), step("g", StepKind::Gate, StepStatus::Gate)]),
        ];
        assert_eq!(gates_waiting(&runs), 2);
        assert_eq!(gates_waiting(&[]), 0);
        let gates = waiting_gates(&runs);
        assert_eq!((gates[0].0.id.as_str(), gates[1].1.id.as_str()), ("w4", "g"));
        assert_eq!(gate_title(gates[0].0, gates[0].1), "feature-build \u{b7} run 1: G");
    }

    #[test]
    fn an_interrupted_run_is_listed_with_the_running_ones_and_offers_resume_and_stop() {
        let mut r = run("w1", 1, RunStatus::Interrupted, "14:00", vec![
            step("a", StepKind::Agent, StepStatus::Running),
            step("g", StepKind::Gate, StepStatus::Gate),
            step("p", StepKind::Agent, StepStatus::Pending),
        ]);
        let runs = vec![r.clone(), run("w0", 0, RunStatus::Done, "13:00", vec![])];
        let g = groups(&[], &runs);
        assert_eq!((g.running.len(), g.recent.len()), (1, 1));
        assert_eq!(g.running[0].id, "w1");
        // Its gate shows as waiting in the run, but neither counts nor goes to the Inbox.
        assert_eq!(gates_waiting(&runs), 0);
        assert!(waiting_gates(&runs).is_empty());
        let (line, waiting) = running_line(&r);
        assert!(line.ends_with("interrupted") && !waiting, "{line}");
        assert_eq!(run_status_label(RunStatus::Interrupted), "Interrupted");
        assert_eq!(child_run_line(&r), "feature-build \u{b7} run 1 \u{b7} interrupted");
        assert!(can_resume_run(&r) && can_stop_run(&r));
        assert!(!can_resume_run(&run("w2", 2, RunStatus::Running, "14:00", vec![])));
        // No pause, no step buttons, no editing.
        assert_eq!(pause_run_label(&r), None);
        assert_eq!(pause_step_label(&r, &r.steps[0]), None);
        assert!(!can_add_step(&r) && !can_change_step(&r, &r.steps[2]) && !can_gate_before(&r, &r.steps[2]));
        assert!(!shows_paused(&{ r.paused = true; r.clone() }));
        assert_eq!(run_time_line(&r, now()), "started 14:00");
        // The request behind "Resume run".
        assert_eq!(pause_command("w1".into(), None, true), Command::WorkflowResume { run_id: "w1".into(), step_id: None });
    }

    #[test]
    fn an_updated_run_replaces_its_old_self_and_a_new_one_goes_by_start_time() {
        let mut state = State::default();
        state.apply_snapshot(vec![], vec![run("w2", 2, RunStatus::Running, "14:00", vec![]), run("w1", 1, RunStatus::Done, "13:00", vec![])]);
        state.upsert_run(run("w3", 3, RunStatus::Running, "14:30", vec![]));
        let ids = |s: &State| s.runs().iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&state), ["w3", "w2", "w1"]);
        let mut changed = run("w2", 2, RunStatus::Done, "14:00", vec![]);
        changed.note = Some("Stopped by you".into());
        state.upsert_run(changed);
        assert_eq!(ids(&state), ["w3", "w2", "w1"]);
        assert_eq!(state.runs()[1].status, RunStatus::Done);
        state.upsert_run(run("w0", 0, RunStatus::Done, "12:00", vec![]));
        assert_eq!(ids(&state), ["w3", "w2", "w1", "w0"]);
        let mut runs = Vec::new();
        upsert_run(&mut runs, run("a", 1, RunStatus::Done, "14:00", vec![]));
        upsert_run(&mut runs, run("b", 2, RunStatus::Done, "14:00", vec![]));
        assert_eq!(runs[0].id, "b");
        assert!(state.has_running());
        assert_eq!(state.gates_waiting(), 0);
    }

    #[test]
    fn the_log_reads_newest_first() {
        let mut r = run("w1", 1, RunStatus::Running, "14:00", vec![]);
        r.changes = vec![
            RunChange { time: at("14:00"), text: "started".into() },
            RunChange { time: at("14:04"), text: "Explore finished".into() },
        ];
        let texts: Vec<&str> = changes_newest_first(&r).iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["Explore finished", "started"]);
    }

    #[test]
    fn an_agent_on_a_workflow_says_which() {
        let mut build = step("build", StepKind::Agent, StepStatus::Running);
        build.title = "Build".into();
        let runs = vec![run("w1", 7, RunStatus::Running, "14:00", vec![build])];
        let mut a = agent("a2", "Developer #1");
        assert_eq!(agent_workflow_line(&a, &runs), None);
        a.workflow_run = Some("w1".into());
        a.workflow_step = Some("build".into());
        assert_eq!(agent_workflow_line(&a, &runs).as_deref(), Some("Workflow: feature-build \u{b7} run 7 \u{b7} step Build"));
        a.workflow_run = Some("gone".into());
        assert_eq!(agent_workflow_line(&a, &runs), None);
    }

    fn item(index: u32, status: WorkflowItemStatus) -> WorkflowItem {
        WorkflowItem { index, text: format!("file{index}.py"), status, agent_id: None, run_id: None, result: None, note: None }
    }

    /// Find (done) then Fix, which runs once per item of Find.
    fn for_each_run(items: Option<Vec<WorkflowItem>>) -> WorkflowRun {
        let mut find = step("find", StepKind::Agent, StepStatus::Done);
        find.title = "Find files".into();
        let mut fix = step("fix", StepKind::Agent, StepStatus::Running);
        fix.for_each = Some("find".into());
        fix.items = items;
        run("w2", 2, RunStatus::Running, "14:00", vec![find, fix])
    }

    #[test]
    fn a_for_each_step_says_where_its_items_come_from() {
        let mut d = def("fix-each", WorkflowSource::Project, 2, None);
        d.steps[0].title = "Find files".into();
        d.steps[1].for_each = Some("s0".into());
        assert_eq!(def_for_each_text(&d, &d.steps[0]), None);
        assert_eq!(def_for_each_text(&d, &d.steps[1]).as_deref(), Some("For each item from Find files"));
        // A source that is not in the file shows its id.
        d.steps[1].for_each = Some("gone".into());
        assert_eq!(def_for_each_text(&d, &d.steps[1]).as_deref(), Some("For each item from gone"));
    }

    #[test]
    fn a_for_each_card_counts_its_items() {
        // Before it has items: where they come from.
        let r = for_each_run(None);
        assert_eq!(step_items_line(&r, &r.steps[0]), None);
        assert_eq!(step_items_line(&r, &r.steps[1]).as_deref(), Some("For each item from Find files"));
        assert_eq!(items_done(&r.steps[1]), None);
        // With items: how many are done.
        let r = for_each_run(Some(vec![
            item(1, WorkflowItemStatus::Done),
            item(2, WorkflowItemStatus::Running),
            item(3, WorkflowItemStatus::Failed),
            item(4, WorkflowItemStatus::Done),
        ]));
        assert_eq!(items_done(&r.steps[1]), Some((2, 4)));
        assert_eq!(step_items_line(&r, &r.steps[1]).as_deref(), Some("2 of 4 items done"));
        // No items at all.
        let r = for_each_run(Some(vec![]));
        assert_eq!(step_items_line(&r, &r.steps[1]).as_deref(), Some("No items"));
    }

    #[test]
    fn an_item_tag_looks_like_the_step_in_that_state() {
        assert_eq!(item_tone(WorkflowItemStatus::Running), Tone::Accent);
        assert_eq!(item_tone(WorkflowItemStatus::Failed), Tone::Danger);
        for status in [WorkflowItemStatus::Pending, WorkflowItemStatus::Done, WorkflowItemStatus::Stopped] {
            assert_eq!(item_tone(status), Tone::Muted);
        }
        assert_eq!(item_status_label(WorkflowItemStatus::Pending), "Pending");
        assert_eq!(item_status_label(WorkflowItemStatus::Stopped), "Stopped");
    }

    #[test]
    fn an_item_shows_its_result_or_its_note_when_it_failed() {
        let mut i = item(1, WorkflowItemStatus::Done);
        assert_eq!(item_outcome_text(&i), None);
        i.result = Some("Removed two unused imports.".into());
        assert_eq!(item_outcome_text(&i), Some("Removed two unused imports."));
        let mut failed = item(2, WorkflowItemStatus::Failed);
        failed.note = Some("Developer #3 failed".into());
        failed.result = Some("partial".into());
        assert_eq!(item_outcome_text(&failed), Some("Developer #3 failed"));
        failed.note = Some("  ".into());
        assert_eq!(item_outcome_text(&failed), Some("partial"));
        let mut running = item(3, WorkflowItemStatus::Running);
        running.note = Some("note".into());
        assert_eq!(item_outcome_text(&running), Some("note"));
    }

    #[test]
    fn a_running_for_each_step_follows_all_its_item_agents() {
        let with = |status: AgentStatus, id: &str| {
            let mut a = agent(id, id);
            a.status = status;
            a
        };
        let mut r = for_each_run(Some(vec![
            item(1, WorkflowItemStatus::Running),
            item(2, WorkflowItemStatus::Running),
            item(3, WorkflowItemStatus::Running),
        ]));
        r.steps[1].agent_ids = vec!["a3".into(), "a4".into(), "a5".into()];
        let agents = vec![with(AgentStatus::Running, "a3"), with(AgentStatus::Queued, "a4"), with(AgentStatus::Running, "a5")];
        assert_eq!(running_state(&r.steps[1], &agents, &[]), RunningState::Queued);
        let agents = vec![with(AgentStatus::Running, "a3"), with(AgentStatus::Queued, "a4"), with(AgentStatus::NeedsApproval, "a5")];
        assert_eq!(step_state_line(&r.steps[1], &agents, &[]), "Needs you");
        assert_eq!(running_state(&r.steps[1], &agents, &["a4"]), RunningState::NeedsYou);
    }

    #[test]
    fn an_item_agent_says_which_item_it_works_on() {
        let mut r = for_each_run(Some(vec![item(1, WorkflowItemStatus::Running), item(2, WorkflowItemStatus::Running), item(3, WorkflowItemStatus::Pending)]));
        r.steps[1].title = "Fix one file".into();
        let mut a = agent("a4", "Developer #2");
        a.workflow_run = Some("w2".into());
        a.workflow_step = Some("fix".into());
        a.workflow_item = Some(2);
        let runs = vec![r];
        assert_eq!(
            agent_workflow_line(&a, &runs).as_deref(),
            Some("Workflow: feature-build \u{b7} run 2 \u{b7} step Fix one file \u{b7} item 2 of 3")
        );
        // Items not known: no "of".
        let mut r = runs[0].clone();
        r.steps[1].items = None;
        assert_eq!(
            agent_workflow_line(&a, &[r]).as_deref(),
            Some("Workflow: feature-build \u{b7} run 2 \u{b7} step Fix one file \u{b7} item 2")
        );
    }

    fn state_with_errors() -> State {
        let mut state = State::default();
        state.apply_snapshot(
            vec![def("a", WorkflowSource::Project, 1, None), def("b", WorkflowSource::Project, 1, None)],
            vec![
                run("w2", 2, RunStatus::Running, "14:30", vec![step("g", StepKind::Gate, StepStatus::Gate), step("x", StepKind::Agent, StepStatus::Pending)]),
                run("w1", 1, RunStatus::Running, "14:00", vec![step("g", StepKind::Gate, StepStatus::Gate)]),
            ],
        );
        state.errors.insert(ErrorKey::Start("a".into()), "start".into());
        state.errors.insert(ErrorKey::Stop("w2".into()), "stop".into());
        state.errors.insert(ErrorKey::Gate("w2".into(), "g".into()), "gate".into());
        state.errors.insert(ErrorKey::Gate("w1".into(), "g".into()), "gate1".into());
        state
    }

    #[test]
    fn choosing_another_entry_clears_errors_but_the_same_one_keeps_them() {
        let mut state = state_with_errors();
        // The first entry is shown when nothing is chosen.
        state.select(Pick::Run("w2".into()));
        assert_eq!(state.errors.len(), 4);
        state.select(Pick::Library("a".into()));
        assert!(state.errors.is_empty());
    }

    #[test]
    fn editing_a_box_clears_only_its_error() {
        let mut state = state_with_errors();
        state.input_edited("b");
        assert_eq!(state.errors.len(), 4);
        state.input_edited("a");
        assert!(!state.errors.contains_key(&ErrorKey::Start("a".into())));
        state.note_edited("w2", "g");
        assert!(!state.errors.contains_key(&ErrorKey::Gate("w2".into(), "g".into())));
        assert_eq!(state.errors.len(), 2);
    }

    #[test]
    fn an_update_of_a_run_clears_its_stop_and_gate_errors_only() {
        let mut state = state_with_errors();
        state.upsert_run(run("w2", 2, RunStatus::Running, "14:30", vec![step("g", StepKind::Gate, StepStatus::Gate)]));
        let mut left: Vec<&ErrorKey> = state.errors.keys().collect();
        left.sort_by_key(|k| format!("{k:?}"));
        assert_eq!(left, [&ErrorKey::Gate("w1".into(), "g".into()), &ErrorKey::Start("a".into())]);
    }

    #[test]
    fn choosing_another_step_clears_the_gate_errors_of_that_run() {
        let mut state = state_with_errors();
        // The gate is the step shown by default: choosing it again changes nothing.
        state.select_step("w2".into(), "g".into());
        assert_eq!(state.errors.len(), 4);
        state.select_step("w2".into(), "x".into());
        assert!(!state.errors.contains_key(&ErrorKey::Gate("w2".into(), "g".into())));
        assert!(state.errors.contains_key(&ErrorKey::Gate("w1".into(), "g".into())));
        state.clear_errors();
        assert!(state.errors.is_empty());
    }

    #[test]
    fn the_list_stacks_above_the_detail_in_a_narrow_window_and_is_capped() {
        assert!(list_is_stacked(1000.));
        assert!(list_is_stacked(1087.));
        assert!(!list_is_stacked(1100.));
        assert!(!list_is_stacked(1360.));
        // A third of the pane, never under the minimum.
        assert_eq!(stacked_list_max_height(860.), 740. / 3.);
        assert_eq!(stacked_list_max_height(600.), 160.);
        assert_eq!(stacked_list_max_height(300.), 140.);
    }

    fn role(name: &str) -> RoleSummary {
        RoleSummary {
            name: name.into(),
            title: name.to_uppercase(),
            model: "m".into(),
            effort: None,
            account: "work".into(),
            source: "global".into(),
            can_spawn: vec![],
            ..RoleSummary::default()
        }
    }

    fn edit_run() -> WorkflowRun {
        let mut each = step("each", StepKind::Agent, StepStatus::Pending);
        each.for_each = Some("explore".into());
        run(
            "w1",
            1,
            RunStatus::Running,
            "14:00",
            vec![
                step("explore", StepKind::Agent, StepStatus::Done),
                step("approve", StepKind::Gate, StepStatus::Gate),
                each,
                step("build", StepKind::Agent, StepStatus::Pending),
            ],
        )
    }

    #[test]
    fn a_new_form_starts_as_an_agent_step_with_the_first_role() {
        let values = blank_values(&[role("planner"), role("tester")]);
        assert_eq!(values, FormValues { kind: StepKind::Agent, role: Some("planner".into()), needs: vec![], for_each: None, worktree: None, workflow: None });
        assert_eq!(blank_values(&[]).role, None);
    }

    #[test]
    fn an_edit_form_starts_with_the_values_of_the_step() {
        let mut s = step("build", StepKind::Agent, StepStatus::Pending);
        s.needs = vec!["explore".into()];
        s.in_worktree_of = Some("explore".into());
        let values = values_of(&s);
        assert_eq!(values.role.as_deref(), Some("explorer"));
        assert_eq!((values.needs, values.worktree.as_deref(), values.for_each), (vec!["explore".to_string()], Some("explore"), None));
    }

    #[test]
    fn the_form_builds_an_add_request_with_no_id() {
        let mut values = blank_values(&[role("reviewer")]);
        values.toggle_need("build");
        values.worktree = Some("build".into());
        let WorkflowEdit::Add { step } = build_edit(&FormMode::Add, "  Review ", " Review the change.\n", &values) else { panic!("not add") };
        assert_eq!((step.id, step.title.as_str(), step.prompt.as_str()), (None, "Review", "Review the change."));
        assert_eq!((step.kind, step.role.as_deref(), step.needs), (StepKind::Agent, Some("reviewer"), vec!["build".to_string()]));
        assert_eq!((step.in_worktree_of.as_deref(), step.for_each), (Some("build"), None));
    }

    #[test]
    fn the_form_builds_an_update_request_for_the_step_being_edited() {
        let values = blank_values(&[role("tester")]);
        let edit = build_edit(&FormMode::Edit("test".into()), "Test", "Run it.", &values);
        assert!(matches!(&edit, WorkflowEdit::Update { step_id, step } if step_id == "test" && step.id.is_none() && step.title == "Test"));
    }

    #[test]
    fn a_gate_carries_no_role_worktree_or_repeat() {
        let mut values = blank_values(&[role("tester")]);
        values.kind = StepKind::Gate;
        values.worktree = Some("build".into());
        values.for_each = Some("explore".into());
        let WorkflowEdit::Add { step } = build_edit(&FormMode::Add, "Approve", "Go on?", &values) else { panic!("not add") };
        assert_eq!((step.kind, step.role, step.in_worktree_of, step.for_each), (StepKind::Gate, None, None, None));
        assert!(step.needs.is_empty());
    }

    #[test]
    fn the_step_to_repeat_over_is_always_needed() {
        let mut values = blank_values(&[role("tester")]);
        values.toggle_need("build");
        values.choose_for_each(Some("explore"));
        assert_eq!(values.needs, ["build", "explore"]);
        // Already needed: not added twice.
        values.choose_for_each(Some("explore"));
        assert_eq!(values.needs, ["build", "explore"]);
        // A request built from values that lack it still has it.
        values.needs.clear();
        let WorkflowEdit::Add { step } = build_edit(&FormMode::Add, "Each", "Do it.", &values) else { panic!("not add") };
        assert_eq!(step.needs, ["explore"]);
        values.choose_for_each(None);
        assert_eq!(values.for_each, None);
        values.toggle_need("explore");
        assert_eq!(values.needs, ["explore"]);
        values.toggle_need("explore");
        assert!(values.needs.is_empty());
    }

    #[test]
    fn the_pickers_offer_the_right_steps() {
        let run = edit_run();
        let ids = |steps: Vec<&StepRun>| steps.into_iter().map(|s| s.id.clone()).collect::<Vec<_>>();
        // Needs: every other step.
        assert_eq!(ids(need_choices(&run.steps, None)), ["explore", "approve", "each", "build"]);
        assert_eq!(ids(need_choices(&run.steps, Some("build"))), ["explore", "approve", "each"]);
        // Repeat and worktree: agent steps without for_each, not the edited step.
        assert_eq!(ids(agent_choices(&run.steps, None)), ["explore", "build"]);
        assert_eq!(ids(agent_choices(&run.steps, Some("build"))), ["explore"]);
        // Roles: the list, plus the step's own role when the list lacks it.
        let roles = [role("planner"), role("tester")];
        assert_eq!(role_choices(&roles, Some("tester")), ["planner", "tester"]);
        assert_eq!(role_choices(&roles, Some("old")), ["planner", "tester", "old"]);
        assert_eq!(role_choices(&[], None), Vec::<String>::new());
    }

    #[test]
    fn the_edit_buttons_follow_the_run_and_the_step() {
        let run = edit_run();
        let (done, gate, each, build) = (&run.steps[0], &run.steps[1], &run.steps[2], &run.steps[3]);
        assert!(can_add_step(&run));
        // Only a step that has not started can be changed.
        assert!(!can_change_step(&run, done) && !can_change_step(&run, gate));
        assert!(can_change_step(&run, each) && can_change_step(&run, build));
        assert!(can_gate_before(&run, build));
        // A pending gate can be edited and removed, but gets no gate before it.
        let pending_gate = step("g", StepKind::Gate, StepStatus::Pending);
        assert!(can_change_step(&run, &pending_gate) && !can_gate_before(&run, &pending_gate));
        // A run that is over offers nothing.
        let mut over = run.clone();
        over.status = RunStatus::Done;
        assert!(!can_add_step(&over) && !can_change_step(&over, build) && !can_gate_before(&over, build));
    }

    #[test]
    fn a_form_closes_when_its_step_starts_or_the_run_ends() {
        let mut run = edit_run();
        let edit = FormMode::Edit("build".into());
        assert!(form_fits(&run, &FormMode::Add) && form_fits(&run, &edit));
        assert!(!form_fits(&run, &FormMode::Edit("explore".into())));
        assert!(!form_fits(&run, &FormMode::Edit("gone".into())));
        run.steps[3].status = StepStatus::Running;
        assert!(!form_fits(&run, &edit) && form_fits(&run, &FormMode::Add));
        run.status = RunStatus::Stopped;
        assert!(!form_fits(&run, &FormMode::Add));
    }

    #[test]
    fn picking_a_step_of_the_run_closes_its_form() {
        assert!(step_pick_closes_form(Some("w1"), "w1"));
        assert!(!step_pick_closes_form(Some("w1"), "w2"));
        assert!(!step_pick_closes_form(None, "w1"));
    }

    #[test]
    fn step_edit_errors_clear_when_the_run_changes_or_another_step_is_picked() {
        let mut state = state_with_errors();
        state.errors.insert(ErrorKey::StepEdit("w2".into(), "x".into()), "no".into());
        state.errors.insert(ErrorKey::Form("w2".into()), "form".into());
        state.select_step("w2".into(), "x".into());
        assert!(!state.errors.contains_key(&ErrorKey::StepEdit("w2".into(), "x".into())));
        state.errors.insert(ErrorKey::StepEdit("w2".into(), "x".into()), "no".into());
        state.upsert_run(run("w2", 2, RunStatus::Running, "14:30", vec![step("g", StepKind::Gate, StepStatus::Gate)]));
        assert!(!state.errors.contains_key(&ErrorKey::StepEdit("w2".into(), "x".into())));
        // The form's own error stays until the form changes.
        assert!(state.errors.contains_key(&ErrorKey::Form("w2".into())));
    }
    // ---- sub-workflows -------------------------------------------------------------

    fn child(id: &str, number: u32, name: &str, status: RunStatus, started: &str, parent: &str, step_id: &str, item: Option<u32>) -> WorkflowRun {
        let mut r = run(id, number, status, started, vec![step("build", StepKind::Agent, StepStatus::Done), step("test", StepKind::Agent, StepStatus::Running)]);
        r.name = name.into();
        (r.parent_run_id, r.parent_step_id, r.parent_item) = (Some(parent.into()), Some(step_id.into()), item);
        r
    }

    fn workflow_step(id: &str, name: &str, status: StepStatus) -> StepRun {
        let mut s = step(id, StepKind::Workflow, status);
        s.title = "Fix one file".into();
        s.workflow = Some(name.into());
        s
    }

    /// fix-all (w3) with a for_each workflow step "fix" whose children are w4 (item 1) and w5 (item 2).
    fn parent_and_children() -> Vec<WorkflowRun> {
        let mut find = step("find", StepKind::Agent, StepStatus::Done);
        find.title = "Find files".into();
        let mut fix = workflow_step("fix", "fix-one", StepStatus::Running);
        fix.for_each = Some("find".into());
        fix.items = Some(vec![
            WorkflowItem { run_id: Some("w4".into()), ..item(1, WorkflowItemStatus::Done) },
            WorkflowItem { run_id: Some("w5".into()), ..item(2, WorkflowItemStatus::Running) },
        ]);
        fix.child_run_ids = vec!["w4".into(), "w5".into()];
        let mut parent = run("w3", 3, RunStatus::Running, "14:00", vec![find, fix]);
        parent.name = "fix-all".into();
        // Newest first, as the list keeps them.
        vec![
            child("w5", 5, "fix-one", RunStatus::Running, "14:02", "w3", "fix", Some(2)),
            child("w4", 4, "fix-one", RunStatus::Done, "14:02", "w3", "fix", Some(1)),
            parent,
        ]
    }

    #[test]
    fn a_child_run_is_listed_under_its_parent_and_not_as_a_row_of_its_own() {
        let runs = parent_and_children();
        let g = groups(&[], &runs);
        assert_eq!(g.running.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["w3"]);
        assert!(g.recent.is_empty());
        // By item, whatever the order of the list.
        assert_eq!(g.descendants("w3").iter().map(|(d, r)| (*d, r.id.as_str())).collect::<Vec<_>>(), [(1, "w4"), (1, "w5")]);
        assert!(g.descendants("w4").is_empty());
    }

    #[test]
    fn a_child_stays_under_a_parent_that_is_recent_and_nests_deeper() {
        let mut runs = parent_and_children();
        runs[2].status = RunStatus::Done;
        runs[0].status = RunStatus::Done;
        let mut grand = child("w6", 6, "lint", RunStatus::Running, "14:03", "w5", "build", None);
        grand.name = "lint".into();
        runs.insert(0, grand);
        let g = groups(&[], &runs);
        assert_eq!((g.running.len(), g.recent.len()), (0, 1));
        assert_eq!(g.descendants("w3").iter().map(|(d, r)| (*d, r.id.as_str())).collect::<Vec<_>>(), [(1, "w4"), (1, "w5"), (2, "w6")]);
    }

    #[test]
    fn a_child_whose_parent_is_not_in_the_list_is_a_run_of_its_own() {
        let runs = parent_and_children();
        let g = groups(&[], &runs[..2]);
        assert_eq!(g.running.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["w5"]);
        assert_eq!(g.recent.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["w4"]);
    }

    #[test]
    fn a_child_run_can_be_picked_and_keeps_the_pick() {
        let runs = parent_and_children();
        let g = groups(&[], &runs);
        let pick = Pick::Run("w5".into());
        assert_eq!(selected_pick(&g, Some(&pick)), Some(pick));
        // The default is the first top-level run, not a child.
        assert_eq!(selected_pick(&g, None), Some(Pick::Run("w3".into())));
    }

    #[test]
    fn a_child_row_says_name_run_and_status_and_the_item_of_a_for_each_child() {
        let runs = parent_and_children();
        assert_eq!(child_run_line(&runs[0]), "item 2 \u{b7} fix-one \u{b7} run 5 \u{b7} running");
        assert_eq!(child_run_line(&runs[1]), "item 1 \u{b7} fix-one \u{b7} run 4 \u{b7} done");
        let mut plain = runs[1].clone();
        plain.parent_item = None;
        plain.status = RunStatus::Failed;
        assert_eq!(child_run_line(&plain), "fix-one \u{b7} run 4 \u{b7} failed");
        plain.status = RunStatus::Running;
        plain.paused = true;
        assert_eq!(child_run_line(&plain), "fix-one \u{b7} run 4 \u{b7} paused");
    }

    #[test]
    fn a_child_run_says_which_step_of_which_run_it_is_part_of() {
        let runs = parent_and_children();
        assert_eq!(part_of_line(&runs[0], &runs).as_deref(), Some("Part of fix-all \u{b7} run 3 \u{b7} step Fix one file \u{b7} item 2"));
        let mut plain = runs[0].clone();
        plain.parent_item = None;
        assert_eq!(part_of_line(&plain, &runs).as_deref(), Some("Part of fix-all \u{b7} run 3 \u{b7} step Fix one file"));
        assert_eq!(part_of_line(&runs[2], &runs), None);
        // A parent that is not in the list says nothing.
        assert_eq!(part_of_line(&runs[0], &runs[..2]), None);
    }

    #[test]
    fn a_workflow_step_says_which_workflow_it_runs() {
        let s = workflow_step("fix", "fix-one", StepStatus::Pending);
        assert_eq!(step_who(&s, &[]).as_deref(), Some("Runs workflow fix-one"));
        assert_eq!(kind_field(&s), ("Workflow", "fix-one".to_string()));
        assert_eq!(kind_field(&step("a", StepKind::Agent, StepStatus::Pending)), ("Role", "explorer".to_string()));
        assert_eq!(kind_field(&step("g", StepKind::Gate, StepStatus::Pending)), ("Role", "None (gate)".to_string()));
        assert_eq!(no_agents_text(&s), "None. The agents work in its child runs.");
        let mut d = def("fix-all", WorkflowSource::Project, 2, None);
        d.steps[1].kind = StepKind::Workflow;
        d.steps[1].role = None;
        d.steps[1].workflow = Some("fix-one".into());
        assert_eq!(def_step_what(&d.steps[0]), "explorer");
        assert_eq!(def_step_what(&d.steps[1]), "Runs workflow fix-one");
        d.steps[1].kind = StepKind::Gate;
        assert_eq!(def_step_what(&d.steps[1]), "Gate \u{b7} you");
    }

    #[test]
    fn a_workflow_step_card_shows_the_progress_of_its_child() {
        let mut runs = parent_and_children();
        // A plain step: "step 1 of 2" from the child.
        let mut plain = workflow_step("one", "fix-one", StepStatus::Running);
        assert_eq!(step_progress_line(&runs[2], &plain, &runs), None);
        plain.child_run_ids = vec!["w5".into()];
        assert_eq!(step_progress_line(&runs[2], &plain, &runs).as_deref(), Some("step 1 of 2"));
        assert_eq!(step_for_each_line(&runs[2], &plain), None);
        // A for_each step: the items, and where they come from.
        let fix = runs[2].steps[1].clone();
        assert_eq!(step_progress_line(&runs[2], &fix, &runs).as_deref(), Some("1 of 2 items done"));
        assert_eq!(step_for_each_line(&runs[2], &fix).as_deref(), Some("For each item from Find files"));
        runs[2].steps[1].items = None;
        assert_eq!(step_progress_line(&runs[2], &runs[2].steps[1], &runs), None);
        // Agent steps keep their lines.
        assert_eq!(step_for_each_line(&runs[2], &runs[2].steps[0]), None);
        let r = for_each_run(None);
        assert_eq!(step_progress_line(&r, &r.steps[1], &[]).as_deref(), Some("For each item from Find files"));
    }

    #[test]
    fn the_detail_lists_the_child_runs_in_the_order_of_the_step() {
        let runs = parent_and_children();
        let ids: Vec<&str> = child_runs(&runs[2].steps[1], &runs).iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["w4", "w5"]);
        let mut gone = runs[2].steps[1].clone();
        gone.child_run_ids.push("w9".into());
        assert_eq!(child_runs(&gone, &runs).len(), 2);
    }

    #[test]
    fn an_item_shows_its_agent_or_its_run() {
        let runs = parent_and_children();
        let agents = [agent("a2", "Developer #1")];
        let by_agent = WorkflowItem { agent_id: Some("a2".into()), ..item(1, WorkflowItemStatus::Done) };
        assert_eq!(item_worker_text(&by_agent, &agents, &runs).as_deref(), Some("Developer #1"));
        let by_run = WorkflowItem { run_id: Some("w5".into()), ..item(2, WorkflowItemStatus::Running) };
        assert_eq!(item_worker_text(&by_run, &agents, &runs).as_deref(), Some("Run 5"));
        let unknown = WorkflowItem { run_id: Some("w9".into()), ..item(3, WorkflowItemStatus::Pending) };
        assert_eq!(item_worker_text(&unknown, &agents, &runs).as_deref(), Some("Run w9"));
        assert_eq!(item_worker_text(&item(4, WorkflowItemStatus::Pending), &agents, &runs), None);
    }

    #[test]
    fn the_workflow_row_offers_the_valid_workflows_but_not_the_runs_own() {
        let library = [
            def("feature-build", WorkflowSource::Project, 2, None),
            def("fix-one", WorkflowSource::Project, 1, None),
            def("broken", WorkflowSource::Global, 0, Some("steps[0]: bad")),
            def("docs-refresh", WorkflowSource::Global, 1, None),
        ];
        let r = run("w1", 1, RunStatus::Running, "14:00", vec![]);
        assert_eq!(workflow_choices(&library, &r.name, None), ["fix-one", "docs-refresh"]);
        // The step's own choice stays, even when it is no longer valid.
        assert_eq!(workflow_choices(&library, &r.name, Some("broken")), ["fix-one", "docs-refresh", "broken"]);
        assert_eq!(workflow_choices(&library, &r.name, Some("fix-one")), ["fix-one", "docs-refresh"]);
    }

    #[test]
    fn a_workflow_step_carries_its_workflow_and_repeat_but_no_role_or_worktree() {
        let mut values = blank_values(&[role("tester")]);
        values.kind = StepKind::Workflow;
        values.workflow = Some("fix-one".into());
        values.worktree = Some("build".into());
        values.choose_for_each(Some("explore"));
        let WorkflowEdit::Add { step } = build_edit(&FormMode::Add, "Fix", "", &values) else { panic!("not add") };
        assert_eq!((step.kind, step.role, step.in_worktree_of), (StepKind::Workflow, None, None));
        assert_eq!((step.workflow.as_deref(), step.for_each.as_deref(), step.needs), (Some("fix-one"), Some("explore"), vec!["explore".to_string()]));
        // The workflow is dropped from an agent or a gate.
        values.kind = StepKind::Gate;
        let WorkflowEdit::Add { step } = build_edit(&FormMode::Add, "Approve", "", &values) else { panic!("not add") };
        assert_eq!((step.workflow, step.for_each), (None, None));
        values.kind = StepKind::Agent;
        let WorkflowEdit::Add { step } = build_edit(&FormMode::Add, "Do", "", &values) else { panic!("not add") };
        assert_eq!(step.workflow, None);
    }

    #[test]
    fn a_pending_workflow_step_edits_with_its_values_and_offers_gate_and_pause() {
        let mut s = workflow_step("fix", "fix-one", StepStatus::Pending);
        s.for_each = Some("find".into());
        let values = values_of(&s);
        assert_eq!((values.kind, values.role, values.workflow.as_deref(), values.for_each.as_deref()), (StepKind::Workflow, None, Some("fix-one"), Some("find")));
        let r = run("w1", 1, RunStatus::Running, "14:00", vec![s.clone()]);
        assert!(can_change_step(&r, &s) && can_gate_before(&r, &s));
        assert_eq!(pause_step_label(&r, &s), Some("Pause step"));
        let mut running = s;
        running.status = StepStatus::Running;
        assert_eq!(pause_step_label(&r, &running), Some("Pause step"));
        assert!(!can_change_step(&r, &running));
        let mut paused_run = r.clone();
        paused_run.paused = true;
        assert_eq!(pause_step_label(&paused_run, &running), None);
    }
    #[test]
    fn a_workflow_step_with_only_paused_open_children_shows_as_paused() {
        let mut runs = parent_and_children();
        let fix = runs[2].steps[1].clone();
        // w4 is done, w5 runs and is not paused.
        assert!(!shown_step(&fix, &runs).paused);
        assert_eq!(step_state_line(&shown_step(&fix, &runs), &[], &[]), "Running");
        // Every open child is paused: the done one does not count.
        runs[0].paused = true;
        let shown = shown_step(&fix, &runs);
        assert!(shown.paused);
        assert_eq!(step_state_line(&shown, &[], &[]), "Paused");
        assert_eq!((step_look(&shown, &[], &[]).border, step_look(&shown, &[], &[]).text), (Tone::Muted, Tone::Muted));
        // One open child that is not paused: the step runs.
        runs[1].status = RunStatus::Running;
        assert!(!shown_step(&fix, &runs).paused);
        // No child in the list, a finished step and an agent step are shown as they are.
        runs[1].status = RunStatus::Done;
        let mut none = fix.clone();
        none.child_run_ids.clear();
        assert!(!shown_step(&none, &runs).paused);
        let mut done = fix;
        done.status = StepStatus::Done;
        assert!(!shown_step(&done, &runs).paused);
        assert!(!shown_step(&step("a", StepKind::Agent, StepStatus::Running), &runs).paused);
    }

    #[test]
    fn a_paused_run_shows_the_paused_tag_in_place_of_its_status() {
        let mut r = run("w1", 1, RunStatus::Running, "14:00", vec![]);
        assert!(!shows_paused(&r));
        r.paused = true;
        assert!(shows_paused(&r));
        r.status = RunStatus::Stopped;
        assert!(!shows_paused(&r));
    }
}
