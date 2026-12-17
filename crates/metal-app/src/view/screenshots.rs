//! The Screenshots screen: images the agents hand over for review. The list on the left is grouped by
//! run and agent, the detail on the right shows the image and the review bar. The grouping, the
//! filter and the labels are pure and unit tested.

use std::path::PathBuf;

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol::{Command, Screenshot, ScreenshotDecision, ScreenshotKind, ScreenshotRegion, ScreenshotSource, ScreenshotStatus, TrashKind};

use super::shell::time_label;
use super::{AppView, resume_time, screen_state};
use crate::ui::components::{Btn, BtnKind, BtnSize, IconBtn, Notice, NoticeKind, TagKind, card, empty_state, mono_font, section_label, tag};
use crate::ui::forms::{TextArea, TextField};
use crate::ui::layout::{AreaScreen, HeaderSpec, HeaderTab, declare_header};
use crate::ui::theme::tokens;

/// The status tab of the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScreenshotFilter {
    ToReview,
    Rejected,
    Approved,
    #[default]
    All,
    Trash,
}

/// Which of the two review pages shows the list: real app screenshots or design mockups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewPage {
    Screenshots,
    Designs,
}

impl ReviewPage {
    /// The kind of item the page lists.
    pub fn kind(self) -> ScreenshotKind {
        match self {
            ReviewPage::Screenshots => ScreenshotKind::Screenshot,
            ReviewPage::Designs => ScreenshotKind::Mockup,
        }
    }
    /// The singular noun in the wording of the page.
    pub fn noun(self) -> &'static str {
        match self {
            ReviewPage::Screenshots => "screenshot",
            ReviewPage::Designs => "mockup",
        }
    }
    /// The id prefix of the page's elements, so the two pages never share ids or scroll positions.
    fn key(self) -> &'static str {
        match self {
            ReviewPage::Screenshots => "screenshots",
            ReviewPage::Designs => "designs",
        }
    }
    /// The screens list of the page, as an empty-state icon.
    fn icon(self) -> &'static str {
        match self {
            ReviewPage::Screenshots => "image",
            ReviewPage::Designs => "square-pen",
        }
    }
}

/// The screenshots of one agent in one run, newest first.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentGroup {
    pub agent_id: String,
    pub agent: String,
    pub items: Vec<Screenshot>,
}

/// The screenshots of one run.
#[derive(Clone, Debug, PartialEq)]
pub struct RunGroup {
    pub run_id: String,
    pub agents: Vec<AgentGroup>,
}

fn epoch_of(time: &str) -> i64 {
    resume_time::parse_iso(time).map_or(0, |t| t.epoch)
}

/// How many items of the page wait for a decision.
pub fn pending_count(list: &[Screenshot], page: ReviewPage) -> usize {
    list.iter().filter(|s| s.kind == page.kind() && s.status == ScreenshotStatus::Pending).count()
}

/// The one-line subtitle under the title of the screen.
pub fn review_subtitle(page: ReviewPage, pending: usize) -> String {
    match (page, pending) {
        (_, 0) => "Nothing to review".into(),
        (ReviewPage::Designs, n) => format!("{n} to approve before the work starts"),
        (_, n) => format!("{n} to review"),
    }
}

/// The chosen screenshot while it is still in the list; the selection is cleared when it is gone.
pub fn kept_selection(chosen: Option<&str>, list: &[Screenshot]) -> Option<String> {
    chosen.filter(|id| list.iter().any(|s| s.id == *id)).map(str::to_string)
}

/// The items of the page a tab shows. The Trash tab lists trash entries, not screenshots.
pub fn filtered(list: &[Screenshot], filter: ScreenshotFilter, page: ReviewPage) -> Vec<Screenshot> {
    let want = match filter {
        ScreenshotFilter::ToReview => Some(ScreenshotStatus::Pending),
        ScreenshotFilter::Rejected => Some(ScreenshotStatus::Rejected),
        ScreenshotFilter::Approved => Some(ScreenshotStatus::Approved),
        ScreenshotFilter::All => None,
        ScreenshotFilter::Trash => return Vec::new(),
    };
    list.iter().filter(|s| s.kind == page.kind() && want.is_none_or(|w| s.status == w)).cloned().collect()
}

/// Runs, then agents, then items, each newest first; a run or agent stands where its newest item does.
pub fn grouped(list: &[Screenshot], page: ReviewPage) -> Vec<RunGroup> {
    let mut sorted: Vec<&Screenshot> = list.iter().filter(|s| s.kind == page.kind()).collect();
    sorted.sort_by_key(|s| std::cmp::Reverse(epoch_of(&s.created_at)));
    let mut runs: Vec<RunGroup> = Vec::new();
    for s in sorted {
        let run = match runs.iter().position(|r| r.run_id == s.run_id) {
            Some(i) => i,
            None => {
                runs.push(RunGroup { run_id: s.run_id.clone(), agents: Vec::new() });
                runs.len() - 1
            }
        };
        let agents = &mut runs[run].agents;
        let agent = match agents.iter().position(|a| a.agent_id == s.agent_id) {
            Some(i) => i,
            None => {
                agents.push(AgentGroup { agent_id: s.agent_id.clone(), agent: s.agent.clone(), items: Vec::new() });
                agents.len() - 1
            }
        };
        agents[agent].items.push(s.clone());
    }
    runs
}

/// The id to show when the chosen one is not in the list: the first waiting one, else the first.
pub fn default_selection(list: &[Screenshot], page: ReviewPage) -> Option<String> {
    let order: Vec<&Screenshot> = grouped(list, page).iter().flat_map(|r| r.agents.iter()).flat_map(|a| a.items.iter()).map(|s| list.iter().find(|x| x.id == s.id).unwrap()).collect();
    order.iter().find(|s| s.status == ScreenshotStatus::Pending).or(order.first()).map(|s| s.id.clone())
}

/// The tag word of a screenshot.
pub fn status_label(s: &Screenshot) -> &'static str {
    match s.status {
        ScreenshotStatus::Pending if s.waiting => "Agent waiting",
        ScreenshotStatus::Pending => "To review",
        ScreenshotStatus::Rejected => "Rejected",
        ScreenshotStatus::Approved => "Approved",
        ScreenshotStatus::Skipped => "Skipped",
    }
}

/// "12%, 30%, 40% x 20%: text".
pub fn region_line(r: &ScreenshotRegion) -> String {
    let pct = |v: f64| format!("{}%", (v * 100.0).round() as i64);
    format!("{}, {}, {} x {}: {}", pct(r.x), pct(r.y), pct(r.w), pct(r.h), r.text)
}

