//! The Graph screen: the agents of the current run as a tree of cards, spawn edges between parent and
//! child, and a dashed edge with a count for every other pair that exchanged messages. The kit paints
//! the lines with `canvas` and `PathBuilder` (gpui-pre 0.3.15). The layout and the choices come first,
//! as plain functions, and are unit tested.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use super::figures;
use super::timeline::{PairCount, pairs_with_ids};
use super::workflows::Tone;
use super::*;
use crate::ui::components::{Btn, BtnKind, BtnSize, IconBtn, mono_font};
use crate::ui::glyph::{Status, agent_word, glyph, glyph_for};
use crate::ui::theme::tokens;

const NODE_W: f32 = 168.;
const NODE_H: f32 = 64.;
const GAP_X: f32 = 34.;
const GAP_Y: f32 = 48.;
/// Space around the diagram inside the pane.
const PAD: f32 = 24.;
/// The card's three text lines (name, state, model and figures): a fixed height each, about 1.35 times the font size
/// (12, 11 and 10.5 pt), so a descender is never cut. Together 45 pt, which both cards hold at every zoom step.
const LINE_1_H: f32 = 16.;
const LINE_2_H: f32 = 15.;
const LINE_3_H: f32 = 14.;
/// The card size, the indent per depth and the gap between rows of the indented tree in the run panel (340 pt wide).
const C_NODE_W: f32 = 200.;
const C_NODE_H: f32 = 58.;
const C_INDENT: f32 = 22.;
const C_GAP_Y: f32 = 10.;
/// The gutter right of the cards of the indented tree where the message-only edges run.
const C_GUTTER: f32 = 12.;
/// The air "fit" leaves around the padded diagram.
const FIT_MARGIN: f32 = PAD / 2.;
/// How much of the diagram stays in the viewport when it is panned: it cannot be lost off the edge.
const KEEP: f32 = 96.;
/// How much of the bottom of the viewport the legend and the zoom box cover, in pt.
const OVERLAYS: f32 = 48.;
const PILL_W: f32 = 26.;
const PILL_H: f32 = 18.;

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
            Self::All => "All this run",
        }
    }

    /// The same choice in the run panel, which is too narrow for the full words.
    pub fn compact_label(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::All => "All",
        }
    }
}

/// The scope the graph draws with. "Open agents" would show the Master alone once the run is over (the Master stays open
/// after its agents finish), so while no agent other than a Master is open it draws every agent of the run instead. The
/// choice itself is left as it is: the control keeps showing it, and the graph says what it did.
pub fn effective_scope(nodes: &[(String, Option<String>, bool)], chosen: Scope) -> Scope {
    if chosen == Scope::Open && !nodes.iter().any(|(_, parent, open)| parent.is_some() && *open) { Scope::All } else { chosen }
}

/// Where each node sits, and the size of the whole diagram. Positions are the top-left corners.
#[derive(Debug)]
pub struct Layout<K> {
    pub positions: HashMap<K, (f32, f32)>,
    pub width: f32,
    pub height: f32,
}

/// The children of each node (indices into `nodes`, in the order of `nodes`) and the roots. A node whose parent is not in
/// `nodes`, or that names itself as its parent, is a root.
fn tree_links<K: Eq + Hash>(nodes: &[(K, Option<K>)]) -> (Vec<Vec<usize>>, Vec<usize>) {
    let index: HashMap<&K, usize> = nodes.iter().enumerate().map(|(i, (id, _))| (id, i)).collect();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    let mut roots = Vec::new();
    for (i, (_, parent)) in nodes.iter().enumerate() {
        match parent.as_ref().and_then(|p| index.get(p)) {
            Some(&p) if p != i => children[p].push(i),
            _ => roots.push(i),
        }
    }
    (children, roots)
}

