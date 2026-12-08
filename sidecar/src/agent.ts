import { createHash } from "node:crypto";
import { localTime } from "./protocol";
// One agent = one Agent SDK session with streaming input.
import { createSdkMcpServer, query, tool, type McpServerConfig, type Options, type PermissionResult, type Query, type SDKUserMessage } from "@anthropic-ai/claude-agent-sdk";
import { z } from "zod";
import { buildEnv, type Account } from "./env";
import { clip, isPreApproved, summarizeCall } from "./permissions";
import { messageContent } from "./attachments";
import type { AgentEvent, AgentInfo, AgentStatus, ArtifactKind, Attachment, BackgroundTask, EventKind, NoteScope, QueuedMessage, TaskStatus } from "./protocol";
import type { Role } from "./roles";
import { unavailableNote } from "./mcp";
import { MAX_ITEM_CHARS, MAX_ITEMS, workflowFormat } from "./workflow";
import { durationShort, tokensShort } from "./usage";

/** Push-style async iterable used as the session's prompt. */
export class InputQueue implements AsyncIterable<SDKUserMessage> {
  private items: SDKUserMessage[] = [];
  private waiters: ((r: IteratorResult<SDKUserMessage>) => void)[] = [];
  private closed = false;

  /** One user message: the text, and the images read from their files now. Without images the content is the plain text. */
  push(text: string, attachments: readonly Attachment[] = []) {
    if (this.closed) throw new Error("the agent's input is closed");
    const content = attachments.length === 0 ? text : messageContent(text, attachments);
    const msg = { type: "user", message: { role: "user", content }, parent_tool_use_id: null } as SDKUserMessage;
    const w = this.waiters.shift();
    if (w) w({ value: msg, done: false });
    else this.items.push(msg);
  }

  close() {
    this.closed = true;
    for (const w of this.waiters.splice(0)) w({ value: undefined as never, done: true });
  }

  [Symbol.asyncIterator](): AsyncIterator<SDKUserMessage> {
    return {
      next: () => {
        const item = this.items.shift();
        if (item) return Promise.resolve({ value: item, done: false });
        if (this.closed) return Promise.resolve({ value: undefined as never, done: true });
        return new Promise((resolve) => this.waiters.push(resolve));
      },
    };
  }
}

/** Something a call can block on: an agent it started, or a workflow run. */
export interface Waitable {
  /** Resolves with the text the call returns. Never rejects. */
  finished: Promise<string>;
  /** True when a question from this agent id concerns what is waited for. */
  owns(askerId: string): boolean;
  /** What the call returns early when `q` arrives for the waiting agent. */
  earlyText(q: IncomingQuestion): string;
}

/** What an agent needs from the orchestrator. */
export interface AgentHost {
  agentChanged(agent: AgentInfo): void;
  agentEvent(entry: AgentEvent): void;
  /** Resolves when the user decides. */
  requestApproval(agent: AgentSession, toolName: string, input: Record<string, unknown>, reason?: string): Promise<"allow" | "deny">;
  rulesFor(role: Role): readonly string[];
  /** Starts a child and returns it; the caller waits for `child.finished`. */
  spawnChild(parent: AgentSession, roleName: string, task: string, inWorktreeOf?: string): Promise<AgentSession>;
  /** The description of a role from the role map; "" when it has none or the role is unknown. */
  roleDescription(roleName: string): string;
  childrenOf(agent: AgentSession): AgentInfo[];
  /** One of the agents `parent` started, by display name. */
  childByName(parent: AgentSession, name: string): AgentSession | undefined;
  /** Registers a question and delivers it. Throws with a message for the asker when it is refused. */
  askQuestion(asker: AgentSession, target: AskTarget, text: string): { waitingFor: string; answer: Promise<string> };
  /** Answers a question addressed to `agent`. Returns a line for the tool result. */
  replyQuestion(agent: AgentSession, questionId: string, answer: string): string;
  /** Questions addressed to `agent` that nobody has answered yet. */
  pendingQuestionsFor(agent: AgentSession): IncomingQuestion[];
  /**
   * Called once when the agent has finished, failed or been stopped; `result` is what its spawner gets.
   * May return a paragraph that is added to that result (the state of the agent's worktree).
   */
  agentClosed(agent: AgentSession, result: string): Promise<string> | void;
  /** An agent's turn ended (it is idle again, or closed). */
  turnEnded(agent: AgentSession): void;
  /** Input was kept or held for `agent` (it is paused, interrupted or not opened yet): what survives a restart changed. */
  inputKept?(agent: AgentSession): void;
  /** Input arrived for a dormant agent (see AgentSpec.dormant): the host prepares it and starts its session. */
  wakeRequested(agent: AgentSession): void;
  /** The memory and task tools. They throw an Error whose message is the tool's error text. */
  memoryRead(agent: AgentSession, scope: NoteScope, path: string): string;
  memoryWrite(agent: AgentSession, scope: NoteScope, path: string, content: string): string;
  memorySearch(agent: AgentSession, query: string, scope: NoteScope | undefined): string;
  artifactPut(agent: AgentSession, name: string, content: string, kind: ArtifactKind | undefined): string;
  artifactGet(agent: AgentSession, name: string, offset: number | undefined, limit: number | undefined): string;
  artifactList(agent: AgentSession): string;
  taskCreate(agent: AgentSession, input: { title: string; detail?: string; owner?: string }): string;
  taskUpdate(agent: AgentSession, input: { id: number; status?: TaskStatus; note?: string; owner?: string; title?: string; detail?: string }): string;
  taskList(agent: AgentSession, status: TaskStatus | undefined): string;
  /** The workflow tools. They throw an Error whose message is the tool's error text. */
  workflowList(agent: AgentSession): string;
  /** The text of a workflow file, with a first line saying where it is. */
  workflowRead(agent: AgentSession, name: string): string;
  /** Writes the project's file after validating it; the user approves it before its first run. Returns the line for the tool result. */
  workflowWrite(agent: AgentSession, mode: "create" | "update", name: string, yaml: string): string;
  /** The names of the loaded roles, for the description of the tools that write workflows. */
  roleNames(): string[];
  /** Starts a run with `agent` as the parent of its agents and returns what to wait for. */
  workflowStart(agent: AgentSession, name: string, input: string): Waitable;
  /** The workflow_run call: like `workflowStart`, but a workflow the user has not approved yet first waits for their approval. */
  workflowRun(agent: AgentSession, name: string, input: string): Promise<Waitable>;
  workflowStatus(agent: AgentSession, runId: string): string;
  workflowWaitable(agent: AgentSession, runId: string): Waitable;
  /** The agent of a source step reports its items. Throws an Error whose message is the tool's error text. Returns the line for the tool result. */
  reportItems(agent: AgentSession, items: string[]): string;
  rateLimit(account: Account, info: unknown): void;
  /** `agent` blocked on or woke up from a child, so the number of agents holding a slot changed. */
  slotsChanged(): void;
  /**
   * A turn of a non-persistent agent ended in failure. True when the account is paused by a usage
   * limit: the agent then stays open and idle, and the host sends it a message when the limit resets.
   */
  suspendOnLimit(agent: AgentSession): boolean;
  /** An assistant message of the main loop: its `usage` is what the turn in progress has used so far (see UsageTracker.seen). */
  usageSeen?(agent: AgentSession, messageId: string, usage: unknown, model: string | null): void;
  /** A result message arrived: records the turn's usage and returns what the activity line says. */
  turnResult?(agent: AgentSession, result: any): { turn: number; tokens: number } | void;
  /** The agent ended (finished, failed or stopped): what a turn in progress had used is kept. */
  agentSettled?(agent: AgentSession): void;
  /** A top-level tool call of the agent, and the result of one, for counting the lines of Edit and Write calls. */
  toolUse?(agent: AgentSession, block: { id?: string; name?: string; input?: Record<string, unknown> }): void;
  toolResult?(agent: AgentSession, toolUseId: string, isError: boolean): void;
  /** A top-level tool call: its full input is kept for `agent.toolDetail`. */
  toolCallStarted?(agent: AgentSession, call: { callId: string; tool: string; input: unknown }): void;
  /** The result of a call `toolCallStarted` saw, whole text. */
  toolCallFinished?(agent: AgentSession, callId: string, result: string, isError: boolean): void;
  /** Streamed assistant text, not stored. */
  agentDelta?(agentId: string, blockId: string, text: string): void;
  /** The agent's queue of user messages changed (see AgentSession.queueItems). */
  queueChanged?(agent: AgentSession): void;
  /** An id for a queued message, unique among the agent's queued messages. */
  newQueueId?(): string;
  /** The agent's list of background tasks changed. */
  backgroundChanged?(agent: AgentSession): void;
}

/** What identifies a role for staleness: every setting and the prompt, with the model the agent really uses (an override replaces the role's). */
export function roleSignature(role: Role, model: string): string {
  const parts = [role.name, role.title, role.description, model, role.effort, role.account, role.tools, role.allowedTools, role.metalTools, role.mcpServers, role.settingSources, role.canSpawn, role.isolation, role.promptMode, role.prompt];
  return createHash("sha1").update(JSON.stringify(parts)).digest("hex");
}

/** At most this many `agent.delta` events a second per agent. */
const DELTA_MS = 1000 / 30;
/** The first message of a session restarted mid-turn. */
export const ROLE_RESTART_NOTE = "Your role settings were updated and your session was restarted. Continue where you stopped.";

export type AskTarget = { kind: "user" } | { kind: "parent" } | { kind: "agent"; name: string };

export interface IncomingQuestion {
  id: string;
  askerId: string;
  askerName: string;
  text: string;
}

