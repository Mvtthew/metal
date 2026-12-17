//! The Workflows screen: the library of workflow files, the runs, and what the user can do about a
//! run (start, stop, approve or reject a gate) and on a workflow an agent wrote (approve or reject
//! it). The files themselves are edited outside the app.
//! The pure parts come first and are unit tested.

use std::collections::HashMap;

use super::shell::{duration_label, time_label};
use super::*;
use crate::ui::glyph::Status as Glyph;
use gpui_kit::component::input::TextareaState;
use proto::{
    AgentInfo, DefStep, EditStep, RoleSummary, WorkflowEdit, WorkflowEdited, RunChange, RunStatus, StepDef, StepKind, StepRun, StepStatus, WorkflowDef, WorkflowItem, WorkflowItemStatus, WorkflowRun,
    WorkflowReview, WorkflowSource, WorkflowStarted,
};

// The editor of library files: draft, pure operations on it and its rendering.
#[path = "workflow_editor.rs"]
mod workflow_editor;
// The step graph: layout, connectors and canvas, for the run page and the editor.
#[path = "workflow_graph.rs"]
mod workflow_graph;
// The library and the runs list.
#[path = "workflow_library.rs"]
mod workflow_library;
// One run and one step.
#[path = "workflow_run.rs"]
mod workflow_run;
// The fields of a step form, for a step of a run and for a step of a draft.
#[path = "workflow_form.rs"]
mod workflow_form;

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

}

/// Whether an agent wrote the file and the user has not accepted it yet.
pub fn in_review(def: &WorkflowDef) -> bool {
    def.review.is_some()
}

/// How many workflows wait for the user's review.
pub fn reviews_waiting(workflows: &[WorkflowDef]) -> usize {
    workflows.iter().filter(|w| in_review(w)).count()
}

/// The line of a review card: who wrote or changed the file, and when.
pub fn review_notice(review: &WorkflowReview, now: i64) -> String {
    let time = time_label(&review.time, now).unwrap_or_default();
    let what = if review.is_new { "written by" } else { "changed by" };
    format!("{what} {} at {time} \u{b7} can't run until you approve", review.by)
}

/// The caption beside Reject: what rejecting does to the file.
pub fn reject_caption(review: &WorkflowReview) -> &'static str {
    if review.is_new { "Reject deletes the file" } else { "Reject puts back the version before the change" }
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

/// An entry of the runs list: a run by id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Run(String),
}

/// Steps that are finished.
pub fn done_steps(run: &WorkflowRun) -> usize {
    run.steps.iter().filter(|s| s.status == StepStatus::Done).count()
}

/// "You" reads as "you" in the middle of a sentence; an agent's name stays as it is.
fn started_by_text(name: &str) -> String {
    if name == "You" { "you".into() } else { name.to_string() }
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

/// The two lists of the header: the library, and every run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum WfTab {
    #[default]
    Library,
    Runs,
}

/// A gate of a running run waits for the user. (A gate of an interrupted run cannot be answered
/// before the run is resumed.)
pub fn waits_at_gate(run: &WorkflowRun) -> bool {
    run.status == RunStatus::Running && run.steps.iter().any(|s| s.status == StepStatus::Gate)
}

/// The number of the step a run is at: the first step that waits at a gate, else the first that
/// runs, else the first that failed; else the steps done (at least 1 while there are steps).
pub fn step_position(run: &WorkflowRun) -> usize {
    let at = [StepStatus::Gate, StepStatus::Running, StepStatus::Failed].into_iter().find_map(|status| run.steps.iter().position(|s| s.status == status));
    match at {
        Some(ix) => ix + 1,
        None => done_steps(run).max(usize::from(!run.steps.is_empty())),
    }
}

/// "release-check #15".
pub fn run_title(run: &WorkflowRun) -> String {
    format!("{} #{}", run.name, run.number)
}

/// "Started by you at 21:30" (an agent keeps its name).
pub fn started_line(run: &WorkflowRun, now: i64) -> String {
    format!("Started by {} at {}", started_by_text(&run.started_by.name), time_label(&run.started_at, now).unwrap_or_default())
}

