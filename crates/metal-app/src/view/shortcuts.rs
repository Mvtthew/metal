//! The list of shortcuts (⌘/, Help > Keyboard Shortcuts): a sheet of the keys, built from the shell's
//! own binding table so it cannot drift from the keymap, plus the keys the app binds itself and the
//! keys that work only inside a screen (system.md section 8.1).

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::palette::display_keys;
use super::shell::{Route, ShellCmd, bindings};
use super::AppView;
use crate::ui::components::key_hint;
use crate::ui::feedback::modal;
use crate::ui::theme::tokens;

/// One line of the sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub keys: String,
    pub what: String,
}

/// A titled group of lines.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub title: &'static str,
    pub lines: Vec<Line>,
}

/// The section and the words of a command of the shell.
pub fn describe(cmd: ShellCmd) -> (&'static str, &'static str) {
    match cmd {
        ShellCmd::Go(Route::Graph) => ("Search and panels", "Graph over the centre"),
        ShellCmd::Go(Route::Timeline) => ("Search and panels", "Timeline over the centre"),
        ShellCmd::Go(route) => ("Go to", route.title()),
        ShellCmd::Back => ("Go to", "Back"),
        ShellCmd::Forward => ("Go to", "Forward"),
        ShellCmd::Palette => ("Search and panels", "Search and commands"),
        ShellCmd::ToggleSidebar => ("Search and panels", "Show or hide sidebar"),
        ShellCmd::ToggleRunPanel => ("Search and panels", "Show or hide run panel"),
        ShellCmd::Find => ("Search and panels", "Find in this view (the filter box)"),
        ShellCmd::FocusMaster => ("Search and panels", "Focus Master\u{2019}s message box"),
        ShellCmd::Shortcuts => ("Search and panels", "This list of shortcuts"),
        ShellCmd::GraphZoomIn => ("Graph", "Zoom in"),
        ShellCmd::GraphZoomOut => ("Graph", "Zoom out"),
        ShellCmd::GraphFit => ("Graph", "Zoom to fit"),
        ShellCmd::AllowOnce => ("Talking and answering", "Allow once (in a message box: send)"),
        ShellCmd::AlwaysAllow => ("Talking and answering", "Always for this role"),
        ShellCmd::Deny => ("Talking and answering", "Deny"),
        ShellCmd::PauseResume => ("Agents", "Pause or resume the selected agent"),
        ShellCmd::Interrupt => ("Agents", "Interrupt its current turn"),
        ShellCmd::Stop => ("Agents", "Stop\u{2026} (asks first)"),
        ShellCmd::NewSession => ("Agents", "New session (asks first; no key)"),
        ShellCmd::Save => ("Editing", "Save"),
        ShellCmd::EditNote => ("Editing", "Edit note"),
        ShellCmd::New => ("Editing", "New task or new item in the area"),
        ShellCmd::Reload => ("Editing", "Reload roles, check tool servers"),
    }
}

/// The order of the sections.
const ORDER: [&str; 7] = ["Go to", "Search and panels", "Graph", "Talking and answering", "Agents", "Editing", "App"];

/// Keys that work inside a screen and are not bindings of the shell.
const IN_SCREEN: [(&str, &str, &str); 4] = [
    ("Search and panels", "esc", "Close the palette or a dialog, cancel"),
    ("Agents", "\u{2191} \u{2193}", "Move in Crew (click the list first)"),
    ("Agents", "space", "Quick look at the agent in Crew"),
    ("Graph", "space-drag", "Pan"),
];

