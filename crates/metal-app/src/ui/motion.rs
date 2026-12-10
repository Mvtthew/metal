//! Motion (system.md section 7): the durations and easings of the motion table as named
//! constants, and the helpers the recurring cases are built from.
//!
//! The rules of the design: short transitions only, nothing loops except the "needs you"
//! breathing ring, motion never delays input, and everything honours the system "Reduce motion"
//! setting. How this module keeps them:
//!
//! - Every transition is a pure function of a target and the time since the target changed
//!   ([`Tween`]). A new target starts from the value on screen, so an interrupted transition
//!   (rapid toggling, a window resize, a route change) never leaves anything half way: it
//!   continues to its new end, and a state that is not drawn for a frame simply restarts at rest.
//! - Nothing runs at rest. A helper asks for the next frame only while a value is still moving
//!   ([`Frames`]), so an idle window draws nothing. The one loop, [`breathing`], is throttled to
//!   [`LOOP_FPS`] frames a second. It is drawn wherever the ring is: on a "needs you" chip, and on the working row of
//!   a chat while an agent works. It stands still (a static ring) with Reduce motion and while the app's window is not
//!   active (no window of the app is the active one), so a window in the background costs nothing.
//! - [`init`] reads the macOS "Reduce motion" setting (through GPUI Base, which also fills
//!   `App::reduce_motion` for the library's own animations) and `METAL_REDUCE_MOTION=1`; call
//!   [`refresh`] when the app becomes active again to pick up a change made in System Settings.
//!   With it on, each helper does what the Reduce motion column of the table says: an instant
//!   change, or a fade only ([`Reduced::Fade`]) without movement.
//!
//! Usage, from any `render` with a `window`:
//! `let w = motion::animated(window, cx, "sidebar-w", target, spec::PANEL);` follows a target;
//! `motion::Arrivals::begin(window, cx, "crew")` then `.phase(window, cx, &id, spec::LIST_IN)`
//! gives a row that was added after the list was first drawn its entering phase;
//! `motion::counted(window, cx, "run-tokens", value)` counts a figure to its new value.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui_kit::base::{Easing, ReduceMotionPreference, apply_system_reduce_motion, set_reduce_motion_preference};
use gpui_kit::*;
use gpui_kit::Easing as SvgEasing;

// Easings -----------------------------------------------------------------------------------

/// An easing of the table. Samples 0 at 0 and 1 at 1 (all of them), clamped outside.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    Linear,
    EaseOut,
    EaseIn,
    EaseInOut,
    /// `cubic-bezier(x1, y1, x2, y2)`.
    Bezier(f32, f32, f32, f32),
}

impl Curve {
    /// The eased progress for a linear progress `t` in 0..=1.
    pub fn sample(self, t: f32) -> f32 {
        let easing = match self {
            Curve::Linear => Easing::Linear,
            Curve::EaseOut => Easing::EaseOut,
            Curve::EaseIn => Easing::EaseIn,
            Curve::EaseInOut => Easing::EaseInOut,
            Curve::Bezier(x1, y1, x2, y2) => Easing::CubicBezier { x1, y1, x2, y2 },
        };
        easing.sample(t.clamp(0.0, 1.0))
    }
}

/// What a row does with Reduce motion on, when it is not simply instant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reduced {
    /// The end state at once.
    Instant,
    /// Opacity only, over this many milliseconds, with no movement.
    Fade(f32),
}

/// One row of the motion table: how long, which curve, what Reduce motion does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    pub ms: f32,
    pub curve: Curve,
    pub reduced: Reduced,
}

impl Spec {
    const fn new(ms: f32, curve: Curve, reduced: Reduced) -> Self {
        Self { ms, curve, reduced }
    }
}

/// The rows of system.md section 7, by what they animate.
pub mod spec {
    use super::{Curve, Reduced, Spec};

    /// `cubic-bezier(.2,.8,.2,1)` (a new waiting item).
    pub const SOFT: Curve = Curve::Bezier(0.2, 0.8, 0.2, 1.0);
    /// `cubic-bezier(.3,0,.2,1)` (panels).
    pub const PANEL_CURVE: Curve = Curve::Bezier(0.3, 0.0, 0.2, 1.0);

