//! Simple charts drawn with canvas paths (system.md 5.15): bar series (grouped and stacked), line
//! and area series, and horizontal bars. Series take their colours from the chart tokens in a fixed
//! order, never cycled; every chart carries a legend and hover tooltips with exact values.
//!
//! No dual axes, thin marks, 4 pt rounded ends, 2 pt gaps between stacked segments, recessive grid.

use std::ops::Range;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::components::mono_font;
use super::theme::{Tokens, tokens};

/// How many series a chart can draw: the six chart colours of the design.
pub const MAX_SERIES: usize = 6;

/// One series of a chart: a name, a value per category and a colour slot.
#[derive(Clone, Debug)]
pub struct ChartSeries {
    name: SharedString,
    values: Vec<f32>,
    slot: Option<usize>,
    note: Option<SharedString>,
}

impl ChartSeries {
    /// A series; its colour is the slot of its position in the chart unless [`ChartSeries::slot`] is set.
    pub fn new(name: impl Into<SharedString>, values: Vec<f32>) -> Self {
        Self { name: name.into(), values, slot: None, note: None }
    }
    /// Pins the series to a chart colour slot (0 to 5), so it keeps its colour when other series come and go.
    pub fn slot(mut self, slot: usize) -> Self {
        self.slot = Some(slot.min(MAX_SERIES - 1));
        self
    }
    /// A value shown after the name in the legend ("2.2M"); light charts rely on it.
    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }
    fn color(&self, index: usize, t: &Tokens) -> Hsla {
        t.chart[self.slot.unwrap_or(index).min(MAX_SERIES - 1)]
    }
}

/// A compact number: 118k, 1.7M, 62, 0.4. Used for axis labels and tooltips.
pub fn fmt_value(v: f32) -> String {
    let a = v.abs();
    let trim = |s: String| s.trim_end_matches('0').trim_end_matches('.').to_string();
    if a >= 1_000_000.0 {
        format!("{}M", trim(format!("{:.1}", v / 1_000_000.0)))
    } else if a >= 10_000.0 {
        format!("{}k", (v / 1000.0).round())
    } else if a >= 1000.0 {
        format!("{}k", trim(format!("{:.1}", v / 1000.0)))
    } else if a >= 10.0 || v.fract() == 0.0 {
        format!("{}", v.round())
    } else {
        trim(format!("{v:.1}"))
    }
}

/// The smallest "round" axis maximum (1, 2, 2.5, 5 or 10 times a power of ten) that holds `max`.
pub fn nice_max(max: f32) -> f32 {
    if max <= 0.0 || !max.is_finite() {
        return 1.0;
    }
    let pow = 10f32.powf(max.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * pow).find(|m| *m >= max * 0.9999).unwrap_or(10.0 * pow)
}

fn legend(series: &[ChartSeries], t: &Tokens) -> Div {
    div().flex().flex_wrap().items_center().gap(px(12.)).children(series.iter().enumerate().map(|(i, s)| {
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(px(11.5))
            .child(div().size(px(10.)).rounded(px(3.)).bg(s.color(i, t)))
            .child(div().text_color(t.mu).child(s.name.clone()))
            .children(s.note.clone().map(|n| div().text_color(t.tx).child(n)))
    }))
}

/// The labels under a plot, one under each category when there are few, otherwise first, middle, last.
fn x_labels(labels: &[SharedString], t: &Tokens, mono: SharedString) -> Div {
    let n = labels.len();
    let row = div().flex().font_family(mono).text_size(px(10.)).text_color(t.fa);
    if n <= 8 {
        row.children(labels.iter().map(|l| div().flex_1().min_w_0().text_center().truncate().child(l.clone())))
    } else {
        row.justify_between().children([labels[0].clone(), labels[n / 2].clone(), labels[n - 1].clone()].map(|l| div().child(l)))
    }
}

/// The y labels at the left of a plot: the maximum at the top, 0 at the bottom.
fn y_labels(top: &str, height: f32, inset: f32, t: &Tokens, mono: SharedString) -> Div {
    div()
        .flex()
        .flex_col()
        .justify_between()
        .flex_none()
        .w(px(34.))
        .h(px(height))
        .py(px(inset))
        .items_end()
        .font_family(mono)
        .text_size(px(10.))
        .text_color(t.fa)
        .child(top.to_string())
        .child("0")
}

