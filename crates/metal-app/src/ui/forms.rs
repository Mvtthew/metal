//! Form controls of the design (system.md 5.2 to 5.4, 5.10): text input and text area frames,
//! checkbox, switch, stepper, select with its menu, and the field row used in settings and
//! editors. Every control is styled from the tokens; the library's own input, menu and popover
//! engines do the editing, focus and keyboard handling underneath.
//!
//! Builders implement `RenderOnce`, so they go straight into `.child(...)`, like [`Btn`](super::components::Btn).

use std::rc::Rc;

use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, Selectable, tooltip::Tooltip};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::components::mono_font;
use super::icons::icon;
use super::theme::{Tokens, tokens};

type ChangeFn<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;

/// The input focus ring: `0 0 0 2px acTint`, drawn outside the 1 px accent border.
fn focus_ring(t: &Tokens) -> Vec<BoxShadow> {
    vec![BoxShadow { color: t.ac_tint, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(2.), inset: false }]
}

/// Sets a border width the helper methods of `Styled` do not offer (they only take whole points).
fn border_width<E: Styled>(mut element: E, width: f32) -> E {
    let w: AbsoluteLength = px(width).into();
    let widths = &mut element.style().border_widths;
    widths.top = Some(w);
    widths.right = Some(w);
    widths.bottom = Some(w);
    widths.left = Some(w);
    element
}

/// The label above a control: 11.5 pt, medium, `mu`.
fn label_line(text: impl Into<SharedString>, t: &Tokens) -> Div {
    div().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(t.mu).child(text.into())
}

/// The line under a control: the error in `red` when there is one, otherwise the help in `mu`. 11 pt.
fn note_line(help: Option<SharedString>, error: Option<SharedString>, t: &Tokens) -> Option<Div> {
    match (error, help) {
        (Some(error), _) => Some(div().text_size(px(11.)).line_height(relative(1.4)).text_color(t.red).child(error)),
        (None, Some(help)) => Some(div().text_size(px(11.)).line_height(relative(1.4)).text_color(t.mu).child(help)),
        (None, None) => None,
    }
}

/// Label above, control, help or error below; no wrapper when there is nothing to add.
fn stacked(label: Option<SharedString>, help: Option<SharedString>, error: Option<SharedString>, control: impl IntoElement, width: Option<f32>, t: &Tokens) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .min_w_0()
        .map(|d| match width {
            Some(w) => d.w(px(w)).flex_none(),
            None => d.w_full(),
        })
        .when_some(label, |d, l| d.child(label_line(l, t)))
        .child(control)
        .children(note_line(help, error, t))
}

// Text input and text area ----------------------------------------------------------------

/// A single-line text input in the design's frame: 30 high, `s1` fill, 1 px `inp` border, radius 7,
/// 12.5 pt text; focused it gets the accent border and a 2 px `acTint` ring; with an error the
/// border is `red`. It wraps the library's `InputState` (create it with `InputState::new(window, cx)`,
/// `.placeholder(..)`, and `.masked(true)` for a secret). Usage:
/// `TextField::new(&state).label("Name").help("Letters and dashes").width(240.)`.
#[derive(IntoElement)]
pub struct TextField {
    state: Entity<InputState>,
    label: Option<SharedString>,
    help: Option<SharedString>,
    error: Option<SharedString>,
    mono: bool,
    disabled: bool,
    width: Option<f32>,
}