    /// Status change: the glyph cross-fades and scales 0.85 to 1. Instant swap.
    pub const STATUS: Spec = Spec::new(160.0, Curve::EaseOut, Reduced::Instant);
    /// Needs you: one breathing cycle of the ring (the only loop). Static ring.
    pub const BREATH: Spec = Spec::new(2400.0, Curve::EaseInOut, Reduced::Instant);
    /// New waiting item: the card slides down 8 pt and fades in. Fade only, 120 ms.
    pub const CARD_IN: Spec = Spec::new(220.0, SOFT, Reduced::Fade(120.0));
    /// New waiting item: the sidebar count pops 1 to 1.12 to 1. Fade only (no pop).
    pub const COUNT_POP: Spec = Spec::new(180.0, SOFT, Reduced::Instant);
    /// Item resolved: the card collapses its height and fades. Instant.
    pub const RESOLVE: Spec = Spec::new(200.0, Curve::EaseIn, Reduced::Instant);
    /// New list item: the row fades in from 4 pt below. Fade only.
    pub const LIST_IN: Spec = Spec::new(180.0, Curve::EaseOut, Reduced::Fade(120.0));
    /// Live figure: the number counts from the old to the new value. Jump.
    pub const FIGURE: Spec = Spec::new(400.0, Curve::EaseOut, Reduced::Instant);
    /// Bar or meter: the fill width animates. Jump.
    pub const BAR: Spec = Spec::new(300.0, Curve::EaseOut, Reduced::Instant);
    /// Panel collapse and expand: the width animates (the content fades within 120 ms). Instant.
    pub const PANEL: Spec = Spec::new(200.0, PANEL_CURVE, Reduced::Instant);
    /// Area switch: the centre fades in, the title slides 6 pt. Cross-fade 100 ms.
    pub const AREA: Spec = Spec::new(160.0, Curve::EaseOut, Reduced::Fade(100.0));
    /// Dialog or palette open: the overlay fades to 60 %, the dialog fades in. Fade only.
    pub const DIALOG: Spec = Spec::new(160.0, Curve::EaseOut, Reduced::Fade(120.0));
    /// Menu or popover: fades in with a 4 pt slide from its anchor. Fade only.
    pub const MENU: Spec = Spec::new(120.0, Curve::EaseOut, Reduced::Fade(120.0));
    /// Drag a task: the lifted card gets its shadow. No tilt (there is none).
    pub const DRAG_LIFT: Spec = Spec::new(120.0, Curve::EaseOut, Reduced::Instant);
    /// Graph node arrives: fades in (and its link draws from the parent). Fade only.
    pub const NODE: Spec = Spec::new(240.0, Curve::EaseOut, Reduced::Fade(120.0));
    /// Chart updates, graph zoom: short ease-out. Jump.
    pub const CHART: Spec = Spec::new(300.0, Curve::EaseOut, Reduced::Instant);
    /// The Graph zoom steps.
    pub const ZOOM: Spec = Spec::new(160.0, Curve::EaseOut, Reduced::Instant);
    /// The chat follows new content to its end: an animated scroll. Instant.
    pub const CHAT_FOLLOW: Spec = Spec::new(220.0, Curve::EaseOut, Reduced::Instant);

    /// A streamed reply is revealed at an even pace that chases what has arrived. Shown at once.
    pub const TYPEWRITER: super::Pace = super::Pace { catch_up_ms: 250.0, min_chars_per_s: 60.0 };
}

/// The pace of the typewriter: the gap to the received text closes in about `catch_up_ms`, and
/// never slower than `min_chars_per_s`, so a short tail does not crawl.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    pub catch_up_ms: f32,
    pub min_chars_per_s: f32,
}

/// How many characters of a streamed block are shown after `dt_ms` more: `shown` moves toward
/// `target` (the characters received so far) at `max(min rate, gap / catch-up time)` and never
/// passes it. A target that grows meanwhile (a delta arrived, or the finished text replaced the
/// buffer) is simply chased from where the reveal is, so nothing jumps or restarts.
pub fn typewriter_step(pace: Pace, shown: f64, target: usize, dt_ms: f64) -> f64 {
    let target = target as f64;
    if shown >= target {
        return target;
    }
    let gap = target - shown;
    let rate = (gap * 1000.0 / f64::from(pace.catch_up_ms)).max(f64::from(pace.min_chars_per_s));
    (shown + rate * dt_ms.max(0.0) / 1000.0).min(target)
}

/// The first `chars` characters of `text` (rounded down), cut on a character boundary.
pub fn text_prefix(text: &str, chars: f64) -> &str {
    let n = chars.max(0.0) as usize;
    match text.char_indices().nth(n) {
        Some((byte, _)) => &text[..byte],
        None => text,
    }
}

/// How far a new waiting card slides, in pt.
pub const CARD_SLIDE: f32 = 8.0;
/// How far a new list row rises, in pt.
pub const ROW_RISE: f32 = 4.0;
/// How far the header title slides on an area switch, in pt.
pub const TITLE_SLIDE: f32 = 6.0;
/// How far a menu slides from its anchor, in pt.
pub const MENU_SLIDE: f32 = 4.0;
/// How far the needs-you ring grows, in pt.
pub const RING_SPREAD: f32 = 4.0;
/// The ring's opacity at the start of a cycle (it fades to 0 across the cycle).
pub const RING_ALPHA: f32 = 0.6;
/// The ring's opacity when Reduce motion shows it static (the design gives none).
pub const RING_ALPHA_STATIC: f32 = 0.3;
/// How far out the still ring stands, in points: inside a 24 pt row around an 18 pt chip.
pub const RING_SPREAD_STATIC: f32 = 2.0;
/// The sidebar count's peak scale.
pub const POP_PEAK: f32 = 1.12;
/// The smallest time between two accepted changes of a counting figure: at most 4 updates a second.
pub const FIGURE_MIN_GAP_MS: f64 = 250.0;
/// The looping cue draws this many frames a second, not every display frame.
pub const LOOP_FPS: f32 = 8.0;

// The Reduce motion switch -----------------------------------------------------------------

/// The environment variable that forces the setting: `1` reduces, `0` allows motion.
pub const REDUCE_ENV: &str = "METAL_REDUCE_MOTION";

