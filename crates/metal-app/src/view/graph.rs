//! The Graph screen: the agents of the current run as a tree of cards, spawn edges between parent and
//! child, and a dashed edge with a count for every other pair that exchanged messages. The kit paints
//! the lines with `canvas` and `PathBuilder` (gpui-pre 0.3.15). The layout and the choices come first,
//! as plain functions, and are unit tested.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use super::timeline::{PairCount, pairs_with_ids};
use super::workflows::Tone;
use super::*;

const NODE_W: f32 = 150.;
const NODE_H: f32 = 52.;
const GAP_X: f32 = 28.;
const GAP_Y: f32 = 56.;
/// Space around the diagram inside the scrolling pane.
const PAD: f32 = 24.;
const PILL_W: f32 = 26.;
const PILL_H: f32 = 16.;

/// Which agents of the run the screen draws.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    /// The open agents, and the closed ancestors that connect them to the Master.
    Open,
    All,
}

impl Scope {
    pub const ALL: [Scope; 2] = [Scope::Open, Scope::All];

    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Open agents",
            Self::All => "All in this run",
        }
    }
}

/// Where each node sits, and the size of the whole diagram. Positions are the top-left corners.
#[derive(Debug)]
pub struct Layout<K> {
    pub positions: HashMap<K, (f32, f32)>,
    pub width: f32,
    pub height: f32,
}

/// A tidy tree. Leaves take consecutive x slots in depth-first order (children in the order of `nodes`),
/// a parent is centred over its children, `y` is the depth times the node height plus the gap.
/// A node whose parent is not in `nodes` is a root; several roots sit side by side.
pub fn layout<K: Clone + Eq + Hash>(nodes: &[(K, Option<K>)], node_w: f32, node_h: f32, gap_x: f32, gap_y: f32) -> Layout<K> {
    let index: HashMap<&K, usize> = nodes.iter().enumerate().map(|(i, (id, _))| (id, i)).collect();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    let mut roots = Vec::new();
    for (i, (_, parent)) in nodes.iter().enumerate() {
        match parent.as_ref().and_then(|p| index.get(p)) {
            Some(&p) if p != i => children[p].push(i),
            _ => roots.push(i),
        }
    }
    // Slot position (in slots, may be fractional) and depth of each node reached from a root.
    fn place(i: usize, depth: usize, children: &[Vec<usize>], next: &mut usize, out: &mut HashMap<usize, (f32, usize)>) -> f32 {
        let slot = if children[i].is_empty() {
            let slot = *next as f32;
            *next += 1;
            slot
        } else {
            let first = place(children[i][0], depth + 1, children, next, out);
            let mut last = first;
            for &c in &children[i][1..] {
                last = place(c, depth + 1, children, next, out);
            }
            (first + last) / 2.
        };
        out.insert(i, (slot, depth));
        slot
    }
    let mut slots = HashMap::new();
    let mut next = 0;
    for r in roots {
        place(r, 0, &children, &mut next, &mut slots);
    }
    let max_depth = slots.values().map(|&(_, d)| d).max();
    let positions = slots
        .into_iter()
        .map(|(i, (slot, depth))| (nodes[i].0.clone(), (slot * (node_w + gap_x), depth as f32 * (node_h + gap_y))))
        .collect();
    match max_depth {
        None => Layout { positions, width: 0., height: 0. },
        Some(d) => Layout {
            positions,
            width: next as f32 * node_w + (next - 1) as f32 * gap_x,
            height: (d + 1) as f32 * node_h + d as f32 * gap_y,
        },
    }
}

