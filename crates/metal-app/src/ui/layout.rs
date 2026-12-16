//! Layout helpers for the area screens (screens.md 1.5, 1.11): the list / detail / aside scaffold
//! with its narrow rule, the pane header, and the way a screen hands its header tabs and actions
//! to the 54 pt header drawn by `view/chrome.rs`.
//!
//! A screen builds its content and puts it into an [`AreaScreen`]; it never touches the shell.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::components::{seg_group, seg_item};
use super::theme::tokens;
use crate::view::scroll::ScrollStore;

type ClickFn = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Below this window width (in pt) the sidebar is a strip, the run panel is a sheet and the first
/// pane of a list / detail screen folds into a picker (build.md, screens.md 1.11).
pub const NARROW_BELOW: f32 = 1180.0;

/// True when a window of `window_width` pt uses the narrow layouts. Pass the window width, not the
/// width of the centre column.
pub fn is_narrow(window_width: f32) -> bool {
    window_width < NARROW_BELOW
}

/// The aside widths the design uses run from 320 to 400; anything outside is brought inside.
pub fn aside_width(width: f32) -> f32 {
    width.clamp(320.0, 400.0)
}

/// Which panes an [`AreaScreen`] shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanePlan {
    /// The fixed-width list pane at the left.
    pub list: bool,
    /// The picker above the detail pane that replaces the list pane.
    pub picker: bool,
    /// The aside at the right.
    pub aside: bool,
}

/// What to show given what the screen supplied. Narrow folds the list into the picker; a screen
/// without a picker loses its list pane when narrow.
pub fn pane_plan(narrow: bool, has_list: bool, has_picker: bool, has_aside: bool) -> PanePlan {
    PanePlan { list: has_list && !narrow, picker: has_list && narrow && has_picker, aside: has_aside }
}

/// The scaffold of a list / detail screen: a list pane of fixed width, a detail pane that takes the
/// rest, and an optional aside of 320 to 400 pt. Each pane scrolls on its own. Below 1180 pt of
/// window width the list pane is replaced by the `picker` row above the detail pane. Fill the
/// parent: put it directly in the screen's body. Usage:
/// `AreaScreen::new("notes").narrow(is_narrow(w)).list(260., list).picker(select).detail(note).aside(330., history)`.
#[derive(IntoElement)]
pub struct AreaScreen {
    id: ElementId,
    list: Option<(f32, AnyElement)>,
    detail: Option<AnyElement>,
    aside: Option<(f32, AnyElement)>,
    picker: Option<AnyElement>,
    narrow: bool,
    /// Scroll handles of the list, detail and aside panes, when the screen keeps their offsets.
    handles: [Option<ScrollHandle>; 3],
}

impl AreaScreen {
    /// An empty scaffold; `id` must be unique among siblings (the panes derive their ids from it).
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self { id: id.into(), list: None, detail: None, aside: None, picker: None, narrow: false, handles: [None, None, None] }
    }
    /// Keeps each pane's scroll offset in the store, under `<key>/<pane>`.
    pub fn scrolls(mut self, store: &ScrollStore, key: &str) -> Self {
        self.handles = [store.handle(format!("{key}/list")), store.handle(format!("{key}/detail")), store.handle(format!("{key}/aside"))].map(Some);
        self
    }
    /// Overrides the scroll key of one pane (`"list"`, `"detail"` or `"aside"`), for content that changes with a selection.
    pub fn pane_scroll(mut self, store: &ScrollStore, pane: &str, key: impl Into<SharedString>) -> Self {
        let ix = match pane { "list" => 0, "detail" => 1, _ => 2 };
        self.handles[ix] = Some(store.handle(key));
        self
    }
    /// Sets the narrow mode, from [`is_narrow`] of the window width.
    pub fn narrow(mut self, narrow: bool) -> Self {
        self.narrow = narrow;
        self
    }
    /// The first pane, `width` pt wide (the design uses 240 to 270), `line` rule on its right edge.
    /// Padding is the content's own.
    pub fn list(mut self, width: f32, content: impl IntoElement) -> Self {
        self.list = Some((width, content.into_any_element()));
        self
    }
    /// What stands in for the list when narrow: a 30 high select or similar. It sits in a row with
    /// padding 10 14 above the detail pane.
    pub fn picker(mut self, picker: impl IntoElement) -> Self {
        self.picker = Some(picker.into_any_element());
        self
    }
    /// The main pane; it takes the remaining width. Padding is the content's own.
    pub fn detail(mut self, content: impl IntoElement) -> Self {
        self.detail = Some(content.into_any_element());
        self
    }
    /// The aside, `width` pt wide (clamped to 320 to 400), on the panel colour with a `line` rule on
    /// its left edge.
    pub fn aside(mut self, width: f32, content: impl IntoElement) -> Self {
        self.aside = Some((aside_width(width), content.into_any_element()));
        self
    }
}