/// One region note being drawn: a rectangle as fractions of the image and the input for its comment.
pub struct RegionDraft {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub input: Entity<InputState>,
    _sub: Subscription,
}

/// The rectangle between two window points as fractions (0..1) of the image box `(left, top, width,
/// height)`, always with positive size and clamped to the image. None when the box has no size.
pub fn drag_fractions(start: (f32, f32), end: (f32, f32), bounds: (f32, f32, f32, f32)) -> Option<(f32, f32, f32, f32)> {
    let (left, top, width, height) = bounds;
    if width <= 0. || height <= 0. {
        return None;
    }
    let fx = |x: f32| ((x - left) / width).clamp(0., 1.);
    let fy = |y: f32| ((y - top) / height).clamp(0., 1.);
    let (x0, x1, y0, y1) = (fx(start.0), fx(end.0), fy(start.1), fy(end.1));
    Some((x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs()))
}

/// The side of the box a click without a drag makes, as a fraction of the image.
pub const PIN_SIZE: f32 = 0.06;

/// A finished drag as a region. A click (a drag under 1% of the image on both sides) makes a small
/// box centred on the click, the pin; a thin line along one side makes nothing.
pub fn region_from_drag(start: (f32, f32), end: (f32, f32), bounds: (f32, f32, f32, f32)) -> Option<(f32, f32, f32, f32)> {
    let r = drag_fractions(start, end, bounds)?;
    if r.2 >= 0.01 && r.3 >= 0.01 {
        Some(r)
    } else if r.2 < 0.01 && r.3 < 0.01 {
        let x = (r.0 - PIN_SIZE / 2.).clamp(0., 1. - PIN_SIZE);
        let y = (r.1 - PIN_SIZE / 2.).clamp(0., 1. - PIN_SIZE);
        Some((x, y, PIN_SIZE, PIN_SIZE))
    } else {
        None
    }
}

/// Reject needs a reason: the comment or the text of at least one region.
pub fn can_reject(comment: &str, region_texts: &[String]) -> bool {
    !comment.trim().is_empty() || region_texts.iter().any(|t| !t.trim().is_empty())
}

/// The drag ended: keep the rectangle, or a pin when it was a click.
fn finish_drag(drag: &std::cell::Cell<Option<((f32, f32), (f32, f32))>>, bounds: (f32, f32, f32, f32), end: (f32, f32), view: &Entity<AppView>, cx: &mut App) {
    let Some((start, _)) = drag.take() else { return };
    if let Some(r) = region_from_drag(start, end, bounds) {
        view.update(cx, |this, cx| {
            this.screenshot_regions_new.push(r);
            cx.notify();
        });
    } else {
        view.update(cx, |_, cx| cx.notify());
    }
}

/// A numbered amber rectangle over the image, at fractions of its box.
fn region_box(n: usize, r: (f32, f32, f32, f32), preview: bool, t: &crate::ui::theme::Tokens) -> Div {
    div()
        .absolute()
        .left(relative(r.0))
        .top(relative(r.1))
        .w(relative(r.2))
        .h(relative(r.3))
        .border_2()
        .border_color(t.amb_tx)
        .bg(t.amb_tint)
        .when(!preview, |d| d.child(number_badge(n, t).absolute().top_0().left_0()))
}

fn number_badge(n: usize, t: &crate::ui::theme::Tokens) -> Div {
    div().flex().flex_none().items_center().justify_center().min_w(px(16.)).h(px(16.)).px(px(3.)).rounded(px(4.)).bg(t.amb_tx).text_size(px(10.5)).font_weight(FontWeight::BOLD).text_color(t.s1).child(n.to_string())
}

fn status_kind(s: &Screenshot) -> (TagKind, Option<&'static str>) {
    match s.status {
        ScreenshotStatus::Pending => (TagKind::Amber, None),
        ScreenshotStatus::Rejected => (TagKind::Invalid, None),
        ScreenshotStatus::Approved => (TagKind::Neutral, Some("check")),
        ScreenshotStatus::Skipped => (TagKind::Neutral, None),
    }
}

/// Where the image came from, as words that read after the time.
pub fn source_label(source: ScreenshotSource) -> &'static str {
    match source {
        ScreenshotSource::File => "from a file",
        ScreenshotSource::Url => "from a URL",
        ScreenshotSource::Window => "from a window",
    }
}

/// What the image area shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewMode {
    #[default]
    Single,
    Reference,
    BeforeAfter,
}

/// How before / after is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompareMode {
    #[default]
    SideBySide,
    Slider,
}

/// The chosen mode, or Single when the selected item cannot show it.
pub fn effective_mode(mode: ViewMode, has_reference: bool, has_previous: bool) -> ViewMode {
    match mode {
        ViewMode::Reference if has_reference => ViewMode::Reference,
        ViewMode::BeforeAfter if has_previous => ViewMode::BeforeAfter,
        _ => ViewMode::Single,
    }
}

/// The newest item of the same kind and screen that was made before `s`, in any run.
pub fn previous_of<'a>(all: &'a [Screenshot], s: &Screenshot) -> Option<&'a Screenshot> {
    let at = epoch_of(&s.created_at);
    all.iter().filter(|x| x.id != s.id && x.kind == s.kind && x.screen == s.screen && epoch_of(&x.created_at) < at).max_by_key(|x| epoch_of(&x.created_at))
}

/// The place of `s` among the screenshots of its screen, oldest = 1.
pub fn version_of(all: &[Screenshot], s: &Screenshot) -> usize {
    let at = epoch_of(&s.created_at);
    1 + all.iter().filter(|x| x.id != s.id && x.kind == s.kind && x.screen == s.screen && epoch_of(&x.created_at) < at).count()
}

impl AppView {
    /// The whole list arrived: store it and keep the selection only while it is still listed.
    pub(super) fn set_screenshots(&mut self, list: Vec<Screenshot>, cx: &mut Context<Self>) {
        self.screenshot_selected = kept_selection(self.screenshot_selected.as_deref(), &list);
        self.screenshots = list;
        cx.notify();
    }

    /// The screenshot the detail shows: the chosen one while the tab lists it, else the default.
    pub(super) fn shown_screenshot_id(&self, cx: &mut Context<Self>) -> Option<String> {
        let filter = screen_state::with(cx, |s| s.screenshots_filter);
        let page = self.review_page();
        let list = filtered(&self.screenshots, filter, page);
        kept_selection(self.screenshot_selected.as_deref(), &list).or_else(|| default_selection(&list, page))
    }

