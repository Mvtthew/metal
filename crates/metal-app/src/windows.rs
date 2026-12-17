//! The windows of the app: one project window per folder, each with its own `AppView` and its own
//! sidecar, and the welcome window. The list of open project windows is an app global.
//!
//! Limits are kept by the sidecar, so they are per window: `max_concurrent` and the pause of an
//! account are not shared. Two windows on one account each have their own cap and their own pause state.
//!
//! A project window ends its sidecar when it closes: the window owns the `AppView`, the view owns
//! the `Sidecar`, and dropping that closes the sidecar's stdin, which makes it save its agents as
//! interrupted and exit. Nothing else holds the view strongly; this registry keeps a weak handle.

use std::path::Path;

use gpui_kit::component::TitleBar;
use gpui_kit::*;

use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};

use crate::notify;
use crate::recent;
use crate::view::AppView;
use crate::view::shell::{self, Route, ShellCmd};
use crate::welcome::Welcome;

actions!(metal, [Quit, OpenProject, CloseWindow, HideApp, MinimizeWindow, ZoomWindow, ToggleFullScreen]);

/// The keys the app itself binds (not the shell of a project window), as GPUI writes them, with what
/// they do. The list of shortcuts (⌘/) and the palette read them from here.
pub const APP_KEYS: [(&str, &str); 5] = [
    ("cmd-o", "Open Project\u{2026}"),
    ("cmd-w", "Close window"),
    ("cmd-q", "Quit (agents are interrupted and can resume)"),
    ("cmd-m", "Minimise"),
    ("ctrl-cmd-f", "Full screen"),
];
pub const OPEN_PROJECT_KEY: &str = "cmd-o";
pub const CLOSE_WINDOW_KEY: &str = "cmd-w";

/// A command of the project window: going somewhere, panels, agents, editing. Bound to the keys of
/// `shell::bindings` and offered in the menus.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = metal, no_json)]
pub struct ShellAction(pub ShellCmd);

/// Opens one of the recent projects from the menu.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = metal, no_json)]
pub struct OpenRecent {
    pub path: String,
}

/// An open project window.
pub struct ProjectWindow {
    /// Canonical path of the project folder.
    pub path: String,
    /// The key its notification tags start with.
    pub key: String,
    pub window: AnyWindowHandle,
    pub view: WeakEntity<AppView>,
}

/// Every open project window, and the welcome window when it is open.
#[derive(Default)]
pub struct OpenProjects {
    projects: Vec<ProjectWindow>,
    welcome: Option<AnyWindowHandle>,
}

impl Global for OpenProjects {}

impl OpenProjects {
    /// How many project windows are open (the welcome window does not count).
    pub fn project_count(&self) -> usize {
        self.projects.len()
    }

    pub fn by_path(&self, path: &str) -> Option<&ProjectWindow> {
        self.projects.iter().find(|p| p.path == path)
    }

    pub fn by_key(&self, key: &str) -> Option<&ProjectWindow> {
        self.projects.iter().find(|p| p.key == key)
    }

    fn closed(&mut self, id: WindowId) {
        self.projects.retain(|p| p.window.window_id() != id);
        if self.welcome.is_some_and(|w| w.window_id() == id) {
            self.welcome = None;
        }
    }
}

/// What to open at start-up.
#[derive(Debug, PartialEq, Eq)]
pub struct Startup {
    /// Canonical paths, in the order given, each once.
    pub folders: Vec<String>,
    /// Arguments that are not existing folders.
    pub skipped: Vec<String>,
    /// True when the welcome window opens instead of a project.
    pub welcome: bool,
}

/// Every argument that is a folder opens a window. Without a usable argument the welcome window
/// opens from an app bundle, and the working folder otherwise.
pub fn plan_startup(args: &[String], in_bundle: bool, cwd: Option<&Path>) -> Startup {
    let mut folders: Vec<String> = Vec::new();
    let mut skipped = Vec::new();
    for arg in args {
        match recent::canonical_folder(arg) {
            Some(path) if folders.contains(&path) => drop(path),
            Some(path) => folders.push(path),
            None => skipped.push(arg.clone()),
        }
    }
    if folders.is_empty() && !in_bundle {
        folders.extend(cwd.and_then(|cwd| recent::canonical_folder(&cwd.to_string_lossy())));
    }
    let welcome = folders.is_empty();
    Startup { folders, skipped, welcome }
}