export interface AgentSpec {
  id: string;
  name: string;
  role: Role;
  account: Account;
  cwd: string;
  /** The git branch of the folder in `cwd` when it is a worktree. */
  branch?: string | null;
  depth: number;
  parent: AgentSession | null;
  task: string;
  /** Set for an agent that cannot start yet: its `now` line. The session is opened by `start`. */
  queuedNow?: string;
  /** Set for an agent that waits for an MCP server its role requires (status `held`). */
  heldNow?: string;
  /** The workflow run and step the agent was started for. */
  workflowRun?: string;
  workflowStep?: string;
  /** The item (from 1) of a for_each step the agent handles. */
  workflowItem?: number;
  /** The agent is started for a step whose items other steps use: it gets the report_items tool (see `workflowItems`). */
  reportsItems?: boolean;
  /** A Master stays open between turns. Other agents finish after their task. */
  persistent: boolean;
  /**
   * The agent exists and is shown as idle, but its session is not opened: that happens when the first
   * input arrives (see `wakeRequested`). Nothing is sent to the model before that.
   */
  dormant?: boolean;
  model: string;
  /** The sidecar run that created the agent and the time it did. */
  run?: string | null;
  createdAt?: string | null;
  /** An agent read back from the store: `info` is what was stored (`interrupted` when it was open), `pending` the input not yet delivered, `lastSeq` the highest stored event seq. */
  restored?: { info: AgentInfo; pending: string[]; lastSeq: number; queue?: QueuedMessage[] };
}

export class BillingGuardError extends Error {}

const METAL_PREFIX = "mcp__metal__";

/** The states `pause` accepts. */
const PAUSABLE: readonly AgentStatus[] = ["running", "needs_approval", "queued", "held", "starting"];
/** The states an agent is closed in. */
const CLOSED: readonly AgentStatus[] = ["done", "error", "stopped"];
/** How long `pause` waits for the interrupted turn to report its result. */
const PAUSE_WAIT_MS = 5000;

export class AgentSession {
  readonly info: AgentInfo;
  readonly events: AgentEvent[] = [];
  /** Rebound by `beginRoleRestart`. */
  role: Role;
  readonly account: Account;
  readonly parent: AgentSession | null;
  /** Resolves with the text handed back to the spawner. Never rejects. */
  readonly finished: Promise<string>;

  private input = new InputQueue();
  private q: Query | null = null;
  // Messages pushed since the last turn ended, and model replies seen since the last push.
  // The CLI may fold a message that arrives mid-turn into the running turn (one result for two
  // messages) or answer it in a turn of its own (two results), so results cannot be counted
  // against messages. See endOfTurn.
  private pushesSinceResult = 0;
  private repliesSincePush = 0;
  private graceTimer: ReturnType<typeof setTimeout> | null = null;
  private reported: string | null = null;
  private lastText = "";
  private settled = false;
  private started = false;
  /** Input that arrived before the session was opened (a queued agent), delivered by `start`. */
  private held: string[] = [];
  private interrupted = false;
  /** A turn is in progress (a message was delivered and its result has not come). */
  private turnOpen = false;
  /** Input that arrived while the agent was paused or waiting for a slot to continue, already recorded; delivered in one message by `continueAfterPause`. */
  private kept: string[] = [];
  /** An opened agent that was resumed and waits for a slot: new input is kept, not delivered. */
  private resuming = false;
  /** The agent was blocked on its children when it was paused; its resume message says to wait for them again. */
  private pausedWhileWaiting = false;
  /** Called by the result of an interrupted turn; `pause` waits for it. */
  private interruptResult: (() => void) | null = null;
  private pauseDone: Promise<void> = Promise.resolve();
  /** From the pause request until the interrupted turn's result has arrived: what the stopped turn writes is not shown as a failure. */
  private pausing = false;
  /** Summaries of the calls waiting for the user, oldest first. */
  private waitingApprovals: string[] = [];
  /** Calls blocked until a child has finished or a run has ended: spawn_agent, wait_agent, workflow_run. */
  private blockedOnChild: { target: Waitable; wake: (text: string) => void }[] = [];
  private resolveFinished!: (text: string) => void;
  /** Registry servers that were connected when the agent was cleared to start, with their secrets filled in. */
  private mcpConfigs: Record<string, McpServerConfig> = {};
  /** Optional servers that are left out; the first message says so. */
  private mcpUnavailable: string[] = [];
  /** Lines added to the first message after the MCP notes: role memory, a worktree warning. */
  private startNotes: string[] = [];
  private readonly persistent: boolean;
  /** Has the report_items tool, which no role lists: the engine gives it to the agent of a source step. */
  readonly reportsItems: boolean;
  private dormant: boolean;
  /** Read back from the store: its events are in the store, not in `events`. */
  readonly restored: boolean;
  private lastSeq = 0;
  /** An interrupted agent that is being resumed and has not opened its session yet: results and messages are kept for the first message. */
  private restarting = false;
  /** The SDK session the next `start` continues (the option `resume`). */
  private resumeFrom: string | null = null;
  /** Messages from the user that wait for the agent to be able to take them, oldest first (front first for "send now"). */
  private queue: QueuedMessage[] = [];
  private localQueueId = 0;
  /** Images of the first message (a new Master the user wrote to with attachments). */
  firstAttachments: Attachment[] = [];
  /** The role as of the session that is open (see roleSignature); `agent.updated` says when the role on disk differs. */
  roleSig: string;
  /** Set while an agent that was running, paused or idle is restarted with its current role: how its session reopens. */
  private roleRestart: { busy: boolean; wasPaused: boolean } | null = null;
  /** Set once the agent was restarted with its current role: the system prompt is rendered fresh, not taken from the session's record. */
  private freshPrompt = false;
  /** The ids of the text blocks of each model message that started streaming and have no finished line yet, by message id. */
  private textBlocks = new Map<string, number[]>();
  private streamMessage = "";
  private blockCounter = 0;
  private deltaBlock: string | null = null;
  private deltaText = "";
  private deltaTimer: ReturnType<typeof setTimeout> | null = null;
  private lastDelta = 0;
  /** Background tasks that are running, by task id. */
  private background = new Map<string, { description: string; taskType: string | null; startedAt: string }>();
  /** What `task_started` said about tasks, until `background_tasks_changed` lists them. */
  private taskStarts = new Map<string, { description: string; taskType: string | null; at: string }>();
  private stoppedTasks = new Set<string>();
  constructor(
    private host: AgentHost,
    spec: AgentSpec,
  ) {
    this.role = spec.role;
    this.account = spec.account;
    this.parent = spec.parent;
    this.persistent = spec.persistent;
    this.dormant = spec.dormant === true;
    this.finished = new Promise((r) => (this.resolveFinished = r));
    this.restored = spec.restored !== undefined;
    this.roleSig = roleSignature(spec.role, spec.model);
    if (spec.restored) {
      this.queue = (spec.restored.queue ?? []).map((q) => ({ ...q, attachments: q.attachments.map((a) => ({ ...a })) }));
      this.info = { ...spec.restored.info, tools: [...spec.restored.info.tools] };
      this.held = [...spec.restored.pending];
      this.lastSeq = spec.restored.lastSeq;
      this.reportsItems = spec.reportsItems === true;
      if (CLOSED.includes(this.info.status)) {
        this.settled = true;
        this.resolveFinished(`${this.info.name} had already ended before the app was restarted.`);
      }
      return;
    }
    this.info = {
      id: spec.id,
      parentId: spec.parent?.info.id ?? null,
      role: spec.role.name,
      name: spec.name,
      status: this.dormant ? "idle" : spec.heldNow !== undefined ? "held" : spec.queuedNow !== undefined ? "queued" : "starting",
      account: spec.account.name,
      model: spec.model,
      effort: spec.role.effort,
      cwd: spec.cwd,
      depth: spec.depth,
      task: spec.task,
      now: this.dormant ? "waiting for a message" : (spec.heldNow ?? spec.queuedNow ?? "starting"),
      sessionId: null,
      tools: [...spec.role.tools, ...spec.role.metalTools],
      branch: spec.branch ?? null,
      workflowRun: spec.workflowRun ?? null,
      workflowStep: spec.workflowStep ?? null,
      workflowItem: spec.workflowItem ?? null,
      run: spec.run ?? null,
      createdAt: spec.createdAt ?? null,
      nowSince: localTime(),
      roleStale: false,
    };
    this.reportsItems = spec.reportsItems === true;
  }

  /** Alive: not closed and not waiting to be resumed after a restart. */
  get isOpen(): boolean {
    return !this.settled && this.info.status !== "interrupted";
  }

  /** Open when the sidecar ended: no session, can be resumed or stopped. */
  get isInterrupted(): boolean {
    return this.info.status === "interrupted";
  }

  /** A Master stays open between turns; other agents finish after their task. */
  get isPersistent(): boolean {
    return this.persistent;
  }

  /** The input that was not delivered yet, in the form it is sent to the session. */
  pendingInput(): string[] {
    return [...this.kept, ...this.held];
  }

  get isPaused(): boolean {
    return this.info.status === "paused";
  }

  /** True once the session was opened (the agent got its first message or was started). */
  get wasOpened(): boolean {
    return this.started;
  }

  /** True in a state `pause` accepts. */
  get canPause(): boolean {
    return !this.settled && PAUSABLE.includes(this.info.status);
  }

  /** True for an agent whose session has not been opened and that waits for its first input. */
  get isDormant(): boolean {
    return this.dormant;
  }

  /** A dormant agent leaves that state: the host is about to open (or hold) its session. */
  wake(now = "starting") {
    if (!this.dormant) return;
    this.dormant = false;
    if (!this.settled) this.setStatus("starting", now);
  }

  /** An agent that waits for an MCP server before its session can open. */
  hold(now: string) {
    if (this.settled || this.started || this.info.status === "paused") return;
    this.setStatus("held", now);
  }

  /** True while a call is blocked waiting for a child (spawn_agent, wait_agent). */
  get waitingOnChild(): boolean {
    return this.blockedOnChild.length > 0;
  }

