//! Data display (system.md 5.16 and the tables of the screens): the diff view, key-value list,
//! table with an optional fixed first column, and the "by whom / when" line. Charts are in
//! [`charts`](super::charts).

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::components::mono_font;
use super::icons::icon;
use super::theme::tokens;

// Diff ------------------------------------------------------------------------------------

/// One line of a diff, with the line numbers of the old and the new file it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffLine {
    /// Unchanged: present in both files.
    Context {
        /// Line number in the old file.
        old: u32,
        /// Line number in the new file.
        new: u32,
        /// The text, without the leading space.
        text: String,
    },
    /// Only in the new file.
    Added {
        /// Line number in the new file.
        new: u32,
        /// The text, without the leading plus.
        text: String,
    },
    /// Only in the old file.
    Removed {
        /// Line number in the old file.
        old: u32,
        /// The text, without the leading minus.
        text: String,
    },
}

impl DiffLine {
    fn is_context(&self) -> bool {
        matches!(self, DiffLine::Context { .. })
    }
}

/// A hunk: its `@@ -14,9 +14,15 @@ fn name` header and its lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffHunk {
    /// The header line as git writes it.
    pub header: String,
    /// The lines in order.
    pub lines: Vec<DiffLine>,
}

/// Reads the numbers of a hunk header: (old start, old count, new start, new count).
fn parse_hunk_header(line: &str) -> Option<(u32, u32, u32, u32)> {
    let rest = line.strip_prefix("@@ -")?;
    let (old, rest) = rest.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let range = |s: &str| -> Option<(u32, u32)> {
        match s.split_once(',') {
            Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
            None => Some((s.parse().ok()?, 1)),
        }
    };
    let (os, oc) = range(old)?;
    let (ns, nc) = range(new)?;
    Some((os, oc, ns, nc))
}

/// Parses a unified diff (`git diff` output) into hunks. File headers, `index` lines and anything
/// outside a hunk are skipped; the line counts of each header decide where it ends, so a removed
/// line that starts with `--` is not mistaken for the next file's header.
pub fn parse_unified(diff: &str) -> Vec<DiffHunk> {
    let mut hunks = Vec::new();
    let mut lines = diff.lines().peekable();
    while let Some(line) = lines.next() {
        let Some((mut old, old_count, mut new, new_count)) = parse_hunk_header(line) else { continue };
        let (mut old_left, mut new_left) = (old_count, new_count);
        let mut hunk = DiffHunk { header: line.to_string(), lines: Vec::new() };
        while old_left > 0 || new_left > 0 {
            let Some(&next) = lines.peek() else { break };
            let (sign, text) = match next.chars().next() {
                Some(c @ (' ' | '+' | '-')) => (c, &next[1..]),
                // A blank context line whose leading space was trimmed.
                None => (' ', ""),
                // "\ No newline at end of file".
                Some('\\') => {
                    lines.next();
                    continue;
                }
                // Anything else (the next header) ends a hunk that was shorter than it said.
                Some(_) => break,
            };
            lines.next();
            match sign {
                '+' => {
                    hunk.lines.push(DiffLine::Added { new, text: text.to_string() });
                    new += 1;
                    new_left = new_left.saturating_sub(1);
                }
                '-' => {
                    hunk.lines.push(DiffLine::Removed { old, text: text.to_string() });
                    old += 1;
                    old_left = old_left.saturating_sub(1);
                }
                _ => {
                    hunk.lines.push(DiffLine::Context { old, new, text: text.to_string() });
                    old += 1;
                    new += 1;
                    old_left = old_left.saturating_sub(1);
                    new_left = new_left.saturating_sub(1);
                }
            }
        }
        hunks.push(hunk);
    }
    hunks
}

/// (lines added, lines removed) over all hunks.
pub fn diff_counts(hunks: &[DiffHunk]) -> (usize, usize) {
    hunks.iter().flat_map(|h| &h.lines).fold((0, 0), |(a, r), l| match l {
        DiffLine::Added { .. } => (a + 1, r),
        DiffLine::Removed { .. } => (a, r + 1),
        DiffLine::Context { .. } => (a, r),
    })
}

