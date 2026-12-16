//! The components of the design (system.md section 5), styled from [`tokens`]. Plain functions
//! return a `Div` the caller can extend; the ones with options are small builders that implement
//! `RenderOnce`, so they go straight into `.child(...)`.

use std::rc::Rc;

use gpui_kit::component::{ActiveTheme as _, tooltip::Tooltip};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::icons::icon;
use super::motion;
use super::theme::{Tokens, tokens};

type ClickFn = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// The monospace font of the app, for figures, times, branches and commands.
pub fn mono_font(cx: &App) -> SharedString {
    cx.theme().mono_font_family.clone()
}

/// Fill one step darker (lighter in dark mode is not used: pressed is always darker).
fn darker(color: Hsla, amount: f32) -> Hsla {
    let mut out = color;
    out.l = (color.l - amount).max(0.0);
    out
}

// Buttons ---------------------------------------------------------------------------------

/// The look of a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BtnKind {
    /// Accent fill; the one main action of a view.
    Primary,
    /// Secondary: `s2` fill with a strong border.
    Default,
    /// Transparent with a strong border.
    Outline,
    /// Transparent, muted text, no border.
    Ghost,
    /// Solid amber: allow, approve (the Needs-you action).
    NeedsYou,
    /// Red tint and red text: an action that asks first. Its label ends in an ellipsis.
    Destructive,
    /// Solid red: the button that confirms a destructive action and repeats its verb.
    ConfirmDestructive,
}

/// The height of a button, in pt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BtnSize {
    /// 24, label 12, icon 13.
    Small,
    /// 28, label 12, icon 14.
    Medium,
    /// 32, label 13, icon 14.
    Large,
}

impl BtnSize {
    fn height(self) -> f32 {
        match self {
            BtnSize::Small => 24.0,
            BtnSize::Medium => 28.0,
            BtnSize::Large => 32.0,
        }
    }
    fn text(self) -> f32 {
        if self == BtnSize::Large { 13.0 } else { 12.0 }
    }
    fn icon(self) -> f32 {
        if self == BtnSize::Small { 13.0 } else { 14.0 }
    }
}

/// A text button with an optional leading icon and trailing key hint. Add `on_click` unless disabled.
#[derive(IntoElement)]
pub struct Btn {
    id: ElementId,
    label: SharedString,
    kind: BtnKind,
    size: BtnSize,
    icon: Option<&'static str>,
    key: Option<SharedString>,
    disabled: bool,
    on_click: Option<ClickFn>,
}

impl Btn {
    /// A default-kind, 28 pt button.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self { id: id.into(), label: label.into(), kind: BtnKind::Default, size: BtnSize::Medium, icon: None, key: None, disabled: false, on_click: None }
    }
    /// Sets the look.
    pub fn kind(mut self, kind: BtnKind) -> Self {
        self.kind = kind;
        self
    }
    /// Sets the height.
    pub fn size(mut self, size: BtnSize) -> Self {
        self.size = size;
        self
    }
    /// Adds a Lucide icon before the label.
    pub fn icon(mut self, name: &'static str) -> Self {
        self.icon = Some(name);
        self
    }
    /// Adds a shortcut after the label (11 pt, 70% opacity), for example "⌘S".
    pub fn key(mut self, key: impl Into<SharedString>) -> Self {
        self.key = Some(key.into());
        self
    }
    /// Greys the button to 45% and ignores clicks.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Runs `f` on a click.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