/// What the environment value asks for: `Some(true)` for `1`/`true`/`yes`/`on`, `Some(false)` for
/// `0`/`false`/`no`/`off`, `None` for anything else (leave it to the system).
pub fn parse_reduce(value: Option<&str>) -> Option<bool> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Starts the clock and applies `METAL_REDUCE_MOTION` (the system setting was already read into
/// `App::reduce_motion` when the library initialised). Call once at start.
pub fn init(cx: &mut App) {
    clock_start();
    match parse_reduce(std::env::var(REDUCE_ENV).ok().as_deref()) {
        Some(true) => set_reduce_motion_preference(ReduceMotionPreference::Reduce, cx),
        Some(false) => set_reduce_motion_preference(ReduceMotionPreference::Allow, cx),
        None => apply_system_reduce_motion(cx),
    }
}

/// Reads the system setting again (a change made in System Settings while the app was in the
/// background); the environment, when set, keeps its say. Redraws every window if it changed.
pub fn refresh(cx: &mut App) {
    if parse_reduce(std::env::var(REDUCE_ENV).ok().as_deref()).is_none() {
        apply_system_reduce_motion(cx);
    }
}

/// Whether Reduce motion is on.
pub fn reduced(cx: &App) -> bool {
    cx.reduce_motion()
}

/// Whether the ring stands still: with Reduce motion, or while the window is in the background.
pub fn ring_is_static(reduced: bool, window_active: bool) -> bool {
    reduced || !window_active
}

// Time ----------------------------------------------------------------------------------------

static START: OnceLock<Instant> = OnceLock::new();

fn clock_start() {
    START.get_or_init(Instant::now);
}

/// Milliseconds since the app started, on the executor's clock.
pub fn now_ms(cx: &App) -> f64 {
    let start = *START.get_or_init(Instant::now);
    cx.background_executor().now().saturating_duration_since(start).as_secs_f64() * 1000.0
}

// Tween ---------------------------------------------------------------------------------------

/// A value moving from one number to another over time. Pure: the same `now_ms` gives the same
/// value, and a new target starts from the value at that moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tween {
    from: f32,
    to: f32,
    start_ms: f64,
    ms: f32,
    curve: Curve,
}

impl Tween {
    /// At rest on `value`.
    pub fn at(value: f32) -> Self {
        Self { from: value, to: value, start_ms: 0.0, ms: 0.0, curve: Curve::Linear }
    }

    /// Moving from `from` to `to`, starting at `now_ms`.
    pub fn between(from: f32, to: f32, now_ms: f64, spec: Spec) -> Self {
        Self { from, to, start_ms: now_ms, ms: spec.ms, curve: spec.curve }
    }

    /// The target.
    pub fn target(&self) -> f32 {
        self.to
    }

    /// Linear progress 0..=1 at `now_ms`.
    pub fn progress(&self, now_ms: f64) -> f32 {
        if self.ms <= 0.0 {
            return 1.0;
        }
        (((now_ms - self.start_ms) / f64::from(self.ms)) as f32).clamp(0.0, 1.0)
    }

    /// The value at `now_ms`.
    pub fn value(&self, now_ms: f64) -> f32 {
        let p = self.progress(now_ms);
        if p >= 1.0 {
            return self.to;
        }
        self.from + (self.to - self.from) * self.curve.sample(p)
    }

    /// Whether the value is still moving at `now_ms`.
    pub fn moving(&self, now_ms: f64) -> bool {
        self.from != self.to && self.progress(now_ms) < 1.0
    }

    /// Aims at `target` from the value on screen. The same target changes nothing.
    pub fn retarget(&mut self, target: f32, now_ms: f64, spec: Spec) {
        if target == self.to {
            return;
        }
        *self = Tween::between(self.value(now_ms), target, now_ms, spec);
    }
}

// Counting figures ----------------------------------------------------------------------------

/// A figure counting to its latest value: it follows the target with [`spec::FIGURE`], accepts a
/// new target at most every [`FIGURE_MIN_GAP_MS`] (so at most four updates a second whatever the
/// source does), and a figure first seen takes its value without counting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Counter {
    from: f64,
    to: f64,
    run: Tween,
    accepted_ms: f64,
}

impl Counter {
    /// At rest on `value`.
    pub fn at(value: f64) -> Self {
        Self { from: value, to: value, run: Tween::at(1.0), accepted_ms: f64::NEG_INFINITY }
    }

    /// The value on screen at `now_ms`.
    fn shown(&self, now_ms: f64) -> f64 {
        lerp(self.from, self.to, self.run.value(now_ms))
    }

    /// The displayed value for `target` at `now_ms`, and whether another frame is needed (the value
    /// is moving, or a newer target waits for the gap to pass). With `reduced` it jumps.
    pub fn step(&mut self, target: f64, now_ms: f64, reduced: bool) -> (f64, bool) {
        if reduced {
            *self = Counter::at(target);
            self.accepted_ms = now_ms;
            return (target, false);
        }
        if target != self.to && now_ms - self.accepted_ms >= FIGURE_MIN_GAP_MS {
            self.from = self.shown(now_ms);
            self.to = target;
            self.run = Tween::between(0.0, 1.0, now_ms, spec::FIGURE);
            self.accepted_ms = now_ms;
        }
        let moving = self.run.moving(now_ms);
        let value = if moving { self.shown(now_ms) } else { self.to };
        (value, moving || target != self.to)
    }
}