/// A stretch of a hunk's lines: shown as lines, or folded into one "N unchanged lines" row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffSpan {
    /// Lines (by index in the hunk) drawn normally.
    Lines(Range<usize>),
    /// Unchanged lines hidden behind a fold row.
    Fold(Range<usize>),
}

/// Folds runs of unchanged lines: each run keeps `keep` lines next to a change and hides the
/// rest, when that hides at least 2 lines. A run at the start or end of the hunk keeps lines only
/// on the side that touches a change. A hunk without changes is never folded.
pub fn fold_spans(lines: &[DiffLine], keep: usize) -> Vec<DiffSpan> {
    let mut spans: Vec<DiffSpan> = Vec::new();
    let push_lines = |spans: &mut Vec<DiffSpan>, range: Range<usize>| {
        if range.is_empty() {
            return;
        }
        if let Some(DiffSpan::Lines(prev)) = spans.last_mut() {
            if prev.end == range.start {
                prev.end = range.end;
                return;
            }
        }
        spans.push(DiffSpan::Lines(range));
    };
    if lines.iter().all(DiffLine::is_context) {
        push_lines(&mut spans, 0..lines.len());
        return spans;
    }
    let mut i = 0;
    while i < lines.len() {
        if !lines[i].is_context() {
            push_lines(&mut spans, i..i + 1);
            i += 1;
            continue;
        }
        let start = i;
        while i < lines.len() && lines[i].is_context() {
            i += 1;
        }
        let end = i;
        let before = if start == 0 { 0 } else { keep };
        let after = if end == lines.len() { 0 } else { keep };
        let hidden = (end - start).saturating_sub(before + after);
        if hidden >= 2 {
            push_lines(&mut spans, start..start + before);
            spans.push(DiffSpan::Fold(start + before..end - after));
            push_lines(&mut spans, end - after..end);
        } else {
            push_lines(&mut spans, start..end);
        }
    }
    spans
}

/// Identifies a fold: (index of the hunk, index of the first hidden line in it).
pub type FoldKey = (usize, usize);

type FoldFn = Rc<dyn Fn(FoldKey, &mut Window, &mut App)>;
type HunkActionsFn = Rc<dyn Fn(usize) -> Vec<AnyElement>>;

/// A unified diff: a bordered container (radius 10), a header bar per hunk (`s2`, mono 11) with
/// optional actions, and rows with old and new line numbers (36 wide each), a sign column and the
/// text in mono 12 on a 21 pt line. Added rows are tinted green, removed rows red, context is plain.
/// Long runs of unchanged lines fold into a row that expands on click. Usage:
/// `DiffView::new("diff", parse_unified(&text)).fold(3).expanded(set).on_expand(|key, w, cx| ..).hunk_actions(|ix| vec![..])`.
#[derive(IntoElement)]
pub struct DiffView {
    id: ElementId,
    hunks: Vec<DiffHunk>,
    fold: Option<usize>,
    expanded: HashSet<FoldKey>,
    on_expand: Option<FoldFn>,
    hunk_actions: Option<HunkActionsFn>,
}