/// (fill, hover fill, pressed fill, text, border, weight) of a button kind.
fn btn_colors(kind: BtnKind, t: &Tokens) -> (Hsla, Hsla, Hsla, Hsla, Hsla, FontWeight) {
    let clear = hsla(0., 0., 0., 0.);
    match kind {
        BtnKind::Primary => (t.ac, darker(t.ac, 0.04), darker(t.ac, 0.08), t.ac_on, t.ac, FontWeight::SEMIBOLD),
        BtnKind::Default => (t.s2, t.s3, darker(t.s3, 0.02), t.tx, t.line2, FontWeight::NORMAL),
        BtnKind::Outline => (clear, t.s2, t.s3, t.tx, t.line2, FontWeight::NORMAL),
        BtnKind::Ghost => (clear, t.s2, t.s3, t.mu, clear, FontWeight::NORMAL),
        BtnKind::NeedsYou => (t.amb, darker(t.amb, 0.04), darker(t.amb, 0.08), t.on_amb, t.amb, FontWeight::BOLD),
        BtnKind::Destructive => (t.red_tint, t.red_tint.opacity(1.6), t.red_tint.opacity(2.2), t.red, t.red_line, FontWeight::SEMIBOLD),
        BtnKind::ConfirmDestructive => (t.red, darker(t.red, 0.04), darker(t.red, 0.08), t.on_red, t.red, FontWeight::SEMIBOLD),
    }
}

impl RenderOnce for Btn {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let (fill, hover, active, text, border, weight) = btn_colors(self.kind, t);
        let disabled = self.disabled;
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .h(px(self.size.height()))
            .px(px(10.))
            .rounded(px(7.))
            .border_1()
            .border_color(border)
            .bg(fill)
            .text_color(text)
            .text_size(px(self.size.text()))
            .font_weight(weight)
            .whitespace_nowrap()
            .when(disabled, |d| d.opacity(0.45))
            .when(!disabled, |d| d.cursor_pointer().hover(move |s| s.bg(hover)).active(move |s| s.bg(active)))
            .when_some(self.icon, |d, name| d.child(icon(name, self.size.icon(), text)))
            .child(self.label)
            .when_some(self.key, |d, key| d.child(div().text_size(px(11.)).font_weight(FontWeight::NORMAL).opacity(0.7).child(key)))
            // A press on a button must not arm a window drag in the bar around it.
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .when_some(self.on_click.filter(|_| !disabled), |d, f| d.on_click(move |e, w, cx| f(e, w, cx)))
    }
}

/// A 28 x 28 icon-only button (icon 14). It always has a tooltip, which is also its name.
#[derive(IntoElement)]
pub struct IconBtn {
    id: ElementId,
    icon: &'static str,
    tip: SharedString,
    secondary: bool,
    size: f32,
    icon_size: f32,
    on_click: Option<ClickFn>,
}

impl IconBtn {
    /// A ghost icon button; `tip` is the tooltip text, for example "Hide sidebar (⌘0)".
    pub fn new(id: impl Into<ElementId>, icon: &'static str, tip: impl Into<SharedString>) -> Self {
        Self { id: id.into(), icon, tip: tip.into(), secondary: false, size: 28.0, icon_size: 14.0, on_click: None }
    }
    /// Uses the secondary fill and border (Send, More).
    pub fn secondary(mut self) -> Self {
        self.secondary = true;
        self
    }
    /// The 24 x 24 form with a 13 pt icon (notice dismiss).
    pub fn small(mut self) -> Self {
        self.size = 24.0;
        self.icon_size = 13.0;
        self
    }
    /// Runs `f` on a click.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for IconBtn {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let (fill, hover, active, text, border, _) = btn_colors(if self.secondary { BtnKind::Default } else { BtnKind::Ghost }, t);
        let tip = self.tip;
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(self.size))
            .rounded(px(7.))
            .border_1()
            .border_color(border)
            .bg(fill)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(active))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(icon(self.icon, self.icon_size, text))
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .when_some(self.on_click, |d, f| d.on_click(move |e, w, cx| f(e, w, cx)))
    }
}

// Tags, key hints, labels -----------------------------------------------------------------

/// The colour family of a tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagKind {
    /// `s2` fill: Shared, This project, Global.
    Neutral,
    /// Accent tint: Needs review.
    Info,
    /// Amber tint: Waiting at gate.
    Amber,
    /// Red tint: Invalid.
    Invalid,
    /// Violet tint: Paused.
    Paused,
    /// Green tint: Merged.
    Success,
}

