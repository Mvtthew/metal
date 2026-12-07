//! The welcome window: shown when the app starts from its bundle without a folder to open.

use gpui_kit::component::{
    ActiveTheme as _, TitleBar,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::view::settings::shorten_home;
use crate::view::sync_appearance;
use crate::windows::{folder_name, open_project, pick_project};

pub struct Welcome {
    recent: Vec<String>,
    _subs: Vec<Subscription>,
}

impl Welcome {
    pub fn new(recent: Vec<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subs = vec![cx.observe_window_appearance(window, |_, window, cx| sync_appearance(Some(window), cx))];
        Self { recent, _subs: subs }
    }
}

impl Render for Welcome {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground, muted, hover) = (theme.background, theme.foreground, theme.muted_foreground, theme.list_hover);
        let mono = theme.mono_font_family.clone();
        let home = std::env::var("HOME").ok();
        let rows: Vec<_> = self
            .recent
            .iter()
            .enumerate()
            .map(|(index, path)| {
                let target = path.clone();
                v_flex()
                    .id(("recent", index))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(div().text_sm().child(folder_name(path)))
                    .child(div().text_xs().text_color(muted).font_family(mono.clone()).truncate().child(shorten_home(path, home.as_deref())))
                    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| open_project(&target, cx)))
            })
            .collect();
        v_flex()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .child(TitleBar::new().child(
                h_flex().flex_1().min_w_0().justify_center().child(div().font_weight(FontWeight::SEMIBOLD).child("Metal")),
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .p_6()
                    .gap_4()
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child("Open a project"))
                    .child(div().flex().child(Button::new("welcome-open").primary().label("Open Project\u{2026}").on_click(cx.listener(
                        |_, _: &ClickEvent, _, cx| pick_project(cx),
                    ))))
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("Recent"))
                    .child(if rows.is_empty() {
                        div().text_sm().text_color(muted).child("No recent projects").into_any_element()
                    } else {
                        v_flex().id("welcome-recent").flex_1().min_h_0().overflow_y_scroll().gap_1().children(rows).into_any_element()
                    }),
            )
    }
}