impl TextField {
    /// A field over `state`; it fills the width of its parent unless [`TextField::width`] is set.
    pub fn new(state: &Entity<InputState>) -> Self {
        Self { state: state.clone(), label: None, help: None, error: None, mono: false, disabled: false, width: None }
    }
    /// The label above the field (11.5 pt, medium, `mu`).
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// The help line below the field (11 pt, `mu`). Hidden while there is an error.
    pub fn help(mut self, help: impl Into<SharedString>) -> Self {
        self.help = Some(help.into());
        self
    }
    /// Marks the field invalid: red border, and this text in red below it, for example "Required for work".
    pub fn error(mut self, error: impl Into<SharedString>) -> Self {
        self.error = Some(error.into());
        self
    }
    /// Uses the monospace font (12 pt): secrets, paths, commands, addresses.
    pub fn mono(mut self, mono: bool) -> Self {
        self.mono = mono;
        self
    }
    /// Greys the field to 45% and stops editing.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Fixes the width in pt (the sample is 200).
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
}

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let focused = !self.disabled && self.state.focus_handle(cx).contains_focused(window, cx);
        let invalid = self.error.is_some();
        let border = if invalid { t.red } else if focused { t.ac } else { t.inp };
        let mono = self.mono.then(|| mono_font(cx));
        let size = if self.mono { 12. } else { 12.5 };
        let input = Input::new(&self.state)
            .appearance(false)
            .bordered(false)
            .disabled(self.disabled)
            .px(px(0.))
            .py(px(0.))
            .h(px(28.))
            .text_size(px(size))
            .text_color(t.tx)
            .when_some(mono, |i, f| i.font_family(f));
        let frame = div()
            .flex()
            .items_center()
            .h(px(30.))
            .w_full()
            .px(px(9.))
            .rounded(px(7.))
            .border_1()
            .border_color(border)
            .bg(t.s1)
            .when(focused, |d| d.shadow(focus_ring(t)))
            .when(self.disabled, |d| d.opacity(0.45))
            .child(input);
        stacked(self.label, self.help, self.error, frame, self.width, t)
    }
}

/// A multi-line text area in the same frame as [`TextField`] (`s1` fill, `inp` border, radius 7,
/// 12.5 pt, line height 1.5, no resize handle). It wraps the library's `TextareaState`; make it with
/// `TextareaState::new(window, cx)`, and `.auto_grow(min, max)` to let it grow. Usage:
/// `TextArea::new(&state).rows(4).label("Details")`.
#[derive(IntoElement)]
pub struct TextArea {
    state: Entity<TextareaState>,
    label: Option<SharedString>,
    help: Option<SharedString>,
    error: Option<SharedString>,
    mono: bool,
    disabled: bool,
    width: Option<f32>,
    rows: Option<usize>,
}

impl TextArea {
    /// An area over `state`, 3 rows high.
    pub fn new(state: &Entity<TextareaState>) -> Self {
        Self { state: state.clone(), label: None, help: None, error: None, mono: false, disabled: false, width: None, rows: Some(3) }
    }
    /// The label above the area.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// The help line below the area. Hidden while there is an error.
    pub fn help(mut self, help: impl Into<SharedString>) -> Self {
        self.help = Some(help.into());
        self
    }
    /// Marks the area invalid: red border and this text in red below it.
    pub fn error(mut self, error: impl Into<SharedString>) -> Self {
        self.error = Some(error.into());
        self
    }
    /// Uses the monospace font (12 pt): prompts with code, command lists.
    pub fn mono(mut self, mono: bool) -> Self {
        self.mono = mono;
        self
    }
    /// Greys the area to 45% and stops editing.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Fixes the width in pt.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    /// Fixes the height to this many lines (default 3).
    pub fn rows(mut self, rows: usize) -> Self {
        self.rows = Some(rows.max(1));
        self
    }
    /// Takes the height from the state (`auto_grow`) or from the parent (`.h_full()` of a wrapper).
    pub fn fill(mut self) -> Self {
        self.rows = None;
        self
    }
}

/// The height of a text area of `rows` lines: 18.75 pt lines (12.5 x 1.5), 8 pt padding above and
/// below, and the 1 px border.
pub fn text_area_height(rows: usize) -> f32 {
    rows as f32 * 18.75 + 16.0 + 2.0
}