/// Width and height of the welcome window (screens.md 3.33).
pub const WELCOME_SIZE: (f32, f32) = (860., 560.);

/// The last component of a path, which names a project.
pub fn folder_name(path: &str) -> String {
    path.rsplit('/').find(|s| !s.is_empty()).unwrap_or("No project").to_string()
}

/// An item of the menu bar for a command of the shell.
fn command_item(name: &str, cmd: ShellCmd) -> MenuItem {
    MenuItem::action(name.to_string(), ShellAction(cmd))
}

/// The menu bar (system.md section 8.2), for the commands the app has: Metal, File, Edit, View,
/// Go, Agent and Window. `open_windows` are the paths of the open project windows.
pub fn build_menus(recent_projects: &[String], open_windows: &[String]) -> Vec<Menu> {
    let mut recent_items: Vec<MenuItem> = recent_projects
        .iter()
        .map(|path| MenuItem::action(folder_name(path), OpenRecent { path: path.clone() }))
        .collect();
    if recent_items.is_empty() {
        recent_items.push(MenuItem::action("No Recent Projects", OpenProject).disabled(true));
    }
    let mut go: Vec<MenuItem> = Route::GO.iter().map(|route| command_item(route.title(), ShellCmd::Go(*route))).collect();
    go.push(MenuItem::separator());
    go.push(command_item("Back", ShellCmd::Back));
    go.push(command_item("Forward", ShellCmd::Forward));
    go.push(MenuItem::separator());
    go.push(command_item("Search", ShellCmd::Palette));
    let mut window_items = vec![MenuItem::action("Minimize", MinimizeWindow), MenuItem::action("Zoom", ZoomWindow)];
    if !open_windows.is_empty() {
        window_items.push(MenuItem::separator());
        window_items.extend(open_windows.iter().map(|path| MenuItem::action(folder_name(path), OpenRecent { path: path.clone() })));
    }
    vec![
        Menu::new("Metal").items([
            command_item("Settings\u{2026}", ShellCmd::Go(Route::Settings)),
            MenuItem::separator(),
            MenuItem::action("Hide Metal", HideApp),
            MenuItem::separator(),
            MenuItem::action("Quit Metal", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("Open Project\u{2026}", OpenProject),
            MenuItem::submenu(Menu::new("Open Recent").items(recent_items)),
            MenuItem::separator(),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("View").items([
            command_item("Sidebar", ShellCmd::ToggleSidebar),
            command_item("Run Panel", ShellCmd::ToggleRunPanel),
            MenuItem::separator(),
            command_item("Graph", ShellCmd::Go(Route::Graph)),
            command_item("Timeline", ShellCmd::Go(Route::Timeline)),
            MenuItem::separator(),
            command_item("Zoom In", ShellCmd::GraphZoomIn),
            command_item("Zoom Out", ShellCmd::GraphZoomOut),
            command_item("Zoom to Fit", ShellCmd::GraphFit),
            MenuItem::separator(),
            MenuItem::action("Enter Full Screen", ToggleFullScreen),
        ]),
        Menu::new("Go").items(go),
        Menu::new("Agent").items([
            command_item("Pause or Resume", ShellCmd::PauseResume),
            command_item("Interrupt", ShellCmd::Interrupt),
            command_item("Stop\u{2026}", ShellCmd::Stop),
            MenuItem::separator(),
            command_item("Message Master\u{2026}", ShellCmd::FocusMaster),
            command_item("New Session", ShellCmd::NewSession),
        ]),
        Menu::new("Window").items(window_items),
        Menu::new("Help").items([command_item("Keyboard Shortcuts", ShellCmd::Shortcuts)]),
    ]
}

/// Registers the actions, the key bindings, the menus and the bookkeeping of closed windows.
pub fn init(cx: &mut App) {
    cx.set_global(OpenProjects::default());
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &OpenProject, cx| pick_project(cx));
    cx.on_action(|action: &OpenRecent, cx| open_project(&action.path, cx));
    cx.on_action(|_: &CloseWindow, cx| close_active_window(cx));
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &MinimizeWindow, cx| with_active_window(cx, |window| window.minimize_window()));
    cx.on_action(|_: &ZoomWindow, cx| with_active_window(cx, |window| window.zoom_window()));
    cx.on_action(|_: &ToggleFullScreen, cx| with_active_window(cx, |window| window.toggle_fullscreen()));
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new(OPEN_PROJECT_KEY, OpenProject, None),
        KeyBinding::new(CLOSE_WINDOW_KEY, CloseWindow, None),
        KeyBinding::new("cmd-m", MinimizeWindow, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
    ]);
    cx.bind_keys(shell::bindings().into_iter().map(|(keys, cmd)| KeyBinding::new(keys, ShellAction(cmd), None)));
    refresh_menus(cx);
    // The last window closing quits. The sidecar of a closed project window ends with its view.
    cx.on_window_closed(|cx, id| {
        cx.update_global::<OpenProjects, _>(|open, _| open.closed(id));
        refresh_menus(cx);
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
}

/// Rebuilds the menu bar from the recent projects on disk.
pub fn refresh_menus(cx: &mut App) {
    let list = if welcome_preview() { PREVIEW_RECENT.iter().map(|p| p.to_string()).collect() } else { recent::config_dir().map(|dir| recent::load(&dir)).unwrap_or_default() };
    let open: Vec<String> = cx.global::<OpenProjects>().projects.iter().map(|p| p.path.clone()).collect();
    cx.set_menus(build_menus(&list, &open));
}

/// Runs `f` on the window in front, once the current update is over.
fn with_active_window(cx: &mut App, f: impl FnOnce(&mut Window) + 'static) {
    let Some(handle) = cx.active_window() else { return };
    cx.defer(move |cx| {
        let _ = handle.update(cx, |_, window, _| f(window));
    });
}

/// Shows the system folder picker and opens what it returns.
pub fn pick_project(cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Open".into()) });
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(paths))) = picked.await {
            cx.update(|cx| {
                for path in paths {
                    open_project(&path.to_string_lossy(), cx);
                }
            });
        }
    })
    .detach();
}

