// Wire format between the GPUI app and the sidecar: one JSON object per line on stdio.
// App -> sidecar: Request. Sidecar -> app: Response (has `id`) or Event (has `event`).
// crates/metal-protocol mirrors these types; fixtures/protocol/*.json is parsed by both sides.
import { z } from "zod";

export const AgentStatus = z.enum([
  "queued", // created, waiting for a slot; the session is not opened yet
  "held", // created, waiting for an MCP server its role requires; the session is not opened yet
  "starting", // session is being opened, account not yet confirmed
  "running", // a turn is in progress
  "idle", // waiting for a message (Master between turns, or an interrupted agent)
  "needs_approval", // blocked on an inbox item
  "paused", // paused by the user: no slot held, kept messages are delivered on resume
  "interrupted", // open when the sidecar ended: no live session, holds no slot, can be resumed (agent.resume, agent.send, master.send)
  "done", // finished and reported to its spawner
  "error",
  "stopped", // stopped by the user
]);
export type AgentStatus = z.infer<typeof AgentStatus>;

/** An image attached to a message: a file on disk the app copied or referenced. */
export const Attachment = z.object({
  path: z.string(),
  name: z.string(),
  mediaType: z.string(),
});
export type Attachment = z.infer<typeof Attachment>;

/** How an agent ended: it called report_result, its turn ended without one, it failed, or it was stopped. */
export const AgentEnding = z.enum(["reported", "unreported", "failed", "stopped"]);
export type AgentEnding = z.infer<typeof AgentEnding>;

/** How hard a task is; a role's `tiers` pick a model for it. */
export const Tier = z.enum(["mechanical", "normal", "hard"]);
export type Tier = z.infer<typeof Tier>;
/** An agent worktree belongs to one agent; a feature worktree is the branch agents merge into. */
export const WorktreeKind = z.enum(["agent", "feature"]);
export type WorktreeKind = z.infer<typeof WorktreeKind>;
/** How an agent branch went into its feature branch. */
export const Integrated = z.enum(["merged", "conflict"]);
export type Integrated = z.infer<typeof Integrated>;
/** Whether a role's work is integrated through a feature branch. */
export const Integration = z.enum(["none", "feature"]);
export type Integration = z.infer<typeof Integration>;
/** The model (and effort) a role uses for one tier. */
export const TierSpec = z.object({ model: z.string(), effort: z.string().nullable().optional() });
export type TierSpec = z.infer<typeof TierSpec>;
/** The tier overrides of a role; `normal` is the role's own model. */
export const Tiers = z.object({ mechanical: TierSpec.optional(), hard: TierSpec.optional() });
export type Tiers = z.infer<typeof Tiers>;

export const AgentInfo = z.object({
  id: z.string(),
  parentId: z.string().nullable(),
  role: z.string(),
  name: z.string(),
  /** The agent's number among agents of its role in its run; absent until the sidecar sets it. */
  seq: z.number().int().optional(),
  status: AgentStatus,
  account: z.string(),
  model: z.string(),
  effort: z.string().nullable(),
  /** The tier of the task the agent works on, when it has one. */
  tier: Tier.optional(),
  cwd: z.string(),
  depth: z.number().int(),
  task: z.string(),
  /** One line saying what the agent is doing right now. */
  now: z.string(),
  sessionId: z.string().nullable(),
  tools: z.array(z.string()),
  /** The git branch the agent works on (its own, or the one it was started in); null when it works in the project folder. */
  branch: z.string().nullable(),
  /** The workflow run (for example "w1") and step id the agent was started for; null otherwise. Always sent; optional when parsing. */
  workflowRun: z.string().nullable().optional(),
  workflowStep: z.string().nullable().optional(),
  /** The item (counting from 1) of a for_each step that the agent was started for; null otherwise. Always sent; optional when parsing. */
  workflowItem: z.number().int().nullable().optional(),
  /** The sidecar run that created the agent, for example "run-7". Always sent; optional when parsing. */
  run: z.string().nullable().optional(),
  /** Local ISO time (see localTime) of creation; null for rows stored before this field existed. Always sent; optional when parsing. */
  createdAt: z.string().nullable().optional(),
  /** Local time (see localTime) when `now` last changed; null when unknown. Optional when parsing (default null). */
  nowSince: z.string().nullable().default(null),
  /** True when the role file changed since this agent's session was opened (agent.restart picks the change up). Optional when parsing (default false). */
  roleStale: z.boolean().default(false),
  /** How the agent ended; null while it is open and for an agent whose role has no report_result that finished normally (the Master). Always sent; optional when parsing. */
  ending: AgentEnding.nullable().optional(),
  /** What the agent waits for after calling the `wait` tool, and until when (local time; null without a time). Null while it does not wait. Always sent; optional when parsing. */
  waiting: z.object({ reason: z.string(), until: z.string().nullable() }).nullable().optional(),
  /** The task on the board this agent works on (spawn_agent task_id); Metal moves it with the agent. Always sent; optional when parsing. */
  taskId: z.number().int().nullable().optional(),
  /** How many times the agent was reopened after it had ended (message_agent, or the user's message). Always sent; optional when parsing (default 0). */
  reopened: z.number().int().optional(),
  /** The context size of the agent's last turn in tokens (input + cache read + cache creation of its last model message); null before its first turn. Always sent; optional when parsing. */
  contextTokens: z.number().int().nullable().optional(),
});
export type AgentInfo = z.infer<typeof AgentInfo>;

export const EventKind = z.enum(["user", "assistant", "tool", "tool_result", "system", "result", "error"]);
export type EventKind = z.infer<typeof EventKind>;

/** One line of an agent's transcript. */
export const AgentEvent = z.object({
  agentId: z.string(),
  seq: z.number().int(),
  time: z.string(),
  kind: EventKind,
  text: z.string(),
  /** Tool name for `tool` and `tool_result`. */
  tool: z.string().nullable(),
  /** Who sent a `user` line: "you", or another agent's name. */
  from: z.string().nullable(),
  /** Set on `assistant` lines: the block this text belongs to. `agent.delta` chunks with the same id build it up; this line replaces them. Optional when parsing (default null: rows stored before it existed). */
  blockId: z.string().nullable().default(null),
  /** Set on `tool`, `tool_result` and tool `error` lines: the SDK's tool_use id; `agent.toolDetail` takes it. Optional when parsing (default null). */
  callId: z.string().nullable().default(null),
  /** Set on `user` lines that carried images. Optional when parsing (default []). */
  attachments: z.array(Attachment).default([]),
});
export type AgentEvent = z.infer<typeof AgentEvent>;

export const ApprovalDecision = z.enum(["allow", "allow_always", "deny"]);
export type ApprovalDecision = z.infer<typeof ApprovalDecision>;

export const Approval = z.object({
  id: z.string(),
  agentId: z.string(),
  agentName: z.string(),
  tool: z.string(),
  /** Short human-readable form of the call, for example the shell command. */
  summary: z.string(),
  reason: z.string(),
  time: z.string(),
  /** "cancelled": the agent ended (stopped, failed, closed) before the user decided; the user denied nothing. */
  status: z.enum(["pending", "allowed", "denied", "cancelled"]),
});
export type Approval = z.infer<typeof Approval>;

export const QuestionStatus = z.enum(["pending", "answered", "expired"]);
export type QuestionStatus = z.infer<typeof QuestionStatus>;

/** A question an agent asked the user. Questions between agents never reach the app. */
export const Question = z.object({
  id: z.string(),
  /** The agent that asks. */
  agentId: z.string(),
  agentName: z.string(),
  text: z.string(),
  time: z.string(),
  status: QuestionStatus,
  /** The user's answer; null while pending and when the question expired. */
  answer: z.string().nullable(),
});
export type Question = z.infer<typeof Question>;

export const UsageWindow = z.object({
  kind: z.string(), // "session" | "weekly_all" | "weekly_scoped" | ...
  percent: z.number(),
  resetsAt: z.string().nullable(),
});
export type UsageWindow = z.infer<typeof UsageWindow>;

export const AccountState = z.object({
  name: z.string(),
  configDir: z.string(),
  /** "max", "team", ... as reported by the account; null until checked. */
  plan: z.string().nullable(),
  /** True once a session confirmed a subscription login with no API key. */
  ok: z.boolean(),
  checked: z.boolean(),
  problem: z.string().nullable(),
  usage: z.array(UsageWindow),
  /** No agent starts on a paused account; running ones keep going. */
  paused: z.boolean(),
  pauseReason: z.string().nullable(),
  /** Local ISO time (see localTime) when the pause ends by itself; null when unknown. */
  resumesAt: z.string().nullable(),
  /** Agents holding a slot. */
  active: z.number().int(),
  /** Agents waiting for a slot. */
  queued: z.number().int(),
});
export type AccountState = z.infer<typeof AccountState>;

export const RoleSummary = z.object({
  name: z.string(),
  title: z.string(),
  icon: z.string().optional(),
  model: z.string(),
  effort: z.string().nullable(),
  tiers: Tiers.default({}),
  integration: Integration.default("none"),
  account: z.string(),
  source: z.enum(["builtin", "global", "project"]),
  canSpawn: z.array(z.string()),
  /** What the role is for; "" when the role file has none. */
  description: z.string(),
  /** SDK tools of the role. The fields from here on are always sent; optional when parsing. */
  tools: z.array(z.string()).optional(),
  /** Pre-approved tool patterns. */
  allowedTools: z.array(z.string()).optional(),
  /** `metal_tools` as written in the file, without the tools that come with `spawn_agent`. */
  metalTools: z.array(z.string()).optional(),
  mcpServers: z.array(z.object({ name: z.string(), optional: z.boolean() })).optional(),
  settingSources: z.array(z.string()).optional(),
  isolation: z.enum(["shared", "worktree", "none"]).optional(),
  /** The role's agents wait for an open design review of their task. */
  waitsForDesign: z.boolean().optional(),
  promptMode: z.enum(["append", "replace"]).optional(),
  /** The file the role was loaded from: `~` for the home folder, relative to the project for a project file (`.metal/roles/developer.md`). */
  path: z.string().optional(),
  /** Every layer that has a file for this name, lowest first. */
  layers: z.array(z.enum(["builtin", "global", "project"])).optional(),
});
export type RoleSummary = z.infer<typeof RoleSummary>;

/** A role file that could not be loaded. `path` is written like `RoleSummary.path`. */
export const RoleError = z.object({ path: z.string(), error: z.string() });
export type RoleError = z.infer<typeof RoleError>;

/** What the role editor offers. */
export const RoleOptions = z.object({
  models: z.array(z.string()),
  tools: z.array(z.string()),
  metalTools: z.array(z.string()),
});
export type RoleOptions = z.infer<typeof RoleOptions>;