impl RenderOnce for AreaScreen {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let plan = pane_plan(self.narrow, self.list.is_some(), self.picker.is_some(), self.aside.is_some());
        let id = self.id;
        // A scrolling pane: its content keeps its natural height, the pane scrolls.
        let handles = self.handles;
        let scroller = |pane: &'static str, content: AnyElement| {
            let ix = match pane { "list" => 0, "detail" => 1, _ => 2 };
            let d = div().id((id.clone(), pane)).flex().flex_col().flex_1().min_h_0().w_full().overflow_y_scroll();
            let d = match &handles[ix] { Some(h) => d.track_scroll(h), None => d };
            d.child(div().flex_none().w_full().child(content))
        };
        let mut row = div().id(id.clone()).flex().flex_1().min_w_0().min_h_0().size_full();
        if plan.list {
            if let Some((width, content)) = self.list {
                row = row.child(div().flex().flex_col().flex_none().w(px(width)).h_full().border_r_1().border_color(t.line).child(scroller("list", content)));
            }
        }
        let mut detail = div().flex().flex_col().flex_1().min_w_0().h_full();
        if plan.picker {
            if let Some(picker) = self.picker {
                detail = detail.child(div().flex().flex_none().items_center().px(px(14.)).py(px(10.)).border_b_1().border_color(t.line).child(picker));
            }
        }
        if let Some(content) = self.detail {
            detail = detail.child(scroller("detail", content));
        }
        row = row.child(detail);
        if plan.aside {
            if let Some((width, content)) = self.aside {
                row = row.child(div().flex().flex_col().flex_none().w(px(width)).h_full().bg(t.side).border_l_1().border_color(t.line).child(scroller("aside", content)));
            }
        }
        row
    }
}

/// The header of a pane: a title (12.5 pt, semibold), an optional count in mono, and actions at the
/// right, 38 high with a `line` rule under it. Usage:
/// `PaneHeader::new("Newest first").count("12").action(IconBtn::new("add", "plus", "New note"))`.
#[derive(IntoElement)]
pub struct PaneHeader {
    title: SharedString,
    count: Option<SharedString>,
    actions: Vec<AnyElement>,
}

impl PaneHeader {
    /// A header with a title.
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self { title: title.into(), count: None, actions: Vec::new() }
    }
    /// A count after the title (mono 11, faint).
    pub fn count(mut self, count: impl Into<SharedString>) -> Self {
        self.count = Some(count.into());
        self
    }
    /// An action at the right: an icon button, a small button, a menu.
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }
}

impl RenderOnce for PaneHeader {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(38.))
            .px(px(14.))
            .border_b_1()
            .border_color(t.line)
            .child(div().min_w_0().truncate().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(self.title))
            .when_some(self.count, |d, count| d.child(div().flex_none().font_family(super::components::mono_font(cx)).text_size(px(11.)).text_color(t.fa).child(count)))
            .child(div().flex_1())
            .children(self.actions)
    }
}

// Header tabs and actions -----------------------------------------------------------------

/// One tab of a screen's header: an option of the segmented control after the title.
pub struct HeaderTab {
    id: ElementId,
    label: SharedString,
    selected: bool,
    on_click: Option<ClickFn>,
}

impl HeaderTab {
    /// A tab; with a count the label reads "Waiting 4". `id` must be unique among the tabs.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, selected: bool) -> Self {
        Self { id: id.into(), label: label.into(), selected, on_click: None }
    }
    /// Appends a count to the label ("Library 6").
    pub fn count(mut self, count: impl std::fmt::Display) -> Self {
        self.label = SharedString::from(format!("{} {count}", self.label));
        self
    }
    /// Runs `f` when the tab is pressed.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

/// What a screen puts into the 54 pt header besides the icon tile, title and subtitle that
/// `view/chrome.rs` draws from the route: a segmented control of tabs, then the actions (filter,
/// primary button, icon buttons), in that order from left to right after the title.
///
/// A screen declares it while it renders its body, with [`declare_header`]; the shell draws the header
/// right after the body and picks the declaration up with [`take_header`]. A declaration lasts one
/// frame, so a screen that has none this frame (or another screen) shows no extras. Usage:
/// `declare_header(cx, HeaderSpec::new().tab(HeaderTab::new("wf-lib", "Library", true).count(6)).action(Btn::new("new", "New workflow").kind(BtnKind::Primary)))`.
///
/// A screen that is a page of its own (a workflow run, an editor) also names itself: `.title(..)` and
/// `.subtitle(..)` replace what the route would say, `.title_badge(..)` puts a tag after the title,
/// and `.back("Back", handler)` shows a 28 pt Back button before the tile. Usage:
/// `HeaderSpec::new().back("Back", on_back).title("release-check #3").subtitle("Started by you at 21:30").title_badge(tag("Running", ..))`.
#[derive(Default)]
pub struct HeaderSpec {
    tabs: Vec<HeaderTab>,
    actions: Vec<AnyElement>,
    title: Option<SharedString>,
    subtitle: Option<SharedString>,
    badge: Option<AnyElement>,
    back: Option<(SharedString, ClickFn)>,
}

