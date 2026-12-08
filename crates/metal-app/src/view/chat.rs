//! The pure model of the chat (1.1.0): how an agent's transcript is grouped into rows, how a long
//! text is cut, how long an agent has been working, whether the view is near the end of its scroll,
//! and which files may be attached. No GPUI types: everything here is tested without a window. The
//! state and the drawing are in `chat_ui.rs`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use metal_protocol::{AgentEvent, AgentStatus, EventKind};

// ---- scrolling -------------------------------------------------------------------------------

/// How close to the end (in pt) the chat must be for new content to carry it along.
pub const NEAR_BOTTOM: f32 = 120.0;

/// True when a scrolled list shows its end, or is within `threshold` pt of it. `offset_y` is zero
/// or negative (the distance the content moved up), `max_y` the most it can move (zero or
/// positive), as `ScrollHandle::offset` and `max_offset` give them. A list that does not scroll is at its end.
pub fn near_bottom(offset_y: f32, max_y: f32, threshold: f32) -> bool {
    max_y <= 0.0 || max_y + offset_y <= threshold
}

// ---- the working row -------------------------------------------------------------------------

/// The states in which an agent is busy and the chat ends with a working row.
pub fn is_working(status: AgentStatus) -> bool {
    matches!(status, AgentStatus::Starting | AgentStatus::Running | AgentStatus::Queued | AgentStatus::NeedsApproval)
}

/// The text with its first letter in capitals ("thinking" becomes "Thinking").
pub fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// What the working row says: the agent's `now` line, else the status word, capitalised.
pub fn working_line(now: &str, status: AgentStatus) -> String {
    let now = now.trim();
    capitalize(if now.is_empty() { status.label() } else { now })
}

/// How long the agent has been at it: "12 s", "2 min 05 s", "1 h 02 min".
pub fn elapsed_label(secs: i64) -> String {
    let secs = secs.max(0);
    match secs {
        0..=59 => format!("{secs} s"),
        60..=3599 => format!("{} min {:02} s", secs / 60, secs % 60),
        _ => format!("{} h {:02} min", secs / 3600, secs % 3600 / 60),
    }
}

// ---- cutting text ----------------------------------------------------------------------------

/// The first line of a text (what a collapsed row shows).
/// A `user` line typed by the user: the sidecar marks it `from: "you"`; another agent's message carries its name.
pub fn is_own_message(e: &AgentEvent) -> bool {
    e.kind == EventKind::User && e.from.as_deref().is_none_or(|f| f == "you")
}

/// What the "N new messages" pill counts: a reply, an error, or a message from another agent. Tool rows, results and system
/// lines are chat furniture, not messages.
pub fn counts_as_message(e: &AgentEvent) -> bool {
    match e.kind {
        EventKind::Assistant | EventKind::Error => true,
        EventKind::User => !is_own_message(e),
        _ => false,
    }
}

pub fn first_line(text: &str) -> &str {
    text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("")
}

/// How many lines of the user's own message are shown before "Show more".
pub const USER_LINES: usize = 8;
/// About how many characters fit on a line of a message bubble.
pub const BUBBLE_COLS: usize = 64;

/// A text cut to at most `max_lines` lines as they look on screen: a line longer than `cols`
/// characters counts as several. Cut on a character boundary, with "…" at the end. `cut` says
/// whether anything was left out. (`line_clamp` does not work in this GPUI version.)
pub fn cut_lines(text: &str, max_lines: usize, cols: usize) -> (String, bool) {
    let cols = cols.max(1);
    let mut used = 0;
    let mut out = String::new();
    for (ix, line) in text.split('\n').enumerate() {
        let len = line.chars().count();
        let lines = len.div_ceil(cols).max(1);
        if used + lines <= max_lines {
            if ix > 0 {
                out.push('\n');
            }
            out.push_str(line);
            used += lines;
            continue;
        }
        let room = max_lines.saturating_sub(used) * cols;
        if room > 0 {
            if ix > 0 {
                out.push('\n');
            }
            out.extend(line.chars().take(room));
        }
        let mut cut = out.trim_end().to_string();
        cut.push('\u{2026}');
        return (cut, true);
    }
    (text.to_string(), false)
}

// ---- rows ------------------------------------------------------------------------------------

