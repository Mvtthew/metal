//! Demo mode (`METAL_DEMO=1`): a fixed, realistic sample of a project window, so every screen can
//! be looked at without a sidecar. The project is "harbor", a Rust API service that is getting rate
//! limiting. [`build`] makes the snapshot the sidecar would send and the per-agent event streams;
//! every time in it is relative to the `now_epoch` it is given. Pure apart from reading the local
//! UTC offset in [`local_offset`] (`build_with_offset` takes it as an argument).
//!
//! Environment variables that pick a variant of the sample (read once, by [`build`]):
//! - `METAL_DEMO=1`: demo mode itself.
//! - `METAL_DEMO_LOW_DISK=1`: the disk is low (612 MB free, the worktrees take about 10 GB), so the
//!   window shows the low disk space warning.
//! - `METAL_DEMO_SETUP=1`: the project's worktree setup command is not approved yet, so the window
//!   asks for the approval (unset: it is approved and has run once).
//! - `METAL_APPEARANCE=light|dark` (not demo-only): forces the appearance.

use std::collections::HashMap;

use metal_protocol::*;

use crate::demo_usage;

/// The fake project folder; its name shows as "harbor".
pub const PROJECT: &str = "/Users/demo/code/harbor";

/// True when the environment asks for demo mode.
pub fn enabled() -> bool {
    std::env::var("METAL_DEMO").is_ok_and(|v| v == "1")
}

/// Everything demo mode shows.
pub struct Demo {
    /// What the sidecar's `snapshot` answer would be.
    pub snapshot: Snapshot,
    /// The transcript of each agent, key = agent id. Master's events are its chat.
    pub events: HashMap<String, Vec<AgentEvent>>,
    /// The versions of each note in `snapshot.notes`, newest first, key = (scope, role, path). The
    /// first version is the note as it is now: its body is the answer to `memory.read`, the whole
    /// list the answer to `memory.history`.
    pub note_versions: Vec<((NoteScope, Option<String>, String), Vec<NoteVersion>)>,
    /// The answer to `artifact.read` for each artifact: name -> body.
    pub artifact_bodies: HashMap<String, String>,
    /// The answer to `role.read` for each role: name -> prompt.
    pub role_prompts: HashMap<String, String>,
}

/// Which variant of the sample to build (the `METAL_DEMO_*` variables of the module docs).
#[derive(Clone, Copy, Default, Debug)]
pub struct Variants {
    /// `METAL_DEMO_LOW_DISK=1`
    pub low_disk: bool,
    /// `METAL_DEMO_SETUP=1`: the setup command waits for the user's approval.
    pub setup_unapproved: bool,
}

impl Variants {
    pub fn from_env() -> Self {
        let on = |name: &str| std::env::var(name).is_ok_and(|v| v == "1");
        Self { low_disk: on("METAL_DEMO_LOW_DISK"), setup_unapproved: on("METAL_DEMO_SETUP") }
    }
}

/// The sample, with times relative to `now_epoch` (Unix seconds) written in the local UTC offset.
pub fn build(now_epoch: i64) -> Demo {
    build_with(now_epoch, local_offset(), Variants::from_env())
}

/// The local UTC offset in seconds, from `date +%z`; 0 when that cannot be read.
pub fn local_offset() -> i32 {
    let out = std::process::Command::new("date").arg("+%z").output().ok().and_then(|o| String::from_utf8(o.stdout).ok()).unwrap_or_default();
    let t = out.trim();
    let digits = |from: usize| t.get(from..from + 2).and_then(|s| s.parse::<i32>().ok());
    match (t.as_bytes().first(), digits(1), digits(3)) {
        (Some(b'+'), Some(h), Some(m)) => h * 3600 + m * 60,
        (Some(b'-'), Some(h), Some(m)) => -(h * 3600 + m * 60),
        _ => 0,
    }
}

/// The UTC offset the sample was written in, read back from its own times.
pub fn local_offset_of(demo: &Demo) -> i32 {
    demo.snapshot.usage.as_ref().and_then(|u| crate::resume_time::parse_iso(&u.as_of)).map(|t| t.offset).unwrap_or(0)
}

/// [`local_offset`], read once.
pub fn cached_local_offset() -> i32 {
    static OFFSET: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
    *OFFSET.get_or_init(local_offset)
}

/// What the welcome window of `METAL_WELCOME=1` says on the right of each sample project (the five
/// of the design, in the order of `windows::PREVIEW_RECENT`): built like the status files the real
/// sidecar writes, with times relative to `now`, and read through the same `describe`.
pub fn welcome_statuses(now: i64) -> Vec<(String, crate::project_status::StatusLine)> {
    welcome_statuses_at(now, cached_local_offset())
}

/// [`welcome_statuses`] in a given UTC offset (seconds).
pub fn welcome_statuses_at(now: i64, offset: i32) -> Vec<(String, crate::project_status::StatusLine)> {
    use crate::project_status::{ProjectStatus, RunState, RunStatus, describe};
    const DAY: i64 = 86_400;
    let status = |path: &str, ago: i64, run: Option<RunStatus>, open: bool| ProjectStatus {
        version: 1,
        project_path: path.into(),
        opened_at: None,
        updated_at: iso_at(now - ago, offset),
        run,
        branch: Some("main".into()),
        ahead: 0,
        window_open: open,
    };
    let run = |number: u32, state: RunState, open: u32, running: u32, waiting: u32, paused: &[&str]| RunStatus {
        id: format!("run-{number}"),
        number,
        started_at: None,
        state,
        open_agents: open,
        running_agents: running,
        waiting,
        paused_accounts: paused.iter().map(|a| a.to_string()).collect(),
    };
    let rows = [
        // The design's first row: this window's project, a run whose work account is paused.
        status("/Users/demo/code/harbor", 20, Some(run(7, RunState::Paused, 10, 3, 2, &["work"])), true),
        status("/Users/demo/code/tidepool", 3 * DAY, Some(run(6, RunState::Interrupted, 3, 0, 0, &[])), false),
        status("/Users/demo/code/metal", 40, Some(run(2, RunState::Running, 4, 3, 0, &[])), true),
        status("/Users/demo/dotfiles", 18 * DAY, None, false),
        status("/Users/demo/notes/rfc-limits", 400 * DAY, None, false),
    ];
    rows.into_iter().map(|s| (s.project_path.clone(), describe(&s, now, false))).collect()
}

// ---- time ------------------------------------------------------------------------------------

/// An epoch written as an ISO time in the given UTC offset (seconds): `2026-12-07T14:00:00.000+01:00`.
pub fn iso_at(epoch: i64, offset: i32) -> String {
    Clock { now: epoch, offset }.iso(epoch)
}

/// Minutes as seconds, for the "ago" arguments.
const fn mins(n: i64) -> i64 {
    n * 60
}

#[derive(Clone, Copy)]
struct Clock {
    now: i64,
    offset: i32,
}

/// The inverse of days-from-civil: (year, month, day) of a day count since 1970-01-01.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}

impl Clock {
    /// `2026-12-07T14:00:00.000+01:00` for an epoch.
    fn iso(&self, epoch: i64) -> String {
        let local = epoch + self.offset as i64;
        let (y, m, d) = civil_from_days(local.div_euclid(86_400));
        let secs = local.rem_euclid(86_400);
        let (sign, o) = if self.offset < 0 { ('-', -self.offset) } else { ('+', self.offset) };
        format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000{sign}{:02}:{:02}", secs / 3600, secs % 3600 / 60, secs % 60, o / 3600, o % 3600 / 60)
    }

    /// The time `secs` before now.
    fn ago(&self, secs: i64) -> String {
        self.iso(self.now - secs)
    }

    /// The time `secs` after now.
    fn ahead(&self, secs: i64) -> String {
        self.iso(self.now + secs)
    }

    /// Epoch of a wall-clock time `days` calendar days before today (negative: after).
    fn day_epoch(&self, days: i64, hour: i64, minute: i64) -> i64 {
        let midnight = (self.now + self.offset as i64).div_euclid(86_400) * 86_400 - self.offset as i64;
        midnight - days * 86_400 + hour * 3600 + minute * 60
    }

    /// A wall-clock time on an earlier day.
    fn day(&self, days: i64, hour: i64, minute: i64) -> String {
        self.iso(self.day_epoch(days, hour, minute))
    }

    /// "HH:MM" of a time `secs` after now (the local clock).
    fn clock_ahead(&self, secs: i64) -> String {
        let local = (self.now + secs + self.offset as i64).rem_euclid(86_400);
        format!("{:02}:{:02}", local / 3600, local % 3600 / 60)
    }

    fn access(&self, id: Option<&str>, name: &str, secs_ago: i64) -> Access {
        Access { agent_id: id.map(String::from), name: name.into(), time: self.ago(secs_ago) }
    }
}

fn s(text: &str) -> String {
    text.to_string()
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|i| i.to_string()).collect()
}

// ---- roles -----------------------------------------------------------------------------------

struct RoleDef {
    name: &'static str,
    icon: &'static str,
    title: &'static str,
    model: &'static str,
    effort: &'static str,
    account: &'static str,
    description: &'static str,
    tools: &'static [&'static str],
    allowed: &'static [&'static str],
    metal: &'static [&'static str],
    mcp: &'static [(&'static str, bool)],
    can_spawn: &'static [&'static str],
    isolation: &'static str,
    sources: &'static [&'static str],
    /// `builtin`, `global` or `project`: the layer the effective file is in.
    layer: &'static str,
    prompt: &'static str,
}

const OPUS: &str = "claude-opus-5-5";
const SONNET: &str = "claude-sonnet-5-5";
const HAIKU: &str = "claude-haiku-5-5";

const SHARED_TOOLS: &[&str] = &["report_result", "ask_parent", "memory_read", "memory_write", "memory_search", "artifact_put", "artifact_get", "artifact_list", "task_list", "task_update"];
const GIT_READ: &[&str] = &["Read", "Grep", "Glob", "Bash(git log *)", "Bash(git status *)", "Bash(git diff *)", "Bash(ls *)", "Bash(wc *)"];

fn role_defs() -> Vec<RoleDef> {
    vec![
        RoleDef {
            name: "master",
            icon: "bot",
            title: "Master",
            model: OPUS,
            effort: "medium",
            account: "inherit",
            description: "The one agent the user talks to. Hands every piece of work to other agents and reports their results.",
            tools: &[],
            allowed: &[],
            metal: &["spawn_agent", "agent_status", "ask_agent", "reply", "ask_user", "memory_read", "memory_write", "memory_search", "artifact_put", "artifact_get", "artifact_list", "task_list", "task_update", "task_create", "workflow_list", "workflow_read", "workflow_create", "workflow_update", "workflow_run", "workflow_status"],
            mcp: &[],
            can_spawn: &["leader", "general-purpose", "explorer", "planner", "websearch", "webchrome"],
            isolation: "shared",
            sources: &[],
            layer: "builtin",
            prompt: include_str!("../../../roles/master.md"),
        },
        RoleDef {
            name: "leader",
            icon: "crown",
            title: "Leader",
            model: SONNET,
            effort: "high",
            account: "inherit",
            description: "Owns one piece of work from plan to verified change. Starts Planners, Developers, Reviewers and Testers and reports the outcome. Use for any task that changes files.",
            tools: &["Read", "Grep", "Glob"],
            allowed: &["Read", "Grep", "Glob"],
            metal: &["spawn_agent", "agent_status", "report_result", "ask_parent", "ask_agent", "reply", "memory_read", "memory_write", "memory_search", "artifact_put", "artifact_get", "artifact_list", "task_list", "task_update", "task_create", "workflow_list", "workflow_read", "workflow_create", "workflow_update", "workflow_run", "workflow_status"],
            mcp: &[],
            can_spawn: &["explorer", "planner", "developer", "reviewer", "tester", "websearch", "general-purpose"],
            isolation: "shared",
            sources: &["project"],
            layer: "builtin",
            prompt: include_str!("../../../roles/leader.md"),
        },
        RoleDef {
            name: "planner",
            icon: "map",
            title: "Planner",
            model: OPUS,
            effort: "high",
            account: "inherit",
            description: "Reads the code and writes a step-by-step implementation plan with the files to touch and how to verify. Changes nothing. Use when the approach is not obvious.",
            tools: &["Read", "Grep", "Glob", "Bash"],
            allowed: GIT_READ,
            metal: &["report_result", "ask_parent", "ask_user", "memory_read", "memory_write", "memory_search", "artifact_put", "artifact_get", "artifact_list", "task_list", "task_update", "task_create"],
            mcp: &[],
            can_spawn: &[],
            isolation: "shared",
            sources: &["project"],
            layer: "builtin",
            prompt: include_str!("../../../roles/planner.md"),
        },
        RoleDef {
            name: "explorer",
            icon: "compass",
            title: "Explorer",
            model: HAIKU,
            effort: "low",
            account: "inherit",
            description: "Finds and reads code in the project and reports facts with file paths and line numbers. Changes nothing. Cheap and fast. In harbor it can also read the issue tracker.",
            tools: &["Read", "Grep", "Glob", "Bash"],
            allowed: GIT_READ,
            metal: &["report_result", "ask_parent", "ask_user", "memory_read", "memory_write", "memory_search", "artifact_put", "artifact_get", "artifact_list", "task_list", "task_update"],
            mcp: &[("linear", false)],
            can_spawn: &[],
            isolation: "shared",
            sources: &["project"],
            layer: "project",
            prompt: include_str!("../../../roles/explorer.md"),
        },
        RoleDef {
            name: "developer",
            icon: "code-xml",
            title: "Developer",
            model: SONNET,
            effort: "high",
            account: "inherit",
            description: "Changes files to carry out one well-defined task, runs the build and tests for what it touched, and reports the changed files. Give it the exact goal and the area.",
            tools: &["Read", "Edit", "Write", "Grep", "Glob", "Bash"],
            allowed: &["Read", "Grep", "Glob", "Edit", "Write", "Bash(git status *)", "Bash(git diff *)", "Bash(git add *)", "Bash(git commit *)", "Bash(cargo build *)", "Bash(cargo check *)", "Bash(cargo test *)", "Bash(cargo fmt *)", "Bash(cargo clippy *)", "Bash(ls *)"],
            metal: &["report_result", "ask_parent", "reply", "memory_read", "memory_write", "memory_search", "artifact_put", "artifact_get", "artifact_list", "task_list", "task_update"],
            mcp: &[("github", true)],
            can_spawn: &[],
            isolation: "worktree",
            sources: &["project"],
            layer: "global",
            prompt: include_str!("../../../roles/developer.md"),
        },
        RoleDef {
            name: "general-purpose",
            icon: "user",
            title: "General purpose",
            model: SONNET,
            effort: "medium",
            account: "inherit",
            description: "Does one small self-contained job itself: a chore (git, a pull request, config, a script), a one-file fix, or anything no other role covers. Not for work that needs a plan, several steps or a review.",
            tools: &["Read", "Edit", "Write", "Grep", "Glob", "Bash", "WebSearch", "WebFetch"],
            allowed: &["Read", "Grep", "Glob", "Edit", "Write", "WebSearch", "WebFetch", "Bash(git status *)", "Bash(git diff *)", "Bash(git add *)", "Bash(git commit *)", "Bash(cargo build *)", "Bash(cargo check *)", "Bash(cargo test *)", "Bash(cargo fmt *)", "Bash(cargo clippy *)", "Bash(ls *)"],
            metal: &["spawn_agent", "agent_status", "report_result", "ask_parent", "reply", "memory_read", "memory_write", "memory_search", "artifact_put", "artifact_get", "artifact_list", "task_list", "task_update"],
            mcp: &[],
            can_spawn: &["explorer"],
            isolation: "worktree",
            sources: &["project"],
            layer: "builtin",
            prompt: include_str!("../../../roles/general-purpose.md"),
        },
        RoleDef {
            name: "reviewer",
            icon: "eye",
            title: "Reviewer",
            model: OPUS,
            effort: "high",
            account: "work",
            description: "Reads a finished change and reports real defects with file and line. Changes nothing. Tell it what the change was meant to do and where it is.",
            tools: &["Read", "Grep", "Glob", "Bash"],
            allowed: GIT_READ,
            metal: SHARED_TOOLS,
            mcp: &[],
            can_spawn: &[],
            isolation: "shared",
            sources: &["project"],
            layer: "builtin",
            prompt: include_str!("../../../roles/reviewer.md"),
        },
        RoleDef {
            name: "tester",
            icon: "flask-conical",
            title: "Tester",
            model: SONNET,
            effort: "low",
            account: "work",
            description: "Runs the project's build, tests and other checks and reports what passed and what failed, with the failing output. Does not fix anything.",
            tools: &["Read", "Grep", "Glob", "Bash"],
            allowed: &["Read", "Grep", "Glob", "Bash(git status *)", "Bash(git diff *)", "Bash(cargo build *)", "Bash(cargo check *)", "Bash(cargo test *)", "Bash(cargo clippy *)", "Bash(ls *)"],
            metal: SHARED_TOOLS,
            mcp: &[],
            can_spawn: &[],
            isolation: "shared",
            sources: &["project"],
            layer: "builtin",
            prompt: include_str!("../../../roles/tester.md"),
        },
        RoleDef {
            name: "websearch",
            icon: "globe",
            title: "WebSearch",
            model: HAIKU,
            effort: "medium",
            account: "inherit",
            description: "Finds facts on the public web (documentation, release notes, error messages, comparisons) and reports them with source links. No access to the project files.",
            tools: &["WebSearch", "WebFetch"],
            allowed: &["WebSearch", "WebFetch"],
            metal: SHARED_TOOLS,
            mcp: &[],
            can_spawn: &[],
            isolation: "none",
            sources: &[],
            layer: "builtin",
            prompt: include_str!("../../../roles/websearch.md"),
        },
        RoleDef {
            name: "designer",
            icon: "palette",
            title: "Designer",
            model: OPUS,
            effort: "high",
            account: "inherit",
            description: "Makes UI/UX mockups as HTML pages for new or changed screens and takes them through the user's review until they are approved. Changes no project code.",
            tools: &["Read", "Write", "Edit", "Grep", "Glob", "Bash"],
            allowed: &["Read", "Grep", "Glob", "Write(.metal/designs/*)", "Edit(.metal/designs/*)", "Bash(git log *)", "Bash(git status *)", "Bash(git diff *)", "Bash(ls *)"],
            metal: &["report_result", "ask_parent", "ask_user", "memory_read", "memory_write", "memory_search", "artifact_put", "artifact_get", "artifact_list", "task_list", "mockup_submit", "mockup_wait", "mockup_list"],
            mcp: &[],
            can_spawn: &[],
            isolation: "shared",
            sources: &["project"],
            layer: "builtin",
            prompt: include_str!("../../../roles/designer.md"),
        },
        RoleDef {
            name: "webchrome",
            icon: "app-window",
            title: "WebChrome",
            model: SONNET,
            effort: "low",
            account: "inherit",
            description: "Drives a real Chrome window (a separate profile with no sign-ins) to open pages, click through a flow, read the console and network, and take screenshots. Use to check a web UI or a page that needs a browser.",
            tools: &[],
            allowed: &["mcp__chrome-devtools__*"],
            metal: SHARED_TOOLS,
            mcp: &[],
            can_spawn: &[],
            isolation: "none",
            sources: &[],
            layer: "builtin",
            prompt: include_str!("../../../roles/webchrome.md"),
        },
    ]
}

