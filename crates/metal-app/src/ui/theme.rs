//! The colour tokens of the design (system.md section 1) for dark and light, and their mapping
//! onto the widget library's theme.
//!
//! Render code reads [`tokens`]. Library widgets read the library theme, which [`apply`] fills
//! from the same tokens, so both always agree.

use std::sync::LazyLock;

use gpui_kit::component::{ActiveTheme as _, Theme, ThemeColor};
use gpui_kit::*;

use super::glyph::Status;

/// A solid colour from `0xRRGGBB`.
fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// A colour from `0xRRGGBB` with an alpha.
fn ca(hex: u32, alpha: f32) -> Hsla {
    c(hex).opacity(alpha)
}

/// Every colour of the design for one appearance. Same names in dark and light.
///
/// The first block is the named token sheet; the second the status and chart colours; the third
/// the derived colours the screens use that the sheet has no name for (tints, borders, text on
/// a fill).
#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    /// Window background and the centre area.
    pub bg: Hsla,
    /// Sidebar, run panel and run strip.
    pub side: Hsla,
    /// Surface 1: cards, inputs, menus, dialogs.
    pub s1: Hsla,
    /// Raised surface: hover, code chip, secondary button, key cap, tag.
    pub s2: Hsla,
    /// Selected segment, tracks of bars and meters, switch off track.
    pub s3: Hsla,
    /// Hairline borders (cards, panels, dividers).
    pub line: Hsla,
    /// Strong borders (buttons, menus, dialogs, key caps, tags).
    pub line2: Hsla,
    /// Input borders.
    pub inp: Hsla,
    /// Primary text.
    pub tx: Hsla,
    /// Secondary text.
    pub tx2: Hsla,
    /// Muted text and icons at rest.
    pub mu: Hsla,
    /// Faint text: times, counts, eyebrow labels.
    pub fa: Hsla,
    /// Accent: links, focus, primary fill, selected tab underline.
    pub ac: Hsla,
    /// Text and icons on an accent fill.
    pub ac_on: Hsla,
    /// Your messages, info notices, info tag fill, focus ring fill on inputs.
    pub ac_tint: Hsla,
    /// Selected row, highlighted menu item.
    pub sel: Hsla,
    /// Needs you: fill.
    pub amb: Hsla,
    /// Needs you: text and icons on the page.
    pub amb_tx: Hsla,
    /// Needs-you card ground.
    pub amb_card: Hsla,
    /// Destructive and error.
    pub red: Hsla,
    /// Lines added.
    pub add: Hsla,
    /// Lines removed.
    pub dele: Hsla,
    /// Paused account.
    pub vio: Hsla,

    /// Status colours in the order of [`Status::ALL`].
    status: [Hsla; Status::ALL.len()],
    /// Chart series 1 to 6, in a fixed order.
    pub chart: [Hsla; 6],

    /// Code block fill.
    pub code_bg: Hsla,
    /// Text and icons on `ac_tint` (info tag, info notice, your name in a bubble).
    pub ac_text: Hsla,
    /// Border of info tags and notices.
    pub ac_line: Hsla,
    /// Text on an amber fill; the same in both appearances.
    pub on_amb: Hsla,
    /// Text on the solid red confirm button.
    pub on_red: Hsla,
    /// Needs-you tint (sidebar card, tag, notice).
    pub amb_tint: Hsla,
    /// Needs-you border.
    pub amb_line: Hsla,
    /// Tint of a destructive button, invalid tag, error notice.
    pub red_tint: Hsla,
    /// Border of the same.
    pub red_line: Hsla,
    /// Tint of a paused tag or notice.
    pub vio_tint: Hsla,
    /// Border of the same.
    pub vio_line: Hsla,
    /// Tint of a success tag or notice.
    pub add_tint: Hsla,
    /// Border of the same. The design draws it as invisible as the fill; this is visible.
    pub add_line: Hsla,
    /// Background of a removed diff row.
    pub dele_tint: Hsla,
    /// Halo around the running glyph.
    pub halo: Hsla,
    /// Overlay behind dialogs and the palette.
    pub overlay: Hsla,
}

