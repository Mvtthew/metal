//! The welcome window (screens.md 3.33): shown when the app starts from its bundle without a folder
//! to open. A left pane with the name, what the app does and "Open Project…", and the recent projects
//! with a filter. `recent.rs` stores only the paths, so a row shows the name and the path; the last
//! open time and the run state of the design wait for per-project data. A folder dropped on the
//! window opens as a project.

use gpui_kit::component::{
    ActiveTheme as _, TitleBar,
    input::{InputEvent, InputState},
};
use gpui_kit::prelude::*;
use gpui_kit::*;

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
    filter: Entity<InputState>,
    _subs: Vec<Subscription>,
}

/// The recent projects whose name or path contains `query`, ignoring case. An empty query keeps all,
/// in order.
pub fn filter_recent<'a>(recent: &'a [String], query: &str) -> Vec<&'a String> {
    let query = query.trim().to_lowercase();
    recent.iter().filter(|path| query.is_empty() || path.to_lowercase().contains(&query) || folder_name(path).to_lowercase().contains(&query)).collect()
}

impl Welcome {
    pub fn new(recent: Vec<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter"));
        let subs = vec![
            cx.observe_window_appearance(window, |_, window, cx| sync_appearance(Some(window), cx)),
            cx.subscribe_in(&filter, window, |_, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        Self { recent, filter, _subs: subs }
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
        let rows: Vec<AnyElement> = shown
            .iter()
            .enumerate()
            .map(|(index, path)| {
                let target = (*path).clone();
                list_row(("recent", index), false, cx)
                    .h(px(46.))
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
                            .child(div().truncate().font_family(mono.clone()).text_size(px(11.)).text_color(t.fa).child(shorten_home(path, home.as_deref()))),
                    )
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
            .flex()
            .flex_col()
            .size_full()
            .bg(t.bg)
            .text_color(t.tx)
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
    use super::filter_recent;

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
}