impl RoleDef {
    fn summary(&self) -> RoleSummary {
        let path = match self.layer {
            "project" => format!(".metal/roles/{}.md", self.name),
            "global" => format!("~/.config/metal/roles/{}.md", self.name),
            _ => format!("~/code/metal/roles/{}.md", self.name),
        };
        let layers = match self.layer {
            "project" => vec!["builtin", "global", "project"],
            "global" => vec!["builtin", "global"],
            _ => vec!["builtin"],
        };
        RoleSummary {
            icon: Some(s(self.icon)),
            name: s(self.name),
            title: s(self.title),
            model: s(self.model),
            effort: Some(s(self.effort)),
            tiers: Default::default(),
            integration: Default::default(),
            account: s(self.account),
            source: s(self.layer),
            can_spawn: strings(self.can_spawn),
            waits_for_design: self.name == "developer",
            description: s(self.description),
            tools: strings(self.tools),
            allowed_tools: strings(self.allowed),
            metal_tools: strings(self.metal),
            mcp_servers: self.mcp.iter().map(|(name, optional)| RoleMcpServer { name: s(name), optional: *optional }).collect(),
            setting_sources: strings(self.sources),
            isolation: s(self.isolation),
            prompt_mode: s("append"),
            path,
            layers: layers.into_iter().map(String::from).collect(),
        }
    }

    /// The prompt of the role file, without its front matter.
    fn body(&self) -> String {
        let text = self.prompt;
        text.strip_prefix("---\n").and_then(|t| t.split_once("\n---\n")).map_or(text, |(_, body)| body).trim().to_string()
    }
}

fn role_options(defs: &[RoleDef]) -> RoleOptions {
    let mut metal: Vec<String> = Vec::new();
    for def in defs {
        for tool in def.metal {
            if !metal.iter().any(|m| m == tool) {
                metal.push(s(tool));
            }
        }
    }
    RoleOptions {
        models: strings(&[OPUS, SONNET, HAIKU]),
        tools: strings(&["Read", "Edit", "Write", "Grep", "Glob", "Bash", "WebSearch", "WebFetch", "NotebookEdit"]),
        metal_tools: metal,
    }
}

// ---- agents ----------------------------------------------------------------------------------

/// Small changes to an agent made while building the list.
trait Tweak: Sized {
    fn created(self, iso: String) -> Self;
    fn run(self, run: &str) -> Self;
    /// Works in its own worktree on this branch.
    fn branch(self, branch: &str) -> Self;
    fn step(self, run: &str, step: &str, item: Option<u32>) -> Self;
    fn tier(self, tier: Tier, model: Option<&str>) -> Self;
    fn task(self, id: u64) -> Self;
    /// A short task name in place of "Role #n".
    fn named(self, name: &str) -> Self;
}

impl Tweak for AgentInfo {
    fn named(mut self, name: &str) -> Self {
        self.name = s(name);
        self
    }
    fn created(mut self, iso: String) -> Self {
        self.created_at = Some(iso);
        self
    }
    fn run(mut self, run: &str) -> Self {
        self.run = Some(s(run));
        self
    }
    fn branch(mut self, branch: &str) -> Self {
        let leaf = branch.replace('/', "-").replace("metal-", "");
        self.cwd = format!("{PROJECT}/.metal/worktrees/{leaf}");
        self.branch = Some(s(branch));
        self
    }
    fn step(mut self, run: &str, step: &str, item: Option<u32>) -> Self {
        (self.workflow_run, self.workflow_step, self.workflow_item) = (Some(s(run)), Some(s(step)), item);
        self
    }
    fn tier(mut self, tier: Tier, model: Option<&str>) -> Self {
        self.tier = Some(tier);
        if let Some(model) = model {
            self.model = s(model);
        }
        self
    }
    fn task(mut self, id: u64) -> Self {
        self.task_id = Some(id);
        self
    }
}

/// Makes agents from the role table; `n` is the number in the name ("Developer #2"), 0 for Master.
struct Crew {
    roles: Vec<RoleDef>,
}

impl Crew {
    #[allow(clippy::too_many_arguments)]
    fn agent(&self, id: &str, parent: Option<&str>, role: &str, n: u32, status: AgentStatus, account: &str, task: &str, now: &str) -> AgentInfo {
        let def = self.roles.iter().find(|r| r.name == role).expect("known role");
        let started = !matches!(status, AgentStatus::Queued | AgentStatus::Held | AgentStatus::Starting);
        AgentInfo {
            seq: (n > 0).then_some(n),
            id: s(id),
            parent_id: parent.map(String::from),
            role: s(role),
            name: if n == 0 { s(def.title) } else { format!("{} #{n}", def.title) },
            status,
            account: s(account),
            model: s(def.model),
            effort: Some(s(def.effort)),
            cwd: s(PROJECT),
            depth: 0,
            task: s(task),
            now: s(now),
            session_id: started.then(|| format!("sess-{id}")),
            tools: def.tools.iter().chain(def.metal.iter()).map(|t| t.to_string()).collect(),
            branch: None,
            workflow_run: None,
            workflow_step: None,
            workflow_item: None,
            run: None,
            created_at: None,
            now_since: None,
            role_stale: false,
            ending: None,
            waiting: None,
            reopened: 0,
            context_tokens: None,
            task_id: None,
            tier: None,
        }
    }
}

/// Depth of every agent from its parent chain.
fn set_depths(agents: &mut [AgentInfo]) {
    let depths: Vec<(String, u32)> = agents
        .iter()
        .map(|a| {
            let (mut depth, mut at) = (0, a.parent_id.clone());
            while let Some(parent) = at {
                depth += 1;
                at = agents.iter().find(|p| p.id == parent).and_then(|p| p.parent_id.clone());
            }
            (a.id.clone(), depth)
        })
        .collect();
    for (agent, (_, depth)) in agents.iter_mut().zip(depths) {
        agent.depth = depth;
    }
}

// Agent ids, oldest run first. Runs 3 to 6 are past, run 7 is live.
const A_MASTER: &str = "a14";
const A_LEADER: &str = "a15";
const A_PLANNER: &str = "a16";
const A_EXPLORER1: &str = "a17";
const A_DEV1: &str = "a18";
const A_DEV2: &str = "a19";
const A_TESTER1: &str = "a20";
const A_REVIEWER1: &str = "a21";
const A_SEARCH1: &str = "a22";
const A_CHROME1: &str = "a23";
const A_EXPLORER2: &str = "a24";
const A_EXPLORER3: &str = "a25";
const A_SEARCH2: &str = "a26";
const A_DEV3: &str = "a27";
const A_DEV4: &str = "a28";
const A_DEV5: &str = "a29";

fn agents(c: &Clock, crew: &Crew) -> Vec<AgentInfo> {
    use AgentStatus::*;
    let a = |id, parent, role, n, status, account, task, now| crew.agent(id, parent, role, n, status, account, task, now);
    let mut list = vec![
        // run-3, six days ago: failed.
        a("a1", None, "master", 0, Error, "personal", "Talk to the user and coordinate the work.", "The turn ended with an error: the API did not answer").run("run-3").created(c.day(6, 10, 5)),
        a("a2", Some("a1"), "webchrome", 1, Error, "personal", "Open localhost:3000 and check that the login page renders.", "localhost:3000 refused the connection").run("run-3").created(c.day(6, 10, 40)),
        // run-4, four days ago: stopped by the user.
        a("a3", None, "master", 0, Stopped, "personal", "Talk to the user and coordinate the work.", "Stopped by you").run("run-4").created(c.day(4, 15, 20)),
        a("a4", Some("a3"), "leader", 1, Stopped, "personal", "Add request ids to every log line.", "Stopped by you").run("run-4").created(c.day(4, 15, 24)),
        a("a5", Some("a4"), "tester", 2, Stopped, "work", "Run the whole suite with request ids switched on.", "Stopped by you").run("run-4").created(c.day(4, 15, 51)),
        // run-5, three days ago: finished.
        a("a6", None, "master", 0, Done, "personal", "Talk to the user and coordinate the work.", "Reported the release notes").run("run-5").created(c.day(3, 9, 12)),
        a("a7", Some("a6"), "leader", 1, Done, "personal", "Write the 0.13 release notes from the merged pull requests.", "Done: release notes in CHANGELOG.md").run("run-5").created(c.day(3, 9, 15)),
        a("a8", Some("a7"), "planner", 2, Done, "personal", "Group the merged changes into added, changed and fixed.", "Ended after writing changelog.md, no report sent").run("run-5").created(c.day(3, 9, 22)).named("Changelog groups"),
        a("a9", Some("a7"), "explorer", 2, Done, "personal", "List the pull requests merged since v0.13.0.", "Reported 14 merged pull requests").run("run-5").created(c.day(3, 9, 18)),
        a("a10", Some("a7"), "reviewer", 2, Done, "work", "Read CHANGELOG.md for wrong or missing entries.", "Reported two wrong links").run("run-5").created(c.day(3, 10, 3)),
        // run-6, yesterday: interrupted when Metal quit.
        a("a11", None, "master", 0, Interrupted, "personal", "Talk to the user and coordinate the work.", "Metal quit during Master's turn").run("run-6").created(c.day(1, 18, 12)),
        a("a12", Some("a11"), "leader", 1, Interrupted, "personal", "Add cursor pagination to GET /v1/orders.", "Metal quit while waiting for Developer #3").run("run-6").created(c.day(1, 18, 16)),
        a("a13", Some("a12"), "developer", 3, Interrupted, "personal", "Write the cursor encoding and the ?after= parameter.", "Metal quit while editing src/http/orders.rs")
            .run("run-6")
            .created(c.day(1, 18, 40))
            .branch("metal/run-6/developer-3"),
        // run-7, today: live.
        a(A_MASTER, None, "master", 0, Running, "personal", "Talk to the user and coordinate the work.", "Watching Leader #1 · Developer #2 is editing src/limits/store.rs").run("run-7").created(c.ago(mins(130))),
        a(A_LEADER, Some(A_MASTER), "leader", 1, Running, "personal", "Add per-key rate limiting to the public API: Redis counters, 429 with Retry-After, /admin stays open.", "Waiting for your answer: per IP, or reject with 401?").run("run-7").created(c.ago(mins(125))),
        a(A_PLANNER, Some(A_LEADER), "planner", 1, Done, "personal", "Write plan.md: key scheme, crate choice and the work items.", "Plan written: plan.md, 4 steps").run("run-7").created(c.ago(mins(117))).step("w3", "plan", None),
        a(A_EXPLORER1, Some(A_LEADER), "explorer", 1, Done, "personal", "Map the middleware stack in src/http and where API keys are checked.", "Reported the middleware stack").run("run-7").created(c.ago(mins(121))).step("w3", "map", None),
        a(A_DEV1, Some(A_LEADER), "developer", 1, NeedsApproval, "personal", "Build the keyed limiter middleware in src/http/limits.rs; Developer #2 owns the Redis store.", "Waiting for approval: cargo add governor@0.6 --features dashmap").run("run-7").created(c.ago(mins(108))).step("w3", "build", Some(2)),
        a(A_DEV2, Some(A_LEADER), "developer", 2, Running, "personal", "Build the Redis counter store behind trait CounterStore.", "Editing src/limits/store.rs: INCR + EXPIRE in one MULTI")
            .run("run-7")
            .created(c.ago(mins(108)))
            .branch("metal/run-7/developer-2")
            .step("w3", "build", Some(1)),
        a(A_TESTER1, Some(A_LEADER), "tester", 1, Paused, "work", "Run the integration tests against a local Redis.", "Paused: work reached its 5-hour limit").run("run-7").created(c.ago(mins(68))),
        a(A_REVIEWER1, Some(A_LEADER), "reviewer", 1, Queued, "work", "Review the limiter middleware and the Redis store.", "Waiting for a free slot on work").run("run-7").created(c.ago(mins(45))),
        a(A_SEARCH1, Some(A_LEADER), "websearch", 1, Running, "personal", "Compare governor and tower-governor: keyed state, MSRV, maintenance.", "Searching: tower-governor keyed rate limiter").run("run-7").created(c.ago(mins(110))).step("w3", "search", None),
        a(A_CHROME1, Some(A_LEADER), "webchrome", 1, Error, "personal", "Open localhost:8080/docs and check the 429 example renders.", "localhost:8080/docs refused the connection").run("run-7").created(c.ago(mins(50))),
        a(A_EXPLORER2, Some(A_LEADER), "explorer", 2, Held, "work", "Read the open Linear issues about rate limits.", "Waiting for tool server linear: sign-in needed on work").run("run-7").created(c.ago(mins(20))),
        a(A_EXPLORER3, Some(A_LEADER), "explorer", 3, Idle, "personal", "Find where API keys are validated.", "Idle: reported where API keys are checked").run("run-7").created(c.ago(mins(75))),
        a(A_DEV3, Some(A_LEADER), "developer", 3, Idle, "personal", "Push the limiter branch and confirm the CI run is green.", "waiting for the CI run of the limiter branch").run("run-7").created(c.ago(mins(40))),
        a(A_DEV4, Some(A_LEADER), "developer", 4, Running, "personal", "Package 3: response headers.", "Editing src/http/body.rs: the 429 body").run("run-7").created(c.ago(mins(95))).branch("metal/run-7/developer-4").tier(Tier::Mechanical, Some("claude-haiku-5-5")).task(15),
        a(A_DEV5, Some(A_LEADER), "developer", 5, Running, "personal", "Package 4: Redis store wiring.", "Editing src/limits/pool/mod.rs: retries").run("run-7").created(c.ago(mins(95))).branch("metal/run-7/developer-5").tier(Tier::Hard, None).task(16),
        a(A_SEARCH2, Some(A_MASTER), "websearch", 2, Starting, "personal", "Find how other services word their 429 bodies.", "starting").run("run-7").created(c.ago(20)),
    ];
    // How the closed agents ended: a Master that finished normally has none; Planner #1 of run-5 ended without calling `report`.
    for agent in list.iter_mut() {
        agent.ending = match agent.status {
            Done if agent.parent_id.is_none() => None,
            Done if agent.id == "a8" => Some(s("unreported")),
            Done => Some(s("reported")),
            Error => Some(s("failed")),
            Stopped => Some(s("stopped")),
            _ => None,
        };
    }
    // The context size of each agent's last turn: Master's has grown past 150k (amber in the Agent panel), the others are smaller; agents that have not started have none.
    for agent in list.iter_mut() {
        if matches!(agent.status, Starting | Queued | Held) {
            continue;
        }
        let n: u64 = agent.id.trim_start_matches('a').parse().unwrap_or(1);
        agent.context_tokens = Some(if agent.id == A_MASTER { 158_400 } else { 14_000 + 9_300 * (n % 9) });
    }
    // Developer #3 called `wait` for a CI run and is idle until it ends or the timer fires.
    if let Some(dev3) = list.iter_mut().find(|a| a.id == A_DEV3) {
        dev3.waiting = Some(Waiting { reason: s("the CI run of the limiter branch"), until: Some(c.ahead(mins(25))) });
    }
    // Developer #2 works on task 7, "Redis counter store behind CounterStore".
    if let Some(dev2) = list.iter_mut().find(|a| a.id == A_DEV2) {
        dev2.task_id = Some(7);
    }
    // Explorer #2 of run-5 reported, was reopened once to list the pull requests again and reported again: its card says "reopened ×1".
    if let Some(explorer) = list.iter_mut().find(|a| a.id == "a9") {
        explorer.reopened = 1;
    }
    set_depths(&mut list);
    list
}

