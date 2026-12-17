//! The chat of 1.1.0 as the window draws it, for Master's conversation and the Agent tab of the run
//! panel: streamed replies that type out, the working row, compact tool rows, the queue tray, image
//! attachments, and the scroll that follows new content only while you are at the end. The pure
//! model (rows, cutting, attachments, `near_bottom`) is in `chat.rs`; this file holds the state it
//! needs and the elements.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol as proto;
use proto::{AgentEvent, AgentInfo, AgentStatus, Command, EventKind, QueuedMessage, ToolDetail};

use super::chat::{
    BUBBLE_COLS, NEAR_BOTTOM, Row, ToolRow, USER_LINES, attachments_label, block_key, build_rows, check_attachment, cut_lines, elapsed_label, file_name, first_line, fold_title, image_media_type,
    is_working, near_bottom, paste_dir, paste_extension, pasted_image_path, row_key, working_line,
};
use super::{AppView, markdown, resume_time};
use crate::ui::components::{Btn, BtnKind, BtnSize, IconBtn, Notice, NoticeKind, mono_font};
use crate::ui::icons::icon;
use crate::ui::motion::{self, Tween, spec};
use crate::ui::theme::tokens;

/// Which chat: Master's conversation or the Agent tab of the run panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChatKind {
    Master,
    Agent,
}

impl ChatKind {
    fn tag(self) -> &'static str {
        match self {
            ChatKind::Master => "master",
            ChatKind::Agent => "agent",
        }
    }
}

/// A reply being typed out: what has arrived of its block and how much of it is shown.
struct Typing {
    text: String,
    shown: f64,
    /// The finished `agent.event` of the block has arrived.
    done: bool,
}

/// What `agent.toolDetail` gave for one call.
pub enum Detail {
    Loading,
    Ready(ToolDetail),
    Failed(String),
}

/// An image waiting to be sent.
#[derive(Clone)]
pub struct Pending {
    pub path: PathBuf,
    pub name: String,
}

/// A queued message loaded into the composer.
#[derive(Clone)]
pub struct Editing {
    pub agent_id: String,
    pub id: String,
    /// What the composer held before the edit began; it comes back afterwards.
    pub draft: String,
}

/// What belongs to one composer besides its text.
#[derive(Default)]
pub struct Composer {
    pub pending: Vec<Pending>,
    pub editing: Option<Editing>,
    /// A refused file or a failed paste, until the next change.
    pub note: Option<String>,
}

/// The scroll of one chat: how many messages arrived out of sight, and a follow that is moving.
#[derive(Default)]
pub struct Follow {
    unseen: Cell<usize>,
    anim: Cell<Option<(f32, Instant)>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClockMode {
    /// A frame every 33 ms: text is typing or the scroll is moving.
    Fast,
    /// Once a second: only the elapsed time of the working row.
    Slow,
}

/// Everything the chat keeps besides the transcripts.
#[derive(Default)]
pub struct ChatState {
    typing: HashMap<(String, String), Typing>,
    typing_order: Vec<(String, String)>,
    /// Rows the user opened, by `row_key`.
    expanded: HashSet<String>,
    details: HashMap<(String, String), Detail>,
    detail_calls: HashMap<u64, (String, String)>,
    queues: HashMap<String, Vec<QueuedMessage>>,
    master: Composer,
    agent: Composer,
    master_follow: Follow,
    agent_follow: Follow,
    mode: Option<ClockMode>,
    generation: u64,
    last_tick: Option<Instant>,
}

impl ChatState {
    pub fn composer(&self, kind: ChatKind) -> &Composer {
        match kind {
            ChatKind::Master => &self.master,
            ChatKind::Agent => &self.agent,
        }
    }

    pub fn composer_mut(&mut self, kind: ChatKind) -> &mut Composer {
        match kind {
            ChatKind::Master => &mut self.master,
            ChatKind::Agent => &mut self.agent,
        }
    }

    fn follow(&self, kind: ChatKind) -> &Follow {
        match kind {
            ChatKind::Master => &self.master_follow,
            ChatKind::Agent => &self.agent_follow,
        }
    }

    /// A chat opened on another agent starts with nothing unseen and no scroll moving.
    pub fn reset_follow(&self, kind: ChatKind) {
        let follow = self.follow(kind);
        follow.unseen.set(0);
        follow.anim.set(None);
    }

    /// The queue of an agent, oldest first.
    pub fn queue(&self, agent_id: &str) -> &[QueuedMessage] {
        self.queues.get(agent_id).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn set_queue(&mut self, agent_id: String, items: Vec<QueuedMessage>) {
        if items.is_empty() {
            self.queues.remove(&agent_id);
        } else {
            self.queues.insert(agent_id, items);
        }
    }

    pub fn set_queues(&mut self, queues: Vec<proto::AgentQueue>) {
        self.queues = queues.into_iter().filter(|q| !q.items.is_empty()).map(|q| (q.agent_id, q.items)).collect();
    }

    /// Text of a block streamed in: starts the block when it is new. True when it was new.
    fn add_delta(&mut self, agent_id: &str, block_id: &str, text: &str) -> bool {
        let key = (agent_id.to_string(), block_id.to_string());
        match self.typing.get_mut(&key) {
            Some(t) => {
                t.text.push_str(text);
                false
            }
            None => {
                self.typing.insert(key.clone(), Typing { text: text.to_string(), shown: 0.0, done: false });
                self.typing_order.push(key);
                true
            }
        }
    }

    /// The finished line of a block: its text replaces what streamed in and the reveal carries on
    /// from where it is. A block that streamed nothing starts typing from the first character.
    fn finish_block(&mut self, entry: &AgentEvent) {
        let key = (entry.agent_id.clone(), block_key(entry));
        match self.typing.get_mut(&key) {
            Some(t) => {
                t.text = entry.text.clone();
                t.done = true;
            }
            None => {
                self.typing.insert(key.clone(), Typing { text: entry.text.clone(), shown: 0.0, done: true });
                self.typing_order.push(key);
            }
        }
    }

    /// Forgets a block nobody watches: its finished line arrived and there is nothing to type.
    fn forget_block(&mut self, entry: &AgentEvent) {
        let key = (entry.agent_id.clone(), block_key(entry));
        self.typing.remove(&key);
        self.typing_order.retain(|k| *k != key);
    }

    /// Blocks still arriving for an agent, oldest first.
    fn in_progress<'a>(&'a self, agent_id: &'a str) -> impl Iterator<Item = (&'a str, &'a Typing)> + 'a {
        self.typing_order.iter().filter(move |(a, _)| a == agent_id).filter_map(move |key| self.typing.get(key).filter(|t| !t.done).map(|t| (key.1.as_str(), t)))
    }

    /// The text of a block as far as it is revealed; `None` when it is not being typed (history).
    fn revealed(&self, agent_id: &str, block: &str) -> Option<&str> {
        self.typing.get(&(agent_id.to_string(), block.to_string())).map(|t| motion::text_prefix(&t.text, t.shown))
    }

    /// Moves every reveal on by `dt_ms` and drops the ones that are complete, or that nobody watches.
    /// With `reduced` the text is shown whole. True when something moved on screen.
    fn advance(&mut self, dt_ms: f64, reduced: bool, watched: &dyn Fn(&str) -> bool) -> bool {
        let mut moved = false;
        for (key, t) in self.typing.iter_mut() {
            let chars = t.text.chars().count();
            let before = t.shown;
            t.shown = if reduced { chars as f64 } else { motion::typewriter_step(spec::TYPEWRITER, t.shown, chars, dt_ms) };
            moved |= watched(&key.0) && t.shown != before;
        }
        let gone: Vec<(String, String)> = self
            .typing
            .iter()
            .filter(|(key, t)| t.done && (t.shown >= t.text.chars().count() as f64 || !watched(&key.0)))
            .map(|(key, _)| key.clone())
            .collect();
        for key in gone {
            self.typing.remove(&key);
            moved = true;
        }
        self.typing_order.retain(|key| self.typing.contains_key(key));
        moved
    }

    /// Drops what an agent that stopped streaming left half way.
    pub fn drop_unfinished(&mut self, agent_id: &str) {
        self.typing.retain(|key, t| key.0 != agent_id || t.done);
        self.typing_order.retain(|key| self.typing.contains_key(key));
    }

    fn typing_for(&self, watched: &dyn Fn(&str) -> bool) -> bool {
        self.typing.keys().any(|key| watched(&key.0))
    }
}

// ---- the clock, scrolling and events ---------------------------------------------------------

impl AppView {
    fn chat_scroll(&self, kind: ChatKind) -> ScrollHandle {
        match kind {
            ChatKind::Master => self.master_scroll.clone(),
            ChatKind::Agent => self.agent_scroll_for(self.selected.as_deref().unwrap_or("")),
        }
    }