/// A tidy tree. Leaves take consecutive x slots in depth-first order (children in the order of `nodes`),
/// a parent is centred over its children, `y` is the depth times the node height plus the gap.
/// A node whose parent is not in `nodes` is a root; several roots sit side by side.
pub fn layout<K: Clone + Eq + Hash>(nodes: &[(K, Option<K>)], node_w: f32, node_h: f32, gap_x: f32, gap_y: f32) -> Layout<K> {
    let (children, roots) = tree_links(nodes);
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

/// The indented tree of the run panel: depth-first order (the children in the order of `nodes`, as `layout` has them), one
/// node per row, `x` is the depth times `indent`, `y` is the row times the node height plus the gap. The width is the
/// deepest indent plus one node; the height is the rows. A node whose parent is not in `nodes` is a root.
pub fn layout_indented<K: Clone + Eq + Hash>(nodes: &[(K, Option<K>)], node_w: f32, node_h: f32, indent: f32, gap_y: f32) -> Layout<K> {
    let (children, roots) = tree_links(nodes);
    fn place(i: usize, depth: usize, children: &[Vec<usize>], out: &mut Vec<(usize, usize)>) {
        out.push((i, depth));
        for &c in &children[i] {
            place(c, depth + 1, children, out);
        }
    }
    let mut rows: Vec<(usize, usize)> = Vec::new();
    for r in roots {
        place(r, 0, &children, &mut rows);
    }
    let positions = rows.iter().enumerate().map(|(row, &(i, depth))| (nodes[i].0.clone(), (depth as f32 * indent, row as f32 * (node_h + gap_y)))).collect();
    match rows.iter().map(|&(_, d)| d).max() {
        None => Layout { positions, width: 0., height: 0. },
        Some(d) => Layout { positions, width: d as f32 * indent + node_w, height: rows.len() as f32 * node_h + (rows.len() - 1) as f32 * gap_y },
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

/// The agents of the run the graph draws: the run the sidecar is in (`current`, from its usage figures) when it is known and
/// has agents, else the newest run, the one of the last agent. Indices into `runs`.
pub fn current_run(runs: &[Option<&str>], current: Option<&str>) -> Vec<usize> {
    let of = |wanted: Option<&str>| -> Vec<usize> { runs.iter().enumerate().filter(|(_, r)| **r == wanted).map(|(i, _)| i).collect() };
    let named = current.map(|run| of(Some(run))).unwrap_or_default();
    if !named.is_empty() {
        return named;
    }
    runs.last().map(|newest| of(*newest)).unwrap_or_default()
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

/// The elbow of a spawn edge in the indented tree: down from the parent's bottom edge, `C_INDENT / 2` in from its left, to the
/// child's vertical centre, then right to the child's left edge. Three points.
pub fn spawn_elbow_indented(parent: Rect, child: Rect) -> Vec<(f32, f32)> {
    let (px, py) = (parent.0 + C_INDENT / 2., parent.1 + parent.3);
    let cy = child.1 + child.3 / 2.;
    vec![(px, py), (px, cy), (child.0, cy)]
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
    /// How much of the line is drawn, 0 to 1: a new agent's link draws from its parent.
    grow: f32,
    points: Vec<(f32, f32)>,
    dashed: bool,
    color: Hsla,
}

/// The first `fraction` (0 to 1) of a polyline, measured along its length: a link that draws itself
/// from its start.
pub fn truncate_polyline(points: &[(f32, f32)], fraction: f32) -> Vec<(f32, f32)> {
    if fraction >= 1. || points.len() < 2 {
        return points.to_vec();
    }
    let lengths: Vec<f32> = points.windows(2).map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt()).collect();
    let mut left = lengths.iter().sum::<f32>() * fraction.max(0.);
    let mut out = vec![points[0]];
    for (w, len) in points.windows(2).zip(lengths) {
        if left >= len {
            out.push(w[1]);
            left -= len;
        } else {
            let t = if len > 0. { left / len } else { 0. };
            out.push((w[0].0 + (w[1].0 - w[0].0) * t, w[0].1 + (w[1].1 - w[0].1) * t));
            break;
        }
    }
    out
}

// ---- zoom -----------------------------------------------------------------------------------

/// The zoom steps of the buttons.
pub const ZOOM_STEPS: [f32; 8] = [0.4, 0.5, 0.67, 0.8, 1.0, 1.25, 1.5, 2.0];

/// The next larger step; the largest stays.
pub fn zoom_in(zoom: f32) -> f32 {
    ZOOM_STEPS.iter().copied().find(|s| *s > zoom + 0.005).unwrap_or(ZOOM_STEPS[ZOOM_STEPS.len() - 1])
}

/// The next smaller step; the smallest stays.
pub fn zoom_out(zoom: f32) -> f32 {
    ZOOM_STEPS.iter().rev().copied().find(|s| *s < zoom - 0.005).unwrap_or(ZOOM_STEPS[0])
}

/// The zoom that shows the whole diagram (`content`, without the padding, which is added here) in the viewport, with
/// `margin` of air around it. A small diagram is not enlarged past 100%, and none is shrunk below 25%.
pub fn fit_zoom(content: (f32, f32), viewport: (f32, f32), margin: f32) -> f32 {
    if content.0 <= 0. || content.1 <= 0. || viewport.0 <= 0. || viewport.1 <= 0. {
        return 1.;
    }
    let fit = ((viewport.0 - 2. * margin) / (content.0 + 2. * PAD)).min((viewport.1 - 2. * margin) / (content.1 + 2. * PAD));
    fit.clamp(0.25, 1.)
}

/// The zoom and the offset (the top-left of the padded diagram in the viewport, in pt) that show the whole diagram. It is
/// centred across when it fits, else it starts `margin` from the left. Down the viewport it is centred when it fits and
/// `compact` is off (the run panel keeps a list at the top, so it does not move as agents arrive), else it starts `margin` from the top.
pub fn fit(content: (f32, f32), viewport: (f32, f32), margin: f32, compact: bool) -> (f32, (f32, f32)) {
    let zoom = fit_zoom(content, viewport, margin);
    let (w, h) = ((content.0 + 2. * PAD) * zoom, (content.1 + 2. * PAD) * zoom);
    let across = |size: f32, room: f32| if size <= room - 2. * margin { (room - size) / 2. } else { margin };
    let x = across(w, viewport.0);
    let y = if compact { margin } else { across(h, viewport.1) };
    (zoom, (x, y))
}

/// Keeps a card in view while panning: when no card of `cards` (rectangles at 100%, in the diagram's coordinates) shows at
/// least `keep` pt on each axis (or all of itself, when it is smaller) at `offset` and `zoom`, the offset moves the least
/// distance that brings one in. An unmeasured viewport or no cards leave the offset alone.
pub fn keep_card_in_view(offset: (f32, f32), zoom: f32, cards: &[Rect], viewport: (f32, f32), keep: f32) -> (f32, f32) {
    if viewport.0 <= 0. || viewport.1 <= 0. {
        return offset;
    }
    // How far `off` must move on one axis for the card (`at`, `size`, in pt at this zoom) to show `keep` of itself.
    let axis = |off: f32, at: f32, size: f32, v: f32| {
        let k = keep.min(size).min(v).max(0.);
        off.clamp(k - at - size, (v - k - at).max(k - at - size)) - off
    };
    cards
        .iter()
        .map(|c| (axis(offset.0, c.0 * zoom, c.2 * zoom, viewport.0), axis(offset.1, c.1 * zoom, c.3 * zoom, viewport.1)))
        .min_by(|a, b| (a.0 * a.0 + a.1 * a.1).total_cmp(&(b.0 * b.0 + b.1 * b.1)))
        .map_or(offset, |(dx, dy)| (offset.0 + dx, offset.1 + dy))
}

/// The offset that keeps the point of the diagram under `anchor` (in viewport pt) where it is when the zoom goes from
/// `old_zoom` to `new_zoom`.
pub fn zoom_about(offset: (f32, f32), old_zoom: f32, new_zoom: f32, anchor: (f32, f32)) -> (f32, f32) {
    if old_zoom <= 0. {
        return offset;
    }
    let k = new_zoom / old_zoom;
    (anchor.0 - (anchor.0 - offset.0) * k, anchor.1 - (anchor.1 - offset.1) * k)
}

/// "100%".
pub fn zoom_label(zoom: f32) -> String {
    format!("{:.0}%", zoom * 100.)
}

/// How the screen is panned: where the mouse went down and where the offset was.
#[derive(Clone, Copy, Debug)]
pub struct PanStart {
    pub mouse: Point<Pixels>,
    pub offset: (f32, f32),
}

/// What an auto-fit was computed for: when none of it changed, the view stays where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FitKey {
    /// The size of the diagram without its padding, in pt at 100%.
    pub content: (f32, f32),
    pub viewport: (f32, f32),
    pub compact: bool,
}

/// Zoom, offset, selection and panning of the graph of one window.
pub struct GraphView {
    /// The zoom the view is heading for; the one drawn eases towards it.
    pub zoom: f32,
    /// The top-left of the padded diagram in the viewport, in pt.
    pub offset: (f32, f32),
    /// The view fits itself to the diagram, until the user pans or zooms by hand (Fit turns it back on).
    pub auto: bool,
    /// What the last auto-fit was computed for.
    pub fitted: Option<FitKey>,
    /// The placement last drawn: the run panel and the full width have different layouts.
    pub compact: bool,
    /// The size of the diagram without its padding, in pt at 100%, written while drawing (for "fit").
    pub content: (f32, f32),
    /// The cards of the diagram, in pt at 100% from the corner `offset` places, written while drawing (panning keeps one in view).
    pub cards: Vec<Rect>,
    /// The agent whose popover is open.
    pub selected: Option<String>,
    pub pan: Option<PanStart>,
}

impl Default for GraphView {
    fn default() -> Self {
        Self { zoom: 1., offset: (0., 0.), auto: true, fitted: None, compact: false, content: (0., 0.), cards: Vec::new(), selected: None, pan: None }
    }
}

impl GraphView {
    /// Moves the diagram to `offset` by hand: it stays within reach, and the view stops fitting itself.
    pub fn pan_to(&mut self, offset: (f32, f32), viewport: (f32, f32)) {
        self.offset = self.clamped(offset, self.zoom, viewport);
        self.auto = false;
    }

    /// Zooms by hand to `zoom`, keeping the centre of the viewport fixed; the view stops fitting itself. A zoom that does not change leaves the view alone.
    pub fn zoom_to(&mut self, zoom: f32, viewport: (f32, f32)) {
        if (zoom - self.zoom).abs() < 1e-4 {
            return;
        }
        let moved = zoom_about(self.offset, self.zoom, zoom, (viewport.0 / 2., viewport.1 / 2.));
        self.zoom = zoom;
        self.offset = self.clamped(moved, zoom, viewport);
        self.auto = false;
    }

    /// Turns auto-fit back on: the next frame fits the diagram again.
    pub fn refit(&mut self) {
        self.auto = true;
        self.fitted = None;
    }

    /// `offset` with a card kept in view at `zoom`.
    fn clamped(&self, offset: (f32, f32), zoom: f32, viewport: (f32, f32)) -> (f32, f32) {
        // The legend and the zoom box lie over the bottom of the viewport: a card under them is not in view.
        let overlays = if viewport.1 > 2. * (KEEP + OVERLAYS) { OVERLAYS } else { 0. };
        keep_card_in_view(offset, zoom, &self.cards, (viewport.0, viewport.1 - overlays), KEEP)
    }
}

/// One line of the node popover: who the agent is linked to and how many messages passed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkInfo {
    pub other: String,
    pub count: usize,
    /// The link is not a spawn link: the two only exchanged messages.
    pub messages_only: bool,
}

/// The links of `id`: its parent and children (spawn links), then every other agent it exchanged
/// messages with, each with the message count. `name_of` gives the names; pairs with the user are left out.
pub fn links_of(id: &str, parent_of: &HashMap<String, String>, pairs: &[PairCount], name_of: &HashMap<String, String>) -> Vec<LinkInfo> {
    let count_with = |other: &str| -> usize {
        pairs
            .iter()
            .filter(|p| match (&p.ends.0, &p.ends.1) {
                (Some(a), Some(b)) => (a == id && b == other) || (b == id && a == other),
                _ => false,
            })
            .map(|p| p.count)
            .sum()
    };
    let mut out: Vec<LinkInfo> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut spawn_links: Vec<String> = parent_of.get(id).cloned().into_iter().collect();
    let mut children: Vec<&String> = parent_of.iter().filter(|(_, p)| p.as_str() == id).map(|(c, _)| c).collect();
    children.sort();
    spawn_links.extend(children.into_iter().cloned());
    for other in spawn_links {
        if seen.insert(other.clone()) {
            if let Some(name) = name_of.get(&other) {
                out.push(LinkInfo { other: name.clone(), count: count_with(&other), messages_only: false });
            }
        }
    }
    for p in pairs {
        let (Some(a), Some(b)) = (&p.ends.0, &p.ends.1) else { continue };
        let other = if a == id { b } else if b == id { a } else { continue };
        if seen.insert(other.clone()) {
            if let Some(name) = name_of.get(other) {
                out.push(LinkInfo { other: name.clone(), count: p.count, messages_only: true });
            }
        }
    }
    out
}

/// "Leader #1 (11), Developer #1 (5, messages only)".
pub fn links_text(links: &[LinkInfo]) -> String {
    links
        .iter()
        .map(|l| match (l.messages_only, l.count) {
            (true, n) => format!("{} ({n}, messages only)", l.other),
            (false, 0) => l.other.clone(),
            (false, n) => format!("{} ({n})", l.other),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The border of a node: red for an error, amber while it waits for you, accent when selected.
pub fn node_border(status: AgentStatus, asking: bool, selected: bool, t: &crate::ui::theme::Tokens) -> Hsla {
    if selected {
        t.ac
    } else if status == AgentStatus::Error {
        t.red_line
    } else if matches!(node_look(status, asking).0, Tone::Warning) {
        t.amb_line
    } else {
        t.line2
    }
}

impl AppView {
    /// The scope choice, drawn in the header ahead of the "Back to Master" button, and in the run panel (`compact`).
    pub(super) fn render_graph_scope(&self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let items: Vec<AnyElement> = Scope::ALL
            .iter()
            .map(|&scope| {
                let label = if compact { scope.compact_label() } else { scope.label() };
                seg_item(("graph-scope", scope as usize), label.to_string(), self.graph_scope == scope, false, cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.graph_scope = scope;
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        seg_group(items, cx)
    }

    /// ⌘−, ⌘= and ⇧⌘0: zooms the graph one step about the centre of the viewport, or turns auto-fit back on.
    pub(super) fn graph_zoom(&mut self, cmd: super::shell::ShellCmd, cx: &mut Context<Self>) {
        use super::shell::ShellCmd;
        super::screen_state::with(cx, |s| {
            let viewport = s.graph_viewport.get();
            match cmd {
                ShellCmd::GraphZoomOut => s.graph.zoom_to(zoom_out(s.graph.zoom), viewport),
                ShellCmd::GraphZoomIn => s.graph.zoom_to(zoom_in(s.graph.zoom), viewport),
                ShellCmd::GraphFit => s.graph.refit(),
                _ => {}
            }
        });
        cx.notify();
    }

    /// The graph at full width.
    pub(super) fn render_graph(&self, cx: &mut Context<Self>) -> AnyElement {
        self.render_graph_in(false, cx)
    }

    /// The graph. `compact` is the form inside the run panel, without the legend.
    pub(super) fn render_graph_in(&self, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        // The agents of the current run, then the ones the scope keeps.
        let runs: Vec<Option<&str>> = self.agents.iter().map(|a| a.run.as_deref()).collect();
        let in_run: Vec<&proto::AgentInfo> = if self.master().is_none() { Vec::new() } else { current_run(&runs, self.current_run()).into_iter().map(|i| &self.agents[i]).collect() };
        let all: Vec<(String, Option<String>, bool)> = in_run.iter().map(|a| (a.id.clone(), a.parent_id.clone(), a.status.is_open())).collect();
        let scope = effective_scope(&all, self.graph_scope);
        // The graph shows more than the choice says: tell so, or "Open agents" next to a full graph reads as a mistake.
        let widened = scope != self.graph_scope && kept(&all, Scope::Open).len() < all.len();
        let keep: HashSet<String> = kept(&all, scope).into_iter().collect();
        let shown: Vec<&proto::AgentInfo> = in_run.into_iter().filter(|a| keep.contains(&a.id)).collect();

        if shown.is_empty() {
            let (title, text) = if self.master().is_none() {
                ("No agents yet", "The graph draws who started whom and how many messages passed on each link. It fills as Master starts agents; send Master a message to begin.")
            } else {
                ("No open agents in this run", "Every agent of this run has finished. Choose \"All this run\" to see the closed ones.")
            };
            return div()
                .flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .justify_center()
                .p(px(24.))
                .child(crate::ui::components::empty_state("network", title, text, None, cx))
                .into_any_element();
        }

        let viewport = super::screen_state::with(cx, |s| s.graph_viewport.clone());
        let z = self.shell.graph_z;

        // The run panel draws an indented tree, one agent per row; the full width draws the top-down tree.
        let (node_w, node_h) = if compact { (C_NODE_W, C_NODE_H) } else { (NODE_W, NODE_H) };
        let nodes: Vec<(String, Option<String>)> = shown.iter().map(|a| (a.id.clone(), a.parent_id.clone())).collect();
        let laid = if compact { layout_indented(&nodes, node_w, node_h, C_INDENT, C_GAP_Y) } else { layout(&nodes, node_w, node_h, GAP_X, GAP_Y) };
        let rect_of = |id: &str| laid.positions.get(id).map(|&(x, y)| (PAD + x, PAD + y, node_w, node_h));

        let shown_ids: HashSet<String> = shown.iter().map(|a| a.id.clone()).collect();
        let parent_of: HashMap<String, String> = shown.iter().filter_map(|a| Some((a.id.clone(), a.parent_id.clone()?))).collect();
        let all_pairs = pairs_with_ids(&self.messages, usize::MAX);
        let split = split_pairs(&all_pairs, &parent_of, &shown_ids);

        let mut lines: Vec<Line> = Vec::new();
        // (spot, text, peer)
        let mut pills: Vec<((f32, f32), String, usize, bool)> = Vec::new();
        for agent in &shown {
            let (Some(parent), Some(child)) = (agent.parent_id.as_deref().and_then(rect_of), rect_of(&agent.id)) else { continue };
            let points = if compact { spawn_elbow_indented(parent, child) } else { spawn_elbow(parent, child) };
            if let Some(&n) = split.on_spawn.get(&agent.id) {
                // The indent gutter is too narrow for the count: in the run panel it sits on the card's top edge, near its right end.
                let spot = if compact { (child.0 + child.2 - PILL_W / 2. - 6., child.1) } else { pill_spot(&points) };
                pills.push((spot, format!("spawn-{}", agent.id), n, false));
            }
            lines.push(Line { grow: self.shell.node_phases.get(&agent.id).map_or(1., |p| p.p), points, dashed: false, color: t.line2 });
        }
        for (a, b, n) in &split.messages {
            let (Some(ra), Some(rb)) = (rect_of(a), rect_of(b)) else { continue };
            if compact {
                // Out of the right edge of each card into the free gutter, along it, and back in.
                let (ya, yb) = (ra.1 + ra.3 / 2., rb.1 + rb.3 / 2.);
                let gx = PAD + laid.width + C_GUTTER;
                pills.push(((gx, (ya + yb) / 2.), format!("msg-{a}-{b}"), *n, true));
                lines.push(Line { grow: 1., points: vec![(ra.0 + ra.2, ya), (gx, ya), (gx, yb), (rb.0 + rb.2, yb)], dashed: true, color: t.ac_line });
                continue;
            }
            let (from, to) = nearest_sides(ra, rb);
            // Two cards of one row with another card between them: go round under the row, not through it.
            let same_row = (ra.1 - rb.1).abs() < 1.;
            let (lo, hi) = (ra.0.min(rb.0), ra.0.max(rb.0));
            let blocked = same_row && shown.iter().filter_map(|o| rect_of(&o.id)).any(|o| (o.1 - ra.1).abs() < 1. && o.0 > lo + 1. && o.0 < hi - 1.);
            let points = if blocked {
                let (ax, bx) = (ra.0 + ra.2 / 2., rb.0 + rb.2 / 2.);
                let low = ra.1 + ra.3;
                vec![(ax, low), (ax, low + 14.), (bx, low + 14.), (bx, low)]
            } else {
                vec![from, to]
            };
            pills.push((pill_spot(&points), format!("msg-{a}-{b}"), *n, true));
            lines.push(Line { grow: 1., points, dashed: true, color: t.ac_line });
        }

        // The gutter of the message-only edges widens the run panel's diagram.
        let gutter = if compact && split.messages.iter().any(|(a, b, _)| rect_of(a).is_some() && rect_of(b).is_some()) { C_GUTTER } else { 0. };
        let (content_w, content_h) = (laid.width + gutter, laid.height);
        // Auto-fit: while the user has not panned or zoomed, a change of the diagram, the viewport or the placement fits again.
        let measured = viewport.get();
        let card_rects: Vec<Rect> = shown.iter().filter_map(|a| rect_of(&a.id)).collect();
        let (zoom, selected, offset, auto, refit) = super::screen_state::with(cx, |s| {
            let g = &mut s.graph;
            if g.compact != compact {
                // The two placements lay the agents out differently: a view of one means nothing in the other.
                g.compact = compact;
                g.auto = true;
            }
            g.content = (content_w, content_h);
            g.cards = card_rects;
            let key = FitKey { content: (content_w, content_h), viewport: measured, compact };
            let mut refit = false;
            if g.auto && measured.0 > 0. && measured.1 > 0. && g.fitted != Some(key) {
                let (zoom, offset) = fit(key.content, measured, FIT_MARGIN, compact);
                refit = (zoom - g.zoom).abs() > 1e-4;
                (g.zoom, g.offset, g.fitted) = (zoom, offset, Some(key));
            }
            (g.zoom, g.selected.clone(), g.offset, g.auto, refit)
        });

        let asking: HashSet<&str> = self.pending_questions().map(|q| q.agent_id.as_str()).collect();
        let name_of: HashMap<String, String> = self.agents.iter().map(|a| (a.id.clone(), a.name.clone())).collect();
        let cards: Vec<AnyElement> = shown
            .iter()
            .filter_map(|agent| {
                let (x, y, _, _) = rect_of(&agent.id)?;
                let waits = asking.contains(agent.id.as_str()) || matches!(agent.status, AgentStatus::NeedsApproval | AgentStatus::Held);
                let (_, dashed) = node_look(agent.status, asking.contains(agent.id.as_str()));
                let status = Status::from(agent.status);
                let closed = !agent.status.is_open();
                let id = agent.id.clone();
                let node_p = self.shell.node_phases.get(&agent.id).map_or(1., |p| p.p);
                let is_selected = selected.as_deref() == Some(agent.id.as_str());
                let now_text = agent.now.trim();
                let word = agent_word(agent);
                let repeats = now_text.to_lowercase().starts_with(&word.to_lowercase());
                let second = if closed || now_text.is_empty() {
                    word.to_string()
                } else if repeats {
                    now_text.to_string()
                } else {
                    format!("{word} \u{b7} {now_text}")
                };
                // The agent's tokens, and its lines once it has some (the design's third line: model left,
                // figures right).
                let tokens_text = self.usage.as_ref().map(|_| {
                    figures::agent_usage(self.usage.as_ref(), &agent.id).map(|u| figures::tokens_short(figures::tokens_all(&u.totals))).unwrap_or_else(|| "0".into())
                });
                let agent_lines = figures::agent_lines(self.lines.as_ref(), &agent.id).map(|l| (l.added, l.removed));
                let third = short_model(&agent.model);
                Some(
                    div()
                        .id(SharedString::from(format!("graph-{}", agent.id)))
                        .absolute()
                        .left(px(x * z))
                        .top(px(y * z))
                        .w(px(node_w * z))
                        .h(px(node_h * z))
                        .px(px(9. * z))
                        .py(px(if compact { 3. } else { 5. } * z))
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap(px(if compact { 0. } else { 1. } * z))
                        .overflow_hidden()
                        .rounded(px(10. * z))
                        .border_1()
                        .when(dashed, |d| d.border_dashed())
                        .border_color(node_border(agent.status, asking.contains(agent.id.as_str()), is_selected, t))
                        .bg(t.s1)
                        .cursor_pointer()
                        .when(node_p < 1., |d| d.opacity(node_p))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap(px(6. * z))
                                // A fixed line box on every line (a line taller than the card's inner height would shrink
                                // and cut the descenders of the one below).
                                .line_height(px(LINE_1_H * z))
                                .h(px(LINE_1_H * z))
                                .child(glyph(status, (12. * z).max(6.), cx))
                                .child(div().flex_none().child(crate::ui::icons::icon(self.role_icon_of(agent), (12. * z).max(6.), t.mu)))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(12. * z))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if closed { t.mu } else { t.tx })
                                        .child(agent.name.clone()),
                                )
                                .when(waits && z >= 0.5, |row| {
                                    row.child(
                                        div()
                                            .flex_none()
                                            .px(px(5. * z))
                                            .h(px(16. * z))
                                            .flex()
                                            .items_center()
                                            .rounded(px(4. * z))
                                            .border_1()
                                            .border_color(t.amb_line)
                                            .bg(t.amb_tint)
                                            .text_color(t.amb_tx)
                                            .text_size(px(9.5 * z))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("YOU"),
                                    )
                                }),
                        )
                        .when(!closed, |d| d.child(div().flex_none().h(px(LINE_2_H * z)).line_height(px(LINE_2_H * z)).truncate().text_size(px(11. * z)).text_color(t.tx2).child(second)))
                        .when(!closed || tokens_text.is_some(), |d| {
                            d.child(
                                div()
                                    .flex()
                                    .gap(px(8. * z))
                                    .flex_none()
                                    .h(px(LINE_3_H * z))
                                    .overflow_hidden()
                                    .line_height(px(LINE_3_H * z))
                                    .font_family(mono_font(cx))
                                    .text_size(px(10.5 * z))
                                    .text_color(t.fa)
                                    .child(div().min_w_0().truncate().child(if closed { String::new() } else { third }))
                                    .child(div().flex_1())
                                    .children(tokens_text.map(|text| div().flex_none().whitespace_nowrap().child(text)))
                                    .children(agent_lines.map(|(added, removed)| super::figure_views::lines_span(added, removed, cx))),
                            )
                        })
                        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                            if event.click_count() >= 2 {
                                this.show_agent(id.clone(), cx);
                            } else {
                                super::screen_state::with(cx, |s| s.graph.selected = Some(id.clone()));
                                cx.notify();
                            }
                        }))
                        .into_any_element(),
                )
            })
            .collect();

        let pill_elements: Vec<AnyElement> = pills
            .into_iter()
            .map(|((x, y), key, count, peer)| {
                let w = PILL_W;
                div()
                    .absolute()
                    .left(px((x - w / 2.) * z))
                    .top(px((y - PILL_H / 2.) * z))
                    .w(px(w * z))
                    .h(px(PILL_H * z))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8. * z))
                    .border_1()
                    .when(peer, |d| d.border_dashed())
                    .border_color(if peer { t.ac_line } else { t.line2 })
                    .bg(t.s1)
                    .font_family(mono_font(cx))
                    .text_size(px(10. * z))
                    .text_color(if peer { t.ac_text } else { t.tx2 })
                    // The count ticks up with the figure rule (400 ms) when a message passes.
                    .child(crate::ui::components::Counted::new(SharedString::from(format!("link-count-{key}")), count as f64, |v| (v.round() as u64).to_string()))
                    .into_any_element()
            })
            .collect();

        // The popover of the selected node, beside it.
        let popover = selected.as_deref().and_then(|id| {
            let agent = shown.iter().find(|a| a.id == id)?;
            let (x, y, _, _) = rect_of(id)?;
            let links = links_text(&links_of(id, &parent_of, &all_pairs, &name_of));
            let (open_id, pause_id) = (agent.id.clone(), agent.id.clone());
            let (pause_label, pause_enabled) = super::pause_button(agent.status);
            Some(
                div()
                    .id("graph-popover")
                    .absolute()
                    // A child of the viewport, drawn over the zoom box, so its place is the card's plus the pan offset.
                    // Beside the card at full width. The run panel has no room beside it: under the card, from the
                    // left edge of the diagram; over the card when the card sits in the lower half of the panel.
                    .map(|d| {
                        let (card_top, card_bottom) = (offset.1 + y * z, offset.1 + (y + node_h) * z);
                        if !compact {
                            // To the right of the card; to its left when the right has no room for it.
                            let right = offset.0 + (x + node_w) * z + 10.;
                            let left = offset.0 + x * z - 10. - 250.;
                            d.left(px(if measured.0 > 0. && right + 250. > measured.0 && left >= 0. { left } else { right })).top(px(card_top))
                        } else if measured.1 > 0. && (card_top + card_bottom) / 2. > measured.1 / 2. {
                            d.left(px(offset.0 + PAD * z)).bottom(px(measured.1 - card_top + 6.))
                        } else {
                            d.left(px(offset.0 + PAD * z)).top(px(card_bottom + 6.))
                        }
                    })
                    .w(px(250.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(t.line)
                    .bg(t.s1)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(glyph_for(SharedString::from(format!("pop-g-{}", agent.id)), Status::from(agent.status), 14.))
                            .child(div().flex_none().child(crate::ui::icons::icon(self.role_icon_of(agent), 14., t.mu)))
                            .child(div().flex_1().min_w_0().truncate().text_size(px(12.5)).font_weight(FontWeight::BOLD).text_color(t.tx).child(agent.name.clone()))
                            .child(IconBtn::new("graph-popover-close", "x", "Close").small().on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                                super::screen_state::with(cx, |s| s.graph.selected = None);
                                cx.notify();
                            }))),
                    )
                    .when(!links.is_empty(), |d| d.child(div().text_size(px(11.5)).line_height(relative(1.4)).text_color(t.tx2).child(format!("Links: {links}"))))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(Btn::new("graph-open-agent", "Open agent").size(BtnSize::Small).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.show_agent(open_id.clone(), cx))))
                            .when(agent.status.is_open(), |d| {
                                d.child(
                                    Btn::new("graph-pause-agent", pause_label)
                                        .kind(BtnKind::Ghost)
                                        .size(BtnSize::Small)
                                        .disabled(!pause_enabled)
                                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                            this.request(super::pause_command(pause_id.clone(), pause_label));
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .into_any_element(),
            )
        });

        let (width, height) = ((content_w + 2. * PAD) * z, (content_h + 2. * PAD) * z);
        let line_width = (2. * z).max(1.);
        let paint = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                for line in &lines {
                    let mut builder = PathBuilder::stroke(px(line_width));
                    if line.dashed {
                        builder = builder.dash_array(&[px(6. * z), px(4. * z)]);
                    }
                    for (i, &(x, y)) in truncate_polyline(&line.points, line.grow).iter().enumerate() {
                        let at = point(bounds.origin.x + px(x * z), bounds.origin.y + px(y * z));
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

        // While a drag pans, the move and release are caught at the window, so the drag goes on outside the canvas. These are
        // registered in the paint of the grid below, once per frame, for as long as `pan` is set.
        let pan_active = super::screen_state::with(cx, |s| s.graph.pan.is_some());
        let pan_move = cx.listener(|_, event: &MouseMoveEvent, _, cx| {
            let moved = super::screen_state::with(cx, |s| {
                let start = s.graph.pan?;
                if event.pressed_button != Some(MouseButton::Left) {
                    // The release happened where the window did not see it.
                    s.graph.pan = None;
                    return Some(());
                }
                let (dx, dy) = (f32::from(event.position.x - start.mouse.x), f32::from(event.position.y - start.mouse.y));
                // A click that wobbles a little is not a pan, and keeps auto-fit.
                if dx.abs() < 3. && dy.abs() < 3. {
                    return None;
                }
                let viewport = s.graph_viewport.get();
                s.graph.pan_to((start.offset.0 + dx, start.offset.1 + dy), viewport);
                Some(())
            });
            if moved.is_some() {
                cx.notify();
            }
        });
        let pan_up = cx.listener(|_, _: &MouseUpEvent, _, cx| {
            if super::screen_state::with(cx, |s| s.graph.pan.take().is_some()) {
                cx.notify();
            }
        });

        // The dot grid of the canvas, painted over the viewport, and the measure of the viewport for "fit".
        let dot = t.line2;
        let measure = viewport.clone();
        let grid = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                // The measure is read a frame late by the fit: when it changed (or a fit changed the zoom, which the eased zoom
                // reads at the start of the frame), ask for one more frame. Only a change asks, so this does not loop.
                let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                if measure.get() != size || refit {
                    measure.set(size);
                    window.request_animation_frame();
                }
                if pan_active {
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture {
                            pan_move(event, window, cx);
                        }
                    });
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            pan_up(event, window, cx);
                        }
                    });
                }
                // One dashed hairline per row (dots 1.5 pt wide, 20 pt apart) instead of a quad per dot: a
                // quad per dot was about two thousand primitives, redrawn on every keystroke anywhere.
                let step = 20.;
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                for r in 0..(h / step) as i32 + 1 {
                    let y = r as f32 * step + 10.75;
                    let mut builder = PathBuilder::stroke(px(1.5)).dash_array(&[px(1.5), px(step - 1.5)]);
                    builder.move_to(bounds.origin + point(px(10.), px(y)));
                    builder.line_to(bounds.origin + point(px(w + step), px(y)));
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, dot);
                    }
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let content = div()
            .absolute()
            .left(px(offset.0))
            .top(px(offset.1))
            .w(px(width))
            .h(px(height))
            .child(paint)
            .children(cards)
            .children(pill_elements);

        let canvas_area = div()
            .id("graph-scroll")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, event: &MouseDownEvent, _, cx| {
                    super::screen_state::with(cx, |s| {
                        s.graph.pan = Some(PanStart { mouse: event.position, offset: s.graph.offset });
                        // Clicking the background closes the popover.
                        s.graph.selected = None;
                    });
                    cx.notify();
                }),
            )
            // The trackpad and the wheel pan the diagram.
            .on_scroll(cx.listener(|_, event: &ScrollEvent, window, cx| {
                let delta = event.delta.pixel_delta(window.line_height());
                super::screen_state::with(cx, |s| {
                    let viewport = s.graph_viewport.get();
                    let (x, y) = (s.graph.offset.0 + f32::from(delta.x), s.graph.offset.1 + f32::from(delta.y));
                    s.graph.pan_to((x, y), viewport);
                });
                cx.notify();
            }))
            .child(content);

        let widened_note = widened.then(|| {
            div()
                .id("graph-widened")
                .absolute()
                .left(px(14.))
                .top(px(10.))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(8.))
                .border_1()
                .border_color(t.line)
                .bg(t.s1)
                .text_size(px(11.))
                .text_color(t.mu)
                .child(format!("No agent is open: showing all {} of this run", shown.len()))
        });

        let legend = (!compact).then(|| {
            let sample = |dashed: bool, color: Hsla| {
                div().w(px(22.)).h(px(0.)).border_t_2().when(dashed, |d| d.border_dashed()).border_color(color)
            };
            div()
                .absolute()
                .left(px(14.))
                .bottom(px(14.))
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(8.))
                .border_1()
                .border_color(t.line)
                .bg(t.s1)
                .text_size(px(11.))
                .text_color(t.mu)
                .child(div().flex().items_center().gap(px(6.)).child(sample(false, t.line2)).child("started"))
                .child(div().flex().items_center().gap(px(6.)).child(sample(true, t.ac_line)).child("messages only"))
                .child("The number is how many messages passed on the link \u{b7} Double-click a node to open it \u{b7} drag to pan")
        });

        let zoom_box = div()
            .absolute()
            .right(px(14.))
            .bottom(px(14.))
            .flex()
            .items_center()
            .gap(px(2.))
            .px(px(4.))
            .py(px(3.))
            .rounded(px(8.))
            .border_1()
            .border_color(t.line)
            .bg(t.s1)
            .child(IconBtn::new("graph-zoom-out", "minus", "Zoom out").small().on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                super::screen_state::with(cx, |s| {
                    let viewport = s.graph_viewport.get();
                    s.graph.zoom_to(zoom_out(s.graph.zoom), viewport);
                });
                cx.notify();
            })))
            .child(div().w(px(44.)).text_center().font_family(mono_font(cx)).text_size(px(11.5)).text_color(t.tx).child(zoom_label(zoom)))
            .child(IconBtn::new("graph-zoom-in", "plus", "Zoom in").small().on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                super::screen_state::with(cx, |s| {
                    let viewport = s.graph_viewport.get();
                    s.graph.zoom_to(zoom_in(s.graph.zoom), viewport);
                });
                cx.notify();
            })))
            .child(div().w(px(1.)).h(px(16.)).mx(px(2.)).bg(t.line))
            .child(
                Btn::new("graph-fit", "Fit")
                    // Lit while the view fits itself.
                    .kind(if auto { BtnKind::Default } else { BtnKind::Ghost })
                    .size(BtnSize::Small)
                    .icon("scan")
                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                        super::screen_state::with(cx, |s| s.graph.refit());
                        cx.notify();
                    })),
            );

        div()
            .id("graph")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .bg(t.bg)
            .child(grid)
            .child(canvas_area)
            .children(legend)
            .children(widened_note)
            .child(zoom_box)
            .children(popover)
            .into_any_element()
    }
}

