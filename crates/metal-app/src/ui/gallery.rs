//! The gallery window behind `METAL_GALLERY=1`: every token, status glyph, icon and component in
//! the current appearance, for checking against the SysTokens and SysComponents artboards.

use std::collections::HashSet;

use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::{ActiveTheme as _, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::charts::*;
use super::components::*;
use super::data::*;
use super::feedback::*;
use super::forms::*;
use super::layout::*;
use super::glyph::{Status, glyph, glyph_for, glyph_tip, status_label};
use super::motion::{self, Arrivals, spec};
use super::icons::{icon, icon_names};
use super::theme::{Tokens, tokens};
use crate::view::sync_appearance;

/// True when `METAL_GALLERY=1`: the app then opens the gallery instead of project windows.
pub fn requested() -> bool {
    std::env::var("METAL_GALLERY").is_ok_and(|v| v.trim() == "1")
}

/// Opens the gallery window.
pub fn open(cx: &mut App) {
    let mut titlebar = TitleBar::window_options().titlebar;
    if let Some(titlebar) = titlebar.as_mut() {
        titlebar.title = Some("Metal gallery".into());
    }
    let bounds = Bounds::centered(None, size(px(1360.), px(860.)), cx);
    let options = WindowOptions { titlebar, window_bounds: Some(WindowBounds::Windowed(bounds)), ..TitleBar::window_options() };
    if let Err(error) = open_window(options, cx, |window, cx| cx.new(|cx| Gallery::new(window, cx))) {
        eprintln!("metal: could not open the gallery: {error}");
    }
}

struct Gallery {
    segment: usize,
    tab: usize,
    scope: SaveScope,
    dismissed: bool,
    /// The popover confirmation of the Feedback section is open.
    popover: bool,
    name: Entity<InputState>,
    wrong: Entity<InputState>,
    secret: Entity<InputState>,
    notes: Entity<TextareaState>,
    checks: [CheckState; 3],
    switches: [bool; 2],
    stepper: i64,
    model: usize,
    narrow: bool,
    folds: HashSet<FoldKey>,
    log: NoticeLog,
    /// The Motion section: what each button has set.
    m: MotionDemo,
    _subs: Vec<Subscription>,
}

/// State of the Motion section.
struct MotionDemo {
    panel_open: bool,
    cards: Vec<u32>,
    next_card: u32,
    /// Cards that were resolved and are collapsing: id and the time they started (ms on the motion clock).
    leaving: Vec<(u32, f64)>,
    status: usize,
    figure: u64,
    bar: f32,
    bars: Vec<f32>,
    modal: bool,
    notices: Vec<u32>,
    waiting: bool,
    zoom: usize,
}

impl MotionDemo {
    fn new() -> Self {
        Self { panel_open: true, cards: vec![1, 2], next_card: 3, leaving: Vec::new(), status: 3, figure: 1_710_000, bar: 0.62, bars: vec![0.3, 0.7, 0.5, 0.9, 0.4], modal: false, notices: vec![1], waiting: false, zoom: 2 }
    }
}

impl Gallery {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subs = vec![cx.observe_window_appearance(window, |_, window, cx| sync_appearance(Some(window), cx))];
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("name-with-dashes").default_value("release-check"));
        let wrong = cx.new(|cx| InputState::new(window, cx).placeholder("Paste token"));
        let secret = cx.new(|cx| InputState::new(window, cx).masked(true).default_value("hunter2hunter2"));
        let notes = cx.new(|cx| TextareaState::new(window, cx).placeholder("Details, if the title is not enough").default_value("Header names, the 429 body, per-key vs per-IP.\nRetry-After on 429"));
        let mut log = NoticeLog::new();
        log.push(NoticeKind::Info, None, "Restoring opens this version in the editor. Nothing is saved until you press Save.");
        Self {
            segment: 0,
            tab: 0,
            scope: SaveScope::Project,
            dismissed: false,
            popover: false,
            name,
            wrong,
            secret,
            notes,
            checks: [CheckState::On, CheckState::Off, CheckState::Some],
            switches: [true, false],
            stepper: 5,
            model: 0,
            narrow: false,
            folds: HashSet::new(),
            log,
            m: MotionDemo::new(),
            _subs: subs,
        }
    }
}

impl Gallery {
    /// The Motion section: one small stage per row of the motion table, each with a button that triggers it.
    fn motion(&mut self, view: &Entity<Gallery>, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let now = motion::now_ms(cx);
        let stage = |title: &str, note: &str| -> Div {
            div().flex().flex_col().gap(px(8.)).w(px(330.)).p(px(12.)).rounded(px(10.)).border_1().border_color(t.line).bg(t.s1).child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(title.to_string())).child(div().text_size(px(11.)).text_color(t.mu).child(note.to_string()))
        };
        let set = |view: &Entity<Gallery>, f: fn(&mut Gallery)| {
            let view = view.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| view.update(cx, |g, cx| { f(g); cx.notify(); })
        };

        // Panel collapse and expand: the width eases, the content fades.
        let width = motion::animated(window, cx, "g-panel", if self.m.panel_open { 200. } else { 0. }, spec::PANEL);
        let panel = stage("Panel collapse / expand (200 ms)", "Width eases; the content fades out first, then in.")
            .child(Btn::new("m-panel", if self.m.panel_open { "Collapse" } else { "Expand" }).size(BtnSize::Small).on_click(set(view, |g| g.m.panel_open = !g.m.panel_open)))
            .child(div().flex().h(px(54.)).child(div().w(px(width)).h_full().overflow_hidden().rounded(px(8.)).bg(t.side).border_1().border_color(t.line).child(div().w(px(200.)).p(px(10.)).opacity(motion::panel_fade(width / 200.)).text_size(px(12.)).child("Sidebar content")))
                .child(div().flex_1().h_full().rounded(px(8.)).bg(t.bg).border_1().border_color(t.line).p(px(10.)).text_size(px(12.)).text_color(t.mu).child("Centre")));