export const RoleScope = z.enum(["global", "project"]);
export type RoleScope = z.infer<typeof RoleScope>;

/** A role as the editor sends it for `role.write`: every key of a role file except the name. `account` is "inherit" or an account name. */
export const RoleInput = z.object({
  title: z.string(),
  icon: z.string().optional(),
  description: z.string(),
  model: z.string(),
  effort: z.string().nullable(),
  tiers: Tiers.default({}),
  integration: Integration.default("none"),
  account: z.string(),
  tools: z.array(z.string()),
  allowedTools: z.array(z.string()),
  metalTools: z.array(z.string()),
  mcpServers: z.array(z.object({ name: z.string(), optional: z.boolean() })),
  settingSources: z.array(z.string()),
  canSpawn: z.array(z.string()),
  waitsForDesign: z.boolean().optional(),
  isolation: z.enum(["shared", "worktree", "none"]),
  promptMode: z.enum(["append", "replace"]),
  prompt: z.string(),
});
export type RoleInput = z.infer<typeof RoleInput>;

const LimitsBase = z.object({
  maxDepth: z.number().int(),
  maxConcurrent: z.number().int(),
  maxConcurrentByAccount: z.record(z.string(), z.number().int()),
  fanOutApproval: z.number().int(),
  pauseAtPercent: z.number(),
  /** Questions one agent may ask another agent (or the user). */
  asksPerPair: z.number().int(),
  /** How long an asker waits for an answer. */
  askTimeoutMinutes: z.number().int(),
  /** The longest an agent's `wait` call lasts, in minutes; a longer one is cut, one without a time ends after it. */
  maxWaitMinutes: z.number().int(),
  /** Characters of notes per role (and shared) before they count as over budget. */
  noteBudgetChars: z.number().int(),
  /** A note not read for this many runs (and `cleanupUnreadDays` days) is stale. */
  noteUnreadRuns: z.number().int(),
  /** Notes and artifacts not used for this many days are cleaned up. */
  cleanupUnreadDays: z.number().int(),
  /** Days a trashed item is kept. */
  trashDays: z.number().int(),
});
/** The four cleanup keys are absent from an older sidecar's data, so they default. */
export const Limits = LimitsBase.extend({
  noteBudgetChars: z.number().int().default(6000),
  noteUnreadRuns: z.number().int().default(20),
  cleanupUnreadDays: z.number().int().default(14),
  trashDays: z.number().int().default(30),
});
export type Limits = z.infer<typeof Limits>;

export const PartialLimits = LimitsBase.partial();
export type PartialLimits = z.infer<typeof PartialLimits>;

/** What each settings file sets, nothing merged. `Snapshot.limits` is the merged value. */
export const LimitLayers = z.object({ global: PartialLimits, project: PartialLimits });
export type LimitLayers = z.infer<typeof LimitLayers>;

export const LimitKey = z.enum(["maxDepth", "maxConcurrent", "maxConcurrentByAccount", "fanOutApproval", "pauseAtPercent", "asksPerPair", "askTimeoutMinutes", "maxWaitMinutes", "noteBudgetChars", "noteUnreadRuns", "cleanupUnreadDays", "trashDays"]);
export type LimitKey = z.infer<typeof LimitKey>;

/** Which Mac notifications the user wants. Global (settings.toml `[notifications]`), no project layer. */
export const NotificationKey = z.enum(["question", "approval", "gate", "limit", "run"]);
export type NotificationKey = z.infer<typeof NotificationKey>;

export const Notifications = z.object({
  question: z.boolean(),
  approval: z.boolean(),
  gate: z.boolean(),
  limit: z.boolean(),
  run: z.boolean(),
});
export type Notifications = z.infer<typeof Notifications>;

/** Automatic cleanup switches. Global (settings.toml `[cleanup]`), no project layer. */
export const CleanupSettingKey = z.enum(["auto", "optimize", "notify"]);
export type CleanupSettingKey = z.infer<typeof CleanupSettingKey>;

export const CleanupSettings = z.object({
  /** Clean up automatically when a run ends. */
  auto: z.boolean(),
  /** Let the automatic cleanup also run the model rewrite on notes over budget. */
  optimize: z.boolean(),
  /** Post a system notification after an automatic cleanup. */
  notify: z.boolean(),
});
export type CleanupSettings = z.infer<typeof CleanupSettings>;

export const MessageKind = z.enum(["spawn", "result", "ask", "reply", "you", "memory", "artifact"]);
export type MessageKind = z.infer<typeof MessageKind>;

/** One message between the user and agents, or between agents, for the Timeline. */
export const Message = z.object({
  /** Unique and increasing in what the app receives: messages of earlier runs are presented as 0, 1, 2, ... in order, new ones continue after the last. */
  seq: z.number().int(),
  time: z.string(),
  /** Agent id; null when the user. */
  fromId: z.string().nullable(),
  /** Agent name, or "You". */
  from: z.string(),
  toId: z.string().nullable(),
  to: z.string(),
  kind: MessageKind,
  /** One line, clipped to 300 characters. */
  text: z.string(),
});
export type Message = z.infer<typeof Message>;

export const McpConnState = z.enum([
  "unknown", // not checked yet
  "checking",
  "connected",
  "needs_login", // browser sign-in missing for this account
  "connecting", // sign-in opened in the browser, waiting for it to finish
  "not_set_up", // a secret is missing from the Keychain
  "failing", // the server did not answer or the command did not start
]);
export type McpConnState = z.infer<typeof McpConnState>;

/** One MCP server as seen from one account. */
export const McpConnection = z.object({
  account: z.string(),
  state: McpConnState,
  /** Error text or a short note; null when there is nothing to say. */
  detail: z.string().nullable(),
  /** Local ISO time of the last check; null before the first. */
  checkedAt: z.string().nullable(),
  /** Keychain entries this account still lacks (names from `secretKeys`). */
  missingSecrets: z.array(z.string()),
});
export type McpConnection = z.infer<typeof McpConnection>;

/** A server from the registry: built-in (repo registry/mcp.toml), overridden by ~/.config/metal/registry/mcp.toml, then by .metal/mcp.toml. */
export const McpServer = z.object({
  name: z.string(),
  source: z.enum(["builtin", "global", "project"]),
  kind: z.enum(["http", "sse", "stdio"]),
  /** The URL, or the command with its arguments. */
  address: z.string(),
  /** none: nothing needed. browser: OAuth sign-in per account. token: a header from the Keychain. secret: environment values from the Keychain (stdio). */
  auth: z.enum(["none", "browser", "token", "secret"]),
  /** Names of the Keychain entries the server needs per account: the header name, or environment names. Never values. */
  secretKeys: z.array(z.string()),
  /** Tool names from the last connected check; empty until then. */
  tools: z.array(z.string()),
  usedBy: z.array(z.object({ role: z.string(), title: z.string(), optional: z.boolean() })),
  /** One per account, in account order. */
  connections: z.array(McpConnection),
  /** Every layer that defines the name, lowest first; `source` is the last. */
  layers: z.array(z.enum(["builtin", "global", "project"])),
  /** The file of the effective layer. */
  path: z.string(),
});
export type McpServer = z.infer<typeof McpServer>;

/** An agent that cannot start because a server its role requires is not connected for its account. */
export const Hold = z.object({
  id: z.string(),
  agentId: z.string(),
  agentName: z.string(),
  server: z.string(),
  account: z.string(),
  /** One sentence for the inbox card. */
  reason: z.string(),
  time: z.string(),
  /** open: the agent waits. connected: released because the server connected. skipped: the user started it without the server. cancelled: the agent was stopped or closed while held. */
  status: z.enum(["open", "connected", "skipped", "cancelled"]),
  /** Local ISO time the hold ended; null while open. */
  resolvedAt: z.string().nullable(),
});
export type Hold = z.infer<typeof Hold>;

/** A registry entry as the editor shows it. A remote server has no command, args, env or secretEnv; a stdio server has no url, header or headerPrefix and `auth` is "none". */
export const McpServerInput = z.object({
  type: z.enum(["http", "sse", "stdio"]),
  url: z.string().nullable(),
  auth: z.enum(["none", "browser", "token"]),
  header: z.string().nullable(),
  headerPrefix: z.string().nullable(),
  command: z.string().nullable(),
  args: z.array(z.string()),
  env: z.record(z.string(), z.string()),
  secretEnv: z.array(z.string()),
});
export type McpServerInput = z.infer<typeof McpServerInput>;

export const McpScope = z.enum(["global", "project"]);
export type McpScope = z.infer<typeof McpScope>;

/** One server of a Claude profile, as the import list shows it. Never carries a value of env or headers. */
export const McpImportServer = z.object({
  name: z.string(),
  kind: z.string(),
  address: z.string(),
  /** Names of the environment variables or the header whose values would go to the Keychain. */
  secretKeys: z.array(z.string()),
  /** The merged registry has the name already. */
  exists: z.boolean(),
  /** Why the entry cannot be imported; null when it can. */
  problem: z.string().nullable(),
});
export type McpImportServer = z.infer<typeof McpImportServer>;

export const NoteScope = z.enum(["shared", "role"]);
export type NoteScope = z.infer<typeof NoteScope>;

/** One read or write of a note. Newest first in `Note.writers` and `Note.readers`, one entry per name. */
export const Access = z.object({
  /** Set only when the agent belongs to the current run. */
  agentId: z.string().nullable(),
  /** Agent name, or "You". */
  name: z.string(),
  time: z.string(),
});
export type Access = z.infer<typeof Access>;

/** A markdown file under .metal/memory/shared or .metal/memory/roles/<role>. */
export const Note = z.object({
  scope: NoteScope,
  /** The role whose memory it is; null for shared notes. */
  role: z.string().nullable(),
  /** Relative to the scope folder (for role scope: to the role's folder). */
  path: z.string(),
  title: z.string(),
  size: z.number().int(),
  updatedAt: z.string(),
  writers: z.array(Access),
  readers: z.array(Access),
  /** Pinned notes are skipped by cleanup. Optional when parsing (absent: false). */
  pinned: z.boolean().optional(),
  /** Set when cleanup suspects the note is out of date. Optional when parsing (absent: false). */
  stale: z.boolean().optional(),
});
export type Note = z.infer<typeof Note>;

/** One stored version of a note. */
export const NoteVersion = z.object({
  time: z.string(),
  /** Set only when the agent belongs to the current run. */
  agentId: z.string().nullable(),
  /** Agent name, "You", or "Someone outside Metal". */
  name: z.string(),
  /** Byte length of `body`, like `Note.size`. */
  size: z.number().int(),
  body: z.string(),
});
export type NoteVersion = z.infer<typeof NoteVersion>;