/// The model as the third line of a graph node shows it: `sonnet`, `opus`, `haiku`; any other name as it is.
fn short_model(model: &str) -> String {
    ["opus", "sonnet", "haiku"].iter().find(|name| model.contains(**name)).map(|n| n.to_string()).unwrap_or_else(|| model.to_string())
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::{LinkInfo, Scope, ZOOM_STEPS, current_run, effective_scope, fit, fit_zoom, keep_card_in_view, kept, layout, layout_indented, links_of, links_text, nearest_sides, node_border, node_look, spawn_elbow, spawn_elbow_indented, split_pairs, zoom_about, zoom_in, zoom_label, zoom_out};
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

    const IND: f32 = 20.;
    const IGY: f32 = 10.;

    fn indented(list: &[(&'static str, Option<&'static str>)]) -> super::Layout<&'static str> {
        layout_indented(&nodes(list), W, H, IND, IGY)
    }

    #[test]
    fn an_indented_single_node_sits_at_the_origin() {
        let l = indented(&[("m", None)]);
        assert_eq!(l.positions["m"], (0., 0.));
        assert_eq!((l.width, l.height), (W, H));
        let none = indented(&[]);
        assert!(none.positions.is_empty());
        assert_eq!((none.width, none.height), (0., 0.));
    }

    #[test]
    fn an_indented_chain_steps_in_and_down() {
        let l = indented(&[("m", None), ("a", Some("m")), ("b", Some("a"))]);
        assert_eq!(l.positions["m"], (0., 0.));
        assert_eq!(l.positions["a"], (IND, H + IGY));
        assert_eq!(l.positions["b"], (2. * IND, 2. * (H + IGY)));
        assert_eq!(l.width, 2. * IND + W);
        assert_eq!(l.height, 3. * H + 2. * IGY);
    }

    #[test]
    fn indented_siblings_follow_their_subtrees_depth_first() {
        // m has children a and b; a has a child a1. Rows: m, a, a1, b.
        let l = indented(&[("m", None), ("a", Some("m")), ("b", Some("m")), ("a1", Some("a"))]);
        let row = H + IGY;
        assert_eq!(l.positions["m"], (0., 0.));
        assert_eq!(l.positions["a"], (IND, row));
        assert_eq!(l.positions["a1"], (2. * IND, 2. * row));
        assert_eq!(l.positions["b"], (IND, 3. * row));
        assert_eq!(l.width, 2. * IND + W);
        assert_eq!(l.height, 4. * H + 3. * IGY);
    }

    #[test]
    fn indented_roots_stack_and_a_missing_parent_makes_a_root() {
        let l = indented(&[("m1", None), ("c1", Some("m1")), ("m2", None), ("x", Some("gone"))]);
        let row = H + IGY;
        assert_eq!(l.positions["m1"], (0., 0.));
        assert_eq!(l.positions["c1"], (IND, row));
        assert_eq!(l.positions["m2"], (0., 2. * row));
        assert_eq!(l.positions["x"], (0., 3. * row));
        assert_eq!(l.width, IND + W);
        assert_eq!(l.height, 4. * H + 3. * IGY);
    }

    #[test]
    fn an_indented_spawn_edge_drops_from_the_parent_and_turns_right_into_the_child() {
        let parent = (24. + 22., 24., 200., 52.);
        let child = (24. + 44., 24. + 124., 200., 52.);
        // Down from the parent's bottom edge, 11 in from its left, to the child's middle, then to the child's left edge.
        assert_eq!(spawn_elbow_indented(parent, child), vec![(57., 76.), (57., 174.), (68., 174.)]);
    }

    #[test]
    fn panning_keeps_a_card_in_view() {
        // Two cards 100 by 50: one at the origin, one far to the right and down.
        let cards = [(0., 0., 100., 50.), (400., 300., 100., 50.)];
        let v = (500., 400.);
        // A card shows enough: unchanged.
        assert_eq!(keep_card_in_view((10., 20.), 1., &cards, v, 48.), (10., 20.));
        // Pushed far down and right: the first card comes back to the corner, 48 pt of it showing on each axis.
        assert_eq!(keep_card_in_view((1000., 1000.), 1., &cards, v, 48.), (452., 352.));
        // Pushed far up and left: the nearest card is the second one.
        assert_eq!(keep_card_in_view((-1000., -1000.), 1., &cards, v, 48.), (-452., -302.));
        // The empty middle of the bounding box in view is not enough: the nearer card is brought in.
        assert_eq!(keep_card_in_view((300., 300.), 1., &cards[..1], (200., 200.), 48.), (152., 152.));
        // The zoom scales the cards.
        assert_eq!(keep_card_in_view((1000., 0.), 0.5, &cards[..1], v, 48.), (452., 0.));
        // A card smaller than `keep` stays whole.
        assert_eq!(keep_card_in_view((-50., 900.), 1., &[(0., 0., 30., 30.)], v, 48.), (0., 370.));
        // An unmeasured viewport or no cards change nothing.
        assert_eq!(keep_card_in_view((-1000., 1000.), 1., &cards, (0., 0.), 48.), (-1000., 1000.));
        assert_eq!(keep_card_in_view((-1000., 1000.), 1., &[], v, 48.), (-1000., 1000.));
    }


    #[test]
    fn zoom_about_keeps_the_anchor_in_place() {
        let (offset, anchor) = ((10., 20.), (100., 100.));
        let moved = zoom_about(offset, 1., 2., anchor);
        assert_eq!(moved, (-80., -60.));
        // The point of the diagram that was under the anchor still is.
        assert_eq!((moved.0 + 90. * 2., moved.1 + 80. * 2.), anchor);
        assert_eq!(zoom_about(offset, 1., 1., anchor), offset);
        assert_eq!(zoom_about(moved, 2., 1., anchor), offset);
        assert_eq!(zoom_about(offset, 0., 1., anchor), offset);
    }

    #[test]
    fn fit_centres_a_diagram_that_fits_and_starts_at_the_margin_otherwise() {
        // 152 x 52 plus 24 pt of padding on each side is 200 x 100: it fits at 100%, centred.
        assert_eq!(fit((152., 52.), (500., 400.), 12., false), (1., (150., 150.)));
        // In the run panel it stays at the top.
        assert_eq!(fit((152., 52.), (500., 400.), 12., true), (1., (150., 12.)));
        // Shrunk to exactly the room: 250 of 274, centred across.
        assert_eq!(fit((452., 52.), (274., 400.), 12., false), (0.5, (12., 175.)));
        // Too wide even at 25%: starts at the margin; the height is centred.
        assert_eq!(fit((1952., 52.), (500., 400.), 12., false), (0.25, (12., 187.5)));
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
    fn the_current_run_is_the_sidecars_or_else_the_one_of_the_newest_agent() {
        let runs = [Some("run-1"), Some("run-2"), Some("run-1"), Some("run-2")];
        assert_eq!(current_run(&runs, None), [1, 3]);
        assert_eq!(current_run(&runs, Some("run-1")), [0, 2]);
        // A run without agents (a new session that has no Master yet) falls back to the newest one.
        assert_eq!(current_run(&runs, Some("run-9")), [1, 3]);
        assert_eq!(current_run(&[None, None], None), [0, 1]);
        assert!(current_run(&[], Some("run-1")).is_empty());
    }

    #[test]
    fn open_agents_widen_to_the_whole_run_while_only_the_master_is_open() {
        let finished = vec![agent("m", None, true), agent("a", Some("m"), false), agent("a1", Some("a"), false), agent("b", Some("m"), false)];
        assert_eq!(effective_scope(&finished, Scope::Open), Scope::All);
        assert_eq!(kept(&finished, effective_scope(&finished, Scope::Open)).len(), 4);
        // A Master that is closed too, and a run with the Master alone, widen as well.
        assert_eq!(effective_scope(&[agent("m", None, false), agent("a", Some("m"), false)], Scope::Open), Scope::All);
        assert_eq!(effective_scope(&[agent("m", None, true)], Scope::Open), Scope::All);
        // One open agent other than a Master keeps the choice; "All this run" is never changed.
        let busy = vec![agent("m", None, true), agent("a", Some("m"), true), agent("b", Some("m"), false)];
        assert_eq!(effective_scope(&busy, Scope::Open), Scope::Open);
        assert_eq!(effective_scope(&finished, Scope::All), Scope::All);
        assert_eq!(Scope::Open.compact_label(), "Open");
        assert_eq!(Scope::All.compact_label(), "All");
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

    #[test]
    fn zoom_moves_along_the_steps_and_stops_at_the_ends() {
        assert_eq!(zoom_in(1.), 1.25);
        assert_eq!(zoom_out(1.), 0.8);
        assert_eq!(zoom_in(2.), 2.);
        assert_eq!(zoom_out(ZOOM_STEPS[0]), ZOOM_STEPS[0]);
        // A fitted zoom between two steps goes to the next one in the direction asked.
        assert_eq!(zoom_in(0.63), 0.67);
        assert_eq!(zoom_out(0.63), 0.5);
        assert_eq!(zoom_label(1.), "100%");
        assert_eq!(zoom_label(0.67), "67%");
    }

    #[test]
    fn fit_shows_the_whole_diagram_without_enlarging_it() {
        // The padding (24 pt each side) counts: 852 x 552 is 900 x 600 padded, in a 450 x 600 viewport with 0 margin: half the width.
        assert_eq!(fit_zoom((852., 552.), (450., 600.), 0.), 0.5);
        // Taller than wide: the height decides.
        assert_eq!(fit_zoom((352., 752.), (800., 400.), 0.), 0.5);
        // The margin counts on both sides: 200 padded in 124 minus 24.
        assert_eq!(fit_zoom((152., 52.), (124., 600.), 12.), 0.5);
        // A small diagram stays at 100%.
        assert_eq!(fit_zoom((100., 100.), (800., 600.), 12.), 1.);
        // Never below 25%, and an empty measure means 100%.
        assert_eq!(fit_zoom((10_000., 100.), (400., 400.), 0.), 0.25);
        assert_eq!(fit_zoom((0., 0.), (400., 400.), 0.), 1.);
        assert_eq!(fit_zoom((400., 400.), (0., 0.), 0.), 1.);
    }

    #[test]
    fn the_popover_lists_spawn_links_then_message_only_links() {
        let parent_of: HashMap<String, String> = [("dev", "lead"), ("test", "dev"), ("other", "lead")].into_iter().map(|(c, p)| (c.to_string(), p.to_string())).collect();
        let names: HashMap<String, String> = [("lead", "Leader #1"), ("dev", "Developer #2"), ("test", "Tester #1"), ("other", "Developer #1")]
            .into_iter()
            .map(|(i, n)| (i.to_string(), n.to_string()))
            .collect();
        let pairs = vec![pair(Some("dev"), Some("lead"), 11), pair(Some("dev"), Some("test"), 3), pair(Some("dev"), Some("other"), 5), pair(None, Some("dev"), 2)];
        let links = links_of("dev", &parent_of, &pairs, &names);
        assert_eq!(
            links,
            vec![
                LinkInfo { other: "Leader #1".into(), count: 11, messages_only: false },
                LinkInfo { other: "Tester #1".into(), count: 3, messages_only: false },
                LinkInfo { other: "Developer #1".into(), count: 5, messages_only: true },
            ]
        );
        assert_eq!(links_text(&links), "Leader #1 (11), Tester #1 (3), Developer #1 (5, messages only)");
        // A spawn link nobody wrote on has no count.
        let quiet = links_of("lead", &parent_of, &[], &names);
        assert_eq!(links_text(&quiet), "Developer #2, Developer #1");
        assert_eq!(links_text(&[]), "");
    }

    #[test]
    fn node_borders_follow_the_design() {
        let t = crate::ui::theme::Tokens::for_mode(true);
        assert_eq!(node_border(AgentStatus::Running, false, true, t), t.ac);
        assert_eq!(node_border(AgentStatus::Error, false, false, t), t.red_line);
        assert_eq!(node_border(AgentStatus::NeedsApproval, false, false, t), t.amb_line);
        assert_eq!(node_border(AgentStatus::Idle, true, false, t), t.amb_line);
        assert_eq!(node_border(AgentStatus::Running, false, false, t), t.line2);
    }
}