fn tip_overlay(id: &'static str, tips: Vec<String>) -> Div {
    div().absolute().top_0().left_0().size_full().flex().children(tips.into_iter().enumerate().map(|(i, tip)| {
        let tip = SharedString::from(tip);
        div().id((id, i)).flex_1().h_full().tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
    }))
}

fn paint_grid(window: &mut Window, bounds: Bounds<Pixels>, base_y: f32, t: &Tokens) {
    for step in 0..=3 {
        let y = base_y * step as f32 / 3.0;
        let color = if step == 3 { t.line2 } else { t.line };
        let at = bounds.origin + point(px(0.), px(if step == 3 { y - 1.0 } else { y }));
        window.paint_quad(fill(Bounds::new(at, size(bounds.size.width, px(1.))), color));
    }
}

// Bars ------------------------------------------------------------------------------------

/// One bar or segment in plot coordinates (`y` from the top of the plot).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarRect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
    /// Index of the series.
    pub series: usize,
    /// True for the segment at the top of its bar: it gets the rounded top corners.
    pub top: bool,
}

/// Lays out bars. `values[s][c]` is series `s` in category `c`. Stacked bars pile the series up with
/// a 2 pt gap between segments; grouped bars stand side by side with a 2 pt gap. Bars are at most
/// 28 pt wide and centred in their category.
pub fn bar_rects(values: &[Vec<f32>], stacked: bool, width: f32, height: f32, y_max: f32) -> Vec<BarRect> {
    let categories = values.iter().map(Vec::len).max().unwrap_or(0);
    if categories == 0 || y_max <= 0.0 {
        return Vec::new();
    }
    let slot = width / categories as f32;
    let group = (slot - 4.0).clamp(1.0, 28.0 * if stacked { 1.0 } else { values.len() as f32 });
    let mut out = Vec::new();
    for c in 0..categories {
        let left = c as f32 * slot + (slot - group) / 2.0;
        if stacked {
            let mut cursor = height;
            let mut last: Option<usize> = None;
            for (s, series) in values.iter().enumerate() {
                let v = series.get(c).copied().unwrap_or(0.0).max(0.0);
                let seg = v / y_max * height;
                if seg <= 0.0 {
                    continue;
                }
                let gap = if last.is_some() { 2.0 } else { 0.0 };
                out.push(BarRect { x: left, y: cursor - seg, w: group, h: (seg - gap).max(0.5), series: s, top: false });
                cursor -= seg;
                last = Some(out.len() - 1);
            }
            if let Some(i) = last {
                out[i].top = true;
            }
        } else {
            let k = values.len() as f32;
            let w = (group - 2.0 * (k - 1.0)) / k;
            for (s, series) in values.iter().enumerate() {
                let v = series.get(c).copied().unwrap_or(0.0).max(0.0);
                let h = v / y_max * height;
                out.push(BarRect { x: left + s as f32 * (w + 2.0), y: height - h, w, h, series: s, top: true });
            }
        }
    }
    out
}

/// A bar chart, grouped or stacked, with legend, y labels (0 and the maximum), x labels under each
/// category, a faint grid and a tooltip per category. Usage:
/// `BarChart::new(days, vec![ChartSeries::new("personal", a).slot(0), ChartSeries::new("work", b).slot(1)]).stacked(true).height(110.)`.
#[derive(IntoElement)]
pub struct BarChart {
    labels: Vec<SharedString>,
    series: Vec<ChartSeries>,
    stacked: bool,
    height: f32,
    y_max: Option<f32>,
    show_legend: bool,
    id: Option<ElementId>,
}

