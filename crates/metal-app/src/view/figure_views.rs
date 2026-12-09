//! Small pieces that draw the figures of `figures.rs`: the green and red lines figure and the
//! hover tooltip of a money figure. They take the font and size of the place they sit in.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::figures;
use crate::ui::components::Counted;
use crate::ui::theme::tokens;

/// `+351 −50`, the added part green and the removed part red.
pub fn lines_span(added: u64, removed: u64, cx: &App) -> Div {
    let t = tokens(cx);
    div()
        .flex()
        .flex_none()
        .items_baseline()
        .gap(px(5.))
        .whitespace_nowrap()
        .child(div().text_color(t.add).child(figures::added_label(added)))
        .child(div().text_color(t.red).child(figures::removed_label(removed)))
}

/// [`lines_span`] with the stale mark in front when the figure is stale (the sidebar's Code badge does the same).
pub fn lines_span_stale(added: u64, removed: u64, stale: bool, cx: &App) -> Div {
    let t = tokens(cx);
    div()
        .flex()
        .flex_none()
        .items_baseline()
        .gap(px(2.))
        .when(stale, |row| row.child(div().text_color(t.fa).child(figures::STALE_MARK)))
        .child(lines_span(added, removed, cx))
}

/// A token figure (`1.71M`) that counts to its value.
pub fn count_tokens(id: impl Into<ElementId>, tokens: u64) -> Counted {
    Counted::new(id, tokens as f64, |v| figures::tokens_short(v.round() as u64))
}

/// A money figure (`≈$11.40`) that counts to its value; a total with no price stays as it is.
pub fn count_cost(id: impl Into<ElementId>, totals: metal_protocol::UsageTotals) -> Counted {
    match totals.cost_usd {
        Some(cost) => Counted::new(id, cost, move |v| figures::cost_short(&metal_protocol::UsageTotals { cost_usd: Some(v), ..totals })),
        None => Counted::new(id, 0.0, move |_| figures::cost_short(&totals)),
    }
}

/// A whole number that counts to its value.
pub fn count_number(id: impl Into<ElementId>, n: u64) -> Counted {
    Counted::new(id, n as f64, |v| (v.round() as u64).to_string())
}

/// Like [`lines_span`], with both figures counting. `id` is the base of their two ids.
pub fn lines_span_counting(id: &str, added: u64, removed: u64, cx: &App) -> Div {
    let t = tokens(cx);
    div()
        .flex()
        .flex_none()
        .items_baseline()
        .gap(px(5.))
        .whitespace_nowrap()
        .child(div().text_color(t.add).child(Counted::new(SharedString::from(format!("{id}-add")), added as f64, |v| figures::added_label(v.round() as u64))))
        .child(div().text_color(t.red).child(Counted::new(SharedString::from(format!("{id}-del")), removed as f64, |v| figures::removed_label(v.round() as u64))))
}

/// An element with a tooltip of plain text.
pub fn with_tip(id: impl Into<ElementId>, tip: impl Into<SharedString>, child: impl IntoElement) -> Stateful<Div> {
    let tip: SharedString = tip.into();
    div().id(id).child(child).tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
}
