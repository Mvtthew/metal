//! Recent projects: `recent.json` in the config folder, a JSON array of absolute folder paths,
//! newest first. This is the one file the app writes itself. Every failure is reported on stderr
//! and otherwise ignored.

use std::path::{Path, PathBuf};

/// How many projects are kept.
pub const MAX: usize = 10;

/// `METAL_CONFIG_DIR`, or `~/.config/metal`.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("METAL_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(|home| Path::new(&home).join(".config/metal"))
}

fn file_in(dir: &Path) -> PathBuf {
    dir.join("recent.json")
}

/// The canonical form of a folder path, or `None` when it is not an existing folder.
pub fn canonical_folder(path: &str) -> Option<String> {
    let canonical = Path::new(path).canonicalize().ok()?;
    canonical.is_dir().then(|| canonical.to_string_lossy().into_owned())
}

/// The recent projects in `dir`, newest first. Paths whose folder is gone are dropped, and so are
/// repeats of one folder. A missing, unreadable or broken file reads as an empty list.
pub fn load(dir: &Path) -> Vec<String> {
    let file = file_in(dir);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                eprintln!("metal: could not read {}: {error}", file.display());
            }
            return Vec::new();
        }
    };
    let Ok(paths) = serde_json::from_str::<Vec<String>>(&text) else {
        eprintln!("metal: {} is not a JSON array of paths; ignoring it", file.display());
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for path in paths {
        if let Some(canonical) = canonical_folder(&path) {
            if !out.contains(&canonical) {
                out.push(canonical);
            }
        }
    }
    out.truncate(MAX);
    out
}

/// `list` with `path` moved (or put) in front and the list cut to [`MAX`]. `path` is compared as
/// given, so pass canonical paths.
pub fn with_front(mut list: Vec<String>, path: &str) -> Vec<String> {
    list.retain(|p| p != path);
    list.insert(0, path.to_string());
    list.truncate(MAX);
    list
}

/// Writes `list` to `dir`, creating the folder when needed.
fn save(dir: &Path, list: &[String]) {
    let result = std::fs::create_dir_all(dir).and_then(|_| {
        let text = serde_json::to_string_pretty(list).map_err(std::io::Error::other)?;
        std::fs::write(file_in(dir), text + "\n")
    });
    if let Err(error) = result {
        eprintln!("metal: could not write {}: {error}", file_in(dir).display());
    }
}

/// Puts `path` in front of the list kept in `dir` and returns the new list. A path that is not an
/// existing folder is not recorded.
pub fn record(dir: &Path, path: &str) -> Vec<String> {
    let list = load(dir);
    let Some(canonical) = canonical_folder(path) else { return list };
    let list = with_front(list, &canonical);
    save(dir, &list);
    list
}

#[cfg(test)]
mod tests {
    use super::{MAX, load, record, with_front};
    use std::path::{Path, PathBuf};