impl BarChart {
    /// A chart with a label per category and up to six series of one value per category.
    pub fn new(labels: Vec<impl Into<SharedString>>, series: Vec<ChartSeries>) -> Self {
        debug_assert!(series.len() <= MAX_SERIES, "a chart has at most {MAX_SERIES} series");
        Self { labels: labels.into_iter().map(Into::into).collect(), series, stacked: false, height: 110., y_max: None, show_legend: true, id: None }
    }
    /// Gives the chart an identity: when its data changes the bars ease to their new heights
    /// (300 ms) instead of jumping. `id` is the same for the same chart on every frame.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
    /// Piles the series into one bar per category instead of standing them side by side.
    pub fn stacked(mut self, stacked: bool) -> Self {
        self.stacked = stacked;
        self
    }
    /// The plot height in pt (110 by default).
    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }
    /// Fixes the top of the y axis; by default it is the next round number above the data.
    pub fn y_max(mut self, y_max: f32) -> Self {
        self.y_max = Some(y_max);
        self
    }
    /// Hides the legend (only when another legend sits next to the chart).
    pub fn legend(mut self, show: bool) -> Self {
        self.show_legend = show;
        self
    }
}

impl RenderOnce for BarChart {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let values: Vec<Vec<f32>> = self.series.iter().map(|s| s.values.clone()).collect();
        let categories = self.labels.len().max(values.iter().map(Vec::len).max().unwrap_or(0));
        let top = (0..categories)
            .map(|c| {
                let column = values.iter().map(|v| v.get(c).copied().unwrap_or(0.0).max(0.0));
                if self.stacked { column.sum::<f32>() } else { column.fold(0.0, f32::max) }
            })
            .fold(0.0, f32::max);
        let y_max = self.y_max.unwrap_or_else(|| nice_max(top));
        // The heights as fractions of the axis ease to their new values when the data changes.
        let values: Vec<Vec<f32>> = match &self.id {
            Some(id) if y_max > 0.0 => {
                let flat: Vec<f32> = values.iter().flatten().map(|v| v / y_max).collect();
                let shown = super::motion::morph(window, cx, (id.clone(), "bars"), &flat, super::motion::spec::CHART);
                let mut at = 0;
                values.iter().map(|series| { let part: Vec<f32> = shown[at..at + series.len()].iter().map(|v| v * y_max).collect(); at += series.len(); part }).collect()
            }
            _ => values,
        };
        let height = self.height;
        let colors: Vec<Hsla> = self.series.iter().enumerate().map(|(i, s)| s.color(i, t)).collect();
        let tips: Vec<String> = (0..categories)
            .map(|c| {
                let parts: Vec<String> = self.series.iter().map(|s| format!("{} {}", s.name, fmt_value(s.values.get(c).copied().unwrap_or(0.0)))).collect();
                match self.labels.get(c) {
                    Some(l) => format!("{l}: {}", parts.join(" \u{b7} ")),
                    None => parts.join(" \u{b7} "),
                }
            })
            .collect();
        let tk = *t;
        let stacked = self.stacked;
        let plot = div().relative().flex_1().min_w_0().h(px(height)).child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    paint_grid(window, bounds, f32::from(bounds.size.height), &tk);
                    let rects = bar_rects(&values, stacked, f32::from(bounds.size.width), f32::from(bounds.size.height), y_max);
                    for r in rects {
                        let b = Bounds::new(bounds.origin + point(px(r.x), px(r.y)), size(px(r.w), px(r.h)));
                        let radius = if r.top { px(4.0_f32.min(r.w / 2.0)) } else { px(0.) };
                        window.paint_quad(fill(b, colors[r.series]).corner_radii(Corners { top_left: radius, top_right: radius, bottom_left: px(0.), bottom_right: px(0.) }));
                    }
                },
            )
            .size_full(),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when(self.show_legend, |d| d.child(legend(&self.series, t)))
            .child(div().flex().gap(px(6.)).child(y_labels(&fmt_value(y_max), height, 0., t, mono.clone())).child(plot.child(tip_overlay("bar-tip", tips))))
            .child(div().flex().child(div().flex_none().w(px(40.))).child(div().flex_1().min_w_0().child(x_labels(&self.labels, t, mono))))
    }
}

// Lines -----------------------------------------------------------------------------------

