//! The Tasks screen (screens.md 3.11, 3.12): four columns, cards that move between them by drag and
//! drop (the card's menu keeps the keyboard path), and an aside to add or edit one task.

use super::*;
use crate::ui::components::{IconBtn, TagKind, tag};
use crate::ui::forms::IconMenu;

/// Most cards the Done column lists; the rest is counted.
pub(super) const MAX_DONE: usize = 20;

/// What the sidecar calls the user in `created_by`.
const YOU: &str = "You";

/// Width of a card that is being dragged.
const DRAG_WIDTH: f32 = 250.;
/// Width of a column when the board scrolls sideways (narrow window).
const NARROW_COLUMN: f32 = 236.;
/// Width of the aside that adds or edits a task.
const ASIDE_WIDTH: f32 = 360.;

// ---- pure logic ---------------------------------------------------------------

/// Whose tasks the board shows (the segmented control of the header).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum OwnerFilter {
    #[default]
    All,
    /// The tasks you put on the board. Tasks have agents as owners, so "yours" are the ones you made.
    Mine,
    Unassigned,
}

impl OwnerFilter {
    pub const ALL: [OwnerFilter; 3] = [OwnerFilter::All, OwnerFilter::Mine, OwnerFilter::Unassigned];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All owners",
            Self::Mine => "Mine",
            Self::Unassigned => "Unassigned",
        }
    }

    pub fn keeps(self, task: &Task) -> bool {
        match self {
            Self::All => true,
            Self::Mine => task.created_by == YOU,
            Self::Unassigned => task.owner.is_none() && task.owner_id.is_none(),
        }
    }
}

/// One column of the task board.
#[derive(Debug)]
pub struct BoardColumn<'a> {
    pub status: TaskStatus,
    pub title: &'static str,
    /// Every task of the status that the filter keeps, also those not shown.
    pub total: usize,
    /// The cards shown, the most recently updated first.
    pub cards: Vec<&'a Task>,
    /// Cards left out of the Done column.
    pub older: usize,
}

pub fn board_columns(tasks: &[Task], filter: OwnerFilter) -> [BoardColumn<'_>; 4] {
    [(TaskStatus::Todo, "To do"), (TaskStatus::Doing, "Doing"), (TaskStatus::Blocked, "Blocked"), (TaskStatus::Done, "Done")].map(
        |(status, title)| {
            let mut cards: Vec<&Task> = tasks.iter().filter(|t| t.status == status && filter.keeps(t)).collect();
            cards.sort_by_key(|t| std::cmp::Reverse((epoch(&t.updated_at), t.id)));
            let total = cards.len();
            let older = if status == TaskStatus::Done { total.saturating_sub(MAX_DONE) } else { 0 };
            cards.truncate(total - older);
            BoardColumn { status, title, total, cards, older }
        },
    )
}

/// How many tasks are done, whatever the filter says: "Clear" removes them all.
pub fn done_count(tasks: &[Task]) -> usize {
    tasks.iter().filter(|t| t.status == TaskStatus::Done).count()
}

pub fn owner_line(task: &Task) -> String {
    task.owner.clone().unwrap_or_else(|| "Unassigned".into())
}

/// "waits for #3, #5": the open tasks a to-do task needs; a need that no longer exists is ignored.
pub fn waits_line(task: &Task, all: &[Task]) -> Option<String> {
    if task.status != TaskStatus::Todo {
        return None;
    }
    let open: Vec<String> = task
        .needs
        .iter()
        .filter(|n| all.iter().any(|t| t.id == **n && t.status != TaskStatus::Done))
        .map(|n| format!("#{n}"))
        .collect();
    if open.is_empty() { None } else { Some(format!("waits for {}", open.join(", "))) }
}

/// The first two files, then " +N" for the rest.
pub fn files_line(task: &Task) -> Option<String> {
    if task.files.is_empty() {
        return None;
    }
    let mut line = task.files.iter().take(2).cloned().collect::<Vec<_>>().join(", ");
    if task.files.len() > 2 {
        line.push_str(&format!(" +{}", task.files.len() - 2));
    }
    Some(line)
}

pub fn tier_label(task: &Task) -> Option<&'static str> {
    match task.tier {
        Some(metal_protocol::Tier::Mechanical) => Some("mechanical"),
        Some(metal_protocol::Tier::Hard) => Some("hard"),
        _ => None,
    }
}

/// A blocked task whose note says it conflicts with another task.
pub fn is_conflict(task: &Task) -> bool {
    task.status == TaskStatus::Blocked && task.note.as_deref().is_some_and(|n| n.starts_with("conflict with "))
}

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

/// The column the form moves the task to: the one picked, when it is not where the task is.
pub fn task_edit_status(task: &Task, picked: Option<TaskStatus>) -> Option<TaskStatus> {
    picked.filter(|s| *s != task.status)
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

/// What the empty column says: what puts a card there.
pub fn empty_column_text(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Todo => "Nothing waiting. Master and Leader put tasks here as they plan; you can add your own.",
        TaskStatus::Doing => "Nothing in progress. An agent moves its task here when it starts.",
        TaskStatus::Blocked => "Nothing blocked. An agent moves its task here when it can't continue, with a note saying why.",
        TaskStatus::Done => "Nothing done yet. Finished tasks collect here.",
    }
}

