//! The Timeline screen: every message between agents and the user in this run, who talks to
//! whom, and the loop guard. The pure parts come first and are unit tested.

use std::collections::HashMap;

use super::memory::FilterBox;
use super::*;
use crate::ui::components::{TagKind, bar, card, empty_state, mono_font, section_label, tag};
use crate::ui::theme::tokens;
use crate::ui::{HBarRow, HBars};
use proto::{Message, MessageKind};

/// How many pairs the "Who talks to whom" card lists.
const MAX_PAIRS: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Spawns,
    Results,
    /// Asks and their replies.
    Asks,
    WithYou,
    /// Notes written to the project's memory, and artifacts handed to other agents.
    Memory,
}

impl Filter {
    pub const ALL: [Filter; 6] = [Filter::All, Filter::Spawns, Filter::Results, Filter::Asks, Filter::WithYou, Filter::Memory];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Spawns => "Spawns",
            Self::Results => "Results",
            Self::Asks => "Asks",
            Self::WithYou => "With you",
            Self::Memory => "Memory",
        }
    }

    pub fn matches(self, kind: MessageKind) -> bool {
        match self {
            Self::All => true,
            Self::Spawns => kind == MessageKind::Spawn,
            Self::Results => kind == MessageKind::Result,
            Self::Asks => matches!(kind, MessageKind::Ask | MessageKind::Reply),
            Self::WithYou => kind == MessageKind::You,
            Self::Memory => matches!(kind, MessageKind::Memory | MessageKind::Artifact),
        }
    }
}

/// True when every word the user typed appears, in any order, in the message's sender, receiver or
/// text (case and accents do not matter, as in the sidecar's search); an empty query matches
/// everything.
pub fn matches_query(message: &Message, query: &str) -> bool {
    let words = super::palette::rank::words(query);
    if words.is_empty() {
        return true;
    }
    let fields = [super::palette::rank::fold(&message.from), super::palette::rank::fold(&message.to), super::palette::rank::fold(&message.text)];
    words.iter().all(|w| fields.iter().any(|f| f.contains(w.as_str())))
}

/// How many messages each filter shows, in the order of [`Filter::ALL`].
pub fn counts(messages: &[Message]) -> [usize; 6] {
    Filter::ALL.map(|f| messages.iter().filter(|m| f.matches(m.kind)).count())
}

pub fn kind_label(kind: MessageKind) -> &'static str {
    match kind {
        MessageKind::Spawn => "spawn",
        MessageKind::Result => "result",
        MessageKind::Ask => "ask",
        MessageKind::Reply => "reply",
        MessageKind::You => "you",
        MessageKind::Memory => "memory",
        MessageKind::Artifact => "artifact",
    }
}

/// An agent id, or `None` for the user.
type Endpoint<'a> = Option<&'a str>;

/// The same key for both directions between two endpoints.
fn pair_key<'a>(a: Endpoint<'a>, b: Endpoint<'a>) -> (Endpoint<'a>, Endpoint<'a>) {
    if a <= b { (a, b) } else { (b, a) }
}

/// One unordered pair of endpoints and how many messages went between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairCount {
    /// The two endpoint ids; `None` is the user. The smaller one comes first, so a pair with the user has it first.
    pub ends: (Option<String>, Option<String>),
    /// "A ↔ B" with the user as "you", last.
    pub label: String,
    pub count: usize,
}

/// Unordered pairs with the number of messages between them, most first (ties keep the order of
/// first appearance), at most `limit`.
pub fn pairs_with_ids(messages: &[Message], limit: usize) -> Vec<PairCount> {
    let mut index: HashMap<(Endpoint, Endpoint), usize> = HashMap::new();
    let mut pairs: Vec<PairCount> = Vec::new();
    for m in messages {
        let (from, to) = (m.from_id.as_deref(), m.to_id.as_deref());
        // A note or an artifact is written to the project, not to the user, although it has no receiving agent.
        if from == to || matches!(m.kind, MessageKind::Memory | MessageKind::Artifact) {
            continue;
        }
        let key = pair_key(from, to);
        let ix = *index.entry(key).or_insert_with(|| {
            let (first, second) = match (from, to) {
                (None, _) => (&m.to, "you"),
                (_, None) => (&m.from, "you"),
                _ => (&m.from, m.to.as_str()),
            };
            pairs.push(PairCount {
                ends: (key.0.map(str::to_string), key.1.map(str::to_string)),
                label: format!("{first} \u{2194} {second}"),
                count: 0,
            });
            pairs.len() - 1
        });
        pairs[ix].count += 1;
    }
    pairs.sort_by(|a, b| b.count.cmp(&a.count)); // stable: ties keep first appearance
    pairs.truncate(limit);
    pairs
}

