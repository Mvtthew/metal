//! The step graph of a workflow (screens.md 3.22, 3.24): which column and row each step stands in,
//! where the connector lines run, and the canvas that draws the cards and the lines. The layout is
//! pure and unit tested; the run page and the editor both use it.

use gpui_kit::prelude::*;
use gpui_kit::*;

/// Width of a step card.
pub const CARD_W: f32 = 190.;
/// Height of a step card; the cards are fixed so the connectors can be worked out.
pub const CARD_H: f32 = 92.;
/// Space between two columns, where the connector runs.
pub const COL_GAP: f32 = 30.;
/// Space between two rows.
pub const ROW_GAP: f32 = 28.;
/// Space between the canvas edge and the first card.
pub const PAD_X: f32 = 20.;
pub const PAD_Y: f32 = 24.;
/// Thickness of a connector line.
pub const LINE: f32 = 2.;

/// Where one step stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub col: usize,
    pub row: usize,
    pub x: f32,
    pub y: f32,
}

/// A connector piece: a thin rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seg {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// The layout of a graph: a position for each step (in the order given), the edges from a needed
/// step to the step that needs it, and the size of the canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphLayout {
    pub nodes: Vec<Placed>,
    /// (needed step, step that needs it), as indices into `nodes`.
    pub edges: Vec<(usize, usize)>,
    pub width: f32,
    pub height: f32,
}

/// Lays steps out in columns: a step stands one column right of the furthest step it needs. Within
/// a column steps keep their order, each in the row of its first needed step when that is free.
/// `steps` are (id, ids of the steps it needs); an unknown id or the step's own id is ignored, and
/// a circle (which the editor refuses) does not loop.
pub fn layout(steps: &[(&str, &[String])]) -> GraphLayout {
    let index = |id: &str| steps.iter().position(|(s, _)| *s == id);
    let parents: Vec<Vec<usize>> = steps
        .iter()
        .enumerate()
        .map(|(i, (_, needs))| {
            let mut found: Vec<usize> = needs.iter().filter_map(|n| index(n)).filter(|p| *p != i).collect();
            found.dedup();
            found
        })
        .collect();

    // Column: the longest chain of needs behind the step.
    fn column(i: usize, parents: &[Vec<usize>], memo: &mut [Option<usize>], visiting: &mut [bool]) -> usize {
        if let Some(c) = memo[i] {
            return c;
        }
        if visiting[i] {
            return 0;
        }
        visiting[i] = true;
        let c = parents[i].iter().map(|p| column(*p, parents, memo, visiting) + 1).max().unwrap_or(0);
        visiting[i] = false;
        memo[i] = Some(c);
        c
    }
    let mut memo = vec![None; steps.len()];
    let mut visiting = vec![false; steps.len()];
    let cols: Vec<usize> = (0..steps.len()).map(|i| column(i, &parents, &mut memo, &mut visiting)).collect();

    let max_col = cols.iter().copied().max().map_or(0, |c| c + 1);
    let mut rows: Vec<Option<usize>> = vec![None; steps.len()];
    let mut taken: Vec<Vec<usize>> = vec![Vec::new(); max_col];
    for col in 0..max_col {
        for i in (0..steps.len()).filter(|i| cols[*i] == col) {
            let want = parents[i].iter().filter(|p| cols[**p] < col).filter_map(|p| rows[*p]).min().unwrap_or(0);
            let mut row = want;
            while taken[col].contains(&row) {
                row += 1;
            }
            taken[col].push(row);
            rows[i] = Some(row);
        }
    }
    let nodes: Vec<Placed> = (0..steps.len())
        .map(|i| {
            let (col, row) = (cols[i], rows[i].unwrap_or(0));
            Placed { col, row, x: PAD_X + col as f32 * (CARD_W + COL_GAP), y: PAD_Y + row as f32 * (CARD_H + ROW_GAP) }
        })
        .collect();
    let edges = parents.iter().enumerate().flat_map(|(i, ps)| ps.iter().map(move |p| (*p, i))).collect();
    let n_cols = nodes.iter().map(|n| n.col + 1).max().unwrap_or(0);
    let n_rows = nodes.iter().map(|n| n.row + 1).max().unwrap_or(0);
    let width = if n_cols == 0 { 0. } else { PAD_X * 2. + n_cols as f32 * CARD_W + (n_cols - 1) as f32 * COL_GAP };
    let height = if n_rows == 0 { 0. } else { PAD_Y * 2. + n_rows as f32 * CARD_H + (n_rows - 1) as f32 * ROW_GAP };
    GraphLayout { nodes, edges, width, height }
}

/// The pieces of the connectors: from the right edge of a needed step, across to the middle of the
/// gap, up or down to the row of the step that needs it, and across to its left edge.
pub fn connectors(layout: &GraphLayout) -> Vec<Seg> {
    let mut segs: Vec<Seg> = Vec::new();
    let mut push = |seg: Seg| {
        if seg.w > 0. && seg.h > 0. && !segs.contains(&seg) {
            segs.push(seg);
        }
    };
    for (from, to) in &layout.edges {
        let (a, b) = (layout.nodes[*from], layout.nodes[*to]);
        let (ax, ay) = (a.x + CARD_W, a.y + CARD_H / 2.);
        let (bx, by) = (b.x, b.y + CARD_H / 2.);
        if bx <= ax {
            continue;
        }
        let half = LINE / 2.;
        if (ay - by).abs() < 0.5 {
            push(Seg { x: ax, y: ay - half, w: bx - ax, h: LINE });
            continue;
        }
        let mid = bx - COL_GAP / 2.;
        push(Seg { x: ax, y: ay - half, w: mid - ax + half, h: LINE });
        push(Seg { x: mid - half, y: ay.min(by) - half, w: LINE, h: (ay - by).abs() + LINE });
        push(Seg { x: mid - half, y: by - half, w: bx - mid + half, h: LINE });
    }
    segs
}