// ---- transcripts -----------------------------------------------------------------------------

struct Log<'a> {
    c: &'a Clock,
    id: &'a str,
    events: Vec<AgentEvent>,
}

impl<'a> Log<'a> {
    fn new(c: &'a Clock, id: &'a str) -> Self {
        Self { c, id, events: Vec::new() }
    }

    fn push(mut self, ago: i64, kind: EventKind, text: &str, tool: Option<&str>, from: Option<&str>) -> Self {
        let seq = self.events.len() as u32 + 1;
        self.events.push(AgentEvent { agent_id: s(self.id), seq, time: self.c.ago(ago), kind, text: s(text), tool: tool.map(String::from), from: from.map(String::from), block_id: None, call_id: None, attachments: vec![] });
        self
    }

    /// A message to the agent: from the user when `from` is `None`.
    fn user(self, ago: i64, text: &str, from: Option<&str>) -> Self {
        self.push(ago, EventKind::User, text, None, from)
    }
    fn said(self, ago: i64, text: &str) -> Self {
        self.push(ago, EventKind::Assistant, text, None, None)
    }
    fn tool(self, ago: i64, tool: &str, text: &str) -> Self {
        self.push(ago, EventKind::Tool, text, Some(tool), None)
    }
    fn tool_result(self, ago: i64, tool: &str, text: &str) -> Self {
        self.push(ago, EventKind::ToolResult, text, Some(tool), None)
    }
    fn turn(self, ago: i64, text: &str) -> Self {
        self.push(ago, EventKind::Result, text, None, None)
    }
    fn system(self, ago: i64, text: &str) -> Self {
        self.push(ago, EventKind::System, text, None, None)
    }
    fn error(self, ago: i64, text: &str) -> Self {
        self.push(ago, EventKind::Error, text, None, None)
    }
    /// Gives the last line the id of its tool call.
    fn with_call(mut self, call: &str) -> Self {
        if let Some(last) = self.events.last_mut() {
            last.call_id = Some(s(call));
        }
        self
    }
    /// A tool call with its id.
    fn call(self, ago: i64, call: &str, tool: &str, text: &str) -> Self {
        self.tool(ago, tool, text).with_call(call)
    }
    /// The result of the call with that id.
    fn answer(self, ago: i64, call: &str, tool: &str, text: &str) -> Self {
        self.tool_result(ago, tool, text).with_call(call)
    }
    /// The call with that id failed.
    fn fail(self, ago: i64, call: &str, tool: &str, text: &str) -> Self {
        self.push(ago, EventKind::Error, text, Some(tool), None).with_call(call)
    }
    /// A message of the user's with an image.
    fn user_image(mut self, ago: i64, text: &str, path: &str, name: &str) -> Self {
        self = self.user(ago, text, None);
        if let Some(last) = self.events.last_mut() {
            last.attachments = vec![Attachment { path: s(path), name: s(name), media_type: s("image/png") }];
        }
        self
    }
    fn done(self) -> (String, Vec<AgentEvent>) {
        (s(self.id), self.events)
    }
}

/// A small PNG for the user's message with an image; written to the temp folder on first use.
const DEMO_IMAGE: &[u8] = include_bytes!("demo_image.png");

/// Where the sample image lives on disk (the chat draws and opens it from there).
pub fn demo_image_path() -> String {
    let dir = std::env::temp_dir().join("metal-demo");
    let path = dir.join("429-body.png");
    if std::fs::metadata(&path).map(|m| m.len() as usize).ok() != Some(DEMO_IMAGE.len()) {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(&path, DEMO_IMAGE);
    }
    path.to_string_lossy().into_owned()
}

/// The message waiting for Master, which is busy.
fn queues(c: &Clock) -> Vec<AgentQueue> {
    vec![AgentQueue {
        agent_id: s(A_MASTER),
        items: vec![QueuedMessage { id: s("q1"), text: s("Also add the `X-RateLimit-Remaining` header to every response, not only to the 429s."), attachments: vec![], time: c.ago(mins(3)) }],
    }]
}

fn events(c: &Clock) -> HashMap<String, Vec<AgentEvent>> {
    let resume = c.clock_ahead(mins(34));
    let paused_at = c.clock_ahead(-mins(26));
    let master = Log::new(c, A_MASTER)
        .user(mins(128), "Add per-key rate limiting to the public API. Counters in Redis, 60 requests a minute per API key, `429` with `Retry-After` when it is exceeded. Leave `/admin` alone.", None)
        .call(mins(127), "toolu_m01", "read_file", "read_file docs/api.md")
        .answer(mins(127) - 4, "toolu_m01", "read_file", "docs/api.md \u{b7} 212 lines")
        .call(mins(127) - 20, "toolu_m02", "read_file", "read_file src/http/mod.rs")
        .answer(mins(127) - 24, "toolu_m02", "read_file", "src/http/mod.rs \u{b7} 148 lines")
        .said(
            mins(126),
            "Here is the plan. I will hand it to a **Leader** and keep you posted:\n\n1. Map the middleware stack in `src/http` and where API keys are checked.\n2. Write `plan.md` with the key scheme and the crate choice.\n3. Build the Redis counter store behind `trait CounterStore`, then the keyed middleware.\n4. Test against a local Redis and review the diff.\n\nDevelopers run on `personal`. Tester and Reviewer run on `work`, so `personal` keeps its headroom.",
        )
        .call(mins(125) + 10, "toolu_m03", "spawn_agent", "spawn_agent Leader #1 · Leader · sonnet · high")
        .answer(mins(125) + 8, "toolu_m03", "spawn_agent", "Leader #1 started")
        .turn(mins(125), "Turn 1 · 18k tokens · 42s")
        .user_image(mins(100), "The 429 body in this screenshot is what the docs should show. Match it.", &demo_image_path(), "429-body.png")
        .call(mins(99), "toolu_m04", "Read", "Read src/http/errors.rs")
        .answer(mins(99) - 3, "toolu_m04", "Read", "src/http/errors.rs \u{b7} 96 lines")
        .call(mins(98), "toolu_m05", "Grep", "Grep: Retry-After in src")
        .answer(mins(98) - 3, "toolu_m05", "Grep", "2 matches in 1 file")
        .call(mins(97), "toolu_m06", "Read", "Read docs/errors.md")
        .answer(mins(97) - 3, "toolu_m06", "Read", "docs/errors.md \u{b7} 54 lines")
        .call(mins(96), "toolu_m07", "Bash", "Bash: cargo test -p harbor-http errors::")
        .fail(mins(96) - 20, "toolu_m07", "Bash", "error: could not compile `harbor-http`: expected `;`, found `}` in src/http/errors.rs:41")
        .call(mins(95), "toolu_m08", "Bash", "Bash: git diff --stat")
        .answer(mins(95) - 3, "toolu_m08", "Bash", "2 files changed, 18 insertions(+), 3 deletions(-)")
        .call(mins(94), "toolu_m09", "Grep", "Grep: 429 in docs")
        .answer(mins(94) - 3, "toolu_m09", "Grep", "5 matches in 2 files")
        .call(mins(93), "toolu_m10", "Read", "Read docs/api.md")
        .answer(mins(93) - 3, "toolu_m10", "Read", "docs/api.md \u{b7} 212 lines")
        .said(mins(92), "The docs already show a `429` with a `Retry-After` header; your screenshot adds a JSON body. I will have the Leader match it in `src/http/errors.rs` and in `docs/errors.md`.")
        .said(
            mins(62),
            "Status after an hour:\n\n1. **Developer #2** has the Redis store compiling; the counter and its expiry go through one `MULTI`.\n2. **Developer #1** waits on you: it wants to run `cargo add governor@0.6 --features dashmap`.\n3. **WebSearch #1** is still comparing `governor` and `tower-governor`.\n\nNothing needs a decision from me.",
        )
        .said(
            mins(35),
            &format!("`work` reached its 5-hour limit at {paused_at}. **Tester #1** is paused and **Reviewer #1** is queued. I won't switch accounts. They resume at {resume}, or resume `work` now from the run panel."),
        )
        .call(mins(33), "toolu_m11", "ask_agent", "ask_agent Tester #1 · \"status of limits:: integration run?\"")
        .answer(mins(33) - 6, "toolu_m11", "ask_agent", "Tester #1: paused, the `work` account reached its limit; the integration run has not started.")
        .error(mins(30), "WebChrome #1 failed: localhost:8080/docs refused the connection.")
        .system(mins(20), "Explorer #2 is held: tool server `linear` needs sign-in on `work`. It's in Needs you.")
        .user(mins(12), "Which crate did you pick for the limiter?\n1. say why it beats the other one\n2. if it needs a Redis client that is not a dependency yet, name the crate and the version you would add to the workspace\n3. keep `/admin` out of it", None)
        .call(mins(12) - 15, "toolu_m12", "agent_status", "agent_status WebSearch #1")
        .answer(mins(12) - 18, "toolu_m12", "agent_status", "WebSearch #1 \u{b7} running \u{b7} comparing governor and tower-governor")
        .said(
            mins(11),
            "Not decided yet. **WebSearch #1** is comparing two options:\n\n1. `governor`: a keyed limiter on `dashmap`, no global lock.\n2. `tower-governor`: the same, as a `tower` layer.\n\nLeader #1 will ask you first when `cargo add` needs approval.",
        )
        .call(30, "toolu_m13", "spawn_agent", "spawn_agent WebSearch #2 · WebSearch · haiku · medium")
        .done();

    let leader = Log::new(c, A_LEADER)
        .user(mins(125), "Own this work from plan to verified change: per-key rate limiting, Redis counters, `429` with `Retry-After`. `/admin` stays open.", Some("Master"))
        .tool(mins(124), "spawn_agent", "spawn_agent Explorer #1 · Explorer · haiku · low")
        .user(mins(118), "Result from Explorer #1: The limiter belongs in `src/middleware`; counters need a Redis client that is not a dependency yet.", Some("Explorer #1"))
        .tool(mins(117), "spawn_agent", "spawn_agent Planner #1 · Planner · opus · high")
        .user(mins(112), "Result from Planner #1: plan.md, 4 steps.", Some("Planner #1"))
        .tool(mins(110), "spawn_agent", "spawn_agent WebSearch #1 · WebSearch · haiku · medium")
        .tool(mins(108), "spawn_agent", "spawn_agent Developer #1 · Developer · sonnet · high")
        .tool(mins(108) - 5, "spawn_agent", "spawn_agent Developer #2 · Developer · sonnet · high · own worktree")
        .said(mins(106), "Split of the work: Developer #2 builds the Redis store behind `CounterStore`, Developer #1 builds the keyed middleware on top of it.")
        .tool(mins(5), "ask_user", "ask_user: Requests without an API key: per IP (60/min), or reject them with 401?")
        .turn(mins(5) - 4, "Turn 9 · 52k tokens · 2m 03s")
        .done();

    let planner = Log::new(c, A_PLANNER)
        .user(mins(117), "Write plan.md: key scheme, crate choice and the work items to build in parallel.", Some("Leader #1"))
        .tool(mins(116), "Grep", "Grep: Router::new in src")
        .tool(mins(115), "Read", "Read docs/api.md")
        .tool(mins(114), "artifact_put", "artifact_put plan.md")
        .said(mins(113), "Counters live in Redis as `rl:{api_key}:{window_start}`. Three work items can run in parallel: the store, the middleware and the 429 body.")
        .turn(mins(112), "Turn 3 · 29k tokens · 1m 40s")
        .done();

    let explorer1 = Log::new(c, A_EXPLORER1)
        .user(mins(121), "Map the middleware stack in `src/http` and where API keys are checked.", Some("Leader #1"))
        .tool(mins(120), "Glob", "Glob src/http/**/*.rs")
        .tool(mins(120) - 20, "Read", "Read src/http/mod.rs")
        .tool(mins(119), "Grep", "Grep: fn check_key in src")
        .said(mins(118) + 20, "Order is request-id, auth, then the router. Keys are checked in `src/http/auth.rs:42`.")
        .turn(mins(118), "Turn 2 · 11k tokens · 38s")
        .done();

    let dev1 = Log::new(c, A_DEV1)
        .user(mins(108), "Build the keyed limiter middleware in `src/http/limits.rs`. Developer #2 owns the Redis store.", Some("Leader #1"))
        .tool(mins(107), "Read", "Read src/http/mod.rs")
        .tool(mins(104), "write_note", "write_note notes/http-layers.md")
        .tool(mins(98), "ask_agent", "ask_agent WebSearch #1 · \"Does governor support a keyed limiter without a global lock?\"")
        .tool(mins(80), "ask_agent", "ask_agent WebSearch #1 · \"Which crate version matches our MSRV 1.74?\"")
        .tool(mins(45), "ask_agent", "ask_agent WebSearch #1 · \"Does tower-governor expose the key extractor as a trait?\"")
        .said(mins(4), "`governor` fits: keyed state, no global lock. I need it as a dependency before I can write the layer.")
        .tool(mins(3), "Bash", "Bash(cargo add governor@0.6 --features dashmap)")
        .system(mins(3) - 1, "Waiting for your approval.")
        .done();

    let dev2 = Log::new(c, A_DEV2)
        .user(mins(108), "Build the Redis store behind `trait CounterStore`; Developer #1 owns the middleware.", Some("Leader #1"))
        .tool(mins(107), "Read", "Read src/limits/mod.rs")
        .tool(mins(104), "write_note", "write_note notes/dev-conventions.md")
        .tool(mins(98), "Edit", "Edit src/limits/store.rs +88 −12")
        .said(mins(97), "Using one MULTI so the counter and its expiry can't drift apart.")
        .turn(mins(96), "Turn 6 · 41k tokens · 1m 12s")
        .user(mins(70), "Add TTL jitter so the keys don't all expire at the same second.", Some("Leader #1"))
        .tool(mins(69), "Edit", "Edit src/limits/store.rs +9 −1")
        .tool(mins(66), "Bash", "Bash(cargo test -p harbor-limits)")
        .tool_result(mins(65), "Bash", "test result: ok. 14 passed; 0 failed")
        .tool(mins(60), "ask_agent", "ask_agent Tester #1 · \"Is a local Redis running for the integration tests?\"")
        .tool(mins(2), "Edit", "Edit src/limits/store.rs +21 −4")
        .done();

    let tester1 = Log::new(c, A_TESTER1)
        .user(mins(68), "Run the integration tests against a local Redis. Report what fails.", Some("Leader #1"))
        .tool(mins(67), "Bash", "Bash(redis-cli ping)")
        .tool_result(mins(67) - 5, "Bash", "PONG")
        .tool(mins(64), "Bash", "Bash(cargo test --test limits_integration)")
        .system(mins(35), "Paused: work reached its 5-hour limit.")
        .done();

    let search1 = Log::new(c, A_SEARCH1)
        .user(mins(110), "Compare `governor` and `tower-governor`: keyed state, MSRV, maintenance.", Some("Leader #1"))
        .tool(mins(109), "WebSearch", "WebSearch: governor rust keyed rate limiter dashmap")
        .tool(mins(108), "WebFetch", "WebFetch docs.rs/governor/0.6")
        .said(mins(96), "Yes: `DefaultKeyedRateLimiter` shards its keys with `dashmap`, so there is no global lock.")
        .tool(mins(46), "WebSearch", "WebSearch: tower-governor key extractor trait")
        .said(mins(8), "`tower-governor` wraps `governor` as a `tower` layer and has a `KeyExtractor` trait. It is maintained, last release two weeks ago.")
        .done();

    let chrome1 = Log::new(c, A_CHROME1)
        .user(mins(50), "Open `localhost:8080/docs` and check that the 429 example renders.", Some("Leader #1"))
        .tool(mins(49), "new_page", "new_page localhost:8080/docs")
        .error(mins(30), "localhost:8080/docs refused the connection.")
        .done();

    let reviewer1 = Log::new(c, A_REVIEWER1).system(mins(45), "Queued: waiting for a free slot on work.").done();
    let explorer2 = Log::new(c, A_EXPLORER2).system(mins(20), "Held: tool server `linear` needs sign-in on `work`.").done();
    let explorer3 = Log::new(c, A_EXPLORER3)
        .user(mins(75), "Find where API keys are validated.", Some("Leader #1"))
        .tool(mins(74), "Grep", "Grep: fn check_key in src")
        .said(mins(73), "In `src/http/auth.rs:42`; a missing key returns `401` today.")
        .turn(mins(73) - 10, "Turn 2 · 9k tokens · 21s")
        .done();
    let search2 = Log::new(c, A_SEARCH2).system(10, "Starting.").done();
    let dev4 = Log::new(c, A_DEV4)
        .user(mins(95), "Package 3: response headers.", Some("Leader #1"))
        .tool(mins(60), "Edit", "Edit src/http/headers.rs +48 −0")
        .tool(mins(7), "Edit", "Edit src/http/body.rs +22 −3")
        .done();
    let dev5 = Log::new(c, A_DEV5)
        .user(mins(95), "Package 4: Redis store wiring.", Some("Leader #1"))
        .tool(mins(50), "Edit", "Edit src/limits/pool/mod.rs +71 −0")
        .tool(mins(4), "Edit", "Edit src/limits/pool/mod.rs +14 −2")
        .done();
    let dev3 = Log::new(c, A_DEV3)
        .user(mins(40), "Push the limiter branch and confirm the CI run is green.", Some("Leader #1"))
        .tool(mins(39), "Bash", "Bash: git push origin metal/run-7/limiter")
        .tool(mins(38), "wait", "wait: the CI run of the limiter branch · 25 min")
        .done();

    // Two past agents, so an agent of an earlier run has a transcript too.
    let past_master = Log::new(c, "a11")
        .user(mins(1700), "Add cursor pagination to `GET /v1/orders`.", None)
        .said(mins(1699), "I will start a **Leader** for it. The cursor is an opaque string, and `?after=` selects the page.")
        .tool(mins(1698), "spawn_agent", "spawn_agent Leader #1 · Leader · sonnet · high")
        .system(mins(1560), "Interrupted: Metal quit during Master's turn.")
        .done();
    let past_dev = Log::new(c, "a13")
        .user(mins(1680), "Write the cursor encoding and the `?after=` parameter.", Some("Leader #1"))
        .tool(mins(1675), "Edit", "Edit src/http/orders.rs +64 −3")
        .system(mins(1560), "Interrupted: Metal quit while editing.")
        .done();

    [master, leader, planner, explorer1, dev1, dev2, tester1, search1, chrome1, explorer2, explorer3, reviewer1, search2, dev3, dev4, dev5, past_master, past_dev].into_iter().collect()
}

