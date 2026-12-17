import { createHash } from "node:crypto";
import { localTime } from "./protocol";
// One agent = one Agent SDK session with streaming input.
import { createSdkMcpServer, query, tool, type McpServerConfig, type Options, type PermissionResult, type Query, type SDKUserMessage } from "@anthropic-ai/claude-agent-sdk";
import { z } from "zod";
import { buildEnv, type Account } from "./env";
import { clip, isPreApproved, summarizeCall } from "./permissions";
import { messageContent } from "./attachments";
import type { AgentEnding, AgentEvent, AgentInfo, AgentStatus, ArtifactKind, Attachment, BackgroundTask, EventKind, NoteScope, QueuedMessage, TaskStatus, Tier } from "./protocol";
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

/** One thing an agent started that is not over: what `report_result` is refused for and what its idle line says it waits for. */
export interface OpenWork {
  /** "Developer #2", "run w3", "an answer from Explorer #1". */
  label: string;
  /** An agent or a workflow run it started: `report_result` is refused while one is open. A question it asked does not block the report. */
  blocks: boolean;
}

/** What an agent needs from the orchestrator. */
/** What a capture tool returns: text, and the image as base64 PNG when it is small enough to show. */
export interface ToolOutput {
  text: string;
  image?: string;
}

export interface AgentHost {
  agentChanged(agent: AgentInfo): void;
  agentEvent(entry: AgentEvent): void;
  /** Resolves when the user decides. */
  requestApproval(agent: AgentSession, toolName: string, input: Record<string, unknown>, reason?: string): Promise<"allow" | "deny">;
  rulesFor(role: Role): readonly string[];
  /** Starts a child and returns it at once; its result reaches the parent as a message when it ends (see Orchestrator.deliverResult). */
  spawnChild(parent: AgentSession, roleName: string, task: string, inWorktreeOf?: string, taskId?: number, tier?: Tier, name?: string): Promise<AgentSession>;
  /** The description of a role from the role map; "" when it has none or the role is unknown. */
  roleDescription(roleName: string): string;
  childrenOf(agent: AgentSession): AgentInfo[];
  /** One of the agents `parent` started, by display name. */
  childByName(parent: AgentSession, name: string): AgentSession | undefined;
  /** What `agent` started that is not over: agents whose results are awaited, workflow runs, questions it asked, workflow step agents. */
  openWork(agent: AgentSession): OpenWork[];
  /** stop_agent: stops an agent `parent` started, with everything it started, and sends no result. Throws an Error with the tool's error text. Returns the line for the tool result. */
  stopChild(parent: AgentSession, name: string): string;
  /**
   * message_agent: a note for an agent `parent` started. Throws an Error with the tool's error text. Returns the line for the tool result.
   * An agent that has ended is reopened with the note (see Orchestrator.reopen): that is asynchronous, so the line then comes as a promise.
   */
  messageChild(parent: AgentSession, name: string, text: string): string | Promise<string>;
  /**
   * Registers a question, delivers it and returns at once; the outcome reaches the asker as a message. Throws with a message for the asker when it is refused.
   * An ended child of the asker is reopened first, which is asynchronous: the answer then comes as a promise.
   */
  askQuestion(asker: AgentSession, target: AskTarget, text: string): { id: string; waitingFor: string } | Promise<{ id: string; waitingFor: string }>;
  /** Answers a question addressed to `agent`. Returns a line for the tool result. */
  replyQuestion(agent: AgentSession, questionId: string, answer: string): string;
  /**
   * Called once when the agent has finished, failed or been stopped; `result` is what its spawner gets.
   * May return a paragraph that is added to that result (the state of the agent's worktree).
   */
  agentClosed(agent: AgentSession, result: string): Promise<string> | void;
  /**
   * The agent ended with input it had not read: `senders` are the names that sent its inbox entries (each once per entry; "Metal" and "you" among them),
   * `userMessages` how many messages of the user's queue were kept. The host tells the senders (see AgentSession.settle).
   */
  inputNotDelivered?(agent: AgentSession, senders: string[], userMessages: number): void;
  /** An agent's turn ended (it is idle again, or closed). */
  turnEnded(agent: AgentSession): void;
  /** Input was kept or held for `agent` (its inbox or held input changed): what survives a restart changed. */
  inputKept?(agent: AgentSession): void;
  /** Input arrived for a dormant agent (see AgentSpec.dormant): the host prepares it and starts its session. */
  wakeRequested(agent: AgentSession): void;
  /**
   * An idle agent has input and would start a turn: true when it may (a slot is free, or it is the Master, which is never gated).
   * False when it must wait: the host has then queued a wake entry and calls `agent.wakeNow()` when a slot is free. Absent: always true.
   */
  mayWake?(agent: AgentSession): boolean;
  /** The memory and task tools. They throw an Error whose message is the tool's error text. */
  memoryRead(agent: AgentSession, scope: NoteScope, path: string): string;
  memoryWrite(agent: AgentSession, scope: NoteScope, path: string, content: string): string;
  memoryDelete(agent: AgentSession, scope: NoteScope, path: string): string;
  memorySearch(agent: AgentSession, query: string, scope: NoteScope | undefined): string;
  artifactPut(agent: AgentSession, name: string, content: string, kind: ArtifactKind | undefined): string;
  artifactGet(agent: AgentSession, name: string, offset: number | undefined, limit: number | undefined): string;
  artifactList(agent: AgentSession): string;
  screenshotSubmit(agent: AgentSession, args: { path: string; screen: string; title?: string; note?: string; reference?: string; mockup?: string; wait?: boolean }): string | Promise<string>;
  screenshotUrl(agent: AgentSession, args: { url: string; screen: string; width?: number; height?: number; wait_ms?: number; title?: string; note?: string; reference?: string; mockup?: string; wait?: boolean }): Promise<ToolOutput>;
  screenshotWindow(agent: AgentSession, args: { app: string; window_title?: string; screen: string; title?: string; note?: string; reference?: string; mockup?: string; wait?: boolean }): Promise<ToolOutput>;
  screenshotList(agent: AgentSession): string;
  mockupSubmit(agent: AgentSession, args: { screen: string; html: string; title: string; note?: string; taskIds: number[]; width?: number; height?: number }): Promise<string>;
  mockupWait(agent: AgentSession): string | Promise<string>;
  mockupList(taskId?: number): string;
  taskCreate(agent: AgentSession, input: { title: string; detail?: string; owner?: string; needs?: number[]; files?: string[]; tier?: Tier; needs_design?: boolean }): string;
  taskUpdate(agent: AgentSession, input: { id: number; status?: TaskStatus; note?: string; owner?: string; title?: string; detail?: string; needs?: number[]; files?: string[]; tier?: Tier; needs_design?: boolean }): string;
  taskList(agent: AgentSession, status: TaskStatus | undefined): string;
  /** The workflow tools. They throw an Error whose message is the tool's error text. */
  workflowList(agent: AgentSession): string;
  /** The text of a workflow file, with a first line saying where it is. */
  workflowRead(agent: AgentSession, name: string): string;
  /** Writes the project's file after validating it; the user approves it before its first run. Returns the line for the tool result. */
  workflowWrite(agent: AgentSession, mode: "create" | "update", name: string, yaml: string): string;
  /** The names of the loaded roles, for the description of the tools that write workflows. */
  roleNames(): string[];
  /** The workflow_run call: starts a run with `agent` as the parent of its agents and returns the line for the tool result at once; a workflow the user has not approved yet first waits for their approval. The run's report reaches the agent as a message. */
  workflowRun(agent: AgentSession, name: string, input: string): Promise<string>;
  workflowStatus(agent: AgentSession, runId: string): string;
  /** The agent of a source step reports its items. Throws an Error whose message is the tool's error text. Returns the line for the tool result. */
  reportItems(agent: AgentSession, items: string[]): string;
  rateLimit(account: Account, info: unknown): void;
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
  /** The longest a `wait` call lasts, in minutes (the limit `maxWaitMinutes`). Absent: 120. */
  maxWaitMinutes?(): number;
}

/** What identifies a role for staleness: every setting and the prompt, with the model the agent really uses (an override replaces the role's). */
export function roleSignature(role: Role, model: string, effort: string | null | undefined = role.effort): string {
  const parts = [role.name, role.title, role.description, model, effort, role.account, role.tools, role.allowedTools, role.metalTools, role.mcpServers, role.settingSources, role.canSpawn, role.isolation, role.promptMode, role.prompt];
  return createHash("sha1").update(JSON.stringify(parts)).digest("hex");
}

/** At most this many `agent.delta` events a second per agent. */
const DELTA_MS = 1000 / 30;
/** What an agent that ended its turn without a result is told, once. */
export const NUDGE = "Your turn ended without a result. If the task is complete, call report_result. If not, call wait with what you are waiting for, or carry on.";
/** After this many timer wakes in a row in which the agent called no tool but `wait`, it is ended without a report. */
export const MAX_TIMER_WAKES = 20;
/** How long a finished background command waits for the session to start a turn by itself before Metal wakes the agent with its notice. */
const SELF_START_GRACE_MS = 3000;
/** How long Master, idle, waits after a child's result for more results before it starts a turn for all of them. */
export const RESULT_BATCH_MS = 5000;
/** Master compacts its conversation when it reaches this many tokens. Not a limit in settings: one value for every project. */
export const MASTER_COMPACT_TOKENS = 120_000;
/**
 * The SDK has no option for the compaction point itself: `settings.autoCompactWindow` is the model's window and the CLI compacts
 * `COMPACT_RESERVE` tokens below it (seen with `getContextUsage().autoCompactThreshold`: window 100000 gives 67000, 400000 gives 367000).
 */
const COMPACT_RESERVE = 33_000;
/** The first line of what a working agent is given at its next tool call (see `AgentSession.midTurnText`). */
const MID_TURN_ONE = "This arrived while you were working and takes effect now.";
const MID_TURN_MANY = "These arrived while you were working and take effect now.";
/** What the compaction summary of a Master must keep (`PreCompact` hook, answered through `systemMessage`). */
export const MASTER_COMPACT_HINT =
  "This is the conversation of Master, the coordinator of a team of agents. Keep: the user's goal and every decision they made; every open agent with its id, name and what it was asked; every task id with its state; branch and pull request names; and anything the user asked to be told later or to be done later. Drop tool output and the full reports of agents that have finished: one line each (name, what it did, how it ended) is enough.";

