//! The Memory screen: shared and role notes, the task board, artifacts and the worktrees of the Developers.
//! The pure parts come first and are unit tested.

use std::collections::HashMap;

use super::*;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};

use super::roles::{text_input_sub, textarea_sub};
use proto::{Access, Artifact, ArtifactKind, Note, NoteScope, NoteVersion, Task, TaskStatus, Worktree, WorktreeState};

/// Most cards the Done column lists; the rest is counted.
const MAX_DONE: usize = 20;

// ---- pure logic ---------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Shared,
    Role,
    Tasks,
    Artifacts,
    Worktrees,
}

impl Tab {
    pub const ALL: [Tab; 5] = [Tab::Shared, Tab::Role, Tab::Tasks, Tab::Artifacts, Tab::Worktrees];

    pub fn label(self) -> &'static str {
        match self {
            Self::Shared => "Shared notes",
            Self::Role => "Role memory",
            Self::Tasks => "Tasks",
            Self::Artifacts => "Artifacts",
            Self::Worktrees => "Worktrees",
        }
    }

    /// The scope of the notes the tab lists; `None` for the tabs that list something else.
    pub fn scope(self) -> Option<NoteScope> {
        match self {
            Self::Shared => Some(NoteScope::Shared),
            Self::Role => Some(NoteScope::Role),
            Self::Tasks | Self::Artifacts | Self::Worktrees => None,
        }
    }
}

/// How many items each tab has, in the order of [`Tab::ALL`].
pub fn tab_counts(notes: &[Note], tasks: &[Task], artifacts: &[Artifact], worktrees: &[Worktree]) -> [usize; 5] {
    let in_scope = |scope| notes.iter().filter(|n| n.scope == scope).count();
    [in_scope(NoteScope::Shared), in_scope(NoteScope::Role), tasks.len(), artifacts.len(), worktrees.len()]
}

/// Which note is meant: the scope, the role of a role note and the path inside the scope folder.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NoteKey {
    scope: NoteScope,
    role: Option<String>,
    path: String,
}

pub fn note_key(note: &Note) -> NoteKey {
    NoteKey { scope: note.scope, role: note.role.clone(), path: note.path.clone() }
}

/// The path as the list shows it: a role note is shown as `<role>/<path>`.
pub fn display_path(note: &Note) -> String {
    match (note.scope, note.role.as_deref()) {
        (NoteScope::Role, Some(role)) => format!("{role}/{}", note.path),
        _ => note.path.clone(),
    }
}

/// Epoch seconds of a time string; 0 when it cannot be read.
fn epoch(time: &str) -> i64 {
    resume_time::parse_iso(time).map_or(0, |t| t.epoch)
}

/// The notes of one tab, the most recently changed first.
pub fn notes_in_tab(notes: &[Note], tab: Tab) -> Vec<&Note> {
    let Some(scope) = tab.scope() else { return Vec::new() };
    let mut list: Vec<&Note> = notes.iter().filter(|n| n.scope == scope).collect();
    list.sort_by_key(|n| std::cmp::Reverse(epoch(&n.updated_at)));
    list
}

/// The note shown in the detail pane: the chosen one, or the first when none is chosen or the
/// chosen one is not in the list.
pub fn selected_note<'a>(list: &[&'a Note], chosen: Option<&NoteKey>) -> Option<&'a Note> {
    chosen.and_then(|key| list.iter().copied().find(|n| note_key(n) == *key)).or_else(|| list.first().copied())
}

fn month_name(month: u32) -> &'static str {
    const NAMES: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    NAMES.get(month.wrapping_sub(1) as usize).copied().unwrap_or("")
}

/// The clock part of the time as written when it falls on today, else day and month ("2 Dec").
/// `now` is epoch seconds.
pub fn time_label(time: &str, now: i64) -> String {
    match resume_time::parse_iso(time) {
        Some(at) if !resume_time::is_today(now, &at) => format!("{} {}", at.day, month_name(at.month)),
        _ => resume_time::clock(time),
    }
}

/// The writer with the latest time; the later entry wins a tie.
pub fn last_writer(note: &Note) -> Option<&Access> {
    newest_access(&note.writers)
}

/// The entry with the latest time; the later entry wins a tie.
pub fn newest_access(list: &[Access]) -> Option<&Access> {
    list.iter().enumerate().max_by_key(|(ix, a)| (epoch(&a.time), *ix)).map(|(_, a)| a)
}

/// The second line of a list row: "<last writer> · <time> · read by N".
pub fn note_meta(note: &Note, now: i64) -> String {
    let (who, time) = match last_writer(note) {
        Some(writer) => (writer.name.as_str(), time_label(&writer.time, now)),
        None => ("Written outside Metal", time_label(&note.updated_at, now)),
    };
    format!("{who} \u{b7} {time} \u{b7} read by {}", note.readers.len())
}

/// "Developer #1 (14:12), Leader #1 (2 Dec)", or `empty` when the list has nobody.
pub fn access_text(list: &[Access], now: i64, empty: &str) -> String {
    if list.is_empty() {
        return empty.into();
    }
    list.iter().map(|a| format!("{} ({})", a.name, time_label(&a.time, now))).collect::<Vec<_>>().join(", ")
}

pub fn list_title(tab: Tab) -> &'static str {
    match tab {
        Tab::Role => "Private to each role, kept across runs",
        _ => "Shared by all agents in this project",
    }
}

/// The empty state of a notes tab: what writes notes and where the files live.
pub fn empty_notes_text(tab: Tab) -> &'static str {
    match tab {
        Tab::Role => "No role memory yet. Agents write notes here with memory_write; the files live in .metal/memory/roles/<role>/.",
        _ => "No shared notes yet. Agents write notes here with memory_write; the files live in .metal/memory/shared/.",
    }
}

// ---- artifacts: pure logic -----------------------------------------------------

/// The line under the list, and the second line of the empty state.
pub const ARTIFACTS_HINT: &str = "Agents pass artifacts by name. The content is not pasted into messages, so a reader's context only grows when it opens one.";

pub const ARTIFACT_TRUNCATED: &str = "Showing the first part only. Open the file in .metal/artifacts to see all of it.";

/// The small tag of a list row; none for a file of no known kind.
pub fn artifact_tag(kind: ArtifactKind) -> Option<&'static str> {
    match kind {
        ArtifactKind::Plan => Some("Plan"),
        ArtifactKind::Report => Some("Report"),
        ArtifactKind::Diff => Some("Diff"),
        ArtifactKind::Other => None,
    }
}

/// "812 B", "5.2 KB", "1.4 MB".
pub fn artifact_size(size: u64) -> String {
    if size < 1024 {
        return format!("{size} B");
    }
    let mut value = size as f64 / 1024.;
    for unit in ["KB", "MB"] {
        // 1023.96 KB would print as "1024.0 KB": it is 1.0 MB.
        if (value * 10.).round() < 10240. || unit == "MB" {
            return format!("{value:.1} {unit}");
        }
        value /= 1024.;
    }
    unreachable!()
}

/// The artifacts by name, ascending (plain string order), so the list does not move when one changes.
pub fn artifacts_sorted(artifacts: &[Artifact]) -> Vec<&Artifact> {
    let mut list: Vec<&Artifact> = artifacts.iter().collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

/// The second line of a list row: "Made by <newest writer>", or a file somebody added by hand.
pub fn artifact_meta(artifact: &Artifact) -> String {
    match newest_access(&artifact.writers) {
        Some(writer) => format!("Made by {}", writer.name),
        None => "Added outside Metal".into(),
    }
}

/// Whether the body is shown as markdown: the name ends in `.md`.
pub fn is_markdown(name: &str) -> bool {
    name.len() >= 3 && name.is_char_boundary(name.len() - 3) && name[name.len() - 3..].eq_ignore_ascii_case(".md")
}

/// Whether the body of `artifact` must be asked for. `have` is the name and the `updatedAt` the
/// body on screen (or on its way) was asked for. Only a new name or a new `updatedAt` asks again:
/// the readers changing, which the user's own read causes, must not.
pub fn needs_read(have: Option<(&str, &str)>, artifact: &Artifact) -> bool {
    have != Some((artifact.name.as_str(), artifact.updated_at.as_str()))
}

/// The chosen artifact while it is still in the list; the selection is cleared when it is gone.
pub fn kept_selection(chosen: Option<&str>, artifacts: &[Artifact]) -> Option<String> {
    chosen.filter(|name| artifacts.iter().any(|a| a.name == *name)).map(str::to_string)
}

/// Most height the body of an artifact may take before it scrolls: 60% of the pane.
pub fn artifact_body_max_height(window_height: f32) -> f32 {
    ((window_height - WINDOW_CHROME) * 0.6).max(MIN_VERSION_HEIGHT * 3.)
}

/// One column of the task board.
#[derive(Debug)]
pub struct Column<'a> {
    pub status: TaskStatus,
    pub title: &'static str,
    /// Every task of the status, also those not shown.
    pub total: usize,
    /// The cards shown, the most recently updated first.
    pub cards: Vec<&'a Task>,
    /// Cards left out of the Done column.
    pub older: usize,
}

pub fn task_columns(tasks: &[Task]) -> [Column<'_>; 4] {
    [(TaskStatus::Todo, "To do"), (TaskStatus::Doing, "Doing"), (TaskStatus::Blocked, "Blocked"), (TaskStatus::Done, "Done")].map(
        |(status, title)| {
            let mut cards: Vec<&Task> = tasks.iter().filter(|t| t.status == status).collect();
            cards.sort_by_key(|t| std::cmp::Reverse((epoch(&t.updated_at), t.id)));
            let total = cards.len();
            let older = if status == TaskStatus::Done { total.saturating_sub(MAX_DONE) } else { 0 };
            cards.truncate(total - older);
            Column { status, title, total, cards, older }
        },
    )
}

pub fn owner_line(task: &Task) -> String {
    task.owner.clone().unwrap_or_else(|| "Unassigned".into())
}

pub fn worktree_state_label(state: WorktreeState) -> &'static str {
    match state {
        WorktreeState::Active => "In use",
        WorktreeState::Dirty => "Uncommitted changes",
        WorktreeState::Unmerged => "Not merged",
    }
}

fn commits(n: u32) -> String {
    if n == 1 { "1 commit".into() } else { format!("{n} commits") }
}

fn unmerged(n: u32) -> String {
    if n == 1 { "1 unmerged commit".into() } else { format!("{n} unmerged commits") }
}

/// "2 commits ahead \u{b7} uncommitted changes", or "No changes" when there is nothing.
pub fn changes_text(worktree: &Worktree) -> String {
    let mut parts = Vec::new();
    if worktree.ahead > 0 {
        parts.push(format!("{} ahead", commits(worktree.ahead)));
    }
    if worktree.dirty {
        parts.push("uncommitted changes".into());
    }
    if parts.is_empty() { "No changes".into() } else { parts.join(" \u{b7} ") }
}

/// The second line of a worktree row: "Developer #1 \u{b7} from main \u{b7} Not merged \u{b7} 1 commit ahead".
pub fn worktree_detail(worktree: &Worktree) -> String {
    let state = worktree_state_label(worktree.state);
    // A dirty worktree's state already says "Uncommitted changes"; only the commits are added.
    let status = match (worktree.state, worktree.ahead) {
        (WorktreeState::Dirty, 0) => state.to_string(),
        (WorktreeState::Dirty, n) => format!("{state} \u{b7} {} ahead", commits(n)),
        _ => format!("{state} \u{b7} {}", changes_text(worktree)),
    };
    format!("{} \u{b7} from {} \u{b7} {status}", worktree.agent, worktree.base)
}

/// Merge needs a worktree no agent works in and nothing uncommitted.
pub fn can_merge(worktree: &Worktree) -> bool {
    worktree.state != WorktreeState::Active && !worktree.dirty
}

pub fn can_remove(worktree: &Worktree) -> bool {
    worktree.state != WorktreeState::Active
}

/// What removing would throw away, as the question the row asks. `None` when nothing is lost, so
/// the removal needs no confirmation.
pub fn removal_warning(worktree: &Worktree) -> Option<String> {
    match (worktree.ahead, worktree.dirty) {
        (0, false) => None,
        (0, true) => Some("Remove uncommitted changes?".into()),
        (n, false) => Some(format!("Remove {}?", unmerged(n))),
        (n, true) => Some(format!("Remove {} and uncommitted changes?", unmerged(n))),
    }
}

/// The note under the table. The base is named when all worktrees share one.
pub fn worktree_footer(worktrees: &[Worktree]) -> String {
    let base = match worktrees.first() {
        Some(first) if worktrees.iter().all(|w| w.base == first.base) => first.base.as_str(),
        _ => "its base",
    };
    format!("Each Developer works on its own branch. Merge brings the branch into {base}; a clean, merged worktree is removed by itself.")
}

/// Width of the window outside the screen: the source list and Master's pane.
pub(super) const SIDE_PANES: f32 = 200. + 320.;
/// Padding of the screen on both sides, and the gap between board columns.
pub(super) const SCREEN_PADDING: f32 = 32.;
const BOARD_GAP: f32 = 12.;
/// A board column narrower than this is not worth it; the columns go two to a row instead.
const MIN_BOARD_COLUMN: f32 = 160.;

/// How many board columns sit side by side in a window of this width: all four while each is at
/// least [`MIN_BOARD_COLUMN`] wide, else two.
pub fn board_columns_per_row(window_width: f32) -> usize {
    let column = (window_width - SIDE_PANES - SCREEN_PADDING - 3. * BOARD_GAP) / 4.;
    if column >= MIN_BOARD_COLUMN { 4 } else { 2 }
}

/// Whether the editor holds text the user has not saved: it differs from the body it started from.
pub fn is_unsaved(text: &str, started_from: &str) -> bool {
    text != started_from
}

/// Something the user asked for that closes the editor or moves away from its note.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Leave {
    /// Cancel.
    Close,
    /// Another note was picked.
    Select(NoteKey),
    /// Another tab of the Memory screen was picked.
    Tab(Tab),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Decision {
    /// Do it at once.
    Now,
    /// Ask "Discard your changes?" first.
    Ask,
    /// The target is what is shown already; nothing to do, the editor stays.
    Nothing,
}

/// What a request to leave does: `tab` and `shown` are what the screen shows now, `unsaved` says
/// whether an open editor holds text that is not saved.
pub fn decide_leave(leave: &Leave, tab: Tab, shown: Option<&NoteKey>, unsaved: bool) -> Decision {
    match leave {
        Leave::Tab(target) if *target == tab => Decision::Nothing,
        Leave::Select(key) if Some(key) == shown => Decision::Nothing,
        _ if unsaved => Decision::Ask,
        _ => Decision::Now,
    }
}

/// Where the screen lands after the leave is carried out (at once or after Discard). The editor
/// is closed in every case. Returns the tab and the picked note.
pub fn landing(leave: &Leave, tab: Tab, selected: Option<NoteKey>) -> (Tab, Option<NoteKey>) {
    match leave {
        Leave::Close => (tab, selected),
        Leave::Select(key) => (tab, Some(key.clone())),
        Leave::Tab(target) => (*target, selected),
    }
}

