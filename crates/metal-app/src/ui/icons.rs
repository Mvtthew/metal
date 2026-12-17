//! The Lucide icons of the design (system.md section 6; 89 at first, more since) and the asset source that serves them.
//!
//! The SVG files live in `assets/icons/` at the repository root and are compiled into the binary
//! with `include_str!`, so they load the same from `cargo run` and from the .app bundle. Draw one
//! with [`icon`].

use std::borrow::Cow;

use gpui_kit::*;

/// Stroke width of the bundled files, used at 16 pt and below.
const STROKE: &str = r#"stroke-width="1.75""#;
/// Stroke width at 24 pt and above (system.md 3.6).
const STROKE_LARGE: &str = r#"stroke-width="1.5""#;
/// Icons at this size and above use the thinner stroke.
const LARGE_FROM: f32 = 24.0;

/// Every icon: its Lucide name and the SVG markup of its file under `assets/icons/`.
const ICONS: &[(&str, &str)] = &[
    ("bot", include_str!("../../../../assets/icons/bot.svg")),
    ("inbox", include_str!("../../../../assets/icons/inbox.svg")),
    ("square-kanban", include_str!("../../../../assets/icons/square-kanban.svg")),
    ("book-open", include_str!("../../../../assets/icons/book-open.svg")),
    ("image", include_str!("../../../../assets/icons/image.svg")),
    ("git-branch", include_str!("../../../../assets/icons/git-branch.svg")),
    ("workflow", include_str!("../../../../assets/icons/workflow.svg")),
    ("chart-column", include_str!("../../../../assets/icons/chart-column.svg")),
    ("users", include_str!("../../../../assets/icons/users.svg")),
    ("plug", include_str!("../../../../assets/icons/plug.svg")),
    ("sliders-horizontal", include_str!("../../../../assets/icons/sliders-horizontal.svg")),
    ("search", include_str!("../../../../assets/icons/search.svg")),
    ("network", include_str!("../../../../assets/icons/network.svg")),
    ("chart-gantt", include_str!("../../../../assets/icons/chart-gantt.svg")),
    ("pause", include_str!("../../../../assets/icons/pause.svg")),
    ("play", include_str!("../../../../assets/icons/play.svg")),
    ("circle-stop", include_str!("../../../../assets/icons/circle-stop.svg")),
    ("circle-slash", include_str!("../../../../assets/icons/circle-slash.svg")),
    ("shield-alert", include_str!("../../../../assets/icons/shield-alert.svg")),
    ("message-circle-question", include_str!("../../../../assets/icons/message-circle-question.svg")),
    ("unplug", include_str!("../../../../assets/icons/unplug.svg")),
    ("door-open", include_str!("../../../../assets/icons/door-open.svg")),
    ("shield-check", include_str!("../../../../assets/icons/shield-check.svg")),
    ("panel-left", include_str!("../../../../assets/icons/panel-left.svg")),
    ("panel-right", include_str!("../../../../assets/icons/panel-right.svg")),
    ("panel-bottom", include_str!("../../../../assets/icons/panel-bottom.svg")),
    ("arrow-up", include_str!("../../../../assets/icons/arrow-up.svg")),
    ("x", include_str!("../../../../assets/icons/x.svg")),
    ("check", include_str!("../../../../assets/icons/check.svg")),
    ("plus", include_str!("../../../../assets/icons/plus.svg")),
    ("minus", include_str!("../../../../assets/icons/minus.svg")),
    ("chevron-down", include_str!("../../../../assets/icons/chevron-down.svg")),
    ("chevron-right", include_str!("../../../../assets/icons/chevron-right.svg")),
    ("chevron-left", include_str!("../../../../assets/icons/chevron-left.svg")),
    ("arrow-left", include_str!("../../../../assets/icons/arrow-left.svg")),
    ("scan", include_str!("../../../../assets/icons/scan.svg")),
    ("maximize-2", include_str!("../../../../assets/icons/maximize-2.svg")),
    ("file", include_str!("../../../../assets/icons/file.svg")),
    ("file-text", include_str!("../../../../assets/icons/file-text.svg")),
    ("sticky-note", include_str!("../../../../assets/icons/sticky-note.svg")),
    ("package", include_str!("../../../../assets/icons/package.svg")),
    ("history", include_str!("../../../../assets/icons/history.svg")),
    ("clock", include_str!("../../../../assets/icons/clock.svg")),
    ("trash-2", include_str!("../../../../assets/icons/trash-2.svg")),
    ("square-pen", include_str!("../../../../assets/icons/square-pen.svg")),
    ("copy", include_str!("../../../../assets/icons/copy.svg")),
    ("ellipsis", include_str!("../../../../assets/icons/ellipsis.svg")),
    ("grip-vertical", include_str!("../../../../assets/icons/grip-vertical.svg")),
    ("git-merge", include_str!("../../../../assets/icons/git-merge.svg")),
    ("git-commit-horizontal", include_str!("../../../../assets/icons/git-commit-horizontal.svg")),
    ("upload", include_str!("../../../../assets/icons/upload.svg")),
    ("download", include_str!("../../../../assets/icons/download.svg")),
    ("git-pull-request", include_str!("../../../../assets/icons/git-pull-request.svg")),
    ("folder-open", include_str!("../../../../assets/icons/folder-open.svg")),
    ("key-round", include_str!("../../../../assets/icons/key-round.svg")),
    ("globe", include_str!("../../../../assets/icons/globe.svg")),
    ("terminal", include_str!("../../../../assets/icons/terminal.svg")),
    ("refresh-cw", include_str!("../../../../assets/icons/refresh-cw.svg")),
    ("circle-alert", include_str!("../../../../assets/icons/circle-alert.svg")),
    ("triangle-alert", include_str!("../../../../assets/icons/triangle-alert.svg")),
    ("info", include_str!("../../../../assets/icons/info.svg")),
    ("bell", include_str!("../../../../assets/icons/bell.svg")),
    ("gauge", include_str!("../../../../assets/icons/gauge.svg")),
    ("coins", include_str!("../../../../assets/icons/coins.svg")),
    ("diff", include_str!("../../../../assets/icons/diff.svg")),
    ("layers", include_str!("../../../../assets/icons/layers.svg")),
    ("repeat", include_str!("../../../../assets/icons/repeat.svg")),
    ("eye", include_str!("../../../../assets/icons/eye.svg")),
    ("lock", include_str!("../../../../assets/icons/lock.svg")),
    ("zap", include_str!("../../../../assets/icons/zap.svg")),
    ("filter", include_str!("../../../../assets/icons/filter.svg")),
    ("undo-2", include_str!("../../../../assets/icons/undo-2.svg")),
    ("move", include_str!("../../../../assets/icons/move.svg")),
    ("command", include_str!("../../../../assets/icons/command.svg")),
    ("scroll", include_str!("../../../../assets/icons/scroll.svg")),
    ("mountain", include_str!("../../../../assets/icons/mountain.svg")),
    ("feather", include_str!("../../../../assets/icons/feather.svg")),
    ("circle-dot", include_str!("../../../../assets/icons/circle-dot.svg")),
    ("signal-low", include_str!("../../../../assets/icons/signal-low.svg")),
    ("signal-medium", include_str!("../../../../assets/icons/signal-medium.svg")),
    ("signal-high", include_str!("../../../../assets/icons/signal-high.svg")),
    ("signal", include_str!("../../../../assets/icons/signal.svg")),
    ("flame", include_str!("../../../../assets/icons/flame.svg")),
    ("user", include_str!("../../../../assets/icons/user.svg")),
    ("briefcase", include_str!("../../../../assets/icons/briefcase.svg")),
    ("folder", include_str!("../../../../assets/icons/folder.svg")),
    ("git-fork", include_str!("../../../../assets/icons/git-fork.svg")),
    ("ban", include_str!("../../../../assets/icons/ban.svg")),
    ("contrast", include_str!("../../../../assets/icons/contrast.svg")),
    ("circle-help", include_str!("../../../../assets/icons/circle-help.svg")),
    ("paperclip", include_str!("../../../../assets/icons/paperclip.svg")),
    ("arrow-down", include_str!("../../../../assets/icons/arrow-down.svg")),
    ("check-check", include_str!("../../../../assets/icons/check-check.svg")),
    ("code-xml", include_str!("../../../../assets/icons/code-xml.svg")),
    ("palette", include_str!("../../../../assets/icons/palette.svg")),
    ("compass", include_str!("../../../../assets/icons/compass.svg")),
    ("map", include_str!("../../../../assets/icons/map.svg")),
    ("flask-conical", include_str!("../../../../assets/icons/flask-conical.svg")),
    ("crown", include_str!("../../../../assets/icons/crown.svg")),
    ("app-window", include_str!("../../../../assets/icons/app-window.svg")),
    ("wrench", include_str!("../../../../assets/icons/wrench.svg")),
    ("bug", include_str!("../../../../assets/icons/bug.svg")),
    ("rocket", include_str!("../../../../assets/icons/rocket.svg")),
    ("brain", include_str!("../../../../assets/icons/brain.svg")),
    ("shield", include_str!("../../../../assets/icons/shield.svg")),
    ("database", include_str!("../../../../assets/icons/database.svg")),
    ("hammer", include_str!("../../../../assets/icons/hammer.svg")),
    ("telescope", include_str!("../../../../assets/icons/telescope.svg")),
    ("pen-tool", include_str!("../../../../assets/icons/pen-tool.svg")),
];