  /** Keeps the `now` line of a queued agent current. */
  setQueuedNow(now: string) {
    if (this.settled || this.info.status !== "queued" || this.info.now === now) return;
    this.info.now = now;
    this.info.nowSince = localTime();
    this.host.agentChanged(this.info);
  }

  /** Keeps the `now` line of a held agent current. */
  setHeldNow(now: string) {
    if (this.settled || this.info.status !== "held" || this.info.now === now) return;
    this.info.now = now;
    this.info.nowSince = localTime();
    this.host.agentChanged(this.info);
  }

  /** A held agent whose servers are connected now waits for a slot like any queued one. */
  moveToQueue(now: string) {
    if (this.settled || this.info.status !== "held") return;
    this.setStatus("queued", now);
  }

  /** The registry servers this session gets next to the `metal` server (see McpManager.resolveForRole). */
  setMcp(servers: Record<string, McpServerConfig>, unavailable: string[]) {
    this.mcpConfigs = servers;
    this.mcpUnavailable = unavailable;
  }

  /** Reconnects one registry server in the running session, for example after a sign-in. */
  async reconnectMcp(server: string): Promise<boolean> {
    if (this.settled || !this.q || !(server in this.mcpConfigs)) return false;
    await this.q.reconnectMcpServer(server);
    return true;
  }

  hasMcp(server: string): boolean {
    return server in this.mcpConfigs;
  }

  /** Text for the first message, after the MCP notes. */
  addStartNote(text: string) {
    if (text) this.startNotes.push(text);
  }

  /** The first message, with one line for each optional MCP server that is left out of this session, then the start notes. */
  firstMessage(text: string): string {
    const notes = this.startNoteList();
    return notes.length ? `${text}\n\n${notes.join("\n\n")}` : text;
  }

  /** The agent is being prepared (a worktree is made) before its session opens. Keeps a queued agent's slot counted. */
  preparing(now: string) {
    if (this.settled || this.started || this.info.status === "paused") return;
    this.setStatus("starting", now);
  }

  /** The folder the agent works in, set before `start`. */
  setWorkplace(cwd: string, branch: string | null) {
    this.info.cwd = cwd;
    this.info.branch = branch;
    this.host.agentChanged(this.info);
  }

  /** Opens the SDK session. The one place a query is made, so a test can replace it. */
  protected openSession(options: Options): Query {
    return query({ prompt: this.input, options });
  }

  start(firstMessage: string | null, from: string) {
    this.started = true;
    const options = this.buildOptions();
    this.q = this.openSession(options);
    void this.pump(this.q);
    // A dormant agent woken by an input has no first message: that input, held until now, is its first one.
    if (firstMessage === null && this.held.length > 0) this.held[0] = this.firstMessage(this.held[0]!);
    if (firstMessage !== null) {
      const full = this.firstMessage(firstMessage);
      // The user's own message is shown as typed; the start notes go to the agent only.
      if (from === "you") this.push(firstMessage, from, full, this.firstAttachments.splice(0));
      else this.send(full, from);
    }
    const noteFor = firstMessage === null && this.held.length === 0 ? this.startNoteList() : [];
    for (const text of this.held.splice(0)) this.deliver(text);
    // What the user wrote while the agent was starting or waiting for a slot (or woke it) is its next message; a woken agent's start notes go with it.
    if (this.queue.length > 0) this.flushQueue([], noteFor);
  }

  private startNoteList(): string[] {
    return [...this.mcpUnavailable.map(unavailableNote), ...this.startNotes];
  }

  /**
   * An interrupted agent is being resumed: it leaves `interrupted` for `to`. Until its session is opened, results and
   * messages that arrive are kept for its first message.
   */
  leaveInterrupted(to: "starting" | "queued" | "held", now: string) {
    if (this.settled || this.info.status !== "interrupted") return;
    this.restarting = true;
    this.record("system", "resumed after the app restarted");
    this.setStatus(to, now);
  }

  /** An agent that is being resumed waits for a slot. */
  queueForRestart(now: string) {
    if (this.settled || !this.restarting || !["starting", "held"].includes(this.info.status)) return;
    this.setStatus("queued", now);
  }

  /** A Master that was never opened goes back to waiting for its first message, like a new one for a workflow run. */
  becomeDormant() {
    if (this.settled || this.info.status !== "interrupted") return;
    this.restarting = false;
    this.dormant = true;
    this.record("system", "resumed after the app restarted");
    this.setStatus("idle", "waiting for a message");
  }

  /**
   * Opens the session of a resumed agent that had one: the SDK option `resume` continues it. The first message is
   * "The app was restarted. A command that was running at that moment was cut off: run it again if you still need its result. Continue where you stopped." (with the wait_agent hint when children are not closed),
   * followed by what was kept (results of children, messages). When the user's message resumed the agent, that
   * message replaces the first line.
   */
  startResumed(fromUser: boolean) {
    if (this.settled) return;
    this.started = true;
    this.restarting = false;
    this.resumeFrom = this.info.sessionId;
    const roleRestart = this.roleRestart;
    this.roleRestart = null;
    const options = this.buildOptions();
    this.q = this.openSession(options);
    void this.pump(this.q);
    const open = this.host.childrenOf(this).some((c) => !CLOSED.includes(c.status));
    const hint = (this.role.metalTools as string[]).includes("wait_agent") && open ? " Call wait_agent for the agents you started." : "";
    if (roleRestart) {
      // A restart with the current role: an agent that was mid-turn or paused is told; an idle one gets nothing and stays idle.
      const waiting = this.pausedWhileWaiting;
      this.pausedWhileWaiting = false;
      const note = roleRestart.busy ? ROLE_RESTART_NOTE : roleRestart.wasPaused ? `You were paused by the user. ${ROLE_RESTART_NOTE}` : null;
      const head = note === null ? [] : [`${note}${waiting ? hint : ""}`];
      const input = [...this.held.splice(0), ...this.kept.splice(0)];
      if (head.length > 0 || input.length > 0) {
        const notes = head.length > 0 ? this.mcpUnavailable.map(unavailableNote) : [];
        // The user's message that resumed a paused agent goes with it; messages queued before the restart wait for the end of the turn.
        if (roleRestart.wasPaused && fromUser && this.queue.length > 0) this.flushQueue([...head, ...input], notes);
        else this.deliver([...head, ...input, ...notes].join("\n\n"));
      } else if (this.queue.length > 0) {
        this.flushQueue();
      } else {
        this.setStatus("idle", "waiting for a message");
      }
      return;
    }
    const head = fromUser ? (hint ? `The app was restarted.${hint}` : null) : `The app was restarted. A command that was running at that moment was cut off: run it again if you still need its result. Continue where you stopped.${hint}`;
    const notes = this.mcpUnavailable.map(unavailableNote);
    const before = [...(head === null ? [] : [head]), ...this.held.splice(0)];
    if (this.queue.length > 0) this.flushQueue(before, notes);
    else this.deliver([...before, ...notes].join("\n\n"));
  }

  /**
   * The sidecar is closing: the session is closed and the agent is left `interrupted` (its input that was not
   * delivered stays in `pendingInput`). Nothing is sent to the agent that started it.
   */
  suspend() {
    if (this.settled) return;
    this.record("system", "interrupted when the app closed");
    this.clearGrace();
    this.dropStream();
    this.settled = true;
    this.resuming = false;
    this.restarting = false;
    this.pausing = false;
    this.interruptResult?.();
    this.input.close();
    try {
      this.q?.close();
    } catch {
      // already closed
    }
    this.clearBackground();
    this.setStatus("interrupted", "interrupted when the app closed");
  }

  /** Delivers a message into the running session. */
  send(text: string, from: string) {
    if (from === "you") {
      this.sendFromUser(text, [], false);
      return;
    }
    this.push(text, from, from === "you" || this.info.parentId === null ? text : `[Message from ${from}]\n${text}`);
  }

  /**
   * Delivers a question from another agent. A call blocked on a child (spawn_agent, wait_agent)
   * cannot see new input until it returns, so it returns early with the question instead and
   * the input is left alone. Any other agent gets the question as a tagged message.
   */
  deliverQuestion(q: IncomingQuestion) {
    if (this.settled) throw new Error(`${this.info.name} has finished`);
    const slot = this.blockedOnChild.find((b) => b.target.owns(q.askerId)) ?? this.blockedOnChild[0];
    if (slot && this.info.status !== "paused" && !this.resuming) {
      this.blockedOnChild.splice(this.blockedOnChild.indexOf(slot), 1);
      this.record("user", `Question ${q.id}: ${q.text}`, { from: q.askerName });
      slot.wake(slot.target.earlyText(q));
      return;
    }
    this.push(`Question ${q.id}: ${q.text}`, q.askerName, `[Question ${q.id} from ${q.askerName}]\n${q.text}\nAnswer with the reply tool, id "${q.id}".`);
  }

  private push(recordText: string, from: string, inputText: string, attachments: Attachment[] = []) {
    if (this.settled) throw new Error(`${this.info.name} has finished`);
    this.record("user", recordText, { from, attachments });
    if (this.dormant) {
      const first = this.held.length === 0;
      this.held.push(inputText);
      if (first) this.host.wakeRequested(this);
      return;
    }
    if (this.started && (this.info.status === "paused" || this.resuming)) {
      this.kept.push(inputText); // paused: recorded now, delivered with the resume message
      this.host.inputKept?.(this);
      return;
    }
    if (!this.started) {
      this.held.push(inputText); // queued, paused or interrupted before it was opened: recorded now, delivered at the start
      this.host.inputKept?.(this);
      return;
    }
    // Input left in the queue by a usage limit goes out with the next message.
    if (this.queue.length > 0 && this.canTakeInput) this.flushQueue([inputText]);
    else this.deliver(inputText, attachments);
  }