        // New waiting item and item resolved.
        self.m.leaving.retain(|(_, start)| now - start < f64::from(spec::RESOLVE.ms));
        let arrivals = Arrivals::begin(window, cx, "g-cards");
        let mut cards: Vec<AnyElement> = Vec::new();
        for id in self.m.cards.clone() {
            let phase = arrivals.phase(window, cx, &id.to_string(), spec::CARD_IN);
            let card = div().px(px(10.)).py(px(8.)).rounded(px(8.)).border_1().border_color(t.amb_line).bg(t.amb_tint).text_size(px(12.)).child(format!("Developer #{id} \u{b7} approval"));
            cards.push(motion::enter(div().child(card), phase, motion::CARD_SLIDE).into_any_element());
        }
        for (id, start) in self.m.leaving.clone() {
            let p = spec::RESOLVE.curve.sample(((now - start) / f64::from(spec::RESOLVE.ms)).clamp(0., 1.) as f32);
            let card = div().px(px(10.)).py(px(8.)).rounded(px(8.)).border_1().border_color(t.amb_line).bg(t.amb_tint).text_size(px(12.)).child(format!("Developer #{id} \u{b7} approval"));
            cards.push(div().overflow_hidden().h(px(34. * (1. - p))).opacity(1. - p).child(card).into_any_element());
        }
        motion::Frames::while_moving(!self.m.leaving.is_empty(), window);
        let items = stage("New waiting item / item resolved", "A card slides down 8 pt and fades in (220 ms); a resolved card collapses and fades (200 ms).")
            .child(wrap().child(Btn::new("m-add", "New item").size(BtnSize::Small).on_click(set(view, |g| { let id = g.m.next_card; g.m.next_card += 1; g.m.cards.push(id); })))
                .child(Btn::new("m-resolve", "Resolve first").size(BtnSize::Small).on_click({ let view = view.clone(); move |_, _, cx| view.update(cx, |g, cx| { if !g.m.cards.is_empty() { let id = g.m.cards.remove(0); let start = motion::now_ms(cx); g.m.leaving.push((id, start)); } cx.notify(); }) })))
            .child(div().flex().flex_col().gap(px(6.)).children(cards));

        // Status change and the needs-you ring.
        let status = Status::ALL[self.m.status % Status::ALL.len()];
        let chip = div().flex().items_center().justify_center().size(px(28.)).rounded_full().bg(t.amb).text_color(t.on_amb).font_weight(FontWeight::EXTRA_BOLD).child("3");
        let ring = if self.m.waiting { motion::breathing(chip.relative(), 28., t.amb, cx) } else { div().flex().items_center().justify_center().size(px(28.)).rounded_full().bg(t.s3).text_color(t.mu).child("0").into_any_element() };
        let status_stage = stage("Status change (160 ms) and the needs-you ring (2400 ms loop)", "The glyph cross-fades and scales 0.85 to 1. The ring grows 0 to 4 pt while it fades; it is the only loop and stops with the last item.")
            .child(wrap().child(Btn::new("m-status", "Next status").size(BtnSize::Small).on_click(set(view, |g| g.m.status = (g.m.status + 1) % Status::ALL.len())))
                .child(Btn::new("m-waiting", if self.m.waiting { "Nothing waits" } else { "Something waits" }).size(BtnSize::Small).on_click(set(view, |g| g.m.waiting = !g.m.waiting))))
            .child(wrap().gap(px(20.)).child(glyph_for("g-status-glyph", status, 28.)).child(div().text_size(px(12.)).child(status.label())).child(div().p(px(6.)).child(ring)));

        // Live figure, bar and chart.
        let figure = stage("Live figure (400 ms), bar (300 ms), chart", "The number counts to its value (at most 4 updates a second); the fill and the bars ease.")
            .child(wrap().child(Btn::new("m-figure", "Add tokens").size(BtnSize::Small).on_click(set(view, |g| { g.m.figure += 640_000; g.m.bar = (g.m.bar + 0.23) % 1.0; g.m.bars.rotate_left(1); g.m.bars[4] = (g.m.bars[4] + 0.37) % 1.0; })))
                .child(Btn::new("m-fig-reset", "Reset").size(BtnSize::Small).kind(BtnKind::Ghost).on_click(set(view, |g| { g.m.figure = 1_710_000; g.m.bar = 0.62; g.m.bars = vec![0.3, 0.7, 0.5, 0.9, 0.4]; }))))
            .child(div().font_family(mono.clone()).text_size(px(19.)).child(Counted::new("g-figure", self.m.figure as f64, |v| crate::view::figures::tokens_short(v.round() as u64))))
            .child(progress_id("g-meter", "personal", self.m.bar, format!("{:.0}%", self.m.bar * 100.), t.ac, cx))
            .child(BarChart::new(vec!["a", "b", "c", "d", "e"], vec![ChartSeries::new("tokens", self.m.bars.iter().map(|v| v * 100.).collect()).slot(0)]).height(70.).y_max(100.).legend(false).id("g-chart"));

        // Notices.
        let notice_stage = {
            let mut s = stage("Notices (180 ms in, 200 ms out)", "A notice fades in from 4 pt below; Dismiss fades it out before it goes.")
                .child(Btn::new("m-notice", "Add notice").size(BtnSize::Small).on_click(set(view, |g| { let n = g.m.notices.last().copied().unwrap_or(0) + 1; g.m.notices.push(n); })));
            for n in self.m.notices.clone() {
                let v = view.clone();
                s = s.child(Notice::new(SharedString::from(format!("g-notice-{n}")), NoticeKind::Info, format!("Notice {n}: restoring opens this version in the editor.")).on_dismiss(move |_, _, cx| v.update(cx, |g, cx| { g.m.notices.retain(|x| *x != n); cx.notify(); })));
            }
            s
        };