/// A 20 pt tag with an optional 12 pt icon (system.md 5.5).
pub fn tag(label: impl Into<SharedString>, kind: TagKind, icon_name: Option<&'static str>, cx: &App) -> Div {
    let t = tokens(cx);
    let (fill, text, border) = match kind {
        TagKind::Neutral => (t.s2, t.tx2, t.line2),
        TagKind::Info => (t.ac_tint, t.ac_text, t.ac_line),
        TagKind::Amber => (t.amb_tint, t.amb_tx, t.amb_line),
        TagKind::Invalid => (t.red_tint, t.red, t.red_line),
        TagKind::Paused => (t.vio_tint, t.vio, t.vio_line),
        TagKind::Success => (t.add_tint, t.add, t.add_line),
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .h(px(20.))
        .px(px(7.))
        .rounded(px(5.))
        .border_1()
        .border_color(border)
        .bg(fill)
        .text_color(text)
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .when_some(icon_name, |d, name| d.child(icon(name, 12.0, text)))
        .child(label.into())
}

/// A key cap such as "⌘K" (10.5 pt, `mu` on `s2`).
pub fn key_hint(text: impl Into<SharedString>, cx: &App) -> Div {
    let t = tokens(cx);
    div()
        .flex_none()
        .px(px(5.))
        .h(px(16.))
        .flex()
        .items_center()
        .rounded(px(4.))
        .border_1()
        .border_color(t.line2)
        .bg(t.s2)
        .text_color(t.mu)
        .text_size(px(10.5))
        .whitespace_nowrap()
        .child(text.into())
}

/// A section label: 11 pt bold, upper case, faint ("WORK", "CREW").
pub fn section_label(text: impl AsRef<str>, cx: &App) -> Div {
    div().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(tokens(cx).fa).child(text.as_ref().to_uppercase())
}

// Surfaces --------------------------------------------------------------------------------

/// A card: `s1` fill, 1 px `line` border, radius 12, padding 14 16. Cards have no shadow.
pub fn card(cx: &App) -> Div {
    let t = tokens(cx);
    div().rounded(px(12.)).border_1().border_color(t.line).bg(t.s1).px(px(16.)).py(px(14.))
}

/// A list row: 24 high, radius 6, hover `s2`, selected `sel`. Add children and `on_click`.
pub fn list_row(id: impl Into<ElementId>, selected: bool, cx: &App) -> Stateful<Div> {
    let t = tokens(cx);
    let (hover, sel) = (t.s2, t.sel);
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(24.))
        .px(px(6.))
        .rounded(px(6.))
        .text_size(px(12.))
        .text_color(t.tx2)
        .cursor_pointer()
        .when(selected, move |d| d.bg(sel))
        .when(!selected, move |d| d.hover(move |s| s.bg(hover)))
}

// Segmented control and tabs --------------------------------------------------------------

/// One option of a segmented control (26 high, radius 6). The caller adds `on_click` unless the
/// option is disabled.
pub fn seg_item(id: impl Into<ElementId>, label: String, active: bool, disabled: bool, cx: &App) -> Stateful<Div> {
    let t = tokens(cx);
    let (selected, hover) = (t.s3, t.s2);
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(26.))
        .px(px(11.))
        .rounded(px(6.))
        .text_size(px(12.))
        .whitespace_nowrap()
        .when(active, move |d| d.bg(selected).text_color(t.tx).font_weight(FontWeight::SEMIBOLD))
        .when(!active, |d| d.text_color(t.mu))
        .when(disabled, |d| d.opacity(0.45))
        .when(!disabled, move |d| d.cursor_pointer().when(!active, move |d| d.hover(move |s| s.bg(hover))))
        .child(label)
}

/// The tray around [`seg_item`]s: `s1` fill, 1 px `line` border, radius 8, padding 2. Segmented
/// controls switch views; use a button select for values.
pub fn seg_group(items: Vec<AnyElement>, cx: &App) -> Div {
    let t = tokens(cx);
    div().flex().items_center().gap(px(2.)).p(px(2.)).rounded(px(8.)).border_1().border_color(t.line).bg(t.s1).children(items)
}

