//! The Timeline screen: every message between agents and the user in this run, who talks to
//! whom, and the loop guard. The pure parts come first and are unit tested.

use std::collections::HashMap;

use super::*;
use proto::{Message, MessageKind};

/// How many pairs the "Who talks to whom" card lists.
const MAX_PAIRS: usize = 8;
/// Width of the longest bar in that card.
const MAX_BAR: f32 = 48.;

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
    /// "A and B" with the user as "you", last.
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
                label: format!("{first} and {second}"),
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

/// The largest number of `ask` messages between one pair of agents, either direction, the user excluded.
pub fn max_asks_per_pair(messages: &[Message]) -> usize {
    let mut asks: HashMap<(Endpoint, Endpoint), usize> = HashMap::new();
    for m in messages.iter().filter(|m| m.kind == MessageKind::Ask) {
        if let (Some(from), Some(to)) = (m.from_id.as_deref(), m.to_id.as_deref()) {
            *asks.entry(pair_key(Some(from), Some(to))).or_default() += 1;
        }
    }
    asks.values().copied().max().unwrap_or(0)
}

/// Bar width in pixels for a count, proportional to the largest count.
pub fn bar_width(count: usize, max: usize) -> f32 {
    if max == 0 { 0. } else { MAX_BAR * count as f32 / max as f32 }
}

/// True when a scrolled list shows its end. `offset_y` is zero or negative, `max_y` the scrollable
/// distance; a list that does not scroll is at its end.
pub fn is_at_bottom(offset_y: f32, max_y: f32) -> bool {
    max_y <= 0. || -offset_y >= max_y - 2.
}

impl AppView {
    pub(super) fn timeline_at_bottom(&self) -> bool {
        is_at_bottom(f32::from(self.timeline_scroll.offset().y), f32::from(self.timeline_scroll.max_offset().y))
    }

