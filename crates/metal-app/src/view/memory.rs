//! The three areas that grew out of the old Memory screen: Tasks, Notes & artifacts and Code
//! (worktrees only for now). This file holds what they share: the state, the requests to the
//! sidecar and their answers, the way the shell moves between the areas, and a few small pieces
//! every area draws. Each area has its own file below `memory/`: `tasks`, `notes`, `artifacts`,
//! `code`. The pure parts of each come first in its file and are unit tested.

use std::collections::{HashMap, HashSet};

use super::*;
use gpui_kit::component::input::InputEvent;

use crate::ui::components::{Btn, BtnKind, BtnSize, ConfirmTone, Notice, NoticeKind, TagKind, confirmation, empty_state, mono_font, tag};
use crate::ui::data::{DiffView, FoldKey, agent_link};
use crate::ui::feedback::{PopoverConfirm, modal};
use crate::ui::forms::{MenuEntry, MenuOption, Select, TextArea, TextField};
use crate::ui::glyph::{Status, glyph};
use crate::ui::icons::icon;
use crate::ui::layout::{AreaScreen, HeaderSpec, HeaderTab, declare_header, is_narrow};
use crate::ui::theme::tokens;
use proto::{Access, Artifact, ArtifactKind, CleanupMode, Note, NoteScope, NoteVersion, Task, TaskStatus, Worktree, WorktreeState};

mod artifacts;
pub(crate) mod cleanup;
pub(in crate::view) mod code;
mod code_changes;
mod code_dialogs;
mod code_git;
mod code_history;
mod code_report;
mod notes;
mod tasks;

use code::*;
use notes::*;
use tasks::*;
pub(in crate::view) use tasks::TaskNext;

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
    #[cfg(test)]
    pub const ALL: [Tab; 5] = [Tab::Shared, Tab::Role, Tab::Tasks, Tab::Artifacts, Tab::Worktrees];

    pub fn label(self) -> &'static str {
        match self {
            Self::Shared => "Shared notes",
            Self::Role => "Role notes",
            Self::Tasks => "Tasks",
            Self::Artifacts => "Artifacts",
            Self::Worktrees => "Worktrees",
        }
    }

    /// True for the three tabs of the Notes & artifacts screen.
    pub fn is_notes_area(self) -> bool {
        matches!(self, Self::Shared | Self::Role | Self::Artifacts)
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
    // A removed worktree has no folder: the number is of those on disk.
    [in_scope(NoteScope::Shared), in_scope(NoteScope::Role), tasks.len(), artifacts.len(), worktrees.iter().filter(|w| w.state != WorktreeState::Removed).count()]
}

/// Epoch seconds of a time string; 0 when it cannot be read.
fn epoch(time: &str) -> i64 {
    resume_time::parse_iso(time).map_or(0, |t| t.epoch)
}

/// The time as the app writes it everywhere (build.md): "14:03" today, "6 Dec 14:03" another day of
/// this year, "30 Nov 2025" before that. `now` is epoch seconds. Empty when the time cannot be read.
pub fn time_label(time: &str, now: i64) -> String {
    shell::time_label(time, now).unwrap_or_default()
}

/// "22:07:14": the clock with seconds, for the places that name the exact moment of a write.
pub fn clock_seconds(time: &str) -> String {
    time.chars().skip(11).take(8).collect()
}

/// Width of the window outside the screen: the source list and Master's pane. The screens of the old
/// window (workflows, roles, registry) still work their layout out from it.
pub(super) const SIDE_PANES: f32 = 200. + 320.;

/// True when every word of `filter` (case ignored) occurs in one of `fields`. An empty filter keeps all.
pub fn matches_filter(fields: &[&str], filter: &str) -> bool {
    let filter = filter.trim().to_lowercase();
    filter.split_whitespace().all(|word| fields.iter().any(|f| f.to_lowercase().contains(word)))
}