/// The pairs of the "Who talks to whom" card: at most [`MAX_PAIRS`], with a label and a count.
pub fn pair_counts(messages: &[Message]) -> Vec<(String, usize)> {
    pairs_with_ids(messages, MAX_PAIRS).into_iter().map(|p| (p.label, p.count)).collect()
}

/// The `ask` messages of each pair of agents, either direction, the user excluded, most first (ties
/// keep the order of first appearance). This is what the loop guard counts against the limit.
pub fn asks_by_pair(messages: &[Message]) -> Vec<PairCount> {
    let mut index: HashMap<(Endpoint, Endpoint), usize> = HashMap::new();
    let mut pairs: Vec<PairCount> = Vec::new();
    for m in messages.iter().filter(|m| m.kind == MessageKind::Ask) {
        let (Some(from), Some(to)) = (m.from_id.as_deref(), m.to_id.as_deref()) else { continue };
        if from == to {
            continue;
        }
        let key = pair_key(Some(from), Some(to));
        let ix = *index.entry(key).or_insert_with(|| {
            let (first, second) = if from <= to { (&m.from, &m.to) } else { (&m.to, &m.from) };
            pairs.push(PairCount { ends: (key.0.map(str::to_string), key.1.map(str::to_string)), label: format!("{first} \u{2194} {second}"), count: 0 });
            pairs.len() - 1
        });
        pairs[ix].count += 1;
    }
    pairs.sort_by(|a, b| b.count.cmp(&a.count));
    pairs
}

/// The Timeline holds at most this many messages, the newest ones of the current run (the sidecar keeps the same number).
pub const MAX_TIMELINE_MESSAGES: usize = 1000;

/// Drops the oldest messages beyond `max`. True when any were dropped.
pub fn trim_messages(messages: &mut Vec<Message>, max: usize) -> bool {
    let extra = messages.len().saturating_sub(max);
    messages.drain(..extra);
    extra > 0
}

/// The largest number of `ask` messages between one pair of agents, either direction, the user excluded.
#[cfg(test)]
pub fn max_asks_per_pair(messages: &[Message]) -> usize {
    asks_by_pair(messages).first().map_or(0, |p| p.count)
}

/// How close a pair is to the loop guard's limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardLevel {
    Low,
    /// Three fifths of the limit or more.
    High,
    /// At the limit: the next ask is refused.
    Full,
}

pub fn guard_level(asks: usize, limit: u32) -> GuardLevel {
    if limit > 0 && asks >= limit as usize {
        GuardLevel::Full
    } else if limit > 0 && asks * 5 >= limit as usize * 3 {
        GuardLevel::High
    } else {
        GuardLevel::Low
    }
}

/// The text of a message time with seconds: "22:06:02".
pub fn clock_seconds(time: &str) -> String {
    time.chars().skip(11).take(8).collect()
}

/// True when a scrolled list shows its start (the newest message). `offset_y` is zero or negative.
pub fn is_at_top(offset_y: f32) -> bool {
    offset_y >= -2.
}

/// Key of the docked run panel's timeline list in the scroll store.
pub(super) const PANEL_KEY: &str = "timeline:panel";

impl AppView {
    /// Shows the newest message, at the top of both lists (the screen's and the run panel's).
    pub(super) fn timeline_to_newest(&self) {
        self.timeline_scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.scrolls.handle(PANEL_KEY).set_offset(gpui::point(px(0.), px(0.)));
    }

    /// The "Filter by agent or text" box; it is made the first time the timeline is drawn.
    pub(super) fn timeline_query_box(&self, cx: &mut Context<Self>) -> Entity<FilterBox> {
        if let Some(existing) = super::screen_state::with(cx, |s| s.timeline_query.clone()) {
            return existing;
        }
        let made = cx.new(|_| FilterBox::custom("Filter by agent or text", 200.));
        cx.observe(&made, |this, _, cx| {
            this.timeline_to_newest();
            cx.notify();
        })
        .detach();
        super::screen_state::with(cx, |s| s.timeline_query = Some(made.clone()));
        made
    }