/// Every key of the app, by section, in the order of system.md section 8.1.
pub fn sections() -> Vec<Section> {
    let mut out: Vec<Section> = ORDER.iter().map(|title| Section { title, lines: Vec::new() }).collect();
    let mut put = |title: &str, keys: String, what: &str| {
        if let Some(section) = out.iter_mut().find(|s| s.title == title) {
            section.lines.push(Line { keys, what: what.to_string() });
        }
    };
    for (stroke, cmd) in bindings() {
        let (section, what) = describe(cmd);
        put(section, display_keys(stroke), what);
    }
    for (stroke, what) in crate::windows::APP_KEYS {
        put("App", display_keys(stroke), what);
    }
    for (section, keys, what) in IN_SCREEN {
        put(section, keys.to_string(), what);
    }
    out
}

impl AppView {
    /// The sheet, when it is open.
    pub(super) fn render_shortcuts(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.shell.shortcuts_open {
            return None;
        }
        let t = tokens(cx);
        let all = sections();
        // Two columns of about the same height.
        let total: usize = all.iter().map(|s| s.lines.len() + 2).sum();
        let (mut left, mut right) = (Vec::new(), Vec::new());
        let mut filled = 0;
        for section in all {
            let weight = section.lines.len() + 2;
            let target = if filled < total / 2 { &mut left } else { &mut right };
            filled += weight;
            let lines: Vec<AnyElement> = section
                .lines
                .iter()
                .map(|line| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .h(px(24.))
                        .child(div().flex_1().min_w_0().truncate().text_size(px(12.5)).text_color(t.tx2).child(line.what.clone()))
                        .child(key_hint(line.keys.clone(), cx))
                        .into_any_element()
                })
                .collect();
            target.push(
                div()
                    .flex()
                    .flex_col()
                    .pb(px(10.))
                    .child(div().pb(px(3.)).text_size(px(11.)).text_color(t.mu).child(section.title))
                    .children(lines)
                    .into_any_element(),
            );
        }
        let panel = div()
            .id("shortcuts")
            .w(px(660.))
            .rounded(px(14.))
            .border_1()
            .border_color(t.line2)
            .bg(t.s1)
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().flex().items_center().child(div().flex_1().text_size(px(15.)).font_weight(FontWeight::BOLD).child("Keyboard shortcuts")).child(key_hint("esc", cx)))
            .child(div().flex().gap(px(28.)).child(div().flex_1().flex().flex_col().children(left)).child(div().flex_1().flex().flex_col().children(right)));
        let view = cx.entity();
        Some(
            modal(
                "shortcuts-scrim",
                panel,
                move |_, _, cx| {
                    view.update(cx, |this, cx| {
                        this.shell.shortcuts_open = false;
                        cx.notify();
                    })
                },
                cx,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.shell.shortcuts_open = false;
                    cx.notify();
                }),
            )
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn every_binding_of_the_shell_is_on_the_sheet_once() {
        let all = sections();
        let lines: Vec<&Line> = all.iter().flat_map(|s| s.lines.iter()).collect();
        for (stroke, cmd) in bindings() {
            let keys = display_keys(stroke);
            let (section, what) = describe(cmd);
            let n = all.iter().filter(|s| s.title == section).flat_map(|s| s.lines.iter()).filter(|l| l.keys == keys && l.what == what).count();
            assert_eq!(n, 1, "{stroke}");
        }
        assert!(lines.len() >= bindings().len() + crate::windows::APP_KEYS.len());
    }

    #[test]
    fn the_sections_come_in_the_order_of_the_design_and_none_is_empty() {
        let all = sections();
        assert_eq!(all.iter().map(|s| s.title).collect::<Vec<_>>(), ORDER);
        assert!(all.iter().all(|s| !s.lines.is_empty()));
        let go = &all[0];
        assert_eq!(go.lines[0], Line { keys: "\u{2318}1".into(), what: "Master".into() });
        assert!(all[1].lines.iter().any(|l| l.keys == "\u{2318}K" && l.what == "Search and commands"));
        assert!(all[1].lines.iter().any(|l| l.keys == "\u{2318}/"));
        assert!(all[1].lines.iter().any(|l| l.keys == "\u{2318}F"));
        assert!(all[6].lines.iter().any(|l| l.keys == "\u{2318}O"));
    }
}