/// Which agents the scope keeps, in the order given. `nodes` are the id, the parent and whether the agent is open.
/// `Open` keeps the open agents and every ancestor of one, so each open agent connects up to its root.
pub fn kept(nodes: &[(String, Option<String>, bool)], scope: Scope) -> Vec<String> {
    if scope == Scope::All {
        return nodes.iter().map(|n| n.0.clone()).collect();
    }
    let parent: HashMap<&str, &str> = nodes.iter().filter_map(|(id, p, _)| Some((id.as_str(), p.as_deref()?))).collect();
    let mut keep: HashSet<&str> = HashSet::new();
    for (id, _, _) in nodes.iter().filter(|n| n.2) {
        let mut at = Some(id.as_str());
        while let Some(cur) = at {
            if !keep.insert(cur) {
                break; // this chain is already in
            }
            at = parent.get(cur).copied();
        }
    }
    nodes.iter().filter(|n| keep.contains(n.0.as_str())).map(|n| n.0.clone()).collect()
}

/// The agents of the newest run: the ones with the same run as the last agent. Indices into `runs`.
pub fn current_run(runs: &[Option<&str>]) -> Vec<usize> {
    match runs.last() {
        None => Vec::new(),
        Some(newest) => runs.iter().enumerate().filter(|(_, r)| *r == newest).map(|(i, _)| i).collect(),
    }
}

/// The pairs of the Timeline, split for drawing.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Split {
    /// Child id and message count: a pill on the spawn edge of that child.
    pub on_spawn: HashMap<String, usize>,
    /// Two agent ids and the count: a dashed line of their own.
    pub messages: Vec<(String, String, usize)>,
}

/// Splits the pairs: a parent and its child show the count on the spawn edge, any other pair gets a message
/// edge. Pairs with the user, and pairs with an agent that is not shown, are dropped.
pub fn split_pairs(pairs: &[PairCount], parent_of: &HashMap<String, String>, shown: &HashSet<String>) -> Split {
    let mut split = Split::default();
    for pair in pairs {
        let (Some(a), Some(b)) = (&pair.ends.0, &pair.ends.1) else { continue };
        if !shown.contains(a) || !shown.contains(b) {
            continue;
        }
        if parent_of.get(a) == Some(b) {
            *split.on_spawn.entry(a.clone()).or_default() += pair.count;
        } else if parent_of.get(b) == Some(a) {
            *split.on_spawn.entry(b.clone()).or_default() += pair.count;
        } else {
            split.messages.push((a.clone(), b.clone(), pair.count));
        }
    }
    split
}

/// A rectangle: x, y, width, height.
type Rect = (f32, f32, f32, f32);

/// The elbow of a spawn edge: down from the parent's bottom centre, across, down to the child's top centre.
pub fn spawn_elbow(parent: Rect, child: Rect) -> Vec<(f32, f32)> {
    let (px, py) = (parent.0 + parent.2 / 2., parent.1 + parent.3);
    let (cx, cy) = (child.0 + child.2 / 2., child.1);
    let mid = (py + cy) / 2.;
    vec![(px, py), (px, mid), (cx, mid), (cx, cy)]
}

/// The ends of a message edge: the middle of the sides of the two nodes that face each other.
pub fn nearest_sides(a: Rect, b: Rect) -> ((f32, f32), (f32, f32)) {
    let centre = |r: Rect| (r.0 + r.2 / 2., r.1 + r.3 / 2.);
    if a.1 + a.3 <= b.1 {
        ((a.0 + a.2 / 2., a.1 + a.3), (b.0 + b.2 / 2., b.1))
    } else if b.1 + b.3 <= a.1 {
        ((a.0 + a.2 / 2., a.1), (b.0 + b.2 / 2., b.1 + b.3))
    } else if a.0 + a.2 <= b.0 {
        ((a.0 + a.2, a.1 + a.3 / 2.), (b.0, b.1 + b.3 / 2.))
    } else if b.0 + b.2 <= a.0 {
        ((a.0, a.1 + a.3 / 2.), (b.0 + b.2, b.1 + b.3 / 2.))
    } else {
        (centre(a), centre(b))
    }
}