    /// The scroll handle of one agent's chat; it keeps its place while another agent is open.
    pub(super) fn agent_scroll_for(&self, agent_id: &str) -> ScrollHandle {
        self.scrolls.handle(format!("agent:{agent_id}"))
    }

    /// The agent a chat shows: Master's, or the one open in the Agent tab.
    pub(super) fn chat_agent_id(&self, kind: ChatKind) -> Option<String> {
        match kind {
            ChatKind::Master => self.master().map(|m| m.id.clone()),
            ChatKind::Agent => self.selected.clone(),
        }
    }

    fn watches(&self, agent_id: &str) -> bool {
        self.master().is_some_and(|m| m.id == agent_id) || self.selected.as_deref() == Some(agent_id)
    }

    /// A working row is on screen: Master's on the Master screen, or the selected agent's in the Agent tab.
    fn working_row_shown(&self) -> bool {
        use super::shell::{Route, RunTab};
        let working = |agent: Option<&AgentInfo>| agent.is_some_and(|a| is_working(a.status));
        let master_in_view = self.route == Route::Master && working(self.master());
        let agent_in_view = (self.route == Route::Agent || (self.route == Route::Master && self.shell.run_tab == RunTab::Agent)) && !self.shell.agent_task_tab && working(self.selected_agent());
        master_in_view || agent_in_view
    }

    fn clock_mode(&self) -> Option<ClockMode> {
        let watched = |id: &str| self.watches(id);
        if self.chat.typing_for(&watched) || self.chat.master_follow.anim.get().is_some() || self.chat.agent_follow.anim.get().is_some() {
            Some(ClockMode::Fast)
        } else if self.working_row_shown() {
            Some(ClockMode::Slow)
        } else {
            None
        }
    }

