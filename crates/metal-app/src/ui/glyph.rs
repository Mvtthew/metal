//! The status glyphs of the design (system.md section 4), drawn as vector paths so they stay
//! crisp at 10, 12 and 14 pt. One set marks agents, runs, workflow steps and server connections.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol::AgentStatus;

use super::theme::tokens;

/// One status shape. The first eleven are the agent statuses; `Skipped` and `NotStarted` exist
/// for workflow steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Dashed ring: waiting for a slot.
    Queued,
    /// Hollow square: a tool server is missing.
    Held,
    /// Open arc: session coming up.
    Starting,
    /// Solid dot with halo: working.
    Running,
    /// Hollow ring: waiting on others.
    Idle,
    /// Solid diamond: waiting on you.
    NeedsApproval,
    /// Two bars: you or a limit paused it.
    Paused,
    /// Half disc: turn cut short or app quit.
    Interrupted,
    /// Tick: finished.
    Done,
    /// Triangle: failed.
    Error,
    /// Solid square: ended by you.
    Stopped,
    /// Chevron: a step that was skipped.
    Skipped,
    /// Faint ring: a step that has not started.
    NotStarted,
}

impl Status {
    /// Every status, in the design's order.
    pub const ALL: [Status; 13] = [
        Status::Queued, Status::Held, Status::Starting, Status::Running, Status::Idle,
        Status::NeedsApproval, Status::Paused, Status::Interrupted, Status::Done, Status::Error,
        Status::Stopped, Status::Skipped, Status::NotStarted,
    ];

    /// Position in [`Status::ALL`].
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    /// The word of the status, also the tooltip of its glyph.
    pub fn label(self) -> &'static str {
        match self {
            Status::Queued => "Queued",
            Status::Held => "Held",
            Status::Starting => "Starting",
            Status::Running => "Running",
            Status::Idle => "Idle",
            Status::NeedsApproval => "Needs approval",
            Status::Paused => "Paused",
            Status::Interrupted => "Interrupted",
            Status::Done => "Done",
            Status::Error => "Error",
            Status::Stopped => "Stopped",
            Status::Skipped => "Skipped",
            Status::NotStarted => "Not started",
        }
    }
}

impl From<AgentStatus> for Status {
    fn from(status: AgentStatus) -> Self {
        match status {
            AgentStatus::Queued => Status::Queued,
            AgentStatus::Held => Status::Held,
            AgentStatus::Starting => Status::Starting,
            AgentStatus::Running => Status::Running,
            AgentStatus::Idle => Status::Idle,
            AgentStatus::NeedsApproval => Status::NeedsApproval,
            AgentStatus::Paused => Status::Paused,
            AgentStatus::Interrupted => Status::Interrupted,
            AgentStatus::Done => Status::Done,
            AgentStatus::Error => Status::Error,
            AgentStatus::Stopped => Status::Stopped,
        }
    }
}

/// The glyph of a status at `size` pt (use 10, 12 or 14), in the status colour of the current
/// appearance. The box is square and does not shrink.
pub fn glyph(status: Status, size: f32, cx: &App) -> Div {
    let t = tokens(cx);
    let color = match status {
        Status::NotStarted => t.status(status).opacity(0.6),
        _ => t.status(status),
    };
    glyph_with(status, size, color, t.halo)
}

/// Like [`glyph`], with a tooltip that names the status. `id` must be unique among siblings.
pub fn glyph_tip(id: impl Into<ElementId>, status: Status, size: f32, cx: &App) -> Stateful<Div> {
    glyph(status, size, cx)
        .id(id)
        .tooltip(move |window, cx| Tooltip::new(status.label()).build(window, cx))
}

/// The glyph in an explicit colour; `halo` is the ring behind a running dot.
pub fn glyph_with(status: Status, size: f32, color: Hsla, halo: Hsla) -> Div {
    div().flex_none().w(px(size)).h(px(size)).child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| paint(window, bounds, size / 14.0, status, color, halo),
        )
        .size_full(),
    )
}

/// A status as glyph and word, the word in the status colour (12 / 500).
pub fn status_label(status: Status, cx: &App) -> Div {
    let color = tokens(cx).status(status);
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(glyph(status, 14.0, cx))
        .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(color).child(status.label()))
}