        // Dialog.
        let dialog = stage("Dialog / palette open (160 ms)", "The overlay fades to 60 %, the dialog fades in and rises (the library cannot scale elements).")
            .child(Btn::new("m-dialog", "Open dialog").size(BtnSize::Small).on_click(set(view, |g| g.m.modal = true)))
            .child(div().relative().h(px(120.)).overflow_hidden().rounded(px(8.)).bg(t.bg).border_1().border_color(t.line).children(self.m.modal.then(|| {
                let v = view.clone();
                let v2 = view.clone();
                modal("g-motion-modal", div().w(px(260.)).p(px(14.)).rounded(px(12.)).bg(t.s1).border_1().border_color(t.line2).text_size(px(12.5)).child("A dialog").child(div().mt(px(8.)).child(Btn::new("m-close", "Close").size(BtnSize::Small).on_click(move |_, _, cx| v.update(cx, |g, cx| { g.m.modal = false; cx.notify(); })))), move |_, _, cx| v2.update(cx, |g, cx| { g.m.modal = false; cx.notify(); }), cx)
            })));

        // Graph zoom.
        let zooms = [0.5f32, 0.8, 1.0, 1.25, 1.5];
        let z = motion::animated(window, cx, "g-zoom", zooms[self.m.zoom % zooms.len()], spec::ZOOM);
        let zoom = stage("Graph zoom (160 ms)", "The diagram eases between the zoom steps.")
            .child(wrap().child(Btn::new("m-zoom", "Next zoom").size(BtnSize::Small).on_click(set(view, |g| g.m.zoom = (g.m.zoom + 1) % 5))).child(div().font_family(mono).text_size(px(11.5)).child(format!("{:.0}%", z * 100.))))
            .child(div().h(px(80.)).overflow_hidden().child(div().flex().gap(px(8. * z)).children((0..3).map(|i| div().w(px(70. * z)).h(px(40. * z)).rounded(px(8. * z)).border_1().border_color(t.line2).bg(t.s2).text_size(px(10. * z)).child(format!("Node {i}"))))));

        wrap().items_start().gap(px(14.)).child(panel).child(items).child(status_stage).child(figure).child(notice_stage).child(dialog).child(zoom)
    }
}

const MODELS: [&str; 3] = ["sonnet", "opus", "haiku"];

/// A unified diff with a long unchanged run on each side of the change, to show folding.
fn sample_diff() -> Vec<DiffHunk> {
    let mut text = String::from("@@ -14,21 +14,22 @@ pub fn router\n");
    for i in 0..8 {
        text.push_str(&format!(" let step_{i} = {i};\n"));
    }
    text.push_str("-    let limit = 60;\n+    let limit = 100;\n+    let window = 60;\n");
    for i in 8..20 {
        text.push_str(&format!(" let step_{i} = {i};\n"));
    }
    parse_unified(&text)
}

fn section(title: &str, cx: &App) -> Div {
    div().flex().flex_col().gap(px(10.)).child(section_label(title, cx))
}