static DARK: LazyLock<Tokens> = LazyLock::new(Tokens::build_dark);
static LIGHT: LazyLock<Tokens> = LazyLock::new(Tokens::build_light);

impl Tokens {
    /// The tokens of one appearance.
    pub fn for_mode(dark: bool) -> &'static Tokens {
        if dark { &DARK } else { &LIGHT }
    }

    /// The colour of a status (the glyph and its word).
    pub fn status(&self, status: Status) -> Hsla {
        self.status[status.index()]
    }

    /// Every named colour with its name, for the gallery and the tests.
    pub fn named(&self) -> Vec<(&'static str, Hsla)> {
        vec![
            ("bg", self.bg), ("side", self.side), ("s1", self.s1), ("s2", self.s2), ("s3", self.s3),
            ("line", self.line), ("line2", self.line2), ("inp", self.inp),
            ("tx", self.tx), ("tx2", self.tx2), ("mu", self.mu), ("fa", self.fa),
            ("ac", self.ac), ("acOn", self.ac_on), ("acTint", self.ac_tint), ("sel", self.sel),
            ("amb", self.amb), ("ambTx", self.amb_tx), ("ambCard", self.amb_card),
            ("red", self.red), ("add", self.add), ("dele", self.dele), ("vio", self.vio),
            ("codeBg", self.code_bg), ("acText", self.ac_text), ("acLine", self.ac_line),
            ("onAmb", self.on_amb), ("onRed", self.on_red),
            ("ambTint", self.amb_tint), ("ambLine", self.amb_line),
            ("redTint", self.red_tint), ("redLine", self.red_line),
            ("vioTint", self.vio_tint), ("vioLine", self.vio_line),
            ("addTint", self.add_tint), ("addLine", self.add_line), ("deleTint", self.dele_tint),
            ("halo", self.halo), ("overlay", self.overlay),
        ]
    }

    fn build_dark() -> Self {
        Self {
            bg: c(0x16151A), side: c(0x111015), s1: c(0x1D1C22), s2: c(0x25242B), s3: c(0x2E2C36),
            line: c(0x26242D), line2: c(0x34313D), inp: c(0x2C2A33),
            tx: c(0xECEAF0), tx2: c(0xD6D3DE), mu: c(0xA6A2B0), fa: c(0x8C8897),
            ac: c(0xA5B4FC), ac_on: c(0x14162B), ac_tint: c(0x2A2B45), sel: c(0x34365A),
            amb: c(0xFBBF24), amb_tx: c(0xFBBF24), amb_card: c(0x1F1C16),
            red: c(0xF87171), add: c(0x4ADE80), dele: c(0xF87171), vio: c(0xA78BFA),
            status: [
                c(0x8B95A5), c(0xFB923C), c(0x4ADE80), c(0x4ADE80), c(0x94A3B8), c(0xFBBF24),
                c(0xA78BFA), c(0xF472B6), c(0x7FB9A0), c(0xF87171), c(0x64748B), c(0x8C8897), c(0x8C8897),
            ],
            chart: [c(0x338CED), c(0xE76624), c(0x00A888), c(0xD28E05), c(0xE24D8B), c(0x9887EF)],
            code_bg: c(0x141317), ac_text: c(0xB9BEEA), ac_line: ca(0xA5B4FC, 0.5),
            on_amb: c(0x1A1300), on_red: c(0xFFFFFF),
            amb_tint: ca(0xFBBF24, 0.07), amb_line: ca(0xFBBF24, 0.55),
            red_tint: ca(0xF87171, 0.08), red_line: ca(0xF87171, 0.45),
            vio_tint: ca(0xA78BFA, 0.08), vio_line: ca(0xA78BFA, 0.45),
            add_tint: ca(0x4ADE80, 0.09), add_line: ca(0x4ADE80, 0.45), dele_tint: ca(0xF87171, 0.09),
            halo: ca(0x4ADE80, 0.22), overlay: ca(0x08070A, 0.6),
        }
    }

    fn build_light() -> Self {
        Self {
            bg: c(0xF7F6F9), side: c(0xEEECF2), s1: c(0xFFFFFF), s2: c(0xF3F1F6), s3: c(0xE8E5EF),
            line: c(0xE4E1EA), line2: c(0xD5D1DD), inp: c(0xD2CEDB),
            tx: c(0x1B1A21), tx2: c(0x2E2C36), mu: c(0x5C5869), fa: c(0x6B6777),
            ac: c(0x4F5BD5), ac_on: c(0xFFFFFF), ac_tint: c(0xE7E9FC), sel: c(0xDCE0FB),
            amb: c(0xF59E0B), amb_tx: c(0xA15C07), amb_card: c(0xFFF8EA),
            red: c(0xC42B2B), add: c(0x15803D), dele: c(0xB91C1C), vio: c(0x6D28D9),
            status: [
                c(0x6B7280), c(0xEA580C), c(0x16A34A), c(0x16A34A), c(0x64748B), c(0xD97706),
                c(0x7C3AED), c(0xDB2777), c(0x0F766E), c(0xDC2626), c(0x475569), c(0x6B6777), c(0x6B6777),
            ],
            chart: [c(0x257DE0), c(0xF47230), c(0x00B894), c(0xF2A600), c(0xEE7FAC), c(0x6A4CE2)],
            code_bg: c(0xF4F2F7), ac_text: c(0x3D47B3), ac_line: ca(0x4F5BD5, 0.35),
            on_amb: c(0x1A1300), on_red: c(0xFFFFFF),
            amb_tint: ca(0xF59E0B, 0.10), amb_line: ca(0xD97706, 0.55),
            red_tint: ca(0xDC2626, 0.06), red_line: ca(0xDC2626, 0.40),
            vio_tint: ca(0x6D28D9, 0.06), vio_line: ca(0x6D28D9, 0.35),
            add_tint: ca(0x16A34A, 0.09), add_line: ca(0x16A34A, 0.40), dele_tint: ca(0xB91C1C, 0.08),
            halo: ca(0x16A34A, 0.20), overlay: ca(0x08070A, 0.6),
        }
    }
}

