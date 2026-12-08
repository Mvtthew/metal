//! The welcome window (screens.md 3.33): shown when the app starts from its bundle without a folder
//! to open. A left pane with the name, what the app does and "Open Project…", and the recent projects
//! with a filter. `recent.rs` stores only the paths; the last open time and the run state of a row
//! come from `<project>/.metal/status.json` (`project_status.rs`) and are read again whenever the
//! window is activated. The first row is selected, the arrow keys move the selection and Return
//! opens it. A folder dropped on the window opens as a project.

use std::collections::HashMap;

use gpui_kit::component::{
    ActiveTheme as _, TitleBar,
    input::{InputEvent, InputState, MoveDown, MoveUp},
};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::project_status::{StatusLine, Tone, line_for};
use crate::resume_time::now_epoch;
use crate::ui::glyph::Status;
use crate::windows::OpenProjects;

use crate::ui::TextField;
use crate::ui::components::{Btn, BtnKind, BtnSize, empty_state, list_row};
use crate::ui::icons::icon;
use crate::ui::theme::tokens;
use crate::view::settings::shorten_home;
use crate::view::sync_appearance;
use crate::windows::{folder_name, open_project, pick_project};

/// Below this width the two panes stack: the window is smaller than the design's 860 pt.
const TWO_PANES_FROM: f32 = 700.;

pub struct Welcome {
    recent: Vec<String>,
    /// What each recent project's row says on the right, by path; a project that was never opened has none.
    statuses: HashMap<String, StatusLine>,
    /// The lines were given (`METAL_WELCOME=1`) and are not read from disk.
    fixed: bool,
    filter: Entity<InputState>,
    /// The selected row among those the filter leaves.
    selected: usize,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

/// The row to select after the arrow key `step` (−1 or 1) from `selected`, among `count` rows: it
/// stops at the ends.
pub fn move_selection(selected: usize, step: i32, count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    (selected as i64 + step as i64).clamp(0, count as i64 - 1) as usize
}

/// The status colour of a phrase.
fn tone_color(tone: Tone, t: &crate::ui::theme::Tokens) -> Hsla {
    match tone {
        Tone::Idle => t.fa,
        Tone::Running => t.status(Status::Running),
        Tone::NeedsYou => t.amb_tx,
        Tone::Paused => t.vio,
        Tone::Interrupted => t.status(Status::Interrupted),
    }
}

/// The recent projects whose name or path contains `query`, ignoring case. An empty query keeps all,
/// in order.
pub fn filter_recent<'a>(recent: &'a [String], query: &str) -> Vec<&'a String> {
    let query = query.trim().to_lowercase();
    recent.iter().filter(|path| query.is_empty() || path.to_lowercase().contains(&query) || folder_name(path).to_lowercase().contains(&query)).collect()
}

impl Welcome {
    /// `fixed` are the lines to show instead of reading the projects' files (the sample of `METAL_WELCOME=1`).
    pub fn new(recent: Vec<String>, fixed: Option<Vec<(String, StatusLine)>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter"));
        let subs = vec![
            cx.observe_window_appearance(window, |_, window, cx| sync_appearance(Some(window), cx)),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.reload(cx);
                }
            }),
            cx.subscribe_in(&filter, window, |this, _, ev: &InputEvent, _, cx| match ev {
                InputEvent::Change => {
                    this.selected = 0;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.open_selected(cx),
                _ => {}
            }),
        ];
        filter.update(cx, |input, cx| input.focus(window, cx));
        let is_fixed = fixed.is_some();
        let mut welcome = Self { recent, statuses: fixed.unwrap_or_default().into_iter().collect(), fixed: is_fixed, filter, selected: 0, focus: cx.focus_handle(), _subs: subs };
        welcome.reload(cx);
        welcome
    }

    /// Reads the status file of every recent project again.
    fn reload(&mut self, cx: &mut Context<Self>) {
        if self.fixed {
            return;
        }
        let now = now_epoch();
        let open = |path: &str| cx.try_global::<OpenProjects>().is_some_and(|o| o.by_path(path).is_some());
        self.statuses = self.recent.iter().filter_map(|path| line_for(path, now, open(path)).map(|line| (path.clone(), line))).collect();
        cx.notify();
    }

    fn shown(&self, cx: &App) -> Vec<String> {
        filter_recent(&self.recent, self.filter.read(cx).value().as_ref()).into_iter().cloned().collect()
    }

    fn move_selection(&mut self, step: i32, cx: &mut Context<Self>) {
        let count = self.shown(cx).len();
        self.selected = move_selection(self.selected, step, count);
        cx.notify();
    }

    /// Return: opens the selected project.
    fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.shown(cx).get(self.selected) {
            open_project(path, cx);
        }
    }
}