/// Where a pill sits: the middle of the horizontal run of an elbow (four points), else the middle of the line.
fn pill_spot(points: &[(f32, f32)]) -> (f32, f32) {
    let first = points[0];
    let last = points[points.len() - 1];
    if points.len() == 4 {
        ((points[1].0 + points[2].0) / 2., points[1].1)
    } else {
        ((first.0 + last.0) / 2., (first.1 + last.1) / 2.)
    }
}

/// What the border of a card says: the tone and whether it is dashed.
pub fn node_look(status: AgentStatus, asking: bool) -> (Tone, bool) {
    let tone = match status {
        // An open agent with a question for the user needs the user, whatever else it does.
        _ if asking && status.is_open() => Tone::Warning,
        AgentStatus::Starting | AgentStatus::Running => Tone::Accent,
        AgentStatus::NeedsApproval | AgentStatus::Held => Tone::Warning,
        AgentStatus::Done | AgentStatus::Error | AgentStatus::Stopped => Tone::Muted,
        _ => Tone::Plain,
    };
    (tone, matches!(status, AgentStatus::Queued | AgentStatus::Held))
}

/// One line to paint, in the coordinates of the diagram.
struct Line {
    points: Vec<(f32, f32)>,
    dashed: bool,
    color: Hsla,
}