export const ArtifactKind = z.enum(["plan", "report", "diff", "other"]);
export type ArtifactKind = z.infer<typeof ArtifactKind>;

/** A file agents hand to each other by name: .metal/artifacts/<name>. */
export const Artifact = z.object({
  /** The path relative to .metal/artifacts. */
  name: z.string(),
  kind: ArtifactKind,
  /** Bytes. */
  size: z.number().int(),
  createdAt: z.string(),
  updatedAt: z.string(),
  writers: z.array(Access),
  readers: z.array(Access),
  /** Pinned artifacts are skipped by cleanup. Optional when parsing (absent: false). */
  pinned: z.boolean().optional(),
});
export type Artifact = z.infer<typeof Artifact>;

export const ScreenshotSource = z.enum(["file", "url", "window"]);
export type ScreenshotSource = z.infer<typeof ScreenshotSource>;
export const ScreenshotStatus = z.enum(["pending", "approved", "rejected", "skipped"]);
export type ScreenshotStatus = z.infer<typeof ScreenshotStatus>;
/** A real screenshot of the app, or a Designer mockup. */
export const ScreenshotKind = z.enum(["screenshot", "mockup"]);
export type ScreenshotKind = z.infer<typeof ScreenshotKind>;
export const ScreenshotDecision = z.enum(["approve", "reject"]);
export type ScreenshotDecision = z.infer<typeof ScreenshotDecision>;

/** A marked area of a screenshot, as fractions of the image (0 to 1), with the comment on it. */
export const ScreenshotRegion = z.object({
  x: z.number(),
  y: z.number(),
  w: z.number(),
  h: z.number(),
  text: z.string(),
});
export type ScreenshotRegion = z.infer<typeof ScreenshotRegion>;

/** An image an agent hands over for review. */
export const Screenshot = z.object({
  id: z.string(),
  runId: z.string(),
  agentId: z.string(),
  /** Display name of the agent. */
  agent: z.string(),
  /** The key the agent gives the screen, e.g. "settings/billing". */
  screen: z.string(),
  title: z.string(),
  note: z.string(),
  /** Absolute path of the image file. */
  path: z.string(),
  referencePath: z.string().optional(),
  /** Pixels; 0 when unknown. */
  width: z.number().int(),
  height: z.number().int(),
  source: ScreenshotSource,
  status: ScreenshotStatus,
  /** Empty until decided. */
  verdictNote: z.string(),
  regions: z.array(ScreenshotRegion),
  /** The agent is blocked on this review. */
  waiting: z.boolean(),
  createdAt: z.string(),
  decidedAt: z.string().optional(),
  kind: ScreenshotKind.default("screenshot"),
  /** Absolute path of the mockup's HTML file. */
  htmlPath: z.string().optional(),
  /** Task-board ids the mockup is for. */
  taskIds: z.array(z.number().int()).default([]),
});
export type Screenshot = z.infer<typeof Screenshot>;

export const TrashKind = z.enum(["note", "artifact", "screenshot"]);
export type TrashKind = z.infer<typeof TrashKind>;

/** Points at a note, an artifact or a screenshot. For artifacts `scope` and `role` are null and `path` is the artifact name; for screenshots they are null and `path` is the screenshot id. */
export const ItemRef = z.object({
  kind: TrashKind,
  scope: NoteScope.nullable(),
  role: z.string().nullable(),
  path: z.string(),
});
export type ItemRef = z.infer<typeof ItemRef>;

/** A note or artifact in the trash. */
export const TrashItem = z.object({
  id: z.string(),
  kind: TrashKind,
  scope: NoteScope.nullable(),
  role: z.string().nullable(),
  path: z.string(),
  /** Bytes. */
  size: z.number().int(),
  deletedAt: z.string(),
  /** Who trashed it: an agent name, "You" or "Cleanup". */
  by: z.string(),
  reason: z.string(),
  /** The cleanup that trashed it; null otherwise. */
  cleanupId: z.string().nullable(),
});
export type TrashItem = z.infer<typeof TrashItem>;

export const CleanupTarget = z.enum(["shared", "role", "artifacts", "all"]);
export type CleanupTarget = z.infer<typeof CleanupTarget>;
export const CleanupMode = z.enum(["clean", "optimize"]);
export type CleanupMode = z.infer<typeof CleanupMode>;
export const CleanupTrigger = z.enum(["manual", "auto"]);
export type CleanupTrigger = z.infer<typeof CleanupTrigger>;

/** The result of `cleanup.run`. `id` is null when nothing was done. */
export const CleanupResult = z.object({
  id: z.string().nullable(),
  trashed: z.number().int(),
  changed: z.number().int(),
  savedChars: z.number().int(),
});
export type CleanupResult = z.infer<typeof CleanupResult>;

export const TaskStatus = z.enum(["todo", "doing", "blocked", "done"]);
export type TaskStatus = z.infer<typeof TaskStatus>;
/** Where a task stands on its design review. */
export const TaskDesign = z.enum(["none", "required", "approved", "skipped"]);
export type TaskDesign = z.infer<typeof TaskDesign>;

/** A card of the project's task board. Kept across runs. */
export const Task = z.object({
  id: z.number().int(),
  title: z.string(),
  detail: z.string().nullable(),
  status: TaskStatus,
  /** Null when there is no owner, the owner is the user, or the owner is from an earlier run. */
  ownerId: z.string().nullable(),
  /** The owner's name ("You" for the user); stays when the owner is from an earlier run. */
  owner: z.string().nullable(),
  createdBy: z.string(),
  note: z.string().nullable(),
  createdAt: z.string(),
  updatedAt: z.string(),
  /** Ids of tasks that must be done first. */
  needs: z.array(z.number().int()).default([]),
  /** Files the task is expected to touch. */
  files: z.array(z.string()).default([]),
  tier: Tier.nullable().optional(),
  design: TaskDesign.default("none"),
  needsDesign: z.boolean().default(false),
});
export type Task = z.infer<typeof Task>;

/**
 * active: its agent is open. dirty: closed with uncommitted changes. unmerged: closed, clean, with commits that are neither in the base nor pushed.
 * removed: its folder was removed to save disk (clean, and its work is merged or pushed); the branch and the row are kept, and reopening the agent makes the folder again.
 */
export const WorktreeState = z.enum(["active", "dirty", "unmerged", "removed"]);
export type WorktreeState = z.infer<typeof WorktreeState>;

export const Worktree = z.object({
  branch: z.string(),
  path: z.string(),
  /** The branch checked out in the project when the worktree was made (the short commit id when HEAD was detached). */
  base: z.string(),
  /** Null for a worktree of an earlier run. */
  agentId: z.string().nullable(),
  agent: z.string(),
  state: WorktreeState,
  /** Commits on the branch that are not in the base. */
  ahead: z.number().int(),
  dirty: z.boolean(),
  /** Net change of the branch against where it left its base, committed and uncommitted (see LinesFigure). Always sent; optional when parsing (default 0). */
  files: z.number().int().optional(),
  added: z.number().int().optional(),
  removed: z.number().int().optional(),
  /** The commits that are not in the base, newest first, at most 10 (`ahead` counts all). Always sent; optional when parsing (default empty). */
  unmergedCommits: z.array(z.object({ hash: z.string(), short: z.string(), subject: z.string() })).optional(),
  /** The project's HEAD commit the worktree was created at; lines are counted from it. Left out for a worktree made before it was recorded. */
  forkSha: z.string().nullable().optional(),
  /** The lines figure may be off (see LinesFigure.stale). Sent only when true. */
  stale: z.boolean().optional(),
  /** What the folder takes on disk, measured in the background (at most every 5 minutes, and after its agent closed). Left out until the first measure, and for a removed worktree. */
  sizeBytes: z.number().int().nullable().optional(),
  /** Local time when the folder was removed. Only for state `removed`. */
  removedAt: z.string().nullable().optional(),
  /** The commit the worktree was at when its folder was removed. Only for state `removed`. */
  headSha: z.string().nullable().optional(),
  /** For an agent worktree: the feature branch it merges into. */
  parent: z.string().nullable().optional(),
  kind: WorktreeKind.optional(),
  /** How the branch went into its parent. */
  integrated: Integrated.nullable().optional(),
});
export type Worktree = z.infer<typeof Worktree>;

/** Free space on the volume that holds the worktrees. `low` (free space below `thresholdBytes`) holds new worktrees back; the app shows a warning. */
export const DiskState = z.object({
  freeBytes: z.number().int(),
  thresholdBytes: z.number().int(),
  low: z.boolean(),
  /** What the listed worktrees take together (the sizes measured so far). */
  worktreesBytes: z.number().int(),
});
export type DiskState = z.infer<typeof DiskState>;

/** How the last run of the project's worktree setup command went. */
export const WorktreeSetupResult = z.object({
  branch: z.string(),
  agent: z.string(),
  ok: z.boolean(),
  timedOut: z.boolean(),
  /** Null when the command was killed (a timeout). */
  exitCode: z.number().int().nullable(),
  /** The last ~4 kB of its output. */
  output: z.string(),
  seconds: z.number(),
  /** Local time when it ended. */
  at: z.string(),
});
export type WorktreeSetupResult = z.infer<typeof WorktreeSetupResult>;

/**
 * The project's worktree setup (`[worktree] setup` in `.metal/project.toml`): the command, whether the user approved exactly this command for
 * this project, and how its last run went (null: it has not run since the sidecar started). Without a command nothing is shown.
 */
export const WorktreeSetup = z.object({
  command: z.string().nullable(),
  approved: z.boolean(),
  lastResult: WorktreeSetupResult.nullable(),
});
export type WorktreeSetup = z.infer<typeof WorktreeSetup>;

export const WorkflowSource = z.enum(["project", "global"]);
export type WorkflowSource = z.infer<typeof WorkflowSource>;

export const WorkflowStepKind = z.enum(["agent", "gate", "workflow"]);

/** One step of a workflow file, with defaults filled in. */
export const WorkflowStepDef = z.object({
  id: z.string(),
  /** The id when the file gives none. */
  title: z.string(),
  kind: WorkflowStepKind,
  /** Null for a gate. */
  role: z.string().nullable(),
  /** The task of an agent step; for a gate the text shown to the user ("" when none). */
  prompt: z.string(),
  needs: z.array(z.string()),
  /** Step whose agent's worktree this step's agent works in; null when none. */
  inWorktreeOf: z.string().nullable(),
  /** Id of the step whose reported items this step runs once for; null when none. Always sent; optional when parsing. */
  forEach: z.string().nullable().optional(),
  /** Name of the workflow a `workflow` step runs as a child run; null for any other kind. Always sent; optional when parsing. */
  workflow: z.string().nullable().optional(),
});
export type WorkflowStepDef = z.infer<typeof WorkflowStepDef>;