/// Closes the window in front.
fn close_active_window(cx: &mut App) {
    let Some(handle) = cx.active_window() else { return };
    // The action may run inside an update of that very window.
    cx.defer(move |cx| {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    });
}

/// Opens `path` in a window of its own, or brings the window it already has to the front. The
/// welcome window closes when a project opens.
pub fn open_project(path: &str, cx: &mut App) {
    if welcome_preview() {
        eprintln!("metal: METAL_WELCOME=1 only shows the welcome window; {path} was not opened");
        return;
    }
    let Some(canonical) = recent::canonical_folder(path) else {
        eprintln!("metal: {path} is not a folder");
        return;
    };
    if let Some(existing) = cx.global::<OpenProjects>().by_path(&canonical).map(|p| p.window) {
        cx.activate(true);
        cx.defer(move |cx| {
            let _ = existing.update(cx, |_, window, _| window.activate_window());
        });
    } else if let Err(error) = open_project_window(&canonical, cx) {
        eprintln!("metal: could not open a window for {canonical}: {error}");
        return;
    }
    if let Some(dir) = recent::config_dir() {
        recent::record(&dir, &canonical);
    }
    refresh_menus(cx);
    close_welcome(cx);
}

/// `METAL_WELCOME=1`: the welcome window alone, with a fixed list of sample projects, so it can be
/// looked at without a real project. No project can be opened from it.
pub fn welcome_preview() -> bool {
    std::env::var("METAL_WELCOME").is_ok_and(|v| v == "1")
}