    /// Starts the chat's clock when something needs it, and changes its rate when what it needs
    /// changes. It stops by itself; an idle window draws nothing. Called from every `render`.
    pub(super) fn ensure_chat_clock(&mut self, cx: &mut Context<Self>) {
        let want = self.clock_mode();
        if want == self.chat.mode {
            return;
        }
        self.chat.generation += 1;
        self.chat.mode = want;
        let Some(mode) = want else { return };
        let generation = self.chat.generation;
        self.chat.last_tick = Some(Instant::now());
        let period = Duration::from_millis(if mode == ClockMode::Fast { 33 } else { 1000 });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(period).await;
                let alive = this.update(cx, |this, cx| this.chat_tick(generation, cx));
                if !matches!(alive, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// One beat of the clock. False once it is no longer the current one.
    fn chat_tick(&mut self, generation: u64, cx: &mut Context<Self>) -> bool {
        if self.chat.generation != generation {
            return false;
        }
        let now = Instant::now();
        let dt_ms = self.chat.last_tick.map(|t| now.duration_since(t).as_secs_f64() * 1000.0).unwrap_or(33.0);
        self.chat.last_tick = Some(now);
        let reduced = motion::reduced(cx);
        let master_id = self.master().map(|m| m.id.clone());
        let selected = self.selected.clone();
        let watched = move |id: &str| master_id.as_deref() == Some(id) || selected.as_deref() == Some(id);
        let typed = self.chat.advance(dt_ms, reduced, &watched);
        if typed {
            // The text grew under the reader's eyes: follow it while they are at the end.
            for kind in [ChatKind::Master, ChatKind::Agent] {
                let near = self.near_end(kind);
                if near && self.chat.follow(kind).anim.get().is_none() {
                    self.start_follow(kind, cx);
                }
            }
        }
        for kind in [ChatKind::Master, ChatKind::Agent] {
            self.step_follow(kind);
        }
        cx.notify();
        // The rate may change (typing ended, the scroll stopped): the next render restarts the clock.
        match self.clock_mode() {
            Some(mode) if Some(mode) == self.chat.mode => true,
            _ => {
                self.chat.mode = None;
                false
            }
        }
    }

    pub(super) fn near_end(&self, kind: ChatKind) -> bool {
        let handle = self.chat_scroll(kind);
        near_bottom(f32::from(handle.offset().y), f32::from(handle.max_offset().y), NEAR_BOTTOM)
    }

    /// Scrolls to the end: animated, or at once under Reduce motion.
    pub(super) fn start_follow(&self, kind: ChatKind, cx: &App) {
        let handle = self.chat_scroll(kind);
        let follow = self.chat.follow(kind);
        if motion::reduced(cx) {
            handle.scroll_to_bottom();
            follow.anim.set(None);
        } else {
            follow.anim.set(Some((f32::from(handle.offset().y), Instant::now())));
        }
    }

    /// One frame of a running follow: the offset eases toward the end as it is now (the content may grow meanwhile).
    fn step_follow(&self, kind: ChatKind) {
        let follow = self.chat.follow(kind);
        let Some((from, start)) = follow.anim.get() else { return };
        let handle = self.chat_scroll(kind);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        let eased = Tween::between(0.0, 1.0, 0.0, spec::CHAT_FOLLOW).value(ms);
        let target = -f32::from(handle.max_offset().y).max(0.0);
        let y = from + (target - from) * eased;
        handle.set_offset(point(handle.offset().x, px(y)));
        if ms >= f64::from(spec::CHAT_FOLLOW.ms) {
            follow.anim.set(None);
            handle.scroll_to_bottom();
        }
    }

    /// New content in a chat: carries the view along when it is near the end (or when `force`),
    /// otherwise counts it for the "New message" pill.
    fn follow_or_count(&mut self, kind: ChatKind, force: bool, counts: bool, cx: &mut Context<Self>) {
        if force || self.near_end(kind) {
            self.start_follow(kind, cx);
        } else if counts {
            let follow = self.chat.follow(kind);
            follow.unseen.set(follow.unseen.get() + 1);
        }
    }

    /// The chats the events of `agent_id` show up in.
    fn chats_of(&self, agent_id: &str) -> Vec<ChatKind> {
        let mut kinds = Vec::new();
        if self.master().is_some_and(|m| m.id == agent_id) {
            kinds.push(ChatKind::Master);
        }
        if self.selected.as_deref() == Some(agent_id) {
            kinds.push(ChatKind::Agent);
        }
        kinds
    }

    /// `agent.delta`: text of a block still being written.
    pub(super) fn on_delta(&mut self, agent_id: String, block_id: String, text: String, cx: &mut Context<Self>) {
        let fresh = self.chat.add_delta(&agent_id, &block_id, &text);
        if motion::reduced(cx) {
            // Nothing types under Reduce motion: the text is shown as it arrives.
            let watched = |_: &str| true;
            self.chat.advance(0.0, true, &watched);
        }
        for kind in self.chats_of(&agent_id) {
            self.follow_or_count(kind, false, fresh, cx);
        }
    }

    /// `agent.event`: a line of a transcript. A finished assistant block carries on the reveal of its deltas.
    pub(super) fn on_agent_event(&mut self, entry: AgentEvent, cx: &mut Context<Self>) {
        let agent_id = entry.agent_id.clone();
        let (kind, from_user) = (entry.kind, super::chat::is_own_message(&entry));
        // A block that streamed was counted for the pill when its first text came: its finished line is not a second message.
        let counted = kind == EventKind::Assistant && self.chat.typing.contains_key(&(agent_id.clone(), block_key(&entry)));
        let counts = !counted && super::chat::counts_as_message(&entry);
        if kind == EventKind::Assistant {
            if self.watches(&agent_id) {
                self.chat.finish_block(&entry);
            } else {
                self.chat.forget_block(&entry);
            }
        }
        let list = self.events.entry(agent_id.clone()).or_default();
        match list.iter_mut().rev().take(8).find(|e| e.seq == entry.seq) {
            Some(existing) => *existing = entry,
            None => list.push(entry),
        }
        for chat_kind in self.chats_of(&agent_id) {
            self.follow_or_count(chat_kind, from_user, counts, cx);
        }
    }

    /// An agent's status changed: the working row appears or goes, and the chat follows its size.
    pub(super) fn on_agent_status(&mut self, agent: &AgentInfo, cx: &mut Context<Self>) {
        let was_working = self.agents.iter().find(|a| a.id == agent.id).is_some_and(|a| is_working(a.status));
        let is = is_working(agent.status);
        if !is && !matches!(agent.status, AgentStatus::Paused | AgentStatus::Held) {
            self.chat.drop_unfinished(&agent.id);
        }
        if is != was_working {
            for kind in self.chats_of(&agent.id) {
                self.follow_or_count(kind, false, false, cx);
            }
        }
    }

    /// The user's own send scrolls its chat to the end.
    fn scroll_after_send(&mut self, kind: ChatKind, cx: &mut Context<Self>) {
        self.start_follow(kind, cx);
    }
}

// ---- rows ------------------------------------------------------------------------------------

/// A half-typed reply with its open `**` and backtick closed, so the markdown reads as it will once
/// the text is whole instead of showing the marks for a moment. Text with a code fence is left alone.
pub fn close_markdown(partial: &str) -> String {
    let mut text = partial.to_string();
    if partial.contains("```") {
        return text;
    }
    let (mut in_code, mut bold, mut chars) = (false, 0, partial.chars().peekable());
    while let Some(c) = chars.next() {
        match c {
            '`' => in_code = !in_code,
            '*' if !in_code && chars.peek() == Some(&'*') => {
                chars.next();
                bold += 1;
            }
            _ => {}
        }
    }
    if in_code {
        text.push('`');
    }
    if bold % 2 == 1 {
        text.push_str("**");
    }
    text
}

impl AppView {
    /// The rows of a chat: the transcript grouped (`chat::build_rows`), replies still arriving, and the working row.
    pub(super) fn render_chat_rows(&self, kind: ChatKind, agent: Option<&AgentInfo>, events: &[AgentEvent], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(agent) = agent else { return Vec::new() };
        let working = is_working(agent.status);
        let reduced = motion::reduced(cx);
        let mut out: Vec<AnyElement> = Vec::new();
        for row in build_rows(events, working) {
            match row {
                Row::User(ix) => out.push(self.render_user(kind, agent, &events[ix], cx)),
                Row::Assistant(ix) => {
                    let e = &events[ix];
                    let key = block_key(e);
                    let text = if reduced { e.text.clone() } else { self.chat.revealed(&agent.id, &key).map(close_markdown).unwrap_or_else(|| e.text.clone()) };
                    out.push(self.render_assistant(kind, agent, &key, resume_time::clock(&e.time), text, cx));
                }
                Row::Note(ix) => out.push(self.render_note(kind, agent, events, ix, cx)),
                Row::Error(ix) => out.push(self.render_error(kind, &events[ix], ix, cx)),
                Row::Tool(tool) => out.push(self.render_tool(kind, &agent.id, events, &tool, false, cx)),
                Row::Fold(calls) => out.push(self.render_fold(kind, &agent.id, events, &calls, cx)),
            }
        }
        for (block, typing) in self.chat.in_progress(&agent.id) {
            let text = if reduced { typing.text.clone() } else { close_markdown(motion::text_prefix(&typing.text, typing.shown)) };
            if !text.is_empty() {
                out.push(self.render_assistant(kind, agent, block, String::new(), text, cx));
            }
        }
        if working {
            out.push(self.render_working_row(kind, agent, cx));
        }
        out
    }

    fn render_assistant(&self, kind: ChatKind, agent: &AgentInfo, block: &str, clock: String, text: String, cx: &App) -> AnyElement {
        let t = tokens(cx);
        let label = if clock.is_empty() { agent.name.clone() } else { format!("{} \u{b7} {clock}", agent.name) };
        let id = SharedString::from(format!("{}-a-{}-{block}", kind.tag(), agent.id));
        div()
            .id(id.clone())
            .flex()
            .flex_col()
            .gap(px(3.))
            .py(px(4.))
            .max_w(px(620.))
            .child(div().flex().items_center().gap(px(4.)).text_size(px(11.)).text_color(t.fa).child(div().flex_none().child(icon(self.role_icon_of(agent), 12., t.fa))).child(label))
            .child(div().text_color(t.tx).line_height(relative(1.5)).child(markdown(SharedString::from(format!("{id}-md")), text)))
            .into_any_element()
    }

    fn render_user(&self, kind: ChatKind, agent: &AgentInfo, e: &AgentEvent, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let key = row_key(&agent.id, 'u', e.seq);
        let expanded = self.chat.expanded.contains(&key);
        let (cut_text, cut) = cut_lines(&e.text, USER_LINES, BUBBLE_COLS);
        // What you typed keeps its line breaks: markdown would run the lines of a paragraph together.
        let shown = if expanded { e.text.clone() } else { cut_text }.replace('\n', "  \n");
        let id = SharedString::from(format!("{}-u-{}-{}", kind.tag(), agent.id, e.seq));
        let delivered: SharedString = format!("Delivered to {}", agent.name).into();
        let thumbs: Vec<AnyElement> = e
            .attachments
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let path = PathBuf::from(&a.path);
                let open = path.clone();
                div()
                    .id(SharedString::from(format!("{id}-img-{i}")))
                    .size(px(72.))
                    .flex_none()
                    .rounded(px(8.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(t.line2)
                    .bg(t.s2)
                    .cursor_pointer()
                    .tooltip({
                        let tip: SharedString = a.name.clone().into();
                        move |window, cx| Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .child(img(path).size_full().object_fit(ObjectFit::Cover))
                    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| cx.open_with_system(&open)))
                    .into_any_element()
            })
            .collect();
        div()
            .id(id.clone())
            .flex()
            .flex_col()
            .gap(px(3.))
            .py(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(5.))
                    .text_size(px(11.))
                    .text_color(t.fa)
                    .child(format!("You \u{b7} {}", resume_time::clock(&e.time)))
                    .child(
                        div()
                            .id(SharedString::from(format!("{id}-read")))
                            .flex()
                            .items_center()
                            .tooltip(move |window, cx| Tooltip::new(delivered.clone()).build(window, cx))
                            .child(icon("check-check", 12., t.ac)),
                    ),
            )
            // The bubble is an item of a row: the row settles its width (as wide as the text, at most 520) before
            // the height is measured, so text that wraps makes the bubble taller. In a column the height came
            // from the unwrapped text.
            .child(div().w_full().flex().justify_end().child(
                div()
                    .min_w_0()
                    .max_w(px(520.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .px(px(13.))
                    .py(px(9.))
                    .rounded_tl(px(14.))
                    .rounded_tr(px(14.))
                    .rounded_bl(px(14.))
                    .rounded_br(px(4.))
                    .bg(t.ac_tint)
                    .text_color(t.tx)
                    .line_height(relative(1.5))
                    .when(!thumbs.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(6.)).children(thumbs)))
                    .when(!shown.trim().is_empty(), |d| d.child(div().w_full().min_w_0().child(markdown(SharedString::from(format!("{id}-md")), shown))))
                    .when(cut, |d| {
                        let toggle = key.clone();
                        d.child(div().flex().child(
                            div()
                                .id(SharedString::from(format!("{id}-more")))
                                .text_size(px(11.5))
                                .text_color(t.ac_text)
                                .font_weight(FontWeight::MEDIUM)
                                .cursor_pointer()
                                .child(if expanded { "Show less" } else { "Show more" })
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_row(toggle.clone(), None, cx))),
                        ))
                    }),
            ))
            .into_any_element()
    }

