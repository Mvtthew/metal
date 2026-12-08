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