    /// The review page on screen: Designs on its route, else Screenshots.
    pub(super) fn review_page(&self) -> ReviewPage {
        if self.route == super::shell::Route::Designs { ReviewPage::Designs } else { ReviewPage::Screenshots }
    }

    /// Makes the comment box and empties it when another screenshot is shown. Needs a window, so it
    /// runs at the start of `render`.
    pub(super) fn sync_screenshot_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.screenshot_note.is_none() {
            let input = cx.new(|cx| TextareaState::new(window, cx).placeholder("What should change?"));
            self.screenshot_note_sub = Some(cx.subscribe(&input, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }));
            self.screenshot_note = Some(input);
        }
        let shown = self.shown_screenshot_id(cx);
        if shown != self.screenshot_regions_for || self.screenshot_note_clear {
            self.screenshot_regions_for = shown.clone();
            self.screenshot_regions.clear();
            self.screenshot_regions_new.clear();
            screen_state::with(cx, |s| s.screenshots_drag.set(None));
        }
        for (x, y, w, h) in std::mem::take(&mut self.screenshot_regions_new) {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("What is wrong here?"));
            let sub = cx.subscribe(&input, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            });
            input.update(cx, |i, cx| i.focus(window, cx));
            self.screenshot_regions.push(RegionDraft { x, y, w, h, input, _sub: sub });
        }
        if shown != self.screenshot_note_for || self.screenshot_note_clear {
            self.screenshot_note_for = shown;
            self.screenshot_note_clear = false;
            if let Some(input) = &self.screenshot_note {
                input.update(cx, |input, cx| input.set_value("", window, cx));
            }
        }
    }

    pub(super) fn send_screenshot(&mut self, id: String, command: Command, cx: &mut Context<Self>) {
        match self.request(command) {
            Some(request) => {
                self.screenshot_pending.insert(request, id);
                self.screenshot_error = None;
            }
            None => self.screenshot_error = Some("The sidecar is not running.".into()),
        }
        cx.notify();
    }

    pub(super) fn review_screenshot(&mut self, id: String, decision: ScreenshotDecision, cx: &mut Context<Self>) {
        if self.screenshot_pending.values().any(|v| *v == id) {
            return;
        }
        let Some(input) = self.screenshot_note.clone() else { return };
        let note = input.read(cx).value().trim().to_string();
        let texts: Vec<String> = self.screenshot_regions.iter().map(|r| r.input.read(cx).value().trim().to_string()).collect();
        if decision == ScreenshotDecision::Reject && !can_reject(&note, &texts) {
            return;
        }
        let regions = self.screenshot_regions.iter().zip(texts).map(|(r, text)| ScreenshotRegion { x: r.x as f64, y: r.y as f64, w: r.w as f64, h: r.h as f64, text }).collect();
        self.send_screenshot(id.clone(), Command::ScreenshotReview { id, decision, note: (!note.is_empty()).then_some(note), regions }, cx);
    }

    /// The Screenshots page.
    pub(super) fn render_screenshots(&self, cx: &mut Context<AppView>) -> AnyElement {
        self.render_review(ReviewPage::Screenshots, Vec::new(), cx)
    }

    /// A review page: the list, the detail and the status tabs, for real screenshots or mockups.
    /// `actions` are extra buttons of the header.
    pub(super) fn render_review(&self, page: ReviewPage, actions: Vec<AnyElement>, cx: &mut Context<AppView>) -> AnyElement {
        let filter = screen_state::with(cx, |s| s.screenshots_filter);
        let noun = page.noun();
        let designs = page == ReviewPage::Designs;
        // Trash entries do not say what kind they were, so only the Screenshots page lists them.
        let trash: Vec<metal_protocol::TrashItem> = if designs { Vec::new() } else { self.memory_trash().iter().filter(|t| t.kind == TrashKind::Screenshot).cloned().collect() };
        let filter = if designs && filter == ScreenshotFilter::Trash { ScreenshotFilter::All } else { filter };
        let count = |f| filtered(&self.screenshots, f, page).len();
        let tab = |id: &'static str, label: &'static str, f: ScreenshotFilter, n: usize, cx: &mut Context<AppView>| {
            HeaderTab::new(id, label, filter == f).count(n).on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                screen_state::with(cx, |s| s.screenshots_filter = f);
                cx.notify();
            }))
        };
        let mut spec = HeaderSpec::new()
            .tab(tab("shots-tab-review", "To review", ScreenshotFilter::ToReview, count(ScreenshotFilter::ToReview), cx))
            .tab(tab("shots-tab-rejected", "Rejected", ScreenshotFilter::Rejected, count(ScreenshotFilter::Rejected), cx))
            .tab(tab("shots-tab-approved", "Approved", ScreenshotFilter::Approved, count(ScreenshotFilter::Approved), cx))
            .tab(tab("shots-tab-all", "All", ScreenshotFilter::All, count(ScreenshotFilter::All), cx));
        if !designs {
            spec = spec.tab(tab("shots-tab-trash", "Trash", ScreenshotFilter::Trash, trash.len(), cx));
        }
        for action in actions {
            spec = spec.action(action);
        }
        declare_header(cx, spec);

        let centred = |content: AnyElement| div().flex().flex_1().size_full().items_center().justify_center().p(px(24.)).child(content).into_any_element();
        if !self.screenshots.iter().any(|s| s.kind == page.kind()) && trash.is_empty() {
            let (title, text) = if designs {
                let waiting = self.memory_tasks().iter().any(|t| t.design == metal_protocol::TaskDesign::Required);
                ("No mockups yet".to_string(), if waiting { "A Designer is working on mockups for the tasks that wait for design." } else { "The Designer puts mockups here for you to approve before the work starts." })
            } else {
                ("No screenshots yet".to_string(), "Agents put screenshots here for you to approve.")
            };
            return centred(empty_state(page.icon(), title, text, None, cx).into_any_element());
        }
        let now = resume_time::now_epoch();
        let list = filtered(&self.screenshots, filter, page);
        let shown = self.shown_screenshot_id(cx);
        let selected = shown.as_deref().and_then(|id| list.iter().find(|s| s.id == id));
        let (list_pane, detail): (AnyElement, AnyElement) = if filter == ScreenshotFilter::Trash {
            (
                self.render_screenshot_trash(&trash, now, cx),
                centred(empty_state("trash-2", "Trash", "Restore a screenshot to put it back in the list.", None, cx).into_any_element()),
            )
        } else if list.is_empty() {
            return centred(empty_state(page.icon(), "Nothing here", format!("No {noun}s with this status."), None, cx).into_any_element());
        } else {
            let detail = match selected {
                Some(s) => self.render_screenshot_detail(s, now, page, cx),
                None => centred(empty_state(page.icon(), format!("Pick a {noun}"), "Select one in the list.", None, cx).into_any_element()),
            };
            (self.render_screenshot_list(&list, shown.as_deref(), now, page, cx), detail)
        };
        let key = shown.clone().unwrap_or_default();
        div()
            .id(page.key())
            .relative()
            .flex()
            .flex_1()
            .size_full()
            .child(AreaScreen::new(page.key()).scrolls(&self.scrolls, page.key()).pane_scroll(&self.scrolls, "detail", format!("{}/detail/{key}", page.key())).list(300., list_pane).detail(detail))
            .into_any_element()
    }

    fn render_screenshot_list(&self, list: &[Screenshot], selected: Option<&str>, now: i64, page: ReviewPage, cx: &mut Context<AppView>) -> AnyElement {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let mut col = div().flex().flex_col().gap(px(2.)).p(px(10.));
        let mut ix = 0usize;
        for run in grouped(list, page) {
            col = col.child(div().px(px(6.)).pt(px(8.)).pb(px(2.)).child(section_label(&run.run_id, cx)));
            for agent in run.agents {
                col = col.child(div().px(px(6.)).pt(px(4.)).text_size(px(11.5)).text_color(t.tx2).child(agent.agent.clone()));
                for s in agent.items {
                    let is_selected = selected == Some(s.id.as_str());
                    let id = s.id.clone();
                    let (kind, glyph) = status_kind(&s);
                    col = col.child(
                        div()
                            .id(("screenshot-row", ix))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .px(px(10.))
                            .py(px(9.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(if is_selected { t.ac_line } else { gpui::transparent_black() })
                            .bg(if is_selected { t.sel } else { gpui::transparent_black() })
                            .cursor_pointer()
                            .when(!is_selected, |d| d.hover(move |s| s.bg(t.s2)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.screenshot_selected = Some(id.clone());
                                cx.notify();
                            }))
                            .child(div().size(px(44.)).flex_none().rounded(px(8.)).overflow_hidden().bg(t.s2).child(img(PathBuf::from(&s.path)).size_full().object_fit(ObjectFit::Cover)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(3.))
                                    .child(div().truncate().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(s.title.clone()))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .child(div().truncate().font_family(mono.clone()).text_size(px(11.)).text_color(t.mu).child(s.screen.clone()))
                                            .when(previous_of(&self.screenshots, &s).is_some(), |d| d.child(div().flex_none().text_size(px(10.5)).text_color(t.mu).child(format!("v{}", version_of(&self.screenshots, &s))))),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .child(tag(if s.status == ScreenshotStatus::Pending && s.waiting { "Agent waiting" } else { status_label(&s) }, kind, glyph, cx))
                                            .child(div().truncate().text_size(px(11.)).text_color(t.tx2).child(time_label(&s.created_at, now).unwrap_or_default())),
                                    ),
                            ),
                    );
                    ix += 1;
                }
            }
        }
        col.into_any_element()
    }

    fn render_screenshot_trash(&self, trash: &[metal_protocol::TrashItem], now: i64, cx: &mut Context<AppView>) -> AnyElement {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let rows: Vec<AnyElement> = trash
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                let id = item.id.clone();
                div()
                    .id(("screenshot-trash-row", ix))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .px(px(10.))
                    .py(px(9.))
                    .rounded(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().flex_1().min_w_0().truncate().font_family(mono.clone()).text_size(px(11.5)).text_color(t.tx).child(format!("Screenshot {}", item.path)))
                            .child(Btn::new(("screenshot-restore", ix), "Restore").size(BtnSize::Small).icon("undo-2").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.restore_trash(vec![id.clone()], cx)))),
                    )
                    .child(div().text_size(px(11.5)).text_color(t.tx2).child(format!("Deleted {} by {}", time_label(&item.deleted_at, now).unwrap_or_default(), item.by)))
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(10.))
            .children(rows)
            .when(trash.is_empty(), |d| d.child(div().px(px(6.)).py(px(8.)).text_size(px(11.5)).text_color(t.mu).child("The trash has no screenshots.")))
            .into_any_element()
    }

    fn render_screenshot_detail(&self, s: &Screenshot, now: i64, page: ReviewPage, cx: &mut Context<AppView>) -> AnyElement {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let actual = screen_state::with(cx, |st| st.screenshots_actual);
        let (kind, glyph) = status_kind(s);
        let path = PathBuf::from(&s.path);
        let busy = self.screenshot_pending.values().any(|v| *v == s.id);
        let (delete_id, delete_key) = (s.id.clone(), s.id.clone());
        let mut meta = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.))
            .text_color(t.tx2)
            .child(div().font_family(mono.clone()).text_color(t.mu).child(s.screen.clone()))
            .child(s.agent.clone())
            .child(time_label(&s.created_at, now).unwrap_or_default())
            .child(source_label(s.source));
        if s.width > 0 && s.height > 0 {
            meta = meta.child(format!("{} x {}", s.width, s.height));
        }
        meta = meta.child(tag(status_label(s), kind, glyph, cx));

        let sized = s.width > 0 && s.height > 0;
        let mark = screen_state::with(cx, |st| st.screenshots_mark);
        let previous = previous_of(&self.screenshots, s);
        let (mode, compare) = screen_state::with(cx, |st| (st.screenshots_mode, st.screenshots_compare));
        let mode = effective_mode(mode, s.reference_path.is_some(), previous.is_some());
        let box_style = |d: Div| d.rounded(px(8.)).border_1().border_color(t.line).bg(t.s2).overflow_hidden();
        // An image fitted to the width of its box, keeping the aspect ratio.
        let fitted = |path: &str, w: u32, h: u32| -> AnyElement {
            let d = div().w_full();
            let d = if w > 0 && h > 0 { d.aspect_ratio(w as f32 / h as f32) } else { d.h(px(240.)) };
            d.child(img(PathBuf::from(path)).size_full().object_fit(ObjectFit::Contain)).into_any_element()
        };
        let caption = |text: String| div().text_size(px(11.5)).text_color(t.tx2).child(text);
        let column = |cap: String, path: &str, w: u32, h: u32| div().flex().flex_col().flex_1().min_w_0().gap(px(4.)).child(caption(cap)).child(box_style(div()).child(fitted(path, w, h)));
        let image: AnyElement = match (mode, previous) {
            (ViewMode::Reference, _) => {
                let reference = s.reference_path.clone().unwrap_or_default();
                div().flex().gap(px(12.)).child(column("Reference".into(), &reference, s.width, s.height)).child(column(format!("This {}", page.noun()), &s.path, s.width, s.height)).into_any_element()
            }
            (ViewMode::BeforeAfter, Some(before)) if compare == CompareMode::SideBySide => {
                let cap = format!("Before \u{00b7} {} \u{00b7} {}", time_label(&before.created_at, now).unwrap_or_default(), status_label(before));
                div().flex().gap(px(12.)).child(column(cap, &before.path, before.width, before.height)).child(column("After".into(), &s.path, s.width, s.height)).into_any_element()
            }
            (ViewMode::BeforeAfter, Some(before)) => {
                let cell = screen_state::with(cx, |st| st.screenshots_slider_box.clone());
                let (_, measured) = cell.get();
                let box_w = if measured > 0. { measured } else { 600. };
                let frac = self.screenshot_slider.clamp(0., 1.);
                let at = move |x: f32, cell: &std::rc::Rc<std::cell::Cell<(f32, f32)>>| {
                    let (origin, width) = cell.get();
                    if width > 0. { Some(((x - origin) / width).clamp(0., 1.)) } else { None }
                };
                let (down_cell, move_cell, measure) = (cell.clone(), cell.clone(), cell.clone());
                let ratio = if sized { s.width as f32 / s.height as f32 } else { 1.6 };
                let sizer = canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let now = (f32::from(bounds.origin.x), f32::from(bounds.size.width));
                        if measure.get() != now {
                            measure.set(now);
                            window.request_animation_frame();
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full();
                let slider = box_style(div())
                    .id("screenshot-slider")
                    .relative()
                    .w_full()
                    .aspect_ratio(ratio)
                    .cursor_col_resize()
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        if let Some(f) = at(f32::from(ev.position.x), &down_cell) {
                            this.screenshot_slider = f;
                            cx.notify();
                        }
                    }))
                    .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                        if ev.pressed_button == Some(MouseButton::Left) {
                            if let Some(f) = at(f32::from(ev.position.x), &move_cell) {
                                this.screenshot_slider = f;
                                cx.notify();
                            }
                        }
                    }))
                    .child(div().size_full().child(img(path.clone()).size_full().object_fit(ObjectFit::Contain)))
                    .child(sizer)
                    .child(div().absolute().top_0().left_0().h_full().w(px(frac * box_w)).overflow_hidden().child(div().w(px(box_w)).h_full().child(img(PathBuf::from(&before.path)).size_full().object_fit(ObjectFit::Contain))))
                    .child(div().absolute().top_0().h_full().left(px(frac * box_w - 1.)).w(px(2.)).bg(t.ac_line))
                    .child(div().absolute().top_1_2().left(px(frac * box_w - 9.)).size(px(18.)).rounded_full().bg(t.ac_line).border_2().border_color(t.s2));
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(div().flex().justify_between().child(caption("Before".into())).child(caption("After".into())))
                    .child(slider)
                    .into_any_element()
            }
            _ if actual && sized => {
                let handle = self.scrolls.handle(format!("screenshots/actual/{}", s.id));
                box_style(div())
                    .id("screenshot-actual")
                    .w_full()
                    .max_h(px(560.))
                    .overflow_scroll()
                    .track_scroll(&handle)
                    .child(div().w(px(s.width as f32)).h(px(s.height as f32)).flex_none().child(img(path.clone()).size_full()))
                    .into_any_element()
            }
            _ if sized => {
                let pending = s.status == ScreenshotStatus::Pending;
                let marking = pending && mark;
                let (box_cell, drag_cell) = screen_state::with(cx, |st| (st.screenshots_image_box.clone(), st.screenshots_drag.clone()));
                let rects: Vec<(f32, f32, f32, f32)> = if pending {
                    self.screenshot_regions.iter().map(|r| (r.x, r.y, r.w, r.h)).chain(self.screenshot_regions_new.iter().copied()).collect()
                } else {
                    s.regions.iter().map(|r| (r.x as f32, r.y as f32, r.w as f32, r.h as f32)).collect()
                };
                let preview = if marking { drag_cell.get().and_then(|(a, b)| drag_fractions(a, b, box_cell.get())) } else { None };
                let view = cx.entity();
                let (measure, drag_paint) = (box_cell.clone(), drag_cell.clone());
                let sizer = canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let now = (f32::from(bounds.origin.x), f32::from(bounds.origin.y), f32::from(bounds.size.width), f32::from(bounds.size.height));
                        if measure.get() != now {
                            measure.set(now);
                            window.request_animation_frame();
                        }
                        if drag_paint.get().is_some() {
                            let (drag, cell, mv) = (drag_paint.clone(), measure.clone(), view.clone());
                            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                                let Some((start, _)) = drag.get() else { return };
                                if !phase.capture() {
                                    return;
                                }
                                let at = (f32::from(ev.position.x), f32::from(ev.position.y));
                                if ev.pressed_button == Some(MouseButton::Left) {
                                    drag.set(Some((start, at)));
                                    window.refresh();
                                } else {
                                    finish_drag(&drag, cell.get(), at, &mv, cx);
                                }
                            });
                            let (drag, cell, view) = (drag_paint.clone(), measure.clone(), view.clone());
                            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                                if phase.capture() && ev.button == MouseButton::Left {
                                    finish_drag(&drag, cell.get(), (f32::from(ev.position.x), f32::from(ev.position.y)), &view, cx);
                                }
                            });
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full();
                let down_cell = drag_cell.clone();
                let inner = div()
                    .relative()
                    .w_full()
                    .aspect_ratio(s.width as f32 / s.height as f32)
                    .child(img(path.clone()).size_full().object_fit(ObjectFit::Contain))
                    .child(sizer)
                    .children(rects.iter().enumerate().map(|(i, r)| region_box(i + 1, *r, false, &t)))
                    .children(preview.map(|r| region_box(0, r, true, &t)))
                    .when(marking, |d| {
                        d.cursor_crosshair().on_mouse_down(MouseButton::Left, cx.listener(move |_, ev: &MouseDownEvent, _, cx| {
                            let p = (f32::from(ev.position.x), f32::from(ev.position.y));
                            down_cell.set(Some((p, p)));
                            cx.notify();
                        }))
                    });
                box_style(div()).child(inner).into_any_element()
            }
            _ => box_style(div()).child(div().w_full().h(px(480.)).child(img(path.clone()).w_full().h_full().object_fit(ObjectFit::Contain))).into_any_element(),
        };
        let actual = actual && mode == ViewMode::Single;
        let can_mark = s.status == ScreenshotStatus::Pending && mode == ViewMode::Single;
        let marking = can_mark && mark && !actual && sized;
        let (open, reveal) = (path.clone(), path.clone());
        let mode_btn = |id: &'static str, label: &'static str, m: ViewMode, cx: &mut Context<AppView>| {
            Btn::new(id, label).kind(if mode == m { BtnKind::Outline } else { BtnKind::Ghost }).size(BtnSize::Small).on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                screen_state::with(cx, |st| st.screenshots_mode = m);
                cx.notify();
            }))
        };
        let compare_btn = |id: &'static str, label: &'static str, m: CompareMode, cx: &mut Context<AppView>| {
            Btn::new(id, label).kind(if compare == m { BtnKind::Outline } else { BtnKind::Ghost }).size(BtnSize::Small).on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                screen_state::with(cx, |st| st.screenshots_compare = m);
                cx.notify();
            }))
        };
        let tools = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .when(s.reference_path.is_some() || previous.is_some(), |d| {
                d.child(mode_btn("screenshot-mode-single", "Single", ViewMode::Single, cx))
                    .when(s.reference_path.is_some(), |d| d.child(mode_btn("screenshot-mode-reference", "Reference", ViewMode::Reference, cx)))
                    .when(previous.is_some(), |d| d.child(mode_btn("screenshot-mode-compare", "Before / after", ViewMode::BeforeAfter, cx)))
                    .child(div().w(px(1.)).h(px(16.)).bg(t.line))
            })
            .when(mode == ViewMode::BeforeAfter, |d| d.child(compare_btn("screenshot-compare-side", "Side by side", CompareMode::SideBySide, cx)).child(compare_btn("screenshot-compare-slider", "Slider", CompareMode::Slider, cx)).child(div().w(px(1.)).h(px(16.)).bg(t.line)))
            .child(Btn::new("screenshot-fit", "Fit").kind(if actual { BtnKind::Ghost } else { BtnKind::Outline }).size(BtnSize::Small).on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                screen_state::with(cx, |st| st.screenshots_actual = false);
                cx.notify();
            })))
            .when(mode == ViewMode::Single, |d| {
                d.child(Btn::new("screenshot-actual-size", "Actual size").kind(if actual { BtnKind::Outline } else { BtnKind::Ghost }).size(BtnSize::Small).on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                    screen_state::with(cx, |st| st.screenshots_actual = true);
                    cx.notify();
                })))
            })
            .when(can_mark, |d| {
                d.child(div().w(px(1.)).h(px(16.)).bg(t.line))
                    .child(Btn::new("screenshot-mark", "Mark regions").icon("scan").kind(if marking { BtnKind::Outline } else { BtnKind::Ghost }).size(BtnSize::Small).disabled(actual || !sized).on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                        screen_state::with(cx, |st| st.screenshots_mark = !st.screenshots_mark);
                        cx.notify();
                    })))
                    .when(marking && self.screenshot_regions.is_empty() && self.screenshot_regions_new.is_empty(), |d| d.child(div().text_size(px(11.5)).text_color(t.mu).child("Drag on the image to mark a region.")))
            })
            .child(div().flex_1())
            .when_some(s.html_path.clone().filter(|_| page == ReviewPage::Designs), |d, html| d.child(self.design_open_html(html)))
            .child(Btn::new("screenshot-open", "Open").kind(BtnKind::Ghost).size(BtnSize::Small).on_click(move |_, _, cx| cx.open_with_system(&open)))
            .child(Btn::new("screenshot-reveal", "Reveal").kind(BtnKind::Ghost).size(BtnSize::Small).on_click(move |_, _, cx| cx.reveal_path(&reveal)));

        let bar: AnyElement = if s.status == ScreenshotStatus::Pending {
            let comment = self.screenshot_note.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default();
            let texts: Vec<String> = self.screenshot_regions.iter().map(|r| r.input.read(cx).value().to_string()).collect();
            let empty = !can_reject(&comment, &texts);
            let region_rows: Vec<AnyElement> = self
                .screenshot_regions
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(number_badge(i + 1, &t))
                        .child(div().flex_1().min_w_0().child(TextField::new(&r.input)))
                        .child(IconBtn::new(("screenshot-region-remove", i), "x", "Remove region").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if i < this.screenshot_regions.len() {
                                this.screenshot_regions.remove(i);
                            }
                            cx.notify();
                        })))
                        .into_any_element()
                })
                .collect();
            let (approve_id, reject_id) = (s.id.clone(), s.id.clone());
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .when(s.waiting, |d| d.child(div().text_size(px(12.)).text_color(t.amb_tx).child("The agent is waiting for your verdict.")))
                .when(!region_rows.is_empty(), |d| d.child(div().flex().flex_col().gap(px(6.)).children(region_rows)))
                .when_some(self.screenshot_note.as_ref(), |d, input| d.child(TextArea::new(input).rows(2)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(Btn::new("screenshot-approve", "Approve").kind(BtnKind::NeedsYou).icon("check").disabled(busy).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.review_screenshot(approve_id.clone(), ScreenshotDecision::Approve, cx))))
                        .child(Btn::new("screenshot-reject", "Reject").kind(BtnKind::Outline).icon("x").disabled(busy || empty).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.review_screenshot(reject_id.clone(), ScreenshotDecision::Reject, cx)))),
                )
                .into_any_element()
        } else {
            let word = if s.status == ScreenshotStatus::Approved { "Approved" } else { "Rejected" };
            let when = s.decided_at.as_deref().and_then(|d| time_label(d, now)).unwrap_or_default();
            card(cx)
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(div().flex().items_baseline().gap(px(8.)).child(div().text_size(px(13.)).font_weight(FontWeight::BOLD).text_color(t.tx).child(word)).child(div().text_size(px(11.5)).text_color(t.mu).child(when)))
                .when(!s.verdict_note.trim().is_empty(), |d| d.child(div().text_size(px(12.5)).line_height(relative(1.5)).text_color(t.tx2).child(s.verdict_note.clone())))
                .children(s.regions.iter().enumerate().map(|(i, r)| div().font_family(mono.clone()).text_size(px(11.5)).text_color(t.tx2).child(format!("{}. {}", i + 1, region_line(r)))))
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(18.))
            .pb(px(24.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().text_size(px(20.)).font_weight(FontWeight::BOLD).text_color(t.tx).child(s.title.clone()))
                    .child(IconBtn::new("screenshot-delete", "trash-2", "Move to trash").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.send_screenshot(delete_key.clone(), Command::ScreenshotDelete { id: delete_id.clone() }, cx)))),
            )
            .child(meta)
            .when(page == ReviewPage::Designs, |d| d.child(self.design_header_extras(s, cx)))
            .when(!s.note.trim().is_empty(), |d| d.child(div().text_size(px(12.5)).line_height(relative(1.5)).text_color(t.tx2).child(s.note.clone())))
            .child(tools)
            .child(image)
            .when_some(self.screenshot_error.clone(), |d, e| d.child(Notice::new("screenshot-error", NoticeKind::Error, e)))
            .child(bar)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{PIN_SIZE, ReviewPage, ScreenshotFilter, ViewMode, can_reject, default_selection, region_from_drag, effective_mode, filtered, grouped, kept_selection, pending_count, previous_of, region_line, review_subtitle, source_label, status_label, version_of};
    use metal_protocol::{Screenshot, ScreenshotKind, ScreenshotRegion, ScreenshotSource, ScreenshotStatus};

    fn shot(id: &str, status: ScreenshotStatus) -> Screenshot {
        Screenshot {
            id: id.into(),
            run_id: "run-1".into(),
            agent_id: "a1".into(),
            agent: "Dev".into(),
            screen: "home".into(),
            title: "Home".into(),
            note: String::new(),
            path: "/tmp/x.png".into(),
            reference_path: None,
            width: 0,
            height: 0,
            source: ScreenshotSource::File,
            status,
            verdict_note: String::new(),
            regions: vec![],
            waiting: false,
            created_at: "2026-12-07T14:00:00.000+01:00".into(),
            decided_at: None,
            kind: ScreenshotKind::Screenshot,
            html_path: None,
            task_ids: vec![],
        }
    }

    fn mock(id: &str, status: ScreenshotStatus) -> Screenshot {
        let mut s = shot(id, status);
        s.kind = ScreenshotKind::Mockup;
        s
    }

    #[test]
    fn only_pending_ones_are_counted() {
        let list = [shot("a", ScreenshotStatus::Pending), shot("b", ScreenshotStatus::Approved), shot("c", ScreenshotStatus::Rejected), shot("d", ScreenshotStatus::Pending)];
        assert_eq!(pending_count(&list, ReviewPage::Screenshots), 2);
        assert_eq!(pending_count(&[], ReviewPage::Screenshots), 0);
        // Mockups count on their own page only.
        let mixed = [shot("a", ScreenshotStatus::Pending), mock("m", ScreenshotStatus::Pending), mock("n", ScreenshotStatus::Approved)];
        assert_eq!(pending_count(&mixed, ReviewPage::Screenshots), 1);
        assert_eq!(pending_count(&mixed, ReviewPage::Designs), 1);
    }

    #[test]
    fn the_subtitle_says_how_many_wait() {
        assert_eq!(review_subtitle(ReviewPage::Screenshots, 0), "Nothing to review");
        assert_eq!(review_subtitle(ReviewPage::Screenshots, 3), "3 to review");
        assert_eq!(review_subtitle(ReviewPage::Designs, 2), "2 to approve before the work starts");
    }

    #[test]
    fn the_selection_goes_when_the_screenshot_leaves_the_list() {
        let list = [shot("a", ScreenshotStatus::Pending), shot("b", ScreenshotStatus::Approved)];
        assert_eq!(kept_selection(Some("b"), &list).as_deref(), Some("b"));
        assert_eq!(kept_selection(Some("gone"), &list), None);
        assert_eq!(kept_selection(None, &list), None);
    }

    fn at(id: &str, run: &str, agent: &str, status: ScreenshotStatus, time: &str) -> Screenshot {
        let mut s = shot(id, status);
        s.run_id = run.into();
        s.agent_id = agent.into();
        s.agent = agent.into();
        s.created_at = format!("2026-12-07T{time}:00.000+01:00");
        s
    }

    #[test]
    fn grouping_puts_the_newest_run_agent_and_item_first() {
        let list = [
            at("a", "r1", "x", ScreenshotStatus::Approved, "09:00"),
            at("b", "r2", "y", ScreenshotStatus::Pending, "10:00"),
            at("c", "r1", "z", ScreenshotStatus::Pending, "11:00"),
            at("d", "r1", "x", ScreenshotStatus::Pending, "09:30"),
        ];
        let groups = grouped(&list, ReviewPage::Screenshots);
        assert_eq!(groups.iter().map(|g| g.run_id.as_str()).collect::<Vec<_>>(), ["r1", "r2"]);
        assert_eq!(groups[0].agents.iter().map(|a| a.agent_id.as_str()).collect::<Vec<_>>(), ["z", "x"]);
        assert_eq!(groups[0].agents[1].items.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["d", "a"]);
    }

    #[test]
    fn filters_count_by_status() {
        let list = [shot("a", ScreenshotStatus::Pending), shot("b", ScreenshotStatus::Approved), shot("c", ScreenshotStatus::Rejected), shot("d", ScreenshotStatus::Pending)];
        assert_eq!(filtered(&list, ScreenshotFilter::ToReview, ReviewPage::Screenshots).len(), 2);
        assert_eq!(filtered(&list, ScreenshotFilter::Rejected, ReviewPage::Screenshots).len(), 1);
        assert_eq!(filtered(&list, ScreenshotFilter::Approved, ReviewPage::Screenshots).len(), 1);
        assert_eq!(filtered(&list, ScreenshotFilter::All, ReviewPage::Screenshots).len(), 4);
        assert_eq!(filtered(&list, ScreenshotFilter::Trash, ReviewPage::Screenshots).len(), 0);
    }

    #[test]
    fn the_default_selection_prefers_a_pending_one() {
        let list = [at("a", "r", "x", ScreenshotStatus::Approved, "11:00"), at("b", "r", "x", ScreenshotStatus::Pending, "09:00")];
        assert_eq!(default_selection(&list, ReviewPage::Screenshots).as_deref(), Some("b"));
        assert_eq!(default_selection(&list[..1], ReviewPage::Screenshots).as_deref(), Some("a"));
        assert_eq!(default_selection(&[], ReviewPage::Screenshots), None);
    }

    #[test]
    fn each_page_lists_only_its_kind() {
        let list = [shot("a", ScreenshotStatus::Pending), mock("m", ScreenshotStatus::Pending), mock("n", ScreenshotStatus::Approved)];
        let ids = |p| filtered(&list, ScreenshotFilter::All, p).iter().map(|s| s.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(ReviewPage::Screenshots), ["a"]);
        assert_eq!(ids(ReviewPage::Designs), ["m", "n"]);
        assert_eq!(filtered(&list, ScreenshotFilter::ToReview, ReviewPage::Designs).len(), 1);
        let groups = grouped(&list, ReviewPage::Designs);
        assert_eq!(groups[0].agents[0].items.len(), 2);
    }

    #[test]
    fn the_default_selection_is_of_the_pages_kind() {
        let list = [at("a", "r", "x", ScreenshotStatus::Pending, "11:00"), {
            let mut m = at("m", "r", "x", ScreenshotStatus::Approved, "09:00");
            m.kind = ScreenshotKind::Mockup;
            m
        }];
        assert_eq!(default_selection(&list, ReviewPage::Screenshots).as_deref(), Some("a"));
        assert_eq!(default_selection(&list, ReviewPage::Designs).as_deref(), Some("m"));
        assert_eq!(default_selection(&list[..1], ReviewPage::Designs), None);
    }

    #[test]
    fn versions_are_counted_within_one_kind() {
        let a = at("a", "r1", "x", ScreenshotStatus::Approved, "09:00");
        let mut m = at("m", "r1", "x", ScreenshotStatus::Approved, "10:00");
        m.kind = ScreenshotKind::Mockup;
        let b = at("b", "r2", "x", ScreenshotStatus::Pending, "11:00");
        let list = [a.clone(), m.clone(), b.clone()];
        assert_eq!((version_of(&list, &a), version_of(&list, &m), version_of(&list, &b)), (1, 1, 2));
        assert_eq!(previous_of(&list, &b).map(|s| s.id.as_str()), Some("a"));
        assert_eq!(previous_of(&list, &m), None);
    }

    #[test]
    fn labels_and_regions() {
        let mut s = shot("a", ScreenshotStatus::Pending);
        assert_eq!(status_label(&s), "To review");
        s.waiting = true;
        assert_eq!(status_label(&s), "Agent waiting");
        let r = ScreenshotRegion { x: 0.1, y: 0.25, w: 0.5, h: 0.2, text: "too tight".into() };
        assert_eq!(region_line(&r), "10%, 25%, 50% x 20%: too tight");
    }

    #[test]
    fn the_source_reads_as_words() {
        assert_eq!(source_label(ScreenshotSource::Url), "from a URL");
        assert_eq!(source_label(ScreenshotSource::File), "from a file");
        assert_eq!(source_label(ScreenshotSource::Window), "from a window");
    }

    #[test]
    fn an_unavailable_mode_falls_back_to_single() {
        assert_eq!(effective_mode(ViewMode::Reference, true, false), ViewMode::Reference);
        assert_eq!(effective_mode(ViewMode::Reference, false, true), ViewMode::Single);
        assert_eq!(effective_mode(ViewMode::BeforeAfter, false, true), ViewMode::BeforeAfter);
        assert_eq!(effective_mode(ViewMode::BeforeAfter, true, false), ViewMode::Single);
        assert_eq!(effective_mode(ViewMode::Single, true, true), ViewMode::Single);
    }

    #[test]
    fn the_previous_version_is_the_newest_older_one_of_the_same_screen() {
        let a = at("a", "r1", "x", ScreenshotStatus::Approved, "09:00");
        let b = at("b", "r2", "y", ScreenshotStatus::Approved, "10:00");
        let mut other = at("o", "r2", "y", ScreenshotStatus::Approved, "10:30");
        other.screen = "other".into();
        let c = at("c", "r3", "x", ScreenshotStatus::Pending, "11:00");
        let list = [a.clone(), b.clone(), other, c.clone()];
        assert_eq!(previous_of(&list, &c).map(|s| s.id.as_str()), Some("b"));
        assert_eq!(previous_of(&list, &b).map(|s| s.id.as_str()), Some("a"));
        assert_eq!(previous_of(&list, &a), None);
        assert_eq!((version_of(&list, &a), version_of(&list, &b), version_of(&list, &c)), (1, 2, 3));
    }

    const BOX: (f32, f32, f32, f32) = (100., 50., 400., 200.);

    #[test]
    fn a_drag_becomes_fractions_of_the_image() {
        assert_eq!(region_from_drag((200., 100.), (300., 150.), BOX), Some((0.25, 0.25, 0.25, 0.25)));
        assert_eq!(region_from_drag((300., 150.), (200., 100.), BOX), Some((0.25, 0.25, 0.25, 0.25)));
    }

    #[test]
    fn a_drag_past_the_edges_is_clamped() {
        assert_eq!(region_from_drag((300., 150.), (900., 900.), BOX), Some((0.5, 0.5, 0.5, 0.5)));
        assert_eq!(region_from_drag((0., 0.), (300., 150.), BOX), Some((0.0, 0.0, 0.5, 0.5)));
    }

    #[test]
    fn a_click_makes_a_pin_centred_on_it() {
        let (x, y, w, h) = region_from_drag((300., 150.), (301., 150.), BOX).unwrap();
        assert_eq!((w, h), (PIN_SIZE, PIN_SIZE));
        assert!((x - (0.5 - PIN_SIZE / 2.)).abs() < 0.01 && (y - (0.5 - PIN_SIZE / 2.)).abs() < 0.01);
    }

    #[test]
    fn a_pin_near_an_edge_stays_inside_the_image() {
        assert_eq!(region_from_drag((100., 50.), (100., 50.), BOX), Some((0.0, 0.0, PIN_SIZE, PIN_SIZE)));
        let (x, y, w, h) = region_from_drag((500., 250.), (500., 250.), BOX).unwrap();
        assert!((x + w - 1.0).abs() < 1e-6 && (y + h - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_thin_line_or_an_empty_box_gives_nothing() {
        assert_eq!(region_from_drag((200., 100.), (300., 101.), BOX), None);
        assert_eq!(region_from_drag((0., 0.), (50., 50.), (0., 0., 0., 0.)), None);
        assert_eq!(region_from_drag((0., 0.), (50., 50.), (0., 0., 100., 0.)), None);
    }

    #[test]
    fn reject_needs_a_comment_or_a_region_text() {
        assert!(!can_reject("  ", &[]));
        assert!(!can_reject("", &["".into(), " ".into()]));
        assert!(can_reject("no", &[]));
        assert!(can_reject("", &["".into(), "too tight".into()]));
    }
}
