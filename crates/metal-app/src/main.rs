//! Metal: a window onto a tree of Claude Code agents. All agent logic lives in the sidecar;
//! this process draws what the sidecar reports and sends it the user's commands.

mod notify;
mod resume_time;
mod sidecar;
mod view;

use gpui_kit::component::TitleBar;
use gpui_kit::*;

actions!(metal, [Quit]);

fn main() {
    // The project is the folder given on the command line, or the current folder.
    let project = std::env::args()
        .nth(1)
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .and_then(|p| p.canonicalize().ok())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| ".".into());

    application().with_assets(assets::Assets).run(move |cx| {
        // Must run before any gpui-component element is built. It selects the light theme,
        // so the system appearance is applied right after.
        init(cx);
        cx.set_app_identity(notify::APP_ID, notify::APP_NAME);
        // METAL_APPEARANCE=light|dark forces that appearance and stops following the system.
        if let Some(mode) = view::parse_appearance(std::env::var("METAL_APPEARANCE").ok().as_deref()) {
            cx.set_global(view::AppearanceOverride(mode));
        }
        view::sync_appearance(None, cx);

        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.set_menus(vec![Menu::new("Metal").items([MenuItem::action("Quit Metal", Quit)])]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1360.), px(860.)), cx);
        // The title is not drawn (the title bar is transparent) but names the window in
        // Mission Control and the Window menu.
        let mut titlebar = TitleBar::window_options().titlebar;
        if let Some(titlebar) = titlebar.as_mut() {
            titlebar.title = Some("Metal".into());
        }
        let options = WindowOptions {
            titlebar,
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(1000.), px(600.))),
            ..TitleBar::window_options()
        };
        let (window, view) =
            open_window(options, cx, move |window, cx| cx.new(|cx| view::AppView::new(project, window, cx))).expect("failed to open window");
        // A click on a notification brings the window forward and opens what it is about. Registering the
        // handler starts the notification centre, which exists only for an app bundle.
        if notify::in_bundle() {
            cx.on_system_notification_response(move |response, cx| {
                cx.activate(true);
                let _ = window.update(cx, |_, window, cx| {
                    window.activate_window();
                    view.update(cx, |view, cx| view.open_notification(&response.tag, window, cx));
                });
            });
        }
        cx.activate(true);
    });
}