/// The canvas: the connector lines, then the cards (`cards[i]` stands where node `i` is placed).
/// It has the size of the layout; put it inside a scrolling element.
pub fn graph_canvas(layout: &GraphLayout, line: Hsla, cards: Vec<AnyElement>) -> Div {
    let mut canvas = div().relative().flex_none().w(px(layout.width)).h(px(layout.height));
    for seg in connectors(layout) {
        canvas = canvas.child(div().absolute().left(px(seg.x)).top(px(seg.y)).w(px(seg.w)).h(px(seg.h)).bg(line));
    }
    for (node, card) in layout.nodes.iter().zip(cards) {
        canvas = canvas.child(div().absolute().left(px(node.x)).top(px(node.y)).w(px(CARD_W)).h(px(CARD_H)).child(card));
    }
    canvas
}

#[cfg(test)]
mod tests {
    use super::{CARD_H, CARD_W, COL_GAP, GraphLayout, connectors, layout};
    use core::prelude::v1::test;

    fn needs(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    fn lay(steps: &[(&str, &[&str])]) -> GraphLayout {
        let owned: Vec<(String, Vec<String>)> = steps.iter().map(|(id, n)| (id.to_string(), needs(n))).collect();
        let refs: Vec<(&str, &[String])> = owned.iter().map(|(id, n)| (id.as_str(), n.as_slice())).collect();
        layout(&refs)
    }

    #[test]
    fn a_chain_runs_left_to_right_in_one_row() {
        let g = lay(&[("a", &[]), ("b", &["a"]), ("c", &["b"])]);
        assert_eq!(g.nodes.iter().map(|n| (n.col, n.row)).collect::<Vec<_>>(), vec![(0, 0), (1, 0), (2, 0)]);
        assert_eq!(g.edges, vec![(0, 1), (1, 2)]);
        assert_eq!(g.width, 20. * 2. + 3. * CARD_W + 2. * COL_GAP);
    }

    #[test]
    fn steps_that_need_the_same_step_stack_in_one_column() {
        let g = lay(&[("a", &[]), ("b", &["a"]), ("c", &["a"]), ("d", &["b", "c"])]);
        assert_eq!(g.nodes[1].col, 1);
        assert_eq!(g.nodes[2].col, 1);
        assert_ne!(g.nodes[1].row, g.nodes[2].row);
        // The join stands right of both and in the row of its first parent.
        assert_eq!(g.nodes[3].col, 2);
        assert_eq!(g.nodes[3].row, g.nodes[1].row.min(g.nodes[2].row));
    }

    #[test]
    fn a_step_stands_right_of_its_furthest_need() {
        let g = lay(&[("a", &[]), ("b", &["a"]), ("c", &["a", "b"])]);
        assert_eq!(g.nodes[2].col, 2);
    }

    #[test]
    fn two_steps_never_share_a_cell() {
        let g = lay(&[("a", &[]), ("b", &[]), ("c", &[]), ("d", &["a"]), ("e", &["a"])]);
        for (i, a) in g.nodes.iter().enumerate() {
            for b in g.nodes.iter().skip(i + 1) {
                assert!((a.col, a.row) != (b.col, b.row), "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn unknown_needs_self_needs_and_circles_do_not_break_the_layout() {
        let g = lay(&[("a", &["ghost", "a"])]);
        assert_eq!(g.nodes.len(), 1);
        assert!(g.edges.is_empty());
        let circle = lay(&[("a", &["b"]), ("b", &["a"])]);
        assert_eq!(circle.nodes.len(), 2);
        assert!(circle.width > 0.);
    }

    #[test]
    fn an_empty_graph_has_no_size() {
        let g = lay(&[]);
        assert!(g.nodes.is_empty());
        assert_eq!((g.width, g.height), (0., 0.));
    }

    #[test]
    fn a_connector_in_one_row_is_a_single_line_across_the_gap() {
        let g = lay(&[("a", &[]), ("b", &["a"])]);
        let segs = connectors(&g);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].w, COL_GAP);
        assert_eq!(segs[0].x, g.nodes[0].x + CARD_W);
    }

    #[test]
    fn a_connector_between_rows_bends_in_the_middle_of_the_gap() {
        let g = lay(&[("a", &[]), ("b", &["a"]), ("c", &["a"])]);
        // a -> c goes down: a horizontal piece, a vertical one and a horizontal one.
        let down = connectors(&g);
        let vertical: Vec<_> = down.iter().filter(|s| s.h > s.w).collect();
        assert_eq!(vertical.len(), 1);
        assert!(vertical[0].h >= CARD_H);
        assert!(down.iter().all(|s| s.x >= 0. && s.x + s.w <= g.width));
    }
}