/// A list of numbers (the heights of a chart's bars) moving to a new list. A new target starts from
/// the values on screen; lists of different lengths grow from or shrink to 0.
#[derive(Clone, Debug, PartialEq)]
pub struct Morph {
    from: Vec<f32>,
    to: Vec<f32>,
    run: Tween,
}

impl Morph {
    pub fn at(values: &[f32]) -> Self {
        Self { from: values.to_vec(), to: values.to_vec(), run: Tween::at(1.0) }
    }

    /// The values on screen at `now_ms`.
    pub fn shown(&self, now_ms: f64) -> Vec<f32> {
        let p = self.run.value(now_ms);
        let n = self.from.len().max(self.to.len());
        (0..n).map(|i| {
            let (a, b) = (self.from.get(i).copied().unwrap_or(0.0), self.to.get(i).copied().unwrap_or(0.0));
            a + (b - a) * p
        }).collect()
    }

    pub fn moving(&self, now_ms: f64) -> bool {
        self.run.moving(now_ms)
    }

    /// Aims at `target`; the same list changes nothing.
    pub fn retarget(&mut self, target: &[f32], now_ms: f64, spec: Spec) {
        if self.to == target {
            return;
        }
        self.from = self.shown(now_ms);
        self.to = target.to_vec();
        self.run = Tween::between(0.0, 1.0, now_ms, spec);
    }
}

/// `values` as they ease to a changed list (see [`Morph`]). The first call, and Reduce motion, return `values`.
pub fn morph(window: &mut Window, cx: &mut App, id: impl Into<ElementId>, values: &[f32], spec: Spec) -> Vec<f32> {
    let id: ElementId = id.into();
    let state = window.use_keyed_state(key("morph", &id), cx, |_, _| Morph::at(values));
    let now = now_ms(cx);
    if reduced(cx) {
        if state.read(cx).to != values || state.read(cx).moving(now) {
            state.update(cx, |m, _| *m = Morph::at(values));
        }
        return values.to_vec();
    }
    let mut m = state.read(cx).clone();
    let before = m.clone();
    m.retarget(values, now, spec);
    let shown = m.shown(now);
    Frames::while_moving(m.moving(now), window);
    if m != before {
        state.update(cx, |s, _| *s = m);
    }
    shown
}

/// `from` towards `to` by `progress` (0..=1), for figures that are counted by hand.
pub fn lerp(from: f64, to: f64, progress: f32) -> f64 {
    from + (to - from) * f64::from(progress.clamp(0.0, 1.0))
}

// Phases of an entering or leaving element ------------------------------------------------------

/// Where an entering element is: `p` is the eased progress (0 just added, 1 settled), and
/// `spatial` is false when Reduce motion asks for a fade only (the caller then skips the slide).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Phase {
    pub p: f32,
    pub spatial: bool,
}

impl Phase {
    /// Settled.
    pub const DONE: Phase = Phase { p: 1.0, spatial: true };

    pub fn settled(&self) -> bool {
        self.p >= 1.0
    }

    /// The opacity.
    pub fn opacity(&self) -> f32 {
        self.p
    }

    /// The vertical offset of a slide of `distance` pt that ends at rest: `-distance` at the start
    /// (above, so the element slides down) and 0 at the end; always 0 for a fade only.
    pub fn slide(&self, distance: f32) -> f32 {
        if self.spatial { -distance * (1.0 - self.p) } else { 0.0 }
    }

    /// The scale of a pop that goes 1 to `peak` to 1 over the phase; always 1 for a fade only.
    pub fn pop(&self, peak: f32) -> f32 {
        if self.spatial { 1.0 + (peak - 1.0) * (1.0 - (2.0 * self.p - 1.0).abs()) } else { 1.0 }
    }
}

/// Fades and slides `el` by `phase`: nothing is added once the phase is settled, so a row at rest
/// costs no more than before.
pub fn enter<E: Styled>(el: E, phase: Phase, distance: f32) -> E {
    if phase.settled() {
        return el;
    }
    let dy = phase.slide(distance);
    el.opacity(phase.opacity()).relative().top(px(dy))
}

// Frames -----------------------------------------------------------------------------------

/// Asks for the next frame while something moves, so an idle window draws nothing.
pub struct Frames;

impl Frames {
    pub fn while_moving(moving: bool, window: &mut Window) {
        if moving {
            window.request_animation_frame();
        }
    }
}

// Helpers on a window -----------------------------------------------------------------------

fn key(prefix: &str, id: &ElementId) -> SharedString {
    SharedString::from(format!("motion:{prefix}:{id}"))
}