impl DiffView {
    /// A diff of `hunks`; `id` must be unique among siblings.
    pub fn new(id: impl Into<ElementId>, hunks: Vec<DiffHunk>) -> Self {
        Self { id: id.into(), hunks, fold: None, expanded: HashSet::new(), on_expand: None, hunk_actions: None }
    }
    /// Folds runs of unchanged lines, keeping `keep` lines next to each change.
    pub fn fold(mut self, keep: usize) -> Self {
        self.fold = Some(keep);
        self
    }
    /// The folds the user has opened; the owner keeps the set.
    pub fn expanded(mut self, expanded: HashSet<FoldKey>) -> Self {
        self.expanded = expanded;
        self
    }
    /// Runs `f` with the key of a fold when its row is pressed; the owner adds it to the expanded set.
    pub fn on_expand(mut self, f: impl Fn(FoldKey, &mut Window, &mut App) + 'static) -> Self {
        self.on_expand = Some(Rc::new(f));
        self
    }
    /// Actions in the header bar of hunk `ix` ("Stage hunk" and "Discard hunk…" as 24 pt buttons).
    pub fn hunk_actions(mut self, f: impl Fn(usize) -> Vec<AnyElement> + 'static) -> Self {
        self.hunk_actions = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for DiffView {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let id = self.id;
        let gutter = |n: Option<u32>| {
            div().flex_none().w(px(36.)).pr(px(6.)).text_right().text_color(t.fa).children(n.map(|n| n.to_string()))
        };
        let row = |line: &DiffLine| {
            let (fill, sign, text_color, old, new, text) = match line {
                DiffLine::Context { old, new, text } => (None, " ", t.tx2, Some(*old), Some(*new), text),
                DiffLine::Added { new, text } => (Some(t.add_tint), "+", t.add, None, Some(*new), text),
                DiffLine::Removed { old, text } => (Some(t.dele_tint), "-", t.dele, Some(*old), None, text),
            };
            div()
                .flex()
                .items_center()
                .h(px(21.))
                .font_family(mono.clone())
                .text_size(px(12.))
                .line_height(px(21.))
                .when_some(fill, |d, f| d.bg(f))
                .child(gutter(old))
                .child(gutter(new))
                .child(div().flex_none().w(px(14.)).text_center().text_color(text_color).child(sign))
                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().pl(px(4.)).text_color(text_color).child(text.clone()))
        };
        let mut hunks = div().flex().flex_col();
        for (h, hunk) in self.hunks.iter().enumerate() {
            let actions = self.hunk_actions.as_ref().map(|f| f(h)).unwrap_or_default();
            let mut body = div().flex().flex_col();
            let spans = match self.fold {
                Some(keep) => fold_spans(&hunk.lines, keep),
                None => vec![DiffSpan::Lines(0..hunk.lines.len())],
            };
            for span in spans {
                match span {
                    DiffSpan::Lines(range) => {
                        for line in &hunk.lines[range] {
                            body = body.child(row(line));
                        }
                    }
                    DiffSpan::Fold(range) => {
                        let key = (h, range.start);
                        if self.expanded.contains(&key) {
                            for line in &hunk.lines[range] {
                                body = body.child(row(line));
                            }
                        } else {
                            let hidden = range.len();
                            let on_expand = self.on_expand.clone();
                            let (s2, fa) = (t.s2, t.fa);
                            body = body.child(
                                div()
                                    .id((id.clone(), format!("fold-{h}-{}", range.start)))
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .h(px(24.))
                                    .pl(px(86.))
                                    .bg(t.s2.opacity(0.5))
                                    .text_size(px(11.))
                                    .text_color(fa)
                                    .when(on_expand.is_some(), move |d| d.cursor_pointer().hover(move |s| s.bg(s2)))
                                    .child(icon("ellipsis", 12., fa))
                                    .child(format!("{hidden} unchanged lines"))
                                    .when_some(on_expand, move |d, f| d.on_click(move |_, w, cx| f(key, w, cx))),
                            );
                        }
                    }
                }
            }
            hunks = hunks.child(
                div()
                    .flex()
                    .flex_col()
                    .when(h > 0, |d| d.border_t_1().border_color(t.line))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .min_h(px(30.))
                            .pl(px(12.))
                            .pr(px(8.))
                            .py(px(4.))
                            .bg(t.s2)
                            .child(div().flex_1().min_w_0().truncate().font_family(mono.clone()).text_size(px(11.)).text_color(t.mu).child(hunk.header.clone()))
                            .children(actions),
                    )
                    .child(body),
            );
        }
        div().id(id).rounded(px(10.)).border_1().border_color(t.line).overflow_hidden().bg(t.s1).child(hunks)
    }
}

// Key-value list --------------------------------------------------------------------------

/// A list of label / value rows (definition list): a muted label column of fixed width and the value
/// beside it. Usage: `KvList::new().label_width(120.).row("Kind", "Agent · Reviewer role").row("Depends on", link)`.
#[derive(IntoElement)]
pub struct KvList {
    rows: Vec<(SharedString, AnyElement)>,
    label_width: f32,
    dividers: bool,
}