    /// One collapsed line with a chevron: the header of a row that opens on a click.
    fn row_header(&self, id: SharedString, open: bool, body: impl IntoElement, on_click: impl Fn(&mut AppView, &mut Context<AppView>) + 'static, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = tokens(cx);
        div()
            .id(id)
            .flex()
            .items_start()
            .gap(px(8.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(move |s| s.bg(t.s1))
            .child(div().flex_none().pt(px(3.)).child(icon(if open { "chevron-down" } else { "chevron-right" }, 12., t.fa)))
            .child(div().flex_1().min_w_0().child(body))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| on_click(this, cx)))
    }

    fn render_note(&self, kind: ChatKind, agent: &AgentInfo, events: &[AgentEvent], ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let e = &events[ix];
        let key = row_key(&agent.id, 'n', e.seq);
        let open = self.chat.expanded.contains(&key);
        let label = match (e.kind, &e.from) {
            (EventKind::User, Some(from)) => format!("From {from}"),
            (EventKind::System, _) => "System".to_string(),
            (EventKind::Result, _) => "Turn".to_string(),
            _ => "Result".to_string(),
        };
        let id = SharedString::from(format!("{}-n-{}-{}", kind.tag(), agent.id, e.seq));
        let summary = div()
            .flex()
            .items_baseline()
            .gap(px(8.))
            .text_size(px(12.))
            .child(div().flex_none().text_size(px(11.)).font_weight(FontWeight::MEDIUM).text_color(t.fa).child(label))
            .child(div().flex_1().min_w_0().truncate().text_color(t.mu).child(first_line(&e.text).to_string()));
        let full = open.then(|| self.text_block(SharedString::from(format!("{id}-text")), e.text.clone(), false, cx));
        div()
            .flex()
            .flex_col()
            .child(self.row_header(id, open, summary, move |this, cx| this.toggle_row(key.clone(), None, cx), cx))
            .children(full.map(|b| div().pl(px(28.)).pr(px(8.)).pb(px(4.)).child(b)))
            .into_any_element()
    }

