//! What the welcome window knows of a project without running it (round3.md part 5): the file
//! `<project>/.metal/status.json`, which the project's sidecar keeps, read with `std::fs`. This file
//! reads it and turns it into the words of a row: `22:06 · run #7 · work paused`.
//!
//! The app writes nothing here. A missing file falls back to the age of `.metal/state.db`; a file of
//! another version or one that cannot be read counts as missing; a file whose window is marked open
//! but has not been touched for 90 seconds is read as a window that is closed (the sidecar died).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::view::shell::{names_list, time_label};

/// The version of the file this app reads.
pub const VERSION: u32 = 1;
/// A window marked open whose file is older than this is treated as closed: three missed heartbeats.
pub const STALE_AFTER: i64 = 90;

/// What the run of the project was doing at the last write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    #[default]
    Idle,
    Running,
    NeedsYou,
    Paused,
    Interrupted,
}

/// The run that was current.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RunStatus {
    pub id: String,
    pub number: u32,
    pub started_at: Option<String>,
    pub state: RunState,
    pub open_agents: u32,
    pub running_agents: u32,
    pub waiting: u32,
    pub paused_accounts: Vec<String>,
}

/// The file `files/project_status.json` of the protocol fixtures.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectStatus {
    pub version: u32,
    pub project_path: String,
    pub opened_at: Option<String>,
    /// The time of the write; what the row calls the last time the project was open.
    pub updated_at: String,
    pub run: Option<RunStatus>,
    pub branch: Option<String>,
    pub ahead: u32,
    pub window_open: bool,
}

/// The colour family of a status phrase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Idle,
    Running,
    NeedsYou,
    Paused,
    Interrupted,
}

/// A row's right-hand text: when, and what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusLine {
    /// "22:06", "4 Dec 18:12", "30 Nov 2025"; `None` when the time cannot be read.
    pub time: Option<String>,
    /// "idle", "run #7 · work paused".
    pub text: String,
    pub tone: Tone,
}

impl StatusLine {
    /// `22:06 · run #7 · work paused`.
    #[cfg(test)]
    pub fn joined(&self) -> String {
        match &self.time {
            Some(time) => format!("{time} \u{b7} {}", self.text),
            None => self.text.clone(),
        }
    }
}

/// `<project>/.metal/status.json`.
pub fn status_file(project: &str) -> PathBuf {
    Path::new(project).join(".metal").join("status.json")
}

/// Reads the text of a status file. `None` for text that is not JSON (a half-written file), that is
/// not an object, or whose `version` is not [`VERSION`].
pub fn parse(text: &str) -> Option<ProjectStatus> {
    let status: ProjectStatus = serde_json::from_str(text).ok()?;
    (status.version == VERSION).then_some(status)
}

/// The status file of a project; `None` when there is none, or it cannot be used.
pub fn read(project: &str) -> Option<ProjectStatus> {
    parse(&std::fs::read_to_string(status_file(project)).ok()?)
}

/// "run #7 · 3 running".
fn run_phrase(run: &RunStatus, state: RunState) -> String {
    let name = if run.number > 0 { format!("run #{}", run.number) } else { crate::view::shell::run_label(&run.id).to_lowercase() };
    match state {
        RunState::Idle => "idle".into(),
        RunState::Running => format!("{name} \u{b7} {} running", run.running_agents),
        RunState::NeedsYou if run.waiting == 1 => format!("{name} \u{b7} 1 needs you"),
        RunState::NeedsYou => format!("{name} \u{b7} {} need you", run.waiting),
        RunState::Paused if run.paused_accounts.is_empty() => format!("{name} \u{b7} paused"),
        RunState::Paused => format!("{name} \u{b7} {} paused", names_list(&run.paused_accounts)),
        RunState::Interrupted => format!("{name} \u{b7} interrupted"),
    }
}

/// The words of a project's row, from its status file.
///
/// `open_here` is true when this app has a window open on the project: its sidecar is alive, so a
/// quiet file is not a sign of a dead one. Otherwise a file that says the window is open but has not
/// been written for [`STALE_AFTER`] seconds is treated as closed.
pub fn describe(status: &ProjectStatus, now: i64, open_here: bool) -> StatusLine {
    let updated = crate::resume_time::parse_iso(&status.updated_at).map(|t| t.epoch);
    let stale = !open_here && updated.is_some_and(|at| now - at > STALE_AFTER);
    let open = status.window_open && !stale;
    let time = time_label(&status.updated_at, now);
    let Some(run) = status.run.as_ref() else {
        return StatusLine { time, text: "idle".into(), tone: Tone::Idle };
    };
    // A closed window cannot be running, waiting or paused: what is left of it is interrupted agents.
    let state = match run.state {
        RunState::Running | RunState::NeedsYou | RunState::Paused if !open => {
            if run.open_agents > 0 { RunState::Interrupted } else { RunState::Idle }
        }
        other => other,
    };
    let tone = match state {
        RunState::Idle => Tone::Idle,
        RunState::Running => Tone::Running,
        RunState::NeedsYou => Tone::NeedsYou,
        RunState::Paused => Tone::Paused,
        RunState::Interrupted => Tone::Interrupted,
    };
    StatusLine { time, text: run_phrase(run, state), tone }
}