// ---- needs you -------------------------------------------------------------------------------

fn approvals(c: &Clock) -> Vec<Approval> {
    let ap = |id: &str, agent: &str, name: &str, summary: &str, reason: &str, ago: i64, status| Approval {
        id: s(id),
        agent_id: s(agent),
        agent_name: s(name),
        tool: s("Bash"),
        summary: s(summary),
        reason: s(reason),
        time: c.ago(ago),
        status,
    };
    vec![
        ap("ap1", A_DEV1, "Developer #1", "Bash(cargo add governor@0.6 --features dashmap)", "Developer pre-approves cargo build, test and check, not cargo add.", mins(3), ApprovalStatus::Pending),
        ap("ap2", A_TESTER1, "Tester #1", "Bash(redis-cli ping)", "Not pre-approved for the Tester role.", mins(67), ApprovalStatus::Allowed),
        ap("ap3", A_DEV2, "Developer #2", "Bash(rm -rf target)", "Not pre-approved for the Developer role.", mins(88), ApprovalStatus::Denied),
    ]
}

fn questions(c: &Clock) -> Vec<Question> {
    vec![
        Question {
            id: s("q1"),
            agent_id: s(A_LEADER),
            agent_name: s("Leader #1"),
            text: s("Requests without an API key: limit them per IP (60/min), or reject them with 401?"),
            time: c.ago(mins(5)),
            status: QuestionStatus::Pending,
            answer: None,
        },
        Question {
            id: s("q2"),
            agent_id: s(A_LEADER),
            agent_name: s("Leader #1"),
            text: s("Which Redis version should the counter store target?"),
            time: c.ago(mins(100)),
            status: QuestionStatus::Answered,
            answer: Some(s("Redis 7, the same as the staging cluster.")),
        },
    ]
}

fn holds(c: &Clock) -> Vec<Hold> {
    vec![
        Hold {
            id: s("h1"),
            agent_id: s(A_EXPLORER2),
            agent_name: s("Explorer #2"),
            server: s("linear"),
            account: s("work"),
            reason: s("Explorer #2 needs linear, which has no sign-in for the work account."),
            time: c.ago(mins(20)),
            status: HoldStatus::Open,
            resolved_at: None,
        },
        Hold {
            id: s("h2"),
            agent_id: s(A_EXPLORER1),
            agent_name: s("Explorer #1"),
            server: s("linear"),
            account: s("personal"),
            reason: s("Explorer #1 needs linear, which is not connected for the personal account."),
            time: c.ago(mins(122)),
            status: HoldStatus::Connected,
            resolved_at: Some(c.ago(mins(121) + 30)),
        },
    ]
}

// ---- accounts, limits, tool servers ----------------------------------------------------------

fn accounts(c: &Clock) -> Vec<AccountState> {
    let window = |kind: &str, percent: f64, resets_at: String| UsageWindow { kind: s(kind), percent, resets_at: Some(resets_at) };
    vec![
        AccountState {
            name: s("personal"),
            config_dir: s("/Users/demo/.claude"),
            plan: Some(s("max")),
            ok: true,
            checked: true,
            problem: None,
            usage: vec![window("session", 62., c.ahead(mins(170))), window("weekly_all", 41., c.day(-5, 9, 0))],
            paused: false,
            pause_reason: None,
            resumes_at: None,
            active: 7,
            queued: 0,
        },
        AccountState {
            name: s("work"),
            config_dir: s("/Users/demo/.claude-work"),
            plan: Some(s("team")),
            ok: true,
            checked: true,
            problem: None,
            usage: vec![window("session", 100., c.ahead(mins(34))), window("weekly_all", 77., c.day(-5, 9, 0))],
            paused: true,
            pause_reason: Some(s("usage is at 100% of the session window (pause threshold 80%)")),
            resumes_at: Some(c.ahead(mins(34))),
            active: 0,
            queued: 1,
        },
    ]
}

fn limits() -> (Limits, LimitLayers) {
    use std::collections::BTreeMap;
    let by_account = |personal: u32| BTreeMap::from([(s("personal"), personal), (s("work"), 4)]);
    let merged = Limits {
        max_depth: 3,
        max_concurrent: 8,
        max_concurrent_by_account: by_account(8),
        fan_out_approval: 9,
        pause_at_percent: 80.,
        asks_per_pair: 5,
        ask_timeout_minutes: 10,
        max_wait_minutes: 120,
        note_budget_chars: 6000,
        note_unread_runs: 20,
        cleanup_unread_days: 14,
        trash_days: 30,
    };
    let layers = LimitLayers {
        global: PartialLimits {
            max_depth: Some(3),
            max_concurrent: Some(8),
            max_concurrent_by_account: Some(by_account(6)),
            fan_out_approval: Some(9),
            pause_at_percent: Some(90.),
            asks_per_pair: Some(5),
            ask_timeout_minutes: Some(10),
            max_wait_minutes: Some(120),
            note_budget_chars: Some(6000),
            note_unread_runs: Some(20),
            cleanup_unread_days: Some(14),
            trash_days: Some(30),
        },
        project: PartialLimits { max_concurrent_by_account: Some(BTreeMap::from([(s("personal"), 8)])), pause_at_percent: Some(80.), ..Default::default() },
    };
    (merged, layers)
}

fn mcp_servers(c: &Clock) -> Vec<McpServer> {
    let conn = |account: &str, state, detail: Option<&str>| McpConnection {
        account: s(account),
        state,
        detail: detail.map(String::from),
        checked_at: Some(c.ago(mins(9))),
        missing_secrets: vec![],
    };
    let used = |role: &str, title: &str, optional| McpUse { role: s(role), title: s(title), optional };
    vec![
        McpServer {
            name: s("github"),
            source: McpSource::Global,
            kind: McpKind::Http,
            address: s("https://mcp.github.example/mcp"),
            auth: McpAuth::Browser,
            secret_keys: vec![],
            tools: strings(&["create_pull_request", "get_file", "list_issues", "list_pull_requests", "add_comment"]),
            used_by: vec![used("developer", "Developer", true)],
            connections: vec![conn("personal", McpConnState::Connected, None), conn("work", McpConnState::Connected, None)],
            layers: vec![McpSource::Builtin, McpSource::Global],
            path: s("/Users/demo/.config/metal/registry/mcp.toml"),
        },
        McpServer {
            name: s("linear"),
            source: McpSource::Project,
            kind: McpKind::Http,
            address: s("https://mcp.linear.example/mcp"),
            auth: McpAuth::Browser,
            secret_keys: vec![],
            tools: strings(&["list_issues", "get_issue", "create_issue", "update_issue"]),
            used_by: vec![used("explorer", "Explorer", false)],
            connections: vec![conn("personal", McpConnState::Connected, None), conn("work", McpConnState::NeedsLogin, Some("No sign-in stored for this account."))],
            layers: vec![McpSource::Project],
            path: format!("{PROJECT}/.metal/mcp.toml"),
        },
    ]
}

// ---- messages --------------------------------------------------------------------------------

fn messages(c: &Clock) -> Vec<Message> {
    let mut list: Vec<Message> = Vec::new();
    let mut add = |ago: i64, kind: MessageKind, from: (Option<&str>, &str), to: (Option<&str>, &str), text: &str| {
        let seq = list.len() as i64 + 1;
        list.push(Message { seq, time: c.ago(ago), from_id: from.0.map(String::from), from: s(from.1), to_id: to.0.map(String::from), to: s(to.1), kind, text: s(text) });
    };
    use MessageKind::*;
    let (master, leader, planner) = ((Some(A_MASTER), "Master"), (Some(A_LEADER), "Leader #1"), (Some(A_PLANNER), "Planner #1"));
    let (explorer, dev1, dev2) = ((Some(A_EXPLORER1), "Explorer #1"), (Some(A_DEV1), "Developer #1"), (Some(A_DEV2), "Developer #2"));
    let (search, tester, chrome) = ((Some(A_SEARCH1), "WebSearch #1"), (Some(A_TESTER1), "Tester #1"), (Some(A_CHROME1), "WebChrome #1"));
    let you = (None, "You");
    add(mins(125), Spawn, master, leader, "Leader · sonnet · high");
    add(mins(121), Spawn, leader, explorer, "Explorer · haiku · low");
    add(mins(118), Result, explorer, leader, "The middleware stack is request-id, auth, router; keys are checked in src/http/auth.rs:42.");
    add(mins(117), Spawn, leader, planner, "Planner · opus · high");
    add(mins(114), Artifact, planner, (None, "Artifacts"), "plan.md");
    add(mins(112), Result, planner, leader, "Plan written: 4 steps, INCR + EXPIRE per key and window.");
    add(mins(110), Spawn, leader, search, "WebSearch · haiku · medium");
    add(mins(108), Spawn, leader, dev1, "Developer · sonnet · high");
    add(mins(108) - 5, Spawn, leader, dev2, "Developer · sonnet · high · own worktree");
    add(mins(104), Memory, dev2, (None, "Shared notes"), "notes/dev-conventions.md");
    add(mins(98), Ask, dev1, search, "Does governor support a keyed limiter without a global lock?");
    add(mins(96), Reply, search, dev1, "Yes: DefaultKeyedRateLimiter shards its keys with dashmap.");
    add(mins(90), Ask, leader, dev2, "Is the store behind CounterStore yet, so Developer #1 can use it?");
    add(mins(88), Reply, dev2, leader, "Store compiles; MULTI keeps INCR and EXPIRE together.");
    add(mins(80), Ask, dev1, search, "Which governor version matches our MSRV 1.74?");
    add(mins(78), Reply, search, dev1, "governor 0.6 needs Rust 1.65 or newer.");
    add(mins(70), Ask, leader, dev2, "Add TTL jitter so the keys don't all expire at the same second.");
    add(mins(68), Spawn, leader, tester, "Tester · sonnet · low · on work");
    add(mins(60), Ask, dev2, tester, "Is a local Redis running for the integration tests?");
    add(mins(55), Memory, leader, (None, "Shared notes"), "notes/limits-decisions.md");
    add(mins(45), Ask, dev1, search, "Does tower-governor expose the key extractor as a trait?");
    add(mins(30), Result, chrome, leader, "Failed: localhost:8080/docs refused the connection");
    add(mins(5), You, leader, you, "Requests without an API key: per IP, or reject with 401?");
    add(mins(3), You, dev1, you, "Approval: Bash(cargo add governor@0.6 --features dashmap)");
    list
}