/// The entry with the latest time; the later entry wins a tie.
pub fn newest_access(list: &[Access]) -> Option<&Access> {
    list.iter().enumerate().max_by_key(|(ix, a)| (epoch(&a.time), *ix)).map(|(_, a)| a)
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
    /// A request of the Changes or History tab (`code_git.rs`).
    Git(code_git::GitCall),
    TaskCreate,
    TaskUpdate { id: u64, form: bool },
    TaskDelete,
    TasksClearDone,
    TrashPut,
    TrashRestore,
    TrashEmpty,
    PinSet,
    CleanupRun { mode: CleanupMode },
    CleanupUndo,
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
    /// What each version added and removed against the one before it, in step with `versions`.
    counts: Vec<Option<(usize, usize)>>,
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
    /// The column picked in the form; `None` keeps the task where it is.
    status: Option<TaskStatus>,
    /// The request is on its way.
    saving: bool,
    _subs: Vec<Subscription>,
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

/// The "Filter…" box in the header of Notes & artifacts. It is a view of its own because an input
/// needs the window to be made, and the screens build their body without one: the box makes its
/// input the first time it is drawn.
pub struct FilterBox {
    input: Option<Entity<InputState>>,
    _sub: Option<Subscription>,
    placeholder: &'static str,
    width: f32,
    /// Put into the input, and focused, the next time the box is drawn (it needs the window).
    pending_text: Option<String>,
    pending_focus: bool,
}

impl FilterBox {
    fn new() -> Self {
        Self::custom("Filter\u{2026}", 160.)
    }

    /// A box with its own placeholder and width (the timeline's "Filter by agent or text").
    pub(super) fn custom(placeholder: &'static str, width: f32) -> Self {
        Self { input: None, _sub: None, placeholder, width, pending_text: None, pending_focus: false }
    }

    /// ⌘F: the cursor goes into the box when it is next drawn.
    pub(super) fn request_focus(&mut self) {
        self.pending_focus = true;
    }

    /// Replaces what is typed when the box is next drawn.
    pub(super) fn set_text(&mut self, text: &str) {
        self.pending_text = Some(text.to_string());
    }

    /// What is typed; empty until the box has been drawn once. A text set for the next frame counts
    /// already, so the screen filters by it in the frame that draws the box.
    pub(super) fn value(&self, cx: &App) -> String {
        if let Some(text) = &self.pending_text {
            return text.clone();
        }
        self.input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default()
    }
}

impl Render for FilterBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = match self.input.clone() {
            Some(input) => input,
            None => {
                let input = cx.new(|cx| InputState::new(window, cx).placeholder(self.placeholder));
                self._sub = Some(cx.subscribe(&input, |_, _, ev: &InputEvent, cx| {
                    if matches!(ev, InputEvent::Change) {
                        cx.notify();
                    }
                }));
                self.input = Some(input.clone());
                input
            }
        };
        if let Some(text) = self.pending_text.take() {
            input.update(cx, |i, cx| i.set_value(text, window, cx));
        }
        if std::mem::take(&mut self.pending_focus) {
            input.update(cx, |i, cx| i.focus(window, cx));
        }
        TextField::new(&input).width(self.width)
    }
}

