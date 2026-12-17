//! Wire format between the app and the sidecar: one JSON object per line on the sidecar's stdio.
//!
//! This mirrors `sidecar/src/protocol.ts`, which is the source of truth. The files in
//! `fixtures/protocol/` are parsed by both sides in tests, so a change on one side that the
//! other does not follow fails there.

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    /// Created and waiting for a free slot on its account; there is no session yet.
    Queued,
    /// Created and waiting for an MCP server its role requires; there is no session yet.
    Held,
    Starting,
    Running,
    Idle,
    NeedsApproval,
    /// Paused by the user: open, holds no slot and runs no turn until resumed.
    Paused,
    /// Open when the sidecar ended: no live session, holds no slot, can be resumed.
    Interrupted,
    Done,
    Error,
    Stopped,
}

impl AgentStatus {
    /// True while the agent can still receive messages.
    pub fn is_open(self) -> bool {
        match self {
            Self::Queued | Self::Held | Self::Starting | Self::Running | Self::Idle | Self::NeedsApproval | Self::Paused | Self::Interrupted => true,
            Self::Done | Self::Error | Self::Stopped => false,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Held => "held",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Idle => "idle",
            Self::NeedsApproval => "needs approval",
            Self::Paused => "paused",
            Self::Interrupted => "interrupted",
            Self::Done => "done",
            Self::Error => "error",
            Self::Stopped => "stopped",
        }
    }
}

/// An image attached to a message: a file on disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub path: String,
    pub name: String,
    pub media_type: String,
}

/// A message waiting for an agent that was busy when it was sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedMessage {
    pub id: String,
    pub text: String,
    pub attachments: Vec<Attachment>,
    /// Local ISO time the message was queued.
    pub time: String,
}

/// One agent's waiting messages, oldest first (`Snapshot.queues`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentQueue {
    pub agent_id: String,
    pub items: Vec<QueuedMessage>,
}

/// A task an agent started in the background that is still running.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundTask {
    pub agent_id: String,
    pub task_id: String,
    pub description: String,
    /// For example `local_bash` or `local_agent`; `None` when the SDK gave none.
    pub task_type: Option<String>,
    /// Local ISO time the task started.
    pub started_at: String,
}

/// The answer to `agent.toolDetail`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDetail {
    pub tool: String,
    /// The call's input, pretty-printed JSON.
    pub input: String,
    /// The call's output; `None` while the call is still running.
    pub result: Option<String>,
    pub is_error: bool,
    /// The result was cut because it was too long.
    pub truncated: bool,
}

/// How hard a task is; the role's `tiers` pick a model for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Mechanical,
    Normal,
    Hard,
}

/// Whether a worktree belongs to one agent or is a feature branch agents merge into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeKind {
    #[default]
    Agent,
    Feature,
}

fn is_agent_kind(k: &WorktreeKind) -> bool {
    *k == WorktreeKind::Agent
}

/// How an agent branch went into its feature branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Integrated {
    Merged,
    Conflict,
}

/// Whether a role's work is integrated through a feature branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Integration {
    #[default]
    None,
    Feature,
}

fn is_no_integration(i: &Integration) -> bool {
    *i == Integration::None
}

/// The model (and effort) a role uses for one tier.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TierSpec {
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// The tier overrides of a role; `normal` is the role's own model.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tiers {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mechanical: Option<TierSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hard: Option<TierSpec>,
}

impl Tiers {
    pub fn is_empty(&self) -> bool {
        self.mechanical.is_none() && self.hard.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    pub id: String,
    pub parent_id: Option<String>,
    pub role: String,
    pub name: String,
    /// The agent's number among agents of its role in its run; absent from older sidecars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u32>,
    pub status: AgentStatus,
    pub account: String,
    pub model: String,
    pub effort: Option<String>,
    pub cwd: String,
    pub depth: u32,
    pub task: String,
    /// One line saying what the agent is doing right now.
    pub now: String,
    pub session_id: Option<String>,
    pub tools: Vec<String>,
    /// The git branch of the agent's own worktree; `None` when it works in the project folder.
    pub branch: Option<String>,
    /// The id of the workflow run this agent works for; absent from older sidecars.
    #[serde(default)]
    pub workflow_run: Option<String>,
    /// The id of the workflow step this agent works on.
    #[serde(default)]
    pub workflow_step: Option<String>,
    /// The index (from 1) of the `for_each` item this agent works on.
    #[serde(default)]
    pub workflow_item: Option<u32>,
    /// The sidecar run that created the agent, for example `run-7`; absent from older sidecars.
    #[serde(default)]
    pub run: Option<String>,
    /// Local ISO time of creation; null for rows stored before it was recorded.
    #[serde(default)]
    pub created_at: Option<String>,
    /// Local ISO time `now` last changed; absent from older sidecars.
    #[serde(default)]
    pub now_since: Option<String>,
    /// The role file changed since this agent's session was opened; `agent.restart` picks the change up.
    #[serde(default)]
    pub role_stale: bool,
    /// How the agent ended: `reported`, `unreported` (ended without a report), `failed` or `stopped`; `None` while it is open and for a
    /// Master that finished normally. Absent from older sidecars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ending: Option<String>,
    /// What the agent waits for after calling `wait`; `None` while it does not wait. Absent from older sidecars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<Waiting>,
    /// The task on the board this agent works on; Metal moves it with the agent. Absent from older sidecars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<u64>,
    /// The tier the agent was started at; absent for the role's own model (normal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<Tier>,
    /// How many times the agent was reopened after it had ended. Absent from older sidecars (0).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub reopened: u32,
    /// The context size of the agent's last turn in tokens (input, cache read and cache creation of its last model message); `None`
    /// before its first turn. Absent from older sidecars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl AgentInfo {
    /// A message reopens this agent: it has ended (done, failed or stopped), is no step of a workflow run and is not Master (it has a parent).
    pub fn can_reopen(&self) -> bool {
        !self.status.is_open() && self.workflow_run.is_none() && self.parent_id.is_some()
    }

    /// True while a message can reach the agent: it is open, or a message reopens it.
    pub fn takes_messages(&self) -> bool {
        self.status.is_open() || self.can_reopen()
    }
}

/// An agent that called `wait`: what it waits for and until when (local ISO time; `None` when it waits for a message only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    pub reason: String,
    pub until: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    User,
    Assistant,
    Tool,
    ToolResult,
    System,
    Result,
    Error,
}

/// One line of an agent's transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentEvent {
    pub agent_id: String,
    pub seq: u32,
    pub time: String,
    pub kind: EventKind,
    pub text: String,
    pub tool: Option<String>,
    pub from: Option<String>,
    /// Set on `assistant` lines: the block the text belongs to; `agent.delta` chunks with this id build it up and this line replaces them.
    #[serde(default)]
    pub block_id: Option<String>,
    /// Set on `tool`, `tool_result` and tool `error` lines: the SDK's tool_use id, which `agent.toolDetail` takes.
    #[serde(default)]
    pub call_id: Option<String>,
    /// Set on `user` lines that carried images.
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    Allow,
    AllowAlways,
    Deny,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalStatus {
    Pending,
    Allowed,
    Denied,
    /// The agent was stopped before the user answered.
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    pub id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub tool: String,
    pub summary: String,
    pub reason: String,
    pub time: String,
    pub status: ApprovalStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionStatus {
    Pending,
    Answered,
    Expired,
}

/// A question an agent asked the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: String,
    /// The agent that asks.
    pub agent_id: String,
    pub agent_name: String,
    pub text: String,
    pub time: String,
    pub status: QuestionStatus,
    /// The user's answer; `None` while pending and when the question expired.
    pub answer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageWindow {
    pub kind: String,
    pub percent: f64,
    pub resets_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountState {
    pub name: String,
    pub config_dir: String,
    pub plan: Option<String>,
    pub ok: bool,
    pub checked: bool,
    pub problem: Option<String>,
    pub usage: Vec<UsageWindow>,
    /// New agents on this account wait in the queue while it is paused.
    pub paused: bool,
    pub pause_reason: Option<String>,
    /// ISO 8601 time the pause is expected to end.
    pub resumes_at: Option<String>,
    /// Agents that hold a slot on this account.
    pub active: u32,
    pub queued: u32,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleSummary {
    pub name: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub model: String,
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Tiers::is_empty")]
    pub tiers: Tiers,
    #[serde(default, skip_serializing_if = "is_no_integration")]
    pub integration: Integration,
    pub account: String,
    pub source: String,
    pub can_spawn: Vec<String>,
    /// The role's agents wait for an open design review of their task.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waits_for_design: bool,
    /// What the role is for; empty when it has none.
    #[serde(default)]
    pub description: String,
    /// SDK tools, as written in the file.
    #[serde(default)]
    pub tools: Vec<String>,
    /// Tool patterns that never ask, as written in the file.
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    /// Orchestration tools as written in the file, without the tools that come with `spawn_agent`.
    #[serde(default)]
    pub metal_tools: Vec<String>,
    #[serde(default)]
    pub mcp_servers: Vec<RoleMcpServer>,
    #[serde(default)]
    pub setting_sources: Vec<String>,
    /// `shared`, `worktree` or `none`; empty from a sidecar that does not send it.
    #[serde(default)]
    pub isolation: String,
    /// `append` or `replace`; empty from a sidecar that does not send it.
    #[serde(default)]
    pub prompt_mode: String,
    /// The file the role was loaded from: `~` for the home folder, project files relative to the project.
    #[serde(default)]
    pub path: String,
    /// Every layer (`builtin`, `global`, `project`) with a file of this name, lowest first.
    #[serde(default)]
    pub layers: Vec<String>,
}

/// An MCP server a role names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoleMcpServer {
    pub name: String,
    pub optional: bool,
}

/// What the role editor offers.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleOptions {
    pub models: Vec<String>,
    pub tools: Vec<String>,
    pub metal_tools: Vec<String>,
}

/// A role file that could not be loaded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoleError {
    pub path: String,
    pub error: String,
}

/// The answer to `role.read`: the prompt of the effective file and its version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleBody {
    pub prompt: String,
    pub updated_at: String,
}

/// The role as the editor writes it with `role.write`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleInput {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub description: String,
    pub model: String,
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Tiers::is_empty")]
    pub tiers: Tiers,
    #[serde(default, skip_serializing_if = "is_no_integration")]
    pub integration: Integration,
    /// `inherit` or an account name.
    pub account: String,
    pub tools: Vec<String>,
    pub allowed_tools: Vec<String>,
    pub metal_tools: Vec<String>,
    pub mcp_servers: Vec<RoleMcpServer>,
    pub setting_sources: Vec<String>,
    pub can_spawn: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waits_for_design: bool,
    pub isolation: String,
    pub prompt_mode: String,
    pub prompt: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoleScope {
    Global,
    Project,
}

/// The file as it is now, when it changed after the version a `role.write` started from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleConflict {
    pub updated_at: String,
}

/// The answer to `role.write`: `conflict` is `None` when the file was written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoleWriteResult {
    pub conflict: Option<RoleConflict>,
}

/// Which Mac notifications the user wants. Global; every switch is on by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notifications {
    pub question: bool,
    pub approval: bool,
    pub gate: bool,
    pub limit: bool,
    pub run: bool,
}

impl Default for Notifications {
    fn default() -> Self {
        Self { question: true, approval: true, gate: true, limit: true, run: true }
    }
}

impl Notifications {
    pub fn get(&self, key: NotificationKey) -> bool {
        match key {
            NotificationKey::Question => self.question,
            NotificationKey::Approval => self.approval,
            NotificationKey::Gate => self.gate,
            NotificationKey::Limit => self.limit,
            NotificationKey::Run => self.run,
        }
    }
}

/// Automatic cleanup switches. Global; every switch is on by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanupSettings {
    /// Clean up automatically when a run ends.
    pub auto: bool,
    /// Let the automatic cleanup also run the model rewrite on notes over budget.
    pub optimize: bool,
    /// Post a system notification after an automatic cleanup.
    pub notify: bool,
}

impl Default for CleanupSettings {
    fn default() -> Self {
        Self { auto: true, optimize: true, notify: true }
    }
}

impl CleanupSettings {
    pub fn get(&self, key: CleanupSettingKey) -> bool {
        match key {
            CleanupSettingKey::Auto => self.auto,
            CleanupSettingKey::Optimize => self.optimize,
            CleanupSettingKey::Notify => self.notify,
        }
    }
}

/// One switch of [`CleanupSettings`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupSettingKey {
    Auto,
    Optimize,
    Notify,
}

/// One switch of [`Notifications`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationKey {
    Question,
    Approval,
    Gate,
    Limit,
    Run,
}

/// The limits the sidecar enforces on spawning and running agents.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    pub max_depth: u32,
    pub max_concurrent: u32,
    pub max_concurrent_by_account: std::collections::BTreeMap<String, u32>,
    pub fan_out_approval: u32,
    /// Usage percent at which an account pauses; may be fractional.
    pub pause_at_percent: f64,
    /// Most `ask` messages between one pair of agents in a run.
    pub asks_per_pair: u32,
    /// Minutes an ask waits for a reply before the asker is told to go on without it.
    pub ask_timeout_minutes: u32,
    /// Longest a `wait` call lasts, in minutes; a longer one is cut, one without a time ends after it. Absent from older sidecars.
    #[serde(default = "default_max_wait_minutes")]
    pub max_wait_minutes: u32,
    /// Characters of notes per role (and shared) before they count as over budget. Absent from older sidecars.
    #[serde(default = "default_note_budget_chars")]
    pub note_budget_chars: u32,
    /// A note not read for this many runs (and `cleanup_unread_days` days) is stale. Absent from older sidecars.
    #[serde(default = "default_note_unread_runs")]
    pub note_unread_runs: u32,
    /// Notes and artifacts not used for this many days are cleaned up. Absent from older sidecars.
    #[serde(default = "default_cleanup_unread_days")]
    pub cleanup_unread_days: u32,
    /// Days a trashed item is kept. Absent from older sidecars.
    #[serde(default = "default_trash_days")]
    pub trash_days: u32,
}

fn default_max_wait_minutes() -> u32 {
    120
}

fn default_note_budget_chars() -> u32 {
    6000
}

fn default_note_unread_runs() -> u32 {
    20
}

fn default_cleanup_unread_days() -> u32 {
    14
}

fn default_trash_days() -> u32 {
    30
}

/// What one settings file sets: every key that is not set is absent.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartialLimits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrent: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrent_by_account: Option<std::collections::BTreeMap<String, u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fan_out_approval: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_at_percent: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks_per_pair: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask_timeout_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_wait_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_budget_chars: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_unread_runs: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup_unread_days: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trash_days: Option<u32>,
}

/// The limits each settings file sets, nothing merged. `Limits` is the merged result.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LimitLayers {
    pub global: PartialLimits,
    pub project: PartialLimits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    Spawn,
    Result,
    Ask,
    Reply,
    /// Anything sent to or from the user.
    You,
    /// An agent or the user wrote a note; `to` is "Shared notes" or "<Role> memory", `text` the path.
    Memory,
    /// An agent wrote an artifact; `to` is "Artifacts", `text` the artifact's name.
    Artifact,
}

/// One line of the run's message log: who wrote to whom.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub seq: i64,
    /// Local ISO 8601 time with offset.
    pub time: String,
    /// `None` is the user.
    pub from_id: Option<String>,
    pub from: String,
    /// `None` is the user.
    pub to_id: Option<String>,
    pub to: String,
    pub kind: MessageKind,
    /// One line, at most 300 characters.
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitScope {
    Global,
    Project,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LimitKey {
    MaxDepth,
    MaxConcurrent,
    MaxConcurrentByAccount,
    FanOutApproval,
    PauseAtPercent,
    AsksPerPair,
    AskTimeoutMinutes,
    MaxWaitMinutes,
    NoteBudgetChars,
    NoteUnreadRuns,
    CleanupUnreadDays,
    TrashDays,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpConnState {
    /// Not checked yet.
    Unknown,
    Checking,
    Connected,
    /// The browser sign-in is missing for this account.
    NeedsLogin,
    /// The sign-in was opened in the browser; waiting for it to finish.
    Connecting,
    /// A secret is missing from the Keychain.
    NotSetUp,
    /// The server did not answer, or the command did not start.
    Failing,
}

/// One MCP server as seen from one account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpConnection {
    pub account: String,
    pub state: McpConnState,
    /// Error text or a short note.
    pub detail: Option<String>,
    /// Local ISO time of the last check; `None` before the first.
    pub checked_at: Option<String>,
    /// Keychain entries this account still lacks (names from `secret_keys`).
    pub missing_secrets: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpSource {
    /// Ships with Metal (the repo's `registry/mcp.toml`); the global or project file can override it.
    Builtin,
    Global,
    Project,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpKind {
    Http,
    Sse,
    Stdio,
}

/// A kind that is `None` for anything but "http", "sse" and "stdio" (and for null), so one odd entry never fails a whole answer.
fn lenient_mcp_kind<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<McpKind>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.and_then(|v| serde_json::from_value::<McpKind>(v).ok()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpAuth {
    /// Nothing needed.
    None,
    /// OAuth sign-in per account.
    Browser,
    /// A header value from the Keychain.
    Token,
    /// Environment values from the Keychain (local commands).
    Secret,
}

/// A role that lists the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpUse {
    pub role: String,
    pub title: String,
    /// An optional server does not hold the spawn.
    pub optional: bool,
}

/// A server from the registry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServer {
    pub name: String,
    pub source: McpSource,
    pub kind: McpKind,
    /// The URL, or the command with its arguments.
    pub address: String,
    pub auth: McpAuth,
    /// Names of the Keychain entries needed per account: the header name or environment names. Never values.
    pub secret_keys: Vec<String>,
    /// Tool names from the last connected check; empty until then.
    pub tools: Vec<String>,
    pub used_by: Vec<McpUse>,
    /// One per account, in account order.
    pub connections: Vec<McpConnection>,
    /// Every layer that defines the name, lowest first; `source` is the last.
    #[serde(default)]
    pub layers: Vec<McpSource>,
    /// The file of the effective layer.
    #[serde(default)]
    pub path: String,
}

/// How a server is reached, as the editor writes it with `mcp.write`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerInput {
    #[serde(rename = "type")]
    pub kind: McpKind,
    pub url: Option<String>,
    /// `Browser` or `Token` for a remote server; `None` for a local command.
    pub auth: McpAuth,
    pub header: Option<String>,
    pub header_prefix: Option<String>,
    pub command: Option<String>,
    pub args: Vec<String>,
    /// Plain environment values. Not for secrets.
    pub env: std::collections::BTreeMap<String, String>,
    /// Environment names whose values live in the Keychain.
    pub secret_env: Vec<String>,
}

/// The answer to `mcp.read`: the entry of the effective layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpRead {
    pub server: McpServerInput,
    pub scope: McpSource,
    /// Version of the file, as for roles; `None` for the built-in file.
    pub updated_at: Option<String>,
}

/// One entry of a profile that `mcp.import` could take.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpImportServer {
    pub name: String,
    /// `None` when the entry's type cannot be told (the sidecar says "unknown"); any unrecognised text reads as `None`.
    #[serde(default, deserialize_with = "lenient_mcp_kind")]
    pub kind: Option<McpKind>,
    pub address: String,
    /// Names of the secrets the entry carries (environment or header names). Never values.
    pub secret_keys: Vec<String>,
    /// The merged registry already has the name.
    pub exists: bool,
    /// Why the entry cannot be imported.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpImportProfile {
    pub account: String,
    pub servers: Vec<McpImportServer>,
}

/// The answer to `mcp.import.list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpImportList {
    pub profiles: Vec<McpImportProfile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpImportSkipped {
    pub name: String,
    pub reason: String,
}

/// The answer to `mcp.import`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpImportResult {
    pub imported: Vec<String>,
    pub skipped: Vec<McpImportSkipped>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldStatus {
    Open,
    /// Released because the server connected.
    Connected,
    /// The user started the agent without the server.
    Skipped,
    /// The agent was stopped or closed while held.
    Cancelled,
}

/// An agent that cannot start because a server its role requires is not connected for its account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hold {
    pub id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub server: String,
    pub account: String,
    /// One sentence for the inbox card.
    pub reason: String,
    pub time: String,
    pub status: HoldStatus,
    /// Local ISO time the hold ended; `None` while open.
    pub resolved_at: Option<String>,
}

/// The result of `mcp.connect`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpConnectResult {
    pub auth_url: String,
}

/// A secret value on its way to the Keychain. Serializes as a plain string, but its `Debug`
/// output never shows it, so it cannot end up in a log by accident.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteScope {
    /// Shared by all agents in the project.
    Shared,
    /// Private to one role, kept across runs.
    Role,
}

/// One read or write of a note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Access {
    /// `None` is the user (or an agent that no longer exists).
    pub agent_id: Option<String>,
    pub name: String,
    /// Local ISO 8601 time with offset.
    pub time: String,
}

/// A note in the project's memory. The body is not part of the list; ask for it with `memory.read`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub scope: NoteScope,
    /// The role of a role note; `None` for a shared note.
    pub role: Option<String>,
    /// Relative to the scope folder.
    pub path: String,
    pub title: String,
    pub size: u64,
    pub updated_at: String,
    pub writers: Vec<Access>,
    pub readers: Vec<Access>,
    /// Pinned notes are skipped by cleanup.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pinned: bool,
    /// Cleanup suspects the note is out of date.
    #[serde(default, skip_serializing_if = "is_false")]
    pub stale: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactKind {
    Plan,
    Report,
    Diff,
    Other,
}

/// A file that agents hand to each other by name (`.metal/artifacts/<name>`). The body is not part
/// of the list; ask for it with `artifact.read`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    /// Relative to the artifacts folder; may contain slashes.
    pub name: String,
    pub kind: ArtifactKind,
    pub size: u64,
    pub created_at: String,
    pub updated_at: String,
    pub writers: Vec<Access>,
    pub readers: Vec<Access>,
    /// Pinned artifacts are skipped by cleanup.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pinned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotSource {
    File,
    Url,
    Window,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotStatus {
    Pending,
    Approved,
    Rejected,
    /// A mockup the user released without approving (`design.skip`).
    Skipped,
}

/// What an image is: a real screenshot of the app, or a Designer mockup.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotKind {
    #[default]
    Screenshot,
    Mockup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotDecision {
    Approve,
    Reject,
}

/// A marked area of a screenshot, as fractions of the image (0 to 1), with the comment on it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenshotRegion {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub text: String,
}

/// An image an agent hands over for review.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Screenshot {
    pub id: String,
    pub run_id: String,
    pub agent_id: String,
    /// Display name of the agent.
    pub agent: String,
    /// The key the agent gives the screen, e.g. `settings/billing`.
    pub screen: String,
    pub title: String,
    pub note: String,
    /// Absolute path of the image file.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_path: Option<String>,
    /// Pixels; 0 when unknown.
    pub width: u32,
    pub height: u32,
    pub source: ScreenshotSource,
    pub status: ScreenshotStatus,
    /// Empty until decided.
    pub verdict_note: String,
    pub regions: Vec<ScreenshotRegion>,
    /// The agent is blocked on this review.
    pub waiting: bool,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_at: Option<String>,
    /// `screenshot` or `mockup`.
    #[serde(default)]
    pub kind: ScreenshotKind,
    /// Absolute path of the mockup's HTML file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html_path: Option<String>,
    /// Task-board ids the mockup is for.
    #[serde(default)]
    pub task_ids: Vec<u64>,
}

