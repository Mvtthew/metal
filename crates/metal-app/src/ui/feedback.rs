//! Feedback components (system.md 5.11, 5.12): the modal over the centre, the inline "unsaved
//! changes" and "changed on disk" strips, and the dismissible notice stack with the log behind it.
//! Notices never time out and there are no toasts.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::components::{Btn, BtnKind, BtnSize, Notice, NoticeKind};
use super::motion::{Appear, spec};
use super::theme::tokens;

type ClickFn = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

// Esc ------------------------------------------------------------------------------------

/// What Esc runs for one dialog: the same closure type as a button's click handler, so a screen
/// passes the listener of its Cancel button.
pub type EscFn = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// The dialogs on show in each window, in drawing order (the last is on top). A dialog registers
/// itself while it is drawn ([`modal`], [`PopoverConfirm`]); the stack of a window is emptied when
/// the window's view is drawn again ([`begin_frame`]), so it holds exactly the dialogs of the last
/// frame. Esc runs the top one ([`close_top`]).
#[derive(Default)]
struct EscStack {
    current: Cell<Option<WindowId>>,
    stacks: RefCell<HashMap<WindowId, Vec<EscFn>>>,
}

impl Global for EscStack {}

/// Starts a frame of a window's root view: forgets the dialogs of the last one. Call it first in the
/// root view's `render`; every [`modal`] drawn after it belongs to this window.
pub fn begin_frame(window: &Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let stack = cx.default_global::<EscStack>();
    stack.current.set(Some(id));
    stack.stacks.borrow_mut().remove(&id);
}

/// Registers what Esc does for a dialog drawn in this frame. Does nothing outside a window that
/// called [`begin_frame`] (the gallery).
fn register_escape(cx: &App, on_esc: EscFn) {
    let Some(stack) = cx.try_global::<EscStack>() else { return };
    let Some(id) = stack.current.get() else { return };
    stack.stacks.borrow_mut().entry(id).or_default().push(on_esc);
}

/// Esc: closes the dialog on top in this window and says whether there was one. Call it from a key
/// handler that is not inside an update of the view (a plain `on_key_down` closure), since the
/// dialog's closure updates the view.
pub fn close_top(window: &mut Window, cx: &mut App) -> bool {
    let id = window.window_handle().window_id();
    let top = cx.try_global::<EscStack>().and_then(|stack| stack.stacks.borrow_mut().get_mut(&id).and_then(Vec::pop));
    match top {
        Some(close) => {
            close(&ClickEvent::default(), window, cx);
            true
        }
        None => false,
    }
}

// Modal -----------------------------------------------------------------------------------

/// Puts a dialog (a [`confirmation`](super::components::confirmation) or any 420 wide frame) over
/// its parent: a scrim of the overlay colour that fills the nearest `relative` ancestor, the dialog
/// centred with the dialog shadow, and the mouse blocked behind it. The scrim covers only that
/// ancestor, so put it in the centre column and pull it below the header with `.top(px(54.))`, as the
/// Stop confirmation does. `on_esc` is what Esc does, normally the handler of the dialog's Cancel
/// (or "Keep editing") button; Return is the owner's: it triggers the non-destructive default, never
/// the red button. Usage:
/// `modal("stop-scrim", confirmation(..), cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)), cx).top(px(HEADER_HEIGHT))`.
pub fn modal(id: impl Into<ElementId>, dialog: impl IntoElement, on_esc: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static, cx: &App) -> Stateful<Div> {
    register_escape(cx, Rc::new(on_esc));
    let id: ElementId = id.into();
    let id_for_scrim = id.clone();
    let t = tokens(cx);
    let shadow = BoxShadow {
        color: hsla(0., 0., 0., if cx.theme().is_dark() { 0.55 } else { 0.18 }),
        offset: point(px(0.), px(24.)),
        blur_radius: px(60.),
        spread_radius: px(0.),
        inset: false,
    };
    div()
        .id(id)
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        // The scrim fades in and the dialog fades in and rises a little (system.md section 7); the
        // library has no scale transform, so the 0.97 to 1 scale is the rise.
        .child(Appear::scrim((id_for_scrim.clone(), "scrim"), t.overlay))
        .child(Appear::content((id_for_scrim, "dialog"), spec::DIALOG, 6., div().rounded(px(14.)).shadow(vec![shadow]).child(dialog)))
}

// Popover confirmation --------------------------------------------------------------------