pub struct State {
    tab: Tab,
    /// Which part of the Code area is on show.
    code_tab: CodeTab,
    /// What the Changes and History tabs hold.
    code: code_git::CodeState,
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
    /// The folds of the history diff the user opened.
    diff_expanded: HashSet<FoldKey>,
    /// A leave that waits for the answer to "Discard your changes?".
    leave: Option<Leave>,
    pending: HashMap<u64, Call>,
    /// The branch whose removal waits for a yes.
    confirm: Option<String>,
    /// The "Removed (N)" group of the Worktrees tab is open.
    removed_open: bool,
    /// The form beside the board (add or edit).
    task_form: Option<TaskForm>,
    task_confirm: Option<TaskConfirm>,
    /// Whose tasks the board shows.
    task_filter: OwnerFilter,
    /// The task being dragged; only meaningful while the window has a drag going.
    dragging: Option<u64>,
    /// The last error of an action on the board; cleared by the next action.
    task_error: Option<String>,
    /// The artifact whose removal waits for a yes.
    artifact_confirm: Option<String>,
    artifact_error: Option<String>,
    /// The items of the trash.
    trash: Vec<proto::TrashItem>,
    show_trash: bool,
    /// The ticked notes and artifacts (by name) of the two lists.
    selected_notes: Vec<NoteKey>,
    selected_artifacts: Vec<String>,
    /// A cleanup is running.
    cleanup_busy: bool,
    /// The mode of the cleanup that is running.
    cleanup_mode: Option<CleanupMode>,
    /// The id of the last cleanup that can still be undone.
    last_cleanup: Option<String>,
    /// The last result or error of a trash, pin or cleanup action.
    cleanup_notice: Option<String>,
    /// The note whose deletion waits for a yes, and whether emptying the trash does.
    note_delete_confirm: Option<NoteKey>,
    empty_trash_confirm: bool,
    /// The last error of an action, by branch; cleared by the next list of worktrees.
    errors: HashMap<String, String>,
    /// The filter of the Notes & artifacts header.
    filter: Option<Entity<FilterBox>>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            tab: Tab::Shared,
            code_tab: CodeTab::Changes,
            code: code_git::CodeState::default(),
            notes: Vec::new(),
            tasks: Vec::new(),
            artifacts: Vec::new(),
            worktrees: Vec::new(),
            removed_open: false,
            artifact_selected: None,
            artifact_body: None,
            selected: None,
            body: None,
            editor: None,
            history: None,
            diff_expanded: HashSet::new(),
            leave: None,
            pending: HashMap::new(),
            confirm: None,
            task_form: None,
            task_confirm: None,
            task_filter: OwnerFilter::All,
            dragging: None,
            task_error: None,
            artifact_confirm: None,
            artifact_error: None,
            trash: Vec::new(),
            show_trash: false,
            selected_notes: Vec::new(),
            selected_artifacts: Vec::new(),
            cleanup_busy: false,
            cleanup_mode: None,
            last_cleanup: None,
            cleanup_notice: None,
            note_delete_confirm: None,
            empty_trash_confirm: false,
            errors: HashMap::new(),
            filter: None,
        }
    }
}

/// A small pill that says where a note lives or what kind an artifact is.
fn small_tag(text: impl Into<SharedString>, kind: TagKind, cx: &App) -> Div {
    tag(text, kind, None, cx)
}

/// A 14 pt status glyph and the agent's name as a link that opens the agent in the run panel. A
/// name that is no agent of this run ("You", an agent of an earlier run) is plain text.
fn agent_chip(view: &AppView, id: impl Into<ElementId>, name: &str, agent_id: Option<&str>, cx: &mut Context<AppView>) -> Div {
    let t = tokens(cx);
    let status = view.agent_status(agent_id);
    let known = status.is_some();
    let target = agent_id.map(str::to_string);
    let label: AnyElement = if known {
        agent_link(id, name.to_string(), cx)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(id) = target.clone() {
                    this.show_agent(id, cx);
                }
            }))
            .into_any_element()
    } else {
        div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(t.tx2).whitespace_nowrap().child(name.to_string()).into_any_element()
    };
    div().flex().items_center().gap(px(5.)).when_some(status, |d, s| d.child(glyph(s, 14., cx))).child(label)
}

impl AppView {
    /// The status of the agent with this id, if the run has it.
    fn agent_status(&self, agent_id: Option<&str>) -> Option<Status> {
        let id = agent_id?;
        self.agents.iter().find(|a| a.id == id).map(|a| Status::from(a.status))
    }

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
        self.code_snapshot();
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