/// The row of a project last opened with an older version: the age of its database, "idle". `None`
/// when there is no database either (never opened).
pub fn fallback(project: &str, now: i64) -> Option<StatusLine> {
    let modified = std::fs::metadata(Path::new(project).join(".metal").join("state.db")).and_then(|m| m.modified()).ok()?;
    let epoch = modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    let iso = crate::demo::iso_at(epoch, crate::demo::cached_local_offset());
    Some(StatusLine { time: time_label(&iso, now), text: "idle".into(), tone: Tone::Idle })
}

/// The row of a project, read from disk: its status file, else the fallback, else nothing.
pub fn line_for(project: &str, now: i64, open_here: bool) -> Option<StatusLine> {
    match read(project) {
        Some(status) => Some(describe(&status, now, open_here)),
        None => fallback(project, now),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    /// 2026-12-07T22:07:00+01:00.
    const NOW: i64 = 1_796_677_620;

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/protocol/files").join(name)).unwrap()
    }

    fn open_run(state: RunState) -> ProjectStatus {
        ProjectStatus {
            version: 1,
            project_path: "/p".into(),
            updated_at: "2026-12-07T22:06:40.000+01:00".into(),
            window_open: true,
            run: Some(RunStatus { id: "run-7".into(), number: 7, state, open_agents: 10, running_agents: 3, waiting: 2, paused_accounts: vec!["work".into()], ..Default::default() }),
            ..Default::default()
        }
    }

    fn text(status: &ProjectStatus, open_here: bool) -> (String, Tone) {
        let line = describe(status, NOW, open_here);
        (line.text, line.tone)
    }

    #[test]
    fn the_fixtures_parse_and_write_back_the_same_json() {
        for name in ["project_status.json", "project_status.interrupted.json", "project_status.idle.json"] {
            let text = fixture(name);
            let status = parse(&text).unwrap_or_else(|| panic!("{name} did not parse"));
            let again = serde_json::to_value(&status).unwrap();
            assert_eq!(again, serde_json::from_str::<serde_json::Value>(&text).unwrap(), "{name}");
        }
    }

    #[test]
    fn the_paused_fixture_reads_as_the_design_wrote_it() {
        let status = parse(&fixture("project_status.json")).unwrap();
        let line = describe(&status, NOW, false);
        assert_eq!(line.joined(), "22:06 \u{b7} run #7 \u{b7} work paused");
        assert_eq!(line.tone, Tone::Paused);
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert_eq!(status.ahead, 2);
    }

    #[test]
    fn the_interrupted_and_idle_fixtures() {
        let interrupted = describe(&parse(&fixture("project_status.interrupted.json")).unwrap(), NOW, false);
        assert_eq!(interrupted.joined(), "4 Dec 18:12 \u{b7} run #6 \u{b7} interrupted");
        assert_eq!(interrupted.tone, Tone::Interrupted);
        let idle = describe(&parse(&fixture("project_status.idle.json")).unwrap(), NOW, false);
        assert_eq!(idle.joined(), "4 Dec 11:40 \u{b7} idle");
        assert_eq!(idle.tone, Tone::Idle);
    }

    #[test]
    fn each_state_has_its_phrase() {
        let mut s = open_run(RunState::Running);
        assert_eq!(text(&s, true), ("run #7 \u{b7} 3 running".into(), Tone::Running));
        s.run.as_mut().unwrap().state = RunState::NeedsYou;
        assert_eq!(text(&s, true), ("run #7 \u{b7} 2 need you".into(), Tone::NeedsYou));
        s.run.as_mut().unwrap().waiting = 1;
        assert_eq!(text(&s, true).0, "run #7 \u{b7} 1 needs you");
        s.run.as_mut().unwrap().state = RunState::Paused;
        assert_eq!(text(&s, true), ("run #7 \u{b7} work paused".into(), Tone::Paused));
        s.run.as_mut().unwrap().paused_accounts = vec!["personal".into(), "work".into()];
        assert_eq!(text(&s, true).0, "run #7 \u{b7} personal and work paused");
        s.run.as_mut().unwrap().paused_accounts.clear();
        assert_eq!(text(&s, true).0, "run #7 \u{b7} paused");
        s.run.as_mut().unwrap().state = RunState::Idle;
        assert_eq!(text(&s, true), ("idle".into(), Tone::Idle));
        s.run = None;
        assert_eq!(text(&s, true), ("idle".into(), Tone::Idle));
    }

    #[test]
    fn a_window_marked_open_but_silent_for_ninety_seconds_is_closed() {
        let s = open_run(RunState::Running);
        // Written at 22:06:40; the clock says 22:07:00 (20 s) and then 22:08:10 (90 s) and 22:08:11.
        assert_eq!(text(&s, false).1, Tone::Running);
        let at = |seconds: i64| describe(&s, NOW + seconds - 20, false);
        assert_eq!(at(90).tone, Tone::Running, "exactly ninety seconds is still alive");
        assert_eq!(at(91).text, "run #7 \u{b7} interrupted");
        assert_eq!(at(91).tone, Tone::Interrupted);
        // With no agents open there is nothing to interrupt.
        let mut quiet = s.clone();
        quiet.run.as_mut().unwrap().open_agents = 0;
        assert_eq!(describe(&quiet, NOW + 3600, false).text, "idle");
    }

    #[test]
    fn a_window_this_app_has_open_is_never_stale() {
        let s = open_run(RunState::Paused);
        let line = describe(&s, NOW + 3600, true);
        assert_eq!(line.text, "run #7 \u{b7} work paused");
        // The time is still the last write.
        assert_eq!(line.time.as_deref(), Some("22:06"));
    }

    #[test]
    fn a_file_that_says_closed_cannot_be_running() {
        let mut s = open_run(RunState::Running);
        s.window_open = false;
        assert_eq!(text(&s, false).0, "run #7 \u{b7} interrupted");
        s.run.as_mut().unwrap().open_agents = 0;
        assert_eq!(text(&s, false).0, "idle");
    }

    #[test]
    fn times_follow_the_one_format() {
        let mut s = open_run(RunState::Idle);
        s.updated_at = "2026-12-07T14:03:00.000+01:00".into();
        assert_eq!(describe(&s, NOW, true).time.as_deref(), Some("14:03"));
        s.updated_at = "2026-12-06T14:03:00.000+01:00".into();
        assert_eq!(describe(&s, NOW, true).time.as_deref(), Some("6 Dec 14:03"));
        s.updated_at = "2025-11-30T09:00:00.000+01:00".into();
        assert_eq!(describe(&s, NOW, true).time.as_deref(), Some("30 Nov 2025"));
        s.updated_at = "yesterday".into();
        let line = describe(&s, NOW, true);
        assert_eq!((line.time, line.text.as_str()), (None, "idle"));
        assert_eq!(StatusLine { time: None, text: "idle".into(), tone: Tone::Idle }.joined(), "idle");
    }

    #[test]
    fn a_file_that_cannot_be_used_reads_as_none() {
        assert!(parse("").is_none());
        // Half written: cut in the middle.
        let whole = fixture("project_status.json");
        assert!(parse(&whole[..whole.len() / 2]).is_none());
        assert!(parse("[]").is_none());
        assert!(parse("null").is_none());
        // Another version, or none at all.
        assert!(parse(&whole.replace("\"version\": 1", "\"version\": 2")).is_none());
        assert!(parse("{\"updatedAt\": \"2026-12-07T22:06:40.000+01:00\"}").is_none());
        // Unknown fields are ignored; missing ones default.
        let minimal = parse("{\"version\": 1, \"future\": true}").unwrap();
        assert_eq!((minimal.updated_at.as_str(), minimal.run.is_none(), minimal.window_open), ("", true, false));
        // An unknown state of a newer sidecar is not a crash: the file is dropped like any other that does not parse.
        assert!(parse(&whole.replace("\"paused\"", "\"exploded\"")).is_none());
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("metal-status-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".metal")).unwrap();
        dir
    }

    #[test]
    fn a_project_without_the_file_falls_back_to_its_database_or_to_nothing() {
        let dir = scratch("fallback");
        let project = dir.to_string_lossy().into_owned();
        assert_eq!(line_for(&project, NOW, false), None, "never opened: no text");
        std::fs::write(dir.join(".metal/state.db"), "x").unwrap();
        let line = line_for(&project, crate::resume_time::now_epoch(), false).unwrap();
        assert_eq!((line.text.as_str(), line.tone), ("idle", Tone::Idle));
        assert!(line.time.is_some());
        // A half-written status file is the same as none.
        std::fs::write(status_file(&project), "{\"version\": 1, \"updat").unwrap();
        assert_eq!(line_for(&project, crate::resume_time::now_epoch(), false).map(|l| l.text), Some("idle".into()));
        // A good one wins over the database.
        std::fs::write(status_file(&project), fixture("project_status.interrupted.json")).unwrap();
        assert_eq!(line_for(&project, NOW, false).map(|l| l.text), Some("run #6 \u{b7} interrupted".into()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