fn paint(window: &mut Window, bounds: Bounds<Pixels>, k: f32, status: Status, color: Hsla, halo: Hsla) {
    let at = |x: f32, y: f32| bounds.origin + point(px(x * k), px(y * k));
    let fill = |window: &mut Window, build: &dyn Fn(&mut PathBuilder), color: Hsla| {
        let mut b = PathBuilder::fill();
        build(&mut b);
        if let Ok(path) = b.build() {
            window.paint_path(path, color);
        }
    };
    let stroke = |window: &mut Window, width: f32, dash: Option<(f32, f32)>, build: &dyn Fn(&mut PathBuilder)| {
        let mut b = PathBuilder::stroke(px(width * k));
        if let Some((on, off)) = dash {
            b = b.dash_array(&[px(on * k), px(off * k)]);
        }
        build(&mut b);
        if let Ok(path) = b.build() {
            window.paint_path(path, color);
        }
    };
    let circle = |b: &mut PathBuilder, r: f32| {
        b.move_to(at(7.0 - r, 7.0));
        b.arc_to(point(px(r * k), px(r * k)), px(0.), false, true, at(7.0 + r, 7.0));
        b.arc_to(point(px(r * k), px(r * k)), px(0.), false, true, at(7.0 - r, 7.0));
        b.close();
    };
    let polygon = |b: &mut PathBuilder, pts: &[(f32, f32)]| {
        let pts: Vec<_> = pts.iter().map(|(x, y)| at(*x, *y)).collect();
        b.add_polygon(&pts, true);
    };
    match status {
        Status::Running => {
            fill(window, &|b| circle(b, 7.0), halo);
            fill(window, &|b| circle(b, 4.0), color);
        }
        Status::Starting => stroke(window, 2.0, None, &|b| {
            // 270 degrees from 6 o'clock clockwise through 9 and 12 to 3 o'clock.
            b.move_to(at(7.0, 11.0));
            b.arc_to(point(px(4.0 * k), px(4.0 * k)), px(0.), true, true, at(11.0, 7.0));
        }),
        Status::Queued => stroke(window, 1.5, Some((1.7, 1.64)), &|b| circle(b, 4.25)),
        Status::Idle => stroke(window, 2.0, None, &|b| circle(b, 4.0)),
        Status::NotStarted => stroke(window, 1.5, None, &|b| circle(b, 4.0)),
        Status::Held => stroke(window, 2.0, None, &|b| polygon(b, &[(3.0, 3.0), (11.0, 3.0), (11.0, 11.0), (3.0, 11.0)])),
        Status::NeedsApproval => fill(window, &|b| polygon(b, &[(7.0, 1.34), (12.66, 7.0), (7.0, 12.66), (1.34, 7.0)]), color),
        Status::Paused => {
            fill(window, &|b| polygon(b, &[(3.0, 2.5), (6.0, 2.5), (6.0, 11.5), (3.0, 11.5)]), color);
            fill(window, &|b| polygon(b, &[(8.0, 2.5), (11.0, 2.5), (11.0, 11.5), (8.0, 11.5)]), color);
        }
        Status::Interrupted => fill(
            window,
            &|b| {
                b.move_to(at(2.0, 8.0));
                b.arc_to(point(px(5.0 * k), px(5.0 * k)), px(0.), false, true, at(12.0, 8.0));
                b.close();
            },
            color,
        ),
        Status::Done => stroke(window, 2.0, None, &|b| {
            b.move_to(at(2.76, 6.71));
            b.line_to(at(5.59, 9.54));
            b.line_to(at(11.24, 3.88));
        }),
        Status::Error => fill(window, &|b| polygon(b, &[(7.0, 2.5), (12.0, 11.5), (2.0, 11.5)]), color),
        Status::Stopped => fill(window, &|b| polygon(b, &[(3.0, 3.0), (11.0, 3.0), (11.0, 11.0), (3.0, 11.0)]), color),
        Status::Skipped => stroke(window, 1.75, None, &|b| {
            b.move_to(at(5.5, 3.5));
            b.line_to(at(9.0, 7.0));
            b.line_to(at(5.5, 10.5));
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::Status;
    use crate::ui::theme::Tokens;
    use metal_protocol::AgentStatus;

    #[test]
    fn every_status_has_a_glyph_a_word_and_a_colour_in_both_appearances() {
        for status in Status::ALL {
            assert_eq!(Status::ALL[status.index()], status);
            assert!(!status.label().is_empty());
            for dark in [true, false] {
                assert!(Tokens::for_mode(dark).status(status).a > 0.0);
            }
        }
    }

    #[test]
    fn every_agent_status_maps_to_its_own_glyph() {
        use AgentStatus::*;
        let all = [Queued, Held, Starting, Running, Idle, NeedsApproval, Paused, Interrupted, Done, Error, Stopped];
        let mapped: Vec<Status> = all.iter().map(|s| Status::from(*s)).collect();
        for (i, a) in mapped.iter().enumerate() {
            assert!(!mapped[i + 1..].contains(a));
        }
        assert_eq!(mapped.len(), 11);
    }
}