    /// The pending call for this request id, if the memory screen made it.
    /// The trash entries, for the Screenshots screen.
    pub(super) fn memory_trash(&self) -> &[proto::TrashItem] {
        &self.memory.trash
    }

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
                            history.counts = version_counts(&result.versions);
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
            Call::Git(call) => self.finish_git_call(call, response),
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
            call @ (Call::TrashPut | Call::TrashRestore | Call::TrashEmpty | Call::PinSet | Call::CleanupRun { .. } | Call::CleanupUndo) => self.finish_cleanup_call(call, response, error),
        }
    }

    // ---- what the shell asks of the areas -----------------------------------------
    /// The tab the area screens show, for the shell's routes.
    pub(super) fn memory_tab(&self) -> Tab {
        self.memory.tab
    }

    // ---- what the palette reads and does ---------------------------------------------

    pub(super) fn memory_tasks(&self) -> &[Task] {
        &self.memory.tasks
    }

    pub(super) fn memory_notes(&self) -> &[Note] {
        &self.memory.notes
    }

    pub(super) fn memory_artifacts(&self) -> &[Artifact] {
        &self.memory.artifacts
    }

    /// The Notes & artifacts filter box, once the area has been opened.
    pub(super) fn notes_filter_box(&self) -> Option<Entity<FilterBox>> {
        self.memory.filter.clone()
    }

    /// A task form is open and could be saved (⌘S).
    pub(super) fn task_form_savable(&self, cx: &App) -> bool {
        self.memory.task_form.as_ref().is_some_and(|f| !f.saving && tasks::task_form_ready(f.title.read(cx).value().as_ref()))
    }

    /// ⌘E would edit the note on show.
    pub(super) fn note_editable(&self) -> bool {
        self.memory.editor.is_none() && self.memory.tab.scope().is_some()
    }

    /// The tasks on the board, for the "Task" row of an agent.
    pub(super) fn board_tasks(&self) -> &[Task] {
        &self.memory.tasks
    }

    /// The branches the Code area last heard of; empty before the first answer.
    pub(super) fn code_branches_list(&self) -> &[proto::GitBranch] {
        self.memory.code.branches.as_ref().map(|b| b.branches.as_slice()).unwrap_or(&[])
    }

    /// The branch "Open pull request" would be about: the one the history shows, when it has commits
    /// that its base does not.
    pub(super) fn code_pr_branch(&self) -> Option<String> {
        let name = self.history_ref_now()?;
        let branch = self.code_branches_list().iter().find(|b| b.name == name)?;
        (branch.ahead_of_base.unwrap_or(0) > 0).then_some(name)
    }

    /// Commit staged changes: with the message in the commit box; an empty box gets the cursor.
    pub(super) fn commit_or_ask_for_message(&mut self, cx: &mut Context<Self>) {
        let empty = self.memory.code.inputs.as_ref().is_none_or(|i| i.message.read(cx).value().trim().is_empty());
        if empty {
            self.memory.code.focus = Some(code_git::InputId::Message);
            cx.notify();
        } else {
            self.commit(cx);
        }
    }

    /// Opens a note by what the palette knows of it: its tab, then the note.
    pub(super) fn open_note(&mut self, scope: NoteScope, role: Option<String>, path: String, cx: &mut Context<Self>) {
        let tab = if scope == NoteScope::Role { Tab::Role } else { Tab::Shared };
        if !self.open_screen(Route::Notes, cx) {
            return;
        }
        self.memory_goto(tab, cx);
        self.select_note(notes::NoteKey::of(scope, role, path), cx);
    }

    /// Opens an artifact by name.
    pub(super) fn open_artifact(&mut self, name: String, cx: &mut Context<Self>) {
        if !self.open_screen(Route::Notes, cx) {
            return;
        }
        self.memory_goto(Tab::Artifacts, cx);
        self.select_artifact(name, cx);
    }

    /// Asks to show `tab`; the editor's own guard may ask the user first. The filter box is made
    /// here, so it exists before the header first asks for it.
    pub(super) fn memory_goto(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.memory.filter.is_none() {
            let filter = cx.new(|_| FilterBox::new());
            cx.observe(&filter, |_, _, cx| cx.notify()).detach();
            self.memory.filter = Some(filter);
        }
        self.request_leave(Leave::Tab(tab), cx);
    }

    /// How many tasks are not done, for the sidebar.
    pub(super) fn open_task_count(&self) -> usize {
        self.memory.tasks.iter().filter(|t| t.status != proto::TaskStatus::Done).count()
    }

    /// How many worktrees hold work not yet merged (uncommitted changes or commits ahead), for the sidebar.
    pub(super) fn worktrees_with_work(&self) -> usize {
        self.memory.worktrees.iter().filter(|w| w.state != WorktreeState::Removed && (w.dirty || w.ahead > 0)).count()
    }

    /// The numbers on the area headers: notes of the shared scope, of roles, tasks, artifacts, worktrees.
    pub(super) fn memory_counts(&self) -> [usize; 5] {
        tab_counts(&self.memory.notes, &self.memory.tasks, &self.memory.artifacts, &self.memory.worktrees)
    }

    /// "Add task" (⌘N on the Tasks screen).
    pub(super) fn new_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_task_form(None, window, cx);
    }

    /// "Save" (⌘S) on the Tasks screen while the task form is open.
    pub(super) fn save_task_command(&mut self, cx: &mut Context<Self>) {
        self.save_task_form(cx);
    }

    /// "Edit note" (⌘E).
    pub(super) fn edit_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.memory.editor.is_none() && self.memory.tab.scope().is_some() {
            self.start_edit(window, cx);
        }
    }

    /// "Save" (⌘S) while a note is being edited.
    pub(super) fn save_note(&mut self, cx: &mut Context<Self>) {
        if self.editor_unsaved(cx) {
            self.save_edit(cx);
        }
    }

    /// The body of the Tasks, Notes & artifacts and Code screens. `window_width` is the width of the
    /// centre column plus [`SIDE_PANES`]; whether the narrow layouts apply is read from the real window.
    pub(super) fn render_memory(&self, window_width: f32, window_height: f32, cx: &mut Context<Self>) -> AnyElement {
        let narrow = is_narrow(self.shell.window_width);
        let centre = (window_width - SIDE_PANES).max(320.);
        let body = match self.memory.tab {
            Tab::Shared | Tab::Role => self.render_notes(window_height, cx),
            Tab::Artifacts => self.render_artifacts(cx),
            Tab::Tasks => self.render_tasks(narrow, centre, cx),
            Tab::Worktrees => self.render_code(narrow, cx),
        };
        div().relative().flex().flex_col().flex_1().min_w_0().h_full().child(body).into_any_element()
    }
}