/// The words of the drop hint on a column: "Drop in Doing".
pub fn drop_hint(status: TaskStatus) -> String {
    format!("Drop in {}", status_label(status))
}

pub fn remove_task_title() -> &'static str {
    "Remove this task?"
}

/// What removing a task loses, in the words of the design's clear-done dialog.
pub fn remove_task_body(title: &str) -> String {
    format!("\u{201c}{title}\u{201d} is removed from the board for everyone, agents included. Its note and owner go with it; nothing in git changes.")
}

pub fn clear_done_title(n: usize) -> String {
    format!("Clear {n} done {}?", if n == 1 { "task" } else { "tasks" })
}

pub fn clear_done_body() -> &'static str {
    "They are removed from the board for everyone, agents included. The tasks\u{2019} notes and owners go with them; nothing in git changes."
}

pub fn clear_done_confirm(n: usize) -> String {
    format!("Clear {n} {}", if n == 1 { "task" } else { "tasks" })
}

/// What the user was about to do when the form asked about unsaved text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TaskNext {
    /// Close the form.
    Close,
    /// Add a new task.
    New,
    /// Edit another task.
    Edit(u64),
}

/// A question on the task board that waits for a yes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TaskConfirm {
    Remove(u64),
    ClearDone,
    /// "Discard your changes?" before `TaskNext` happens.
    Discard(TaskNext),
}

/// What a card carries while it is dragged.
#[derive(Clone)]
pub struct DraggedTask {
    id: u64,
    from: TaskStatus,
    title: String,
    detail: Option<String>,
    owner: String,
    owner_status: Option<Status>,
    time: String,
}

/// The card that follows the pointer.
struct TaskPreview {
    task: DraggedTask,
    /// When the card was picked up (ms on the motion clock): the shadow grows over 120 ms.
    picked_ms: f64,
}

impl Render for TaskPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let task = &self.task;
        // The lift: the card gets its large shadow over 120 ms (no tilt: elements cannot be rotated here).
        let spec = crate::ui::motion::spec::DRAG_LIFT;
        let lift = if crate::ui::motion::reduced(cx) { 1. } else { spec.curve.sample(((crate::ui::motion::now_ms(cx) - self.picked_ms) / f64::from(spec.ms)).clamp(0., 1.) as f32) };
        crate::ui::motion::Frames::while_moving(lift < 1., window);
        let shadow = BoxShadow {
            color: hsla(0., 0., 0., (if cx.theme().is_dark() { 0.55 } else { 0.25 }) * lift),
            offset: point(px(0.), px(14. * lift)),
            blur_radius: px(36. * lift),
            spread_radius: px(0.),
            inset: false,
        };
        div()
            .w(px(DRAG_WIDTH))
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(10.))
            .py(px(9.))
            .rounded(px(10.))
            .border_1()
            .border_color(t.ac)
            .bg(t.s1)
            .shadow(vec![shadow])
            .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(task.title.clone()))
            .when_some(task.detail.clone().filter(|d| !d.trim().is_empty()), |d, detail| {
                d.child(div().text_size(px(11.5)).text_color(t.tx2).max_h(px(34.)).overflow_hidden().child(detail))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(11.5))
                    .text_color(t.mu)
                    .when_some(task.owner_status, |d, s| d.child(glyph(s, 14., cx)))
                    .child(task.owner.clone())
                    .child(div().flex_1())
                    .child(div().text_size(px(10.5)).text_color(t.fa).child(task.time.clone())),
            )
    }
}

// ---- state changes --------------------------------------------------------------

impl AppView {
    pub(in crate::view) fn upsert_task(&mut self, task: Task) {
        match self.memory.tasks.iter_mut().find(|t| t.id == task.id) {
            Some(existing) => *existing = task,
            None => self.memory.tasks.push(task),
        }
    }

    /// `tasks.removed`: the tasks are gone; a form or a question about one of them closes.
    pub(in crate::view) fn remove_tasks(&mut self, ids: &[u64]) {
        self.memory.tasks.retain(|t| !ids.contains(&t.id));
        if self.memory.task_form.as_ref().and_then(|f| f.editing).is_some_and(|id| ids.contains(&id)) {
            self.memory.task_form = None;
        }
        if matches!(self.memory.task_confirm, Some(TaskConfirm::Remove(id)) if ids.contains(&id)) {
            self.memory.task_confirm = None;
        }
    }

    /// The first thing every action on the board does.
    pub(in crate::view) fn begin_task_action(&mut self) {
        self.memory.task_error = None;
    }

