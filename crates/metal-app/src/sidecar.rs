//! Starts the sidecar process and moves protocol lines between it and the UI thread.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;

use metal_protocol as proto;

/// What stands in for the sidecar in demo mode: gets each request and returns the lines the sidecar
/// would print for it (the response and the events).
pub type DemoHandler = Box<dyn FnMut(u64, proto::Command) -> Vec<String>>;

pub struct Sidecar {
    // The process exits by itself when its stdin closes, which happens when this is dropped (the
    // sender below goes, then the writer thread, which owns stdin). `Drop` reaps it.
    child: Option<Child>,
    tx: mpsc::Sender<String>,
    next_id: u64,
    /// Demo mode: no process; the handler answers and its lines go into the stream the view reads.
    demo: Option<(async_channel::Sender<String>, DemoHandler)>,
}

impl Sidecar {
    /// Returns the handle and the stream of lines the sidecar prints.
    pub fn start() -> Result<(Self, async_channel::Receiver<String>), String> {
        let bun = find_bun().ok_or("could not find the `bun` executable (set METAL_BUN to its path)")?;
        let script = sidecar_script();
        if !script.exists() {
            return Err(format!("sidecar not found at {}", script.display()));
        }
        let mut child = Command::new(&bun)
            .arg(&script)
            // The app's version (Cargo.toml, `[workspace.package]`) is the only one: the sidecar reports it, it does not state its own.
            .env("METAL_VERSION", env!("CARGO_PKG_VERSION"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("could not start {}: {e}", bun.display()))?;
        let stdout = child.stdout.take().expect("stdout is piped");
        let mut stdin = child.stdin.take().expect("stdin is piped");

        let (line_tx, line_rx) = async_channel::unbounded::<String>();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if line_tx.send_blocking(line).is_err() {
                    break;
                }
            }
        });

        // Writes happen on their own thread so a UI handler never blocks on the pipe.
        // Dropping the sender ends this thread, which closes stdin and lets the sidecar exit.
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            for line in rx {
                if writeln!(stdin, "{line}").and_then(|_| stdin.flush()).is_err() {
                    break;
                }
            }
        });

        Ok((Self { child: Some(child), tx, next_id: 1, demo: None }, line_rx))
    }

    /// A sidecar that is none: the handler `make` builds answers every request. It gets the sender of the
    /// stream the view reads, so a reply can arrive over time, as events do. Used by `METAL_DEMO=1`.
    pub fn demo(make: impl FnOnce(async_channel::Sender<String>) -> DemoHandler) -> (Self, async_channel::Receiver<String>) {
        let (line_tx, line_rx) = async_channel::unbounded::<String>();
        let (tx, _) = mpsc::channel::<String>();
        let handler = make(line_tx.clone());
        (Self { child: None, tx, next_id: 1, demo: Some((line_tx, handler)) }, line_rx)
    }

    pub fn send(&mut self, command: proto::Command) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        if let Some((lines, handler)) = self.demo.as_mut() {
            for line in handler(id, command) {
                let _ = lines.try_send(line);
            }
            return id;
        }
        let _ = self.tx.send(proto::request_line(id, command));
        id
    }
}

impl Drop for Sidecar {
    fn drop(&mut self) {
        // Closing the window drops this. The sidecar sees its stdin close once `tx` goes (right after
        // this runs), saves its agents as interrupted and exits; wait for it off the UI thread so it
        // does not stay a zombie for the life of the app.
        if let Some(mut child) = self.child.take() {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}

fn sidecar_script() -> PathBuf {
    match std::env::var_os("METAL_SIDECAR") {
        Some(path) => PathBuf::from(path),
        // Development layout: the sidecar lives next to the crates in the repository.
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sidecar/src/main.ts"),
    }
}

fn find_bun() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("METAL_BUN") {
        return Some(PathBuf::from(path));
    }
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    // An app started from Finder has a minimal PATH, so also look where bun is usually installed.
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(Path::new(&home).join(".bun/bin"));
    }
    dirs.push("/opt/homebrew/bin".into());
    dirs.push("/usr/local/bin".into());
    dirs.into_iter().map(|d| d.join("bun")).find(|p| p.is_file())
}
