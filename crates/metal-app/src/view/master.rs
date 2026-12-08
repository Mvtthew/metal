//! The Master screen (screens.md 1.3, 1.4, 3.1 to 3.3): the Needs-you tray, the conversation and the
//! composer. Its header is drawn by `chrome.rs`, the run panel by `runpanel.rs`.

use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol as proto;
use proto::{AgentStatus, EventKind};

use super::needs::NeedItem;
use super::{AppView, markdown, resume_time};
use crate::ui::components::{Btn, BtnKind, Notice, NoticeKind, TagKind, tag};
use crate::ui::glyph::{Status, glyph};
use crate::ui::icons::icon;
use crate::ui::theme::tokens;

/// The placeholder of the composer: what to type first, or what sending does now.
pub fn composer_placeholder(has_chat: bool, status: Option<AgentStatus>) -> &'static str {
    match (status, has_chat) {
        (Some(AgentStatus::Interrupted), _) => "Send a message to continue Master's turn\u{2026}",
        (_, false) => "e.g. Add per-key rate limiting to the public API, counters in Redis, with tests\u{2026}",
        _ => "Reply to Master\u{2026}",
    }
}

/// What the Return keys of the composer do: Return and Cmd-Return send, Shift-Return adds a line.
pub fn enter_sends(shift: bool) -> bool {
    !shift
}