/** A workflow file an agent wrote and the user has not accepted yet. */
export const WorkflowReview = z.object({
  /** Display name of the agent that wrote the file. */
  by: z.string(),
  agentId: z.string(),
  time: z.string(),
  /** True when the agent made the file; false when it replaced one the user had accepted. */
  isNew: z.boolean(),
});
export type WorkflowReview = z.infer<typeof WorkflowReview>;

/** A file of the workflow library. An invalid file is listed with `steps: []` and `error` set to one line. */
export const Workflow = z.object({
  name: z.string(),
  source: WorkflowSource,
  description: z.string(),
  steps: z.array(WorkflowStepDef),
  error: z.string().nullable(),
  /** Set while the project file is the text an agent wrote and the user has not accepted. Always sent; optional when parsing. */
  review: WorkflowReview.nullable().optional(),
  /** The version of the file in effect (the same kind of string as a note's `updatedAt`); null when it cannot be read. Always sent; optional when parsing. */
  updatedAt: z.string().nullable().optional(),
  /** The file as shown: `.metal/workflows/x.yaml` for a project file, `~/...` otherwise. Always sent; optional when parsing. */
  path: z.string().optional(),
  /** Which folders hold a file of this name, lowest first. Always sent; optional when parsing. */
  layers: z.array(WorkflowSource).optional(),
});
export type Workflow = z.infer<typeof Workflow>;

/** A workflow as the editor sends it for `workflow.write`: everything in the file except the name. */
export const WorkflowInput = z.object({ description: z.string(), steps: z.array(WorkflowStepDef) });
export type WorkflowInput = z.infer<typeof WorkflowInput>;

/** pending: waiting for its needs. running: its agent was started (it may still be queued). gate: waiting for the user. skipped: a step it needs did not finish. */
export const WorkflowStepStatus = z.enum(["pending", "running", "gate", "done", "failed", "skipped", "stopped"]);
export type WorkflowStepStatus = z.infer<typeof WorkflowStepStatus>;

/** interrupted: the run was running when the sidecar ended; nothing of it is live. It can be resumed or stopped. Its steps stay as they were stored. */
export const WorkflowRunStatus = z.enum(["running", "interrupted", "done", "failed", "stopped"]);
export type WorkflowRunStatus = z.infer<typeof WorkflowRunStatus>;

/** pending: its agent is not made yet. running: its agent exists (it may still be queued). */
export const WorkflowItemStatus = z.enum(["pending", "running", "done", "failed", "stopped"]);
export type WorkflowItemStatus = z.infer<typeof WorkflowItemStatus>;

/** One item of a for_each step, with the agent that handles it. */
export const WorkflowItem = z.object({
  /** Counts from 1. */
  index: z.number().int(),
  text: z.string(),
  status: WorkflowItemStatus,
  agentId: z.string().nullable(),
  /** The child run of an item of a `workflow` step; null for an item of an agent step. Always sent; optional when parsing. */
  runId: z.string().nullable().optional(),
  /** What the item's agent (or child run) reported, cut to 2000 characters. */
  result: z.string().nullable(),
  note: z.string().nullable(),
});
export type WorkflowItem = z.infer<typeof WorkflowItem>;

export const WorkflowRunStep = WorkflowStepDef.extend({
  /** The items of a for_each step once it has started; null for any other step and for one that was skipped. Always sent; optional when parsing. */
  items: z.array(WorkflowItem).nullable().optional(),
  status: WorkflowStepStatus,
  /** Agents started for the step (ids of the sidecar process that ran it). */
  agentIds: z.array(z.string()),
  /** The child runs of a `workflow` step (one per item for a for_each step); empty for any other step. Always sent; optional when parsing. */
  childRunIds: z.array(z.string()).optional(),
  startedAt: z.string().nullable(),
  endedAt: z.string().nullable(),
  /** What the step's agent reported, cut to 2000 characters. */
  result: z.string().nullable(),
  /** Why the step failed, was rejected or skipped; "Approved by you" for an approved gate. */
  note: z.string().nullable(),
  /** The user paused the step: it does not start while set. Always sent; optional when parsing (default false). */
  paused: z.boolean().optional(),
});
export type WorkflowRunStep = z.infer<typeof WorkflowRunStep>;

/** A step as the user fills it in for `workflow.edit`. A null `id` on add becomes a slug of the title; `id` is ignored for update. */
export const WorkflowEditStep = z.object({
  id: z.string().nullish(),
  title: z.string(),
  kind: WorkflowStepKind,
  role: z.string().nullable(),
  prompt: z.string(),
  needs: z.array(z.string()),
  inWorktreeOf: z.string().nullish(),
  forEach: z.string().nullish(),
  /** The workflow a `workflow` step runs; absent is null. */
  workflow: z.string().nullish(),
});
export type WorkflowEditStep = z.infer<typeof WorkflowEditStep>;

export const WorkflowEdit = z.discriminatedUnion("op", [
  z.object({ op: z.literal("add"), step: WorkflowEditStep }),
  z.object({ op: z.literal("update"), stepId: z.string(), step: WorkflowEditStep }),
  z.object({ op: z.literal("gate_before"), stepId: z.string() }),
  z.object({ op: z.literal("remove"), stepId: z.string() }),
]);
export type WorkflowEdit = z.infer<typeof WorkflowEdit>;

export const WorkflowChange = z.object({ time: z.string(), text: z.string() });
export type WorkflowChange = z.infer<typeof WorkflowChange>;

/** One run of a workflow. It holds a copy of the steps made at its start. */
export const WorkflowRun = z.object({
  /** "w" and the number. */
  id: z.string(),
  /** Counts per project, across restarts. */
  number: z.number().int(),
  name: z.string(),
  status: WorkflowRunStatus,
  input: z.string(),
  /** The user (agentId null, name "You") or the agent that called workflow_run. */
  startedBy: z.object({ agentId: z.string().nullable(), name: z.string() }),
  /** The agent the step agents are children of. */
  parentAgentId: z.string(),
  /** For a child run: the run, step and (for a for_each step) item number that started it; null for a top-level run. Always sent; optional when parsing. */
  parentRunId: z.string().nullable().optional(),
  parentStepId: z.string().nullable().optional(),
  parentItem: z.number().int().nullable().optional(),
  startedAt: z.string(),
  endedAt: z.string().nullable(),
  note: z.string().nullable(),
  steps: z.array(WorkflowRunStep),
  /** The run's log, oldest first, at most 100 lines. */
  changes: z.array(WorkflowChange),
  /** The user paused the run: no step starts and no gate opens while set; the status stays `running`. Always sent; optional when parsing (default false). */
  paused: z.boolean().optional(),
});
export type WorkflowRun = z.infer<typeof WorkflowRun>;

// ---- usage, lines and git summary (round 3, batch 1) -------------------------------

/** Tokens and an estimate of their cost at per-token API prices. `costUsd` is null when nothing of it is priced. */
export const UsageTotals = z.object({
  input: z.number().int(),
  output: z.number().int(),
  cacheRead: z.number().int(),
  cacheWrite: z.number().int(),
  costUsd: z.number().nullable(),
  /** Tokens (all four kinds) of models that have no price. `costUsd` is a lower bound when this is above 0. */
  unpricedTokens: z.number().int(),
  turns: z.number().int(),
});
export type UsageTotals = z.infer<typeof UsageTotals>;

export const LimitShare = z.object({ account: z.string(), window: z.enum(["session", "weekly_all"]), percent: z.number() });
export type LimitShare = z.infer<typeof LimitShare>;

export const LinesSource = z.enum(["git", "edits", "mixed"]);
export type LinesSource = z.infer<typeof LinesSource>;

/** `stale` (false when left out): the figure is the last one that could be measured, or an estimate (an old worktree, a merge of foreign work). */
export const LinesFigure = z.object({ added: z.number().int(), removed: z.number().int(), files: z.number().int(), commits: z.number().int(), source: LinesSource, stale: z.boolean().optional() });
export type LinesFigure = z.infer<typeof LinesFigure>;

const Keyed = z.object({ key: z.string(), totals: UsageTotals });

export const UsageLive = z.object({
  asOf: z.string(),
  run: z.object({ id: z.string(), number: z.number().int(), startedAt: z.string().nullable(), totals: UsageTotals }),
  agents: z.array(z.object({ agentId: z.string(), totals: UsageTotals, live: z.boolean(), limitShare: LimitShare.nullable() })),
  byRole: z.array(Keyed),
  byModel: z.array(Keyed),
  byAccount: z.array(Keyed),
  workflows: z.array(z.object({ runId: z.string(), totals: UsageTotals, lines: LinesFigure.nullable() })),
  perMinute: z.array(z.object({ minute: z.string(), tokens: z.number().int() })),
});
export type UsageLive = z.infer<typeof UsageLive>;

export const UsageBucket = z.enum(["day", "week", "month"]);
export const UsageScope = z.enum(["project", "all"]);
export const LimitKind = z.enum(["session", "weekly_all"]);
const DateString = z.string().regex(/^\d{4}-\d{2}-\d{2}$/);

export const UsageReportParams = z.object({
  from: DateString,
  to: DateString,
  bucket: UsageBucket,
  scope: UsageScope,
  account: z.string().nullable(),
  stack: z.enum(["account", "role", "model"]),
  breakdown: z.enum(["role", "account", "model", "workflow", "project"]),
  limitKind: LimitKind,
  limitHours: z.number().int(),
});
export type UsageReportParams = z.infer<typeof UsageReportParams>;

export const UsageReport = z.object({
  from: z.string(),
  to: z.string(),
  bucket: UsageBucket,
  scope: UsageScope,
  account: z.string().nullable(),
  totals: UsageTotals,
  series: z.array(UsageTotals.extend({ start: z.string(), key: z.string() })),
  limitSeries: z.array(
    z.object({ account: z.string(), window: z.string(), pauseAtPercent: z.number(), points: z.array(z.object({ time: z.string(), percent: z.number() })) }),
  ),
  breakdown: z.array(z.object({ key: z.string(), label: z.string(), totals: UsageTotals })),
  largestRuns: z.array(
    z.object({
      project: z.string(),
      projectName: z.string(),
      runId: z.string(),
      number: z.number().int(),
      title: z.string().nullable(),
      startedAt: z.string().nullable(),
      live: z.boolean(),
      totals: UsageTotals,
    }),
  ),
  largestAgents: z.array(
    z.object({ project: z.string(), projectName: z.string(), runId: z.string(), agentId: z.string(), name: z.string(), role: z.string(), totals: UsageTotals }),
  ),
  pauses: z.array(z.object({ account: z.string(), window: z.string(), startedAt: z.string(), endedAt: z.string().nullable(), reason: z.string() })),
  pauseCount: z.number().int(),
  projects: z.array(z.object({ path: z.string(), name: z.string() })),
  accounts: z.array(z.string()),
});
export type UsageReport = z.infer<typeof UsageReport>;