impl RenderOnce for TextArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let focused = !self.disabled && self.state.focus_handle(cx).contains_focused(window, cx);
        let border = if self.error.is_some() { t.red } else if focused { t.ac } else { t.inp };
        let mono = self.mono.then(|| mono_font(cx));
        let area = Textarea::new(&self.state)
            .appearance(false)
            .bordered(false)
            .disabled(self.disabled)
            .text_size(px(if self.mono { 12. } else { 12.5 }))
            .text_color(t.tx)
            .when_some(mono, |a, f| a.font_family(f))
            .when_some(self.rows, |a, rows| a.h(px(text_area_height(rows) - 2.)));
        let frame = div()
            .w_full()
            .rounded(px(7.))
            .border_1()
            .border_color(border)
            .bg(t.s1)
            .overflow_hidden()
            .when(focused, |d| d.shadow(focus_ring(t)))
            .when(self.disabled, |d| d.opacity(0.45))
            .child(area);
        stacked(self.label, self.help, self.error, frame, self.width, t)
    }
}

// Checkbox and switch ---------------------------------------------------------------------

/// The state of a [`Checkbox`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckState {
    /// Empty box.
    Off,
    /// Accent fill with a check.
    On,
    /// Accent fill with a minus: some of the items under it are on.
    Some,
}

impl CheckState {
    /// What a click turns it into: off becomes on, on becomes off, "some" becomes on.
    pub fn toggled(self) -> CheckState {
        if self == CheckState::On { CheckState::Off } else { CheckState::On }
    }
}

/// A 15 x 15 checkbox, radius 4, 1.5 pt border (`ac` when on, `line2` when off), with an optional
/// 12.5 pt label. Usage: `Checkbox::new("staged", CheckState::On).label("Staged").on_click(|new, w, cx| ..)`.
#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    state: CheckState,
    label: Option<SharedString>,
    disabled: bool,
    on_click: Option<ChangeFn<CheckState>>,
}

impl Checkbox {
    /// A checkbox in `state`; `id` must be unique among siblings.
    pub fn new(id: impl Into<ElementId>, state: CheckState) -> Self {
        Self { id: id.into(), state, label: None, disabled: false, on_click: None }
    }
    /// The label to the right (12.5 pt, gap 7); clicking it toggles too.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// Draws the box in the muted colour (the label at 45%) and ignores clicks.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Runs `f` with the state the click asks for; the owner stores it and notifies.
    pub fn on_click(mut self, f: impl Fn(CheckState, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

/// (fill, border, mark) of a checkbox box. A disabled box is not faded (a faded `line2` border or
/// accent fill disappears on the selection tint of a selected row): it is drawn in the muted text
/// colour, which reads on `s1`, `s2` and `sel` in both appearances.
pub fn checkbox_colors(state: CheckState, disabled: bool, t: &Tokens) -> (Option<Hsla>, Hsla, Hsla) {
    let filled = state != CheckState::Off;
    match (filled, disabled) {
        (true, false) => (Some(t.ac), t.ac, t.ac_on),
        (false, false) => (None, t.line2, t.ac_on),
        (true, true) => (Some(t.mu), t.mu, t.ac_on),
        (false, true) => (None, t.mu, t.ac_on),
    }
}

impl RenderOnce for Checkbox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let state = self.state;
        let disabled = self.disabled;
        let (fill, border, mark) = checkbox_colors(state, disabled, t);
        let box_ = border_width(div().flex().flex_none().items_center().justify_center().size(px(15.)).rounded(px(4.)), 1.5)
            .border_color(border)
            .when_some(fill, |d, fill| d.bg(fill))
            .when(state == CheckState::On, |d| d.child(icon("check", 11., mark)))
            .when(state == CheckState::Some, |d| d.child(icon("minus", 11., mark)));
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(7.))
            .text_size(px(12.5))
            .text_color(t.tx)
            .when(!disabled, |d| d.cursor_pointer())
            .child(box_)
            .when_some(self.label, |d, label| d.child(div().when(disabled, |d| d.opacity(0.45)).child(label)))
            .when_some(self.on_click.filter(|_| !disabled), |d, f| d.on_click(move |_, w, cx| f(state.toggled(), w, cx)))
    }
}

/// A switch, 30 x 18 with a 12 pt thumb. On: `ac` track and border with an `acOn` thumb; off: `s3`
/// track, `line2` border and a `mu` thumb. The thumb has at least 3:1 contrast against its track in
/// both states and both appearances (the library's switch does not). Usage:
/// `Switch::new("notify", on).label("A tool needs approval").on_change(|on, w, cx| ..)`.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    on: bool,
    label: Option<SharedString>,
    disabled: bool,
    on_change: Option<ChangeFn<bool>>,
}