    fn render_error(&self, kind: ChatKind, e: &AgentEvent, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let dismissed = format!("event:{}:{}", e.agent_id, e.seq);
        if self.shell.dismissed.contains(&dismissed) {
            return div().into_any_element();
        }
        div()
            .max_w(px(620.))
            .py(px(4.))
            .child(Notice::new(SharedString::from(format!("{}-err-{ix}", kind.tag())), NoticeKind::Error, e.text.clone()).on_dismiss(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.shell.dismissed.insert(dismissed.clone());
                cx.notify();
            })))
            .into_any_element()
    }

    /// A text in a bordered block that scrolls past 320 pt, with a copy button.
    fn text_block(&self, id: SharedString, text: String, mono: bool, cx: &App) -> AnyElement {
        let t = tokens(cx);
        let copy = text.clone();
        div()
            .relative()
            .child(
                div()
                    .id(id.clone())
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.line)
                    .bg(t.code_bg)
                    .px(px(10.))
                    .py(px(8.))
                    .pr(px(34.))
                    .text_size(px(11.5))
                    .line_height(relative(1.45))
                    .text_color(t.tx2)
                    .when(mono, |d| d.font_family(mono_font(cx)))
                    .child(text),
            )
            .child(
                div()
                    .absolute()
                    .top(px(3.))
                    .right(px(3.))
                    .child(IconBtn::new(SharedString::from(format!("{id}-copy")), "copy", "Copy").small().on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.clone())))),
            )
            .into_any_element()
    }

    /// A tool call and its result as one two-line row; a click shows the input and the output.
    fn render_tool(&self, kind: ChatKind, agent_id: &str, events: &[AgentEvent], tool: &ToolRow, nested: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let call = &events[tool.call];
        let result = tool.result.map(|ix| &events[ix]);
        let key = row_key(agent_id, 't', call.seq);
        let open = self.chat.expanded.contains(&key);
        let id = SharedString::from(format!("{}-t-{agent_id}-{}", kind.tag(), call.seq));
        let failed = result.is_some_and(|r| r.kind == EventKind::Error);
        let detail_key = call.call_id.clone().map(|c| (agent_id.to_string(), c));
        let body = div()
            .flex()
            .flex_col()
            .child(div().truncate().text_size(px(12.)).text_color(t.tx2).child(call.text.clone()))
            .children(result.map(|r| div().truncate().text_size(px(11.5)).text_color(if failed { t.red } else { t.fa }).child(first_line(&r.text).to_string())));
        let panel = open.then(|| self.tool_panel(&id, call, result, detail_key.as_ref(), cx));
        let on_click_key = key.clone();
        div()
            .flex()
            .flex_col()
            .when(nested, |d| d.pl(px(18.)))
            .child(self.row_header(id, open, body, move |this, cx| this.toggle_row(on_click_key.clone(), detail_key.clone(), cx), cx))
            .children(panel.map(|p| div().pl(px(28.)).pr(px(8.)).pb(px(4.)).child(p)))
            .into_any_element()
    }

    /// The opened part of a tool row: input and result in mono blocks.
    fn tool_panel(&self, id: &SharedString, call: &AgentEvent, result: Option<&AgentEvent>, detail_key: Option<&(String, String)>, cx: &App) -> AnyElement {
        let t = tokens(cx);
        let label = |text: &'static str| div().text_size(px(10.5)).font_weight(FontWeight::MEDIUM).text_color(t.fa).child(text);
        let mut col = div().flex().flex_col().gap(px(6.));
        match detail_key.and_then(|k| self.chat.details.get(k)) {
            Some(Detail::Ready(d)) => {
                col = col.child(label("Input")).child(self.text_block(SharedString::from(format!("{id}-in")), d.input.clone(), true, cx));
                match &d.result {
                    Some(text) => {
                        col = col.child(div().text_color(if d.is_error { t.red } else { t.fa }).child(label(if d.is_error { "Error" } else { "Result" })));
                        col = col.child(self.text_block(SharedString::from(format!("{id}-out")), text.clone(), true, cx));
                        if d.truncated {
                            col = col.child(div().text_size(px(11.)).text_color(t.fa).child("The output was cut because it was too long."));
                        }
                    }
                    None => col = col.child(div().text_size(px(11.5)).text_color(t.mu).child("Still running.")),
                }
            }
            Some(Detail::Failed(error)) => col = col.child(div().text_size(px(11.5)).text_color(t.red).child(error.clone())),
            Some(Detail::Loading) => col = col.child(div().text_size(px(11.5)).text_color(t.mu).child("Loading\u{2026}")),
            // An old event has no id: what it recorded is all there is.
            None => {
                col = col.child(label("Input")).child(self.text_block(SharedString::from(format!("{id}-in")), call.text.clone(), true, cx));
                if let Some(r) = result {
                    col = col.child(label(if r.kind == EventKind::Error { "Error" } else { "Result" })).child(self.text_block(SharedString::from(format!("{id}-out")), r.text.clone(), true, cx));
                }
            }
        }
        col.into_any_element()
    }

    /// Three or more tool rows as one: "7 tool calls · Bash, Read, Grep".
    fn render_fold(&self, kind: ChatKind, agent_id: &str, events: &[AgentEvent], calls: &[ToolRow], cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let first = &events[calls[0].call];
        let key = row_key(agent_id, 'f', first.seq);
        let open = self.chat.expanded.contains(&key);
        let id = SharedString::from(format!("{}-f-{agent_id}-{}", kind.tag(), first.seq));
        let title = div().text_size(px(12.)).text_color(t.mu).truncate().child(fold_title(events, calls));
        let rows: Vec<AnyElement> = if open { calls.iter().map(|c| self.render_tool(kind, agent_id, events, c, true, cx)).collect() } else { Vec::new() };
        div().flex().flex_col().child(self.row_header(id, open, title, move |this, cx| this.toggle_row(key.clone(), None, cx), cx)).children(rows).into_any_element()
    }

    /// The last row while the agent works: the breathing chip, what it does and for how long.
    fn render_working_row(&self, kind: ChatKind, agent: &AgentInfo, cx: &App) -> AnyElement {
        let t = tokens(cx);
        let elapsed = agent.now_since.as_deref().and_then(resume_time::parse_iso).map(|at| elapsed_label(resume_time::now_epoch() - at.epoch));
        let chip = motion::breathing(div().relative().flex_none().size(px(8.)).rounded_full().bg(t.ac), 8., t.ac, cx);
        div()
            .id(SharedString::from(format!("{}-working-{}", kind.tag(), agent.id)))
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(12.))
            .py(px(6.))
            .child(chip)
            .child(div().min_w_0().truncate().text_size(px(12.5)).text_color(t.mu).child(working_line(&agent.now, agent.status)))
            .children(elapsed.map(|e| div().flex_none().font_family(mono_font(cx)).text_size(px(11.5)).text_color(t.fa).child(e)))
            .into_any_element()
    }

    /// The floating "New message" pill at the bottom centre of a chat; none while you are at the end.
    pub(super) fn render_new_pill(&self, kind: ChatKind, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = tokens(cx);
        let follow = self.chat.follow(kind);
        let handle = self.chat_scroll(kind);
        if near_bottom(f32::from(handle.offset().y), f32::from(handle.max_offset().y), 4.0) {
            follow.unseen.set(0);
        }
        let n = follow.unseen.get();
        if n == 0 {
            return None;
        }
        let label = if n == 1 { "New message".to_string() } else { format!("{n} new messages") };
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(12.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .id(SharedString::from(format!("{}-new-pill", kind.tag())))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .pl(px(10.))
                        .pr(px(12.))
                        .py(px(6.))
                        .rounded_full()
                        .bg(t.ac)
                        .text_color(t.ac_on)
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .shadow_md()
                        .cursor_pointer()
                        .child(icon("arrow-down", 12., t.ac_on))
                        .child(label)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.chat.follow(kind).unseen.set(0);
                            this.start_follow(kind, cx);
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }

    /// The scrolling log of a chat with its pill, ready to sit in a column.
    pub(super) fn chat_scroller(&self, kind: ChatKind, id: &'static str, rows: Vec<AnyElement>, cx: &mut Context<Self>) -> Div {
        let pill = self.render_new_pill(kind, cx);
        div().relative().flex().flex_col().flex_1().min_h_0().child(
            div().id(id).flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.chat_scroll(kind)).child(div().flex().flex_col().gap(px(2.)).children(rows)),
        ).children(pill)
    }
}