/// What became of a run that is not running, in a few words: "done in 41 min", "failed at step 2".
pub fn outcome_line(run: &WorkflowRun) -> String {
    match run.status {
        RunStatus::Running => String::new(),
        RunStatus::Interrupted => "interrupted when Metal quit".into(),
        RunStatus::Done => match run.ended_at.as_deref() {
            Some(end) => format!("done in {}", duration_label(epoch(end) - epoch(&run.started_at))),
            None => "done".into(),
        },
        RunStatus::Failed => format!("failed at step {}", step_position(run)),
        RunStatus::Stopped => match run.note.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            Some(note) => {
                let mut chars = note.chars();
                chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default()
            }
            None => "stopped".into(),
        },
    }
}

/// The line of a run in the header of its page: "Started by you at 21:30 · 36 min · step 4 of 6".
pub fn run_subtitle(run: &WorkflowRun, now: i64) -> String {
    let mut line = started_line(run, now);
    match run.status {
        RunStatus::Running => {
            line.push_str(&format!(" \u{b7} {} \u{b7} step {} of {}", duration_label(now - epoch(&run.started_at)), step_position(run), run.steps.len()));
        }
        _ => line.push_str(&format!(" \u{b7} {}", outcome_line(run))),
    }
    line
}

/// The second line of a run in the runs list: where it is, or how it ended.
pub fn aside_line(run: &WorkflowRun) -> String {
    if run.status != RunStatus::Running {
        return outcome_line(run);
    }
    let at = format!("step {} of {}", step_position(run), run.steps.len());
    let detail = if waits_at_gate(run) {
        Some("waiting at gate".to_string())
    } else {
        run.steps.iter().find(|s| s.status == StepStatus::Running).map(|s| s.title.clone())
    };
    let line = match detail {
        Some(detail) => format!("{at} \u{b7} {detail}"),
        None => at,
    };
    if shows_paused(run) { format!("paused \u{b7} {line}") } else { line }
}

/// The third line of a run in the runs list: who started it and when ("You · 21:30"), or for a
/// child run the run it belongs to ("feature-branch #3").
pub fn aside_by_line(run: &WorkflowRun, runs: &[WorkflowRun], now: i64) -> String {
    if let Some(parent) = runs.iter().find(|r| Some(&r.id) == run.parent_run_id.as_ref()) {
        return run_title(parent);
    }
    format!("{} \u{b7} {}", run.started_by.name, time_label(&run.started_at, now).unwrap_or_default())
}

/// The glyph of a run.
pub fn run_glyph(run: &WorkflowRun) -> Glyph {
    match run.status {
        RunStatus::Running if waits_at_gate(run) => Glyph::NeedsApproval,
        RunStatus::Running if run.paused => Glyph::Paused,
        RunStatus::Running => Glyph::Running,
        RunStatus::Interrupted => Glyph::Interrupted,
        RunStatus::Done => Glyph::Done,
        RunStatus::Failed => Glyph::Error,
        RunStatus::Stopped => Glyph::Stopped,
    }
}

/// The glyph of a step, with the agents of a running step taken into account.
pub fn step_glyph(step: &StepRun, agents: &[AgentInfo], asking: &[&str]) -> Glyph {
    match step.status {
        StepStatus::Pending if step.paused => Glyph::Paused,
        StepStatus::Pending => Glyph::NotStarted,
        StepStatus::Running => match running_state(step, agents, asking) {
            RunningState::Paused => Glyph::Paused,
            RunningState::Interrupted => Glyph::Interrupted,
            RunningState::NeedsYou => Glyph::NeedsApproval,
            RunningState::Held => Glyph::Held,
            RunningState::Queued => Glyph::Queued,
            RunningState::Running => Glyph::Running,
        },
        StepStatus::Gate => Glyph::NeedsApproval,
        StepStatus::Done => Glyph::Done,
        StepStatus::Failed => Glyph::Error,
        StepStatus::Skipped => Glyph::Skipped,
        StepStatus::Stopped => Glyph::Stopped,
    }
}