impl Switch {
    /// A switch showing `on`; `id` must be unique among siblings.
    pub fn new(id: impl Into<ElementId>, on: bool) -> Self {
        Self { id: id.into(), on, label: None, disabled: false, on_change: None }
    }
    /// The label to the right (12.5 pt, gap 8); clicking it toggles too.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// Greys it to 45% and ignores clicks.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Runs `f` with the value the click asks for; the owner stores it and notifies.
    pub fn on_change(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

/// (track fill, track border, thumb) of a switch.
pub fn switch_colors(on: bool, t: &Tokens) -> (Hsla, Hsla, Hsla) {
    if on { (t.ac, t.ac, t.ac_on) } else { (t.s3, t.line2, t.mu) }
}

impl RenderOnce for Switch {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let on = self.on;
        let (fill, border, thumb) = switch_colors(on, t);
        let track = div()
            .flex()
            .flex_none()
            .items_center()
            .px(px(2.))
            .w(px(30.))
            .h(px(18.))
            .rounded(px(9.))
            .border_1()
            .border_color(border)
            .bg(fill)
            .when(on, |d| d.justify_end())
            .child(div().size(px(12.)).rounded(px(6.)).bg(thumb));
        let disabled = self.disabled;
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.5))
            .text_color(t.tx)
            .when(disabled, |d| d.opacity(0.45))
            .when(!disabled, |d| d.cursor_pointer())
            .child(track)
            .when_some(self.label, |d, label| d.child(label))
            .when_some(self.on_change.filter(|_| !disabled), |d, f| d.on_click(move |_, w, cx| f(!on, w, cx)))
    }
}

// Stepper ---------------------------------------------------------------------------------

/// A stepper, "- value +": 28 high, `s1` fill, `inp` border, radius 7, 24 x 26 buttons, the value in
/// mono 12 in a 40 wide centred cell. Usage:
/// `Stepper::new("limit", 5).range(1, 20).suffix(" %").on_change(|value, w, cx| ..)`.
#[derive(IntoElement)]
pub struct Stepper {
    id: ElementId,
    value: i64,
    min: i64,
    max: i64,
    step: i64,
    suffix: SharedString,
    disabled: bool,
    on_change: Option<ChangeFn<i64>>,
}

impl Stepper {
    /// A stepper showing `value`, range 0 to 999, step 1; `id` must be unique among siblings.
    pub fn new(id: impl Into<ElementId>, value: i64) -> Self {
        Self { id: id.into(), value, min: 0, max: 999, step: 1, suffix: SharedString::default(), disabled: false, on_change: None }
    }
    /// The smallest and largest value; the buttons grey out at the ends.
    pub fn range(mut self, min: i64, max: i64) -> Self {
        self.min = min;
        self.max = max.max(min);
        self
    }
    /// How much a press changes the value (default 1).
    pub fn step(mut self, step: i64) -> Self {
        self.step = step.max(1);
        self
    }
    /// Text after the value, for a unit: " %", " min".
    pub fn suffix(mut self, suffix: impl Into<SharedString>) -> Self {
        self.suffix = suffix.into();
        self
    }
    /// Greys the stepper to 45% and ignores presses.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Runs `f` with the new value, already clamped to the range.
    pub fn on_change(mut self, f: impl Fn(i64, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

/// The value after pressing a stepper button: `value + delta`, kept inside `min..=max`.
pub fn step_value(value: i64, delta: i64, min: i64, max: i64) -> i64 {
    value.saturating_add(delta).clamp(min, max)
}

impl RenderOnce for Stepper {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let (value, min, max, step, disabled) = (self.value, self.min, self.max, self.step, self.disabled);
        let button = |id: &'static str, name: &'static str, glyph: &'static str, delta: i64, at_end: bool| {
            let off = disabled || at_end;
            let on_change = self.on_change.clone();
            div()
                .id((self.id.clone(), id))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(px(24.))
                .h(px(26.))
                .when(off, |d| d.opacity(0.45))
                .when(!off, |d| d.cursor_pointer().hover(move |s| s.bg(t.s2)))
                .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
                .child(icon(glyph, 12., t.mu))
                .when_some(on_change.filter(|_| !off), move |d, f| d.on_click(move |_, w, cx| f(step_value(value, delta, min, max), w, cx)))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(28.))
            .rounded(px(7.))
            .border_1()
            .border_color(t.inp)
            .bg(t.s1)
            .overflow_hidden()
            .child(button("less", "Less", "minus", -step, value <= min))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .min_w(px(40.))
                    .px(px(2.))
                    .font_family(mono_font(cx))
                    .text_size(px(12.))
                    .text_color(t.tx)
                    .whitespace_nowrap()
                    .child(format!("{value}{}", self.suffix)),
            )
            .child(button("more", "More", "plus", step, value >= max))
    }
}