/// What a trash entry points at: a note, an artifact or a screenshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrashKind {
    Note,
    Artifact,
    Screenshot,
}

/// Points at a note, an artifact or a screenshot. For an artifact `scope` and `role` are `None` and `path`
/// is the name; for a screenshot they are `None` and `path` is the screenshot id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemRef {
    pub kind: TrashKind,
    pub scope: Option<NoteScope>,
    pub role: Option<String>,
    pub path: String,
}

/// A note or artifact in the trash.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashItem {
    pub id: String,
    pub kind: TrashKind,
    pub scope: Option<NoteScope>,
    pub role: Option<String>,
    pub path: String,
    pub size: u64,
    pub deleted_at: String,
    /// An agent name, "You" or "Cleanup".
    pub by: String,
    pub reason: String,
    /// The cleanup that trashed it.
    pub cleanup_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupTarget {
    Shared,
    Role,
    Artifacts,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupMode {
    Clean,
    Optimize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupTrigger {
    Manual,
    Auto,
}

/// The answer to `cleanup.run`. `id` is `None` when nothing was done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupResult {
    pub id: Option<String>,
    pub trashed: u64,
    pub changed: u64,
    pub saved_chars: u64,
}

/// The answer to `trash.restore`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashRestored {
    pub restored: u64,
    pub failed: Vec<TrashRestoreFailure>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashRestoreFailure {
    pub id: String,
    pub error: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Todo,
    Doing,
    Blocked,
    Done,
}

fn is_no_design(d: &TaskDesign) -> bool {
    *d == TaskDesign::None
}

/// Where a task stands on its design review.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskDesign {
    #[default]
    None,
    Required,
    Approved,
    Skipped,
}

/// The answer to `task.create`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskCreated {
    pub id: u64,
}

/// The answer to `tasks.clear_done`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TasksCleared {
    pub removed: u64,
}

/// A card on the task board.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: u64,
    pub title: String,
    pub detail: Option<String>,
    pub status: TaskStatus,
    pub owner_id: Option<String>,
    pub owner: Option<String>,
    pub created_by: String,
    pub note: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// Ids of tasks that must be done first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<u64>,
    /// Files the task is expected to touch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<Tier>,
    #[serde(default, skip_serializing_if = "is_no_design")]
    pub design: TaskDesign,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_design: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeState {
    /// An agent is working in it.
    Active,
    /// No agent, but uncommitted changes.
    Dirty,
    /// No agent, clean, but commits that are neither merged into the base nor pushed.
    Unmerged,
    /// The folder was removed to save disk (clean, and its work is merged or pushed); the branch
    /// and the row are kept, and reopening the agent makes the folder again.
    Removed,
}

/// A git worktree one Developer works in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    pub branch: String,
    pub path: String,
    pub base: String,
    pub agent_id: Option<String>,
    pub agent: String,
    pub state: WorktreeState,
    /// Commits on the branch that the base does not have.
    pub ahead: u32,
    pub dirty: bool,
    /// Changed files, lines added and removed against where the branch left its base. Always
    /// sent; absent from a sidecar that predates lines (counts as 0).
    #[serde(default)]
    pub files: u32,
    #[serde(default)]
    pub added: u32,
    #[serde(default)]
    pub removed: u32,
    /// The commits the base does not have, newest first, at most 10 (`ahead` counts all).
    #[serde(default)]
    pub unmerged_commits: Vec<UnmergedCommit>,
    /// The project's HEAD commit the worktree was created at; lines are counted from it. Absent
    /// for a worktree made before it was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork_sha: Option<String>,
    /// The lines figure may be off (see `LinesFigure::stale`). Sent only when true.
    #[serde(default, skip_serializing_if = "is_false")]
    pub stale: bool,
    /// What the folder takes on disk, measured in the background. Absent until measured, and for
    /// a removed worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    /// Local time when the folder was removed. Only for state `Removed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_at: Option<String>,
    /// The commit the worktree was at when its folder was removed. Only for state `Removed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_sha: Option<String>,
    /// For an agent worktree: the feature branch it merges into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "is_agent_kind")]
    pub kind: WorktreeKind,
    /// How the branch went into its parent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integrated: Option<Integrated>,
}

/// Free space on the volume that holds the worktrees. While `low`, new worktrees wait and the
/// app shows a warning.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskState {
    pub free_bytes: u64,
    pub threshold_bytes: u64,
    pub low: bool,
    /// What the listed worktrees take together (the sizes measured so far).
    pub worktrees_bytes: u64,
}

/// How the last run of the project's worktree setup command went.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeSetupResult {
    pub branch: String,
    pub agent: String,
    pub ok: bool,
    pub timed_out: bool,
    /// None when the command was killed (a timeout).
    pub exit_code: Option<i32>,
    /// The last ~4 kB of its output.
    pub output: String,
    pub seconds: f64,
    /// Local time when it ended.
    pub at: String,
}

/// The project's worktree setup (`[worktree] setup` in `.metal/project.toml`): the command,
/// whether the user approved exactly this command for this project, and how its last run went.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeSetup {
    pub command: Option<String>,
    pub approved: bool,
    pub last_result: Option<WorktreeSetupResult>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// One commit of a worktree's branch that is not in its base.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnmergedCommit {
    pub hash: String,
    pub short: String,
    pub subject: String,
}

/// The answer to `memory.read`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryBody {
    pub body: String,
}

/// One earlier version of a note, as `memory.history` lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteVersion {
    /// Local ISO 8601 time with offset.
    pub time: String,
    /// `None` is the user or someone outside Metal.
    pub agent_id: Option<String>,
    /// An agent name, "You" or "Someone outside Metal".
    pub name: String,
    pub size: u64,
    pub body: String,
}

/// The answer to `memory.history`: the versions of one note, newest first, at most 50.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoteHistory {
    pub versions: Vec<NoteVersion>,
}

/// The answer to `artifact.read`: `truncated` is true when only the first part of the file is in `body`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactBody {
    pub body: String,
    pub truncated: bool,
}

/// The note as it is now, when it changed after the version a `memory.write` started from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryConflict {
    pub body: String,
    pub updated_at: String,
    /// Who wrote it: "Developer #2", or "Someone outside Metal".
    pub writer: String,
}

/// The answer to `memory.write`: `conflict` is `None` when the note was saved; otherwise nothing
/// was written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryWriteResult {
    pub conflict: Option<MemoryConflict>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowSource {
    Project,
    Global,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    /// An agent does the step.
    Agent,
    /// The step waits for the user to approve or reject.
    Gate,
    /// The step runs another workflow of the library as a child run.
    Workflow,
}

/// One step as the workflow file defines it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepDef {
    pub id: String,
    pub title: String,
    pub kind: StepKind,
    /// The role of an agent step; `None` for a gate or a workflow step.
    pub role: Option<String>,
    pub prompt: String,
    /// Ids of the steps that must be done first.
    pub needs: Vec<String>,
    /// Id of the step whose worktree this step works in.
    pub in_worktree_of: Option<String>,
    /// Id of the step whose reported items this step runs once for; absent from older sidecars.
    #[serde(default)]
    pub for_each: Option<String>,
    /// Name of the library workflow a workflow step runs; absent from older sidecars.
    #[serde(default)]
    pub workflow: Option<String>,
}

/// That an agent wrote or changed a workflow file and the user has not accepted it yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowReview {
    /// The writing agent's name.
    pub by: String,
    pub agent_id: String,
    /// ISO time of the write.
    pub time: String,
    /// The file did not exist before: rejecting deletes it.
    pub is_new: bool,
}

/// A workflow from the library (a YAML file). An invalid file has `error` set and no steps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDef {
    pub name: String,
    pub source: WorkflowSource,
    pub description: String,
    pub steps: Vec<StepDef>,
    pub error: Option<String>,
    /// Set while the file waits for the user's approval; absent from older sidecars.
    #[serde(default)]
    pub review: Option<WorkflowReview>,
    /// The version string of the effective file; absent from older sidecars.
    #[serde(default)]
    pub updated_at: Option<String>,
    /// The file as shown to the user: `.metal/workflows/x.yaml` for a project file, `~/...` otherwise.
    #[serde(default)]
    pub path: String,
    /// Which folders hold a file of this name, lowest first.
    #[serde(default)]
    pub layers: Vec<WorkflowSource>,
}

/// One step as `workflow.write` carries it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefStep {
    pub id: String,
    pub title: String,
    pub kind: StepKind,
    pub role: Option<String>,
    pub prompt: String,
    pub needs: Vec<String>,
    pub in_worktree_of: Option<String>,
    pub for_each: Option<String>,
    pub workflow: Option<String>,
}

/// The workflow as the editor writes it with `workflow.write`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowInput {
    pub description: String,
    pub steps: Vec<DefStep>,
}

/// The answer to `workflow.write`: `conflict` is `None` when the file was written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowWriteResult {
    pub conflict: Option<RoleConflict>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Pending,
    Running,
    /// A gate that waits for the user.
    Gate,
    Done,
    Failed,
    Skipped,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowItemStatus {
    Pending,
    Running,
    Done,
    Failed,
    Stopped,
}

/// One item of a `for_each` step: one agent works on it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowItem {
    /// Counts from 1.
    pub index: u32,
    pub text: String,
    pub status: WorkflowItemStatus,
    pub agent_id: Option<String>,
    /// The child run that works on the item, for a workflow step; absent from older sidecars.
    #[serde(default)]
    pub run_id: Option<String>,
    pub result: Option<String>,
    pub note: Option<String>,
}

/// One step of a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepRun {
    pub id: String,
    pub title: String,
    pub kind: StepKind,
    pub role: Option<String>,
    pub prompt: String,
    pub needs: Vec<String>,
    pub in_worktree_of: Option<String>,
    #[serde(default)]
    pub for_each: Option<String>,
    /// The items of a `for_each` step once it runs; `None` before that and for other steps.
    #[serde(default)]
    pub items: Option<Vec<WorkflowItem>>,
    /// Name of the library workflow a workflow step runs.
    #[serde(default)]
    pub workflow: Option<String>,
    /// The child runs of a workflow step (one per item for `for_each`); empty for other steps.
    #[serde(default)]
    pub child_run_ids: Vec<String>,
    pub status: StepStatus,
    pub agent_ids: Vec<String>,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    pub result: Option<String>,
    /// A short reason, for example "Rejected by you: ...".
    pub note: Option<String>,
    /// The user paused this step. Always sent; missing in older files, which count as false.
    #[serde(default)]
    pub paused: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    /// Running when the sidecar ended; nothing of it is live. It can be resumed or stopped.
    Interrupted,
    Done,
    Failed,
    Stopped,
}

/// Who started a run: "You" (`agent_id` is `None`) or an agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartedBy {
    pub agent_id: Option<String>,
    pub name: String,
}

/// One line of a run's log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunChange {
    pub time: String,
    pub text: String,
}

/// One run of a workflow, whole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowRun {
    pub id: String,
    pub number: u32,
    pub name: String,
    pub status: RunStatus,
    pub input: String,
    pub started_by: StartedBy,
    pub parent_agent_id: Option<String>,
    /// The run whose workflow step started this run; absent from older sidecars.
    #[serde(default)]
    pub parent_run_id: Option<String>,
    #[serde(default)]
    pub parent_step_id: Option<String>,
    /// The item of the parent's `for_each` step this run works on (counts from 1).
    #[serde(default)]
    pub parent_item: Option<u32>,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub note: Option<String>,
    pub steps: Vec<StepRun>,
    /// The run's log, oldest first.
    pub changes: Vec<RunChange>,
    /// The user paused the whole run (its status stays `running`). Missing counts as false.
    #[serde(default)]
    pub paused: bool,
}

/// The answer to `session.new`: the run that is current now, the agents it stopped (children first) and the workflow runs that stopped with them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionReset {
    pub run: String,
    pub agents: Vec<String>,
    pub workflow_runs: Vec<String>,
}

/// The answer to `workflow.start`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowStarted {
    pub run_id: String,
}

/// A step as the user's form describes it, in `workflow.edit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditStep {
    /// For an added step: `None` makes an id from the title. Ignored for an update.
    pub id: Option<String>,
    pub title: String,
    pub kind: StepKind,
    pub role: Option<String>,
    pub prompt: String,
    pub needs: Vec<String>,
    pub in_worktree_of: Option<String>,
    pub for_each: Option<String>,
    /// The library workflow of a workflow step. Always sent; missing counts as none.
    #[serde(default)]
    pub workflow: Option<String>,
}

/// One change to the steps of a running run that have not started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum WorkflowEdit {
    /// A new step at the end.
    Add { step: EditStep },
    /// Replaces title, role, prompt, needs, worktree, `for_each` and workflow; the kind stays.
    Update {
        #[serde(rename = "stepId")]
        step_id: String,
        step: EditStep,
    },
    /// Adds an approval gate right before the step.
    GateBefore {
        #[serde(rename = "stepId")]
        step_id: String,
    },
    /// Removes the step; the steps that needed it get its needs.
    Remove {
        #[serde(rename = "stepId")]
        step_id: String,
    },
}

/// The answer to `workflow.edit`: the step added, changed, the new gate, or the one removed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowEdited {
    pub step_id: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub project: Option<String>,
    pub default_account: Option<String>,
    pub agents: Vec<AgentInfo>,
    pub approvals: Vec<Approval>,
    pub questions: Vec<Question>,
    pub accounts: Vec<AccountState>,
    pub roles: Vec<RoleSummary>,
    pub limits: Limits,
    pub limit_layers: LimitLayers,
    /// Always sent; a sidecar that predates notifications leaves it out, which counts as all on.
    #[serde(default)]
    pub notifications: Notifications,
    /// A sidecar that predates the cleanup switches leaves it out, which counts as all on.
    #[serde(default)]
    pub cleanup_settings: CleanupSettings,
    pub messages: Vec<Message>,
    pub mcp: Vec<McpServer>,
    /// Open holds first, then the newest resolved ones.
    pub holds: Vec<Hold>,
    pub notes: Vec<Note>,
    /// Absent from a sidecar that predates the trash.
    #[serde(default)]
    pub trash: Vec<TrashItem>,
    pub tasks: Vec<Task>,
    pub worktrees: Vec<Worktree>,
    /// Free space on the volume of the worktrees. Absent from an older sidecar.
    #[serde(default)]
    pub disk: Option<DiskState>,
    /// The worktree setup command of the project and its approval. Absent from an older sidecar.
    #[serde(default)]
    pub worktree_setup: Option<WorktreeSetup>,
    /// Absent from a sidecar that predates artifacts.
    #[serde(default)]
    pub artifacts: Vec<Artifact>,
    /// Absent from a sidecar that predates screenshots.
    #[serde(default)]
    pub screenshots: Vec<Screenshot>,
    /// The workflow library. Absent from a sidecar that predates workflows.
    #[serde(default)]
    pub workflows: Vec<WorkflowDef>,
    /// Runs, newest first, at most 20.
    #[serde(default)]
    pub workflow_runs: Vec<WorkflowRun>,
    /// What the role editor offers. Absent from a sidecar that predates the role editor.
    #[serde(default)]
    pub role_options: RoleOptions,
    /// Role files that could not be loaded.
    #[serde(default)]
    pub role_errors: Vec<RoleError>,
    /// Always 0 since asks stopped waiting (no ask is refused for a wait cycle). Absent from an
    /// older sidecar, which counts as 0.
    #[serde(default)]
    pub wait_cycles_refused: u64,
    /// Token and cost figures (round 3). Absent from a sidecar that predates usage tracking.
    #[serde(default)]
    pub usage: Option<UsageLive>,
    /// Lines changed (round 3). Absent from an older sidecar.
    #[serde(default)]
    pub lines: Option<LinesLive>,
    /// The project folder's git summary (round 3). Absent from an older sidecar.
    #[serde(default)]
    pub git: Option<GitSummary>,
    /// Messages waiting for their agent; agents with none are left out. Absent from an older sidecar.
    #[serde(default)]
    pub queues: Vec<AgentQueue>,
    /// Background tasks still running in the current run. Absent from an older sidecar.
    #[serde(default)]
    pub background_tasks: Vec<BackgroundTask>,
}

// ---- round 3, batch 1: usage and cost, lines changed, the git summary ----------------------------

/// Tokens and the cost estimate of one figure. The cost is an estimate in US dollars; `None` means
/// nothing of it is priced. `unpriced_tokens` are tokens (all four kinds) of models without a price,
/// so a `Some` cost with unpriced tokens is a lower bound.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageTotals {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub cost_usd: Option<f64>,
    pub unpriced_tokens: u64,
    pub turns: u64,
}

/// The estimated share of an account's limit window that one agent used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LimitShare {
    pub account: String,
    pub window: String,
    pub percent: f64,
}

/// The figure of one agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUsage {
    pub agent_id: String,
    pub totals: UsageTotals,
    /// True while the figure includes an overlay of a turn in progress.
    pub live: bool,
    pub limit_share: Option<LimitShare>,
}

/// The figure of the sidecar run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunUsage {
    pub id: String,
    pub number: u32,
    pub started_at: Option<String>,
    pub totals: UsageTotals,
}

/// A figure with the key it is grouped by (role, model or account).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyedTotals {
    pub key: String,
    pub totals: UsageTotals,
}

/// The figure of a workflow run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowUsage {
    pub run_id: String,
    pub totals: UsageTotals,
    pub lines: Option<LinesFigure>,
}

/// Tokens in one minute of the run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MinuteTokens {
    pub minute: String,
    pub tokens: u64,
}

/// The live usage figures, in the snapshot and in `usage.updated`. In the snapshot `agents` lists
/// every agent with a recorded turn; in the event only the agents of the current run whose figures
/// changed, and the app replaces those entries and keeps the rest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageLive {
    pub as_of: String,
    pub run: RunUsage,
    pub agents: Vec<AgentUsage>,
    pub by_role: Vec<KeyedTotals>,
    pub by_model: Vec<KeyedTotals>,
    pub by_account: Vec<KeyedTotals>,
    pub workflows: Vec<WorkflowUsage>,
    pub per_minute: Vec<MinuteTokens>,
}

/// Where lines were counted: from git, from the agents' own edit calls, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinesSource {
    #[default]
    Git,
    Edits,
    Mixed,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LinesFigure {
    pub added: u64,
    pub removed: u64,
    pub files: u64,
    pub commits: u64,
    pub source: LinesSource,
    /// The figure is the last one that could be measured, or an estimate (an old worktree, a merge
    /// of foreign work). Absent from an older sidecar (false).
    #[serde(default, skip_serializing_if = "is_false")]
    pub stale: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunLines {
    pub added: u64,
    pub removed: u64,
    pub files: u64,
    pub commits: u64,
    pub branches: u64,
    pub source: LinesSource,
    /// True when any figure that went into the run's is stale.
    #[serde(default, skip_serializing_if = "is_false")]
    pub stale: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentLines {
    pub agent_id: String,
    pub branch: Option<String>,
    pub figure: LinesFigure,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchLines {
    pub branch: String,
    pub agent_id: Option<String>,
    pub agent_name: String,
    pub base: String,
    pub figure: LinesFigure,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderLines {
    pub branch: Option<String>,
    pub figure: LinesFigure,
}

/// The live lines-changed figures, in the snapshot and in `lines.updated` (always the whole value).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinesLive {
    pub as_of: String,
    pub run: RunLines,
    pub agents: Vec<AgentLines>,
    pub branches: Vec<BranchLines>,
    pub project_folder: FolderLines,
    /// The user's own commits of the last 30 days: a figure of their own, never part of `run`,
    /// `agents` or `branches`. Absent from an older sidecar (all zero).
    #[serde(default)]
    pub user: LinesFigure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitOperation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

/// The project folder's git state: what the sidebar's project line and the Code header need.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitSummary {
    pub repo: bool,
    /// The sentence for the empty state when `repo` is false.
    pub reason: Option<String>,
    /// None when detached or with no repository.
    pub branch: Option<String>,
    pub detached: bool,
    pub head: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub remote: Option<String>,
    pub dirty: u32,
    pub staged: u32,
    pub operation: Option<GitOperation>,
    pub fetched_at: Option<String>,
    pub gh_installed: bool,
}

// ---- round 3, batch 2: git status, diff, stage, commit, discard, log, branches, remote -------------

/// One changed file of a git status (`index` and `worktree` are the porcelain letters, "" for none;
/// "?" only in `worktree`, with an empty `index`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFile {
    pub path: String,
    pub old_path: Option<String>,
    pub index: String,
    pub worktree: String,
    pub added: u32,
    pub removed: u32,
    pub binary: bool,
    /// Names of shared-checkout agents whose counted edits touched the file this run.
    pub agents: Vec<String>,
}

/// An open agent whose folder is the target of a status.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitWorkingAgent {
    pub agent_id: String,
    pub name: String,
}

/// The answer to `git.status`, and what the writes answer with: the files of one place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStatus {
    /// The target: None is the project folder, otherwise the worktree's branch.
    pub branch: Option<String>,
    pub repo: bool,
    pub reason: Option<String>,
    /// The branch checked out there; None when detached.
    pub current: Option<String>,
    pub detached: bool,
    pub head: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Worktrees only.
    pub base: Option<String>,
    pub ahead_of_base: u32,
    pub operation: Option<GitOperation>,
    pub files: Vec<GitFile>,
    pub total_files: u32,
    pub truncated: bool,
    pub working_agents: Vec<GitWorkingAgent>,
    pub can_write: bool,
    pub write_blocked_reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitLineKind {
    Context,
    Add,
    Del,
    /// "\ No newline at end of file".
    Noeol,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitDiffLine {
    pub kind: GitLineKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHunk {
    pub index: u32,
    pub header: String,
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    pub section: String,
    pub lines: Vec<GitDiffLine>,
}

/// Which side of the index a diff shows, or a commit's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitDiffSide {
    Unstaged,
    Staged,
    Commit,
}

/// The answer to `git.diff`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDiff {
    pub branch: Option<String>,
    pub path: String,
    pub old_path: Option<String>,
    pub side: GitDiffSide,
    pub commit: Option<String>,
    pub binary: bool,
    pub added: u32,
    pub removed: u32,
    pub truncated: bool,
    pub too_large: bool,
    /// 12 hex characters: the `diff_hash` of hunk requests.
    pub hash: String,
    pub notice: Option<String>,
    pub hunks: Vec<GitHunk>,
}

/// A file, or one hunk of it, in a stage, unstage or discard request. `diff_hash` is required when
/// `hunk` is set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitItem {
    pub path: String,
    pub hunk: Option<u32>,
    pub diff_hash: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitAuthorKind {
    Agent,
    User,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommit {
    pub hash: String,
    pub short: String,
    pub subject: String,
    /// The git author name, never the e-mail.
    pub author: String,
    pub author_kind: GitAuthorKind,
    pub agent_id: Option<String>,
    pub agent_name: Option<String>,
    pub run_id: Option<String>,
    pub time: String,
    pub added: u32,
    pub removed: u32,
    pub files: u32,
    pub merge: bool,
}

/// The answer to `git.show`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitShow {
    pub commit: GitCommit,
    pub body: String,
    pub files: Vec<GitFile>,
    pub truncated: bool,
}

/// The answer to `git.commit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitCommitted {
    pub commit: GitCommit,
    pub status: GitStatus,
}