/// Width of a popover confirmation.
pub const POPOVER_WIDTH: f32 = 340.;

/// A confirmation drawn as a popover instead of a modal (system.md 5.11 frame, 340 wide): it hangs
/// below its trigger with its right edge on the trigger's right edge, over the page, without a
/// scrim. It closes on Esc and on a press outside both the popover and the trigger; both call
/// `on_dismiss`. The screen keeps the open state and passes the dialog only while it is open; build
/// the dialog with [`confirmation`](super::components::confirmation) (this sets its width to 340).
/// Usage: `PopoverConfirm::new("clear-popover", Btn::new("clear", "Clear\u{2026}"), cx.listener(|this, _: &ClickEvent, _, cx| this.close(cx))).dialog(open.then(|| confirmation(..)))`.
#[derive(IntoElement)]
pub struct PopoverConfirm {
    id: ElementId,
    trigger: AnyElement,
    dialog: Option<Div>,
    on_dismiss: ClickFn,
    width: f32,
}

impl PopoverConfirm {
    /// A trigger that carries a popover; `id` must be unique among siblings.
    pub fn new(id: impl Into<ElementId>, trigger: impl IntoElement, on_dismiss: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        Self { id: id.into(), trigger: trigger.into_any_element(), dialog: None, on_dismiss: Rc::new(on_dismiss), width: POPOVER_WIDTH }
    }
    /// A width other than [`POPOVER_WIDTH`], for a popover that holds a list instead of a confirmation.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    /// The confirmation to show; `None` shows only the trigger.
    pub fn dialog(mut self, dialog: Option<Div>) -> Self {
        self.dialog = dialog;
        self
    }
}

impl RenderOnce for PopoverConfirm {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        // The trigger's bounds of the last frame, written while it is painted.
        let bounds: Entity<Rc<Cell<Option<Bounds<Pixels>>>>> = window.use_keyed_state((self.id.clone(), "anchor"), cx, |_, _| Rc::new(Cell::new(None)));
        let cell = bounds.read(cx).clone();
        let measure = cell.clone();
        let trigger = div().relative().child(self.trigger).child(canvas(move |bounds, _, _| measure.set(Some(bounds)), |_, _, _, _| {}).absolute().top_0().left_0().size_full());
        let Some(dialog) = self.dialog else { return trigger.into_any_element() };
        let dismiss = self.on_dismiss;
        let width = self.width;
        register_escape(cx, dismiss.clone());
        let shadow = BoxShadow {
            color: hsla(0., 0., 0., if cx.theme().is_dark() { 0.55 } else { 0.18 }),
            offset: point(px(0.), px(24.)),
            blur_radius: px(60.),
            spread_radius: px(0.),
            inset: false,
        };
        let outside = dismiss.clone();
        let appear_id = self.id.clone();
        let panel = div()
            .id((self.id, "popover"))
            .occlude()
            .rounded(px(14.))
            .bg(t.s1)
            .shadow(vec![shadow])
            .on_mouse_down_out(move |event: &MouseDownEvent, window, cx| {
                // A press on the trigger is its own click; closing here too would reopen it.
                if !cell.get().is_some_and(|b| b.contains(&event.position)) {
                    outside(&ClickEvent::default(), window, cx);
                }
            })
            .child(dialog.w(px(width)));
        let anchor = bounds.read(cx).get();
        match anchor {
            Some(target) => trigger.child(deferred(anchored().anchor(Anchor::TopRight).attach(target, Anchor::BottomRight).offset(point(px(0.), px(6.))).child(Appear::content((appear_id, "appear"), spec::MENU, super::motion::MENU_SLIDE, panel))).with_priority(1)).into_any_element(),
            None => {
                // The trigger was not painted yet (it just appeared): draw once more when its bounds are known.
                window.request_animation_frame();
                trigger.into_any_element()
            }
        }
    }
}

// Strips ----------------------------------------------------------------------------------