    pub(in crate::view) fn task_call(&mut self, command: Command, call: Call) -> bool {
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

    /// Whether the form holds something the task does not have yet: a new title or details (an
    /// added task), or any change of title, details or column (an edit).
    pub(in crate::view) fn task_form_dirty(&self, cx: &App) -> bool {
        let Some(form) = self.memory.task_form.as_ref() else { return false };
        let (title, detail) = (form.title.read(cx).value().to_string(), form.detail.read(cx).value().to_string());
        match form.editing.and_then(|id| self.memory.tasks.iter().find(|t| t.id == id)) {
            Some(task) => {
                let (t, d) = task_edit_fields(task, &title, &detail);
                t.is_some() || d.is_some() || task_edit_status(task, form.status).is_some()
            }
            None => !title.trim().is_empty() || !detail.trim().is_empty(),
        }
    }

    /// Opens, switches or closes the form; asks first when it holds text that would be lost.
    pub(in crate::view) fn request_task_form(&mut self, next: TaskNext, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(next, TaskNext::Edit(id) if self.memory.task_form.as_ref().is_some_and(|f| f.editing == Some(id))) {
            return;
        }
        if self.task_form_dirty(cx) {
            self.memory.task_confirm = Some(TaskConfirm::Discard(next));
            cx.notify();
            return;
        }
        self.perform_task_next(next, window, cx);
    }

    pub(in crate::view) fn perform_task_next(&mut self, next: TaskNext, window: &mut Window, cx: &mut Context<Self>) {
        match next {
            TaskNext::Close => self.close_task_form(cx),
            TaskNext::New => self.open_task_form(None, window, cx),
            TaskNext::Edit(id) => self.open_task_form(Some(id), window, cx),
        }
    }

    pub(in crate::view) fn open_task_form(&mut self, editing: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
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
        let subs = vec![roles::text_input_sub(&title, cx), roles::textarea_sub(&detail, cx)];
        self.memory.task_form = Some(TaskForm { editing, title, detail, status: None, saving: false, _subs: subs });
        cx.notify();
    }

    pub(in crate::view) fn close_task_form(&mut self, cx: &mut Context<Self>) {
        self.begin_task_action();
        self.memory.task_form = None;
        cx.notify();
    }

    /// "Keep editing" in the discard question.
    pub(in crate::view) fn keep_task_form(&mut self, cx: &mut Context<Self>) {
        self.memory.task_confirm = None;
        cx.notify();
    }

    /// "Discard changes": carries out what was asked.
    pub(in crate::view) fn discard_task_form(&mut self, next: TaskNext, window: &mut Window, cx: &mut Context<Self>) {
        self.memory.task_confirm = None;
        self.perform_task_next(next, window, cx);
    }

    /// The column picked in the form.
    pub(in crate::view) fn pick_form_status(&mut self, status: TaskStatus, cx: &mut Context<Self>) {
        if let Some(form) = self.memory.task_form.as_mut() {
            form.status = Some(status);
            cx.notify();
        }
    }

    /// Add or Save: sends the form. An edit that changed nothing just closes.
    pub(in crate::view) fn save_task_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.memory.task_form.as_ref().filter(|f| !f.saving) else { return };
        let (title, detail) = (form.title.read(cx).value().to_string(), form.detail.read(cx).value().to_string());
        if !task_form_ready(&title) {
            return;
        }
        let (editing, picked) = (form.editing, form.status);
        self.begin_task_action();
        let (command, call) = match editing {
            None => (Command::TaskCreate { title: title.trim().to_string(), detail: detail.trim().to_string(), needs: None, files: None, tier: None }, Call::TaskCreate),
            Some(id) => {
                let Some(task) = self.memory.tasks.iter().find(|t| t.id == id) else { return };
                let (title, detail) = task_edit_fields(task, &title, &detail);
                let status = task_edit_status(task, picked);
                if title.is_none() && detail.is_none() && status.is_none() {
                    self.memory.task_form = None;
                    cx.notify();
                    return;
                }
                (Command::TaskUpdate { id, title, detail, status, note: None, needs: None, files: None, tier: None }, Call::TaskUpdate { id, form: true })
            }
        };
        if self.task_call(command, call) {
            if let Some(form) = self.memory.task_form.as_mut() {
                form.saving = true;
            }
        }
        cx.notify();
    }

    pub(in crate::view) fn set_task_status(&mut self, id: u64, status: TaskStatus, cx: &mut Context<Self>) {
        self.begin_task_action();
        let command = Command::TaskUpdate { id, title: None, detail: None, status: Some(status), note: None, needs: None, files: None, tier: None };
        self.task_call(command, Call::TaskUpdate { id, form: false });
        cx.notify();
    }

    /// Esc while a card is dragged: it stays where it was.
    pub(in crate::view) fn cancel_task_drag(&mut self) {
        self.memory.dragging = None;
    }

    /// A card was dropped on a column: it moves there.
    pub(in crate::view) fn drop_task(&mut self, dragged: &DraggedTask, status: TaskStatus, cx: &mut Context<Self>) {
        self.memory.dragging = None;
        if dragged.from != status {
            self.set_task_status(dragged.id, status, cx);
        }
        cx.notify();
    }

    pub(in crate::view) fn ask_remove_task(&mut self, id: u64, cx: &mut Context<Self>) {
        self.begin_task_action();
        self.memory.task_confirm = Some(TaskConfirm::Remove(id));
        cx.notify();
    }

    pub(in crate::view) fn ask_clear_done(&mut self, cx: &mut Context<Self>) {
        self.begin_task_action();
        self.memory.task_confirm = Some(TaskConfirm::ClearDone);
        cx.notify();
    }

    pub(in crate::view) fn cancel_task_confirm(&mut self, cx: &mut Context<Self>) {
        self.begin_task_action();
        self.memory.task_confirm = None;
        cx.notify();
    }

    pub(in crate::view) fn confirm_task_question(&mut self, confirm: TaskConfirm, cx: &mut Context<Self>) {
        self.begin_task_action();
        self.memory.task_confirm = None;
        match confirm {
            TaskConfirm::Remove(id) => self.task_call(Command::TaskDelete { id }, Call::TaskDelete),
            TaskConfirm::ClearDone => self.task_call(Command::TasksClearDone {}, Call::TasksClearDone),
            TaskConfirm::Discard(_) => false,
        };
        cx.notify();
    }