impl Render for Welcome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let two_panes = f32::from(window.viewport_size().width) >= TWO_PANES_FROM;
        let home = std::env::var("HOME").ok();
        let mono = cx.theme().mono_font_family.clone();
        let query = self.filter.read(cx).value().to_string();
        let shown = filter_recent(&self.recent, &query);
        let selected = self.selected.min(shown.len().saturating_sub(1));
        let rows: Vec<AnyElement> = shown
            .iter()
            .enumerate()
            .map(|(index, path)| {
                let target = (*path).clone();
                let status = self.statuses.get(*path);
                // "22:06 · run #7 · work paused": the time faint, the phrase in the colour of its state.
                let status_text = |line: &StatusLine| {
                    div()
                        .flex()
                        .gap(px(4.))
                        .text_size(px(11.))
                        .text_color(t.fa)
                        .whitespace_nowrap()
                        .children(line.time.clone().map(|time| div().child(format!("{time} \u{b7}"))))
                        .child(div().text_color(tone_color(line.tone, &t)).child(line.text.clone()))
                };
                list_row(("recent", index), index == selected, cx)
                    .h(px(if two_panes { 46. } else { 60. }))
                    .px(px(10.))
                    .gap(px(10.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .child(icon("folder-open", 16., t.mu))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(t.tx).child(folder_name(path)))
                            .child(div().truncate().font_family(mono.clone()).text_size(px(11.)).text_color(t.fa).child(shorten_home(path, home.as_deref())))
                            .when(!two_panes, |col| col.children(status.map(status_text))),
                    )
                    .when(two_panes, |row| row.children(status.map(|line| div().flex_none().child(status_text(line)))))
                    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| open_project(&target, cx)))
                    .into_any_element()
            })
            .collect();

        let left = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(14.))
            .px(px(26.))
            .py(px(22.))
            .when(two_panes, |d| d.w(px(330.)).h_full().border_r_1().border_color(t.line))
            .when(!two_panes, |d| d.w_full().border_b_1().border_color(t.line))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(if two_panes { 64. } else { 44. }))
                    .rounded(px(if two_panes { 18. } else { 12. }))
                    .border_1()
                    .border_color(t.line2)
                    .bg(t.s2)
                    .mt(px(if two_panes { 34. } else { 0. }))
                    .child(icon("network", if two_panes { 32. } else { 22. }, t.ac)),
            )
            .child(div().text_size(px(22.)).font_weight(FontWeight::BOLD).text_color(t.tx).child("Metal"))
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(relative(1.5))
                    .text_color(t.mu)
                    .child("Open a project folder to watch and drive its agents. Each project gets its own window."),
            )
            .child(div().flex().child(
                Btn::new("welcome-open", "Open Project\u{2026}")
                    .kind(BtnKind::Primary)
                    .size(BtnSize::Large)
                    .icon("folder-open")
                    .key("\u{2318}O")
                    .on_click(|_, _, cx| pick_project(cx)),
            ))
            .child(div().flex_1())
            .child(div().text_size(px(11.5)).text_color(t.fa).child(format!("Or drop a folder on this window \u{b7} v{}", env!("CARGO_PKG_VERSION"))));

        let list = if self.recent.is_empty() {
            div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(empty_state("folder-open", "No recent projects", "Projects you open appear here, newest first, so you can come back with one click.", None, cx))
                .into_any_element()
        } else if rows.is_empty() {
            div().py(px(16.)).px(px(10.)).text_size(px(12.5)).text_color(t.mu).child(format!("No recent project matches \u{201c}{}\u{201d}.", query.trim())).into_any_element()
        } else {
            div().id("welcome-recent").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().gap(px(2.)).children(rows).into_any_element()
        };
        let right = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .px(px(14.))
            .py(px(22.))
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::BOLD).text_color(t.tx).child("Recent projects"))
                    .child(div().flex_1())
                    .when(!self.recent.is_empty(), |d| d.child(TextField::new(&self.filter).width(150.))),
            )
            .child(list);

        div()
            .id("welcome")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .bg(t.bg)
            .text_color(t.tx)
            // The box would use these keys to move its caret; they move the selection.
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                this.move_selection(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                this.move_selection(1, cx);
                cx.stop_propagation();
            }))
            // The same keys when the box does not have the focus (the text box handles its own Return).
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.filter.focus_handle(cx).is_focused(window) {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "up" => this.move_selection(-1, cx),
                    "down" => this.move_selection(1, cx),
                    "enter" => this.open_selected(cx),
                    _ => {}
                }
            }))
            .on_drop(cx.listener(|_, paths: &ExternalPaths, _, cx| {
                // The first dropped folder opens; files are not projects.
                if let Some(folder) = paths.paths().iter().find(|p| p.is_dir()) {
                    open_project(&folder.to_string_lossy(), cx);
                }
            }))
            .child(TitleBar::new().child(div().flex().flex_1().min_w_0().justify_center().font_weight(FontWeight::SEMIBOLD).child("Metal")))
            .child(div().flex().flex_1().min_h_0().when(!two_panes, |d| d.flex_col()).child(left).child(right))
    }
}

