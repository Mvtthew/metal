//! The Notes screen of Notes & artifacts (screens.md 3.13 to 3.15): the list of shared or role notes,
//! one note with who wrote and read it, the editor with its two guards (unsaved text, a note that
//! changed meanwhile) and the history of a note with its diff. The pure parts come first.

use super::*;
use crate::ui::components::IconBtn;
use crate::ui::forms::{CheckState, Checkbox};
use super::cleanup::{EMPTY_TRASH_BODY, EMPTY_TRASH_TITLE, note_ref};
use proto::{CleanupMode, CleanupTarget, ItemRef, TrashItem, TrashKind};
use crate::ui::data::{DiffHunk as UiHunk, DiffLine as UiLine};

// ---- pure logic ---------------------------------------------------------------

/// Which note is meant: the scope, the role of a role note and the path inside the scope folder.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NoteKey {
    scope: NoteScope,
    role: Option<String>,
    path: String,
}

impl NoteKey {
    pub fn of(scope: NoteScope, role: Option<String>, path: String) -> Self {
        Self { scope, role, path }
    }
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

/// The tag beside the path of a note: where it lives.
pub fn scope_tag(note: &Note) -> String {
    match (note.scope, note.role.as_deref()) {
        (NoteScope::Role, Some(role)) => format!("Role \u{b7} {role}"),
        (NoteScope::Role, None) => "Role".into(),
        (NoteScope::Shared, _) => "Shared".into(),
    }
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

/// Whether the note passes the filter of the header: its path or the name of one who wrote it.
pub fn note_matches(note: &Note, filter: &str) -> bool {
    let path = display_path(note);
    let mut fields: Vec<&str> = vec![path.as_str()];
    fields.extend(note.writers.iter().map(|w| w.name.as_str()));
    matches_filter(&fields, filter)
}

/// The writer with the latest time; the later entry wins a tie.
pub fn last_writer(note: &Note) -> Option<&Access> {
    newest_access(&note.writers)
}

/// The second line of a list row: "<last writer> \u{b7} <time>". The number of readers is drawn beside it.
pub fn note_meta(note: &Note, now: i64) -> String {
    let (who, time) = match last_writer(note) {
        Some(writer) => (writer.name.as_str(), time_label(&writer.time, now)),
        None => ("Written outside Metal", time_label(&note.updated_at, now)),
    };
    format!("{who} \u{b7} {time}")
}

/// A moment as the note view names it: the clock with seconds for today ("22:00:58"), else the
/// usual date and time.
pub fn exact_time(time: &str, now: i64) -> String {
    match resume_time::parse_iso(time) {
        Some(at) if resume_time::is_today(now, &at) => clock_seconds(time),
        _ => time_label(time, now),
    }
}

pub fn list_title(_tab: Tab) -> &'static str {
    "Newest first"
}

/// The empty state of a notes tab: what writes notes and where the files live.
pub fn empty_notes_text(tab: Tab) -> &'static str {
    match tab {
        Tab::Role => "Agents write role notes with memory_write, and each role keeps its own across runs. The files live in .metal/memory/roles/<role>/. A note shows up here as soon as one is written.",
        _ => "Agents write shared notes with memory_write, and every agent in this project can read them. The files live in .metal/memory/shared/. A note shows up here as soon as one is written.",
    }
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


/// The title and body of the dialog that opens when a note changed under the editor.
pub fn conflict_title() -> &'static str {
    "This note changed while you were editing"
}

/// "saved a new version at 22:07:14." (the writer's name is drawn before it, as a link).
pub fn conflict_saved(updated_at: &str, now: i64) -> String {
    format!("saved a new version at {}.", exact_time(updated_at, now))
}

/// "Theirs \u{b7} Developer #2 saved at 22:07:14".
pub fn theirs_heading(writer: &str, updated_at: &str, now: i64) -> String {
    format!("Theirs \u{b7} {writer} saved at {}", exact_time(updated_at, now))
}

/// The label of a version in the list: the newest of 13 is "v13", the oldest "v1".
pub fn version_label(ix: usize, len: usize) -> String {
    format!("v{}", len.saturating_sub(ix))
}

/// (lines added, lines removed) of a diff.
pub fn change_counts(lines: &[DiffLine]) -> (usize, usize) {
    lines.iter().fold((0, 0), |(a, r), l| match l {
        DiffLine::Added(_) => (a + 1, r),
        DiffLine::Removed(_) => (a, r + 1),
        DiffLine::Same(_) => (a, r),
    })
}

/// What each version of a newest-first list added and removed against the one before it; `None` for
/// a text too long to compare.
pub fn version_counts(versions: &[NoteVersion]) -> Vec<Option<(usize, usize)>> {
    (0..versions.len())
        .map(|ix| match changes_for(versions, ix) {
            Changes::First(lines) | Changes::Diff(lines) => Some(change_counts(&lines)),
            Changes::TooLong => None,
        })
        .collect()
}

/// "4 lines added, 0 removed." under a diff.
pub fn counts_text((added, removed): (usize, usize)) -> String {
    let plural = |n: usize| if n == 1 { "line" } else { "lines" };
    format!("{added} {} added, {removed} removed.", plural(added))
}

/// How many versions the sidecar keeps of a note.
pub const VERSIONS_KEPT: usize = 50;

/// "13 of 50 kept".
pub fn kept_text(n: usize) -> String {
    format!("{n} of {VERSIONS_KEPT} kept")
}

/// A diff of the lines of two versions as the shared diff view takes it: one hunk with line numbers.
pub fn to_hunk(lines: &[DiffLine], header: Option<String>) -> UiHunk {
    let (mut old, mut new) = (1u32, 1u32);
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        match line {
            DiffLine::Same(text) => {
                out.push(UiLine::Context { old, new, text: text.clone() });
                old += 1;
                new += 1;
            }
            DiffLine::Added(text) => {
                out.push(UiLine::Added { new, text: text.clone() });
                new += 1;
            }
            DiffLine::Removed(text) => {
                out.push(UiLine::Removed { old, text: text.clone() });
                old += 1;
            }
        }
    }
    let header = header.unwrap_or_else(|| format!("@@ -1,{} +1,{} @@", old - 1, new - 1));
    UiHunk { header, lines: out }
}

/// The whole text of a version as one hunk of unchanged lines.
pub fn whole_hunk(text: &str) -> UiHunk {
    let lines: Vec<DiffLine> = text.lines().map(|l| DiffLine::Same(l.to_string())).collect();
    to_hunk(&lines, Some(format!("{} {}", lines.len(), if lines.len() == 1 { "line" } else { "lines" })))
}