    /// The segmented filter above the list.
    fn render_timeline_filter(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let counts = counts(&self.messages);
        let items: Vec<AnyElement> = Filter::ALL
            .iter()
            .zip(counts)
            .map(|(&filter, n)| {
                seg_item(("filter", filter as usize), format!("{} {n}", filter.label()), self.timeline_filter == filter, false, cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.timeline_filter = filter;
                        this.timeline_to_newest();
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        seg_group(items, cx)
    }

    /// One row of the list. The compact form (inside the run panel) puts the text under the names.
    fn render_message(&self, message: &Message, ix: usize, compact: bool, cx: &App) -> AnyElement {
        let t = tokens(cx);
        let (kind, icon_name) = match message.kind {
            MessageKind::Spawn => (TagKind::Info, Some("plus")),
            MessageKind::Reply => (TagKind::Neutral, Some("arrow-up")),
            MessageKind::Ask => (TagKind::Neutral, Some("message-circle-question")),
            MessageKind::Result => (TagKind::Success, Some("check")),
            MessageKind::You => (TagKind::Amber, Some("users")),
            MessageKind::Memory => (TagKind::Paused, Some("file-text")),
            MessageKind::Artifact => (TagKind::Neutral, Some("package")),
        };
        let time = div().flex_none().w(px(64.)).font_family(mono_font(cx)).text_size(px(11.)).text_color(t.fa).child(clock_seconds(&message.time));
        let names = div().min_w_0().truncate().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(t.tx).child(format!("{} \u{2192} {}", message.from, message.to));
        let label = tag(kind_label(message.kind), kind, icon_name, cx);
        if compact {
            return div()
                .id(("message", ix))
                .flex()
                .flex_col()
                .gap(px(3.))
                .py(px(8.))
                .border_b_1()
                .border_color(t.line)
                .child(div().flex().items_center().gap(px(8.)).child(time).child(div().flex_1().min_w_0().child(names)).child(label))
                .child(div().text_size(px(12.)).line_height(relative(1.4)).text_color(t.tx2).child(message.text.clone()))
                .into_any_element();
        }
        div()
            .id(("message", ix))
            .flex()
            .items_center()
            .gap(px(10.))
            .min_h(px(34.))
            .px(px(12.))
            .py(px(4.))
            .border_b_1()
            .border_color(t.line)
            .child(time)
            .child(div().flex_none().w(px(250.)).min_w_0().child(names))
            .child(div().flex_none().w(px(84.)).child(label))
            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(t.tx2).child(message.text.clone()))
            .into_any_element()
    }

    pub(super) fn render_timeline(&self, cx: &mut Context<Self>) -> AnyElement {
        self.render_timeline_in(false, cx)
    }

    /// The aside: who talks most, and the loop guard.
    fn render_timeline_aside(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let pairs = pair_counts(&self.messages);
        let talk: Vec<HBarRow> = pairs.iter().take(5).map(|(label, n)| HBarRow::new(label.clone(), *n as f32, n.to_string())).collect();
        let limit = self.limits.asks_per_pair;
        let asks = asks_by_pair(&self.messages);
        let guard_rows: Vec<AnyElement> = asks
            .iter()
            .take(3)
            .enumerate()
            .map(|(ix, pair)| {
                let level = guard_level(pair.count, limit);
                let color = match level {
                    GuardLevel::Low => t.ac,
                    GuardLevel::High => t.amb,
                    GuardLevel::Full => t.red,
                };
                div()
                    .id(("guard-pair", ix))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_none().w(px(150.)).truncate().text_size(px(12.)).text_color(t.tx2).child(pair.label.clone()))
                    .child(div().flex_1().min_w_0().child(bar((pair.count as f32 / limit.max(1) as f32).min(1.), color, 6., cx)))
                    .child(div().flex_none().w(px(30.)).text_right().font_family(mono_font(cx)).text_size(px(11.)).text_color(if level == GuardLevel::Low { t.mu } else { color }).child(format!("{}/{limit}", pair.count)))
                    .into_any_element()
            })
            .collect();
        let figure_card = |title: &'static str, value: String, note: &'static str, cx: &App| {
            card(cx)
                .px(px(12.))
                .py(px(10.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(px(11.)).text_color(t.fa).child(title))
                .child(div().font_family(mono_font(cx)).text_size(px(19.)).text_color(t.tx).child(value))
                .child(div().text_size(px(11.)).text_color(t.mu).child(note))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .px(px(16.))
            .py(px(16.))
            .child(section_label("Who talks most", cx))
            .child(if talk.is_empty() {
                div().text_size(px(12.)).text_color(t.mu).child("No pairs yet. Counts appear as agents write to each other.").into_any_element()
            } else {
                HBars::new(talk).label_width(158.).id("timeline-talk").into_any_element()
            })
            .child(
                div()
                    .id("see-graph")
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(t.ac)
                    .child("See it on the graph")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.open_screen(Route::Graph, cx);
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(section_label("Loop guard", cx))
                    .child(div().text_size(px(11.5)).text_color(t.mu).child(format!("Asks used per agent pair, out of {limit} allowed."))),
            )
            .child(if guard_rows.is_empty() {
                div().text_size(px(12.)).text_color(t.mu).child("No agent has asked another yet.").into_any_element()
            } else {
                div().flex().flex_col().gap(px(8.)).children(guard_rows).into_any_element()
            })
            .child(figure_card("An ask waits", format!("{} min", self.limits.ask_timeout_minutes), "then it expires", cx))
            .child(
                div()
                    .id("change-limits")
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(t.ac)
                    .child("Change limits in Settings \u{2192}")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if this.open_screen(Route::Settings, cx) {
                            super::screen_state::with(cx, |s| s.settings_tab = super::settings::SettingsTab::Limits);
                            cx.notify();
                        }
                    })),
            )
            .into_any_element()
    }