/// The question above the editor when there is something to lose.
pub fn discard_prompt(path: &str) -> String {
    format!("Discard your changes to {path}?")
}

/// The line above the editor when the note was written after the version the editor started from;
/// `None` while it is unchanged.
pub fn changed_notice(note: &Note, base_updated_at: &str, now: i64) -> Option<String> {
    if note.updated_at == base_updated_at {
        return None;
    }
    // A file newer than its latest recorded write was changed by hand, not through Metal.
    let who = match last_writer(note) {
        Some(w) if epoch(&note.updated_at) <= epoch(&w.time) + 2 => w.name.as_str(),
        _ => "Someone outside Metal",
    };
    Some(format!(
        "{who} changed this note at {} while you were editing. Saving will ask what to keep.",
        time_label(&note.updated_at, now)
    ))
}

/// The first line of the conflict panel.
pub fn conflict_heading(writer: &str, updated_at: &str, now: i64) -> String {
    format!("{writer} changed this note at {}.", time_label(updated_at, now))
}

/// Height of the window taken by the toolbar, the status bar and the padding of the screen.
pub(super) const WINDOW_CHROME: f32 = 120.;
const MIN_VERSION_HEIGHT: f32 = 80.;

/// Most height one version block of the conflict panel may take: 40% of the pane.
pub fn version_block_max_height(window_height: f32) -> f32 {
    ((window_height - WINDOW_CHROME) * 0.4).max(MIN_VERSION_HEIGHT)
}

/// Which version the history shows: the chosen one, as time and name, while it is in the list;
/// else the newest.
pub fn selected_version<'a>(versions: &'a [NoteVersion], chosen: Option<&(String, String)>) -> Option<&'a NoteVersion> {
    chosen
        .and_then(|(time, name)| versions.iter().find(|v| v.time == *time && v.name == *name))
        .or_else(|| versions.first())
}

/// The selection to keep when the list is read again: the same version while it is still there,
/// else none (the newest shows).
pub fn kept_version(chosen: Option<(String, String)>, versions: &[NoteVersion]) -> Option<(String, String)> {
    chosen.filter(|(time, name)| versions.iter().any(|v| v.time == *time && v.name == *name))
}

/// Whether the newest version is the note as it is now. With the present body at hand the two
/// texts are compared; without it, the newest version counts when it is not older than the
/// note's `updatedAt`.
pub fn newest_is_current(newest: &NoteVersion, present_body: Option<&str>, updated_at: &str) -> bool {
    match present_body {
        Some(body) => newest.body == body,
        None => epoch(&newest.time) >= epoch(updated_at),
    }
}

/// The second line of a version row: "<time> \u{b7} <size>".
pub fn version_meta(version: &NoteVersion, now: i64) -> String {
    format!("{} \u{b7} {}", time_label(&version.time, now), artifact_size(version.size))
}

/// Most height the list of versions may take before it scrolls: 25% of the pane.
pub fn history_list_max_height(window_height: f32) -> f32 {
    ((window_height - WINDOW_CHROME) * 0.25).max(MIN_VERSION_HEIGHT * 1.5)
}

// ---- history: the line diff ------------------------------------------------------

/// One line of a diff between two versions of a note.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DiffLine {
    Same(String),
    Added(String),
    Removed(String),
}

/// Most lines either text may have for the diff; longer notes are shown whole.
pub const MAX_DIFF_LINES: usize = 2000;

/// A run of unchanged lines longer than this collapses.
const COLLAPSE_OVER: usize = 6;
/// Unchanged lines kept next to a change when a run collapses.
const CONTEXT_LINES: usize = 3;

/// The lines of `new` compared with the lines of `old`: what stays, what is added and what is
/// removed, in reading order (a removed line comes before the added line that replaces it). It is
/// the longest common subsequence of the lines. `None` when either text has more than
/// [`MAX_DIFF_LINES`] lines.
pub fn line_diff(old: &str, new: &str) -> Option<Vec<DiffLine>> {
    let old: Vec<&str> = old.lines().collect();
    let new: Vec<&str> = new.lines().collect();
    if old.len() > MAX_DIFF_LINES || new.len() > MAX_DIFF_LINES {
        return None;
    }
    // The ends the two texts share need no table.
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..].iter().rev().zip(new[prefix..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, b) = (&old[prefix..old.len() - suffix], &new[prefix..new.len() - suffix]);
    let (n, m) = (a.len(), b.len());
    // `table[i][j]`: the length of the common subsequence of `a[i..]` and `b[j..]`.
    let width = m + 1;
    let mut table = vec![0u16; (n + 1) * width];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[i * width + j] = if a[i] == b[j] {
                table[(i + 1) * width + j + 1] + 1
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        }
    }
    let mut out: Vec<DiffLine> = old[..prefix].iter().map(|l| DiffLine::Same((*l).to_string())).collect();
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            out.push(DiffLine::Same(a[i].to_string()));
            i += 1;
            j += 1;
        } else if j == m || (i < n && table[(i + 1) * width + j] >= table[i * width + j + 1]) {
            out.push(DiffLine::Removed(a[i].to_string()));
            i += 1;
        } else {
            out.push(DiffLine::Added(b[j].to_string()));
            j += 1;
        }
    }
    out.extend(old[old.len() - suffix..].iter().map(|l| DiffLine::Same((*l).to_string())));
    Some(out)
}

/// Every line of a text as added: the first version of a note.
pub fn all_added(text: &str) -> Vec<DiffLine> {
    text.lines().map(|l| DiffLine::Added(l.to_string())).collect()
}

/// One row of the diff as shown.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DiffRow<'a> {
    Line(&'a DiffLine),
    /// "\u{2026} N unchanged lines".
    Skipped(usize),
}

/// The diff with its long runs of unchanged lines folded. A run of more than six unchanged lines
/// keeps three lines on each side that touches a change and becomes one [`DiffRow::Skipped`]; at
/// the start or the end of the text only the side next to the change keeps lines.
pub fn collapse_diff(lines: &[DiffLine]) -> Vec<DiffRow<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        if !matches!(lines[at], DiffLine::Same(_)) {
            out.push(DiffRow::Line(&lines[at]));
            at += 1;
            continue;
        }
        let end = lines[at..].iter().position(|l| !matches!(l, DiffLine::Same(_))).map_or(lines.len(), |p| at + p);
        let run = &lines[at..end];
        if run.len() <= COLLAPSE_OVER {
            out.extend(run.iter().map(DiffRow::Line));
        } else {
            let (before, after) = (if at == 0 { 0 } else { CONTEXT_LINES }, if end == lines.len() { 0 } else { CONTEXT_LINES });
            out.extend(run[..before].iter().map(DiffRow::Line));
            out.push(DiffRow::Skipped(run.len() - before - after));
            out.extend(run[run.len() - after..].iter().map(DiffRow::Line));
        }
        at = end;
    }
    out
}

/// "\u{2026} 12 unchanged lines".
pub fn skipped_text(n: usize) -> String {
    format!("\u{2026} {n} unchanged {}", if n == 1 { "line" } else { "lines" })
}

/// What the body of a picked version shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum HistoryView {
    /// The picked version against the one before it.
    #[default]
    Changes,
    Whole,
}

impl HistoryView {
    pub const ALL: [HistoryView; 2] = [HistoryView::Changes, HistoryView::Whole];

    pub fn label(self) -> &'static str {
        match self {
            Self::Changes => "Changes",
            Self::Whole => "Whole text",
        }
    }
}

/// What "Changes" shows for the version at `ix` of a newest-first list.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Changes {
    /// The oldest version: all of it is new.
    First(Vec<DiffLine>),
    Diff(Vec<DiffLine>),
    /// A text too long to compare.
    TooLong,
}

pub fn changes_for(versions: &[NoteVersion], ix: usize) -> Changes {
    match versions.get(ix + 1) {
        None if versions.get(ix).is_some_and(|v| v.body.lines().count() <= MAX_DIFF_LINES) => {
            Changes::First(all_added(&versions[ix].body))
        }
        None => Changes::TooLong,
        Some(before) => line_diff(&before.body, &versions[ix].body).map_or(Changes::TooLong, Changes::Diff),
    }
}

pub const FIRST_VERSION: &str = "First version";
pub const TOO_LONG_TO_COMPARE: &str = "This note is too long to compare. The whole text is shown.";

// ---- tasks: pure logic -------------------------------------------------------------

/// Whether the title of the task form allows Add and Save.
pub fn task_form_ready(title: &str) -> bool {
    !title.trim().is_empty()
}

/// The fields `task.update` sends for an edit: the new title and details where they differ from
/// the task (the title trimmed; no details count as empty details), else `None`.
pub fn task_edit_fields(task: &Task, title: &str, detail: &str) -> (Option<String>, Option<String>) {
    let title = title.trim();
    let detail = detail.trim();
    (
        (title != task.title).then(|| title.to_string()),
        (detail != task.detail.as_deref().unwrap_or("").trim()).then(|| detail.to_string()),
    )
}

pub fn remove_task_prompt() -> &'static str {
    "Remove this task?"
}

pub fn clear_done_prompt(n: usize) -> String {
    format!("Remove {n} done {}?", if n == 1 { "task" } else { "tasks" })
}

/// The statuses a card can move to: all but its own.
pub fn other_statuses(status: TaskStatus) -> Vec<TaskStatus> {
    [TaskStatus::Todo, TaskStatus::Doing, TaskStatus::Blocked, TaskStatus::Done].into_iter().filter(|s| *s != status).collect()
}

pub fn status_label(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Todo => "To do",
        TaskStatus::Doing => "Doing",
        TaskStatus::Blocked => "Blocked",
        TaskStatus::Done => "Done",
    }
}

/// The question above Remove and Cancel in the artifact detail.
pub fn remove_artifact_prompt(name: &str) -> String {
    format!("Remove {name}? The file is deleted from .metal/artifacts.")
}

// ---- state and requests ---------------------------------------------------------

/// A request to the sidecar whose answer the screen waits for.
#[derive(Clone, Debug)]
pub enum Call {
    Read { key: NoteKey, updated_at: String },
    Write { key: NoteKey, body: String },
    History { key: NoteKey, updated_at: String },
    ReadArtifact { name: String, updated_at: String },
    Merge { branch: String },
    Remove { branch: String },
    TaskCreate,
    TaskUpdate { id: u64, form: bool },
    TaskDelete,
    TasksClearDone,
    ArtifactDelete { name: String },
}

/// The text of the selected note, as far as it is known.
struct Body {
    key: NoteKey,
    /// The `updatedAt` of the note this text was asked for.
    updated_at: String,
    /// The `updatedAt` of the version the text belongs to; `None` when it is not known yet (for
    /// instance the user's own text just saved). Differs from `updated_at` while a newer version
    /// loads.
    loaded_at: Option<String>,
    text: Option<String>,
    error: Option<String>,
}

/// The text of the selected artifact, as far as it is known.
struct ArtifactText {
    name: String,
    /// The `updatedAt` of the artifact this text was asked for.
    updated_at: String,
    text: Option<String>,
    truncated: bool,
    error: Option<String>,
}

/// The note as an agent or the user outside Metal left it while the editor was open.
struct Conflict {
    body: String,
    updated_at: String,
    writer: String,
}

/// The history of the note on screen, as far as it is known.
struct History {
    key: NoteKey,
    /// The `updatedAt` of the note the list was asked for.
    updated_at: String,
    /// `None` while the first answer is on its way.
    versions: Option<Vec<NoteVersion>>,
    /// The version the user picked, as time and name; the newest shows when none or gone.
    chosen: Option<(String, String)>,
    /// What the body shows: the changes against the version before, or the whole text.
    view: HistoryView,
    error: Option<String>,
}

/// The form that adds a task or edits one.
struct TaskForm {
    /// The task being edited; `None` adds a new one.
    editing: Option<u64>,
    title: Entity<InputState>,
    detail: Entity<TextareaState>,
    /// The request is on its way.
    saving: bool,
    _subs: Vec<Subscription>,
}

/// A question on the task board that waits for a yes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TaskConfirm {
    Remove(u64),
    ClearDone,
}

struct Editor {
    key: NoteKey,
    input: Entity<TextareaState>,
    /// The body the editor started from; the text is unsaved when it differs.
    base_body: String,
    /// The `updatedAt` of the version the editor started from; sent as `baseUpdatedAt`.
    base_updated_at: String,
    saving: bool,
    error: Option<String>,
    /// Set when the sidecar refused the save because the note changed.
    conflict: Option<Conflict>,
}

pub struct State {
    tab: Tab,
    notes: Vec<Note>,
    tasks: Vec<Task>,
    artifacts: Vec<Artifact>,
    worktrees: Vec<Worktree>,
    /// The artifact the user picked, by name; none is shown until one is picked.
    artifact_selected: Option<String>,
    artifact_body: Option<ArtifactText>,
    /// The note the user picked; the first of the tab when `None` or gone.
    selected: Option<NoteKey>,
    body: Option<Body>,
    editor: Option<Editor>,
    /// Set while the note's history replaces its detail.
    history: Option<History>,
    /// A leave that waits for the answer to "Discard your changes?".
    leave: Option<Leave>,
    pending: HashMap<u64, Call>,
    /// The branch whose removal waits for a yes.
    confirm: Option<String>,
    /// The form above the board (add) or in a card (edit).
    task_form: Option<TaskForm>,
    task_confirm: Option<TaskConfirm>,
    /// The last error of an action on the board; cleared by the next action.
    task_error: Option<String>,
    /// The artifact whose removal waits for a yes.
    artifact_confirm: Option<String>,
    artifact_error: Option<String>,
    /// The last error of an action, by branch; cleared by the next list of worktrees.
    errors: HashMap<String, String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            tab: Tab::Shared,
            notes: Vec::new(),
            tasks: Vec::new(),
            artifacts: Vec::new(),
            worktrees: Vec::new(),
            artifact_selected: None,
            artifact_body: None,
            selected: None,
            body: None,
            editor: None,
            history: None,
            leave: None,
            pending: HashMap::new(),
            confirm: None,
            task_form: None,
            task_confirm: None,
            task_error: None,
            artifact_confirm: None,
            artifact_error: None,
            errors: HashMap::new(),
        }
    }
}

/// A small rounded tag with the text of a kind.
fn kind_tag(text: &'static str, fill: Hsla, color: Hsla) -> Div {
    div().flex_none().whitespace_nowrap().px_2().rounded_full().bg(fill).text_xs().text_color(color).child(text)
}

/// The panel under a note or an artifact: who wrote it and who read it.
fn access_panel(written: &'static str, no_writers: &'static str, writers: &[Access], readers: &[Access], now: i64, border: Hsla, muted: Hsla) -> Div {
    let heading = |text: &'static str| div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(text);
    h_flex()
        .flex_wrap()
        .gap_3()
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(border)
        .child(v_flex().flex_1().min_w(px(160.)).child(heading(written)).child(div().text_sm().child(access_text(writers, now, no_writers))))
        .child(v_flex().flex_1().min_w(px(160.)).child(heading("Read by")).child(div().text_sm().child(access_text(readers, now, "Nobody yet"))))
}

