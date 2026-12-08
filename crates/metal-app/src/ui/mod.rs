//! The design system in code (design/redesign/spec/system.md): colour tokens and the library
//! theme mapping, Lucide icons, status glyphs and the components the screens are built from.
//!
//! Start with `theme::tokens(cx)` for colours, `icons::icon(name, size, colour)` for icons,
//! `glyph::glyph(status, size, cx)` for status shapes, and the component modules for the rest:
//!
//! - `components`: buttons, tags, cards, list rows, segmented control, tabs, notice, confirmation,
//!   empty state, live figure, bars, resize gutter.
//! - `forms`: text field and area, checkbox, switch, stepper, select, menus, field row.
//! - `layout`: area-screen scaffold (list, detail, aside, narrow rule), pane header, header tabs and actions.
//! - `data`: diff view, key-value list, table, "by whom / when" line.
//! - `charts`: bar, stacked bar, line / area and horizontal bar charts.
//! - `feedback`: modal over the centre, unsaved and changed-on-disk strips, notice stack and log.
//!
//! `METAL_GALLERY=1` opens a window that shows all of it (see `gallery`). The group modules are
//! re-exported here, so `crate::ui::Switch` and `crate::ui::forms::Switch` are the same item;
//! `components` is not (its names are imported as `ui::components::*`).

pub mod charts;
pub mod components;
pub mod data;
pub mod feedback;
pub mod forms;
pub mod gallery;
pub mod glyph;
pub mod icons;
pub mod layout;
pub mod motion;
pub mod theme;

pub use charts::*;
pub use data::*;
pub use feedback::*;
pub use forms::*;
pub use layout::*;
