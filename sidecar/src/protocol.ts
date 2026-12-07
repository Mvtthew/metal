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
  status: z.enum(["pending", "allowed", "denied"]),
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
});
export type RoleSummary = z.infer<typeof RoleSummary>;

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

export const MessageKind = z.enum(["spawn", "result", "ask", "reply", "you"]);
export type MessageKind = z.infer<typeof MessageKind>;

/** One message between the user and agents, or between agents, for the Timeline. */
export const Message = z.object({
  /** Run-wide, starts at 0. */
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
});
export type Hold = z.infer<typeof Hold>;

export const Snapshot = z.object({
  project: z.string().nullable(),
  defaultAccount: z.string().nullable(),
  agents: z.array(AgentInfo),
  approvals: z.array(Approval),
  questions: z.array(Question),
  accounts: z.array(AccountState),
  roles: z.array(RoleSummary),
  limits: Limits,
  limitLayers: LimitLayers,
  messages: z.array(Message),
  mcp: z.array(McpServer),
  /** Open holds only; a released hold disappears. */
  holds: z.array(Hold),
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
  /** The whole registry with its current states. */
  z.object({ event: z.literal("mcp.updated"), servers: z.array(McpServer) }),
  /** All open holds. */
  z.object({ event: z.literal("holds.updated"), holds: z.array(Hold) }),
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