  // ---- messages from the user: the queue ---------------------------------------

  /** True when a message can go into the session now: it is opened, idle and between turns. */
  private get canTakeInput(): boolean {
    return this.started && !this.dormant && !this.restarting && !this.resuming && this.info.status === "idle" && !this.turnOpen;
  }

  /** The messages that wait for this agent, oldest first. */
  queueItems(): QueuedMessage[] {
    return this.queue.map((q) => ({ ...q, attachments: q.attachments.map((a) => ({ ...a })) }));
  }

  private queueChanged() {
    this.host.queueChanged?.(this);
  }

  /**
   * A message from the user. An agent that is idle gets it at once; any other (mid-turn, waiting for approval, paused, starting,
   * queued, held, interrupted, restarting) keeps it in its queue and gets it, with what else is queued, when its turn ends or
   * when its session opens. The `user` line is recorded at delivery. With `now` the message goes to the front and the running
   * turn is interrupted; its result delivers the queue. A dormant agent is woken. Returns the queued item.
   */
  sendFromUser(text: string, attachments: Attachment[], now: boolean): QueuedMessage {
    if (this.settled) throw new Error(`${this.info.name} has finished`);
    const item: QueuedMessage = { id: this.host.newQueueId?.() ?? `q${++this.localQueueId}`, text, attachments: attachments.map((a) => ({ ...a })), time: localTime() };
    if (!this.dormant && this.queue.length === 0 && this.canTakeInput) {
      // Nothing waits for it: no trip through the queue (the app would show the message in its tray for an instant).
      this.record("user", text, { from: "you", attachments: item.attachments });
      this.deliver(text, item.attachments);
      return item;
    }
    if (now) this.queue.unshift(item);
    else this.queue.push(item);
    this.queueChanged();
    if (this.dormant) {
      this.host.wakeRequested(this);
      return item;
    }
    if (this.canTakeInput) this.flushQueue();
    else if (now) this.interruptForQueue();
    return item;
  }

  /** An item of the queue goes to the front and its turn is interrupted. Throws when the item is gone. */
  queueSendNow(id: string) {
    const i = this.queue.findIndex((q) => q.id === id);
    if (i < 0) throw new Error("that message is no longer queued");
    const [item] = this.queue.splice(i, 1);
    this.queue.unshift(item!);
    this.queueChanged();
    if (this.canTakeInput) this.flushQueue();
    else this.interruptForQueue();
  }

  queueEdit(id: string, text: string) {
    const item = this.queue.find((q) => q.id === id);
    if (!item) throw new Error("that message is no longer queued");
    item.text = text;
    this.queueChanged();
  }

  queueRemove(id: string) {
    const i = this.queue.findIndex((q) => q.id === id);
    if (i < 0) throw new Error("that message is no longer queued");
    this.queue.splice(i, 1);
    this.queueChanged();
  }

  /** Interrupts the turn in progress so that the queue is delivered when its result arrives. Nothing to interrupt in any other state. */
  private interruptForQueue() {
    if (!this.q || !this.turnOpen || !["running", "needs_approval"].includes(this.info.status)) return;
    this.interrupt().catch(() => {});
  }

  /**
   * Delivers everything that is queued as one message, in order, with `before` and `after` around it, and records a `user` line per
   * item now. Nothing queued and nothing around it: `fallback` is sent instead (when given).
   */
  private flushQueue(before: string[] = [], after: string[] = [], fallback?: string) {
    const items = this.queue.splice(0);
    for (const it of items) this.record("user", it.text, { from: "you", attachments: it.attachments });
    if (items.length > 0) this.queueChanged();
    const text = [...before, ...items.map((i) => i.text), ...after].filter((t) => t !== "").join("\n\n");
    const attachments = items.flatMap((i) => i.attachments);
    if (text === "" && attachments.length === 0 && fallback) this.deliver(fallback);
    else this.deliver(text, attachments);
  }

  /** Keeps a delivery (a child's result, an answer) for the resume of a paused or interrupted agent. False when the agent is neither. */
  keepIfPaused(label: string, text: string, from: string): boolean {
    if (this.settled || !(this.info.status === "paused" || this.resuming || this.info.status === "interrupted" || this.restarting)) return false;
    this.push(`${label}: ${text}`, from, `[${label}]\n${text}`);
    return true;
  }

  private deliver(inputText: string, attachments: Attachment[] = []) {
    this.pushesSinceResult += 1;
    this.repliesSincePush = 0;
    this.clearGrace();
    this.interrupted = false;
    this.turnOpen = true;
    this.input.push(inputText, attachments);
    // A message does not unblock a call that waits for the user's approval.
    if (this.waitingApprovals.length === 0) this.setStatus("running", "thinking");
  }

  async interrupt() {
    if (this.settled || !this.q) return;
    this.interrupted = true;
    this.flushDeltas();
    await this.q.interrupt();
  }

  /**
   * The user pauses the agent. A running agent's turn is interrupted (its result is not taken as an end or a
   * failure); an agent that was never opened stays unopened. The status is `paused` at once; the promise
   * resolves when the interrupted turn has ended. Throws "<Name> is not running." in any other state.
   */
  pause(): Promise<void> {
    if (!this.canPause) throw new Error(`${this.info.name} is not running.`);
    this.record("system", "paused by you");
    this.resuming = false;
    this.setStatus("paused", "paused by you");
    if (!this.started) return Promise.resolve();
    this.pausedWhileWaiting ||= this.blockedOnChild.length > 0;
    this.blockedOnChild.splice(0); // the interrupted calls are gone; the agent holds no slot while paused anyway
    this.interrupted = true;
    this.pausing = this.turnOpen;
    this.clearGrace();
    this.pushesSinceResult = 0;
    this.pauseDone = this.endTurnForPause();
    return this.pauseDone;
  }

  private async endTurnForPause() {
    const ended = this.turnOpen ? new Promise<void>((resolve) => (this.interruptResult = resolve)) : null;
    try {
      await this.q?.interrupt();
    } catch {
      // the session is closed
    }
    if (ended) {
      let timer: ReturnType<typeof setTimeout> | undefined;
      await Promise.race([ended, new Promise<void>((resolve) => (timer = setTimeout(resolve, PAUSE_WAIT_MS)))]);
      clearTimeout(timer);
    }
    this.interruptResult = null;
    this.pausing = false;
  }

  /** Resolves when the turn that `pause` interrupted has ended. */
  pauseSettled(): Promise<void> {
    return this.pauseDone;
  }

  /**
   * The user resumed a paused agent: it leaves `paused` for `to` (`queued`, `held` or `starting`). An agent that was
   * opened keeps what arrives until `continueAfterPause` (it must first get a slot).
   */
  unpause(to: "queued" | "held" | "starting", now: string) {
    if (this.settled || this.info.status !== "paused") return;
    this.record("system", "resumed by you");
    if (this.started) this.resuming = true;
    this.setStatus(to, now);
  }

  /**
   * An opened agent that was resumed has a slot: it gets one message, "You were paused ..." followed by what was
   * kept. `fromUser` is set when the user's own message resumed it; that message is among the kept ones and
   * replaces the "Continue where you stopped" line.
   */
  continueAfterPause(fromUser: boolean) {
    if (this.settled || !this.resuming) return;
    this.resuming = false;
    const open = this.host.childrenOf(this).some((c) => !["done", "error", "stopped"].includes(c.status));
    const hint = this.pausedWhileWaiting && (this.role.metalTools as string[]).includes("wait_agent") && open ? " Call wait_agent for the agents you started." : "";
    this.pausedWhileWaiting = false;
    const head = fromUser ? (hint ? `You were paused by the user.${hint}` : null) : `You were paused by the user. Continue where you stopped.${hint}`;
    this.flushQueue([...(head === null ? [] : [head]), ...this.kept.splice(0)], [], "You were paused by the user. Continue where you stopped.");
  }

  stop(reason = "stopped by the user") {
    if (this.settled) return;
    this.record("system", reason);
    this.settle("stopped", reason, reason);
  }

  // ---- session set-up ------------------------------------------------------

  private buildOptions(): Options {
    const role = this.role;
    const metalNames = [...role.metalTools, ...(this.reportsItems ? ["report_items"] : [])].map((t) => METAL_PREFIX + t);
    const options: Options = {
      model: this.info.model,
      cwd: this.info.cwd,
      // The shell returns to the agent's folder after every command, so the permission check reads
      // relative paths from the folder the command really runs in.
      env: buildEnv(this.account.configDir, { CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR: "1" }),
      settingSources: role.settingSources,
      // Commits and pull requests made by an agent carry no Claude attribution trailer: the roles
      // say "no co-author line" and Metal attributes commits to the agent itself (lines.ts).
      settings: { attribution: { commit: "", pr: "" } },
      strictMcpConfig: true,
      tools: role.tools,
      // Only the orchestration tools are allowed by the SDK itself. Every other call passes
      // through the hook and canUseTool below, so the role's rules are applied in one place.
      allowedTools: metalNames,
      // Agents are spawned through spawn_agent only, never through the built-in subagent tool.
      disallowedTools: ["Task", "Agent"],
      permissionMode: "default",
      // A session restarted with its current role renders the prompt fresh: the SDK otherwise reuses the one it recorded.
      systemPrompt: this.freshPrompt
        ? role.promptMode === "replace"
          ? { type: "custom", prompt: this.prompt(), snapshot: false }
          : { type: "preset", preset: "claude_code", append: this.prompt(), snapshot: false }
        : role.promptMode === "replace"
          ? this.prompt()
          : { type: "preset", preset: "claude_code", append: this.prompt() },
      includePartialMessages: true,
      mcpServers: { ...this.mcpConfigs, ...(metalNames.length ? { metal: this.metalServer() } : {}) },
      hooks: {
        PreToolUse: [
          {
            hooks: [
              async (hookInput: any) => {
                const name = String(hookInput.tool_name ?? "");
                const input = (hookInput.tool_input ?? {}) as Record<string, unknown>;
                if (name.startsWith(METAL_PREFIX)) return {};
                if (isPreApproved(this.host.rulesFor(role), name, input, this.info.cwd)) {
                  return { hookSpecificOutput: { hookEventName: "PreToolUse" as const, permissionDecision: "allow" as const } };
                }
                return {
                  hookSpecificOutput: {
                    hookEventName: "PreToolUse" as const,
                    permissionDecision: "ask" as const,
                    permissionDecisionReason: `not pre-approved for role ${role.name}`,
                  },
                };
              },
            ],
          },
        ],
      },
      canUseTool: async (toolName, toolInput): Promise<PermissionResult> => {
        const input = toolInput as Record<string, unknown>;
        if (toolName.startsWith(METAL_PREFIX) || isPreApproved(this.host.rulesFor(role), toolName, input, this.info.cwd)) {
          return { behavior: "allow", updatedInput: input };
        }
        const decision = await this.awaitingApproval(summarizeCall(toolName, input), () => this.host.requestApproval(this, toolName, input));
        return decision === "allow"
          ? { behavior: "allow", updatedInput: input }
          : { behavior: "deny", message: "The user denied this call. Do not retry it; continue without it or report that it was denied." };
      },
    };
    if (role.effort) options.effort = role.effort;
    if (this.resumeFrom) options.resume = this.resumeFrom;
    return options;
  }