/// The tokens of the current appearance. Call from any render function.
pub fn tokens(cx: &App) -> &'static Tokens {
    Tokens::for_mode(cx.theme().is_dark())
}

/// A colour a little darker (or lighter in dark mode) than `color`: the hover and pressed fills.
fn step(color: Hsla, dark: bool, amount: f32) -> Hsla {
    let mut out = color;
    out.l = if dark { (color.l + amount).min(1.0) } else { (color.l - amount).max(0.0) };
    out
}

/// Writes the tokens onto a library colour set: background, foreground, border, accent, primary,
/// secondary, muted, danger, warning, success, sidebar, list, title bar and the buttons.
pub fn map_colors(theme: &mut ThemeColor, t: &Tokens, dark: bool) {
    theme.background = t.bg;
    theme.foreground = t.tx;
    theme.border = t.line;
    theme.input = t.inp;
    theme.ring = t.ac;
    theme.caret = t.ac;
    theme.selection = t.ac.opacity(0.3);
    theme.link = t.ac;
    theme.link_hover = step(t.ac, dark, 0.06);
    theme.link_active = step(t.ac, dark, 0.1);
    // `accent` is the hover background of menu and list items; the design highlights them with `sel`.
    theme.accent = t.sel;
    theme.accent_foreground = t.tx;
    theme.popover = t.s1;
    theme.popover_foreground = t.tx;
    theme.overlay = t.overlay;
    theme.window_border = t.line;

    theme.primary = t.ac;
    theme.primary_foreground = t.ac_on;
    theme.primary_hover = step(t.ac, dark, -0.04);
    theme.primary_active = step(t.ac, dark, -0.08);
    theme.secondary = t.s2;
    theme.secondary_foreground = t.tx;
    theme.secondary_hover = step(t.s2, dark, 0.03);
    theme.secondary_active = step(t.s2, dark, 0.05);
    theme.muted = t.s2;
    theme.muted_foreground = t.mu;
    theme.danger = t.red;
    theme.danger_foreground = t.on_red;
    theme.danger_hover = step(t.red, dark, -0.04);
    theme.danger_active = step(t.red, dark, -0.08);
    theme.warning = t.amb;
    theme.warning_foreground = t.on_amb;
    theme.warning_hover = step(t.amb, dark, -0.04);
    theme.warning_active = step(t.amb, dark, -0.08);
    theme.success = t.add;
    theme.success_foreground = if dark { t.ac_on } else { t.on_red };
    theme.success_hover = step(t.add, dark, -0.04);
    theme.success_active = step(t.add, dark, -0.08);
    theme.info = t.ac;
    theme.info_foreground = t.ac_on;
    theme.info_hover = theme.primary_hover;
    theme.info_active = theme.primary_active;

    // Buttons read their own tokens, not the colours above.
    theme.button = t.s2;
    theme.button_foreground = t.tx;
    theme.button_hover = theme.secondary_hover;
    theme.button_active = theme.secondary_active;
    theme.button_primary = theme.primary;
    theme.button_primary_foreground = theme.primary_foreground;
    theme.button_primary_hover = theme.primary_hover;
    theme.button_primary_active = theme.primary_active;
    theme.button_secondary = theme.secondary;
    theme.button_secondary_foreground = theme.secondary_foreground;
    theme.button_secondary_hover = theme.secondary_hover;
    theme.button_secondary_active = theme.secondary_active;
    theme.button_danger = theme.danger;
    theme.button_danger_foreground = theme.danger_foreground;
    theme.button_danger_hover = theme.danger_hover;
    theme.button_danger_active = theme.danger_active;
    theme.button_warning = theme.warning;
    theme.button_warning_foreground = theme.warning_foreground;
    theme.button_warning_hover = theme.warning_hover;
    theme.button_warning_active = theme.warning_active;
    theme.button_success = theme.success;
    theme.button_success_foreground = theme.success_foreground;
    theme.button_success_hover = theme.success_hover;
    theme.button_success_active = theme.success_active;
    theme.button_info = theme.info;
    theme.button_info_foreground = theme.info_foreground;
    theme.button_info_hover = theme.info_hover;
    theme.button_info_active = theme.info_active;

    theme.sidebar = t.side;
    theme.sidebar_foreground = t.tx2;
    theme.sidebar_border = t.line;
    theme.sidebar_accent = t.sel;
    theme.sidebar_accent_foreground = t.tx;
    theme.sidebar_primary = t.ac;
    theme.sidebar_primary_foreground = t.ac_on;

    theme.list = t.bg;
    theme.list_even = t.bg;
    theme.list_head = t.s1;
    theme.list_hover = t.s2;
    theme.list_active = t.sel;
    theme.list_active_border = t.ac;
    theme.table = t.bg;
    theme.table_even = t.bg;
    theme.table_head = t.s2;
    theme.table_head_foreground = t.mu;
    theme.table_hover = t.s2;
    theme.table_active = t.sel;
    theme.table_active_border = t.ac;
    theme.table_row_border = t.line;
    theme.table_foot = t.s2;
    theme.table_foot_foreground = t.mu;

    theme.title_bar = t.bg;
    theme.title_bar_border = t.line;
    theme.status_bar = t.side;
    theme.status_bar_border = t.line;

    theme.tab = t.bg;
    theme.tab_active = t.s3;
    theme.tab_active_foreground = t.tx;
    theme.tab_foreground = t.mu;
    theme.tab_bar = t.s1;
    theme.tab_bar_segmented = t.s1;

    theme.progress_bar = t.ac;
    theme.slider_bar = t.ac;
    theme.slider_thumb = t.ac;
    theme.switch = t.s3;
    theme.switch_thumb = t.mu;
    theme.scrollbar = gpui_kit::hsla(0., 0., 0., 0.);
    theme.scrollbar_thumb = t.mu.opacity(0.45);
    theme.scrollbar_thumb_hover = t.mu.opacity(0.7);
    theme.skeleton = t.s2;
    theme.drag_border = t.ac;
    theme.drop_target = t.ac_tint;
    theme.group_box = t.s1;
    theme.group_box_foreground = t.tx;
    theme.accordion = t.s1;
    theme.description_list_label = t.s2;
    theme.description_list_label_foreground = t.mu;

    theme.chart_1 = t.chart[0];
    theme.chart_2 = t.chart[1];
    theme.chart_3 = t.chart[2];
    theme.chart_4 = t.chart[3];
    theme.chart_5 = t.chart[4];
    theme.chart_bullish = t.add;
    theme.chart_bearish = t.dele;
    theme.chart_grid = t.line;
    theme.red = t.red;
    theme.green = t.add;
    theme.blue = t.ac;
    theme.yellow = t.amb;
    theme.magenta = t.status(Status::Interrupted);
    theme.cyan = t.status(Status::Done);
}