/// The value of `target` as it moves with `spec`: the first call returns the target (nothing
/// animates on first sight), a changed target moves from where it is. Under Reduce motion the
/// value is the target. Keep calling it every frame the element is drawn.
pub fn animated(window: &mut Window, cx: &mut App, id: impl Into<ElementId>, target: f32, spec: Spec) -> f32 {
    let id: ElementId = id.into();
    let state = window.use_keyed_state(key("tween", &id), cx, |_, _| Tween::at(target));
    let now = now_ms(cx);
    let mut tween = *state.read(cx);
    if reduced(cx) {
        if tween.target() != target || tween.moving(now) {
            state.update(cx, |t, _| *t = Tween::at(target));
        }
        return target;
    }
    let before = tween;
    tween.retarget(target, now, spec);
    if tween != before {
        state.update(cx, |t, _| *t = tween);
    }
    Frames::while_moving(tween.moving(now), window);
    tween.value(now)
}

/// `target` at once, and the motion state reset to rest on it: for a value the pointer drives
/// (a panel edge being dragged follows the pointer with no easing).
pub fn snap(window: &mut Window, cx: &mut App, id: impl Into<ElementId>, target: f32) -> f32 {
    let id: ElementId = id.into();
    let state = window.use_keyed_state(key("tween", &id), cx, |_, _| Tween::at(target));
    if state.read(cx).target() != target || state.read(cx).moving(now_ms(cx)) {
        state.update(cx, |t, _| *t = Tween::at(target));
    }
    target
}

/// The figure `target` counted up or down ([`Counter`]); the first call returns the target.
pub fn counted(window: &mut Window, cx: &mut App, id: impl Into<ElementId>, target: f64) -> f64 {
    let id: ElementId = id.into();
    let state = window.use_keyed_state(key("count", &id), cx, |_, _| Counter::at(target));
    let now = now_ms(cx);
    let mut counter = *state.read(cx);
    let (value, more) = counter.step(target, now, reduced(cx));
    if counter != *state.read(cx) {
        state.update(cx, |c, _| *c = counter);
    }
    Frames::while_moving(more, window);
    value
}

/// The phase of an element that was first drawn `animate`d: 0 to 1 over `spec`, then settled.
/// With `animate` false (the element was there from the start) it is settled at once. Under
/// Reduce motion it follows `spec.reduced`.
pub fn entering(window: &mut Window, cx: &mut App, id: impl Into<ElementId>, animate: bool, spec: Spec) -> Phase {
    let id: ElementId = id.into();
    let now = now_ms(cx);
    let (ms, spatial) = match (reduced(cx), spec.reduced) {
        (false, _) => (spec.ms, true),
        (true, Reduced::Fade(ms)) => (ms, false),
        (true, Reduced::Instant) => return Phase::DONE,
    };
    let timing = Spec { ms, ..spec };
    let state = window.use_keyed_state(key("enter", &id), cx, move |_, _| if animate { Tween::between(0.0, 1.0, now, timing) } else { Tween::at(1.0) });
    let tween = *state.read(cx);
    Frames::while_moving(tween.moving(now), window);
    Phase { p: tween.value(now), spatial }
}

/// The rows of one list: [`Arrivals::phase`] animates a row only when it joins a list that was
/// already on screen, so opening a screen does not animate its rows.
pub struct Arrivals {
    list: SharedString,
    baseline: bool,
}

impl Arrivals {
    /// Starts the list `list` for this frame. The first frame the list is drawn (and the first
    /// after it was away for a frame) is the baseline: its rows are at rest.
    pub fn begin(window: &mut Window, cx: &mut App, list: impl Into<SharedString>) -> Self {
        let list: SharedString = list.into();
        let fresh = std::rc::Rc::new(std::cell::Cell::new(false));
        let flag = fresh.clone();
        window.use_keyed_state(key("list", &ElementId::from(list.clone())), cx, move |_, _| flag.set(true));
        Self { list, baseline: fresh.get() }
    }

    /// The phase of row `row` of this list.
    pub fn phase(&self, window: &mut Window, cx: &mut App, row: &str, spec: Spec) -> Phase {
        entering(window, cx, SharedString::from(format!("{}/{row}", self.list)), !self.baseline, spec)
    }

    pub fn is_baseline(&self) -> bool {
        self.baseline
    }
}

/// What an [`Appear`] draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AppearKind {
    /// A layer of this colour that fades from nothing to the colour's own opacity (a scrim).
    Scrim(Hsla),
    /// Content that fades in and rises from `distance` pt away.
    Content { distance: f32 },
}

/// Something that fades in when it is first drawn: the scrim and the dialog of a modal, a menu, a
/// popover. Each mount of `id` plays once; nothing after that costs more than a plain element.
#[derive(IntoElement)]
pub struct Appear {
    id: ElementId,
    spec: Spec,
    kind: AppearKind,
    child: Option<AnyElement>,
}

impl Appear {
    pub fn new(id: impl Into<ElementId>, spec: Spec, kind: AppearKind) -> Self {
        Self { id: id.into(), spec, kind, child: None }
    }

    pub fn scrim(id: impl Into<ElementId>, color: Hsla) -> Self {
        Self::new(id, spec::DIALOG, AppearKind::Scrim(color))
    }

    pub fn content(id: impl Into<ElementId>, spec: Spec, distance: f32, child: impl IntoElement) -> Self {
        Self { child: Some(child.into_any_element()), ..Self::new(id, spec, AppearKind::Content { distance }) }
    }
}