/// The points of a line in plot coordinates: spread evenly over `width` with 5 pt margins, the
/// baseline 10 pt above the bottom and 10 pt of room at the top for the limit label.
pub fn line_points(values: &[f32], width: f32, height: f32, y_max: f32) -> Vec<(f32, f32)> {
    let n = values.len();
    let (x0, x1, top, bottom) = (5.0, (width - 5.0).max(5.0), 10.0, (height - 10.0).max(10.0));
    values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = if n <= 1 { (x0 + x1) / 2.0 } else { x0 + (x1 - x0) * i as f32 / (n - 1) as f32 };
            let y = bottom - (v / y_max).clamp(0.0, 1.0) * (bottom - top);
            (x, y)
        })
        .collect()
}

/// A line chart with optional area fill, a dashed red limit line and a shaded band (an account
/// paused). Lines are 2 pt with round joins and caps and end in a marker. Usage:
/// `LineChart::new(times, vec![ChartSeries::new("personal", a).slot(0)]).limit(100., "limit").height(120.)`.
#[derive(IntoElement)]
pub struct LineChart {
    labels: Vec<SharedString>,
    series: Vec<ChartSeries>,
    height: f32,
    y_max: Option<f32>,
    area: bool,
    limit: Option<(f32, SharedString)>,
    band: Option<(Range<usize>, SharedString)>,
    show_legend: bool,
}

impl LineChart {
    /// A chart with a label per point and up to six series of one value per point.
    pub fn new(labels: Vec<impl Into<SharedString>>, series: Vec<ChartSeries>) -> Self {
        debug_assert!(series.len() <= MAX_SERIES, "a chart has at most {MAX_SERIES} series");
        Self { labels: labels.into_iter().map(Into::into).collect(), series, height: 120., y_max: None, area: false, limit: None, band: None, show_legend: true }
    }
    /// Fills the area under each line with its colour at low opacity.
    pub fn area(mut self, area: bool) -> Self {
        self.area = area;
        self
    }
    /// The plot height in pt (120 by default).
    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }
    /// Fixes the top of the y axis; by default the limit, or the next round number above the data.
    pub fn y_max(mut self, y_max: f32) -> Self {
        self.y_max = Some(y_max);
        self
    }
    /// A dashed red line at `value` with its label ("limit") at the right end.
    pub fn limit(mut self, value: f32, label: impl Into<SharedString>) -> Self {
        self.limit = Some((value, label.into()));
        self
    }
    /// Shades the points `from..to` in the paused violet, with a label ("work paused 22:01") at its left edge.
    pub fn band(mut self, points: Range<usize>, label: impl Into<SharedString>) -> Self {
        self.band = Some((points, label.into()));
        self
    }
    /// Hides the legend.
    pub fn legend(mut self, show: bool) -> Self {
        self.show_legend = show;
        self
    }
}