// ---- clicks ----------------------------------------------------------------------------------

impl AppView {
    /// Opens or closes a row; opening a tool row asks for its detail once.
    fn toggle_row(&mut self, key: String, detail: Option<(String, String)>, cx: &mut Context<Self>) {
        if !self.chat.expanded.remove(&key) {
            self.chat.expanded.insert(key);
            if let Some(call) = detail {
                self.request_tool_detail(call);
            }
        }
        cx.notify();
    }

    fn request_tool_detail(&mut self, key: (String, String)) {
        match self.chat.details.get(&key) {
            // A finished call is fetched once; a running one, or a failed fetch, is asked again.
            Some(Detail::Ready(d)) if d.result.is_some() => return,
            Some(Detail::Loading) => return,
            _ => {}
        }
        match self.request(Command::AgentToolDetail { agent_id: key.0.clone(), call_id: key.1.clone() }) {
            Some(id) => {
                self.chat.detail_calls.insert(id, key.clone());
                self.chat.details.insert(key, Detail::Loading);
            }
            None => {
                self.chat.details.insert(key, Detail::Failed("The sidecar is not running.".into()));
            }
        }
    }

    /// The answer to `agent.toolDetail`; true when the response was one.
    pub(super) fn finish_tool_detail(&mut self, id: i64, response: &proto::Response) -> bool {
        let Some(key) = u64::try_from(id).ok().and_then(|id| self.chat.detail_calls.remove(&id)) else { return false };
        let detail = if response.ok {
            match serde_json::from_value::<ToolDetail>(response.result.clone()) {
                Ok(d) => Detail::Ready(d),
                Err(_) => Detail::Failed("The sidecar answered without the tool call.".into()),
            }
        } else {
            Detail::Failed(response.error.clone().unwrap_or_else(|| "The details of this call are not available.".into()))
        };
        self.chat.details.insert(key, detail);
        true
    }
}

// ---- composer: queue, attachments, sending ---------------------------------------------------