/// A tool call and its result, as indexes into the transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolRow {
    pub call: usize,
    pub result: Option<usize>,
}

/// One row of the chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// A message of the user's own.
    User(usize),
    /// What the agent says.
    Assistant(usize),
    /// System, turn result, a message from another agent, a result without its call: one line, expandable.
    Note(usize),
    /// An error that belongs to no tool call.
    Error(usize),
    /// A tool call with its result.
    Tool(ToolRow),
    /// Three or more consecutive tool rows.
    Fold(Vec<ToolRow>),
}

/// A run of this many tool rows folds.
pub const FOLD_FROM: usize = 3;

/// Groups a transcript into rows: a call and its result become one row (by `call_id`; events
/// without ids pair a call with the line right after it when that is a result or an error), and
/// runs of at least [`FOLD_FROM`] tool rows fold, except the run at the end while the agent works.
pub fn build_rows(events: &[AgentEvent], working: bool) -> Vec<Row> {
    let mut calls: HashMap<&str, usize> = HashMap::new();
    for (ix, e) in events.iter().enumerate() {
        if let (EventKind::Tool, Some(id)) = (e.kind, e.call_id.as_deref()) {
            calls.insert(id, ix);
        }
    }
    let mut result_of: HashMap<usize, usize> = HashMap::new();
    let mut taken = vec![false; events.len()];
    for (ix, e) in events.iter().enumerate() {
        if !matches!(e.kind, EventKind::ToolResult | EventKind::Error) {
            continue;
        }
        if let Some(call) = e.call_id.as_deref().and_then(|id| calls.get(id)).copied().filter(|call| *call < ix && !result_of.contains_key(call)) {
            result_of.insert(call, ix);
            taken[ix] = true;
        }
    }
    // Old events have no ids: a call is followed by its own result.
    for (ix, e) in events.iter().enumerate() {
        if e.kind != EventKind::Tool || result_of.contains_key(&ix) || e.call_id.is_some() {
            continue;
        }
        if events.get(ix + 1).is_some_and(|n| matches!(n.kind, EventKind::ToolResult | EventKind::Error) && n.call_id.is_none() && !taken[ix + 1]) {
            result_of.insert(ix, ix + 1);
            taken[ix + 1] = true;
        }
    }

    let mut rows = Vec::new();
    for (ix, e) in events.iter().enumerate() {
        if taken[ix] {
            continue;
        }
        rows.push(match e.kind {
            EventKind::User if is_own_message(e) => Row::User(ix),
            EventKind::User => Row::Note(ix),
            EventKind::Assistant => Row::Assistant(ix),
            EventKind::Tool => Row::Tool(ToolRow { call: ix, result: result_of.get(&ix).copied() }),
            EventKind::ToolResult | EventKind::System | EventKind::Result => Row::Note(ix),
            EventKind::Error => Row::Error(ix),
        });
    }
    fold(rows, working)
}

fn fold(rows: Vec<Row>, working: bool) -> Vec<Row> {
    let mut out = Vec::with_capacity(rows.len());
    let mut run: Vec<ToolRow> = Vec::new();
    let flush = |run: &mut Vec<ToolRow>, out: &mut Vec<Row>, last: bool| {
        if run.len() >= FOLD_FROM && !(last && working) {
            out.push(Row::Fold(std::mem::take(run)));
        } else {
            out.extend(run.drain(..).map(Row::Tool));
        }
    };
    for row in rows {
        match row {
            Row::Tool(tool) => run.push(tool),
            other => {
                flush(&mut run, &mut out, false);
                out.push(other);
            }
        }
    }
    flush(&mut run, &mut out, true);
    out
}

/// How many tool names a folded row lists before "+N".
const FOLD_NAMES: usize = 4;