  /**
   * Shows `needs_approval` with `summary` while `ask` waits for the user, then restores the status.
   * Used for tool approvals and for the fan-out approval of spawn_agent.
   */
  async awaitingApproval<T>(summary: string, ask: () => Promise<T>): Promise<T> {
    const before = this.info.now;
    this.waitingApprovals.push(summary);
    if (this.info.status !== "paused") this.setStatus("needs_approval", summary);
    try {
      return await ask();
    } finally {
      this.waitingApprovals.splice(this.waitingApprovals.indexOf(summary), 1);
      if (!this.settled && this.info.status !== "paused") {
        const next = this.waitingApprovals.at(-1);
        if (next === undefined) this.setStatus("running", before);
        else this.setStatus("needs_approval", next);
      }
    }
  }

  /** Tells an agent with a shell which commands run without waiting, so it does not make the user approve routine reads. */
  private shellGuidance(): string {
    if (!this.role.tools.includes("Bash")) return "";
    const commands = this.host
      .rulesFor(this.role)
      .map((rule) => rule.match(/^Bash\((.*)\)$/s)?.[1])
      .filter((c): c is string => c !== undefined);
    if (commands.includes("**")) return ""; // the user allowed every shell command for this role
    const names = [...new Set(commands.map((c) => c.replace(/ \*$/, "")))];
    return [
      "Every wait costs the user's attention, so stay inside what is pre-approved whenever it gets the job done.",
      "Read, Grep and Glob inside your folder never wait: use them to read and search files instead of cat, grep, sed or find in the shell.",
      names.length ? `Shell commands that run without waiting: ${names.join(", ")}.` : "No shell command is pre-approved for your role.",
      "You may join them with pipes, &&, || and ;, start with cd to a folder inside yours, and add 2>/dev/null or 2>&1. Paths must be inside your folder, with no ~, variables, [..] or {..}; * and ? are fine. Loops, $(...), xargs, find, other redirects and anything not listed wait for the user. The shell returns to your folder after every command.",
    ].join(" ");
  }

  private prompt(): string {
    const has = (t: string) => (this.role.metalTools as string[]).includes(t);
    const lines = [
      this.role.prompt,
      "",
      "## Your place in this run",
      `You are ${this.info.name}, an agent with the role "${this.role.title}" in the Metal orchestrator.`,
      this.parent ? `You were started by ${this.parent.info.name}.` : "You were started by the user and talk to them directly.",
      this.role.canSpawn.length
        ? `You can start agents with these roles through the spawn_agent tool: ${this.role.canSpawn.join(", ")}. A spawned agent starts with no context, so give it a complete task. The tool returns when that agent has finished, with its result.${has("wait_agent") ? " It returns early, saying the agent has not finished, when that agent or another one asks you a question; answer it with reply, then call wait_agent with the agent's name to get its result." : ""}`
        : "You cannot start other agents.",
      this.parent
        ? "When your task is complete, call report_result once with everything your spawner needs. They see only that text."
        : "",
      has("ask_user") || has("ask_parent") || has("ask_agent")
        ? `Ask a question (${["ask_user", "ask_parent", "ask_agent"].filter(has).join(", ")}) only when you are blocked on a decision or a missing fact that you cannot find out yourself, never for progress updates. The tool waits for the answer, so ask once and be specific.`
        : "",
      has("reply")
        ? 'Questions from other agents reach you as "[Question qN from <name>]". Answer each with the reply tool, using its id, as soon as you can; the asker is waiting.'
        : "",
      "A tool call that your role does not pre-approve waits for the user's decision. If one is denied, do not retry it.",
      this.shellGuidance(),
    ];
    return lines.filter((l) => l !== "").join("\n");
  }

  /** One line per spawnable role: "name: description", or the name alone without a description. */
  private spawnableRoles(): string {
    if (!this.role.canSpawn.length) return "none";
    return this.role.canSpawn
      .map((name) => {
        const d = this.host.roleDescription(name);
        return d ? `${name}: ${d}` : name;
      })
      .join("\n");
  }

