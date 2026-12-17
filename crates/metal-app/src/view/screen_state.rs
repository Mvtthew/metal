//! What the screens of one window remember between frames and that `AppView` has no field for: the
//! open Settings tab, the Needs-you tab, the zoom and the selection of the graph. It is kept in a
//! global, one entry per window (by the entity id of its `AppView`), so a second project window has
//! its own.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::graph::GraphView;
use super::memory::FilterBox;
use super::screenshots::{CompareMode, ScreenshotFilter, ViewMode};
use super::settings::SettingsTab;

/// The memory of one window's screens.
#[derive(Default)]
pub struct ScreenState {
    /// The tab of the Settings screen.
    pub settings_tab: SettingsTab,
    /// The Needs-you screen shows its Resolved tab.
    pub needs_resolved: bool,
    /// Zoom, pan and selection of the run graph.
    pub graph: GraphView,
    /// The size of the viewport of the graph, in pt, written while painting (for "zoom to fit").
    pub graph_viewport: Rc<Cell<(f32, f32)>>,
    /// The timeline's "Filter by agent or text" box, made when the timeline is first drawn.
    /// The status tab of the Screenshots screen.
    pub screenshots_filter: ScreenshotFilter,
    /// The task whose Skip design button was clicked once and waits for its second click.
    pub designs_skip_armed: Option<u64>,
    /// The Screenshots detail shows the image at its real size.
    pub screenshots_actual: bool,
    /// Single image, reference next to it, or before / after.
    pub screenshots_mode: ViewMode,
    /// How before / after is drawn.
    pub screenshots_compare: CompareMode,
    /// Left edge and width of the slider box in window pt, written while painting.
    pub screenshots_slider_box: Rc<Cell<(f32, f32)>>,
    /// "Mark regions" is on.
    pub screenshots_mark: bool,
    /// Left, top, width and height of the image in window pt, written while painting.
    pub screenshots_image_box: Rc<Cell<(f32, f32, f32, f32)>>,
    /// A rectangle being dragged: start and current pointer position in window pt.
    pub screenshots_drag: Rc<Cell<Option<((f32, f32), (f32, f32))>>>,
    pub timeline_query: Option<Entity<FilterBox>>,
}

#[derive(Default)]
struct Store(HashMap<EntityId, ScreenState>);

impl Global for Store {}

/// Runs `f` on the state of the window that `cx` belongs to.
pub fn with<T: 'static, R>(cx: &mut Context<T>, f: impl FnOnce(&mut ScreenState) -> R) -> R {
    let id = cx.entity_id();
    f(cx.default_global::<Store>().0.entry(id).or_default())
}