impl KvList {
    /// An empty list with a 120 pt label column.
    pub fn new() -> Self {
        Self { rows: Vec::new(), label_width: 120., dividers: false }
    }
    /// The width of the label column in pt.
    pub fn label_width(mut self, width: f32) -> Self {
        self.label_width = width;
        self
    }
    /// Draws a `line` rule between rows.
    pub fn dividers(mut self) -> Self {
        self.dividers = true;
        self
    }
    /// A row; the value is text or any element (a link, a tag, a mono chip).
    pub fn row(mut self, label: impl Into<SharedString>, value: impl IntoElement) -> Self {
        self.rows.push((label.into(), value.into_any_element()));
        self
    }
}

impl Default for KvList {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for KvList {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let last = self.rows.len().saturating_sub(1);
        div().flex().flex_col().children(self.rows.into_iter().enumerate().map(|(i, (label, value))| {
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .py(px(6.))
                .when(self.dividers && i < last, |d| d.border_b_1().border_color(t.line))
                .child(div().flex_none().w(px(self.label_width)).text_size(px(12.)).text_color(t.mu).child(label))
                .child(div().flex_1().min_w_0().text_size(px(12.5)).line_height(relative(1.4)).text_color(t.tx).child(value))
        }))
    }
}

// Table -----------------------------------------------------------------------------------

/// A column of a [`DataTable`].
pub struct Column {
    title: SharedString,
    width: f32,
    grow: bool,
    end: bool,
}

impl Column {
    /// A column of `width` pt with a header title.
    pub fn new(title: impl Into<SharedString>, width: f32) -> Self {
        Self { title: title.into(), width, grow: false, end: false }
    }
    /// Lets the column take spare width (its `width` is then the minimum).
    pub fn grow(mut self) -> Self {
        self.grow = true;
        self
    }
    /// Aligns header and cells to the right (numbers, times).
    pub fn end(mut self) -> Self {
        self.end = true;
        self
    }
}

type RowFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// A table: a card with a header row (`s2`, 11 pt, muted) and rows 34 high by default (42 for the
/// permission matrix). With `fixed_first` the first column stays put while the others scroll
/// sideways. Rows are lists of cells, one element per column. Usage:
/// `DataTable::new("matrix", vec![Column::new("Role", 150.), Column::new("Read files", 92.)]).fixed_first().row_height(42.).row(vec![a.into_any_element(), b.into_any_element()])`.
#[derive(IntoElement)]
pub struct DataTable {
    id: ElementId,
    columns: Vec<Column>,
    rows: Vec<Vec<AnyElement>>,
    row_height: f32,
    fixed_first: bool,
    selected: Option<usize>,
    on_row_click: Option<RowFn>,
}

impl DataTable {
    /// A table with these columns and no rows; `id` must be unique among siblings.
    pub fn new(id: impl Into<ElementId>, columns: Vec<Column>) -> Self {
        Self { id: id.into(), columns, rows: Vec::new(), row_height: 34., fixed_first: false, selected: None, on_row_click: None }
    }
    /// The height of a body row in pt (34 by default).
    pub fn row_height(mut self, height: f32) -> Self {
        self.row_height = height;
        self
    }
    /// Keeps the first column in place while the rest scroll sideways.
    pub fn fixed_first(mut self) -> Self {
        self.fixed_first = true;
        self
    }
    /// Highlights a row with the selected fill.
    pub fn selected(mut self, row: Option<usize>) -> Self {
        self.selected = row;
        self
    }
    /// Runs `f` with the row index when a row is pressed.
    pub fn on_row_click(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_row_click = Some(Rc::new(f));
        self
    }
    /// Adds a row of cells, one per column (extra cells are dropped, missing ones are empty).
    pub fn row(mut self, cells: Vec<AnyElement>) -> Self {
        self.rows.push(cells);
        self
    }
}