/// The rows of a diff: a gutter with + or \u{2212} and the line, added lines in the success colour and
/// removed ones in the danger colour, each on a faint tint of its own. Long runs of unchanged lines are folded.
fn diff_block(lines: &[DiffLine], success: Hsla, danger: Hsla, muted: Hsla) -> AnyElement {
    let row = |gutter: &'static str, text: &str, color: Option<Hsla>| {
        h_flex()
            .w_full()
            .items_start()
            .gap_2()
            .px_1()
            .when_some(color, |r, c| r.bg(c.opacity(0.12)).text_color(c))
            .child(div().flex_none().w(px(10.)).child(gutter))
            // An empty line keeps its height.
            .child(div().flex_1().min_w_0().child(if text.is_empty() { " ".to_string() } else { text.to_string() }))
    };
    let rows: Vec<AnyElement> = collapse_diff(lines)
        .into_iter()
        .map(|r| match r {
            DiffRow::Line(DiffLine::Same(text)) => row(" ", text, None).into_any_element(),
            DiffRow::Line(DiffLine::Added(text)) => row("+", text, Some(success)).into_any_element(),
            DiffRow::Line(DiffLine::Removed(text)) => row("\u{2212}", text, Some(danger)).into_any_element(),
            DiffRow::Skipped(n) => div().px_1().text_color(muted).child(skipped_text(n)).into_any_element(),
        })
        .collect();
    v_flex().w_full().children(rows).into_any_element()
}

impl AppView {
    pub(super) fn apply_memory_snapshot(&mut self, notes: Vec<Note>, tasks: Vec<Task>, artifacts: Vec<Artifact>, worktrees: Vec<Worktree>) {
        self.memory.tasks = tasks;
        if let Some(TaskConfirm::Remove(id)) = self.memory.task_confirm {
            if !self.memory.tasks.iter().any(|t| t.id == id) {
                self.memory.task_confirm = None;
            }
        }
        // A new sidecar knows nothing of the requests of the old one: ask for the body again.
        self.memory.artifact_body = None;
        self.set_artifacts(artifacts);
        self.set_worktrees(worktrees);
        self.set_notes(notes);
    }

    pub(super) fn set_notes(&mut self, notes: Vec<Note>) {
        self.memory.notes = notes;
        self.sync_memory_body();
    }

    pub(super) fn set_artifacts(&mut self, artifacts: Vec<Artifact>) {
        self.memory.artifacts = artifacts;
        self.memory.artifact_selected = kept_selection(self.memory.artifact_selected.as_deref(), &self.memory.artifacts);
        if self.memory.artifact_selected.is_none() {
            self.memory.artifact_body = None;
        }
        if self.memory.artifact_confirm.as_deref() != self.memory.artifact_selected.as_deref() {
            self.memory.artifact_confirm = None;
        }
        self.sync_artifact_body();
    }

    /// Makes the text on screen belong to the artifact on screen: asks for it when the artifact was
    /// picked or written again. Nothing is asked while another tab is open; picking the tab asks.
    fn sync_artifact_body(&mut self) {
        if self.memory.tab != Tab::Artifacts {
            return;
        }
        let Some(artifact) = self.memory.artifact_selected.as_deref().and_then(|n| self.memory.artifacts.iter().find(|a| a.name == n)) else {
            return;
        };
        let have = self.memory.artifact_body.as_ref().map(|b| (b.name.as_str(), b.updated_at.as_str()));
        if !needs_read(have, artifact) {
            return;
        }
        let (name, updated_at) = (artifact.name.clone(), artifact.updated_at.clone());
        // Keep the old text while the new one loads, so the pane does not flash.
        let (text, truncated) = match self.memory.artifact_body.take().filter(|b| b.name == name) {
            Some(b) => (b.text, b.truncated),
            None => (None, false),
        };
        let error = match self.request(Command::ArtifactRead { name: name.clone() }) {
            Some(id) => {
                self.memory.pending.insert(id, Call::ReadArtifact { name: name.clone(), updated_at: updated_at.clone() });
                None
            }
            None => Some("The sidecar is not running.".to_string()),
        };
        self.memory.artifact_body = Some(ArtifactText { name, updated_at, text, truncated, error });
    }

    fn select_artifact(&mut self, name: String, cx: &mut Context<Self>) {
        let failed = self.memory.artifact_body.as_ref().is_some_and(|b| b.error.is_some());
        if self.memory.artifact_selected.as_deref() == Some(name.as_str()) && !failed {
            return;
        }
        self.memory.artifact_selected = Some(name);
        (self.memory.artifact_confirm, self.memory.artifact_error) = (None, None);
        // Another artifact, or the same one after a failure: start over.
        self.memory.artifact_body = None;
        self.sync_artifact_body();
        cx.notify();
    }

    pub(super) fn upsert_task(&mut self, task: Task) {
        match self.memory.tasks.iter_mut().find(|t| t.id == task.id) {
            Some(existing) => *existing = task,
            None => self.memory.tasks.push(task),
        }
    }

    /// `tasks.removed`: the tasks are gone; a form or a question about one of them closes.
    pub(super) fn remove_tasks(&mut self, ids: &[u64]) {
        self.memory.tasks.retain(|t| !ids.contains(&t.id));
        if self.memory.task_form.as_ref().and_then(|f| f.editing).is_some_and(|id| ids.contains(&id)) {
            self.memory.task_form = None;
        }
        if matches!(self.memory.task_confirm, Some(TaskConfirm::Remove(id)) if ids.contains(&id)) {
            self.memory.task_confirm = None;
        }
    }

    /// The first thing every action on the board does.
    fn begin_task_action(&mut self) {
        self.memory.task_error = None;
    }

    fn task_call(&mut self, command: Command, call: Call) -> bool {
        match self.request(command) {
            Some(id) => {
                self.memory.pending.insert(id, call);
                true
            }
            None => {
                self.memory.task_error = Some("The sidecar is not running.".into());
                false
            }
        }
    }