/// A tab of a panel: 12.5 pt, selected is `tx` semibold with a 2 px accent underline. Put the
/// tabs in a [`tab_row`].
pub fn tab(id: impl Into<ElementId>, label: impl Into<SharedString>, selected: bool, cx: &App) -> Stateful<Div> {
    let t = tokens(cx);
    div()
        .id(id)
        .pb(px(8.))
        .mb(px(-1.))
        .text_size(px(12.5))
        .border_b_2()
        .cursor_pointer()
        .when(selected, |d| d.border_color(t.ac).text_color(t.tx).font_weight(FontWeight::SEMIBOLD))
        .when(!selected, |d| d.border_color(hsla(0., 0., 0., 0.)).text_color(t.mu))
        .child(label.into())
}

/// The row of [`tab`]s with the 1 px rule under it.
pub fn tab_row(tabs: Vec<AnyElement>, cx: &App) -> Div {
    div().flex().items_end().gap(px(18.)).border_b_1().border_color(tokens(cx).line).children(tabs)
}

/// Which place a setting is saved in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveScope {
    /// Applies to the open project only.
    Project,
    /// Applies everywhere.
    Global,
}

/// "Saved in  [This project | Global]": the one wording of the scope choice. `project_available`
/// false disables the project option (no project open).
pub fn scope_switch(
    id: &'static str,
    scope: SaveScope,
    project_available: bool,
    on_select: impl Fn(SaveScope, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let t = tokens(cx);
    let on_select = Rc::new(on_select);
    let item = |scope_id: &'static str, label: &str, value: SaveScope, disabled: bool| {
        let on_select = on_select.clone();
        let item = seg_item(SharedString::from(format!("{id}-{scope_id}")), label.to_string(), scope == value, disabled, cx);
        if disabled { item.into_any_element() } else { item.on_click(move |_, w, cx| on_select(value, w, cx)).into_any_element() }
    };
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(div().text_size(px(12.5)).text_color(t.tx).child("Saved in"))
        .child(seg_group(vec![item("project", "This project", SaveScope::Project, !project_available), item("global", "Global", SaveScope::Global, false)], cx))
}

// Notices and confirmations ---------------------------------------------------------------

/// The tone of a notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    /// Accent tint, `info` icon.
    Info,
    /// Amber (the Needs-you tone), `triangle-alert` icon.
    Warning,
    /// Red, `circle-alert` icon. Errors keep a "Copy details" action.
    Error,
    /// Violet, `pause` icon: an account is paused.
    Paused,
    /// Green, `check` icon.
    Success,
}

/// A notice row (system.md 5.12): icon, message, optional actions, optional dismiss button.
#[derive(IntoElement)]
pub struct Notice {
    id: ElementId,
    kind: NoticeKind,
    lead: Option<SharedString>,
    message: SharedString,
    icon: Option<&'static str>,
    actions: Vec<AnyElement>,
    on_dismiss: Option<ClickFn>,
    detail: Option<AnyElement>,
}