impl AppView {
    /// The queued messages of the agent a composer writes to, above the composer.
    pub(super) fn render_queue_tray(&self, kind: ChatKind, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = tokens(cx);
        let agent_id = self.chat_agent_id(kind)?;
        let items = self.chat.queue(&agent_id);
        if items.is_empty() {
            return None;
        }
        let editing = self.chat.composer(kind).editing.as_ref().map(|e| e.id.clone());
        let rows: Vec<AnyElement> = items
            .iter()
            .map(|item| {
                let names: Vec<String> = item.attachments.iter().map(|a| a.name.clone()).collect();
                let text = {
                    let line = first_line(&item.text);
                    match (line.is_empty(), attachments_label(&names)) {
                        (true, label) => label,
                        (false, label) if label.is_empty() => line.to_string(),
                        (false, label) => format!("{line}  \u{b7}  {label}"),
                    }
                };
                let tag = kind.tag();
                let (edit, remove, now) = ((agent_id.clone(), item.clone()), (agent_id.clone(), item.id.clone()), (agent_id.clone(), item.id.clone()));
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(10.))
                    .pr(px(4.))
                    .py(px(2.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if editing.as_deref() == Some(item.id.as_str()) { t.ac_line } else { t.line })
                    .bg(t.s1)
                    .child(icon("clock", 12., t.fa))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(t.tx2).child(text))
                    .child(IconBtn::new(SharedString::from(format!("{tag}-q-edit-{}", item.id)), "square-pen", "Edit").small().on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.begin_edit(kind, edit.0.clone(), &edit.1, window, cx)
                    })))
                    .child(IconBtn::new(SharedString::from(format!("{tag}-q-remove-{}", item.id)), "trash-2", "Remove").small().on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.queue_remove(kind, remove.0.clone(), remove.1.clone(), window, cx)
                    })))
                    .child(IconBtn::new(SharedString::from(format!("{tag}-q-now-{}", item.id)), "zap", "Send now").small().on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.request(Command::QueueSendNow { agent_id: now.0.clone(), id: now.1.clone() });
                        cx.notify();
                    })))
                    .into_any_element()
            })
            .collect();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().text_size(px(11.)).text_color(t.fa).child(format!("Queued \u{b7} {} until the agent is free", items.len())))
                .children(rows)
                .into_any_element(),
        )
    }

    /// "Editing queued message" with Save and Cancel, above the text box while one is loaded.
    pub(super) fn render_edit_banner(&self, kind: ChatKind, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = tokens(cx);
        self.chat.composer(kind).editing.as_ref()?;
        let tag = kind.tag();
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(icon("square-pen", 13., t.ac_text))
                .child(div().flex_1().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(t.ac_text).child("Editing queued message"))
                .child(Btn::new(SharedString::from(format!("{tag}-edit-cancel")), "Cancel").kind(BtnKind::Ghost).size(BtnSize::Small).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.cancel_queue_edit(kind, window, cx))))
                .child(
                    Btn::new(SharedString::from(format!("{tag}-edit-save")), "Save")
                        .kind(BtnKind::Primary)
                        .size(BtnSize::Small)
                        .icon("check")
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.send_composer(kind, false, window, cx))),
                )
                .into_any_element(),
        )
    }

    /// The images waiting to be sent, and the sentence for a refused file.
    pub(super) fn render_attachments(&self, kind: ChatKind, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = tokens(cx);
        let composer = self.chat.composer(kind);
        if composer.pending.is_empty() && composer.note.is_none() {
            return None;
        }
        let tag = kind.tag();
        let chips: Vec<AnyElement> = composer
            .pending
            .iter()
            .enumerate()
            .map(|(i, p)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pr(px(2.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(t.line2)
                    .bg(t.s2)
                    .child(div().flex_none().size(px(34.)).rounded_l(px(8.)).overflow_hidden().child(img(p.path.clone()).size_full().object_fit(ObjectFit::Cover)))
                    .child(div().max_w(px(130.)).truncate().text_size(px(11.5)).text_color(t.tx2).child(p.name.clone()))
                    .child(IconBtn::new(SharedString::from(format!("{tag}-att-remove-{i}")), "x", "Remove").small().on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let pending = &mut this.chat.composer_mut(kind).pending;
                        if i < pending.len() {
                            pending.remove(i);
                        }
                        cx.notify();
                    })))
                    .into_any_element()
            })
            .collect();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .when(!chips.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(6.)).children(chips)))
                .children(composer.note.clone().map(|n| div().text_size(px(11.5)).text_color(t.red).child(n)))
                .into_any_element(),
        )
    }

    /// Adds image files to a composer, or says why a file was refused.
    pub(super) fn add_attachments(&mut self, kind: ChatKind, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let mut refused: Vec<String> = Vec::new();
        for path in paths {
            let composer = self.chat.composer_mut(kind);
            if composer.pending.iter().any(|p| p.path == path) {
                continue;
            }
            let size = std::fs::metadata(&path).ok().filter(|m| m.is_file()).map(|m| m.len());
            match check_attachment(&path, size, composer.pending.len()) {
                Ok(_) => composer.pending.push(Pending { name: file_name(&path), path }),
                Err(why) => refused.push(why),
            }
        }
        let composer = self.chat.composer_mut(kind);
        composer.note = match refused.as_slice() {
            [] => None,
            [one] => Some(one.clone()),
            [first, rest @ ..] => Some(format!("{first} ({} more refused)", rest.len())),
        };
        cx.notify();
    }

    /// The system's file picker, for images.
    pub(super) fn pick_attachments(&mut self, kind: ChatKind, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Attach".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                let _ = this.update(cx, |this, cx| this.add_attachments(kind, paths, cx));
            }
        })
        .detach();
    }

    /// A paste into a composer: images and image files become attachments (true, nothing is inserted);
    /// anything else is left to the text box.
    pub(super) fn paste_into(&mut self, kind: ChatKind, item: &ClipboardItem, cx: &mut Context<Self>) -> bool {
        let mut paths: Vec<PathBuf> = Vec::new();
        let mut problem: Option<String> = None;
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => {
                    // Screenshots copied from Preview and many apps arrive as TIFF (or BMP): those are saved and turned into PNG.
                    let convert = matches!(image.format, ImageFormat::Tiff | ImageFormat::Bmp);
                    let ext = match image.format {
                        ImageFormat::Png => paste_extension("png"),
                        ImageFormat::Jpeg => paste_extension("jpeg"),
                        ImageFormat::Gif => paste_extension("gif"),
                        ImageFormat::Webp => paste_extension("webp"),
                        ImageFormat::Tiff => Some("tiff"),
                        ImageFormat::Bmp => Some("bmp"),
                        _ => None,
                    };
                    let Some(ext) = ext else {
                        problem = Some("That image format cannot be attached. Use PNG, JPEG, GIF or WebP.".into());
                        continue;
                    };
                    let dir = paste_dir(std::env::var("HOME").ok().as_deref());
                    let path = dir.join(format!("paste-{}.{ext}", image.id));
                    match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, &image.bytes)) {
                        Ok(()) if convert => {
                            let png = path.with_extension("png");
                            match convert_to_png(&path, &png) {
                                Ok(()) => paths.push(png),
                                Err(error) => problem = Some(format!("The pasted image could not be converted to PNG: {error}")),
                            }
                            let _ = std::fs::remove_file(&path);
                        }
                        Ok(()) => paths.push(path),
                        Err(error) => problem = Some(format!("The pasted image could not be saved: {error}")),
                    }
                }
                ClipboardEntry::ExternalPaths(files) => paths.extend(files.paths().iter().filter(|p| image_media_type(p).is_some()).cloned()),
                ClipboardEntry::String(text) => paths.extend(pasted_image_path(text.text())),
            }
        }
        if paths.is_empty() && problem.is_none() {
            return false;
        }
        paths.dedup();
        self.add_attachments(kind, paths, cx);
        if let Some(problem) = problem {
            self.chat.composer_mut(kind).note.get_or_insert(problem);
        }
        cx.notify();
        true
    }

    /// Loads a queued message into the composer.
    fn begin_edit(&mut self, kind: ChatKind, agent_id: String, item: &QueuedMessage, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.composer_input(kind);
        let draft = match &self.chat.composer(kind).editing {
            // Editing another message: keep the draft from before the first edit.
            Some(editing) => editing.draft.clone(),
            None => input.read(cx).value().to_string(),
        };
        self.chat.composer_mut(kind).editing = Some(Editing { agent_id, id: item.id.clone(), draft });
        input.update(cx, |input, cx| {
            input.set_value(item.text.clone(), window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// Puts the draft back and leaves edit mode.
    pub(super) fn cancel_queue_edit(&mut self, kind: ChatKind, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = self.chat.composer_mut(kind).editing.take() else { return };
        self.composer_input(kind).update(cx, |input, cx| input.set_value(editing.draft, window, cx));
        cx.notify();
    }

    fn queue_remove(&mut self, kind: ChatKind, agent_id: String, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.composer(kind).editing.as_ref().is_some_and(|e| e.id == id) {
            self.cancel_queue_edit(kind, window, cx);
        }
        self.request(Command::QueueRemove { agent_id, id });
        cx.notify();
    }

    /// Leaves edit mode when the message being edited is no longer queued (it was delivered, or removed elsewhere).
    pub(super) fn sync_queue_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for kind in [ChatKind::Master, ChatKind::Agent] {
            let gone = self.chat.composer(kind).editing.as_ref().is_some_and(|e| !self.chat.queue(&e.agent_id).iter().any(|q| q.id == e.id));
            if gone {
                self.cancel_queue_edit(kind, window, cx);
            }
        }
    }

    pub(super) fn composer_input(&self, kind: ChatKind) -> Entity<gpui_kit::component::input::TextareaState> {
        match kind {
            ChatKind::Master => self.master_input.clone(),
            ChatKind::Agent => self.agent_input.clone(),
        }
    }

    /// Sends what a composer holds: the text and the images, with `now` to interrupt first. While a queued
    /// message is loaded it saves that instead.
    pub(super) fn send_composer(&mut self, kind: ChatKind, now: bool, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.composer_input(kind);
        let text = input.read(cx).value().trim().to_string();
        if let Some(editing) = self.chat.composer(kind).editing.clone() {
            if text.is_empty() {
                return;
            }
            self.request(Command::QueueEdit { agent_id: editing.agent_id, id: editing.id, text });
            self.cancel_queue_edit(kind, window, cx);
            return;
        }
        let attachments: Vec<String> = self.chat.composer(kind).pending.iter().map(|p| p.path.to_string_lossy().into_owned()).collect();
        if text.is_empty() && attachments.is_empty() {
            return;
        }
        match kind {
            ChatKind::Master => {
                self.request(Command::MasterSend { text, attachments, now });
            }
            ChatKind::Agent => {
                let Some(agent) = self.selected_agent().filter(|a| a.takes_messages()) else { return };
                let agent_id = agent.id.clone();
                self.request(Command::AgentSend { agent_id, text, attachments, now });
            }
        }
        input.update(cx, |input, cx| input.set_value("", window, cx));
        let composer = self.chat.composer_mut(kind);
        composer.pending.clear();
        composer.note = None;
        self.scroll_after_send(kind, cx);
        cx.notify();
    }

    /// The buttons of a composer that attach and interrupt, for the footer.
    pub(super) fn render_attach_button(&self, kind: ChatKind, cx: &mut Context<Self>) -> IconBtn {
        IconBtn::new(SharedString::from(format!("{}-attach", kind.tag())), "paperclip", "Attach images").small().on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pick_attachments(kind, cx)))
    }

    /// Whether the agent of this composer is working, so "Interrupt and send" shows.
    pub(super) fn composer_busy(&self, kind: ChatKind) -> bool {
        match kind {
            ChatKind::Master => self.master(),
            ChatKind::Agent => self.selected_agent(),
        }
        .is_some_and(|a| is_working(a.status))
    }
}