impl AppView {
    /// The two text boxes of the shell: Master's composer (Return sends, Shift-Return adds a line) and
    /// the box under an agent (Cmd-Return sends).
    pub(super) fn new_composers(window: &mut Window, cx: &mut Context<Self>) -> (Entity<TextareaState>, Entity<TextareaState>, Vec<Subscription>) {
        let master = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 12)
                .submit_on_enter(true)
                .placeholder(composer_placeholder(false, None))
        });
        let agent = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).placeholder("Message this agent directly\u{2026} (\u{2318}\u{21b5} sends)"));
        let subs = vec![
            cx.subscribe_in(&master, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { shift, .. } = ev {
                    if enter_sends(*shift) {
                        this.send_to_master(window, cx);
                    }
                }
            }),
            cx.subscribe_in(&agent, window, |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { secondary: true, .. }) {
                    this.send_to_selected(window, cx);
                }
            }),
        ];
        (master, agent, subs)
    }

    /// Keeps the placeholders right and moves focus to the composer when ⌘L asked for it. Needs the
    /// window, so it runs at the start of `render`.
    pub(super) fn sync_composers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_chat = self.master().and_then(|m| self.events.get(&m.id)).is_some_and(|list| list.iter().any(|e| e.kind == EventKind::User));
        let text = composer_placeholder(has_chat, self.master().map(|m| m.status));
        if self.shell.placeholders.0 != text {
            self.shell.placeholders.0 = text.to_string();
            self.master_input.update(cx, |input, cx| input.set_placeholder(text, window, cx));
        }
        let agent_text = match self.selected_agent() {
            Some(agent) => format!("Message {} directly\u{2026} (\u{2318}\u{21b5} sends)", agent.name),
            None => "Message this agent directly\u{2026} (\u{2318}\u{21b5} sends)".to_string(),
        };
        if self.shell.placeholders.1 != agent_text {
            self.shell.placeholders.1 = agent_text.clone();
            self.agent_input.update(cx, |input, cx| input.set_placeholder(agent_text, window, cx));
        }
        if self.shell.focus_composer && self.route == super::shell::Route::Master {
            self.shell.focus_composer = false;
            self.master_input.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    /// The body of the Master screen: tray, conversation, composer.
    pub(super) fn render_master_body(&self, needs: &[NeedItem], narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let master = self.master();
        let status = master.map(|m| m.status);
        let events = master.and_then(|m| self.events.get(&m.id));
        let has_chat = events.is_some_and(|list| list.iter().any(|e| matches!(e.kind, EventKind::User | EventKind::Assistant)));
        let items: Vec<AnyElement> = events.map(|list| self.render_chat(list, cx)).unwrap_or_default();

        let hint = "\u{21b5} send \u{b7} \u{21e7}\u{21b5} new line \u{b7} \u{2318}L focus";
        let composer = div().px(px(if narrow { 16. } else { 18. })).pb(px(if narrow { 10. } else { 16. })).flex_none().child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(14.))
                .border_1()
                .border_color(t.line2)
                .bg(t.s1)
                .child(Textarea::new(&self.master_input).appearance(false).bordered(false))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(div().text_size(px(11.)).text_color(t.fa).child(hint))
                        .child(div().flex_1())
                        .child(
                            Btn::new("send-master", "Send")
                                .kind(BtnKind::Primary)
                                .icon("arrow-up")
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.send_to_master(window, cx))),
                        ),
                ),
        );

        let chat = if has_chat || status == Some(AgentStatus::Interrupted) && !items.is_empty() {
            div()
                .id("master-chat")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.master_scroll)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .px(px(if narrow { 16. } else { 18. }))
                        .py(px(if narrow { 12. } else { 16. }))
                        .text_size(px(13.5))
                        .children(items)
                        .when(status == Some(AgentStatus::Interrupted), |col| {
                            col.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .child(div().flex_1().h(px(1.)).bg(t.line))
                                    .child(glyph(Status::Interrupted, 12., cx))
                                    .child(div().text_size(px(11.5)).text_color(t.status(Status::Interrupted)).child("Interrupted \u{b7} Metal quit"))
                                    .child(div().flex_1().h(px(1.)).bg(t.line)),
                            )
                        }),
                )
                .into_any_element()
        } else {
            self.render_master_empty(cx)
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .children(self.render_tray(needs, narrow, cx))
            .child(chat)
            .child(composer)
            .into_any_element()
    }

    /// The conversation: your messages as bubbles, Master's as plain text, tool calls as lines, errors as notices.
    fn render_chat(&self, list: &[proto::AgentEvent], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = tokens(cx);
        list.iter()
            .enumerate()
            .filter_map(|(ix, e)| {
                let clock = resume_time::clock(&e.time);
                match e.kind {
                    EventKind::User => Some(
                        div()
                            .id(("m", ix))
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap(px(3.))
                            .child(div().text_size(px(11.)).text_color(t.fa).child(format!("You \u{b7} {clock}")))
                            .child(
                                div()
                                    .max_w(px(520.))
                                    .px(px(13.))
                                    .py(px(9.))
                                    .rounded_tl(px(14.))
                                    .rounded_tr(px(14.))
                                    .rounded_bl(px(14.))
                                    .rounded_br(px(4.))
                                    .bg(t.ac_tint)
                                    .text_color(t.tx)
                                    .line_height(relative(1.5))
                                    .child(markdown(("m-md", ix), e.text.clone())),
                            )
                            .into_any_element(),
                    ),
                    EventKind::Assistant => Some(
                        div()
                            .id(("m", ix))
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .max_w(px(620.))
                            .child(div().text_size(px(11.)).text_color(t.fa).child(format!("Master \u{b7} {clock}")))
                            .child(div().text_color(t.tx).line_height(relative(1.5)).child(markdown(("m-md", ix), e.text.clone())))
                            .into_any_element(),
                    ),
                    EventKind::Tool => Some(div().id(("m", ix)).text_size(px(11.5)).text_color(t.mu).truncate().child(format!("\u{21b3} {}", e.text)).into_any_element()),
                    EventKind::Error => {
                        let key = format!("event:{}:{}", e.agent_id, e.seq);
                        if self.shell.dismissed.contains(&key) {
                            return None;
                        }
                        Some(
                            div()
                                .max_w(px(620.))
                                .child(Notice::new(("m-err", ix), NoticeKind::Error, e.text.clone()).on_dismiss(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.shell.dismissed.insert(key.clone());
                                    cx.notify();
                                })))
                                .into_any_element(),
                        )
                    }
                    _ => None,
                }
            })
            .collect()
    }

    /// The first thing a new project shows: what Master is for and what the project has.
    fn render_master_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let account = self.default_account.clone();
        let chips: Vec<AnyElement> = [
            account.map(|a| ("user", format!("Default account: {a}"))),
            Some(("users", self.roles_subtitle())),
            Some(("plug", format!("{} tool {}", self.mcp.len(), if self.mcp.len() == 1 { "server" } else { "servers" }))),
            Some(("workflow", format!("{} {}", self.workflows.workflow_count(), if self.workflows.workflow_count() == 1 { "workflow" } else { "workflows" }))),
        ]
        .into_iter()
        .flatten()
        .map(|(name, text)| tag(text, TagKind::Neutral, Some(name), cx).into_any_element())
        .collect();
        div()
            .id("master-empty")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap(px(14.))
            .px(px(56.))
            .child(div().flex().items_center().justify_center().size(px(48.)).rounded(px(14.)).bg(t.s2).child(icon("bot", 24., t.ac)))
            .child(div().text_size(px(24.)).font_weight(FontWeight::BOLD).text_color(t.tx).child(format!("What should Master do in {}?", self.project_name())))
            .child(
                div().max_w(px(540.)).text_center().text_size(px(14.)).line_height(relative(1.55)).text_color(t.mu).child(
                    "Describe the change you want. Master plans it, starts a Leader and the agents the work needs, and reports back here. Anything that needs you appears above this conversation and in the sidebar, and nowhere else is loud.",
                ),
            )
            .child(div().flex().flex_wrap().justify_center().gap(px(8.)).children(chips))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{composer_placeholder, enter_sends};
    use metal_protocol::AgentStatus;

    #[test]
    fn the_composer_says_what_to_type() {
        assert!(composer_placeholder(false, None).starts_with("e.g. Add per-key rate limiting"));
        assert!(composer_placeholder(false, Some(AgentStatus::Idle)).starts_with("e.g. "));
        assert_eq!(composer_placeholder(true, Some(AgentStatus::Idle)), "Reply to Master\u{2026}");
        assert_eq!(composer_placeholder(true, Some(AgentStatus::Running)), "Reply to Master\u{2026}");
        assert_eq!(composer_placeholder(false, Some(AgentStatus::Interrupted)), "Send a message to continue Master's turn\u{2026}");
        assert_eq!(composer_placeholder(true, Some(AgentStatus::Interrupted)), "Send a message to continue Master's turn\u{2026}");
    }

    #[test]
    fn return_sends_and_shift_return_adds_a_line() {
        assert!(enter_sends(false));
        assert!(!enter_sends(true));
    }
}