impl Notice {
    /// A notice of `kind` with a message; `id` must be unique among siblings.
    pub fn new(id: impl Into<ElementId>, kind: NoticeKind, message: impl Into<SharedString>) -> Self {
        Self { id: id.into(), kind, lead: None, message: message.into(), icon: None, actions: Vec::new(), on_dismiss: None, detail: None }
    }
    /// A bold phrase before the message ("release-check.yaml changed on disk").
    pub fn lead(mut self, lead: impl Into<SharedString>) -> Self {
        self.lead = Some(lead.into());
        self
    }
    /// Replaces the icon of the kind with another Lucide icon ("square-pen" for unsaved changes).
    pub fn icon(mut self, name: &'static str) -> Self {
        self.icon = Some(name);
        self
    }
    /// An element under the message, in the same column: a command in mono, a list.
    pub fn detail(mut self, detail: impl IntoElement) -> Self {
        self.detail = Some(detail.into_any_element());
        self
    }
    /// Adds an action, usually a small [`Btn`] (`BtnKind::Ghost` or `Default`).
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }
    /// Shows the dismiss button and runs `f` when it is pressed.
    pub fn on_dismiss(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Notice {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        // Entering: it fades in from 4 pt below. Leaving: Dismiss starts a fade and the owner's handler
        // runs when it is over (at once with Reduce motion).
        let entered = motion::entering(window, cx, (self.id.clone(), "notice-in"), true, motion::spec::LIST_IN);
        let closing = window.use_keyed_state((self.id.clone(), "notice-closing"), cx, |_, _| None::<f64>);
        let closing_at = *closing.read(cx);
        let fade_out = closing_at.map(|start| motion::spec::RESOLVE.curve.sample(((motion::now_ms(cx) - start) / f64::from(motion::spec::RESOLVE.ms)).clamp(0., 1.) as f32));
        motion::Frames::while_moving(fade_out.is_some_and(|p| p < 1.), window);
        let (fill, border, icon_name, icon_color) = match self.kind {
            NoticeKind::Info => (t.ac_tint, t.ac_line, "info", t.ac_text),
            NoticeKind::Warning => (t.amb_tint, t.amb_line, "triangle-alert", t.amb_tx),
            NoticeKind::Error => (t.red_tint, t.red_line, "circle-alert", t.red),
            NoticeKind::Paused => (t.vio_tint, t.vio_line, "pause", t.vio),
            NoticeKind::Success => (t.add_tint, t.add_line, "check", t.add),
        };
        let icon_name = self.icon.unwrap_or(icon_name);
        let on_dismiss = self.on_dismiss;
        let row = div()
            .id(self.id.clone())
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .bg(fill)
            .py(px(7.))
            .pl(px(11.))
            .pr(px(8.))
            .when_some(fade_out, |d, p| d.opacity(1. - p))
            .text_size(px(12.5))
            .text_color(t.tx)
            .child(icon(icon_name, 15.0, icon_color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_height(relative(1.4))
                    .when_some(self.lead, |d, lead| d.child(div().flex().font_weight(FontWeight::SEMIBOLD).mr(px(4.)).child(lead)))
                    .child(self.message)
                    .children(self.detail),
            )
            .children(self.actions)
            .when_some(on_dismiss, |d, f| {
                d.child(IconBtn::new((self.id, "dismiss"), "x", "Dismiss").small().on_click(move |e, w, cx| {
                    if motion::reduced(cx) {
                        f(e, w, cx);
                        return;
                    }
                    if closing.read(cx).is_some() {
                        return;
                    }
                    let now = motion::now_ms(cx);
                    closing.update(cx, |c, _| *c = Some(now));
                    let f = f.clone();
                    let wait = std::time::Duration::from_millis(motion::spec::RESOLVE.ms as u64);
                    w.spawn(cx, async move |cx| {
                        cx.background_executor().timer(wait).await;
                        cx.update(|window, cx| f(&ClickEvent::default(), window, cx)).ok();
                    })
                    .detach();
                }))
            });
        motion::enter(row, entered, motion::ROW_RISE)
    }
}

/// The tone of a confirmation dialog or strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmTone {
    /// Red tile, `trash-2`: removing something. The body lists what will be lost.
    Destructive,
    /// Accent tile, `square-pen`: unsaved changes.
    Unsaved,
    /// Amber tile, `triangle-alert`: the file changed on disk.
    Conflict,
    /// Accent tile with the given icon: an action that sends something away or changes something
    /// that can be undone (fetch, pull, push, open a pull request, switch branch).
    Action(&'static str),
}

/// The confirmation pattern: 420 wide, icon tile, bold title, body, buttons right-aligned (system.md
/// 5.11). `actions` are 28 pt [`Btn`]s; the confirming one repeats the verb, the default is never red.
pub fn confirmation(tone: ConfirmTone, title: impl Into<SharedString>, body: impl IntoElement, actions: Vec<AnyElement>, cx: &App) -> Div {
    let t = tokens(cx);
    let (tile, icon_name, color) = match tone {
        ConfirmTone::Destructive => (t.red_tint, "trash-2", t.red),
        ConfirmTone::Unsaved => (t.ac_tint, "square-pen", t.ac),
        ConfirmTone::Conflict => (t.amb_tint, "triangle-alert", t.amb_tx),
        ConfirmTone::Action(name) => (t.ac_tint, name, t.ac),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .w(px(420.))
        .px(px(18.))
        .pt(px(18.))
        .pb(px(14.))
        .rounded(px(14.))
        .border_1()
        .border_color(t.line2)
        .bg(t.s1)
        .child(
            div()
                .flex()
                .gap(px(12.))
                .child(div().flex().flex_none().items_center().justify_center().size(px(34.)).rounded(px(10.)).bg(tile).child(icon(icon_name, 18.0, color)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .min_w_0()
                        .child(div().text_size(px(14.5)).font_weight(FontWeight::BOLD).text_color(t.tx).child(title.into()))
                        .child(div().text_size(px(12.5)).text_color(t.tx2).line_height(relative(1.5)).child(body)),
                ),
        )
        .child(div().flex().items_center().justify_end().gap(px(8.)).children(actions))
}

/// An empty state: dashed icon tile, title, a sentence on what will appear and what causes it,
/// and an optional action button.
pub fn empty_state(icon_name: &'static str, title: impl Into<SharedString>, text: impl Into<SharedString>, action: Option<AnyElement>, cx: &App) -> Div {
    let t = tokens(cx);
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(10.))
        .p(px(24.))
        .rounded(px(12.))
        .border_1()
        .border_color(t.line)
        .bg(t.s1)
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(52.))
                .rounded(px(16.))
                .border_dashed()
                .border_color(t.line2)
                .border_2()
                .child(icon(icon_name, 24.0, t.ac)),
        )
        .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(title.into()))
        .child(div().max_w(px(380.)).text_size(px(12.5)).text_color(t.mu).line_height(relative(1.55)).text_center().child(text.into()))
        .when_some(action, |d, a| d.child(a))
}