    pub(in crate::view) fn set_owner_filter(&mut self, filter: OwnerFilter, cx: &mut Context<Self>) {
        self.memory.task_filter = filter;
        cx.notify();
    }
}

// ---- rendering --------------------------------------------------------------------

impl AppView {
    /// The header of the Tasks screen: the owner filter, and "Add task" (an icon when narrow).
    pub(in crate::view) fn declare_tasks_header(&self, narrow: bool, cx: &mut Context<Self>) {
        let view = cx.entity();
        let mut spec = HeaderSpec::new();
        if !narrow {
            for filter in OwnerFilter::ALL {
                let view = view.clone();
                spec = spec.tab(HeaderTab::new(("task-owner", filter as usize), filter.label(), self.memory.task_filter == filter).on_click(
                    move |_, _, cx| {
                        view.update(cx, |this, cx| this.set_owner_filter(filter, cx));
                    },
                ));
            }
        }
        let adding = self.memory.task_form.as_ref().is_some_and(|f| f.editing.is_none());
        let add = Btn::new("task-add", if narrow { "" } else { "Add task" })
            .kind(BtnKind::Primary)
            .icon("plus")
            .disabled(adding)
            .on_click(move |_, window, cx| {
                view.update(cx, |this, cx| this.request_task_form(TaskNext::New, window, cx));
            });
        spec = spec.action(if narrow { add } else { add.key("\u{2318}N") });
        declare_header(cx, spec);
    }