/// The inline "unsaved changes" strip above an editor: accent notice with the `square-pen` icon,
/// "Unsaved changes." and a summary of what changed (or "Nothing is saved until you press Save."),
/// a ghost "Discard…" (it asks first, through a confirmation) and a primary "Save" with ⌘S. Chain
/// `.on_dismiss(..)` on the result if it may be hidden. Usage:
/// `unsaved_strip("role-unsaved", Some("The model and 2 allowed commands."), on_save, on_discard)`.
pub fn unsaved_strip(
    id: impl Into<ElementId>,
    summary: Option<SharedString>,
    on_save: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_discard: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Notice {
    let id: ElementId = id.into();
    Notice::new(id.clone(), NoticeKind::Info, summary.unwrap_or_else(|| "Nothing is saved until you press Save.".into()))
        .lead("Unsaved changes.")
        .icon("square-pen")
        .action(Btn::new((id.clone(), "discard"), "Discard\u{2026}").kind(BtnKind::Ghost).size(BtnSize::Small).on_click(on_discard))
        .action(Btn::new((id, "save"), "Save").kind(BtnKind::Primary).size(BtnSize::Small).key("\u{2318}S").on_click(on_save))
}

/// The inline "changed on disk" strip: an amber notice "**file changed on disk** while you were
/// editing" with the wording fixed in build.md: "Overwrite with mine" (secondary) and "Load the
/// file's version" (ghost), plus "Compare" when `on_compare` is given. `detail` goes after the
/// sentence in parentheses ("21:50, by Leader #1"). Chain `.on_dismiss(..)` to make it dismissible.
/// Usage: `disk_changed_strip("wf-disk", "release-check.yaml", Some("21:50, by Leader #1".into()), keep, load, None)`.
pub fn disk_changed_strip(
    id: impl Into<ElementId>,
    file: impl Into<SharedString>,
    detail: Option<SharedString>,
    on_overwrite: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_load: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_compare: Option<ClickFn>,
) -> Notice {
    let id: ElementId = id.into();
    let message = match detail {
        Some(d) => format!("while you were editing ({d})."),
        None => "while you were editing.".to_string(),
    };
    let mut notice = Notice::new(id.clone(), NoticeKind::Warning, message)
        .lead(SharedString::from(format!("{} changed on disk", file.into())))
        .action(Btn::new((id.clone(), "overwrite"), "Overwrite with mine").size(BtnSize::Small).on_click(on_overwrite))
        .action(Btn::new((id.clone(), "load"), "Load the file's version").kind(BtnKind::Ghost).size(BtnSize::Small).on_click(on_load));
    if let Some(compare) = on_compare {
        notice = notice.action(Btn::new((id, "compare"), "Compare").kind(BtnKind::Ghost).size(BtnSize::Small).on_click(move |e, w, cx| compare(e, w, cx)));
    }
    notice
}

// Notice stack ----------------------------------------------------------------------------

/// A notice raised by the app: its kind, an optional bold lead and the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeEntry {
    /// Identifies the notice for [`NoticeLog::dismiss`].
    pub id: u64,
    /// The tone.
    pub kind: NoticeKind,
    /// A bold phrase before the text ("Background process:").
    pub lead: Option<String>,
    /// The message.
    pub text: String,
}

/// The notices of a window: the ones on show and, behind them, the dismissed ones (the Settings log
/// reads them). Keep one in the view's state; [`NoticeStack`] draws it. Usage:
/// `self.notices.push(NoticeKind::Error, Some("git:"), "worktree add failed")` and, from the stack's
/// dismiss callback, `self.notices.dismiss(id)`.
#[derive(Debug, Default)]
pub struct NoticeLog {
    next_id: u64,
    active: Vec<NoticeEntry>,
    dismissed: VecDeque<NoticeEntry>,
}

/// How many dismissed notices the log keeps.
const LOG_KEEP: usize = 200;

impl NoticeLog {
    /// An empty log.
    pub fn new() -> Self {
        Self::default()
    }
    /// Raises a notice and returns its id. An identical notice already on show is not doubled; its id
    /// is returned instead.
    pub fn push(&mut self, kind: NoticeKind, lead: Option<&str>, text: impl Into<String>) -> u64 {
        let text = text.into();
        if let Some(same) = self.active.iter().find(|n| n.kind == kind && n.lead.as_deref() == lead && n.text == text) {
            return same.id;
        }
        self.next_id += 1;
        self.active.push(NoticeEntry { id: self.next_id, kind, lead: lead.map(str::to_string), text });
        self.next_id
    }
    /// Takes a notice off the stack into the log. False when it is not on show.
    pub fn dismiss(&mut self, id: u64) -> bool {
        let Some(at) = self.active.iter().position(|n| n.id == id) else { return false };
        let entry = self.active.remove(at);
        self.dismissed.push_back(entry);
        while self.dismissed.len() > LOG_KEEP {
            self.dismissed.pop_front();
        }
        true
    }
    /// The notices on show, newest first.
    pub fn active(&self) -> impl Iterator<Item = &NoticeEntry> {
        self.active.iter().rev()
    }
    /// The dismissed notices, newest first.
    pub fn dismissed(&self) -> impl Iterator<Item = &NoticeEntry> {
        self.dismissed.iter().rev()
    }
    /// True when nothing is on show.
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.active.is_empty()
    }
}