// Figures and bars ------------------------------------------------------------------------

/// A live figure card: faint label, a 19 pt mono value, optional muted sub-line. Money starts with
/// "≈" and says "est." or sits under "Cost estimate". The sub-line is one truncated line of fixed height.
pub fn live_figure(label: impl Into<SharedString>, value: impl IntoElement, sub: Option<SharedString>, cx: &App) -> Div {
    live_figure_lines(label, value, sub, 1, cx)
}

/// `live_figure` with a sub-line of `sub_lines` lines (1 or 2): a box of that many lines whatever the
/// text, so a short or long text never changes the height of the tile. One line truncates with an
/// ellipsis; two wrap inside the box and are clipped. Within one row of tiles use the same count.
pub fn live_figure_lines(label: impl Into<SharedString>, value: impl IntoElement, sub: Option<SharedString>, sub_lines: u8, cx: &App) -> Div {
    let t = tokens(cx);
    let lines = sub_lines.clamp(1, 2);
    div()
        .flex()
        .flex_col()
        .size_full()
        .px(px(11.))
        .py(px(9.))
        .rounded(px(10.))
        .border_1()
        .border_color(t.line)
        .bg(t.s1)
        .child(div().truncate().text_size(px(11.)).text_color(t.fa).child(label.into()))
        .child(
            div()
                .mt(px(2.))
                .font_family(mono_font(cx))
                .text_size(px(19.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.tx)
                .whitespace_nowrap()
                .overflow_hidden()
                .child(value),
        )
        .when_some(sub, |d, sub| {
            let line = div().mt(px(1.)).flex_none().text_size(px(11.)).line_height(px(14.)).h(px(14. * f32::from(lines))).text_color(t.mu);
            d.child(if lines == 1 { line.truncate().child(sub) } else { line.overflow_hidden().child(sub) })
        })
}

/// A figure that counts from its old value to a new one (400 ms, at most four changes a second,
/// a jump with Reduce motion). `id` must be the same for the same figure on every frame; `format`
/// turns the number on screen into its text (`figures::tokens_short` and the like), so the text
/// is always a figure the app could have shown.
#[derive(IntoElement)]
pub struct Counted {
    id: ElementId,
    value: f64,
    format: Box<dyn Fn(f64) -> String>,
}

impl Counted {
    pub fn new(id: impl Into<ElementId>, value: f64, format: impl Fn(f64) -> String + 'static) -> Self {
        Self { id: id.into(), value, format: Box::new(format) }
    }
}

impl RenderOnce for Counted {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let shown = motion::counted(window, cx, self.id, self.value);
        div().flex_none().whitespace_nowrap().child((self.format)(shown))
    }
}