// ---- tasks -----------------------------------------------------------------------------------

fn tasks(c: &Clock) -> Vec<Task> {
    let mut list: Vec<Task> = Vec::new();
    let mut add = |title: &str, detail: Option<&str>, status: TaskStatus, owner: Option<(&str, &str)>, by: &str, note: Option<&str>, created: i64, updated: i64| {
        let id = list.len() as u64 + 1;
        list.push(Task {
            id,
            title: s(title),
            detail: detail.map(String::from),
            status,
            owner_id: owner.map(|o| s(o.0)),
            owner: owner.map(|o| s(o.1)),
            created_by: s(by),
            note: note.map(String::from),
            created_at: c.ago(created),
            updated_at: c.ago(updated),
            needs: Vec::new(),
            files: Vec::new(),
            tier: None,
            design: Default::default(),
            needs_design: false,
        });
    };
    use TaskStatus::*;
    let dev1 = Some((A_DEV1, "Developer #1"));
    let dev2 = Some((A_DEV2, "Developer #2"));
    // Done, oldest first (the board lists them newest first).
    add("Map the middleware stack in src/http", None, Done, Some((A_EXPLORER1, "Explorer #1")), "Leader #1", Some("Order is request-id, auth, router."), mins(124), mins(118));
    add("Write plan.md", Some("Key scheme, crate choice and the work items."), Done, Some((A_PLANNER, "Planner #1")), "Leader #1", None, mins(120), mins(112));
    add("Find where API keys are validated", None, Done, Some((A_EXPLORER3, "Explorer #3")), "Leader #1", Some("src/http/auth.rs:42"), mins(80), mins(73));
    add("Decide the key scheme for the counters", None, Done, Some((A_LEADER, "Leader #1")), "Master", Some("rl:{api_key}:{window_start}, 60 s windows."), mins(118), mins(104));
    add("Pin the redis crate version", None, Done, dev2, "Leader #1", Some("redis 0.27, with the tokio feature."), mins(107), mins(100));
    add("Document the env vars in README", Some("RATE_LIMIT_REDIS_URL and RATE_LIMIT_WINDOW."), Done, None, "You", None, mins(300), mins(280));
    add("Redis counter store behind CounterStore", Some("INCR and EXPIRE in one MULTI, with TTL jitter."), Doing, dev2, "Leader #1", Some("MULTI for INCR + EXPIRE done; adding TTL jitter"), mins(108), mins(6));
    add("Keyed limiter middleware", Some("A tower layer in src/http/limits.rs."), Doing, dev1, "Leader #1", Some("Waiting for approval to add governor"), mins(108), mins(3));
    add("Compare limiter crates", Some("governor and tower-governor: keyed state, MSRV, maintenance."), Doing, Some((A_SEARCH1, "WebSearch #1")), "Leader #1", Some("governor fits; checking tower-governor's key extractor"), mins(110), mins(8));
    add("Integration tests against Redis", None, Blocked, Some((A_TESTER1, "Tester #1")), "Leader #1", Some(&format!("work account paused until {}", c.clock_ahead(mins(34)))), mins(68), mins(35));
    add("Add X-RateLimit-* headers to responses", Some("Limit, remaining and reset on every response."), Todo, dev1, "Leader #1", Some("Starts after governor lands"), mins(100), mins(100));
    add("Load test with k6 at 2× peak", Some("A script under tests/load, run against staging."), Todo, None, "You", None, mins(60), mins(60));
    // The feature split into six packages (Leader #1, feature branch metal/run-7/feature-1).
    let dev4 = Some((A_DEV4, "Developer #4"));
    let dev5 = Some((A_DEV5, "Developer #5"));
    let leader = Some((A_LEADER, "Leader #1"));
    add("Package 1: limiter contract", Some("The CounterStore trait and the limiter types the other packages build on."), Done, leader, "Leader #1", Some("Merged into the feature branch"), mins(100), mins(70));
    add("Package 2: config and env parsing", None, Done, Some((A_DEV3, "Developer #3")), "Leader #1", Some("Merged into the feature branch"), mins(95), mins(55));
    add("Package 3: response headers", Some("X-RateLimit-* and Retry-After on every response."), Doing, dev4, "Leader #1", Some("Headers done; writing the 429 body"), mins(95), mins(7));
    add("Package 4: Redis store wiring", Some("Connect the CounterStore to the pool; fall back when Redis is down."), Doing, dev5, "Leader #1", Some("Pool and fallback in place; adding retries"), mins(95), mins(4));
    add("Package 5: admin bypass", Some("/admin stays open."), Blocked, None, "Leader #1", Some("conflict with metal/run-7/feature-1: src/http/limits.rs"), mins(90), mins(25));
    add("Package 6: docs and load test", Some("Needs the config and the headers in place."), Todo, None, "Leader #1", None, mins(90), mins(90));
    add("Limits settings screen", Some("Per-minute and burst inputs in Settings. New screen: mockups first."), Todo, None, "Leader #1", Some("Waits for the mockups to be approved"), mins(50), mins(50));
    add("Rate limit docs banner", Some("A banner on the rate limits docs page."), Todo, None, "Leader #1", None, mins(50), mins(40));
    drop(add);
    let set = |list: &mut Vec<Task>, id: u64, needs: &[u64], files: &[&str], tier: Option<Tier>| {
        let t = list.iter_mut().find(|t| t.id == id).expect("known task");
        t.needs = needs.to_vec();
        t.files = files.iter().map(|f| s(f)).collect();
        t.tier = tier;
    };
    set(&mut list, 13, &[], &["src/limits/mod.rs", "src/limits/types.rs"], Some(Tier::Hard));
    set(&mut list, 14, &[13], &["src/config.rs"], None);
    set(&mut list, 15, &[13], &["src/http/headers.rs", "src/http/limits.rs", "src/http/body.rs", "tests/headers.rs"], Some(Tier::Mechanical));
    set(&mut list, 16, &[13], &["src/limits/pool/", "src/limits/store.rs"], None);
    set(&mut list, 17, &[13], &["src/http/limits.rs"], None);
    set(&mut list, 18, &[14, 15], &["README.md"], None);
    list[18].design = TaskDesign::Required;
    list[19].design = TaskDesign::Approved;
    list
}

// ---- notes and artifacts ---------------------------------------------------------------------