// Menus and select ------------------------------------------------------------------------

/// One entry of a menu: an item, a separator or a section label. Build a list of them and hand it to
/// [`Select::menu`], [`IconMenu::menu`] or [`fill_menu`].
pub enum MenuEntry {
    /// A clickable item.
    Item(MenuOption),
    /// A thin rule between groups.
    Separator,
    /// A small non-clickable heading.
    Label(SharedString),
}

/// A menu item: label, optional icon and key cap, and the destructive and checked looks.
/// Usage: `MenuOption::new("Stop…").icon("circle-stop").key("⇧⌘⌫").destructive().on_click(|_, w, cx| ..)`.
pub struct MenuOption {
    label: SharedString,
    icon: Option<&'static str>,
    key: Option<SharedString>,
    destructive: bool,
    disabled: bool,
    checked: bool,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
}

impl MenuOption {
    /// An item with a label.
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { label: label.into(), icon: None, key: None, destructive: false, disabled: false, checked: false, on_click: None }
    }
    /// A 14 pt Lucide icon before the label.
    pub fn icon(mut self, name: &'static str) -> Self {
        self.icon = Some(name);
        self
    }
    /// The shortcut, shown as a key cap at the right ("⌥⌘P"). Every item that has one shows it.
    pub fn key(mut self, key: impl Into<SharedString>) -> Self {
        self.key = Some(key.into());
        self
    }
    /// Red text: Stop, Remove, Discard. [`fill_menu`] puts a separator before the first one.
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }
    /// Greys the item and ignores clicks.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Marks the current value of a select with a check.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
    /// Runs `f` when the item is chosen.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl MenuEntry {
    /// An item entry.
    pub fn item(item: MenuOption) -> Self {
        MenuEntry::Item(item)
    }
}

/// The library's icon for one of the app's Lucide names.
fn menu_icon(name: &str) -> Icon {
    Icon::empty().path(SharedString::from(format!("icons/{name}.svg")))
}