/// The recent projects the preview shows.
pub(crate) const PREVIEW_RECENT: [&str; 5] = ["/Users/demo/code/harbor", "/Users/demo/code/tidepool", "/Users/demo/code/metal", "/Users/demo/dotfiles", "/Users/demo/notes/rfc-limits"];

/// `METAL_DEMO=1`: a project window on the sample project, without a sidecar and without a folder.
pub fn open_demo(cx: &mut App) {
    if let Err(error) = open_project_window(crate::demo::PROJECT, cx) {
        eprintln!("metal: could not open the demo window: {error}");
    }
}

fn open_project_window(canonical: &str, cx: &mut App) -> Result<(), String> {
    let name = folder_name(canonical);
    let bounds = cascaded(size(px(1360.), px(860.)), cx.global::<OpenProjects>().project_count(), cx);
    // The title is not drawn (the title bar is transparent) but names the window in
    // Mission Control and the Window menu.
    let mut titlebar = TitleBar::window_options().titlebar;
    if let Some(titlebar) = titlebar.as_mut() {
        titlebar.title = Some(name.into());
    }
    let options = WindowOptions {
        titlebar,
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(1000.), px(600.))),
        ..TitleBar::window_options()
    };
    let project = canonical.to_string();
    let (window, view) = open_window(options, cx, move |window, cx| cx.new(|cx| AppView::new(project, window, cx))).map_err(|e| e.to_string())?;
    let entry = ProjectWindow { path: canonical.to_string(), key: notify::project_key(canonical), window, view: view.downgrade() };
    cx.update_global::<OpenProjects, _>(|open, _| open.projects.push(entry));
    cx.activate(true);
    Ok(())
}

/// Centered bounds, moved down and right a little for each window already open.
fn cascaded(window_size: Size<Pixels>, open: usize, cx: &App) -> Bounds<Pixels> {
    let mut bounds = Bounds::centered(None, window_size, cx);
    let step = px(28.) * (open % 6) as f32;
    bounds.origin += point(step, step);
    bounds
}

/// Opens the welcome window, or brings it forward when it is open.
pub fn open_welcome(cx: &mut App) {
    if let Some(existing) = cx.global::<OpenProjects>().welcome {
        cx.defer(move |cx| {
            let _ = existing.update(cx, |_, window, _| window.activate_window());
        });
        return;
    }
    let bounds = Bounds::centered(None, size(px(WELCOME_SIZE.0), px(WELCOME_SIZE.1)), cx);
    let mut titlebar = TitleBar::window_options().titlebar;
    if let Some(titlebar) = titlebar.as_mut() {
        titlebar.title = Some("Metal".into());
    }
    let options = WindowOptions { titlebar, window_bounds: Some(WindowBounds::Windowed(bounds)), ..TitleBar::window_options() };
    let list = if welcome_preview() { PREVIEW_RECENT.iter().map(|p| p.to_string()).collect() } else { recent::config_dir().map(|dir| recent::load(&dir)).unwrap_or_default() };
    let sample = welcome_preview().then(|| crate::demo::welcome_statuses(crate::resume_time::now_epoch()));
    match open_window(options, cx, move |window, cx| cx.new(|cx| Welcome::new(list, sample, window, cx))) {
        Ok((window, _)) => {
            cx.update_global::<OpenProjects, _>(|open, _| open.welcome = Some(window));
            cx.activate(true);
        }
        Err(error) => eprintln!("metal: could not open the welcome window: {error}"),
    }
}