/// One version of a note: minutes ago, who wrote it (id, name) and the text.
type Ver = (i64, Option<&'static str>, &'static str, &'static str);

struct NoteSpec {
    scope: NoteScope,
    role: Option<&'static str>,
    path: &'static str,
    title: &'static str,
    /// Newest first.
    versions: Vec<Ver>,
    /// (agent id, name, minutes ago)
    readers: Vec<(Option<&'static str>, &'static str, i64)>,
}

const DEV_CONVENTIONS_V3: &str = r#"# Dev conventions for rate limiting

- Redis keys: `rl:{api_key}:{window_start}`, window 60 s.
- One `MULTI` for `INCR` + `EXPIRE`.
- Never call Redis on the request path without a 50 ms timeout.
- Return `429` with `Retry-After`; body `{"error":"rate_limited"}`.
- Add ±5 s jitter to `EXPIRE` so the keys do not expire together.

## Open
- Anonymous calls: per IP or 401. Leader #1 asked the user.
"#;

const DEV_CONVENTIONS_V2: &str = r#"# Dev conventions for rate limiting

- Redis keys: `rl:{api_key}:{window_start}`, window 60 s.
- One `MULTI` for `INCR` + `EXPIRE`.
- Never call Redis on the request path without a 50 ms timeout.
- Return `429` with `Retry-After`; body `{"error":"rate_limited"}`.
- Errors are `ApiError`, rendered as JSON.
"#;

const DEV_CONVENTIONS_V1: &str = r#"# Dev conventions

- Handlers live in `src/http/*.rs`, one file per resource.
- Errors are `ApiError`, rendered as JSON.
- Tests sit next to the code in `mod tests`.
"#;

fn note_specs() -> Vec<NoteSpec> {
    use NoteScope::*;
    vec![
        NoteSpec {
            scope: Shared,
            role: None,
            path: "notes/dev-conventions.md",
            title: "Dev conventions for rate limiting",
            versions: vec![(mins(60), Some(A_DEV2), "Developer #2", DEV_CONVENTIONS_V3), (mins(104), Some(A_DEV2), "Developer #2", DEV_CONVENTIONS_V2), (mins(119), Some(A_EXPLORER1), "Explorer #1", DEV_CONVENTIONS_V1)],
            readers: vec![(Some(A_DEV1), "Developer #1", mins(50)), (Some(A_TESTER1), "Tester #1", mins(64)), (Some(A_LEADER), "Leader #1", mins(55))],
        },
        NoteSpec {
            scope: Shared,
            role: None,
            path: "notes/limits-decisions.md",
            title: "Limits: decisions so far",
            versions: vec![
                (mins(55), Some(A_LEADER), "Leader #1", "# Limits: decisions so far\n\n- Window: 60 s fixed, per API key.\n- Store: Redis 7 behind `CounterStore`.\n- Crate for the middleware: `governor` 0.6 (WebSearch #1 confirmed MSRV 1.65).\n- `/admin` is not limited.\n"),
                (mins(100), None, "You", "# Limits: decisions so far\n\n- Window: 60 s fixed, per API key.\n- Store: Redis 7 behind `CounterStore`.\n- `/admin` is not limited.\n"),
                (mins(115), Some(A_PLANNER), "Planner #1", "# Limits: decisions so far\n\n- Window: 60 s sliding, per API key.\n- Store: Redis behind `CounterStore`.\n"),
            ],
            readers: vec![(Some(A_DEV1), "Developer #1", mins(40)), (Some(A_DEV2), "Developer #2", mins(30))],
        },
        NoteSpec {
            scope: Shared,
            role: None,
            path: "notes/http-layers.md",
            title: "The HTTP layers in harbor",
            versions: vec![
                (mins(104), Some(A_DEV1), "Developer #1", "# The HTTP layers in harbor\n\nOrder, outermost first:\n\n1. request-id (`src/http/request_id.rs`)\n2. auth (`src/http/auth.rs`, keys checked at line 42)\n3. router\n\nThe limiter goes between auth and the router, so it can see the key.\n"),
                (mins(118), Some(A_EXPLORER1), "Explorer #1", "# The HTTP layers in harbor\n\nOrder, outermost first:\n\n1. request-id\n2. auth\n3. router\n"),
            ],
            readers: vec![(Some(A_DEV2), "Developer #2", mins(90))],
        },
        NoteSpec {
            scope: Shared,
            role: None,
            path: "notes/redis-local-setup.md",
            title: "Running Redis locally",
            versions: vec![
                (mins(67), Some(A_TESTER1), "Tester #1", "# Running Redis locally\n\n- `brew services start redis` (Redis 7).\n- `redis-cli ping` must answer `PONG`.\n- Tests use database 15 and flush it first.\n"),
                (mins(300), None, "You", "# Running Redis locally\n\n- `brew services start redis`.\n"),
            ],
            readers: vec![(Some(A_DEV2), "Developer #2", mins(61))],
        },
        NoteSpec {
            scope: Role,
            role: Some("developer"),
            path: "build-commands.md",
            title: "Build commands that work here",
            versions: vec![
                (mins(60 * 24 * 6), None, "You", "# Build commands that work here\n\n- `cargo check -p harbor-http` takes 4 s; use it first.\n- `cargo test -p harbor-limits` needs Redis on localhost.\n- Never run `cargo clean`: a cold build is 7 minutes.\n"),
                (mins(60 * 24 * 12), None, "You", "# Build commands that work here\n\n- `cargo check` takes 40 s; run it per crate.\n- `cargo test` needs Redis on localhost.\n"),
                (mins(60 * 24 * 20), Some("a-old-dev"), "Developer #1", "# Build commands that work here\n\n- `cargo check`\n- `cargo test`\n"),
            ],
            readers: vec![(Some(A_DEV2), "Developer #2", mins(107)), (Some(A_DEV1), "Developer #1", mins(107))],
        },
        NoteSpec {
            scope: Role,
            role: Some("explorer"),
            path: "where-things-live.md",
            title: "Where things live",
            versions: vec![
                (mins(60 * 24 * 3), Some("a9"), "Explorer #2", "# Where things live\n\n- HTTP: `src/http`\n- Storage: `src/store`\n- Config: `src/config.rs`, read once at start\n- Migrations: `migrations/`, numbered\n"),
                (mins(60 * 24 * 9), Some("a-old-exp"), "Explorer #1", "# Where things live\n\n- HTTP: `src/http`\n- Storage: `src/store`\n"),
            ],
            readers: vec![(Some(A_EXPLORER1), "Explorer #1", mins(121))],
        },
        NoteSpec {
            scope: Role,
            role: Some("tester"),
            path: "ci-flakes.md",
            title: "Known flaky tests",
            versions: vec![
                (mins(60 * 24 * 4), Some("a5"), "Tester #2", "# Known flaky tests\n\n- `orders::cursor_roundtrip` fails once in ten runs; rerun it.\n- `limits_integration` fails when Redis is not on port 6379.\n"),
                (mins(60 * 24 * 11), Some("a-old-test"), "Tester #1", "# Known flaky tests\n\n- `orders::cursor_roundtrip` fails once in ten runs.\n"),
                (mins(60 * 24 * 18), None, "You", "# Known flaky tests\n\nNone known.\n"),
            ],
            readers: vec![(Some(A_TESTER1), "Tester #1", mins(68))],
        },
        NoteSpec {
            scope: Role,
            role: Some("reviewer"),
            path: "review-checklist.md",
            title: "Review checklist for harbor",
            versions: vec![
                (mins(60 * 24 * 3), Some("a10"), "Reviewer #2", "# Review checklist for harbor\n\n- Every new route has a test and an entry in `docs/api.md`.\n- No `unwrap()` outside tests.\n- Redis calls have a timeout.\n- Links in CHANGELOG.md resolve.\n"),
                (mins(60 * 24 * 8), None, "You", "# Review checklist for harbor\n\n- Every new route has a test.\n- No `unwrap()` outside tests.\n"),
            ],
            readers: vec![],
        },
    ]
}

type NoteVersions = Vec<((NoteScope, Option<String>, String), Vec<NoteVersion>)>;

fn notes(c: &Clock, specs: &[NoteSpec]) -> (Vec<Note>, NoteVersions) {
    let mut list = Vec::new();
    let mut histories = Vec::new();
    for spec in specs {
        let versions: Vec<NoteVersion> = spec
            .versions
            .iter()
            .map(|(ago, id, name, body)| NoteVersion { time: c.ago(*ago), agent_id: id.map(String::from), name: s(name), size: body.len() as u64, body: s(body) })
            .collect();
        let mut writers: Vec<Access> = Vec::new();
        for (ago, id, name, _) in &spec.versions {
            if !writers.iter().any(|w| w.name == *name) {
                writers.push(c.access(*id, name, *ago));
            }
        }
        list.push(Note {
            scope: spec.scope,
            role: spec.role.map(String::from),
            path: s(spec.path),
            title: s(spec.title),
            size: versions[0].size,
            updated_at: versions[0].time.clone(),
            writers,
            readers: spec.readers.iter().map(|(id, name, ago)| c.access(*id, name, *ago)).collect(),
            pinned: false,
            stale: false,
        });
        histories.push(((spec.scope, spec.role.map(String::from), s(spec.path)), versions));
    }
    (list, histories)
}

const PLAN_MD: &str = r#"# Plan: per-key rate limiting

## Goal
Limit the public API to 60 requests a minute per API key. `/admin` stays open.

## Key scheme
- Redis key `rl:{api_key}:{window_start}`, window 60 s.
- One `MULTI` with `INCR` and `EXPIRE`, so the counter and its expiry cannot drift apart.

## Steps
1. Add `trait CounterStore` and a Redis implementation in `src/limits/store.rs`.
2. Add the keyed limiter as a `tower` layer in `src/http/limits.rs`, between auth and the router.
3. Return `429` with `Retry-After` and the body `{"error":"rate_limited"}`.
4. Test against a local Redis; document the headers in `docs/api.md`.

## Open
- Requests without an API key: per IP, or `401`.
"#;

const REPORT_MD: &str = r#"# Limiter crates compared

| | governor 0.6 | tower-governor |
|---|---|---|
| Keyed state | yes, `dashmap` | yes, through governor |
| Global lock | none | none |
| MSRV | 1.65 | 1.70 |
| Last release | 3 months ago | 2 weeks ago |

**Recommendation:** `governor` for the limiter, wrapped in our own layer so the `429` body stays ours.

Sources: docs.rs/governor/0.6, docs.rs/tower_governor.
"#;

const DIFF_BODY: &str = r#"diff --git a/src/limits/store.rs b/src/limits/store.rs
--- a/src/limits/store.rs
+++ b/src/limits/store.rs
@@ -12,7 +12,12 @@ impl CounterStore for RedisStore {
     async fn hit(&self, key: &str, window: u64) -> Result<u32> {
-        let n: u32 = self.conn.incr(key, 1).await?;
-        self.conn.expire(key, window as i64).await?;
+        let mut pipe = redis::pipe();
+        pipe.atomic().incr(key, 1).expire(key, window as i64 + jitter());
+        let (n, _): (u32, bool) = pipe.query_async(&mut self.conn).await?;
         Ok(n)
     }
@@ -30,3 +35,9 @@ impl CounterStore for RedisStore {
+/// Up to five seconds, so the keys of one window do not expire in the same second.
+fn jitter() -> i64 {
+    rand::thread_rng().gen_range(-5..=5)
+}
+
 #[cfg(test)]
 mod tests {
"#;

const LOAD_TEST_JS: &str = "import http from 'k6/http';\n\nexport const options = { vus: 200, duration: '2m' };\n\nexport default function () {\n  http.get('https://staging.harbor.example/v1/orders', { headers: { 'X-Api-Key': 'demo' } });\n}\n";

fn screenshots(c: &Clock) -> Vec<Screenshot> {
    let shot = |id: &str, run: &str, agent: (&str, &str), screen: &str, title: &str, note: &str, status: ScreenshotStatus, waiting: bool, age: i64| Screenshot {
        id: id.into(),
        run_id: run.into(),
        agent_id: agent.0.into(),
        agent: agent.1.into(),
        screen: screen.into(),
        title: title.into(),
        note: note.into(),
        path: demo_image_path(),
        reference_path: None,
        width: 1280,
        height: 800,
        source: ScreenshotSource::Url,
        status,
        verdict_note: String::new(),
        regions: vec![],
        waiting,
        created_at: c.ago(age),
        decided_at: None,
        kind: Default::default(),
        html_path: None,
        task_ids: Vec::new(),
    };
    let chrome = (A_CHROME1, "WebChrome #1");
    let dev2 = (A_DEV2, "Developer #2");
    let mut rejected = shot("s2", "run-7", chrome, "docs/rate-limits", "Rate limits page, 429 example", "The example block is cut off at the right.", ScreenshotStatus::Rejected, false, mins(40));
    rejected.reference_path = Some(demo_image_path());
    rejected.verdict_note = "The code block overflows; wrap it or add a scroll bar.".into();
    rejected.regions = vec![ScreenshotRegion { x: 0.52, y: 0.38, w: 0.4, h: 0.22, text: "Cut off here".into() }];
    rejected.decided_at = Some(c.ago(mins(35)));
    let mut approved_old = shot("s4", "run-7", dev2, "settings/limits", "Limits form, first version", "", ScreenshotStatus::Approved, false, mins(90));
    approved_old.decided_at = Some(c.ago(mins(80)));
    let mut approved_past = shot("s5", "run-3", ("a2", "WebChrome #1"), "home", "Landing page after the header change", "", ScreenshotStatus::Approved, false, mins(60 * 30));
    approved_past.decided_at = Some(c.ago(mins(60 * 29)));
    let designer = ("a30", "Designer #1");
    let mock = |id: &str, screen: &str, title: &str, note: &str, status: ScreenshotStatus, tasks: &[u64], age: i64| {
        let mut m = shot(id, "run-7", designer, screen, title, note, status, false, age);
        m.kind = ScreenshotKind::Mockup;
        m.task_ids = tasks.to_vec();
        m.source = ScreenshotSource::File;
        m
    };
    let mut mock_v1 = mock("m1", "settings/limits", "Limits settings, version 1", "Two number inputs and a save bar.", ScreenshotStatus::Rejected, &[19], mins(45));
    mock_v1.verdict_note = "The burst field needs a hint, and the save bar should stay visible.".into();
    mock_v1.regions = vec![
        ScreenshotRegion { x: 0.12, y: 0.42, w: 0.36, h: 0.12, text: "Say what burst means".into() },
        ScreenshotRegion { x: 0.1, y: 0.82, w: 0.8, h: 0.12, text: "Keep the save bar in view".into() },
    ];
    mock_v1.decided_at = Some(c.ago(mins(30)));
    let mock_v2 = mock("m2", "settings/limits", "Limits settings, version 2", "Hint under burst; sticky save bar.", ScreenshotStatus::Pending, &[19], mins(12));
    let mut mock_ok = mock("m3", "docs/banner", "Rate limit docs banner", "", ScreenshotStatus::Approved, &[20], mins(55));
    mock_ok.decided_at = Some(c.ago(mins(42)));
    vec![
        mock_v1,
        mock_v2,
        mock_ok,
        shot("s1", "run-7", chrome, "docs/rate-limits", "Rate limits page, second try", "Wrapped the code block.", ScreenshotStatus::Pending, true, mins(10)),
        rejected,
        shot("s3", "run-7", dev2, "settings/limits", "Limits form with the new fields", "Per-minute and burst inputs added.", ScreenshotStatus::Pending, false, mins(15)),
        approved_old,
        approved_past,
    ]
}

fn artifacts(c: &Clock) -> (Vec<Artifact>, HashMap<String, String>) {
    let spec: [(&str, ArtifactKind, &str, i64, i64, Option<(&str, &str)>, Vec<(Option<&str>, &str, i64)>); 4] = [
        (
            "plan.md",
            ArtifactKind::Plan,
            PLAN_MD,
            mins(115),
            mins(114),
            Some((A_PLANNER, "Planner #1")),
            vec![(None, "You", mins(100)), (Some(A_DEV1), "Developer #1", mins(107)), (Some(A_LEADER), "Leader #1", mins(112))],
        ),
        ("reports/limiter-comparison.md", ArtifactKind::Report, REPORT_MD, mins(60 * 3), mins(60 * 3), Some((A_SEARCH1, "WebSearch #1")), vec![(Some(A_LEADER), "Leader #1", mins(92))]),
        ("dev-2.diff", ArtifactKind::Diff, DIFF_BODY, mins(20), mins(20), Some((A_DEV2, "Developer #2")), vec![]),
        ("load/k6-orders.js", ArtifactKind::Other, LOAD_TEST_JS, mins(60), mins(60), None, vec![]),
    ];
    let mut list = Vec::new();
    let mut bodies = HashMap::new();
    for (name, kind, body, created, updated, writer, readers) in spec {
        list.push(Artifact {
            name: s(name),
            kind,
            size: body.len() as u64,
            created_at: c.ago(created),
            updated_at: c.ago(updated),
            writers: match writer {
                Some((id, who)) => vec![c.access(Some(id), who, updated)],
                None => vec![c.access(None, "You", updated)],
            },
            readers: readers.into_iter().map(|(id, name, ago)| c.access(id, name, ago)).collect(),
            pinned: false,
        });
        bodies.insert(s(name), s(body));
    }
    (list, bodies)
}

const MB: u64 = 1024 * 1024;

fn worktrees(c: &Clock) -> Vec<Worktree> {
    let wt = |branch: &str, leaf: &str, agent_id: Option<&str>, agent: &str, state: WorktreeState| Worktree {
        branch: s(branch),
        path: format!("{PROJECT}/.metal/worktrees/{leaf}"),
        base: s("main"),
        agent_id: agent_id.map(s),
        agent: s(agent),
        state,
        ahead: 0,
        dirty: false,
        files: 0,
        added: 0,
        removed: 0,
        unmerged_commits: vec![],
        fork_sha: None,
        stale: false,
        size_bytes: None,
        removed_at: None,
        head_sha: None,
        parent: None,
        kind: Default::default(),
        integrated: None,
    };
    let feature = "metal/run-7/feature-1";
    vec![
        Worktree {
            ahead: 6,
            files: 9,
            added: 410,
            removed: 22,
            size_bytes: Some(1_900 * MB),
            kind: WorktreeKind::Feature,
            ..wt(feature, "run-7-feature-1", Some(A_LEADER), "Leader #1", WorktreeState::Active)
        },
        Worktree {
            ahead: 2,
            files: 2,
            added: 60,
            size_bytes: Some(900 * MB),
            parent: Some(s(feature)),
            integrated: Some(Integrated::Merged),
            ..wt("metal/run-7/developer-3", "run-7-developer-3", Some(A_DEV3), "Developer #3", WorktreeState::Active)
        },
        Worktree {
            ahead: 3,
            files: 2,
            added: 88,
            size_bytes: Some(850 * MB),
            parent: Some(s(feature)),
            integrated: Some(Integrated::Merged),
            ..wt("metal/run-7/package-1", "run-7-package-1", Some(A_LEADER), "Leader #1", WorktreeState::Active)
        },
        Worktree {
            ahead: 2,
            files: 1,
            added: 31,
            removed: 4,
            size_bytes: Some(870 * MB),
            parent: Some(s(feature)),
            integrated: Some(Integrated::Conflict),
            ..wt("metal/run-7/package-5", "run-7-package-5", None, "Developer #6", WorktreeState::Unmerged)
        },
        Worktree {
            ahead: 1,
            dirty: true,
            files: 3,
            added: 54,
            size_bytes: Some(820 * MB),
            parent: Some(s(feature)),
            ..wt("metal/run-7/developer-4", "run-7-developer-4", Some(A_DEV4), "Developer #4", WorktreeState::Active)
        },
        Worktree {
            ahead: 1,
            dirty: true,
            files: 3,
            added: 97,
            removed: 6,
            size_bytes: Some(830 * MB),
            parent: Some(s(feature)),
            ..wt("metal/run-7/developer-5", "run-7-developer-5", Some(A_DEV5), "Developer #5", WorktreeState::Active)
        },
        Worktree {
            ahead: 2,
            dirty: true,
            files: 4,
            added: 214,
            removed: 38,
            unmerged_commits: demo_usage::unmerged("metal/run-7/developer-2"),
            fork_sha: Some(s("3b1f6c0a9d41e87f25c0b1d3a4e6f7081b2c3d4e")),
            stale: true,
            size_bytes: Some(2_100 * MB),
            ..wt("metal/run-7/developer-2", "run-7-developer-2", Some(A_DEV2), "Developer #2", WorktreeState::Active)
        },
        Worktree {
            ahead: 1,
            files: 1,
            added: 40,
            unmerged_commits: demo_usage::unmerged("metal/run-6/developer-3"),
            size_bytes: Some(740 * MB),
            ..wt("metal/run-6/developer-3", "run-6-developer-3", Some("a13"), "Developer #3", WorktreeState::Unmerged)
        },
        Worktree {
            dirty: true,
            files: 1,
            added: 2,
            removed: 1,
            size_bytes: Some(1_434 * MB),
            ..wt("metal/run-6/developer-4", "run-6-developer-4", None, "Developer #4", WorktreeState::Dirty)
        },
        Worktree {
            ahead: 3,
            files: 5,
            added: 126,
            removed: 19,
            removed_at: Some(c.ago(mins(30 * 60))),
            head_sha: Some(s("5d2a7e91c4b03f68a1e9d07c3b5f2468ace13579")),
            ..wt("metal/run-5/developer-1", "run-5-developer-1", None, "Developer #1", WorktreeState::Removed)
        },
    ]
}

/// The disk: 48 GB free, or (`METAL_DEMO_LOW_DISK=1`) 612 MB, with the worktrees taking about 10 GB.
fn disk(low: bool) -> DiskState {
    let worktrees_bytes = (2_100 + 740 + 1_434 + 1_900 + 900 + 850 + 870 + 820 + 830) * MB;
    let free_bytes = if low { 612 * MB } else { 48 * 1024 * MB };
    DiskState { free_bytes, threshold_bytes: 1024 * MB, low, worktrees_bytes }
}

/// The project's setup command: approved, and run once for Developer #3, or (`METAL_DEMO_SETUP=1`) not approved yet.
fn worktree_setup(c: &Clock, unapproved: bool) -> WorktreeSetup {
    WorktreeSetup {
        command: Some(s("bun install --frozen-lockfile")),
        approved: !unapproved,
        last_result: (!unapproved).then(|| WorktreeSetupResult {
            branch: s("metal/run-6/developer-4"),
            agent: s("Developer #4"),
            ok: true,
            timed_out: false,
            exit_code: Some(0),
            output: s("bun install v1.1.38\n\n+ typescript@5.6.3\n+ vitest@2.1.4\n\n312 packages installed [4.20s]\n"),
            seconds: 42.0,
            at: c.ago(mins(26 * 60)),
        }),
    }
}

// ---- workflows -------------------------------------------------------------------------------

fn step_def(id: &str, title: &str, kind: StepKind, role: Option<&str>, prompt: &str, needs: &[&str]) -> StepDef {
    StepDef { id: s(id), title: s(title), kind, role: role.map(String::from), prompt: s(prompt), needs: strings(needs), in_worktree_of: None, for_each: None, workflow: None }
}

fn feature_build_steps() -> Vec<StepDef> {
    use StepKind::*;
    let mut build = step_def("build", "Build one item", Agent, Some("developer"), "Implement the work item named as the item and commit it.", &["plan"]);
    build.for_each = Some(s("plan"));
    let mut ship = step_def("ship", "Run the full suite", Agent, Some("tester"), "Run the whole test suite on the Developers' branches and report.", &["integrate"]);
    ship.in_worktree_of = Some(s("build"));
    vec![
        step_def("map", "Map the stack", Agent, Some("explorer"), "Map the HTTP middleware stack in src/http and where API keys are checked.", &[]),
        step_def("plan", "Plan the limiter", Agent, Some("planner"), "Write plan.md: key scheme, crate choice and the work items to build in parallel.", &["map"]),
        build,
        step_def("approve-api", "Approve the API change", Gate, None, "Check the 429 body and the header names before the docs are written.", &["plan"]),
        step_def("search", "Compare limiter crates", Agent, Some("websearch"), "Compare governor and tower-governor: keyed state, MSRV, maintenance.", &["plan"]),
        step_def("integrate", "Review the whole change", Agent, Some("reviewer"), "Review every branch together and report defects with file and line.", &["build", "approve-api", "search"]),
        ship,
    ]
}

fn release_check_steps() -> Vec<StepDef> {
    use StepKind::*;
    vec![
        step_def("collect", "Collect changes", Agent, Some("explorer"), "List the pull requests merged since the last tag.", &[]),
        step_def("changelog", "Write the changelog", Agent, Some("planner"), "Group the changes into added, changed and fixed.", &["collect"]),
        step_def("review", "Review the changelog", Agent, Some("reviewer"), "Read CHANGELOG.md for wrong or missing entries.", &["changelog"]),
        step_def("approve", "Approve the changelog", Gate, None, "Read the changelog before it is tagged.", &["review"]),
    ]
}

fn workflow_defs(c: &Clock) -> Vec<WorkflowDef> {
    use StepKind::*;
    let project = |name: &str, description: &str, steps: Vec<StepDef>, updated: String| WorkflowDef {
        name: s(name),
        source: WorkflowSource::Project,
        description: s(description),
        steps,
        error: None,
        review: None,
        updated_at: Some(updated),
        path: format!(".metal/workflows/{name}.yaml"),
        layers: vec![WorkflowSource::Project],
    };
    let mut dep_bump = project(
        "dep-bump",
        "Bump patch versions, run the tests, check advisories.",
        vec![
            step_def("bump", "Bump", Agent, Some("developer"), "Bump patch and minor versions in Cargo.toml and commit.", &[]),
            step_def("test", "Test", Agent, Some("tester"), "Run cargo test on the bumped branch.", &["bump"]),
            step_def("audit", "cargo deny", Agent, Some("reviewer"), "Run cargo deny check and fail on new advisories.", &["test"]),
        ],
        c.ago(mins(15)),
    );
    dep_bump.review = Some(WorkflowReview { by: s("Leader #1"), agent_id: s(A_LEADER), time: c.ago(mins(15)), is_new: false });
    let invalid = WorkflowDef {
        name: s("nightly-audit"),
        source: WorkflowSource::Global,
        description: String::new(),
        steps: vec![],
        error: Some(s("Line 14: unknown key `for_each_form`. Did you mean `for_each_from`?")),
        review: None,
        updated_at: Some(c.day(9, 22, 5)),
        path: s("~/.config/metal/workflows/nightly-audit.yaml"),
        layers: vec![WorkflowSource::Global],
    };
    vec![
        project("feature-build", "Map, plan, build in parallel, review and test.", feature_build_steps(), c.day(5, 11, 30)),
        project("release-check", "Collect, write the changelog, review it, and wait for your approval.", release_check_steps(), c.day(7, 16, 45)),
        dep_bump,
        invalid,
    ]
}

/// One step of a run from its definition.
fn step_run(def: &StepDef, status: StepStatus, agents: &[&str], started: Option<String>, ended: Option<String>, result: Option<&str>) -> StepRun {
    StepRun {
        id: def.id.clone(),
        title: def.title.clone(),
        kind: def.kind,
        role: def.role.clone(),
        prompt: def.prompt.clone(),
        needs: def.needs.clone(),
        in_worktree_of: def.in_worktree_of.clone(),
        for_each: def.for_each.clone(),
        items: None,
        workflow: def.workflow.clone(),
        child_run_ids: vec![],
        status,
        agent_ids: strings(agents),
        started_at: started,
        ended_at: ended,
        result: result.map(String::from),
        note: None,
        paused: false,
    }
}

fn change(c: &Clock, ago: i64, text: &str) -> RunChange {
    RunChange { time: c.ago(ago), text: s(text) }
}

fn workflow_runs(c: &Clock) -> Vec<WorkflowRun> {
    use StepStatus::*;
    let defs = feature_build_steps();
    let def = |id: &str| defs.iter().find(|d| d.id == id).expect("step").clone();
    let ago = |m: i64| Some(c.ago(mins(m)));
    let mut build = step_run(&def("build"), StepStatus::Running, &[A_DEV1, A_DEV2], ago(108), None, None);
    let item = |index, text: &str, status, agent: Option<&str>, note: Option<&str>| WorkflowItem {
        index,
        text: s(text),
        status,
        agent_id: agent.map(String::from),
        run_id: None,
        result: None,
        note: note.map(String::from),
    };
    build.items = Some(vec![
        item(1, "Counter store in Redis", WorkflowItemStatus::Running, Some(A_DEV2), None),
        item(2, "Keyed limiter middleware", WorkflowItemStatus::Running, Some(A_DEV1), Some("Waiting for your approval to add governor")),
        item(3, "429 body and headers", WorkflowItemStatus::Pending, None, None),
    ]);
    let live = WorkflowRun {
        id: s("w3"),
        number: 3,
        name: s("feature-build"),
        status: RunStatus::Running,
        input: s("Add per-key rate limiting to the public API."),
        started_by: StartedBy { agent_id: Some(s(A_LEADER)), name: s("Leader #1") },
        parent_agent_id: Some(s(A_LEADER)),
        parent_run_id: None,
        parent_step_id: None,
        parent_item: None,
        started_at: c.ago(mins(122)),
        ended_at: None,
        note: None,
        steps: vec![
            step_run(&def("map"), Done, &[A_EXPLORER1], ago(122), ago(118), Some("Order is request-id, auth, router; keys are checked in src/http/auth.rs:42.")),
            step_run(&def("plan"), Done, &[A_PLANNER], ago(117), ago(112), Some("plan.md: 4 steps, 3 work items.")),
            build,
            step_run(&def("approve-api"), Gate, &[], ago(112), None, None),
            step_run(&def("search"), StepStatus::Running, &[A_SEARCH1], ago(110), None, None),
            step_run(&def("integrate"), Pending, &[], None, None, None),
            step_run(&def("ship"), Pending, &[], None, None, None),
        ],
        changes: vec![
            change(c, mins(122), "Leader #1 started run 3 from the project workflow feature-build"),
            change(c, mins(118), "Map the stack finished"),
            change(c, mins(112), "Plan the limiter finished: 3 work items"),
            change(c, mins(112) - 1, "Approve the API change waits for you"),
            change(c, mins(108), "Build one item started for 3 items"),
            change(c, mins(110), "Compare limiter crates started"),
        ],
        paused: false,
    };

    let release = release_check_steps();
    let r = |id: &str| release.iter().find(|d| d.id == id).expect("step").clone();
    let day = |h: i64, m: i64| Some(c.day(2, h, m));
    let mut approve = step_run(&r("approve"), Done, &[], day(16, 8), day(16, 11), Some("Approved by you."));
    approve.note = Some(s("Approved by you."));
    let finished = WorkflowRun {
        id: s("w2"),
        number: 2,
        name: s("release-check"),
        status: RunStatus::Done,
        input: s("v0.13.0: cursor pagination"),
        started_by: StartedBy { agent_id: None, name: s("You") },
        parent_agent_id: Some(s("a6")),
        parent_run_id: None,
        parent_step_id: None,
        parent_item: None,
        started_at: c.day(2, 15, 30),
        ended_at: Some(c.day(2, 16, 11)),
        note: None,
        steps: vec![
            step_run(&r("collect"), Done, &["a9"], day(15, 30), day(15, 38), Some("14 pull requests merged since v0.12.2.")),
            step_run(&r("changelog"), Done, &["a8"], day(15, 38), day(15, 52), Some("CHANGELOG.md: 6 added, 5 changed, 3 fixed.")),
            step_run(&r("review"), Done, &["a10"], day(15, 52), day(16, 8), Some("Two wrong links fixed.")),
            approve,
        ],
        changes: vec![
            RunChange { time: c.day(2, 15, 30), text: s("You started run 2 from the project workflow release-check") },
            RunChange { time: c.day(2, 16, 8), text: s("Review the changelog finished") },
            RunChange { time: c.day(2, 16, 11), text: s("You approved Approve the changelog") },
        ],
        paused: false,
    };
    vec![live, finished]
}

// ---- background tasks ------------------------------------------------------------------------

/// Two processes that agents of the live run left in the background.
fn background_tasks(c: &Clock) -> Vec<BackgroundTask> {
    vec![
        BackgroundTask { agent_id: s(A_DEV2), task_id: s("bg_1"), description: s("bun run dev"), task_type: Some(s("local_bash")), started_at: c.ago(mins(14)) },
        BackgroundTask { agent_id: s(A_LEADER), task_id: s("bg_2"), description: s("sleep 600 # wait for CI"), task_type: Some(s("local_bash")), started_at: c.ago(mins(2)) },
    ]
}

// ---- the whole sample ------------------------------------------------------------------------

/// [`build`] with the UTC offset given, for tests.
#[cfg(test)]
pub fn build_with_offset(now_epoch: i64, offset: i32) -> Demo {
    build_with(now_epoch, offset, Variants::default())
}

/// [`build_with_offset`] with a variant of the sample.
pub fn build_with(now_epoch: i64, offset: i32, variants: Variants) -> Demo {
    let c = Clock { now: now_epoch, offset };
    let roles = role_defs();
    let (limits, limit_layers) = limits();
    let specs = note_specs();
    let (mut notes, note_versions) = notes(&c, &specs);
    let (mut artifacts, artifact_bodies) = artifacts(&c);
    // One pinned and one stale note, one pinned artifact and a trash with a note and an artifact.
    if let Some(n) = notes.get_mut(0) {
        n.pinned = true;
    }
    if let Some(n) = notes.get_mut(1) {
        n.stale = true;
    }
    if let Some(a) = artifacts.get_mut(0) {
        a.pinned = true;
    }
    let trash = vec![
        TrashItem { id: s("trash-1"), kind: TrashKind::Note, scope: Some(NoteScope::Shared), role: None, path: s("old-rate-limit-ideas.md"), size: 1800, deleted_at: c.ago(mins(60 * 5)), by: s("You"), reason: s("Replaced by the plan"), cleanup_id: None },
        TrashItem { id: s("trash-2"), kind: TrashKind::Artifact, scope: None, role: None, path: s("scratch/bench-output.txt"), size: 5400, deleted_at: c.ago(mins(60 * 26)), by: s("Cleanup"), reason: s("Not read for 14 days"), cleanup_id: Some(s("cleanup-1")) },
    ];
    let crew = Crew { roles };
    let snapshot = Snapshot {
        trash,
        project: Some(s(PROJECT)),
        default_account: Some(s("personal")),
        agents: agents(&c, &crew),
        approvals: approvals(&c),
        questions: questions(&c),
        accounts: accounts(&c),
        roles: crew.roles.iter().map(RoleDef::summary).collect(),
        limits,
        limit_layers,
        notifications: Notifications::default(),
        cleanup_settings: CleanupSettings::default(),
        messages: messages(&c),
        mcp: mcp_servers(&c),
        holds: holds(&c),
        notes,
        tasks: tasks(&c),
        worktrees: worktrees(&c),
        artifacts,
        screenshots: screenshots(&c),
        workflows: workflow_defs(&c),
        workflow_runs: workflow_runs(&c),
        role_options: role_options(&crew.roles),
        role_errors: vec![],
        wait_cycles_refused: 0,
        usage: None,
        lines: None,
        git: None,
        queues: queues(&c),
        background_tasks: background_tasks(&c),
        disk: Some(disk(variants.low_disk)),
        worktree_setup: Some(worktree_setup(&c, variants.setup_unapproved)),
    };
    let mut snapshot = snapshot;
    // Developer #2's role was edited after it started.
    if let Some(agent) = snapshot.agents.iter_mut().find(|a| a.id == A_DEV2) {
        agent.role_stale = true;
    }
    // Master has been on its current step for a little over two minutes (the working row's clock).
    if let Some(agent) = snapshot.agents.iter_mut().find(|a| a.id == A_MASTER) {
        agent.now_since = Some(c.ago(125));
    }
    let workflow_lines = demo_usage::workflow_lines();
    let members: [(&str, Vec<&str>, LinesFigure); 2] = [
        (workflow_lines[0].0, vec![A_EXPLORER1, A_PLANNER, A_DEV1, A_DEV2, A_SEARCH1], workflow_lines[0].1.clone()),
        (workflow_lines[1].0, vec!["a9", "a8", "a10"], workflow_lines[1].1.clone()),
    ];
    snapshot.usage = Some(demo_usage::live(now_epoch, offset, &snapshot.agents, &members));
    snapshot.lines = Some(demo_usage::lines(now_epoch, offset));
    snapshot.git = Some(demo_usage::git(now_epoch, offset));
    let role_prompts = crew.roles.iter().map(|r| (s(r.name), r.body())).collect();
    Demo { snapshot, events: events(&c), note_versions, artifact_bodies, role_prompts }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use std::collections::HashSet;

    use metal_protocol::{AgentStatus, ApprovalStatus, HoldStatus, MessageKind, QuestionStatus, Snapshot, StepKind, StepStatus, TaskStatus};

    use super::{PROJECT, build_with_offset};
    use crate::resume_time::parse_iso;
    use crate::view::shell::{crew_split, time_label};

    /// 2026-12-07T15:20:00Z.
    const NOW: i64 = 1_796_656_800;

    fn demo() -> super::Demo {
        build_with_offset(NOW, 3600)
    }

    #[test]
    fn snapshot_round_trips_through_json() {
        let demo = demo();
        let json = serde_json::to_string(&demo.snapshot).unwrap();
        let back: Snapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(back, demo.snapshot);
        assert_eq!(demo.snapshot.project.as_deref(), Some(PROJECT));
        let events = serde_json::to_string(&demo.events).unwrap();
        let back: std::collections::HashMap<String, Vec<metal_protocol::AgentEvent>> = serde_json::from_str(&events).unwrap();
        assert_eq!(back, demo.events);
    }

    #[test]
    fn every_time_parses_and_the_day_labels_follow_the_spec() {
        let demo = demo();
        let s = &demo.snapshot;
        for agent in &s.agents {
            assert!(parse_iso(agent.created_at.as_deref().unwrap()).is_some(), "{}", agent.id);
        }
        // The live Master started today ("14:10"); a past one on an earlier day ("6 Dec 18:12").
        assert_eq!(time_label(s.agents.iter().find(|a| a.id == "a14").unwrap().created_at.as_deref().unwrap(), NOW).as_deref(), Some("14:10"));
        assert_eq!(time_label(s.agents.iter().find(|a| a.id == "a11").unwrap().created_at.as_deref().unwrap(), NOW).as_deref(), Some("6 Dec 18:12"));
        let days: HashSet<String> = s.agents.iter().filter(|a| a.run.as_deref() != Some("run-7")).map(|a| time_label(a.created_at.as_deref().unwrap(), NOW).unwrap()[..5].trim().to_string()).collect();
        assert!(days.len() >= 4, "{days:?}");
        let work = s.accounts.iter().find(|a| a.name == "work").unwrap();
        let resumes = parse_iso(work.resumes_at.as_deref().unwrap()).unwrap();
        assert_eq!(resumes.epoch - NOW, 34 * 60);
        for list in demo.events.values() {
            for e in list {
                assert!(parse_iso(&e.time).is_some());
            }
        }
        for m in &s.messages {
            assert!(parse_iso(&m.time).is_some());
        }
    }

    #[test]
    fn crew_split_finds_the_live_tree_and_all_four_past_groups() {
        let demo = demo();
        let crew = crew_split(&demo.snapshot.agents);
        assert_eq!(crew.live.len(), 16);
        assert_eq!(crew.live[0].id, "a14");
        let titles: Vec<&str> = crew.past.iter().map(|g| g.title).collect();
        assert_eq!(titles, ["Interrupted", "Finished", "Stopped", "Failed"]);
        let names = |title: &str| crew.past.iter().find(|g| g.title == title).unwrap().agents.iter().map(|a| a.name.clone()).collect::<Vec<_>>();
        assert!(names("Interrupted").contains(&"Developer #3".to_string()));
        assert!(names("Finished").contains(&"Reviewer #2".to_string()));
        assert!(names("Stopped").contains(&"Tester #2".to_string()));
        assert!(names("Failed").contains(&"WebChrome #1".to_string()));
        // Every agent is in the Crew exactly once.
        assert_eq!(crew.live.len() + crew.past.iter().map(|g| g.agents.len()).sum::<usize>(), demo.snapshot.agents.len());
        let ids: HashSet<&str> = demo.snapshot.agents.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids.len(), demo.snapshot.agents.len());
    }

    #[test]
    fn the_closed_agents_have_an_ending_that_matches_their_status() {
        let demo = demo();
        assert_eq!(demo.snapshot.agents.iter().filter(|a| a.ending.as_deref() == Some("unreported")).count(), 1);
        for a in &demo.snapshot.agents {
            match a.status {
                AgentStatus::Error => assert_eq!(a.ending.as_deref(), Some("failed"), "{}", a.name),
                AgentStatus::Stopped => assert_eq!(a.ending.as_deref(), Some("stopped"), "{}", a.name),
                AgentStatus::Done if a.parent_id.is_some() => assert!(matches!(a.ending.as_deref(), Some("reported" | "unreported")), "{}", a.name),
                _ => {}
            }
        }
        // One idle agent waits, and one agent works on a task that is on the board.
        let waiting = demo.snapshot.agents.iter().find(|a| a.waiting.is_some()).expect("a waiting agent");
        assert_eq!((waiting.status, waiting.waiting.as_ref().map(|w| w.reason.starts_with("waiting"))), (AgentStatus::Idle, Some(false)));
        let task_id = demo.snapshot.agents.iter().find_map(|a| a.task_id).expect("an agent with a task");
        assert!(demo.snapshot.tasks.iter().any(|t| t.id == task_id));
    }

    #[test]
    fn every_agent_status_occurs() {
        use AgentStatus::*;
        let demo = demo();
        for status in [Starting, Running, Idle, Done, NeedsApproval, Paused, Queued, Error, Interrupted, Held, Stopped] {
            assert!(demo.snapshot.agents.iter().any(|a| a.status == status), "{status:?} is missing");
        }
        let live: Vec<_> = demo.snapshot.agents.iter().filter(|a| a.run.as_deref() == Some("run-7")).collect();
        assert!(live.iter().all(|a| demo.events.contains_key(&a.id)), "every live agent has a transcript");
    }

    #[test]
    fn needs_you_has_one_of_each() {
        let demo = demo();
        let s = &demo.snapshot;
        assert_eq!(s.approvals.iter().filter(|a| a.status == ApprovalStatus::Pending).count(), 1);
        assert!(s.approvals.iter().any(|a| a.status == ApprovalStatus::Allowed) && s.approvals.iter().any(|a| a.status == ApprovalStatus::Denied));
        assert_eq!(s.questions.iter().filter(|q| q.status == QuestionStatus::Pending).count(), 1);
        assert!(s.questions.iter().any(|q| q.status == QuestionStatus::Answered));
        assert_eq!(s.holds.iter().filter(|h| h.status == HoldStatus::Open).count(), 1);
        assert!(s.holds.iter().any(|h| h.status == HoldStatus::Connected));
        let gates = s
            .workflow_runs
            .iter()
            .filter(|r| r.status == metal_protocol::RunStatus::Running)
            .flat_map(|r| &r.steps)
            .filter(|st| st.kind == StepKind::Gate && st.status == StepStatus::Gate)
            .count();
        assert_eq!(gates, 1);
        // Everything that waits belongs to an agent that exists.
        for agent in s.approvals.iter().map(|a| &a.agent_id).chain(s.questions.iter().map(|q| &q.agent_id)).chain(s.holds.iter().map(|h| &h.agent_id)) {
            assert!(s.agents.iter().any(|a| &a.id == agent), "{agent}");
        }
    }

    #[test]
    fn timeline_tasks_and_loop_guard() {
        let demo = demo();
        let s = &demo.snapshot;
        for kind in [MessageKind::Spawn, MessageKind::Ask, MessageKind::Reply, MessageKind::Result, MessageKind::You, MessageKind::Memory, MessageKind::Artifact] {
            assert!(s.messages.iter().any(|m| m.kind == kind), "{kind:?}");
        }
        assert!(s.messages.windows(2).all(|w| w[0].seq < w[1].seq));
        let asks = |a: &str, b: &str| s.messages.iter().filter(|m| m.kind == MessageKind::Ask && ((m.from_id.as_deref() == Some(a) && m.to_id.as_deref() == Some(b)) || (m.from_id.as_deref() == Some(b) && m.to_id.as_deref() == Some(a)))).count();
        assert_eq!(asks("a18", "a22"), 3);
        assert_eq!(asks("a15", "a19"), 2);
        for status in [TaskStatus::Todo, TaskStatus::Doing, TaskStatus::Blocked, TaskStatus::Done] {
            let n = s.tasks.iter().filter(|t| t.status == status).count();
            assert!(n >= 1, "{status:?}");
        }
        let count = |status| s.tasks.iter().filter(|t| t.status == status).count();
        assert_eq!((count(TaskStatus::Todo), count(TaskStatus::Doing), count(TaskStatus::Blocked)), (5, 5, 2));
        assert!(count(TaskStatus::Done) >= 5);
        assert_eq!(s.wait_cycles_refused, 0); // nothing waits for an answer, so no ask is refused for a cycle
    }

    #[test]
    fn notes_have_history_and_artifacts_have_bodies() {
        let demo = demo();
        let s = &demo.snapshot;
        assert!(s.notes.iter().any(|n| n.role.is_none()) && s.notes.iter().any(|n| n.role.is_some()));
        for note in &s.notes {
            let versions = &demo.note_versions.iter().find(|(key, _)| *key == (note.scope, note.role.clone(), note.path.clone())).unwrap_or_else(|| panic!("{}", note.path)).1;
            assert!(versions.len() >= 2, "{}", note.path);
            assert_eq!(versions[0].time, note.updated_at);
            assert_eq!(versions[0].size, note.size);
            assert_ne!(versions[0].body, versions[1].body);
            assert!(versions[0].body.lines().count() > 1);
            assert!(versions.windows(2).all(|w| parse_iso(&w[0].time).unwrap().epoch > parse_iso(&w[1].time).unwrap().epoch), "newest first: {}", note.path);
        }
        use metal_protocol::ArtifactKind::*;
        for kind in [Plan, Report, Diff, Other] {
            assert!(s.artifacts.iter().any(|a| a.kind == kind), "{kind:?}");
        }
        for artifact in &s.artifacts {
            assert_eq!(demo.artifact_bodies[&artifact.name].len() as u64, artifact.size);
        }
        assert_eq!(s.worktrees.len(), 10);
        assert!(s.worktrees.iter().any(|w| !w.dirty && w.ahead > 0) && s.worktrees.iter().any(|w| w.dirty && w.ahead > 0));
        // One removed folder (with its time and commit), and sizes on the others.
        let removed: Vec<_> = s.worktrees.iter().filter(|w| w.state == metal_protocol::WorktreeState::Removed).collect();
        assert_eq!(removed.len(), 1);
        assert!(removed[0].removed_at.is_some() && removed[0].head_sha.is_some() && removed[0].size_bytes.is_none() && !removed[0].dirty && removed[0].added > 0);
        assert!(s.worktrees.iter().filter(|w| w.state != metal_protocol::WorktreeState::Removed).all(|w| w.size_bytes.is_some()));
        for state in [metal_protocol::WorktreeState::Active, metal_protocol::WorktreeState::Dirty, metal_protocol::WorktreeState::Unmerged] {
            assert!(s.worktrees.iter().any(|w| w.state == state), "{state:?}");
        }
        assert_eq!(demo.note_versions.len(), s.notes.len());
        assert!(demo.note_versions.iter().any(|(_, v)| v.iter().any(|x| x.name == "You")));
        assert_eq!(demo.artifact_bodies.len(), s.artifacts.len());
        assert_eq!(demo.artifact_bodies["dev-2.diff"].matches("\n@@ ").count(), 2);
        assert_eq!(demo.role_prompts.len(), 11);
        assert!(demo.role_prompts.values().all(|p| !p.starts_with("---") && !p.is_empty()));
    }

    #[test]
    fn the_disk_and_the_setup_command_follow_the_variants() {
        let normal = demo();
        let (disk, setup) = (normal.snapshot.disk.as_ref().unwrap(), normal.snapshot.worktree_setup.as_ref().unwrap());
        assert!(!disk.low && disk.free_bytes > disk.threshold_bytes);
        assert!(setup.approved && setup.command.is_some() && setup.last_result.as_ref().is_some_and(|r| r.ok));
        let sizes: u64 = normal.snapshot.worktrees.iter().filter_map(|w| w.size_bytes).sum();
        assert_eq!(disk.worktrees_bytes, sizes);
        let variants = super::Variants { low_disk: true, setup_unapproved: true };
        let asked = super::build_with(NOW, 3600, variants);
        let (disk, setup) = (asked.snapshot.disk.as_ref().unwrap(), asked.snapshot.worktree_setup.as_ref().unwrap());
        assert!(disk.low && disk.free_bytes < disk.threshold_bytes);
        assert!(!setup.approved && setup.last_result.is_none());
    }

    #[test]
    fn workflows_roles_servers_and_accounts() {
        let demo = demo();
        let s = &demo.snapshot;
        assert!(s.workflows.iter().any(|w| w.error.is_none() && w.review.is_none() && !w.steps.is_empty()));
        assert!(s.workflows.iter().any(|w| w.review.is_some() && w.error.is_none()));
        assert!(s.workflows.iter().any(|w| w.error.is_some() && w.steps.is_empty()));
        let live = s.workflow_runs.iter().find(|r| r.status == metal_protocol::RunStatus::Running).unwrap();
        assert!(live.steps.iter().any(|st| st.for_each.is_some() && st.items.is_some()));
        // A fork (two steps need the same step) and a join (a step needs several).
        assert!(live.steps.iter().any(|a| live.steps.iter().filter(|b| b.needs.contains(&a.id)).count() >= 3));
        assert!(live.steps.iter().any(|st| st.needs.len() >= 3));
        assert!(s.workflow_runs.iter().any(|r| r.status == metal_protocol::RunStatus::Done));
        // The run's agents exist and the library has the run's workflow.
        for step in &live.steps {
            assert!(step.agent_ids.iter().all(|id| s.agents.iter().any(|a| &a.id == id)));
        }
        assert!(s.workflows.iter().any(|w| w.name == live.name));

        assert_eq!(s.roles.len(), 11);
        assert!(s.roles.iter().any(|r| r.source == "project" && r.layers.contains(&"global".to_string())));
        assert!(s.role_errors.is_empty() && !s.role_options.models.is_empty());
        for agent in &s.agents {
            assert!(s.roles.iter().any(|r| r.name == agent.role), "{}", agent.role);
        }

        assert_eq!(s.mcp.len(), 2);
        let linear = s.mcp.iter().find(|m| m.name == "linear").unwrap();
        assert!(linear.connections.iter().any(|c| c.state == metal_protocol::McpConnState::Connected) && linear.connections.iter().any(|c| c.state == metal_protocol::McpConnState::NeedsLogin));
        assert_eq!(s.default_account.as_deref(), Some("personal"));
        let personal = &s.accounts[0];
        assert_eq!((personal.usage[0].percent, personal.usage[1].percent), (62., 41.));
        let work = &s.accounts[1];
        assert!(work.paused && work.queued == 1);
        assert_eq!((work.usage[0].percent, work.usage[1].percent), (100., 77.));
        assert!(s.accounts.iter().all(|a| a.ok && a.checked));
        assert!(s.limit_layers.global.max_depth.is_some() && s.limit_layers.project.pause_at_percent.is_some());
        assert_eq!(s.limits.pause_at_percent, 80.);
    }

    #[test]
    fn master_chat_has_every_kind_the_chat_draws() {
        use metal_protocol::EventKind::*;
        let demo = demo();
        let chat = &demo.events["a14"];
        for kind in [User, Assistant, Tool, ToolResult, System, Result, Error] {
            assert!(chat.iter().any(|e| e.kind == kind), "{kind:?}");
        }
        assert!(chat.windows(2).all(|w| w[0].seq < w[1].seq));
        assert!(chat.iter().any(|e| e.kind == Assistant && e.text.contains("1. ") && e.text.contains("**") && e.text.contains('`')));
        // 1.1.0: calls have ids that pair them with their results, one call failed, one is still running, a message carries an image.
        assert!(chat.iter().filter(|e| e.kind == Tool).all(|e| e.call_id.is_some()));
        assert!(chat.iter().any(|e| e.kind == Error && e.call_id.is_some()), "a failed call");
        assert!(chat.iter().any(|e| e.kind == User && !e.attachments.is_empty()), "an image on a message");
        use crate::view::chat::{Row, build_rows};
        let rows = build_rows(chat, false);
        assert!(rows.iter().any(|r| matches!(r, Row::Fold(calls) if calls.len() >= 7)), "a long run of tool calls folds");
        assert!(rows.iter().any(|r| matches!(r, Row::Tool(t) if t.result.is_none())), "a call without a result yet");
        assert!(rows.iter().any(|r| matches!(r, Row::Error(_))), "an error without a call stays a notice");
        let queued = demo.snapshot.queues.iter().find(|q| q.agent_id == "a14").expect("Master has a queue");
        assert_eq!(queued.items.len(), 1);
        assert!(demo.snapshot.agents.iter().find(|a| a.id == "a14").is_some_and(|a| a.now_since.is_some()), "the working row has its clock");
    }

    #[test]
    fn negative_offsets_and_midnight_do_not_break_the_times() {
        let demo = build_with_offset(NOW, -5 * 3600 - 1800);
        let created = demo.snapshot.agents.iter().find(|a| a.id == "a14").unwrap().created_at.clone().unwrap();
        assert!(created.ends_with("-05:30"), "{created}");
        assert!(parse_iso(&created).is_some());
    }
}