/// A bar: an `s3` track `height` high with a `color` fill of `fraction` (0 to 1) of its width.
pub fn bar(fraction: f32, color: Hsla, height: f32, cx: &App) -> Div {
    div()
        .flex_1()
        .h(px(height))
        .rounded(px(4.))
        .bg(tokens(cx).s3)
        .overflow_hidden()
        .child(div().h_full().w(relative(fraction.clamp(0.0, 1.0))).rounded(px(4.)).bg(color))
}

/// A bar whose fill eases to its new `fraction` (300 ms, a jump with Reduce motion). `id` must be the
/// same for the same bar on every frame.
pub fn bar_id(id: impl Into<ElementId>, fraction: f32, color: Hsla, height: f32, cx: &App) -> Div {
    div()
        .flex_1()
        .h(px(height))
        .rounded(px(4.))
        .bg(tokens(cx).s3)
        .overflow_hidden()
        .child(BarFill { id: id.into(), fraction: fraction.clamp(0.0, 1.0), color })
}

#[derive(IntoElement)]
struct BarFill {
    id: ElementId,
    fraction: f32,
    color: Hsla,
}

impl RenderOnce for BarFill {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let shown = motion::animated(window, cx, self.id, self.fraction, motion::spec::BAR);
        div().h_full().w(relative(shown.clamp(0.0, 1.0))).rounded(px(4.)).bg(self.color)
    }
}

/// The width of a meter row's value column: 16 mono characters at 11 pt.
const PROGRESS_VALUE_W: f32 = 108.;

/// A meter row: muted label, 5 pt bar, mono value ("62% · 01:10"). A paused account uses `vio`.
pub fn progress(label: impl Into<SharedString>, fraction: f32, value: impl Into<SharedString>, color: Hsla, cx: &App) -> Div {
    progress_row(None, label, fraction, value, color, cx)
}

/// Like [`progress`], with the fill easing to a new value; `id` is the same for the same meter every frame.
pub fn progress_id(id: impl Into<ElementId>, label: impl Into<SharedString>, fraction: f32, value: impl Into<SharedString>, color: Hsla, cx: &App) -> Div {
    progress_row(Some(id.into()), label, fraction, value, color, cx)
}

fn progress_row(id: Option<ElementId>, label: impl Into<SharedString>, fraction: f32, value: impl Into<SharedString>, color: Hsla, cx: &App) -> Div {
    let t = tokens(cx);
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().w(px(60.)).flex_none().truncate().text_size(px(12.)).text_color(t.mu).child(label.into()))
        .child(match id {
            Some(id) => bar_id(id, fraction, color, 5.0, cx),
            None => bar(fraction, color, 5.0, cx),
        })
        // A fixed column, wide enough for "100% \u{b7} Fri 06:00", so the bars of every row are the same width.
        .child(div().flex().flex_none().justify_end().w(px(PROGRESS_VALUE_W)).whitespace_nowrap().font_family(mono_font(cx)).text_size(px(11.)).text_color(t.mu).child(value.into()))
}

/// The 6 pt drag strip over a panel edge, full height. It takes no room in the layout, so the panes
/// on both sides meet at the edge: the caller makes the parent `relative`, adds the strip after the
/// panes and sets `left` or `right` so that its middle is on the edge. On hover it shows a 2 pt accent
/// line and the resize cursor. The caller adds the drag handling and double-click reset. `id` is also
/// the hover group.
pub fn resize_gutter(id: &'static str, cx: &App) -> Stateful<Div> {
    let t = tokens(cx);
    let ac = t.ac;
    div()
        .id(id)
        .group(id)
        .absolute()
        .top_0()
        .bottom_0()
        .w(px(6.))
        .cursor_col_resize()
        .child(div().absolute().left(px(2.)).top_0().bottom_0().w(px(2.)).group_hover(id, move |s| s.bg(ac)))
}