/// The title of a folded row: "7 tool calls · Bash, Read, Grep".
pub fn fold_title(events: &[AgentEvent], calls: &[ToolRow]) -> String {
    let mut names: Vec<&str> = Vec::new();
    for call in calls {
        let name = tool_name(&events[call.call]);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let shown = names.iter().take(FOLD_NAMES).copied().collect::<Vec<_>>().join(", ");
    let more = names.len().saturating_sub(FOLD_NAMES);
    let list = if more > 0 { format!("{shown} +{more}") } else { shown };
    format!("{} tool calls \u{b7} {list}", calls.len())
}

/// The tool a call used: its `tool` field, else the first word of its text.
pub fn tool_name(event: &AgentEvent) -> &str {
    event.tool.as_deref().filter(|t| !t.is_empty()).unwrap_or_else(|| event.text.split([' ', ':']).next().unwrap_or(""))
}

/// The key of a row's expanded state: the agent, a letter for the kind of row and the seq of its first line.
pub fn row_key(agent_id: &str, kind: char, seq: u32) -> String {
    format!("{agent_id}:{kind}:{seq}")
}

/// The id an assistant block is drawn and revealed under: its `block_id`, else its seq.
pub fn block_key(event: &AgentEvent) -> String {
    event.block_id.clone().unwrap_or_else(|| format!("seq-{}", event.seq))
}

// ---- attachments -----------------------------------------------------------------------------

/// At most this many images go with one message.
pub const MAX_ATTACHMENTS: usize = 10;
/// The largest image, in bytes.
pub const MAX_ATTACHMENT_BYTES: u64 = 5 * 1024 * 1024;

/// The media type of an image file by its extension: PNG, JPEG, GIF and WebP only.
pub fn image_media_type(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// The file's name for a chip or a message.
pub fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// Whether `path` (of `size` bytes, `None` when it cannot be read) may join the `count` images
/// already attached. The error is the sentence for the composer.
pub fn check_attachment(path: &Path, size: Option<u64>, count: usize) -> Result<&'static str, String> {
    let name = file_name(path);
    let Some(media) = image_media_type(path) else {
        return Err(format!("{name}: only PNG, JPEG, GIF and WebP images can be attached."));
    };
    if count >= MAX_ATTACHMENTS {
        return Err(format!("{name}: at most {MAX_ATTACHMENTS} images go with one message."));
    }
    match size {
        None => Err(format!("{name}: the file could not be read.")),
        Some(bytes) if bytes > MAX_ATTACHMENT_BYTES => Err(format!("{name}: larger than {} MB.", MAX_ATTACHMENT_BYTES / (1024 * 1024))),
        Some(_) => Ok(media),
    }
}

/// Where pasted bitmaps are written: `~/Library/Caches/dev.metal.Metal/paste/`.
pub fn paste_dir(home: Option<&str>) -> PathBuf {
    match home.filter(|h| !h.is_empty()) {
        Some(home) => Path::new(home).join("Library/Caches/dev.metal.Metal/paste"),
        None => std::env::temp_dir().join("dev.metal.Metal/paste"),
    }
}

/// The extension a pasted image is written with, `None` for a format the model does not take.
pub fn paste_extension(format: &str) -> Option<&'static str> {
    match format {
        "png" => Some("png"),
        "jpeg" => Some("jpg"),
        "gif" => Some("gif"),
        "webp" => Some("webp"),
        _ => None,
    }
}

/// The path text that is exactly one existing absolute image path, as Finder's "copy as pathname" gives.
pub fn pasted_image_path(text: &str) -> Option<PathBuf> {
    let text = text.trim();
    if text.contains('\n') || !text.starts_with('/') {
        return None;
    }
    let path = PathBuf::from(text);
    (image_media_type(&path).is_some() && path.is_file()).then_some(path)
}