/// The icons a role can pick, in the order of the picker.
pub const ROLE_ICONS: &[&str] = &[
    "code-xml", "palette", "compass", "map", "flask-conical", "crown", "app-window", "wrench", "bug", "rocket", "brain", "shield", "database", "hammer", "telescope", "pen-tool", "bot",
    "user", "users", "eye", "globe", "terminal", "search", "zap", "feather", "briefcase", "git-branch", "file-text",
];

/// The icon of a role that sets none.
pub const DEFAULT_ROLE_ICON: &str = "user";

/// The bundled icon called `name`, with a `'static` name.
pub fn static_icon_name(name: &str) -> Option<&'static str> {
    icon_names().find(|n| *n == name)
}

/// The icon of the role called `role`: its own if it is a bundled one, else the default.
pub fn role_icon(roles: &[metal_protocol::RoleSummary], role: &str) -> &'static str {
    roles.iter().find(|r| r.name == role).and_then(|r| r.icon.as_deref()).and_then(static_icon_name).unwrap_or(DEFAULT_ROLE_ICON)
}

/// The Lucide names of all bundled icons, in the order of the design's icon sheet.
pub fn icon_names() -> impl Iterator<Item = &'static str> {
    ICONS.iter().map(|(name, _)| *name)
}

/// The SVG markup of a bundled icon by its Lucide name.
pub fn icon_svg(name: &str) -> Option<&'static str> {
    ICONS.iter().find(|(n, _)| *n == name).map(|(_, svg)| *svg)
}