export const UsageExportParams = z.object({
  from: DateString,
  to: DateString,
  scope: UsageScope,
  account: z.string().nullable(),
  granularity: z.enum(["day", "turn"]),
  path: z.string(),
  overwrite: z.boolean(),
});
export type UsageExportParams = z.infer<typeof UsageExportParams>;

export const UsagePrices = z.object({
  files: z.array(z.object({ layer: z.enum(["builtin", "global", "project"]), path: z.string(), exists: z.boolean() })),
  models: z.array(
    z.object({ model: z.string(), input: z.number(), output: z.number(), cacheRead: z.number(), cacheWrite5m: z.number(), cacheWrite1h: z.number(), layer: z.string(), tokensSeen: z.number().int() }),
  ),
  aliases: z.array(z.object({ alias: z.string(), model: z.string() })),
  webSearchPer1k: z.number(),
  unpriced: z.array(z.object({ model: z.string(), tokens: z.number().int(), sdkCostUsd: z.number().nullable() })),
});
export type UsagePrices = z.infer<typeof UsagePrices>;

export const LinesLive = z.object({
  asOf: z.string(),
  /** The agents' unique net lines. `stale` is true when any figure that went into it is. The user's commits are not part of it. */
  run: z.object({ added: z.number().int(), removed: z.number().int(), files: z.number().int(), commits: z.number().int(), branches: z.number().int(), source: LinesSource, stale: z.boolean().optional() }),
  agents: z.array(z.object({ agentId: z.string(), branch: z.string().nullable(), figure: LinesFigure })),
  branches: z.array(z.object({ branch: z.string(), agentId: z.string().nullable(), agentName: z.string(), base: z.string(), figure: LinesFigure })),
  projectFolder: z.object({ branch: z.string().nullable(), figure: LinesFigure }),
  /** The user's own commits of the last 30 days, a figure of their own (never part of `run`, `agents` or `branches`). */
  user: LinesFigure.optional(),
});
export type LinesLive = z.infer<typeof LinesLive>;

export const LinesReportParams = z.object({ from: DateString, to: DateString, bucket: UsageBucket, scope: UsageScope, groupBy: z.enum(["role", "agent", "project"]) });
export type LinesReportParams = z.infer<typeof LinesReportParams>;

export const LinesReport = z.object({
  from: z.string(),
  to: z.string(),
  bucket: UsageBucket,
  scope: UsageScope,
  totals: z.object({ added: z.number().int(), removed: z.number().int(), commits: z.number().int() }),
  buckets: z.array(z.object({ start: z.string(), added: z.number().int(), removed: z.number().int(), commits: z.number().int() })),
  groups: z.array(z.object({ key: z.string(), label: z.string(), added: z.number().int(), removed: z.number().int(), commits: z.number().int() })),
  runs: z.array(
    z.object({
      project: z.string(),
      projectName: z.string(),
      runId: z.string(),
      number: z.number().int(),
      title: z.string().nullable(),
      startedAt: z.string().nullable(),
      commits: z.number().int(),
      added: z.number().int(),
      removed: z.number().int(),
      merged: z.number().int().nullable(),
      stale: z.boolean().optional(),
    }),
  ),
  projects: z.array(z.object({ path: z.string(), name: z.string() })),
});
export type LinesReport = z.infer<typeof LinesReport>;

/** The project folder's git state. `repo` false: `reason` is the sentence for the empty state. */
export const GitSummary = z.object({
  repo: z.boolean(),
  reason: z.string().nullable(),
  /** Null when detached or without a repository. */
  branch: z.string().nullable(),
  detached: z.boolean(),
  /** Short hash; null in an empty repository. */
  head: z.string().nullable(),
  upstream: z.string().nullable(),
  ahead: z.number().int(),
  behind: z.number().int(),
  remote: z.string().nullable(),
  /** Changed tracked files in the project folder. */
  dirty: z.number().int(),
  staged: z.number().int(),
  operation: z.enum(["merge", "rebase", "cherry-pick", "revert"]).nullable(),
  /** Local time of the last fetch (FETCH_HEAD). */
  fetchedAt: z.string().nullable(),
  ghInstalled: z.boolean(),
});
export type GitSummary = z.infer<typeof GitSummary>;

// ---- git: status, diff, stage, commit, discard, log, branches, remote (round 3, batch 2) -------

export const GitOperation = z.enum(["merge", "rebase", "cherry-pick", "revert"]);

/** One changed file. `index` and `worktree` are porcelain letters (M A D R C T U), "" for none; "?" only in `worktree`, with `index` "". */
export const GitFile = z.object({
  path: z.string(),
  oldPath: z.string().nullable(),
  index: z.string(),
  worktree: z.string(),
  added: z.number().int(),
  removed: z.number().int(),
  binary: z.boolean(),
  /** Names of shared-checkout agents whose counted edits touched the file this run (project folder only). */
  agents: z.array(z.string()),
});
export type GitFile = z.infer<typeof GitFile>;

export const GitStatus = z.object({
  /** The target of the request: null is the project folder, else the worktree branch. */
  branch: z.string().nullable(),
  repo: z.boolean(),
  reason: z.string().nullable(),
  /** The branch checked out there; null when detached. */
  current: z.string().nullable(),
  detached: z.boolean(),
  head: z.string().nullable(),
  upstream: z.string().nullable(),
  ahead: z.number().int(),
  behind: z.number().int(),
  /** Worktrees only. */
  base: z.string().nullable(),
  aheadOfBase: z.number().int(),
  operation: GitOperation.nullable(),
  /** Sorted by path, at most 2000. */
  files: z.array(GitFile),
  totalFiles: z.number().int(),
  truncated: z.boolean(),
  /** Open agents whose folder is this target. */
  workingAgents: z.array(z.object({ agentId: z.string(), name: z.string() })),
  canWrite: z.boolean(),
  writeBlockedReason: z.string().nullable(),
});
export type GitStatus = z.infer<typeof GitStatus>;

export const GitHunkLine = z.object({
  kind: z.enum(["context", "add", "del", "noeol"]),
  old: z.number().int().nullable(),
  new: z.number().int().nullable(),
  text: z.string(),
});
export const GitHunk = z.object({
  index: z.number().int(),
  header: z.string(),
  oldStart: z.number().int(),
  oldLines: z.number().int(),
  newStart: z.number().int(),
  newLines: z.number().int(),
  section: z.string(),
  lines: z.array(GitHunkLine),
});
export type GitHunk = z.infer<typeof GitHunk>;

export const GitDiffSide = z.enum(["unstaged", "staged", "commit"]);
export const GitDiff = z.object({
  branch: z.string().nullable(),
  path: z.string(),
  oldPath: z.string().nullable(),
  side: GitDiffSide,
  commit: z.string().nullable(),
  binary: z.boolean(),
  added: z.number().int(),
  removed: z.number().int(),
  truncated: z.boolean(),
  tooLarge: z.boolean(),
  /** 12 hex characters of the sha1 of the raw diff text: the `diffHash` of hunk requests. */
  hash: z.string(),
  notice: z.string().nullable(),
  hunks: z.array(GitHunk),
});
export type GitDiff = z.infer<typeof GitDiff>;

/** What a stage, unstage or discard acts on. `hunk` null is the whole file; `diffHash` is required when `hunk` is set. */
export const GitItem = z.object({ path: z.string(), hunk: z.number().int().nullable(), diffHash: z.string().nullable() });
export type GitItem = z.infer<typeof GitItem>;

export const GitCommit = z.object({
  hash: z.string(),
  short: z.string(),
  subject: z.string(),
  author: z.string(),
  authorKind: z.enum(["agent", "user"]),
  agentId: z.string().nullable(),
  agentName: z.string().nullable(),
  runId: z.string().nullable(),
  time: z.string(),
  added: z.number().int(),
  removed: z.number().int(),
  files: z.number().int(),
  merge: z.boolean(),
});
export type GitCommit = z.infer<typeof GitCommit>;

export const GitBranch = z.object({
  name: z.string(),
  current: z.boolean(),
  upstream: z.string().nullable(),
  ahead: z.number().int(),
  behind: z.number().int(),
  /** Agent branches only. */
  aheadOfBase: z.number().int().nullable(),
  base: z.string().nullable(),
  agentId: z.string().nullable(),
  agentName: z.string().nullable(),
  worktreePath: z.string().nullable(),
  inUse: z.boolean(),
  lastCommit: z.object({ short: z.string(), subject: z.string(), time: z.string() }),
  lines: z.object({ added: z.number().int(), removed: z.number().int() }).nullable(),
});
export type GitBranch = z.infer<typeof GitBranch>;

export const GitShow = z.object({ commit: GitCommit, body: z.string(), files: z.array(GitFile), truncated: z.boolean() });
export type GitShow = z.infer<typeof GitShow>;
export const GitCommitResult = z.object({ commit: GitCommit, status: GitStatus });
export type GitCommitResult = z.infer<typeof GitCommitResult>;
/** `lost` lists what was thrown away (an untracked file's `added` is its line count, `removed` 0); `failed` what could not be. */
export const GitDiscardResult = z.object({
  discarded: z.number().int(),
  failed: z.array(z.object({ path: z.string(), error: z.string() })),
  lost: z.array(z.object({ path: z.string(), added: z.number().int(), removed: z.number().int() })),
  status: GitStatus,
});
export type GitDiscardResult = z.infer<typeof GitDiscardResult>;
export const GitLog = z.object({ ref: z.string(), head: z.string(), base: z.string().nullable(), commits: z.array(GitCommit), nextCursor: z.string().nullable() });
export type GitLog = z.infer<typeof GitLog>;
export const GitBranches = z.object({ current: z.string().nullable(), detached: z.boolean(), remotes: z.array(z.string()), branches: z.array(GitBranch), truncated: z.boolean() });
export type GitBranches = z.infer<typeof GitBranches>;
export const GitSummaryResult = z.object({ summary: GitSummary });
export const GitPullResult = z.object({ outcome: z.enum(["up_to_date", "fast_forward"]), commits: z.number().int(), summary: GitSummary });
export type GitPullResult = z.infer<typeof GitPullResult>;
export const GitPushResult = z.object({ pushed: z.number().int(), upstream: z.string(), setUpstream: z.boolean(), summary: GitSummary });
export type GitPushResult = z.infer<typeof GitPushResult>;
export const GitPrResult = z.object({ url: z.string(), existed: z.boolean(), pushed: z.boolean() });
export type GitPrResult = z.infer<typeof GitPrResult>;