  private metalServer() {
    // The CLI runs calls to a tool one after another unless the tool is marked read-only. A call
    // that waits for a child must not hold up the next one, or agents could never run side by side.
    const PARALLEL = { annotations: { readOnlyHint: true } };
    const has = (t: string) => (this.role.metalTools as string[]).includes(t);
    const text = (s: string) => ({ content: [{ type: "text" as const, text: s }] });
    const tools = [];
    if (has("spawn_agent")) {
      tools.push(
        tool(
          "spawn_agent",
          `Start another agent and wait for its result. If the agent asks you a question before it has finished, this returns early with the question; answer it with reply and call wait_agent. Roles you may start:\n${this.spawnableRoles()}\nThe agent has no context beyond the task you write. To run several agents side by side, call this tool several times in one message.`,
          {
            role: z.string().describe("Role name"),
            task: z.string().describe("Complete, self-contained task description"),
            in_worktree_of: z.string().optional().describe("Agent id (for example \"a7.4\") of an agent that works on its own git branch: the new agent works in that agent's folder, on the same branch, instead of the project folder"),
          },
          async (args) => {
            try {
              const child = await this.host.spawnChild(this, args.role, args.task, args.in_worktree_of?.trim() || undefined);
              return text(await this.awaitChild(child));
            } catch (e) {
              return { ...text(`spawn_agent failed: ${(e as Error).message}`), isError: true };
            }
          },
          PARALLEL,
        ),
      );
    }
    if (has("workflow_list")) {
      tools.push(
        tool("workflow_list", "List the workflows you can run with workflow_run: name, where it comes from, what it is for and its steps.", {}, () => guarded("workflow_list", () => this.host.workflowList(this)), PARALLEL),
      );
    }
    if (has("workflow_read")) {
      tools.push(
        tool(
          "workflow_read",
          "Read the text of a workflow file as it is (the project's file, else the global one). The first line says which. Use it to see the form before you write one.",
          { name: z.string().describe("Workflow name from workflow_list") },
          (args) => guarded("workflow_read", () => this.host.workflowRead(this, args.name)),
          PARALLEL,
        ),
      );
    }
    for (const mode of ["create", "update"] as const) {
      if (!has(`workflow_${mode}`)) continue;
      const what =
        mode === "create"
          ? "Write a new workflow as .metal/workflows/<name>.yaml in the project. Refused when the project already has one of that name (use workflow_update). A global workflow of that name is overridden by it."
          : "Replace the text of the project's workflow of that name. Refused when the project has none (for a global one, workflow_create makes a project copy that overrides it).";
      tools.push(
        tool(
          `workflow_${mode}`,
          `${what} The file is checked first; when it is not valid nothing is written and the error says what to fix. The user must approve the workflow before its first run; workflow_run then asks them. Write a workflow only for steps worth repeating.\n${workflowFormat(this.host.roleNames())}`,
          { name: z.string().describe("Lowercase letters, digits and -, at most 40 characters, for example lint-sweep"), yaml: z.string().describe("The whole text of the file") },
          (args) => guarded(`workflow_${mode}`, () => this.host.workflowWrite(this, mode, args.name.trim(), args.yaml)),
          PARALLEL,
        ),
      );
    }
    if (has("workflow_run")) {
      tools.push(
        tool(
          "workflow_run",
          "Run a workflow (see workflow_list) and wait for it to end. Its agents work under you; steps that wait for the user's approval hold the run until the user answers. Returns the run's status, the result of each agent step that finished and notes of the steps that did not. If one of its agents asks you a question first, this returns early with the question; answer it with reply, then call workflow_status with the run id and wait true.",
          { name: z.string().describe("Workflow name from workflow_list"), input: z.string().optional().describe("Free text the steps get as input for this run: the goal, the task, what to look at") },
          async (args) => {
            try {
              return text(await this.awaitTarget(await this.host.workflowRun(this, args.name.trim(), args.input ?? "")));
            } catch (e) {
              return { ...text(`workflow_run failed: ${(e as Error).message}`), isError: true };
            }
          },
          PARALLEL,
        ),
      );
    }
    if (has("workflow_status")) {
      tools.push(
        tool(
          "workflow_status",
          "Show a workflow run: its status, each step's state and note, and the results of the steps that are done (cut to 2000 characters each). With wait true it waits for the run to end instead and returns what workflow_run returns; use that after answering a question that workflow_run returned early with.",
          { run_id: z.string().describe('Run id, for example "w3"'), wait: z.boolean().optional() },
          async (args) => {
            try {
              const id = args.run_id.trim();
              if (args.wait) return text(await this.awaitTarget(this.host.workflowWaitable(this, id)));
              return text(this.host.workflowStatus(this, id));
            } catch (e) {
              return { ...text(`workflow_status failed: ${(e as Error).message}`), isError: true };
            }
          },
          PARALLEL,
        ),
      );
    }
    if (has("agent_status")) {
      tools.push(
        tool("agent_status", "List the agents you started, with their status and what each is doing.", {}, async () => {
          const rows = this.host.childrenOf(this).map((a) => `${a.name} (${a.role}): ${a.status} - ${a.now}`);
          return text(rows.length ? rows.join("\n") : "You have not started any agents.");
        }),
      );
    }
    if (has("wait_agent")) {
      tools.push(
        tool(
          "wait_agent",
          "Wait for the result of an agent you started, by its name (for example \"Explorer #1\"). Returns at once if it has finished. Returns early when it, or another agent, asks you a question.",
          { agent: z.string().describe('Display name, for example "Explorer #1"') },
          async (args) => {
            const child = this.host.childByName(this, args.agent);
            if (!child) {
              const names = this.host.childrenOf(this).map((a) => a.name);
              return { ...text(`wait_agent failed: you did not start an agent named "${args.agent}". Your agents: ${names.join(", ") || "none"}.`), isError: true };
            }
            return text(await this.awaitChild(child));
          },
          PARALLEL,
        ),
      );
    }
    if (has("ask_user")) {
      tools.push(
        tool("ask_user", "Ask the user a question and wait for the answer. Use it only when blocked on a decision or a fact only the user has.", { question: z.string() }, (args) =>
          this.ask({ kind: "user" }, args.question),
        ),
      );
    }
    if (has("ask_parent")) {
      tools.push(
        tool(
          "ask_parent",
          "Ask the agent that started you a question and wait for the answer. Use it only when blocked on a decision or a fact your task does not give you. Without a parent, this asks the user.",
          { question: z.string() },
          (args) => this.ask({ kind: "parent" }, args.question),
        ),
      );
    }
    if (has("ask_agent")) {
      tools.push(
        tool(
          "ask_agent",
          'Ask another open agent a question, by display name (for example "Explorer #1"), and wait for the answer. Use it only when blocked on something that agent knows.',
          { agent: z.string().describe("Display name of the agent"), question: z.string() },
          (args) => this.ask({ kind: "agent", name: args.agent }, args.question),
        ),
      );
    }
    if (has("reply")) {
      tools.push(
        tool(
          "reply",
          "Answer a question you received (it arrives as [Question qN from ...]). The asker is waiting for it.",
          { id: z.string().describe('Question id, for example "q3"'), answer: z.string() },
          async (args) => {
            try {
              return text(this.host.replyQuestion(this, args.id.trim(), args.answer));
            } catch (e) {
              return { ...text(`reply failed: ${(e as Error).message}`), isError: true };
            }
          },
        ),
      );
    }
    const guarded = async (name: string, fn: () => string) => {
      try {
        return text(fn());
      } catch (e) {
        return { ...text(`${name} failed: ${(e as Error).message}`), isError: true };
      }
    };
    const scope = z.enum(["shared", "role"]).optional().describe('"shared" (default): notes for every agent. "role": the memory of your own role.');
    if (has("memory_read")) {
      tools.push(
        tool("memory_read", "Read one note. Use the path from memory_search or from the lists you were given.", { scope, path: z.string().describe("Path of the note, for example decisions/auth.md") }, (args) =>
          guarded("memory_read", () => this.host.memoryRead(this, args.scope ?? "shared", args.path)), PARALLEL),
      );
    }
    if (has("memory_write")) {
      tools.push(
        tool(
          "memory_write",
          "Write a whole note (it replaces the file; read it first to change it). Paths are relative, end in .md and may have folders. Shared notes are for facts other agents will need later; role memory is for what the next agent of your role should know about this project.",
          { scope, path: z.string(), content: z.string().describe("The whole note, markdown, starting with a # title") },
          (args) => guarded("memory_write", () => this.host.memoryWrite(this, args.scope ?? "shared", args.path, args.content)),
        ),
      );
    }
    if (has("memory_search")) {
      tools.push(
        tool(
          "memory_search",
          "Search the notes (case-insensitive, over path and text). Returns paths, titles and matching lines. An empty query lists every note. Without a scope it searches the shared notes and your role's memory.",
          { query: z.string(), scope: scope },
          (args) => guarded("memory_search", () => this.host.memorySearch(this, args.query, args.scope)),
          PARALLEL,
        ),
      );
    }
    if (has("artifact_put")) {
      tools.push(
        tool(
          "artifact_put",
          "Save a long output (a plan, a report, a diff) as an artifact, a file the whole project can read by name, and pass its name instead of the content in your result and in the tasks and questions you send. Writes the whole file; an artifact with the same name is replaced. Names are relative paths such as plan-auth.md or reports/auth-map.md. Content is at most 1 MB.",
          {
            name: z.string().describe("For example plan-v2.md or reports/auth-map.md: letters, digits, . _ - and / between folders"),
            content: z.string().describe("The whole content"),
            kind: z.enum(["plan", "report", "diff", "other"]).optional().describe("Defaults to diff for .diff and .patch names, else other; an existing artifact keeps its kind"),
          },
          (args) => guarded("artifact_put", () => this.host.artifactPut(this, args.name, args.content, args.kind)),
        ),
      );
    }
    if (has("artifact_get")) {
      tools.push(
        tool(
          "artifact_get",
          "Read an artifact that someone handed you by name. Read it only when you need its content; do not copy it into other messages, pass its name. Returns at most 20000 characters at a time; when more remains the result says which offset to ask for next.",
          {
            name: z.string(),
            offset: z.number().int().min(0).optional().describe("Character offset to start at (default 0)"),
            limit: z.number().int().min(1).optional().describe("Characters to return (default and maximum 20000)"),
          },
          (args) => guarded("artifact_get", () => this.host.artifactGet(this, args.name, args.offset, args.limit)),
          PARALLEL,
        ),
      );
    }
    if (has("artifact_list")) {
      tools.push(
        tool(
          "artifact_list",
          "List the project's artifacts (files agents hand to each other by name): name, kind, who saved it last, size and time. Use it to find a name you were not given.",
          {},
          () => guarded("artifact_list", () => this.host.artifactList(this)),
          PARALLEL,
        ),
      );
    }
    const status = z.enum(["todo", "doing", "blocked", "done"]);
    if (has("task_create")) {
      tools.push(
        tool(
          "task_create",
          "Add a task to the project's task board. Returns its id. Use it to split a larger job into pieces that can be handed out and tracked.",
          { title: z.string().describe("At most 200 characters"), detail: z.string().optional(), owner: z.string().optional().describe('Agent id (for example "a7.4"), or "me" for yourself. Leave it out when nobody owns the task yet') },
          (args) => guarded("task_create", () => this.host.taskCreate(this, args)),
        ),
      );
    }
    if (has("task_update")) {
      tools.push(
        tool(
          "task_update",
          "Change a task on the board: its status, a short note (for example why it is blocked), its owner, title or detail. Moving a task to doing with no owner makes you the owner.",
          {
            id: z.number().int(),
            status: status.optional(),
            note: z.string().optional().describe("At most 2000 characters; an empty string clears it"),
            owner: z.string().optional().describe('Agent id (for example "a7.4"), "me" for yourself, or "none" for no owner. Setting status to doing with no owner also makes you the owner'),
            title: z.string().optional(),
            detail: z.string().optional(),
          },
          (args) => guarded("task_update", () => this.host.taskUpdate(this, args)),
        ),
      );
    }
    if (has("task_list")) {
      tools.push(
        tool("task_list", "List the tasks on the board: id, status, owner, title and note.", { status: status.optional() }, (args) => guarded("task_list", () => this.host.taskList(this, args.status)), PARALLEL),
      );
    }
    if (this.reportsItems) {
      tools.push(
        tool(
          "report_items",
          `Report the items that a later step of this workflow handles one at a time, one agent per item. Give one short string per item (at most ${MAX_ITEMS} items, each at most ${MAX_ITEM_CHARS} characters, no duplicates). An empty list means there is nothing to do. Calling it again replaces the list. Call it before you finish.`,
          { items: z.array(z.string()).describe("One short string per item") },
          (args) => guarded("report_items", () => this.host.reportItems(this, args.items)),
        ),
      );
    }
    if (has("report_result")) {
      tools.push(
        tool(
          "report_result",
          "Hand your final result to the agent that started you. Call it once, when the task is complete.",
          { result: z.string().describe("Everything the spawner needs to know") },
          async (args) => {
            this.reported = args.result;
            return text("Result recorded. End your turn now.");
          },
        ),
      );
    }
    return createSdkMcpServer({ name: "metal", version: process.env.METAL_VERSION ?? "0.0.0", tools });
  }

  // ---- questions and waiting -----------------------------------------------

  private async ask(target: AskTarget, question: string) {
    const fail = (message: string) => ({ content: [{ type: "text" as const, text: message }], isError: true });
    let asked: { waitingFor: string; answer: Promise<string> };
    try {
      asked = this.host.askQuestion(this, target, question);
    } catch (e) {
      return fail(`Question not sent: ${(e as Error).message}`);
    }
    const before = this.info.now;
    const waiting = `waiting for an answer from ${asked.waitingFor}`;
    this.setNow(waiting);
    try {
      return { content: [{ type: "text" as const, text: await asked.answer }] };
    } catch (e) {
      return fail((e as Error).message);
    } finally {
      if (this.info.now === waiting) this.setNow(before);
    }
  }