fn wrap() -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.))
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let dark = cx.theme().is_dark();
        let view = cx.entity();

        let swatches = wrap().children(t.named().into_iter().map(|(name, color)| {
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .w(px(86.))
                .child(div().h(px(34.)).rounded(px(5.)).border_1().border_color(t.line2).bg(t.s1).child(div().size_full().rounded(px(4.)).bg(color)))
                .child(div().text_size(px(10.5)).font_family(mono_font(cx)).text_color(t.mu).child(name))
        }));

        let statuses = div().flex().flex_col().gap(px(8.)).child(wrap().gap(px(18.)).children(Status::ALL.iter().map(|s| {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .w(px(100.))
                .child(wrap().gap(px(10.)).child(glyph(*s, 10.0, cx)).child(glyph(*s, 12.0, cx)).child(glyph_tip(("status-glyph", s.index()), *s, 14.0, cx)))
                .child(status_label(*s, cx))
        })));

        let kinds = [
            ("Primary", BtnKind::Primary),
            ("Default", BtnKind::Default),
            ("Outline", BtnKind::Outline),
            ("Ghost", BtnKind::Ghost),
            ("Needs you", BtnKind::NeedsYou),
            ("Stop…", BtnKind::Destructive),
            ("Remove worktree", BtnKind::ConfirmDestructive),
        ];
        let restore = view.clone();
        let buttons = div().flex().flex_col().gap(px(8.)).children([(BtnSize::Small, "s"), (BtnSize::Medium, "m"), (BtnSize::Large, "l")].map(|(size, tag)| {
            let view = restore.clone();
            wrap()
                .children(kinds.iter().enumerate().map(|(i, (label, kind))| {
                    let b = Btn::new(format!("btn-{tag}-{i}"), *label).kind(*kind).size(size);
                    match kind {
                        BtnKind::Destructive | BtnKind::ConfirmDestructive => b.icon("circle-stop"),
                        BtnKind::Primary => b.icon("check").key("⌘S"),
                        BtnKind::NeedsYou => b.key("⌘↵"),
                        _ => b,
                    }
                }))
                .child(Btn::new(format!("btn-{tag}-dis"), "Disabled").size(size).disabled(true))
                .when(tag == "m", |d| {
                    let v = view.clone();
                    d.child(Btn::new("btn-restore", "Show success notice").size(size).on_click(move |_, _, cx| v.update(cx, |g, cx| { g.dismissed = false; cx.notify(); })))
                })
        }));
        let icon_buttons = wrap()
            .child(IconBtn::new("ib-pause", "pause", "Pause"))
            .child(IconBtn::new("ib-int", "circle-slash", "Interrupt"))
            .child(IconBtn::new("ib-panel", "panel-right", "Panel"))
            .child(IconBtn::new("ib-send", "arrow-up", "Send").secondary())
            .child(IconBtn::new("ib-more", "ellipsis", "More").secondary())
            .child(IconBtn::new("ib-x", "x", "Dismiss").small());

        let tags = wrap()
            .child(tag("Shared", TagKind::Neutral, None, cx))
            .child(tag("Needs review", TagKind::Info, Some("eye"), cx))
            .child(tag("Waiting at gate", TagKind::Amber, None, cx))
            .child(tag("Invalid", TagKind::Invalid, None, cx))
            .child(tag("Paused", TagKind::Paused, None, cx))
            .child(tag("Merged", TagKind::Success, None, cx))
            .child(tag("This project", TagKind::Neutral, Some("folder-open"), cx))
            .child(tag("Global", TagKind::Neutral, Some("globe"), cx))
            .child(key_hint("⌘K", cx))
            .child(key_hint("⌥⌘0", cx))
            .child(key_hint("⇧⌘⌫", cx));

        let segs = ["Run", "Agent", "Graph", "Timeline"];
        let v = view.clone();
        let segmented = wrap()
            .child(seg_group(
                segs.iter()
                    .enumerate()
                    .map(|(i, label)| {
                        let v = v.clone();
                        seg_item(("seg", i), label.to_string(), self.segment == i, false, cx)
                            .on_click(move |_, _, cx| v.update(cx, |g, cx| { g.segment = i; cx.notify(); }))
                            .into_any_element()
                    })
                    .collect(),
                cx,
            ))
            .child({
                let v = view.clone();
                scope_switch("scope", self.scope, true, move |s, _, cx| v.update(cx, |g, cx| { g.scope = s; cx.notify(); }), cx)
            });
        let tabs = tab_row(
            ["Activity", "Task", "Changes"]
                .iter()
                .enumerate()
                .map(|(i, label)| {
                    let v = view.clone();
                    tab(("tab", i), *label, self.tab == i, cx)
                        .on_click(move |_, _, cx| v.update(cx, |g, cx| { g.tab = i; cx.notify(); }))
                        .into_any_element()
                })
                .collect(),
            cx,
        )
        .w(px(300.));

        let rows = div().flex().flex_col().w(px(260.)).child(
            [("Master", Status::Running, false), ("Developer #2", Status::NeedsApproval, true), ("Reviewer #1", Status::Done, false)]
                .iter()
                .enumerate()
                .fold(div().flex().flex_col().gap(px(2.)), |col, (i, (name, status, selected))| {
                    col.child(
                        list_row(("row", i), *selected, cx)
                            .child(glyph(*status, 14.0, cx))
                            .child(div().text_color(if *status == Status::Done { t.fa } else { t.tx }).child(*name))
                            .child(div().flex_1())
                            .child(div().font_family(mono_font(cx)).text_size(px(10.5)).text_color(t.fa).child("412k")),
                    )
                }),
        );

        let notices = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .max_w(px(620.))
            .child(Notice::new("n-info", NoticeKind::Info, "Restoring opens this version in the editor. Nothing is saved until you press Save.").on_dismiss(|_, _, _| {}))
            .child(
                Notice::new("n-warn", NoticeKind::Warning, "while you were editing.")
                    .lead("release-check.yaml changed on disk")
                    .action(Btn::new("n-keep", "Keep mine").size(BtnSize::Small))
                    .action(Btn::new("n-load", "Load file").kind(BtnKind::Ghost).size(BtnSize::Small))
                    .on_dismiss(|_, _, _| {}),
            )
            .child(
                Notice::new("n-err", NoticeKind::Error, "git worktree add failed: branch already exists.")
                    .lead("Background process:")
                    .action(Btn::new("n-copy", "Copy details").kind(BtnKind::Ghost).size(BtnSize::Small).icon("copy"))
                    .on_dismiss(|_, _, _| {}),
            )
            .child(
                Notice::new("n-pause", NoticeKind::Paused, "is paused at its 5-hour limit until 22:40.")
                    .lead("work")
                    .action(Btn::new("n-resume", "Resume now").kind(BtnKind::Ghost).size(BtnSize::Small))
                    .on_dismiss(|_, _, _| {}),
            )
            .when(!self.dismissed, |d| {
                let v = view.clone();
                d.child(Notice::new("n-ok", NoticeKind::Success, "Billing guard passed on both accounts.").on_dismiss(move |_, _, cx| v.update(cx, |g, cx| { g.dismissed = true; cx.notify(); })))
            });

        let confirm = wrap().items_start().gap(px(14.)).child(confirmation(
            ConfirmTone::Destructive,
            "Remove worktree agent/dev-3-docs?",
            "Deletes the folder and the branch. You will lose: uncommitted changes to docs/api.md (+40 lines) and 2 commits not merged into main.",
            vec![
                Btn::new("c-cancel", "Cancel").into_any_element(),
                Btn::new("c-ok", "Remove worktree and branch").kind(BtnKind::ConfirmDestructive).into_any_element(),
            ],
            cx,
        ))
        .child(confirmation(
            ConfirmTone::Unsaved,
            "Save changes to Developer?",
            "You changed the model, the system prompt and 2 allowed commands. If you don’t save, these changes are lost.",
            vec![
                Btn::new("u-dont", "Don’t save").kind(BtnKind::Destructive).into_any_element(),
                div().flex_1().into_any_element(),
                Btn::new("u-cancel", "Cancel").into_any_element(),
                Btn::new("u-save", "Save").kind(BtnKind::Primary).key("⌘S").into_any_element(),
            ],
            cx,
        ));

        let confirm = confirm.child(confirmation(
            ConfirmTone::Conflict,
            "release-check.yaml changed on disk",
            "Leader #1 saved a new version at 21:50 while you were editing. Choose which version to keep; the other is kept in the workflow’s history.",
            vec![
                Btn::new("d-compare", "Compare").kind(BtnKind::Ghost).into_any_element(),
                div().flex_1().into_any_element(),
                Btn::new("d-load", "Load the file’s version").into_any_element(),
                Btn::new("d-keep", "Keep mine").kind(BtnKind::Primary).into_any_element(),
            ],
            cx,
        ));

        let empty = wrap().items_start().child(
            div().w(px(460.)).child(empty_state("square-kanban", "Nothing blocked", "An agent moves its task here when it can’t continue, with a note saying why.", Some(Btn::new("e-act", "Open Tasks").into_any_element()), cx)),
        );

        let figures = wrap()
            .items_start()
            .child(div().w(px(170.)).child(live_figure("Tokens in", "1.71M", Some("118k out".into()), cx)))
            .child(div().w(px(170.)).child(live_figure("Cost estimate", "≈$11.40", Some("API prices".into()), cx)))
            .child(div().w(px(170.)).child(live_figure("Lines", div().flex().gap(px(6.)).child(div().text_color(t.add).child("+351")).child(div().text_color(t.dele).child("−50")), Some("9 files".into()), cx)))
            .child(div().w(px(170.)).child(live_figure("Limit", "62%", Some("resets 01:10".into()), cx)));
        let meters = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .w(px(320.))
            .child(progress("personal", 0.62, "62% · 01:10", t.ac, cx))
            .child(progress("work", 1.0, "paused · 34:12", t.vio, cx))
            .child(div().flex().gap(px(7.)).items_center().child(glyph(Status::Running, 14.0, cx)).child(div().w(px(92.)).text_size(px(12.)).child("Developer #2")).child(bar(0.4, t.chart[0], 6.0, cx)));

        let plain_card = card(cx).w(px(260.)).child(div().text_size(px(13.)).font_weight(FontWeight::BOLD).child("Tokens per day by account")).child(div().mt(px(4.)).text_size(px(12.)).text_color(t.mu).child("A card: s1 fill, line border, radius 12."));
        let gutter = div().relative().flex().h(px(60.)).w(px(180.)).child(div().flex_1().bg(t.side).border_r_1().border_color(t.line)).child(div().flex_1().bg(t.side)).child(resize_gutter("gutter", cx).left(px(86.)));

        let icons = wrap().gap(px(6.)).children(icon_names().map(|name| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .w(px(190.))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(8.))
                .border_1()
                .border_color(t.line)
                .bg(t.s1)
                .child(div().flex().items_center().justify_center().size(px(30.)).rounded(px(8.)).bg(t.s2).child(icon(name, 17.0, t.tx)))
                .child(div().font_family(mono_font(cx)).text_size(px(11.)).text_color(t.tx).child(name))
        }));
        let sizes = wrap().gap(px(14.)).children([11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 18.0, 24.0, 32.0].map(|s| icon("bot", s, t.mu)));

        div()
            .id("gallery")
            .size_full()
            .overflow_y_scroll()
            .bg(t.bg)
            .text_color(t.tx)
            .text_size(px(13.))
            .child(TitleBar::new().child(div().flex_1().flex().justify_center().font_weight(FontWeight::SEMIBOLD).child("Metal gallery")))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(26.))
                    .px(px(24.))
                    .pt(px(8.))
                    .pb(px(40.))
                    .child(div().flex().items_baseline().gap(px(10.)).child(div().text_size(px(24.)).font_weight(FontWeight::BOLD).child("Design system")).child(div().text_color(t.mu).child(if dark { "dark appearance" } else { "light appearance" })))
                    .child(section("Colour tokens", cx).child(swatches))
                    .child(section("Status glyphs at 10, 12 and 14 pt", cx).child(statuses))
                    .child(section("Buttons: small 24, medium 28, large 32", cx).child(buttons).child(icon_buttons))
                    .child(section("Tags and key hints", cx).child(tags))
                    .child(section("Segmented control, scope switch, tabs, list rows", cx).child(segmented).child(tabs).child(rows))
                    .child(section("Notices", cx).child(notices))
                    .child(section("Confirmation", cx).child(confirm))
                    .child(section("Empty state", cx).child(empty))
                    .child(section("Live figures, meters, bars, resize gutter", cx).child(figures).child(meters).child(plain_card).child(gutter))
                    .child(section("Form controls: text field, text area, checkbox, switch, stepper, select, menu", cx).child(self.forms(&view, cx)))
                    .child(section("Field rows (settings: label left; editors: label above)", cx).child(self.field_rows(&view, cx)))
                    .child(section("Layout: area screen (list, detail, aside; narrow folds the list into a picker), pane header, header tabs and actions", cx).child(self.layout(&view, cx)))
                    .child(section("Data: diff view, key-value list, table with fixed first column, by whom and when", cx).child(self.data(&view, cx)))
                    .child(section("Charts: bars, stacked bars, line and area, horizontal bars", cx).child(self.charts(cx)))
                    .child(section("Feedback: unsaved and changed-on-disk strips, notice stack, modal over the centre", cx).child(self.feedback(&view, cx)))
                    .child(section("Motion: each transition of system.md section 7, triggered by its button (METAL_REDUCE_MOTION=1 makes them instant)", cx).child(self.motion(&view, window, cx)))
                    .child(section("Options: error and disabled states, sizes, colour slots", cx).child(self.options(&view, cx)))
                    .child(section("Icon sizes (stroke 1.75, 1.5 from 24)", cx).child(sizes))
                    .child(section(&format!("Icons ({})", icon_names().count()), cx).child(icons)),
            )
    }
}