    fn open_task_form(&mut self, editing: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_task_action();
        self.memory.task_confirm = None;
        let task = editing.and_then(|id| self.memory.tasks.iter().find(|t| t.id == id));
        if editing.is_some() && task.is_none() {
            return;
        }
        let (title_text, detail_text) = task.map(|t| (t.title.clone(), t.detail.clone().unwrap_or_default())).unwrap_or_default();
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("What needs doing"));
        let detail = cx.new(|cx| TextareaState::new(window, cx).placeholder("Details, if the title is not enough"));
        title.update(cx, |input, cx| input.set_value(title_text, window, cx));
        detail.update(cx, |input, cx| input.set_value(detail_text, window, cx));
        let subs = vec![text_input_sub(&title, cx), textarea_sub(&detail, cx)];
        self.memory.task_form = Some(TaskForm { editing, title, detail, saving: false, _subs: subs });
        cx.notify();
    }

    fn close_task_form(&mut self, cx: &mut Context<Self>) {
        self.begin_task_action();
        self.memory.task_form = None;
        cx.notify();
    }

    /// Add or Save: sends the form. An edit that changed nothing just closes.
    fn save_task_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.memory.task_form.as_ref().filter(|f| !f.saving) else { return };
        let (title, detail) = (form.title.read(cx).value().to_string(), form.detail.read(cx).value().to_string());
        if !task_form_ready(&title) {
            return;
        }
        let editing = form.editing;
        self.begin_task_action();
        let (command, call) = match editing {
            None => (Command::TaskCreate { title: title.trim().to_string(), detail: detail.trim().to_string() }, Call::TaskCreate),
            Some(id) => {
                let Some(task) = self.memory.tasks.iter().find(|t| t.id == id) else { return };
                let (title, detail) = task_edit_fields(task, &title, &detail);
                if title.is_none() && detail.is_none() {
                    self.memory.task_form = None;
                    cx.notify();
                    return;
                }
                (Command::TaskUpdate { id, title, detail, status: None, note: None }, Call::TaskUpdate { id, form: true })
            }
        };
        if self.task_call(command, call) {
            if let Some(form) = self.memory.task_form.as_mut() {
                form.saving = true;
            }
        }
        cx.notify();
    }

    fn set_task_status(&mut self, id: u64, status: TaskStatus, cx: &mut Context<Self>) {
        self.begin_task_action();
        let command = Command::TaskUpdate { id, title: None, detail: None, status: Some(status), note: None };
        self.task_call(command, Call::TaskUpdate { id, form: false });
        cx.notify();
    }

    fn ask_remove_task(&mut self, id: u64, cx: &mut Context<Self>) {
        self.begin_task_action();
        self.memory.task_confirm = Some(TaskConfirm::Remove(id));
        cx.notify();
    }

    fn ask_clear_done(&mut self, cx: &mut Context<Self>) {
        self.begin_task_action();
        self.memory.task_confirm = Some(TaskConfirm::ClearDone);
        cx.notify();
    }

    fn cancel_task_confirm(&mut self, cx: &mut Context<Self>) {
        self.begin_task_action();
        self.memory.task_confirm = None;
        cx.notify();
    }

    fn confirm_task_question(&mut self, confirm: TaskConfirm, cx: &mut Context<Self>) {
        self.begin_task_action();
        self.memory.task_confirm = None;
        match confirm {
            TaskConfirm::Remove(id) => self.task_call(Command::TaskDelete { id }, Call::TaskDelete),
            TaskConfirm::ClearDone => self.task_call(Command::TasksClearDone {}, Call::TasksClearDone),
        };
        cx.notify();
    }

    fn ask_remove_artifact(&mut self, name: String, cx: &mut Context<Self>) {
        self.memory.artifact_error = None;
        self.memory.artifact_confirm = Some(name);
        cx.notify();
    }

    fn cancel_remove_artifact(&mut self, cx: &mut Context<Self>) {
        self.memory.artifact_confirm = None;
        cx.notify();
    }

    fn remove_artifact(&mut self, name: String, cx: &mut Context<Self>) {
        self.memory.artifact_error = None;
        self.memory.artifact_confirm = None;
        if let Some(id) = self.request(Command::ArtifactDelete { name: name.clone() }) {
            self.memory.pending.insert(id, Call::ArtifactDelete { name });
        } else {
            self.memory.artifact_error = Some("The sidecar is not running.".into());
        }
        cx.notify();
    }

    pub(super) fn set_worktrees(&mut self, worktrees: Vec<Worktree>) {
        self.memory.errors.clear();
        self.memory.confirm = self.memory.confirm.take().filter(|b| worktrees.iter().any(|w| &w.branch == b && can_remove(w)));
        self.memory.worktrees = worktrees;
    }

    /// The note the detail pane shows, as key and `updatedAt`; `None` on the other tabs.
    fn shown_note(&self) -> Option<(NoteKey, String)> {
        let list = notes_in_tab(&self.memory.notes, self.memory.tab);
        selected_note(&list, self.memory.selected.as_ref()).map(|n| (note_key(n), n.updated_at.clone()))
    }

    /// Makes the text on screen belong to the note on screen: asks for it when the note changed or
    /// was written again, and drops an editor that belongs to another note.
    pub(super) fn sync_memory_body(&mut self) {
        self.sync_history();
        let Some((key, updated_at)) = self.shown_note() else { return };
        if self.memory.editor.as_ref().is_some_and(|e| e.key != key) {
            self.close_editor();
        }
        if self.memory.body.as_ref().is_some_and(|b| b.key == key && b.updated_at == updated_at) {
            return;
        }
        // Keep the old text while the new one loads, so the pane does not flash.
        let (text, loaded_at) = match self.memory.body.take().filter(|b| b.key == key) {
            Some(b) => (b.text, b.loaded_at),
            None => (None, None),
        };
        let command = Command::MemoryRead { scope: key.scope, role: key.role.clone(), path: key.path.clone() };
        let error = match self.request(command) {
            Some(id) => {
                self.memory.pending.insert(id, Call::Read { key: key.clone(), updated_at: updated_at.clone() });
                None
            }
            None => Some("The sidecar is not running.".to_string()),
        };
        self.memory.body = Some(Body { key, updated_at, loaded_at, text, error });
    }

    /// Keeps the history on screen in step with the note: it goes when its note is no longer shown,
    /// and the list is asked for again when the note was written again.
    fn sync_history(&mut self) {
        let Some(history) = self.memory.history.as_ref() else { return };
        let Some((key, updated_at)) = self.shown_note().filter(|(key, _)| *key == history.key) else {
            self.memory.history = None;
            return;
        };
        if history.updated_at != updated_at {
            self.ask_history(key, updated_at);
        }
    }

    /// Asks for the versions of a note and keeps the old list on screen until the answer comes.
    fn ask_history(&mut self, key: NoteKey, updated_at: String) {
        let (versions, chosen, view) = match self.memory.history.take().filter(|h| h.key == key) {
            Some(h) => (h.versions, h.chosen, h.view),
            None => (None, None, HistoryView::default()),
        };
        let command = Command::MemoryHistory { scope: key.scope, role: key.role.clone(), path: key.path.clone() };
        let error = match self.request(command) {
            Some(id) => {
                self.memory.pending.insert(id, Call::History { key: key.clone(), updated_at: updated_at.clone() });
                None
            }
            None => Some("The sidecar is not running.".to_string()),
        };
        self.memory.history = Some(History { key, updated_at, versions, chosen, view, error });
    }

    /// The History button: replaces the note's detail with its versions.
    fn open_history(&mut self, cx: &mut Context<Self>) {
        if self.memory.editor.is_some() {
            return;
        }
        if let Some((key, updated_at)) = self.shown_note() {
            self.ask_history(key, updated_at);
            cx.notify();
        }
    }

    fn close_history(&mut self, cx: &mut Context<Self>) {
        self.memory.history = None;
        cx.notify();
    }

    fn set_history_view(&mut self, view: HistoryView, cx: &mut Context<Self>) {
        if let Some(history) = self.memory.history.as_mut() {
            history.view = view;
            cx.notify();
        }
    }

    fn select_version(&mut self, time: String, name: String, cx: &mut Context<Self>) {
        if let Some(history) = self.memory.history.as_mut() {
            history.chosen = Some((time, name));
            cx.notify();
        }
    }

    /// The text of the note as it is now, when it is at hand and belongs to the shown version.
    fn present_body(&self, note: &Note) -> Option<&str> {
        let body = self.memory.body.as_ref().filter(|b| b.key == note_key(note))?;
        let current = body.loaded_at.as_deref().is_none_or(|at| at == note.updated_at);
        body.text.as_deref().filter(|_| current)
    }

    /// "Restore in editor": opens the editor with the text of the picked version. Nothing is written.
    fn restore_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(history) = self.memory.history.as_ref() else { return };
        let Some(versions) = history.versions.as_deref() else { return };
        let Some(text) = selected_version(versions, history.chosen.as_ref()).map(|v| v.body.clone()) else { return };
        self.open_editor(Some(text), window, cx);
    }

    fn close_editor(&mut self) {
        self.memory.editor = None;
        self.memory.leave = None;
    }

    /// The note the detail pane shows, as a key.
    fn shown_key(&self) -> Option<NoteKey> {
        self.shown_note().map(|(key, _)| key)
    }

    /// Whether an open editor holds text that is not saved.
    fn editor_unsaved(&self, cx: &App) -> bool {
        self.memory.editor.as_ref().is_some_and(|e| is_unsaved(e.input.read(cx).value().as_ref(), &e.base_body))
    }

    /// Carries out a request to close the editor, pick a note or pick a tab, or asks first when
    /// the editor holds unsaved text.
    fn request_leave(&mut self, leave: Leave, cx: &mut Context<Self>) {
        match decide_leave(&leave, self.memory.tab, self.shown_key().as_ref(), self.editor_unsaved(cx)) {
            Decision::Nothing => {}
            Decision::Now => self.perform_leave(leave, cx),
            Decision::Ask => {
                self.memory.leave = Some(leave);
                cx.notify();
            }
        }
    }

    fn perform_leave(&mut self, leave: Leave, cx: &mut Context<Self>) {
        let (tab, selected) = landing(&leave, self.memory.tab, self.memory.selected.take());
        let to_worktrees = tab == Tab::Worktrees && self.memory.tab != Tab::Worktrees;
        self.close_editor();
        self.memory.history = None;
        self.memory.tab = tab;
        self.memory.selected = selected;
        self.sync_memory_body();
        self.sync_artifact_body();
        if to_worktrees {
            self.refresh_worktrees();
        }
        cx.notify();
    }

    fn discard_changes(&mut self, cx: &mut Context<Self>) {
        if let Some(leave) = self.memory.leave.take() {
            self.perform_leave(leave, cx);
        }
    }

    fn keep_editing(&mut self, cx: &mut Context<Self>) {
        self.memory.leave = None;
        cx.notify();
    }

    /// Asks the sidecar to look at the worktrees; the answer is null and a change arrives as
    /// `worktrees.updated`.
    pub(super) fn memory_opened(&mut self) {
        self.memory.history = None;
        if self.memory.tab == Tab::Worktrees {
            self.refresh_worktrees();
        }
    }

    pub(super) fn refresh_worktrees(&mut self) {
        if self.has_project {
            self.request(Command::WorktreesRefresh {});
        }
    }

    fn select_note(&mut self, key: NoteKey, cx: &mut Context<Self>) {
        self.request_leave(Leave::Select(key), cx);
    }

    fn select_memory_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.request_leave(Leave::Tab(tab), cx);
    }

    fn start_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_editor(None, window, cx);
    }

    /// Opens the editor on the shown note. It starts from the text of the note; `initial` is what
    /// the editor holds at first (a restored version), so it counts as unsaved when it differs.
    fn open_editor(&mut self, initial: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(body) = self.memory.body.as_ref() else { return };
        let (Some(text), true) = (body.text.clone(), self.memory.editor.is_none()) else { return };
        let key = body.key.clone();
        let base_updated_at = body.loaded_at.clone().unwrap_or_else(|| body.updated_at.clone());
        let input = cx.new(|cx| TextareaState::new(window, cx));
        let shown = initial.unwrap_or_else(|| text.clone());
        input.update(cx, |state, cx| state.set_value(shown, window, cx));
        self.memory.history = None;
        self.memory.leave = None;
        self.memory.editor = Some(Editor { key, input, base_body: text, base_updated_at, saving: false, error: None, conflict: None });
        cx.notify();
    }

    fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        self.request_leave(Leave::Close, cx);
    }

    fn save_edit(&mut self, cx: &mut Context<Self>) {
        self.send_write(cx);
    }

    /// "Overwrite with mine": writes again, based on the version the other writer left, so a third
    /// change in between is caught as well.
    fn overwrite_edit(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.memory.editor.as_mut().filter(|e| !e.saving) else { return };
        if let Some(conflict) = editor.conflict.as_ref() {
            editor.base_updated_at = conflict.updated_at.clone();
        }
        self.send_write(cx);
    }

    /// "Keep theirs": the user's text is dropped and the note is shown as it is now.
    fn keep_theirs(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.memory.editor.as_ref().filter(|e| !e.saving) else { return };
        let (key, conflict) = (editor.key.clone(), editor.conflict.as_ref().map(|c| (c.body.clone(), c.updated_at.clone())));
        self.close_editor();
        if let (Some((text, updated_at)), Some(shown)) = (conflict, self.memory.body.as_mut().filter(|b| b.key == key)) {
            (shown.text, shown.loaded_at, shown.error) = (Some(text), Some(updated_at), None);
        }
        cx.notify();
    }

    /// "Back to editing": the conflict panel goes, the text and the remembered base stay.
    fn back_to_editing(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.memory.editor.as_mut().filter(|e| !e.saving) {
            editor.conflict = None;
            editor.error = None;
        }
        cx.notify();
    }

    fn send_write(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.memory.editor.as_mut().filter(|e| !e.saving) else { return };
        let (key, body) = (editor.key.clone(), editor.input.read(cx).value().to_string());
        let base_updated_at = Some(editor.base_updated_at.clone());
        editor.saving = true;
        editor.error = None;
        let command =
            Command::MemoryWrite { scope: key.scope, role: key.role.clone(), path: key.path.clone(), body: body.clone(), base_updated_at };
        match self.request(command) {
            Some(id) => {
                self.memory.pending.insert(id, Call::Write { key, body });
            }
            None => {
                if let Some(editor) = self.memory.editor.as_mut() {
                    editor.saving = false;
                    editor.error = Some("The sidecar is not running.".into());
                }
            }
        }
        cx.notify();
    }

    fn worktree(&self, branch: &str) -> Option<&Worktree> {
        self.memory.worktrees.iter().find(|w| w.branch == branch)
    }

    fn busy(&self, branch: &str) -> bool {
        self.memory.pending.values().any(|c| matches!(c, Call::Merge { branch: b } | Call::Remove { branch: b } if b == branch))
    }

    fn merge_worktree(&mut self, branch: String, cx: &mut Context<Self>) {
        if !self.worktree(&branch).is_some_and(can_merge) || self.busy(&branch) {
            return;
        }
        self.memory.errors.remove(&branch);
        self.memory.confirm = None;
        if let Some(id) = self.request(Command::WorktreeMerge { branch: branch.clone() }) {
            self.memory.pending.insert(id, Call::Merge { branch });
        }
        cx.notify();
    }

    /// The Remove button: asks first when something would be lost.
    fn ask_remove_worktree(&mut self, branch: String, cx: &mut Context<Self>) {
        let Some(worktree) = self.worktree(&branch).filter(|w| can_remove(w)) else { return };
        if removal_warning(worktree).is_some() {
            self.memory.errors.remove(&branch);
            self.memory.confirm = Some(branch);
            cx.notify();
        } else {
            self.remove_worktree(branch, false, cx);
        }
    }

    fn remove_worktree(&mut self, branch: String, force: bool, cx: &mut Context<Self>) {
        if !self.worktree(&branch).is_some_and(can_remove) || self.busy(&branch) {
            return;
        }
        self.memory.errors.remove(&branch);
        self.memory.confirm = None;
        if let Some(id) = self.request(Command::WorktreeRemove { branch: branch.clone(), force }) {
            self.memory.pending.insert(id, Call::Remove { branch });
        }
        cx.notify();
    }

    /// The pending call for this request id, if the memory screen made it.
    pub(super) fn take_memory_call(&mut self, id: i64) -> Option<Call> {
        u64::try_from(id).ok().and_then(|id| self.memory.pending.remove(&id))
    }

    /// Handles the answer to a request made by this screen.
    pub(super) fn finish_memory_call(&mut self, call: Call, response: proto::Response) {
        let error = (!response.ok).then(|| response.error.clone().unwrap_or_else(|| "The request failed.".into()));
        match call {
            Call::Read { key, updated_at } => {
                let Some(body) = self.memory.body.as_mut().filter(|b| b.key == key && b.updated_at == updated_at) else { return };
                match error {
                    Some(error) => body.error = Some(error),
                    None => match serde_json::from_value::<proto::MemoryBody>(response.result) {
                        Ok(result) => (body.text, body.loaded_at, body.error) = (Some(result.body), Some(updated_at), None),
                        Err(_) => body.error = Some("The sidecar answered without the text of the note.".into()),
                    },
                }
            }
            Call::ReadArtifact { name, updated_at } => {
                if self.memory.artifact_selected.as_deref() != Some(name.as_str()) {
                    return;
                }
                let Some(body) = self.memory.artifact_body.as_mut().filter(|b| b.name == name && b.updated_at == updated_at) else { return };
                match error {
                    Some(error) => body.error = Some(error),
                    None => match serde_json::from_value::<proto::ArtifactBody>(response.result) {
                        Ok(result) => (body.text, body.truncated, body.error) = (Some(result.body), result.truncated, None),
                        Err(_) => body.error = Some("The sidecar answered without the text of the artifact.".into()),
                    },
                }
            }
            Call::History { key, updated_at } => {
                let Some(history) = self.memory.history.as_mut().filter(|h| h.key == key && h.updated_at == updated_at) else { return };
                match error {
                    Some(error) => history.error = Some(error),
                    None => match serde_json::from_value::<proto::NoteHistory>(response.result) {
                        Ok(result) => {
                            history.chosen = kept_version(history.chosen.take(), &result.versions);
                            (history.versions, history.error) = (Some(result.versions), None);
                        }
                        Err(_) => history.error = Some("The sidecar answered without the history of the note.".into()),
                    },
                }
            }
            Call::Write { key, body } => {
                let Some(editor) = self.memory.editor.as_mut().filter(|e| e.key == key) else { return };
                if let Some(error) = error {
                    (editor.saving, editor.error) = (false, Some(error));
                    return;
                }
                // An answer that is not a result with a `conflict` field counts as saved.
                let conflict = serde_json::from_value::<proto::MemoryWriteResult>(response.result).ok().and_then(|r| r.conflict);
                if let Some(conflict) = conflict {
                    editor.saving = false;
                    editor.conflict = Some(Conflict { body: conflict.body, updated_at: conflict.updated_at, writer: conflict.writer });
                    return;
                }
                self.close_editor();
                // Show the saved text at once; `memory.updated` makes the screen read it again.
                if let Some(shown) = self.memory.body.as_mut().filter(|b| b.key == key) {
                    (shown.text, shown.loaded_at, shown.error) = (Some(body), None, None);
                }
            }
            Call::Merge { branch } | Call::Remove { branch } => {
                if let Some(error) = error {
                    self.memory.errors.insert(branch, error);
                }
            }
            Call::TaskCreate => match error {
                Some(error) => {
                    self.memory.task_error = Some(error);
                    if let Some(form) = self.memory.task_form.as_mut().filter(|f| f.editing.is_none()) {
                        form.saving = false;
                    }
                }
                None => {
                    if self.memory.task_form.as_ref().is_some_and(|f| f.editing.is_none()) {
                        self.memory.task_form = None;
                    }
                }
            },
            Call::TaskUpdate { id, form } => match error {
                Some(error) => {
                    self.memory.task_error = Some(error);
                    if let Some(f) = self.memory.task_form.as_mut().filter(|f| f.editing == Some(id)) {
                        f.saving = false;
                    }
                }
                None => {
                    if form && self.memory.task_form.as_ref().is_some_and(|f| f.editing == Some(id)) {
                        self.memory.task_form = None;
                    }
                }
            },
            Call::TaskDelete | Call::TasksClearDone => {
                if let Some(error) = error {
                    self.memory.task_error = Some(error);
                }
            }
            Call::ArtifactDelete { name } => {
                if let Some(error) = error {
                    self.memory.artifact_error = Some(format!("Could not remove {name}: {error}"));
                }
            }
        }
    }

    // ---- rendering ----------------------------------------------------------------

    /// The segmented control shown in the toolbar.
    pub(super) fn render_memory_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let counts = tab_counts(&self.memory.notes, &self.memory.tasks, &self.memory.artifacts, &self.memory.worktrees);
        let items: Vec<AnyElement> = Tab::ALL
            .iter()
            .zip(counts)
            .map(|(&tab, n)| {
                seg_item(("memory-tab", tab as usize), format!("{} {n}", tab.label()), self.memory.tab == tab, false, cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_memory_tab(tab, cx)))
                    .into_any_element()
            })
            .collect();
        // Wraps onto a second line when the title bar is too narrow; a label never breaks inside itself.
        h_flex().flex_wrap().gap_x_0p5().gap_y_0p5().p_0p5().rounded_lg().bg(cx.theme().secondary).whitespace_nowrap().min_w_0().children(items)
    }

    pub(super) fn render_memory(&self, window_width: f32, window_height: f32, cx: &mut Context<Self>) -> AnyElement {
        let content = match self.memory.tab {
            Tab::Shared | Tab::Role => self.render_notes(window_height, cx),
            Tab::Tasks => self.render_tasks(window_width, cx),
            Tab::Artifacts => self.render_artifacts(window_height, cx),
            Tab::Worktrees => self.render_worktrees(cx),
        };
        div().id("memory").flex_1().min_w_0().h_full().overflow_y_scroll().p_4().child(content).into_any_element()
    }

    fn render_notes(&self, window_height: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, active, hover) = (theme.border, theme.muted_foreground, theme.list_active, theme.list_hover);
        let mono = theme.mono_font_family.clone();
        let tab = self.memory.tab;
        let now = resume_time::now_epoch();
        let list = notes_in_tab(&self.memory.notes, tab);
        let selected = selected_note(&list, self.memory.selected.as_ref());
        let selected_key = selected.map(note_key);

        let rows: Vec<AnyElement> = list
            .iter()
            .enumerate()
            .map(|(ix, note)| {
                let key = note_key(note);
                let is_selected = selected_key.as_ref() == Some(&key);
                v_flex()
                    .id(("note-row", ix))
                    .px_2()
                    .py_1p5()
                    .rounded_md()
                    .cursor_pointer()
                    .when(is_selected, |d| d.bg(active))
                    .hover(move |s| s.bg(hover))
                    .child(div().truncate().text_sm().font_family(mono.clone()).child(display_path(note)))
                    .child(div().truncate().text_xs().text_color(muted).child(note_meta(note, now)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_note(key.clone(), cx)))
                    .into_any_element()
            })
            .collect();

        let list_card = v_flex()
            .w(px(260.))
            .flex_none()
            .p_1()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .child(div().px_2().py_1p5().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(list_title(tab)))
            .children(rows);

        let Some(note) = selected else {
            return v_flex()
                .gap_3()
                .child(div().text_color(muted).child(empty_notes_text(tab)))
                .into_any_element();
        };
        let detail = match self.memory.history.as_ref().filter(|h| h.key == note_key(note)) {
            Some(history) => self.render_history(note, history, now, window_height, cx).into_any_element(),
            None => self.render_note_detail(note, now, window_height, cx).into_any_element(),
        };
        h_flex().flex_wrap().items_start().gap_4().child(list_card).child(detail).into_any_element()
    }

    /// The history of a note in place of its detail: the versions in a short scrolling list, the
    /// text of the picked one below.
    fn render_history(&self, note: &Note, history: &History, now: i64, window_height: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted, danger, fill, active, hover) =
            (theme.border, theme.muted_foreground, theme.danger, theme.secondary, theme.list_active, theme.list_hover);
        let mono = theme.mono_font_family.clone();
        let title = h_flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(div().min_w_0().font_family(mono.clone()).font_weight(FontWeight::SEMIBOLD).child(display_path(note)))
            .child(div().text_color(muted).child("History"))
            .child(div().flex_1())
            .child(
                Button::new("history-back")
                    .small()
                    .label("Back to note")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_history(cx))),
            );

        let content = match (history.versions.as_deref(), history.error.as_ref()) {
            (_, Some(error)) => div().text_sm().text_color(danger).child(error.clone()).into_any_element(),
            (None, None) => div().text_sm().text_color(muted).child("Loading\u{2026}").into_any_element(),
            (Some([]), None) => div().text_sm().text_color(muted).child("No history recorded for this note yet.").into_any_element(),
            (Some(versions), None) => {
                let picked = selected_version(versions, history.chosen.as_ref());
                let newest_current =
                    versions.first().is_some_and(|v| newest_is_current(v, self.present_body(note), &note.updated_at));
                let rows: Vec<AnyElement> = versions
                    .iter()
                    .enumerate()
                    .map(|(ix, version)| {
                        let is_selected = picked.is_some_and(|p| std::ptr::eq(p, version));
                        let (time, name) = (version.time.clone(), version.name.clone());
                        v_flex()
                            .id(("history-row", ix))
                            .px_2()
                            .py_1p5()
                            .rounded_md()
                            .cursor_pointer()
                            .when(is_selected, |d| d.bg(active))
                            .hover(move |s| s.bg(hover))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(div().flex_1().min_w_0().truncate().text_sm().child(version.name.clone()))
                                    .when(ix == 0 && newest_current, |row| row.child(kind_tag("Current", fill, muted))),
                            )
                            .child(div().truncate().text_xs().text_color(muted).child(version_meta(version, now)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_version(time.clone(), name.clone(), cx)))
                            .into_any_element()
                    })
                    .collect();
                let list = div()
                    .id("history-list")
                    .w_full()
                    .max_h(px(history_list_max_height(window_height)))
                    .overflow_y_scroll()
                    .p_1()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .child(v_flex().children(rows));
                let picked_is_current = newest_current && picked.is_some_and(|p| std::ptr::eq(p, &versions[0]));
                let can_restore = !picked_is_current && self.memory.body.as_ref().is_some_and(|b| b.key == note_key(note) && b.text.is_some());
                let heading = picked.map(|v| format!("{} \u{b7} {}", v.name, time_label(&v.time, now))).unwrap_or_default();
                let picked_ix = picked.and_then(|p| versions.iter().position(|v| std::ptr::eq(v, p)));
                let (success, danger) = (cx.theme().success, cx.theme().danger);
                // The body: the whole text, or the lines that changed against the version before.
                let (body, note) = match (history.view, picked_ix) {
                    (HistoryView::Changes, Some(ix)) => match changes_for(versions, ix) {
                        Changes::First(lines) => (diff_block(&lines, success, danger, muted), Some(FIRST_VERSION)),
                        Changes::Diff(lines) => (diff_block(&lines, success, danger, muted), None),
                        Changes::TooLong => (div().child(picked.map(|v| v.body.clone()).unwrap_or_default()).into_any_element(), Some(TOO_LONG_TO_COMPARE)),
                    },
                    _ => (div().child(picked.map(|v| v.body.clone()).unwrap_or_default()).into_any_element(), None),
                };
                let view_items: Vec<AnyElement> = HistoryView::ALL
                    .iter()
                    .map(|&view| {
                        seg_item(("history-view", view as usize), view.label().into(), history.view == view, false, cx)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_history_view(view, cx)))
                            .into_any_element()
                    })
                    .collect();
                v_flex()
                    .gap_3()
                    .child(list)
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .items_center()
                            .child(div().min_w_0().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(heading))
                            .child(div().flex_1())
                            .child(seg_group(view_items, cx))
                            .when(!picked_is_current, |row| {
                                row.child(
                                    Button::new("history-restore")
                                        .small()
                                        .label("Restore in editor")
                                        .disabled(!can_restore)
                                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.restore_version(window, cx))),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id("history-body")
                            .w_full()
                            .max_h(px(artifact_body_max_height(window_height)))
                            .overflow_y_scroll()
                            .p_3()
                            .rounded_lg()
                            .bg(fill)
                            .text_sm()
                            .font_family(mono)
                            .child(body),
                    )
                    .when_some(note, |col, note| col.child(div().text_xs().text_color(muted).child(note)))
                    .into_any_element()
            }
        };

        v_flex().flex_1().min_w(px(260.)).gap_3().child(title).child(content)
    }

    fn render_note_detail(&self, note: &Note, now: i64, window_height: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted, danger, fill, warning) = (theme.border, theme.muted_foreground, theme.danger, theme.secondary, theme.warning);
        let mono = theme.mono_font_family.clone();
        let key = note_key(note);
        let body = self.memory.body.as_ref().filter(|b| b.key == key);
        let editor = self.memory.editor.as_ref().filter(|e| e.key == key);
        let loaded = body.is_some_and(|b| b.text.is_some());

        let in_conflict = editor.is_some_and(|e| e.conflict.is_some());
        let actions = match editor {
            // The conflict panel has its own buttons.
            Some(_) if in_conflict => h_flex().gap_2(),
            Some(editor) => h_flex()
                .gap_2()
                .child(
                    Button::new("note-save")
                        .primary()
                        .small()
                        .label("Save")
                        .disabled(editor.saving)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save_edit(cx))),
                )
                .child(
                    Button::new("note-cancel")
                        .small()
                        .label("Cancel")
                        .disabled(editor.saving)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_edit(cx))),
                ),
            None => h_flex()
                .gap_2()
                .child(
                    Button::new("note-edit")
                        .small()
                        .label("Edit")
                        .disabled(!loaded)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.start_edit(window, cx))),
                )
                .child(
                    Button::new("note-history")
                        .small()
                        .label("History")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_history(cx))),
                ),
        };

        // "Discard your changes to <path>?" above the editor.
        let discard_row = editor.and(self.memory.leave.as_ref()).map(|_| {
            h_flex()
                .flex_wrap()
                .gap_2()
                .items_center()
                .child(div().min_w_0().text_sm().text_color(warning).child(discard_prompt(&display_path(note))))
                .child(
                    h_flex()
                        .flex_none()
                        .gap_1()
                        .child(
                            Button::new("note-discard")
                                .xsmall()
                                .danger()
                                .label("Discard")
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.discard_changes(cx))),
                        )
                        .child(
                            Button::new("note-keep-editing")
                                .xsmall()
                                .label("Keep editing")
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.keep_editing(cx))),
                        ),
                )
        });
        // The note changed under the editor.
        let notice = editor.filter(|_| !in_conflict).and_then(|e| changed_notice(note, &e.base_updated_at, now));

        let max_block = version_block_max_height(window_height);
        let version = |id: &'static str, title: &'static str, text: String| {
            v_flex().gap_1().child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(title)).child(
                div()
                    .id(id)
                    .w_full()
                    .max_h(px(max_block))
                    .overflow_y_scroll()
                    .p_3()
                    .rounded_lg()
                    .bg(fill)
                    .text_sm()
                    .font_family(mono.clone())
                    .child(text),
            )
        };

        let text_block = match (editor, body) {
            (Some(editor), _) => match editor.conflict.as_ref() {
                Some(conflict) => v_flex()
                    .gap_3()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(conflict_heading(&conflict.writer, &conflict.updated_at, now)))
                    .child(version("conflict-theirs", "Their version", conflict.body.clone()))
                    .child(version("conflict-mine", "Your version", editor.input.read(cx).value().to_string()))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                Button::new("conflict-overwrite")
                                    .small()
                                    .danger()
                                    .label("Overwrite with mine")
                                    .disabled(editor.saving)
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.overwrite_edit(cx))),
                            )
                            .child(
                                Button::new("conflict-theirs")
                                    .small()
                                    .label("Keep theirs")
                                    .disabled(editor.saving)
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.keep_theirs(cx))),
                            )
                            .child(
                                Button::new("conflict-back")
                                    .small()
                                    .primary()
                                    .label("Back to editing")
                                    .disabled(editor.saving)
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.back_to_editing(cx))),
                            ),
                    )
                    .into_any_element(),
                None => Textarea::new(&editor.input).h(px(300.)).font_family(mono.clone()).into_any_element(),
            },
            (None, Some(Body { text: Some(text), .. })) => {
                div().p_3().rounded_lg().bg(fill).text_sm().font_family(mono.clone()).child(text.clone()).into_any_element()
            }
            (None, Some(Body { error: Some(error), .. })) => div().text_sm().text_color(danger).child(error.clone()).into_any_element(),
            _ => div().text_sm().text_color(muted).child("Loading\u{2026}").into_any_element(),
        };

        v_flex()
            .flex_1()
            .min_w(px(260.))
            .gap_3()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .child(div().min_w_0().font_family(mono).font_weight(FontWeight::SEMIBOLD).child(display_path(note)))
                    .child(div().flex_1())
                    .child(actions),
            )
            .when_some(discard_row, |col, row| col.child(row))
            .when_some(notice, |col, text| col.child(div().text_sm().text_color(warning).child(text)))
            .child(text_block)
            .when_some(editor.and_then(|e| e.error.clone()), |col, error| col.child(div().text_xs().text_color(danger).child(error)))
            .child(access_panel("Written by", "Nobody yet", &note.writers, &note.readers, now, border, muted))
    }

    fn render_artifacts(&self, window_height: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, active, hover, secondary) = (theme.border, theme.muted_foreground, theme.list_active, theme.list_hover, theme.secondary);
        let mono = theme.mono_font_family.clone();
        let now = resume_time::now_epoch();
        if self.memory.artifacts.is_empty() {
            return v_flex()
                .gap_1()
                .child(div().font_weight(FontWeight::SEMIBOLD).child("No artifacts yet"))
                .child(div().text_color(muted).child(ARTIFACTS_HINT))
                .into_any_element();
        }
        let list = artifacts_sorted(&self.memory.artifacts);
        let selected = self.memory.artifact_selected.as_deref().and_then(|n| list.iter().copied().find(|a| a.name == n));

        let rows: Vec<AnyElement> = list
            .iter()
            .enumerate()
            .map(|(ix, artifact)| {
                let name = artifact.name.clone();
                let is_selected = selected.is_some_and(|s| s.name == artifact.name);
                v_flex()
                    .id(("artifact-row", ix))
                    .px_2()
                    .py_1p5()
                    .rounded_md()
                    .cursor_pointer()
                    .when(is_selected, |d| d.bg(active))
                    .hover(move |s| s.bg(hover))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().flex_1().min_w_0().truncate().text_sm().font_family(mono.clone()).child(artifact.name.clone()))
                            .when_some(artifact_tag(artifact.kind), |row, tag| row.child(kind_tag(tag, secondary, muted)))
                            .child(div().flex_none().whitespace_nowrap().text_xs().text_color(muted).child(time_label(&artifact.updated_at, now))),
                    )
                    .child(div().truncate().text_xs().text_color(muted).child(artifact_meta(artifact)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_artifact(name.clone(), cx)))
                    .into_any_element()
            })
            .collect();

        let list_card = v_flex()
            .w(px(260.))
            .flex_none()
            .p_1()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .child(div().px_2().py_1p5().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("Handed between agents by name"))
            .children(rows)
            .child(div().px_2().py_1p5().text_xs().text_color(muted).child(ARTIFACTS_HINT));

        let detail = match selected {
            Some(artifact) => self.render_artifact_detail(artifact, now, window_height, cx).into_any_element(),
            None => div().flex_1().min_w(px(260.)).text_color(muted).child("Pick an artifact to read it.").into_any_element(),
        };
        h_flex().flex_wrap().items_start().gap_4().child(list_card).child(detail).into_any_element()
    }

    fn render_artifact_detail(&self, artifact: &Artifact, now: i64, window_height: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted, danger, fill, warning) = (theme.border, theme.muted_foreground, theme.danger, theme.secondary, theme.warning);
        let mono = theme.mono_font_family.clone();
        let confirming = self.memory.artifact_confirm.as_deref() == Some(artifact.name.as_str());
        let (remove_name, yes_name) = (artifact.name.clone(), artifact.name.clone());
        let body = self.memory.artifact_body.as_ref().filter(|b| b.name == artifact.name);
        let shell = |content: AnyElement| {
            div()
                .id("artifact-body")
                .w_full()
                .max_h(px(artifact_body_max_height(window_height)))
                .overflow_y_scroll()
                .p_3()
                .rounded_lg()
                .bg(fill)
                .text_sm()
                .child(content)
        };
        let text_block = match body {
            Some(ArtifactText { text: Some(text), .. }) if is_markdown(&artifact.name) => shell(
                markdown(SharedString::from(format!("artifact-md-{}", artifact.name)), text.clone()).into_any_element(),
            )
            .into_any_element(),
            Some(ArtifactText { text: Some(text), .. }) => {
                // Plain text keeps its line breaks and its spaces.
                shell(div().font_family(mono.clone()).child(text.clone()).into_any_element()).into_any_element()
            }
            Some(ArtifactText { error: Some(error), .. }) => div().text_sm().text_color(danger).child(error.clone()).into_any_element(),
            _ => div().text_sm().text_color(muted).child("Loading\u{2026}").into_any_element(),
        };
        let truncated = body.is_some_and(|b| b.text.is_some() && b.truncated);

        v_flex()
            .flex_1()
            .min_w(px(260.))
            .gap_3()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .child(div().min_w_0().font_family(mono).font_weight(FontWeight::SEMIBOLD).child(artifact.name.clone()))
                    .when_some(artifact_tag(artifact.kind), |row, tag| row.child(kind_tag(tag, fill, muted)))
                    .child(div().text_xs().text_color(muted).child(artifact_size(artifact.size)))
                    .child(div().flex_1())
                    .child(
                        Button::new("artifact-remove")
                            .small()
                            .label("Remove")
                            .disabled(confirming)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_remove_artifact(remove_name.clone(), cx))),
                    ),
            )
            .when(confirming, |col| {
                col.child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .items_center()
                        .child(div().min_w_0().text_sm().text_color(warning).child(remove_artifact_prompt(&artifact.name)))
                        .child(
                            h_flex()
                                .flex_none()
                                .gap_1()
                                .child(
                                    Button::new("artifact-remove-yes")
                                        .xsmall()
                                        .danger()
                                        .label("Remove")
                                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_artifact(yes_name.clone(), cx))),
                                )
                                .child(
                                    Button::new("artifact-remove-no")
                                        .xsmall()
                                        .label("Cancel")
                                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_remove_artifact(cx))),
                                ),
                        ),
                )
            })
            .when_some(self.memory.artifact_error.clone(), |col, error| col.child(div().text_xs().text_color(danger).child(error)))
            .child(text_block)
            .when(truncated, |col| col.child(div().text_xs().text_color(muted).child(ARTIFACT_TRUNCATED)))
            .child(access_panel("Made by", "Added outside Metal", &artifact.writers, &artifact.readers, now, border, muted))
    }

    /// The form of a new task or of an edit: title, details, and the two buttons.
    fn render_task_form(&self, form: &TaskForm, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let ready = task_form_ready(form.title.read(cx).value().as_ref());
        let primary = if form.editing.is_some() { "Save" } else { "Add" };
        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(roles::field("Title", muted, Input::new(&form.title)))
            .child(roles::field("Details", muted, Textarea::new(&form.detail).h(px(72.))))
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        Button::new("task-form-save")
                            .primary()
                            .xsmall()
                            .label(primary)
                            .disabled(!ready || form.saving)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save_task_form(cx))),
                    )
                    .child(
                        Button::new("task-form-cancel")
                            .xsmall()
                            .label("Cancel")
                            .disabled(form.saving)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_task_form(cx))),
                    ),
            )
    }

    /// A confirm line: the question, then Remove and Cancel.
    fn render_task_confirm(&self, id: &'static str, text: String, confirm: TaskConfirm, cx: &mut Context<Self>) -> Div {
        let warning = cx.theme().warning;
        h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(div().min_w_0().text_sm().text_color(warning).child(text))
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .child(
                        Button::new((id, 0usize))
                            .xsmall()
                            .danger()
                            .label("Remove")
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.confirm_task_question(confirm, cx))),
                    )
                    .child(
                        Button::new((id, 1usize))
                            .xsmall()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_task_confirm(cx))),
                    ),
            )
    }

    fn render_task_card(&self, task: &Task, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted) = (theme.border, theme.muted_foreground);
        // `min_w_0` on every level lets the text wrap inside the card instead of widening it.
        let card = v_flex().id(("task-card", task.id as usize)).w_full().min_w_0().overflow_hidden().px_3().py_2().gap_1().rounded_lg().border_1().border_color(border);
        if let Some(form) = self.memory.task_form.as_ref().filter(|f| f.editing == Some(task.id)) {
            return card.child(self.render_task_form(form, cx)).into_any_element();
        }
        let id = task.id;
        let ix = id as usize;
        let view = cx.entity();
        let status = task.status;
        // One small menu moves the card; its label is the status the card has now.
        let status_menu = Button::new(("task-status", ix))
            .xsmall()
            .label(format!("{} \u{25be}", status_label(status)))
            .dropdown_menu(move |mut menu, _, _| {
                for status in other_statuses(status) {
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format!("Move to {}", status_label(status)))
                            .on_click(move |_, _, cx| view.update(cx, |this, cx| this.set_task_status(id, status, cx))),
                    );
                }
                menu
            });
        let confirming = self.memory.task_confirm == Some(TaskConfirm::Remove(id));
        card.child(div().w_full().min_w_0().text_sm().child(task.title.clone()))
            .child(div().w_full().min_w_0().text_xs().text_color(muted).child(owner_line(task)))
            .when_some(task.detail.clone().filter(|d| !d.trim().is_empty()), |card, detail| {
                card.child(div().w_full().min_w_0().text_xs().text_color(muted).line_clamp(3).text_ellipsis().child(detail))
            })
            .when_some(task.note.clone(), |card, note| {
                card.child(div().w_full().min_w_0().text_xs().text_color(muted).line_clamp(2).text_ellipsis().child(note))
            })
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .gap_1()
                    .child(status_menu)
                    .child(
                        Button::new(("task-edit", ix))
                            .xsmall()
                            .label("Edit")
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.open_task_form(Some(id), window, cx))),
                    )
                    .child(
                        Button::new(("task-remove", ix))
                            .xsmall()
                            .label("Remove")
                            .disabled(confirming)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_remove_task(id, cx))),
                    ),
            )
            .when(confirming, |card| card.child(self.render_task_confirm("task-remove-confirm", remove_task_prompt().into(), TaskConfirm::Remove(id), cx)))
            .into_any_element()
    }

    fn render_tasks(&self, window_width: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let danger = theme.danger;
        let adding = self.memory.task_form.as_ref().is_some_and(|f| f.editing.is_none());
        let header = v_flex()
            .w_full()
            .gap_2()
            .child(
                h_flex().gap_2().items_center().child(
                    Button::new("task-add")
                        .small()
                        .label("Add task")
                        .disabled(adding)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_task_form(None, window, cx))),
                ),
            )
            .when_some(self.memory.task_error.clone(), |col, error| col.child(div().text_xs().text_color(danger).child(error)))
            .when_some(self.memory.task_form.as_ref().filter(|f| f.editing.is_none()), |col, form| {
                col.child(div().max_w(px(480.)).child(self.render_task_form(form, cx)))
            });
        if self.memory.tasks.is_empty() {
            return v_flex()
                .w_full()
                .gap_3()
                .child(header)
                .child(div().text_color(muted).child("No tasks yet. Master and Leader put tasks on this board, and you can add your own."))
                .into_any_element();
        }
        let columns: Vec<AnyElement> = task_columns(&self.memory.tasks)
            .into_iter()
            .map(|column| {
                let cards: Vec<AnyElement> = column.cards.iter().map(|task| self.render_task_card(task, cx)).collect();
                let clearing = self.memory.task_confirm == Some(TaskConfirm::ClearDone);
                let can_clear = column.status == TaskStatus::Done && column.total > 0;
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(muted)
                                    .child(format!("{} \u{b7} {}", column.title, column.total)),
                            )
                            .when(can_clear, |row| {
                                row.child(
                                    Button::new("tasks-clear-done")
                                        .xsmall()
                                        .label("Clear done")
                                        .disabled(clearing)
                                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.ask_clear_done(cx))),
                                )
                            }),
                    )
                    .when(can_clear && clearing, |col| {
                        col.child(self.render_task_confirm("tasks-clear-confirm", clear_done_prompt(column.total), TaskConfirm::ClearDone, cx))
                    })
                    .children(cards)
                    .when(column.older > 0, |col| col.child(div().text_xs().text_color(muted).child(format!("{} older", column.older))))
                    .into_any_element()
            })
            .collect();
        // Equal columns in rows of four, or of two when the window is too narrow for that.
        let per_row = board_columns_per_row(window_width);
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut columns = columns.into_iter().peekable();
        while columns.peek().is_some() {
            let row: Vec<AnyElement> = columns.by_ref().take(per_row).collect();
            rows.push(h_flex().w_full().items_start().gap(px(BOARD_GAP)).children(row).into_any_element());
        }
        v_flex().w_full().gap_4().child(header).children(rows).into_any_element()
    }

    fn render_worktrees(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, warning, danger) = (theme.border, theme.muted_foreground, theme.warning, theme.danger);
        let mono = theme.mono_font_family.clone();
        let worktrees = &self.memory.worktrees;
        if worktrees.is_empty() {
            return div()
                .text_color(muted)
                .child("No worktrees. A Developer gets its own branch and folder when it starts.")
                .into_any_element();
        }
        let last = worktrees.len() - 1;
        let rows: Vec<AnyElement> = worktrees
            .iter()
            .enumerate()
            .map(|(ix, w)| {
                let busy = self.busy(&w.branch);
                let confirming = self.memory.confirm.as_deref() == Some(w.branch.as_str());
                let warning_text = removal_warning(w).filter(|_| confirming);
                let error = self.memory.errors.get(&w.branch).cloned();
                let (merge_branch, remove_branch, yes_branch) = (w.branch.clone(), w.branch.clone(), w.branch.clone());
                v_flex()
                    .id(("worktree-row", ix))
                    .w_full()
                    .min_w_0()
                    .px_3()
                    .py_2()
                    .gap_1()
                    .when(ix < last, |row| row.border_b_1().border_color(border))
                    // Line 1: the branch takes what is left; the buttons keep their size.
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().flex_1().min_w_0().truncate().text_sm().font_family(mono.clone()).font_weight(FontWeight::MEDIUM).child(w.branch.clone()))
                            .child(
                                h_flex()
                                    .flex_none()
                                    .gap_1()
                                    .child(
                                        Button::new(("worktree-merge", ix))
                                            .xsmall()
                                            .label("Merge")
                                            .disabled(!can_merge(w) || busy)
                                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.merge_worktree(merge_branch.clone(), cx))),
                                    )
                                    .child(
                                        Button::new(("worktree-remove", ix))
                                            .xsmall()
                                            .label("Remove")
                                            .disabled(!can_remove(w) || busy || confirming)
                                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_remove_worktree(remove_branch.clone(), cx))),
                                    ),
                            ),
                    )
                    // Line 2: who, from where, in what state; wraps.
                    .child(div().w_full().min_w_0().text_xs().text_color(muted).child(worktree_detail(w)))
                    .when_some(warning_text, |col, text| {
                        let cancel = cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.memory.confirm = None;
                            cx.notify();
                        });
                        col.child(
                            h_flex()
                                .flex_wrap()
                                .gap_2()
                                .items_center()
                                .child(div().min_w_0().text_sm().text_color(warning).child(text))
                                .child(
                                    h_flex()
                                        .flex_none()
                                        .gap_1()
                                        .child(
                                            Button::new(("worktree-remove-yes", ix))
                                                .xsmall()
                                                .danger()
                                                .label("Remove")
                                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_worktree(yes_branch.clone(), true, cx))),
                                        )
                                        .child(Button::new(("worktree-remove-no", ix)).xsmall().label("Cancel").on_click(cancel)),
                                ),
                        )
                    })
                    .when_some(error, |col, error| col.child(div().w_full().min_w_0().text_xs().text_color(danger).child(error)))
                    .into_any_element()
            })
            .collect();

        v_flex()
            .w_full()
            .gap_3()
            .child(v_flex().w_full().min_w_0().rounded_lg().border_1().border_color(border).overflow_hidden().children(rows))
            .child(div().text_sm().text_color(muted).child(worktree_footer(worktrees)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::{
        history_list_max_height, kept_version, newest_is_current, selected_version, version_meta, Decision, Leave, Tab, changed_notice, conflict_heading, decide_leave, discard_prompt, is_unsaved, landing, version_block_max_height, access_text, can_merge, can_remove, changes_text, display_path, empty_notes_text, last_writer, list_title, note_key, note_meta,
        ARTIFACTS_HINT, artifact_body_max_height, artifact_meta, artifact_size, artifact_tag, artifacts_sorted, is_markdown, kept_selection, needs_read,
        Changes, DiffLine, DiffRow, MAX_DIFF_LINES, changes_for, clear_done_prompt, collapse_diff, line_diff, other_statuses, remove_artifact_prompt, remove_task_prompt,
        skipped_text, status_label, task_edit_fields, task_form_ready, all_added,
        notes_in_tab, owner_line, board_columns_per_row, worktree_detail, removal_warning, selected_note, tab_counts, task_columns, time_label, worktree_footer, worktree_state_label,
    };
    use crate::resume_time::parse_iso;
    use metal_protocol::{Access, Artifact, ArtifactKind, Note, NoteScope, NoteVersion, Task, TaskStatus, Worktree, WorktreeState};

    /// 2026-12-07T15:00:00+01:00
    fn now() -> i64 {
        parse_iso("2026-12-07T15:00:00.000+01:00").unwrap().epoch
    }

    fn access(name: &str, time: &str) -> Access {
        Access { agent_id: None, name: name.into(), time: time.into() }
    }

    fn note(scope: NoteScope, role: Option<&str>, path: &str, updated: &str) -> Note {
        Note {
            scope,
            role: role.map(str::to_string),
            path: path.into(),
            title: String::new(),
            size: 0,
            updated_at: updated.into(),
            writers: vec![],
            readers: vec![],
        }
    }

    fn task(id: u64, status: TaskStatus, updated: &str) -> Task {
        Task {
            id,
            title: format!("Task {id}"),
            detail: None,
            status,
            owner_id: None,
            owner: None,
            created_by: "Master".into(),
            note: None,
            created_at: updated.into(),
            updated_at: updated.into(),
        }
    }

    fn worktree(state: WorktreeState, ahead: u32, dirty: bool) -> Worktree {
        Worktree {
            branch: "metal/run-2/developer-1".into(),
            path: "/p".into(),
            base: "main".into(),
            agent_id: None,
            agent: "Developer #1".into(),
            state,
            ahead,
            dirty,
        }
    }

    #[test]
    fn times_show_the_clock_today_and_the_date_otherwise() {
        assert_eq!(time_label("2026-12-07T14:11:00.000+01:00", now()), "14:11");
        assert_eq!(time_label("2026-12-02T09:30:00.000+01:00", now()), "2 Dec");
        assert_eq!(time_label("2026-11-28T09:30:00.000+01:00", now()), "28 Nov");
        // Read in its own offset: 23:30 on the 6th in UTC-5 is already the 7th in UTC, but not for the writer.
        assert_eq!(time_label("2026-12-06T23:30:00.000-05:00", now()), "6 Dec");
        assert_eq!(time_label("not a time", now()), "");
    }

    #[test]
    fn role_notes_show_their_role_in_the_path() {
        assert_eq!(display_path(&note(NoteScope::Shared, None, "decisions/a.md", "")), "decisions/a.md");
        assert_eq!(display_path(&note(NoteScope::Role, Some("developer"), "build.md", "")), "developer/build.md");
    }

    #[test]
    fn tabs_list_their_own_scope_newest_first_and_count_it() {
        let notes = vec![
            note(NoteScope::Shared, None, "old.md", "2026-12-02T09:30:00.000+01:00"),
            note(NoteScope::Role, Some("developer"), "r.md", "2026-12-03T09:30:00.000+01:00"),
            note(NoteScope::Shared, None, "new.md", "2026-12-07T14:11:00.000+01:00"),
        ];
        let shared: Vec<&str> = notes_in_tab(&notes, Tab::Shared).iter().map(|n| n.path.as_str()).collect();
        assert_eq!(shared, ["new.md", "old.md"]);
        assert_eq!(notes_in_tab(&notes, Tab::Role).len(), 1);
        assert!(notes_in_tab(&notes, Tab::Tasks).is_empty());
        assert_eq!(tab_counts(&notes, &[task(1, TaskStatus::Done, "")], &[], &[]), [2, 1, 1, 0, 0]);
        let artifacts = [artifact("a.md", ArtifactKind::Plan, "2026-12-07T14:01:00.000+01:00"), artifact("b.diff", ArtifactKind::Diff, "2026-12-07T14:20:00.000+01:00")];
        assert_eq!(tab_counts(&notes, &[], &artifacts, &[worktree(WorktreeState::Dirty, 0, true)]), [2, 1, 0, 2, 1]);
        // Artifacts sit after Tasks and before Worktrees.
        let labels: Vec<&str> = Tab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(labels, ["Shared notes", "Role memory", "Tasks", "Artifacts", "Worktrees"]);
    }

    #[test]
    fn the_selection_follows_the_key_and_falls_back_to_the_first() {
        let notes = vec![note(NoteScope::Shared, None, "a.md", "2026-12-07T10:00:00.000+01:00"), note(NoteScope::Shared, None, "b.md", "2026-12-06T10:00:00.000+01:00")];
        let list = notes_in_tab(&notes, Tab::Shared);
        let b = note_key(&notes[1]);
        assert_eq!(selected_note(&list, Some(&b)).unwrap().path, "b.md");
        assert_eq!(selected_note(&list, None).unwrap().path, "a.md");
        // Same path, other scope: not the same note.
        let other = note_key(&note(NoteScope::Role, Some("developer"), "b.md", ""));
        assert_eq!(selected_note(&list, Some(&other)).unwrap().path, "a.md");
        assert!(selected_note(&[], Some(&b)).is_none());
    }

    #[test]
    fn list_rows_name_the_last_writer_the_time_and_the_readers() {
        let mut n = note(NoteScope::Shared, None, "a.md", "2026-12-07T14:11:00.000+01:00");
        n.writers = vec![access("Explorer #1", "2026-12-07T13:00:00.000+01:00"), access("Developer #2", "2026-12-07T14:11:00.000+01:00")];
        n.readers = vec![access("A", "2026-12-07T14:12:00.000+01:00"), access("B", "2026-12-06T10:02:00.000+01:00")];
        assert_eq!(last_writer(&n).unwrap().name, "Developer #2");
        assert_eq!(note_meta(&n, now()), "Developer #2 \u{b7} 14:11 \u{b7} read by 2");
        n.writers = vec![access("You", "2026-12-02T09:30:00.000+01:00")];
        n.readers.clear();
        assert_eq!(note_meta(&n, now()), "You \u{b7} 2 Dec \u{b7} read by 0");
        n.writers.clear();
        assert_eq!(note_meta(&n, now()), "Written outside Metal \u{b7} 14:11 \u{b7} read by 0");
    }

    #[test]
    fn access_lists_name_each_with_a_time_or_say_nobody() {
        assert_eq!(access_text(&[], now(), "Nobody yet"), "Nobody yet");
        assert_eq!(access_text(&[], now(), "Added outside Metal"), "Added outside Metal");
        let list = [access("Developer #1", "2026-12-07T14:12:00.000+01:00"), access("Leader #1", "2026-12-06T10:02:00.000+01:00")];
        assert_eq!(access_text(&list, now(), "Nobody yet"), "Developer #1 (14:12), Leader #1 (6 Dec)");
    }

    #[test]
    fn list_titles_and_empty_states_follow_the_tab() {
        assert_eq!(list_title(Tab::Shared), "Shared by all agents in this project");
        assert_eq!(list_title(Tab::Role), "Private to each role, kept across runs");
        assert!(empty_notes_text(Tab::Shared).contains(".metal/memory/shared/"));
        assert!(empty_notes_text(Tab::Role).contains(".metal/memory/roles/<role>/"));
        assert!(empty_notes_text(Tab::Role).contains("memory_write"));
    }

    #[test]
    fn tasks_group_by_status_newest_update_first() {
        let tasks = vec![
            task(1, TaskStatus::Todo, "2026-12-07T10:00:00.000+01:00"),
            task(2, TaskStatus::Doing, "2026-12-07T10:05:00.000+01:00"),
            task(3, TaskStatus::Todo, "2026-12-07T11:00:00.000+01:00"),
            task(4, TaskStatus::Blocked, "2026-12-07T09:00:00.000+01:00"),
            task(5, TaskStatus::Todo, "2026-12-07T11:00:00.000+01:00"),
        ];
        let columns = task_columns(&tasks);
        assert_eq!(columns.each_ref().map(|c| c.title), ["To do", "Doing", "Blocked", "Done"]);
        assert_eq!(columns.each_ref().map(|c| c.total), [3, 1, 1, 0]);
        // Equal times: the higher id first.
        assert_eq!(columns[0].cards.iter().map(|t| t.id).collect::<Vec<_>>(), [5, 3, 1]);
    }

    #[test]
    fn the_done_column_shows_twenty_and_counts_the_rest() {
        let tasks: Vec<Task> = (1..=25).map(|i| task(i, TaskStatus::Done, &format!("2026-12-07T10:{:02}:00.000+01:00", i))).collect();
        let columns = task_columns(&tasks);
        assert_eq!((columns[3].total, columns[3].cards.len(), columns[3].older), (25, 20, 5));
        assert_eq!(columns[3].cards[0].id, 25);
        // Other columns are never cut.
        let todo: Vec<Task> = (1..=25).map(|i| task(i, TaskStatus::Todo, "")).collect();
        let columns = task_columns(&todo);
        assert_eq!((columns[0].cards.len(), columns[0].older), (25, 0));
    }

    #[test]
    fn the_board_keeps_four_columns_until_they_get_too_narrow() {
        assert_eq!(board_columns_per_row(1360.), 4);
        assert_eq!(board_columns_per_row(1240.), 4);
        assert_eq!(board_columns_per_row(1000.), 2);
    }

    #[test]
    fn a_worktree_row_names_agent_base_state_and_changes() {
        assert_eq!(
            worktree_detail(&worktree(WorktreeState::Unmerged, 1, false)),
            "Developer #1 \u{b7} from main \u{b7} Not merged \u{b7} 1 commit ahead"
        );
        assert_eq!(
            worktree_detail(&worktree(WorktreeState::Dirty, 0, true)),
            "Developer #1 \u{b7} from main \u{b7} Uncommitted changes"
        );
        assert_eq!(
            worktree_detail(&worktree(WorktreeState::Dirty, 2, true)),
            "Developer #1 \u{b7} from main \u{b7} Uncommitted changes \u{b7} 2 commits ahead"
        );
    }

    #[test]
    fn a_task_without_an_owner_is_unassigned() {
        let mut t = task(1, TaskStatus::Todo, "");
        assert_eq!(owner_line(&t), "Unassigned");
        t.owner = Some("Developer #2".into());
        assert_eq!(owner_line(&t), "Developer #2");
    }

    #[test]
    fn worktree_states_and_changes_have_words() {
        assert_eq!(worktree_state_label(WorktreeState::Active), "In use");
        assert_eq!(worktree_state_label(WorktreeState::Dirty), "Uncommitted changes");
        assert_eq!(worktree_state_label(WorktreeState::Unmerged), "Not merged");
        assert_eq!(changes_text(&worktree(WorktreeState::Unmerged, 2, false)), "2 commits ahead");
        assert_eq!(changes_text(&worktree(WorktreeState::Unmerged, 1, false)), "1 commit ahead");
        assert_eq!(changes_text(&worktree(WorktreeState::Active, 1, true)), "1 commit ahead \u{b7} uncommitted changes");
        assert_eq!(changes_text(&worktree(WorktreeState::Dirty, 0, true)), "uncommitted changes");
        assert_eq!(changes_text(&worktree(WorktreeState::Unmerged, 0, false)), "No changes");
    }

    #[test]
    fn merge_and_remove_are_enabled_only_when_nobody_works_in_the_worktree() {
        let active = worktree(WorktreeState::Active, 1, false);
        assert!(!can_merge(&active) && !can_remove(&active));
        let dirty = worktree(WorktreeState::Dirty, 0, true);
        assert!(!can_merge(&dirty) && can_remove(&dirty));
        let unmerged = worktree(WorktreeState::Unmerged, 2, false);
        assert!(can_merge(&unmerged) && can_remove(&unmerged));
    }

    #[test]
    fn removal_asks_only_when_something_would_be_lost() {
        assert_eq!(removal_warning(&worktree(WorktreeState::Unmerged, 0, false)), None);
        assert_eq!(
            removal_warning(&worktree(WorktreeState::Dirty, 2, true)).as_deref(),
            Some("Remove 2 unmerged commits and uncommitted changes?")
        );
        assert_eq!(removal_warning(&worktree(WorktreeState::Unmerged, 1, false)).as_deref(), Some("Remove 1 unmerged commit?"));
        assert_eq!(removal_warning(&worktree(WorktreeState::Unmerged, 3, false)).as_deref(), Some("Remove 3 unmerged commits?"));
        assert_eq!(removal_warning(&worktree(WorktreeState::Dirty, 0, true)).as_deref(), Some("Remove uncommitted changes?"));
    }

    #[test]
    fn the_footer_names_the_base_when_there_is_one() {
        let one = [worktree(WorktreeState::Unmerged, 1, false)];
        assert_eq!(
            worktree_footer(&one),
            "Each Developer works on its own branch. Merge brings the branch into main; a clean, merged worktree is removed by itself."
        );
        let mut other = worktree(WorktreeState::Unmerged, 1, false);
        other.base = "develop".into();
        assert!(worktree_footer(&[one[0].clone(), other]).contains("into its base;"));
    }

    fn key(path: &str) -> super::NoteKey {
        note_key(&note(NoteScope::Shared, None, path, ""))
    }

    #[test]
    fn text_is_unsaved_when_it_differs_from_where_the_editor_started() {
        assert!(!is_unsaved("# A\n", "# A\n"));
        assert!(is_unsaved("# A\nmore", "# A\n"));
        assert!(is_unsaved("", "# A\n"));
        assert!(!is_unsaved("", ""));
    }

    #[test]
    fn leaving_asks_only_when_there_is_unsaved_text_and_the_target_is_elsewhere() {
        let (a, b) = (key("a.md"), key("b.md"));
        let cancel = Leave::Close;
        assert_eq!(decide_leave(&cancel, Tab::Shared, Some(&a), true), Decision::Ask);
        assert_eq!(decide_leave(&cancel, Tab::Shared, Some(&a), false), Decision::Now);
        assert_eq!(decide_leave(&Leave::Select(b.clone()), Tab::Shared, Some(&a), true), Decision::Ask);
        assert_eq!(decide_leave(&Leave::Select(b), Tab::Shared, Some(&a), false), Decision::Now);
        assert_eq!(decide_leave(&Leave::Tab(Tab::Role), Tab::Shared, Some(&a), true), Decision::Ask);
        assert_eq!(decide_leave(&Leave::Tab(Tab::Worktrees), Tab::Shared, Some(&a), false), Decision::Now);
        // Picking what is shown already changes nothing, with or without unsaved text.
        assert_eq!(decide_leave(&Leave::Select(a.clone()), Tab::Shared, Some(&a), true), Decision::Nothing);
        assert_eq!(decide_leave(&Leave::Tab(Tab::Shared), Tab::Shared, Some(&a), true), Decision::Nothing);
    }

    #[test]
    fn discard_performs_the_action_that_was_asked_for() {
        let (a, b) = (key("a.md"), key("b.md"));
        assert_eq!(landing(&Leave::Close, Tab::Shared, Some(a.clone())), (Tab::Shared, Some(a.clone())));
        assert_eq!(landing(&Leave::Select(b.clone()), Tab::Shared, Some(a.clone())), (Tab::Shared, Some(b)));
        assert_eq!(landing(&Leave::Tab(Tab::Tasks), Tab::Shared, Some(a.clone())), (Tab::Tasks, Some(a)));
        assert_eq!(discard_prompt("developer/build.md"), "Discard your changes to developer/build.md?");
    }

    #[test]
    fn a_note_changed_under_the_editor_names_the_last_writer_and_the_time() {
        let mut n = note(NoteScope::Shared, None, "a.md", "2026-12-07T14:12:30.000+01:00");
        n.writers = vec![access("You", "2026-12-02T09:30:00.000+01:00"), access("Developer #2", "2026-12-07T14:12:30.000+01:00")];
        assert_eq!(changed_notice(&n, "2026-12-07T14:12:30.000+01:00", now()), None);
        assert_eq!(
            changed_notice(&n, "2026-12-07T14:11:00.000+01:00", now()).as_deref(),
            Some("Developer #2 changed this note at 14:12 while you were editing. Saving will ask what to keep.")
        );
        n.writers.clear();
        assert!(changed_notice(&n, "2026-12-02T09:30:00.000+01:00", now()).unwrap().starts_with("Someone outside Metal changed this note at 14:12 "));
    }

    #[test]
    fn the_conflict_heading_names_the_writer_and_the_time() {
        assert_eq!(conflict_heading("Developer #2", "2026-12-07T14:12:30.000+01:00", now()), "Developer #2 changed this note at 14:12.");
        assert_eq!(
            conflict_heading("Someone outside Metal", "2026-12-02T09:30:00.000+01:00", now()),
            "Someone outside Metal changed this note at 2 Dec."
        );
    }

    #[test]
    fn a_version_block_takes_at_most_forty_percent_of_the_pane() {
        assert_eq!(version_block_max_height(920.), 320.);
        assert_eq!(version_block_max_height(100.), 80.);
    }

    fn version(time: &str, name: &str, size: u64, body: &str) -> NoteVersion {
        NoteVersion { time: time.into(), agent_id: None, name: name.into(), size, body: body.into() }
    }

    fn versions() -> Vec<NoteVersion> {
        vec![
            version("2026-12-07T14:11:00.000+01:00", "Developer #2", 182, "new"),
            version("2026-12-07T09:40:00.000+01:00", "Someone outside Metal", 61, "mid"),
            version("2026-12-06T10:02:00.000+01:00", "You", 37, "old"),
        ]
    }

    fn pick(time: &str, name: &str) -> Option<(String, String)> {
        Some((time.to_string(), name.to_string()))
    }

    #[test]
    fn the_newest_version_is_current_when_its_body_equals_the_note() {
        let list = versions();
        assert!(newest_is_current(&list[0], Some("new"), "2026-12-07T14:11:00.000+01:00"));
        assert!(!newest_is_current(&list[0], Some("edited since"), "2026-12-07T14:11:00.000+01:00"));
    }

    #[test]
    fn without_the_body_the_newest_is_current_unless_older_than_the_note() {
        let list = versions();
        assert!(newest_is_current(&list[0], None, "2026-12-07T14:11:00.000+01:00"));
        assert!(newest_is_current(&list[0], None, "2026-12-07T13:00:00.000+01:00"));
        assert!(!newest_is_current(&list[0], None, "2026-12-07T14:12:00.000+01:00"));
    }

    #[test]
    fn the_newest_version_shows_until_another_is_picked_and_while_it_is_there() {
        let list = versions();
        assert_eq!(selected_version(&list, None).unwrap().name, "Developer #2");
        let chosen = pick("2026-12-06T10:02:00.000+01:00", "You");
        assert_eq!(selected_version(&list, chosen.as_ref()).unwrap().body, "old");
        let gone = pick("2026-12-01T10:02:00.000+01:00", "You");
        assert_eq!(selected_version(&list, gone.as_ref()).unwrap().body, "new");
        assert!(selected_version(&[], None).is_none());
    }

    #[test]
    fn a_new_list_keeps_the_pick_by_time_and_name() {
        let mut list = versions();
        let chosen = pick("2026-12-07T09:40:00.000+01:00", "Someone outside Metal");
        list.insert(0, version("2026-12-07T15:00:00.000+01:00", "You", 190, "newer"));
        assert_eq!(kept_version(chosen.clone(), &list), chosen);
        // Same time, other name: not the same version.
        assert_eq!(kept_version(pick("2026-12-07T09:40:00.000+01:00", "You"), &list), None);
        list.remove(2);
        assert_eq!(kept_version(chosen, &list), None);
        assert_eq!(kept_version(None, &list), None);
    }

    #[test]
    fn a_version_row_names_the_time_and_the_size() {
        let v = version("2026-12-01T09:40:00.000+01:00", "You", 5325, "");
        assert_eq!(version_meta(&v, now()), "1 Dec \u{b7} 5.2 KB");
    }

    #[test]
    fn the_version_list_takes_a_quarter_of_the_pane_and_at_least_120() {
        assert_eq!(history_list_max_height(920.), 200.);
        assert_eq!(history_list_max_height(300.), 120.);
    }

    fn artifact(name: &str, kind: ArtifactKind, updated: &str) -> Artifact {
        Artifact {
            name: name.into(),
            kind,
            size: 0,
            created_at: updated.into(),
            updated_at: updated.into(),
            writers: vec![],
            readers: vec![],
        }
    }

    #[test]
    fn artifact_rows_tag_the_kind_and_name_the_newest_writer() {
        assert_eq!(artifact_tag(ArtifactKind::Plan), Some("Plan"));
        assert_eq!(artifact_tag(ArtifactKind::Report), Some("Report"));
        assert_eq!(artifact_tag(ArtifactKind::Diff), Some("Diff"));
        assert_eq!(artifact_tag(ArtifactKind::Other), None);
        let mut a = artifact("plan.md", ArtifactKind::Plan, "2026-12-07T14:11:00.000+01:00");
        assert_eq!(artifact_meta(&a), "Added outside Metal");
        a.writers = vec![access("Planner #1", "2026-12-07T14:01:00.000+01:00"), access("Planner #2", "2026-12-07T14:11:00.000+01:00")];
        assert_eq!(artifact_meta(&a), "Made by Planner #2");
        assert_eq!(time_label(&a.updated_at, now()), "14:11");
        assert_eq!(time_label("2026-12-02T14:11:00.000+01:00", now()), "2 Dec");
    }

    #[test]
    fn artifacts_list_by_name_whatever_their_change_time() {
        let list = [
            artifact("b", ArtifactKind::Other, "2026-12-07T14:20:00.000+01:00"),
            artifact("a", ArtifactKind::Other, "2026-12-06T10:00:00.000+01:00"),
            artifact("B", ArtifactKind::Other, "2026-12-05T10:00:00.000+01:00"),
        ];
        let names: Vec<&str> = artifacts_sorted(&list).iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["B", "a", "b"]);
    }

    #[test]
    fn sizes_read_in_bytes_kilobytes_and_megabytes() {
        assert_eq!(artifact_size(0), "0 B");
        assert_eq!(artifact_size(812), "812 B");
        assert_eq!(artifact_size(1023), "1023 B");
        assert_eq!(artifact_size(1024), "1.0 KB");
        assert_eq!(artifact_size(5310), "5.2 KB");
        assert_eq!(artifact_size(1024 * 1024 - 1), "1.0 MB");
        assert_eq!(artifact_size(3 * 1024 * 1024 / 2), "1.5 MB");
    }

    #[test]
    fn only_names_ending_in_md_are_markdown() {
        assert!(is_markdown("plan-v2.md"));
        assert!(is_markdown("reports/auth-map.MD"));
        assert!(!is_markdown("dev-1.diff"));
        assert!(!is_markdown("notes.md.txt"));
        assert!(!is_markdown("md"));
        assert!(!is_markdown("\u{e9}.m"));
    }

    #[test]
    fn a_body_is_read_again_only_for_a_new_artifact_or_a_new_updated_at() {
        let mut a = artifact("plan.md", ArtifactKind::Plan, "2026-12-07T14:01:00.000+01:00");
        // Nothing on screen yet, or another artifact.
        assert!(needs_read(None, &a));
        assert!(needs_read(Some(("other.md", "2026-12-07T14:01:00.000+01:00")), &a));
        // The same version.
        assert!(!needs_read(Some(("plan.md", "2026-12-07T14:01:00.000+01:00")), &a));
        // The user's own read adds a reader and makes `artifacts.updated` follow: no new request.
        a.readers = vec![access("You", "2026-12-07T14:05:00.000+01:00")];
        assert!(!needs_read(Some(("plan.md", "2026-12-07T14:01:00.000+01:00")), &a));
        // Written again.
        a.updated_at = "2026-12-07T14:30:00.000+01:00".into();
        assert!(needs_read(Some(("plan.md", "2026-12-07T14:01:00.000+01:00")), &a));
    }

    #[test]
    fn the_selection_goes_when_the_artifact_leaves_the_list() {
        let list = [artifact("a.md", ArtifactKind::Plan, ""), artifact("reports/b.md", ArtifactKind::Report, "")];
        assert_eq!(kept_selection(Some("reports/b.md"), &list).as_deref(), Some("reports/b.md"));
        assert_eq!(kept_selection(Some("gone.md"), &list), None);
        assert_eq!(kept_selection(None, &list), None);
        assert_eq!(kept_selection(Some("a.md"), &[]), None);
    }

    #[test]
    fn the_artifact_hint_says_content_is_not_pasted_into_messages() {
        assert!(ARTIFACTS_HINT.starts_with("Agents pass artifacts by name."));
        assert!(ARTIFACTS_HINT.contains("only grows when it opens one"));
    }

    #[test]
    fn an_artifact_body_takes_at_most_sixty_percent_of_the_pane() {
        assert!((artifact_body_max_height(920.) - 480.).abs() < 0.01);
        assert_eq!(artifact_body_max_height(100.), 240.);
    }

    #[test]
    fn leaving_for_the_artifacts_tab_asks_when_the_editor_has_unsaved_text() {
        let a = key("a.md");
        assert_eq!(decide_leave(&Leave::Tab(Tab::Artifacts), Tab::Shared, Some(&a), true), Decision::Ask);
        assert_eq!(decide_leave(&Leave::Tab(Tab::Artifacts), Tab::Shared, Some(&a), false), Decision::Now);
        assert_eq!(landing(&Leave::Tab(Tab::Artifacts), Tab::Shared, Some(a.clone())), (Tab::Artifacts, Some(a)));
    }

    fn lines_of(prefix: &str, n: usize) -> String {
        (1..=n).map(|i| format!("{prefix}{i}\n")).collect()
    }

    fn same(text: &str) -> DiffLine {
        DiffLine::Same(text.into())
    }

    #[test]
    fn the_diff_marks_added_removed_and_kept_lines() {
        assert_eq!(line_diff("a\nb\nc\n", "a\nb\nc\n").unwrap(), [same("a"), same("b"), same("c")]);
        assert_eq!(
            line_diff("a\nb\nc", "a\nx\nc").unwrap(),
            [same("a"), DiffLine::Removed("b".into()), DiffLine::Added("x".into()), same("c")]
        );
        assert_eq!(line_diff("a\nc", "a\nb\nc").unwrap(), [same("a"), DiffLine::Added("b".into()), same("c")]);
        assert_eq!(line_diff("a\nb\nc", "a\nc").unwrap(), [same("a"), DiffLine::Removed("b".into()), same("c")]);
        // Lines that moved are removed in one place and added in the other.
        assert_eq!(
            line_diff("a\nb\nc", "b\nc\na").unwrap(),
            [DiffLine::Removed("a".into()), same("b"), same("c"), DiffLine::Added("a".into())]
        );
    }

    #[test]
    fn the_diff_handles_empty_texts() {
        assert_eq!(line_diff("", "").unwrap(), []);
        assert_eq!(line_diff("", "a\nb").unwrap(), [DiffLine::Added("a".into()), DiffLine::Added("b".into())]);
        assert_eq!(line_diff("a", "").unwrap(), [DiffLine::Removed("a".into())]);
        // A blank line is a line.
        assert_eq!(line_diff("a\n\nb", "a\nb").unwrap(), [same("a"), DiffLine::Removed(String::new()), same("b")]);
        assert_eq!(all_added("x\ny"), [DiffLine::Added("x".into()), DiffLine::Added("y".into())]);
    }

    #[test]
    fn the_diff_keeps_every_line_of_both_texts() {
        let old = "one\ntwo\nthree\nfour\nfive\nsix";
        let new = "one\n2\nthree\nfive\nsix\nseven";
        let diff = line_diff(old, new).unwrap();
        let rebuilt = |keep: fn(&DiffLine) -> Option<&str>| diff.iter().filter_map(keep).collect::<Vec<_>>().join("\n");
        assert_eq!(rebuilt(|l| match l { DiffLine::Same(t) | DiffLine::Removed(t) => Some(t), _ => None }), old);
        assert_eq!(rebuilt(|l| match l { DiffLine::Same(t) | DiffLine::Added(t) => Some(t), _ => None }), new);
    }

    #[test]
    fn a_text_of_more_than_2000_lines_is_not_compared() {
        let long = lines_of("l", MAX_DIFF_LINES + 1);
        assert_eq!(line_diff(&long, "x"), None);
        assert_eq!(line_diff("x", &long), None);
        let at_limit = lines_of("l", MAX_DIFF_LINES);
        assert_eq!(line_diff(&at_limit, &at_limit).unwrap().len(), MAX_DIFF_LINES);
    }

    #[test]
    fn long_runs_of_unchanged_lines_fold_to_three_lines_of_context() {
        let mut diff: Vec<DiffLine> = vec![DiffLine::Added("top".into())];
        diff.extend((1..=10).map(|i| same(&format!("s{i}"))));
        diff.push(DiffLine::Removed("gone".into()));
        let rows = collapse_diff(&diff);
        // 10 unchanged lines between two changes: 3 + a row for 4 + 3.
        assert_eq!(rows.len(), 1 + 3 + 1 + 3 + 1);
        assert_eq!(rows[4], DiffRow::Skipped(4));
        assert_eq!(rows[3], DiffRow::Line(&diff[3]));
        assert_eq!(rows[5], DiffRow::Line(&diff[8]));
        assert_eq!(skipped_text(4), "\u{2026} 4 unchanged lines");
        assert_eq!(skipped_text(1), "\u{2026} 1 unchanged line");
    }

    #[test]
    fn six_unchanged_lines_stay_and_the_text_edges_keep_context_on_one_side_only() {
        let mut diff: Vec<DiffLine> = vec![DiffLine::Added("a".into())];
        diff.extend((1..=6).map(|i| same(&format!("s{i}"))));
        diff.push(DiffLine::Added("b".into()));
        assert!(collapse_diff(&diff).iter().all(|r| matches!(r, DiffRow::Line(_))));
        // A run of 8 at the start: only the 3 next to the change stay.
        let mut start: Vec<DiffLine> = (1..=8).map(|i| same(&format!("s{i}"))).collect();
        start.push(DiffLine::Added("a".into()));
        let rows = collapse_diff(&start);
        assert_eq!((rows.len(), &rows[0]), (5, &DiffRow::Skipped(5)));
        // The same at the end.
        let mut end: Vec<DiffLine> = vec![DiffLine::Removed("a".into())];
        end.extend((1..=8).map(|i| same(&format!("s{i}"))));
        let rows = collapse_diff(&end);
        assert_eq!((rows.len(), &rows[4]), (5, &DiffRow::Skipped(5)));
        // A whole text without a change folds at the end only, there is nothing to touch.
        assert!(collapse_diff(&[]).is_empty());
    }

    fn body_version(body: &str) -> NoteVersion {
        version("2026-12-07T14:11:00.000+01:00", "A", body.len() as u64, body)
    }

    #[test]
    fn changes_compare_a_version_with_the_next_one_in_the_list() {
        let versions = [body_version("a\nb2"), body_version("a\nb"), body_version("a")];
        assert_eq!(
            changes_for(&versions, 0),
            Changes::Diff(vec![same("a"), DiffLine::Removed("b".into()), DiffLine::Added("b2".into())])
        );
        assert_eq!(changes_for(&versions, 1), Changes::Diff(vec![same("a"), DiffLine::Added("b".into())]));
        // The oldest version is all new.
        assert_eq!(changes_for(&versions, 2), Changes::First(vec![DiffLine::Added("a".into())]));
        assert_eq!(changes_for(&[body_version(&lines_of("l", 2001)), body_version("x")], 0), Changes::TooLong);
        assert_eq!(changes_for(&[body_version(&lines_of("l", 2001))], 0), Changes::TooLong);
    }

    #[test]
    fn the_task_form_needs_a_title_and_an_edit_sends_only_what_changed() {
        assert!(!task_form_ready(""));
        assert!(!task_form_ready("  \n"));
        assert!(task_form_ready(" a "));
        let mut t = task(1, TaskStatus::Todo, "");
        t.title = "Write notes".into();
        t.detail = Some("Cover storage.".into());
        assert_eq!(task_edit_fields(&t, " Write notes ", "Cover storage."), (None, None));
        assert_eq!(task_edit_fields(&t, "Write more notes", "Cover storage."), (Some("Write more notes".into()), None));
        assert_eq!(task_edit_fields(&t, "Write notes", ""), (None, Some(String::new())));
        t.detail = None;
        assert_eq!(task_edit_fields(&t, "Write notes", " "), (None, None));
        assert_eq!(task_edit_fields(&t, "Write notes", "New"), (None, Some("New".into())));
    }

    #[test]
    fn the_board_offers_the_other_statuses_and_asks_in_the_words_of_the_design() {
        assert_eq!(other_statuses(TaskStatus::Doing), [TaskStatus::Todo, TaskStatus::Blocked, TaskStatus::Done]);
        assert_eq!(other_statuses(TaskStatus::Done).len(), 3);
        assert_eq!([TaskStatus::Todo, TaskStatus::Doing, TaskStatus::Blocked, TaskStatus::Done].map(status_label), ["To do", "Doing", "Blocked", "Done"]);
        assert_eq!(remove_task_prompt(), "Remove this task?");
        assert_eq!(clear_done_prompt(4), "Remove 4 done tasks?");
        assert_eq!(clear_done_prompt(1), "Remove 1 done task?");
        assert_eq!(remove_artifact_prompt("plans/a.md"), "Remove plans/a.md? The file is deleted from .metal/artifacts.");
        let tasks = [task(1, TaskStatus::Done, "2026-12-07T10:00:00.000+01:00")];
        let columns = task_columns(&tasks);
        assert_eq!((columns[3].status, columns[3].total), (TaskStatus::Done, 1));
    }

}