    /// A fresh folder under the system temp folder, removed on drop.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("metal-recent-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir.canonicalize().unwrap())
        }

        fn folder(&self, name: &str) -> String {
            let dir = self.0.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            dir.to_string_lossy().into_owned()
        }

        fn config(&self) -> PathBuf {
            self.0.join("config/metal")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn newest_first_and_a_reopened_path_moves_to_the_front() {
        let s = Scratch::new("order");
        let (a, b, c) = (s.folder("a"), s.folder("b"), s.folder("c"));
        record(&s.config(), &a);
        record(&s.config(), &b);
        assert_eq!(record(&s.config(), &c), vec![c.clone(), b.clone(), a.clone()]);
        assert_eq!(record(&s.config(), &a), vec![a.clone(), c.clone(), b.clone()]);
        assert_eq!(load(&s.config()), vec![a, c, b]);
    }

    #[test]
    fn the_list_is_capped() {
        let s = Scratch::new("cap");
        let folders: Vec<String> = (0..MAX + 3).map(|i| s.folder(&format!("p{i}"))).collect();
        for folder in &folders {
            record(&s.config(), folder);
        }
        let list = load(&s.config());
        assert_eq!(list.len(), MAX);
        assert_eq!(list[0], folders[MAX + 2]);
        assert_eq!(list[MAX - 1], folders[3]);
    }

    #[test]
    fn one_folder_under_two_spellings_is_listed_once() {
        let s = Scratch::new("dedupe");
        let a = s.folder("a");
        let b = s.folder("b");
        let dotted = format!("{a}/../a");
        let linked = s.0.join("link");
        std::os::unix::fs::symlink(&a, &linked).unwrap();
        record(&s.config(), &a);
        record(&s.config(), &b);
        let list = record(&s.config(), &dotted);
        assert_eq!(list, vec![a.clone(), b.clone()]);
        assert_eq!(record(&s.config(), &linked.to_string_lossy()), vec![a, b]);
    }

    #[test]
    fn missing_folders_are_dropped_when_read() {
        let s = Scratch::new("missing");
        let (a, b) = (s.folder("a"), s.folder("b"));
        record(&s.config(), &a);
        record(&s.config(), &b);
        std::fs::remove_dir(&b).unwrap();
        assert_eq!(load(&s.config()), vec![a.clone()]);
        // A file is not a folder either.
        let file = s.0.join("file");
        std::fs::write(&file, "x").unwrap();
        std::fs::write(s.config().join("recent.json"), format!("[{:?}, {:?}]", file.to_string_lossy(), a)).unwrap();
        assert_eq!(load(&s.config()), vec![a]);
    }

    #[test]
    fn a_path_that_is_not_a_folder_is_not_recorded() {
        let s = Scratch::new("notafolder");
        let a = s.folder("a");
        record(&s.config(), &a);
        assert_eq!(record(&s.config(), &s.0.join("nope").to_string_lossy()), vec![a.clone()]);
        assert_eq!(load(&s.config()), vec![a]);
    }

    #[test]
    fn broken_json_is_an_empty_list_and_is_replaced_on_the_next_write() {
        let s = Scratch::new("broken");
        let a = s.folder("a");
        std::fs::create_dir_all(s.config()).unwrap();
        let file = s.config().join("recent.json");
        for broken in ["", "not json", "{\"a\": 1}", "[1, 2]", "[\"/x\""] {
            std::fs::write(&file, broken).unwrap();
            assert!(load(&s.config()).is_empty(), "{broken:?}");
        }
        assert_eq!(record(&s.config(), &a), vec![a.clone()]);
        assert_eq!(load(&s.config()), vec![a]);
    }

    #[test]
    fn a_missing_file_or_folder_is_an_empty_list_and_the_folder_is_created_on_write() {
        let s = Scratch::new("none");
        assert!(load(&s.config()).is_empty());
        assert!(load(Path::new("/nonexistent/metal/dir")).is_empty());
        let a = s.folder("a");
        record(&s.config(), &a);
        assert!(s.config().join("recent.json").is_file());
    }

    #[test]
    fn a_write_that_fails_is_ignored() {
        let s = Scratch::new("readonly");
        let a = s.folder("a");
        // The "config folder" is a file, so it cannot be created.
        let blocker = s.0.join("blocker");
        std::fs::write(&blocker, "x").unwrap();
        assert_eq!(record(&blocker.join("metal"), &a), vec![a]);
    }

    #[test]
    fn with_front_works_on_plain_lists() {
        let list = vec!["/a".to_string(), "/b".to_string()];
        assert_eq!(with_front(list.clone(), "/b"), vec!["/b", "/a"]);
        assert_eq!(with_front(list, "/c"), vec!["/c", "/a", "/b"]);
        let long: Vec<String> = (0..MAX).map(|i| format!("/p{i}")).collect();
        let cut = with_front(long, "/new");
        assert_eq!(cut.len(), MAX);
        assert_eq!(cut[0], "/new");
        assert_eq!(cut[MAX - 1], format!("/p{}", MAX - 2));
    }
}