/** A message waiting for an agent (sent while it was busy): editable, removable or sendable at once until it is delivered. */
export const QueuedMessage = z.object({
  id: z.string(),
  text: z.string(),
  attachments: z.array(Attachment),
  /** Local time (see localTime) when the message was queued. */
  time: z.string(),
});
export type QueuedMessage = z.infer<typeof QueuedMessage>;

/** One agent's waiting messages, oldest first. */
export const AgentQueue = z.object({ agentId: z.string(), items: z.array(QueuedMessage) });
export type AgentQueue = z.infer<typeof AgentQueue>;

/** A task an agent started in the background (a shell command or a sub-agent run) that is still running. */
export const BackgroundTask = z.object({
  agentId: z.string(),
  taskId: z.string(),
  description: z.string(),
  /** For example "local_bash" or "local_agent"; null when the SDK gave none. */
  taskType: z.string().nullable(),
  /** Local time (see localTime) when the task started. */
  startedAt: z.string(),
});
export type BackgroundTask = z.infer<typeof BackgroundTask>;

/** The answer to `agent.toolDetail`. */
export const ToolDetail = z.object({
  tool: z.string(),
  /** The call's input, pretty-printed JSON. */
  input: z.string(),
  /** The call's output; null while the call is still running. */
  result: z.string().nullable(),
  isError: z.boolean(),
  /** The result was cut because it was too long. */
  truncated: z.boolean(),
});
export type ToolDetail = z.infer<typeof ToolDetail>;

export const Snapshot = z.object({
  project: z.string().nullable(),
  defaultAccount: z.string().nullable(),
  agents: z.array(AgentInfo),
  approvals: z.array(Approval),
  questions: z.array(Question),
  accounts: z.array(AccountState),
  roles: z.array(RoleSummary),
  roleOptions: RoleOptions,
  /** Role files that could not be loaded. */
  roleErrors: z.array(RoleError),
  limits: Limits,
  limitLayers: LimitLayers,
  notifications: Notifications,
  /** Absent from a sidecar that predates the cleanup switches; counts as all on. */
  cleanupSettings: CleanupSettings.default({ auto: true, optimize: true, notify: true }),
  messages: z.array(Message),
  mcp: z.array(McpServer),
  /** Open holds only; a released hold disappears. */
  holds: z.array(Hold),
  notes: z.array(Note),
  /** The trash. Optional when parsing (absent: empty). */
  trash: z.array(TrashItem).optional(),
  tasks: z.array(Task),
  worktrees: z.array(Worktree),
  /** Free space on the volume of the worktrees. Optional when parsing. */
  disk: DiskState.nullable().optional(),
  /** The worktree setup command of the project and its approval. Optional when parsing (absent: no command). */
  worktreeSetup: WorktreeSetup.optional(),
  artifacts: z.array(Artifact),
  screenshots: z.array(Screenshot).default([]),
  /** The workflow library, sorted by name. */
  workflows: z.array(Workflow),
  /** The 20 newest runs of the project, newest first. */
  workflowRuns: z.array(WorkflowRun),
  /** Always 0 since asks stopped waiting: nothing is refused for a wait cycle. Kept for the wire. */
  waitCyclesRefused: z.number().int(),
  /** Always sent once a project is open; optional when parsing. */
  usage: UsageLive.optional(),
  lines: LinesLive.optional(),
  git: GitSummary.optional(),
  /** Messages waiting for their agent, per agent; agents with none are left out. Optional when parsing (default []). */
  queues: z.array(AgentQueue).default([]),
  /** Background tasks still running in the current run. Optional when parsing (default []). */
  backgroundTasks: z.array(BackgroundTask).default([]),
});
export type Snapshot = z.infer<typeof Snapshot>;

// ---- search (round 3, batch 3) -------------------------------------------------

export const SearchKind = z.enum(["activity", "message", "note", "artifact"]);
export type SearchKind = z.infer<typeof SearchKind>;

export const SearchParams = z.object({
  query: z.string(),
  kinds: z.array(SearchKind),
  /** Total hits, at most 50 (more is cut to 50); each kind gets at most ceil(limit / kinds). */
  limit: z.number().int(),
  /** Chosen by the app and echoed back; a newer id stops an older scan. */
  searchId: z.number().int(),
});
export type SearchParams = z.infer<typeof SearchParams>;

export const SearchHit = z.object({
  kind: SearchKind,
  /** Activity: the agent whose transcript it is; message: the sender; note and artifact: the last writer when in this run. */
  agentId: z.string().nullable(),
  /** Also set for a writer from an earlier run and for "You". */
  agentName: z.string().nullable(),
  /** Activity: AgentEvent.seq; message: Message.seq (as the app sees it; null for a message the app does not hold). */
  seq: z.number().int().nullable(),
  /** Local time of the line, or of the file's last change. */
  time: z.string().nullable(),
  title: z.string(),
  /** At most 160 characters around the first match, "…" at a cut end. */
  snippet: z.string(),
  /** Occurrences in the item: 1 for a line, the body count for a note or artifact. */
  count: z.number().int(),
  scope: z.enum(["shared", "role"]).nullable(),
  role: z.string().nullable(),
  /** Notes: Note.path; artifacts: Artifact.name. */
  path: z.string().nullable(),
});
export type SearchHit = z.infer<typeof SearchHit>;

export const SearchResult = z.object({
  query: z.string(),
  searchId: z.number().int(),
  tookMs: z.number().int(),
  /** The 250 ms budget or a newer search stopped the scan. */
  partial: z.boolean(),
  /** More hits existed than `limit` allows. */
  truncated: z.boolean(),
  hits: z.array(SearchHit),
});
export type SearchResult = z.infer<typeof SearchResult>;

/** The answer to `session.new`: the run that is current now, the agents it stopped (children first) and the workflow runs that stopped with them. */
export const SessionReset = z.object({ run: z.string(), agents: z.array(z.string()), workflowRuns: z.array(z.string()) });
export type SessionReset = z.infer<typeof SessionReset>;

// ---- requests ---------------------------------------------------------------

const req =<M extends string, P extends z.ZodType>(method: M, params: P) =>
  z.object({ id: z.number().int(), method: z.literal(method), params });