/// A path that could not be discarded, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitDiscardFailure {
    pub path: String,
    pub error: String,
}

/// What a discard threw away.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitLost {
    pub path: String,
    pub added: u32,
    pub removed: u32,
}

/// The answer to `git.discard`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitDiscarded {
    pub discarded: u32,
    pub failed: Vec<GitDiscardFailure>,
    pub lost: Vec<GitLost>,
    pub status: GitStatus,
}

/// The answer to `git.log`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitLog {
    #[serde(rename = "ref")]
    pub reference: String,
    /// The hash that pins the history for the next pages.
    pub head: String,
    pub base: Option<String>,
    pub commits: Vec<GitCommit>,
    pub next_cursor: Option<String>,
}

/// The newest commit of a branch, as the branch list shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitLastCommit {
    pub short: String,
    pub subject: String,
    pub time: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitLinesCount {
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitBranch {
    pub name: String,
    pub current: bool,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Agent branches only.
    pub ahead_of_base: Option<u32>,
    pub base: Option<String>,
    pub agent_id: Option<String>,
    pub agent_name: Option<String>,
    pub worktree_path: Option<String>,
    pub in_use: bool,
    pub last_commit: GitLastCommit,
    pub lines: Option<GitLinesCount>,
}

/// The answer to `git.branches`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitBranches {
    pub current: Option<String>,
    pub detached: bool,
    pub remotes: Vec<String>,
    pub branches: Vec<GitBranch>,
    pub truncated: bool,
}

/// The answer to `git.switch`, `git.branch.create` and `git.fetch`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitSummaryResult {
    pub summary: GitSummary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitPullOutcome {
    UpToDate,
    FastForward,
}

/// The answer to `git.pull`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitPulled {
    pub outcome: GitPullOutcome,
    pub commits: u32,
    pub summary: GitSummary,
}

/// The answer to `git.push`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitPushed {
    pub pushed: u32,
    pub upstream: String,
    pub set_upstream: bool,
    pub summary: GitSummary,
}

/// The answer to `git.pr`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitPullRequest {
    pub url: String,
    pub existed: bool,
    pub pushed: bool,
}

// ---- reports ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportBucket {
    Day,
    Week,
    Month,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportScope {
    Project,
    All,
}

/// What the columns of the usage chart are split by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageStack {
    Account,
    Role,
    Model,
}

/// The dimension of the usage breakdown table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageBreakdown {
    Role,
    Account,
    Model,
    Workflow,
    Project,
}