/// The lines of the text area of the editor that fit under the header and the strips.
pub fn editor_rows(window_height: f32) -> usize {
    (((window_height - 54. - 32. - 130.) / 18.75).floor().max(8.)) as usize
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


// ---- state changes ----------------------------------------------------------------

impl AppView {
    /// The note the detail pane shows, as key and `updatedAt`; `None` on the other tabs.
    pub(in crate::view) fn shown_note(&self) -> Option<(NoteKey, String)> {
        let list = notes_in_tab(&self.memory.notes, self.memory.tab);
        selected_note(&list, self.memory.selected.as_ref()).map(|n| (note_key(n), n.updated_at.clone()))
    }

    /// Makes the text on screen belong to the note on screen: asks for it when the note changed or
    /// was written again, and drops an editor that belongs to another note.
    pub(in crate::view) fn sync_memory_body(&mut self) {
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
    pub(in crate::view) fn sync_history(&mut self) {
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
    pub(in crate::view) fn ask_history(&mut self, key: NoteKey, updated_at: String) {
        let (versions, counts, chosen, view) = match self.memory.history.take().filter(|h| h.key == key) {
            Some(h) => (h.versions, h.counts, h.chosen, h.view),
            None => (None, Vec::new(), None, HistoryView::default()),
        };
        let command = Command::MemoryHistory { scope: key.scope, role: key.role.clone(), path: key.path.clone() };
        let error = match self.request(command) {
            Some(id) => {
                self.memory.pending.insert(id, Call::History { key: key.clone(), updated_at: updated_at.clone() });
                None
            }
            None => Some("The sidecar is not running.".to_string()),
        };
        self.memory.history = Some(History { key, updated_at, versions, counts, chosen, view, error });
    }

    /// The History button: replaces the note's detail with its versions.
    pub(in crate::view) fn open_history(&mut self, cx: &mut Context<Self>) {
        if self.memory.editor.is_some() {
            return;
        }
        if let Some((key, updated_at)) = self.shown_note() {
            self.ask_history(key, updated_at);
            cx.notify();
        }
    }

    pub(in crate::view) fn close_history(&mut self, cx: &mut Context<Self>) {
        self.memory.history = None;
        cx.notify();
    }

    pub(in crate::view) fn set_history_view(&mut self, view: HistoryView, cx: &mut Context<Self>) {
        self.memory.diff_expanded.clear();
        if let Some(history) = self.memory.history.as_mut() {
            history.view = view;
            cx.notify();
        }
    }

    pub(in crate::view) fn select_version(&mut self, time: String, name: String, cx: &mut Context<Self>) {
        self.memory.diff_expanded.clear();
        if let Some(history) = self.memory.history.as_mut() {
            history.chosen = Some((time, name));
            cx.notify();
        }
    }

    /// The text of the note as it is now, when it is at hand and belongs to the shown version.
    pub(in crate::view) fn present_body(&self, note: &Note) -> Option<&str> {
        let body = self.memory.body.as_ref().filter(|b| b.key == note_key(note))?;
        let current = body.loaded_at.as_deref().is_none_or(|at| at == note.updated_at);
        body.text.as_deref().filter(|_| current)
    }

    /// "Restore in editor": opens the editor with the text of the picked version. Nothing is written.
    pub(in crate::view) fn restore_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(history) = self.memory.history.as_ref() else { return };
        let Some(versions) = history.versions.as_deref() else { return };
        let Some(text) = selected_version(versions, history.chosen.as_ref()).map(|v| v.body.clone()) else { return };
        self.open_editor(Some(text), window, cx);
    }

    pub(in crate::view) fn close_editor(&mut self) {
        self.memory.editor = None;
        self.memory.leave = None;
    }

    /// The note the detail pane shows, as a key.
    pub(in crate::view) fn shown_key(&self) -> Option<NoteKey> {
        self.shown_note().map(|(key, _)| key)
    }

    /// Whether an open editor holds text that is not saved.
    pub(in crate::view) fn editor_unsaved(&self, cx: &App) -> bool {
        self.memory.editor.as_ref().is_some_and(|e| is_unsaved(e.input.read(cx).value().as_ref(), &e.base_body))
    }

    /// Carries out a request to close the editor, pick a note or pick a tab, or asks first when
    /// the editor holds unsaved text.
    pub(in crate::view) fn request_leave(&mut self, leave: Leave, cx: &mut Context<Self>) {
        match decide_leave(&leave, self.memory.tab, self.shown_key().as_ref(), self.editor_unsaved(cx)) {
            Decision::Nothing => {}
            Decision::Now => self.perform_leave(leave, cx),
            Decision::Ask => {
                self.memory.leave = Some(leave);
                cx.notify();
            }
        }
    }

    pub(in crate::view) fn perform_leave(&mut self, leave: Leave, cx: &mut Context<Self>) {
        let (tab, selected) = landing(&leave, self.memory.tab, self.memory.selected.take());
        let to_worktrees = tab == Tab::Worktrees && self.memory.tab != Tab::Worktrees;
        self.close_editor();
        self.memory.history = None;
        self.memory.diff_expanded.clear();
        self.memory.tab = tab;
        self.memory.selected = selected;
        self.sync_memory_body();
        self.sync_artifact_body();
        if to_worktrees {
            self.refresh_worktrees();
        }
        cx.notify();
    }

    pub(in crate::view) fn discard_changes(&mut self, cx: &mut Context<Self>) {
        if let Some(leave) = self.memory.leave.take() {
            self.perform_leave(leave, cx);
        }
    }

    pub(in crate::view) fn keep_editing(&mut self, cx: &mut Context<Self>) {
        self.memory.leave = None;
        cx.notify();
    }

    pub(in crate::view) fn set_notes(&mut self, notes: Vec<Note>) {
        self.memory.notes = notes;
        let notes = &self.memory.notes;
        cleanup::prune(&mut self.memory.selected_notes, |k| notes.iter().any(|n| note_key(n) == *k));
        self.sync_memory_body();
    }

    pub(in crate::view) fn select_note(&mut self, key: NoteKey, cx: &mut Context<Self>) {
        let recent_key = crate::view::palette::recent::note_key(key.scope, key.role.as_deref(), &key.path);
        let title = match (key.scope, key.role.as_deref()) {
            (NoteScope::Role, Some(role)) => format!("{role}/{}", key.path),
            _ => key.path.clone(),
        };
        self.touch_recent(crate::view::palette::recent::NOTE, &recent_key, &title);
        self.request_leave(Leave::Select(key), cx);
    }

    pub(in crate::view) fn select_memory_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.request_leave(Leave::Tab(tab), cx);
    }

    pub(in crate::view) fn start_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_editor(None, window, cx);
    }

    /// Opens the editor on the shown note. It starts from the text of the note; `initial` is what
    /// the editor holds at first (a restored version), so it counts as unsaved when it differs.
    pub(in crate::view) fn open_editor(&mut self, initial: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(in crate::view) fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        self.request_leave(Leave::Close, cx);
    }

    pub(in crate::view) fn save_edit(&mut self, cx: &mut Context<Self>) {
        self.send_write(cx);
    }

    /// "Overwrite with mine": writes again, based on the version the other writer left, so a third
    /// change in between is caught as well.
    pub(in crate::view) fn overwrite_edit(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.memory.editor.as_mut().filter(|e| !e.saving) else { return };
        if let Some(conflict) = editor.conflict.as_ref() {
            editor.base_updated_at = conflict.updated_at.clone();
        }
        self.send_write(cx);
    }

    /// "Keep theirs": the user's text is dropped and the note is shown as it is now.
    pub(in crate::view) fn keep_theirs(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.memory.editor.as_ref().filter(|e| !e.saving) else { return };
        let (key, conflict) = (editor.key.clone(), editor.conflict.as_ref().map(|c| (c.body.clone(), c.updated_at.clone())));
        self.close_editor();
        if let (Some((text, updated_at)), Some(shown)) = (conflict, self.memory.body.as_mut().filter(|b| b.key == key)) {
            (shown.text, shown.loaded_at, shown.error) = (Some(text), Some(updated_at), None);
        }
        cx.notify();
    }

    /// "Back to editing": the conflict panel goes, the text and the remembered base stay.
    pub(in crate::view) fn back_to_editing(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.memory.editor.as_mut().filter(|e| !e.saving) {
            editor.conflict = None;
            editor.error = None;
        }
        cx.notify();
    }

    pub(in crate::view) fn send_write(&mut self, cx: &mut Context<Self>) {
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
}

// ---- rendering --------------------------------------------------------------------

/// A colour that paints nothing, for borders and fills that only show when selected.
pub(super) fn clear() -> Hsla {
    hsla(0., 0., 0., 0.)
}

/// An empty state in the middle of the pane.
pub(super) fn centred(content: impl IntoElement) -> AnyElement {
    div().flex().flex_1().size_full().items_center().justify_center().p(px(24.)).child(content).into_any_element()
}

/// "7.2 KB": the size in thousands of characters, without a trailing ".0".
pub fn kb_text(chars: usize) -> String {
    if chars < 1000 {
        return format!("{chars} B");
    }
    let tenths = (chars + 50) / 100;
    if tenths % 10 == 0 { format!("{} KB", tenths / 10) } else { format!("{}.{} KB", tenths / 10, tenths % 10) }
}

/// "7.2 KB / 6 KB": what the notes hold against what they may hold.
pub fn budget_text(chars: usize, budget: usize) -> String {
    format!("{} / {}", kb_text(chars), kb_text(budget))
}

pub fn over_budget(chars: usize, budget: usize) -> bool {
    chars > budget
}

/// "Trash (3)".
pub fn trash_label(n: usize) -> String {
    format!("Trash ({n})")
}

/// "3 selected".
pub fn selected_text(n: usize) -> String {
    format!("{n} selected")
}

pub fn delete_note_title(path: &str) -> String {
    format!("Delete {path}?")
}

pub const DELETE_NOTE_BODY: &str = "It moves to the trash and can be restored for 30 days.";

/// The trashed notes of one scope; of one role when `role` is given.
pub fn trash_of<'a>(trash: &'a [TrashItem], scope: NoteScope, role: Option<&str>) -> Vec<&'a TrashItem> {
    trash.iter().filter(|i| i.kind == TrashKind::Note && i.scope == Some(scope) && (role.is_none() || i.role.as_deref() == role)).collect()
}

