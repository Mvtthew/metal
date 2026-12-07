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

use crate::notify;
use crate::recent;
use crate::view::AppView;
use crate::welcome::Welcome;

actions!(metal, [Quit, OpenProject, CloseWindow]);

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

/// The last component of a path, which names a project.
pub fn folder_name(path: &str) -> String {
    path.rsplit('/').find(|s| !s.is_empty()).unwrap_or("No project").to_string()
}

/// The menu bar: the application menu and File.
pub fn build_menus(recent_projects: &[String]) -> Vec<Menu> {
    let mut recent_items: Vec<MenuItem> = recent_projects
        .iter()
        .map(|path| MenuItem::action(folder_name(path), OpenRecent { path: path.clone() }))
        .collect();
    if recent_items.is_empty() {
        recent_items.push(MenuItem::action("No Recent Projects", OpenProject).disabled(true));
    }
    vec![
        Menu::new("Metal").items([MenuItem::action("Quit Metal", Quit)]),
        Menu::new("File").items([
            MenuItem::action("Open Project\u{2026}", OpenProject),
            MenuItem::submenu(Menu::new("Open Recent").items(recent_items)),
            MenuItem::separator(),
            MenuItem::action("Close Window", CloseWindow),
        ]),
    ]
}

/// Registers the actions, the key bindings, the menus and the bookkeeping of closed windows.
pub fn init(cx: &mut App) {
    cx.set_global(OpenProjects::default());
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &OpenProject, cx| pick_project(cx));
    cx.on_action(|action: &OpenRecent, cx| open_project(&action.path, cx));
    cx.on_action(|_: &CloseWindow, cx| close_active_window(cx));
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-o", OpenProject, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
    ]);
    refresh_menus(cx);
    // The last window closing quits. The sidecar of a closed project window ends with its view.
    cx.on_window_closed(|cx, id| {
        cx.update_global::<OpenProjects, _>(|open, _| open.closed(id));
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
}

/// Rebuilds the menu bar from the recent projects on disk.
pub fn refresh_menus(cx: &mut App) {
    let list = recent::config_dir().map(|dir| recent::load(&dir)).unwrap_or_default();
    cx.set_menus(build_menus(&list));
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
    let bounds = Bounds::centered(None, size(px(520.), px(420.)), cx);
    let mut titlebar = TitleBar::window_options().titlebar;
    if let Some(titlebar) = titlebar.as_mut() {
        titlebar.title = Some("Metal".into());
    }
    let options = WindowOptions { titlebar, window_bounds: Some(WindowBounds::Windowed(bounds)), ..TitleBar::window_options() };
    let list = recent::config_dir().map(|dir| recent::load(&dir)).unwrap_or_default();
    match open_window(options, cx, move |window, cx| cx.new(|cx| Welcome::new(list, window, cx))) {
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
    fn the_menus_list_the_recent_projects() {
        let menus = build_menus(&[]);
        assert_eq!(menus.len(), 2);
        assert_eq!(&*menus[0].name, "Metal");
        assert_eq!(&*menus[1].name, "File");
        let menus = build_menus(&["/a/one".into(), "/b/two".into()]);
        let file = &menus[1];
        let recent = file.items.iter().find_map(|item| match item {
            gpui_kit::MenuItem::Submenu(menu) => Some(menu),
            _ => None,
        });
        assert_eq!(recent.map(|m| m.items.len()), Some(2));
    }
}
