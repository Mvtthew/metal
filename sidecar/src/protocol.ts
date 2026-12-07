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

export const AgentInfo = z.object({
  id: z.string(),
  parentId: z.string().nullable(),
  role: z.string(),
  name: z.string(),
  status: AgentStatus,
  account: z.string(),
  model: z.string(),
  effort: z.string().nullable(),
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
  model: z.string(),
  effort: z.string().nullable(),
  account: z.string(),
  source: z.enum(["builtin", "global", "project"]),
  canSpawn: z.array(z.string()),
  /** What the role is for; "" when the role file has none. */
  description: z.string(),
  /** SDK tools of the role. The fields from here on are always sent; optional when parsing. */
  tools: z.array(z.string()).optional(),
  /** Pre-approved tool patterns. */
  allowedTools: z.array(z.string()).optional(),
  /** `metal_tools` as written in the file, without the automatic `wait_agent`. */
  metalTools: z.array(z.string()).optional(),
  mcpServers: z.array(z.object({ name: z.string(), optional: z.boolean() })).optional(),
  settingSources: z.array(z.string()).optional(),
  isolation: z.enum(["shared", "worktree", "none"]).optional(),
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
  description: z.string(),
  model: z.string(),
  effort: z.string().nullable(),
  account: z.string(),
  tools: z.array(z.string()),
  allowedTools: z.array(z.string()),
  metalTools: z.array(z.string()),
  mcpServers: z.array(z.object({ name: z.string(), optional: z.boolean() })),
  settingSources: z.array(z.string()),
  canSpawn: z.array(z.string()),
  isolation: z.enum(["shared", "worktree", "none"]),
  promptMode: z.enum(["append", "replace"]),
  prompt: z.string(),
});
export type RoleInput = z.infer<typeof RoleInput>;

export const Limits = z.object({
  maxDepth: z.number().int(),
  maxConcurrent: z.number().int(),
  maxConcurrentByAccount: z.record(z.string(), z.number().int()),
  fanOutApproval: z.number().int(),
  pauseAtPercent: z.number(),
  /** Questions one agent may ask another agent (or the user). */
  asksPerPair: z.number().int(),
  /** How long an asker waits for an answer. */
  askTimeoutMinutes: z.number().int(),
});
export type Limits = z.infer<typeof Limits>;

export const PartialLimits = Limits.partial();
export type PartialLimits = z.infer<typeof PartialLimits>;

/** What each settings file sets, nothing merged. `Snapshot.limits` is the merged value. */
export const LimitLayers = z.object({ global: PartialLimits, project: PartialLimits });
export type LimitLayers = z.infer<typeof LimitLayers>;

export const LimitKey = z.enum(["maxDepth", "maxConcurrent", "maxConcurrentByAccount", "fanOutApproval", "pauseAtPercent", "asksPerPair", "askTimeoutMinutes"]);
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
});
export type Artifact = z.infer<typeof Artifact>;

export const TaskStatus = z.enum(["todo", "doing", "blocked", "done"]);
export type TaskStatus = z.infer<typeof TaskStatus>;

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
});
export type Task = z.infer<typeof Task>;

/** active: its agent is open. dirty: closed with uncommitted changes. unmerged: closed, clean, with commits not in the base. */
export const WorktreeState = z.enum(["active", "dirty", "unmerged"]);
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
});
export type Worktree = z.infer<typeof Worktree>;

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
  messages: z.array(Message),
  mcp: z.array(McpServer),
  /** Open holds only; a released hold disappears. */
  holds: z.array(Hold),
  notes: z.array(Note),
  tasks: z.array(Task),
  worktrees: z.array(Worktree),
  artifacts: z.array(Artifact),
  /** The workflow library, sorted by name. */
  workflows: z.array(Workflow),
  /** The 20 newest runs of the project, newest first. */
  workflowRuns: z.array(WorkflowRun),
  /** Asks the router refused because they would wait in a cycle, since this sidecar started. */
  waitCyclesRefused: z.number().int(),
});
export type Snapshot = z.infer<typeof Snapshot>;

// ---- requests ---------------------------------------------------------------

const req = <M extends string, P extends z.ZodType>(method: M, params: P) =>
  z.object({ id: z.number().int(), method: z.literal(method), params });