/// "photo.png" for one, "2 images" for several: what a queued message says about its attachments.
pub fn attachments_label(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        many => format!("{} images", many.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_ATTACHMENTS, Row, ToolRow, attachments_label, build_rows, capitalize, check_attachment, counts_as_message, cut_lines, elapsed_label, first_line, fold_title, image_media_type, is_working, near_bottom, paste_dir, tool_name,
        working_line,
    };
    use core::prelude::v1::test;
    use metal_protocol::{AgentEvent, AgentStatus, EventKind};
    use std::path::Path;

    fn ev(seq: u32, kind: EventKind, text: &str, tool: Option<&str>, call: Option<&str>) -> AgentEvent {
        AgentEvent {
            agent_id: "a1".into(),
            seq,
            time: "2026-12-08T10:00:00.000+01:00".into(),
            kind,
            text: text.into(),
            tool: tool.map(String::from),
            from: None,
            block_id: None,
            call_id: call.map(String::from),
            attachments: vec![],
        }
    }

    fn tool(seq: u32, name: &str, call: Option<&str>) -> AgentEvent {
        ev(seq, EventKind::Tool, &format!("{name}: x"), Some(name), call)
    }

    fn result(seq: u32, call: Option<&str>) -> AgentEvent {
        ev(seq, EventKind::ToolResult, "ok", None, call)
    }

    #[test]
    fn near_the_bottom_means_within_the_threshold_of_the_end() {
        assert!(near_bottom(0.0, 0.0, 120.0), "a list that does not scroll is at its end");
        assert!(near_bottom(-1000.0, 1000.0, 120.0));
        assert!(near_bottom(-880.0, 1000.0, 120.0));
        assert!(!near_bottom(-879.0, 1000.0, 120.0));
        assert!(!near_bottom(0.0, 1000.0, 120.0));
        assert!(near_bottom(-4.0, 1000.0, 1000.0));
    }

    #[test]
    fn the_working_row_says_what_the_agent_does() {
        for s in [AgentStatus::Starting, AgentStatus::Running, AgentStatus::Queued, AgentStatus::NeedsApproval] {
            assert!(is_working(s), "{s:?}");
        }
        for s in [AgentStatus::Idle, AgentStatus::Done, AgentStatus::Paused, AgentStatus::Held, AgentStatus::Error, AgentStatus::Stopped, AgentStatus::Interrupted] {
            assert!(!is_working(s), "{s:?}");
        }
        assert_eq!(working_line("thinking", AgentStatus::Running), "Thinking");
        assert_eq!(working_line("  editing src/a.rs ", AgentStatus::Running), "Editing src/a.rs");
        assert_eq!(working_line("", AgentStatus::NeedsApproval), "Needs approval");
        assert_eq!(capitalize("zażółć"), "Zażółć");
        assert_eq!(capitalize(""), "");
    }

    #[test]
    fn elapsed_time_reads_in_seconds_minutes_and_hours() {
        assert_eq!(elapsed_label(-3), "0 s");
        assert_eq!(elapsed_label(12), "12 s");
        assert_eq!(elapsed_label(59), "59 s");
        assert_eq!(elapsed_label(60), "1 min 00 s");
        assert_eq!(elapsed_label(125), "2 min 05 s");
        assert_eq!(elapsed_label(3600), "1 h 00 min");
        assert_eq!(elapsed_label(3720), "1 h 02 min");
    }

    #[test]
    fn long_text_is_cut_by_the_lines_it_takes_on_screen() {
        let (text, cut) = cut_lines("one\ntwo\nthree", 8, 64);
        assert_eq!((text.as_str(), cut), ("one\ntwo\nthree", false));
        let many: String = (1..=12).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        let (text, cut) = cut_lines(&many, 8, 64);
        assert!(cut);
        assert_eq!(text.lines().count(), 8);
        assert!(text.ends_with("line 8\u{2026}"), "{text}");
        // A long line counts as several: 3 lines of 20 columns, then one more line allowed.
        let (text, cut) = cut_lines(&"x".repeat(100), 3, 20);
        assert!(cut);
        assert_eq!(text.chars().count(), 61, "60 characters and the ellipsis");
        // The cut falls on a character boundary.
        let (text, cut) = cut_lines(&"ż".repeat(100), 2, 10);
        assert!(cut && text.starts_with("żż") && text.ends_with('\u{2026}'));
        // The line that does not fit is cut where the room ends.
        let (text, _) = cut_lines("a\nb\nc", 2, 64);
        assert_eq!(text, "a\nb\u{2026}");
        assert_eq!(cut_lines("", 8, 64), (String::new(), false));
    }

    #[test]
    fn a_collapsed_row_shows_the_first_line_with_text() {
        assert_eq!(first_line("\n  \nfirst\nsecond"), "first");
        assert_eq!(first_line(""), "");
    }

    #[test]
    fn a_call_and_its_result_are_one_row_by_call_id() {
        // Two calls in parallel: their results arrive in the other order and still find their calls.
        let events = vec![tool(1, "Read", Some("c1")), tool(2, "Grep", Some("c2")), result(3, Some("c2")), result(4, Some("c1")), ev(5, EventKind::Assistant, "done", None, None)];
        let rows = build_rows(&events, false);
        assert_eq!(rows, vec![Row::Tool(ToolRow { call: 0, result: Some(3) }), Row::Tool(ToolRow { call: 1, result: Some(2) }), Row::Assistant(4)]);
        // A call with no result yet has none.
        let rows = build_rows(&events[..2], true);
        assert_eq!(rows, vec![Row::Tool(ToolRow { call: 0, result: None }), Row::Tool(ToolRow { call: 1, result: None })]);
    }

    #[test]
    fn a_tool_error_with_a_call_id_belongs_to_its_call() {
        let events = vec![tool(1, "Bash", Some("c1")), ev(2, EventKind::Error, "exit 1", None, Some("c1")), ev(3, EventKind::Error, "API down", None, None)];
        let rows = build_rows(&events, false);
        assert_eq!(rows, vec![Row::Tool(ToolRow { call: 0, result: Some(1) }), Row::Error(2)]);
    }

    #[test]
    fn old_events_without_ids_pair_a_call_with_the_line_after_it() {
        let events = vec![tool(1, "Read", None), result(2, None), tool(3, "Grep", None), tool(4, "Bash", None), ev(5, EventKind::Error, "boom", None, None)];
        let rows = build_rows(&events, true);
        assert_eq!(
            rows,
            vec![Row::Tool(ToolRow { call: 0, result: Some(1) }), Row::Tool(ToolRow { call: 2, result: None }), Row::Tool(ToolRow { call: 3, result: Some(4) })]
        );
    }

    #[test]
    fn a_result_without_a_call_and_the_quiet_kinds_are_notes() {
        let mut from_leader = ev(4, EventKind::User, "status?", None, None);
        from_leader.from = Some("Leader #1".into());
        let events = vec![result(1, Some("gone")), ev(2, EventKind::System, "held", None, None), ev(3, EventKind::Result, "Turn 1", None, None), from_leader, ev(5, EventKind::User, "hi", None, None)];
        let rows = build_rows(&events, false);
        assert_eq!(rows, vec![Row::Note(0), Row::Note(1), Row::Note(2), Row::Note(3), Row::User(4)]);
    }

    #[test]
    fn only_replies_errors_and_other_agents_count_for_the_pill() {
        let mut from_leader = ev(1, EventKind::User, "status?", None, None);
        from_leader.from = Some("Leader #1".into());
        assert!(counts_as_message(&from_leader));
        assert!(counts_as_message(&ev(2, EventKind::Assistant, "hi", None, None)));
        assert!(counts_as_message(&ev(3, EventKind::Error, "boom", None, None)));
        for kind in [EventKind::Result, EventKind::System, EventKind::ToolResult, EventKind::Tool, EventKind::User] {
            assert!(!counts_as_message(&ev(4, kind, "x", None, None)));
        }
    }

    #[test]
    fn a_line_the_sidecar_marks_from_you_is_the_users_own_bubble() {
        let mut typed = ev(1, EventKind::User, "hello", None, None);
        typed.from = Some("you".into());
        assert_eq!(build_rows(&[typed], false), vec![Row::User(0)]);
    }

    #[test]
    fn three_tool_rows_in_a_row_fold_and_two_do_not() {
        let mut events = vec![ev(1, EventKind::User, "go", None, None)];
        for (i, name) in ["Bash", "Read", "Grep", "Read"].iter().enumerate() {
            events.push(tool(2 + i as u32, name, Some(&format!("c{i}"))));
        }
        events.push(ev(9, EventKind::Assistant, "found it", None, None));
        events.push(tool(10, "Read", Some("d1")));
        events.push(tool(11, "Edit", Some("d2")));
        let rows = build_rows(&events, false);
        assert_eq!(rows.len(), 5);
        let Row::Fold(run) = &rows[1] else { panic!("{rows:?}") };
        assert_eq!(run.len(), 4);
        assert_eq!(fold_title(&events, run), "4 tool calls \u{b7} Bash, Read, Grep");
        assert!(matches!(rows[3], Row::Tool(_)) && matches!(rows[4], Row::Tool(_)));
    }

    #[test]
    fn the_run_a_working_agent_is_in_stays_unfolded() {
        let mut events = vec![ev(1, EventKind::User, "go", None, None)];
        for i in 0..5 {
            events.push(tool(2 + i, "Read", Some(&format!("c{i}"))));
        }
        let rows = build_rows(&events, true);
        assert_eq!(rows.len(), 6);
        assert!(rows[1..].iter().all(|r| matches!(r, Row::Tool(_))));
        // Once the agent says something, or stops, the run folds.
        assert!(matches!(build_rows(&events, false)[1], Row::Fold(_)));
        events.push(ev(9, EventKind::Assistant, "done", None, None));
        assert!(matches!(build_rows(&events, true)[1], Row::Fold(_)));
    }

    #[test]
    fn a_fold_names_at_most_four_tools_and_a_call_without_a_tool_field_uses_its_text() {
        let mut events = Vec::new();
        for (i, name) in ["A", "B", "C", "D", "E", "F"].iter().enumerate() {
            events.push(tool(i as u32 + 1, name, Some(&format!("c{i}"))));
        }
        let calls: Vec<ToolRow> = (0..6).map(|call| ToolRow { call, result: None }).collect();
        assert_eq!(fold_title(&events, &calls), "6 tool calls \u{b7} A, B, C, D +2");
        assert_eq!(tool_name(&ev(1, EventKind::Tool, "read_file docs/api.md", None, None)), "read_file");
        assert_eq!(tool_name(&ev(1, EventKind::Tool, "Grep: fn x", None, None)), "Grep");
    }

    #[test]
    fn only_png_jpeg_gif_and_webp_up_to_five_megabytes_and_ten_files_attach() {
        assert_eq!(image_media_type(Path::new("/a/Shot.PNG")), Some("image/png"));
        assert_eq!(image_media_type(Path::new("/a/x.jpeg")), Some("image/jpeg"));
        assert_eq!(image_media_type(Path::new("/a/x.jpg")), Some("image/jpeg"));
        assert_eq!(image_media_type(Path::new("/a/x.gif")), Some("image/gif"));
        assert_eq!(image_media_type(Path::new("/a/x.webp")), Some("image/webp"));
        assert_eq!(image_media_type(Path::new("/a/x.bmp")), None);
        assert_eq!(image_media_type(Path::new("/a/png")), None);
        assert_eq!(check_attachment(Path::new("/a/x.png"), Some(1000), 0), Ok("image/png"));
        assert!(check_attachment(Path::new("/a/notes.txt"), Some(10), 0).unwrap_err().starts_with("notes.txt: only PNG"));
        assert_eq!(check_attachment(Path::new("/a/big.png"), Some(5 * 1024 * 1024 + 1), 0).unwrap_err(), "big.png: larger than 5 MB.");
        assert_eq!(check_attachment(Path::new("/a/ok.png"), Some(5 * 1024 * 1024), 0), Ok("image/png"));
        assert!(check_attachment(Path::new("/a/x.png"), Some(10), MAX_ATTACHMENTS).unwrap_err().contains("at most 10"));
        assert!(check_attachment(Path::new("/a/x.png"), None, 0).unwrap_err().contains("could not be read"));
    }

    #[test]
    fn pasted_bitmaps_go_to_the_cache_folder() {
        assert_eq!(paste_dir(Some("/Users/me")), Path::new("/Users/me/Library/Caches/dev.metal.Metal/paste"));
        assert!(paste_dir(None).ends_with("dev.metal.Metal/paste"));
        assert_eq!(super::paste_extension("png"), Some("png"));
        assert_eq!(super::paste_extension("jpeg"), Some("jpg"));
        assert_eq!(super::paste_extension("tiff"), None);
        assert_eq!(super::pasted_image_path("not a path"), None);
        assert_eq!(super::pasted_image_path("/definitely/not/there.png"), None);
        assert_eq!(super::pasted_image_path("/a.png\n/b.png"), None);
    }

    #[test]
    fn a_queued_message_names_its_images() {
        assert_eq!(attachments_label(&[]), "");
        assert_eq!(attachments_label(&["a.png".into()]), "a.png");
        assert_eq!(attachments_label(&["a.png".into(), "b.png".into()]), "2 images");
    }
}