/// Fixtures of the unit tests of the four files.
#[cfg(test)]
pub(super) mod fixtures {
    use crate::resume_time::parse_iso;
    use metal_protocol::{Access, Artifact, ArtifactKind, Note, NoteScope, NoteVersion, Task, TaskStatus, Worktree, WorktreeState};

    /// 2026-12-07T15:00:00+01:00
    pub fn now() -> i64 {
        parse_iso("2026-12-07T15:00:00.000+01:00").unwrap().epoch
    }

    pub fn access(name: &str, time: &str) -> Access {
        Access { agent_id: None, name: name.into(), time: time.into() }
    }

    pub fn note(scope: NoteScope, role: Option<&str>, path: &str, updated: &str) -> Note {
        Note {
            scope,
            role: role.map(str::to_string),
            path: path.into(),
            title: String::new(),
            size: 0,
            updated_at: updated.into(),
            writers: vec![],
            readers: vec![],
            pinned: false,
            stale: false,
        }
    }

    pub fn task(id: u64, status: TaskStatus, updated: &str) -> Task {
        Task {
            design: Default::default(),
            needs_design: false,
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
            needs: vec![],
            files: vec![],
            tier: None,
        }
    }

    pub fn worktree(state: WorktreeState, ahead: u32, dirty: bool) -> Worktree {
        Worktree {
            branch: "metal/run-2/developer-1".into(),
            path: "/p".into(),
            base: "main".into(),
            agent_id: None,
            agent: "Developer #1".into(),
            state,
            ahead,
            dirty,
            files: 0,
            added: 0,
            removed: 0,
            unmerged_commits: vec![],
            fork_sha: None,
            stale: false,
            size_bytes: None,
            removed_at: None,
            head_sha: None,
            parent: None,
            kind: Default::default(),
            integrated: None,
        }
    }

