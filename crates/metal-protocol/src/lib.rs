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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    pub id: String,
    pub parent_id: Option<String>,
    pub role: String,
    pub name: String,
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
    pub model: String,
    pub effort: Option<String>,
    pub account: String,
    pub source: String,
    pub can_spawn: Vec<String>,
    /// What the role is for; empty when it has none.
    #[serde(default)]
    pub description: String,
    /// SDK tools, as written in the file.
    #[serde(default)]
    pub tools: Vec<String>,
    /// Tool patterns that never ask, as written in the file.
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    /// Orchestration tools as written in the file, without the automatic `wait_agent`.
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
    pub description: String,
    pub model: String,
    pub effort: Option<String>,
    /// `inherit` or an account name.
    pub account: String,
    pub tools: Vec<String>,
    pub allowed_tools: Vec<String>,
    pub metal_tools: Vec<String>,
    pub mcp_servers: Vec<RoleMcpServer>,
    pub setting_sources: Vec<String>,
    pub can_spawn: Vec<String>,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Todo,
    Doing,
    Blocked,
    Done,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeState {
    /// An agent is working in it.
    Active,
    /// No agent, but uncommitted changes.
    Dirty,
    /// No agent, clean, but commits not merged into the base.
    Unmerged,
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
    pub messages: Vec<Message>,
    pub mcp: Vec<McpServer>,
    /// Open holds first, then the newest resolved ones.
    pub holds: Vec<Hold>,
    pub notes: Vec<Note>,
    pub tasks: Vec<Task>,
    pub worktrees: Vec<Worktree>,
    /// Absent from a sidecar that predates artifacts.
    #[serde(default)]
    pub artifacts: Vec<Artifact>,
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
    /// Asks the router refused because of a wait cycle, since the sidecar started. Absent from an
    /// older sidecar, which counts as 0.
    #[serde(default)]
    pub wait_cycles_refused: u64,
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
    #[serde(rename = "master.send")]
    MasterSend { text: String },
    #[serde(rename = "agent.send", rename_all = "camelCase")]
    AgentSend { agent_id: String, text: String },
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
    /// Adds a task as "You". The answer is a [`TaskCreated`]; the card arrives as `task.updated`.
    #[serde(rename = "task.create")]
    TaskCreate { title: String, detail: String },
    /// Changes a task whoever owns it; `None` leaves a field as it is. The answer is `{}`.
    #[serde(rename = "task.update")]
    TaskUpdate {
        id: u64,
        title: Option<String>,
        detail: Option<String>,
        status: Option<TaskStatus>,
        note: Option<String>,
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
    /// The whole workflow library.
    #[serde(rename = "workflows.updated")]
    WorkflowsUpdated { workflows: Vec<WorkflowDef> },
    /// Inserts one whole run, or replaces the one with the same id.
    #[serde(rename = "workflow.updated")]
    WorkflowUpdated { run: WorkflowRun },
    /// The whole role list, sent after every reload.
    #[serde(rename = "roles.updated", rename_all = "camelCase")]
    RolesUpdated { roles: Vec<RoleSummary>, role_errors: Vec<RoleError> },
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
            Command::TaskUpdate { id: 3, title: None, detail: None, status: Some(TaskStatus::Doing), note: None }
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
            let expected: serde_json::Value = serde_json::from_str(&by_name(name)).unwrap();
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
            description: "Reads.".into(),
            model: "claude-sonnet-5-5".into(),
            effort: None,
            account: "inherit".into(),
            tools: vec!["Read".into()],
            allowed_tools: vec!["Read".into(), "Bash(git log *)".into()],
            metal_tools: vec!["report_result".into()],
            mcp_servers: vec![RoleMcpServer { name: "github".into(), optional: true }],
            setting_sources: vec![],
            can_spawn: vec![],
            isolation: "shared".into(),
            prompt_mode: "append".into(),
            prompt: "You read.".into(),
        }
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
}