impl RenderOnce for DataTable {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let (row_h, fixed_first, selected) = (self.row_height, self.fixed_first && self.columns.len() > 1, self.selected);
        let n_rows = self.rows.len();
        let cell = |col: &Column, height: f32, content: AnyElement| {
            div()
                .flex()
                .items_center()
                .h(px(height))
                .px(px(10.))
                .overflow_hidden()
                .when(col.end, |d| d.justify_end())
                .map(|d| if col.grow { d.flex_1().min_w(px(col.width)) } else { d.w(px(col.width)).flex_none() })
                .child(content)
        };
        let head_cell = |col: &Column| {
            cell(col, 30., div().whitespace_nowrap().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(t.mu).child(col.title.clone()).into_any_element())
        };
        let split = usize::from(fixed_first);
        // Pad every row to the number of columns.
        let mut rows: Vec<Vec<AnyElement>> = self
            .rows
            .into_iter()
            .map(|mut cells| {
                cells.truncate(self.columns.len());
                while cells.len() < self.columns.len() {
                    cells.push(div().into_any_element());
                }
                cells
            })
            .collect();
        let mut left_rows: Vec<Vec<AnyElement>> = Vec::new();
        if fixed_first {
            for r in rows.iter_mut() {
                left_rows.push(r.drain(..1).collect());
            }
        }
        let id = self.id;
        let on_row_click = self.on_row_click;
        let frame = |ix: usize, side: &'static str, cells: Vec<AnyElement>, columns: &[Column]| {
            let on_click = on_row_click.clone();
            div()
                .id((id.clone(), format!("{side}-{ix}")))
                .flex()
                .h(px(row_h))
                .when(ix + 1 < n_rows, |d| d.border_b_1().border_color(t.line))
                .when(selected == Some(ix), |d| d.bg(t.sel))
                .when(on_click.is_some(), |d| d.cursor_pointer())
                .when(on_click.is_some() && !fixed_first && selected != Some(ix), |d| d.hover(move |s| s.bg(t.s2)))
                .children(cells.into_iter().zip(columns).map(|(c, col)| cell(col, row_h, c)))
                .when_some(on_click, move |d, f| d.on_click(move |_, w, cx| f(ix, w, cx)))
        };
        let (first_cols, rest_cols) = self.columns.split_at(split);
        let rest_min: f32 = rest_cols.iter().map(|c| c.width).sum();
        let head = |cols: &[Column]| div().flex().bg(t.s2).border_b_1().border_color(t.line).children(cols.iter().map(|c| head_cell(c)));
        let body: Vec<AnyElement> = rows.into_iter().enumerate().map(|(i, cells)| frame(i, "r", cells, rest_cols).into_any_element()).collect();
        let scroll = div()
            .id((id.clone(), "scroll"))
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .child(div().flex().flex_col().min_w(px(rest_min)).w_full().child(head(rest_cols)).children(body));
        let mut table = div().flex().rounded(px(10.)).border_1().border_color(t.line).bg(t.s1).overflow_hidden();
        if fixed_first {
            let fixed: Vec<AnyElement> = left_rows.into_iter().enumerate().map(|(i, cells)| frame(i, "l", cells, first_cols).into_any_element()).collect();
            let width = first_cols[0].width;
            table = table.child(div().flex().flex_col().flex_none().w(px(width)).border_r_1().border_color(t.line).child(head(first_cols)).children(fixed));
        }
        table.child(scroll)
    }
}

// By whom and when ------------------------------------------------------------------------

/// A name of an agent or role as a link: `ac`, 12 pt, medium, no underline. Names of agents and
/// roles are always links; add `.on_click(..)` to open the agent in the run panel or the role in Roles.
pub fn agent_link(id: impl Into<ElementId>, name: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    div().id(id).text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(tokens(cx).ac).cursor_pointer().whitespace_nowrap().child(name.into())
}

/// The "by whom / when" line without an avatar: an optional prefix, the agent link and the time,
/// for example "Developer #2 · 22:00" or "Made by Developer #2 at 22:06:02". Usage:
/// `ByLine::new("note-by", "Developer #2", "22:00").on_click(|_, w, cx| ..)`.
#[derive(IntoElement)]
pub struct ByLine {
    id: ElementId,
    who: SharedString,
    when: SharedString,
    prefix: Option<SharedString>,
    joiner: SharedString,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
}