export const Request = z.discriminatedUnion("method", [
  req("hello", z.object({})),
  req("project.open", z.object({ path: z.string() })),
  req("snapshot", z.object({})),
  /**
   * Sends a message to Master (creating or resuming it). `attachments` are absolute paths of image files (default none). `now: true`
   * interrupts the running turn and delivers at once; otherwise a message sent during a turn is queued (`agent.queue`). Result: the Master's AgentInfo.
   */
  req("master.send", z.object({ text: z.string().min(1), attachments: z.array(z.string()).default([]), now: z.boolean().default(false) })),
  /**
   * "New session". Stops Master (open or interrupted) and every agent of the current run that is open, children before parents,
   * with what waits on them: approvals are cancelled, questions end, held spawns are dropped and the workflow runs they started
   * are stopped (which closes their gates). Then, when the run has any agent, a new run starts: its usage and lines figures
   * start at zero (a `usage.updated` and a `lines.updated` go out at once) and the next `master.send` creates a new Master in it.
   * Tasks, notes, artifacts, worktrees and git state are not touched. Nothing open is not an error. Result: `SessionReset`.
   * Errors only while Master is still being created.
   */
  req("session.new", z.object({})),
  /** Sends a message to an agent; `attachments` and `now` as for `master.send`. Result: null. */
  req("agent.send", z.object({ agentId: z.string(), text: z.string().min(1), attachments: z.array(z.string()).default([]), now: z.boolean().default(false) })),
  /** The full input and output of one tool call of an agent's transcript, found by `AgentEvent.callId`. Result: ToolDetail. Errors for an unknown call. */
  req("agent.toolDetail", z.object({ agentId: z.string(), callId: z.string() })),
  /** Changes the text of a queued message. Result: {}. Errors if the item is no longer queued (it was delivered or removed). */
  req("queue.edit", z.object({ agentId: z.string(), id: z.string(), text: z.string().min(1) })),
  /** Removes a queued message. Result: {}. Errors if the item is no longer queued. */
  req("queue.remove", z.object({ agentId: z.string(), id: z.string() })),
  /** Interrupts the agent's running turn and delivers this queued message at once. Result: {}. Errors if the item is no longer queued. */
  req("queue.sendNow", z.object({ agentId: z.string(), id: z.string() })),
  /** Stops a background task. `notify: true` also tells the agent the user stopped it. Result: {}. Errors for an unknown or finished task. */
  req("background.stop", z.object({ agentId: z.string(), taskId: z.string(), notify: z.boolean() })),
  /** Closes the agent's session and resumes the same conversation with the role's current settings. Result: {}. */
  req("agent.restart", z.object({ agentId: z.string() })),
  req("agent.events", z.object({ agentId: z.string() })),
  req("agent.interrupt", z.object({ agentId: z.string() })),
  req("agent.stop", z.object({ agentId: z.string() })),
  /** Pauses a running, waiting-for-approval, queued, held or starting agent: no slot, no turn; messages to it are kept. Errors for any other state. Result: null. */
  req("agent.pause", z.object({ agentId: z.string() })),
  /** Resumes a paused agent: it queues for a slot like any start, then gets one message with what was kept. Result: null. */
  req("agent.resume", z.object({ agentId: z.string() })),
  req("approval.resolve", z.object({ approvalId: z.string(), decision: ApprovalDecision })),
  req("question.answer", z.object({ questionId: z.string(), text: z.string().min(1) })),
  req("account.resume", z.object({ account: z.string() })),
  req(
    "limits.set",
    z.object({
      scope: z.enum(["global", "project"]),
      key: LimitKey,
      /** Required (non-null) only for maxConcurrentByAccount. */
      account: z.string().nullable(),
      /** Null removes the key from that file, so the lower layer shows through. */
      value: z.number().nullable(),
    }),
  ),
  /** Switches one Mac notification on or off in settings.toml. Result: `{}`; the new state arrives as `notifications.updated`. */
  req("notifications.set", z.object({ key: NotificationKey, value: z.boolean() })),
  /** Switches one automatic-cleanup setting in settings.toml. Result: `{}`; the new state arrives as `cleanup.settings_updated`. */
  req("cleanup.settings_set", z.object({ key: CleanupSettingKey, value: z.boolean() })),
  // The four below answer at once (null, or the sign-in address); results arrive as `mcp.updated`.
  /** Re-reads the registry files and checks the servers. Null means all servers, or all accounts. */
  req("mcp.check", z.object({ server: z.string().nullable(), account: z.string().nullable() })),
  /** Starts a browser sign-in. Result: `{ authUrl }`, which the app opens. */
  req("mcp.connect", z.object({ server: z.string(), account: z.string() })),
  /** Stores one Keychain entry (null removes it), then checks the server again. `key` is one of the server's `secretKeys`. */
  req("mcp.secret.set", z.object({ server: z.string(), account: z.string(), key: z.string(), value: z.string().min(1).nullable() })),
  /** Removes the browser sign-in or the Keychain entries of one account. */
  req("mcp.signout", z.object({ server: z.string(), account: z.string() })),
  /** Reconnects the server in every running agent that uses it. */
  req("mcp.reconnect", z.object({ server: z.string() })),
  /** The entry that is in effect for a server. Result: `{ server: McpServerInput, scope, updatedAt }`; `updatedAt` is the version of the file of that scope (null for the built-in file). Reads the registry again first. */
  req("mcp.read", z.object({ name: z.string() })),
  /**
   * Writes one entry into the registry file of a scope (all servers of a scope share one file; the built-in file is never written),
   * then reloads the registry. `baseUpdatedAt` is the version of that file the editor started from; null when the entry is new
   * (refused when the file has the name). Result: `{ conflict: null }` when saved, or `{ conflict: { updatedAt } }` when the file has another
   * version (nothing is written). An invalid entry is an error and nothing is written. Comments of a hand-written file are lost.
   */
  req("mcp.write", z.object({ name: z.string(), scope: McpScope, server: McpServerInput, baseUpdatedAt: z.string().nullable() })),
  /** Removes the entry from the file of a scope. Refused when no lower layer defines the name and a role requires the server. Keychain entries stay. Result: `{}`. */
  req("mcp.delete", z.object({ name: z.string(), scope: McpScope })),
  /** The servers in the user-scope `mcpServers` of every account's Claude profile. Result: `{ profiles: [{ account, servers: McpImportServer[] }] }`. */
  req("mcp.import.list", z.object({})),
  /**
   * Imports servers of one account's profile into the registry file of a scope; their env values and Authorization header go to the
   * Keychain for that account. Result: `{ imported: string[], skipped: [{ name, reason }] }`.
   */
  req("mcp.import", z.object({ account: z.string(), names: z.array(z.string()), scope: McpScope })),
  /** Starts a held agent without the servers it waits for; its first message says they are unavailable. Errors when the agent has no open hold. Result: `{}`. */
  req("hold.skip", z.object({ agentId: z.string() })),
  /** The user opens a note. Result: `{ body }`. Does not count as a read by an agent. */
  req("memory.read", z.object({ scope: NoteScope, role: z.string().nullable(), path: z.string() })),
  /**
   * The user writes a whole note (recorded as "You"). `baseUpdatedAt` is the `updatedAt` of the
   * version the editor started from; null writes regardless. Result: `{ conflict: null }` when saved,
   * or `{ conflict: { body, updatedAt, writer } }` when the file on disk has another `updatedAt`
   * (nothing is written). A note deleted meanwhile is recreated.
   */
  req("memory.write", z.object({ scope: NoteScope, role: z.string().nullable(), path: z.string(), body: z.string(), baseUpdatedAt: z.string().nullable() })),
  /** The versions of a note, newest first (at most 50). Result: `{ versions: NoteVersion[] }`; empty for a note with none. Does not count as a read. */
  req("memory.history", z.object({ scope: NoteScope, role: z.string().nullable(), path: z.string() })),
  /** The user opens an artifact. Result: `{ body, truncated }`; the body is cut at 200 000 characters. Counts as a read by "You" and so sends `artifacts.updated`. */
  req("artifact.read", z.object({ name: z.string() })),
  /** The user adds a task (created by "You", no owner). `detail` may be "". Result: `{ id }`; `task.updated` follows. */
  req("task.create", z.object({ title: z.string(), detail: z.string(), needs: z.array(z.number().int()).optional(), files: z.array(z.string()).optional(), tier: Tier.optional() })),
  /** The user changes a task, whoever owns it; the owner stays. Each field may be null: leave it as it is. A "" detail or note clears it. Result: `{}`; `task.updated` follows. */
  req("task.update", z.object({ id: z.number().int(), title: z.string().nullable(), detail: z.string().nullable(), status: TaskStatus.nullable(), note: z.string().nullable(), needs: z.array(z.number().int()).optional(), files: z.array(z.string()).optional(), tier: Tier.optional() })),
  /** The user removes a task. An unknown id is an error. Result: `{}`; `tasks.removed` follows. */
  req("task.delete", z.object({ id: z.number().int() })),
  /** The user removes every task with status `done`. Result: `{ removed }`; `tasks.removed` follows when it is more than 0. */
  req("tasks.clear_done", z.object({})),
  /** The user deletes an artifact file. Empty folders left in the artifacts folder go too. Result: `{}`; `artifacts.updated` follows. */
  req("artifact.delete", z.object({ name: z.string() })),
  /** The user decides a screenshot review. Result: `{}`; `screenshots.updated` follows. */
  req(
    "screenshot.review",
    z.object({ id: z.string(), decision: ScreenshotDecision, note: z.string().nullable(), regions: z.array(ScreenshotRegion) }),
  ),
  /** The user deletes a screenshot. Result: `{}`; `screenshots.updated` follows. */
  req("screenshot.delete", z.object({ id: z.string() })),
  /** The user releases the design gate of a task without approving its mockups. Result: `{}`; `tasks.updated` and `screenshots.updated` follow. */
  req("design.skip", z.object({ taskId: z.number().int() })),
  /** Moves notes or artifacts to the trash. Result: `{ trashed }`; `memory.updated` or `artifacts.updated`, and `trash.updated` follow. */
  req("trash.put", z.object({ items: z.array(ItemRef) })),
  /** Brings trash items back. Result: `{ restored, failed: [{ id, error }] }`; `memory.updated` or `artifacts.updated`, and `trash.updated` follow. */
  req("trash.restore", z.object({ ids: z.array(z.string()) })),
  /** Deletes everything in the trash for good. Result: `{}`; `trash.updated` follows. */
  req("trash.empty", z.object({})),
  /** Pins or unpins a note or an artifact. Result: `{}`; `memory.updated` or `artifacts.updated` follows. */
  req("pin.set", z.object({ item: ItemRef, pinned: z.boolean() })),
  /** Cleans or optimizes memory or artifacts. `role` names the role for target "role". Non-null `items` limits the action to those. Result: `CleanupResult`; `cleanup.finished` follows. */
  req("cleanup.run", z.object({ target: CleanupTarget, role: z.string().nullable(), mode: CleanupMode, items: z.array(ItemRef).nullable() })),
  /** Undoes a cleanup: restores what it trashed and what it changed. Result: `{}`. */
  req("cleanup.undo", z.object({ id: z.string() })),
  /** The user picks the account for agents started from now on (writes `.metal/project.toml`). An unknown account is an error. Result: `{}`; `project.updated` follows. */
  req("project.account.set", z.object({ account: z.string() })),
  /** Recomputes the worktree states now and sends `worktrees.updated` when they changed. Result: null. */
  req("worktrees.refresh", z.object({})),
  /** Merges the branch into the project folder (`git merge --no-ff`). Refused while the worktree is active or dirty. Result: null. */
  req("worktree.merge", z.object({ branch: z.string() })),
  /** Removes the worktree and its branch. Without `force` refused when dirty or unmerged. Result: null. */
  req("worktree.remove", z.object({ branch: z.string(), force: z.boolean() })),
  /** The user approves exactly this setup command for this project. Refused when the command in `.metal/project.toml` is not this one any more. Result: null; `worktree.setup.updated` follows. */
  req("worktree.setup.approve", z.object({ command: z.string() })),
  /** Starts a run of a workflow under the open Master. Fails without one. Result: `{ runId }`. */
  req("workflow.start", z.object({ name: z.string(), input: z.string() })),
  /** Stops the run: its running agents are stopped, unfinished steps become `stopped`. Result: null. */
  req("workflow.stop", z.object({ runId: z.string() })),
  /** Answers a gate that waits. Refused when the step is not waiting. Result: null. */
  req("workflow.gate", z.object({ runId: z.string(), stepId: z.string(), approve: z.boolean(), note: z.string().nullish() })),
  /** Reads the workflow folders again and sends `workflows.updated` when the list changed. Result: null. */
  req("workflows.refresh", z.object({})),
  /** Pauses a step (`stepId`) or the whole run (null): see `paused` on the step and the run. Result: null. */
  req("workflow.pause", z.object({ runId: z.string(), stepId: z.string().nullable() })),
  /** Resumes a step or, with null, the whole run: clears the flag and resumes the agents it paused. Result: null. */
  req("workflow.resume", z.object({ runId: z.string(), stepId: z.string().nullable() })),
  /** Approves or rejects a workflow an agent wrote. Reject puts back the earlier text, or deletes the file of a new one. Refused when the workflow is not in review. Result: null. */
  req("workflow.review", z.object({ name: z.string(), approve: z.boolean() })),
  /**
   * The user edits the steps of a running run that have not started: `add` (at the end), `update` (title, role, prompt,
   * needs, inWorktreeOf, forEach; the kind stays), `gate_before` (an approval gate before the step) or `remove`
   * (what needed the step gets its needs). Refused when the run is over, the step has started, or the steps would not be valid.
   * Result: `{ stepId }` (the step added, changed, the new gate, or the one removed).
   */
  req("workflow.edit", z.object({ runId: z.string(), edit: WorkflowEdit })),
  /** The prompt of the file that is in effect for a role, and that file's version. Result: `{ prompt, updatedAt }`. Reads the roles again first, so the answer matches the file. */
  req("role.read", z.object({ name: z.string() })),
  /**
   * Writes the role file of a scope (`<name>.md` in ~/.config/metal/roles or <project>/.metal/roles), then reloads the roles.
   * `baseUpdatedAt` is the `updatedAt` of the file the editor loaded when that is the file written; null when the write creates the file
   * (refused when it exists). Result: `{ conflict: null }` when saved, or `{ conflict: { updatedAt } }` when the file has another version
   * (nothing is written). An invalid role is an error and nothing is written.
   */
  req("role.write", z.object({ name: z.string(), scope: RoleScope, role: RoleInput, baseUpdatedAt: z.string().nullable() })),
  /** Removes the role file of a scope, then reloads the roles. Refused when the role would cease to exist while another role may start it, it is `master`, or an open agent has it. Result: `{}`. */
  req("role.delete", z.object({ name: z.string(), scope: RoleScope })),
  /**
   * Writes the workflow file of a scope (`<name>.yaml` in ~/.config/metal/workflows or <project>/.metal/workflows) from the structure, then reloads the library.
   * A new file needs a name of 1 to 40 lowercase letters, digits and dashes. `baseUpdatedAt` is the `updatedAt` of the file the editor loaded when that is the file
   * written; null when the write creates the file (refused when it exists). Result: `{ conflict: null }` when saved, or `{ conflict: { updatedAt } }` when the file
   * has another version (nothing is written). A workflow that is not valid (the loader's one-line text) is an error and nothing is written. A write by the user
   * ends the review of an agent's project file of that name.
   */
  req("workflow.write", z.object({ name: z.string(), scope: WorkflowSource, workflow: WorkflowInput, baseUpdatedAt: z.string().nullable() })),
  /** Removes the workflow file of a scope, then reloads the library. Refused when no file of that name remains and a valid workflow has a step that runs it. Runs in progress are not affected. Result: `{}`. */
  req("workflow.delete", z.object({ name: z.string(), scope: WorkflowSource })),
  /** Reads the three role folders again and sends `roles.updated`. Result: `{}`. */
  req("roles.reload", z.object({})),
  /** Usage over a range, bucketed, with the largest runs and agents, limit use and pauses. Result: UsageReport. */
  req("usage.report", UsageReportParams),
  /** Writes the range as CSV to `path` (absolute, ends in .csv, folder exists; refused when the file exists unless `overwrite`). Result: `{ path, rows, bytes }`. */
  req("usage.export", UsageExportParams),
  /** The effective price table, its files, and the models seen without a price. Result: UsagePrices. */
  req("usage.prices", z.object({})),
  /** Lines added and removed over a range. Result: LinesReport. */
  req("lines.report", LinesReportParams),
  /** The changed files of the project folder (`branch` null) or of a worktree. No repository is a result with `repo` false. Result: GitStatus. */
  req("git.status", z.object({ branch: z.string().nullable() })),
  /** One file's diff on one side (`commit` is the hash for side `commit`, else null). `context` is 3 by default and at most 20. Result: GitDiff. */
  req("git.diff", z.object({ branch: z.string().nullable(), path: z.string(), side: GitDiffSide, commit: z.string().nullable(), context: z.number().int() })),
  /** One commit with its files. Result: GitShow. */
  req("git.show", z.object({ branch: z.string().nullable(), hash: z.string() })),
  /** Stages whole files or hunks, in order; the first failure stops. Refused in a worktree an agent works in. Result: GitStatus. */
  req("git.stage", z.object({ branch: z.string().nullable(), items: z.array(GitItem) })),
  /** Unstages whole files or hunks, in order. Refused in a worktree an agent works in. Result: GitStatus. */
  req("git.unstage", z.object({ branch: z.string().nullable(), items: z.array(GitItem) })),
  /** Commits what is staged with `message`. Hooks run; nothing is amended. Refused in a worktree an agent works in. Result: GitCommitResult. */
  req("git.commit", z.object({ branch: z.string().nullable(), message: z.string() })),
  /** Throws away the changes of the named paths or hunks (untracked files are deleted for good). Every path must be in a fresh status or nothing is discarded. Result: GitDiscardResult. */
  req("git.discard", z.object({ branch: z.string().nullable(), items: z.array(GitItem) })),
  /** The commits of `ref`, newest first, optionally only those not in `base`; `cursor` null for the first page. Result: GitLog. */
  req("git.log", z.object({ ref: z.string(), base: z.string().nullable(), limit: z.number().int(), cursor: z.string().nullable() })),
  /** The local branches (at most 100). Result: GitBranches. */
  req("git.branches", z.object({})),
  /** Switches the project folder to an existing branch (`git switch`, never forced). Result: `{ summary }`. */
  req("git.switch", z.object({ name: z.string() })),
  /** Creates a branch (not under `metal/`) from `from` (null: HEAD) and switches to it. Result: `{ summary }`. */
  req("git.branch.create", z.object({ name: z.string(), from: z.string().nullable() })),
  /** `git fetch --prune` of the branch's remote. Result: `{ summary }`. */
  req("git.fetch", z.object({})),
  /** Fetches and fast-forwards the current branch; never a merge commit or a rebase. Result: GitPullResult. */
  req("git.pull", z.object({})),
  /** Pushes `branch` (null: the project folder's branch) without force, setting the upstream when there is none and one remote. Result: GitPushResult. */
  req("git.push", z.object({ branch: z.string().nullable() })),
  /** Opens a pull request through `gh` (pushing first when needed); an existing one is returned. Result: GitPrResult. */
  req("git.pr", z.object({ branch: z.string().nullable(), base: z.string(), title: z.string(), body: z.string(), draft: z.boolean() })),
  /** Recomputes the git summary now. Result: null. */
  req("git.refresh", z.object({})),
  /** Searches stored text (transcripts, messages, note and artifact bodies) for the ⌘K palette. Needs at least 2 characters. Result: SearchResult. */
  req("search.query", SearchParams),
]);
export type Request = z.infer<typeof Request>;