/// Drop and key handling every composer shares: images dropped on it attach, ⌥↵ sends with `now`.
pub(super) fn composer_events(frame: Div, kind: ChatKind, id: SharedString, cx: &mut Context<AppView>) -> Stateful<Div> {
    let t = tokens(cx);
    frame
        .id(id)
        .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(t.ac))
        .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| this.add_attachments(kind, paths.paths().to_vec(), cx)))
        .capture_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
            let k = &event.keystroke;
            if k.key == "enter" && k.modifiers.alt && !k.modifiers.shift && !k.modifiers.platform {
                this.send_composer(kind, true, window, cx);
                cx.stop_propagation();
            }
        }))
}

/// Writes `to` as a PNG of the picture in `from`, with the converter every Mac has.
fn convert_to_png(from: &Path, to: &Path) -> Result<(), String> {
    let output = std::process::Command::new("/usr/bin/sips").args(["-s", "format", "png"]).arg(from).arg("--out").arg(to).output().map_err(|e| e.to_string())?;
    if output.status.success() && to.exists() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).lines().next().unwrap_or("sips failed").to_string())
    }
}

/// The paste hook of a composer's text box.
pub(super) fn paste_hook(kind: ChatKind, cx: &mut Context<AppView>) -> impl Fn(&ClipboardItem, &mut Window, &mut App) -> bool + 'static {
    let view = cx.entity();
    move |item, _, cx| view.update(cx, |this, cx| this.paste_into(kind, item, cx))
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::ChatState;
    use core::prelude::v1::test;
    use metal_protocol::{AgentEvent, EventKind};

    #[test]
    fn a_half_typed_reply_closes_its_open_marks() {
        use super::close_markdown;
        assert_eq!(close_markdown("Pass it on to **Le"), "Pass it on to **Le**");
        assert_eq!(close_markdown("goes into `src/ht"), "goes into `src/ht`");
        assert_eq!(close_markdown("**Leader** and `x` done"), "**Leader** and `x` done");
        assert_eq!(close_markdown("a `**` c"), "a `**` c", "marks inside code do not count");
        assert_eq!(close_markdown("```rs\nlet a"), "```rs\nlet a");
    }

    fn finished(block: Option<&str>, seq: u32, text: &str) -> AgentEvent {
        AgentEvent {
            agent_id: "a1".into(),
            seq,
            time: "2026-12-08T10:00:00.000+01:00".into(),
            kind: EventKind::Assistant,
            text: text.into(),
            tool: None,
            from: None,
            block_id: block.map(String::from),
            call_id: None,
            attachments: vec![],
        }
    }

    fn all(_: &str) -> bool {
        true
    }

    #[test]
    fn a_streamed_block_types_on_and_the_finished_line_carries_the_reveal_on() {
        let mut chat = ChatState::default();
        assert!(chat.add_delta("a1", "b1", "Hello, wor"));
        assert!(!chat.add_delta("a1", "b1", "ld"));
        assert_eq!(chat.in_progress("a1").count(), 1);
        // 100 ms at the minimum pace is 6 characters; the gap of 12 closes at 12 / 0.25 s = 48 a second, so the minimum rules.
        chat.advance(100.0, false, &all);
        assert_eq!(chat.revealed("a1", "b1"), Some("Hello,"));
        // The finished line replaces the buffer; the count carries on, no jump back to 0 and none to the end.
        chat.finish_block(&finished(Some("b1"), 7, "Hello, world! More text follows here."));
        assert_eq!(chat.in_progress("a1").count(), 0, "the block is now a line of the transcript");
        assert_eq!(chat.revealed("a1", "b1"), Some("Hello,"));
        for _ in 0..100 {
            chat.advance(33.0, false, &all);
        }
        assert_eq!(chat.revealed("a1", "b1"), None, "a complete reveal is dropped; the line shows its own text");
    }

    #[test]
    fn a_finished_line_with_no_deltas_types_from_the_start_and_history_is_not_typed() {
        let mut chat = ChatState::default();
        chat.finish_block(&finished(None, 3, "Whole at once"));
        assert_eq!(chat.revealed("a1", "seq-3"), Some(""));
        chat.advance(50.0, false, &all);
        assert_eq!(chat.revealed("a1", "seq-3"), Some("Who"));
        assert_eq!(chat.revealed("a1", "seq-9"), None, "a line that was never streamed is shown whole");
    }

    #[test]
    fn reduce_motion_shows_everything_and_unwatched_blocks_are_dropped() {
        let mut chat = ChatState::default();
        chat.finish_block(&finished(Some("b1"), 1, "Text"));
        chat.advance(0.0, true, &all);
        assert_eq!(chat.revealed("a1", "b1"), None);
        chat.finish_block(&finished(Some("b2"), 2, "Text"));
        chat.advance(16.0, false, &|_| false);
        assert_eq!(chat.revealed("a1", "b2"), None);
        // A block that streams for an agent nobody watches is kept until its line arrives, then forgotten.
        chat.add_delta("a2", "b3", "partial");
        chat.advance(16.0, false, &|_| false);
        assert_eq!(chat.in_progress("a2").count(), 1);
        chat.forget_block(&AgentEvent { agent_id: "a2".into(), ..finished(Some("b3"), 4, "partial text") });
        assert_eq!(chat.in_progress("a2").count(), 0);
        // An agent that stopped mid-stream leaves nothing half way.
        chat.add_delta("a3", "b4", "cut off");
        chat.drop_unfinished("a3");
        assert_eq!(chat.in_progress("a3").count(), 0);
    }
}