/// What a screen says about the header's own text: the part [`HeaderSpec::take_page`] hands over.
pub struct HeaderPage {
    /// Replaces the title of the route.
    pub title: Option<SharedString>,
    /// Replaces the subtitle of the route.
    pub subtitle: Option<SharedString>,
    /// Drawn right after the title.
    pub badge: Option<AnyElement>,
    /// The tooltip of the Back button and what it does; the button is drawn before the tile.
    pub back: Option<(SharedString, ClickFn)>,
}

impl HeaderSpec {
    /// An empty declaration.
    pub fn new() -> Self {
        Self::default()
    }
    /// Adds a tab to the segmented control.
    pub fn tab(mut self, tab: HeaderTab) -> Self {
        self.tabs.push(tab);
        self
    }
    /// Adds an action after the tabs.
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }
    /// Replaces the title the route would show.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }
    /// Replaces the subtitle the route would show.
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }
    /// A tag or glyph right after the title (the status of a run).
    pub fn title_badge(mut self, badge: impl IntoElement) -> Self {
        self.badge = Some(badge.into_any_element());
        self
    }
    /// Shows a Back button (arrow-left, 28 pt, `tooltip` as its label) before the tile.
    pub fn back(mut self, tooltip: impl Into<SharedString>, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.back = Some((tooltip.into(), Rc::new(on_click)));
        self
    }
    /// Takes the title, subtitle, badge and Back button out; the tabs and actions stay.
    pub fn take_page(&mut self) -> HeaderPage {
        HeaderPage { title: self.title.take(), subtitle: self.subtitle.take(), badge: self.badge.take(), back: self.back.take() }
    }
    /// The elements to append to the header row: the segmented control (if any tabs), then the actions.
    pub fn into_elements(self, cx: &App) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if !self.tabs.is_empty() {
            let items = self
                .tabs
                .into_iter()
                .map(|tab| {
                    let item = seg_item(tab.id, tab.label.to_string(), tab.selected, false, cx);
                    match tab.on_click {
                        Some(f) => item.on_click(move |e, w, cx| f(e, w, cx)).into_any_element(),
                        None => item.into_any_element(),
                    }
                })
                .collect();
            out.push(seg_group(items, cx).into_any_element());
        }
        out.extend(self.actions);
        out
    }
}

/// The declaration of the frame being drawn.
#[derive(Default)]
struct DeclaredHeader(Option<HeaderSpec>);

impl Global for DeclaredHeader {}

/// Declares the header tabs and actions of the screen being rendered (see [`HeaderSpec`]). Call it
/// from the screen's render function; the last call of a frame wins.
pub fn declare_header(cx: &mut App, spec: HeaderSpec) {
    cx.default_global::<DeclaredHeader>().0 = Some(spec);
}

/// Takes the declaration of this frame, leaving none. Used by the shell's header, once per frame.
pub fn take_header(cx: &mut App) -> Option<HeaderSpec> {
    cx.default_global::<DeclaredHeader>().0.take()
}

#[cfg(test)]
mod tests {
    use super::{NARROW_BELOW, PanePlan, aside_width, is_narrow, pane_plan};

    #[test]
    fn narrow_starts_below_1180() {
        assert!(is_narrow(1000.0));
        assert!(is_narrow(1179.9));
        assert!(!is_narrow(NARROW_BELOW));
        assert!(!is_narrow(1360.0));
    }

    #[test]
    fn narrow_folds_the_list_into_the_picker_and_keeps_the_aside() {
        assert_eq!(pane_plan(false, true, true, true), PanePlan { list: true, picker: false, aside: true });
        assert_eq!(pane_plan(true, true, true, true), PanePlan { list: false, picker: true, aside: true });
        // No picker supplied: the list is dropped, nothing stands in for it.
        assert_eq!(pane_plan(true, true, false, false), PanePlan { list: false, picker: false, aside: false });
        // No list at all: no picker either.
        assert_eq!(pane_plan(true, false, true, false), PanePlan { list: false, picker: false, aside: false });
    }

    #[test]
    fn asides_stay_between_320_and_400() {
        assert_eq!(aside_width(250.0), 320.0);
        assert_eq!(aside_width(360.0), 360.0);
        assert_eq!(aside_width(520.0), 400.0);
    }
}