export const Request = z.discriminatedUnion("method", [
  req("hello", z.object({})),
  req("project.open", z.object({ path: z.string() })),
  req("snapshot", z.object({})),
  req("master.send", z.object({ text: z.string().min(1) })),
  req("agent.send", z.object({ agentId: z.string(), text: z.string().min(1) })),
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
  req("task.create", z.object({ title: z.string(), detail: z.string() })),
  /** The user changes a task, whoever owns it; the owner stays. Each field may be null: leave it as it is. A "" detail or note clears it. Result: `{}`; `task.updated` follows. */
  req("task.update", z.object({ id: z.number().int(), title: z.string().nullable(), detail: z.string().nullable(), status: TaskStatus.nullable(), note: z.string().nullable() })),
  /** The user removes a task. An unknown id is an error. Result: `{}`; `tasks.removed` follows. */
  req("task.delete", z.object({ id: z.number().int() })),
  /** The user removes every task with status `done`. Result: `{ removed }`; `tasks.removed` follows when it is more than 0. */
  req("tasks.clear_done", z.object({})),
  /** The user deletes an artifact file. Empty folders left in the artifacts folder go too. Result: `{}`; `artifacts.updated` follows. */
  req("artifact.delete", z.object({ name: z.string() })),
  /** The user picks the account for agents started from now on (writes `.metal/project.toml`). An unknown account is an error. Result: `{}`; `project.updated` follows. */
  req("project.account.set", z.object({ account: z.string() })),
  /** Recomputes the worktree states now and sends `worktrees.updated` when they changed. Result: null. */
  req("worktrees.refresh", z.object({})),
  /** Merges the branch into the project folder (`git merge --no-ff`). Refused while the worktree is active or dirty. Result: null. */
  req("worktree.merge", z.object({ branch: z.string() })),
  /** Removes the worktree and its branch. Without `force` refused when dirty or unmerged. Result: null. */
  req("worktree.remove", z.object({ branch: z.string(), force: z.boolean() })),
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
  z.object({ event: z.literal("approval.requested"), approval: Approval }),
  z.object({ event: z.literal("approval.resolved"), approval: Approval }),
  z.object({ event: z.literal("question.asked"), question: Question }),
  z.object({ event: z.literal("question.answered"), question: Question }),
  z.object({ event: z.literal("account.updated"), account: AccountState }),
  z.object({ event: z.literal("message.logged"), message: Message }),
  z.object({ event: z.literal("limits.updated"), limits: Limits, limitLayers: LimitLayers }),
  z.object({ event: z.literal("notifications.updated"), notifications: Notifications }),
  /** The whole registry with its current states. */
  z.object({ event: z.literal("mcp.updated"), servers: z.array(McpServer) }),
  /** All open holds. */
  z.object({ event: z.literal("holds.updated"), holds: z.array(Hold) }),
  /** The whole note list. */
  z.object({ event: z.literal("memory.updated"), notes: z.array(Note) }),
  /** The whole artifact list. */
  z.object({ event: z.literal("artifacts.updated"), artifacts: z.array(Artifact) }),
  /** One task, after it was created or changed. */
  z.object({ event: z.literal("task.updated"), task: Task }),
  /** Tasks the user removed. */
  z.object({ event: z.literal("tasks.removed"), ids: z.array(z.number().int()) }),
  /** The project's default account changed. */
  z.object({ event: z.literal("project.updated"), defaultAccount: z.string().nullable() }),
  /** The router's count of asks refused because of a wait cycle changed. */
  z.object({ event: z.literal("router.updated"), waitCyclesRefused: z.number().int() }),
  /** The whole worktree list. */
  z.object({ event: z.literal("worktrees.updated"), worktrees: z.array(Worktree) }),
  /** The effective roles and the role files that could not be loaded, after every reload. */
  z.object({ event: z.literal("roles.updated"), roles: z.array(RoleSummary), roleErrors: z.array(RoleError) }),
  /** The whole workflow library. */
  z.object({ event: z.literal("workflows.updated"), workflows: z.array(Workflow) }),
  /** One run, after any change of it. */
  z.object({ event: z.literal("workflow.updated"), run: WorkflowRun }),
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