impl RenderOnce for Appear {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let phase = entering(window, cx, self.id, true, self.spec);
        match self.kind {
            AppearKind::Scrim(color) => div().absolute().top_0().left_0().right_0().bottom_0().bg(color.opacity(color.a * phase.p)).into_any_element(),
            AppearKind::Content { distance } => enter(div().child(self.child.unwrap_or_else(|| div().into_any_element())), phase, distance).into_any_element(),
        }
    }
}

// Panels ----------------------------------------------------------------------------------------

/// The opacity of the content of a collapsing or expanding panel at width fraction `f` (0 closed,
/// 1 open): it fades out first and in again once the width has crossed the middle, and is fully
/// visible at either end. `swaps` is whether the content of the open form should be drawn (else
/// the strip form).
pub fn content_fade(f: f32) -> (f32, bool) {
    let f = f.clamp(0.0, 1.0);
    ((((2.0 * f - 1.0).abs()) * 1.6).clamp(0.0, 1.0), f >= 0.5)
}

/// The opacity of a panel's content that has no second form (the run panel, a sheet): it fades
/// with the width, out first when closing and in last when opening.
pub fn panel_fade(f: f32) -> f32 {
    ((f.clamp(0.0, 1.0) - 0.35) / 0.65).clamp(0.0, 1.0)
}

// The looping cue ----------------------------------------------------------------------------

/// The ring of the breathing cue at `phase` (0..1 across the 2400 ms cycle): how far it has grown
/// in pt and how opaque it is. It grows 0 to 4 pt while it fades 0.6 to 0 (system.md section 9, note 14).
#[cfg(test)]
pub fn ring_at(phase: f32) -> (f32, f32) {
    let e = spec::BREATH.curve.sample(phase);
    (RING_SPREAD * e, RING_ALPHA * (1.0 - e))
}

/// A thin ring, drawn as an SVG so the window can animate it without drawing the view again.
const RING_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><circle cx="50" cy="50" r="46" fill="none" stroke="#000" stroke-width="6"/></svg>"##;