impl RenderOnce for LineChart {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let n = self.labels.len().max(self.series.iter().map(|s| s.values.len()).max().unwrap_or(0));
        let data_max = self.series.iter().flat_map(|s| s.values.iter().copied()).fold(0.0, f32::max);
        let y_max = self.y_max.unwrap_or_else(|| nice_max(data_max.max(self.limit.as_ref().map_or(0.0, |l| l.0))));
        let height = self.height;
        let colors: Vec<Hsla> = self.series.iter().enumerate().map(|(i, s)| s.color(i, t)).collect();
        let values: Vec<Vec<f32>> = self.series.iter().map(|s| s.values.clone()).collect();
        let (area, limit, band_range) = (self.area, self.limit.as_ref().map(|l| l.0), self.band.as_ref().map(|b| b.0.clone()));
        let tk = *t;
        let tips: Vec<String> = (0..n)
            .map(|c| {
                let parts: Vec<String> = self.series.iter().map(|s| format!("{} {}", s.name, fmt_value(s.values.get(c).copied().unwrap_or(0.0)))).collect();
                match self.labels.get(c) {
                    Some(l) => format!("{l}: {}", parts.join(" \u{b7} ")),
                    None => parts.join(" \u{b7} "),
                }
            })
            .collect();
        let limit_y = limit.map(|v| line_points(&[v], 100.0, height, y_max)[0].1);
        let canvas_el = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
                // Baseline.
                window.paint_quad(fill(Bounds::new(at(5., h - 10.), size(px((w - 10.).max(0.)), px(1.))), tk.line2));
                if let Some(range) = &band_range {
                    let xs = line_points(&vec![0.0; n.max(1)], w, h, y_max);
                    let start = xs.get(range.start).map_or(0.0, |p| p.0);
                    let end = xs.get(range.end.saturating_sub(1).min(n.saturating_sub(1))).map_or(w, |p| p.0);
                    window.paint_quad(fill(Bounds::new(at(start, 0.), size(px((end.max(start) - start).max(0.) + 5.), px(h - 10.))), tk.vio_tint));
                }
                if let Some(v) = limit {
                    let y = line_points(&[v], w, h, y_max)[0].1;
                    let mut b = PathBuilder::stroke(px(1.)).dash_array(&[px(4.), px(4.)]);
                    b.move_to(at(5., y));
                    b.line_to(at((w - 5.).max(5.), y));
                    if let Ok(path) = b.build() {
                        window.paint_path(path, tk.red);
                    }
                }
                for (s, series) in values.iter().enumerate() {
                    let pts = line_points(series, w, h, y_max);
                    if pts.len() < 2 {
                        continue;
                    }
                    if area {
                        let mut b = PathBuilder::fill();
                        let mut poly: Vec<Point<Pixels>> = pts.iter().map(|(x, y)| at(*x, *y)).collect();
                        poly.push(at(pts[pts.len() - 1].0, h - 10.));
                        poly.push(at(pts[0].0, h - 10.));
                        b.add_polygon(&poly, true);
                        if let Ok(path) = b.build() {
                            window.paint_path(path, colors[s].opacity(0.14));
                        }
                    }
                    let mut b = PathBuilder::stroke(px(2.)).with_style(PathStyle::Stroke(StrokeOptions { line_width: 2.0, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() }));
                    b.move_to(at(pts[0].0, pts[0].1));
                    for (x, y) in &pts[1..] {
                        b.line_to(at(*x, *y));
                    }
                    if let Ok(path) = b.build() {
                        window.paint_path(path, colors[s]);
                    }
                }
                // End markers on top of every line.
                for (s, series) in values.iter().enumerate() {
                    if let Some((x, y)) = line_points(series, w, h, y_max).last() {
                        let marker = Bounds::new(at(x - 5., y - 5.), size(px(10.), px(10.)));
                        window.paint_quad(quad(marker, Corners::all(px(5.)), colors[s], Edges::all(px(2.)), tk.s1, BorderStyle::default()));
                    }
                }
            },
        )
        .size_full();
        let limit_label = self.limit.as_ref().zip(limit_y).map(|((_, label), y)| {
            div().absolute().right(px(0.)).top(px((y - 14.).max(0.))).text_size(px(10.)).text_color(t.mu).child(label.clone())
        });
        // The band label sits low in the chart, clear of the limit label at the top right. A band that
        // starts in the right half gets its label to the left of it, so it never runs out of the chart.
        let band_label = self.band.as_ref().map(|(range, label)| {
            let frac = (range.start as f32 / (n.max(2) - 1) as f32).clamp(0.0, 1.0);
            let el = div().absolute().bottom(px(16.)).text_size(px(10.5)).text_color(t.vio).whitespace_nowrap().child(label.clone());
            if frac > 0.5 { el.right(relative(1.0 - frac)).pr(px(6.)) } else { el.left(relative(frac)).pl(px(6.)) }
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when(self.show_legend, |d| d.child(legend(&self.series, t)))
            .child(
                div().flex().gap(px(6.)).child(y_labels(&fmt_value(y_max), height, 4., t, mono.clone())).child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h(px(height))
                        .child(canvas_el)
                        .children(limit_label)
                        .children(band_label)
                        .child(tip_overlay("line-tip", tips)),
                ),
            )
            .child(div().flex().child(div().flex_none().w(px(40.))).child(div().flex_1().min_w_0().child(x_labels(&self.labels, t, mono))))
    }
}

// Horizontal bars -------------------------------------------------------------------------

/// One row of [`HBars`]: a label, a value and its text.
pub struct HBarRow {
    label: SharedString,
    value: f32,
    text: SharedString,
    slot: usize,
    lead: Option<AnyElement>,
}