    /// The segmented filter shown in the toolbar.
    pub(super) fn render_timeline_filter(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let counts = counts(&self.messages);
        let items: Vec<AnyElement> = Filter::ALL
            .iter()
            .zip(counts)
            .map(|(&filter, n)| {
                seg_item(("filter", filter as usize), format!("{} {n}", filter.label()), self.timeline_filter == filter, false, cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.timeline_filter = filter;
                        this.timeline_scroll.scroll_to_bottom();
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        seg_group(items, cx)
    }

    fn render_message(&self, message: &Message, ix: usize, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let (muted, secondary) = (theme.muted_foreground, theme.secondary);
        let tag_color = match message.kind {
            MessageKind::Ask | MessageKind::Reply => theme.warning,
            MessageKind::You => theme.link,
            _ => theme.foreground,
        };
        h_flex()
            .id(("message", ix))
            .flex_wrap()
            .gap_x_3()
            .gap_y_1()
            .items_start()
            .py_2()
            .child(div().w(px(40.)).flex_none().whitespace_nowrap().text_xs().text_color(muted).child(resume_time::clock(&message.time)))
            .child(
                div()
                    .w(px(160.))
                    .flex_none()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(format!("{} \u{2192} {}", message.from, message.to)),
            )
            .child(
                // The tag keeps the width of its text: no shrinking, no wrapping.
                h_flex().w(px(72.)).flex_none().child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .px_2()
                        .rounded_full()
                        .bg(secondary)
                        .text_xs()
                        .text_color(tag_color)
                        .child(kind_label(message.kind)),
                ),
            )
            // Goes under the other columns when the card is too narrow for it to read well.
            .child(div().flex_1().min_w(px(220.)).overflow_hidden().child(message.text.clone()))
            .into_any_element()
    }

    fn render_aside_card(&self, title: &'static str, cx: &App) -> Div {
        let border = cx.theme().border;
        v_flex()
            .p_3()
            .gap_2()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
    }

    pub(super) fn render_timeline(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, link) = (theme.border, theme.muted_foreground, theme.link);
        let shown: Vec<&Message> = self.messages.iter().filter(|m| self.timeline_filter.matches(m.kind)).collect();
        let rows: Vec<AnyElement> = shown.iter().enumerate().map(|(ix, m)| self.render_message(m, ix, cx)).collect();
        let footer = format!("{} of {} messages in this run", shown.len(), self.messages.len());
        let empty = self.messages.is_empty();

        let pairs = pair_counts(&self.messages);
        let most = pairs.iter().map(|p| p.1).max().unwrap_or(0);
        let pair_rows: Vec<AnyElement> = pairs
            .into_iter()
            .map(|(label, n)| {
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().min_w_0().child(label))
                    .child(div().h(px(5.)).w(px(bar_width(n, most))).flex_none().rounded_full().bg(link))
                    .child(div().w(px(24.)).flex_none().text_xs().text_color(muted).text_right().child(n.to_string()))
                    .into_any_element()
            })
            .collect();

        let asks = max_asks_per_pair(&self.messages);
        h_flex()
            .id("timeline")
            .flex_1()
            .min_w_0()
            .h_full()
            .p_4()
            .gap_4()
            .items_start()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .child(
                        div()
                            .id("timeline-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.timeline_scroll)
                            .px_3()
                            .children(rows)
                            .when(empty, |d| {
                                d.child(
                                    div()
                                        .py_3()
                                        .text_color(muted)
                                        .child("No messages yet. They appear here as agents are started, report and ask."),
                                )
                            }),
                    )
                    .child(div().px_3().py_2().border_t_1().border_color(border).text_sm().text_color(muted).child(footer)),
            )
            .child(
                v_flex()
                    .id("timeline-aside")
                    .w(px(280.))
                    .flex_none()
                    .max_h_full()
                    .overflow_y_scroll()
                    .gap_3()
                    .child(
                        self.render_aside_card("Who talks to whom", cx)
                            .children(pair_rows)
                            .when(most == 0, |c| c.child(div().text_sm().text_color(muted).child("No pairs yet.")))
                            .child(
                                div()
                                    .id("see-graph")
                                    .cursor_pointer()
                                    .text_sm()
                                    .text_color(link)
                                    .child("See it on the graph")
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_screen(Screen::Graph, cx))),
                            ),
                    )
                    .child(self.render_aside_card("Message kinds", cx).child(div().text_sm().text_color(muted).child(
                        "Spawns and results follow the tree. Asks and replies can cross it. \"You\" marks anything sent to or from you.",
                    )))
                    .child(
                        self.render_aside_card("Loop guard", cx)
                            .child(div().text_sm().child(format!("Asks per agent pair: {asks} of {} at most", self.limits.asks_per_pair)))
                            .child(div().text_sm().child(wait_cycles_text(self.wait_cycles_refused)))
                            .child(
                                div()
                                    .text_sm()
                                    .child(format!("An ask waits {} minutes for a reply", self.limits.ask_timeout_minutes)),
                            )
                            .child(
                                div()
                                    .id("change-limits")
                                    .cursor_pointer()
                                    .text_sm()
                                    .text_color(link)
                                    .child("Change limits")
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.screen = Screen::Settings;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}

/// The Loop guard line for asks refused because they would have closed a wait cycle.
pub fn wait_cycles_text(refused: u64) -> String {
    format!("Wait cycles refused: {refused}")
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::{Filter, MAX_BAR, wait_cycles_text, bar_width, counts, is_at_bottom, max_asks_per_pair, pair_counts};
    use metal_protocol::{Message, MessageKind};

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
                ("Agent a2 and Agent a3".to_string(), 3),
                ("Agent a1 and you".to_string(), 2),
                ("Agent a1 and Agent a2".to_string(), 2),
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
        assert_eq!(pairs, vec![("Agent a1 and you".to_string(), 1)]);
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
    fn the_loop_guard_counts_refused_wait_cycles() {
        assert_eq!(wait_cycles_text(0), "Wait cycles refused: 0");
        assert_eq!(wait_cycles_text(12), "Wait cycles refused: 12");
    }

    #[test]
    fn bars_are_proportional() {
        assert_eq!(bar_width(4, 4), MAX_BAR);
        assert_eq!(bar_width(2, 4), MAX_BAR / 2.);
        assert_eq!(bar_width(0, 0), 0.);
    }

    #[test]
    fn bottom_detection() {
        assert!(is_at_bottom(0., 0.));
        assert!(is_at_bottom(-300., 300.));
        assert!(is_at_bottom(-299., 300.));
        assert!(!is_at_bottom(-100., 300.));
        assert!(!is_at_bottom(0., 300.));
    }
}