/// "Deleted 2 h ago by You \u{b7} too long".
pub fn trash_meta(item: &TrashItem, now: i64) -> String {
    let mut text = format!("Deleted {} by {}", time_label(&item.deleted_at, now), item.by);
    if !item.reason.trim().is_empty() {
        text.push_str(&format!(" \u{b7} {}", item.reason.trim()));
    }
    text
}

fn key_ref(key: &NoteKey) -> ItemRef {
    ItemRef { kind: TrashKind::Note, scope: Some(key.scope), role: key.role.clone(), path: key.path.clone() }
}

impl AppView {
    /// The header of Notes & artifacts (the notes and the artifacts share it): the three tabs and the filter.
    pub(in crate::view) fn declare_notes_header(&self, cx: &mut Context<Self>) {
        let view = cx.entity();
        let counts = self.memory_counts();
        let mut spec = HeaderSpec::new();
        for (tab, n) in [(Tab::Shared, counts[0]), (Tab::Role, counts[1]), (Tab::Artifacts, counts[3])] {
            let view = view.clone();
            spec = spec.tab(HeaderTab::new(("notes-tab", tab as usize), tab.label(), self.memory.tab == tab).count(n).on_click(move |_, _, cx| {
                view.update(cx, |this, cx| this.select_memory_tab(tab, cx));
            }));
        }
        let busy = self.memory.cleanup_busy;
        spec = spec.action(
            Btn::new("memory-clean-all", "Clean everything")
                .disabled(busy)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.run_cleanup(CleanupTarget::All, None, CleanupMode::Clean, None, cx))),
        );
        if let Some(filter) = self.memory.filter.clone() {
            spec = spec.action(filter);
        }
        declare_header(cx, spec);
    }

    /// What is typed in the filter box of the header.
    pub(in crate::view) fn filter_text(&self, cx: &App) -> String {
        self.memory.filter.as_ref().map(|f| f.read(cx).value(cx)).unwrap_or_default()
    }

    pub(in crate::view) fn render_notes(&self, window_height: f32, cx: &mut Context<Self>) -> AnyElement {
        self.declare_notes_header(cx);
        let tab = self.memory.tab;
        let scope = tab.scope().unwrap_or(NoteScope::Shared);
        let now = resume_time::now_epoch();
        let list = notes_in_tab(&self.memory.notes, tab);
        let selected = selected_note(&list, self.memory.selected.as_ref());
        // The role the tab shows: the one of the note in view.
        let role = if tab == Tab::Role { selected.and_then(|n| n.role.clone()) } else { None };
        let chars: u64 = list.iter().filter(|n| tab != Tab::Role || n.role == role).map(|n| n.size).sum();
        let trashed = trash_of(&self.memory.trash, scope, role.as_deref());
        let strip = self.render_notes_strip(chars as usize, role.clone(), trashed.len(), cx);
        let mut dialog = None;
        let body: AnyElement = if self.memory.show_trash {
            let list_pane = self.render_trash_list(&trashed, now, cx);
            let right = centred(div().text_size(px(12.5)).text_color(tokens(cx).mu).child("Restore a note to read it again."));
            AreaScreen::new("notes-trash-area").scrolls(&self.scrolls, "notes-trash").list(300., list_pane).detail(right).into_any_element()
        } else if let Some(selected) = selected {
            let key = note_key(selected);
            let history = self.memory.history.as_ref().filter(|h| h.key == key);
            let (width, left, right) = match history {
                Some(history) => (280., self.render_history_list(history, selected, now, cx), self.render_history_detail(history, selected, now, cx)),
                None => (300., self.render_note_list(&list, selected, now, cx), self.render_note_detail(selected, now, window_height, cx)),
            };
            dialog = self.render_notes_dialog(selected, now, cx);
            let mode = if history.is_some() { "history" } else { "notes" };
            AreaScreen::new("notes-area")
                .pane_scroll(&self.scrolls, "list", format!("notes/{tab:?}/{mode}/list"))
                .pane_scroll(&self.scrolls, "detail", format!("notes/{tab:?}/{mode}/detail/{key:?}"))
                .pane_scroll(&self.scrolls, "aside", format!("notes/{tab:?}/aside"))
                .list(width, left)
                .detail(right).into_any_element()
        } else {
            let title = if tab == Tab::Role { "No role notes yet" } else { "No shared notes yet" };
            centred(empty_state("book-open", title, empty_notes_text(tab), None, cx))
        };
        let dialog = dialog.or_else(|| self.render_trash_dialog(selected, cx));
        div()
            .id("notes")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .size_full()
            .child(strip)
            .child(div().relative().flex().flex_1().min_h_0().child(body))
            .children(dialog)
            .into_any_element()
    }

    /// Above the panes: the size of the notes against the budget, Clean up and the trash.
    fn render_notes_strip(&self, chars: usize, role: Option<String>, trashed: usize, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let busy = self.memory.cleanup_busy;
        let target = if self.memory.tab == Tab::Role { CleanupTarget::Role } else { CleanupTarget::Shared };
        let show_trash = self.memory.show_trash;
        let budget = self.limits.note_budget_chars as usize;
        div()
            .flex()
            .flex_col()
            .flex_none()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(16.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(t.line)
                    .child(div().text_size(px(12.)).text_color(if over_budget(chars, budget) { t.amb_tx } else { t.tx2 }).child(budget_text(chars, budget)))
                    .child(div().flex_1())
                    .child(
                        Btn::new("notes-cleanup", "Clean up")
                            .size(BtnSize::Small)
                            .disabled(busy)
                            .on_click({
                                let role = role.clone();
                                cx.listener(move |this, _: &ClickEvent, _, cx| this.run_cleanup(target, role.clone(), CleanupMode::Clean, None, cx))
                            }),
                    )
                    .child(
                        Btn::new("notes-optimize", if self.memory.cleanup_mode == Some(CleanupMode::Optimize) { "Optimizing\u{2026}" } else { "Optimize" })
                            .size(BtnSize::Small)
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.run_cleanup(target, role.clone(), CleanupMode::Optimize, None, cx))),
                    )
                    .when(trashed > 0 || show_trash, |d| {
                        d.child(
                            Btn::new("notes-trash-toggle", trash_label(trashed))
                                .size(BtnSize::Small)
                                .icon("trash-2")
                                .kind(if show_trash { BtnKind::Primary } else { BtnKind::Outline })
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_show_trash(cx))),
                        )
                    }),
            )
            .children(self.render_cleanup_notice(cx).map(|line| line.px(px(16.)).py(px(6.))))
    }

    /// The trashed notes of the scope in place of the list of notes.
    fn render_trash_list(&self, items: &[&TrashItem], now: i64, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let rows: Vec<AnyElement> = items
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                let id = item.id.clone();
                let path = match (&item.role, item.scope) {
                    (Some(role), Some(NoteScope::Role)) => format!("{role}/{}", item.path),
                    _ => item.path.clone(),
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .py(px(9.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(div().truncate().font_family(mono.clone()).text_size(px(11.5)).text_color(t.tx).child(path))
                            .child(div().text_size(px(11.5)).text_color(t.tx2).child(trash_meta(item, now))),
                    )
                    .child(Btn::new(("trash-restore", ix), "Restore").size(BtnSize::Small).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.restore_trash(vec![id.clone()], cx))))
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(6.))
                    .pb(px(6.))
                    .child(Btn::new("trash-back", "Back to notes").size(BtnSize::Small).icon("arrow-left").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_show_trash(cx))))
                    .child(div().flex_1())
                    .child(
                        Btn::new("trash-empty", "Empty trash\u{2026}")
                            .size(BtnSize::Small)
                            .kind(BtnKind::Destructive)
                            .disabled(self.memory.trash.is_empty())
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.ask_empty_trash(cx))),
                    ),
            )
            .children(rows)
            .when(items.is_empty(), |d| d.child(div().px(px(6.)).py(px(8.)).text_size(px(11.5)).text_color(t.mu).child("Nothing in the trash.")))
    }

    /// The confirmations of deleting a note and of emptying the trash.
    fn render_trash_dialog(&self, selected: Option<&Note>, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.memory.empty_trash_confirm {
            let dialog = confirmation(
                ConfirmTone::Destructive,
                EMPTY_TRASH_TITLE,
                EMPTY_TRASH_BODY,
                vec![
                    Btn::new("trash-empty-no", "Cancel").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_empty_trash(cx))).into_any_element(),
                    Btn::new("trash-empty-yes", "Empty trash")
                        .kind(BtnKind::ConfirmDestructive)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.memory.empty_trash_confirm = false;
                            this.empty_trash(cx);
                        }))
                        .into_any_element(),
                ],
                cx,
            );
            return Some(modal("trash-empty-dialog", dialog, cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_empty_trash(cx)), cx).into_any_element());
        }
        let note = selected.filter(|n| self.memory.note_delete_confirm.as_ref() == Some(&note_key(n)))?;
        let item = note_ref(note);
        let dialog = confirmation(
            ConfirmTone::Destructive,
            delete_note_title(&display_path(note)),
            DELETE_NOTE_BODY,
            vec![
                Btn::new("note-delete-no", "Cancel").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_delete_note(cx))).into_any_element(),
                Btn::new("note-delete-yes", "Delete")
                    .kind(BtnKind::ConfirmDestructive)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.memory.note_delete_confirm = None;
                        this.trash_items(vec![item.clone()], cx);
                    }))
                    .into_any_element(),
            ],
            cx,
        );
        Some(modal("note-delete-dialog", dialog, cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_delete_note(cx)), cx).into_any_element())
    }

    pub(in crate::view) fn render_note_list(&self, list: &[&Note], selected: &Note, now: i64, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let filter = self.filter_text(cx);
        let selected_key = note_key(selected);
        let shown: Vec<&Note> = list.iter().copied().filter(|n| note_matches(n, &filter)).collect();
        let rows: Vec<AnyElement> = shown
            .iter()
            .enumerate()
            .map(|(ix, note)| {
                let key = note_key(note);
                let is_selected = key == selected_key;
                let checked = self.memory.selected_notes.contains(&key);
                let view = cx.entity();
                let toggle_key = key.clone();
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .pl(px(8.))
                    .pr(px(10.))
                    .py(px(9.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if is_selected { t.ac_line } else { clear() })
                    .bg(if is_selected { t.sel } else { clear() })
                    .when(!is_selected, |d| d.hover(move |s| s.bg(t.s2)))
                    .child(div().pt(px(1.)).child(Checkbox::new(("note-check", ix), if checked { CheckState::On } else { CheckState::Off }).on_click(move |_, _, cx| {
                        view.update(cx, |this, cx| this.toggle_note_selected(toggle_key.clone(), cx));
                    })))
                    .child(
                        div()
                            .id(("note-row", ix))
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_note(key.clone(), cx)))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(div().min_w_0().truncate().font_family(mono.clone()).text_size(px(11.5)).text_color(t.tx).child(display_path(note)))
                                    .when(note.pinned, |d| d.child(small_tag("pinned", TagKind::Info, cx)))
                                    .when(note.stale, |d| d.child(small_tag("stale", TagKind::Amber, cx))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .text_size(px(11.5))
                                    .text_color(t.tx2)
                                    .child(div().min_w_0().truncate().child(note_meta(note, now)))
                                    .child(div().flex_1())
                                    .child(
                                        div()
                                            .flex()
                                            .flex_none()
                                            .items_center()
                                            .gap(px(3.))
                                            .text_size(px(11.))
                                            .text_color(t.fa)
                                            .child(icon("eye", 12., t.fa))
                                            .child(note.readers.len().to_string()),
                                    ),
                            ),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(6.))
                    .pt(px(4.))
                    .pb(px(6.))
                    .child(div().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(t.fa).child(list_title(self.memory.tab)))
                    .child(div().flex_1())
                    .child(div().text_size(px(11.)).text_color(t.fa).child(if filter.trim().is_empty() { list.len().to_string() } else { format!("{} of {}", shown.len(), list.len()) })),
            )
            .when(!self.memory.selected_notes.is_empty(), |d| d.child(self.render_selection_bar(cx)))
            .children(rows)
            .when(shown.is_empty(), |d| d.child(div().px(px(6.)).py(px(8.)).text_size(px(11.5)).text_color(t.mu).child(format!("No note matches \u{201c}{}\u{201d}.", filter.trim()))))
            .child(
                div()
                    .px(px(6.))
                    .py(px(8.))
                    .text_size(px(11.5))
                    .line_height(relative(1.5))
                    .text_color(t.fa)
                    .child(markdown("notes-list-foot", "Notes are created by agents with `memory_write`. You can edit, restore or read them here.")),
            )
    }

    /// "3 selected" with Delete, Clean up and Clear above the list.
    fn render_selection_bar(&self, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let refs: Vec<ItemRef> = self.memory.selected_notes.iter().map(key_ref).collect();
        let (delete_refs, clean_refs, optimize_refs) = (refs.clone(), refs.clone(), refs);
        let busy = self.memory.cleanup_busy;
        let target = if self.memory.tab == Tab::Role { CleanupTarget::Role } else { CleanupTarget::Shared };
        let role = self.memory.selected_notes.first().and_then(|k| k.role.clone());
        let optimize_role = role.clone();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .px(px(8.))
            .py(px(6.))
            .mb(px(4.))
            .rounded(px(8.))
            .bg(t.s2)
            .child(div().text_size(px(11.5)).text_color(t.tx).child(selected_text(self.memory.selected_notes.len())))
            .child(div().flex_1())
            .child(Btn::new("notes-sel-delete", "Delete").size(BtnSize::Small).kind(BtnKind::Destructive).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.trash_items(delete_refs.clone(), cx))))
            .child(
                Btn::new("notes-sel-clean", "Clean up")
                    .size(BtnSize::Small)
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.run_cleanup(target, role.clone(), CleanupMode::Clean, Some(clean_refs.clone()), cx))),
            )
            .child(
                Btn::new("notes-sel-optimize", "Optimize")
                    .size(BtnSize::Small)
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.run_cleanup(target, optimize_role.clone(), CleanupMode::Optimize, Some(optimize_refs.clone()), cx))),
            )
            .child(Btn::new("notes-sel-clear", "Clear").size(BtnSize::Small).kind(BtnKind::Ghost).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.clear_selection(cx))))
    }

    pub(in crate::view) fn render_note_detail(&self, note: &Note, now: i64, window_height: f32, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let key = note_key(note);
        let body = self.memory.body.as_ref().filter(|b| b.key == key);
        let editor = self.memory.editor.as_ref().filter(|e| e.key == key);
        let loaded = body.is_some_and(|b| b.text.is_some());
        let unsaved = editor.is_some() && self.editor_unsaved(cx);

        let title = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(div().min_w_0().font_family(mono.clone()).text_size(px(13.)).text_color(t.tx).child(display_path(note)))
            .child(match editor {
                Some(_) => tag(if unsaved { "Editing \u{b7} unsaved" } else { "Editing" }, if unsaved { TagKind::Amber } else { TagKind::Info }, Some("square-pen"), cx),
                None => small_tag(scope_tag(note), TagKind::Neutral, cx),
            })
            .child(div().flex_1())
            .children(match editor {
                Some(editor) => vec![
                    Btn::new("note-cancel", "Cancel").disabled(editor.saving).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_edit(cx))).into_any_element(),
                    Btn::new("note-save", "Save")
                        .kind(BtnKind::Primary)
                        .key("\u{2318}S")
                        .disabled(editor.saving || editor.conflict.is_some())
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save_edit(cx)))
                        .into_any_element(),
                ],
                None => vec![
                    Btn::new("note-pin", if note.pinned { "Unpin" } else { "Pin" })
                        .on_click({
                            let (item, pinned) = (note_ref(note), !note.pinned);
                            cx.listener(move |this, _: &ClickEvent, _, cx| this.set_pin(item.clone(), pinned, cx))
                        })
                        .into_any_element(),
                    Btn::new("note-optimize", "Optimize")
                        .disabled(self.memory.cleanup_busy)
                        .on_click({
                            let (item, role) = (note_ref(note), note.role.clone());
                            let target = if note.scope == NoteScope::Role { CleanupTarget::Role } else { CleanupTarget::Shared };
                            cx.listener(move |this, _: &ClickEvent, _, cx| this.run_cleanup(target, role.clone(), CleanupMode::Optimize, Some(vec![item.clone()]), cx))
                        })
                        .into_any_element(),
                    Btn::new("note-delete", "Delete\u{2026}")
                        .kind(BtnKind::Destructive)
                        .on_click({
                            let key = key.clone();
                            cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_delete_note(key.clone(), cx))
                        })
                        .into_any_element(),
                    Btn::new("note-history", "History").icon("history").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_history(cx))).into_any_element(),
                    Btn::new("note-edit", "Edit")
                        .kind(BtnKind::Primary)
                        .icon("square-pen")
                        .key("\u{2318}E")
                        .disabled(!loaded)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.start_edit(window, cx)))
                        .into_any_element(),
                ],
            });

        // Who wrote it last, and when.
        let written = {
            let line = div().flex().flex_wrap().items_center().gap(px(6.)).text_size(px(12.)).text_color(t.tx2);
            match last_writer(note) {
                Some(w) => line
                    .child("Written by")
                    .child(agent_chip(self, "note-writer", &w.name, w.agent_id.as_deref(), cx))
                    .child(format!("at {} \u{b7} {}", exact_time(&w.time, now), artifact_size(note.size))),
                None => line.child(format!("Written outside Metal at {} \u{b7} {}", exact_time(&note.updated_at, now), artifact_size(note.size))),
            }
        };
        // Who has read it.
        let readers = div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(div().text_size(px(11.5)).text_color(t.fa).child("Read by"))
            .child(if note.readers.is_empty() {
                div().text_size(px(12.)).text_color(t.mu).child("Nobody yet")
            } else {
                div().flex().flex_wrap().gap(px(6.)).children(note.readers.iter().enumerate().map(|(ix, r)| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .px(px(8.))
                        .py(px(2.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(t.line)
                        .bg(t.s2)
                        .text_size(px(11.5))
                        .text_color(t.tx)
                        .when_some(self.agent_status(r.agent_id.as_deref()), |d, s| d.child(glyph(s, 14., cx)))
                        .child(div().id(("note-reader", ix)).child(r.name.clone()))
                        .child(div().text_size(px(10.5)).text_color(t.fa).child(time_label(&r.time, now)))
                }))
            });

        let text_block: AnyElement = match (editor, body) {
            (Some(editor), _) => TextArea::new(&editor.input).mono(true).rows(editor_rows(window_height)).into_any_element(),
            (None, Some(Body { text: Some(text), .. })) => div()
                .text_size(px(13.))
                .line_height(relative(1.5))
                .text_color(t.tx2)
                .child(markdown(SharedString::from(format!("note-md-{}", display_path(note))), text.clone()))
                .into_any_element(),
            (None, Some(Body { error: Some(error), .. })) => Notice::new("note-read-error", NoticeKind::Error, error.clone()).into_any_element(),
            _ => div().text_size(px(12.)).text_color(t.mu).child("Loading\u{2026}").into_any_element(),
        };
        // The note changed under the editor: the dialog opens when Save is pressed, this tells earlier.
        let changed = editor.filter(|e| e.conflict.is_none()).and_then(|e| changed_notice(note, &e.base_updated_at, now));

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .px(px(22.))
            .py(px(16.))
            .child(title)
            .when_some(changed, |d, text| d.child(Notice::new("note-changed", NoticeKind::Warning, text)))
            .when_some(editor.and_then(|e| e.error.clone()), |d, text| d.child(Notice::new("note-write-error", NoticeKind::Error, text)))
            .child(written)
            .child(readers)
            .child(div().h(px(1.)).bg(t.line))
            .child(text_block)
    }

    /// The versions of a note in place of the list of notes (screens.md 3.15).
    fn render_history_list(&self, history: &History, note: &Note, now: i64, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let versions = history.versions.as_deref();
        let head = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(2.))
            .pb(px(8.))
            .child(IconBtn::new("history-back", "arrow-left", "Back to note").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_history(cx))))
            .child(div().text_size(px(13.)).font_weight(FontWeight::BOLD).text_color(t.tx).child("History"))
            .when_some(versions, |d, v| d.child(div().text_size(px(10.5)).text_color(t.fa).child(kept_text(v.len()))));
        let body: AnyElement = match (versions, history.error.as_ref()) {
            (_, Some(error)) => Notice::new("history-error", NoticeKind::Error, error.clone()).into_any_element(),
            (None, None) => div().px(px(6.)).text_size(px(12.)).text_color(t.mu).child("Loading\u{2026}").into_any_element(),
            (Some([]), None) => div().px(px(6.)).text_size(px(12.)).text_color(t.mu).child("No history recorded for this note yet.").into_any_element(),
            (Some(versions), None) => {
                let picked = selected_version(versions, history.chosen.as_ref());
                let newest_current = versions.first().is_some_and(|v| newest_is_current(v, self.present_body(note), &note.updated_at));
                let rows: Vec<AnyElement> = versions
                    .iter()
                    .enumerate()
                    .map(|(ix, version)| {
                        let is_selected = picked.is_some_and(|p| std::ptr::eq(p, version));
                        let (time, name) = (version.time.clone(), version.name.clone());
                        let counts = history.counts.get(ix).copied().flatten();
                        div()
                            .id(("history-row", ix))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(px(8.))
                            .text_size(px(12.))
                            .text_color(t.tx)
                            .bg(if is_selected { t.sel } else { clear() })
                            .cursor_pointer()
                            .when(!is_selected, |d| d.hover(move |s| s.bg(t.s2)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_version(time.clone(), name.clone(), cx)))
                            .child(div().flex_none().w(px(28.)).text_size(px(11.)).text_color(t.fa).child(version_label(ix, versions.len())))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(1.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .child(div().min_w_0().truncate().font_weight(if is_selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM }).child(version.name.clone()))
                                            .when(ix == 0 && newest_current, |d| d.child(small_tag("Current", TagKind::Neutral, cx))),
                                    )
                                    .child(div().text_size(px(10.5)).text_color(t.fa).child(time_label(&version.time, now))),
                            )
                            .when_some(counts, |d, (added, removed)| {
                                d.child(div().flex_none().text_size(px(11.)).text_color(t.add).child(format!("+{added}")))
                                    .child(div().flex_none().text_size(px(11.)).text_color(t.dele).child(format!("\u{2212}{removed}")))
                            })
                            .into_any_element()
                    })
                    .collect();
                div().flex().flex_col().gap(px(2.)).children(rows).into_any_element()
            }
        };
        div().flex().flex_col().p(px(10.)).child(head).child(body)
    }

    fn render_history_detail(&self, history: &History, note: &Note, now: i64, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let view = cx.entity();
        let pane = |content: Div| div().flex().flex_col().gap(px(12.)).px(px(22.)).py(px(16.)).child(content);
        let versions = match (history.versions.as_deref(), history.error.as_ref()) {
            (Some(versions), _) if !versions.is_empty() => versions,
            (Some(_), _) => {
                return pane(div().child(empty_state(
                    "history",
                    "No history yet",
                    "Every save of this note, by an agent or by you, is kept here. The 50 newest versions are kept.",
                    None,
                    cx,
                )))
            }
            _ => return pane(div().text_size(px(12.)).text_color(t.mu).child(if history.error.is_some() { "The history could not be read." } else { "Loading\u{2026}" })),
        };
        let picked = selected_version(versions, history.chosen.as_ref());
        let picked_ix = picked.and_then(|p| versions.iter().position(|v| std::ptr::eq(v, p)));
        let newest_current = versions.first().is_some_and(|v| newest_is_current(v, self.present_body(note), &note.updated_at));
        let picked_is_current = newest_current && picked_ix == Some(0);
        let can_restore = !picked_is_current && self.memory.body.as_ref().is_some_and(|b| b.key == note_key(note) && b.text.is_some());

        let title = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(div().min_w_0().font_family(mono).text_size(px(13.)).text_color(t.tx).child(display_path(note)))
            .when_some(picked.zip(picked_ix), |d, (v, ix)| {
                d.child(div().text_size(px(12.)).text_color(t.tx2).child(format!("{} by {} \u{b7} {}", version_label(ix, versions.len()), v.name, exact_time(&v.time, now))))
            })
            .child(div().flex_1());
        let changes_label = match picked_ix {
            Some(ix) if ix + 1 < versions.len() => format!("Changes from {}", version_label(ix + 1, versions.len())),
            _ => "Changes".to_string(),
        };
        let items: Vec<AnyElement> = HistoryView::ALL
            .iter()
            .map(|&mode| {
                let label = if mode == HistoryView::Changes { changes_label.clone() } else { mode.label().to_string() };
                seg_item(("history-view", mode as usize), label, history.view == mode, false, cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_history_view(mode, cx)))
                    .into_any_element()
            })
            .collect();
        let controls = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(seg_group(items, cx))
            .when(!picked_is_current, |d| {
                d.child(
                    Btn::new("history-restore", "Restore in editor")
                        .kind(BtnKind::Primary)
                        .icon("undo-2")
                        .disabled(!can_restore)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.restore_version(window, cx))),
                )
            });

        let picked_text = picked.map(|v| v.body.clone()).unwrap_or_default();
        let (hunk, counts, footnote) = match (history.view, picked_ix) {
            (HistoryView::Changes, Some(ix)) => match changes_for(versions, ix) {
                Changes::First(lines) => (to_hunk(&lines, Some(FIRST_VERSION.to_string())), Some(change_counts(&lines)), None),
                Changes::Diff(lines) => (to_hunk(&lines, None), Some(change_counts(&lines)), None),
                Changes::TooLong => (whole_hunk(&picked_text), None, Some(TOO_LONG_TO_COMPARE.to_string())),
            },
            _ => (whole_hunk(&picked_text), None, None),
        };
        let expanded = self.memory.diff_expanded.clone();
        let diff = DiffView::new("history-diff", vec![hunk]).fold(3).expanded(expanded).on_expand(move |key, _, cx| {
            view.update(cx, |this, cx| {
                this.memory.diff_expanded.insert(key);
                cx.notify();
            });
        });
        let foot = match (counts, footnote) {
            (Some(c), _) => Some(format!("{} Versions older than the {VERSIONS_KEPT} newest are dropped.", counts_text(c))),
            (None, note) => note,
        };

        pane(
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(title.child(controls))
                .when(!picked_is_current, |d| {
                    d.child(Notice::new(
                        "history-restore-note",
                        NoticeKind::Info,
                        "Restoring opens this version in the editor. Nothing is saved until you press Save, and the current version stays in history.",
                    ))
                })
                .child(diff)
                .when_some(foot, |d, text| d.child(div().text_size(px(11.5)).text_color(t.fa).child(text))),
        )
    }

    /// The dialog over the note: the question about unsaved text, or the note that changed meanwhile.
    pub(in crate::view) fn render_notes_dialog(&self, note: &Note, now: i64, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editor = self.memory.editor.as_ref().filter(|e| e.key == note_key(note))?;
        if let Some(conflict) = editor.conflict.as_ref() {
            return Some(modal("note-conflict", self.render_conflict(editor, conflict, now, cx), cx.listener(|this, _: &ClickEvent, _, cx| this.back_to_editing(cx)), cx).into_any_element());
        }
        self.memory.leave.as_ref()?;
        let dialog = confirmation(
            ConfirmTone::Unsaved,
            discard_prompt(&display_path(note)),
            "What you typed is not saved. Discarding drops it and keeps the note as it is.",
            vec![
                Btn::new("note-keep-editing", "Keep editing").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.keep_editing(cx))).into_any_element(),
                Btn::new("note-discard", "Discard changes")
                    .kind(BtnKind::ConfirmDestructive)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.discard_changes(cx)))
                    .into_any_element(),
            ],
            cx,
        );
        Some(modal("note-discard-dialog", dialog, cx.listener(|this, _: &ClickEvent, _, cx| this.keep_editing(cx)), cx).into_any_element())
    }

    /// "This note changed while you were editing": your lines and theirs, each against the version
    /// the editor started from (screens.md 3.14).
    fn render_conflict(&self, editor: &Editor, conflict: &Conflict, now: i64, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let mine = editor.input.read(cx).value().to_string();
        let column = |id: &'static str, heading: String, lines: Option<Vec<DiffLine>>, text: &str| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(6.))
                .child(div().text_size(px(11.5)).text_color(t.tx2).child(heading))
                .child(diff_box(id, lines, text, cx))
        };
        let columns = div()
            .flex()
            .items_stretch()
            .gap(px(12.))
            .child(column("conflict-mine", "Yours (unsaved)".into(), line_diff(&editor.base_body, &mine), &mine))
            .child(column("conflict-theirs", theirs_heading(&conflict.writer, &conflict.updated_at, now), line_diff(&editor.base_body, &conflict.body), &conflict.body));
        let who = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .child(agent_chip(self, "conflict-writer", &conflict.writer, None, cx))
            .child(conflict_saved(&conflict.updated_at, now));
        let body = div().flex().flex_col().gap(px(12.)).child(who).child(columns);
        let saving = editor.saving;
        confirmation(
            ConfirmTone::Conflict,
            conflict_title(),
            body,
            vec![
                Btn::new("conflict-overwrite", "Overwrite with mine")
                    .kind(BtnKind::Destructive)
                    .disabled(saving)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.overwrite_edit(cx)))
                    .into_any_element(),
                div().flex_1().into_any_element(),
                Btn::new("conflict-theirs", "Keep theirs").disabled(saving).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.keep_theirs(cx))).into_any_element(),
                Btn::new("conflict-back", "Back to editing")
                    .kind(BtnKind::Primary)
                    .disabled(saving)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.back_to_editing(cx)))
                    .into_any_element(),
            ],
            cx,
        )
        .w(px(720.))
    }
}