impl HBarRow {
    /// A row: `text` is the value as shown ("412k"), `value` decides the bar length.
    pub fn new(label: impl Into<SharedString>, value: f32, text: impl Into<SharedString>) -> Self {
        Self { label: label.into(), value, text: text.into(), slot: 0, lead: None }
    }
    /// The chart colour slot of the bar (default 0).
    pub fn slot(mut self, slot: usize) -> Self {
        self.slot = slot.min(MAX_SERIES - 1);
        self
    }
    /// An element before the label: a status glyph.
    pub fn lead(mut self, lead: impl IntoElement) -> Self {
        self.lead = Some(lead.into_any_element());
        self
    }
}

/// Horizontal bars to compare things ("tokens by agent"): per row an optional lead, the label (12 pt,
/// 92 wide), a 6 pt bar on an `s3` track and the value in mono (38 wide, right aligned), with a
/// tooltip per row and, with `.axis(true)`, a 0 / maximum axis under the bars. Usage:
/// `HBars::new(vec![HBarRow::new("Developer #2", 288., "288k").lead(glyph)]).axis(true)`.
#[derive(IntoElement)]
pub struct HBars {
    rows: Vec<HBarRow>,
    max: Option<f32>,
    label_width: f32,
    axis: bool,
    id: Option<ElementId>,
}

impl HBars {
    /// Bars for these rows; the longest value fills its track unless [`HBars::max`] is set.
    pub fn new(rows: Vec<HBarRow>) -> Self {
        Self { rows, max: None, label_width: 92., axis: false, id: None }
    }
    /// Gives the bars an identity so they ease to new values (300 ms).
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
    /// The value that fills a whole track.
    pub fn max(mut self, max: f32) -> Self {
        self.max = Some(max);
        self
    }
    /// The width of the label column in pt (92 by default).
    pub fn label_width(mut self, width: f32) -> Self {
        self.label_width = width;
        self
    }
    /// Draws an axis under the bars with 0 and the maximum.
    pub fn axis(mut self, axis: bool) -> Self {
        self.axis = axis;
        self
    }
}

/// The fraction of a track a bar fills.
pub fn bar_fraction(value: f32, max: f32) -> f32 {
    if max <= 0.0 { 0.0 } else { (value / max).clamp(0.0, 1.0) }
}

