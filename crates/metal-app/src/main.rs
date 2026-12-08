//! Metal: windows onto trees of Claude Code agents. All agent logic lives in the sidecar; this
//! process draws what the sidecars report and sends them the user's commands. Every project
//! window has its own sidecar.

mod demo;
mod demo_chat;
mod demo_git;
mod demo_server;
mod demo_usage;
mod notify;
mod project_status;
mod recent;
mod resume_time;
mod sidecar;
mod ui;
mod view;
mod welcome;
mod windows;

use gpui_kit::*;

fn main() {
    // Every argument that is a folder opens a window.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let startup = windows::plan_startup(&args, notify::in_bundle(), std::env::current_dir().ok().as_deref());
    for skipped in &startup.skipped {
        eprintln!("metal: {skipped} is not a folder; skipped");
    }

    application().with_assets(ui::icons::AppAssets).run(move |cx| {
        // Must run before any gpui-component element is built. It selects the light theme,
        // so the system appearance is applied right after.
        init(cx);
        cx.set_app_identity(notify::APP_ID, notify::APP_NAME);
        // METAL_APPEARANCE=light|dark forces that appearance and stops following the system.
        if let Some(mode) = view::parse_appearance(std::env::var("METAL_APPEARANCE").ok().as_deref()) {
            cx.set_global(view::AppearanceOverride(mode));
        }
        // Reduce motion: the system setting (read by the library) and METAL_REDUCE_MOTION.
        ui::motion::init(cx);
        view::sync_appearance(None, cx);
        windows::init(cx);

        // METAL_GALLERY=1 shows the design system instead of any project window.
        if ui::gallery::requested() {
            ui::gallery::open(cx);
            cx.activate(true);
            return;
        }

        // METAL_WELCOME=1 shows the welcome window alone, on sample projects that cannot be opened.
        if windows::welcome_preview() {
            windows::open_welcome(cx);
            cx.activate(true);
            return;
        }

        // METAL_DEMO=1 opens the sample project, with no sidecar, instead of any folder.
        if demo::enabled() {
            windows::open_demo(cx);
            cx.activate(true);
            return;
        }

        for folder in &startup.folders {
            windows::open_project(folder, cx);
        }
        if startup.welcome {
            windows::open_welcome(cx);
        }

        // A click on a notification brings the window of its project forward and opens what it is
        // about. The tag starts with the project's key. Registering the handler starts the
        // notification centre, which exists only for an app bundle.
        if notify::in_bundle() {
            cx.on_system_notification_response(move |response, cx| {
                cx.activate(true);
                let Some((key, tag)) = notify::split_tag(&response.tag) else { return };
                let Some((window, view)) = cx.global::<windows::OpenProjects>().by_key(key).map(|p| (p.window, p.view.clone())) else { return };
                let tag = tag.to_string();
                let _ = window.update(cx, |_, window, cx| {
                    window.activate_window();
                    if let Some(view) = view.upgrade() {
                        view.update(cx, |view, cx| view.open_notification(&tag, window, cx));
                    }
                });
            });
        }
        cx.activate(true);
    });
}