impl Gallery {
    fn forms(&self, view: &Entity<Self>, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let fields = wrap()
            .items_start()
            .gap(px(16.))
            .child(TextField::new(&self.name).label("Name").help("Letters, digits and dashes").width(220.))
            .child(TextField::new(&self.wrong).label("Token").error("Required for work").width(220.))
            .child(TextField::new(&self.secret).label("Secret (Keychain)").mono(true).width(220.))
            .child(TextField::new(&self.name).label("Disabled").disabled(true).width(220.));
        let area = TextArea::new(&self.notes).label("Details (markdown)").help("Wraps and scrolls; no resize handle.").rows(3).width(460.);
        let labels = ["On", "Off", "Some"];
        let checks = wrap().gap(px(18.)).children(self.checks.iter().enumerate().map(|(i, state)| {
            let v = view.clone();
            Checkbox::new(("check", i), *state).label(labels[i]).on_click(move |new, _, cx| v.update(cx, |g, cx| { g.checks[i] = new; cx.notify(); }))
        }));
        let switches = wrap().gap(px(18.)).children(self.switches.iter().enumerate().map(|(i, on)| {
            let v = view.clone();
            Switch::new(("switch", i), *on).label(if *on { "On" } else { "Off" }).on_change(move |new, _, cx| v.update(cx, |g, cx| { g.switches[i] = new; cx.notify(); }))
        }));
        // The thumb on both tracks, on the surfaces of the other appearance, for a side-by-side check.
        let other = Tokens::for_mode(!cx.theme().is_dark());
        let preview = |on: bool| {
            let (fill, border, thumb) = switch_colors(on, other);
            div().flex().items_center().px(px(2.)).w(px(30.)).h(px(18.)).rounded(px(9.)).border_1().border_color(border).bg(fill).when(on, |d| d.justify_end()).child(div().size(px(12.)).rounded(px(6.)).bg(thumb))
        };
        let other_label = div().flex().items_center().gap(px(8.)).text_size(px(11.)).text_color(t.fa).child(preview(true)).child(preview(false)).child(if cx.theme().is_dark() { "the same switches in light" } else { "the same switches in dark" });
        let stepper = {
            let v = view.clone();
            Stepper::new("stepper", self.stepper).range(1, 20).on_change(move |n, _, cx| v.update(cx, |g, cx| { g.stepper = n; cx.notify(); }))
        };
        let select = {
            let v = view.clone();
            let current = self.model;
            Select::new("model", MODELS[self.model]).width(150.).menu(move || {
                MODELS
                    .iter()
                    .enumerate()
                    .map(|(i, m)| {
                        let v = v.clone();
                        MenuEntry::item(MenuOption::new(*m).checked(i == current).on_click(move |_, _, cx| v.update(cx, |g, cx| { g.model = i; cx.notify(); })))
                    })
                    .collect()
            })
        };
        let menu = IconMenu::new("row-menu", "ellipsis", "More").secondary().menu(|| {
            vec![
                MenuEntry::item(MenuOption::new("Stop\u{2026}").icon("circle-stop").key("\u{21e7}\u{2318}\u{232b}").destructive()),
                MenuEntry::item(MenuOption::new("Pause").icon("pause").key("\u{2325}\u{2318}P")),
                MenuEntry::item(MenuOption::new("Interrupt turn").icon("circle-slash").key("\u{2318}.")),
                MenuEntry::item(MenuOption::new("Copy name").icon("copy")),
            ]
        });
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(fields)
            .child(area)
            .child(wrap().gap(px(26.)).child(checks).child(switches).child(other_label))
            .child(wrap().gap(px(16.)).child(stepper).child(select).child(menu).child(div().text_size(px(11.)).text_color(t.fa).child("Menu: destructive item last, after a separator, in red")))
    }