    pub fn artifact(name: &str, kind: ArtifactKind, updated: &str) -> Artifact {
        Artifact { name: name.into(), kind, size: 100, created_at: updated.into(), updated_at: updated.into(), writers: vec![], readers: vec![], pinned: false }
    }

    pub fn version(time: &str, name: &str, size: u64, body: &str) -> NoteVersion {
        NoteVersion { time: time.into(), agent_id: None, name: name.into(), size, body: body.into() }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::fixtures::{access, now, note, task, worktree};
    use super::{Tab, artifact_size, clock_seconds, matches_filter, newest_access, tab_counts, time_label};
    use core::prelude::v1::test;
    use metal_protocol::{NoteScope, TaskStatus, WorktreeState};

    #[test]
    fn times_follow_the_one_format_of_the_app() {
        assert_eq!(time_label("2026-12-07T14:11:00.000+01:00", now()), "14:11");
        assert_eq!(time_label("2026-12-02T09:30:00.000+01:00", now()), "2 Dec 09:30");
        assert_eq!(time_label("2025-11-28T09:30:00.000+01:00", now()), "28 Nov 2025");
        // Read in its own offset: 23:30 on the 6th in UTC-5 is already the 7th in UTC, but not for the writer.
        assert_eq!(time_label("2026-12-06T23:30:00.000-05:00", now()), "6 Dec 23:30");
        assert_eq!(time_label("not a time", now()), "");
        assert_eq!(clock_seconds("2026-12-07T22:07:14.000+01:00"), "22:07:14");
    }

    #[test]
    fn tabs_count_their_own_items_and_the_notes_area_has_three() {
        let notes = vec![
            note(NoteScope::Shared, None, "a.md", ""),
            note(NoteScope::Shared, None, "b.md", ""),
            note(NoteScope::Role, Some("developer"), "r.md", ""),
        ];
        let tasks = vec![task(1, TaskStatus::Todo, ""), task(2, TaskStatus::Done, "")];
        assert_eq!(tab_counts(&notes, &tasks, &[], &[worktree(WorktreeState::Dirty, 0, true)]), [2, 1, 2, 0, 1]);
        // A removed worktree is not on disk: it is not counted.
        assert_eq!(tab_counts(&notes, &tasks, &[], &[worktree(WorktreeState::Dirty, 0, true), worktree(WorktreeState::Removed, 3, false)])[4], 1);
        let labels: Vec<&str> = Tab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(labels, ["Shared notes", "Role notes", "Tasks", "Artifacts", "Worktrees"]);
        let area: Vec<Tab> = Tab::ALL.into_iter().filter(|t| t.is_notes_area()).collect();
        assert_eq!(area, [Tab::Shared, Tab::Role, Tab::Artifacts]);
    }

    #[test]
    fn a_filter_needs_every_word_somewhere_in_the_fields() {
        let fields = ["notes/limits-decisions.md", "Leader #1"];
        assert!(matches_filter(&fields, ""));
        assert!(matches_filter(&fields, "  "));
        assert!(matches_filter(&fields, "LIMITS"));
        assert!(matches_filter(&fields, "leader limits"));
        assert!(!matches_filter(&fields, "leader redis"));
    }

    #[test]
    fn the_newest_access_wins() {
        let list = vec![access("Developer #1", "2026-12-07T14:12:00.000+01:00"), access("Leader #1", "2026-12-02T09:30:00.000+01:00")];
        assert_eq!(newest_access(&list).map(|a| a.name.as_str()), Some("Developer #1"));
    }

    #[test]
    fn sizes_read_in_bytes_kilobytes_and_megabytes() {
        assert_eq!(artifact_size(0), "0 B");
        assert_eq!(artifact_size(812), "812 B");
        assert_eq!(artifact_size(1024), "1.0 KB");
        assert_eq!(artifact_size(5325), "5.2 KB");
        assert_eq!(artifact_size(1024 * 1024), "1.0 MB");
        assert_eq!(artifact_size(1024 * 1024 - 1), "1.0 MB");
    }
}