/// A box of code lines for the conflict dialog: added lines green, removed ones red, long runs of
/// unchanged lines folded to a row. A text too long to compare is shown as it is.
fn diff_box(id: &'static str, lines: Option<Vec<DiffLine>>, whole: &str, cx: &App) -> AnyElement {
    let t = tokens(cx);
    let row = |sign: &'static str, text: &str, color: Option<(Hsla, Hsla)>| {
        div()
            .flex()
            .gap(px(6.))
            .px(px(4.))
            .when_some(color, |d, (fg, bg)| d.bg(bg).text_color(fg))
            .child(div().flex_none().w(px(8.)).child(sign))
            .child(div().flex_1().min_w_0().child(if text.is_empty() { " ".to_string() } else { text.to_string() }))
    };
    let rows: Vec<AnyElement> = match lines.as_deref() {
        Some(lines) => collapse_diff(lines)
            .into_iter()
            .map(|r| match r {
                DiffRow::Line(DiffLine::Same(text)) => row(" ", text, None).into_any_element(),
                DiffRow::Line(DiffLine::Added(text)) => row("+", text, Some((t.add, t.add_tint))).into_any_element(),
                DiffRow::Line(DiffLine::Removed(text)) => row("\u{2212}", text, Some((t.dele, t.dele_tint))).into_any_element(),
                DiffRow::Skipped(n) => div().px(px(4.)).text_color(t.fa).child(skipped_text(n)).into_any_element(),
            })
            .collect(),
        None => vec![div().child(whole.to_string()).into_any_element()],
    };
    div()
        .id(id)
        .flex_1()
        .max_h(px(240.))
        .overflow_y_scroll()
        .px(px(10.))
        .py(px(8.))
        .rounded(px(8.))
        .border_1()
        .border_color(t.line2)
        .bg(t.code_bg)
        .font_family(mono_font(cx))
        .text_size(px(11.))
        .line_height(relative(1.5))
        .text_color(t.tx2)
        .child(div().flex().flex_col().children(rows))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::super::fixtures::{access, now, note, version};
    use super::{
        Changes, Decision, DiffLine, DiffRow, Leave, MAX_DIFF_LINES, NoteKey, Tab, all_added, change_counts, changed_notice, changes_for, collapse_diff, conflict_saved,
        counts_text, decide_leave, discard_prompt, display_path, editor_rows, empty_notes_text, exact_time, is_unsaved, kept_text, kept_version, landing, last_writer, line_diff,
        list_title, newest_is_current, note_key, note_matches, note_meta, notes_in_tab, scope_tag, selected_note, selected_version, skipped_text, theirs_heading, to_hunk,
        version_counts, version_label, whole_hunk, DELETE_NOTE_BODY, EMPTY_TRASH_BODY, budget_text, delete_note_title, kb_text, over_budget, selected_text, trash_label, trash_meta, trash_of,
    };
    use crate::ui::data::DiffLine as UiLine;
    use core::prelude::v1::test;
    use metal_protocol::{NoteScope, NoteVersion, TrashItem, TrashKind};

    fn trashed(id: &str, scope: NoteScope, role: Option<&str>, kind: TrashKind) -> TrashItem {
        TrashItem { id: id.into(), kind, scope: Some(scope), role: role.map(Into::into), path: "a.md".into(), size: 10, deleted_at: "2026-12-07T14:00:00.000+01:00".into(), by: "You".into(), reason: "old".into(), cleanup_id: None }
    }

    #[test]
    fn the_budget_text_sets_the_size_against_the_budget() {
        assert_eq!(kb_text(950), "950 B");
        assert_eq!(kb_text(6000), "6 KB");
        assert_eq!(kb_text(7200), "7.2 KB");
        assert_eq!(budget_text(7200, 6000), "7.2 KB / 6 KB");
        assert!(over_budget(6001, 6000));
        assert!(!over_budget(6000, 6000));
    }

    #[test]
    fn the_trash_and_selection_labels_carry_the_count() {
        assert_eq!(trash_label(3), "Trash (3)");
        assert_eq!(selected_text(2), "2 selected");
    }

    #[test]
    fn the_delete_dialog_names_the_path_and_the_restore_period() {
        assert_eq!(delete_note_title("team/a.md"), "Delete team/a.md?");
        assert_eq!(DELETE_NOTE_BODY, "It moves to the trash and can be restored for 30 days.");
        assert!(EMPTY_TRASH_BODY.contains("permanently deletes everything in the trash, notes and artifacts"));
    }

    #[test]
    fn the_trash_of_a_tab_holds_its_notes_of_the_role_shown() {
        let items = vec![
            trashed("1", NoteScope::Shared, None, TrashKind::Note),
            trashed("2", NoteScope::Role, Some("dev"), TrashKind::Note),
            trashed("3", NoteScope::Role, Some("qa"), TrashKind::Note),
            trashed("4", NoteScope::Shared, None, TrashKind::Artifact),
        ];
        let ids = |v: Vec<&TrashItem>| v.iter().map(|i| i.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(trash_of(&items, NoteScope::Shared, None)), ["1"]);
        assert_eq!(ids(trash_of(&items, NoteScope::Role, Some("dev"))), ["2"]);
        assert_eq!(ids(trash_of(&items, NoteScope::Role, None)), ["2", "3"]);
        assert!(trash_meta(&items[0], now()).starts_with("Deleted "));
        assert!(trash_meta(&items[0], now()).ends_with("by You \u{b7} old"));
    }

    #[test]
    fn role_notes_show_their_role_in_the_path_and_the_tag() {
        let shared = note(NoteScope::Shared, None, "decisions/a.md", "");
        let role = note(NoteScope::Role, Some("developer"), "build.md", "");
        assert_eq!(display_path(&shared), "decisions/a.md");
        assert_eq!(display_path(&role), "developer/build.md");
        assert_eq!((scope_tag(&shared).as_str(), scope_tag(&role).as_str()), ("Shared", "Role \u{b7} developer"));
    }

    #[test]
    fn tabs_list_their_own_scope_newest_first() {
        let notes = vec![
            note(NoteScope::Shared, None, "old.md", "2026-12-02T09:30:00.000+01:00"),
            note(NoteScope::Role, Some("developer"), "r.md", "2026-12-03T09:30:00.000+01:00"),
            note(NoteScope::Shared, None, "new.md", "2026-12-07T14:11:00.000+01:00"),
        ];
        let shared: Vec<&str> = notes_in_tab(&notes, Tab::Shared).iter().map(|n| n.path.as_str()).collect();
        assert_eq!(shared, ["new.md", "old.md"]);
        assert_eq!(notes_in_tab(&notes, Tab::Role).len(), 1);
        assert!(notes_in_tab(&notes, Tab::Tasks).is_empty());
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
    fn the_filter_looks_at_the_path_and_at_who_wrote() {
        let mut n = note(NoteScope::Role, Some("developer"), "build.md", "");
        n.writers = vec![access("Leader #1", "")];
        assert!(note_matches(&n, ""));
        assert!(note_matches(&n, "developer/build"));
        assert!(note_matches(&n, "leader"));
        assert!(!note_matches(&n, "redis"));
    }

    #[test]
    fn list_rows_name_the_last_writer_and_the_time() {
        let mut n = note(NoteScope::Shared, None, "a.md", "2026-12-07T14:11:00.000+01:00");
        n.writers = vec![access("Explorer #1", "2026-12-07T13:00:00.000+01:00"), access("Developer #2", "2026-12-07T14:11:00.000+01:00")];
        assert_eq!(last_writer(&n).unwrap().name, "Developer #2");
        assert_eq!(note_meta(&n, now()), "Developer #2 \u{b7} 14:11");
        n.writers = vec![access("You", "2026-12-02T09:30:00.000+01:00")];
        assert_eq!(note_meta(&n, now()), "You \u{b7} 2 Dec 09:30");
        n.writers.clear();
        assert_eq!(note_meta(&n, now()), "Written outside Metal \u{b7} 14:11");
    }

    #[test]
    fn the_note_view_names_todays_writes_to_the_second() {
        assert_eq!(exact_time("2026-12-07T14:11:09.000+01:00", now()), "14:11:09");
        assert_eq!(exact_time("2026-12-04T16:02:00.000+01:00", now()), "4 Dec 16:02");
        assert_eq!(conflict_saved("2026-12-07T14:12:30.000+01:00", now()), "saved a new version at 14:12:30.");
        assert_eq!(theirs_heading("Developer #2", "2026-12-07T14:12:30.000+01:00", now()), "Theirs \u{b7} Developer #2 saved at 14:12:30");
    }

    #[test]
    fn titles_and_empty_states_follow_the_tab() {
        assert_eq!(list_title(Tab::Shared), "Newest first");
        assert!(empty_notes_text(Tab::Shared).contains(".metal/memory/shared/"));
        assert!(empty_notes_text(Tab::Role).contains(".metal/memory/roles/<role>/"));
        assert!(empty_notes_text(Tab::Role).contains("memory_write"));
    }

    fn key(path: &str) -> NoteKey {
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
    fn versions_are_numbered_from_the_oldest() {
        assert_eq!(version_label(0, 13), "v13");
        assert_eq!(version_label(12, 13), "v1");
        assert_eq!(kept_text(13), "13 of 50 kept");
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
        // What each version added and removed, for the list.
        assert_eq!(version_counts(&versions), [Some((1, 1)), Some((1, 0)), Some((1, 0))]);
        assert_eq!(counts_text((4, 0)), "4 lines added, 0 removed.");
        assert_eq!(counts_text((1, 1)), "1 line added, 1 removed.");
        assert_eq!(change_counts(&[same("x")]), (0, 0));
    }

    #[test]
    fn a_diff_goes_to_the_diff_view_with_the_numbers_of_both_files() {
        let lines = [same("a"), DiffLine::Removed("b".into()), DiffLine::Added("b2".into()), DiffLine::Added("c".into()), same("d")];
        let hunk = to_hunk(&lines, None);
        assert_eq!(hunk.header, "@@ -1,3 +1,4 @@");
        assert_eq!(hunk.lines[0], UiLine::Context { old: 1, new: 1, text: "a".into() });
        assert_eq!(hunk.lines[1], UiLine::Removed { old: 2, text: "b".into() });
        assert_eq!(hunk.lines[2], UiLine::Added { new: 2, text: "b2".into() });
        assert_eq!(hunk.lines[4], UiLine::Context { old: 3, new: 4, text: "d".into() });
        let whole = whole_hunk("x\ny");
        assert_eq!((whole.header.as_str(), whole.lines.len()), ("2 lines", 2));
        assert_eq!(editor_rows(860.), 34);
        assert_eq!(editor_rows(100.), 8);
    }
}