fn close_welcome(cx: &mut App) {
    if let Some(welcome) = cx.global::<OpenProjects>().welcome {
        cx.defer(move |cx| {
            let _ = welcome.update(cx, |_, window, _| window.remove_window());
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{build_menus, folder_name, plan_startup};
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("metal-windows-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    fn s(path: &std::path::Path) -> String {
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn every_folder_argument_opens_a_window() {
        let root = scratch("args");
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let plan = plan_startup(&[s(&a), s(&b)], false, None);
        assert_eq!(plan.folders, vec![s(&a), s(&b)]);
        assert!(plan.skipped.is_empty() && !plan.welcome);
        // The same folder twice, spelled two ways, opens once.
        let plan = plan_startup(&[s(&a), format!("{}/../a", s(&a)), s(&b)], true, None);
        assert_eq!(plan.folders, vec![s(&a), s(&b)]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn arguments_that_are_not_folders_are_skipped() {
        let root = scratch("skip");
        let a = root.join("a");
        std::fs::create_dir_all(&a).unwrap();
        let file = root.join("file");
        std::fs::write(&file, "x").unwrap();
        let missing = s(&root.join("missing"));
        let plan = plan_startup(&[missing.clone(), s(&file), s(&a)], false, None);
        assert_eq!(plan.folders, vec![s(&a)]);
        assert_eq!(plan.skipped, vec![missing, s(&file)]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn without_a_usable_argument_a_bundle_shows_the_welcome_window_and_a_terminal_opens_the_working_folder() {
        let root = scratch("none");
        let missing = s(&root.join("missing"));
        let bundle = plan_startup(&[missing.clone()], true, Some(&root));
        assert!(bundle.welcome && bundle.folders.is_empty());
        assert_eq!(bundle.skipped, vec![missing.clone()]);
        let terminal = plan_startup(&[missing], false, Some(&root));
        assert_eq!(terminal.folders, vec![s(&root)]);
        assert!(!terminal.welcome);
        assert!(plan_startup(&[], true, Some(&root)).welcome);
        assert_eq!(plan_startup(&[], false, Some(&root)).folders, vec![s(&root)]);
        assert!(plan_startup(&[], false, None).welcome);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn folder_names() {
        assert_eq!(folder_name("/Users/me/api"), "api");
        assert_eq!(folder_name("/Users/me/api/"), "api");
        assert_eq!(folder_name("/"), "No project");
    }

    #[test]
    fn the_menus_follow_the_menu_bar_of_the_design() {
        let menus = build_menus(&[], &[]);
        let names: Vec<&str> = menus.iter().map(|m| &*m.name).collect();
        assert_eq!(names, ["Metal", "File", "Edit", "View", "Go", "Agent", "Window", "Help"]);
        let item_names = |menu: &gpui_kit::Menu| -> Vec<String> {
            menu.items
                .iter()
                .filter_map(|item| match item {
                    gpui_kit::MenuItem::Action { name, .. } => Some(name.to_string()),
                    _ => None,
                })
                .collect()
        };
        // Go lists every place in order, then Back and Forward.
        assert_eq!(
            item_names(&menus[4]),
            ["Master", "Needs you", "Tasks", "Notes & artifacts", "Designs", "Screenshots", "Code", "Workflows", "Usage", "Roles", "Tool servers", "Settings", "Back", "Forward", "Search"]
        );
        assert_eq!(item_names(&menus[7]), ["Keyboard Shortcuts"]);
        assert_eq!(item_names(&menus[5]), ["Pause or Resume", "Interrupt", "Stop\u{2026}", "Message Master\u{2026}", "New Session"]);
        assert_eq!(item_names(&menus[3]), ["Sidebar", "Run Panel", "Graph", "Timeline", "Zoom In", "Zoom Out", "Zoom to Fit", "Enter Full Screen"]);
    }

    #[test]
    fn the_menus_list_the_recent_projects_and_the_open_windows() {
        let menus = build_menus(&["/a/one".into(), "/b/two".into()], &["/a/one".into()]);
        let file = &menus[1];
        let recent = file.items.iter().find_map(|item| match item {
            gpui_kit::MenuItem::Submenu(menu) => Some(menu),
            _ => None,
        });
        assert_eq!(recent.map(|m| m.items.len()), Some(2));
        // The Window menu has one item per open project after Minimize and Zoom.
        let window = menus.iter().find(|m| &*m.name == "Window").unwrap();
        assert_eq!(&*window.name, "Window");
        assert_eq!(window.items.len(), 2 + 1 + 1);
        assert_eq!(build_menus(&[], &[]).iter().find(|m| &*m.name == "Window").unwrap().items.len(), 2);
    }
}