/// Adds `entries` to a library menu: icons and key caps, destructive items in red and last (a
/// separator is put in front of the first one, and destructive items move behind the others).
pub fn fill_menu(mut menu: PopupMenu, entries: Vec<MenuEntry>, cx: &App) -> PopupMenu {
    let t = tokens(cx);
    let (normal, destructive): (Vec<_>, Vec<_>) = entries.into_iter().partition(|e| !matches!(e, MenuEntry::Item(i) if i.destructive));
    let had_normal = !normal.is_empty();
    let mut ordered = normal;
    if !destructive.is_empty() {
        if had_normal && !matches!(ordered.last(), Some(MenuEntry::Separator)) {
            ordered.push(MenuEntry::Separator);
        }
        ordered.extend(destructive);
    }
    for entry in ordered {
        menu = match entry {
            MenuEntry::Separator => menu.separator(),
            MenuEntry::Label(text) => menu.label(text),
            MenuEntry::Item(item) => {
                let label = item.label.clone();
                let popup = match item.key.clone() {
                    // An item with a key cap draws its own row; red text for a destructive one.
                    Some(key) => {
                        let color = if item.destructive { t.red } else { t.tx };
                        let (tx2, line2, s2, mu) = (color, t.line2, t.s2, t.mu);
                        let name = label.clone();
                        PopupMenuItem::element(move |_, _| {
                            div()
                                .flex()
                                .flex_1()
                                .items_center()
                                .gap(px(8.))
                                .text_color(tx2)
                                .child(div().flex_1().child(name.clone()))
                                .child(
                                    div()
                                        .flex_none()
                                        .px(px(5.))
                                        .h(px(16.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(4.))
                                        .border_1()
                                        .border_color(line2)
                                        .bg(s2)
                                        .text_color(mu)
                                        .text_size(px(10.5))
                                        .child(key.clone()),
                                )
                        })
                        .accessibility_label(label)
                    }
                    None => {
                        let p = PopupMenuItem::new(label);
                        if item.destructive { p.danger() } else { p }
                    }
                };
                let popup = popup.disabled(item.disabled).checked(item.checked);
                let popup = match item.icon {
                    Some(name) => popup.icon(menu_icon(name)),
                    None => popup,
                };
                let popup = match item.on_click {
                    Some(f) => popup.on_click(move |e, w, cx| f(e, w, cx)),
                    None => popup,
                };
                menu.item(popup)
            }
        };
    }
    menu
}

/// The element a menu opens from: a styled div that the library's dropdown can anchor to.
#[derive(IntoElement)]
struct MenuTrigger {
    base: Stateful<Div>,
    selected: bool,
}

impl Styled for MenuTrigger {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for MenuTrigger {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl ParentElement for MenuTrigger {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.base.extend(elements);
    }
}

impl Selectable for MenuTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl DropdownMenu for MenuTrigger {}

impl RenderOnce for MenuTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.base
    }
}

type MenuFn = Rc<dyn Fn() -> Vec<MenuEntry>>;

/// A select: a 30 high button with the current value and a chevron that opens a menu. Fill `s1`,
/// `inp` border (accent while open), radius 7, 12.5 pt. Single-line choices with icons use a button
/// select (segmented look) instead; a select is for a longer list of values. Usage:
/// `Select::new("model", "sonnet").width(150.).menu(|| vec![MenuEntry::item(MenuOption::new("opus").checked(false))])`.
#[derive(IntoElement)]
pub struct Select {
    id: ElementId,
    value: SharedString,
    width: Option<f32>,
    label: Option<SharedString>,
    help: Option<SharedString>,
    error: Option<SharedString>,
    disabled: bool,
    entries: Option<MenuFn>,
    lead: Option<&'static str>,
    compact: bool,
}

impl Select {
    /// A select showing `value` (or a placeholder such as "Choose…"); `id` must be unique among siblings.
    pub fn new(id: impl Into<ElementId>, value: impl Into<SharedString>) -> Self {
        Self { id: id.into(), value: value.into(), width: None, label: None, help: None, error: None, disabled: false, entries: None, lead: None, compact: false }
    }
    /// A Lucide icon before the value (the branch chip's `git-branch`).
    pub fn lead(mut self, icon: &'static str) -> Self {
        self.lead = Some(icon);
        self
    }
    /// 28 high instead of 30, for a chip in the header.
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }
    /// Fixes the width in pt (the sample is 150); the menu is at least as wide.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    /// The label above the select.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// The help line below the select.
    pub fn help(mut self, help: impl Into<SharedString>) -> Self {
        self.help = Some(help.into());
        self
    }
    /// Red border and this text in red below.
    pub fn error(mut self, error: impl Into<SharedString>) -> Self {
        self.error = Some(error.into());
        self
    }
    /// Greys the select to 45% and does not open.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// The entries of the menu, built each time it opens. Mark the current value with `.checked(true)`.
    pub fn menu(mut self, entries: impl Fn() -> Vec<MenuEntry> + 'static) -> Self {
        self.entries = Some(Rc::new(entries));
        self
    }
}