/// The status fragment of a library card: how the newest run of the workflow stands ("#15 waiting
/// at gate", "#3 running, step 2 of 5", "#8 running in feature-branch #3", "#22 done 4 Dec 15:30")
/// or "never run". `runs` is newest first.
pub fn library_status(name: &str, runs: &[WorkflowRun], now: i64) -> String {
    let Some(run) = runs.iter().find(|r| r.name == name) else { return "never run".into() };
    let number = run.number;
    let parent = runs.iter().find(|r| Some(&r.id) == run.parent_run_id.as_ref());
    match run.status {
        RunStatus::Running if waits_at_gate(run) => format!("#{number} waiting at gate"),
        RunStatus::Running => match parent {
            Some(parent) => format!("#{number} {} in {}", if run.paused { "paused" } else { "running" }, run_title(parent)),
            None => format!("#{number} {} \u{b7} step {} of {}", if run.paused { "paused" } else { "running" }, step_position(run), run.steps.len()),
        },
        RunStatus::Interrupted => format!("#{number} interrupted"),
        RunStatus::Done | RunStatus::Failed | RunStatus::Stopped => {
            let at = run.ended_at.as_deref().unwrap_or(&run.started_at);
            format!("#{number} {} {}", run_status_label(run.status).to_lowercase(), time_label(at, now).unwrap_or_default())
        }
    }
}

/// The "Running for" figure of a run page: the label, the time, and what it is counted from.
pub fn running_for(run: &WorkflowRun, now: i64) -> (&'static str, String, String) {
    let since = time_label(&run.started_at, now).unwrap_or_default();
    match (run.status, run.ended_at.as_deref()) {
        (RunStatus::Running, _) | (_, None) => ("Running for", duration_label(now - epoch(&run.started_at)), format!("since {since}")),
        (_, Some(end)) => ("Ran for", duration_label(epoch(end) - epoch(&run.started_at)), format!("ended {}", time_label(end, now).unwrap_or_default())),
    }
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
            (Some(start), Some(end)) => format!("Done \u{b7} {}", duration_label(epoch(end) - epoch(start))),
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

/// The step whose page is open: the picked one while it is in the run. With none picked the run
/// page shows its overview.
pub fn picked_step<'a>(run: &'a WorkflowRun, chosen: Option<&str>) -> Option<&'a StepRun> {
    chosen.and_then(|id| run.steps.iter().find(|s| s.id == id))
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

fn title_of<'a>(steps: &'a [StepRun], id: &'a str) -> &'a str {
    steps.iter().find(|s| s.id == id).map_or(id, |s| s.title.as_str())
}

/// "For each item from Find files": what a `for_each` step repeats over.
fn for_each_text(source_title: &str) -> String {
    format!("For each item from {source_title}")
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
    /// "Add step", "Edit step", or "Step 3" in the editor.
    pub heading: String,
    /// The id of an existing step, shown in mono under the title.
    pub id_text: Option<String>,
    /// Whether the kind can be chosen (a new step, or a step of the editor).
    pub kind_choice: bool,
    pub values: FormValues,
    pub title: &'a Entity<InputState>,
    pub prompt: &'a Entity<TextareaState>,
    pub roles: Vec<String>,
    pub first_role: Option<String>,
    pub workflows: Vec<String>,
    pub first_workflow: Option<String>,
    /// Id and label ("2 \u{b7} Write changelog") of the steps "Depends on" offers.
    pub needs: Vec<(String, String)>,
    /// Id and label of the steps "For each item from" and "Works in the worktree of" offer.
    pub agents: Vec<(String, String)>,
    /// The button that sends a step form of a run: its label and whether a request is in flight.
    /// The editor has none (its changes are the draft).
    pub save: Option<(&'static str, bool)>,
    pub error: Option<String>,
}

/// "2 \u{b7} Write changelog": a step as the forms and the graph name it.
pub fn step_label(ix: usize, title: &str) -> String {
    format!("{} \u{b7} {title}", ix + 1)
}

/// The absolute path of a workflow file as `WorkflowDef.path` names it: ".metal/workflows/x.yaml"
/// lies in the project folder, "~/..." in the home folder.
pub fn absolute_path(path: &str, project: &str, home: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/") {
        format!("{}/{rest}", home.trim_end_matches('/'))
    } else if path.starts_with('/') {
        path.to_string()
    } else {
        format!("{}/{path}", project.trim_end_matches('/'))
    }
}