/// The ring that breathes around `el`, a round chip of `diameter` pt: the only loop of the app (on the chips that need you and on the working row of a chat). It
/// grows 0 to 4 pt while it fades 0.6 to 0 over 2400 ms, ease-in-out. The ring is an SVG with a
/// timed transformation, which the window moves in the scene it already has and presents again
/// ([`LOOP_FPS`] times a second), so the loop does not redraw the view that holds it: the cost is a
/// GPU present, not a layout. It stops when the chip is no longer drawn. With Reduce motion, or while the
/// app's window is not active, the ring is static at 2 pt.
pub fn breathing<E: Styled + ParentElement + IntoElement + 'static>(el: E, diameter: f32, color: Hsla, cx: &App) -> AnyElement {
    if ring_is_static(reduced(cx), cx.active_window().is_some()) {
        // The same outline, standing still half way out. (A box shadow filled the chip, which has no background, and
        // was cut by a row that hides its overflow.)
        let outer = diameter + 2.0 * RING_SPREAD_STATIC;
        return el
            .child(svg().data(RING_SVG).absolute().top(px(-RING_SPREAD_STATIC)).left(px(-RING_SPREAD_STATIC)).size(px(outer)).text_color(color.opacity(RING_ALPHA_STATIC)))
            .into_any_element();
    }
    let outer = diameter + 2.0 * RING_SPREAD;
    let start = diameter / outer;
    let cycle = TimedTransformation::new(Duration::from_millis(spec::BREATH.ms as u64))
        .from(Transformation::scale(size(start, start)).with_alpha(RING_ALPHA))
        .to(Transformation::scale(size(1.0, 1.0)).with_alpha(0.0))
        .with_easing(SvgEasing::EaseInOut)
        .with_max_fps(LOOP_FPS);
    el.child(
        svg()
            .data(RING_SVG)
            .absolute()
            .top(px(-RING_SPREAD))
            .left(px(-RING_SPREAD))
            .size(px(outer))
            .text_color(color)
            .with_timed_transformation(cycle),
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::{CARD_SLIDE, Counter, Morph, Curve, LOOP_FPS, POP_PEAK, Phase, RING_ALPHA, RING_SPREAD, Reduced, Tween, content_fade, lerp, panel_fade, parse_reduce, ring_at, spec, text_prefix, typewriter_step, ring_is_static};

    #[test]
    fn the_typewriter_chases_the_received_text_evenly_and_never_passes_it() {
        let pace = spec::TYPEWRITER;
        // A long gap closes in about the catch-up time (the rate is gap / 250 ms).
        let after = typewriter_step(pace, 0.0, 1000, 50.0);
        assert!((after - 200.0).abs() < 1e-6, "{after}");
        // A short gap runs at the minimum rate: 60 characters a second.
        let slow = typewriter_step(pace, 0.0, 5, 50.0);
        assert!((slow - 3.0).abs() < 1e-6, "{slow}");
        // It stops at the target, and a target that grew is chased from where it is.
        assert_eq!(typewriter_step(pace, 4.5, 5, 1000.0), 5.0);
        assert_eq!(typewriter_step(pace, 5.0, 5, 16.0), 5.0);
        let mut shown = 0.0;
        for _ in 0..200 {
            shown = typewriter_step(pace, shown, 120, 16.0);
        }
        assert_eq!(shown, 120.0);
        let continued = typewriter_step(pace, 100.0, 300, 16.0);
        assert!(continued > 100.0 && continued < 300.0);
        // Time going backwards moves nothing.
        assert_eq!(typewriter_step(pace, 3.0, 10, -5.0), 3.0);
    }

    #[test]
    fn the_typewriter_cuts_on_character_boundaries() {
        assert_eq!(text_prefix("zażółć", 3.9), "zaż");
        assert_eq!(text_prefix("zażółć", 0.0), "");
        assert_eq!(text_prefix("zażółć", 99.0), "zażółć");
        assert_eq!(text_prefix("a\u{1f600}b", 2.0), "a\u{1f600}");
        assert_eq!(text_prefix("", 4.0), "");
    }

    const ALL_CURVES: [Curve; 6] = [Curve::Linear, Curve::EaseOut, Curve::EaseIn, Curve::EaseInOut, spec::SOFT, spec::PANEL_CURVE];

    #[test]
    fn every_easing_starts_at_zero_and_ends_at_one() {
        for curve in ALL_CURVES {
            assert!(curve.sample(0.0).abs() < 1e-4, "{curve:?}");
            assert!((curve.sample(1.0) - 1.0).abs() < 1e-4, "{curve:?}");
            // Outside 0..1 the progress is clamped.
            assert!(curve.sample(-1.0).abs() < 1e-4);
            assert!((curve.sample(2.0) - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn ease_out_is_ahead_of_ease_in_in_the_middle() {
        assert!(Curve::EaseOut.sample(0.5) > 0.5);
        assert!(Curve::EaseIn.sample(0.5) < 0.5);
        assert!(spec::SOFT.sample(0.2) > 0.4);
    }

    #[test]
    fn the_table_has_the_durations_of_the_design() {
        assert_eq!(spec::STATUS.ms, 160.0);
        assert_eq!(spec::BREATH.ms, 2400.0);
        assert_eq!(spec::CARD_IN.ms, 220.0);
        assert_eq!(spec::COUNT_POP.ms, 180.0);
        assert_eq!(spec::RESOLVE.ms, 200.0);
        assert_eq!(spec::LIST_IN.ms, 180.0);
        assert_eq!(spec::FIGURE.ms, 400.0);
        assert_eq!(spec::BAR.ms, 300.0);
        assert_eq!(spec::PANEL.ms, 200.0);
        assert_eq!(spec::AREA.ms, 160.0);
        assert_eq!(spec::DIALOG.ms, 160.0);
        assert_eq!(spec::MENU.ms, 120.0);
        assert_eq!(spec::NODE.ms, 240.0);
        assert_eq!(spec::CARD_IN.reduced, Reduced::Fade(120.0));
        assert_eq!(spec::AREA.reduced, Reduced::Fade(100.0));
        assert_eq!(spec::RESOLVE.reduced, Reduced::Instant);
    }

    #[test]
    fn a_tween_runs_from_its_start_to_its_target_and_stops() {
        let t = Tween::between(10.0, 20.0, 1000.0, spec::BAR);
        assert_eq!(t.value(1000.0), 10.0);
        assert!(t.moving(1100.0));
        let mid = t.value(1150.0);
        assert!(mid > 10.0 && mid < 20.0);
        assert_eq!(t.value(1300.0), 20.0);
        assert_eq!(t.value(5000.0), 20.0);
        assert!(!t.moving(1300.0));
        assert!(!Tween::at(5.0).moving(0.0));
    }

    #[test]
    fn a_new_target_starts_from_where_the_value_is_so_nothing_jumps() {
        let mut t = Tween::at(0.0);
        t.retarget(1.0, 0.0, spec::PANEL);
        let on_screen = t.value(100.0);
        assert!(on_screen > 0.0 && on_screen < 1.0);
        // Toggled back half way: starts at the value on screen and ends at the new target.
        t.retarget(0.0, 100.0, spec::PANEL);
        assert!((t.value(100.0) - on_screen).abs() < 1e-5);
        assert_eq!(t.value(100.0 + 200.0), 0.0);
        // Rapid toggling always ends on the last target.
        for i in 0..20 {
            t.retarget((i % 2) as f32, 400.0 + f64::from(i) * 7.0, spec::PANEL);
        }
        assert_eq!(t.value(10_000.0), t.target());
        assert_eq!(t.target(), 1.0);
    }

    #[test]
    fn the_same_target_changes_nothing() {
        let mut t = Tween::between(0.0, 1.0, 0.0, spec::PANEL);
        let before = t;
        t.retarget(1.0, 50.0, spec::PANEL);
        assert_eq!(t, before);
    }

    #[test]
    fn a_figure_counts_to_its_new_value_and_ends_exactly_on_it() {
        let mut c = Counter::at(1000.0);
        // First sight and no change: nothing moves.
        assert_eq!(c.step(1000.0, 0.0, false), (1000.0, false));
        let (v, more) = c.step(2000.0, 1000.0, false);
        assert_eq!(v, 1000.0);
        assert!(more);
        let (mid, more) = c.step(2000.0, 1200.0, false);
        assert!(mid > 1000.0 && mid < 2000.0 && more);
        assert_eq!(c.step(2000.0, 1500.0, false), (2000.0, false));
    }

    #[test]
    fn a_figure_accepts_at_most_four_changes_a_second() {
        let mut c = Counter::at(0.0);
        c.step(10.0, 1000.0, false); // accepted at 1000
        // A newer value 100 ms later is held back: the figure still aims at 10.
        let (_, more) = c.step(20.0, 1100.0, false);
        assert!(more, "a waiting value keeps asking for frames");
        assert_eq!(c.to, 10.0);
        // After 250 ms it is taken.
        c.step(20.0, 1250.0, false);
        assert_eq!(c.to, 20.0);
        assert_eq!(c.step(20.0, 3000.0, false), (20.0, false));
    }

    #[test]
    fn the_ring_stands_still_with_reduced_motion_or_in_the_background() {
        assert!(!ring_is_static(false, true));
        assert!(ring_is_static(true, true));
        assert!(ring_is_static(false, false));
        assert!(ring_is_static(true, false));
    }

    #[test]
    fn with_reduced_motion_a_figure_jumps() {
        let mut c = Counter::at(1.0);
        assert_eq!(c.step(99.0, 5.0, true), (99.0, false));
        assert_eq!(c.step(100.0, 6.0, true), (100.0, false));
    }

    #[test]
    fn the_reduce_switch_follows_the_environment_over_the_system() {
        assert_eq!(parse_reduce(Some("1")), Some(true));
        assert_eq!(parse_reduce(Some(" True ")), Some(true));
        assert_eq!(parse_reduce(Some("0")), Some(false));
        assert_eq!(parse_reduce(Some("")), None);
        assert_eq!(parse_reduce(Some("maybe")), None);
        assert_eq!(parse_reduce(None), None);
    }

    #[test]
    fn an_entering_phase_slides_down_and_pops_but_a_fade_only_phase_does_not_move() {
        let start = Phase { p: 0.0, spatial: true };
        assert_eq!(start.slide(CARD_SLIDE), -8.0);
        assert_eq!(start.opacity(), 0.0);
        assert_eq!(Phase::DONE.slide(CARD_SLIDE), 0.0);
        let mid = Phase { p: 0.5, spatial: true };
        assert!((mid.pop(POP_PEAK) - POP_PEAK).abs() < 1e-6);
        assert_eq!(Phase { p: 0.0, spatial: true }.pop(POP_PEAK), 1.0);
        assert_eq!(Phase::DONE.pop(POP_PEAK), 1.0);
        let fade = Phase { p: 0.3, spatial: false };
        assert_eq!(fade.slide(CARD_SLIDE), 0.0);
        assert_eq!(fade.pop(POP_PEAK), 1.0);
        assert_eq!(fade.opacity(), 0.3);
    }

    #[test]
    fn panel_content_is_whole_at_both_ends_and_gone_in_the_middle() {
        assert_eq!(content_fade(0.0), (1.0, false));
        assert_eq!(content_fade(1.0), (1.0, true));
        assert!(content_fade(0.5).0 < 0.01);
        assert!(content_fade(0.4).0 < content_fade(0.2).0);
        assert_eq!(panel_fade(1.0), 1.0);
        assert_eq!(panel_fade(0.0), 0.0);
        assert!(panel_fade(0.6) < 1.0);
    }

    #[test]
    fn the_ring_grows_to_four_points_while_it_fades_out_and_ends_invisible() {
        let (s0, a0) = ring_at(0.0);
        assert_eq!((s0, a0), (0.0, RING_ALPHA));
        let (s1, a1) = ring_at(1.0);
        assert!((s1 - RING_SPREAD).abs() < 1e-4 && a1.abs() < 1e-4);
        let (sm, am) = ring_at(0.5);
        assert!(sm > 0.0 && sm < RING_SPREAD && am > 0.0 && am < RING_ALPHA);
    }

    #[test]
    fn a_chart_morphs_to_its_new_values_and_grows_new_bars_from_zero() {
        let mut m = Morph::at(&[1.0, 2.0]);
        assert_eq!(m.shown(0.0), vec![1.0, 2.0]);
        m.retarget(&[3.0, 2.0, 4.0], 100.0, spec::CHART);
        assert_eq!(m.shown(100.0), vec![1.0, 2.0, 0.0]);
        let mid = m.shown(250.0);
        assert!(mid[0] > 1.0 && mid[0] < 3.0 && mid[2] > 0.0 && mid[2] < 4.0);
        assert_eq!(m.shown(1000.0), vec![3.0, 2.0, 4.0]);
        // Retargeting mid-way continues from what is on screen.
        m.retarget(&[0.0], 250.0, spec::CHART);
        assert_eq!(m.shown(250.0), mid);
        assert_eq!(m.shown(10_000.0), vec![0.0, 0.0, 0.0]);
    }

    #[test]
    fn the_loop_is_throttled_below_the_display_rate() {
        assert!(LOOP_FPS <= 30.0);
        assert!(lerp(0.0, 10.0, 0.5) == 5.0 && lerp(0.0, 10.0, 2.0) == 10.0);
    }
}