impl RenderOnce for Select {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let min_menu = self.width.unwrap_or(150.).max(150.);
        let base = div()
            .id(self.id.clone())
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(if self.compact { 28. } else { 30. }))
            .pl(px(9.))
            .pr(px(8.))
            .rounded(px(7.))
            .border_1()
            .border_color(if self.error.is_some() { t.red } else { t.inp })
            .bg(t.s1)
            .text_size(px(12.5))
            .text_color(t.tx)
            .map(|d| match self.width {
                Some(w) => d.w(px(w)).flex_none(),
                None => d.w_full(),
            })
            .when(self.disabled, |d| d.opacity(0.45))
            .when(!self.disabled, |d| d.cursor_pointer())
            .when_some(self.lead, |d, name| d.child(icon(name, 14., t.mu)))
            .child(div().flex_1().min_w_0().truncate().child(self.value))
            .child(icon("chevron-down", 13., t.mu));
        let trigger = MenuTrigger { base, selected: false };
        let control: AnyElement = match (self.entries, self.disabled) {
            (Some(entries), false) => trigger
                .dropdown_menu(move |menu, _, cx| fill_menu(menu.min_w(px(min_menu)), entries(), cx))
                .into_any_element(),
            _ => trigger.into_any_element(),
        };
        stacked(self.label, self.help, self.error, control, self.width, t)
    }
}

/// A 28 x 28 icon button that opens a menu (More, row actions). Looks like [`IconBtn`](super::components::IconBtn)
/// and has the same tooltip rule. Usage:
/// `IconMenu::new("row-more", "ellipsis", "More").menu(|| vec![..])`.
#[derive(IntoElement)]
pub struct IconMenu {
    id: ElementId,
    icon: &'static str,
    tip: SharedString,
    secondary: bool,
    entries: Option<MenuFn>,
}

impl IconMenu {
    /// A ghost icon button; `tip` is the tooltip and the accessible name.
    pub fn new(id: impl Into<ElementId>, icon: &'static str, tip: impl Into<SharedString>) -> Self {
        Self { id: id.into(), icon, tip: tip.into(), secondary: false, entries: None }
    }
    /// The secondary fill and border (More next to Send).
    pub fn secondary(mut self) -> Self {
        self.secondary = true;
        self
    }
    /// The entries of the menu, built each time it opens.
    pub fn menu(mut self, entries: impl Fn() -> Vec<MenuEntry> + 'static) -> Self {
        self.entries = Some(Rc::new(entries));
        self
    }
}

impl RenderOnce for IconMenu {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let (fill, border, hover) = if self.secondary { (t.s2, t.line2, t.s3) } else { (hsla(0., 0., 0., 0.), hsla(0., 0., 0., 0.), t.s2) };
        let tip = self.tip;
        let base = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(7.))
            .border_1()
            .border_color(border)
            .bg(fill)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(icon(self.icon, 14., t.mu));
        let trigger = MenuTrigger { base, selected: false };
        match self.entries {
            Some(entries) => trigger.dropdown_menu(move |menu, _, cx| fill_menu(menu.min_w(px(200.)), entries(), cx)).into_any_element(),
            None => trigger.into_any_element(),
        }
    }
}

// Field row -------------------------------------------------------------------------------

/// A labelled setting, as used in Settings and the editors: a label with an optional help line and
/// the control. By default the label block is on the left and the control on the right; `.stacked()`
/// puts the label above the control. Usage:
/// `FieldRow::new("Children one parent may have open").help("Starting more asks you first.").control(Stepper::new("kids", 5))`.
#[derive(IntoElement)]
pub struct FieldRow {
    label: SharedString,
    help: Option<SharedString>,
    error: Option<SharedString>,
    control: Option<AnyElement>,
    stacked: bool,
    divider: bool,
}

impl FieldRow {
    /// A row with a label (12.5 pt, `tx`).
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { label: label.into(), help: None, error: None, control: None, stacked: false, divider: false }
    }
    /// The help line under the label (11.5 pt, `mu`).
    pub fn help(mut self, help: impl Into<SharedString>) -> Self {
        self.help = Some(help.into());
        self
    }
    /// An error line in red under the label; it replaces the help.
    pub fn error(mut self, error: impl Into<SharedString>) -> Self {
        self.error = Some(error.into());
        self
    }
    /// The control: a [`TextField`], [`Select`], [`Switch`], [`Stepper`], a segmented control.
    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }
    /// Label above the control (editors) instead of label left, control right (settings).
    pub fn stacked(mut self) -> Self {
        self.stacked = true;
        self
    }
    /// A 1 px `line` rule under the row, with 10 pt padding above and below.
    pub fn divider(mut self) -> Self {
        self.divider = true;
        self
    }
}