impl AppView {
    /// The scope choice shown in the toolbar.
    pub(super) fn render_graph_scope(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let items: Vec<AnyElement> = Scope::ALL
            .iter()
            .map(|&scope| {
                seg_item(("graph-scope", scope as usize), scope.label().to_string(), self.graph_scope == scope, false, cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.graph_scope = scope;
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        seg_group(items, cx)
    }

    pub(super) fn render_graph(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, link, secondary, background) = (theme.border, theme.muted_foreground, theme.link, theme.secondary, theme.background);

        // The agents of the current run, then the ones the scope keeps.
        let runs: Vec<Option<&str>> = self.agents.iter().map(|a| a.run.as_deref()).collect();
        let in_run: Vec<&proto::AgentInfo> = current_run(&runs).into_iter().map(|i| &self.agents[i]).collect();
        let all: Vec<(String, Option<String>, bool)> = in_run.iter().map(|a| (a.id.clone(), a.parent_id.clone(), a.status.is_open())).collect();
        let keep: HashSet<String> = kept(&all, self.graph_scope).into_iter().collect();
        let shown: Vec<&proto::AgentInfo> = in_run.into_iter().filter(|a| keep.contains(&a.id)).collect();

        let legend = div()
            .px_4()
            .pt_3()
            .text_sm()
            .text_color(muted)
            .child("solid: spawned \u{b7} dashed: messages, with the count \u{b7} dashed card: not started or held");
        if shown.is_empty() {
            let text = if self.agents.is_empty() {
                "No agents yet. Send Master a message to start."
            } else {
                "No open agents in this run. Choose \"All in this run\" to see the closed ones."
            };
            return v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(legend)
                .child(div().px_4().py_3().text_sm().text_color(muted).child(text))
                .into_any_element();
        }

        let nodes: Vec<(String, Option<String>)> = shown.iter().map(|a| (a.id.clone(), a.parent_id.clone())).collect();
        let laid = layout(&nodes, NODE_W, NODE_H, GAP_X, GAP_Y);
        let rect_of = |id: &str| laid.positions.get(id).map(|&(x, y)| (PAD + x, PAD + y, NODE_W, NODE_H));

        let shown_ids: HashSet<String> = shown.iter().map(|a| a.id.clone()).collect();
        let parent_of: HashMap<String, String> = shown.iter().filter_map(|a| Some((a.id.clone(), a.parent_id.clone()?))).collect();
        let split = split_pairs(&pairs_with_ids(&self.messages, usize::MAX), &parent_of, &shown_ids);

        let mut lines: Vec<Line> = Vec::new();
        let mut pills: Vec<((f32, f32), usize)> = Vec::new();
        for agent in &shown {
            let (Some(parent), Some(child)) = (agent.parent_id.as_deref().and_then(rect_of), rect_of(&agent.id)) else { continue };
            let points = spawn_elbow(parent, child);
            if let Some(&n) = split.on_spawn.get(&agent.id) {
                pills.push((pill_spot(&points), n));
            }
            lines.push(Line { points, dashed: false, color: border });
        }
        for (a, b, n) in &split.messages {
            let (Some(ra), Some(rb)) = (rect_of(a), rect_of(b)) else { continue };
            let (from, to) = nearest_sides(ra, rb);
            let points = vec![from, to];
            pills.push((pill_spot(&points), *n));
            lines.push(Line { points, dashed: true, color: link });
        }

        let asking: HashSet<&str> = self.pending_questions().map(|q| q.agent_id.as_str()).collect();
        let cards: Vec<AnyElement> = shown
            .iter()
            .filter_map(|agent| {
                let (x, y, _, _) = rect_of(&agent.id)?;
                let (tone, dashed) = node_look(agent.status, asking.contains(agent.id.as_str()));
                let id = agent.id.clone();
                let closed = !agent.status.is_open();
                Some(
                    v_flex()
                        .id(SharedString::from(format!("graph-{}", agent.id)))
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(NODE_W))
                        .h(px(NODE_H))
                        .px_2()
                        .py_1()
                        .justify_center()
                        .rounded_lg()
                        .border_1()
                        .when(dashed, |d| d.border_dashed())
                        .border_color(Self::card_color(tone, cx))
                        .bg(background)
                        .cursor_pointer()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .when(closed, |d| d.text_color(muted))
                                .child(agent.name.clone()),
                        )
                        .child(div().text_xs().truncate().text_color(Self::status_color(agent.status, cx)).child(agent.status.label()))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.open_screen(Screen::Agents, cx);
                            if this.screen == Screen::Agents {
                                this.select_agent(id.clone());
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                )
            })
            .collect();
        let pill_elements: Vec<AnyElement> = pills
            .into_iter()
            .map(|((x, y), n)| {
                div()
                    .absolute()
                    .left(px(x - PILL_W / 2.))
                    .top(px(y - PILL_H / 2.))
                    .w(px(PILL_W))
                    .h(px(PILL_H))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_color(border)
                    .bg(secondary)
                    .text_xs()
                    .text_color(muted)
                    .child(n.to_string())
                    .into_any_element()
            })
            .collect();

        let (width, height) = (laid.width + 2. * PAD, laid.height + 2. * PAD);
        let paint = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                for line in &lines {
                    let mut builder = PathBuilder::stroke(px(1.));
                    if line.dashed {
                        builder = builder.dash_array(&[px(5.), px(4.)]);
                    }
                    for (i, &(x, y)) in line.points.iter().enumerate() {
                        let at = point(bounds.origin.x + px(x), bounds.origin.y + px(y));
                        if i == 0 { builder.move_to(at) } else { builder.line_to(at) }
                    }
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, line.color);
                    }
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(legend)
            .child(
                // Scrolls both ways when the diagram is larger than the pane; the auto margins centre it when it is smaller.
                div().id("graph-scroll").flex_1().min_h_0().overflow_scroll().child(
                    h_flex().min_w_full().child(
                        div()
                            .relative()
                            .flex_none()
                            .mx_auto()
                            .w(px(width))
                            .h(px(height))
                            .child(paint)
                            .children(cards)
                            .children(pill_elements),
                    ),
                ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::{Scope, current_run, kept, layout, nearest_sides, node_look, spawn_elbow, split_pairs};
    use super::super::timeline::PairCount;
    use super::super::workflows::Tone;
    use metal_protocol::AgentStatus;
    use std::collections::{HashMap, HashSet};

    const W: f32 = 150.;
    const H: f32 = 52.;
    const GX: f32 = 20.;
    const GY: f32 = 40.;

    fn nodes(list: &[(&'static str, Option<&'static str>)]) -> Vec<(&'static str, Option<&'static str>)> {
        list.to_vec()
    }

    fn lay(list: &[(&'static str, Option<&'static str>)]) -> super::Layout<&'static str> {
        layout(&nodes(list), W, H, GX, GY)
    }

    #[test]
    fn a_single_node_sits_at_the_origin() {
        let l = lay(&[("m", None)]);
        assert_eq!(l.positions["m"], (0., 0.));
        assert_eq!((l.width, l.height), (W, H));
    }

    #[test]
    fn no_nodes_is_an_empty_layout() {
        let l = lay(&[]);
        assert!(l.positions.is_empty());
        assert_eq!((l.width, l.height), (0., 0.));
    }

    #[test]
    fn a_parent_is_centred_over_three_children() {
        let l = lay(&[("m", None), ("a", Some("m")), ("b", Some("m")), ("c", Some("m"))]);
        let step = W + GX;
        assert_eq!(l.positions["a"], (0., H + GY));
        assert_eq!(l.positions["b"], (step, H + GY));
        assert_eq!(l.positions["c"], (2. * step, H + GY));
        assert_eq!(l.positions["m"], (step, 0.));
        assert_eq!(l.width, 3. * W + 2. * GX);
        assert_eq!(l.height, 2. * H + GY);
    }

    #[test]
    fn uneven_subtrees_do_not_overlap_on_a_level() {
        // m -> a (a1, a2, a3), b (b1), c; a1 -> deep
        let l = lay(&[
            ("m", None),
            ("a", Some("m")),
            ("b", Some("m")),
            ("c", Some("m")),
            ("a1", Some("a")),
            ("a2", Some("a")),
            ("a3", Some("a")),
            ("b1", Some("b")),
            ("deep", Some("a1")),
        ]);
        assert_eq!(l.positions.len(), 9);
        let mut by_level: HashMap<i32, Vec<f32>> = HashMap::new();
        for &(x, y) in l.positions.values() {
            by_level.entry(y as i32).or_default().push(x);
        }
        assert_eq!(by_level.len(), 4);
        for xs in by_level.values_mut() {
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
            for pair in xs.windows(2) {
                assert!(pair[1] - pair[0] >= W + GX - 0.001, "nodes overlap: {pair:?}");
            }
        }
        // Children keep creation order, left to right.
        assert!(l.positions["a1"].0 < l.positions["a2"].0 && l.positions["a2"].0 < l.positions["a3"].0);
        assert!(l.positions["a"].0 < l.positions["b"].0 && l.positions["b"].0 < l.positions["c"].0);
        // `a` is centred over a1..a3, and the first leaf is `deep`, so a1 is above it at the same x.
        assert_eq!(l.positions["a"].0, l.positions["a2"].0);
        assert_eq!(l.positions["deep"].0, l.positions["a1"].0);
        assert_eq!(l.height, 4. * H + 3. * GY);
        // Everything lies inside the diagram.
        for &(x, y) in l.positions.values() {
            assert!(x >= 0. && x + W <= l.width + 0.001 && y + H <= l.height + 0.001);
        }
    }

    #[test]
    fn several_roots_sit_side_by_side() {
        // The parent of `x` is not in the set, so it is a root too.
        let l = lay(&[("m1", None), ("c1", Some("m1")), ("m2", None), ("x", Some("gone"))]);
        let step = W + GX;
        assert_eq!(l.positions["c1"], (0., H + GY));
        assert_eq!(l.positions["m1"], (0., 0.));
        assert_eq!(l.positions["m2"], (step, 0.));
        assert_eq!(l.positions["x"], (2. * step, 0.));
        assert_eq!(l.width, 3. * W + 2. * GX);
        assert_eq!(l.height, 2. * H + GY);
    }

    fn agent(id: &str, parent: Option<&str>, open: bool) -> (String, Option<String>, bool) {
        (id.to_string(), parent.map(str::to_string), open)
    }

    #[test]
    fn open_agents_keep_the_closed_ancestors_that_connect_them() {
        let list = vec![
            agent("m", None, false),
            agent("a", Some("m"), false),
            agent("a1", Some("a"), true),
            agent("b", Some("m"), false),
            agent("b1", Some("b"), false),
            agent("c", Some("m"), true),
        ];
        assert_eq!(kept(&list, Scope::Open), ["m", "a", "a1", "c"]);
        assert_eq!(kept(&list, Scope::All).len(), 6);
        assert!(kept(&[agent("m", None, false)], Scope::Open).is_empty());
        assert!(kept(&[], Scope::Open).is_empty());
    }

    #[test]
    fn the_current_run_is_the_one_of_the_newest_agent() {
        assert_eq!(current_run(&[Some("run-1"), Some("run-2"), Some("run-1"), Some("run-2")]), [1, 3]);
        assert_eq!(current_run(&[None, None]), [0, 1]);
        assert!(current_run(&[]).is_empty());
    }

    fn pair(a: Option<&str>, b: Option<&str>, count: usize) -> PairCount {
        PairCount { ends: (a.map(str::to_string), b.map(str::to_string)), label: String::new(), count }
    }

    #[test]
    fn pairs_split_into_spawn_pills_and_message_edges() {
        let parent_of: HashMap<String, String> =
            [("a", "m"), ("b", "m"), ("a1", "a")].into_iter().map(|(c, p)| (c.to_string(), p.to_string())).collect();
        let shown: HashSet<String> = ["m", "a", "b", "a1"].into_iter().map(str::to_string).collect();
        let pairs = vec![
            pair(Some("a"), Some("m"), 3),  // parent and child, either order
            pair(Some("a1"), Some("b"), 2), // cousins
            pair(None, Some("m"), 5),       // the user: not drawn
            pair(Some("gone"), Some("m"), 1), // not shown: dropped
            pair(Some("a"), Some("a1"), 4), // parent and child
        ];
        let split = split_pairs(&pairs, &parent_of, &shown);
        assert_eq!(split.on_spawn, HashMap::from([("a".to_string(), 3), ("a1".to_string(), 4)]));
        assert_eq!(split.messages, vec![("a1".to_string(), "b".to_string(), 2)]);
    }

    #[test]
    fn a_spawn_edge_is_an_elbow_from_bottom_centre_to_top_centre() {
        let parent = (100., 0., W, H);
        let child = (0., H + GY, W, H);
        assert_eq!(spawn_elbow(parent, child), vec![(175., H), (175., H + GY / 2.), (75., H + GY / 2.), (75., H + GY)]);
    }

    #[test]
    fn a_message_edge_joins_the_nearest_sides() {
        let top = (0., 0., W, H);
        let below = (200., H + GY, W, H);
        let beside = (W + GX, 0., W, H);
        assert_eq!(nearest_sides(top, below), ((75., H), (275., H + GY)));
        assert_eq!(nearest_sides(below, top), ((275., H + GY), (75., H)));
        assert_eq!(nearest_sides(top, beside), ((W, H / 2.), (W + GX, H / 2.)));
        assert_eq!(nearest_sides(beside, top), ((W + GX, H / 2.), (W, H / 2.)));
    }

    #[test]
    fn the_border_says_what_the_agent_needs() {
        assert_eq!(node_look(AgentStatus::Running, false), (Tone::Accent, false));
        assert_eq!(node_look(AgentStatus::NeedsApproval, false), (Tone::Warning, false));
        assert_eq!(node_look(AgentStatus::Held, false), (Tone::Warning, true));
        assert_eq!(node_look(AgentStatus::Queued, false), (Tone::Plain, true));
        assert_eq!(node_look(AgentStatus::Idle, true), (Tone::Warning, false));
        assert_eq!(node_look(AgentStatus::Running, true), (Tone::Warning, false));
        assert_eq!(node_look(AgentStatus::Done, false), (Tone::Muted, false));
        assert_eq!(node_look(AgentStatus::Error, false), (Tone::Muted, false));
    }
}