    /// The timeline. `compact` is the form inside the run panel: the message list alone, the aside
    /// (who talks most, loop guard) stays on the full-width screen.
    pub(super) fn render_timeline_in(&self, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let query_box = self.timeline_query_box(cx);
        let query = query_box.read(cx).value(cx);
        let shown: Vec<&Message> = self.messages.iter().filter(|m| self.timeline_filter.matches(m.kind) && matches_query(m, &query)).collect();
        let rows: Vec<AnyElement> = shown.iter().rev().enumerate().map(|(ix, m)| self.render_message(m, ix, compact, cx)).collect();
        let footer = if self.messages.len() >= MAX_TIMELINE_MESSAGES {
            format!("{} of {} messages in this run (older ones not shown)", shown.len(), self.messages.len())
        } else {
            format!("{} of {} messages in this run", shown.len(), self.messages.len())
        };
        // The row above the table: the kinds, and the box (the box alone in the run panel).
        let filter_row = div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .pb(px(12.))
            .when(!compact, |d| d.child(self.render_timeline_filter(cx)).child(div().flex_1()))
            .child(div().when(compact, |d| d.flex_1()).child(query_box));
        let empty = self.messages.is_empty();

        let list = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .when(compact, |d| d.px(px(12.)).py(px(8.)))
            .when(!compact, |d| d.px(px(18.)).py(px(14.)))
            .child(filter_row)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(t.line)
                    .bg(t.s1)
                    .overflow_hidden()
                    .child(if empty {
                        div()
                            .flex()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .p(px(24.))
                            .child(empty_state(
                                "chart-gantt",
                                "No messages yet",
                                "Messages appear here as agents are started, report their results, ask each other and write to you or to the project's notes.",
                                None,
                                cx,
                            ))
                            .into_any_element()
                    } else {
                        div().id("timeline-list").flex_1().min_h_0().overflow_y_scroll().track_scroll(&if compact { self.scrolls.handle(PANEL_KEY) } else { self.timeline_scroll.clone() }).children(rows).into_any_element()
                    })
                    .when(!empty, |d| d.child(div().flex_none().px(px(12.)).py(px(7.)).border_t_1().border_color(t.line).text_size(px(11.5)).text_color(t.mu).child(footer))),
            );
        div()
            .id("timeline")
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(list)
            .when(!compact, |row| {
                row.child(
                    div()
                        .id("timeline-aside")
                        .flex_none()
                        .w(px(crate::ui::aside_width(330.)))
                        .h_full()
                        .overflow_y_scroll()
                        .bg(t.side)
                        .border_l_1()
                        .border_color(t.line)
                        .child(self.render_timeline_aside(cx)),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::{Filter, GuardLevel, asks_by_pair, clock_seconds, counts, guard_level, is_at_top, matches_query, max_asks_per_pair, pair_counts, trim_messages};
    use metal_protocol::{Message, MessageKind};

    #[test]
    fn the_list_keeps_the_newest_messages_only() {
        let mut list: Vec<Message> = (0..1001).map(|i| msg(i, None, None, MessageKind::You)).collect();
        assert!(trim_messages(&mut list, 1000));
        assert_eq!((list.len(), list[0].seq, list[999].seq), (1000, 1, 1000));
        // Within the limit nothing is dropped.
        assert!(!trim_messages(&mut list, 1000));
        assert_eq!(list.len(), 1000);
        assert!(!trim_messages(&mut Vec::new(), 1000));
    }

    #[test]
    fn the_filter_box_matches_names_and_text_in_any_case() {
        let mut m = msg(1, Some("a1"), Some("a2"), MessageKind::Ask);
        m.text = "Does governor support a keyed limiter?".into();
        assert!(matches_query(&m, ""));
        assert!(matches_query(&m, "  "));
        assert!(matches_query(&m, "GOVERNOR"));
        assert!(matches_query(&m, "agent a2"));
        assert!(!matches_query(&m, "redis"));
    }

    #[test]
    fn several_words_match_in_any_order_and_all_must_occur() {
        let mut m = msg(1, Some("a1"), Some("a2"), MessageKind::Ask);
        m.text = "Using one MULTI so the counter can't drift".into();
        assert!(matches_query(&m, "counter multi"));
        assert!(matches_query(&m, "  DRIFT   one "));
        assert!(matches_query(&m, "agent a1 drift"));
        assert!(!matches_query(&m, "counter redis"));
        m.text = "Zażółć gęślą".into();
        assert!(matches_query(&m, "zazolc gesla"));
    }

    fn msg(seq: i64, from: Option<&str>, to: Option<&str>, kind: MessageKind) -> Message {
        let name = |id: Option<&str>| id.map_or("You".to_string(), |i| format!("Agent {i}"));
        Message {
            seq,
            time: "2026-12-07T09:00:00.000+01:00".into(),
            from_id: from.map(str::to_string),
            from: name(from),
            to_id: to.map(str::to_string),
            to: name(to),
            kind,
            text: String::new(),
        }
    }

    fn sample() -> Vec<Message> {
        use MessageKind::*;
        vec![
            msg(0, None, Some("a1"), You),
            msg(1, Some("a1"), Some("a2"), Spawn),
            msg(2, Some("a2"), Some("a3"), Ask),
            msg(3, Some("a3"), Some("a2"), Reply),
            msg(4, Some("a3"), Some("a2"), Ask),
            msg(5, Some("a2"), Some("a1"), Result),
            msg(6, Some("a1"), None, You),
            msg(7, Some("a3"), None, Memory),
            msg(8, Some("a3"), None, Artifact),
        ]
    }

    #[test]
    fn filters_match_kinds() {
        assert!(Filter::Asks.matches(MessageKind::Reply));
        assert!(Filter::Asks.matches(MessageKind::Ask));
        assert!(!Filter::Asks.matches(MessageKind::Result));
        assert!(Filter::WithYou.matches(MessageKind::You));
        assert!(!Filter::Spawns.matches(MessageKind::You));
        assert!(Filter::All.matches(MessageKind::Memory));
        assert!(Filter::Memory.matches(MessageKind::Memory));
        assert!(!Filter::WithYou.matches(MessageKind::Memory));
        assert!(!Filter::Memory.matches(MessageKind::You));
        assert_eq!(super::kind_label(MessageKind::Memory), "memory");
        // Artifacts count under Memory, with the notes.
        assert!(Filter::Memory.matches(MessageKind::Artifact));
        assert!(Filter::All.matches(MessageKind::Artifact));
        assert!(!Filter::WithYou.matches(MessageKind::Artifact));
        assert_eq!(super::kind_label(MessageKind::Artifact), "artifact");
    }

    #[test]
    fn counts_follow_the_filter_order() {
        // All, Spawns, Results, Asks (ask + reply), With you, Memory
        assert_eq!(counts(&sample()), [9, 1, 1, 3, 2, 2]);
        assert_eq!(counts(&[]), [0; 6]);
    }

    #[test]
    fn pairs_are_unordered_and_sorted_by_count() {
        let pairs = pair_counts(&sample());
        assert_eq!(
            pairs,
            vec![
                ("Agent a2 \u{2194} Agent a3".to_string(), 3),
                ("Agent a1 \u{2194} you".to_string(), 2),
                ("Agent a1 \u{2194} Agent a2".to_string(), 2),
            ]
        );
    }

    #[test]
    fn pairs_carry_the_ids_and_the_cap_is_a_parameter() {
        let all = super::pairs_with_ids(&sample(), usize::MAX);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].ends, (Some("a2".to_string()), Some("a3".to_string())));
        assert_eq!(all[1].ends, (None, Some("a1".to_string())));
        assert_eq!(all[1].count, 2);
        assert_eq!(super::pairs_with_ids(&sample(), 1).len(), 1);
    }

    #[test]
    fn memory_writes_are_not_a_pair_with_the_user() {
        assert!(pair_counts(&[msg(0, Some("a1"), None, MessageKind::Memory)]).is_empty());
        assert!(pair_counts(&[msg(0, Some("a1"), None, MessageKind::Artifact)]).is_empty());
    }

    #[test]
    fn user_is_named_you_and_listed_last_in_a_label() {
        let pairs = pair_counts(&[msg(0, None, Some("a1"), MessageKind::You)]);
        assert_eq!(pairs, vec![("Agent a1 \u{2194} you".to_string(), 1)]);
    }

    #[test]
    fn pairs_are_capped_at_eight() {
        let many: Vec<Message> = (0..12).map(|i| msg(i, Some("a0"), Some(&format!("b{i}")), MessageKind::Spawn)).collect();
        assert_eq!(pair_counts(&many).len(), 8);
    }

    #[test]
    fn loop_guard_counts_asks_in_both_directions_and_skips_the_user() {
        // a2 asks a3 once, a3 asks a2 once: two asks for the pair; the reply does not count.
        assert_eq!(max_asks_per_pair(&sample()), 2);
        assert_eq!(max_asks_per_pair(&[msg(0, None, Some("a1"), MessageKind::Ask), msg(1, Some("a1"), None, MessageKind::Ask)]), 0);
        assert_eq!(max_asks_per_pair(&[]), 0);
    }

    #[test]
    fn asks_are_counted_per_pair_and_ranked() {
        use MessageKind::*;
        let list = vec![
            msg(0, Some("a2"), Some("a3"), Ask),
            msg(1, Some("a3"), Some("a2"), Ask),
            msg(2, Some("a1"), Some("a2"), Ask),
            msg(3, Some("a3"), Some("a2"), Reply),
            msg(4, None, Some("a1"), Ask),
        ];
        let pairs = asks_by_pair(&list);
        assert_eq!(pairs.len(), 2);
        assert_eq!((pairs[0].label.as_str(), pairs[0].count), ("Agent a2 \u{2194} Agent a3", 2));
        assert_eq!((pairs[1].label.as_str(), pairs[1].count), ("Agent a1 \u{2194} Agent a2", 1));
        assert_eq!(max_asks_per_pair(&list), 2);
        assert!(asks_by_pair(&[]).is_empty());
    }

    #[test]
    fn the_guard_warns_at_three_fifths_and_stops_at_the_limit() {
        assert_eq!(guard_level(0, 5), GuardLevel::Low);
        assert_eq!(guard_level(2, 5), GuardLevel::Low);
        assert_eq!(guard_level(3, 5), GuardLevel::High);
        assert_eq!(guard_level(4, 5), GuardLevel::High);
        assert_eq!(guard_level(5, 5), GuardLevel::Full);
        assert_eq!(guard_level(9, 5), GuardLevel::Full);
        assert_eq!(guard_level(3, 0), GuardLevel::Low);
    }

    #[test]
    fn the_time_has_seconds() {
        assert_eq!(clock_seconds("2026-12-07T22:06:02.000+01:00"), "22:06:02");
        assert_eq!(clock_seconds(""), "");
    }

    #[test]
    fn top_detection() {
        assert!(is_at_top(0.));
        assert!(is_at_top(-1.));
        assert!(!is_at_top(-100.));
    }
}