impl RenderOnce for HBars {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let max = self.max.unwrap_or_else(|| self.rows.iter().map(|r| r.value).fold(0.0, f32::max));
        let fractions: Vec<f32> = self.rows.iter().map(|r| bar_fraction(r.value, max)).collect();
        let fractions = match &self.id {
            Some(id) => super::motion::morph(window, cx, (id.clone(), "hbars"), &fractions, super::motion::spec::CHART),
            None => fractions,
        };
        let label_width = self.label_width;
        let axis = self.axis;
        let axis_max = fmt_value(max);
        let tk = *t;
        let rows = self.rows.into_iter().enumerate().map(|(i, r)| {
            let fraction = fractions.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let color = t.chart[r.slot];
            let tip = SharedString::from(format!("{}: {}", r.label, r.text));
            div()
                .id(("hbar", i))
                .flex()
                .items_center()
                .gap(px(7.))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .children(r.lead)
                .child(div().flex_none().w(px(label_width)).truncate().text_size(px(12.)).text_color(t.tx2).child(r.label))
                .child(
                    div().flex_1().min_w_0().h(px(6.)).child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| {
                                window.paint_quad(fill(bounds, tk.s3).corner_radii(px(4.)));
                                let w = f32::from(bounds.size.width) * fraction;
                                if w > 0.0 {
                                    window.paint_quad(fill(Bounds::new(bounds.origin, size(px(w.max(2.)), bounds.size.height)), color).corner_radii(px(4.)));
                                }
                            },
                        )
                        .size_full(),
                    ),
                )
                .child(div().flex_none().w(px(38.)).text_right().font_family(mono.clone()).text_size(px(11.)).text_color(t.mu).whitespace_nowrap().child(r.text))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(rows)
            .when(axis, |d| {
                d.child(
                    div()
                        .flex()
                        .justify_between()
                        .ml(px(label_width + 7.))
                        .mr(px(38. + 7.))
                        .pt(px(2.))
                        .border_t_1()
                        .border_color(t.line2)
                        .font_family(mono_font(cx))
                        .text_size(px(10.))
                        .text_color(t.fa)
                        .child("0")
                        .child(axis_max),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{BarRect, bar_fraction, bar_rects, fmt_value, line_points, nice_max};

    #[test]
    fn numbers_are_compact() {
        assert_eq!(fmt_value(0.0), "0");
        assert_eq!(fmt_value(0.4), "0.4");
        assert_eq!(fmt_value(62.0), "62");
        assert_eq!(fmt_value(1500.0), "1.5k");
        assert_eq!(fmt_value(118_000.0), "118k");
        assert_eq!(fmt_value(1_710_000.0), "1.7M");
        assert_eq!(fmt_value(2_000_000.0), "2M");
    }

    #[test]
    fn axis_maxima_are_round_and_hold_the_data() {
        assert_eq!(nice_max(0.0), 1.0);
        assert_eq!(nice_max(62.0), 100.0);
        assert_eq!(nice_max(2.6e6), 5e6);
        assert_eq!(nice_max(100.0), 100.0);
        for v in [1.0, 3.3, 47.0, 999.0, 123_456.0] {
            assert!(nice_max(v) >= v);
        }
    }

    #[test]
    fn stacked_bars_pile_up_with_a_gap_and_round_only_the_top() {
        // One category, two series of 30 and 20 on a 100 scale, 100 pt plot.
        let rects = bar_rects(&[vec![30.0], vec![20.0]], true, 40.0, 100.0, 100.0);
        assert_eq!(rects.len(), 2);
        let (a, b) = (rects[0], rects[1]);
        assert_eq!((a.series, b.series), (0, 1));
        assert!((a.y - 70.0).abs() < 1e-4 && (a.h - 30.0).abs() < 1e-4);
        // The second segment sits on top, 2 pt shorter than its share so a gap shows.
        assert!((b.y - 50.0).abs() < 1e-4 && (b.h - 18.0).abs() < 1e-4);
        assert!(!a.top && b.top);
        assert!(a.w <= 28.0 && (a.x - b.x).abs() < 1e-4);
    }

    #[test]
    fn grouped_bars_stand_side_by_side_from_the_baseline() {
        let rects: Vec<BarRect> = bar_rects(&[vec![10.0, 0.0], vec![50.0, 25.0]], false, 100.0, 50.0, 50.0);
        assert_eq!(rects.len(), 4);
        let tallest = rects.iter().find(|r| r.series == 1 && (r.h - 50.0).abs() < 1e-4).expect("full height bar");
        assert_eq!(tallest.y, 0.0);
        assert!(rects.iter().all(|r| (r.y + r.h - 50.0).abs() < 1e-4 && r.top));
        // Within a category the second bar is to the right of the first.
        assert!(rects[1].x > rects[0].x);
    }

    #[test]
    fn empty_data_draws_nothing() {
        assert!(bar_rects(&[], true, 100.0, 50.0, 10.0).is_empty());
        assert!(bar_rects(&[vec![1.0]], true, 100.0, 50.0, 0.0).is_empty());
    }

    #[test]
    fn lines_run_from_margin_to_margin_above_the_baseline() {
        let pts = line_points(&[0.0, 50.0, 100.0], 340.0, 120.0, 100.0);
        assert_eq!(pts.len(), 3);
        assert_eq!(pts[0], (5.0, 110.0));
        assert_eq!(pts[2], (335.0, 10.0));
        assert!((pts[1].0 - 170.0).abs() < 1e-4 && (pts[1].1 - 60.0).abs() < 1e-4);
        assert_eq!(line_points(&[5.0], 100.0, 120.0, 10.0)[0].0, 50.0);
    }

    #[test]
    fn bar_fractions_are_clamped() {
        assert_eq!(bar_fraction(5.0, 10.0), 0.5);
        assert_eq!(bar_fraction(50.0, 10.0), 1.0);
        assert_eq!(bar_fraction(5.0, 0.0), 0.0);
    }
}