impl RenderOnce for FieldRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let text = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .min_w_0()
            .child(div().text_size(px(if self.stacked { 11.5 } else { 12.5 })).font_weight(if self.stacked { FontWeight::MEDIUM } else { FontWeight::NORMAL }).text_color(if self.stacked { t.mu } else { t.tx }).child(self.label))
            .children(match (self.error, self.help) {
                (Some(error), _) => Some(div().text_size(px(11.5)).line_height(relative(1.4)).text_color(t.red).child(error)),
                (None, Some(help)) => Some(div().text_size(px(11.5)).line_height(relative(1.4)).text_color(t.mu).child(help)),
                _ => None,
            });
        let row = if self.stacked {
            div().flex().flex_col().gap(px(4.)).w_full().child(text).children(self.control)
        } else {
            div().flex().items_center().justify_between().gap(px(16.)).w_full().child(div().flex_1().min_w_0().child(text)).children(self.control.map(|c| div().flex_none().child(c)))
        };
        row.when(self.divider, |d| d.py(px(10.)).border_b_1().border_color(t.line))
    }
}

#[cfg(test)]
mod tests {
    use super::{CheckState, checkbox_colors, step_value, switch_colors, text_area_height};
    use crate::ui::theme::Tokens;
    use gpui_kit::Hsla;

    /// WCAG relative luminance of a colour that sits on an opaque surface.
    fn luminance(color: Hsla) -> f32 {
        let rgb = color.to_rgb();
        let lin = |c: f32| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        0.2126 * lin(rgb.r) + 0.7152 * lin(rgb.g) + 0.0722 * lin(rgb.b)
    }

    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn the_switch_thumb_reads_against_its_track_in_every_state_and_appearance() {
        for dark in [true, false] {
            let t = Tokens::for_mode(dark);
            for on in [true, false] {
                let (track, _, thumb) = switch_colors(on, t);
                let ratio = contrast(track, thumb);
                assert!(ratio >= 3.0, "thumb on track is {ratio:.2}:1 (dark {dark}, on {on})");
            }
        }
    }

    #[test]
    fn a_disabled_checkbox_reads_on_the_selection_tint_in_every_state_and_appearance() {
        for dark in [true, false] {
            let t = Tokens::for_mode(dark);
            for state in [CheckState::Off, CheckState::On, CheckState::Some] {
                let (fill, border, mark) = checkbox_colors(state, true, t);
                let ratio = contrast(border, t.sel);
                assert!(ratio >= 3.0, "border on the selection is {ratio:.2}:1 (dark {dark}, {state:?})");
                if let Some(fill) = fill {
                    let ratio = contrast(mark, fill);
                    assert!(ratio >= 3.0, "mark on fill is {ratio:.2}:1 (dark {dark}, {state:?})");
                }
            }
        }
    }

    #[test]
    fn a_stepper_stays_inside_its_range() {
        assert_eq!(step_value(5, 1, 1, 6), 6);
        assert_eq!(step_value(6, 1, 1, 6), 6);
        assert_eq!(step_value(1, -1, 1, 6), 1);
        assert_eq!(step_value(10, -5, 0, 100), 5);
        assert_eq!(step_value(i64::MAX, 1, 0, 10), 10);
    }

    #[test]
    fn a_checkbox_click_turns_some_into_on() {
        assert_eq!(CheckState::Off.toggled(), CheckState::On);
        assert_eq!(CheckState::On.toggled(), CheckState::Off);
        assert_eq!(CheckState::Some.toggled(), CheckState::On);
    }

    #[test]
    fn text_areas_grow_by_whole_lines() {
        assert!(text_area_height(4) > text_area_height(3));
        assert!((text_area_height(2) - 55.5).abs() < 0.01);
    }
}