#[cfg(test)]
mod tests {
    use super::{filter_recent, move_selection};
    use crate::project_status::{StatusLine, Tone};

    fn recent() -> Vec<String> {
        ["/Users/me/code/harbor", "/Users/me/code/tidepool", "/Users/me/notes/rfc-limits"].map(String::from).to_vec()
    }

    #[test]
    fn an_empty_filter_keeps_every_project_in_order() {
        let list = recent();
        assert_eq!(filter_recent(&list, "").len(), 3);
        assert_eq!(filter_recent(&list, "   ").len(), 3);
    }

    #[test]
    fn the_filter_matches_the_name_or_the_path_ignoring_case() {
        let list = recent();
        assert_eq!(filter_recent(&list, "HARB"), [&list[0]]);
        assert_eq!(filter_recent(&list, "notes"), [&list[2]]);
        assert_eq!(filter_recent(&list, "code").len(), 2);
        assert!(filter_recent(&list, "zzz").is_empty());
    }

    #[test]
    fn the_arrow_keys_stop_at_the_ends_of_the_list() {
        assert_eq!(move_selection(0, 1, 3), 1);
        assert_eq!(move_selection(2, 1, 3), 2);
        assert_eq!(move_selection(0, -1, 3), 0);
        assert_eq!(move_selection(1, -1, 3), 0);
        assert_eq!(move_selection(5, 0, 3), 2, "a selection past the end comes back");
        assert_eq!(move_selection(0, 1, 0), 0);
    }

    #[test]
    fn a_sample_row_says_when_and_what() {
        let lines = crate::demo::welcome_statuses_at(1_796_677_620, 3600);
        assert_eq!(lines.len(), 5);
        let by = |name: &str| lines.iter().find(|(path, _)| path.ends_with(name)).map(|(_, line): &(String, StatusLine)| line.clone()).unwrap();
        assert_eq!(by("harbor").joined(), "22:06 \u{b7} run #7 \u{b7} work paused");
        assert_eq!(by("harbor").tone, Tone::Paused);
        assert!(by("tidepool").text.ends_with("interrupted"));
        assert!(by("metal").text.contains("running"));
        assert_eq!(by("dotfiles").text, "idle");
        assert!(by("rfc-limits").joined().ends_with("idle"));
        // The list the welcome window shows is the sample's, in the order of its paths.
        let paths: Vec<&str> = lines.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, crate::windows::PREVIEW_RECENT);
    }
}