/// A `file://` address for an absolute path: every byte outside letters, digits and `-_.~/` is
/// written as %XX.
pub fn file_url(path: &str) -> String {
    let mut url = String::from("file://");
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/') {
            url.push(byte as char);
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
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
pub(in crate::view) struct Form {
    run_id: String,
    mode: FormMode,
    values: FormValues,
    title: Entity<InputState>,
    prompt: Entity<TextareaState>,
    _subs: Vec<Subscription>,
}

/// What the user was asked to confirm and has not answered yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Confirm {
    /// "Stop\u{2026}" on a run.
    StopRun(String),
    /// "Remove step\u{2026}" on a step of a run that has not started.
    RemoveStep { run_id: String, step_id: String },
    /// "Reject\u{2026}" on a workflow in review.
    Reject(String),
}

/// A step form that is to be opened at the next render (the boxes need the window).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WantForm {
    pub run_id: String,
    pub mode: FormMode,
    /// The steps a new step needs to start with.
    pub needs: Vec<String>,
}

#[derive(Default)]
pub struct State {
    workflows: Vec<WorkflowDef>,
    /// Newest first.
    runs: Vec<WorkflowRun>,
    /// Which list the header shows.
    tab: WfTab,
    /// The run whose page is open (by id); the lists show when `None`.
    open: Option<String>,
    /// The step the user picked, as run id and step id.
    step: Option<(String, String)>,
    /// The library workflow whose "What should this run work on?" row is open.
    starting: Option<String>,
    /// The library workflow the palette picked: its card is highlighted until another screen is shown.
    selected: Option<String>,
    /// A destructive action waits for the user's answer.
    confirm: Option<Confirm>,
    /// A form to open at the next render.
    want_form: Option<WantForm>,
    /// One "Input for this run" box per valid library workflow, by name. Created in `render`.
    inputs: HashMap<String, Entity<TextareaState>>,
    /// Boxes to empty at the next render, by workflow name.
    clear_inputs: Vec<String>,
    /// One note box per waiting gate, by run id and step id. Created in `render`.
    gate_notes: HashMap<(String, String), Entity<TextareaState>>,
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
        self.selected = None;
        self.ed.clear_error();
        self.errors.clear();
    }

    /// Opens a run page, or goes back to the library. The errors go when the entry shown changes.
    fn select(&mut self, pick: Pick) {
        self.ed.close();
        self.confirm = None;
        match pick {
            Pick::Run(id) => {
                if self.open.as_deref() != Some(id.as_str()) {
                    self.errors.clear();
                    self.form = None;
                    self.want_form = None;
                    self.step = None;
                }
                self.open = Some(id);
            }
        }
    }

    /// "Back": the lists show again.
    fn close_run(&mut self) {
        self.open = None;
        self.form = None;
        self.want_form = None;
        self.confirm = None;
        self.errors.clear();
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

    /// A click on a step card: its page opens; a click on the open step closes it, and the
    /// overview of the run shows again.
    fn toggle_step(&mut self, run_id: String, step_id: String) {
        if self.step.as_ref().is_some_and(|(r, s)| *r == run_id && *s == step_id) {
            self.step = None;
            return;
        }
        self.select_step(run_id, step_id);
    }

    /// How many workflow files the library holds.
    pub fn workflow_count(&self) -> usize {
        self.workflows.len()
    }

    /// How many workflows wait for the user's review (the tag in the sidebar).
    pub fn reviews_waiting(&self) -> usize {
        reviews_waiting(&self.workflows)
    }

    pub fn has_running(&self) -> bool {
        self.runs.iter().any(|r| r.status == RunStatus::Running)
    }

    pub fn gates_waiting(&self) -> usize {
        gates_waiting(&self.runs)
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
                let sub = cx.subscribe(&input, move |this, _, ev: &InputEvent, cx| match ev {
                    InputEvent::Change => {
                        this.workflows.input_edited(&key);
                        cx.notify();
                    }
                    // The box takes \u{2318}\u{21b5} itself, before any key handler around it.
                    InputEvent::PressEnter { secondary: true, .. } => this.start_workflow(key.clone(), cx),
                    _ => {}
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
        let want = state.want_form.take();
        state.gate_notes.retain(|key, _| gates.contains(key));
        state.note_subs.retain(|key, _| gates.contains(key));
        for key in gates {
            if !state.gate_notes.contains_key(&key) {
                let input = cx.new(|cx| TextareaState::new(window, cx).placeholder("Optional note\u{2026}"));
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
        if let Some(want) = want {
            self.open_form(want, window, cx);
        }
        self.sync_draft_form(window, cx);
    }

    pub(super) fn select_pick(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        let Pick::Run(id) = &pick;
        self.touch_run(id);
        self.wf_request_leave(workflow_editor::Leave::Pick(pick), window, cx);
    }

    fn pick_step(&mut self, run_id: String, step_id: String, cx: &mut Context<Self>) {
        self.workflows.toggle_step(run_id, step_id);
        cx.notify();
    }

    /// "Back" on a run page.
    fn close_run_page(&mut self, cx: &mut Context<Self>) {
        self.workflows.close_run();
        cx.notify();
    }

    /// One of the two lists of the header.
    fn set_workflow_tab(&mut self, tab: WfTab, cx: &mut Context<Self>) {
        self.workflows.tab = tab;
        cx.notify();
    }

    /// "Run\u{2026}" on a library card opens or closes its "What should this run work on?" row.
    fn toggle_start_row(&mut self, name: String, cx: &mut Context<Self>) {
        let state = &mut self.workflows;
        state.starting = if state.starting.as_deref() == Some(name.as_str()) { None } else { Some(name) };
        cx.notify();
    }

    /// The question of a destructive action is on show, or off.
    fn set_confirm(&mut self, confirm: Option<Confirm>, cx: &mut Context<Self>) {
        self.workflows.confirm = confirm;
        cx.notify();
    }

    /// "Open file" on a library card: the file opens in the editor the system uses for it.
    fn open_workflow_file(&mut self, path: &str, cx: &mut Context<Self>) {
        let home = std::env::var("HOME").unwrap_or_default();
        cx.open_url(&file_url(&absolute_path(path, &self.project, &home)));
    }

    /// Puts a run in the palette's Recent.
    fn touch_run(&mut self, id: &str) {
        let title = self.workflows.runs().iter().find(|r| r.id == id).map(run_title).unwrap_or_else(|| id.to_string());
        self.touch_recent(super::palette::recent::RUN, id, &title);
    }

    /// Opens the Workflows screen on one step of a run (the Inbox's "Open run").
    pub(super) fn open_run(&mut self, run_id: String, step_id: String, cx: &mut Context<Self>) {
        // The guard of the screen being left runs first; nothing is picked when it refuses.
        if self.open_screen(Route::Workflows, cx) {
            self.touch_run(&run_id);
            self.workflows.select(Pick::Run(run_id.clone()));
            self.workflows.select_step(run_id, step_id);
        }
        cx.notify();
    }

    // ---- what the palette reads and does ---------------------------------------------

    pub(super) fn workflow_defs(&self) -> &[WorkflowDef] {
        &self.workflows.workflows
    }

    /// "Run workflow <name>\u{2026}": the library with that card's "What should this run work on?" row open.
    pub(super) fn palette_start_row(&mut self, name: String, cx: &mut Context<Self>) {
        if !self.open_screen(Route::Workflows, cx) {
            return;
        }
        self.workflows.open = None;
        self.workflows.tab = WfTab::Library;
        self.workflows.starting = Some(name);
        cx.notify();
    }

    /// Opens a run's page.
    pub(super) fn palette_open_run(&mut self, run_id: String, cx: &mut Context<Self>) {
        if self.open_screen(Route::Workflows, cx) {
            self.touch_run(&run_id);
            self.workflows.select(Pick::Run(run_id));
        }
        cx.notify();
    }

    /// The library with the workflow found by name selected.
    pub(super) fn palette_open_library(&mut self, name: String, cx: &mut Context<Self>) {
        if self.open_screen(Route::Workflows, cx) {
            self.workflows.open = None;
            self.workflows.tab = WfTab::Library;
            self.workflows.selected = Some(name);
        }
        cx.notify();
    }

    /// "Stop run\u{2026}": the run's page with the same question its Stop button asks.
    pub(super) fn palette_stop_run(&mut self, run_id: String, cx: &mut Context<Self>) {
        if self.open_screen(Route::Workflows, cx) {
            self.workflows.select(Pick::Run(run_id.clone()));
            self.set_confirm(Some(Confirm::StopRun(run_id)), cx);
        }
    }

    /// Pause, or resume (a paused or an interrupted run), the whole run.
    pub(super) fn palette_pause_run(&mut self, run_id: String, resume: bool, cx: &mut Context<Self>) {
        self.pause_workflow(run_id, None, resume, cx);
    }

    /// Shows a screen. Leaving one clears the error texts of the workflow buttons.
    pub(super) fn set_screen(&mut self, screen: Route) {
        if self.route != screen {
            self.workflows.clear_errors();
        }
        self.route = screen;
    }

    fn open_agent(&mut self, agent_id: String, cx: &mut Context<Self>) {
        self.show_agent(agent_id, cx);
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

    /// Asks for the step form of a running run: empty for a new step (starting with the steps it
    /// needs), filled for the pending step being edited. It opens at the next render.
    fn request_form(&mut self, run_id: String, mode: FormMode, needs: Vec<String>, cx: &mut Context<Self>) {
        self.workflows.want_form = Some(WantForm { run_id, mode, needs });
        cx.notify();
    }

    /// Builds the step form that was asked for.
    fn open_form(&mut self, want: WantForm, window: &mut Window, cx: &mut Context<Self>) {
        let WantForm { run_id, mode, needs } = want;
        let state = &self.workflows;
        let Some(run) = state.run(&run_id).filter(|run| form_fits(run, &mode)) else { return };
        let (values, title, prompt) = match &mode {
            FormMode::Add => (FormValues { needs, ..blank_values(&state.roles) }, String::new(), String::new()),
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
        self.workflows.step = None;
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
            FormTarget::Draft => {}
        }
    }

    fn close_form_target(&mut self, target: FormTarget, cx: &mut Context<Self>) {
        match target {
            FormTarget::Run => self.close_form(cx),
            FormTarget::Draft => {}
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
                        state.open = Some(started.run_id);
                        state.step = None;
                        state.starting = None;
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

}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::{
        absolute_path, agent_workflow_line, aside_by_line, aside_line, card_look, changes_newest_first, done_without_items, file_url, gate_title, gates_waiting, groups, in_review,
        item_outcome_text, item_status_label, items_done, kind_field, library_status, no_agents_text, outcome_line, part_of_line, picked_step, reject_caption, result_text, review_notice,
        reviews_waiting, run_subtitle, run_title, running_for, running_state, started_line, step_items_line, step_label, step_look, step_position, step_state_line, step_who, upsert_run,
        waiting_gates, waits_at_gate, agent_choices, blank_values, build_edit, can_add_step, can_change_step, can_gate_before, can_resume_run, can_stop_run, child_run_line, child_runs,
        form_fits, item_worker_text, need_choices, pause_command, pause_run_label, pause_step_label, role_choices, run_status_label, shown_step, shows_paused,
        step_for_each_line, step_pick_closes_form, step_progress_line, values_of, workflow_choices, ErrorKey, FormMode, FormValues, Pick, RunningState, State, Tone,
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
            seq: None,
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
        let only_library = groups(&library, &[]);
        assert!(only_library.running.is_empty() && only_library.recent.is_empty());
    }

    #[test]
    fn runs_say_where_they_are_and_how_they_ended() {
        let mut gate_run = run("w1", 12, RunStatus::Running, "14:00", vec![
            step("a", StepKind::Agent, StepStatus::Done),
            step("b", StepKind::Gate, StepStatus::Gate),
            step("c", StepKind::Agent, StepStatus::Pending),
        ]);
        assert_eq!(aside_line(&gate_run), "step 2 of 3 \u{b7} waiting at gate");
        assert!(waits_at_gate(&gate_run));
        gate_run.steps[1].status = StepStatus::Running;
        gate_run.steps[1].title = "Check".into();
        assert_eq!(aside_line(&gate_run), "step 2 of 3 \u{b7} Check");
        assert_eq!(run_title(&gate_run), "feature-build #12");
        assert_eq!(started_line(&gate_run, now()), "Started by you at 14:00");
        assert_eq!(run_subtitle(&gate_run, now()), "Started by you at 14:00 \u{b7} 1 h \u{b7} step 2 of 3");
        gate_run.paused = true;
        assert_eq!(aside_line(&gate_run), "paused \u{b7} step 2 of 3 \u{b7} Check");

        let mut ended = run("w2", 2, RunStatus::Done, "13:00", vec![step("a", StepKind::Agent, StepStatus::Done)]);
        ended.ended_at = Some(at("14:09"));
        assert_eq!(outcome_line(&ended), "done in 1 h 9 min");
        assert_eq!(library_status("feature-build", &[ended.clone()], now()), "#2 done 14:09");
        assert_eq!(library_status("other", &[ended.clone()], now()), "never run");
        ended.status = RunStatus::Failed;
        ended.steps[0].status = StepStatus::Failed;
        assert_eq!(outcome_line(&ended), "failed at step 1");
        ended.status = RunStatus::Stopped;
        ended.note = Some("Stopped by Leader #1".into());
        assert_eq!(outcome_line(&ended), "stopped by Leader #1");
        ended.status = RunStatus::Interrupted;
        assert_eq!(outcome_line(&ended), "interrupted when Metal quit");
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
    }

    #[test]
    fn steps_are_numbered_and_the_run_is_at_the_gate_or_the_running_step() {
        let r = run("w1", 1, RunStatus::Running, "14:00", vec![
            step("a", StepKind::Agent, StepStatus::Done),
            step("b", StepKind::Agent, StepStatus::Running),
            step("c", StepKind::Gate, StepStatus::Gate),
        ]);
        assert_eq!(step_position(&r), 3);
        assert_eq!(step_label(0, "Collect changes"), "1 \u{b7} Collect changes");
        let done = run("w2", 2, RunStatus::Done, "14:00", vec![step("a", StepKind::Agent, StepStatus::Done), step("b", StepKind::Agent, StepStatus::Done)]);
        assert_eq!(step_position(&done), 2);
        assert_eq!(step_position(&run("w3", 3, RunStatus::Running, "14:00", vec![])), 0);
    }

    #[test]
    fn a_child_row_names_its_parent_and_a_top_level_one_who_started_it() {
        let parent = run("w1", 1, RunStatus::Running, "14:00", vec![]);
        let mut child = run("w2", 2, RunStatus::Running, "14:10", vec![]);
        child.parent_run_id = Some("w1".into());
        let runs = vec![parent.clone(), child.clone()];
        assert_eq!(aside_by_line(&child, &runs, now()), "feature-build #1");
        assert_eq!(aside_by_line(&parent, &runs, now()), "You \u{b7} 14:00");
    }

    #[test]
    fn a_workflow_file_is_found_in_the_project_or_the_home_folder() {
        assert_eq!(absolute_path(".metal/workflows/a.yaml", "/work/app/", "/Users/me"), "/work/app/.metal/workflows/a.yaml");
        assert_eq!(absolute_path("~/.config/metal/workflows/a.yaml", "/work/app", "/Users/me/"), "/Users/me/.config/metal/workflows/a.yaml");
        assert_eq!(absolute_path("/etc/a.yaml", "/work", "/h"), "/etc/a.yaml");
        assert_eq!(file_url("/Users/me/My Files/a.yaml"), "file:///Users/me/My%20Files/a.yaml");
    }

    #[test]
    fn a_run_says_how_long_it_runs_or_when_it_ended() {
        let mut r = run("w1", 1, RunStatus::Running, "14:36", vec![]);
        assert_eq!(running_for(&r, now()), ("Running for", "24 min".to_string(), "since 14:36".to_string()));
        r.status = RunStatus::Done;
        r.ended_at = Some(at("14:50"));
        assert_eq!(running_for(&r, now()), ("Ran for", "14 min".to_string(), "ended 14:50".to_string()));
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
        assert_eq!(review_notice(&review("Leader #1", true), now()), "written by Leader #1 at 16:10 \u{b7} can't run until you approve");
        assert_eq!(review_notice(&review("Master", false), now()), "changed by Master at 16:10 \u{b7} can't run until you approve");
        assert_eq!(reject_caption(&review("Master", true)), "Reject deletes the file");
        assert_eq!(reject_caption(&review("Master", false)), "Reject puts back the version before the change");
    }

    #[test]
    fn a_review_error_clears_when_the_workflow_leaves_review() {
        let mut state = State::default();
        state.apply_snapshot(vec![reviewed("a", true), reviewed("b", true)], vec![]);
        state.errors.insert(ErrorKey::Review("a".into()), "gone".into());
        state.errors.insert(ErrorKey::Review("b".into()), "other".into());
        state.set_workflows(vec![reviewed("a", true), def("b", WorkflowSource::Project, 1, None)]);
        assert_eq!(state.errors.keys().collect::<Vec<_>>(), [&ErrorKey::Review("a".into())]);
        state.select(Pick::Run("w1".into()));
        assert!(state.errors.is_empty());
    }

    #[test]
    fn the_picked_step_is_the_chosen_one_and_none_before_a_pick() {
        let r = run("w1", 1, RunStatus::Running, "14:00", vec![step("a", StepKind::Agent, StepStatus::Done), step("b", StepKind::Gate, StepStatus::Gate)]);
        assert!(picked_step(&r, None).is_none());
        assert_eq!(picked_step(&r, Some("b")).unwrap().id, "b");
        assert!(picked_step(&r, Some("gone")).is_none());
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
        assert_eq!(kind_field(&test).1, "explorer");
        assert_eq!(kind_field(&gate).1, "None (gate)");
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
        assert_eq!(aside_line(&r), "step 1 of 1 \u{b7} A");
        r.paused = true;
        assert_eq!(aside_line(&r), "paused \u{b7} step 1 of 1 \u{b7} A");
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
        assert_eq!(outcome_line(&r), "interrupted when Metal quit");
        assert!(!waits_at_gate(&r) || r.status == RunStatus::Running);
        assert_eq!(run_status_label(RunStatus::Interrupted), "Interrupted");
        assert_eq!(child_run_line(&r), "feature-build \u{b7} run 1 \u{b7} interrupted");
        assert!(can_resume_run(&r) && can_stop_run(&r));
        assert!(!can_resume_run(&run("w2", 2, RunStatus::Running, "14:00", vec![])));
        // No pause, no step buttons, no editing.
        assert_eq!(pause_run_label(&r), None);
        assert_eq!(pause_step_label(&r, &r.steps[0]), None);
        assert!(!can_add_step(&r) && !can_change_step(&r, &r.steps[2]) && !can_gate_before(&r, &r.steps[2]));
        assert!(!shows_paused(&{ r.paused = true; r.clone() }));
        assert_eq!(started_line(&r, now()), "Started by you at 14:00");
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
    fn an_item_status_has_its_word() {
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
        state.open = Some("w2".into());
        state.select(Pick::Run("w2".into()));
        assert_eq!(state.errors.len(), 4);
        state.select(Pick::Run("w9".into()));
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
        // The gate is the step shown already: choosing it again changes nothing.
        state.step = Some(("w2".into(), "g".into()));
        state.select_step("w2".into(), "g".into());
        assert_eq!(state.errors.len(), 4);
        state.select_step("w2".into(), "x".into());
        assert!(!state.errors.contains_key(&ErrorKey::Gate("w2".into(), "g".into())));
        assert!(state.errors.contains_key(&ErrorKey::Gate("w1".into(), "g".into())));
        state.clear_errors();
        assert!(state.errors.is_empty());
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
    fn a_child_run_can_be_opened_and_keeps_the_page() {
        let mut state = State::default();
        state.select(Pick::Run("w5".into()));
        assert_eq!(state.open.as_deref(), Some("w5"));
        state.select(Pick::Run("w5".into()));
        assert_eq!(state.open.as_deref(), Some("w5"));
        state.close_run();
        assert_eq!(state.open, None);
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