    fn field_rows(&self, view: &Entity<Self>, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let v = view.clone();
        div()
            .flex()
            .gap(px(40.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(520.))
                    .child(FieldRow::new("Agents running at once, per account").help("More wait in the queue.").divider().control(Stepper::new("fr-run", 6).range(1, 20)))
                    .child(FieldRow::new("Stop starting new agents at").help("Usage of the 5-hour window.").divider().control(Stepper::new("fr-stop", 90).range(10, 100).step(5).suffix(" %")))
                    .child(FieldRow::new("A tool needs approval").divider().control(Switch::new("fr-sw", self.switches[0]).on_change(move |new, _, cx| v.update(cx, |g, cx| { g.switches[0] = new; cx.notify(); }))))
                    .child(FieldRow::new("Default account").error("work is paused until 22:40").control(Select::new("fr-acc", "personal").width(150.))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .w(px(300.))
                    .child(FieldRow::new("Title").stacked().control(TextField::new(&self.name)))
                    .child(FieldRow::new("Owner").help("Unassigned tasks wait in To do.").stacked().control(Select::new("fr-owner", "Unassigned")))
                    .child(div().text_size(px(11.)).text_color(t.fa).child("Stacked: label above the control")),
            )
    }

    fn layout(&self, view: &Entity<Self>, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let narrow = self.narrow;
        let row = |name: &'static str, sub: &'static str, selected: bool| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .px(px(10.))
                .py(px(8.))
                .m(px(6.))
                .rounded(px(8.))
                .when(selected, |d| d.bg(t.sel))
                .child(div().text_size(px(12.5)).child(name))
                .child(ByLine::new(name, sub, "22:00"))
        };
        let list = div()
            .child(PaneHeader::new("Newest first").count("3").action(IconBtn::new("pane-add", "plus", "New note").small()))
            .child(row("notes/dev-conventions.md", "Developer #2", true))
            .child(row("notes/limits-decisions.md", "Leader #1", false))
            .child(row("notes/redis-local-setup.md", "Tester #1", false));
        let picker = Select::new("pane-pick", "notes/dev-conventions.md").width(300.);
        let detail = div().p(px(14.)).text_size(px(12.5)).text_color(t.tx2).child("The detail pane takes the rest of the width and scrolls on its own. ".repeat(12));
        let aside = div().child(PaneHeader::new("History").count("13 of 50 kept")).child(div().p(px(14.)).text_size(px(12.)).text_color(t.mu).child("An aside is 320 to 400 pt, on the panel colour."));
        let v = view.clone();
        let screen = div().w(px(if narrow { 620. } else { 980. })).h(px(220.)).rounded(px(10.)).border_1().border_color(t.line).overflow_hidden().flex().flex_col().child(
            // The header the shell draws: icon tile, title, then what the screen declared.
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(10.))
                .h(px(54.))
                .px(px(18.))
                .border_b_1()
                .border_color(t.line)
                .child(div().flex_1().text_size(px(15.)).font_weight(FontWeight::BOLD).child("Notes & artifacts"))
                .children(
                    HeaderSpec::new()
                        .tab(HeaderTab::new("ht-notes", "Shared notes", true).count(12))
                        .tab(HeaderTab::new("ht-role", "Role notes", false).count(7))
                        .action(Btn::new("ht-new", "New note").kind(BtnKind::Primary).icon("plus"))
                        .into_elements(cx),
                ),
        ).child(div().flex().flex_1().min_h_0().child(AreaScreen::new("gallery-area").narrow(narrow).list(260., list).picker(picker).detail(detail).aside(330., aside)));
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(Btn::new("narrow-toggle", if narrow { "Showing narrow (below 1180): list folded into a picker" } else { "Showing wide: list pane, detail, aside" }).on_click(move |_, _, cx| v.update(cx, |g, cx| { g.narrow = !g.narrow; cx.notify(); })))
            .child(screen)
    }

    fn data(&self, view: &Entity<Self>, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let v = view.clone();
        let diff = DiffView::new("gallery-diff", sample_diff())
            .fold(3)
            .expanded(self.folds.clone())
            .on_expand(move |key, _, cx| v.update(cx, |g, cx| { g.folds.insert(key); cx.notify(); }))
            .hunk_actions(|ix| {
                vec![
                    Btn::new(("stage", ix), "Stage hunk").size(BtnSize::Small).icon("plus").into_any_element(),
                    Btn::new(("discard", ix), "Discard hunk\u{2026}").kind(BtnKind::Ghost).size(BtnSize::Small).into_any_element(),
                ]
            });
        let counts = diff_counts(&sample_diff());
        let kv = KvList::new()
            .label_width(120.)
            .dividers()
            .row("Kind", "Agent \u{b7} Reviewer role")
            .row("Depends on", agent_link("kv-link", "2 \u{b7} Write changelog", cx))
            .row("Runs in", div().font_family(mono_font(cx)).text_size(px(11.5)).child("wf/release-check-15"));
        let marks = |a: &'static str, b: &'static str, c: &'static str| -> Vec<AnyElement> {
            let mark = |s: &'static str| match s {
                "y" => icon("check", 13., t.ac).into_any_element(),
                "p" => icon("minus", 13., t.ac).into_any_element(),
                "?" => div().text_color(t.mu).child("?").into_any_element(),
                _ => div().text_color(t.fa).child("\u{2013}").into_any_element(),
            };
            vec![mark(a), mark(b), mark(c)]
        };
        let row = |name: &'static str, source: &'static str, m: Vec<AnyElement>| {
            let mut cells: Vec<AnyElement> = vec![div().font_weight(FontWeight::MEDIUM).child(name).into_any_element(), div().text_color(t.mu).child(source).into_any_element()];
            cells.extend(m);
            cells
        };
        let mut table = DataTable::new(
            "gallery-table",
            vec![Column::new("Role", 150.), Column::new("Source", 92.), Column::new("Read files", 92.), Column::new("Edit files", 92.), Column::new("Shell", 92.), Column::new("Web", 92.), Column::new("github", 92.)],
        )
        .fixed_first()
        .row_height(42.)
        .selected(Some(1));
        for (name, source, a, b, c) in [("Master", "built-in", "y", "?", "?"), ("Developer", "this project", "y", "y", "p"), ("Reviewer", "built-in", "y", "-", "p")] {
            let mut cells = row(name, source, marks(a, b, c));
            cells.push(div().text_color(t.fa).child("\u{2013}").into_any_element());
            cells.push(div().text_color(t.fa).child("\u{2013}").into_any_element());
            table = table.row(cells);
        }
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(div().flex().flex_col().gap(px(6.)).w(px(640.)).child(div().text_size(px(11.)).text_color(t.fa).child(format!("+{} \u{2212}{}; the unchanged runs fold, click one to open it", counts.0, counts.1))).child(diff))
            .child(wrap().items_start().gap(px(30.)).child(div().w(px(380.)).child(kv)).child(div().flex().flex_col().gap(px(6.)).child(ByLine::new("by-1", "Developer #2", "22:00")).child(ByLine::new("by-2", "Developer #2", "22:06:02").prefix("Made by").joiner("at"))))
            .child(div().flex().flex_col().gap(px(6.)).w(px(520.)).child(div().text_size(px(11.)).text_color(t.fa).child("Roles matrix in 520 pt: the first column stays, the rest scroll sideways")).child(table))
    }

    fn charts(&self, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let days: Vec<&str> = vec!["M", "T", "W", "T", "F", "S", "S"];
        let personal = vec![2.2e6, 1.4e6, 3.1e6, 2.6e6, 1.9e6, 0.4e6, 0.9e6];
        let work = vec![0.4e6, 0.8e6, 0.2e6, 1.2e6, 0.7e6, 0.0, 0.3e6];
        let series = || vec![ChartSeries::new("personal", personal.clone()).slot(0).note("13.5M"), ChartSeries::new("work", work.clone()).slot(1).note("3.6M")];
        let times: Vec<String> = (0..12).map(|i| format!("{}:{:02}", 17 + i / 6, (i % 6) * 10)).collect();
        let personal_use: Vec<f32> = vec![4., 9., 14., 21., 28., 33., 41., 47., 52., 57., 60., 62.];
        let work_use: Vec<f32> = vec![8., 18., 31., 44., 60., 72., 85., 100., 100., 100., 100., 100.];
        let hbars = HBars::new(vec![
            HBarRow::new("Developer #2", 288., "288k").lead(super::glyph::glyph(super::glyph::Status::Running, 14., cx)),
            HBarRow::new("Leader #1", 412., "412k").lead(super::glyph::glyph(super::glyph::Status::Idle, 14., cx)),
            HBarRow::new("Tester #1", 74., "74k").lead(super::glyph::glyph(super::glyph::Status::Done, 14., cx)),
        ])
        .axis(true);
        let panel = |title: &'static str, width: f32, body: AnyElement| card(cx).w(px(width)).flex().flex_col().gap(px(10.)).child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child(title)).child(body);
        wrap()
            .items_start()
            .gap(px(16.))
            .child(panel("Tokens per day, by account (grouped)", 430., BarChart::new(days.clone(), series()).into_any_element()))
            .child(panel("Tokens per day, by account (stacked)", 430., BarChart::new(days, series()).stacked(true).into_any_element()))
            .child(panel(
                "5-hour limit use today",
                460.,
                LineChart::new(times, vec![ChartSeries::new("personal", personal_use).slot(0).note("62%"), ChartSeries::new("work", work_use).slot(1).note("100%")])
                    .area(true)
                    .limit(100., "limit")
                    .band(7..12, "work paused 22:01")
                    .y_max(100.)
                    .into_any_element(),
            ))
            .child(panel("Tokens by agent (horizontal bars)", 360., hbars.into_any_element()))
            .child(div().w(px(10.)).text_color(t.fa))
    }

    /// The builder options the other sections do not need: the states a form control can be in, and
    /// the sizes and colour slots of the charts.
    fn options(&self, view: &Entity<Self>, cx: &mut Context<Self>) -> Div {
        let _ = view;
        let t = tokens(cx);
        let hint = |text: &'static str| div().text_size(px(11.)).text_color(t.fa).child(text);
        let forms = wrap()
            .items_start()
            .gap(px(16.))
            .child(TextArea::new(&self.notes).label("With an error").error("Required for work").rows(2).width(240.))
            .child(TextArea::new(&self.notes).label("Disabled").disabled(true).rows(2).width(240.))
            .child(div().w(px(240.)).h(px(110.)).child(TextArea::new(&self.notes).label("Fills its parent").fill()))
            .child(Stepper::new("opt-stepper", 3).range(1, 20).disabled(true))
            .child(Select::new("opt-select", "personal").label("Account").help("Used for agents started from now on").width(220.))
            .child(Select::new("opt-select-error", "").label("Model").error("Choose a model").width(220.))
            .child(IconMenu::new("opt-menu", "ellipsis", "More").secondary().menu(|| {
                vec![MenuEntry::item(MenuOption::new("Merge").icon("git-merge")), MenuEntry::item(MenuOption::new("Remove\u{2026}").icon("trash-2").disabled(true))]
            }));
        let days: Vec<&str> = vec!["M", "T", "W", "T", "F"];
        let values = vec![1.0e6, 2.0e6, 1.5e6, 0.5e6, 2.5e6];
        let charts = wrap()
            .items_start()
            .gap(px(16.))
            .child(card(cx).w(px(300.)).child(BarChart::new(days.clone(), vec![ChartSeries::new("personal", values.clone()).slot(2)]).height(80.).y_max(4.0e6).legend(false)))
            .child(card(cx).w(px(300.)).child(LineChart::new(days, vec![ChartSeries::new("work", values.iter().map(|v| v / 1.0e6).collect()).slot(1)]).height(80.).legend(false)))
            .child(card(cx).w(px(300.)).child(HBars::new(vec![HBarRow::new("Developer #2", 288., "288k").slot(2), HBarRow::new("Leader #1", 412., "412k").slot(3)]).max(600.)))
            .child(ByLine::new("opt-by", "Developer #2", "22:00").prefix("Saved by").on_click(|_, _, _| {}));
        div().flex().flex_col().gap(px(14.)).child(hint("Control states")).child(forms).child(hint("Chart options: height, fixed maximum, hidden legend, colour slot")).child(charts)
    }

    fn feedback(&self, view: &Entity<Self>, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let (v1, v2, v3) = (view.clone(), view.clone(), view.clone());
        let (open_view, close_view, confirm_view) = (view.clone(), view.clone(), view.clone());
        let stack = NoticeStack::new("gallery-stack", &self.log).on_dismiss(move |id, _, cx| v1.update(cx, |g, cx| { g.log.dismiss(id); cx.notify(); }));
        let buttons = wrap()
            .child(Btn::new("raise-error", "Raise an error").size(BtnSize::Small).on_click(move |_, _, cx| v2.update(cx, |g, cx| { g.log.push(NoticeKind::Error, Some("Background process:"), "git worktree add failed: branch already exists."); cx.notify(); })))
            .child(Btn::new("raise-paused", "Raise a paused account").size(BtnSize::Small).on_click(move |_, _, cx| v3.update(cx, |g, cx| { g.log.push(NoticeKind::Paused, Some("work"), "is paused at its 5-hour limit until 22:40."); cx.notify(); })))
            .child(div().text_size(px(11.)).text_color(t.fa).child(format!("{} dismissed stay in Settings \u{203a} Log", self.log.dismissed().count())));
        let strips = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .max_w(px(760.))
            .child(unsaved_strip("g-unsaved", Some("The model and 2 allowed commands.".into()), |_, _, _| {}, |_, _, _| {}))
            .child(disk_changed_strip("g-disk", "release-check.yaml", Some("21:50, by Leader #1".into()), |_, _, _| {}, |_, _, _| {}, Some(std::rc::Rc::new(|_, _, _| {}))));
        let dialog = confirmation(
            ConfirmTone::Destructive,
            "Stop Developer #2?",
            "Cuts off its current turn. A stopped agent can't be resumed; its worktree and branch stay where they are.",
            vec![Btn::new("m-cancel", "Cancel").into_any_element(), Btn::new("m-stop", "Stop agent").kind(BtnKind::ConfirmDestructive).icon("circle-stop").into_any_element()],
            cx,
        );
        let centre = div()
            .relative()
            .w(px(720.))
            .h(px(280.))
            .rounded(px(10.))
            .border_1()
            .border_color(t.line)
            .overflow_hidden()
            .bg(t.bg)
            .child(div().p(px(16.)).text_size(px(12.5)).text_color(t.mu).child("The centre column. The scrim covers only this box, not the sidebar or the header."))
            .child(modal("gallery-modal", dialog, |_, _, _| {}, cx));
        // The popover form of the confirmation: 340 wide, hangs below its trigger.
        let popover_dialog = self.popover.then(|| {
            confirmation(
                ConfirmTone::Destructive,
                "Clear 14 done tasks?",
                "They are removed from the board for everyone, agents included. The tasks' notes and owners go with them; nothing in git changes.",
                vec![
                    Btn::new("p-cancel", "Cancel").on_click(move |_, _, cx| close_view.update(cx, |g, cx| { g.popover = false; cx.notify(); })).into_any_element(),
                    Btn::new("p-clear", "Clear 14 tasks").kind(BtnKind::ConfirmDestructive).on_click(move |_, _, cx| confirm_view.update(cx, |g, cx| { g.popover = false; cx.notify(); })).into_any_element(),
                ],
                cx,
            )
        });
        let dismiss_view = view.clone();
        let popover = div().flex().justify_end().w(px(720.)).h(px(190.)).child(
            PopoverConfirm::new(
                "gallery-popover",
                Btn::new("g-clear", "Clear\u{2026}").kind(BtnKind::Ghost).size(BtnSize::Small).icon("trash-2").on_click(move |_, _, cx| open_view.update(cx, |g, cx| { g.popover = true; cx.notify(); })),
                move |_, _, cx| dismiss_view.update(cx, |g, cx| { g.popover = false; cx.notify(); }),
            )
            .dialog(popover_dialog),
        );
        div().flex().flex_col().gap(px(12.)).child(strips).child(buttons).child(stack).child(centre).child(section_label("Popover confirmation (340, anchored to its trigger)", cx)).child(popover)
    }
}