/// The window of the limit chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitKind {
    Session,
    WeeklyAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportGranularity {
    Day,
    Turn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinesGroup {
    Role,
    Agent,
    Project,
}

/// One column segment of the usage chart: the figure of one stack key in one bucket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageSeriesPoint {
    /// The first day of the bucket, `YYYY-MM-DD`.
    pub start: String,
    pub key: String,
    #[serde(flatten)]
    pub totals: UsageTotals,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LimitPoint {
    pub time: String,
    pub percent: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitSeries {
    pub account: String,
    pub window: String,
    pub pause_at_percent: f64,
    pub points: Vec<LimitPoint>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BreakdownRow {
    pub key: String,
    pub label: String,
    pub totals: UsageTotals,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LargestRun {
    pub project: String,
    pub project_name: String,
    pub run_id: String,
    pub number: u32,
    pub title: Option<String>,
    pub started_at: Option<String>,
    pub live: bool,
    pub totals: UsageTotals,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LargestAgent {
    pub project: String,
    pub project_name: String,
    pub run_id: String,
    pub agent_id: String,
    pub name: String,
    pub role: String,
    pub totals: UsageTotals,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitPause {
    pub account: String,
    pub window: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub reason: String,
}

/// A project the ledger knows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectRef {
    pub path: String,
    pub name: String,
}

/// The answer to `usage.report`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageReport {
    pub from: String,
    pub to: String,
    pub bucket: ReportBucket,
    pub scope: ReportScope,
    pub account: Option<String>,
    pub totals: UsageTotals,
    pub series: Vec<UsageSeriesPoint>,
    pub limit_series: Vec<LimitSeries>,
    pub breakdown: Vec<BreakdownRow>,
    pub largest_runs: Vec<LargestRun>,
    pub largest_agents: Vec<LargestAgent>,
    pub pauses: Vec<LimitPause>,
    pub pause_count: u32,
    pub projects: Vec<ProjectRef>,
    pub accounts: Vec<String>,
}

/// The answer to `usage.export`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageExported {
    pub path: String,
    pub rows: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PriceFile {
    /// "builtin", "global" or "project".
    pub layer: String,
    pub path: String,
    pub exists: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceRow {
    pub model: String,
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write5m: f64,
    pub cache_write1h: f64,
    pub layer: String,
    pub tokens_seen: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PriceAlias {
    pub alias: String,
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnpricedModel {
    pub model: String,
    pub tokens: u64,
    pub sdk_cost_usd: Option<f64>,
}

/// The answer to `usage.prices`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsagePrices {
    pub files: Vec<PriceFile>,
    pub models: Vec<PriceRow>,
    pub aliases: Vec<PriceAlias>,
    pub web_search_per_1k: f64,
    pub unpriced: Vec<UnpricedModel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinesTotals {
    pub added: u64,
    pub removed: u64,
    pub commits: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinesBucket {
    pub start: String,
    pub added: u64,
    pub removed: u64,
    pub commits: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinesGroupRow {
    pub key: String,
    pub label: String,
    pub added: u64,
    pub removed: u64,
    pub commits: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinesRun {
    pub project: String,
    pub project_name: String,
    pub run_id: String,
    pub number: u32,
    pub title: Option<String>,
    pub started_at: Option<String>,
    pub commits: u64,
    pub added: u64,
    pub removed: u64,
    /// Commits reachable from the current branch of the run's project; None when that folder is gone or is no repository.
    pub merged: Option<u64>,
    /// True when a figure that went into the run is stale. Known for the open project only.
    #[serde(default, skip_serializing_if = "is_false")]
    pub stale: bool,
}

/// The answer to `lines.report`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinesReport {
    pub from: String,
    pub to: String,
    pub bucket: ReportBucket,
    pub scope: ReportScope,
    pub totals: LinesTotals,
    pub buckets: Vec<LinesBucket>,
    pub groups: Vec<LinesGroupRow>,
    pub runs: Vec<LinesRun>,
    pub projects: Vec<ProjectRef>,
}


// ---- round 3, batch 3: search ----------------------------------------------------------------------

/// What `search.query` looks through: the stored text the app does not hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchKind {
    Activity,
    Message,
    Note,
    Artifact,
}

/// One place where the stored text matched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub kind: SearchKind,
    /// Activity: the agent whose transcript it is; message: the sender; note and artifact: the last
    /// writer's id when it is in this run.
    pub agent_id: Option<String>,
    /// Also set for a writer of an earlier run, and "You".
    pub agent_name: Option<String>,
    /// Activity: `AgentEvent.seq`; message: `Message.seq`.
    pub seq: Option<i64>,
    /// Local time of the line, or of the file's last change.
    pub time: Option<String>,
    pub title: String,
    /// At most 160 characters around the first match.
    pub snippet: String,
    /// Occurrences in the item: 1 for a line, the body count for a note or artifact.
    pub count: u32,
    /// Notes only.
    pub scope: Option<NoteScope>,
    pub role: Option<String>,
    /// Notes: `Note.path`; artifacts: `Artifact.name`.
    pub path: Option<String>,
}

/// The answer to `search.query`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub query: String,
    pub search_id: u32,
    pub took_ms: u32,
    /// The scan stopped at its time budget or for a newer search.
    pub partial: bool,
    /// More hits existed than the limit.
    pub truncated: bool,
    pub hits: Vec<SearchHit>,
}

/// What the app asks the sidecar to do. Serialized as `{"method": ..., "params": {...}}`;
/// [`Request`] adds the `id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "method", content = "params")]
pub enum Command {
    #[serde(rename = "hello")]
    Hello {},
    #[serde(rename = "project.open")]
    ProjectOpen { path: String },
    #[serde(rename = "snapshot")]
    Snapshot {},
    /// Sends a message to Master. `attachments` are absolute paths of image files. `now` interrupts the running turn and delivers
    /// at once; otherwise a message sent during a turn is queued (`agent.queue`). The answer is null.
    #[serde(rename = "master.send")]
    MasterSend {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        now: bool,
    },
    /// Sends a message to an agent; `attachments` and `now` as for `master.send`. The answer is null.
    #[serde(rename = "agent.send", rename_all = "camelCase")]
    AgentSend {
        agent_id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        now: bool,
    },
    /// The full input and output of one tool call, found by `AgentEvent.call_id`. The answer is a [`ToolDetail`].
    #[serde(rename = "agent.toolDetail", rename_all = "camelCase")]
    AgentToolDetail { agent_id: String, call_id: String },
    /// Changes the text of a queued message. The answer is `{}`; an error when the item is no longer queued.
    #[serde(rename = "queue.edit", rename_all = "camelCase")]
    QueueEdit { agent_id: String, id: String, text: String },
    /// Removes a queued message. The answer is `{}`; an error when the item is no longer queued.
    #[serde(rename = "queue.remove", rename_all = "camelCase")]
    QueueRemove { agent_id: String, id: String },
    /// Interrupts the running turn and delivers this queued message at once. The answer is `{}`; an error when the item is no longer queued.
    #[serde(rename = "queue.sendNow", rename_all = "camelCase")]
    QueueSendNow { agent_id: String, id: String },
    /// Stops a background task; `notify` also tells the agent the user stopped it. The answer is `{}`.
    #[serde(rename = "background.stop", rename_all = "camelCase")]
    BackgroundStop { agent_id: String, task_id: String, notify: bool },
    /// Closes the agent's session and resumes the same conversation with the role's current settings. The answer is `{}`.
    #[serde(rename = "agent.restart", rename_all = "camelCase")]
    AgentRestart { agent_id: String },
    #[serde(rename = "agent.events", rename_all = "camelCase")]
    AgentEvents { agent_id: String },
    #[serde(rename = "agent.interrupt", rename_all = "camelCase")]
    AgentInterrupt { agent_id: String },
    /// Pauses an open agent that is not idle; the answer is null or an error text.
    #[serde(rename = "agent.pause", rename_all = "camelCase")]
    AgentPause { agent_id: String },
    /// Resumes a paused or interrupted agent; the answer is null or an error text.
    #[serde(rename = "agent.resume", rename_all = "camelCase")]
    AgentResume { agent_id: String },
    #[serde(rename = "agent.stop", rename_all = "camelCase")]
    AgentStop { agent_id: String },
    /// "New session": stops Master and every open agent of the current run, children before parents, with what waits on them
    /// (approvals are cancelled, questions end, held spawns are dropped, the workflow runs they started are stopped), and, when
    /// the run has any agent, starts the next run with its figures at zero. The answer is a [`SessionReset`]. Nothing open is not an error.
    #[serde(rename = "session.new")]
    SessionNew {},
    #[serde(rename = "approval.resolve", rename_all = "camelCase")]
    ApprovalResolve {
        approval_id: String,
        decision: ApprovalDecision,
    },
    #[serde(rename = "account.resume")]
    AccountResume { account: String },
    #[serde(rename = "question.answer", rename_all = "camelCase")]
    QuestionAnswer { question_id: String, text: String },
    /// Sets one limit in one settings file; `value: None` removes the key from that file.
    /// `account` is set only for `MaxConcurrentByAccount`. The new values arrive as `limits.updated`.
    #[serde(rename = "limits.set")]
    LimitsSet {
        scope: LimitScope,
        key: LimitKey,
        account: Option<String>,
        value: Option<serde_json::Number>,
    },
    /// Switches one Mac notification on or off. The answer is `{}`; the new state arrives as
    /// `notifications.updated`.
    #[serde(rename = "notifications.set")]
    NotificationsSet { key: NotificationKey, value: bool },
    /// Switches one automatic-cleanup setting. The answer is `{}`; the new state arrives as
    /// `cleanup.settings_updated`.
    #[serde(rename = "cleanup.settings_set")]
    CleanupSettingsSet { key: CleanupSettingKey, value: bool },
    /// Re-reads the registry files and checks servers; `None` means all servers or all accounts.
    /// Results arrive as `mcp.updated`.
    #[serde(rename = "mcp.check")]
    McpCheck { server: Option<String>, account: Option<String> },
    /// Starts a browser sign-in. The answer is an [`McpConnectResult`].
    #[serde(rename = "mcp.connect")]
    McpConnect { server: String, account: String },
    /// Stores one Keychain entry (`None` removes it), then checks the server again.
    #[serde(rename = "mcp.secret.set")]
    McpSecretSet { server: String, account: String, key: String, value: Option<Secret> },
    /// Removes the browser sign-in or the Keychain entries of one account.
    #[serde(rename = "mcp.signout")]
    McpSignout { server: String, account: String },
    /// Reconnects the server in every running agent that uses it.
    #[serde(rename = "mcp.reconnect")]
    McpReconnect { server: String },
    /// Reads the entry of the effective layer; the answer is an [`McpRead`].
    #[serde(rename = "mcp.read")]
    McpRead { name: String },
    /// Writes one entry in the global or project registry file; the answer is a [`RoleWriteResult`].
    /// `base_updated_at` is the version of the file the edit started from; `None` means a new entry.
    #[serde(rename = "mcp.write", rename_all = "camelCase")]
    McpWrite { name: String, scope: RoleScope, server: McpServerInput, base_updated_at: Option<String> },
    /// Removes one entry from the global or project registry file. The answer is `{}`.
    #[serde(rename = "mcp.delete")]
    McpDelete { name: String, scope: RoleScope },
    /// Lists the MCP servers in each account's profile; the answer is an [`McpImportList`].
    #[serde(rename = "mcp.import.list")]
    McpImportList {},
    /// Copies servers of one account's profile into a registry file; the answer is an [`McpImportResult`].
    #[serde(rename = "mcp.import")]
    McpImport { account: String, names: Vec<String>, scope: RoleScope },
    /// Starts a held agent without the servers it waits for. The answer is `{}`.
    #[serde(rename = "hold.skip", rename_all = "camelCase")]
    HoldSkip { agent_id: String },
    /// Reads one note; the answer is a [`MemoryBody`].
    #[serde(rename = "memory.read")]
    MemoryRead { scope: NoteScope, role: Option<String>, path: String },
    /// Saves the user's edit of one note. The answer is a [`MemoryWriteResult`]; the new list
    /// arrives as `memory.updated`. `base_updated_at` is the `updatedAt` of the version the edit
    /// started from; `None` writes regardless.
    #[serde(rename = "memory.write", rename_all = "camelCase")]
    MemoryWrite { scope: NoteScope, role: Option<String>, path: String, body: String, base_updated_at: Option<String> },
    /// Lists the earlier versions of one note, newest first; the answer is a [`NoteHistory`].
    #[serde(rename = "memory.history")]
    MemoryHistory { scope: NoteScope, role: Option<String>, path: String },
    /// Reads one artifact; the answer is an [`ArtifactBody`].
    #[serde(rename = "artifact.read")]
    ArtifactRead { name: String },
    /// Deletes one artifact file and its index entry. The answer is `{}`; the new list arrives as
    /// `artifacts.updated`.
    #[serde(rename = "artifact.delete")]
    ArtifactDelete { name: String },
    /// Decides a screenshot review. The answer is `{}`; the new list arrives as `screenshots.updated`.
    #[serde(rename = "screenshot.review")]
    ScreenshotReview { id: String, decision: ScreenshotDecision, note: Option<String>, regions: Vec<ScreenshotRegion> },
    /// Deletes one screenshot. The answer is `{}`; the new list arrives as `screenshots.updated`.
    #[serde(rename = "screenshot.delete")]
    ScreenshotDelete { id: String },
    /// Releases the design gate of a task without approving its mockups. The answer is `{}`; the new
    /// task and screenshot lists follow.
    #[serde(rename = "design.skip", rename_all = "camelCase")]
    DesignSkip { task_id: u64 },
    /// Moves notes or artifacts to the trash. The answer is `{ trashed }`.
    #[serde(rename = "trash.put")]
    TrashPut { items: Vec<ItemRef> },
    /// Brings trash items back. The answer is a [`TrashRestored`].
    #[serde(rename = "trash.restore")]
    TrashRestore { ids: Vec<String> },
    /// Deletes the trash for good. The answer is `{}`.
    #[serde(rename = "trash.empty")]
    TrashEmpty {},
    /// Pins or unpins one item. The answer is `{}`.
    #[serde(rename = "pin.set")]
    PinSet { item: ItemRef, pinned: bool },
    /// Cleans or optimizes memory or artifacts. `items` limits the action. The answer is a [`CleanupResult`].
    #[serde(rename = "cleanup.run")]
    CleanupRun { target: CleanupTarget, role: Option<String>, mode: CleanupMode, items: Option<Vec<ItemRef>> },
    /// Undoes a cleanup. The answer is `{}`.
    #[serde(rename = "cleanup.undo")]
    CleanupUndo { id: String },
    /// Adds a task as "You". The answer is a [`TaskCreated`]; the card arrives as `task.updated`.
    #[serde(rename = "task.create")]
    TaskCreate {
        title: String,
        detail: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        needs: Option<Vec<u64>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        files: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tier: Option<Tier>,
    },
    /// Changes a task whoever owns it; `None` leaves a field as it is. The answer is `{}`.
    #[serde(rename = "task.update")]
    TaskUpdate {
        id: u64,
        title: Option<String>,
        detail: Option<String>,
        status: Option<TaskStatus>,
        note: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        needs: Option<Vec<u64>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        files: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tier: Option<Tier>,
    },
    /// Removes one task. The answer is `{}`; `tasks.removed` follows.
    #[serde(rename = "task.delete")]
    TaskDelete { id: u64 },
    /// Removes every task that is done. The answer is a [`TasksCleared`].
    #[serde(rename = "tasks.clear_done")]
    TasksClearDone {},
    /// Sets `account` in `.metal/project.toml`: the default account of agents created from now on.
    /// The answer is `{}`; the new value arrives as `project.updated`.
    #[serde(rename = "project.account.set")]
    ProjectAccountSet { account: String },
    /// Asks the sidecar to look at the worktrees again; `worktrees.updated` follows if something
    /// changed. The answer is null.
    #[serde(rename = "worktrees.refresh")]
    WorktreesRefresh {},
    /// Merges the branch into its base. The answer is null or an error text.
    #[serde(rename = "worktree.merge")]
    WorktreeMerge { branch: String },
    /// Removes the worktree and its branch. `force` also drops unmerged commits and uncommitted changes.
    #[serde(rename = "worktree.remove")]
    WorktreeRemove { branch: String, force: bool },
    /// Approves exactly this setup command for this project. Refused when the command in
    /// `.metal/project.toml` is not this one any more. The answer is null; `worktree.setup.updated` follows.
    #[serde(rename = "worktree.setup.approve")]
    WorktreeSetupApprove { command: String },
    /// Starts a run of a library workflow; the answer is a [`WorkflowStarted`] or an error text.
    #[serde(rename = "workflow.start")]
    WorkflowStart { name: String, input: String },
    /// Stops a running run.
    #[serde(rename = "workflow.stop", rename_all = "camelCase")]
    WorkflowStop { run_id: String },
    /// Pauses one step of a run, or the whole run when `step_id` is `None`.
    #[serde(rename = "workflow.pause", rename_all = "camelCase")]
    WorkflowPause { run_id: String, step_id: Option<String> },
    /// Resumes one step of a run, or the whole run when `step_id` is `None`.
    #[serde(rename = "workflow.resume", rename_all = "camelCase")]
    WorkflowResume { run_id: String, step_id: Option<String> },
    /// Approves or rejects a waiting gate.
    #[serde(rename = "workflow.gate", rename_all = "camelCase")]
    WorkflowGate { run_id: String, step_id: String, approve: bool, note: Option<String> },
    /// Reads the workflow files again; `workflows.updated` follows.
    #[serde(rename = "workflows.refresh")]
    WorkflowsRefresh {},
    /// Approves or rejects a workflow an agent wrote. Rejecting puts back the earlier text or
    /// deletes the file; the answer is null or an error text, and `workflows.updated` follows.
    #[serde(rename = "workflow.review")]
    WorkflowReview { name: String, approve: bool },
    /// Changes the steps of a running run that have not started. The answer is a
    /// [`WorkflowEdited`] or an error text, and `workflow.updated` follows.
    #[serde(rename = "workflow.edit", rename_all = "camelCase")]
    WorkflowEdit { run_id: String, edit: WorkflowEdit },
    /// Writes one workflow file in the global or project folder; the answer is a
    /// [`WorkflowWriteResult`] or an error text. `base_updated_at` is the version the editor loaded,
    /// `None` when the write creates the file in that scope.
    #[serde(rename = "workflow.write", rename_all = "camelCase")]
    WorkflowWrite { name: String, scope: RoleScope, workflow: WorkflowInput, base_updated_at: Option<String> },
    /// Removes that scope's file of the workflow; the answer is `{}` or an error text.
    #[serde(rename = "workflow.delete")]
    WorkflowDelete { name: String, scope: RoleScope },
    /// Reads the prompt of the effective file of one role; the answer is a [`RoleBody`].
    #[serde(rename = "role.read")]
    RoleRead { name: String },
    /// Writes one role file in the global or project folder; the answer is a [`RoleWriteResult`] or an
    /// error text. `base_updated_at` is the version the editor loaded, `None` when the write creates
    /// the file in that scope.
    #[serde(rename = "role.write", rename_all = "camelCase")]
    RoleWrite { name: String, scope: RoleScope, role: RoleInput, base_updated_at: Option<String> },
    /// Removes that scope's file of the role; the answer is `{}` or an error text.
    #[serde(rename = "role.delete")]
    RoleDelete { name: String, scope: RoleScope },
    /// Reads the three role folders again; `roles.updated` follows.
    #[serde(rename = "roles.reload")]
    RolesReload {},
    /// The usage report; the answer is a [`UsageReport`].
    #[serde(rename = "usage.report", rename_all = "camelCase")]
    UsageReport {
        from: String,
        to: String,
        bucket: ReportBucket,
        scope: ReportScope,
        account: Option<String>,
        stack: UsageStack,
        breakdown: UsageBreakdown,
        limit_kind: LimitKind,
        limit_hours: u32,
    },
    /// Writes the usage as CSV to `path` (from the save dialog); the answer is a [`UsageExported`].
    #[serde(rename = "usage.export")]
    UsageExport { from: String, to: String, scope: ReportScope, account: Option<String>, granularity: ExportGranularity, path: String, overwrite: bool },
    /// The effective price table; the answer is a [`UsagePrices`].
    #[serde(rename = "usage.prices")]
    UsagePrices {},
    /// The lines-changed report; the answer is a [`LinesReport`].
    #[serde(rename = "lines.report", rename_all = "camelCase")]
    LinesReport { from: String, to: String, bucket: ReportBucket, scope: ReportScope, group_by: LinesGroup },
    /// The files changed in one place (`branch` None: the project folder); the answer is a [`GitStatus`].
    #[serde(rename = "git.status")]
    GitStatus { branch: Option<String> },
    /// One file's diff; the answer is a [`GitDiff`]. `commit` is set for the `commit` side.
    #[serde(rename = "git.diff")]
    GitDiff { branch: Option<String>, path: String, side: GitDiffSide, commit: Option<String>, context: u32 },
    /// One commit with its files; the answer is a [`GitShow`].
    #[serde(rename = "git.show")]
    GitShow { branch: Option<String>, hash: String },
    /// Stages files or hunks; the answer is the [`GitStatus`] after.
    #[serde(rename = "git.stage")]
    GitStage { branch: Option<String>, items: Vec<GitItem> },
    /// Unstages files or hunks; the answer is the [`GitStatus`] after.
    #[serde(rename = "git.unstage")]
    GitUnstage { branch: Option<String>, items: Vec<GitItem> },
    /// Commits what is staged; the answer is a [`GitCommitted`].
    #[serde(rename = "git.commit")]
    GitCommit { branch: Option<String>, message: String },
    /// Throws away the named changes for good; the answer is a [`GitDiscarded`].
    #[serde(rename = "git.discard")]
    GitDiscard { branch: Option<String>, items: Vec<GitItem> },
    /// The commits of a ref, newest first, a page at a time; the answer is a [`GitLog`].
    #[serde(rename = "git.log")]
    GitLog { #[serde(rename = "ref")] reference: String, base: Option<String>, limit: u32, cursor: Option<String> },
    /// The local branches; the answer is a [`GitBranches`].
    #[serde(rename = "git.branches")]
    GitBranches {},
    /// Switches the project folder to a branch; the answer is a [`GitSummaryResult`].
    #[serde(rename = "git.switch")]
    GitSwitch { name: String },
    /// Creates a branch and switches to it; the answer is a [`GitSummaryResult`].
    #[serde(rename = "git.branch.create")]
    GitBranchCreate { name: String, from: Option<String> },
    /// Fetches the remote; the answer is a [`GitSummaryResult`].
    #[serde(rename = "git.fetch")]
    GitFetch {},
    /// Fetches and fast-forwards; the answer is a [`GitPulled`].
    #[serde(rename = "git.pull")]
    GitPull {},
    /// Pushes a branch (None: the project folder's); the answer is a [`GitPushed`].
    #[serde(rename = "git.push")]
    GitPush { branch: Option<String> },
    /// Opens a pull request through `gh`; the answer is a [`GitPullRequest`].
    #[serde(rename = "git.pr")]
    GitPr { branch: String, base: String, title: String, body: String, draft: bool },
    /// Recomputes the git summary now. The answer is null.
    #[serde(rename = "git.refresh")]
    GitRefresh {},
    /// Searches the stored text (transcripts, messages, note and artifact bodies); the answer is a
    /// [`SearchResult`]. `search_id` is chosen by the app and echoed back.
    #[serde(rename = "search.query", rename_all = "camelCase")]
    SearchQuery { query: String, kinds: Vec<SearchKind>, limit: u32, search_id: u32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    #[serde(flatten)]
    pub command: Command,
}

/// The sidecar's answer to one [`Request`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub id: i64,
    pub ok: bool,
    #[serde(default)]
    pub result: serde_json::Value,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

/// Something the sidecar reports without being asked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {
    #[serde(rename = "agent.created")]
    AgentCreated { agent: AgentInfo },
    #[serde(rename = "agent.updated")]
    AgentUpdated { agent: AgentInfo },
    #[serde(rename = "agent.event")]
    AgentEvent { entry: AgentEvent },
    /// A chunk of streamed assistant text to append to block `block_id`. Never stored; the finished
    /// `agent.event` with the same `block_id` replaces the accumulated text.
    #[serde(rename = "agent.delta", rename_all = "camelCase")]
    AgentDelta { agent_id: String, block_id: String, text: String },
    /// One agent's waiting messages, replacing its list (empty: nothing waiting).
    #[serde(rename = "agent.queue", rename_all = "camelCase")]
    AgentQueue { agent_id: String, items: Vec<QueuedMessage> },
    /// The whole list of running background tasks for the run.
    #[serde(rename = "background.changed")]
    BackgroundChanged { tasks: Vec<BackgroundTask> },
    #[serde(rename = "approval.requested")]
    ApprovalRequested { approval: Approval },
    #[serde(rename = "approval.resolved")]
    ApprovalResolved { approval: Approval },
    #[serde(rename = "question.asked")]
    QuestionAsked { question: Question },
    #[serde(rename = "question.answered")]
    QuestionAnswered { question: Question },
    #[serde(rename = "account.updated")]
    AccountUpdated { account: AccountState },
    #[serde(rename = "message.logged")]
    MessageLogged { message: Message },
    #[serde(rename = "limits.updated", rename_all = "camelCase")]
    LimitsUpdated { limits: Limits, limit_layers: LimitLayers },
    #[serde(rename = "notifications.updated")]
    NotificationsUpdated { notifications: Notifications },
    #[serde(rename = "cleanup.settings_updated")]
    CleanupSettingsUpdated { settings: CleanupSettings },
    /// The whole registry with its current states.
    #[serde(rename = "mcp.updated")]
    McpUpdated { servers: Vec<McpServer> },
    /// All open holds.
    #[serde(rename = "holds.updated")]
    HoldsUpdated { holds: Vec<Hold> },
    /// The whole list of notes.
    #[serde(rename = "memory.updated")]
    MemoryUpdated { notes: Vec<Note> },
    /// The whole list of artifacts.
    #[serde(rename = "artifacts.updated")]
    ArtifactsUpdated { artifacts: Vec<Artifact> },
    /// The whole list of screenshots.
    #[serde(rename = "screenshots.updated")]
    ScreenshotsUpdated { screenshots: Vec<Screenshot> },
    /// The whole trash.
    #[serde(rename = "trash.updated")]
    TrashUpdated { trash: Vec<TrashItem> },
    /// A cleanup ended.
    #[serde(rename = "cleanup.finished", rename_all = "camelCase")]
    CleanupFinished {
        id: String,
        trigger: CleanupTrigger,
        mode: CleanupMode,
        run_id: Option<String>,
        trashed: u64,
        changed: u64,
        saved_chars: u64,
    },
    /// Inserts the task, or replaces the one with the same id.
    #[serde(rename = "task.updated")]
    TaskUpdated { task: Task },
    /// These tasks no longer exist.
    #[serde(rename = "tasks.removed")]
    TasksRemoved { ids: Vec<u64> },
    /// The default account of the project changed.
    #[serde(rename = "project.updated", rename_all = "camelCase")]
    ProjectUpdated { default_account: Option<String> },
    /// The loop guard's counter of asks refused because of a wait cycle.
    #[serde(rename = "router.updated", rename_all = "camelCase")]
    RouterUpdated { wait_cycles_refused: u64 },
    /// The whole list of worktrees.
    #[serde(rename = "worktrees.updated")]
    WorktreesUpdated { worktrees: Vec<Worktree> },
    /// Free space of the volume of the worktrees: when it crosses the low-disk threshold, and
    /// while it is low whenever the figures change.
    #[serde(rename = "disk.updated")]
    DiskUpdated { disk: DiskState },
    /// The worktree setup command, its approval or its last result changed.
    #[serde(rename = "worktree.setup.updated")]
    WorktreeSetupUpdated { setup: WorktreeSetup },
    /// The whole workflow library.
    #[serde(rename = "workflows.updated")]
    WorkflowsUpdated { workflows: Vec<WorkflowDef> },
    /// Inserts one whole run, or replaces the one with the same id.
    #[serde(rename = "workflow.updated")]
    WorkflowUpdated { run: WorkflowRun },
    /// The whole role list, sent after every reload.
    #[serde(rename = "roles.updated", rename_all = "camelCase")]
    RolesUpdated { roles: Vec<RoleSummary>, role_errors: Vec<RoleError> },
    /// Live usage figures; `usage.agents` lists only the changed agents of the current run.
    #[serde(rename = "usage.updated")]
    UsageUpdated { usage: UsageLive },
    /// The whole lines-changed value.
    #[serde(rename = "lines.updated")]
    LinesUpdated { lines: LinesLive },
    /// The project folder's git summary; `changed` names the targets (None: the project folder,
    /// else a worktree branch) whose state changed.
    #[serde(rename = "git.updated")]
    GitUpdated { summary: GitSummary, changed: Vec<Option<String>> },
    #[serde(rename = "log")]
    Log { level: LogLevel, message: String },
}

/// One line from the sidecar: an answer or an event.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Response(Response),
    Event(Event),
}

/// Parses one line of sidecar output. A line with an `event` field is an event; anything else
/// must be a response.
pub fn parse_line(line: &str) -> Result<Incoming, serde_json::Error> {
    let value: serde_json::Value = serde_json::from_str(line)?;
    if value.get("event").is_some() {
        serde_json::from_value(value).map(Incoming::Event)
    } else {
        serde_json::from_value(value).map(Incoming::Response)
    }
}

/// Serializes a request as one protocol line, without the trailing newline.
pub fn request_line(id: u64, command: Command) -> String {
    serde_json::to_string(&Request { id, command }).expect("requests always serialize")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixtures() -> Vec<(String, String)> {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/protocol");
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("fixtures/protocol exists") {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "json") {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                out.push((name, std::fs::read_to_string(&path).unwrap()));
            }
        }
        out.sort();
        assert!(!out.is_empty(), "no fixtures found in {}", dir.display());
        out
    }

    #[test]
    fn every_fixture_parses() {
        for (name, text) in fixtures() {
            if name.starts_with("request.") {
                serde_json::from_str::<Request>(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
            } else {
                let incoming = parse_line(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
                let is_event = matches!(incoming, Incoming::Event(_));
                assert_eq!(is_event, name.starts_with("event."), "{name} parsed as the wrong kind");
            }
        }
    }

    #[test]
    fn requests_round_trip_to_the_same_json() {
        for (name, text) in fixtures() {
            if !name.starts_with("request.") {
                continue;
            }
            let mut expected: serde_json::Value = serde_json::from_str(&text).unwrap();
            let request: Request = serde_json::from_value(expected.clone()).unwrap();
            // Older fixtures omit keys the app always sends (as null).
            with_for_each_keys(&mut expected);
            let actual: serde_json::Value =
                serde_json::from_str(&request_line(request.id, request.command)).unwrap();
            assert_eq!(actual, expected, "{name}");
        }
    }

    #[test]
    fn snapshot_response_decodes() {
        let (_, text) = fixtures()
            .into_iter()
            .find(|(n, _)| n == "response.snapshot.json")
            .unwrap();
        let Incoming::Response(response) = parse_line(&text).unwrap() else {
            panic!("not a response");
        };
        assert!(response.ok);
        let snapshot: Snapshot = serde_json::from_value(response.result).unwrap();
        assert_eq!(snapshot.agents.len(), 3);
        assert_eq!(snapshot.notifications, Notifications::default());
        assert_eq!(snapshot.agents[1].status, AgentStatus::Running);
        assert_eq!(snapshot.agents[2].status, AgentStatus::Queued);
        assert!(snapshot.agents[2].status.is_open());
        assert_eq!(snapshot.limits.max_concurrent_by_account.get("work"), Some(&2));
        assert_eq!(snapshot.limits.pause_at_percent, 85.0);
        assert_eq!((snapshot.limits.asks_per_pair, snapshot.limits.ask_timeout_minutes), (5, 10));
        assert_eq!(snapshot.limit_layers.global.max_concurrent_by_account.as_ref().unwrap().get("work"), Some(&2));
        assert_eq!(snapshot.limit_layers.global.max_depth, None);
        assert_eq!(snapshot.limit_layers.project.pause_at_percent, Some(85.0));
        assert_eq!(snapshot.messages.len(), 2);
        assert_eq!(snapshot.messages[0].from_id, None);
        assert_eq!(snapshot.messages[0].kind, MessageKind::You);
        assert_eq!(snapshot.messages[1].to_id.as_deref(), Some("a2"));
        assert_eq!(snapshot.messages[1].kind, MessageKind::Spawn);
        assert!(!snapshot.accounts[0].paused);
        assert_eq!((snapshot.accounts[0].active, snapshot.accounts[0].queued), (1, 1));
        assert_eq!(snapshot.accounts[0].usage[0].percent, 16.0);
        assert_eq!(snapshot.questions.len(), 1);
        assert_eq!(snapshot.questions[0].status, QuestionStatus::Pending);
        assert_eq!(snapshot.questions[0].answer, None);
        assert_eq!(snapshot.mcp.len(), 3);
        let github = &snapshot.mcp[0];
        assert_eq!((github.kind, github.auth, github.source), (McpKind::Http, McpAuth::Browser, McpSource::Global));
        assert_eq!(github.tools.len(), 3);
        assert_eq!(github.used_by[0].title, "Developer");
        assert!(!github.used_by[0].optional);
        assert_eq!(github.connections[1].state, McpConnState::NeedsLogin);
        assert_eq!(snapshot.mcp[1].connections[0].missing_secrets, ["Authorization"]);
        assert_eq!(snapshot.mcp[2].kind, McpKind::Stdio);
        assert_eq!(snapshot.mcp[2].connections[1].state, McpConnState::Checking);
        assert_eq!(snapshot.holds.len(), 1);
        assert_eq!((snapshot.holds[0].server.as_str(), snapshot.holds[0].account.as_str()), ("github", "work"));
    }

    #[test]
    fn mcp_builtin_source_and_role_description() {
        let server: McpServer = serde_json::from_str(
            r#"{"name":"docs","source":"builtin","kind":"http","address":"https://example.com","auth":"none","secretKeys":[],"tools":[],"usedBy":[],"connections":[]}"#,
        )
        .unwrap();
        assert_eq!(server.source, McpSource::Builtin);
        let with: RoleSummary = serde_json::from_str(
            r#"{"name":"dev","title":"Developer","model":"m","effort":null,"account":"work","source":"global","canSpawn":[],"description":"Writes code"}"#,
        )
        .unwrap();
        assert_eq!(with.description, "Writes code");
        let without: RoleSummary = serde_json::from_str(
            r#"{"name":"dev","title":"Developer","model":"m","effort":null,"account":"work","source":"global","canSpawn":[]}"#,
        )
        .unwrap();
        assert_eq!(without.description, "");
    }

    fn by_name(wanted: &str) -> String {
        fixtures().into_iter().find(|(n, _)| n == wanted).unwrap_or_else(|| panic!("missing fixture {wanted}")).1
    }

    #[test]
    fn cancelled_approval_decodes() {
        let Ok(Incoming::Event(Event::ApprovalResolved { approval })) = parse_line(&by_name("event.approval_resolved_cancelled.json")) else {
            panic!("not approval.resolved");
        };
        assert_eq!(approval.status, ApprovalStatus::Cancelled);
        assert_eq!(approval.agent_name, "Explorer #1");
        assert!(serde_json::to_string(&approval).unwrap().contains("\"status\":\"cancelled\""));
    }

    #[test]
    fn mcp_and_hold_events_decode() {
        let Ok(Incoming::Event(Event::McpUpdated { servers })) = parse_line(&by_name("event.mcp_updated.json")) else {
            panic!("not mcp.updated");
        };
        assert_eq!(servers.len(), 4);
        assert_eq!((servers[3].name.as_str(), servers[3].source), ("chrome-devtools", McpSource::Builtin));
        assert_eq!(servers[0].connections[0].checked_at.as_deref(), Some("2026-12-07T14:10:00.000+01:00"));
        assert_eq!(servers[0].connections[0].detail, None);
        assert_eq!(servers[2].connections[0].detail.as_deref(), Some("Command not found (ENOENT)."));
        assert!(servers[2].used_by[0].optional);
        let Ok(Incoming::Event(Event::HoldsUpdated { holds })) = parse_line(&by_name("event.holds_updated.json")) else {
            panic!("not holds.updated");
        };
        assert_eq!(holds[0].agent_name, "Developer #1");
        let Ok(Incoming::Event(Event::HoldsUpdated { holds })) = parse_line(&by_name("event.holds_updated_empty.json")) else {
            panic!("not holds.updated");
        };
        assert!(holds.is_empty());
    }

    #[test]
    fn mcp_events_round_trip_to_the_same_json() {
        for name in ["event.mcp_updated.json", "event.holds_updated.json", "event.holds_updated_empty.json"] {
            let expected: serde_json::Value = serde_json::from_str(&by_name(name)).unwrap();
            let event: Event = serde_json::from_value(expected.clone()).unwrap();
            assert_eq!(serde_json::to_value(&event).unwrap(), expected, "{name}");
        }
    }

    #[test]
    fn mcp_connect_response_carries_the_address() {
        let Ok(Incoming::Response(response)) = parse_line(&by_name("response.mcp_connect.json")) else {
            panic!("not a response");
        };
        let result: McpConnectResult = serde_json::from_value(response.result).unwrap();
        assert!(result.auth_url.starts_with("https://mcp.example-git.dev/authorize?"));
    }

    #[test]
    fn mcp_requests_carry_nulls_and_hide_secrets() {
        let json = |c| serde_json::from_str::<serde_json::Value>(&request_line(1, c)).unwrap();
        let all = json(Command::McpCheck { server: None, account: None });
        assert_eq!(all["method"], "mcp.check");
        assert!(all["params"]["server"].is_null() && all["params"]["account"].is_null());
        let set = Command::McpSecretSet {
            server: "issue-tracker".into(),
            account: "personal".into(),
            key: "Authorization".into(),
            value: Some(Secret::new("hunter2")),
        };
        assert_eq!(json(set.clone())["params"]["value"], "hunter2");
        assert!(!format!("{set:?}").contains("hunter2"));
        let clear = json(Command::McpSecretSet { server: "s".into(), account: "a".into(), key: "k".into(), value: None });
        assert!(clear["params"]["value"].is_null());
    }

    #[test]
    fn held_is_an_open_status_with_its_own_label() {
        let status: AgentStatus = serde_json::from_str("\"held\"").unwrap();
        assert_eq!(status, AgentStatus::Held);
        assert!(status.is_open());
        assert_eq!(status.label(), "held");
    }

    #[test]
    fn question_events_carry_the_question() {
        let by_name = |wanted: &str| {
            fixtures()
                .into_iter()
                .find(|(n, _)| n == wanted)
                .unwrap_or_else(|| panic!("missing fixture {wanted}"))
                .1
        };
        let Ok(Incoming::Event(Event::QuestionAsked { question })) =
            parse_line(&by_name("event.question_asked.json"))
        else {
            panic!("not question.asked");
        };
        assert_eq!(question.status, QuestionStatus::Pending);
        assert_eq!(question.agent_name, "Explorer #1");
        let Ok(Incoming::Event(Event::QuestionAnswered { question })) =
            parse_line(&by_name("event.question_answered.json"))
        else {
            panic!("not question.answered");
        };
        assert_eq!(question.status, QuestionStatus::Answered);
        assert_eq!(question.answer.as_deref(), Some("README.md"));
    }

    #[test]
    fn message_and_limits_events_decode() {
        let by_name = |wanted: &str| {
            fixtures().into_iter().find(|(n, _)| n == wanted).unwrap_or_else(|| panic!("missing fixture {wanted}")).1
        };
        let Ok(Incoming::Event(Event::MessageLogged { message })) = parse_line(&by_name("event.message_logged.json"))
        else {
            panic!("not message.logged");
        };
        assert_eq!((message.seq, message.kind), (1, MessageKind::Spawn));
        assert_eq!(message.from_id.as_deref(), Some("a1"));
        assert_eq!(message.to, "Explorer #1");
        let Ok(Incoming::Event(Event::LimitsUpdated { limits, limit_layers })) =
            parse_line(&by_name("event.limits_updated.json"))
        else {
            panic!("not limits.updated");
        };
        assert_eq!(limits.asks_per_pair, 5);
        assert_eq!(limit_layers.project.pause_at_percent, Some(85.0));
        assert_eq!(limit_layers.project.max_depth, None);
    }

    #[test]
    fn memory_task_and_worktree_shapes_decode() {
        let Ok(Incoming::Event(Event::MemoryUpdated { notes })) = parse_line(&by_name("event.memory_updated.json")) else {
            panic!("not memory.updated");
        };
        assert_eq!((notes[0].scope, notes[0].role.as_deref()), (NoteScope::Shared, None));
        assert_eq!(notes[0].readers[1].agent_id, None);
        assert_eq!((notes[1].scope, notes[1].role.as_deref()), (NoteScope::Role, Some("developer")));
        assert!(notes[1].readers.is_empty());
        let Ok(Incoming::Event(Event::TaskUpdated { task })) = parse_line(&by_name("event.task_updated.json")) else {
            panic!("not task.updated");
        };
        assert_eq!((task.id, task.status), (3, TaskStatus::Blocked));
        assert_eq!(task.owner.as_deref(), Some("Developer #2"));
        let Ok(Incoming::Event(Event::TaskUpdated { task })) = parse_line(&by_name("event.task_updated_new.json")) else {
            panic!("not task.updated");
        };
        assert_eq!((task.status, task.owner_id, task.note), (TaskStatus::Todo, None, None));
        assert!(task.needs.is_empty() && task.files.is_empty() && task.tier.is_none());
        let Ok(Incoming::Event(Event::TaskUpdated { task })) = parse_line(&by_name("event.task_updated.needs.json")) else {
            panic!("not task.updated");
        };
        assert_eq!(task.needs, vec![1, 2]);
        assert_eq!(task.files, vec!["src/a.rs".to_string(), "src/b.rs".to_string()]);
        assert_eq!(task.tier, Some(Tier::Hard));
        let Ok(Incoming::Event(Event::WorktreesUpdated { worktrees })) = parse_line(&by_name("event.worktrees_updated.feature.json"))
        else {
            panic!("not worktrees.updated");
        };
        assert_eq!((worktrees[0].kind, worktrees[0].parent.clone(), worktrees[0].integrated), (WorktreeKind::Feature, None, None));
        assert_eq!(worktrees[1].kind, WorktreeKind::Agent);
        assert_eq!(worktrees[1].parent.as_deref(), Some("metal/feature/login"));
        assert_eq!(worktrees[1].integrated, Some(Integrated::Merged));
        let Ok(Incoming::Event(Event::WorktreesUpdated { worktrees })) = parse_line(&by_name("event.worktrees_updated.json"))
        else {
            panic!("not worktrees.updated");
        };
        assert_eq!((worktrees[0].state, worktrees[0].ahead, worktrees[0].dirty), (WorktreeState::Active, 1, true));
        assert_eq!(worktrees[1].agent_id, None);
        let Ok(Incoming::Event(Event::MessageLogged { message })) = parse_line(&by_name("event.message_logged_memory.json"))
        else {
            panic!("not message.logged");
        };
        assert_eq!((message.kind, message.to_id), (MessageKind::Memory, None));
        let Ok(Incoming::Response(response)) = parse_line(&by_name("response.memory_read.json")) else {
            panic!("not a response");
        };
        let body: MemoryBody = serde_json::from_value(response.result).unwrap();
        assert!(body.body.starts_with("# Build commands"));
        let snapshot: Snapshot = {
            let Ok(Incoming::Response(r)) = parse_line(&by_name("response.snapshot.json")) else { panic!() };
            serde_json::from_value(r.result).unwrap()
        };
        assert_eq!((snapshot.notes.len(), snapshot.tasks.len(), snapshot.worktrees.len()), (2, 1, 2));
        assert_eq!(snapshot.agents[0].branch, None);
    }

    #[test]
    fn artifact_shapes_decode() {
        let Ok(Incoming::Event(Event::ArtifactsUpdated { artifacts })) = parse_line(&by_name("event.artifacts_updated.json"))
        else {
            panic!("not artifacts.updated");
        };
        assert_eq!(artifacts.len(), 4);
        assert_eq!((artifacts[0].kind, artifacts[0].size), (ArtifactKind::Plan, 2140));
        assert_eq!(artifacts[0].readers[0].agent_id, None);
        assert_eq!(artifacts[2].kind, ArtifactKind::Diff);
        assert_eq!((artifacts[3].kind, artifacts[3].writers.len()), (ArtifactKind::Other, 0));
        let expected: serde_json::Value = serde_json::from_str(&by_name("event.artifacts_updated.json")).unwrap();
        let event = Event::ArtifactsUpdated { artifacts };
        assert_eq!(serde_json::to_value(&event).unwrap(), expected);
        let Ok(Incoming::Event(Event::MessageLogged { message })) = parse_line(&by_name("event.message_logged_artifact.json"))
        else {
            panic!("not message.logged");
        };
        assert_eq!((message.kind, message.text.as_str()), (MessageKind::Artifact, "plan-v2.md"));
        let Request { command, .. } = serde_json::from_str(&by_name("request.artifact_read.json")).unwrap();
        assert_eq!(command, Command::ArtifactRead { name: "plan-v2.md".to_string() });
        let Ok(Incoming::Response(response)) = parse_line(&by_name("response.artifact_read.json")) else {
            panic!("not a response");
        };
        let body: ArtifactBody = serde_json::from_value(response.result).unwrap();
        assert!(body.body.starts_with("# Plan v2") && !body.truncated);
        let snapshot: Snapshot = {
            let Ok(Incoming::Response(r)) = parse_line(&by_name("response.snapshot.json")) else { panic!() };
            serde_json::from_value(r.result).unwrap()
        };
        assert_eq!(snapshot.artifacts.len(), 2);
    }

    #[test]
    fn round_b_requests_answers_and_events_decode() {
        let Request { command, .. } = serde_json::from_str(&by_name("request.task_update.json")).unwrap();
        assert_eq!(
            command,
            Command::TaskUpdate { id: 3, title: None, detail: None, status: Some(TaskStatus::Doing), note: None, needs: None, files: None, tier: None }
        );
        let Request { command, .. } = serde_json::from_str(&by_name("request.task_create.json")).unwrap();
        assert!(matches!(command, Command::TaskCreate { ref title, .. } if title == "Write the release notes"));
        let Request { command, .. } = serde_json::from_str(&by_name("request.task_delete.json")).unwrap();
        assert_eq!(command, Command::TaskDelete { id: 3 });
        let Request { command, .. } = serde_json::from_str(&by_name("request.tasks_clear_done.json")).unwrap();
        assert_eq!(command, Command::TasksClearDone {});
        let Request { command, .. } = serde_json::from_str(&by_name("request.artifact_delete.json")).unwrap();
        assert_eq!(command, Command::ArtifactDelete { name: "plans/feature-build.md".to_string() });
        let Request { command, .. } = serde_json::from_str(&by_name("request.project_account_set.json")).unwrap();
        assert_eq!(command, Command::ProjectAccountSet { account: "work".to_string() });
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.task_create.json")) else { panic!() };
        assert_eq!(serde_json::from_value::<TaskCreated>(r.result).unwrap(), TaskCreated { id: 8 });
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.tasks_clear_done.json")) else { panic!() };
        assert_eq!(serde_json::from_value::<TasksCleared>(r.result).unwrap(), TasksCleared { removed: 4 });
        for name in ["event.tasks_removed.json", "event.project_updated.json", "event.router_updated.json"] {
            let expected: serde_json::Value = serde_json::from_str(&by_name(name)).unwrap();
            let event: Event = serde_json::from_value(expected.clone()).unwrap();
            assert_eq!(serde_json::to_value(&event).unwrap(), expected, "{name}");
        }
        assert_eq!(
            parse_line(&by_name("event.tasks_removed.json")).unwrap(),
            Incoming::Event(Event::TasksRemoved { ids: vec![2, 5, 6, 7] })
        );
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.snapshot.json")) else { panic!() };
        let mut result = r.result;
        assert_eq!(serde_json::from_value::<Snapshot>(result.clone()).unwrap().wait_cycles_refused, 0);
        assert!(result.as_object_mut().unwrap().remove("waitCyclesRefused").is_some());
        assert_eq!(serde_json::from_value::<Snapshot>(result).unwrap().wait_cycles_refused, 0);
    }

    #[test]
    fn trash_pin_and_cleanup_messages_decode() {
        let cmd = |n: &str| serde_json::from_str::<Request>(&by_name(n)).unwrap().command;
        let note = ItemRef { kind: TrashKind::Note, scope: Some(NoteScope::Shared), role: None, path: "plans/old.md".into() };
        let Command::TrashPut { items } = cmd("request.trash_put.json") else { panic!() };
        assert_eq!(items.len(), 2);
        assert_eq!(items[0], note);
        assert_eq!((items[1].kind, items[1].scope), (TrashKind::Artifact, None));
        assert_eq!(cmd("request.trash_restore.json"), Command::TrashRestore { ids: vec!["t1".into(), "t2".into()] });
        assert_eq!(cmd("request.trash_empty.json"), Command::TrashEmpty {});
        assert_eq!(cmd("request.pin_set.json"), Command::PinSet { item: note.clone(), pinned: true });
        assert_eq!(
            cmd("request.cleanup_run.json"),
            Command::CleanupRun {
                target: CleanupTarget::Role,
                role: Some("developer".into()),
                mode: CleanupMode::Clean,
                items: Some(vec![note])
            }
        );
        assert_eq!(cmd("request.cleanup_undo.json"), Command::CleanupUndo { id: "c1".into() });
        assert_eq!(cmd("request.cleanup_settings_set.json"), Command::CleanupSettingsSet { key: CleanupSettingKey::Optimize, value: false });
        let Ok(Incoming::Event(Event::CleanupSettingsUpdated { settings })) = parse_line(&by_name("event.cleanup_settings_updated.json")) else { panic!() };
        assert_eq!(settings, CleanupSettings { auto: true, optimize: false, notify: true });
        assert!(!settings.get(CleanupSettingKey::Optimize) && settings.get(CleanupSettingKey::Auto));
        assert_eq!(CleanupSettings::default(), CleanupSettings { auto: true, optimize: true, notify: true });
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.cleanup_run.json")) else { panic!() };
        assert_eq!(
            serde_json::from_value::<CleanupResult>(r.result).unwrap(),
            CleanupResult { id: Some("c1".into()), trashed: 3, changed: 2, saved_chars: 1450 }
        );
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.trash_restore.json")) else { panic!() };
        let restored = serde_json::from_value::<TrashRestored>(r.result).unwrap();
        assert_eq!((restored.restored, restored.failed[0].id.as_str()), (1, "t2"));
        for name in ["event.trash_updated.json", "event.cleanup_finished.json"] {
            let expected: serde_json::Value = serde_json::from_str(&by_name(name)).unwrap();
            let event: Event = serde_json::from_value(expected.clone()).unwrap();
            assert_eq!(serde_json::to_value(&event).unwrap(), expected, "{name}");
        }
        let Ok(Incoming::Event(Event::TrashUpdated { trash })) = parse_line(&by_name("event.trash_updated.json")) else { panic!() };
        assert_eq!((trash[0].cleanup_id.as_deref(), trash[1].kind), (Some("c1"), TrashKind::Artifact));
        let Ok(Incoming::Event(Event::CleanupFinished { trigger, saved_chars, run_id, .. })) =
            parse_line(&by_name("event.cleanup_finished.json"))
        else {
            panic!()
        };
        assert_eq!((trigger, saved_chars, run_id), (CleanupTrigger::Auto, 1450, None));
    }

    #[test]
    fn screenshot_shapes_decode() {
        let Ok(Incoming::Event(Event::ScreenshotsUpdated { screenshots })) =
            parse_line(&by_name("event.screenshots_updated.json"))
        else {
            panic!("not screenshots.updated");
        };
        assert_eq!(screenshots.len(), 3);
        let screenshots_kinds: Vec<_> = screenshots.iter().map(|s| s.kind).collect();
        assert_eq!(screenshots[2].html_path.as_deref(), Some("/Users/mat/project/.metal/designs/s3/index.html"));
        assert_eq!((screenshots[2].status, screenshots[2].task_ids.clone()), (ScreenshotStatus::Pending, vec![4, 5]));
        assert_eq!((screenshots[0].status, screenshots[0].waiting), (ScreenshotStatus::Pending, true));
        assert!(screenshots[0].reference_path.is_none() && screenshots[0].decided_at.is_none());
        assert_eq!((screenshots[1].status, screenshots[1].regions.len()), (ScreenshotStatus::Rejected, 1));
        let expected: serde_json::Value = serde_json::from_str(&by_name("event.screenshots_updated.json")).unwrap();
        let event = Event::ScreenshotsUpdated { screenshots };
        assert_eq!(serde_json::to_value(&event).unwrap(), expected);
        let raw = by_name("request.screenshot_review.json");
        let request: Request = serde_json::from_str(&raw).unwrap();
        let Command::ScreenshotReview { ref decision, ref note, ref regions, .. } = request.command else {
            panic!("not screenshot.review");
        };
        assert_eq!((*decision, regions.len()), (ScreenshotDecision::Reject, 1));
        assert!(note.is_some());
        assert_eq!(
            serde_json::to_value(&request).unwrap(),
            serde_json::from_str::<serde_json::Value>(&raw).unwrap()
        );
        let Request { command, .. } = serde_json::from_str(&by_name("request.screenshot_delete.json")).unwrap();
        assert!(matches!(command, Command::ScreenshotDelete { ref id } if !id.is_empty()));
        assert_eq!(screenshots_kinds, [ScreenshotKind::Screenshot, ScreenshotKind::Screenshot, ScreenshotKind::Mockup]);
        let Request { command, .. } = serde_json::from_str(&by_name("request.design_skip.json")).unwrap();
        assert!(matches!(command, Command::DesignSkip { task_id: 4 }));
        let task: Task = serde_json::from_str(
            r#"{"id":1,"title":"t","detail":null,"status":"todo","ownerId":null,"owner":null,"createdBy":"x","note":null,"createdAt":"a","updatedAt":"b","design":"required","needsDesign":true}"#,
        )
        .unwrap();
        assert_eq!((task.design, task.needs_design), (TaskDesign::Required, true));
        let status: ScreenshotStatus = serde_json::from_str(r#""skipped""#).unwrap();
        assert_eq!(status, ScreenshotStatus::Skipped);
    }

    #[test]
    fn a_snapshot_without_screenshots_still_parses() {
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.snapshot.json")) else { panic!() };
        let snapshot: Snapshot = serde_json::from_value(r.result).unwrap();
        assert!(snapshot.screenshots.is_empty());
    }

    #[test]
    fn a_snapshot_without_artifacts_still_parses() {
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.snapshot.json")) else { panic!() };
        let mut result = r.result;
        assert!(result.as_object_mut().unwrap().remove("artifacts").is_some());
        let snapshot: Snapshot = serde_json::from_value(result).unwrap();
        assert!(snapshot.artifacts.is_empty());
    }

    #[test]
    fn memory_history_request_and_answer_decode() {
        let Request { command, .. } = serde_json::from_str(&by_name("request.memory_history.json")).unwrap();
        assert_eq!(
            command,
            Command::MemoryHistory { scope: NoteScope::Shared, role: None, path: "decisions/token-storage.md".to_string() }
        );
        let Ok(Incoming::Response(response)) = parse_line(&by_name("response.memory_history.json")) else {
            panic!("not a response");
        };
        let history: NoteHistory = serde_json::from_value(response.result.clone()).unwrap();
        assert_eq!(history.versions.len(), 3);
        assert_eq!((history.versions[0].agent_id.as_deref(), history.versions[0].name.as_str()), (Some("a5"), "Developer #2"));
        assert_eq!((history.versions[1].agent_id.as_deref(), history.versions[1].size), (None, 62));
        assert!(history.versions[2].body.contains("Undecided"));
        assert_eq!(serde_json::to_value(&history).unwrap(), response.result);
    }

    #[test]
    fn memory_write_answers_decode_with_and_without_a_conflict() {
        let Ok(Incoming::Response(saved)) = parse_line(&by_name("response.memory_write.json")) else { panic!("not a response") };
        let result: MemoryWriteResult = serde_json::from_value(saved.result).unwrap();
        assert_eq!(result.conflict, None);
        let Ok(Incoming::Response(clash)) = parse_line(&by_name("response.memory_write_conflict.json")) else { panic!("not a response") };
        let conflict = serde_json::from_value::<MemoryWriteResult>(clash.result).unwrap().conflict.unwrap();
        assert_eq!((conflict.writer.as_str(), conflict.updated_at.as_str()), ("Developer #2", "2026-12-07T14:12:30.000+01:00"));
        assert!(conflict.body.contains("thiserror"));
    }

    #[test]
    fn memory_write_requests_carry_the_base_and_refresh_is_empty() {
        let Request { command: Command::MemoryWrite { base_updated_at, .. }, .. } =
            serde_json::from_str(&by_name("request.memory_write.json")).unwrap()
        else {
            panic!("not memory.write");
        };
        assert_eq!(base_updated_at.as_deref(), Some("2026-12-07T14:11:00.000+01:00"));
        let Request { command: Command::MemoryWrite { base_updated_at, .. }, .. } =
            serde_json::from_str(&by_name("request.memory_write_new.json")).unwrap()
        else {
            panic!("not memory.write");
        };
        assert_eq!(base_updated_at, None);
        let Request { command, .. } = serde_json::from_str(&by_name("request.worktrees_refresh.json")).unwrap();
        assert_eq!(command, Command::WorktreesRefresh {});
    }

    #[test]
    fn memory_and_worktree_events_round_trip_to_the_same_json() {
        for name in [
            "event.memory_updated.json",
            "event.task_updated.json",
            "event.task_updated_new.json",
            "event.worktrees_updated.json",
            "event.message_logged_memory.json",
        ] {
            let mut expected: serde_json::Value = serde_json::from_str(&by_name(name)).unwrap();
            // A fixture from before round 3 leaves out the keys the sidecar now always sends.
            for worktree in expected.get_mut("worktrees").and_then(|w| w.as_array_mut()).into_iter().flatten() {
                let worktree = worktree.as_object_mut().unwrap();
                for (key, default) in [("files", serde_json::json!(0)), ("added", serde_json::json!(0)), ("removed", serde_json::json!(0)), ("unmergedCommits", serde_json::json!([]))] {
                    worktree.entry(key).or_insert(default);
                }
            }
            let event: Event = serde_json::from_value(expected.clone()).unwrap();
            assert_eq!(serde_json::to_value(&event).unwrap(), expected, "{name}");
        }
    }

    #[test]
    fn workflow_shapes_decode_and_round_trip() {
        let Ok(Incoming::Event(Event::WorkflowsUpdated { workflows })) = parse_line(&by_name("event.workflows_updated.json"))
        else {
            panic!("not workflows.updated");
        };
        assert_eq!((workflows[0].source, workflows[0].steps.len()), (WorkflowSource::Project, 4));
        assert_eq!((workflows[0].steps[1].kind, workflows[0].steps[1].role.as_deref()), (StepKind::Gate, None));
        assert_eq!(workflows[0].steps[3].in_worktree_of.as_deref(), Some("build"));
        assert!(workflows[1].steps.is_empty() && workflows[1].error.is_some());
        let Ok(Incoming::Event(Event::WorkflowUpdated { run })) = parse_line(&by_name("event.workflow_updated.json")) else {
            panic!("not workflow.updated");
        };
        assert_eq!((run.number, run.status, run.started_by.agent_id.clone()), (1, RunStatus::Running, None));
        assert_eq!(run.steps[1].status, StepStatus::Gate);
        assert_eq!(run.steps[0].agent_ids, ["a2"]);
        assert_eq!(run.changes.len(), 2);
        for name in ["event.workflows_updated.json", "event.workflow_updated.json"] {
            let mut expected: serde_json::Value = serde_json::from_str(&by_name(name)).unwrap();
            with_for_each_keys(&mut expected);
            let event: Event = serde_json::from_value(expected.clone()).unwrap();
            assert_eq!(serde_json::to_value(&event).unwrap(), expected, "{name}");
        }
        let Ok(Incoming::Response(response)) = parse_line(&by_name("response.workflow_start.json")) else {
            panic!("not a response");
        };
        let started: WorkflowStarted = serde_json::from_value(response.result).unwrap();
        assert_eq!(started.run_id, "w1");
        assert_eq!(command_of("request.session_new.json"), Command::SessionNew {});
        let reset: SessionReset = assert_round_trips(result_of("response.session_new.json"), "session reset");
        assert_eq!((reset.run.as_str(), reset.agents.len(), reset.workflow_runs.as_slice()), ("run-8", 3, ["w3".to_string()].as_slice()));
        let Request { command, .. } = serde_json::from_str(&by_name("request.workflow_gate.json")).unwrap();
        assert_eq!(
            command,
            Command::WorkflowGate {
                run_id: "w1".into(),
                step_id: "approve".into(),
                approve: false,
                note: Some("The report misses the config loader.".into())
            }
        );
    }

    /// Older fixtures omit the `for_each`, `review`, `paused`, workflow and parent keys; the sidecar always sends them, so
    /// serialising adds them as null. Fills them into the expected JSON where they are missing.
    fn with_for_each_keys(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(map) => {
                if map.contains_key("source") && map.contains_key("steps") {
                    map.entry("review").or_insert(serde_json::Value::Null);
                    map.entry("updatedAt").or_insert(serde_json::Value::Null);
                    map.entry("path").or_insert(serde_json::json!(""));
                    map.entry("layers").or_insert(serde_json::json!([]));
                }
                if map.contains_key("startedBy") {
                    map.entry("paused").or_insert(serde_json::Value::Bool(false));
                    for key in ["parentRunId", "parentStepId", "parentItem"] {
                        map.entry(key).or_insert(serde_json::Value::Null);
                    }
                }
                if map.contains_key("inWorktreeOf") {
                    map.entry("forEach").or_insert(serde_json::Value::Null);
                    map.entry("workflow").or_insert(serde_json::Value::Null);
                    if map.contains_key("agentIds") {
                        map.entry("items").or_insert(serde_json::Value::Null);
                        map.entry("paused").or_insert(serde_json::Value::Bool(false));
                        map.entry("childRunIds").or_insert(serde_json::json!([]));
                    }
                }
                if map.contains_key("index") && map.contains_key("agentId") {
                    map.entry("runId").or_insert(serde_json::Value::Null);
                }
                map.values_mut().for_each(with_for_each_keys);
            }
            serde_json::Value::Array(list) => list.iter_mut().for_each(with_for_each_keys),
            _ => {}
        }
    }

    fn def_step(id: &str, kind: StepKind) -> DefStep {
        DefStep {
            id: id.into(),
            title: id.into(),
            kind,
            role: (kind == StepKind::Agent).then(|| "developer".to_string()),
            prompt: "Do it.\nTwice.".into(),
            needs: vec![],
            in_worktree_of: None,
            for_each: None,
            workflow: None,
        }
    }

    #[test]
    fn workflow_write_and_delete_have_the_wire_shape() {
        let mut second = def_step("approve", StepKind::Gate);
        second.needs = vec!["find".into()];
        let mut third = def_step("fix", StepKind::Agent);
        third.for_each = Some("find".into());
        third.in_worktree_of = Some("find".into());
        let input = WorkflowInput { description: "Finds.".into(), steps: vec![def_step("find", StepKind::Agent), second, third] };
        let write = serde_json::to_value(Request {
            id: 7,
            command: Command::WorkflowWrite {
                name: "find-fix".into(),
                scope: RoleScope::Project,
                workflow: input.clone(),
                base_updated_at: Some("t".into()),
            },
        })
        .unwrap();
        assert_eq!(write["method"], "workflow.write");
        assert_eq!(write["params"]["scope"], "project");
        assert_eq!(write["params"]["baseUpdatedAt"], "t");
        assert_eq!(write["params"]["workflow"]["description"], "Finds.");
        let steps = &write["params"]["workflow"]["steps"];
        assert_eq!(steps[0]["kind"], "agent");
        assert_eq!(steps[1]["kind"], "gate");
        assert!(steps[1]["role"].is_null() && steps[1]["forEach"].is_null() && steps[1]["workflow"].is_null());
        assert_eq!(steps[1]["needs"][0], "find");
        assert_eq!((steps[2]["forEach"].as_str(), steps[2]["inWorktreeOf"].as_str()), (Some("find"), Some("find")));
        let back: Request = serde_json::from_value(write).unwrap();
        assert_eq!(back.command, Command::WorkflowWrite { name: "find-fix".into(), scope: RoleScope::Project, workflow: input, base_updated_at: Some("t".into()) });
        let delete = serde_json::to_value(Command::WorkflowDelete { name: "find-fix".into(), scope: RoleScope::Global }).unwrap();
        assert_eq!(delete, serde_json::json!({ "method": "workflow.delete", "params": { "name": "find-fix", "scope": "global" } }));
    }

    #[test]
    fn workflow_answers_and_the_new_library_keys_decode() {
        let saved: WorkflowWriteResult = serde_json::from_value(serde_json::json!({ "conflict": null })).unwrap();
        assert_eq!(saved.conflict, None);
        let clash: WorkflowWriteResult = serde_json::from_value(serde_json::json!({ "conflict": { "updatedAt": "t" } })).unwrap();
        assert_eq!(clash.conflict, Some(RoleConflict { updated_at: "t".into() }));
        let line = serde_json::json!({
            "event": "workflows.updated",
            "workflows": [{
                "name": "a", "source": "project", "description": "", "steps": [], "error": null, "review": null,
                "updatedAt": "2026-12-07T10:00:00.000+01:00", "path": ".metal/workflows/a.yaml", "layers": ["global", "project"]
            }]
        });
        let Ok(Incoming::Event(event @ Event::WorkflowsUpdated { .. })) = parse_line(&line.to_string()) else { panic!("not workflows.updated") };
        let Event::WorkflowsUpdated { workflows } = &event else { unreachable!() };
        assert_eq!(workflows[0].layers, [WorkflowSource::Global, WorkflowSource::Project]);
        assert_eq!(workflows[0].path, ".metal/workflows/a.yaml");
        assert_eq!(serde_json::to_value(&event).unwrap(), line);
        let old: WorkflowDef = serde_json::from_value(serde_json::json!({ "name": "a", "source": "global", "description": "", "steps": [], "error": null })).unwrap();
        assert!(old.updated_at.is_none() && old.path.is_empty() && old.layers.is_empty());
    }

    #[test]
    fn workflow_write_fixtures_decode_and_round_trip() {
        for name in ["request.workflow_write.json", "request.workflow_write.edit.json", "request.workflow_delete.json"] {
            let expected: serde_json::Value = serde_json::from_str(&by_name(name)).unwrap();
            let request: Request = serde_json::from_value(expected.clone()).unwrap();
            assert_eq!(serde_json::to_value(&request).unwrap(), expected, "{name}");
        }
        let Request { command: Command::WorkflowWrite { workflow, base_updated_at, scope, .. }, .. } =
            serde_json::from_str(&by_name("request.workflow_write.json")).unwrap()
        else {
            panic!("not workflow.write");
        };
        assert_eq!((scope, base_updated_at, workflow.steps.len()), (RoleScope::Project, None, 3));
        assert_eq!((workflow.steps[1].kind, workflow.steps[2].for_each.as_deref()), (StepKind::Gate, Some("find")));
        let Request { command: Command::WorkflowWrite { base_updated_at, .. }, .. } = serde_json::from_str(&by_name("request.workflow_write.edit.json")).unwrap()
        else {
            panic!("not workflow.write");
        };
        assert!(base_updated_at.is_some());
        let Request { command, .. } = serde_json::from_str(&by_name("request.workflow_delete.json")).unwrap();
        assert!(matches!(command, Command::WorkflowDelete { scope: RoleScope::Project, .. }));
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.workflow_write.json")) else { panic!("not a response") };
        assert_eq!(serde_json::from_value::<WorkflowWriteResult>(r.result).unwrap().conflict, None);
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.workflow_write_conflict.json")) else { panic!("not a response") };
        assert!(serde_json::from_value::<WorkflowWriteResult>(r.result).unwrap().conflict.is_some());
    }

    #[test]
    fn the_library_fixtures_carry_version_path_and_layers() {
        for name in ["event.workflows_updated.json", "event.workflows_updated.review.json"] {
            let Ok(Incoming::Event(Event::WorkflowsUpdated { workflows })) = parse_line(&by_name(name)) else { panic!("not workflows.updated") };
            assert!(workflows.iter().all(|w| !w.path.is_empty() && !w.layers.is_empty()), "{name}");
        }
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.snapshot.json")) else { panic!() };
        let snapshot: Snapshot = serde_json::from_value(r.result).unwrap();
        assert!(snapshot.workflows.iter().all(|w| w.updated_at.is_some() && !w.path.is_empty() && !w.layers.is_empty()));
    }

    #[test]
    fn pause_requests_and_flags_decode_and_round_trip() {
        let command = |name: &str| serde_json::from_str::<Request>(&by_name(name)).unwrap().command;
        assert_eq!(command("request.agent_pause.json"), Command::AgentPause { agent_id: "a2".into() });
        assert_eq!(command("request.agent_resume.json"), Command::AgentResume { agent_id: "a2".into() });
        assert_eq!(
            command("request.workflow_pause.json"),
            Command::WorkflowPause { run_id: "w1".into(), step_id: Some("build".into()) }
        );
        assert_eq!(command("request.workflow_resume.json"), Command::WorkflowResume { run_id: "w1".into(), step_id: None });
        let name = "event.workflow_updated.paused.json";
        let Ok(Incoming::Event(Event::WorkflowUpdated { run })) = parse_line(&by_name(name)) else {
            panic!("not workflow.updated");
        };
        assert!(run.paused);
        assert_eq!(run.status, RunStatus::Running);
        assert_eq!(run.steps.iter().map(|s| s.paused).collect::<Vec<_>>(), [false, false, true, false]);
        let mut expected: serde_json::Value = serde_json::from_str(&by_name(name)).unwrap();
        with_for_each_keys(&mut expected);
        let event: Event = serde_json::from_value(expected.clone()).unwrap();
        assert_eq!(serde_json::to_value(&event).unwrap(), expected, "{name}");
        // Older files have neither flag; both read as false.
        let Ok(Incoming::Event(Event::WorkflowUpdated { run })) = parse_line(&by_name("event.workflow_updated.json")) else {
            panic!("not workflow.updated");
        };
        assert!(!run.paused && run.steps.iter().all(|s| !s.paused));
        let status: AgentStatus = serde_json::from_str("\"paused\"").unwrap();
        assert_eq!((status, status.is_open(), status.label()), (AgentStatus::Paused, true, "paused"));
    }

    #[test]
    fn interrupted_runs_decode_with_their_steps_untouched() {
        let value = |status: &str| {
            let mut v: serde_json::Value = serde_json::from_str(&by_name("event.workflow_updated.json")).unwrap();
            v["run"]["status"] = status.into();
            v
        };
        let Ok(Incoming::Event(Event::WorkflowUpdated { run })) = parse_line(&value("interrupted").to_string()) else {
            panic!("not workflow.updated");
        };
        assert_eq!(run.status, RunStatus::Interrupted);
        assert_eq!(run.ended_at, None);
        assert_eq!(run.steps[1].status, StepStatus::Gate);
        assert_eq!(serde_json::to_value(RunStatus::Interrupted).unwrap(), "interrupted");
        // The fixture the sidecar writes for this shape, when it exists.
        if let Ok(text) = std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/protocol/event.workflow_updated.interrupted.json"),
        ) {
            let Ok(Incoming::Event(Event::WorkflowUpdated { run })) = parse_line(&text) else { panic!("not workflow.updated") };
            assert_eq!(run.status, RunStatus::Interrupted);
            assert!(run.steps.iter().any(|s| s.status == StepStatus::Running));
        }
    }

    #[test]
    fn interrupted_agents_decode_with_their_run_and_creation_time() {
        // The spec's shape, inline, so this holds before or without the shared fixture.
        let line = r#"{"event":"agent.updated","agent":{"id":"a7.2","parentId":"a7.1","role":"explorer","name":"Explorer #1",
            "status":"interrupted","account":"personal","model":"claude-haiku-5-5","effort":null,"cwd":"/work/project","depth":1,
            "task":"Map the auth module.","now":"","sessionId":"0b1c","tools":["Read"],"branch":null,
            "run":"run-7","createdAt":"2026-12-07T14:03:00.000+01:00"}}"#;
        let Ok(Incoming::Event(Event::AgentUpdated { agent })) = parse_line(line) else { panic!("not agent.updated") };
        assert_eq!((agent.id.as_str(), agent.parent_id.as_deref(), agent.status), ("a7.2", Some("a7.1"), AgentStatus::Interrupted));
        assert_eq!((agent.run.as_deref(), agent.created_at.as_deref()), (Some("run-7"), Some("2026-12-07T14:03:00.000+01:00")));
        assert_eq!((AgentStatus::Interrupted.is_open(), AgentStatus::Interrupted.label()), (true, "interrupted"));
        // Older sidecars and rows leave both out.
        let Ok(Incoming::Event(Event::AgentUpdated { agent })) = parse_line(&by_name("event.agent_updated.json")) else {
            panic!("not agent.updated")
        };
        assert_eq!((agent.run, agent.created_at), (None, None));
        // The fixture the sidecar writes for this shape, when it exists.
        if let Ok(text) = std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/protocol/event.agent_updated.interrupted.json"),
        ) {
            let Ok(Incoming::Event(Event::AgentUpdated { agent })) = parse_line(&text) else { panic!("not agent.updated") };
            assert_eq!((agent.id.as_str(), agent.status, agent.run.as_deref()), ("a7.2", AgentStatus::Interrupted, Some("run-7")));
            assert!(agent.created_at.is_some());
        }
    }

    #[test]
    fn for_each_steps_and_items_decode_and_round_trip() {
        let name = "event.workflow_updated.for_each.json";
        let Ok(Incoming::Event(Event::WorkflowUpdated { run })) = parse_line(&by_name(name)) else {
            panic!("not workflow.updated");
        };
        assert_eq!((run.steps[0].for_each.as_deref(), run.steps[0].items.is_none()), (None, true));
        let fix = &run.steps[1];
        assert_eq!(fix.for_each.as_deref(), Some("find"));
        let items = fix.items.as_ref().unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!((items[0].index, items[0].text.as_str(), items[0].status), (1, "src/cli.py", WorkflowItemStatus::Done));
        assert_eq!(items[0].agent_id.as_deref(), Some("a3"));
        assert_eq!(items[0].result.as_deref(), Some("Removed two unused imports."));
        assert_eq!((items[1].status, items[1].result.clone(), items[1].note.clone()), (WorkflowItemStatus::Running, None, None));
        assert_eq!(items[2].status, WorkflowItemStatus::Failed);
        assert!(items[2].note.as_deref().unwrap().starts_with("Developer #3 failed"));
        assert_eq!(fix.agent_ids, ["a3", "a4", "a5"]);
        let mut expected: serde_json::Value = serde_json::from_str(&by_name(name)).unwrap();
        with_for_each_keys(&mut expected);
        let event: Event = serde_json::from_value(expected.clone()).unwrap();
        assert_eq!(serde_json::to_value(&event).unwrap(), expected, "{name}");
        // The older run fixture has none of the three keys and still parses, with none of them set.
        let Ok(Incoming::Event(Event::WorkflowUpdated { run })) = parse_line(&by_name("event.workflow_updated.json")) else {
            panic!("not workflow.updated");
        };
        assert!(run.steps.iter().all(|s| s.for_each.is_none() && s.items.is_none()));
        let Ok(Incoming::Event(Event::WorkflowsUpdated { workflows })) = parse_line(&by_name("event.workflows_updated.json")) else {
            panic!("not workflows.updated");
        };
        assert!(workflows.iter().flat_map(|w| &w.steps).all(|s| s.for_each.is_none()));
        // A step definition with `forEach` set keeps it.
        let def: StepDef = serde_json::from_value(serde_json::json!({
            "id": "fix", "title": "Fix", "kind": "agent", "role": "developer", "prompt": "p",
            "needs": ["find"], "inWorktreeOf": null, "forEach": "find"
        }))
        .unwrap();
        assert_eq!(def.for_each.as_deref(), Some("find"));
    }

    #[test]
    fn sub_workflow_runs_decode_and_round_trip() {
        let load = |name: &str| {
            let Ok(Incoming::Event(Event::WorkflowUpdated { run })) = parse_line(&by_name(name)) else { panic!("not workflow.updated") };
            run
        };
        let parent = load("event.workflow_updated.sub_parent.json");
        assert_eq!((parent.parent_run_id.clone(), parent.parent_step_id.clone(), parent.parent_item), (None, None, None));
        let fix = &parent.steps[1];
        assert_eq!((fix.kind, fix.workflow.as_deref(), fix.for_each.as_deref()), (StepKind::Workflow, Some("fix-one"), Some("find")));
        assert_eq!((fix.child_run_ids.as_slice(), fix.agent_ids.is_empty()), (["w4".to_string(), "w5".to_string()].as_slice(), true));
        let items = fix.items.as_ref().unwrap();
        assert_eq!((items[0].run_id.as_deref(), items[0].agent_id.as_deref()), (Some("w4"), None));
        assert_eq!(items[1].status, WorkflowItemStatus::Running);
        assert!(parent.steps[2].child_run_ids.is_empty() && parent.steps[2].items.is_none());
        let child = load("event.workflow_updated.sub_child.json");
        assert_eq!(
            (child.parent_run_id.as_deref(), child.parent_step_id.as_deref(), child.parent_item, child.parent_agent_id.as_deref()),
            (Some("w3"), Some("fix"), Some(2), Some("a1"))
        );
        assert_eq!((child.steps[0].kind, child.steps[0].workflow.clone()), (StepKind::Agent, None));
        for name in ["event.workflow_updated.sub_parent.json", "event.workflow_updated.sub_child.json"] {
            let expected: serde_json::Value = serde_json::from_str(&by_name(name)).unwrap();
            let event: Event = serde_json::from_value(expected.clone()).unwrap();
            assert_eq!(serde_json::to_value(&event).unwrap(), expected, "{name}");
        }
        // Older runs have none of the new keys: they default to none, and to no child runs.
        let old = load("event.workflow_updated.json");
        assert!(old.parent_run_id.is_none() && old.parent_step_id.is_none() && old.parent_item.is_none());
        assert!(old.steps.iter().all(|s| s.workflow.is_none() && s.child_run_ids.is_empty()));
        let Ok(Incoming::Event(Event::WorkflowsUpdated { workflows })) = parse_line(&by_name("event.workflows_updated.json")) else {
            panic!("not workflows.updated");
        };
        assert!(workflows.iter().flat_map(|w| &w.steps).all(|s| s.workflow.is_none()));
        let def: StepDef = serde_json::from_value(serde_json::json!({
            "id": "fix", "title": "Fix", "kind": "workflow", "role": null, "prompt": "", "needs": [],
            "inWorktreeOf": null, "forEach": null, "workflow": "fix-one"
        }))
        .unwrap();
        assert_eq!((def.kind, def.workflow.as_deref()), (StepKind::Workflow, Some("fix-one")));
        let older = load("event.workflow_updated.for_each.json");
        let items = older.steps[1].items.as_ref().unwrap();
        assert!(items.iter().all(|i| i.run_id.is_none()));
    }

    #[test]
    fn workflow_review_decodes_and_round_trips() {
        let name = "event.workflows_updated.review.json";
        let Ok(Incoming::Event(Event::WorkflowsUpdated { workflows })) = parse_line(&by_name(name)) else {
            panic!("not workflows.updated");
        };
        let new = workflows[0].review.as_ref().unwrap();
        assert_eq!((new.by.as_str(), new.agent_id.as_str(), new.is_new), ("Leader #1", "a3", true));
        assert_eq!(new.time, "2026-12-07T16:10:00.000+01:00");
        assert!(!workflows[1].review.as_ref().unwrap().is_new);
        assert!(workflows[2].review.is_none());
        let mut expected: serde_json::Value = serde_json::from_str(&by_name(name)).unwrap();
        with_for_each_keys(&mut expected);
        let event: Event = serde_json::from_value(expected.clone()).unwrap();
        assert_eq!(serde_json::to_value(&event).unwrap(), expected, "{name}");
        // The older fixture has no `review` key and still parses, with none set.
        let Ok(Incoming::Event(Event::WorkflowsUpdated { workflows })) = parse_line(&by_name("event.workflows_updated.json")) else {
            panic!("not workflows.updated");
        };
        assert!(workflows.iter().all(|w| w.review.is_none()));
        let Request { command, .. } = serde_json::from_str(&by_name("request.workflow_review.json")).unwrap();
        assert_eq!(command, Command::WorkflowReview { name: "lint-sweep".into(), approve: true });
        let request = serde_json::from_str::<serde_json::Value>(&by_name("request.workflow_review.json")).unwrap();
        let again = Request { id: 33, command };
        assert_eq!(serde_json::to_value(&again).unwrap(), request);
    }

    #[test]
    fn workflow_edit_requests_match_the_fixtures() {
        let step = |role: &str, prompt: &str, title: &str, id: Option<&str>| EditStep {
            id: id.map(str::to_string),
            title: title.into(),
            kind: StepKind::Agent,
            role: Some(role.into()),
            prompt: prompt.into(),
            needs: vec!["build".into()],
            in_worktree_of: Some("build".into()),
            for_each: None,
            workflow: None,
        };
        let cases = [
            (
                "request.workflow_edit.add.json",
                WorkflowEdit::Add { step: step("reviewer", "Review the Developer's change.", "Review", None) },
            ),
            (
                "request.workflow_edit.update.json",
                WorkflowEdit::Update {
                    step_id: "test".into(),
                    step: step("tester", "Run the tests and the linter on the Developer's change.", "Test", None),
                },
            ),
            ("request.workflow_edit.gate_before.json", WorkflowEdit::GateBefore { step_id: "test".into() }),
            ("request.workflow_edit.remove.json", WorkflowEdit::Remove { step_id: "test".into() }),
        ];
        for (name, edit) in cases {
            let expected = serde_json::from_str::<serde_json::Value>(&by_name(name)).unwrap();
            let Request { id, command } = serde_json::from_str(&by_name(name)).unwrap();
            assert_eq!(command, Command::WorkflowEdit { run_id: "w1".into(), edit }, "{name}");
            // The fixtures predate the `workflow` key; the app always sends it, as null when unset.
            let mut expected = expected;
            with_for_each_keys(&mut expected);
            assert_eq!(serde_json::to_value(&Request { id, command }).unwrap(), expected, "{name}");
        }
        // A workflow step carries its workflow name.
        let edit = serde_json::json!({"op": "add", "step": {
            "id": null, "title": "Fix", "kind": "workflow", "role": null, "prompt": "", "needs": [],
            "inWorktreeOf": null, "forEach": null, "workflow": "fix-one"
        }});
        let WorkflowEdit::Add { step } = serde_json::from_value(edit.clone()).unwrap() else { panic!("not add") };
        assert_eq!((step.kind, step.workflow.as_deref()), (StepKind::Workflow, Some("fix-one")));
        assert_eq!(serde_json::to_value(WorkflowEdit::Add { step }).unwrap(), edit);
        let edited: WorkflowEdited = serde_json::from_str(r#"{"stepId":"review"}"#).unwrap();
        assert_eq!(edited.step_id, "review");
    }

    #[test]
    fn snapshot_carries_workflows_and_agents_know_their_step() {
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.snapshot.json")) else { panic!() };
        let snapshot: Snapshot = serde_json::from_value(r.result.clone()).unwrap();
        assert_eq!((snapshot.workflows.len(), snapshot.workflow_runs.len()), (1, 1));
        assert_eq!(snapshot.workflow_runs[0].status, RunStatus::Stopped);
        assert_eq!(snapshot.workflow_runs[0].note.as_deref(), Some("Stopped by you"));
        assert_eq!(snapshot.agents[0].workflow_run, None);
        // An older sidecar sends neither the new snapshot keys nor the new agent keys.
        let mut old = r.result;
        let object = old.as_object_mut().unwrap();
        object.remove("workflows");
        object.remove("workflowRuns");
        for agent in object["agents"].as_array_mut().unwrap() {
            let agent = agent.as_object_mut().unwrap();
            agent.remove("workflowRun");
            agent.remove("workflowStep");
            agent.remove("workflowItem");
        }
        let snapshot: Snapshot = serde_json::from_value(old).unwrap();
        assert!(snapshot.workflows.is_empty() && snapshot.workflow_runs.is_empty());
        assert_eq!(snapshot.agents[0].workflow_step, None);
        assert_eq!(snapshot.agents[0].workflow_item, None);
    }

    #[test]
    fn limits_set_carries_null_account_and_value() {
        let line = request_line(
            3,
            Command::LimitsSet {
                scope: LimitScope::Global,
                key: LimitKey::AskTimeoutMinutes,
                account: None,
                value: Some(serde_json::Number::from(15u64)),
            },
        );
        let json: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(json["method"], "limits.set");
        assert_eq!(json["params"]["key"], "askTimeoutMinutes");
        assert_eq!(json["params"]["scope"], "global");
        assert!(json["params"]["account"].is_null());
        assert_eq!(json["params"]["value"], 15);
    }

    #[test]
    fn notifications_set_and_updated_use_the_agreed_shape() {
        let line = request_line(4, Command::NotificationsSet { key: NotificationKey::Approval, value: false });
        let json: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(json["method"], "notifications.set");
        assert_eq!(json["params"], serde_json::json!({ "key": "approval", "value": false }));
        let line = r#"{"event":"notifications.updated","notifications":{"question":true,"approval":false,"gate":true,"limit":true,"run":true}}"#;
        let Ok(Incoming::Event(Event::NotificationsUpdated { notifications })) = parse_line(line) else { panic!("not the event") };
        assert!(!notifications.get(NotificationKey::Approval) && notifications.get(NotificationKey::Run));
        assert_eq!(Notifications::default(), Notifications { question: true, approval: true, gate: true, limit: true, run: true });
    }

    #[test]
    fn partial_limits_leave_unset_keys_out() {
        let json = serde_json::to_value(PartialLimits { max_depth: Some(3), ..Default::default() }).unwrap();
        assert_eq!(json, serde_json::json!({ "maxDepth": 3 }));
    }

    fn role_input() -> RoleInput {
        RoleInput {
            title: "Reader".into(),
            icon: None,
            description: "Reads.".into(),
            model: "claude-sonnet-5-5".into(),
            effort: None,
            tiers: Tiers::default(),
            integration: Integration::None,
            account: "inherit".into(),
            tools: vec!["Read".into()],
            allowed_tools: vec!["Read".into(), "Bash(git log *)".into()],
            metal_tools: vec!["report_result".into()],
            mcp_servers: vec![RoleMcpServer { name: "github".into(), optional: true }],
            setting_sources: vec![],
            can_spawn: vec![],
            waits_for_design: false,
            isolation: "shared".into(),
            prompt_mode: "append".into(),
            prompt: "You read.".into(),
        }
    }

    #[test]
    fn role_icon_is_written_and_read_back() {
        let command = Command::RoleWrite {
            name: "reader".into(),
            scope: RoleScope::Project,
            role: RoleInput { icon: Some("compass".into()), ..role_input() },
            base_updated_at: None,
        };
        let json = serde_json::to_string(&Request { id: 4, command }).unwrap();
        assert!(json.contains(r#""icon":"compass""#));
        let back: Request = serde_json::from_str(&json).unwrap();
        assert!(matches!(back.command, Command::RoleWrite { ref role, .. } if role.icon.as_deref() == Some("compass")));
    }

    #[test]
    fn role_requests_have_the_wire_shape() {
        let write = serde_json::to_value(Request {
            id: 4,
            command: Command::RoleWrite { name: "reader".into(), scope: RoleScope::Project, role: role_input(), base_updated_at: None },
        })
        .unwrap();
        assert_eq!(write["method"], "role.write");
        assert_eq!(write["params"]["scope"], "project");
        assert!(write["params"]["baseUpdatedAt"].is_null());
        assert!(write["params"]["role"]["effort"].is_null());
        assert_eq!(write["params"]["role"]["allowedTools"][1], "Bash(git log *)");
        assert_eq!(write["params"]["role"]["mcpServers"][0], serde_json::json!({ "name": "github", "optional": true }));
        assert_eq!(write["params"]["role"]["promptMode"], "append");
        let delete = serde_json::to_value(Command::RoleDelete { name: "reader".into(), scope: RoleScope::Global }).unwrap();
        assert_eq!(delete, serde_json::json!({ "method": "role.delete", "params": { "name": "reader", "scope": "global" } }));
        let read = serde_json::to_value(Command::RoleRead { name: "reader".into() }).unwrap();
        assert_eq!(read, serde_json::json!({ "method": "role.read", "params": { "name": "reader" } }));
        let reload = serde_json::to_value(Command::RolesReload {}).unwrap();
        assert_eq!(reload, serde_json::json!({ "method": "roles.reload", "params": {} }));
    }

    #[test]
    fn role_answers_and_the_roles_event_decode() {
        let body: RoleBody = serde_json::from_value(serde_json::json!({ "prompt": "You read.", "updatedAt": "2026-12-07T10:00:00.000+01:00" })).unwrap();
        assert_eq!((body.prompt.as_str(), body.updated_at.as_str()), ("You read.", "2026-12-07T10:00:00.000+01:00"));
        let saved: RoleWriteResult = serde_json::from_value(serde_json::json!({ "conflict": null })).unwrap();
        assert_eq!(saved.conflict, None);
        let clash: RoleWriteResult = serde_json::from_value(serde_json::json!({ "conflict": { "updatedAt": "t" } })).unwrap();
        assert_eq!(clash.conflict, Some(RoleConflict { updated_at: "t".into() }));
        let line = serde_json::json!({
            "event": "roles.updated",
            "roles": [{
                "name": "developer", "title": "Developer", "model": "claude-opus-5-5", "effort": "high", "account": "inherit",
                "source": "project", "canSpawn": [], "description": "Builds.",
                "tools": ["Read"], "allowedTools": ["Read"], "metalTools": ["report_result"],
                "mcpServers": [{ "name": "github", "optional": false }], "settingSources": ["project"],
                "isolation": "worktree", "promptMode": "append", "path": ".metal/roles/developer.md",
                "layers": ["builtin", "project"]
            }, {
                "name": "explorer", "title": "Explorer", "model": "claude-haiku-5-5", "effort": null, "account": "inherit",
                "source": "builtin", "canSpawn": [], "description": "",
                "tools": [], "allowedTools": [], "metalTools": [], "mcpServers": [], "settingSources": [],
                "isolation": "shared", "promptMode": "replace", "path": "roles/explorer.md", "layers": ["builtin"]
            }],
            "roleErrors": [{ "path": "~/.config/metal/roles/broken.md", "error": "bad frontmatter" }]
        });
        let Ok(Incoming::Event(Event::RolesUpdated { roles, role_errors })) = parse_line(&line.to_string()) else {
            panic!("not roles.updated");
        };
        assert_eq!((roles.len(), role_errors.len()), (2, 1));
        assert_eq!(roles[0].mcp_servers, vec![RoleMcpServer { name: "github".into(), optional: false }]);
        assert_eq!((roles[0].layers.as_slice(), roles[0].isolation.as_str()), (["builtin".to_string(), "project".to_string()].as_slice(), "worktree"));
        assert_eq!(roles[1].prompt_mode, "replace");
        assert_eq!(serde_json::to_value(&Event::RolesUpdated { roles, role_errors }).unwrap(), line);
    }

    #[test]
    fn a_role_without_the_editor_keys_and_a_snapshot_without_options_still_parse() {
        let role: RoleSummary = serde_json::from_value(serde_json::json!({
            "name": "x", "title": "X", "model": "m", "effort": null, "account": "inherit", "source": "builtin", "canSpawn": []
        }))
        .unwrap();
        assert!(role.tools.is_empty() && role.layers.is_empty() && role.path.is_empty());
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.snapshot.json")) else { panic!() };
        let mut result = r.result;
        let object = result.as_object_mut().unwrap();
        object.remove("roleOptions");
        object.remove("roleErrors");
        let snapshot: Snapshot = serde_json::from_value(result).unwrap();
        assert_eq!(snapshot.role_options, RoleOptions::default());
        assert!(snapshot.role_errors.is_empty());
    }

    #[test]
    fn role_fixtures_decode_and_round_trip() {
        let Request { command, .. } = serde_json::from_str(&by_name("request.role_read.json")).unwrap();
        assert!(matches!(command, Command::RoleRead { .. }));
        let Request { command: Command::RoleWrite { role, base_updated_at, scope, .. }, .. } =
            serde_json::from_str(&by_name("request.role_write.json")).unwrap()
        else {
            panic!("not role.write");
        };
        assert_eq!((scope, base_updated_at, role.mcp_servers.len()), (RoleScope::Project, None, 1));
        let Request { command: Command::RoleWrite { base_updated_at, .. }, .. } = serde_json::from_str(&by_name("request.role_write_edit.json")).unwrap()
        else {
            panic!("not role.write");
        };
        assert!(base_updated_at.is_some());
        let Request { command, .. } = serde_json::from_str(&by_name("request.role_delete.json")).unwrap();
        assert!(matches!(command, Command::RoleDelete { .. }));
        let Request { command, .. } = serde_json::from_str(&by_name("request.roles_reload.json")).unwrap();
        assert_eq!(command, Command::RolesReload {});
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.role_read.json")) else { panic!("not a response") };
        assert!(serde_json::from_value::<RoleBody>(r.result).unwrap().prompt.starts_with("You are a Developer"));
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.role_write.json")) else { panic!("not a response") };
        assert_eq!(serde_json::from_value::<RoleWriteResult>(r.result).unwrap().conflict, None);
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.role_write_conflict.json")) else { panic!("not a response") };
        assert!(serde_json::from_value::<RoleWriteResult>(r.result).unwrap().conflict.is_some());
        let expected: serde_json::Value = serde_json::from_str(&by_name("event.roles_updated.json")).unwrap();
        let Ok(Incoming::Event(event @ Event::RolesUpdated { .. })) = parse_line(&by_name("event.roles_updated.json")) else {
            panic!("not roles.updated");
        };
        let Event::RolesUpdated { roles, role_errors } = &event else { unreachable!() };
        assert_eq!((roles.len(), role_errors.len()), (2, 1));
        assert_eq!(serde_json::to_value(&event).unwrap(), expected);
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.snapshot.json")) else { panic!() };
        let snapshot: Snapshot = serde_json::from_value(r.result).unwrap();
        assert!(!snapshot.role_options.models.is_empty() && !snapshot.role_options.metal_tools.is_empty());
        assert!(snapshot.roles.iter().all(|r| !r.path.is_empty() && !r.layers.is_empty()));
    }

    #[test]
    fn mcp_registry_fixtures_decode() {
        let Request { command: Command::McpWrite { name, scope, server, base_updated_at }, .. } =
            serde_json::from_str(&by_name("request.mcp_write.json")).unwrap()
        else {
            panic!("not mcp.write");
        };
        assert_eq!((name.as_str(), scope, base_updated_at), ("example-local", RoleScope::Global, None));
        assert_eq!((server.kind, server.auth, server.command.as_deref()), (McpKind::Stdio, McpAuth::None, Some("npx")));
        assert_eq!((server.args.len(), server.env["LOG_LEVEL"].as_str(), server.secret_env.as_slice()), (2, "warn", ["EXAMPLE_TOKEN".to_string()].as_slice()));
        let Request { command: Command::McpWrite { server, base_updated_at, .. }, .. } = serde_json::from_str(&by_name("request.mcp_write_edit.json")).unwrap()
        else {
            panic!("not mcp.write");
        };
        assert_eq!((server.auth, server.header.as_deref(), server.header_prefix.as_deref()), (McpAuth::Token, Some("Authorization"), Some("Bearer ")));
        assert!(base_updated_at.is_some());
        let cases: [(&str, fn(&Command) -> bool); 5] = [
            ("request.mcp_read.json", |c: &Command| matches!(c, Command::McpRead { .. })),
            ("request.mcp_delete.json", |c: &Command| matches!(c, Command::McpDelete { scope: RoleScope::Project, .. })),
            ("request.mcp_import_list.json", |c: &Command| *c == Command::McpImportList {}),
            ("request.mcp_import.json", |c: &Command| matches!(c, Command::McpImport { scope: RoleScope::Global, names, .. } if names.len() == 1)),
            ("request.hold_skip.json", |c: &Command| matches!(c, Command::HoldSkip { agent_id } if agent_id == "a7.3")),
        ];
        for (file, ok) in cases {
            let Request { command, .. } = serde_json::from_str(&by_name(file)).unwrap();
            assert!(ok(&command), "{file}");
        }
    }

    #[test]
    fn mcp_registry_responses_decode() {
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.mcp_read.json")) else { panic!("not a response") };
        let read: McpRead = serde_json::from_value(r.result).unwrap();
        assert_eq!((read.scope, read.server.kind, read.updated_at.is_some()), (McpSource::Project, McpKind::Http, true));
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.mcp_write.json")) else { panic!("not a response") };
        assert_eq!(serde_json::from_value::<RoleWriteResult>(r.result).unwrap().conflict, None);
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.mcp_write_conflict.json")) else { panic!("not a response") };
        assert!(serde_json::from_value::<RoleWriteResult>(r.result).unwrap().conflict.is_some());
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.mcp_import_list.json")) else { panic!("not a response") };
        let list: McpImportList = serde_json::from_value(r.result).unwrap();
        assert_eq!(list.profiles.len(), 2);
        let first = &list.profiles[0].servers;
        assert_eq!((first[0].kind, first[0].secret_keys.as_slice(), first[1].exists), (Some(McpKind::Stdio), ["EXAMPLE_TOKEN".to_string()].as_slice(), true));
        assert!(first[2].problem.is_some() && list.profiles[1].servers.is_empty());
        let Ok(Incoming::Response(r)) = parse_line(&by_name("response.mcp_import.json")) else { panic!("not a response") };
        let done: McpImportResult = serde_json::from_value(r.result).unwrap();
        assert_eq!((done.imported, done.skipped.len()), (vec!["example-local".to_string()], 0));
    }

    #[test]
    fn import_list_with_an_unknown_kind_still_decodes() {
        let text = r#"{"profiles":[{"account":"me","servers":[
            {"name":"my server","kind":"unknown","address":"","secretKeys":[],"exists":false,"problem":"\"my server\" is not a valid server name"},
            {"name":"a","kind":"ws","address":"x","secretKeys":[],"exists":false,"problem":null},
            {"name":"b","address":"x","secretKeys":[],"exists":false,"problem":null},
            {"name":"c","kind":null,"address":"x","secretKeys":[],"exists":false,"problem":null},
            {"name":"d","kind":"sse","address":"https://x","secretKeys":[],"exists":true,"problem":null}]}]}"#;
        let list: McpImportList = serde_json::from_str(text).unwrap();
        let kinds: Vec<_> = list.profiles[0].servers.iter().map(|s| s.kind).collect();
        assert_eq!(kinds, [None, None, None, None, Some(McpKind::Sse)]);
    }

    /// The real answer of `mcpImportListRequest` (printed by sidecar/test/mcp-edit.test.ts): a stdio entry with env, an http entry
    /// without headers, and an account whose profile file is missing.
    #[test]
    fn import_list_as_the_sidecar_sends_it_decodes() {
        let text = r#"{"profiles":[{"account":"me","servers":[{"name":"example-local","kind":"stdio","address":"npx -y example-mcp@1.2.3","secretKeys":["EXAMPLE_TOKEN"],"exists":false,"problem":null},{"name":"github","kind":"http","address":"https://example/mcp","secretKeys":[],"exists":true,"problem":null}]},{"account":"gone","servers":[]}]}"#;
        let list: McpImportList = serde_json::from_str(text).unwrap();
        assert_eq!(list.profiles.len(), 2);
        assert_eq!(list.profiles[0].servers[0].kind, Some(McpKind::Stdio));
        assert_eq!(list.profiles[0].servers[1].kind, Some(McpKind::Http));
        assert!(list.profiles[1].servers.is_empty());
    }

    #[test]
    fn mcp_layers_and_resolved_holds_decode() {
        let Ok(Incoming::Event(Event::McpUpdated { servers })) = parse_line(&by_name("event.mcp_updated.json")) else { panic!("not mcp.updated") };
        assert_eq!(servers[0].layers, [McpSource::Builtin, McpSource::Global]);
        assert!(servers[1].path.ends_with(".metal/mcp.toml"));
        let Ok(Incoming::Event(Event::HoldsUpdated { holds })) = parse_line(&by_name("event.holds_updated.json")) else { panic!("not holds.updated") };
        assert_eq!((holds[0].status, holds[0].resolved_at.as_deref()), (HoldStatus::Open, None));
        assert_eq!((holds[1].status, holds[1].resolved_at.is_some()), (HoldStatus::Skipped, true));
    }

    // ---- round 3, batch 1 ----

    fn result_of(name: &str) -> serde_json::Value {
        let Ok(Incoming::Response(response)) = parse_line(&by_name(name)) else { panic!("{name} is not a response") };
        assert!(response.ok, "{name}");
        response.result
    }

    /// The value with every number as a float, so `9` and `9.0` compare equal.
    fn floats(value: serde_json::Value) -> serde_json::Value {
        use serde_json::Value;
        match value {
            Value::Number(n) => serde_json::Number::from_f64(n.as_f64().unwrap()).map(Value::Number).unwrap(),
            Value::Array(items) => Value::Array(items.into_iter().map(floats).collect()),
            Value::Object(map) => Value::Object(map.into_iter().map(|(k, v)| (k, floats(v))).collect()),
            other => other,
        }
    }

    /// Decodes `value` as `T` and encodes it again: a key the type does not know would be lost, a
    /// key it invents would appear, either way the JSON differs.
    fn assert_round_trips<T: serde::de::DeserializeOwned + Serialize>(value: serde_json::Value, what: &str) -> T {
        let typed: T = serde_json::from_value(value.clone()).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_eq!(floats(serde_json::to_value(&typed).unwrap()), floats(value), "{what}");
        typed
    }

    #[test]
    fn usage_updated_decodes_and_round_trips() {
        let text = by_name("event.usage_updated.json");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let Ok(Incoming::Event(Event::UsageUpdated { usage })) = parse_line(&text) else { panic!("not usage.updated") };
        assert_eq!(floats(serde_json::to_value(Event::UsageUpdated { usage: usage.clone() }).unwrap()), floats(value));
        assert_eq!(usage.run.id, "run-7");
        assert_eq!(usage.run.number, 7);
        assert_eq!(usage.run.totals.turns, 76);
        assert_eq!(usage.run.totals.cost_usd, Some(4.2819));
        assert_eq!(usage.agents.len(), 2);
        assert!(usage.agents[0].live);
        assert_eq!(usage.agents[0].limit_share.as_ref().map(|l| (l.account.as_str(), l.window.as_str(), l.percent)), Some(("personal", "session", 9.0)));
        assert_eq!(usage.by_role.len(), 8);
        assert_eq!(usage.by_model[0].key, "claude-opus-5-5");
        assert_eq!(usage.workflows[0].lines.as_ref().map(|l| (l.added, l.source)), Some((310, LinesSource::Git)));
        assert!(usage.per_minute.len() > 10);
    }

    #[test]
    fn lines_and_git_events_decode_and_round_trip() {
        let text = by_name("event.lines_updated.json");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let Ok(Incoming::Event(Event::LinesUpdated { lines })) = parse_line(&text) else { panic!("not lines.updated") };
        assert_eq!(floats(serde_json::to_value(Event::LinesUpdated { lines: lines.clone() }).unwrap()), floats(value));
        assert_eq!((lines.run.added, lines.run.removed, lines.run.files, lines.run.branches), (351, 50, 9, 2));
        assert_eq!(lines.run.source, LinesSource::Mixed);
        assert_eq!(lines.agents[2].branch, None);
        assert_eq!(lines.agents[2].figure.source, LinesSource::Edits);
        assert_eq!(lines.branches[0].agent_name, "Developer #2");
        assert_eq!(lines.project_folder.branch.as_deref(), Some("main"));
        assert!(!lines.run.stale && !lines.agents[0].figure.stale);
        assert_eq!((lines.user.added, lines.user.removed, lines.user.commits), (212, 40, 5));

        // The stale fixture: the flags survive a round trip; an older sidecar leaves them out (false) and `user` too (zero).
        let text = by_name("event.lines_updated.stale.json");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let Ok(Incoming::Event(Event::LinesUpdated { lines })) = parse_line(&text) else { panic!("not lines.updated") };
        assert_eq!(floats(serde_json::to_value(Event::LinesUpdated { lines: lines.clone() }).unwrap()), floats(value));
        assert!(lines.run.stale && lines.agents[0].figure.stale && lines.branches[0].figure.stale);
        assert!(!lines.agents[1].figure.stale);
        assert_eq!(lines.user.commits, 5);
        let mut old: serde_json::Value = serde_json::from_str(&by_name("event.lines_updated.json")).unwrap();
        old["lines"].as_object_mut().unwrap().remove("user");
        let Ok(Event::LinesUpdated { lines }) = serde_json::from_value::<Event>(old) else { panic!("not lines.updated") };
        assert_eq!(lines.user, LinesFigure::default());

        let text = by_name("event.git_updated.json");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let Ok(Incoming::Event(Event::GitUpdated { summary, changed })) = parse_line(&text) else { panic!("not git.updated") };
        assert_eq!(serde_json::to_value(Event::GitUpdated { summary: summary.clone(), changed: changed.clone() }).unwrap(), value);
        assert_eq!((summary.branch.as_deref(), summary.ahead, summary.behind, summary.dirty, summary.staged), (Some("main"), 2, 0, 3, 2));
        assert_eq!(summary.upstream.as_deref(), Some("origin/main"));
        assert_eq!(changed, [None, Some("metal/run-7/developer-2".to_string())]);
    }

    #[test]
    fn worktrees_carry_their_lines_and_unmerged_commits() {
        let text = by_name("event.worktrees_updated.lines.json");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let Ok(Incoming::Event(Event::WorktreesUpdated { worktrees })) = parse_line(&text) else { panic!("not worktrees.updated") };
        assert_eq!(serde_json::to_value(Event::WorktreesUpdated { worktrees: worktrees.clone() }).unwrap(), value);
        assert_eq!((worktrees[0].files, worktrees[0].added, worktrees[0].removed), (4, 214, 38));
        assert_eq!(worktrees[0].unmerged_commits[0].short, "a41c9e2");
        assert_eq!(worktrees[1].unmerged_commits.len(), 2);
        // An older sidecar leaves the four keys out.
        let old = r#"{"branch":"b","path":"/p","base":"main","agentId":null,"agent":"x","state":"dirty","ahead":1,"dirty":true}"#;
        let worktree: Worktree = serde_json::from_str(old).unwrap();
        assert_eq!((worktree.files, worktree.added, worktree.removed, worktree.unmerged_commits.len()), (0, 0, 0, 0));
        assert_eq!((worktree.fork_sha.as_deref(), worktree.stale), (None, false));
        let new: Worktree = serde_json::from_str(r#"{"branch":"b","path":"/p","base":"main","agentId":null,"agent":"x","state":"dirty","ahead":1,"dirty":true,"forkSha":"abc","stale":true}"#).unwrap();
        assert_eq!((new.fork_sha.as_deref(), new.stale), (Some("abc"), true));
    }

    #[test]
    fn removed_worktrees_disk_and_setup_decode_and_round_trip() {
        let text = by_name("event.worktrees_updated.removed.json");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let Ok(Incoming::Event(Event::WorktreesUpdated { worktrees })) = parse_line(&text) else { panic!("not worktrees.updated") };
        assert_eq!(serde_json::to_value(Event::WorktreesUpdated { worktrees: worktrees.clone() }).unwrap(), value);
        assert_eq!((worktrees[0].state, worktrees[0].size_bytes), (WorktreeState::Unmerged, Some(734_003_200)));
        assert_eq!(worktrees[1].state, WorktreeState::Removed);
        assert_eq!((worktrees[1].size_bytes, worktrees[1].removed_at.as_deref()), (None, Some("2026-12-09T10:41:07.512+01:00")));
        assert_eq!(worktrees[1].head_sha.as_deref(), Some("c0ffee11d8b0f4c1e9a77d3b5c6e1f20a98b7c6d"));

        let text = by_name("event.disk_updated.json");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let Ok(Incoming::Event(Event::DiskUpdated { disk })) = parse_line(&text) else { panic!("not disk.updated") };
        assert_eq!(serde_json::to_value(Event::DiskUpdated { disk: disk.clone() }).unwrap(), value);
        assert!(disk.low && disk.free_bytes < disk.threshold_bytes);

        for name in ["event.worktree_setup_updated.json", "event.worktree_setup_updated.failed.json"] {
            let text = by_name(name);
            let value: serde_json::Value = serde_json::from_str(&text).unwrap();
            let Ok(Incoming::Event(Event::WorktreeSetupUpdated { setup })) = parse_line(&text) else { panic!("not worktree.setup.updated") };
            assert_eq!(serde_json::to_value(Event::WorktreeSetupUpdated { setup: setup.clone() }).unwrap(), value, "{name}");
            if name.ends_with("failed.json") {
                let result = setup.last_result.expect("a result");
                assert_eq!((setup.approved, result.ok, result.exit_code, result.timed_out), (true, false, Some(1), false));
            } else {
                assert_eq!((setup.approved, setup.last_result.is_none()), (false, true));
            }
        }

        let snapshot: Snapshot = serde_json::from_value(result_of("response.snapshot.json")).unwrap();
        assert!(snapshot.disk.is_some_and(|d| !d.low));
        assert!(snapshot.worktree_setup.is_some_and(|s| s.approved));
        let mut old = result_of("response.snapshot.json");
        for key in ["disk", "worktreeSetup"] {
            old.as_object_mut().unwrap().remove(key);
        }
        let old: Snapshot = serde_json::from_value(old).unwrap();
        assert!(old.disk.is_none() && old.worktree_setup.is_none());
    }

    #[test]
    fn the_round_three_snapshot_carries_usage_lines_and_git() {
        let snapshot: Snapshot = serde_json::from_value(result_of("response.snapshot.json")).unwrap();
        let usage = snapshot.usage.expect("usage");
        assert_eq!(usage.run.id, "run-3");
        assert_eq!(usage.agents.len(), 2);
        assert!(usage.agents[1].live);
        assert_eq!(usage.agents[1].limit_share, None);
        assert_eq!(usage.per_minute.len(), 2);
        let lines = snapshot.lines.expect("lines");
        assert_eq!((lines.run.added, lines.run.removed), (0, 0));
        let git = snapshot.git.expect("git");
        assert_eq!((git.branch.as_deref(), git.head.as_deref(), git.ahead), (Some("main"), Some("88d0e41"), 0));
        assert!(git.gh_installed);
        assert!(snapshot.worktrees[0].files > 0);
        // A snapshot from before this round still parses, with the keys absent.
        let mut old = result_of("response.snapshot.json");
        for key in ["usage", "lines", "git"] {
            old.as_object_mut().unwrap().remove(key);
        }
        let old: Snapshot = serde_json::from_value(old).unwrap();
        assert!(old.usage.is_none() && old.lines.is_none() && old.git.is_none());
    }

    #[test]
    fn the_usage_report_and_its_request_decode() {
        let Request { command, .. } = serde_json::from_str(&by_name("request.usage_report.json")).unwrap();
        let Command::UsageReport { from, to, bucket, scope, account, stack, breakdown, limit_kind, limit_hours } = command else { panic!("not usage.report") };
        assert_eq!((from.as_str(), to.as_str()), ("2026-11-24", "2026-12-07"));
        assert_eq!((bucket, scope, account, stack, breakdown, limit_kind, limit_hours), (ReportBucket::Day, ReportScope::All, None, UsageStack::Account, UsageBreakdown::Role, LimitKind::Session, 12));

        let report: UsageReport = assert_round_trips(result_of("response.usage_report.json"), "usage report");
        assert_eq!(report.totals.turns, 516);
        assert_eq!(report.series.len(), 25);
        assert_eq!(report.series[0].key, "personal");
        assert_eq!(report.series[0].totals.turns, 23);
        assert_eq!(report.limit_series.len(), 2);
        assert_eq!(report.limit_series[1].pause_at_percent, 85.0);
        assert_eq!(report.breakdown[0].label, "Developer");
        assert_eq!(report.largest_runs[0].project_name, "harbor");
        assert_eq!(report.largest_agents[0].agent_id, "a6.5");
        assert_eq!((report.pauses.len(), report.pause_count), (3, 3));
        assert_eq!(report.pauses[0].ended_at, None);
        assert_eq!(report.accounts, ["personal", "work"]);
        assert_eq!(report.projects.len(), 2);
    }

    #[test]
    fn export_prices_and_lines_report_decode() {
        let Request { command, .. } = serde_json::from_str(&by_name("request.usage_export.json")).unwrap();
        let Command::UsageExport { granularity, overwrite, path, .. } = command else { panic!("not usage.export") };
        assert_eq!((granularity, overwrite), (ExportGranularity::Day, false));
        assert!(path.ends_with(".csv"));
        let exported: UsageExported = assert_round_trips(result_of("response.usage_export.json"), "usage export");
        assert_eq!((exported.rows, exported.bytes), (96, 11874));

        let Request { command, .. } = serde_json::from_str(&by_name("request.usage_prices.json")).unwrap();
        assert_eq!(command, Command::UsagePrices {});
        let prices: UsagePrices = assert_round_trips(result_of("response.usage_prices.json"), "usage prices");
        assert_eq!(prices.models.len(), 3);
        assert_eq!(prices.models[0].cache_write5m, 6.25);
        assert_eq!(prices.files[0].layer, "builtin");
        assert!(!prices.files[1].exists);
        assert_eq!(prices.unpriced[0].sdk_cost_usd, Some(6.31));

        let Request { command, .. } = serde_json::from_str(&by_name("request.lines_report.json")).unwrap();
        assert_eq!(command, Command::LinesReport { from: "2026-12-01".into(), to: "2026-12-07".into(), bucket: ReportBucket::Day, scope: ReportScope::Project, group_by: LinesGroup::Role });
        let report: LinesReport = assert_round_trips(result_of("response.lines_report.json"), "lines report");
        assert_eq!((report.totals.added, report.totals.removed, report.totals.commits), (2722, 840, 43));
        assert_eq!(report.buckets.len(), 7);
        assert_eq!(report.groups[2].key, "you");
        assert_eq!(report.runs[0].merged, Some(0));
        assert_eq!(report.runs[1].merged, Some(6));
        assert!(report.runs[0].stale);
        assert!(!report.runs[1].stale);
    }

    fn command_of(name: &str) -> Command {
        serde_json::from_str::<Request>(&by_name(name)).unwrap_or_else(|e| panic!("{name}: {e}")).command
    }

    fn error_of(name: &str) -> String {
        let Ok(Incoming::Response(response)) = parse_line(&by_name(name)) else { panic!("{name} is not a response") };
        assert!(!response.ok, "{name}");
        response.error.expect("an error sentence")
    }

    #[test]
    fn git_status_decodes_for_the_folder_a_worktree_and_the_empty_states() {
        assert_eq!(command_of("request.git_status.json"), Command::GitStatus { branch: None });
        assert_eq!(command_of("request.git_status.worktree.json"), Command::GitStatus { branch: Some("metal/run-7/developer-2".into()) });
        let folder: GitStatus = assert_round_trips(result_of("response.git_status.json"), "git status");
        assert_eq!((folder.current.as_deref(), folder.upstream.as_deref(), folder.ahead, folder.behind), (Some("main"), Some("origin/main"), 2, 0));
        assert_eq!(folder.files.len(), 3);
        assert_eq!((folder.files[2].index.as_str(), folder.files[2].worktree.as_str()), ("M", "M"));
        assert_eq!(folder.files[2].agents, ["Leader #1"]);
        assert_eq!(folder.working_agents[1], GitWorkingAgent { agent_id: "a7.2".into(), name: "Leader #1".into() });
        assert!(folder.can_write && folder.write_blocked_reason.is_none());
        let lines: u32 = folder.files.iter().map(|f| f.added).sum();
        assert_eq!(lines, 14);

        let worktree: GitStatus = assert_round_trips(result_of("response.git_status.worktree.json"), "git status of a worktree");
        assert_eq!((worktree.base.as_deref(), worktree.ahead_of_base, worktree.can_write), (Some("main"), 5, false));
        assert!(worktree.write_blocked_reason.as_deref().unwrap().starts_with("Developer #2 is working"));
        assert_eq!(worktree.files[2].worktree, "?");
        assert!(worktree.files[3].binary);

        let none: GitStatus = assert_round_trips(result_of("response.git_status.no_repo.json"), "git status without a repository");
        assert!(!none.repo && none.files.is_empty() && !none.can_write);
        assert_eq!(none.reason.as_deref(), Some("This folder is not a git repository."));
        let detached: GitStatus = assert_round_trips(result_of("response.git_status.detached.json"), "git status, detached");
        assert!(detached.detached && detached.current.is_none() && detached.can_write);
        for name in ["response.git_stage.json", "response.git_unstage.json"] {
            let status: GitStatus = assert_round_trips(result_of(name), name);
            assert_eq!(status.files.len(), 3);
        }
    }

    #[test]
    fn git_diffs_decode_with_their_limits() {
        let Command::GitDiff { branch, path, side, commit, context } = command_of("request.git_diff.json") else { panic!("not git.diff") };
        assert_eq!((branch, path.as_str(), side, commit, context), (None, "src/http/mod.rs", GitDiffSide::Unstaged, None, 3));
        let diff: GitDiff = assert_round_trips(result_of("response.git_diff.json"), "git diff");
        assert_eq!((diff.added, diff.removed, diff.hash.as_str()), (10, 2, "9c1e5b7a40d2"));
        assert_eq!(diff.hunks.len(), 2);
        assert_eq!(diff.hunks[0].lines[3], GitDiffLine { kind: GitLineKind::Del, old: Some(17), new: None, text: "        .route(\"/v1/orders\", get(orders::list));".into() });
        assert_eq!(diff.hunks[1].section, "mod tests");
        let binary: GitDiff = assert_round_trips(result_of("response.git_diff.binary.json"), "binary diff");
        assert!(binary.binary && binary.hunks.is_empty());
        assert_eq!(binary.notice.as_deref(), Some("Binary file: not shown."));
        let big: GitDiff = assert_round_trips(result_of("response.git_diff.truncated.json"), "truncated diff");
        assert!(big.truncated && big.too_large);
        assert_eq!(big.added, 48210);
    }

    #[test]
    fn git_writes_decode() {
        let Command::GitStage { branch, items } = command_of("request.git_stage.json") else { panic!("not git.stage") };
        assert_eq!(branch, None);
        assert_eq!(items[0], GitItem { path: "docs/api.md".into(), hunk: None, diff_hash: None });
        assert_eq!(items[1], GitItem { path: "src/http/mod.rs".into(), hunk: Some(1), diff_hash: Some("9c1e5b7a40d2".into()) });
        assert!(matches!(command_of("request.git_unstage.json"), Command::GitUnstage { .. }));
        assert!(matches!(command_of("request.git_discard.json"), Command::GitDiscard { .. }));
        let Command::GitCommit { message, .. } = command_of("request.git_commit.json") else { panic!("not git.commit") };
        assert!(message.starts_with("Wire RateLimitLayer into the public router\n\n"));
        let done: GitCommitted = assert_round_trips(result_of("response.git_commit.json"), "git commit");
        assert_eq!((done.commit.short.as_str(), done.commit.author_kind, done.commit.agent_id), ("e7d3a91", GitAuthorKind::User, None));
        assert_eq!((done.status.ahead, done.status.files.len()), (3, 2));
        let discarded: GitDiscarded = assert_round_trips(result_of("response.git_discard.json"), "git discard");
        assert_eq!(discarded.discarded, 1);
        assert_eq!(discarded.lost, [GitLost { path: "docs/api.md".into(), added: 3, removed: 1 }]);
        assert!(discarded.failed.is_empty());
    }

    #[test]
    fn git_history_and_branches_decode() {
        let Command::GitLog { reference, base, limit, cursor } = command_of("request.git_log.json") else { panic!("not git.log") };
        assert_eq!((reference.as_str(), base.as_deref(), limit, cursor), ("metal/run-7/developer-2", Some("main"), 50, None));
        let Command::GitLog { cursor, limit, .. } = command_of("request.git_log.next.json") else { panic!("not git.log") };
        assert_eq!((limit, cursor.as_deref()), (3, Some("3b1f6c0000000000000000000000000000000000:0")));
        let log: GitLog = assert_round_trips(result_of("response.git_log.json"), "git log");
        assert_eq!((log.reference.as_str(), log.commits.len(), log.next_cursor.is_none()), ("metal/run-7/developer-2", 5, true));
        assert_eq!((log.commits[0].agent_name.as_deref(), log.commits[0].run_id.as_deref()), (Some("Developer #2"), Some("run-7")));
        assert_eq!(log.commits[2].author_kind, GitAuthorKind::User);
        let page: GitLog = assert_round_trips(result_of("response.git_log.page.json"), "git log page");
        assert!(page.commits[0].merge);
        assert_eq!(page.next_cursor.as_deref(), Some("3b1f6c0000000000000000000000000000000000:3"));
        assert_eq!(command_of("request.git_branches.json"), Command::GitBranches {});
        let branches: GitBranches = assert_round_trips(result_of("response.git_branches.json"), "git branches");
        assert_eq!((branches.current.as_deref(), branches.remotes.as_slice(), branches.branches.len()), (Some("main"), ["origin".to_string()].as_slice(), 5));
        assert_eq!(branches.branches[1].lines, Some(GitLinesCount { added: 214, removed: 38 }));
        assert!(branches.branches[1].in_use && !branches.branches[3].in_use);
        assert_eq!(branches.branches[4].upstream.as_deref(), Some("origin/release/0.13"));
        let shown: GitShow = assert_round_trips(result_of("response.git_show.json"), "git show");
        assert_eq!((shown.commit.files, shown.files.len()), (2, 2));
        assert!(matches!(command_of("request.git_show.json"), Command::GitShow { .. }));
    }

    #[test]
    fn git_branch_and_remote_actions_decode() {
        assert_eq!(command_of("request.git_switch.json"), Command::GitSwitch { name: "release/0.13".into() });
        assert_eq!(command_of("request.git_branch_create.json"), Command::GitBranchCreate { name: "feature/limits-docs".into(), from: None });
        assert_eq!(command_of("request.git_fetch.json"), Command::GitFetch {});
        assert_eq!(command_of("request.git_pull.json"), Command::GitPull {});
        assert_eq!(command_of("request.git_push.json"), Command::GitPush { branch: None });
        assert_eq!(command_of("request.git_refresh.json"), Command::GitRefresh {});
        let Command::GitPr { branch, base, draft, body, .. } = command_of("request.git_pr.json") else { panic!("not git.pr") };
        assert_eq!((branch.as_str(), base.as_str(), draft), ("metal/run-7/developer-2", "main", false));
        assert!(body.ends_with('\n'));
        for name in ["response.git_switch.json", "response.git_branch_create.json", "response.git_fetch.json"] {
            let result: GitSummaryResult = assert_round_trips(result_of(name), name);
            assert!(result.summary.repo);
        }
        let pulled: GitPulled = assert_round_trips(result_of("response.git_pull.json"), "git pull");
        assert_eq!((pulled.outcome, pulled.commits), (GitPullOutcome::FastForward, 1));
        let pushed: GitPushed = assert_round_trips(result_of("response.git_push.json"), "git push");
        assert_eq!((pushed.pushed, pushed.upstream.as_str(), pushed.set_upstream), (2, "origin/main", false));
        let pr: GitPullRequest = assert_round_trips(result_of("response.git_pr.json"), "git pr");
        assert_eq!((pr.url.as_str(), pr.existed, pr.pushed), ("https://github.com/me/harbor/pull/58", false, true));
    }

    #[test]
    fn search_query_and_its_answer_decode_and_round_trip() {
        let Request { command, .. } = serde_json::from_str(&by_name("request.search_query.json")).unwrap();
        assert_eq!(
            command,
            Command::SearchQuery { query: "redis".into(), kinds: vec![SearchKind::Activity, SearchKind::Message, SearchKind::Note, SearchKind::Artifact], limit: 30, search_id: 12 }
        );
        let result: SearchResult = assert_round_trips(result_of("response.search_query.json"), "search result");
        assert_eq!((result.search_id, result.took_ms, result.partial, result.truncated), (12, 41, false, false));
        assert_eq!(result.hits.len(), 4);
        let kinds: Vec<SearchKind> = result.hits.iter().map(|h| h.kind).collect();
        assert_eq!(kinds, [SearchKind::Activity, SearchKind::Message, SearchKind::Note, SearchKind::Artifact]);
        assert_eq!((result.hits[0].agent_id.as_deref(), result.hits[0].seq), (Some("a7.6"), Some(41)));
        // A note hit carries its scope and path and the body count; the writer has no id in this run.
        let note = &result.hits[2];
        assert_eq!((note.count, note.scope, note.path.as_deref(), note.agent_id.as_deref()), (6, Some(NoteScope::Shared), Some("notes/redis-local-setup.md"), None));
        assert_eq!(result.hits[3].count, 14);
        assert_eq!(result.hits[3].path.as_deref(), Some("dev-2-store.diff"));
    }

    #[test]
    fn agent_event_fields_default_for_old_events_and_round_trip_when_set() {
        // An old event without the new keys parses with defaults.
        let Ok(Incoming::Event(Event::AgentEvent { entry })) = parse_line(&by_name("event.agent_event_tool.json")) else { panic!("not agent.event") };
        assert_eq!((entry.block_id, entry.call_id, entry.attachments), (None, None, vec![]));
        for name in [
            "event.agent_event_assistant.block.json",
            "event.agent_event_tool.call.json",
            "event.agent_event_tool_result.call.json",
            "event.agent_event_user.attachments.json",
            "event.agent_delta.json",
            "event.agent_queue.json",
            "event.agent_queue.empty.json",
            "event.background_changed.json",
            "event.background_changed.empty.json",
            "event.agent_updated.stale.json",
            "event.agent_updated.ended_unreported.json",
            "event.agent_updated.task.json",
            "event.agent_updated.waiting.json",
            "event.agent_updated.reopened.json",
            "event.agent_updated.context.json",
        ] {
            let value: serde_json::Value = serde_json::from_str(&by_name(name)).unwrap();
            let event: Event = serde_json::from_value(value.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(serde_json::to_value(&event).unwrap(), value, "{name}");
        }
        let Ok(Incoming::Event(Event::AgentEvent { entry })) = parse_line(&by_name("event.agent_event_user.attachments.json")) else { panic!("not agent.event") };
        assert_eq!(entry.attachments, vec![Attachment { path: "/Users/me/Desktop/shot1.png".into(), name: "shot1.png".into(), media_type: "image/png".into() }]);
        let Ok(Incoming::Event(Event::AgentEvent { entry })) = parse_line(&by_name("event.agent_event_tool.call.json")) else { panic!("not agent.event") };
        assert_eq!(entry.call_id.as_deref(), Some("toolu_01A"));
        let Ok(Incoming::Event(Event::AgentDelta { agent_id, block_id, text })) = parse_line(&by_name("event.agent_delta.json")) else { panic!("not agent.delta") };
        assert_eq!((agent_id.as_str(), block_id.as_str(), text.as_str()), ("a2", "msg_01:0", "The auth module has "));
        let Ok(Incoming::Event(Event::AgentQueue { items, .. })) = parse_line(&by_name("event.agent_queue.json")) else { panic!("not agent.queue") };
        assert_eq!((items.len(), items[1].attachments.len()), (2, 1));
        let Ok(Incoming::Event(Event::BackgroundChanged { tasks })) = parse_line(&by_name("event.background_changed.json")) else { panic!("not background.changed") };
        assert_eq!((tasks[0].task_type.as_deref(), tasks[1].task_type.as_deref()), (Some("local_bash"), None));
        let Ok(Incoming::Event(Event::AgentUpdated { agent })) = parse_line(&by_name("event.agent_updated.stale.json")) else { panic!("not agent.updated") };
        assert_eq!((agent.now_since.as_deref(), agent.role_stale), (Some("2026-12-07T09:00:01.000+01:00"), true));
        let Ok(Incoming::Event(Event::AgentUpdated { agent })) = parse_line(&by_name("event.agent_updated.json")) else { panic!("not agent.updated") };
        assert_eq!((agent.now_since, agent.role_stale, agent.ending), (None, false, None));
        let Ok(Incoming::Event(Event::AgentUpdated { agent })) = parse_line(&by_name("event.agent_updated.ended_unreported.json")) else { panic!("not agent.updated") };
        assert_eq!((agent.status, agent.ending.as_deref()), (AgentStatus::Done, Some("unreported")));
        assert_eq!(agent.waiting, None);
        let Ok(Incoming::Event(Event::AgentUpdated { agent })) = parse_line(&by_name("event.agent_updated.waiting.json")) else { panic!("not agent.updated") };
        let waiting = agent.waiting.expect("waiting");
        assert_eq!((agent.status, waiting.reason.as_str(), waiting.until.as_deref()), (AgentStatus::Idle, "the CI run", Some("2026-12-07T09:30:00.000+01:00")));
        let Ok(Incoming::Event(Event::AgentUpdated { agent })) = parse_line(&by_name("event.agent_updated.task.json")) else { panic!("not agent.updated") };
        assert_eq!(agent.task_id, Some(3));
        assert_eq!(agent.reopened, 0);
        let Ok(Incoming::Event(Event::AgentUpdated { agent })) = parse_line(&by_name("event.agent_updated.reopened.json")) else { panic!("not agent.updated") };
        assert_eq!((agent.status, agent.reopened), (AgentStatus::Running, 2));
        assert_eq!(agent.context_tokens, None);
        let Ok(Incoming::Event(Event::AgentUpdated { agent })) = parse_line(&by_name("event.agent_updated.context.json")) else { panic!("not agent.updated") };
        assert_eq!(agent.context_tokens, Some(84_212));
        // A message reaches an open agent, and reopens an ended one that is no workflow step and has a parent (Master has none).
        let mut agent = agent;
        assert!(agent.takes_messages() && !agent.can_reopen());
        agent.status = AgentStatus::Done;
        assert!(agent.can_reopen() && agent.takes_messages());
        agent.workflow_run = Some("w1".into());
        assert!(!agent.can_reopen() && !agent.takes_messages());
        agent.workflow_run = None;
        agent.parent_id = None;
        assert!(!agent.can_reopen());
    }

    #[test]
    fn snapshot_carries_queues_and_background_tasks() {
        let snapshot: Snapshot = serde_json::from_value(result_of("response.snapshot.json")).unwrap();
        assert_eq!(snapshot.queues.len(), 1);
        assert_eq!((snapshot.queues[0].agent_id.as_str(), snapshot.queues[0].items[0].id.as_str()), ("a2", "q3"));
        assert_eq!(snapshot.background_tasks[0].task_id, "bg_7");
        // A snapshot from an older sidecar has neither key.
        let mut value = result_of("response.snapshot.json");
        value.as_object_mut().unwrap().remove("queues");
        value.as_object_mut().unwrap().remove("backgroundTasks");
        let old: Snapshot = serde_json::from_value(value).unwrap();
        assert!(old.queues.is_empty() && old.background_tasks.is_empty());
    }

    #[test]
    fn send_requests_default_attachments_and_now() {
        assert_eq!(command_of("request.master_send.json"), Command::MasterSend { text: "Summarise this codebase.".into(), attachments: vec![], now: false });
        assert_eq!(
            command_of("request.master_send.attachments.json"),
            Command::MasterSend { text: "What is wrong with this layout?".into(), attachments: vec!["/Users/me/Desktop/layout.png".into()], now: true }
        );
        assert_eq!(command_of("request.agent_send.json"), Command::AgentSend { agent_id: "a2".into(), text: "Also count the tests.".into(), attachments: vec![], now: false });
        let Command::AgentSend { attachments, now, .. } = command_of("request.agent_send.now.json") else { panic!("not agent.send") };
        assert_eq!((attachments.len(), now), (2, true));
    }

    #[test]
    fn queue_background_and_tool_detail_requests_decode() {
        assert_eq!(command_of("request.agent_tool_detail.json"), Command::AgentToolDetail { agent_id: "a2".into(), call_id: "toolu_01A".into() });
        assert_eq!(command_of("request.queue_edit.json"), Command::QueueEdit { agent_id: "a2".into(), id: "q3".into(), text: "Also count the tests, please.".into() });
        assert_eq!(command_of("request.queue_remove.json"), Command::QueueRemove { agent_id: "a2".into(), id: "q3".into() });
        assert_eq!(command_of("request.queue_send_now.json"), Command::QueueSendNow { agent_id: "a2".into(), id: "q3".into() });
        assert_eq!(command_of("request.background_stop.json"), Command::BackgroundStop { agent_id: "a2".into(), task_id: "bg_7".into(), notify: true });
        assert_eq!(command_of("request.agent_restart.json"), Command::AgentRestart { agent_id: "a2".into() });
        let done: ToolDetail = assert_round_trips(result_of("response.tool_detail.json"), "tool detail");
        assert_eq!((done.tool.as_str(), done.is_error, done.truncated), ("Grep", false, false));
        assert!(done.input.contains('\n'), "input is pretty-printed");
        assert!(done.result.as_deref().unwrap().starts_with("src/auth.rs"));
        let running: ToolDetail = assert_round_trips(result_of("response.tool_detail.running.json"), "running tool detail");
        assert_eq!(running.result, None);
    }

    #[test]
    fn git_errors_are_plain_sentences() {
        assert!(error_of("response.error.git_push_rejected.json").starts_with("push rejected: origin/main has commits you do not have."));
        assert!(error_of("response.error.git_pull_diverged.json").starts_with("cannot fast-forward: main and origin/main have both moved."));
        assert!(error_of("response.error.gh_missing.json").contains("https://cli.github.com"));
        assert!(error_of("response.error.git_branch_in_use.json").ends_with("while an agent works in it."));
        assert!(error_of("response.error.git_discard_unlisted.json").ends_with("Nothing was discarded."));
    }
}