    pub(in crate::view) fn render_tasks(&self, narrow: bool, centre: f32, cx: &mut Context<Self>) -> AnyElement {
        let _ = centre;
        let t = tokens(cx);
        self.declare_tasks_header(narrow, cx);
        let now = resume_time::now_epoch();
        let view = cx.entity();
        let done_total = done_count(&self.memory.tasks);
        let dragging = self.memory.dragging.filter(|_| cx.has_active_drag());

        let columns: Vec<AnyElement> = board_columns(&self.memory.tasks, self.memory.task_filter)
            .into_iter()
            .enumerate()
            .map(|(ix, column)| self.render_board_column(ix, column, narrow, done_total, dragging, now, cx))
            .collect();

        let board: AnyElement = if self.memory.tasks.is_empty() {
            let add = Btn::new("task-empty-add", "Add task").kind(BtnKind::Primary).icon("plus").on_click({
                let view = view.clone();
                move |_, window, cx| {
                    view.update(cx, |this, cx| this.request_task_form(TaskNext::New, window, cx));
                }
            });
            div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .p(px(24.))
                .child(empty_state(
                    "square-kanban",
                    "No tasks yet",
                    "Master and Leader put tasks on this board as they plan the work, and agents move them between the columns as they go. You can add your own.",
                    Some(add.into_any_element()),
                    cx,
                ))
                .into_any_element()
        } else {
            let row = div().flex().h_full().gap(px(if self.memory.task_form.is_some() { 10. } else { 12. })).children(columns);
            if narrow {
                // Columns keep their width and the board scrolls sideways.
                div()
                    .id("task-board-scroll")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .track_scroll(&self.scrolls.handle("task-board-scroll"))
                    .pl(px(18.))
                    .pr(px(14.))
                    .py(px(16.))
                    .child(row.flex_none())
                    .into_any_element()
            } else {
                div().flex().flex_1().min_w_0().h_full().pl(px(18.)).pr(px(14.)).py(px(16.)).child(row.w_full()).into_any_element()
            }
        };

        let error = self.memory.task_error.clone().map(|text| {
            div()
                .px(px(18.))
                .pt(px(12.))
                .child(Notice::new("task-error", NoticeKind::Error, text).on_dismiss(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.memory.task_error = None;
                    cx.notify();
                })))
        });
        let centre_col = div().flex().flex_col().flex_1().min_w_0().h_full().children(error).child(board);

        let aside = self.memory.task_form.as_ref().map(|form| self.render_task_aside(form, cx));
        let dialog = self.render_task_dialog(cx);
        div()
            .id("tasks")
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .size_full()
            .bg(t.bg)
            .child(centre_col)
            .children(aside)
            .children(dialog)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::view) fn render_board_column(&self, ix: usize, column: BoardColumn<'_>, narrow: bool, done_total: usize, dragging: Option<u64>, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let status = column.status;
        let group: SharedString = format!("task-col-{ix}").into();
        let can_clear = status == TaskStatus::Done && done_total > 0;
        let (ac_tint, ac_line) = (t.ac_tint, t.ac_line);
        let cards: Vec<AnyElement> = column.cards.iter().map(|task| self.render_task_card(task, dragging, now, cx)).collect();
        let empty = column.total == 0 && column.older == 0;

        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h(px(24.))
            .child(div().text_size(px(12.5)).font_weight(FontWeight::BOLD).text_color(t.tx).child(column.title))
            .child(div().text_size(px(11.)).text_color(t.fa).child(column.total.to_string()))
            // Shows while a card is dragged over the column.
            .child(div().flex().flex_1().min_w_0().overflow_hidden().child(tag(drop_hint(status), TagKind::Info, Some("move"), cx).invisible().group_drag_over::<DraggedTask>(group.clone(), |s| s.visible())))
            .when(can_clear, |d| {
                let trigger = Btn::new("tasks-clear-done", "Clear\u{2026}").kind(BtnKind::Ghost).size(BtnSize::Small).icon("trash-2").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.ask_clear_done(cx)));
                d.child(PopoverConfirm::new("tasks-clear-pop", trigger, cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_task_confirm(cx))).dialog(self.task_popover_dialog(true, cx)))
            });

        let list = div()
            .id(("task-col-list", ix))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(8.))
            .overflow_y_scroll()
            .track_scroll(&self.scrolls.handle(format!("task-col-list:{ix}")))
            .children(cards)
            .when(empty, |d| {
                d.child(
                    div()
                        .px(px(12.))
                        .py(px(14.))
                        .rounded(px(10.))
                        .border_1()
                        .border_dashed()
                        .border_color(t.line2)
                        .text_size(px(11.5))
                        .line_height(relative(1.5))
                        .text_color(t.mu)
                        .child(empty_column_text(status)),
                )
            })
            .when(column.older > 0, |d| {
                d.child(div().px(px(4.)).py(px(2.)).text_size(px(11.5)).text_color(t.ac).child(format!("{} more \u{b7} newest {MAX_DONE} kept", column.older)))
            })
            // The mark that shows where a dropped card lands: after the last card.
            .child(
                div()
                    .flex_none()
                    .h(px(6.))
                    .rounded(px(3.))
                    .bg(t.ac)
                    .invisible()
                    .group_drag_over::<DraggedTask>(group.clone(), |s| s.visible()),
            );

        div()
            .id(("task-col", ix))
            .group(group)
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(10.))
            .rounded(px(12.))
            .border_1()
            .border_color(t.line)
            .bg(t.side)
            .when(narrow, |d| d.w(px(NARROW_COLUMN)).flex_none())
            .when(!narrow, |d| d.flex_1().min_w_0())
            .drag_over::<DraggedTask>(move |s, _, _, _| s.bg(ac_tint).border_color(ac_line))
            .on_drop(cx.listener(move |this, dragged: &DraggedTask, _, cx| this.drop_task(dragged, status, cx)))
            .child(header)
            .child(list)
            .into_any_element()
    }

    pub(in crate::view) fn render_task_card(&self, task: &Task, dragging: Option<u64>, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let id = task.id;
        let ix = id as usize;
        // Where a card was picked up, a dashed placeholder keeps its place.
        if dragging == Some(id) {
            return div()
                .id(("task-card", ix))
                .flex_none()
                .h(px(92.))
                .rounded(px(10.))
                .border_2()
                .border_dashed()
                .border_color(t.ac_line)
                .bg(t.ac_tint)
                .opacity(0.5)
                .into_any_element();
        }
        let view = cx.entity();
        let selected = self.memory.task_form.as_ref().is_some_and(|f| f.editing == Some(id));
        let owner_status = self.agent_status(task.owner_id.as_deref());
        let time = time_label(&task.updated_at, now);
        let dragged = DraggedTask {
            id,
            from: task.status,
            title: task.title.clone(),
            detail: task.detail.clone(),
            owner: owner_line(task),
            owner_status,
            time: time.clone(),
        };
        let owner: AnyElement = match task.owner.as_deref() {
            Some(name) => agent_chip(self, ("task-owner-link", ix), name, task.owner_id.as_deref(), cx).into_any_element(),
            None => div().text_size(px(11.5)).text_color(t.fa).child("Unassigned").into_any_element(),
        };
        let detail = task.detail.clone().filter(|d| !d.trim().is_empty());
        let waits = waits_line(task, &self.memory.tasks);
        let files = files_line(task);
        let tier = tier_label(task);
        let conflict = is_conflict(task);
        let design_tag = crate::view::designs::design_tag(task.design);
        let status = task.status;
        let menu_view = view.clone();
        let menu = IconMenu::new(("task-menu", ix), "ellipsis", "Move or remove").menu(move || {
            let mut entries: Vec<MenuEntry> = other_statuses(status)
                .into_iter()
                .map(|to| {
                    let view = menu_view.clone();
                    MenuEntry::item(MenuOption::new(format!("Move to {}", status_label(to))).on_click(move |_, _, cx| {
                        view.update(cx, |this, cx| this.set_task_status(id, to, cx));
                    }))
                })
                .collect();
            let edit_view = menu_view.clone();
            let remove_view = menu_view.clone();
            entries.push(MenuEntry::Separator);
            entries.push(MenuEntry::item(MenuOption::new("Edit task").icon("square-pen").on_click(move |_, window, cx| {
                edit_view.update(cx, |this, cx| this.request_task_form(TaskNext::Edit(id), window, cx));
            })));
            entries.push(MenuEntry::item(MenuOption::new("Remove\u{2026}").icon("trash-2").destructive().on_click(move |_, window, cx| {
                remove_view.update(cx, |this, cx| {
                    // The confirmation hangs on the Remove button of the edit aside, so open the task there first.
                    this.request_task_form(TaskNext::Edit(id), window, cx);
                    if this.memory.task_form.as_ref().is_some_and(|f| f.editing == Some(id)) {
                        this.ask_remove_task(id, cx);
                    }
                });
            })));
            entries
        });
        let drag_view = view.clone();
        let body = div()
            .id(("task-card", ix))
            .flex()
            .flex_col()
            .gap(px(6.))
            .w_full()
            .min_w_0()
            .px(px(10.))
            .py(px(9.))
            .rounded(px(10.))
            .border_1()
            .border_color(if selected { t.ac } else { t.line })
            .bg(t.s1)
            .cursor_pointer()
            .hover(move |s| s.bg(t.s2))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.request_task_form(TaskNext::Edit(id), window, cx)))
            .on_drag(dragged, move |dragged, _, _, cx| {
                drag_view.update(cx, |this, cx| {
                    this.memory.dragging = Some(dragged.id);
                    cx.notify();
                });
                { let picked_ms = crate::ui::motion::now_ms(cx); cx.new(|_| TaskPreview { task: dragged.clone(), picked_ms }) }
            })
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    // The menu sits over the right end of this row.
                    .child(div().flex_1().min_w_0().pr(px(24.)).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(task.title.clone()))
                    .child(icon("grip-vertical", 14., t.fa)),
            )
            .when(tier.is_some() || conflict || design_tag.is_some(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .when(conflict, |r| r.child(tag("conflict", TagKind::Invalid, None, cx)))
                        .when_some(tier, |r, label| r.child(tag(label, TagKind::Neutral, None, cx)))
                        .when_some(design_tag, |r, (label, kind)| r.child(tag(label, kind, None, cx))),
                )
            })
            .when_some(detail, |d, detail| d.child(div().min_w_0().text_size(px(11.5)).line_height(relative(1.45)).text_color(t.tx2).max_h(px(34.)).overflow_hidden().child(detail)))
            .when_some(task.note.clone().filter(|n| !n.trim().is_empty()), |d, note| {
                d.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(5.))
                        .min_w_0()
                        .text_size(px(11.5))
                        .line_height(relative(1.45))
                        .text_color(t.tx2)
                        .child(div().flex_none().mt(px(2.)).child(icon("sticky-note", 12., t.mu)))
                        .child(div().flex_1().min_w_0().max_h(px(51.)).overflow_hidden().child(note)),
                )
            })
            .when_some(waits, |d, line| d.child(div().min_w_0().text_size(px(11.5)).text_color(t.fa).child(line)))
            .when_some(files, |d, line| d.child(div().min_w_0().overflow_hidden().text_size(px(11.5)).text_color(t.fa).child(line)))
            .child(div().flex().items_center().gap(px(6.)).child(div().flex_1().min_w_0().overflow_hidden().child(owner)).child(div().flex_none().text_size(px(10.5)).text_color(t.fa).child(time)));

        div()
            .relative()
            .flex_none()
            .w_full()
            .min_w_0()
            .child(body)
            .child(div().absolute().top(px(2.)).right(px(22.)).occlude().child(menu))
            .into_any_element()
    }

    /// The aside that adds a task or edits one (screens.md 3.12).
    fn render_task_aside(&self, form: &TaskForm, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let view = cx.entity();
        let task = form.editing.and_then(|id| self.memory.tasks.iter().find(|t| t.id == id));
        let editing = form.editing.is_some();
        let ready = task_form_ready(form.title.read(cx).value().as_ref());
        let dirty = self.task_form_dirty(cx);
        let shown_status = form.status.or(task.map(|t| t.status)).unwrap_or(TaskStatus::Todo);

        let heading = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().text_size(px(14.)).font_weight(FontWeight::BOLD).text_color(t.tx).child(if editing { "Edit task" } else { "New task" }))
            .when(dirty, |d| d.child(tag("Unsaved", TagKind::Amber, None, cx)))
            .child(div().flex_1())
            .child(IconBtn::new("task-form-close", "x", "Close").on_click({
                let view = view.clone();
                move |_, window, cx| {
                    view.update(cx, |this, cx| this.request_task_form(TaskNext::Close, window, cx));
                }
            }));

        let column_view = view.clone();
        let column = Select::new("task-form-column", status_label(shown_status)).label("Column").menu(move || {
            [TaskStatus::Todo, TaskStatus::Doing, TaskStatus::Blocked, TaskStatus::Done]
                .into_iter()
                .map(|s| {
                    let view = column_view.clone();
                    MenuEntry::item(MenuOption::new(status_label(s)).checked(s == shown_status).on_click(move |_, _, cx| {
                        view.update(cx, |this, cx| this.pick_form_status(s, cx));
                    }))
                })
                .collect()
        });
        // The owner is set by the agent that takes the task; the sidecar has no command to change it.
        let owner = Select::new("task-form-owner", task.map(owner_line).unwrap_or_else(|| "Unassigned".into())).label("Owner").disabled(true);

        let note = task.and_then(|t| t.note.clone()).filter(|n| !n.trim().is_empty());
        let note_block = editing.then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(t.mu).child("Note from the agent"))
                .child(match note {
                    Some(text) => div().text_size(px(12.)).line_height(relative(1.5)).text_color(t.tx2).child(text),
                    None => div().text_size(px(12.)).text_color(t.fa).child("No note yet. The owner writes one as it works."),
                })
        });

        let save_label = if editing { "Save" } else { "Add task" };
        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .when_some(form.editing, |d, id| {
                let trigger = Btn::new("task-form-remove", "Remove\u{2026}").kind(BtnKind::Destructive).icon("trash-2").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_remove_task(id, cx)));
                d.child(PopoverConfirm::new("task-remove-pop", trigger, cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_task_confirm(cx))).dialog(self.task_popover_dialog(false, cx)))
            })
            .child(div().flex_1())
            .child(Btn::new("task-form-cancel", "Cancel").disabled(form.saving).on_click({
                let view = view.clone();
                move |_, window, cx| {
                    view.update(cx, |this, cx| this.request_task_form(TaskNext::Close, window, cx));
                }
            }))
            .child(Btn::new("task-form-save", save_label).kind(BtnKind::Primary).key("\u{2318}S").disabled(!ready || form.saving).on_click(cx.listener(
                |this, _: &ClickEvent, _, cx| this.save_task_form(cx),
            )));

        div()
            .id("task-aside")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(ASIDE_WIDTH))
            .h_full()
            .gap(px(12.))
            .px(px(16.))
            .py(px(14.))
            .bg(t.side)
            .border_l_1()
            .border_color(t.line)
            .child(heading)
            .child(TextField::new(&form.title).label("Title"))
            .child(TextArea::new(&form.detail).label("Details (markdown)").rows(8))
            .when(editing, |d| d.child(div().grid().grid_cols(2).gap(px(10.)).child(owner).child(column)))
            .children(note_block)
            .child(div().flex_1())
            .child(footer)
            .into_any_element()
    }

    /// The popover of "Remove task" (under its button) or "Clear done" (under "Clear\u{2026}"), while it is asked.
    /// `clear` picks which of the two the caller hangs it on.
    fn task_popover_dialog(&self, clear: bool, cx: &mut Context<Self>) -> Option<Div> {
        let confirm = self.memory.task_confirm?;
        let cancel = Btn::new("task-confirm-cancel", "Cancel").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_task_confirm(cx)));
        match confirm {
            TaskConfirm::Remove(id) if !clear => {
                let title = self.memory.tasks.iter().find(|t| t.id == id).map(|t| t.title.clone()).unwrap_or_default();
                Some(confirmation(
                    ConfirmTone::Destructive,
                    remove_task_title(),
                    remove_task_body(&title),
                    vec![
                        cancel.into_any_element(),
                        Btn::new("task-confirm-yes", "Remove task")
                            .kind(BtnKind::ConfirmDestructive)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.confirm_task_question(confirm, cx)))
                            .into_any_element(),
                    ],
                    cx,
                ))
            }
            TaskConfirm::ClearDone if clear => {
                let n = done_count(&self.memory.tasks);
                Some(confirmation(
                    ConfirmTone::Destructive,
                    clear_done_title(n),
                    clear_done_body(),
                    vec![
                        cancel.into_any_element(),
                        Btn::new("task-confirm-yes", clear_done_confirm(n))
                            .kind(BtnKind::ConfirmDestructive)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.confirm_task_question(confirm, cx)))
                            .into_any_element(),
                    ],
                    cx,
                ))
            }
            _ => None,
        }
    }

    /// The dialog over the board: discard the form. (Remove and Clear done are popovers on their buttons.)
    pub(in crate::view) fn render_task_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let TaskConfirm::Discard(next) = self.memory.task_confirm? else { return None };
        let dialog = confirmation(
            ConfirmTone::Unsaved,
            "Discard your changes to this task?",
            "What you typed is not saved. Discarding drops it and keeps the task as it is on the board.",
            vec![
                Btn::new("task-discard-keep", "Keep editing").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.keep_task_form(cx))).into_any_element(),
                Btn::new("task-discard-yes", "Discard changes")
                    .kind(BtnKind::ConfirmDestructive)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.discard_task_form(next, window, cx)))
                    .into_any_element(),
            ],
            cx,
        );
        Some(modal("task-dialog", dialog, cx.listener(|this, _: &ClickEvent, _, cx| this.keep_task_form(cx)), cx).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::task;
    use super::{
        OwnerFilter, TaskNext, board_columns, clear_done_confirm, clear_done_title, done_count, drop_hint, empty_column_text, other_statuses, owner_line,
        remove_task_body, status_label, waits_line, files_line, tier_label, is_conflict, task_edit_fields, task_edit_status, task_form_ready,
    };
    use core::prelude::v1::test;
    use metal_protocol::TaskStatus;

    #[test]
    fn tasks_group_by_status_newest_update_first() {
        let tasks = vec![
            task(1, TaskStatus::Todo, "2026-12-07T10:00:00.000+01:00"),
            task(2, TaskStatus::Doing, "2026-12-07T10:05:00.000+01:00"),
            task(3, TaskStatus::Todo, "2026-12-07T11:00:00.000+01:00"),
            task(4, TaskStatus::Blocked, "2026-12-07T09:00:00.000+01:00"),
            task(5, TaskStatus::Todo, "2026-12-07T11:00:00.000+01:00"),
        ];
        let columns = board_columns(&tasks, OwnerFilter::All);
        assert_eq!(columns.each_ref().map(|c| c.title), ["To do", "Doing", "Blocked", "Done"]);
        assert_eq!(columns.each_ref().map(|c| c.total), [3, 1, 1, 0]);
        // Equal times: the higher id first.
        assert_eq!(columns[0].cards.iter().map(|t| t.id).collect::<Vec<_>>(), [5, 3, 1]);
    }

    #[test]
    fn the_done_column_shows_twenty_and_counts_the_rest() {
        let tasks: Vec<_> = (1..=25).map(|i| task(i, TaskStatus::Done, &format!("2026-12-07T10:{:02}:00.000+01:00", i))).collect();
        let columns = board_columns(&tasks, OwnerFilter::All);
        assert_eq!((columns[3].total, columns[3].cards.len(), columns[3].older), (25, 20, 5));
        assert_eq!(columns[3].cards[0].id, 25);
        assert_eq!(done_count(&tasks), 25);
        // Other columns are never cut.
        let todo: Vec<_> = (1..=25).map(|i| task(i, TaskStatus::Todo, "")).collect();
        let columns = board_columns(&todo, OwnerFilter::All);
        assert_eq!((columns[0].cards.len(), columns[0].older), (25, 0));
    }

    #[test]
    fn the_owner_filter_keeps_your_tasks_or_the_ones_nobody_owns() {
        let mut mine = task(1, TaskStatus::Todo, "");
        mine.created_by = "You".into();
        let mut owned = task(2, TaskStatus::Todo, "");
        owned.owner = Some("Developer #1".into());
        owned.owner_id = Some("a1".into());
        let free = task(3, TaskStatus::Todo, "");
        let tasks = [mine, owned, free];
        let ids = |f| board_columns(&tasks, f)[0].cards.iter().map(|t| t.id).collect::<Vec<_>>();
        assert_eq!(ids(OwnerFilter::All), [3, 2, 1]);
        assert_eq!(ids(OwnerFilter::Mine), [1]);
        assert_eq!(ids(OwnerFilter::Unassigned), [3, 1]);
        // Counts follow the filter; the "Clear" count does not.
        assert_eq!(board_columns(&tasks, OwnerFilter::Mine)[0].total, 1);
        assert_eq!(OwnerFilter::ALL.map(|f| f.label()), ["All owners", "Mine", "Unassigned"]);
    }

    #[test]
    fn the_card_helpers_describe_needs_files_tier_and_conflict() {
        use metal_protocol::Tier;
        let mut a = task(1, TaskStatus::Todo, "");
        let b = task(2, TaskStatus::Done, "");
        let c = task(3, TaskStatus::Doing, "");
        a.needs = vec![2, 3, 9];
        let all = vec![a.clone(), b, c];
        assert_eq!(waits_line(&a, &all).as_deref(), Some("waits for #3"));
        a.status = TaskStatus::Doing;
        assert_eq!(waits_line(&a, &all), None);
        assert_eq!(files_line(&a), None);
        a.files = vec!["a.rs".into(), "b.rs".into()];
        assert_eq!(files_line(&a).as_deref(), Some("a.rs, b.rs"));
        a.files.push("c.rs".into());
        a.files.push("d.rs".into());
        assert_eq!(files_line(&a).as_deref(), Some("a.rs, b.rs +2"));
        assert_eq!(tier_label(&a), None);
        a.tier = Some(Tier::Normal);
        assert_eq!(tier_label(&a), None);
        a.tier = Some(Tier::Hard);
        assert_eq!(tier_label(&a), Some("hard"));
        a.tier = Some(Tier::Mechanical);
        assert_eq!(tier_label(&a), Some("mechanical"));
        a.note = Some("conflict with #4".into());
        assert!(!is_conflict(&a));
        a.status = TaskStatus::Blocked;
        assert!(is_conflict(&a));
        a.note = Some("stuck".into());
        assert!(!is_conflict(&a));
    }

    #[test]
    fn a_task_without_an_owner_is_unassigned() {
        let mut t = task(1, TaskStatus::Todo, "");
        assert_eq!(owner_line(&t), "Unassigned");
        t.owner = Some("Developer #1".into());
        assert_eq!(owner_line(&t), "Developer #1");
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
        // The column counts as a change only when it is another one.
        assert_eq!(task_edit_status(&t, None), None);
        assert_eq!(task_edit_status(&t, Some(TaskStatus::Todo)), None);
        assert_eq!(task_edit_status(&t, Some(TaskStatus::Doing)), Some(TaskStatus::Doing));
    }

    #[test]
    fn the_board_offers_the_other_statuses_and_speaks_in_the_words_of_the_design() {
        assert_eq!(other_statuses(TaskStatus::Doing), [TaskStatus::Todo, TaskStatus::Blocked, TaskStatus::Done]);
        assert_eq!(other_statuses(TaskStatus::Done).len(), 3);
        assert_eq!([TaskStatus::Todo, TaskStatus::Doing, TaskStatus::Blocked, TaskStatus::Done].map(status_label), ["To do", "Doing", "Blocked", "Done"]);
        assert_eq!(clear_done_title(14), "Clear 14 done tasks?");
        assert_eq!(clear_done_title(1), "Clear 1 done task?");
        assert_eq!(clear_done_confirm(14), "Clear 14 tasks");
        assert_eq!(drop_hint(TaskStatus::Doing), "Drop in Doing");
        assert!(remove_task_body("Write plan.md").contains("\u{201c}Write plan.md\u{201d} is removed from the board for everyone"));
        assert!(empty_column_text(TaskStatus::Blocked).starts_with("Nothing blocked."));
        assert_ne!(TaskNext::New, TaskNext::Edit(1));
    }
}