/** What an agent waits for after it called `wait`. `timed`: it gave minutes; `span` is the minutes waited (cut to the limit); `expiresMs` an epoch time. */
export interface WaitState {
  reason: string;
  timed: boolean;
  span: number;
  expiresMs: number;
}
/** The first message of a session restarted mid-turn. */
/** The `now` line of an idle agent that has input and waits for a slot (see `AgentSession.tryWake`). */
export const WAITS_FOR_SLOT = "has input, waits for a slot";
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
  /** The task on the board the agent works on (spawn_agent task_id); Metal keeps its status. */
  taskId?: number;
  /** A Master stays open between turns. Other agents finish after their task. */
  persistent: boolean;
  /**
   * The agent exists and is shown as idle, but its session is not opened: that happens when the first
   * input arrives (see `wakeRequested`). Nothing is sent to the model before that.
   */
  dormant?: boolean;
  model: string;
  /** The effort the agent runs with (a tier spec's, or the role's when absent) and its tier when not normal; see `resolveTier`. */
  effort?: string | null;
  tier?: Tier;
  /** The sidecar run that created the agent and the time it did. */
  run?: string | null;
  createdAt?: string | null;
  /** An agent read back from the store: `info` is what was stored (`interrupted` when it was open), `pending` the input not yet delivered, `lastSeq` the highest stored event seq. */
  restored?: { info: AgentInfo; pending: string[]; lastSeq: number; queue?: QueuedMessage[]; waiting?: WaitState | null; lostBackground?: string[]; worktreeEnd?: WorktreeEnd | null };
}

/** How the worktree of an ended agent was removed: because it had no commits and no changes, merged by the user, or removed by the user with force. */
export type WorktreeEnd = "empty" | "merged" | "discarded";

export class BillingGuardError extends Error {}

const METAL_PREFIX = "mcp__metal__";

/** The states `pause` accepts. */
const PAUSABLE: readonly AgentStatus[] = ["running", "needs_approval", "queued", "held", "starting"];
/** The states an agent is closed in. */
const CLOSED: readonly AgentStatus[] = ["done", "error", "stopped"];
/** How an ending reads in the label of a result and in the first message of a reopened agent. */
export const ENDING_LABEL: Record<AgentEnding, string> = { reported: "reported", unreported: "ended without a report", failed: "failed", stopped: "stopped" };
/** How long `pause` waits for the interrupted turn to report its result. */
const PAUSE_WAIT_MS = 5000;
/** How many senders of undelivered input an agent remembers. */
const INPUT_SENDERS_KEPT = 200;

export class AgentSession {
  readonly info: AgentInfo;
  readonly events: AgentEvent[] = [];
  /** Rebound by `beginRoleRestart`. */
  role: Role;
  readonly account: Account;
  readonly parent: AgentSession | null;
  /**
   * Resolves with the text handed back to the spawner. Never rejects. One promise for each episode: an agent that is reopened
   * (see `reopen`) gets a new one; the old one stays resolved with the old result.
   */
  get finished(): Promise<string> {
    return this.finishedPromise;
  }
  private finishedPromise: Promise<string>;

  private input = new InputQueue();
  private q: Query | null = null;
  private reported: string | null = null;
  private lastText = "";
  private settled = false;
  private started = false;
  /** Input that arrived before the session was opened (a queued agent), delivered by `start`. */
  private held: string[] = [];
  private interrupted = false;
  /** A turn is in progress (a message was delivered and its result has not come). */
  private turnOpen = false;
  /**
   * Input from other agents and from Metal (results, questions, notes) that arrived while the agent could not take it, already
   * recorded, in the form it is sent. It goes out in one message, with the user's queued messages, when the agent is idle
   * (`receive`, `flushQueue`): at once for an idle agent, at the end of the turn for a busy one, after the resume for a paused one.
   */
  private inbox: string[] = [];
  /** Entries of the inbox that a working agent gets at its next tool call (text messages from agents; see `receiveMessage`), as they are in the inbox. */
  private live: string[] = [];
  /** How long an idle Master waits for more results before it wakes (see `armBatch`); tests set it. */
  /** What new sessions use for `resultBatchMs`: the tests of everything else turn the batching off. */
  static resultBatchDefault = RESULT_BATCH_MS;
  resultBatchMs = AgentSession.resultBatchDefault;
  private batchTimer: ReturnType<typeof setTimeout> | null = null;
  /** The context size of the last model message of the main loop: input + cache read + cache creation tokens. */
  private lastContext: number | null = null;
  /** Who sent each input of the inbox and of `held` (see `receive`), newest last, at most INPUT_SENDERS_KEPT: `settle` tells the senders what was not read. */
  private senders: { input: string; from: string }[] = [];
  /** The nudge to report was sent and no other message since: a second turn end without a report settles the agent. */
  /** The paragraph Metal added to the result when the agent closed (the state of its worktree); null without one. */
  closingNote: string | null = null;
  private nudged = false;
  /** What the host found out before a resume (for example that its worktree folder had to be made again): goes into the first message of the resumed session. */
  private resumeNote: string | null = null;
  /** Set by `reopen` until the first message of the new episode is made (see `startResumed`): who reopened the agent and how it had ended. */
  private reopenedBy: { by: string; ending: AgentEnding | null; note: string | null } | null = null;
  /** Idle because the account's usage limit failed its turn: the inbox is kept until `resumeAfterLimit`. */
  private limitParked = false;
  /** An opened agent that was resumed and waits for a slot: new input is kept, not delivered. */
  private resuming = false;
  /** A wake was refused: the agent is idle with input and a wake entry waits in the host's queue. */
  private wakePending = false;
  /** What the refused wake meant to put before the inbox (the message of `resumeAfterLimit`). */
  private wakeHead: string[] = [];
  /** Called by the result of an interrupted turn; `pause` waits for it. */
  private interruptResult: (() => void) | null = null;
  private pauseDone: Promise<void> = Promise.resolve();
  /** From the pause request until the interrupted turn's result has arrived: what the stopped turn writes is not shown as a failure. */
  private pausing = false;
  /** Summaries of the calls waiting for the user, oldest first. */
  private waitingApprovals: string[] = [];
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
  /** Tasks that left the list (ended, or the list no longer named them), newest last: a `task_notification` for one of them is a background command's end. */
  private droppedTasks = new Set<string>();
  /** The notice of a background command that ended while no turn was open, until a turn starts (see `maybeSelfStart`) or the grace time passes. */
  private endedNote: { summary: string; outputFile: string | null } | null = null;
  private graceTimer: ReturnType<typeof setTimeout> | null = null;
  /** How long `endedNote` waits for a self-started turn; tests shorten it. */
  selfStartGraceMs = SELF_START_GRACE_MS;
  /** Set by the `wait` tool: the agent idles at the end of its turn until a message arrives or the time is up. */
  private waiting: WaitState | null = null;
  private waitTimer: ReturnType<typeof setTimeout> | null = null;
  /** The wake message of the timer waits, alone, to be delivered: the next turn is a timer turn. */
  private timerPending = false;
  /** The turn in progress was started by the timer alone. */
  private timerTurn = false;
  /** Timer turns in a row in which the agent called no tool but `wait`. */
  private timerStreak = 0;
  /** The turn in progress called a tool other than `wait`. */
  private otherTool = false;
  /** How many times the turn in progress called `wait` (reset when a turn starts or ends). */
  private waitCalls = 0;
  /** The descriptions of background commands that died with the session (the app closed, or the session was restarted): the next resume message says so. */
  private lostBackground: string[] = [];
  constructor(
    private host: AgentHost,
    spec: AgentSpec,
  ) {
    this.role = spec.role;
    this.account = spec.account;
    this.parent = spec.parent;
    this.persistent = spec.persistent;
    this.dormant = spec.dormant === true;
    this.finishedPromise = new Promise((r) => (this.resolveFinished = r));
    this.restored = spec.restored !== undefined;
    this.roleSig = roleSignature(spec.role, spec.model, spec.effort);
    if (spec.restored) {
      this.queue = (spec.restored.queue ?? []).map((q) => ({ ...q, attachments: q.attachments.map((a) => ({ ...a })) }));
      this.info = { ...spec.restored.info, tools: [...spec.restored.info.tools] };
      this.held = [...spec.restored.pending];
      this.lastSeq = spec.restored.lastSeq;
      this.waiting = spec.restored.waiting ?? null;
      this.lostBackground = [...(spec.restored.lostBackground ?? [])];
      this.worktreeEnd = spec.restored.worktreeEnd ?? null;
      this.info.waiting = null; // shown again when the agent is resumed and waits (see `resumeWaiting`)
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
      effort: spec.effort === undefined ? spec.role.effort : spec.effort,
      ...(spec.tier ? { tier: spec.tier } : {}),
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
      ending: null,
      waiting: null,
      taskId: spec.taskId ?? null,
      reopened: 0,
      contextTokens: null,
    };
    this.reportsItems = spec.reportsItems === true;
  }

  /** Alive: not closed and not waiting to be resumed after a restart. */
  get isOpen(): boolean {
    return !this.settled && this.info.status !== "interrupted";
  }

  /** The agent has ended (done, failed or stopped) and can be reopened (see `reopen`). */
  get isClosed(): boolean {
    return this.settled && CLOSED.includes(this.info.status);
  }

  /** The agent was reopened and has not started its new episode yet. */
  get isReopening(): boolean {
    return this.reopenedBy !== null;
  }

  /** Open when the sidecar ended: no session, can be resumed or stopped. */
  get isInterrupted(): boolean {
    return this.info.status === "interrupted";
  }

  /** Set when the worktree of this ended agent was removed under it, and why. Stored with the agent, not sent to the app; `reopen` reads it. */
  worktreeEnd: WorktreeEnd | null = null;

  /** Records how the worktree of this ended agent went away (null once it has a worktree again) and saves it. */
  setWorktreeEnd(end: WorktreeEnd | null) {
    if (this.worktreeEnd === end) return;
    this.worktreeEnd = end;
    this.host.agentChanged(this.info);
  }