impl ByLine {
    /// A line "who · when"; `when` follows the one time format (clock for today, "6 Dec 14:03", "30 Nov 2025").
    pub fn new(id: impl Into<ElementId>, who: impl Into<SharedString>, when: impl Into<SharedString>) -> Self {
        Self { id: id.into(), who: who.into(), when: when.into(), prefix: None, joiner: "\u{b7}".into(), on_click: None }
    }
    /// Text before the name ("Made by", "Saved by").
    pub fn prefix(mut self, prefix: impl Into<SharedString>) -> Self {
        self.prefix = Some(prefix.into());
        self
    }
    /// The word between name and time instead of the dot ("at").
    pub fn joiner(mut self, joiner: impl Into<SharedString>) -> Self {
        self.joiner = joiner.into();
        self
    }
    /// Runs `f` when the name is pressed.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for ByLine {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let link = agent_link((self.id, "who"), self.who, cx);
        let link = match self.on_click {
            Some(f) => link.on_click(move |e, w, cx| f(e, w, cx)),
            None => link,
        };
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(px(12.))
            .text_color(t.fa)
            .whitespace_nowrap()
            .children(self.prefix)
            .child(link)
            .child(self.joiner)
            .child(self.when)
    }
}

#[cfg(test)]
mod tests {
    use super::{DiffLine, DiffSpan, diff_counts, fold_spans, parse_unified};

    fn ctx(n: u32) -> DiffLine {
        DiffLine::Context { old: n, new: n, text: format!("line {n}") }
    }

    const SAMPLE: &str = "diff --git a/src/a.rs b/src/a.rs\nindex 111..222 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -14,3 +14,4 @@ pub fn router\n let a = 1;\n-let b = 2;\n+let b = 3;\n+let c = 4;\n \n@@ -40 +41 @@\n--old\n+new\n\\ No newline at end of file\n";

    #[test]
    fn a_unified_diff_is_read_into_numbered_hunks() {
        let hunks = parse_unified(SAMPLE);
        assert_eq!(hunks.len(), 2);
        assert_eq!(hunks[0].header, "@@ -14,3 +14,4 @@ pub fn router");
        assert_eq!(
            hunks[0].lines,
            vec![
                DiffLine::Context { old: 14, new: 14, text: "let a = 1;".into() },
                DiffLine::Removed { old: 15, text: "let b = 2;".into() },
                DiffLine::Added { new: 15, text: "let b = 3;".into() },
                DiffLine::Added { new: 16, text: "let c = 4;".into() },
                DiffLine::Context { old: 16, new: 17, text: String::new() },
            ]
        );
        // The second hunk starts at old line 40, new line 41, and `--old` is a removed line.
        assert_eq!(hunks[1].lines, vec![DiffLine::Removed { old: 40, text: "-old".into() }, DiffLine::Added { new: 41, text: "new".into() }]);
        assert_eq!(diff_counts(&hunks), (3, 2));
    }

    #[test]
    fn long_unchanged_runs_fold_and_short_ones_do_not() {
        // 6 context, change, 3 context, change, 6 context.
        let mut lines: Vec<DiffLine> = (1..=6).map(ctx).collect();
        lines.push(DiffLine::Added { new: 7, text: "x".into() });
        lines.extend((8..=10).map(ctx));
        lines.push(DiffLine::Removed { old: 11, text: "y".into() });
        lines.extend((12..=17).map(ctx));
        let spans = fold_spans(&lines, 2);
        // Start of the hunk: only the two lines next to the change stay. The middle run of 3
        // would hide nothing with 2 kept on each side. End of the hunk: two lines stay.
        assert_eq!(spans, vec![DiffSpan::Fold(0..4), DiffSpan::Lines(4..13), DiffSpan::Fold(13..17)]);
        assert_eq!(lines.len(), 17);
    }

    #[test]
    fn a_hunk_without_changes_is_not_folded() {
        let lines: Vec<DiffLine> = (1..=10).map(ctx).collect();
        assert_eq!(fold_spans(&lines, 1), vec![DiffSpan::Lines(0..10)]);
    }
}