  /** Waits for a child's result. Returns early, with the question, when someone asks this agent something. */
  private awaitChild(child: AgentSession): Promise<string> {
    return this.awaitTarget({
      finished: child.finished,
      owns: (askerId) => askerId === child.info.id,
      earlyText: (q) => this.earlyReturnText(child, q),
    });
  }

  /** The same for anything with a result: a child, or a workflow run. */
  private async awaitTarget(target: Waitable): Promise<string> {
    const open = this.host.pendingQuestionsFor(this).find((q) => target.owns(q.askerId));
    if (open) return target.earlyText(open);
    let slot!: { target: Waitable; wake: (text: string) => void };
    const early = new Promise<{ early: string }>((resolve) => {
      slot = { target, wake: (t) => resolve({ early: t }) };
    });
    this.blockedOnChild.push(slot);
    this.host.slotsChanged();
    try {
      const r = await Promise.race([target.finished.then((done) => ({ done })), early]);
      return "done" in r ? r.done : r.early;
    } finally {
      const i = this.blockedOnChild.indexOf(slot);
      if (i >= 0) this.blockedOnChild.splice(i, 1);
      this.host.slotsChanged();
    }
  }

  private earlyReturnText(child: AgentSession, q: IncomingQuestion): string {
    const who = q.askerId === child.info.id ? "It asks" : `Meanwhile ${q.askerName} asks`;
    return `${child.info.name} has not finished. ${who} (question ${q.id}): ${q.text}\nAnswer with reply (id "${q.id}"), then call wait_agent("${child.info.name}") to get its result.`;
  }

  // ---- message loop --------------------------------------------------------

  private async pump(q: Query) {
    try {
      for await (const m of q) {
        if (this.settled || this.q !== q) break;
        this.handle(m as any);
      }
      // A query that was closed to be replaced (a restart with the current role) ends without ending the agent.
      if (!this.settled && this.q === q) this.settle("done", this.reported ?? this.lastText, "finished");
    } catch (e) {
      const message = (e as Error).message ?? String(e);
      if (!this.settled && this.q === q) {
        this.record("error", message);
        this.settle("error", `${this.info.name} failed: ${message}`, clip(message, 120));
      }
    }
  }

  private handle(m: any) {
    switch (m.type) {
      case "system":
        if (m.subtype === "init") {
          // Billing guard: a session that is not on the subscription login is closed at once.
          if (m.apiKeySource !== "none") {
            throw new BillingGuardError(
              `billing guard: this session reports API key source "${m.apiKeySource}" instead of a subscription login. The agent was stopped.`,
            );
          }
          if (this.info.sessionId !== m.session_id) {
            this.info.sessionId = m.session_id ?? null;
            this.host.agentChanged(this.info);
          }
        } else this.handleTask(m);
        return;
      case "stream_event":
        this.handleStream(m);
        return;
      case "rate_limit_event":
        this.host.rateLimit(this.account, m.rate_limit_info);
        return;
      case "assistant": {
        if (m.parent_tool_use_id) return;
        this.repliesSincePush += 1;
        this.clearGrace();
        this.host.usageSeen?.(this, String(m.message?.id ?? m.uuid ?? ""), m.message?.usage, typeof m.message?.model === "string" ? m.message.model : null);
        this.flushDeltas(); // what was streamed arrives before the finished line that replaces it
        for (const block of m.message?.content ?? []) {
          if (block.type === "text") {
            const blockId = this.nextTextBlock(String(m.message?.id ?? ""));
            if (block.text?.trim()) {
              this.lastText = block.text;
              this.record("assistant", block.text, { blockId });
              this.setNow("writing");
            }
          } else if (block.type === "tool_use") {
            const line = summarizeCall(block.name, block.input ?? {});
            const callId = typeof block.id === "string" ? block.id : null;
            this.host.toolUse?.(this, block);
            if (callId) this.host.toolCallStarted?.(this, { callId, tool: String(block.name ?? ""), input: block.input ?? {} });
            this.record("tool", line, { tool: block.name, callId });
            this.setNow(line);
          }
        }
        return;
      }
      case "user": {
        const content = m.message?.content;
        if (!Array.isArray(content)) return;
        let results = 0;
        for (const block of content) {
          if (block.type !== "tool_result") continue;
          results += 1;
          const callId = typeof block.tool_use_id === "string" ? block.tool_use_id : null;
          if (callId) this.host.toolResult?.(this, callId, block.is_error === true);
          const body = Array.isArray(block.content)
            ? block.content.map((c: any) => (c.type === "text" ? c.text : `<${c.type}>`)).join("\n")
            : String(block.content ?? "");
          if (callId) this.host.toolCallFinished?.(this, callId, body, block.is_error === true);
          if (block.is_error && this.pausing) this.record("tool_result", "stopped by the pause", { callId });
          else this.record(block.is_error ? "error" : "tool_result", clip(body, 400), { callId });
        }
        // The call is over: the agent is thinking again until its next call or reply.
        if (results > 0) this.setNow("thinking");
        return;
      }
      case "result": {
        this.flushDeltas();
        this.textBlocks.clear();
        this.interruptResult?.(); // a pause waits for the result of the turn it interrupted
        const pausedTurn = this.pausing;
        this.pausing = false;
        // Every result is recorded, also the one a pause stopped; the activity line carries the turn's number, tokens and time.
        const turn = this.host.turnResult?.(this, m);
        if (pausedTurn) {
          // The turn the pause stopped: nothing to show, the log already says "paused by you".
        } else if (m.subtype !== "success" && !this.interrupted) {
          this.record("error", `turn ended: ${m.subtype}`);
        } else if (turn) {
          const tokens = `${tokensShort(turn.tokens)} tokens`;
          const took = typeof m.duration_ms === "number" ? ` · ${durationShort(m.duration_ms)}` : "";
          this.record("result", this.interrupted ? `Turn ${turn.turn} interrupted · ${tokens}` : `Turn ${turn.turn} · ${tokens}${took}`);
        } else {
          this.record("result", this.interrupted ? "interrupted" : "turn finished");
        }
        // A message that arrived during this turn's last model call was not seen by it and gets
        // a turn of its own. Fewer than two replies since the push means that may be the case.
        const maybeUnanswered = this.pushesSinceResult >= 2 && this.repliesSincePush < 2 && !this.interrupted;
        const failed = m.subtype !== "success";
        if (maybeUnanswered) {
          this.pushesSinceResult = 1;
          // If no further turn starts, the message was answered after all.
          this.graceTimer = setTimeout(() => this.endOfTurn(failed, m.subtype), 20_000);
          return;
        }
        this.endOfTurn(failed, m.subtype);
        return;
      }
    }
  }

  // ---- streaming -------------------------------------------------------------

  /**
   * A partial message of the model. Text deltas of the main loop become `agent.delta`, at most ~30 a second; the finished
   * `assistant` line that follows carries the same block id and replaces them. Thinking, tool input and sub-agent streams are ignored.
   */
  private handleStream(m: any) {
    if (m.parent_tool_use_id) return;
    const ev = m.event;
    if (!ev || typeof ev !== "object") return;
    if (ev.type === "message_start" && typeof ev.message?.id === "string") this.streamMessage = ev.message.id;
    const msgId = typeof m.api_message_id === "string" ? m.api_message_id : this.streamMessage;
    if (typeof ev.index !== "number") return;
    if (ev.type === "content_block_start" && ev.content_block?.type === "text") {
      this.trackTextBlock(msgId, ev.index);
    } else if (ev.type === "content_block_delta" && ev.delta?.type === "text_delta" && typeof ev.delta.text === "string" && ev.delta.text !== "") {
      this.trackTextBlock(msgId, ev.index);
      this.queueDelta(`${msgId}:${ev.index}`, ev.delta.text);
    }
  }

  private trackTextBlock(msgId: string, index: number) {
    const list = this.textBlocks.get(msgId) ?? [];
    if (!list.includes(index)) list.push(index);
    this.textBlocks.set(msgId, list);
    if (this.textBlocks.size > 50) this.textBlocks.delete(this.textBlocks.keys().next().value!);
  }

  /** The block id for the next finished text block of a model message: the oldest streamed one not finished yet, else a counter. */
  private nextTextBlock(msgId: string): string {
    const list = this.textBlocks.get(msgId);
    const index = list?.shift();
    if (list && list.length === 0) this.textBlocks.delete(msgId);
    return index !== undefined ? `${msgId}:${index}` : `${msgId || "msg"}:t${++this.blockCounter}`;
  }

  private queueDelta(blockId: string, text: string) {
    if (this.settled) return;
    if (this.deltaBlock !== null && this.deltaBlock !== blockId) this.flushDeltas();
    this.deltaBlock = blockId;
    this.deltaText += text;
    this.setNow("writing");
    const wait = DELTA_MS - (Date.now() - this.lastDelta);
    if (wait <= 0) this.flushDeltas();
    else if (!this.deltaTimer) this.deltaTimer = setTimeout(() => this.flushDeltas(), wait);
  }

  /** Sends the text streamed since the last flush. */
  private flushDeltas() {
    if (this.deltaTimer) clearTimeout(this.deltaTimer);
    this.deltaTimer = null;
    if (this.deltaBlock !== null && this.deltaText !== "") {
      this.lastDelta = Date.now();
      this.host.agentDelta?.(this.info.id, this.deltaBlock, this.deltaText);
    }
    this.deltaBlock = null;
    this.deltaText = "";
  }

  /** The session is going away: streamed text that was not sent is dropped. */
  private dropStream() {
    if (this.deltaTimer) clearTimeout(this.deltaTimer);
    this.deltaTimer = null;
    this.deltaBlock = null;
    this.deltaText = "";
    this.textBlocks.clear();
  }

  // ---- background tasks ------------------------------------------------------