  /** A Master stays open between turns; other agents finish after their task. */
  get isPersistent(): boolean {
    return this.persistent;
  }

  /** The input that was not delivered yet, in the form it is sent to the session. */
  pendingInput(): string[] {
    return [...this.inbox, ...this.held];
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

  /** A sentence for the message that resumes this agent (after a restart or a pause), kept until that message is sent. */
  noteForResume(text: string) {
    if (text) this.resumeNote = this.resumeNote ? `${this.resumeNote} ${text}` : text;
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
    this.restarting = false; // an agent that was resumed or reopened without a session of its own starts here
    this.reopenedBy = null;
    const options = this.buildOptions();
    this.q = this.openSession(options);
    void this.pump(this.q);
    // A dormant agent woken by an input has no first message: that input, held until now, is its first one.
    if (firstMessage === null && this.held.length > 0) this.held[0] = this.firstMessage(this.held[0]!);
    // Everything that is waiting goes out as one message: the first message, what arrived before the session opened, what the user queued.
    const before: string[] = [];
    let attachments: Attachment[] = [];
    if (firstMessage !== null) {
      const full = this.firstMessage(firstMessage);
      // The user's own message is shown as typed; the start notes go to the agent only.
      if (from === "you") {
        attachments = this.firstAttachments.splice(0);
        this.record("user", firstMessage, { from, attachments });
        before.push(full);
      } else {
        this.record("user", full, { from });
        before.push(this.parent ? `[Message from ${from}]\n${full}` : full);
      }
    }
    const noteFor = firstMessage === null && this.held.length === 0 ? this.startNoteList() : [];
    before.push(...this.held.splice(0));
    // What the user wrote while the agent was starting or waiting for a slot (or woke it) is part of it; a woken agent's start notes go with it.
    if (this.queue.length > 0 || this.inbox.length > 0) this.flushQueue(before, noteFor, undefined, attachments);
    else if (before.length > 0) this.deliver(before.join("\n\n"), attachments);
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
   * "The app was restarted. A command that was running at that moment was cut off: run it again if you still need its result. Continue where you stopped." (with a hint that the agents it started are still open, when they are),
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
    const resumeNote = this.resumeNote;
    this.resumeNote = null;
    const options = this.buildOptions();
    this.q = this.openSession(options);
    void this.pump(this.q);
    if (this.reopenedBy) {
      // A reopened agent: it is told it had ended and who wrote to it, then gets what was kept for it (input it never read), then the new message.
      const { by, ending, note } = this.reopenedBy;
      this.reopenedBy = null;
      const how = ending === null ? "finished" : ENDING_LABEL[ending];
      const reports = (this.role.metalTools as string[]).includes("report_result");
      const head = `You had ended (${how}). ${by === "you" ? "The user" : by} reopened you.${note ? ` ${note}` : ""}${resumeNote ? ` ${resumeNote}` : ""} Your earlier result was delivered; do what is asked below${reports ? " and call report_result again with what is new" : ""}.`;
      const before = [head, ...this.held.splice(0), ...this.inbox.splice(0)];
      const notes = this.mcpUnavailable.map(unavailableNote);
      if (this.queue.length > 0) this.flushQueue(before, notes);
      else this.deliver([...before, ...notes].join("\n\n"));
      return;
    }
    const hint = this.openChildrenHint();
    const lost = this.takeLostNote();
    if (roleRestart) {
      // A restart with the current role: an agent that was mid-turn or paused is told; an idle one gets nothing and stays idle
      // (and keeps waiting, when it waited); one whose background command died with the old session is told so.
      const note = roleRestart.busy ? ROLE_RESTART_NOTE : roleRestart.wasPaused ? `You were paused by the user. ${ROLE_RESTART_NOTE}` : null;
      const head = note === null && lost === "" && !resumeNote ? [] : [`${note === null ? "" : `${note}${hint}`}${lost}${resumeNote ? ` ${resumeNote}` : ""}`.trim()];
      const input = [...this.held.splice(0), ...this.inbox.splice(0)];
      if (head.length > 0 || input.length > 0) {
        const notes = head.length > 0 ? this.mcpUnavailable.map(unavailableNote) : [];
        // The user's message that resumed a paused agent goes with it; messages queued before the restart wait for the end of the turn.
        if (roleRestart.wasPaused && fromUser && this.queue.length > 0) this.flushQueue([...head, ...input], notes);
        else this.deliver([...head, ...input, ...notes].join("\n\n"));
      } else if (this.queue.length > 0) {
        this.flushQueue();
      } else if (!this.resumeWaiting()) {
        this.setStatus("idle", "waiting for a message");
      }
      return;
    }
    // An agent that was waiting, with nothing for it to read, goes on waiting: its timer is armed again. An expired wait wakes it at once.
    const expired = this.waiting !== null && this.waiting.expiresMs <= Date.now();
    if (!fromUser && !expired && lost === "" && this.held.length === 0 && this.inbox.length === 0 && this.queue.length === 0 && this.resumeWaiting()) return;
    const wake = expired ? this.waitWake(this.waiting!) : null;
    if (wake) this.record("user", wake.recorded, { from: "Metal" });
    const extra = resumeNote ? ` ${resumeNote}` : "";
    const head = fromUser ? (hint || lost || extra ? `The app was restarted.${hint}${lost}${extra}` : null) : `The app was restarted. A command that was running at that moment was cut off: run it again if you still need its result. Continue where you stopped.${hint}${lost}${extra}`;
    const notes = this.mcpUnavailable.map(unavailableNote);
    const before = [...(head === null ? [] : [head]), ...this.held.splice(0), ...this.inbox.splice(0), ...(wake ? [wake.input] : [])];
    if (this.queue.length > 0) this.flushQueue(before, notes);
    else this.deliver([...before, ...notes].join("\n\n"));
  }

  /** " Agents you started are still open; their results will arrive as messages." when the role can start agents and some of them are not closed. */
  private openChildrenHint(): string {
    if (!(this.role.metalTools as string[]).includes("spawn_agent")) return "";
    const open = this.host.childrenOf(this).some((c) => !CLOSED.includes(c.status));
    return open ? " Agents you started are still open; their results will arrive as messages." : "";
  }

  /**
   * An agent that has ended (done, failed or stopped) is opened again by `by` (an agent's name, or "you" for the user): the same agent
   * with the same id, name, role, account, folder and branch, and the same SDK session when it had one. It leaves its ended state for
   * `starting`, like an interrupted one that is resumed: the host then runs `restartPrepared` / `startResumed`, which opens the session
   * with a message saying it had ended. Input it never read (`pendingInput`) is kept and goes into that message. `storedSeq` is the
   * highest seq of its stored log (an agent read back from an earlier run has none in memory), so new lines follow the old ones.
   * `wait` is the `now` line of an agent that must wait for a slot (the host ran the gate): it goes straight to `queued`, so it never
   * holds a slot it has not been given. `note` is one sentence for its opening message (what changed while it was ended).
   */
  reopen(by: string, storedSeq: number, opts: { wait?: string | null; note?: string | null } = {}) {
    if (!this.isClosed) throw new Error(`${this.info.name} has not ended`);
    this.lastSeq = Math.max(this.lastSeq, storedSeq);
    this.reopenedBy = { by, ending: this.info.ending ?? null, note: opts.note ?? null };
    this.settled = false;
    this.reported = null;
    this.lastText = "";
    this.nudged = false;
    this.interrupted = false;
    this.closingNote = null;
    this.held.unshift(...this.inbox.splice(0)); // what it never read goes first, before whatever arrives from now on
    this.info.ending = null;
    this.info.reopened = (this.info.reopened ?? 0) + 1;
    this.record("system", `reopened by ${by}`);
    this.waiting = null;
    this.info.waiting = null;
    this.timerPending = false;
    this.timerTurn = false;
    this.timerStreak = 0;
    this.otherTool = false;
    this.endedNote = null;
    this.limitParked = false;
    this.wakePending = false;
    this.wakeHead = [];
    this.resuming = false;
    this.pausing = false;
    this.turnOpen = false;
    this.roleRestart = null;
    this.dormant = false;
    this.started = false;
    this.restarting = true;
    this.q = null; // the old session ended with the agent
    this.input = new InputQueue();
    this.finishedPromise = new Promise((r) => (this.resolveFinished = r));
    this.waitCalls = 0;
    if (opts.wait) this.setStatus("queued", opts.wait);
    else this.setStatus("starting", `reopened by ${by}`);
  }

  /**
   * The sidecar is closing: the session is closed and the agent is left `interrupted` (its input that was not
   * delivered stays in `pendingInput`). Nothing is sent to the agent that started it.
   */
  suspend() {
    if (this.settled) return;
    this.record("system", "interrupted when the app closed");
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
    this.loseBackground();
    this.stopTimers();
    this.info.waiting = null; // the wait itself is kept (`waitState`) for the resume
    this.setStatus("interrupted", "interrupted when the app closed");
  }

  /**
   * The one way input from another agent or from Metal reaches this agent: a result, a question, a note. It is recorded now.
   * A dormant agent is woken by it and an agent that is not opened yet holds it for its first message. Otherwise it goes
   * into the inbox: an idle agent gets it at once (this is what wakes it), a busy one at the end of its turn, a paused one
   * when it is resumed, one parked by a usage limit when the limit has reset. It never goes into the session in the middle of a turn
   * (but see `receiveMessage`). The message the agent reads is "[label]" and the text on the next line. Throws when the agent has finished.
   * `batch`: a result for a Master that is idle waits up to `resultBatchMs` for more results before the Master is woken (`armBatch`).
   */
  receive(label: string, text: string, from: string, hold = false, batch = false) {
    this.take(`[${label}]\n${text}`, `${label}: ${text}`, from, hold, false, batch);
  }

  /**
   * A text message from another agent (message_agent), read as "[Message from <from>]" and the text. Like `receive`, except that an agent
   * whose turn is running gets it at its next tool call instead of at the end of the turn (`midTurnText`).
   */
  receiveMessage(from: string, text: string) {
    this.take(`[Message from ${from}]\n${text}`, `Message from ${from}: ${text}`, from, false, true, false);
  }

  /** A note from Metal that is only a label, like "[Not delivered: Worker #1 has ended. message_agent reopens it.]": delivered like any `receive`. */
  receiveNote(note: string) {
    this.take(`[${note}]`, note, "Metal", false);
  }

  /** A line in the agent's log that is not input: something that happened to it after it ended (a result that could not be delivered). */
  noteSystem(text: string) {
    this.record("system", text);
  }

  private take(input: string, recorded: string, from: string, hold: boolean, live = false, batch = false) {
    if (this.settled) throw new Error(`${this.info.name} has finished`);
    this.timerPending = false; // not a timer wake alone any more
    this.record("user", recorded, { from });
    this.senders.push({ input, from });
    if (this.senders.length > INPUT_SENDERS_KEPT) this.senders.shift();
    if (this.dormant) {
      const first = this.held.length === 0;
      this.held.push(input);
      if (first) this.host.wakeRequested(this);
      return;
    }
    if (!this.started) {
      this.held.push(input); // queued, paused or interrupted before it was opened: recorded now, delivered at the start
      this.host.inputKept?.(this);
      return;
    }
    this.inbox.push(input); // saved by inputKept: what survives a restart
    if (live) this.live.push(input);
    this.host.inputKept?.(this);
    if (this.canTakeInput && !this.limitParked && !hold) {
      // `hold`: kept for the next start, as when the app closes
      if (batch && this.persistent && this.resultBatchMs > 0) this.armBatch();
      else this.tryWake();
    }
  }

  /**
   * Master is idle and a child's result arrived: more results often follow within seconds, and each wake costs a full turn at the
   * size of Master's context, so the wake waits `resultBatchMs` for them. The first result starts the clock; whatever else
   * arrives meanwhile is in the inbox when it ends. Anything that wakes Master sooner (the user's message, a question) cancels it (`deliver`).
   */
  private armBatch() {
    if (this.batchTimer) return;
    this.batchTimer = setTimeout(() => {
      this.batchTimer = null;
      this.tryWake();
    }, this.resultBatchMs);
  }

  private cancelBatch() {
    if (this.batchTimer) clearTimeout(this.batchTimer);
    this.batchTimer = null;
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
    this.timerPending = false;
    const item: QueuedMessage = { id: this.host.newQueueId?.() ?? `q${++this.localQueueId}`, text, attachments: attachments.map((a) => ({ ...a })), time: localTime() };
    if (!this.dormant && this.queue.length === 0 && this.inbox.length === 0 && this.canTakeInput && (this.host.mayWake?.(this) ?? true)) {
      // Nothing waits for it and it may start a turn: no trip through the queue (the app would show the message in its tray for an instant).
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
    if (this.canTakeInput) this.tryWake(); // an idle agent that must wait for a slot keeps the message in its queue
    else if (now) this.interruptForQueue();
    return item;
  }

  /**
   * A tool batch of the running turn is over (hook `PostToolBatch`): the text messages that wait for this agent are handed to it now,
   * through the hook's `additionalContext`, so a late instruction does not wait for the end of a long turn. They are the messages of
   * other agents (`receiveMessage`) and the user's queued messages without images, written as they would have been as the input of a
   * turn, under one line that says they arrived while the agent was working. They leave the inbox and the queue, so the turn's end
   * does not deliver them again; the user's messages are recorded now, the others were recorded when they arrived. Results, questions,
   * notes and messages with images wait for the end of the turn. Nothing is handed over to an agent that is ending its turn
   * (`report_result` or `wait` was called), is interrupted or paused. Returns null when there is nothing to hand over.
   */
  private midTurnText(batchTools: string[]): string | null {
    if (this.settled || !this.turnOpen || this.interrupted || this.pausing || this.reported !== null || this.waitCalls > 0) return null;
    if (batchTools.some((t) => t === `${METAL_PREFIX}report_result` || t === `${METAL_PREFIX}wait`)) return null;
    const parts: string[] = [];
    for (const input of this.live.splice(0)) {
      const i = this.inbox.indexOf(input);
      if (i < 0) continue;
      this.inbox.splice(i, 1);
      parts.push(input);
      const s = this.senders.findIndex((x) => x.input === input);
      if (s >= 0) this.senders.splice(s, 1);
    }
    const items = this.queue.filter((q) => q.attachments.length === 0);
    if (items.length > 0) {
      this.queue = this.queue.filter((q) => q.attachments.length > 0);
      for (const it of items) {
        this.record("user", it.text, { from: "you" });
        parts.push(it.text);
      }
      this.queueChanged();
    }
    if (parts.length === 0) return null;
    // Like any message that reaches the agent: it ends the count of timer turns and of nudges.
    this.nudged = false;
    this.timerTurn = false;
    this.timerStreak = 0;
    this.host.inputKept?.(this);
    return [parts.length === 1 ? MID_TURN_ONE : MID_TURN_MANY, ...parts].join("\n\n");
  }

  /** An item of the queue goes to the front and its turn is interrupted. Throws when the item is gone. */
  queueSendNow(id: string) {
    const i = this.queue.findIndex((q) => q.id === id);
    if (i < 0) throw new Error("that message is no longer queued");
    const [item] = this.queue.splice(i, 1);
    this.queue.unshift(item!);
    this.queueChanged();
    if (this.canTakeInput) this.tryWake();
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
   * The one way an idle agent starts a turn for input that arrived (a message of another agent or of the user, the end of a usage
   * limit). The host decides whether a slot is free (`mayWake`). Refused, the agent stays idle with `now` saying so and the host
   * calls `wakeNow` when a slot frees; what arrives meanwhile is added to what waits. `head` goes before the inbox.
   */
  private tryWake(head: string[] = []) {
    if (this.settled || !this.canTakeInput) return;
    if (this.host.mayWake?.(this) ?? true) {
      this.wakeNow(head);
      return;
    }
    for (const h of head) if (!this.wakeHead.includes(h)) this.wakeHead.push(h);
    this.wakePending = true;
    this.setStatus("idle", WAITS_FOR_SLOT);
  }

  /**
   * Starts the turn for the input that waits, now. Called by `tryWake` and by the host when a slot is free for a refused wake. Does
   * nothing when the agent cannot take input any more (stopped, restarted, busy); one whose input is gone goes back to waiting.
   */
  wakeNow(head: string[] = []) {
    const before = [...this.wakeHead.splice(0), ...head];
    const wasPending = this.wakePending;
    this.wakePending = false;
    if (this.settled || !this.canTakeInput) return;
    if (before.length === 0 && this.inbox.length === 0 && this.queue.length === 0) {
      if (wasPending) this.setStatus("idle", "waiting for a message");
      return;
    }
    this.flushQueue(before);
  }

  /**
   * Delivers everything that waits as one message, in order: `before`, the inbox (results, questions, notes), the user's queued
   * messages, `after`. Records a `user` line per queued item now. Nothing to send: `fallback` is sent instead (when given).
   * Only called between turns.
   */
  private flushQueue(before: string[] = [], after: string[] = [], fallback?: string, extra: Attachment[] = []) {
    const items = this.queue.splice(0);
    for (const it of items) this.record("user", it.text, { from: "you", attachments: it.attachments });
    if (items.length > 0) this.queueChanged();
    const text = [...before, ...this.inbox.splice(0), ...items.map((i) => i.text), ...after].filter((t) => t !== "").join("\n\n");
    const attachments = [...extra, ...items.flatMap((i) => i.attachments)];
    if (text === "" && attachments.length === 0 && fallback) this.deliver(fallback);
    else this.deliver(text, attachments);
  }

  /** Puts a message into the session: the start of a turn. Never called while a turn is open. The nudge is the one message that leaves `nudged` set. */
  private deliver(inputText: string, attachments: Attachment[] = [], nudge = false) {
    if (!nudge) this.nudged = false;
    // A message ends a wait. A turn the timer alone started is counted (see `endOfTurn`); any other message starts the count over.
    this.timerTurn = this.timerPending && !nudge;
    this.timerPending = false;
    if (!this.timerTurn && !nudge) this.timerStreak = 0;
    this.otherTool = false;
    this.waitCalls = 0;
    this.clearWait();
    this.cancelGrace();
    this.cancelBatch();
    this.live = [];
    this.endedNote = null;
    this.limitParked = false;
    this.interrupted = false;
    this.turnOpen = true;
    this.input.push(inputText, attachments);
    // A message does not unblock a call that waits for the user's approval.
    if (this.waitingApprovals.length === 0) this.setStatus("running", "thinking");
  }

  /** The account's usage limit has reset: an agent parked by it gets `message`, then what its inbox and queue hold, as one message. */
  resumeAfterLimit(message: string) {
    if (this.settled || !this.limitParked) return;
    this.limitParked = false;
    if (this.canTakeInput) this.tryWake([message]);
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
    this.interrupted = true;
    this.pausing = this.turnOpen;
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
    const hint = this.openChildrenHint();
    const extra = this.resumeNote ? ` ${this.resumeNote}` : "";
    this.resumeNote = null;
    const head = fromUser ? (hint || extra ? `You were paused by the user.${hint}${extra}` : null) : `You were paused by the user. Continue where you stopped.${hint}${extra}`;
    this.flushQueue(head === null ? [] : [head], [], "You were paused by the user. Continue where you stopped.");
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
      // Master compacts its conversation at MASTER_COMPACT_TOKENS (its context grew to 320k tokens in a real run); the others keep the SDK's default.
      settings: { attribution: { commit: "", pr: "" }, ...(this.persistent ? { autoCompactWindow: MASTER_COMPACT_TOKENS + COMPACT_RESERVE } : {}) },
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
        PostToolBatch: [
          {
            hooks: [
              async (hookInput: any) => {
                const tools = Array.isArray(hookInput.tool_calls) ? hookInput.tool_calls.map((c: any) => String(c?.tool_name ?? "")) : [];
                const text = this.midTurnText(tools);
                return text === null ? {} : { hookSpecificOutput: { hookEventName: "PostToolBatch" as const, additionalContext: text } };
              },
            ],
          },
        ],
        ...(this.persistent
          ? { PreCompact: [{ hooks: [async () => ({ systemMessage: MASTER_COMPACT_HINT })] }] }
          : {}),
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
    if (this.info.effort) options.effort = this.info.effort as NonNullable<Role["effort"]>;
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

  private screenshotGuidance(): string {
    const has = (t: string) => (this.role.metalTools as string[]).includes(t);
    const clauses = [
      has("screenshot_submit") ? "screenshot_submit for an image file you already have, such as one a browser tool saved" : "",
      has("screenshot_url") ? "screenshot_url for a page that needs no sign-in" : "",
      has("screenshot_window") ? "screenshot_window for a window of a Mac app" : "",
    ].filter((c) => c !== "");
    if (!clauses.length) {
      return has("screenshot_list")
        ? "screenshot_list shows the screenshots submitted in this run and the user's verdicts. When the look of a screen is part of the result, have the agent that did the visual work submit it to the Screenshots page."
        : "";
    }
    return (
      `When the look of a screen is part of your result, put it on the user's Screenshots page; an image file that is only saved to disk does not reach it. Use ${clauses.join(", ")}. Give every capture of the same screen the same screen key.` +
      (has("screenshot_list") ? " screenshot_list shows what was submitted in this run and the user's verdicts." : "")
    );
  }

  private mockupGuidance(): string {
    const has = (t: string) => (this.role.metalTools as string[]).includes(t);
    if (has("mockup_submit")) {
      return (
        "Mockups reach the user only through mockup_submit: an HTML file that is only saved to disk is not reviewed. Write one self-contained HTML file per screen, submit it with the task ids it is for, and give every version of the same screen the same screen key. " +
        "mockup_wait returns the user's verdicts once all your mockups are decided, with numbered comments on marked areas; revise the rejected ones and resubmit." +
        (has("mockup_list") ? " mockup_list shows the latest mockup of every screen in the project." : "")
      );
    }
    return has("mockup_list")
      ? "Approved mockups under .metal/designs/ are the specification for the screens they cover. mockup_list shows the latest mockup of every screen with its HTML and image paths and the user's comments; build what the approved mockup shows."
      : "";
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
        ? `You can start agents with these roles through spawn_agent: ${this.role.canSpawn.join(", ")}. A started agent has no context, so give it a complete task. spawn_agent takes an optional tier (mechanical, normal, hard) when the role offers it. spawn_agent returns at once. The agent's result reaches you later as a message "[Result from <name> (<how it ended>)]": reported, ended without a report, failed or stopped. The last three mean the agent did not finish its task. An ended agent keeps its context and its folder: message_agent reopens it, and its new result reaches you as usual. For a correction, a follow-up or unfinished work, reopen the agent that did the work instead of starting a new one; start a new one only for a different task. You decide what happens next; Metal reopens nothing itself. After starting agents, end your turn unless you have other work; you are woken when a result arrives. stop_agent stops one of them, message_agent sends one a note, agent_status lists them.`
        : "You cannot start other agents.",
      "A message sent to an agent that is working reaches it at its next tool call; one sent to an idle agent starts a new turn.",
      this.role.canSpawn.length && has("task_create")
        ? "Every piece of work you hand to an agent goes on the task board first: create it with task_create and pass its id as task_id to spawn_agent, also when there is only one piece and also later in a long conversation. Only a quick question or lookup needs no task. Metal then keeps that task's status: doing when the agent starts, done when it reports, blocked with a note when it fails, is stopped or ends without a report. Use task_update yourself for tasks no agent is linked to and to add notes. A task can list needs and files. A spawn is refused while its needs are open or its files overlap a running task. A result that ends with \"Now free\" names the tasks you can start now."
        : "",
      has("task_update") && !has("task_create")
        ? "If you were started for a task on the task board, Metal keeps its status for you; use task_update only to add a note to it."
        : "",
      has("report_result")
        ? "You finish only by calling report_result with everything your spawner needs; they see only that text. Lead with a two-line summary. It is refused while agents, workflow runs or background commands you started are still open. If you cannot finish, report what blocks you and what you tried. After you report you may be reopened by a message: you keep your context, so do what it asks and call report_result again with what is new."
        : "",
      has("wait")
        ? "Never wait inside a tool call, and never poll with sleep. A command that may run longer than a minute, or whose length you do not know (a build, a benchmark, a CI watch), is started with the Bash tool's run_in_background; then end your turn, and you are woken when it ends with the path of its output. To wait for anything else (a remote job, an answer someone will pass on), call wait with the reason, and with the minutes after which you want to check again, then end your turn. Waiting costs nothing. A turn that ends with no report while nothing holds you open (an agent you started, a background command, a question you asked, a wait) closes you as ended without a report, so saying that you are waiting is not enough."
        : "",
      has("ask_user") || has("ask_parent") || has("ask_agent")
        ? `Ask (${["ask_user", "ask_parent", "ask_agent"].filter(has).join(", ")}) only when blocked on a decision or a fact you cannot find out yourself. The call returns at once; the answer reaches you as a message "[Answer to qN from <name>]". Until then do work that does not depend on it, or end your turn.`
        : "",
      has("reply")
        ? 'Questions from other agents reach you as "[Question qN from <name>]". Answer each with the reply tool, using its id, as soon as you can; the asker may be idle until you answer.'
        : "",
      this.screenshotGuidance(),
      this.mockupGuidance(),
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
          `Start another agent. Returns at once with its name and id; its result reaches you later as a message. Roles you may start:\n${this.spawnableRoles()}\nThe agent has no context beyond the task you write. Start several in one message to run them side by side.`,
          {
            role: z.string().describe("Role name"),
            task: z.string().describe("Complete, self-contained task description"),
            task_id: z.number().int().optional().describe("The task on the board this agent works on. Metal keeps its status: doing when the agent starts, done when it reports, blocked with a note otherwise."),
            tier: z.enum(["mechanical", "normal", "hard"]).optional().describe("How strong a model the agent gets. Leave out to use the task's tier, or normal."),
            name: z.string().optional().describe("One to three words for what this agent will do, e.g. 'Auth tests'. Omit it for a generic task."),
            in_worktree_of: z.string().optional().describe("Agent id (for example \"a7.4\") of an agent that works on its own git branch: the new agent works in that agent's folder, on the same branch, instead of the project folder. \"feature\" means your feature branch, where all your Developers' work is merged"),
          },
          async (args) => {
            try {
              const child = await this.host.spawnChild(this, args.role, args.task, args.in_worktree_of?.trim() || undefined, args.task_id, args.tier, args.name);
              return text(`Started ${child.info.name} (id ${child.info.id}). Its result will reach you as a message.`);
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
          "Start a workflow (see workflow_list). Returns the run id at once. When the run ends, its status and each step's result reach you as a message. workflow_status shows it meanwhile.",
          { name: z.string().describe("Workflow name from workflow_list"), input: z.string().optional().describe("Free text the steps get as input for this run: the goal, the task, what to look at") },
          async (args) => {
            try {
              return text(await this.host.workflowRun(this, args.name.trim(), args.input ?? ""));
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
          "Show a workflow run: its status, each step's state and note, and the results of the steps that are done (cut to 2000 characters each).",
          { run_id: z.string().describe('Run id, for example "w3"') },
          async (args) => {
            try {
              return text(this.host.workflowStatus(this, args.run_id.trim()));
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
          const rows = this.host.childrenOf(this).map((a) => `${a.name} (${a.role}): ${a.status} - ${a.now}${typeof a.taskId === "number" ? ` - task #${a.taskId}` : ""}`);
          return text(rows.length ? rows.join("\n") : "You have not started any agents.");
        }),
      );
    }
    if (has("stop_agent")) {
      tools.push(
        tool(
          "stop_agent",
          "Stop an agent you started, by name, with everything it started. Its work so far stays where it is. No result message follows.",
          { agent: z.string().describe('Display name, for example "Explorer #1"') },
          async (args) => {
            try {
              return text(this.host.stopChild(this, args.agent));
            } catch (e) {
              return { ...text(`stop_agent failed: ${(e as Error).message}`), isError: true };
            }
          },
          PARALLEL,
        ),
      );
    }
    if (has("message_agent")) {
      tools.push(
        tool(
          "message_agent",
          "Send a note to an agent you started. A working one reads it at its next tool call, or when its turn ends if it makes none. An ended one (reported, failed, stopped) is reopened with its context and works on your note; its new result reaches you as usual. No answer comes back otherwise; use ask_agent for a question.",
          { agent: z.string().describe('Display name, for example "Explorer #1"'), message: z.string() },
          async (args) => {
            try {
              return text(await this.host.messageChild(this, args.agent, args.message));
            } catch (e) {
              return { ...text(`message_agent failed: ${(e as Error).message}`), isError: true };
            }
          },
          PARALLEL,
        ),
      );
    }
    if (has("ask_user")) {
      tools.push(
        tool("ask_user", "Ask the user a question. Use it only when blocked on a decision or a fact only the user has. Returns at once; the answer reaches you as a message.", { question: z.string() }, (args) =>
          this.ask({ kind: "user" }, args.question),
        ),
      );
    }
    if (has("ask_parent")) {
      tools.push(
        tool(
          "ask_parent",
          "Ask the agent that started you a question. Use it only when blocked on a decision or a fact your task does not give you. Without a parent, this asks the user. Returns at once; the answer reaches you as a message.",
          { question: z.string() },
          (args) => this.ask({ kind: "parent" }, args.question),
        ),
      );
    }
    if (has("ask_agent")) {
      tools.push(
        tool(
          "ask_agent",
          'Ask another open agent a question, by display name (for example "Explorer #1"). Use it only when blocked on something that agent knows. Returns at once; the answer reaches you as a message.',
          { agent: z.string().describe("Display name of the agent"), question: z.string() },
          (args) => this.ask({ kind: "agent", name: args.agent }, args.question),
        ),
      );
    }
    if (has("reply")) {
      tools.push(
        tool(
          "reply",
          "Answer a question you received (it arrives as [Question qN from ...]). The answer reaches the asker as a message.",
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
    const guardedAsync = async (name: string, fn: () => string | Promise<string>) => {
      try {
        return text(await fn());
      } catch (e) {
        return { ...text(`${name} failed: ${(e as Error).message}`), isError: true };
      }
    };
    const guardedImage = async (name: string, fn: () => Promise<ToolOutput>) => {
      try {
        const r = await fn();
        const content: ({ type: "text"; text: string } | { type: "image"; data: string; mimeType: string })[] = [{ type: "text", text: r.text }];
        if (r.image) content.push({ type: "image", data: r.image, mimeType: "image/png" });
        return { content };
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
    if (has("memory_delete")) {
      tools.push(
        tool(
          "memory_delete",
          "Delete one note that is wrong, out of date or duplicated by another note. It moves to the trash and the user can restore it. Read it first.",
          { scope, path: z.string() },
          (args) => guarded("memory_delete", () => this.host.memoryDelete(this, args.scope ?? "shared", args.path)),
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
    if (has("screenshot_submit")) {
      tools.push(
        tool(
          "screenshot_submit",
          "Submit an image file (PNG, JPEG or WebP, at most 10 MB) to the user's Screenshots page for approval. `screen` is a stable key for the screen, such as settings/billing; reuse it on every new capture of that screen so versions can be compared. Set `wait: true` to hold until the user decides and get the verdict back; use it when your next step depends on approval.",
          {
            path: z.string().describe("The image file, absolute or relative to your working folder."),
            screen: z.string().describe("Stable key for the screen, e.g. settings/billing."),
            title: z.string().optional().describe("A short title (default: the screen key)."),
            note: z.string().optional().describe("What the user should look at."),
            reference: z.string().optional().describe("Path of the design or mockup this was aiming for."),
            mockup: z.string().optional().describe("Screen key of an approved mockup to use as the reference (its latest approved version). An explicit reference wins."),
            wait: z.boolean().optional().describe("Hold until the user decides and return the verdict."),
          },
          (a) => guardedAsync("screenshot_submit", () => this.host.screenshotSubmit(this, a)),
        ),
      );
    }
    if (has("screenshot_url")) {
      tools.push(
        tool(
          "screenshot_url",
          "Open a URL in a headless browser at a given viewport (default 1280x800; set a larger height to capture a long page), save the image to the user's Screenshots page for approval and return the image. `wait_ms` is how long the page may settle before the capture (default 2000). Works for http, https and file URLs. `screen` is a stable key for the screen, such as settings/billing; reuse it on every new capture. Set `wait: true` to hold until the user decides and get the verdict back.",
          {
            url: z.string().describe("The page: an http, https or file URL."),
            screen: z.string().describe("Stable key for the screen, e.g. settings/billing."),
            width: z.number().optional().describe("Viewport width in pixels (320 to 3840, default 1280)."),
            height: z.number().optional().describe("Viewport height in pixels (240 to 10000, default 800)."),
            wait_ms: z.number().optional().describe("Milliseconds the page may settle (0 to 15000, default 2000)."),
            title: z.string().optional().describe("A short title (default: the URL's host and path)."),
            note: z.string().optional().describe("What the user should look at."),
            reference: z.string().optional().describe("Path of the design or mockup this was aiming for."),
            mockup: z.string().optional().describe("Screen key of an approved mockup to use as the reference (its latest approved version). An explicit reference wins."),
            wait: z.boolean().optional().describe("Hold until the user decides and return the verdict."),
          },
          (a) => guardedImage("screenshot_url", () => this.host.screenshotUrl(this, a)),
        ),
      );
    }
    if (has("screenshot_window")) {
      tools.push(
        tool(
          "screenshot_window",
          "Capture an open window of a Mac app by app name (for native apps), save it to the user's Screenshots page for approval and return the image. The user is asked to approve each app once. `screen` is a stable key for the screen; set `wait: true` to hold until the user decides.",
          {
            app: z.string().describe('The app name as the Mac shows it, e.g. "Safari".'),
            window_title: z.string().optional().describe("Part of the window title, when the app has several windows."),
            screen: z.string().describe("Stable key for the screen, e.g. settings/billing."),
            title: z.string().optional().describe("A short title (default: the app name and window)."),
            note: z.string().optional().describe("What the user should look at."),
            reference: z.string().optional().describe("Path of the design or mockup this was aiming for."),
            mockup: z.string().optional().describe("Screen key of an approved mockup to use as the reference (its latest approved version). An explicit reference wins."),
            wait: z.boolean().optional().describe("Hold until the user decides and return the verdict."),
          },
          (a) => guardedImage("screenshot_window", () => this.host.screenshotWindow(this, a)),
        ),
      );
    }
    if (has("screenshot_list")) {
      tools.push(
        tool(
          "screenshot_list",
          "List the screenshots submitted in this run: id, screen, title and status, with the user's note and marked areas when one was rejected.",
          {},
          () => guarded("screenshot_list", () => this.host.screenshotList(this)),
          PARALLEL,
        ),
      );
    }
    if (has("mockup_submit")) {
      tools.push(
        tool(
          "mockup_submit",
          "Submit a mockup to the user's Designs page for approval. `html` is one self-contained HTML file (at most 2 MB) in your working folder; Metal renders it to an image. `screen` is a stable key for the screen, such as settings/billing; reuse it for every new version of that screen. `task_ids` are the tasks on the board this mockup is for. Returns at once; call mockup_wait to get the verdicts.",
          {
            screen: z.string().describe("Stable key for the screen, e.g. settings/billing."),
            html: z.string().describe("The HTML file, absolute or relative to your working folder."),
            title: z.string().describe("A short title."),
            note: z.string().optional().describe("What the user should look at."),
            task_ids: z.array(z.number()).describe("Ids of the tasks this mockup is for."),
            width: z.number().optional().describe("Viewport width in pixels (default 1280)."),
            height: z.number().optional().describe("Viewport height in pixels (default 800)."),
          },
          (a) => guardedAsync("mockup_submit", () => this.host.mockupSubmit(this, { screen: a.screen, html: a.html, title: a.title, note: a.note, taskIds: a.task_ids, width: a.width, height: a.height })),
        ),
      );
    }
    if (has("mockup_wait")) {
      tools.push(
        tool(
          "mockup_wait",
          "Hold until the user has decided every mockup you submitted, then return the verdict for each screen: status, the user's note and the numbered comments on marked areas.",
          {},
          () => guardedAsync("mockup_wait", () => this.host.mockupWait(this)),
        ),
      );
    }
    if (has("mockup_list")) {
      tools.push(
        tool(
          "mockup_list",
          "List the latest mockup of every screen in the project: version, status, HTML and image paths, task ids, and the user's note and numbered comments. Give `task_id` to list only the mockups for that task.",
          { task_id: z.number().optional().describe("Only mockups made for this task.") },
          (a) => guarded("mockup_list", () => this.host.mockupList(a.task_id)),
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
          { title: z.string().describe("At most 200 characters"), detail: z.string().optional(), owner: z.string().optional().describe('Agent id (for example "a7.4"), or "me" for yourself. Leave it out when nobody owns the task yet'), needs: z.array(z.number().int()).optional().describe("ids of tasks that must be done before this one can start"), files: z.array(z.string()).optional().describe("files this task owns: paths, or folders ending in /"), tier: z.enum(["mechanical", "normal", "hard"]).optional().describe("how hard: mechanical, normal or hard"), needs_design: z.boolean().optional().describe("the task builds new UI and waits for approved mockups"), },
          (args) => guarded("task_create", () => this.host.taskCreate(this, args)),
        ),
      );
    }
    if (has("task_update")) {
      tools.push(
        tool(
          "task_update",
          "Change a task on the board: its status, a short note (for example why it is blocked), its owner, title or detail. Moving a task to doing with no owner makes you the owner. A task linked to an agent with spawn_agent task_id is moved by Metal; update it yourself only to add a note.",
          {
            id: z.number().int(),
            status: status.optional(),
            note: z.string().optional().describe("At most 2000 characters; an empty string clears it"),
            owner: z.string().optional().describe('Agent id (for example "a7.4"), "me" for yourself, or "none" for no owner. Setting status to doing with no owner also makes you the owner'),
            title: z.string().optional(),
            detail: z.string().optional(),
            needs: z.array(z.number().int()).optional().describe("ids of tasks that must be done before this one can start"),
            files: z.array(z.string()).optional().describe("files this task owns: paths, or folders ending in /"),
            tier: z.enum(["mechanical", "normal", "hard"]).optional().describe("how hard: mechanical, normal or hard"),
            needs_design: z.boolean().optional().describe("the task builds new UI and waits for approved mockups"),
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
          "Hand your final result to the agent that started you and finish. Lead with a two-line summary. Refused while agents you started are still open.",
          { result: z.string().describe("Everything the spawner needs to know") },
          async (args) => {
            const answer = this.reportResult(args.result);
            return answer.startsWith("Not recorded") ? { ...text(answer), isError: true } : text(answer);
          },
        ),
      );
    }
    if (has("wait")) {
      tools.push(
        tool(
          "wait",
          "Wait without spending tokens. Call it once, as the last thing in your turn, then end the turn: you are woken by any message, or after `minutes` if given. Do not check again or call wait again in the same turn; check when you are woken.",
          {
            reason: z.string().describe('What you are waiting for, as a few words that complete "waiting for ...", for example "CI run 123 to finish"'),
            minutes: z.number().positive().optional().describe("Wake me after this many minutes; longer than the limit is cut to it"),
          },
          async (args) => {
            const answer = this.waitCall(args.reason, args.minutes);
            return answer.startsWith("Not waiting") ? { ...text(answer), isError: true } : text(answer);
          },
        ),
      );
    }
    return createSdkMcpServer({ name: "metal", version: process.env.METAL_VERSION ?? "0.0.0", tools });
  }

  // ---- questions and waiting -----------------------------------------------

  private async ask(target: AskTarget, question: string) {
    try {
      const asked = await this.host.askQuestion(this, target, question);
      return { content: [{ type: "text" as const, text: `Question ${asked.id} sent to ${asked.waitingFor === "you" ? "the user" : asked.waitingFor}. The answer will reach you as a message. Go on with work that does not need it, or end your turn.` }] };
    } catch (e) {
      return { content: [{ type: "text" as const, text: `Question not sent: ${(e as Error).message}` }], isError: true };
    }
  }

  /**
   * report_result: records the agent's final result; the agent finishes when its turn ends. Refused, with names, while an agent
   * or a workflow run it started is still open: their results would have nowhere to go.
   *
   * `reported` is never cleared. An agent that has reported but has input waiting gets one more turn for it (see `endOfTurn`).
   * If it calls report_result again in that turn, this call replaces the first result (the last report is what its spawner gets);
   * if it does not, or the second call is refused, the first report stands and the agent settles with it at the end of that turn.
   */
  reportResult(result: string): string {
    const open = this.host.openWork(this).filter((w) => w.blocks);
    const commands = [...this.background.values()].map((t) => `your background command '${clip(t.description, 80)}'`);
    const labels = [...open.map((w) => w.label), ...commands];
    if (labels.length > 0) {
      const how = open.length > 0 ? "Stop them with stop_agent or end your turn and wait for their results." : "End your turn: you are woken when it ends. Or stop it first, if you no longer need it.";
      return `Not recorded: still open: ${labels.join(", ")}. ${how}`;
    }
    this.reported = result;
    this.clearWait();
    return "Result recorded. End your turn now.";
  }

  // ---- waiting -------------------------------------------------------------------

  /**
   * The wait tool: the agent will idle at the end of this turn until a message arrives or `minutes` pass. Without minutes it waits for
   * a message, at most the limit `maxWaitMinutes`. Returns the tool result; a text that starts with "Not waiting" is a refusal.
   */
  waitCall(reason: string, minutes?: number): string {
    if (this.settled) return "Not waiting: you have finished.";
    if (this.reported !== null) return "Not waiting: you have already reported. End your turn now.";
    this.waitCalls += 1;
    // The model writes "waiting for X to appear" although Metal shows "waiting for <reason>": the lead-in and the full stop are dropped.
    const cleaned = reason.trim().replace(/^(?:waiting\s+for|waiting\s+on|wait\s+for)\s+/i, "").replace(/\.+$/, "").trim();
    reason = cleaned || reason.trim();
    const limit = this.host.maxWaitMinutes?.() ?? 120;
    const timed = minutes !== undefined;
    const span = timed ? Math.min(minutes, limit) : limit;
    this.waiting = { reason, timed, span, expiresMs: Date.now() + span * 60_000 };
    this.info.waiting = { reason, until: timed ? localTime(new Date(this.waiting.expiresMs)) : null };
    this.host.agentChanged(this.info);
    // The last call wins, but a second one in the same turn means the model did not end its turn.
    if (this.waitCalls > 1) return "You already called wait in this turn. End your turn now; check again when you are woken.";
    const cut = timed && minutes > limit ? ` ${minutes} minutes is more than the limit: cut to ${limit}.` : "";
    return `Waiting for ${reason}. End your turn now: you are woken by any message${timed ? `, or after ${minutesText(span)} min` : `, or after ${minutesText(span)} min with nothing`}.${cut}`;
  }

  /** The wait of this agent, for `persist`; null when it does not wait. */
  waitState(): WaitState | null {
    return this.waiting ? { ...this.waiting } : null;
  }

  /** The wake-up message of an ended wait: how it is sent to the agent, and how the log shows it. */
  private waitWake(w: WaitState): { input: string; recorded: string } {
    const [label, body] = w.timed ? ["Timer", `${w.reason}: ${minutesText(w.span)} min have passed.`] : ["Wait expired", `${w.reason}: no message came in ${minutesText(w.span)} min.`];
    return { input: `[${label}] ${body}`, recorded: `${label}: ${body}` };
  }

  /** A message or the end of the wait: the agent no longer waits. */
  private clearWait() {
    if (this.waitTimer) clearTimeout(this.waitTimer);
    this.waitTimer = null;
    const shown = this.info.waiting !== null && this.info.waiting !== undefined;
    this.waiting = null;
    this.info.waiting = null;
    if (shown && !this.settled) this.host.agentChanged(this.info);
  }

  /** The agent is idle and waits: the timer is set for the time that is left. */
  private armWait() {
    if (this.waitTimer) clearTimeout(this.waitTimer);
    this.waitTimer = null;
    const w = this.waiting;
    if (!w) return;
    this.waitTimer = setTimeout(() => this.fireWait(w), Math.min(Math.max(0, w.expiresMs - Date.now()), 2 ** 31 - 1));
  }

  /** The time is up: the wake message goes through the normal wake path, so the concurrency cap applies. */
  private fireWait(w: WaitState) {
    this.waitTimer = null;
    if (this.settled || this.waiting !== w) return;
    const wake = this.waitWake(w);
    const alone = this.inbox.length === 0 && this.queue.length === 0 && this.wakeHead.length === 0;
    this.record("user", wake.recorded, { from: "Metal" });
    this.senders.push({ input: wake.input, from: "Metal" });
    if (this.senders.length > INPUT_SENDERS_KEPT) this.senders.shift();
    this.inbox.push(wake.input);
    this.host.inputKept?.(this);
    this.timerPending = alone;
    if (this.canTakeInput && !this.limitParked) this.tryWake();
  }

  /** A resumed agent that was waiting goes back to waiting with the time that is left. Returns false when it did not wait. */
  private resumeWaiting(): boolean {
    const w = this.waiting;
    if (!w) return false;
    this.info.waiting = { reason: w.reason, until: w.timed ? localTime(new Date(w.expiresMs)) : null };
    this.setStatus("idle", `waiting for ${w.reason}`);
    this.armWait();
    return true;
  }

  private stopTimers() {
    if (this.waitTimer) clearTimeout(this.waitTimer);
    this.waitTimer = null;
    this.cancelGrace();
    this.cancelBatch();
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
          // A new init after a background command ended, with no turn of Metal's open, is the session starting a turn by itself.
          if (this.endedNote !== null) this.maybeSelfStart();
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
        this.maybeSelfStart(); // a model message with no turn open: the session started one by itself
        this.host.usageSeen?.(this, String(m.message?.id ?? m.uuid ?? ""), m.message?.usage, typeof m.message?.model === "string" ? m.message.model : null);
        this.noteContext(m.message?.usage);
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
            if (block.name !== `${METAL_PREFIX}wait`) this.otherTool = true;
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
        this.publishContext();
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
        this.endOfTurn(m.subtype !== "success", m.subtype);
        return;
      }
    }
  }

  /** The context the last model message was given: what it read (input, cache read) plus what it added to the cache; it equals the SDK's own `getContextUsage().totalTokens`. */
  private noteContext(usage: any) {
    if (!usage || typeof usage !== "object") return;
    const n = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : 0);
    const total = n(usage.input_tokens) + n(usage.cache_read_input_tokens) + n(usage.cache_creation_input_tokens);
    if (total > 0) this.lastContext = Math.round(total);
  }

  /** At the end of a turn: `info.contextTokens` is the context size of its last model message. */
  private publishContext() {
    if (this.lastContext === null || this.info.contextTokens === this.lastContext) return;
    this.info.contextTokens = this.lastContext;
    this.host.agentChanged(this.info);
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
        this.noteEnded(m);
        return;
    }
  }

  /**
   * A background command's notice. With no turn open, the session starts one by itself (the CLI tells the model; see `maybeSelfStart`);
   * if none begins within `selfStartGraceMs`, the notice goes to the agent as a message through the normal wake path.
   * Nothing for a task the user stopped, a foreground command, an agent that ended, or one whose turn is open (the turn gets it).
   */
  private noteEnded(m: any) {
    const id = m.task_id;
    if (this.settled || typeof id !== "string" || this.stoppedTasks.has(id) || !this.droppedTasks.has(id)) return;
    this.droppedTasks.delete(id);
    if (this.turnOpen || !this.started || this.info.status !== "idle") return;
    const summary = clip(String(m.summary ?? m.description ?? `command ${m.status ?? "ended"}`), 300);
    this.endedNote = { summary, outputFile: typeof m.output_file === "string" && m.output_file !== "" ? m.output_file : null };
    if (this.background.size === 0 && this.info.now.startsWith("waiting for background")) this.setStatus("idle", "background command ended");
    this.cancelGrace();
    this.graceTimer = setTimeout(() => this.graceExpired(), this.selfStartGraceMs);
  }

  /** No turn began by itself after a background command ended: its notice is delivered like any message (gated by the concurrency cap). */
  private graceExpired() {
    this.graceTimer = null;
    const note = this.endedNote;
    if (!note || this.settled || this.turnOpen) return;
    this.endedNote = null;
    this.receive("Background command ended", note.outputFile ? `${note.summary}\nOutput file: ${note.outputFile}` : note.summary, "Metal");
  }

  private cancelGrace() {
    if (this.graceTimer) clearTimeout(this.graceTimer);
    this.graceTimer = null;
  }

  /**
   * A model message (or the init of a new turn after a background command ended) arrives while no turn is open: the CLI starts a turn on
   * its own when a background command ends. The agent is running again, `turnOpen` is set so the turn ends in the normal `endOfTurn`,
   * and its log says why. Only an idle agent starts: a paused, stopped or restarting one ignores it.
   * Such a turn is not held back by the concurrency cap (`mayWake`): Metal learns of it only when it has begun, and cutting it short
   * would lose the command's result. At most one turn per finished command, so the overshoot is small.
   */
  private maybeSelfStart() {
    if (this.turnOpen || this.settled || !this.started || this.dormant || this.restarting || this.resuming || this.info.status !== "idle") return;
    const note = this.endedNote;
    this.endedNote = null;
    this.cancelGrace();
    this.limitParked = false;
    this.wakePending = false;
    this.interrupted = false;
    this.nudged = false;
    this.timerPending = false;
    this.timerTurn = false;
    this.timerStreak = 0;
    this.otherTool = false;
    this.waitCalls = 0;
    this.clearWait();
    this.turnOpen = true;
    this.record("system", note ? `Background command ended: ${note.summary}` : "Started a turn on its own (the session woke without input from Metal)");
    if (this.waitingApprovals.length === 0) this.setStatus("running", "thinking");
  }

  private dropTask(taskId: string) {
    if (!this.background.has(taskId)) return;
    const next = new Map(this.background);
    next.delete(taskId);
    this.setBackground(next);
  }

  private markDropped(taskId: string) {
    this.droppedTasks.add(taskId);
    if (this.droppedTasks.size > 100) this.droppedTasks.delete(this.droppedTasks.keys().next().value!);
  }

  private setBackground(next: Map<string, { description: string; taskType: string | null; startedAt: string }>) {
    const same = next.size === this.background.size && [...next].every(([id, t]) => {
      const old = this.background.get(id);
      return old !== undefined && old.description === t.description && old.taskType === t.taskType && old.startedAt === t.startedAt;
    });
    for (const id of this.background.keys()) if (!next.has(id)) this.markDropped(id);
    this.background = next;
    if (!same) this.host.backgroundChanged?.(this);
  }

  /** Closing the session ends its background tasks. */
  private clearBackground() {
    this.taskStarts.clear();
    this.stoppedTasks.clear();
    this.droppedTasks.clear();
    this.cancelGrace();
    this.endedNote = null;
    if (this.background.size === 0) return;
    this.background = new Map();
    this.host.backgroundChanged?.(this);
  }

  /** The session is closed but the agent goes on (the app closes, a restart with the current role): its background commands died; the resume message says so. */
  private loseBackground() {
    this.lostBackground = [...new Set([...this.lostBackground, ...[...this.background.values()].map((t) => t.description)])];
    this.clearBackground();
  }

  /** The line for the resume message about commands that died with the session, with a leading space; "" when there were none. Clears the list. */
  private takeLostNote(): string {
    const lost = this.lostBackground.splice(0);
    if (lost.length === 0) return "";
    const names = lost.map((d) => `'${clip(d, 80)}'`).join(", ");
    return lost.length === 1
      ? ` Your background command ${names} was lost when the session closed: start it again if you still need it.`
      : ` Your background commands ${names} were lost when the session closed: start them again if you still need them.`;
  }

  /** What `persist` stores for a resume: the background commands that run now, or those that died with the closed session. */
  backgroundForResume(): string[] {
    return this.background.size > 0 ? [...this.background.values()].map((t) => t.description) : [...this.lostBackground];
  }

  /** The background tasks of this agent that are running. */
  backgroundTasks(): BackgroundTask[] {
    return [...this.background].map(([taskId, t]) => ({ agentId: this.info.id, taskId, description: t.description, taskType: t.taskType, startedAt: t.startedAt }));
  }

  /**
   * Stops a background task. With `notify` the agent is told, like any note from Metal (see `receive`): an idle agent gets it at once
   * (and starts a turn), a busy one at the end of its turn, a paused agent when it is resumed.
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
    this.receive("Message from Metal", note, "metal"); // an idle agent gets it now (and starts a turn), a busy one at the end of its turn, a paused one when it is resumed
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
  beginRoleRestart(role: Role, model: string, effort: string | null = role.effort): { busy: boolean; wasPaused: boolean } {
    if (this.settled) throw new Error(`${this.info.name} has finished`);
    const wasPaused = this.info.status === "paused";
    const busy = !wasPaused && (this.turnOpen || this.info.status === "running" || this.info.status === "needs_approval");
    this.record("system", "restarted with the current role settings");
    if (this.turnOpen) this.host.agentSettled?.(this); // what the cut turn had used is kept
    this.role = role;
    this.info.model = model;
    this.info.effort = effort;
    this.info.tools = [...role.tools, ...role.metalTools];
    this.roleSig = roleSignature(role, model, effort);
    this.info.roleStale = false;
    this.flushDeltas();
    this.dropStream();
    this.turnOpen = false;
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
    this.loseBackground();
    this.stopTimers(); // a wait is kept and armed again when the session reopens (see `resumeWaiting`)
    this.info.waiting = null;
    this.started = false;
    this.restarting = true;
    this.freshPrompt = true;
    this.roleRestart = { busy, wasPaused };
    if (wasPaused) this.host.agentChanged(this.info);
    else this.setStatus("starting", "restarting with the current role settings");
    return { busy, wasPaused };
  }

  // ---- bookkeeping ---------------------------------------------------------

  /**
   * A turn is over. In this order: a paused agent stays paused; what waits (inbox, user queue) goes out as one message;
   * a persistent or interrupted agent idles; one that failed on a usage limit idles parked, else it fails; one that reported
   * (and has nothing waiting) is done; one that waits for agents or runs it started idles; one whose role cannot report is done with its last text;
   * any other is nudged once, then done with its last text.
   */
  private endOfTurn(failed: boolean, subtype: string) {
    this.turnOpen = false;
    this.waitCalls = 0;
    this.flushDeltas();
    if (this.settled) return;
    if (this.info.status === "paused") {
      // The turn the pause interrupted: the agent stays paused; it is neither finished nor failed.
      this.host.turnEnded(this);
      return;
    }
    // Timer turns in a row in which the agent called nothing but `wait`: past MAX_TIMER_WAKES it is ended below.
    if (this.timerTurn) {
      this.timerTurn = false;
      if (failed || this.otherTool) this.timerStreak = 0;
      else this.timerStreak += 1;
    }
    const queued = this.queue.length > 0;
    if ((queued || this.inbox.length > 0) && (this.persistent || this.interrupted || !failed)) {
      // Where the agent would become idle (or finish), what waits for it goes in instead, as one message. This holds for an
      // agent that has reported too: it gets what waits (a question, a note) in one more turn before it settles, and a second
      // report_result in that turn replaces the first (see reportResult). A failed turn settles with the input kept instead.
      this.host.turnEnded(this);
      this.flushQueue();
      return;
    }
    if (this.persistent || this.interrupted) {
      this.clearWait();
      this.setStatus("idle", this.interrupted ? "interrupted, waiting for a message" : "waiting for a message");
      this.host.turnEnded(this);
      return;
    }
    if (failed && this.host.suspendOnLimit(this)) {
      this.limitParked = true;
      this.setStatus("idle", "paused: usage limit");
      this.host.turnEnded(this);
      return;
    }
    if (failed) {
      this.settle("error", this.reported ?? this.lastText ?? "", `ended: ${subtype}`);
      return;
    }
    if (this.reported !== null) {
      this.settle("done", this.reported, "finished");
      return;
    }
    // Open work: agents and runs it started, a background command that runs (the session starts a turn by itself when it ends), a wait.
    // Such an agent idles, is not nudged and not ended. A wait that was woken MAX_TIMER_WAKES times for nothing ends it.
    if (this.waiting && this.timerStreak >= MAX_TIMER_WAKES) {
      this.settle("done", this.lastText ?? "", `waited too long: ${MAX_TIMER_WAKES} timer wakes with nothing done`);
      return;
    }
    const open = this.host.openWork(this);
    const commands = [...this.background.values()];
    if (open.length > 0 || commands.length > 0 || this.waiting) {
      const now =
        open.length > 0
          ? `waiting for ${open.map((w) => w.label).join(", ")}`
          : commands.length > 0
            ? `waiting for background: ${clip(commands[0]!.description, 80)}${commands.length > 1 ? ` (+${commands.length - 1} more)` : ""}`
            : `waiting for ${this.waiting!.reason}`;
      this.armWait();
      this.setStatus("idle", now);
      this.host.turnEnded(this);
      return;
    }
    if (!(this.role.metalTools as string[]).includes("report_result")) {
      this.settle("done", this.lastText ?? "", "finished");
      return;
    }
    if (!this.nudged) {
      this.nudged = true;
      this.host.turnEnded(this);
      this.record("user", NUDGE, { from: "Metal" });
      this.deliver(NUDGE, [], true);
      return;
    }
    this.settle("done", this.lastText ?? "", "finished without a report");
  }

  private settle(status: AgentStatus, result: string, now: string) {
    if (this.settled) return;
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
    this.stopTimers();
    this.waiting = null;
    this.info.waiting = null;
    // What waited for the agent is kept, not dropped: the inbox stays, the user's queued messages join it, and both are saved
    // with the agent (`pendingInput`, persisted by `setStatus` below) for a later reopen. The senders are told once it has ended.
    const senders = [...this.inbox, ...this.held].map((input) => {
      const i = this.senders.findIndex((s) => s.input === input);
      return i < 0 ? "" : this.senders.splice(i, 1)[0]!.from;
    });
    const userMessages = this.queue.length;
    if (userMessages > 0) {
      for (const item of this.queue.splice(0)) this.inbox.push(item.text);
      this.queueChanged();
      this.record("error", `${userMessages === 1 ? "A message" : `${userMessages} messages`} you queued ${userMessages === 1 ? "was" : "were"} not delivered: ${this.info.name} has ended. Kept in case it is reopened.`);
    }
    this.host.agentSettled?.(this);
    this.info.ending = this.endingFor(status);
    this.setStatus(status, now);
    const text = result || `${this.info.name} finished without a result.`;
    const extra = this.host.agentClosed(this, text);
    if (senders.some((s) => s !== "") || userMessages > 0) this.host.inputNotDelivered?.(this, senders.filter((s) => s !== ""), userMessages);
    if (extra)
      extra.then(
        (note) => {
          this.closingNote = note || null;
          this.resolveFinished(note ? `${text}\n\n${note}` : text);
        },
        () => this.resolveFinished(text),
      );
    else this.resolveFinished(text);
  }

  /**
   * How the agent ended: `failed` and `stopped` by status; a `done` agent is `reported` when report_result was called and
   * `unreported` when its role has that tool and it ended without; null for a role without report_result (the Master).
   */
  private endingFor(status: AgentStatus): AgentEnding | null {
    if (status === "error") return "failed";
    if (status === "stopped") return "stopped";
    if (this.reported !== null) return "reported";
    return (this.role.metalTools as string[]).includes("report_result") ? "unreported" : null;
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

/** Minutes for a message: at most three decimals ("0.5", "120"). */
function minutesText(n: number): string {
  return String(Number(n.toFixed(3)));
}

/** A task's start time (the SDK gives milliseconds or seconds since the epoch, or a date text) as local time; null when it is none of them. */
function startTime(v: unknown): string | null {
  const at = typeof v === "number" ? (v < 1e11 ? v * 1000 : v) : typeof v === "string" ? Date.parse(v) : NaN;
  return Number.isFinite(at) ? localTime(new Date(at)) : null;
}