export const Response = z.union([
  z.object({ id: z.number().int(), ok: z.literal(true), result: z.unknown() }),
  z.object({ id: z.number().int(), ok: z.literal(false), error: z.string() }),
]);
export type Response = z.infer<typeof Response>;

// ---- events -----------------------------------------------------------------

export const Event = z.discriminatedUnion("event", [
  z.object({ event: z.literal("agent.created"), agent: AgentInfo }),
  z.object({ event: z.literal("agent.updated"), agent: AgentInfo }),
  z.object({ event: z.literal("agent.event"), entry: AgentEvent }),
  /** A chunk of streamed assistant text to append to the block `blockId` of that agent. Never stored. The finished `agent.event` with the same `blockId` replaces the accumulated text. */
  z.object({ event: z.literal("agent.delta"), agentId: z.string(), blockId: z.string(), text: z.string() }),
  /** One agent's waiting messages, replacing its list (empty: nothing waiting). */
  z.object({ event: z.literal("agent.queue"), agentId: z.string(), items: z.array(QueuedMessage) }),
  /** The whole list of running background tasks for the run, replacing the previous one. */
  z.object({ event: z.literal("background.changed"), tasks: z.array(BackgroundTask) }),
  z.object({ event: z.literal("approval.requested"), approval: Approval }),
  z.object({ event: z.literal("approval.resolved"), approval: Approval }),
  z.object({ event: z.literal("question.asked"), question: Question }),
  z.object({ event: z.literal("question.answered"), question: Question }),
  z.object({ event: z.literal("account.updated"), account: AccountState }),
  z.object({ event: z.literal("message.logged"), message: Message }),
  z.object({ event: z.literal("limits.updated"), limits: Limits, limitLayers: LimitLayers }),
  z.object({ event: z.literal("notifications.updated"), notifications: Notifications }),
  z.object({ event: z.literal("cleanup.settings_updated"), settings: CleanupSettings }),
  /** The whole registry with its current states. */
  z.object({ event: z.literal("mcp.updated"), servers: z.array(McpServer) }),
  /** All open holds. */
  z.object({ event: z.literal("holds.updated"), holds: z.array(Hold) }),
  /** The whole note list. */
  z.object({ event: z.literal("memory.updated"), notes: z.array(Note) }),
  /** The whole artifact list. */
  z.object({ event: z.literal("artifacts.updated"), artifacts: z.array(Artifact) }),
  z.object({ event: z.literal("screenshots.updated"), screenshots: z.array(Screenshot) }),
  /** The whole trash. */
  z.object({ event: z.literal("trash.updated"), trash: z.array(TrashItem) }),
  /** A cleanup ended. */
  z.object({ event: z.literal("cleanup.finished"), id: z.string(), trigger: CleanupTrigger, mode: CleanupMode, runId: z.string().nullable(), trashed: z.number().int(), changed: z.number().int(), savedChars: z.number().int() }),
  /** One task, after it was created or changed. */
  z.object({ event: z.literal("task.updated"), task: Task }),
  /** Tasks the user removed. */
  z.object({ event: z.literal("tasks.removed"), ids: z.array(z.number().int()) }),
  /** The project's default account changed. */
  z.object({ event: z.literal("project.updated"), defaultAccount: z.string().nullable() }),
  /** No longer sent: the count of asks refused for a wait cycle is always 0. */
  z.object({ event: z.literal("router.updated"), waitCyclesRefused: z.number().int() }),
  /** The whole worktree list. */
  z.object({ event: z.literal("worktrees.updated"), worktrees: z.array(Worktree) }),
  /** Free space of the volume of the worktrees: when it crosses the low-disk threshold, and while it is low, whenever the figures change. */
  z.object({ event: z.literal("disk.updated"), disk: DiskState }),
  /** The worktree setup command, its approval or its last result changed. */
  z.object({ event: z.literal("worktree.setup.updated"), setup: WorktreeSetup }),
  /** The effective roles and the role files that could not be loaded, after every reload. */
  z.object({ event: z.literal("roles.updated"), roles: z.array(RoleSummary), roleErrors: z.array(RoleError) }),
  /** The whole workflow library. */
  z.object({ event: z.literal("workflows.updated"), workflows: z.array(Workflow) }),
  /** One run, after any change of it. */
  z.object({ event: z.literal("workflow.updated"), run: WorkflowRun }),
  /** The live usage figures; `agents` holds only the agents of the current run whose figures changed. At most once per second. */
  z.object({ event: z.literal("usage.updated"), usage: UsageLive }),
  /** The live lines figures. At most once per 5 seconds, only when changed. */
  z.object({ event: z.literal("lines.updated"), lines: LinesLive }),
  /** The project folder's git summary changed; `changed` names the targets (null: the project folder, else a worktree branch) whose state changed. */
  z.object({ event: z.literal("git.updated"), summary: GitSummary, changed: z.array(z.string().nullable()) }),
  z.object({ event: z.literal("log"), level: z.enum(["info", "warn", "error"]), message: z.string() }),
]);
export type Event = z.infer<typeof Event>;

export const PROTOCOL_VERSION = 1;

/** Local time as ISO 8601 with the UTC offset, so the app can show the clock time without a time-zone database. */
export function localTime(date = new Date()): string {
  const off = -date.getTimezoneOffset();
  const pad = (n: number, w = 2) => String(Math.abs(n)).padStart(w, "0");
  const shifted = new Date(date.getTime() + off * 60_000).toISOString().slice(0, 23);
  return `${shifted}${off < 0 ? "-" : "+"}${pad(Math.trunc(Math.abs(off) / 60))}:${pad(Math.abs(off) % 60)}`;
}