  /** The `task_*` and `background_tasks_changed` messages: the list is what the SDK last said, with description and start time filled in. */
  private handleTask(m: any) {
    switch (m.subtype) {
      case "task_started":
        if (typeof m.task_id === "string") {
          this.taskStarts.set(m.task_id, { description: String(m.description ?? ""), taskType: typeof m.task_type === "string" ? m.task_type : null, at: localTime() });
          if (this.taskStarts.size > 200) this.taskStarts.delete(this.taskStarts.keys().next().value!);
        }
        return;
      case "background_tasks_changed": {
        const next = new Map<string, { description: string; taskType: string | null; startedAt: string }>();
        for (const t of Array.isArray(m.tasks) ? m.tasks : []) {
          if (typeof t?.task_id !== "string" || t.ambient === true || this.stoppedTasks.has(t.task_id)) continue;
          const known = this.background.get(t.task_id);
          const start = this.taskStarts.get(t.task_id);
          next.set(t.task_id, {
            description: String(t.description ?? start?.description ?? known?.description ?? t.task_id),
            taskType: typeof t.task_type === "string" ? t.task_type : (start?.taskType ?? known?.taskType ?? null),
            startedAt: known?.startedAt ?? startTime(t.start_time) ?? start?.at ?? localTime(),
          });
        }
        this.setBackground(next);
        return;
      }
      case "task_updated": {
        const t = this.background.get(m.task_id);
        if (!t) return;
        const status = m.patch?.status;
        if (typeof status === "string" && ["completed", "failed", "killed", "stopped"].includes(status)) this.dropTask(m.task_id);
        else if (typeof m.patch?.description === "string" && m.patch.description !== t.description) {
          this.setBackground(new Map(this.background).set(m.task_id, { ...t, description: m.patch.description }));
        }
        return;
      }
      case "task_notification":
        this.dropTask(m.task_id);
        return;
    }
  }

  private dropTask(taskId: string) {
    if (!this.background.has(taskId)) return;
    const next = new Map(this.background);
    next.delete(taskId);
    this.setBackground(next);
  }

  private setBackground(next: Map<string, { description: string; taskType: string | null; startedAt: string }>) {
    const same = next.size === this.background.size && [...next].every(([id, t]) => {
      const old = this.background.get(id);
      return old !== undefined && old.description === t.description && old.taskType === t.taskType && old.startedAt === t.startedAt;
    });
    this.background = next;
    if (!same) this.host.backgroundChanged?.(this);
  }

  /** Closing the session ends its background tasks. */
  private clearBackground() {
    this.taskStarts.clear();
    this.stoppedTasks.clear();
    if (this.background.size === 0) return;
    this.background = new Map();
    this.host.backgroundChanged?.(this);
  }

  /** The background tasks of this agent that are running. */
  backgroundTasks(): BackgroundTask[] {
    return [...this.background].map(([taskId, t]) => ({ agentId: this.info.id, taskId, description: t.description, taskType: t.taskType, startedAt: t.startedAt }));
  }

  /**
   * Stops a background task. With `notify` the agent is told, like any note from Metal: a running turn gets it folded in, an idle agent
   * gets it at once (and starts a turn), a paused agent keeps it until it is resumed.
   */
  async stopBackgroundTask(taskId: string, notify: boolean) {
    const task = this.background.get(taskId);
    if (!task) throw new Error(`${this.info.name} has no running background task ${taskId}`);
    if (this.settled || !this.q) throw new Error(`${this.info.name}'s session is closed: its background tasks ended with it`);
    await this.q.stopTask(taskId);
    this.stoppedTasks.add(taskId);
    this.dropTask(taskId);
    this.record("system", `background task stopped by you: ${clip(task.description, 120)}`);
    if (!notify) return;
    const note = `The user stopped your background task '${task.description}'. Do not start it again unless asked.`;
    this.push(note, "metal", note); // a running or idle agent gets it now (an idle one starts a turn); a paused one when it is resumed
  }

  // ---- role restart ------------------------------------------------------------

  /** True when the role on disk differs from the one this session was opened with (`agent.updated` carries it). */
  setRoleStale(stale: boolean) {
    if (this.settled || this.info.roleStale === stale) return;
    this.info.roleStale = stale;
    this.host.agentChanged(this.info);
  }

  /**
   * The first half of "restart with the current role": the agent takes `role` and `model`, its session is closed (what a turn in
   * progress had running ends with it) and it waits, like an interrupted one, for `restartPrepared` / `startResumed` to open it again
   * with the same SDK session and a fresh system prompt. A paused agent stays paused. Returns whether the agent was mid-turn.
   */
  beginRoleRestart(role: Role, model: string): { busy: boolean; wasPaused: boolean } {
    if (this.settled) throw new Error(`${this.info.name} has finished`);
    const wasPaused = this.info.status === "paused";
    const busy = !wasPaused && (this.turnOpen || this.info.status === "running" || this.info.status === "needs_approval");
    this.record("system", "restarted with the current role settings");
    if (this.turnOpen) this.host.agentSettled?.(this); // what the cut turn had used is kept
    this.role = role;
    this.info.model = model;
    this.info.effort = role.effort;
    this.info.tools = [...role.tools, ...role.metalTools];
    this.roleSig = roleSignature(role, model);
    this.info.roleStale = false;
    this.clearGrace();
    this.flushDeltas();
    this.dropStream();
    this.pausedWhileWaiting ||= this.blockedOnChild.length > 0;
    this.blockedOnChild.splice(0); // the calls that waited went with the session
    this.turnOpen = false;
    this.pushesSinceResult = 0;
    this.repliesSincePush = 0;
    this.interrupted = false;
    this.resuming = false;
    this.pausing = false;
    this.interruptResult?.();
    const old = this.q;
    this.q = null; // the old query's pump ends without ending the agent
    this.input.close();
    this.input = new InputQueue();
    try {
      old?.close();
    } catch {
      // already closed
    }
    this.clearBackground();
    this.started = false;
    this.restarting = true;
    this.freshPrompt = true;
    this.roleRestart = { busy, wasPaused };
    if (wasPaused) this.host.agentChanged(this.info);
    else this.setStatus("starting", "restarting with the current role settings");
    return { busy, wasPaused };
  }

  // ---- bookkeeping ---------------------------------------------------------

  private clearGrace() {
    if (this.graceTimer) clearTimeout(this.graceTimer);
    this.graceTimer = null;
  }

  private endOfTurn(failed: boolean, subtype: string) {
    this.clearGrace();
    this.pushesSinceResult = 0;
    this.turnOpen = false;
    this.flushDeltas();
    if (this.settled) return;
    if (this.info.status === "paused") {
      // The turn the pause interrupted: the agent stays paused; it is neither finished nor failed.
      this.host.turnEnded(this);
      return;
    }
    if (this.queue.length > 0 && (this.persistent || this.interrupted || !failed)) {
      // Where the agent would become idle (or finish), what the user queued meanwhile goes in instead.
      this.host.turnEnded(this);
      this.flushQueue();
      return;
    }
    if (this.persistent || this.interrupted) {
      this.setStatus("idle", this.interrupted ? "interrupted, waiting for a message" : "waiting for a message");
      this.host.turnEnded(this);
      return;
    }
    if (failed && this.host.suspendOnLimit(this)) {
      this.setStatus("idle", "paused: usage limit");
      this.host.turnEnded(this);
      return;
    }
    this.settle(failed ? "error" : "done", this.reported ?? this.lastText ?? "", failed ? `ended: ${subtype}` : "finished");
  }

  private settle(status: AgentStatus, result: string, now: string) {
    if (this.settled) return;
    this.clearGrace();
    this.flushDeltas();
    this.settled = true;
    this.resuming = false;
    this.pausing = false;
    this.interruptResult?.();
    this.input.close();
    try {
      this.q?.close();
    } catch {
      // already closed
    }
    this.clearBackground();
    // What waited for the agent is dropped with it.
    if (this.queue.length > 0) {
      this.queue = [];
      this.queueChanged();
    }
    this.host.agentSettled?.(this);
    this.setStatus(status, now);
    const text = result || `${this.info.name} finished without a result.`;
    const extra = this.host.agentClosed(this, text);
    if (extra) extra.then((note) => this.resolveFinished(note ? `${text}\n\n${note}` : text), () => this.resolveFinished(text));
    else this.resolveFinished(text);
  }

  private setStatus(status: AgentStatus, now: string) {
    if (this.info.status === status && this.info.now === now) return;
    this.info.status = status;
    this.info.now = now;
    this.info.nowSince = localTime();
    this.host.agentChanged(this.info);
  }

  private setNow(now: string) {
    if (this.info.status !== "running" || this.info.now === now) return;
    this.info.now = now;
    this.info.nowSince = localTime();
    this.host.agentChanged(this.info);
  }

  private record(kind: EventKind, text: string, extra: { tool?: string; from?: string; blockId?: string | null; callId?: string | null; attachments?: Attachment[] } = {}) {
    const entry: AgentEvent = {
      agentId: this.info.id,
      seq: ++this.lastSeq,
      time: localTime(),
      kind,
      text,
      tool: extra.tool ?? null,
      from: extra.from ?? null,
      blockId: extra.blockId ?? null,
      callId: extra.callId ?? null,
      attachments: extra.attachments ? extra.attachments.map((a) => ({ ...a })) : [],
    };
    this.events.push(entry);
    this.host.agentEvent(entry);
  }
}

/** A task's start time (the SDK gives milliseconds or seconds since the epoch, or a date text) as local time; null when it is none of them. */
function startTime(v: unknown): string | null {
  const at = typeof v === "number" ? (v < 1e11 ? v * 1000 : v) : typeof v === "string" ? Date.parse(v) : NaN;
  return Number.isFinite(at) ? localTime(new Date(at)) : null;
}