/// The notices of a [`NoticeLog`] stacked newest first at the top of the centre: gap 6, at most 620
/// wide, each dismissible, errors with a "Copy details" action. Draws nothing when the log is empty.
/// Usage: `NoticeStack::new("notices", &self.notices).on_dismiss(cx.listener(|this, id, _, cx| ..))`
/// (any `Fn(u64, &mut Window, &mut App)`).
#[derive(IntoElement)]
pub struct NoticeStack {
    id: ElementId,
    entries: Vec<NoticeEntry>,
    on_dismiss: Option<Rc<dyn Fn(u64, &mut Window, &mut App)>>,
}

impl NoticeStack {
    /// A stack of the notices on show in `log`; `id` must be unique among siblings.
    pub fn new(id: impl Into<ElementId>, log: &NoticeLog) -> Self {
        Self { id: id.into(), entries: log.active().cloned().collect(), on_dismiss: None }
    }
    /// Runs `f` with the id of the notice whose dismiss button was pressed.
    pub fn on_dismiss(mut self, f: impl Fn(u64, &mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for NoticeStack {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let id = self.id;
        let on_dismiss = self.on_dismiss;
        div().id(id.clone()).flex().flex_col().gap(px(6.)).max_w(px(620.)).children(self.entries.into_iter().map(|entry| {
            let key = SharedString::from(format!("{id:?}-{}", entry.id));
            let mut notice = Notice::new(key.clone(), entry.kind, entry.text.clone());
            if let Some(lead) = entry.lead.clone() {
                notice = notice.lead(lead);
            }
            if entry.kind == NoticeKind::Error {
                let copy = match &entry.lead {
                    Some(lead) => format!("{lead} {}", entry.text),
                    None => entry.text.clone(),
                };
                notice = notice.action(Btn::new((ElementId::from(key), "copy"), "Copy details").kind(BtnKind::Ghost).size(BtnSize::Small).icon("copy").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                }));
            }
            let entry_id = entry.id;
            match on_dismiss.clone() {
                Some(f) => notice.on_dismiss(move |_, w, cx| f(entry_id, w, cx)),
                None => notice,
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::NoticeLog;
    use crate::ui::components::NoticeKind;

    #[test]
    fn notices_stack_newest_first_and_dismissed_ones_stay_in_the_log() {
        let mut log = NoticeLog::new();
        let a = log.push(NoticeKind::Error, Some("Background process:"), "worktree add failed");
        let b = log.push(NoticeKind::Info, None, "Restoring opens this version in the editor.");
        assert_eq!(log.active().map(|n| n.id).collect::<Vec<_>>(), vec![b, a]);
        assert!(log.dismiss(a));
        assert!(!log.dismiss(a), "a notice is dismissed once");
        assert_eq!(log.active().map(|n| n.id).collect::<Vec<_>>(), vec![b]);
        assert_eq!(log.dismissed().map(|n| n.id).collect::<Vec<_>>(), vec![a]);
        assert!(!log.is_empty());
        log.dismiss(b);
        assert!(log.is_empty());
    }

    #[test]
    fn the_same_notice_is_not_raised_twice_while_it_is_showing() {
        let mut log = NoticeLog::new();
        let a = log.push(NoticeKind::Error, None, "refused the connection");
        assert_eq!(log.push(NoticeKind::Error, None, "refused the connection"), a);
        assert_eq!(log.active().count(), 1);
        // After a dismiss the same text is news again.
        log.dismiss(a);
        assert_ne!(log.push(NoticeKind::Error, None, "refused the connection"), a);
    }

    #[test]
    fn the_log_keeps_the_last_200_dismissed() {
        let mut log = NoticeLog::new();
        for i in 0..250 {
            let id = log.push(NoticeKind::Info, None, format!("n{i}"));
            log.dismiss(id);
        }
        assert_eq!(log.dismissed().count(), 200);
        assert_eq!(log.dismissed().next().map(|n| n.text.as_str()), Some("n249"));
    }
}