/// Draws the Lucide icon `name` (for example `"bot"`) at `size` pt in `color`. Stroke is 1.75, and
/// 1.5 from 24 pt up. An unknown name draws nothing.
pub fn icon(name: &str, size: f32, color: Hsla) -> Svg {
    let path = if size >= LARGE_FROM { format!("icons/{name}@large.svg") } else { format!("icons/{name}.svg") };
    svg().path(SharedString::from(path)).flex_none().w(px(size)).h(px(size)).text_color(color)
}

/// The app's asset source: its own icons first (`icons/<name>.svg`, and `icons/<name>@large.svg`
/// with the thinner stroke), then the widget library's bundled ones, which its own widgets use.
/// Register it with `application().with_assets(AppAssets)`.
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(name) = path.strip_prefix("icons/") {
            if let Some(stem) = name.strip_suffix("@large.svg") {
                if let Some(svg) = icon_svg(stem) {
                    return Ok(Some(Cow::Owned(svg.replace(STROKE, STROKE_LARGE).into_bytes())));
                }
            } else if let Some(svg) = name.strip_suffix(".svg").and_then(icon_svg) {
                return Ok(Some(Cow::Borrowed(svg.as_bytes())));
            }
        }
        assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut all = assets::Assets.list(path)?;
        all.extend(icon_names().map(|n| SharedString::from(format!("icons/{n}.svg"))).filter(|p| p.starts_with(path)));
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::{AppAssets, STROKE, STROKE_LARGE, icon_names, icon_svg};
    use gpui_kit::AssetSource as _;
    use std::collections::HashSet;

    /// The names the design's icon sheet lists (system.md section 6).
    #[test]
    fn there_are_distinct_icons_each_with_a_file() {
        let names: Vec<_> = icon_names().collect();
        assert!(names.len() >= 89);
        assert_eq!(names.iter().collect::<HashSet<_>>().len(), names.len());
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons");
        for name in &names {
            let file = dir.join(format!("{name}.svg"));
            assert!(file.is_file(), "{} is missing", file.display());
            assert!(icon_svg(name).unwrap().contains("<svg"), "{name} is not an SVG");
        }
        let on_disk = std::fs::read_dir(&dir).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "svg")).count();
        assert_eq!(on_disk, names.len(), "assets/icons holds a file that is not in the table");
    }

    #[test]
    fn every_role_icon_is_bundled() {
        for name in super::ROLE_ICONS {
            assert!(icon_svg(name).is_some(), "{name} is not in ICONS");
        }
    }

    #[test]
    fn a_role_icon_resolves_with_a_fallback() {
        use super::{DEFAULT_ROLE_ICON, role_icon};
        let mut a = metal_protocol::RoleSummary::default();
        a.name = "a".into();
        a.icon = Some("rocket".into());
        let mut b = metal_protocol::RoleSummary::default();
        b.name = "b".into();
        let mut c = metal_protocol::RoleSummary::default();
        c.name = "c".into();
        c.icon = Some("no-such-icon".into());
        let roles = [a, b, c];
        assert_eq!(role_icon(&roles, "a"), "rocket");
        assert_eq!(role_icon(&roles, "b"), DEFAULT_ROLE_ICON);
        assert_eq!(role_icon(&roles, "c"), DEFAULT_ROLE_ICON);
        assert_eq!(role_icon(&roles, "zzz"), DEFAULT_ROLE_ICON);
    }

    #[test]
    fn the_asset_source_serves_both_strokes_and_falls_back_to_the_library() {
        let a = AppAssets;
        let small = a.load("icons/bot.svg").unwrap().unwrap();
        assert!(std::str::from_utf8(&small).unwrap().contains(STROKE));
        let large = a.load("icons/bot@large.svg").unwrap().unwrap();
        assert!(std::str::from_utf8(&large).unwrap().contains(STROKE_LARGE));
        // An icon only the library bundles (its widgets draw it).
        assert!(a.load("icons/chevron-down.svg").unwrap().is_some());
    }
}