/// Maps the tokens of the current appearance onto the library theme (colours and radii). Call
/// after every appearance change, after the library has loaded its own theme for the mode.
pub fn apply(cx: &mut App) {
    Theme::update(cx, |theme| {
        let dark = theme.is_dark();
        let t = Tokens::for_mode(dark);
        map_colors(&mut theme.colors, t, dark);
        theme.radius = px(7.);
        theme.radius_lg = px(14.);
    });
}

#[cfg(test)]
mod tests {
    use super::{Tokens, c, map_colors};
    use crate::ui::glyph::Status;
    use gpui_kit::component::Theme;

    #[test]
    fn every_token_is_set_in_both_appearances() {
        for dark in [true, false] {
            let t = Tokens::for_mode(dark);
            for (name, color) in t.named() {
                assert!(color.a > 0.0, "{name} is transparent (dark: {dark})");
            }
            for status in Status::ALL {
                assert!(t.status(status).a > 0.0, "{status:?} has no colour");
            }
            for (i, color) in t.chart.iter().enumerate() {
                assert!(color.a > 0.0, "chart slot {} is empty", i + 1);
            }
        }
    }

    #[test]
    fn dark_and_light_differ_where_the_sheet_says_so() {
        let (d, l) = (Tokens::for_mode(true), Tokens::for_mode(false));
        for ((name, a), (_, b)) in d.named().into_iter().zip(l.named()) {
            if name != "onAmb" && name != "onRed" && name != "overlay" {
                assert_ne!(a, b, "{name} is the same in dark and light");
            }
        }
        assert_eq!(d.bg, c(0x16151A));
        assert_eq!(l.bg, c(0xF7F6F9));
        assert_eq!(d.status(Status::Done), c(0x7FB9A0));
        assert_eq!(l.status(Status::Error), c(0xDC2626));
    }

    #[test]
    fn mapping_reaches_the_library_theme() {
        for dark in [true, false] {
            let t = Tokens::for_mode(dark);
            let mut theme = Theme::default();
            map_colors(&mut theme.colors, t, dark);
            assert_eq!(theme.background, t.bg);
            assert_eq!(theme.foreground, t.tx);
            assert_eq!(theme.primary, t.ac);
            assert_eq!(theme.sidebar, t.side);
            assert_eq!(theme.danger, t.red);
            assert_eq!(theme.list_active, t.sel);
            assert_eq!(theme.button_primary, t.ac);
        }
    }
}
