import { localTime, type RoleError, type RoleInput, type RoleOptions, type RoleScope, type NoteVersion, type Artifact, type ArtifactKind, type Hold, type McpImportServer, type McpScope, type McpServerInput, type LimitKey, type LimitLayers, type Limits, type Message, type MessageKind, type NotificationKey, type Notifications, type CleanupSettingKey, type CleanupSettings, type Note, type NoteScope, type Task, type TaskStatus, type Tier, type Workflow, type WorkflowEdit, type WorkflowInput, type WorkflowSource, type Worktree, type DiskState, type WorktreeSetup, type ItemRef, type TrashItem, type CleanupResult, type CleanupTarget, type CleanupMode } from "./protocol";
// Owns one project's run: accounts, roles, the agent tree and the approvals inbox.
import { query } from "@anthropic-ai/claude-agent-sdk";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, watch, writeFileSync, type FSWatcher } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { prepareAttachments } from "./attachments";
import { AgentSession, ENDING_LABEL, InputQueue, roleSignature, type AgentHost, type AskTarget, type OpenWork, type ToolOutput } from "./agent";
import { buildEnv, configRoot, loadAccounts, type Account } from "./env";
import {
  DEFAULT_LIMITS,
  PauseTracker,
  applyLimit,
  capFor,
  countActive,
  fanOutReason,
  globalLimitsFile,
  loadLimitLayers,
  loadLimits,
  mergeLimits,
  needsFanOutApproval,
  pickStartable,
  projectLimitsFile,
  readLimitsFile,
  waitNote,
  writeLimitsLayer,
  writeProjectAccount,
  type PauseChange,
} from "./guard";
import { DEFAULT_CLEANUP_SETTINGS, applyCleanupSetting, readCleanupSettingsFile, writeCleanupSettingsFile } from "./cleanup-settings";
import { DEFAULT_NOTIFICATIONS, applyNotification, globalNotificationsFile, readNotificationsFile, writeNotificationsFile } from "./notifications";
import { McpManager, SdkMcpSessions, type McpSessions, type McpTiming } from "./mcp-manager";
import { builtinRegistryFile, checkServerName, globalRegistryFile, inputProblem, inputToServer, loadRegistry, missingRequired, parseRegistry, profileFile, profileImport, projectRegistryFile, readProfileServers, readRegistryFile, registryToml, serverToInput, type Missing, type RegistrySource } from "./mcp";
import { KeychainSecretStore, MemorySecretStore, type SecretStore } from "./secrets";
import { clip, isPreApproved, ruleForAlways, summarizeCall } from "./permissions";
import type { AccountState, AgentEnding, AgentEvent, AgentInfo, AgentStatus, Approval, ApprovalDecision, Attachment, BackgroundTask, Event, QueuedMessage, Question, RoleSummary, SessionReset, Snapshot, ToolDetail, UsageWindow } from "./protocol";
import { Router, RouterError, USER, type Outcome, type Party, type Resolution, type RoutedQuestion } from "./router";
import { METAL_TOOLS, displayPath, guardRoleFile, loadRoleSet, parseRole, roleFileIn, roleFileText, roleVersion, checkRoleName, withoutFile, writeRoleFile, builtinRolesDir, type Role, type RoleSet } from "./roles";
import { DEFAULT_ARTIFACT_RULES, DEFAULT_NOTE_RULES, isUnreadStale, missingPaths, noteKey as cleanupNoteKey, planArtifactCleanup, planNoteCleanup, type ArtifactRules, type CleanupArtifact, type CleanupNote, type NoteRules } from "./cleanup";
import { emptyTrash, purgeTrash, restoreTrash, trashArtifact, trashNote, trashScreenshot } from "./trash";
import { appKey, captureUrl, captureWindow, listWindows, pickWindow, type Run } from "./capture";
import { buildScreenshots, designRunDir, ensureDesignRunDir, formatRegions, formatScreenshots, imageSize, removeImage, screenshotRunDir, storeImage, validateScreen, type ScreenshotRow } from "./screenshots";
import { Store, TASK_COUNTER, type CleanupChangeRow, type TrashRow, type ResumeData, type StoredAgent } from "./store";
import {
  artifactsRoot,
  buildArtifacts,
  clipForApp,
  deleteArtifactFile,
  formatArtifacts,
  guessKind,
  pageText,
  readArtifactText,
  scanArtifacts,
  writeArtifact,
} from "./artifacts";
import { MAX_NOTE_VERSIONS, noteUpdatedAt, buildNotes, formatSearch, memoryRoot, recordOutsideVersions, toVersion, noteConflict, readNote, resolveNote, scanNotes, scanScope, searchNotes, startMemory, validateRoleName, writeNote, type AccessRow, type NoteConflict, type NoteVersionRow } from "./memory";
import { TaskBoard, designMissing, filesOverlap, formatTasks, type Person } from "./tasks";
import { BranchGoneError, WorktreeManager, git, hasCommit } from "./worktree";
import { LOW_DISK_BYTES, folderBytes, freeBytes, lowDiskNote, sizeText, worktreeVolume } from "./disk";
import { approve as approveSetup, isApproved as setupApproved, readSetupCommand, runSetupCommand, setupLine, untrackedTop, type SetupResult } from "./worktree-setup";
import { GitQueue, GitService } from "./git";
import { Searcher } from "./search";
import { StatusWriter, type StatusData } from "./status";
import { GitTools } from "./git-tools";
import { LinesTracker } from "./lines";
import { PriceBook } from "./prices";
import { buildOptimizePrompt, diffPlan, inputChars, OPTIMIZE_MAX_INPUT_CHARS, parseOptimizeOutput, type OptimizeInput } from "./optimize";
import { UsageTracker, type AgentRef } from "./usage";
import { Ledger, ledgerPath } from "./usage-ledger";
import { UsageReports } from "./usage-report";
import type { Screenshot, ScreenshotDecision, ScreenshotRegion, ScreenshotSource } from "./protocol";
import type { SearchParams, SearchResult, LinesReport, LinesReportParams, UsageExportParams, UsagePrices, UsageReport, UsageReportParams } from "./protocol";
import { checkLibrary, checkSteps, checkWorkflowName, isReadableName, loadWorkflows, mergeLayers, nextReview, normalizeDefSteps, parseWorkflow, projectWorkflowsDir, readLayers, readProjectWorkflow, staleReviews, workflowFileText, workflowListText, type ReviewRow } from "./workflow";
import { WorkflowRuns } from "./workflow-runs";

/** An agent created but waiting for a slot; its session is opened by `start`. */
interface QueuedStart {
  agent: AgentSession;
  account: string;
  task: string | null;
  from: string;
  /** Set for an agent that was opened, paused and resumed: it waits for a slot to continue, not to start. */
  resume?: { fromUser: boolean };
  /** Set for an agent that was interrupted by a restart and is being resumed: it waits for a slot to open its session again. */
  restart?: { fromUser: boolean };
  /** Set for an idle agent that has input and waits for a slot to take it (see AgentSession.tryWake): `refresh` calls `agent.wakeNow()`. Wake entries go before starts. */
  wake?: boolean;
}

/** What an agent that was never opened leaves behind when it is paused, so that resume can put it back. */
type ParkedStart =
  | { kind: "queue"; entry: QueuedStart }
  | { kind: "held"; entry: HeldStart }
  | { kind: "start"; text: string | null; from: string; restart?: { fromUser: boolean } };

/** An agent created but held back by a required MCP server that is not connected for its account. */
interface HeldStart {
  /** Servers the user chose to start without (`hold.skip`): the first message names them even when the role requires them. */
  skipped?: string[];
  agent: AgentSession;
  account: string;
  first: FirstMessage;
  parent: AgentSession | null;
}

interface FirstMessage {
  /** Null for a dormant agent: its first input is already held by the session. */
  text: string | null;
  from: string;
  /** Set when the agent is being resumed after a restart: what `text` and `from` would start is replaced by that resume. */
  restart?: { fromUser: boolean };
}

const MASTER_TASK = "Talk to the user and coordinate the work.";

/** A result for the Master longer than this is cut (see `cutForMaster`). Was 1,500 up to 1.3.0. */
export const MASTER_RESULT_LIMIT = 1000;
/** What is kept of a cut result: at most this many characters, ending at a line end. Was 1,200 up to 1.3.0. */
const MASTER_RESULT_HEAD = 600;
/** What is kept when the full text could not be saved. */
const MASTER_FALLBACK_CHARS = 20_000;
const RESUME_MESSAGE = "The usage limit has reset. Continue your task.";
/** Sidecar runs whose agents are listed again after a restart. */
const EARLIER_RUNS = 20;
/** Messages of earlier runs kept in the log after a restart. */
/** The Timeline holds at most this many messages, the newest ones of the current run; older rows stay in the database. The app trims its own list the same way. */
export const MAX_TIMELINE_MESSAGES = 1000;
const MAX_TIMER_MS = 2 ** 31 - 1;

const PROBE_MODEL = "claude-haiku-5-5";
const PROBE_MAX_AGE_MS = 10 * 60_000;
const OPTIMIZE_MODEL = "claude-haiku-5-5";
const OPTIMIZE_TIMEOUT_MS = 120_000;
const NAME_TIMEOUT_MS = 15_000;

/** A requested agent name cleaned up: one to three words, at most 32 characters; undefined when nothing is left. */
export function cleanName(raw: string | undefined): string | undefined {
  if (typeof raw !== "string") return undefined;
  let t = raw.replace(/[#"'`]/g, "").replace(/\s+/g, " ").trim();
  t = t.replace(/[\s.,;:!?\-–—]+$/u, "");
  t = t.split(" ").slice(0, 3).join(" ").slice(0, 32).trim();
  t = t.replace(/[\s.,;:!?\-–—]+$/u, "");
  return t === "" ? undefined : t;
}

/** `base`, or `base 2`, `base 3`, … when another agent of the run already has that name (case-insensitive). */
export function uniqueName(base: string, runAgents: Iterable<{ id: string; name: string }>, exceptId?: string): string {
  const taken = new Set<string>();
  for (const a of runAgents) if (a.id !== exceptId) taken.add(a.name.toLowerCase());
  if (!taken.has(base.toLowerCase())) return base;
  for (let i = 2; ; i++) if (!taken.has(`${base} ${i}`.toLowerCase())) return `${base} ${i}`;
}

/** The number of an agent among those of its role: `seq`, or the `#n` of a name stored before `seq` existed. */
function seqOf(info: { seq?: number; name: string }): number | undefined {
  if (typeof info.seq === "number") return info.seq;
  const m = /#(\d+)$/.exec(info.name);
  return m ? Number(m[1]) : undefined;
}
/** How long the result of an agent that owns a worktree waits for the note about the worktree. */
const CLOSE_NOTE_MS = 5000;
/** How long a Developer's result waits for the merge into its feature branch. */
const MERGE_MS = 60_000;
/** Milliseconds between the checks of the free disk space and of the setup command in `.metal/project.toml` (and the idle inspect of the worktrees). */
const DISK_CHECK_MS = 60_000;
/** How long a reopen waits for the last result of the agent to reach its parent before it is refused. */
const REOPEN_WAIT_MS = 10_000;

interface PendingApproval {
  approval: Approval;
  agent: AgentSession;
  tool: string;
  input: Record<string, unknown>;
  resolve: (d: "allow" | "deny") => void;
  /** "fan_out": the spawn_agent check in spawnChild; "allow_always" then means the whole role. */
  kind: "tool" | "fan_out" | "capture_app";
  /** Set for the approval to run a workflow the user has not accepted yet: the workflow's name. */
  workflow?: string;
}

/** The model and effort an agent runs with, and its tier when that is not normal. */
export type ResolvedTier = { model: string; effort: string | null; tier?: Tier };

/** One place for the tier rules: normal is the role's own model and effort; another tier needs a spec in `role.tiers`, whose effort is used alone. */
export function resolveTier(role: Role, tier: Tier, modelOverride?: string): ResolvedTier {
  if (tier === "normal") return { model: modelOverride ?? role.model, effort: role.effort };
  const spec = role.tiers[tier];
  if (!spec) {
    const has = ["normal", ...(["mechanical", "hard"] as const).filter((t) => role.tiers[t])];
    throw new Error(`role ${role.name} has no tier "${tier}"; it has: ${has.join(", ")}`);
  }
  return { model: modelOverride ?? spec.model, effort: spec.effort ?? null, tier };
}

export class Orchestrator implements AgentHost {
  private accounts = new Map<string, Account>();
  private accountState = new Map<string, AccountState>();
  private optimizing = false;
  private probed = new Map<string, { at: number; pending: Promise<void> }>();
  private roles = new Map<string, Role>();
  private roleSet: RoleSet | null = null;
  /** The roles and role errors last sent to the app (as JSON), so a reload that changed nothing sends nothing. */
  private rolesJson: string | null = null;
  private runtimeRules = new Map<string, string[]>();
  private agents = new Map<string, AgentSession>();
  private approvals = new Map<string, PendingApproval>();
  /** Screenshot id -> the resolver of the `screenshot_submit` call that waits for the verdict, with the agent that made it. */
  private screenshotWaits = new Map<string, { agent: AgentSession; resolve: (r: string) => void }>();
  /** Agent id -> the `mockup_wait` call that waits until every mockup of that agent is decided. */
  private mockupWaits = new Map<string, { agent: AgentSession; resolve: (r: string) => void }>();
  private resolvedApprovals: Approval[] = [];
  private counters = new Map<string, number>();
  private nextAgent = 1;
  private nextApproval = 1;
  /** The number of this sidecar run (7 for "run-7"): part of every agent, approval, question and hold id. */
  private runNo = 0;
  private nextSeq = 0;
  private project: string | null = null;
  private defaultAccount: string | null = null;
  private store: Store | null = null;
  private master: AgentSession | null = null;
  private router: Router;
  /** Mutable: read at every decision, never cached, so it can be edited while the sidecar runs. */
  limits: Limits = { ...DEFAULT_LIMITS, maxConcurrentByAccount: {} };
  /** What each settings file sets; `limits` is the merge of them over the defaults. */
  private limitLayers: LimitLayers = { global: {}, project: {} };
  /** Mac notification switches, from the global settings file. */
  private notifications: Notifications = { ...DEFAULT_NOTIFICATIONS };
  /** Automatic cleanup switches, from the global settings file. */
  private cleanupSettings: CleanupSettings = { ...DEFAULT_CLEANUP_SETTINGS };
  private messages: Message[] = [];
  private pauses = new PauseTracker();
  private pauseTimers = new Map<string, ReturnType<typeof setTimeout>>();
  private queue: QueuedStart[] = [];
  /** Paused agents that were never opened, with what resume needs to put them back. */
  private parked = new Map<AgentSession, ParkedStart>();
  private refreshing = false;
  private refreshAgain = false;
  /** Non-persistent agents parked by a usage limit, resumed when the account is. */
  private suspended = new Set<AgentSession>();
  /** The agents each spawner started whose results it has not received yet: what `deliverResult` hands over, what `openWork` lists. */
  private awaited = new Map<AgentSession, Set<AgentSession>>();
  /** Children their parent stopped with stop_agent: the parent is not told about the input they had not read. */
  private stoppedByParent = new WeakSet<AgentSession>();
  /** Ended agents that are being reopened (their worktree is looked at first, which takes a git call): a second message waits for the first. */
  private reopening = new Map<AgentSession, Promise<void>>();
  /** Task ids of agents that are being made (spawn_agent task_id): a second spawn for the same task is refused meanwhile. */
  private linkingTasks = new Set<number>();
  /** Roles whose spawns need no fan-out approval for the rest of this run. */
  private fanOutAlways = new Set<string>();
  /** Apps (see `appKey`) whose windows may be captured without asking; kept in the store table `capture_apps`. */
  private captureApps = new Set<string>();
  /** Spawns past the guard but not yet created, per spawner, so parallel calls are counted. */
  private reservedSpawns = new Map<AgentSession, number>();
  readonly mcp: McpManager;
  /** Open holds, oldest first. */
  private holds: Hold[] = [];
  /** The newest resolved holds (at most MAX_RESOLVED_HOLDS), newest first. Kept for this run only. */
  private resolvedHolds: Hold[] = [];
  private heldStarts: HeldStart[] = [];
  private nextHold = 1;
  private masterStarting: Promise<AgentSession> | null = null;
  private board: TaskBoard | null = null;
  private worktrees: WorktreeManager | null = null;
  /** The list last sent to the app (as JSON), so an unchanged list is not sent again. */
  private worktreeJson: string | null = null;
  private worktreeList: Worktree[] = [];
  private worktreeChain: Promise<unknown> = Promise.resolve();
  private reconciling: Promise<void> = Promise.resolve();
  private worktreePoll: ReturnType<typeof setInterval> | null = null;
  private worktreePolling = false;
  /** Free space of the volume of the worktrees as last measured, and what was last sent (see `checkDisk`). */
  private disk: DiskState | null = null;
  private diskKey = "ok";
  /** False for a project that is not a git repository with a commit: no worktrees are made there, so a low disk holds nothing back. */
  private canMakeWorktrees = true;
  private diskTimer: ReturnType<typeof setInterval> | null = null;
  /** How the last run of the setup command went, and the state last sent to the app (as JSON). */
  private setupResult: SetupResult | null = null;
  private setupJson: string | null = null;
  /** The notes last sent to the app (as JSON), so a change on disk that is already known sends nothing. */
  private notesJson: string | null = null;
  private notesWatcher: FSWatcher | null = null;
  private notesDebounce: ReturnType<typeof setTimeout> | null = null;
  /** The artifacts last sent to the app (as JSON), so a change on disk that is already known sends nothing. */
  private artifactsJson: string | null = null;
  private artifactsWatcher: FSWatcher | null = null;
  private artifactsDebounce: ReturnType<typeof setTimeout> | null = null;
  /** The workflow library last sent to the app. */
  private workflows: Workflow[] = [];
  private workflowsJson: string | null = null;
  private workflowsWatcher: FSWatcher | null = null;
  private workflowsDebounce: ReturnType<typeof setTimeout> | null = null;
  private readonly runs: WorkflowRuns;
  /** The pending send of `mcp.updated`: changes within the quiet time go out as one event. */
  private mcpDebounce: ReturnType<typeof setTimeout> | null = null;
  private closed = false;
  private initialCheck: ReturnType<typeof setTimeout> | null = null;
  /** Usage, cost and lines: recorded in the store, mirrored into the global ledger, sent as `usage.updated` and `lines.updated`. */
  private usage: UsageTracker | null = null;
  private lines: LinesTracker | null = null;
  private reports: UsageReports | null = null;
  private prices: PriceBook;
  private gitQueue = new GitQueue();
  private gitService: GitService | null = null;
  private gitTools: GitTools | null = null;
  private ledgerHandle: Ledger | null = null;
  private ledgerRetryAt = 0;
  /** The ledger row of each account's pause that is open, so the resume can close it. */
  private openPauses = new Map<string, number>();
  private workflowNames = new Map<string, string>();
  private linesCache: { at: number; value: ReturnType<LinesTracker["live"]> } | null = null;
  /** `<project>/.metal/status.json`, for the welcome window (part 5). */
  private status: StatusWriter | null = null;
  private searcher: Searcher | null = null;
  /** Names of stored agents of earlier runs, read once per search. */
  private storedNames: Map<string, string> | null = null;
  /** How many messages of earlier runs the app was given at open (`seq` 0 to n-1). */
  private earlierMessageCount = 0;
  /** How many of those earlier messages (the oldest first) were dropped again because the list is full. */
  private droppedEarlier = 0;
  private nextQueueItem = 1;
  private nextAttachment = 1;
  /** The background task list as last sent, to send it only when it changes. */
  private backgroundJson = "[]";

  constructor(
    private emit: (event: Event) => void,
    private opts: {
      modelOverride?: string;
      questionTimeoutMs?: number;
      /** Replaces the billing probe of an account (tests). It must set `state.ok`. */
      probe?: (account: Account, state: AccountState) => Promise<void>;
      /** Replaces the process runner of the capture tools (tests): the browser and `screencapture` never start. */
      run?: Run;
      /** Replaces the model call of Optimize (tests): the prompt in, the answer text and the final result message out. */
      rewrite?: (account: Account, prompt: string) => Promise<{ text: string; result: unknown }>;
      /** Replaces the model call that names a new agent (tests): the role title and task in, the name out. Without it, naming is skipped when `probe` is set or under `bun test`. */
      nameAgent?: (input: { role: string; task: string }) => Promise<string | undefined>;
      mcp?: { secrets?: SecretStore; sessions?: McpSessions; timing?: Partial<McpTiming> };
      /** Milliseconds between worktree polls (default 5000), the quiet time before a note change is read (default 300), and the time over which changes of MCP server states go out as one `mcp.updated` (default 200; 0 sends each at once). Tests only. */
      watch?: { worktreePollMs?: number; notesDebounceMs?: number; mcpDebounceMs?: number };
      /** Milliseconds between `usage.updated` (default 1000), `lines.updated` (default 5000) and ledger syncs (default 5000); the git summary poll in ms (default 15 000, and 5000 while an agent runs). Tests only. */
      throttle?: { usageMs?: number; linesMs?: number; syncMs?: number; gitPollMs?: { idle: number; busy: number } };
      /** Timeouts of the git requests in ms (local 20 000, reads 15 000, remote 60 000), and where `gh` is (null: not installed). Tests only. */
      gitTimeouts?: { local?: number; read?: number; remote?: number };
      gh?: () => string | null;
      /** Quiet time before a changed status file is written (default 200 ms), the least time between such writes (2000) and the heartbeat (30 000). Tests only. */
      status?: { coalesceMs?: number; minIntervalMs?: number; heartbeatMs?: number };
      /** How long a result waits for the note about the owner's worktree (default 5000), and how long the look at a worktree with no open agent is reused (default 60 000). Tests only. */
      worktrees?: { closeNoteMs?: number; mergeMs?: number; idleInspectMs?: number; sizeMs?: number };
      /** The free space in bytes of the volume of the worktrees (default: statfs), the low-disk threshold (default 1 GB), the size of a folder in bytes (default `du -sk`) and the milliseconds between disk checks (default 60 000). Tests only. */
      disk?: { free?: () => number | null; thresholdBytes?: number; size?: (path: string) => Promise<number | null>; pollMs?: number };
      /** The setup command's time limit in ms (default 10 minutes) and the folder of the approval file (default the config folder). Tests only. */
      setup?: { timeoutMs?: number; configRoot?: string };
      /** How long a reopen waits for the agent's last result to reach its parent (default 10 000 ms). Tests only. */
      reopenWaitMs?: number;
    } = {},
  ) {
    // The status file follows what the app is told: these events are the ones that can change it. It compares before it writes.
    const send = emit;
    this.emit = (event) => {
      send(event);
      if (STATUS_EVENTS.has(event.event)) this.status?.changed();
    };
    this.prices = new PriceBook({ project: () => this.project, log: (level, message) => this.emit({ event: "log", level, message }) });
    this.router = new Router({
      idPrefix: () => `q${this.runNo}.`,
      timeoutMs: opts.questionTimeoutMs,
      limits: () => this.limits,
      onResolved: (q, how, outcome) => this.questionResolved(q, how, outcome),
    });
    this.runs = new WorkflowRuns({
      emit: (event) => this.emit(event),
      store: () => this.store,
      startStepAgent: (parent, spec) =>
        this.startChild(parent, spec.role, spec.task, spec.message, { inWorktreeOf: spec.inWorktreeOf, fanOut: false, workflow: { run: spec.run, step: spec.step, item: spec.item, reportItems: spec.reportItems } }),
      reportRun: (agent, runId, done) => void done.then((report) => this.deliverReport(agent, runId, report)),
      stopAgent: (agent) => this.stop(agent.info.id),
      pauseAgent: (agent) => (agent.isInterrupted ? Promise.resolve() : this.pauseSession(agent)), // an interrupted agent is not running: a pause leaves it
      resumeAgent: (agent) => {
        if (!agent.isInterrupted) return this.resumeSession(agent, false);
        this.resumeInterrupted(agent, false);
        return Promise.resolve();
      },
      agent: (id) => this.agents.get(id),
      roles: () => new Set(this.roles.keys()),
      library: () => this.reloadWorkflows(),
      onRunEnded: () => {
        if (this.store) this.autoCleanup(this.store.runId);
      },
    });
    this.mcp = new McpManager({
      accounts: () => [...this.accounts.values()],
      roles: () => this.roles.values(),
      project: () => this.project,
      secrets: opts.mcp?.secrets ?? (process.platform === "darwin" ? new KeychainSecretStore() : new MemorySecretStore()),
      sessions: opts.mcp?.sessions ?? new SdkMcpSessions(),
      timing: opts.mcp?.timing,
      onChange: () => this.mcpChanged(),
      onSignedIn: (server, account) => this.reconnectAgents(server, account),
      log: (level, message) => this.emit({ event: "log", level, message }),
    });
    for (const a of loadAccounts()) {
      this.accounts.set(a.name, a);
      this.accountState.set(a.name, {
        name: a.name,
        configDir: a.configDir,
        plan: null,
        ok: false,
        checked: false,
        problem: null,
        usage: [],
        paused: false,
        pauseReason: null,
        resumesAt: null,
        active: 0,
        queued: 0,
      });
    }
  }

  // ---- commands ------------------------------------------------------------

  openProject(path: string): Snapshot {
    const dir = resolve(path);
    if (!existsSync(dir) || !statSync(dir).isDirectory()) throw new Error(`not a folder: ${dir}`);
    if (this.project && this.project !== dir) throw new Error("this sidecar already has a project open");
    if (this.accounts.size === 0) throw new Error("no Claude account found: expected ~/.claude or ~/.config/metal/accounts.toml");
    const roleSet = loadRoleSet(dir);
    if (!roleSet.roles.has("master")) throw new Error(noMasterMessage(roleSet, dir));
    this.setRoles(roleSet, dir);
    this.limits = loadLimits(dir);
    this.limitLayers = loadLimitLayers(dir);
    this.notifications = readNotificationsFile(globalNotificationsFile());
    this.cleanupSettings = readCleanupSettingsFile(globalNotificationsFile());
    this.project = dir;
    this.defaultAccount = this.readDefaultAccount(dir);
    if (!this.store) {
      this.store = new Store(dir);
      this.runNo = this.store.runNumber;
      this.runs.recoverInterrupted();
      this.restoreEarlierRuns();
    }
    this.runtimeRules = this.store.alwaysRules();
    this.captureApps = new Set(this.store.captureApps());
    this.startUsage(dir);
    this.board ??= new TaskBoard(this.store.runId, this.store.loadTasks(), (id) => {
      const a = this.agents.get(id);
      return a !== undefined && !CLOSED.includes(a.info.status);
    }, this.store.counter(TASK_COUNTER));
    this.board.mockupRows = () => this.store?.allScreenshots() ?? [];
    const store = this.store;
    this.worktrees ??= new WorktreeManager(dir, {
      get runId() {
        return store.runId;
      },
      store: {
        save: (row) => this.store?.saveWorktree(row),
        delete: (branch) => this.store?.deleteWorktree(branch),
        load: () => this.store?.loadWorktrees() ?? [],
      },
      inUse: (branch) => this.branchInUse(branch),
      knowsAgent: (id) => {
        const a = this.agents.get(id);
        return a !== undefined && !CLOSED.includes(a.info.status);
      },
      queue: this.gitQueue,
      idleInspectMs: this.opts.worktrees?.idleInspectMs,
      size: this.opts.disk?.size ?? folderBytes,
      sizeMs: this.opts.worktrees?.sizeMs,
      onSize: () => void this.refreshWorktrees(),
      measure: async (row, i) => (await this.lines?.measure(row, i)) ?? null,
      beforeEnd: async (row, i) => void (await this.lines?.finalize(row, i)),
    });
    this.gitService ??= new GitService({
      project: dir,
      emit: (event) => this.emit(event),
      log: (level, message) => this.emit({ event: "log", level, message }),
      queue: this.gitQueue,
      worktrees: () => this.worktrees?.all() ?? [],
      busy: () => [...this.agents.values()].some((a) => a.info.status === "running" || a.info.status === "starting"),
      onTick: () => this.lines?.refreshProject(),
      pollMs: this.opts.throttle?.gitPollMs,
    });
    this.gitTools ??= new GitTools({
      project: dir,
      queue: this.gitQueue,
      service: () => this.gitService,
      worktree: (branch) => this.worktrees?.get(branch),
      inUse: (branch) => this.branchInUse(branch),
      workingAgents: (branch) => this.workingAgents(branch),
      editsInFlight: () => this.lines?.editsInFlight() ?? false,
      editors: (path) => this.lines?.editors(path) ?? [],
      branchLines: () => this.lines?.branchLines() ?? new Map(),
      attribution: (hash) => this.lines?.attribution(hash) ?? null,
      recordUserCommit: (c, branch) => this.lines?.recordUserCommit(c, branch),
      afterWrite: async () => {
        this.worktrees?.invalidate(); // a git write may have changed any worktree that no agent works in
        await this.refreshWorktrees();
        await this.lines?.refreshProject();
      },
      timeouts: this.opts.gitTimeouts,
      gh: this.opts.gh,
    });
    if (!this.status) {
      this.status = new StatusWriter({
        project: dir,
        gather: () => this.statusData(),
        log: (level, message) => this.emit({ event: "log", level, message }),
        ...this.opts.status,
      });
      this.status.open();
    }
    this.limitsChanged();
    try {
      this.mcp.reload();
    } catch (e) {
      this.emit({ event: "log", level: "error", message: `MCP registry not loaded: ${(e as Error).message}` });
    }
    this.purgeOldTrash();
    this.store.pruneCleanups(Date.now() - this.limits.trashDays * 86_400_000);
    this.recordOutsideChanges();
    this.reloadWorkflows(true);
    const snapshot = this.snapshot();
    this.notesJson = JSON.stringify(snapshot.notes);
    this.emit({ event: "memory.updated", notes: snapshot.notes });
    this.watchNotes();
    this.artifactsJson = JSON.stringify(snapshot.artifacts);
    this.emit({ event: "artifacts.updated", artifacts: snapshot.artifacts });
    this.watchArtifacts();
    this.emit({ event: "screenshots.updated", screenshots: snapshot.screenshots });
    this.emit({ event: "trash.updated", trash: snapshot.trash ?? [] });
    this.watchWorkflows();
    this.checkDisk();
    void hasCommit(dir).then((yes) => (this.canMakeWorktrees = yes));
    this.setupJson = JSON.stringify(this.setupState()); // the snapshot carries it; only a change is sent
    if (!this.diskTimer) {
      this.diskTimer = setInterval(() => {
        this.checkDisk();
        this.emitSetupState();
      }, this.opts.disk?.pollMs ?? DISK_CHECK_MS);
      this.diskTimer.unref?.();
    }
    // Worktrees of earlier runs: drop what is gone, remove clean leftovers, then send the list.
    this.reconciling = this.worktrees
      .reconcile()
      .catch((e) => this.emit({ event: "log", level: "warn", message: `worktrees not reconciled: ${(e as Error).message}` }))
      .then(() => this.refreshWorktrees())
      .then(() => this.gitService?.refresh())
      .then(() => this.lines?.refreshProject())
      .then(() => this.gitService?.start())
      .catch((e) => this.emit({ event: "log", level: "warn", message: `git summary not computed: ${(e as Error).message}` }));
    // Every server is checked for every account, but the snapshot does not wait for it.
    if (this.initialCheck) clearTimeout(this.initialCheck);
    this.initialCheck = setTimeout(() => {
      this.initialCheck = null;
      this.mcp.check(null, null).catch((e) => this.emit({ event: "log", level: "error", message: `MCP check failed: ${(e as Error).message}` }));
      this.checkProjectAccount();
    }, 0);
    return snapshot;
  }

  /**
   * Agents and messages of earlier runs come back. An agent that was not closed (the app quit, or crashed) is
   * `interrupted` now and saved so; it has no session until it is resumed. Ids and the record of a worktree are
   * left as they are: a resumed agent needs them.
   */
  private restoreEarlierRuns() {
    const store = this.store!;
    const queues = store.loadQueues();
    for (const stored of store.loadAgents(EARLIER_RUNS)) {
      const info = stored.info;
      const role = this.roles.get(info.role);
      const account = this.accounts.get(info.account);
      const wasOpen = !CLOSED.includes(info.status);
      let status: AgentStatus = info.status;
      let now = info.now;
      if (wasOpen) {
        status = "interrupted";
        now = "interrupted when the app closed";
        if (!role || !account) {
          status = "error";
          now = !role ? `its role "${info.role}" is no longer defined` : `its account "${info.account}" is no longer configured`;
          this.emit({ event: "log", level: "warn", message: `${info.name} (${info.id}) cannot be resumed: ${now}` });
        }
      }
      const resume = stored.resume;
      const persistent = resume?.persistent ?? (info.parentId === null && info.role === "master");
      const agent = new AgentSession(this, {
        id: info.id,
        name: info.name,
        role: role ?? stubRole(info),
        account: account ?? { name: info.account, configDir: "" },
        cwd: info.cwd,
        depth: info.depth,
        parent: info.parentId ? (this.agents.get(info.parentId) ?? null) : null,
        task: info.task,
        persistent,
        model: info.model,
        reportsItems: resume?.reportsItems ?? false,
        restored: {
          info: { ...info, status, now },
          pending: resume?.pending ?? [], // an ended agent keeps the input it never read, for a later reopen
          lastSeq: status === "interrupted" ? store.maxEventSeq(info.id) : 0,
          queue: status === "interrupted" ? (queues.get(info.id) ?? []) : [],
          waiting: status === "interrupted" ? (resume?.waiting ?? null) : null,
          lostBackground: status === "interrupted" ? (resume?.lostBackground ?? []) : [],
          worktreeEnd: resume?.worktreeEnd ?? null,
        },
      });
      this.agents.set(info.id, agent);
      if (status !== info.status) this.persist(agent);
      if (persistent && info.parentId === null) this.master = agent;
    }
    // A child that was open when the app closed still owes its result to its parent (which is open or interrupted too).
    for (const child of this.agents.values()) {
      if (!child.parent || child.info.workflowRun || !child.isInterrupted) continue;
      if (child.parent.isOpen || child.parent.isInterrupted) this.awaitResult(child.parent, child);
    }
    // Stored seqs may repeat across runs (rows from before ids were unique): they are presented as 0, 1, 2, ... in order.
    // The run may be one the sidecar continues: ids of this run are not handed out twice, whatever was stored for it.
    const own = new RegExp(`^a${store.runNumber}\\.(\\d+)$`);
    for (const id of this.agents.keys()) {
      const m = own.exec(id);
      if (m) this.nextAgent = Math.max(this.nextAgent, Number(m[1]) + 1);
    }
    for (const items of queues.values()) for (const it of items) this.nextQueueItem = Math.max(this.nextQueueItem, (Number(/\.(\d+)$/.exec(it.id)?.[1]) || 0) + 1);
    this.nextApproval = store.highestId("approvals", store.runId) + 1;
    this.router.seed(store.highestId("questions", store.runId) + 1);
    this.messages = store.loadMessages(MAX_TIMELINE_MESSAGES, store.runId).map((m, i) => ({ ...m, seq: i })); // this run only: the Timeline starts empty with every new session
    this.earlierMessageCount = this.messages.length;
    this.droppedEarlier = 0;
    this.nextSeq = Math.max(this.messages.length, store.maxMessageSeq() + 1);
  }

  /**
   * Billing check and usage of the account the project uses, in the background, so the status bar has
   * them before the first agent. It is the same check an agent start runs (`ensureAccount`, one /usage
   * probe, no model turn) and its result is kept for PROBE_MAX_AGE_MS, so the first agent does not run
   * it again. A failure is shown on the account (`problem`) and is checked again at the next start.
   */
  private checkProjectAccount() {
    const account = this.defaultAccount ? this.accounts.get(this.defaultAccount) : undefined;
    if (!account || this.closed) return;
    this.ensureAccount(account).catch((e) => this.emit({ event: "log", level: "info", message: `account check at project open: ${(e as Error).message}` }));
  }

  /** Resolves when the worktrees of earlier runs have been checked (the list is complete after it). */
  ready(): Promise<void> {
    return this.reconciling;
  }

  snapshot(): Snapshot {
    return {
      project: this.project,
      defaultAccount: this.defaultAccount,
      agents: [...this.agents.values()].map((a) => ({ ...a.info })),
      approvals: [...[...this.approvals.values()].map((p) => p.approval), ...this.resolvedApprovals],
      questions: this.router.all().filter((q) => q.targetId === USER.id).map(toWireQuestion),
      accounts: [...this.accountState.values()].map((a) => ({ ...a })),
      roles: this.roleSummaries(),
      roleOptions: this.roleOptions(),
      roleErrors: this.roleErrorList(),
      limits: { ...this.limits, maxConcurrentByAccount: { ...this.limits.maxConcurrentByAccount } },
      limitLayers: structuredClone(this.limitLayers),
      notifications: { ...this.notifications },
      cleanupSettings: { ...this.cleanupSettings },
      messages: this.messages.map((m) => ({ ...m })),
      mcp: this.mcp.list(),
      holds: this.allHolds(),
      notes: this.project ? this.notes() : [],
      artifacts: this.project ? this.artifacts() : [],
      screenshots: this.project ? this.screenshots() : [],
      trash: this.project ? this.trash() : [],
      tasks: this.board?.list() ?? [],
      worktrees: this.worktreeList.map((w) => ({ ...w })),
      ...(this.disk ? { disk: { ...this.disk } } : {}),
      ...(this.project ? { worktreeSetup: this.setupState() } : {}),
      workflows: structuredClone(this.workflows),
      workflowRuns: this.runs.recent(),
      waitCyclesRefused: 0, // nothing waits for an answer any more, so no ask is refused for a cycle (the wire field stays)
      ...(this.usage ? { usage: this.usage.snapshot() } : {}),
      ...(this.lines ? { lines: this.lines.live() } : {}),
      queues: [...this.agents.values()].filter((a) => a.queueItems().length > 0).map((a) => ({ agentId: a.info.id, items: a.queueItems() })),
      backgroundTasks: this.backgroundTasks(),
      ...(this.gitService?.summary() ? { git: { ...this.gitService.summary()! } } : {}),
    };
  }

  /**
   * The user writes to Master. `attachments` are image files (checked and copied first: any problem fails the request and nothing is
   * queued). A Master that is busy queues the message; `now` interrupts its turn so the message goes in at once.
   */
  async sendToMaster(text: string, attachments: string[] = [], now = false): Promise<AgentInfo> {
    if (!this.project) throw new Error("open a project first");
    return this.sendToMasterPrepared(text, this.prepareAttachments(attachments), now);
  }

  private async sendToMasterPrepared(text: string, attachments: Attachment[], now: boolean): Promise<AgentInfo> {
    if (!this.masterStarting) this.runForNewMaster();
    try {
      this.store?.setRunTitleOnce(text);
      this.usage?.scheduleSync();
    } catch {
      // the title is only a name for the run in reports
    }
    if (this.master?.isOpen || this.master?.isInterrupted) {
      this.master.sendFromUser(text, attachments, now);
      this.logMessage(null, this.master, "you", text);
      this.resumeForMessage(this.master);
      return this.master.info;
    }
    if (this.masterStarting) {
      // A first message is already starting Master (its pre-flight can take a while): this one follows it.
      await this.masterStarting.catch(() => {});
      return this.sendToMasterPrepared(text, attachments, now);
    }
    const role = this.role("master");
    this.masterStarting = this.createAgent(role, null, MASTER_TASK, true, undefined, { text, from: "you" }).then((a) => (this.master = a));
    let agent: AgentSession;
    try {
      agent = await this.masterStarting;
    } finally {
      this.masterStarting = null;
    }
    agent.firstAttachments = attachments;
    this.logMessage(null, agent, "you", text);
    if (agent.info.status !== "held") this.launch(agent, text, "you");
    return agent.info;
  }

  /** Checks and copies the images of a message into the project (see attachments.ts). */
  private prepareAttachments(paths: string[]): Attachment[] {
    if (paths.length === 0) return [];
    const project = this.requireProject();
    return prepareAttachments(paths, project, this.store?.runId ?? "run-0", () => `${Date.now().toString(36)}${(this.nextAttachment++).toString(36)}`);
  }

  /**
   * The open Master, or a new one for a workflow the user starts. That Master is created idle, like
   * any other, but its session is not opened and it is sent nothing: no model turn is spent. The
   * session opens when the first message reaches it (see `wakeRequested`).
   */
  private async masterForRun(): Promise<AgentSession> {
    for (;;) {
      if (this.master?.isOpen) return this.master;
      if (this.masterStarting) {
        await this.masterStarting.catch(() => {});
        continue;
      }
      this.runForNewMaster();
      this.masterStarting = this.createAgent(this.role("master"), null, MASTER_TASK, true, undefined, { text: null, from: "you" }, undefined, undefined, true).then(
        (a) => (this.master = a),
      );
      try {
        return await this.masterStarting;
      } finally {
        this.masterStarting = null;
      }
    }
  }

  /** The user writes to an agent: delivered at once when it is idle, else queued (see AgentSession.sendFromUser). */
  sendToAgent(agentId: string, text: string, attachments: string[] = [], now = false): void | Promise<void> {
    const agent = this.agent(agentId);
    const prepared = this.prepareAttachments(attachments);
    if (agent.isClosed || this.reopening.has(agent)) {
      // An agent that has ended is reopened with the user's message (its context is kept); see `reopen`.
      return this.reopen(agent, "you", () => void agent.sendFromUser(text, prepared, now)).then(() => this.logMessage(null, agent, "you", text));
    }
    agent.sendFromUser(text, prepared, now);
    this.logMessage(null, agent, "you", text);
    this.resumeForMessage(agent);
  }

  /** Changes the text of a queued message. */
  queueEditRequest(agentId: string, id: string, text: string): Record<string, never> {
    this.agent(agentId).queueEdit(id, text);
    return {};
  }

  queueRemoveRequest(agentId: string, id: string): Record<string, never> {
    this.agent(agentId).queueRemove(id);
    return {};
  }

  /** A queued message goes first and the agent's turn is interrupted; a paused or interrupted agent is resumed. */
  queueSendNowRequest(agentId: string, id: string): Record<string, never> {
    const agent = this.agent(agentId);
    agent.queueSendNow(id);
    this.resumeForMessage(agent);
    return {};
  }

  /** The full input and output of a tool call of an agent's transcript. */
  toolDetailRequest(agentId: string, callId: string): ToolDetail {
    this.agent(agentId);
    const detail = this.store?.toolCall(agentId, callId);
    if (!detail) throw new Error(`no tool call ${callId} is stored for this agent`);
    return detail;
  }

  /** Stops a background task of an agent; with `notify` the agent is told. */
  async backgroundStopRequest(agentId: string, taskId: string, notify: boolean): Promise<Record<string, never>> {
    await this.agent(agentId).stopBackgroundTask(taskId, notify);
    return {};
  }

  /**
   * Closes the agent's session and opens the same conversation again with the role's current settings (model, tools, effort,
   * system prompt). Only for an open agent that has a session. See AgentSession.beginRoleRestart for what the agent is told.
   */
  async agentRestartRequest(agentId: string): Promise<Record<string, never>> {
    const agent = this.agent(agentId);
    if (!agent.isOpen) throw new Error(agent.isInterrupted ? `${agent.info.name} was interrupted when the app closed. Resume it first.` : `${agent.info.name} has finished.`);
    if (!agent.info.sessionId || !agent.wasOpened) throw new Error(`${agent.info.name} has not started yet.`);
    try {
      this.reloadRoles(false);
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `roles not reloaded: ${(e as Error).message}` });
    }
    const role = this.roles.get(agent.info.role);
    if (!role) throw new Error(`the role "${agent.info.role}" is no longer defined`);
    this.cancelApprovals(agent);
    this.releaseScreenshotWaits(agent);
    const resolved = resolveTier(role, agent.info.tier ?? "normal", this.opts.modelOverride);
    agent.beginRoleRestart(role, resolved.model, resolved.effort);
    this.persist(agent);
    this.refreshRoleStale();
    void this.restartPrepared(agent, false).catch((e) => this.startFailed(agent, e));
    return {};
  }

  /** A message from the user to a paused or interrupted agent resumes it; the message is among the ones it was kept with. */
  private resumeForMessage(agent: AgentSession) {
    if (agent.isInterrupted) {
      this.resumeInterrupted(agent, true);
      return;
    }
    if (!agent.isPaused) return;
    this.resumeSession(agent, true).catch((e) => this.emit({ event: "log", level: "error", message: `could not resume ${agent.info.name}: ${(e as Error).message}` }));
  }

  /** The transcript of an agent. One that was read back from an earlier run is read from the store, also what it wrote since. */
  eventsOf(agentId: string): AgentEvent[] {
    const agent = this.agent(agentId);
    return agent.restored && this.store ? this.store.eventsOf(agentId) : agent.events;
  }

  async interrupt(agentId: string) {
    const agent = this.agent(agentId);
    if (agent.isInterrupted) throw new Error(this.interruptedNote(agent));
    await agent.interrupt();
  }

  private interruptedNote(agent: AgentSession): string {
    return `${agent.info.name} was interrupted when the app closed. Resume it first.`;
  }

  stop(agentId: string, reason?: string) {
    const agent = this.agent(agentId);
    // Stopping an agent stops everything it started.
    for (const child of this.agents.values()) if (child.parent === agent && (child.isOpen || child.isInterrupted)) this.stop(child.info.id);
    this.cancelApprovals(agent);
    this.releaseScreenshotWaits(agent);
    this.parked.delete(agent);
    agent.stop(reason);
  }

  /**
   * "New session": ends what the user has been talking to Master about and leaves the next message to start afresh.
   * One request, so the order is right and nothing starts in between.
   *
   * It stops the session: Master (open or interrupted) with everything it started, and any other agent of this run that
   * is still open, children before parents (`stop` does the same for one agent). Everything that waits on the stopped
   * agents ends the way it does when they are stopped one by one: their approvals are cancelled, the questions they asked
   * or were asked expire, their held spawns are dropped, and the workflow runs they started are stopped (not paused, not
   * failed: `parentClosed`), which also closes their gates. A run that stopped cannot start a Master of its own through
   * `masterForRun`, because nothing is left to advance it. Agents of earlier runs that are interrupted but not part of
   * this session are left alone. Then, when this run has any agent, the store starts the next run: usage, lines and the
   * run strip start again at zero, the old run keeps its rows, and the next `master.send` creates a new Master in the new
   * run. Tasks, notes, artifacts, worktrees and git state are not touched.
   */
  newSession(): SessionReset {
    this.requireProject();
    const store = this.store!;
    if (this.masterStarting) throw new Error("Master is still starting. Try again in a moment.");
    const runId = store.runId;
    const live = (a: AgentSession) => a.isOpen || a.isInterrupted;
    const rootOf = (a: AgentSession) => {
      let cur = a;
      for (let i = 0; cur.parent && i < 100; i++) cur = cur.parent;
      return cur;
    };
    const master = this.master && live(this.master) ? this.master : null;
    const session = [...this.agents.values()].filter((a) => live(a) && (a.info.run === runId || (master !== null && rootOf(a) === master)));
    const runsBefore = new Set(this.runs.recent(200).filter((r) => r.status === "running" || r.status === "interrupted").map((r) => r.id));
    const stopped: string[] = [];
    for (const a of session.sort((x, y) => y.info.depth - x.info.depth)) {
      if (!live(a)) continue; // stopped with its parent's children already
      this.stop(a.info.id);
      stopped.push(a.info.id);
    }
    const stoppedRuns = this.runs.recent(200).filter((r) => runsBefore.has(r.id) && r.status === "stopped").map((r) => r.id);
    if (this.runHasAgents()) {
      this.autoCleanup(store.runId);
      this.rotateRun();
    }
    return { run: store.runId, agents: stopped, workflowRuns: stoppedRuns };
  }

  /** The current run has an agent (open, finished or interrupted): it is a session, so the next Master starts a run of its own. */
  private runHasAgents(): boolean {
    const runId = this.store?.runId;
    return [...this.agents.values()].some((a) => a.info.run === runId);
  }

  /** The store starts the next run; usage, lines, the task board and the id counters start with it. The old run keeps its rows. */
  private rotateRun() {
    const store = this.store!;
    const rotate = () => {
      const next = store.startRun();
      this.runNo = next.number;
      this.nextAgent = 1;
      this.nextApproval = 1;
      this.nextHold = 1;
      // The Timeline is the run's: what was logged before stays in the database and is dropped from memory. The app clears its list when `usage.updated` names the new run.
      this.messages = [];
      this.earlierMessageCount = 0;
      this.droppedEarlier = 0;
      this.board?.startRun(next.id);
    };
    if (this.usage) this.usage.newRun(rotate);
    else rotate();
    this.linesCache = null;
    this.lines?.newRun();
    this.status?.changed();
  }

  /**
   * A new Master is about to be created. A run is a session: when this run already has agents and its Master is neither open nor
   * interrupted (so none can be resumed), the new Master starts the next run. A run with no agent (a fresh open, or after
   * "New session") is used as it is.
   */
  private runForNewMaster() {
    const live = this.master !== null && (this.master.isOpen || this.master.isInterrupted);
    if (!live && this.runHasAgents()) {
      if (this.store) this.autoCleanup(this.store.runId);
      this.rotateRun();
    }
  }

  /** The user pauses an agent. Resolves when its turn has been interrupted. */
  async pauseAgent(agentId: string): Promise<null> {
    await this.pauseSession(this.agent(agentId));
    return null;
  }

  /** The user resumes a paused or interrupted agent. */
  async resumeAgent(agentId: string): Promise<null> {
    const agent = this.agent(agentId);
    if (agent.isInterrupted) this.resumeInterrupted(agent, false);
    else await this.resumeSession(agent, false);
    return null;
  }

  /**
   * Pauses one agent by its state. An agent that was never opened leaves the queue or the hold handling and is kept in
   * `parked`; one that was opened has its pending approvals cancelled and its turn interrupted (see AgentSession.pause).
   */
  private pauseSession(agent: AgentSession): Promise<void> {
    if (agent.isInterrupted) return Promise.reject(new Error(this.interruptedNote(agent)));
    if (!agent.canPause) return Promise.reject(new Error(`${agent.info.name} is not running.`));
    const queued = this.queue.find((q) => q.agent === agent);
    const held = this.heldStarts.find((h) => h.agent === agent);
    if (queued) this.queue = this.queue.filter((q) => q !== queued);
    if (queued && !queued.resume) this.parked.set(agent, { kind: "queue", entry: queued });
    if (held) this.parkHeld(agent);
    const done = agent.pause();
    this.cancelApprovals(agent);
    this.releaseScreenshotWaits(agent);
    return done;
  }

  /** An agent waiting for an MCP server leaves the hold handling; its holds stay listed. */
  private parkHeld(agent: AgentSession) {
    const entry = this.heldStarts.find((h) => h.agent === agent);
    if (!entry) return;
    this.heldStarts = this.heldStarts.filter((h) => h !== entry);
    this.parked.set(agent, { kind: "held", entry });
  }

  private waitLine(account: string): string {
    return waitNote(account, this.activeOn(account), capFor(this.limits, account), this.pauses.get(account));
  }

  /**
   * Resumes a paused agent. One that was never opened goes back to `queued` (or `held`) and starts under the normal rules.
   * One that was opened needs a slot like any start: it shows `queued` until it has one, then gets a message with what was kept.
   */
  private async resumeSession(agent: AgentSession, fromUser: boolean): Promise<void> {
    if (!agent.isOpen || !agent.isPaused) throw new Error(`${agent.info.name} is not paused.`);
    await agent.pauseSettled();
    if (!agent.isOpen || !agent.isPaused) return; // stopped, or resumed by someone else, meanwhile
    if (agent.wasOpened && this.workplaceGone(agent)) {
      // Before anything changes: a refusal leaves the agent paused as it was. Not awaited when the folder is there, so agents
      // resumed together keep their order in the queue.
      const note = await this.workplaceReady(agent);
      if (!agent.isOpen || !agent.isPaused) return;
      if (note) agent.noteForResume(note);
    }
    const parked = this.parked.get(agent);
    this.parked.delete(agent);
    const account = agent.account.name;
    if (agent.wasOpened) {
      agent.unpause("queued", this.waitLine(account));
      this.queue.push({ agent, account, task: null, from: "you", resume: { fromUser } });
      this.refresh();
      return;
    }
    if (parked?.kind === "held") {
      const left = this.holds.filter((h) => h.agentId === agent.info.id);
      agent.unpause("held", left.length ? holdNow(left.map((h) => ({ server: h.server, reason: h.reason })), account) : "waiting for its MCP servers");
      if (left.length) this.heldStarts.push(parked.entry);
      else void this.proceed(parked.entry).catch((e) => this.startFailed(agent, e));
      return;
    }
    if (!parked) {
      // Paused while it was being made ready: that work goes on and starts it.
      agent.unpause("starting", "starting");
      return;
    }
    const entry: QueuedStart = parked.kind === "queue" ? parked.entry : { agent, account, task: parked.text, from: parked.from, restart: parked.restart };
    agent.unpause("queued", this.waitLine(account));
    this.queue.push(entry);
    this.refresh();
  }

  /**
   * Resumes an interrupted agent and its interrupted descendants, parents first. Each goes through the same steps as a
   * new start: MCP hold, account pause, the queue and the cap. `fromUser` is set when the user's message resumed the
   * agent; that message is among the input the agent holds. The workflow runs that belong to them go on with them; the
   * agents of a step that is paused stay interrupted until the user resumes the step.
   */
  private resumeInterrupted(agent: AgentSession, fromUser: boolean) {
    const family: { agent: AgentSession; fromUser: boolean }[] = [{ agent, fromUser }];
    for (let i = 0; i < family.length; i++) {
      for (const child of this.agents.values()) {
        if (child.parent === family[i]!.agent && child.isInterrupted && !this.runs.keepsInterrupted(child)) family.push({ agent: child, fromUser: false });
      }
    }
    for (const f of family) {
      this.beginRestart(f.agent, f.fromUser);
    }
    this.runs.agentsResumed(family.map((f) => f.agent));
  }

  private beginRestart(agent: AgentSession, fromUser: boolean) {
    if (agent.isPersistent && !agent.info.sessionId) {
      // A Master that was never opened waits for its first message again; a message wakes it like a new one.
      agent.becomeDormant();
      if (fromUser) this.wakeRequested(agent);
      return;
    }
    agent.leaveInterrupted("starting", "resuming after the restart");
    void this.restartPrepared(agent, fromUser).catch((e) => this.startFailed(agent, e));
  }

  /** MCP pre-flight and guards of a resume, the same as for a new agent. */
  private async restartPrepared(agent: AgentSession, fromUser: boolean) {
    const note = await this.workplaceReady(agent);
    if (!agent.isOpen) return;
    if (note) {
      if (agent.info.sessionId) agent.noteForResume(note);
      else agent.addStartNote(note);
    }
    const missing = await this.preflight(agent.role, agent.account, agent.info.name);
    if (!agent.isOpen) return;
    if (missing.length) {
      agent.hold(holdNow(missing, agent.account.name));
      this.registerHolds(agent, missing, { text: null, from: "you", restart: { fromUser } }, agent.parent);
      if (agent.isPaused) this.parkHeld(agent);
      return;
    }
    const resolved = await this.mcp.resolveForRole(agent.role, agent.account.name).catch(() => null);
    if (!agent.isOpen) return;
    if (resolved) agent.setMcp(resolved.servers, this.optionalOnly(agent.role, resolved.unavailable));
    this.continueRestart(agent, { fromUser });
  }

  /** The resumed agent goes through the pause and the cap: it opens its session now or waits in the queue. */
  private continueRestart(agent: AgentSession, restart: { fromUser: boolean }) {
    if (agent.isPaused) {
      this.parked.set(agent, { kind: "start", text: null, from: "you", restart });
      return;
    }
    const account = agent.account.name;
    const wait = this.gate(account, agent);
    if (wait === null) {
      this.startResumed(agent, restart.fromUser);
      return;
    }
    agent.queueForRestart(wait);
    this.queue.push({ agent, account, task: null, from: "you", restart });
    this.refresh();
  }

  /** Opens the session of a resumed agent: with the stored SDK session, or from scratch with its task when it never opened one. */
  private startResumed(agent: AgentSession, fromUser: boolean) {
    if (agent.isPaused) {
      this.parked.set(agent, { kind: "start", text: null, from: "you", restart: { fromUser } });
      return;
    }
    if (agent.info.sessionId) {
      agent.startResumed(fromUser);
      return;
    }
    // Without a session of its own (stopped while queued, never started) the agent starts from its task; a reopened one gets the new message after it.
    this.launch(agent, fromUser && !agent.isReopening ? null : agent.info.task, agent.parent?.info.name ?? "you");
  }

  private startFailed(agent: AgentSession, e: unknown) {
    this.emit({ event: "log", level: "error", message: `could not start ${agent.info.name}: ${(e as Error).message}` });
    agent.stop(`could not start: ${(e as Error).message}`);
  }

  resolveApproval(approvalId: string, decision: ApprovalDecision) {
    const p = this.approvals.get(approvalId);
    if (!p) throw new Error(`no pending approval ${approvalId}`);
    if (decision === "allow_always" && p.kind === "fan_out") {
      this.fanOutAlways.add(p.agent.role.name);
    } else if (decision === "allow_always" && p.kind === "capture_app") {
      const app = appKey(String(p.input.app ?? ""));
      this.captureApps.add(app);
      this.store?.allowCaptureApp(app);
      this.finishApproval(p, "allow", true);
      for (const other of [...this.approvals.values()]) {
        if (other !== p && other.kind === "capture_app" && appKey(String(other.input.app ?? "")) === app) this.finishApproval(other, "allow", true);
      }
      return;
    } else if (decision === "allow_always" && p.workflow === undefined) {
      const role = p.agent.role;
      const list = this.runtimeRules.get(role.name) ?? [];
      const added = ruleForAlways(p.tool).filter((r) => !list.includes(r));
      if (added.length > 0) {
        list.push(...added);
        this.runtimeRules.set(role.name, list);
        for (const rule of added) this.store?.saveAlwaysRule(role.name, rule);
        this.finishApproval(p, "allow", true);
        // Other waiting calls of the same role that the new rules allow need no answer.
        for (const other of [...this.approvals.values()]) {
          if (other === p || other.kind !== "tool" || other.workflow !== undefined || other.agent.role.name !== role.name) continue;
          if (isPreApproved(this.rulesFor(role), other.tool, other.input, other.agent.info.cwd)) this.finishApproval(other, "allow", true);
        }
        return;
      }
    }
    this.finishApproval(p, decision === "deny" ? "deny" : "allow", decision === "allow_always");
  }

  /** The user answers a question an agent asked them. */
  answerQuestion(questionId: string, text: string) {
    const q = this.router.get(questionId);
    if (!q || q.targetId !== USER.id) throw new Error(`no question ${questionId} for the user`);
    try {
      this.router.reply(USER.id, questionId, text);
    } catch (e) {
      if (e instanceof RouterError) throw new Error(e.message);
      throw e;
    }
    this.logMessage(null, { id: q.askerId, name: q.askerName }, "you", text);
  }

  /** The user lifts a pause by hand. */
  resumeAccount(name: string) {
    if (!this.accountState.has(name)) throw new Error(`unknown account "${name}"`);
    this.pauses.resume(name, true);
    this.pauseChanged(name, "resumed");
  }

  /** The user sets or clears one limit in a settings file. Writes the file, reloads and tells the app. */
  setLimit(scope: "global" | "project", key: LimitKey, account: string | null, value: number | null) {
    if (scope === "project" && !this.project) throw new Error("open a project first to set a project limit");
    const file = scope === "global" ? globalLimitsFile() : projectLimitsFile(this.project!);
    const layer = applyLimit(readLimitsFile(file), key, account, value);
    writeLimitsLayer(file, layer);
    this.limitLayers = loadLimitLayers(this.project);
    this.limits = this.project ? loadLimits(this.project) : mergeLimits(DEFAULT_LIMITS, this.limitLayers.global);
    this.limitsChanged();
    const { limits, limitLayers } = this.snapshot();
    this.emit({ event: "limits.updated", limits, limitLayers });
  }

  /**
   * The user picks the account for agents started from now on. Rewrites `.metal/project.toml` (the rest of the
   * file is kept), then checks the account's usage in the background. Agents already open keep their account.
   */
  projectAccountSet(account: string): Record<string, never> {
    const project = this.requireProject();
    if (!this.accounts.has(account)) throw new Error(`"${account}" is not a configured account. Configured: ${[...this.accounts.keys()].join(", ")}`);
    writeProjectAccount(join(project, ".metal", "project.toml"), account);
    this.defaultAccount = account;
    this.emit({ event: "project.updated", defaultAccount: account });
    this.checkProjectAccount();
    return {};
  }

  /** The user switches one automatic-cleanup setting. Writes the global settings file and tells the app. */
  setCleanupSetting(key: CleanupSettingKey, value: boolean) {
    const file = globalNotificationsFile();
    writeCleanupSettingsFile(file, applyCleanupSetting(readCleanupSettingsFile(file), key, value));
    this.cleanupSettings = readCleanupSettingsFile(file);
    this.emit({ event: "cleanup.settings_updated", settings: { ...this.cleanupSettings } });
    return {};
  }

  /** The user switches one Mac notification. Writes the global settings file and tells the app. */
  setNotification(key: NotificationKey, value: boolean) {
    const file = globalNotificationsFile();
    writeNotificationsFile(file, applyNotification(readNotificationsFile(file), key, value));
    this.notifications = readNotificationsFile(file);
    this.emit({ event: "notifications.updated", notifications: { ...this.notifications } });
    return {};
  }

  /** Call after editing `limits`: pauses and the queue are re-evaluated against the new values. */
  limitsChanged() {
    for (const name of this.accountState.keys()) this.checkThreshold(name);
    this.refresh();
  }

  shutdown() {
    // First: the agents are still open here, and the last write says so (they are saved as interrupted below).
    this.status?.close();
    this.status = null;
    for (const t of this.pauseTimers.values()) clearTimeout(t);
    this.pauseTimers.clear();
    if (this.initialCheck) clearTimeout(this.initialCheck);
    this.closed = true;
    if (this.worktreePoll) clearInterval(this.worktreePoll);
    this.worktreePoll = null;
    if (this.diskTimer) clearInterval(this.diskTimer);
    this.diskTimer = null;
    this.gitService?.stop();
    this.stopWatchingNotes();
    this.stopWatchingArtifacts();
    this.stopWatchingWorkflows();
    this.runs.shutdown(); // before the agents are stopped: a run that is still going stays "running" in the store
    if (this.mcpDebounce) clearTimeout(this.mcpDebounce);
    this.mcpDebounce = null;
    this.mcp.shutdown();
    this.router.dispose();
    // Nothing starts or is resumed from here on; every open agent is kept as interrupted, without a stop result for its spawner.
    this.queue = [];
    this.heldStarts = [];
    // Askers still waiting for an answer are told, for when they are resumed, that the app was closed before one came. All of them first: suspending an agent expires the questions asked of it.
    for (const q of this.router.all()) {
      const asker = this.agents.get(q.askerId);
      if (q.status === "pending" && asker?.isOpen) asker.receive(`No answer to ${q.id} from ${q.targetName}`, "The app was closed before an answer came. Ask again if you still need it.", "Metal", true);
    }
    for (const agent of [...this.agents.values()]) if (agent.isOpen) this.suspendForShutdown(agent);
    this.lines?.close();
    this.usage?.close();
    this.lines = this.usage = this.reports = this.gitService = this.gitTools = null;
    try {
      this.ledgerHandle?.close();
    } catch {
      // closed already
    }
    this.ledgerHandle = null;
    this.store?.close();
    this.store = null; // work still in flight (a git call) then has nowhere to write
  }

  /** The sidecar is closing: the agent's approvals are cancelled and its questions settled as for a stop, then it is saved as interrupted. */
  private suspendForShutdown(agent: AgentSession) {
    this.cancelApprovals(agent);
    this.releaseScreenshotWaits(agent);
    this.parked.delete(agent);
    this.suspended.delete(agent);
    this.router.agentClosed(agent.info.id);
    this.dropHolds((h) => h.agentId === agent.info.id);
    agent.suspend();
  }

  // ---- AgentHost -----------------------------------------------------------

  roleDescription(roleName: string): string {
    return this.roles.get(roleName)?.description ?? "";
  }

  agentChanged(agent: AgentInfo) {
    const session = this.agents.get(agent.id);
    if (session) this.persist(session);
    else this.store?.saveAgent(agent);
    this.emit({ event: "agent.updated", agent: { ...agent } });
    this.refresh();
  }

  /** Saves the agent with what a resume needs and the wire shape does not hold. */
  private persist(agent: AgentSession) {
    const resume: ResumeData = { persistent: agent.isPersistent, reportsItems: agent.reportsItems, pending: agent.pendingInput(), waiting: agent.waitState(), lostBackground: agent.backgroundForResume(), worktreeEnd: agent.worktreeEnd };
    this.store?.saveAgent(agent.info, resume);
  }

  inputKept(agent: AgentSession) {
    this.persist(agent);
  }

  agentDelta(agentId: string, blockId: string, text: string) {
    this.emit({ event: "agent.delta", agentId, blockId, text });
  }

  newQueueId(): string {
    return `u${this.runNo}.${this.nextQueueItem++}`;
  }

  queueChanged(agent: AgentSession) {
    const items: QueuedMessage[] = agent.queueItems();
    this.store?.saveQueue(agent.info.id, items);
    this.emit({ event: "agent.queue", agentId: agent.info.id, items });
  }

  toolCallStarted(agent: AgentSession, call: { callId: string; tool: string; input: unknown }) {
    this.bookkeeping("tool call", () => this.store?.saveToolCall(agent.info.id, call.callId, call.tool, JSON.stringify(call.input ?? {}, null, 2)));
  }

  toolCallFinished(agent: AgentSession, callId: string, result: string, isError: boolean) {
    this.bookkeeping("tool result", () => this.store?.finishToolCall(agent.info.id, callId, result, isError));
  }

  /** Every background task of the run's agents that is running. */
  private backgroundTasks(): BackgroundTask[] {
    return [...this.agents.values()].flatMap((a) => a.backgroundTasks());
  }

  /** The longest a `wait` lasts (see AgentSession.waitCall). */
  maxWaitMinutes(): number {
    return this.limits.maxWaitMinutes;
  }

  backgroundChanged(agent: AgentSession) {
    this.persist(agent); // the commands a resume must say were lost
    const tasks = this.backgroundTasks();
    const json = JSON.stringify(tasks);
    if (json === this.backgroundJson) return;
    this.backgroundJson = json;
    this.emit({ event: "background.changed", tasks });
  }

  agentEvent(entry: AgentEvent) {
    this.store?.saveEvent(entry);
    this.emit({ event: "agent.event", entry });
  }

  private refOf(agent: AgentSession): AgentRef {
    return { id: agent.info.id, name: agent.info.name, role: agent.info.role, account: agent.info.account, workflowRun: agent.info.workflowRun ?? null, model: agent.info.model };
  }

  /** A failure in the usage or lines bookkeeping is a warning; the turn goes on. */
  private bookkeeping<T>(what: string, f: () => T): T | undefined {
    try {
      return f();
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `${what} not recorded: ${(e as Error).message}` });
      return undefined;
    }
  }

  usageSeen(agent: AgentSession, messageId: string, usage: unknown, model: string | null) {
    this.bookkeeping("usage", () => this.usage?.seen(this.refOf(agent), messageId, usage, model));
  }

  turnResult(agent: AgentSession, result: any) {
    return this.bookkeeping("usage", () => this.usage?.recordResult(this.refOf(agent), result));
  }

  agentSettled(agent: AgentSession) {
    this.bookkeeping("usage", () => this.usage?.flushPartial(this.refOf(agent)));
  }

  toolUse(agent: AgentSession, block: { id?: string; name?: string; input?: Record<string, unknown> }) {
    this.bookkeeping("lines", () => this.lines?.toolUse({ id: agent.info.id, name: agent.info.name, role: agent.info.role, branch: agent.info.branch }, block));
  }

  toolResult(_agent: AgentSession, toolUseId: string, isError: boolean) {
    this.bookkeeping("lines", () => this.lines?.toolResult(toolUseId, isError));
  }

  requestApproval(agent: AgentSession, tool: string, input: Record<string, unknown>, reason?: string): Promise<"allow" | "deny"> {
    return this.openApproval(agent, tool, input, summarizeCall(tool, input), reason ?? `Not pre-approved for the ${agent.role.title} role.`, "tool");
  }

  private openApproval(
    agent: AgentSession,
    tool: string,
    input: Record<string, unknown>,
    summary: string,
    reason: string,
    kind: PendingApproval["kind"],
    workflow?: string,
  ): Promise<"allow" | "deny"> {
    return new Promise((res) => {
      const approval: Approval = {
        id: `ap${this.runNo}.${this.nextApproval++}`,
        agentId: agent.info.id,
        agentName: agent.info.name,
        tool,
        summary,
        reason,
        time: localTime(),
        status: "pending",
      };
      this.approvals.set(approval.id, { approval, agent, tool, input, resolve: res, kind, workflow });
      this.store?.saveApproval(approval);
      this.emit({ event: "approval.requested", approval });
      this.logMessage(agent, null, "you", `Approval needed: ${summary}`);
    });
  }

  rulesFor(role: Role): readonly string[] {
    const extra = this.runtimeRules.get(role.name);
    return extra ? [...role.allowedTools, ...extra] : role.allowedTools;
  }

  async spawnChild(parent: AgentSession, roleName: string, task: string, inWorktreeOf?: string, taskId?: number, tier?: Tier, name?: string): Promise<AgentSession> {
    const role = roleName.trim().toLowerCase();
    if (!parent.role.canSpawn.includes(role)) {
      throw new Error(`the ${parent.role.title} role may not start "${roleName}". Allowed: ${parent.role.canSpawn.join(", ") || "none"}.`);
    }
    return this.startChild(parent, role, task, task, { inWorktreeOf, fanOut: true, taskId, tier, name });
  }

  /**
   * Creates and starts a child of `parent`: depth cap, account pause, concurrency queue, MCP holds and
   * worktree isolation apply. The spawn rights of the parent's role are checked by `spawnChild`; a
   * workflow step skips them and the fan-out approval. `task` is what the agent's card shows, `message` its first message.
   */
  private async startChild(
    parent: AgentSession,
    roleName: string,
    task: string,
    message: string,
    opts: { inWorktreeOf?: string; fanOut: boolean; taskId?: number; tier?: Tier; name?: string; workflow?: { run: string; step: string; item?: number; reportItems?: boolean } },
  ): Promise<AgentSession> {
    const pins: string[] = []; // worktrees made again for this agent: they stay while it is made
    try {
      return await this.startChildNow(parent, roleName, task, message, opts, pins);
    } finally {
      for (const branch of pins) this.worktrees?.unpin(branch);
    }
  }

  private async startChildNow(
    parent: AgentSession,
    roleName: string,
    task: string,
    message: string,
    opts: { inWorktreeOf?: string; fanOut: boolean; taskId?: number; tier?: Tier; name?: string; workflow?: { run: string; step: string; item?: number; reportItems?: boolean } },
    pins: string[],
  ): Promise<AgentSession> {
    const name = roleName;
    if (parent.info.depth + 1 > this.limits.maxDepth) {
      throw new Error(`spawn depth limit of ${this.limits.maxDepth} reached`);
    }
    if (!task.trim()) throw new Error("the task is empty");
    const workplace = opts.inWorktreeOf ? (opts.inWorktreeOf.trim() === "feature" ? await this.featureWorkplace(parent, pins) : await this.workplaceOf(opts.inWorktreeOf, pins)) : undefined;
    const role = this.role(name);
    // An agent that needs a new worktree waits while the disk is nearly full (one that works in an existing folder does not).
    const diskNote = !workplace && role.isolation === "worktree" && this.worktrees && this.canMakeWorktrees ? (this.checkDisk()?.low ? lowDiskNote(this.disk!.freeBytes) : null) : null;
    const open = this.openChildren(parent) + (this.reservedSpawns.get(parent) ?? 0);
    if (role.waitsForDesign) this.checkDesignGate(role, opts.taskId);
    if (opts.taskId !== undefined) {
      this.checkTaskLink(opts.taskId);
      message = this.checkNeedsAndFiles(opts.taskId, message);
    }
    const resolved = resolveTier(role, opts.tier ?? (opts.taskId !== undefined ? this.board?.get(opts.taskId)?.tier : undefined) ?? "normal", this.opts.modelOverride);
    if (opts.fanOut) this.reservedSpawns.set(parent, (this.reservedSpawns.get(parent) ?? 0) + 1);
    if (opts.taskId !== undefined) this.linkingTasks.add(opts.taskId);
    let child: AgentSession;
    try {
      if (opts.fanOut && needsFanOutApproval(open, this.limits, parent.role.name, this.fanOutAlways)) {
        const input = { role: role.name, task };
        const decision = await parent.awaitingApproval(`Start ${role.title}: ${clip(task, 120)}`, () =>
          this.openApproval(parent, "spawn_agent", input, `Start ${role.title}: ${clip(task, 120)}`, fanOutReason(parent.info.name, open, this.limits), "fan_out"),
        );
        if (decision === "deny") {
          throw new Error("the user declined to start another agent. Continue your task with the agents you already have.");
        }
      }
      child = await this.createAgent(role, parent, task, false, (account) => (diskNote !== null && this.disk?.low ? lowDiskNote(this.disk.freeBytes) : this.gate(account.name)), { text: message, from: parent.info.name }, workplace, opts.workflow, false, opts.taskId, resolved, opts.name);
      if (workplace?.note) child.addStartNote(workplace.note);
    } finally {
      if (opts.taskId !== undefined) this.linkingTasks.delete(opts.taskId);
      if (opts.fanOut) {
        const left = (this.reservedSpawns.get(parent) ?? 1) - 1;
        if (left > 0) this.reservedSpawns.set(parent, left);
        else this.reservedSpawns.delete(parent);
      }
    }
    this.logMessage(parent, child, "spawn", task);
    if (!opts.workflow) this.awaitResult(parent, child);
    if (child.info.status === "held") {
      // Waits for its holds to be released, see releaseHolds.
    } else if (child.info.status === "queued") {
      this.queue.push({ agent: child, account: child.account.name, task: message, from: parent.info.name });
      this.refresh();
    } else {
      this.launch(child, message, parent.info.name);
    }
    if (workplace) this.queueWorktreeRefresh();
    return child;
  }

  /** `child`'s result will reach `parent` as a message when it ends. */
  private awaitResult(parent: AgentSession, child: AgentSession) {
    const set = this.awaited.get(parent) ?? new Set<AgentSession>();
    set.add(child);
    this.awaited.set(parent, set);
    void child.finished.then((text) => this.deliverResult(parent, child, text));
  }

  /**
   * A child ended: its result goes to its parent as a message, which wakes the parent when it is idle. Nothing goes when the
   * parent stopped the child. A parent that has ended meanwhile cannot take it: that is written to the parent's log and to the
   * log of the app, so the result does not vanish without a trace.
   *
   * `awaited` holds a child from the moment it is started until its result is delivered or given up, whatever state the child is
   * in (a settled child whose result waits for its closing note is still counted by `openWork`). A child leaves the set only
   * here (delivered, or the parent had ended), in `stopChild` (the parent stopped it) and in `agentClosed` when the parent
   * itself ends (its open children are stopped without a result; the settled ones stay, to be reported as not delivered).
   */
  private deliverResult(parent: AgentSession, child: AgentSession, text: string) {
    const set = this.awaited.get(parent);
    if (!set?.delete(child)) return; // stopped by its parent (stopChild), or already delivered
    if (set.size === 0) this.awaited.delete(parent);
    if (!parent.isOpen && !parent.isInterrupted) {
      const note = `Result from ${child.info.name} was not delivered: ${parent.info.name} had ended`;
      parent.noteSystem(note);
      this.emit({ event: "log", level: "warn", message: note });
      return;
    }
    try {
      const n = seqOf(child.info) ?? 1;
      const ending = child.info.ending ?? null;
      const label = ending === null ? "" : ` (${ENDING_LABEL[ending]})`;
      const closed = (ending === null || ending === "reported" ? "" : `\n\n${child.info.name} is closed. message_agent reopens it with its context.`) + this.nowFree(child);
      parent.receive(`Result from ${child.info.name}${label}`, this.cutForMaster(parent, child, text, `results/${child.info.id}-${child.info.role}-${n}.md`, closed), child.info.name, false, true);
    } catch {
      // the parent ended meanwhile
    }
  }

  openWork(agent: AgentSession): OpenWork[] {
    const out: OpenWork[] = [];
    // Every child whose result has not been delivered counts, also one that has settled and waits for its closing note: its result is on the way.
    for (const c of this.awaited.get(agent) ?? []) out.push({ label: c.info.name, blocks: true });
    for (const id of this.runs.openRunsOf(agent)) out.push({ label: `run ${id}`, blocks: true });
    for (const q of this.router.all()) if (q.status === "pending" && q.askerId === agent.info.id) out.push({ label: `an answer from ${q.targetName}`, blocks: false });
    for (const a of this.agents.values()) if (a.parent === agent && a.info.workflowRun && (a.isOpen || a.isInterrupted)) out.push({ label: a.info.name, blocks: true });
    return out;
  }

  /** One of `parent`'s own agents that is not over, for stop_agent and message_agent. Throws with the tool's error text. */
  private liveChild(parent: AgentSession, name: string): AgentSession {
    const child = this.childByName(parent, name);
    if (!child) {
      const names = this.childrenOf(parent).map((a) => a.name);
      throw new Error(`you did not start an agent named "${name}". Your agents: ${names.join(", ") || "none"}.`);
    }
    if (!child.isOpen && !child.isInterrupted) throw new Error(`${child.info.name} has already ended.`);
    return child;
  }

  stopChild(parent: AgentSession, name: string): string {
    const child = this.liveChild(parent, name);
    const set = this.awaited.get(parent);
    set?.delete(child); // no result message follows
    if (set?.size === 0) this.awaited.delete(parent);
    this.stoppedByParent.add(child); // and no "not delivered" note for the messages it had not read
    this.stop(child.info.id, `stopped by ${parent.info.name}`);
    return `Stopped ${child.info.name}.`;
  }

  /** One of `parent`'s own agents, running or ended, for message_agent. Throws with the tool's error text. */
  private reachableChild(parent: AgentSession, name: string): AgentSession {
    const child = this.childByName(parent, name);
    if (!child) {
      const names = this.childrenOf(parent).map((a) => a.name);
      throw new Error(`you did not start an agent named "${name}". Your agents: ${names.join(", ") || "none"}.`);
    }
    return child;
  }

  messageChild(parent: AgentSession, name: string, text: string): string | Promise<string> {
    const child = this.reachableChild(parent, name);
    const send = () => child.receiveMessage(parent.info.name, text);
    if (child.isClosed || this.reopening.has(child)) return this.reopen(child, parent.info.name, send).then(() => `Reopened ${child.info.name} with your message.`);
    send();
    return `Message sent to ${child.info.name}. It reads it at its next tool call, or when its turn ends.`;
  }

  // ---- reopening an ended agent ----------------------------------------------

  /** Why an ended agent cannot be reopened, or null. The text goes to the caller of message_agent or to the user. */
  private reopenProblem(agent: AgentSession): string | null {
    const name = agent.info.name;
    if (this.closed) return `${name} cannot be reopened: the app is closing.`;
    if (agent.isPersistent) return `${name} is a Master and never ends, so there is nothing to reopen. Write to Master in the chat: that starts a new one.`;
    if (agent.info.workflowRun) return `${name} is an agent of workflow run ${agent.info.workflowRun}: its run owns it, so it cannot be reopened. Start a new agent instead.`;
    if (!this.roles.has(agent.info.role)) return `${name} cannot be reopened: its role "${agent.info.role}" is no longer defined. Start a new agent instead.`;
    if (!this.accounts.has(agent.info.account)) return `${name} cannot be reopened: its account "${agent.info.account}" is no longer configured. Start a new agent instead.`;
    if (!agent.info.sessionId && !agent.info.task.trim()) return `${name} cannot be reopened: it has no saved session and no task to start again from. Start a new agent instead.`;
    if (agent.parent && this.awaited.get(agent.parent)?.has(agent)) return `${name}'s last result has not reached ${agent.parent.info.name} yet. Try again in a moment.`;
    return null;
  }

  /**
   * An agent that has ended is opened again, with its context (same SDK session), id, name, role, account, folder and branch.
   * `by` is the name of the agent that wrote to it, or "you" for the user; `deliver` puts the new message into the agent after it was
   * reset. Refuses, with a reason as the error text, for what cannot be reopened (see `reopenProblem`) and when its worktree cannot be
   * made again. Its result then reaches its parent as before (`awaitResult`), unless the parent has ended; its linked task goes back to
   * doing. The session opens through the same steps as a resume: MCP pre-flight, account pause, concurrency cap and queue.
   */
  private async reopen(agent: AgentSession, by: string, deliver: () => void): Promise<void> {
    for (let pending = this.reopening.get(agent); pending; pending = this.reopening.get(agent)) await pending.catch(() => {}); // one reopen at a time
    if (!agent.isClosed) {
      deliver(); // reopened by the one we waited for: this is an ordinary message now
      return;
    }
    const work = this.doReopen(agent, by, deliver);
    this.reopening.set(agent, work);
    try {
      await work;
    } finally {
      this.reopening.delete(agent);
    }
  }

  private async doReopen(agent: AgentSession, by: string, deliver: () => void): Promise<void> {
    await this.resultDelivered(agent);
    const problem = this.reopenProblem(agent);
    if (problem) throw new Error(problem);
    const place = await this.restoreWorkplace(agent);
    const again = this.reopenProblem(agent); // the state may have changed while git ran
    if (again) throw new Error(again);
    this.stoppedByParent.delete(agent);
    // The cap is asked before the status changes: an agent that must wait goes straight to `queued` and never holds a slot it was not given.
    const wait = this.gate(agent.account.name, agent);
    const fresh = place?.fresh ? `Your earlier worktree had no changes and was removed; you have a fresh one at the same path, on the current ${place.base}.` : null;
    const restored = place?.restored && place.marked && !place.fresh ? "Your worktree folder had been removed; it is back at the same path, on the same branch, with your commits." : null;
    const notes = [fresh ?? restored, place?.setup ?? null].filter((n): n is string => !!n);
    if (!agent.info.sessionId) for (const n of notes) agent.addStartNote(n); // no session to say it in: it starts again from its task
    agent.reopen(by, this.store?.maxEventSeq(agent.info.id) ?? 0, { wait, note: agent.info.sessionId && notes.length > 0 ? notes.join(" ") : null });
    if (place) agent.setWorktreeEnd(null);
    if (place && (place.path !== agent.info.cwd || place.branch !== agent.info.branch)) agent.setWorkplace(place.path, place.branch);
    const parent = agent.parent;
    if (parent) {
      if (parent.isOpen || parent.isInterrupted) this.awaitResult(parent, agent);
      else {
        const note = `${agent.info.name} was reopened, but ${parent.info.name} has ended: its next result has no receiver`;
        agent.noteSystem(`Its next result will not be delivered: ${parent.info.name} has ended`);
        this.emit({ event: "log", level: "warn", message: note });
      }
    }
    this.taskReopened(agent);
    deliver();
    if (agent.info.branch) this.queueWorktreeRefresh();
    void this.restartPrepared(agent, by === "you").catch((e) => this.startFailed(agent, e));
  }

  /**
   * An agent's last result may still be on its way to its parent (its closing note is waited for up to CLOSE_NOTE_MS). A message that
   * comes in that gap waits for the delivery, at most `reopenWaitMs`; `reopenProblem` refuses if it has still not happened.
   */
  private async resultDelivered(agent: AgentSession): Promise<void> {
    const parent = agent.parent;
    if (!parent || !this.awaited.get(parent)?.has(agent)) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const limit = new Promise<void>((resolve) => {
      timer = setTimeout(resolve, this.opts.reopenWaitMs ?? REOPEN_WAIT_MS);
      timer.unref?.();
    });
    try {
      await Promise.race([agent.finished, limit]); // `deliverResult` was attached to `finished` first: it has run when this continues
    } finally {
      clearTimeout(timer);
    }
  }

  /**
   * The folder an ended agent works in is there again: a worktree whose folder is gone is made again from its branch. Returns the
   * folder, branch and base (null for an agent in the project folder); `fresh` when the worktree had been removed as empty and a new one
   * was made at the same path. Throws a refusal with the reason, for example when the branch is gone too.
   */
  private async restoreWorkplace(agent: AgentSession, verb: "reopened" | "resumed" = "reopened"): Promise<{ path: string; branch: string; base: string; fresh: boolean; restored: boolean; marked: boolean; setup: string | null } | null> {
    const branch = agent.info.branch;
    if (!branch) return null;
    const name = agent.info.name;
    const wt = this.worktrees;
    if (!wt) throw new Error(`${name} cannot be ${verb}: it worked on branch ${branch}, but this project has no worktrees now. Start a new agent instead.`);
    // An agent that shared another's worktree (in_worktree_of) needs the owner's: its row says who the owner is.
    const owner = wt.get(branch)?.agentId ?? agent.info.id;
    const who = this.agents.get(owner)?.info ?? agent.info;
    try {
      const known = wt.get(branch);
      if ((!known || known.removedAt != null || !existsSync(known.path)) && this.checkDisk()?.low) {
        throw new Error(`there is not enough disk space to make its worktree again (${sizeText(this.disk!.freeBytes)} free). Free some space, for example by removing worktrees in the Code screen`);
      }
      const row = await wt.restore(branch, { path: agent.info.cwd, agentId: who.id, agent: who.name, run: who.run ?? null }, { emptyBefore: agent.worktreeEnd === "empty", pin: true });
      let setup: string | null = null;
      try {
        if (row.restored) {
          this.lines?.reopened(branch); // its figure was kept as final while the folder was gone
          setup = await this.runSetup(row, agent);
        }
      } finally {
        wt.unpin(branch); // the agent is being reopened: `reopening` keeps the worktree from here on
      }
      void this.refreshWorktrees();
      return { path: row.path, branch: row.branch, base: row.base, fresh: row.fresh === true, restored: row.restored === true, marked: row.wasMarked === true, setup };
    } catch (e) {
      if (e instanceof BranchGoneError && agent.worktreeEnd === "merged") {
        throw new Error(`${name} cannot be ${verb}: its branch ${branch} was merged and removed, so its work is already in the project. Start a new agent instead.`);
      }
      if (e instanceof BranchGoneError && agent.worktreeEnd === "discarded") {
        throw new Error(`${name} cannot be ${verb}: its worktree and branch ${branch} were removed with force, so its work is gone. Start a new agent instead.`);
      }
      throw new Error(`${name} cannot be ${verb}: ${(e as Error).message}. Start a new agent instead.`);
    }
  }

  /** True when the agent works in a worktree whose folder is not there (removed by a clean-up, or by hand). No git call. */
  private workplaceGone(agent: AgentSession): boolean {
    const branch = agent.info.branch;
    const wt = this.worktrees;
    if (!branch || !wt) return false;
    const known = wt.get(branch);
    return !known || known.removedAt != null || !existsSync(agent.info.cwd);
  }

  /** An interrupted or paused agent is about to continue: its worktree folder must be there. Returns a note for the agent when it had to be made again; throws a refusal when it cannot be. */
  private async workplaceReady(agent: AgentSession): Promise<string | null> {
    if (!this.workplaceGone(agent)) return null;
    const place = await this.restoreWorkplace(agent, "resumed");
    if (!place) return null;
    agent.setWorktreeEnd(null);
    if (place.path !== agent.info.cwd || place.branch !== agent.info.branch) agent.setWorkplace(place.path, place.branch);
    this.queueWorktreeRefresh();
    const first = place.fresh
      ? `Your earlier worktree had no changes and was removed; you have a fresh one at the same path, on the current ${place.base}.`
      : "Your worktree folder had been removed; it is back at the same path, on the same branch, with your commits. Uncommitted changes that were in it are gone.";
    return place.setup ? `${first} ${place.setup}` : first;
  }

  suspendOnLimit(agent: AgentSession): boolean {
    if (this.pauses.get(agent.account.name)?.kind !== "rejected") return false;
    this.suspended.add(agent);
    return true;
  }

  childByName(parent: AgentSession, name: string): AgentSession | undefined {
    const wanted = name.trim().toLowerCase();
    return [...this.agents.values()].find(
      (a) => a.parent === parent && (a.info.name.toLowerCase() === wanted || a.info.id.toLowerCase() === wanted || (a.info.seq !== undefined && `${a.role.title} #${a.info.seq}`.toLowerCase() === wanted)),
    );
  }

  askQuestion(asker: AgentSession, target: AskTarget, text: string): { id: string; waitingFor: string } | Promise<{ id: string; waitingFor: string }> {
    let session: AgentSession | null = null;
    if (target.kind === "parent") {
      if (asker.parent) session = asker.parent;
    } else if (target.kind === "agent") {
      const wanted = target.name.trim().toLowerCase();
      session = [...this.agents.values()].find((a) => a.isOpen && a.info.name.toLowerCase() === wanted) ?? null;
      // An ended child of the asker is reopened with the question; any other ended agent stays out of reach.
      const ended = session ? undefined : [...this.agents.values()].find((a) => a.parent === asker && (a.isClosed || this.reopening.has(a)) && a.info.name.toLowerCase() === wanted);
      if (ended && (ended.role.metalTools as string[]).includes("reply")) {
        return this.reopen(ended, asker.info.name, () => {}).then(() => this.askQuestion(asker, target, text));
      }
      if (!session) {
        const open = [...this.agents.values()].filter((a) => a.isOpen && a !== asker).map((a) => a.info.name);
        throw new Error(`there is no open agent named "${target.name}". Open agents: ${open.join(", ") || "none"}.`);
      }
    }
    if (session?.isInterrupted) throw new Error(`${session.info.name} was interrupted when the app closed and is not running`);
    if (session && !session.isOpen) throw new Error(`${session.info.name} has finished`);
    if (session && !(session.role.metalTools as string[]).includes("reply")) {
      throw new Error(`${session.info.name} cannot receive questions (its role has no reply tool).`);
    }
    const party = session ? { id: session.info.id, name: session.info.name } : USER;
    const { question, outcome } = this.router.ask({ id: asker.info.id, name: asker.info.name }, party, text);
    if (session) this.logMessage(asker, session, "ask", text);
    else this.logMessage(asker, null, "you", `Question: ${text}`);
    if (session) {
      session.receive(`Question ${question.id} from ${asker.info.name}`, `${text}\nAnswer with the reply tool, id "${question.id}".`, asker.info.name);
    } else {
      const wire = toWireQuestion(question);
      this.store?.saveQuestion(wire);
      this.emit({ event: "question.asked", question: wire });
    }
    // The call does not wait: the outcome reaches the asker as a message, which wakes it when it is idle.
    const who = session ? session.info.name : "the user";
    void outcome.then((o) => this.deliverAnswer(asker, question.id, who, o));
    return { id: question.id, waitingFor: session ? session.info.name : "you" };
  }

  /** A question the agent asked is answered, or will not be: the asker gets a message. Nothing goes to an asker that has ended (or is interrupted, as at shutdown). */
  private deliverAnswer(asker: AgentSession, questionId: string, who: string, o: Outcome) {
    if (!asker.isOpen) return;
    try {
      if (o.ok) asker.receive(`Answer to ${questionId} from ${who}`, o.answer, who);
      else asker.receive(`No answer to ${questionId} from ${who}`, o.reason, "Metal");
    } catch {
      // the asker ended meanwhile
    }
  }

  replyQuestion(agent: AgentSession, questionId: string, answer: string): string {
    const q = this.router.reply(agent.info.id, questionId, answer);
    this.logMessage(agent, { id: q.askerId, name: q.askerName }, "reply", answer);
    return `Answer sent to ${q.askerName}.`;
  }

  agentClosed(agent: AgentSession, result: string): Promise<string> | void {
    // A Developer's report on a branch cut from a feature branch closes its task only after the merge (see `mergeOnReport`).
    const merging = this.mergeParent(agent);
    if (merging === null) this.linkTask(agent, "closed", result);
    this.cancelApprovals(agent);
    this.releaseScreenshotWaits(agent);
    this.parked.delete(agent);
    this.runs.parentClosed(agent);
    if (agent.parent) this.logMessage(agent, agent.parent, "result", result);
    // A parent that fails or is stopped while its children run takes them with it: nobody is left to receive their results.
    // A child that has settled already but whose result is not delivered yet stays in the set: its result is then recorded as not delivered.
    const owed = this.awaited.get(agent);
    if (owed) {
      for (const c of [...owed]) if (c.isOpen || c.isInterrupted) owed.delete(c);
      if (owed.size === 0) this.awaited.delete(agent);
    }
    for (const child of [...this.agents.values()]) {
      if (child.parent === agent && !child.info.workflowRun && (child.isOpen || child.isInterrupted)) this.stop(child.info.id, `stopped: ${agent.info.name} ended`);
    }
    this.router.agentClosed(agent.info.id);
    this.suspended.delete(agent);
    this.queue = this.queue.filter((q) => q.agent !== agent);
    this.heldStarts = this.heldStarts.filter((h) => h.agent !== agent);
    this.resolveHolds((h) => h.agentId === agent.info.id, "cancelled");
    this.refresh();
    const notes: (Promise<string> | void)[] = [];
    if (merging !== null) notes.push(this.mergeOnReport(agent, merging, result));
    else if (agent.info.branch) notes.push(this.worktreeClosing(agent));
    notes.push(this.featureNote(agent));
    const pending = notes.filter((n): n is Promise<string> => !!n);
    if (pending.length === 0) return;
    if (pending.length === 1) return pending[0];
    return Promise.all(pending.map((n) => n.catch(() => ""))).then((all) => all.filter((n) => n).join("\n\n"));
  }

  /** The feature branch an agent's report is merged into: it reported, and its branch was cut from one. Null otherwise. */
  private mergeParent(agent: AgentSession): string | null {
    if (agent.info.ending !== "reported" || !agent.info.branch || this.closed) return null;
    return this.worktrees?.get(agent.info.branch)?.parent ?? null;
  }

  /**
   * Merges a reporting agent's branch into its feature branch, then closes its task: `done` after a clean merge; `blocked` with
   * "conflict with <feature>: a, b" on a conflict, or with the error when the merge could not run. Resolves with the closing note.
   * The clean-up of its worktree runs after the merge.
   */
  private async mergeOnReport(agent: AgentSession, feature: string, result: string): Promise<string> {
    const wt = this.worktrees!;
    const branch = agent.info.branch!;
    const limit = this.opts.worktrees?.mergeMs ?? MERGE_MS;
    const parts: string[] = [];
    const outside = await this.changedOutside(agent, branch).catch(() => [] as string[]);
    try {
      let timer: ReturnType<typeof setTimeout> | undefined;
      const timeout = new Promise<never>((_, reject) => {
        timer = setTimeout(() => reject(new Error(`the merge took longer than ${Math.round(limit / 1000)} s`)), limit);
        timer.unref?.();
      });
      const r = await Promise.race([wt.mergeInto(branch), timeout]).finally(() => clearTimeout(timer));
      if (r.ok) {
        this.linkTask(agent, "closed", result);
        parts.push(`Merged into ${feature}.`);
      } else {
        const list = r.conflict.join(", ");
        this.linkTask(agent, "closed", result, `conflict with ${feature}: ${list}`);
        parts.push(`NOT merged: conflict with ${feature} in ${list}. Reopen this agent and tell it to merge ${feature} into its own branch, resolve the conflicts, commit and report again.`);
      }
    } catch (e) {
      const msg = (e as Error).message.split("\n")[0]!;
      this.linkTask(agent, "closed", result, msg);
      parts.push(`NOT merged: ${msg}. Reopen this agent to fix it and report again.`);
    }
    if (outside.length) parts.push(`Changed outside its list: ${outside.join(", ")}`);
    void this.refreshWorktrees();
    // The clean-up of the folder (it stays while it has commits); its own note is replaced by the merge note.
    await this.worktreeClosing(agent)?.catch(() => "");
    return parts.join("\n\n");
  }

  /** The paths the agent changed on its branch that are not in the files of its task (empty when the task has no list). */
  private async changedOutside(agent: AgentSession, branch: string): Promise<string[]> {
    const id = agent.info.taskId;
    const files = typeof id === "number" ? this.board?.get(id)?.files ?? [] : [];
    const row = this.worktrees?.get(branch);
    if (!files.length || !row?.forkSha || !this.project) return [];
    const r = await git(this.project, ["diff", "--name-only", `${row.forkSha}..${branch}`]);
    if (r.code !== 0) return [];
    return r.stdout.split("\n").filter((p) => p !== "" && filesOverlap([p], files).length === 0);
  }

  /** The closing note of an agent that owns a feature branch. */
  private featureNote(agent: AgentSession): Promise<string> | undefined {
    if (agent.info.ending !== "reported" || !this.worktrees) return undefined;
    const row = this.worktrees.featureOf(agent.info.id);
    if (!row) return undefined;
    return this.worktrees.inspect(row.branch).then(
      (i) => (i.ahead > 0 ? `Feature branch ${row.branch}: ${i.ahead} commit${i.ahead === 1 ? "" : "s"} ahead of ${row.base}. The user merges it in the app.` : `Feature branch ${row.branch}: nothing ahead of ${row.base} yet. The user merges it in the app.`),
      () => "",
    );
  }

  /**
   * Input that an agent had not read when it ended is kept (see AgentSession.settle). Every agent that sent some is told, with a
   * note in its inbox, unless it is the parent that stopped the agent; what the user had queued is reported in the app's log.
   */
  inputNotDelivered(agent: AgentSession, senders: string[], userMessages: number) {
    const told = new Set<string>();
    for (const name of senders) {
      if (told.has(name) || name === "Metal" || name === "you") continue;
      told.add(name);
      const target = [...this.agents.values()].find((a) => a !== agent && a.isOpen && a.info.name === name);
      if (!target || (target === agent.parent && this.stoppedByParent.has(agent))) continue;
      try {
        target.receiveNote(`Not delivered: ${agent.info.name} has ended. message_agent reopens it.`);
      } catch {
        // the sender ended meanwhile
      }
    }
    if (userMessages > 0) {
      const what = userMessages === 1 ? "A message you queued" : `${userMessages} messages you queued`;
      this.emit({ event: "log", level: "warn", message: `${what} for ${agent.info.name} was not delivered: it has ended. ${userMessages === 1 ? "It is" : "They are"} kept in case it is reopened.` });
    }
  }

  /**
   * An idle agent has input and would start a turn. The Master is counted but never gated. Any other needs a free slot on its
   * account and no wake entry ahead of it; refused, a wake entry is queued (once) and `refresh` calls `wakeNow` when a slot frees.
   * An idle agent holds no slot, so the running agents always finish and free one: no deadlock.
   */
  mayWake(agent: AgentSession): boolean {
    if (agent.isPersistent) return true;
    const account = agent.account.name;
    if (this.queue.some((q) => q.agent === agent && q.wake)) return false;
    const wakesAhead = this.queue.some((q) => q.wake && q.account === account);
    if (!wakesAhead && this.activeOn(account) < capFor(this.limits, account)) return true;
    this.queue.push({ agent, account, task: null, from: "", wake: true });
    this.syncCounts();
    return false;
  }

  turnEnded(agent: AgentSession) {
    this.cancelApprovals(agent);
    this.releaseScreenshotWaits(agent); // the call that waited for the user is gone with the turn
    if (agent.info.branch) this.queueWorktreeRefresh();
  }

  childrenOf(agent: AgentSession): AgentInfo[] {
    return [...this.agents.values()].filter((a) => a.parent === agent).map((a) => a.info);
  }

  rateLimit(account: Account, info: unknown) {
    const state = this.accountState.get(account.name);
    if (!state) return;
    if ((info as any)?.status === "rejected") {
      this.pauseChanged(account.name, this.pauses.rejected(account.name, info as { resetsAt?: number; rateLimitType?: string }));
    }
    const windows = (info as any)?.unifiedWindows;
    if (!windows || typeof windows !== "object") return;
    const kinds: Record<string, string> = { five_hour: "session", seven_day: "weekly_all" };
    let changed = false;
    for (const [key, w] of Object.entries(windows as Record<string, any>)) {
      const kind = kinds[key];
      if (!kind || typeof w?.utilization !== "number") continue;
      const percent = Math.round(w.utilization * 100);
      const resetsAt = typeof w.resetsAt === "number" ? localTime(new Date(w.resetsAt * 1000)) : null;
      const existing = state.usage.find((u) => u.kind === kind);
      if (existing && existing.percent === percent) continue;
      if (existing) Object.assign(existing, { percent, resetsAt: resetsAt ?? existing.resetsAt });
      else state.usage.push({ kind, percent, resetsAt });
      changed = true;
      this.withLedger("limit sample", (l) => l.recordSample(account.name, kind, Date.now(), percent));
    }
    if (changed) {
      this.emit({ event: "account.updated", account: { ...state } });
      this.checkThreshold(account.name);
    }
  }

  // ---- guardrails ----------------------------------------------------------

  private slotView() {
    return [...this.agents.values()].map((a) => ({ account: a.account.name, open: a.isOpen, status: a.info.status }));
  }

  /** Agents holding a slot on an account. `except` is an agent that is counted elsewhere (see `gate`). */
  private activeOn(account: string, except?: AgentSession): number {
    return countActive(
      [...this.agents.values()].filter((a) => a !== except).map((a) => ({ account: a.account.name, open: a.isOpen, status: a.info.status })),
      account,
    );
  }

  private openChildren(parent: AgentSession): number {
    let n = 0;
    for (const a of this.agents.values()) if (a.parent === parent && a.isOpen) n += 1;
    return n;
  }

  /**
   * Null when a new agent may start now, otherwise the `now` line it waits with. A spawner is counted while its turn runs
   * (the child starts when that turn ends); `except` is only an agent that is itself being started and already shows as starting.
   */
  private gate(account: string, except?: AgentSession): string | null {
    const pause = this.pauses.get(account);
    const active = this.activeOn(account, except);
    const cap = capFor(this.limits, account);
    const queuedAhead = this.queue.some((q) => q.account === account && !this.diskBlocked(q));
    if (pause || queuedAhead || active >= cap) return waitNote(account, active, cap, pause);
    return null;
  }

  /**
   * Starts queued agents that may start, FIFO per account, and keeps the queued agents' `now`
   * lines and the accounts' active/queued counts current. Called whenever something could free a
   * slot or lift a pause. Starting an agent changes its status, which calls back in here, so a
   * nested call only asks for another round.
   */
  private refresh() {
    if (this.refreshing) {
      this.refreshAgain = true;
      return;
    }
    this.refreshing = true;
    try {
      do {
        this.refreshAgain = false;
        this.queue = this.queue.filter((q) => q.agent.isOpen);
        this.checkDisk();
        // An entry that needs a new worktree waits while the disk is low, without holding back the ones behind it.
        const ready = pickStartable(this.queue.filter((q) => !this.diskBlocked(q)), {
          limits: this.limits,
          active: (account) => this.activeOn(account),
          paused: (account) => this.pauses.isPaused(account),
        });
        for (const entry of ready) {
          this.queue = this.queue.filter((q) => q !== entry);
          try {
            if (entry.wake) entry.agent.wakeNow();
            else if (entry.restart) this.startResumed(entry.agent, entry.restart.fromUser);
            else if (entry.resume) entry.agent.continueAfterPause(entry.resume.fromUser);
            else this.launch(entry.agent, entry.task, entry.from);
          } catch (e) {
            this.emit({ event: "log", level: "error", message: `could not start ${entry.agent.info.name}: ${(e as Error).message}` });
            entry.agent.stop(`could not start: ${(e as Error).message}`);
          }
        }
        for (const entry of this.queue) {
          const pause = this.pauses.get(entry.account);
          entry.agent.setQueuedNow(this.diskBlocked(entry) ? lowDiskNote(this.disk!.freeBytes) : waitNote(entry.account, this.activeOn(entry.account), capFor(this.limits, entry.account), pause));
        }
        this.syncCounts();
      } while (this.refreshAgain);
    } finally {
      this.refreshing = false;
    }
  }

  /** A queue entry that would make a new worktree while the disk is low. */
  private diskBlocked(entry: { agent: AgentSession; wake?: boolean; resume?: unknown; restart?: unknown }): boolean {
    return this.disk?.low === true && this.canMakeWorktrees && !entry.wake && !entry.resume && !entry.restart && entry.agent.role.isolation === "worktree" && !entry.agent.info.branch;
  }

  /**
   * Measures the free space of the volume the worktrees live on. Sends `disk.updated` when it crosses the threshold, and while it is low
   * whenever the figures change; when it recovers, agents that waited for a worktree start. Cheap: called before each worktree is made, in
   * the periodic check and with every refresh of the list.
   */
  private checkDisk(): DiskState | null {
    if (!this.project || this.closed) return this.disk;
    let free: number | null;
    try {
      free = this.opts.disk?.free ? this.opts.disk.free() : freeBytes(worktreeVolume(this.project));
    } catch {
      free = null;
    }
    if (free === null) return this.disk;
    const thresholdBytes = this.opts.disk?.thresholdBytes ?? LOW_DISK_BYTES;
    const worktreesBytes = this.worktreeList.reduce((sum, w) => sum + (w.state === "removed" ? 0 : (w.sizeBytes ?? 0)), 0);
    const was = this.disk?.low === true;
    const next: DiskState = { freeBytes: free, thresholdBytes, low: free < thresholdBytes, worktreesBytes };
    this.disk = next;
    const key = next.low ? JSON.stringify(next) : "ok";
    if (key !== this.diskKey) {
      this.diskKey = key;
      if (next.low && !was) this.emit({ event: "log", level: "warn", message: `low disk space: ${Math.round(free / 1024 ** 2)} MB free. New worktrees wait until there is more.` });
      this.emit({ event: "disk.updated", disk: { ...next } });
    }
    if (was && !next.low) this.refresh(); // agents that waited for a worktree may start
    return next;
  }

  /** The setup command of the project, whether the user approved exactly it, and how it last went. */
  private setupState(): WorktreeSetup {
    const command = this.project ? readSetupCommand(this.project) : null;
    return { command, approved: command !== null && this.project !== null && setupApproved(this.project, command, this.opts.setup?.configRoot), lastResult: this.setupResult ? { ...this.setupResult } : null };
  }

  /** Sends `worktree.setup.updated` when the command (edited by hand), its approval or its last result changed. */
  private emitSetupState() {
    if (!this.project || this.closed) return;
    const state = this.setupState();
    const json = JSON.stringify(state);
    if (json === this.setupJson) return;
    this.setupJson = json;
    this.emit({ event: "worktree.setup.updated", setup: state });
  }

  /** The user approves exactly this command for this project. */
  worktreeSetupApprove(command: string): null {
    const project = this.requireProject();
    const current = readSetupCommand(project);
    if (current === null) throw new Error("there is no setup command in .metal/project.toml");
    if (current !== command) throw new Error("the setup command in .metal/project.toml is not the one you were shown any more. Look at it again.");
    approveSetup(project, command, this.opts.setup?.configRoot);
    this.emitSetupState();
    return null;
  }

  private syncCounts() {
    const view = this.slotView();
    for (const state of this.accountState.values()) {
      const active = countActive(view, state.name);
      const queued = this.queue.filter((q) => q.account === state.name).length;
      if (state.active === active && state.queued === queued) continue;
      state.active = active;
      state.queued = queued;
      this.emit({ event: "account.updated", account: { ...state } });
    }
  }

  /** Pauses (or resumes) an account whose usage windows say so. */
  private checkThreshold(name: string) {
    const state = this.accountState.get(name);
    if (!state) return;
    this.pauseChanged(name, this.pauses.usage(name, state.usage, this.limits.pauseAtPercent));
  }

  /** Applies a pause or resume to the account state, the timer, the log and the queue. */
  private pauseChanged(name: string, change: PauseChange) {
    if (!change) return;
    const state = this.accountState.get(name)!;
    const pause = this.pauses.get(name);
    state.paused = pause !== null;
    state.pauseReason = pause?.reason ?? null;
    state.resumesAt = pause?.resumesAtMs != null ? localTime(new Date(pause.resumesAtMs)) : null;
    this.emit({ event: "account.updated", account: { ...state } });
    const timer = this.pauseTimers.get(name);
    if (timer) clearTimeout(timer);
    this.pauseTimers.delete(name);
    this.recordPause(name, pause);
    if (pause) {
      // Level info: the app shows a pause in the status bar from the account state, and it shows
      // warnings as a notice that stays, which would outlive the pause.
      this.emit({ event: "log", level: "info", message: `account ${name} is paused: ${pause.reason}` });
      if (pause.resumesAtMs !== null) this.scheduleResume(name, pause.resumesAtMs);
    } else {
      this.emit({ event: "log", level: "info", message: `account ${name} resumed` });
      this.wakeSuspended(name);
    }
    this.refresh();
  }

  /** The ledger keeps the pauses of every account for the usage report: one row per pause, closed when it ends. */
  private recordPause(account: string, pause: ReturnType<PauseTracker["get"]>) {
    const open = this.openPauses.get(account);
    this.withLedger("pause", (l) => {
      if (open !== undefined) l.endPause(open, Date.now());
      this.openPauses.delete(account);
      if (pause && this.project) this.openPauses.set(account, l.startPause(this.project, account, pause.window, pause.reason, Date.now(), pause.resumesAtMs));
    });
  }

  private scheduleResume(name: string, atMs: number) {
    const timer = setTimeout(() => {
      this.pauseTimers.delete(name);
      const pause = this.pauses.get(name);
      if (!pause) return;
      if (pause.resumesAtMs !== null && pause.resumesAtMs > Date.now() + 1000) {
        this.scheduleResume(name, pause.resumesAtMs); // the timer was clamped; wait again
        return;
      }
      this.pauses.resume(name, false);
      // The window has reset: forget its old numbers and check the account again before the next spawn.
      const state = this.accountState.get(name)!;
      state.usage = state.usage.filter((u) => !u.resetsAt || Date.parse(u.resetsAt) > Date.now());
      this.probed.delete(name);
      this.pauseChanged(name, "resumed");
      // Another window (the weekly one, say) may still be over the threshold.
      this.checkThreshold(name);
    }, Math.min(Math.max(atMs - Date.now(), 0), MAX_TIMER_MS));
    timer.unref?.();
    this.pauseTimers.set(name, timer);
  }

  /** Agents parked by a usage limit continue first, then the queue drains (see refresh). */
  private wakeSuspended(account: string) {
    for (const agent of [...this.suspended]) {
      if (agent.account.name !== account) continue;
      this.suspended.delete(agent);
      // An agent the user has messaged meanwhile is already working again.
      if (agent.isOpen) agent.resumeAfterLimit(RESUME_MESSAGE);
    }
  }

  // ---- internals -----------------------------------------------------------

  /**
   * The number of a new agent of `role`: one more than the highest number that role already has among the agents of the
   * run it joins, finished and interrupted ones included. The run is the one the root of its tree was created in: a new
   * agent of a resumed tree joins the tree's old run (its own id still carries the current run), a new Master the current run.
   * `counters` also holds what was handed out but is not in `agents` yet (an agent waiting for its pre-flight).
   */
  private nextNumber(role: string, parent: AgentSession | null): number {
    const runOf = (info: AgentInfo): string => {
      let cur = info;
      for (let i = 0; cur.parentId && i < 100; i++) {
        const up = this.agents.get(cur.parentId);
        if (!up) break;
        cur = up.info;
      }
      return cur.run ?? "";
    };
    const joined = parent ? runOf(parent.info) : (this.store?.runId ?? "");
    let highest = 0;
    for (const a of this.agents.values()) {
      if (a.info.role !== role || runOf(a.info) !== joined) continue;
      const q = seqOf(a.info);
      if (q !== undefined) highest = Math.max(highest, q);
    }
    const key = `${joined}\u0000${role}`;
    const n = Math.max(highest, this.counters.get(key) ?? 0) + 1;
    this.counters.set(key, n);
    return n;
  }

  private async createAgent(
    role: Role,
    parent: AgentSession | null,
    task: string,
    persistent: boolean,
    gate: ((account: Account) => string | null) | undefined,
    first: FirstMessage,
    workplace?: { cwd: string; branch: string },
    workflow?: { run: string; step: string; item?: number; reportItems?: boolean },
    dormant = false,
    taskId?: number,
    picked: ResolvedTier = resolveTier(role, "normal", this.opts.modelOverride),
    requestedName?: string,
  ): Promise<AgentSession> {
    const account = this.accountFor(role);
    await this.ensureAccount(account);
    const n = this.nextNumber(role.name, parent);
    const run = this.store?.runId ?? null;
    const given = persistent ? undefined : cleanName(requestedName);
    const name = persistent ? role.title : given ? uniqueName(given, [...this.agents.values()].filter((a) => a.info.run === run).map((a) => a.info)) : `${role.title} #${n}`;
    // MCP pre-flight: after the fan-out check, before the pause and the slot cap.
    const missing = dormant ? [] : await this.preflight(role, account, name);
    const resolved = missing.length || dormant ? null : await this.mcp.resolveForRole(role, account.name).catch(() => null);
    const heldNow = missing.length ? holdNow(missing, account.name) : undefined;
    const queuedNow = heldNow === undefined ? (gate?.(account) ?? undefined) : undefined;
    const agent = new AgentSession(this, {
      id: `a${this.runNo}.${this.nextAgent++}`,
      name,
      role,
      account,
      cwd: workplace?.cwd ?? this.project!,
      branch: workplace?.branch ?? null,
      depth: parent ? parent.info.depth + 1 : 0,
      parent,
      task,
      persistent,
      dormant,
      model: picked.model,
      effort: picked.effort,
      tier: picked.tier,
      queuedNow,
      heldNow,
      workflowRun: workflow?.run,
      workflowStep: workflow?.step,
      workflowItem: workflow?.item,
      reportsItems: workflow?.reportItems,
      taskId,
      run: this.store?.runId ?? null,
      createdAt: localTime(),
    });
    if (resolved) agent.setMcp(resolved.servers, this.optionalOnly(role, resolved.unavailable));
    agent.info.seq = n;
    this.agents.set(agent.info.id, agent);
    this.persist(agent);
    this.emit({ event: "agent.created", agent: { ...agent.info } });
    if (missing.length) this.registerHolds(agent, missing, first, parent);
    if (!persistent && !given) {
      this.nameAgent(agent).catch((e) => console.debug(`could not name ${agent.info.name}: ${(e as Error).message}`));
    }
    return agent;
  }

  /** Gives a new agent a short name from its task, in the background. The old `Role #n` name still addresses it (`childByName`). */
  private async nameAgent(agent: AgentSession): Promise<void> {
    const input = { role: agent.role.title, task: agent.info.task.slice(0, 600) };
    let raw: string | undefined;
    if (this.opts.nameAgent) raw = await this.opts.nameAgent(input);
    else {
      if (this.opts.probe || process.env.NODE_ENV === "test") return;
      const prompt = `Name an agent. Role: ${input.role}. Task:\n${input.task}\n\nReply with one to three words in Title Case that say what this agent is working on, nothing else. If the task is too generic to name, reply with the single word GENERIC.`;
      const { text, result } = await this.oneShot(agent.account, prompt, NAME_TIMEOUT_MS, "Naming");
      this.bookkeeping("usage", () => this.usage?.recordResult({ id: `system:name:${crypto.randomUUID()}`, name: "Naming", role: "system", account: agent.account.name, workflowRun: null, model: OPTIMIZE_MODEL }, result));
      raw = text;
    }
    const name = cleanName(raw);
    if (!name || name.toLowerCase() === "generic" || name.toLowerCase() === agent.role.title.toLowerCase()) return;
    if (this.agents.get(agent.info.id) !== agent || agent.isClosed) return;
    const run = agent.info.run;
    const unique = uniqueName(name, [...this.agents.values()].filter((a) => a.info.run === run).map((a) => a.info), agent.info.id);
    agent.info.name = unique;
    this.agentChanged(agent.info);
  }

  private registerHolds(agent: AgentSession, missing: Missing[], first: FirstMessage, parent: AgentSession | null) {
    const time = localTime();
    for (const m of missing) {
      this.holds.push({ id: `h${this.runNo}.${this.nextHold++}`, agentId: agent.info.id, agentName: agent.info.name, server: m.server, account: agent.account.name, reason: m.reason, time, status: "open", resolvedAt: null });
    }
    this.heldStarts.push({ agent, account: agent.account.name, first, parent });
    this.emitHolds();
  }

  /**
   * Input reached a dormant agent: its session is opened now, after the MCP pre-flight that a new
   * agent goes through. The input itself is held by the session and sent as its first message.
   */
  wakeRequested(agent: AgentSession) {
    void this.beginDormant(agent).catch((e) => {
      this.emit({ event: "log", level: "error", message: `could not start ${agent.info.name}: ${(e as Error).message}` });
      agent.stop(`could not start: ${(e as Error).message}`);
    });
  }

  private async beginDormant(agent: AgentSession) {
    agent.wake();
    const missing = await this.preflight(agent.role, agent.account, agent.info.name);
    if (!agent.isOpen) return;
    if (missing.length) {
      agent.hold(holdNow(missing, agent.account.name));
      this.registerHolds(agent, missing, { text: null, from: "you" }, null);
      if (agent.isPaused) this.parkHeld(agent);
      return;
    }
    const resolved = await this.mcp.resolveForRole(agent.role, agent.account.name).catch(() => null);
    if (!agent.isOpen) return;
    if (resolved) agent.setMcp(resolved.servers, this.optionalOnly(agent.role, resolved.unavailable));
    this.launch(agent, null, "you");
  }

  // ---- notes ---------------------------------------------------------------

  private requireProject(): string {
    if (!this.project) throw new Error("open a project first");
    return this.project;
  }

  private notes(): Note[] {
    const files = scanNotes(this.project!);
    const access = this.store?.allAccess() ?? [];
    const notes = buildNotes(files, access, this.store?.runId ?? "", this.store?.allPins() ?? []);
    const rules = this.noteRules();
    const lastAt = this.lastNoteAccess(access);
    const runStarts = this.runStarts();
    const project = this.project!;
    const seen = new Set<string>();
    notes.forEach((n, i) => {
      if (n.pinned) return;
      const key = cleanupNoteKey(n);
      seen.add(key);
      const file = files[i]!;
      let cached = this.missingCache.get(key);
      if (!cached || cached.mtimeMs !== file.mtimeMs) {
        let missing = false;
        try {
          missing = missingPaths(readNote(project, n.scope, n.role, n.path), (p) => existsSync(join(project, p))).length > 0;
        } catch {
          // unreadable: not stale
        }
        cached = { mtimeMs: file.mtimeMs, missing };
        this.missingCache.set(key, cached);
      }
      const at = lastAt.get(key) ?? null;
      const unread = at !== null && isUnreadStale({ scope: n.scope, role: n.role, path: n.path, body: "", pinned: false, lastAccessAt: at, runsSinceAccess: runStarts.filter((t) => t > at).length }, rules);
      if (cached.missing || unread) n.stale = true;
    });
    for (const k of this.missingCache.keys()) if (!seen.has(k)) this.missingCache.delete(k);
    return notes;
  }

  private missingCache = new Map<string, { mtimeMs: number; missing: boolean }>();

  /** The rules of the Clean up action: the defaults, with the unread limits from the settings. */
  private cleanupRules(): { notes: NoteRules; artifacts: Omit<ArtifactRules, "activeRunIds"> } {
    const now = Date.now();
    const { noteUnreadRuns, cleanupUnreadDays } = this.limits;
    return { notes: { now, ...DEFAULT_NOTE_RULES, unreadRuns: noteUnreadRuns, unreadDays: cleanupUnreadDays }, artifacts: { now, ...DEFAULT_ARTIFACT_RULES, unreadDays: cleanupUnreadDays } };
  }

  private noteRules(): NoteRules {
    return this.cleanupRules().notes;
  }

  /** Start times of all runs, in ms. */
  private runStarts(): number[] {
    return (this.store?.allRuns() ?? []).map((r) => Date.parse(r.startedAt)).filter((t) => !Number.isNaN(t));
  }

  private lastNoteAccess(access: AccessRow[]): Map<string, number> {
    const m = new Map<string, number>();
    for (const r of access) {
      const k = cleanupNoteKey(r);
      if (r.at > (m.get(k) ?? -1)) m.set(k, r.at);
    }
    return m;
  }

  private emitNotes() {
    if (!this.project) return;
    const notes = this.notes();
    this.notesJson = JSON.stringify(notes);
    this.emit({ event: "memory.updated", notes });
  }

  /** Watches the notes folder, so a note made, changed or deleted by hand shows without a restart. */
  private watchNotes() {
    if (this.notesWatcher || !this.project) return;
    const root = memoryRoot(this.project);
    try {
      mkdirSync(root, { recursive: true });
      this.notesWatcher = watch(root, { recursive: true }, () => {
        if (this.notesDebounce) clearTimeout(this.notesDebounce);
        this.notesDebounce = setTimeout(() => {
          this.notesDebounce = null;
          this.notesChangedOnDisk();
        }, this.opts.watch?.notesDebounceMs ?? 300);
      });
      this.notesWatcher.on("error", (e) => this.emit({ event: "log", level: "warn", message: `notes folder not watched any more: ${(e as Error).message}` }));
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `notes folder not watched: ${(e as Error).message}` });
    }
  }

  private stopWatchingNotes() {
    if (this.notesDebounce) clearTimeout(this.notesDebounce);
    this.notesDebounce = null;
    try {
      this.notesWatcher?.close();
    } catch {
      // already closed
    }
    this.notesWatcher = null;
  }

  /** Rebuilds the list and sends it only when it differs from the last one sent. */
  private notesChangedOnDisk() {
    if (this.closed || !this.project) return;
    let notes: Note[];
    try {
      this.recordOutsideChanges();
      notes = this.notes();
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `notes not listed: ${(e as Error).message}` });
      return;
    }
    const json = JSON.stringify(notes);
    if (json === this.notesJson) return;
    this.notesJson = json;
    this.emit({ event: "memory.updated", notes });
  }

  /**
   * Notes whose content on disk is not their latest stored version were changed outside Metal (or
   * have no version yet): store that content, timed by the file. The sidecar's own writes store their
   * version at once (see `recordVersion`), so a rescan after them finds nothing new.
   */
  private recordOutsideChanges() {
    if (!this.store || !this.project) return;
    try {
      recordOutsideVersions(this.project, (row) => this.store!.addNoteVersion(row, MAX_NOTE_VERSIONS));
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `note versions not recorded: ${(e as Error).message}` });
    }
  }

  private recordVersion(scope: NoteScope, role: string | null, path: string, who: Person, body: string, at: number) {
    this.store?.addNoteVersion({ scope, role, path, at, agentId: who.id, agent: who.name, body }, MAX_NOTE_VERSIONS);
  }

  /** `at` is the file's time for a write, so a later change by hand can be told from it exactly. */
  private recordAccess(scope: NoteScope, role: string | null, path: string, kind: AccessRow["kind"], who: Person, at = Date.now()) {
    this.store?.recordAccess({ scope, role, path, kind, runId: this.store.runId, agentId: who.id, agent: who.name, at });
  }

  private roleTitle(role: string): string {
    return this.roles.get(role)?.title ?? role[0]!.toUpperCase() + role.slice(1);
  }

  private scopeLabel(scope: NoteScope, role: string | null): string {
    return scope === "shared" ? "Shared notes" : `${this.roleTitle(role!)} memory`;
  }

  memoryRead(agent: AgentSession, scope: NoteScope, path: string): string {
    const role = scope === "role" ? agent.role.name : null;
    const body = readNote(this.requireProject(), scope, role, path);
    this.recordAccess(scope, role, path, "read", { id: agent.info.id, name: agent.info.name });
    this.emitNotes();
    return body;
  }

  memoryWrite(agent: AgentSession, scope: NoteScope, path: string, content: string): string {
    const role = scope === "role" ? agent.role.name : null;
    const mtime = writeNote(this.requireProject(), scope, role, path, content);
    const who = { id: agent.info.id, name: agent.info.name };
    this.recordAccess(scope, role, path, "write", who, Math.floor(mtime));
    this.recordVersion(scope, role, path, who, content, Math.floor(mtime));
    this.logMessage(agent, { id: null, name: this.scopeLabel(scope, role) }, "memory", path);
    this.emitNotes();
    const saved = `Saved ${path} (${content.length} characters).`;
    const total = this.scopeChars(scope, role);
    if (total <= this.limits.noteBudgetChars) return saved;
    const remove = agent.role?.metalTools?.includes("memory_delete") ? " or remove outdated ones (memory_delete)" : "";
    return `${saved}\nNote: these notes now total ${total} characters, over the ${this.limits.noteBudgetChars} limit. Merge or shorten notes (memory_write)${remove} before adding more.`;
  }

  /** The characters of every note in one scope: what is injected into a prompt. */
  private scopeChars(scope: NoteScope, role: string | null): number {
    const project = this.requireProject();
    let total = 0;
    for (const n of scanScope(project, scope, role)) {
      try {
        total += readNote(project, scope, role, n.path).length;
      } catch {
        // vanished while counting
      }
    }
    return total;
  }

  memoryDelete(agent: AgentSession, scope: NoteScope, path: string): string {
    const role = scope === "role" ? agent.role.name : null;
    const project = this.requireProject();
    const store = this.store;
    if (!store) throw new Error("no project is open");
    readNote(project, scope, role, path); // throws when there is no such note
    if (store.allPins().some((p) => p.kind === "note" && p.scope === scope && p.role === role && p.path === path)) throw new Error(`${path} is pinned by the user and cannot be deleted`);
    trashNote(project, store, scope, role, path, { by: agent.info.name, reason: "deleted by agent" });
    this.logMessage(agent, { id: null, name: this.scopeLabel(scope, role) }, "memory", path);
    this.emitNotes();
    this.emitTrash();
    return `Deleted ${path}. The user can restore it from the trash.`;
  }

  memorySearch(agent: AgentSession, query: string, scope: NoteScope | undefined): string {
    const targets: { scope: NoteScope; role: string | null }[] = [];
    if (scope !== "role") targets.push({ scope: "shared", role: null });
    if (scope !== "shared") targets.push({ scope: "role", role: agent.role.name });
    return formatSearch(searchNotes(this.requireProject(), targets, query), query);
  }

  /** The user opens a note in the app. This is not a read by an agent. */
  /** The role of a request from the app: for scope role, one of the loaded roles. */
  private requestRole(scope: NoteScope, role: string | null): string | null {
    if (scope !== "role") return null;
    const name = validateRoleName(role);
    if (!this.roles.has(name)) throw new Error(`there is no role "${name}". Roles: ${[...this.roles.keys()].join(", ")}.`);
    return name;
  }

  memoryReadRequest(scope: NoteScope, role: string | null, path: string): { body: string } {
    return { body: readNote(this.requireProject(), scope, this.requestRole(scope, role), path) };
  }

  /** The versions of a note, newest first. Not recorded as a read. A note without versions has an empty list. */
  memoryHistoryRequest(scope: NoteScope, role: string | null, path: string): { versions: NoteVersion[] } {
    const project = this.requireProject();
    const folder = this.requestRole(scope, role);
    resolveNote(project, scope, folder, path); // validates the path
    const run = this.store?.runId ?? "";
    return { versions: (this.store?.noteVersions(scope, folder, path) ?? []).map((r) => toVersion(r, run)) };
  }

  /**
   * The user saves a note. With a `baseUpdatedAt`, the file on disk must still have that version;
   * otherwise nothing is written and the answer carries what is there now.
   */
  memoryWriteRequest(scope: NoteScope, role: string | null, path: string, body: string, baseUpdatedAt: string | null): { conflict: NoteConflict | null } {
    const project = this.requireProject();
    const folder = this.requestRole(scope, role);
    if (baseUpdatedAt !== null) {
      resolveNote(project, scope, folder, path); // a bad path is an error, not a conflict
      const last = this.lastWrite(scope, folder, path);
      const conflict = noteConflict(project, scope, folder, path, baseUpdatedAt, last);
      if (conflict) return { conflict };
    }
    const mtime = writeNote(project, scope, folder, path, body);
    this.recordAccess(scope, folder, path, "write", YOU, Math.floor(mtime));
    this.recordVersion(scope, folder, path, YOU, body, Math.floor(mtime));
    this.logMessage(null, { id: null, name: this.scopeLabel(scope, folder) }, "memory", path);
    this.emitNotes();
    return { conflict: null };
  }

  private lastWrite(scope: NoteScope, role: string | null, path: string): { name: string; at: number } | null {
    let last: AccessRow | null = null;
    for (const r of this.store?.allAccess() ?? []) {
      if (r.kind !== "write" || r.scope !== scope || r.role !== role || r.path !== path) continue;
      if (!last || r.at >= last.at) last = r;
    }
    return last ? { name: last.agent, at: last.at } : null;
  }

  /** Adds what the agent should know at the start to its first message: its role's notes and the count of shared notes. */
  private addMemoryToStart(agent: AgentSession) {
    if (!this.project) return;
    try {
      const role = agent.role;
      const entries = scanScope(this.project, "role", role.name).map((n) => ({ path: n.path, title: n.title, body: readNote(this.project!, "role", role.name, n.path) }));
      const shared = scanScope(this.project, "shared", null).length;
      const has = (t: string) => (role.metalTools as string[]).includes(t);
      const start = startMemory(role.title, entries, shared, has("memory_read"), has("memory_search"), this.limits.noteBudgetChars);
      if (!start.text) return;
      agent.addStartNote(start.text);
      for (const path of start.injected) this.recordAccess("role", role.name, path, "read", { id: agent.info.id, name: agent.info.name });
      if (start.injected.length) this.emitNotes();
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `could not add memory to the start of ${agent.info.name}: ${(e as Error).message}` });
    }
  }

  // ---- artifacts -----------------------------------------------------------

  /** The wire list. Index rows of files that are gone are forgotten. */
  private artifacts(): Artifact[] {
    const files = scanArtifacts(this.project!);
    const rows = this.store?.allArtifacts() ?? [];
    const present = new Set(files.map((f) => f.name));
    for (const row of rows) if (!present.has(row.name)) this.store?.deleteArtifact(row.name);
    return buildArtifacts(files, rows, this.store?.allArtifactAccess() ?? [], this.store?.runId ?? "", this.store?.allPins() ?? []);
  }

  private emitArtifacts() {
    if (!this.project) return;
    const artifacts = this.artifacts();
    this.artifactsJson = JSON.stringify(artifacts);
    this.emit({ event: "artifacts.updated", artifacts });
  }

  /** Watches the artifacts folder, so a file made, changed or deleted by hand shows without a restart. */
  private watchArtifacts() {
    if (this.artifactsWatcher || !this.project) return;
    const root = artifactsRoot(this.project);
    try {
      mkdirSync(root, { recursive: true });
      this.artifactsWatcher = watch(root, { recursive: true }, () => {
        if (this.artifactsDebounce) clearTimeout(this.artifactsDebounce);
        this.artifactsDebounce = setTimeout(() => {
          this.artifactsDebounce = null;
          this.artifactsChangedOnDisk();
        }, this.opts.watch?.notesDebounceMs ?? 300);
      });
      this.artifactsWatcher.on("error", (e) => this.emit({ event: "log", level: "warn", message: `artifacts folder not watched any more: ${(e as Error).message}` }));
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `artifacts folder not watched: ${(e as Error).message}` });
    }
  }

  private stopWatchingArtifacts() {
    if (this.artifactsDebounce) clearTimeout(this.artifactsDebounce);
    this.artifactsDebounce = null;
    try {
      this.artifactsWatcher?.close();
    } catch {
      // already closed
    }
    this.artifactsWatcher = null;
  }

  /** Rebuilds the list and sends it only when it differs from the last one sent. */
  private artifactsChangedOnDisk() {
    if (this.closed || !this.project) return;
    let artifacts: Artifact[];
    try {
      artifacts = this.artifacts();
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `artifacts not listed: ${(e as Error).message}` });
      return;
    }
    const json = JSON.stringify(artifacts);
    if (json === this.artifactsJson) return;
    this.artifactsJson = json;
    this.emit({ event: "artifacts.updated", artifacts });
  }

  private recordArtifactAccess(name: string, kind: "read" | "write", who: Person) {
    this.store?.recordArtifactAccess({ name, kind, runId: this.store.runId, agentId: who.id, agent: who.name, at: Date.now() });
  }

  artifactPut(agent: AgentSession, name: string, content: string, kind: ArtifactKind | undefined): string {
    const project = this.requireProject();
    const existing = this.store?.allArtifacts().find((r) => r.name === name);
    const written = writeArtifact(project, name, content);
    // Without a kind an artifact keeps the one it has; a new one is guessed from its name.
    this.store?.saveArtifact({ name, kind: kind ?? existing?.kind ?? guessKind(name), createdAt: existing?.createdAt ?? written.createdMs });
    this.recordArtifactAccess(name, "write", { id: agent.info.id, name: agent.info.name });
    this.logMessage(agent, { id: null, name: "Artifacts" }, "artifact", name);
    this.emitArtifacts();
    return `Saved artifact ${name} (${written.size} bytes). Pass this name to others instead of the content.`;
  }

  artifactGet(agent: AgentSession, name: string, offset: number | undefined, limit: number | undefined): string {
    const text = readArtifactText(this.requireProject(), name);
    const page = pageText(text, offset ?? 0, limit ?? undefined);
    this.recordArtifactAccess(name, "read", { id: agent.info.id, name: agent.info.name });
    this.emitArtifacts();
    return page;
  }

  artifactList(_agent: AgentSession): string {
    return formatArtifacts(this.artifacts());
  }

  /** The user opens an artifact in the app: a read by "You". */
  artifactReadRequest(name: string): { body: string; truncated: boolean } {
    const result = clipForApp(readArtifactText(this.requireProject(), name));
    this.recordArtifactAccess(name, "read", YOU);
    this.emitArtifacts();
    return result;
  }

  /** The user deletes an artifact: it goes to the trash (file, index rows), then the lists go out. */
  artifactDeleteRequest(name: string): Record<string, never> {
    const project = this.requireProject();
    const row = trashArtifact(project, this.store!, name, { by: YOU.name, reason: "deleted" });
    this.logMessage(null, { id: null, name: "Artifacts" }, "artifact", `You removed artifact ${row.path}`);
    this.emitArtifacts();
    this.emitTrash();
    return {};
  }

  // ---- screenshots ---------------------------------------------------------

  private screenshots(): Screenshot[] {
    if (!this.project || !this.store) return [];
    return buildScreenshots(this.project, this.store.allScreenshots(), this.store.allScreenshotRegions(), new Set(this.screenshotWaits.keys()));
  }

  private emitScreenshots() {
    if (!this.project) return;
    this.emit({ event: "screenshots.updated", screenshots: this.screenshots() });
  }

  screenshotSubmit(
    agent: AgentSession,
    args: { path: string; screen: string; title?: string; note?: string; reference?: string; mockup?: string; wait?: boolean; source?: ScreenshotSource },
  ): string | Promise<string> {
    const project = this.requireProject();
    const store = this.store!;
    const screen = validateScreen(args.screen);
    const src = resolve(agent.info.cwd, args.path);
    return this.storeScreenshot(agent, { ...args, screen }, src);
  }

  private storeScreenshot(
    agent: AgentSession,
    args: { screen: string; title?: string; note?: string; reference?: string; mockup?: string; wait?: boolean; source?: ScreenshotSource },
    src: string,
  ): string | Promise<string> {
    const project = this.requireProject();
    const store = this.store!;
    const screen = args.screen;
    let refSrc = args.reference ? resolve(agent.info.cwd, args.reference) : null;
    let mockupNote = "";
    if (!refSrc && args.mockup) {
      const key = validateScreen(args.mockup);
      const approved = store.allScreenshots().filter((r) => r.kind === "mockup" && r.screen === key && r.status === "approved").sort((a, b) => b.createdAt - a.createdAt)[0];
      if (approved) refSrc = join(designRunDir(project, approved.runId), approved.file);
      else mockupNote = ` No approved mockup of ${key} exists, so it was submitted without a reference.`;
    }
    const id = crypto.randomUUID().slice(0, 8);
    const runId = store.runId;
    const file = storeImage(project, runId, id, src, "");
    let refFile: string | null = null;
    try {
      if (refSrc) refFile = storeImage(project, runId, id, refSrc, ".ref");
    } catch (e) {
      removeImage(project, runId, file);
      throw e;
    }
    const size = imageSize(join(screenshotRunDir(project, runId), file));
    const row: ScreenshotRow = {
      id, runId, agentId: agent.info.id, agent: agent.info.name, screen, title: args.title?.trim() || screen, note: args.note ?? "", file, refFile,
      width: size.width, height: size.height, source: args.source ?? "file", status: "pending", verdictNote: "", createdAt: Date.now(), decidedAt: null,
      kind: "screenshot", htmlFile: null, taskIds: [],
    };
    store.saveScreenshot(row);
    this.logMessage(agent, { id: null, name: "Screenshots" }, "artifact", `Submitted screenshot ${id} of ${screen} for review`);
    if (!args.wait) {
      this.emitScreenshots();
      return `Submitted ${id} for review. The verdict arrives as a message if it is rejected; screenshot_list shows the status.${mockupNote}`;
    }
    const verdict = new Promise<string>((resolve) => this.screenshotWaits.set(id, { agent, resolve }));
    this.emitScreenshots();
    return mockupNote ? verdict.then((v) => `${v}${mockupNote}`) : verdict;
  }

  /** The agent sees the image too when it is at most 3 MB. */
  private captureResult(text: string, file: string): ToolOutput {
    const size = statSync(file).size;
    if (size > 3 * 1024 * 1024) return { text: `${text} The image is too large to show here.` };
    return { text, image: readFileSync(file).toString("base64") };
  }

  async screenshotUrl(
    agent: AgentSession,
    args: { url: string; screen: string; width?: number; height?: number; wait_ms?: number; title?: string; note?: string; reference?: string; mockup?: string; wait?: boolean },
  ): Promise<ToolOutput> {
    this.requireProject();
    const screen = validateScreen(args.screen);
    const dir = mkdtempSync(join(tmpdir(), "metal-capture-"));
    try {
      const out = join(dir, "page.png");
      await captureUrl({ url: args.url, width: args.width, height: args.height, waitMs: args.wait_ms }, out, this.opts.run);
      let host = args.url;
      try {
        const u = new URL(args.url);
        host = `${u.host}${u.pathname === "/" ? "" : u.pathname}`;
      } catch {
        // captureUrl has refused it already
      }
      const text = await this.storeScreenshot(agent, { ...args, screen, title: args.title?.trim() || host, source: "url" }, out);
      return this.captureResult(text, out);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }

  async screenshotWindow(
    agent: AgentSession,
    args: { app: string; window_title?: string; screen: string; title?: string; note?: string; reference?: string; mockup?: string; wait?: boolean },
  ): Promise<ToolOutput> {
    this.requireProject();
    const screen = validateScreen(args.screen);
    const key = appKey(args.app);
    if (!key) throw new Error("the app name is empty");
    if (!this.captureApps.has(key)) {
      const input = { app: args.app };
      const decision = await this.openApproval(agent, "screenshot_window", input, `Capture a window of "${args.app}"`, "An agent wants to capture a window of this app; you are asked once per app.", "capture_app");
      if (decision !== "allow") throw new Error(`the user did not allow capturing windows of "${args.app}"`);
    }
    const run = this.opts.run;
    const win = pickWindow(await listWindows(run), args.app, args.window_title);
    const dir = mkdtempSync(join(tmpdir(), "metal-capture-"));
    try {
      const out = join(dir, "window.png");
      await captureWindow(win.id, out, run);
      const text = await this.storeScreenshot(agent, { ...args, screen, title: args.title?.trim() || `${args.app} window`, source: "window" }, out);
      return this.captureResult(text, out);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }

  screenshotList(_agent: AgentSession): string {
    const runId = this.store?.runId;
    return formatScreenshots(this.screenshots().filter((s) => s.runId === runId && s.kind === "screenshot"));
  }

  // ---- mockups (rows of the screenshots table with kind "mockup") -----------

  /** Copies the agent's HTML into .metal/designs, renders it to a PNG and files it for review. Returns at once. */
  async mockupSubmit(
    agent: AgentSession,
    args: { screen: string; html: string; title: string; note?: string; taskIds: number[]; width?: number; height?: number },
  ): Promise<string> {
    const project = this.requireProject();
    const store = this.store!;
    const screen = validateScreen(args.screen);
    const src = resolve(agent.info.cwd, args.html);
    if (!existsSync(src)) throw new Error(`html: the file ${src} does not exist`);
    const st = statSync(src);
    if (!st.isFile()) throw new Error(`html: ${src} is not a regular file`);
    if (!src.toLowerCase().endsWith(".html")) throw new Error(`html: ${src} is not an .html file`);
    if (st.size > 2 * 1024 * 1024) throw new Error(`html: ${src} is ${(st.size / 1024 / 1024).toFixed(1)} MB, more than the 2 MB limit`);
    if (!this.board) throw new Error("open a project first");
    const taskIds = [...new Set(args.taskIds ?? [])];
    for (const t of taskIds) if (!this.board.get(t)) throw new Error(`task_ids: there is no task #${t}. task_list shows the tasks on the board.`);
    if (taskIds.length && taskIds.every((t) => this.board!.get(t)?.design === "skipped")) {
      throw new Error(`the user skipped the design for ${taskIds.map((t) => `#${t}`).join(", ")}: no mockup is wanted. Stop and report.`);
    }
    const id = crypto.randomUUID().slice(0, 8);
    const runId = store.runId;
    const dir = ensureDesignRunDir(project, runId);
    const htmlFile = `${id}.html`;
    const file = `${id}.png`;
    copyFileSync(src, join(dir, htmlFile));
    try {
      await captureUrl({ url: pathToFileURL(join(dir, htmlFile)).href, width: args.width ?? 1280, height: args.height ?? 800, waitMs: 500 }, join(dir, file), this.opts.run);
    } catch (e) {
      rmSync(join(dir, htmlFile), { force: true });
      rmSync(join(dir, file), { force: true });
      throw e;
    }
    const size = imageSize(join(dir, file));
    const version = store.allScreenshots().filter((r) => r.kind === "mockup" && r.screen === screen).length + 1;
    const row: ScreenshotRow = {
      id, runId, agentId: agent.info.id, agent: agent.info.name, screen, title: args.title?.trim() || screen, note: args.note ?? "", file, refFile: null,
      width: size.width, height: size.height, source: "file", status: "pending", verdictNote: "", createdAt: Date.now(), decidedAt: null,
      kind: "mockup", htmlFile, taskIds,
    };
    store.saveScreenshot(row);
    this.logMessage(agent, { id: null, name: "Designs" }, "artifact", `Submitted mockup ${id} of ${screen} (version ${version}) for review`);
    this.emitScreenshots();
    this.emitDesignTasks();
    return `Mockup ${id} (${screen}, version ${version}) is on the Designs page.`;
  }

  private agentMockups(agentId: string): ScreenshotRow[] {
    return (this.store?.allScreenshots() ?? []).filter((r) => r.kind === "mockup" && r.agentId === agentId);
  }

  /** Numbered region comments of one screenshot row. */
  private numberedRegions(id: string): string[] {
    const regions = (this.store?.allScreenshotRegions() ?? []).filter((g) => g.screenshotId === id);
    return formatRegions(regions).map((l, i) => `  ${i + 1}. ${l.trimStart()}`);
  }

  /** One block per screen of the agent, latest version only, then a line saying what to do. */
  private mockupVerdicts(agentId: string): string {
    const latest = new Map<string, ScreenshotRow>();
    for (const r of this.agentMockups(agentId)) {
      const cur = latest.get(r.screen);
      if (!cur || r.createdAt >= cur.createdAt) latest.set(r.screen, r);
    }
    if (!latest.size) return "You have not submitted any mockups.";
    const lines: string[] = [];
    for (const r of latest.values()) {
      lines.push(`Screen ${r.screen} | ${r.id} | ${r.status}`);
      if (r.verdictNote) lines.push(`  note: ${r.verdictNote}`);
      lines.push(...this.numberedRegions(r.id));
    }
    const all = [...latest.values()];
    if (all.some((r) => r.status === "pending")) lines.push("Some mockups are still waiting for the user. Call mockup_wait again to get their verdicts.");
    else if (all.every((r) => r.status === "approved")) lines.push("All mockups are approved. Report your result.");
    else if (all.every((r) => r.status === "approved" || r.status === "skipped")) lines.push("The user skipped the design for the mockups marked skipped; do not revise them. Report your result.");
    else lines.push("Revise the rejected mockups and resubmit each with mockup_submit under the same screen key, then call mockup_wait again.");
    return lines.join("\n");
  }

  mockupWait(agent: AgentSession): string | Promise<string> {
    if (!this.agentMockups(agent.info.id).some((r) => r.status === "pending")) return this.mockupVerdicts(agent.info.id);
    const prior = this.mockupWaits.get(agent.info.id);
    if (prior) prior.resolve("Another mockup_wait took over; wait for its answer.");
    return new Promise<string>((resolve) => this.mockupWaits.set(agent.info.id, { agent, resolve }));
  }

  /** Ends the `mockup_wait` calls of these agents with `text` (the agent ended, or the design was skipped). */
  releaseMockupWaits(agentIds: Iterable<string>, text: string) {
    for (const id of agentIds) {
      const w = this.mockupWaits.get(id);
      if (!w) continue;
      this.mockupWaits.delete(id);
      w.resolve(text);
    }
  }

  /** Latest version per screen of the project's mockups, as text. */
  mockupList(taskId?: number): string {
    const latest = new Map<string, ScreenshotRow>();
    for (const r of (this.store?.allScreenshots() ?? []).filter((r) => r.kind === "mockup")) {
      const cur = latest.get(r.screen);
      if (!cur || r.createdAt >= cur.createdAt) latest.set(r.screen, r);
    }
    const project = this.project;
    const lines: string[] = [];
    for (const r of latest.values()) {
      if (taskId !== undefined && !r.taskIds.includes(taskId)) continue;
      const dir = project ? designRunDir(project, r.runId) : "";
      const version = (this.store?.allScreenshots() ?? []).filter((x) => x.kind === "mockup" && x.screen === r.screen && x.createdAt <= r.createdAt).length;
      lines.push(`${r.screen} | version ${version} | ${r.status} | tasks: ${r.taskIds.length ? r.taskIds.map((t) => `#${t}`).join(", ") : "none"}`);
      lines.push(`  html: ${join(dir, r.htmlFile ?? "")}`);
      lines.push(`  image: ${join(dir, r.file)}`);
      if (r.note) lines.push(`  designer note: ${r.note}`);
      if (r.verdictNote) lines.push(`  user note: ${r.verdictNote}`);
      lines.push(...this.numberedRegions(r.id));
    }
    return lines.length ? lines.join("\n") : "No mockups yet.";
  }

  screenshotReviewRequest(id: string, decision: ScreenshotDecision, note: string | null, regions: ScreenshotRegion[]): Record<string, never> {
    const store = this.store;
    const row = store?.getScreenshot(id);
    if (!store || !row) throw new Error(`there is no screenshot ${id}`);
    if (row.status !== "pending") throw new Error(`screenshot ${id} was already ${row.status}`);
    const clamp = (v: number) => (Number.isFinite(v) ? Math.min(1, Math.max(0, v)) : 0);
    const clean = regions.map((g) => ({ x: clamp(g.x), y: clamp(g.y), w: clamp(g.w), h: clamp(g.h), text: g.text }));
    const approved = decision === "approve";
    row.status = approved ? "approved" : "rejected";
    row.verdictNote = note?.trim() ?? "";
    row.decidedAt = Date.now();
    store.saveScreenshot(row);
    store.setScreenshotRegions(id, clean);
    const lines = [`Screenshot ${id} (${row.screen}, "${row.title}") was ${approved ? "approved" : "rejected"} by the user.`];
    if (row.verdictNote) lines.push(`Note: ${row.verdictNote}`);
    if (clean.length) lines.push("Marked areas:", ...formatRegions(clean));
    const text = lines.join("\n");
    const waiter = this.screenshotWaits.get(id);
    if (waiter) {
      this.screenshotWaits.delete(id);
      waiter.resolve(text);
    } else if (row.kind === "mockup" && this.mockupWaits.has(row.agentId)) {
      // The owner is in mockup_wait: it gets the verdicts there, not a message.
      if (!this.agentMockups(row.agentId).some((r) => r.status === "pending")) {
        const w = this.mockupWaits.get(row.agentId)!;
        this.mockupWaits.delete(row.agentId);
        w.resolve(this.mockupVerdicts(row.agentId));
      }
    } else if (!approved) {
      const owner = this.agents.get(row.agentId);
      try {
        if (owner?.isOpen) {
          owner.receive(`Screenshot ${id} rejected`, text, "user");
          this.resumeForMessage(owner);
        } else if (this.master?.isOpen) {
          this.master.receive(`Screenshot ${id} rejected`, `${row.agent}'s screenshot was rejected (that agent is no longer open).\n${text}`, "user");
          this.resumeForMessage(this.master);
        }
      } catch {
        // the agent ended meanwhile
      }
    }
    this.logMessage(null, { id: row.agentId, name: row.agent }, "you", text);
    this.emitScreenshots();
    if (row.kind === "mockup") this.emitDesignTasks();
    return {};
  }

  screenshotDeleteRequest(id: string): Record<string, never> {
    const project = this.requireProject();
    const waiter = this.screenshotWaits.get(id);
    if (waiter) {
      this.screenshotWaits.delete(id);
      waiter.resolve("The screenshot was deleted before review.");
    }
    const row = trashScreenshot(project, this.store!, id, { by: YOU.name, reason: "deleted" });
    this.logMessage(null, { id: null, name: "Screenshots" }, "artifact", `You removed screenshot ${row.path}`);
    this.emitScreenshots();
    this.emitDesignTasks();
    this.emitTrash();
    return {};
  }

  // ---- trash and pins ------------------------------------------------------

  private trash(): TrashItem[] {
    return (this.store?.allTrash() ?? []).map((r) => ({
      id: r.id, kind: r.kind, scope: r.scope, role: r.role, path: r.path, size: r.size, deletedAt: noteUpdatedAt(r.deletedAt),
      by: r.by, reason: r.reason, cleanupId: r.cleanupId,
    }));
  }

  private emitTrash() {
    if (!this.project) return;
    this.emit({ event: "trash.updated", trash: this.trash() });
  }

  private purgeOldTrash() {
    if (!this.store || !this.project) return;
    try {
      purgeTrash(this.project, this.store, Date.now() - this.limits.trashDays * 86_400_000);
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `trash not purged: ${(e as Error).message}` });
    }
  }

  /** Checks a reference from the app: the role of a role note must exist; an artifact has no scope. Returns the folder role. */
  private checkRef(ref: ItemRef): string | null {
    if (ref.kind === "artifact") return null;
    if (ref.scope === null) throw new Error("a note needs a scope");
    return this.requestRole(ref.scope, ref.role);
  }

  /** The user deletes notes and artifacts: they go to the trash. An item that is not there is skipped. */
  trashPutRequest(items: ItemRef[]): { trashed: number } {
    const project = this.requireProject();
    const store = this.store!;
    const refs = items.map((ref) => ({ ref, folder: this.checkRef(ref) }));
    const done: ItemRef[] = [];
    for (const { ref, folder } of refs) {
      try {
        if (ref.kind === "note") trashNote(project, store, ref.scope!, folder, ref.path, { by: YOU.name, reason: "deleted" });
        else trashArtifact(project, store, ref.path, { by: YOU.name, reason: "deleted" });
        done.push(ref);
      } catch {
        // not there: skipped
      }
    }
    if (done.length > 0) {
      const text = done.length === 1 ? `You removed ${done[0]!.kind} ${done[0]!.path}` : `You removed ${done.length} items`;
      this.logMessage(null, { id: null, name: done.every((d) => d.kind === "artifact") ? "Artifacts" : "Notes" }, done.every((d) => d.kind === "artifact") ? "artifact" : "memory", text);
      if (done.some((d) => d.kind === "note")) this.emitNotes();
      if (done.some((d) => d.kind === "artifact")) this.emitArtifacts();
      this.emitTrash();
    }
    return { trashed: done.length };
  }

  cleanupRunRequest(target: CleanupTarget, role: string | null, mode: "clean", items: ItemRef[] | null): CleanupResult;
  cleanupRunRequest(target: CleanupTarget, role: string | null, mode: CleanupMode, items: ItemRef[] | null): CleanupResult | Promise<CleanupResult>;
  cleanupRunRequest(target: CleanupTarget, role: string | null, mode: CleanupMode, items: ItemRef[] | null): CleanupResult | Promise<CleanupResult> {
    if (mode === "optimize") {
      if (target === "artifacts") throw new Error("Artifacts cannot be optimized");
      return this.runOptimize({ target, role, items, trigger: "manual", runId: null });
    }
    return this.runCleanup({ target, role, mode, items, trigger: "manual", runId: null });
  }

  private lastAutoCleanup = { runId: "", at: 0 };

  /**
   * The automatic cleanup pass for a run that ends: the mechanical clean, then (setting) Optimize for each scope over the note budget.
   * Never throws; the Optimize chain is not awaited. Two triggers for the same run within 5 seconds run it once.
   */
  private autoCleanup(runId: string): void {
    if (!this.cleanupSettings.auto || !this.project || !this.store) return;
    const now = Date.now();
    if (this.lastAutoCleanup.runId === runId && now - this.lastAutoCleanup.at < 5000) return;
    this.lastAutoCleanup = { runId, at: now };
    const warn = (message: string) => this.emit({ event: "log", level: "warn", message });
    try {
      this.runCleanup({ target: "all", role: null, mode: "clean", items: null, trigger: "auto", runId });
    } catch (e) {
      warn(`Automatic cleanup failed: ${(e as Error).message}`);
    }
    if (!this.cleanupSettings.optimize) return;
    const scopes: { target: "shared" | "role"; role: string | null }[] = [];
    try {
      const project = this.project;
      const budget = this.limits.noteBudgetChars;
      if (this.scopeChars("shared", null) > budget) scopes.push({ target: "shared", role: null });
      const roles = [...new Set(scanNotes(project).filter((f) => f.scope === "role").map((f) => f.role!))];
      for (const r of roles) if (this.scopeChars("role", r) > budget) scopes.push({ target: "role", role: r });
    } catch (e) {
      warn(`Automatic optimize skipped: ${(e as Error).message}`);
      return;
    }
    if (scopes.length === 0) return;
    void (async () => {
      for (const sc of scopes) {
        try {
          await this.runOptimize({ target: sc.target, role: sc.role, items: null, trigger: "auto", runId });
        } catch (e) {
          warn(`Automatic optimize of ${sc.role ?? "shared notes"} failed: ${(e as Error).message}`);
        }
      }
    })().catch((e) => warn(`Automatic optimize failed: ${(e as Error).message}`));
  }

  /** The mechanical Clean up: empty and duplicate notes and stale artifacts go to the trash, repeated lines in notes are removed. */
  runCleanup(opts: { target: CleanupTarget; role: string | null; mode: CleanupMode; items: ItemRef[] | null; trigger: "manual" | "auto"; runId: string | null }): CleanupResult {
    if (opts.mode === "optimize") throw new Error("Optimize runs through runOptimize");
    const project = this.requireProject();
    const store = this.store!;
    const { target, items } = opts;
    const roleFolder = target === "role" ? this.requestRole("role", opts.role) : null;
    const rules = this.cleanupRules();
    const none: CleanupResult = { id: null, trashed: 0, changed: 0, savedChars: 0 };

    const wanted = new Set((items ?? []).map((i) => (i.kind === "artifact" ? `artifact\u0000${i.path}` : `note\u0000${cleanupNoteKey({ scope: i.scope!, role: i.scope === "role" ? i.role : null, path: i.path })}`)));
    const keep = (kind: "note" | "artifact", key: string) => items === null || wanted.has(`${kind}\u0000${key}`);

    const bodies = new Map<string, string>();
    let notes: CleanupNote[] = [];
    if (target !== "artifacts") {
      const access = store.allAccess();
      const last = this.lastNoteAccess(access);
      const starts = this.runStarts();
      const pins = new Set(store.allPins().filter((p) => p.kind === "note").map((p) => cleanupNoteKey({ scope: p.scope as NoteScope, role: p.role, path: p.path })));
      for (const f of scanNotes(project)) {
        if (target === "shared" && f.scope !== "shared") continue;
        if (target === "role" && !(f.scope === "role" && f.role === roleFolder)) continue;
        let body: string;
        try {
          body = readNote(project, f.scope, f.role, f.path);
        } catch {
          continue;
        }
        const key = cleanupNoteKey(f);
        const at = last.get(key) ?? null;
        bodies.set(key, body);
        notes.push({ scope: f.scope, role: f.role, path: f.path, body, pinned: pins.has(key), lastAccessAt: at, runsSinceAccess: at === null ? 0 : starts.filter((t) => t > at).length });
      }
    }
    const notePlan = planNoteCleanup(notes, rules.notes);
    const trashNotes = notePlan.trash.filter((t) => keep("note", cleanupNoteKey(t)));
    const trashed = new Set(trashNotes.map((t) => cleanupNoteKey(t)));
    const rewrites = notePlan.rewrite.filter((r) => keep("note", cleanupNoteKey(r)) && !trashed.has(cleanupNoteKey(r)));

    let trashArts: { name: string; reason: string }[] = [];
    if (target === "artifacts" || target === "all") {
      const access = store.allArtifactAccess();
      const pins = new Set(store.allPins().filter((p) => p.kind === "artifact").map((p) => p.path));
      const list: CleanupArtifact[] = this.artifacts().map((a) => {
        const rows = access.filter((r) => r.name === a.name);
        const lastWrite = rows.filter((r) => r.kind === "write").sort((x, y) => y.at - x.at)[0];
        return { name: a.name, kind: a.kind, pinned: pins.has(a.name), lastAccessAt: rows.reduce<number | null>((m, r) => (m === null || r.at > m ? r.at : m), null), lastWriteRunId: lastWrite?.runId ?? null };
      });
      const active = [store.runId];
      trashArts = planArtifactCleanup(list, { ...rules.artifacts, activeRunIds: active }).filter((t) => keep("artifact", t.name));
    }

    const id = crypto.randomUUID();
    let nTrashed = 0;
    let changed = 0;
    let saved = 0;
    const rewritten: string[] = [];
    for (const t of trashNotes) {
      try {
        const row = trashNote(project, store, t.scope, t.role, t.path, { by: "Cleanup", reason: t.reason, cleanupId: id });
        nTrashed++;
        saved += row.size;
      } catch {
        // gone meanwhile
      }
    }
    for (const t of trashArts) {
      try {
        const row = trashArtifact(project, store, t.name, { by: "Cleanup", reason: t.reason, cleanupId: id });
        nTrashed++;
        saved += row.size;
      } catch {
        // gone meanwhile
      }
    }
    const changes: CleanupChangeRow[] = [];
    for (const r of rewrites) {
      const folder = r.scope === "role" ? r.role : null;
      const before = bodies.get(cleanupNoteKey(r)) ?? "";
      try {
        changes.push(this.cleanupWrite(id, r.scope, folder, r.path, r.body, before));
        changed++;
        saved += Math.max(0, before.length - r.body.length);
        rewritten.push(r.path);
      } catch {
        // gone meanwhile
      }
    }
    if (nTrashed === 0 && changed === 0) return none;
    store.addCleanup({ id, at: Date.now(), runId: opts.runId, trigger: opts.trigger, mode: opts.mode, trashed: nTrashed, changed, savedChars: saved, undoneAt: null });
    for (const c of changes) store.addCleanupChange(c);
    const parts = [`${nTrashed} trashed`];
    if (changed > 0) parts.push(`${changed} shortened`);
    parts.push(`${sizeText(saved)} saved`);
    this.logMessage(null, { id: null, name: "Cleanup" }, "memory", `Cleanup: ${parts.join(", ")}`);
    if (changed > 0 || trashNotes.length > 0) this.emitNotes();
    if (trashArts.length > 0) this.emitArtifacts();
    this.emitTrash();
    this.emit({ event: "cleanup.finished", id, trigger: opts.trigger, mode: opts.mode, runId: opts.runId, trashed: nTrashed, changed, savedChars: saved });
    return { id, trashed: nTrashed, changed, savedChars: saved };
  }

  /** Optimize: one cheap model call per note scope rewrites the notes; the result is applied as one undoable cleanup. */
  async runOptimize(opts: { target: "shared" | "role" | "all"; role: string | null; items: ItemRef[] | null; trigger: "manual" | "auto"; runId: string | null }): Promise<CleanupResult> {
    if ((opts.target as string) === "artifacts") throw new Error("Artifacts cannot be optimized");
    const project = this.requireProject();
    const store = this.store!;
    const roleFolder = opts.target === "role" ? this.requestRole("role", opts.role) : null;
    if (this.optimizing) throw new Error("Optimize is already running");
    this.optimizing = true;
    try {
      const account = this.defaultAccount ? this.accounts.get(this.defaultAccount) : undefined;
      if (!account) throw new Error("There is no account to run Optimize with");
      const scopes: { scope: NoteScope; role: string | null; label: string }[] = [];
      if (opts.target === "shared" || opts.target === "all") scopes.push({ scope: "shared", role: null, label: "shared notes, read by every agent" });
      if (opts.target === "role") scopes.push({ scope: "role", role: roleFolder, label: `notes of the role ${roleFolder}` });
      if (opts.target === "all") {
        const roles = [...new Set(scanNotes(project).filter((f) => f.scope === "role").map((f) => f.role!))];
        for (const r of roles) scopes.push({ scope: "role", role: r, label: `notes of the role ${r}` });
      }
      const wanted = opts.items === null ? null : new Set(opts.items.filter((i) => i.kind !== "artifact").map((i) => cleanupNoteKey({ scope: i.scope!, role: i.scope === "role" ? i.role : null, path: i.path })));
      const id = crypto.randomUUID();
      const rules = this.noteRules();
      const last = this.lastNoteAccess(store.allAccess());
      const starts = this.runStarts();
      const pins = new Set(store.allPins().filter((p) => p.kind === "note").map((p) => cleanupNoteKey({ scope: p.scope as NoteScope, role: p.role, path: p.path })));
      let nTrashed = 0;
      let nWritten = 0;
      let saved = 0;
      const failures: string[] = [];
      const changes: CleanupChangeRow[] = [];
      for (const s of scopes) {
        const files = scanScope(project, s.scope, s.role);
        const before = new Map(files.map((f) => [f.path, f.mtimeMs]));
        const notes: OptimizeInput["notes"] = [];
        for (const f of files) {
          let body: string;
          try {
            body = readNote(project, s.scope, s.role, f.path);
          } catch {
            continue;
          }
          const key = cleanupNoteKey({ scope: s.scope, role: s.role, path: f.path });
          const hints = missingPaths(body, (p) => existsSync(join(project, p))).map((p) => `names a file that no longer exists: ${p}`);
          const at = last.get(key) ?? null;
          const runs = at === null ? 0 : starts.filter((t) => t > at).length;
          if (isUnreadStale({ scope: s.scope, role: s.role, path: f.path, body, pinned: false, lastAccessAt: at, runsSinceAccess: runs }, rules)) hints.push(`not read for ${runs} runs`);
          notes.push({ path: f.path, body, pinned: pins.has(key) || (wanted !== null && !wanted.has(key)), hints });
        }
        if (!notes.some((n) => !n.pinned && n.body.length > 0)) continue;
        const input: OptimizeInput = { scopeLabel: s.label, budgetChars: this.limits.noteBudgetChars, notes };
        const n = inputChars(input);
        if (n > OPTIMIZE_MAX_INPUT_CHARS) {
          failures.push(`${s.label} is too large to optimize in one call (${n} characters)`);
          continue;
        }
        try {
          const { text, result } = await this.modelRewrite(account, buildOptimizePrompt(input));
          this.bookkeeping("usage", () => this.usage?.recordResult({ id: `system:optimize:${crypto.randomUUID()}`, name: "Optimize", role: "system", account: account.name, workflowRun: null, model: OPTIMIZE_MODEL }, result));
          const after = new Map(scanScope(project, s.scope, s.role).map((f) => [f.path, f.mtimeMs]));
          if (after.size !== before.size || [...before].some(([p, m]) => after.get(p) !== m)) throw new Error("notes changed while optimizing; nothing was applied");
          const parsed = parseOptimizeOutput(text, input);
          if ("error" in parsed) throw new Error(parsed.error);
          const diff = diffPlan(input, parsed.plan);
          const old = new Map(notes.map((x) => [x.path, x.body]));
          for (const t of diff.trash) {
            try {
              trashNote(project, store, s.scope, s.role, t.path, { by: "Cleanup", reason: t.reason, cleanupId: id });
              nTrashed++;
            } catch {
              // gone meanwhile
            }
          }
          for (const w of diff.write) {
            changes.push(this.cleanupWrite(id, s.scope, s.role, w.path, w.body, old.get(w.path) ?? null));
            nWritten++;
          }
          saved += diff.savedChars;
        } catch (e) {
          failures.push(`${s.label} skipped: ${(e as Error).message}`);
        }
      }
      if (nTrashed === 0 && nWritten === 0) {
        if (failures.length > 0) throw new Error(`Optimize made no changes: ${failures[0]}`);
        return { id: null, trashed: 0, changed: 0, savedChars: 0 };
      }
      saved = Math.max(0, saved);
      store.addCleanup({ id, at: Date.now(), runId: opts.runId, trigger: opts.trigger, mode: "optimize", trashed: nTrashed, changed: nWritten, savedChars: saved, undoneAt: null });
      for (const c of changes) store.addCleanupChange(c);
      let text = `Optimize: ${nTrashed} ${nTrashed === 1 ? "note" : "notes"} merged into ${nWritten}, ${sizeText(saved)} saved`;
      for (const f of failures) text += `; ${f}`;
      this.logMessage(null, { id: null, name: "Cleanup" }, "memory", text);
      this.emitNotes();
      this.emitTrash();
      this.emit({ event: "cleanup.finished", id, trigger: opts.trigger, mode: "optimize", runId: opts.runId, trashed: nTrashed, changed: nWritten, savedChars: saved });
      return { id, trashed: nTrashed, changed: nWritten, savedChars: saved };
    } finally {
      this.optimizing = false;
    }
  }

  /** The model call of Optimize: one turn on a cheap model with no tools. */
  private async modelRewrite(account: Account, prompt: string): Promise<{ text: string; result: unknown }> {
    if (this.opts.rewrite) return this.opts.rewrite(account, prompt);
    return this.oneShot(account, prompt, OPTIMIZE_TIMEOUT_MS, "Optimize");
  }

  /** One turn on the cheap model with no tools. */
  private async oneShot(account: Account, prompt: string, timeoutMs: number, label: string): Promise<{ text: string; result: unknown }> {
    await this.ensureAccount(account);
    const cwd = join(tmpdir(), "metal-probe");
    mkdirSync(cwd, { recursive: true });
    const input = new InputQueue();
    const q = query({
      prompt: input,
      options: { model: OPTIMIZE_MODEL, cwd, env: buildEnv(account.configDir), settingSources: [], strictMcpConfig: true, tools: [], maxTurns: 1 },
    });
    let timer: ReturnType<typeof setTimeout> | undefined;
    const timeout = new Promise<never>((_, reject) => {
      timer = setTimeout(() => {
        input.close();
        q.close();
        reject(new Error(`${label} timed out`));
      }, timeoutMs);
    });
    const run = (async () => {
      input.push(prompt);
      let text = "";
      let result: unknown = null;
      for await (const m of q as AsyncIterable<any>) {
        if (m.type === "assistant" && !m.parent_tool_use_id) {
          for (const block of m.message?.content ?? []) if (block.type === "text" && typeof block.text === "string") text += block.text;
        }
        if (m.type === "result") {
          result = m;
          break;
        }
      }
      return { text, result };
    })();
    try {
      return await Promise.race([run, timeout]);
    } finally {
      clearTimeout(timer);
      input.close();
      q.close();
      run.catch(() => {});
    }
  }

  /** Writes a note as "Cleanup" and records access and version; returns the role folder. */
  private putCleanupNote(scope: NoteScope, role: string | null, path: string, body: string): string | null {
    const who: Person = { id: null, name: "Cleanup" };
    const folder = scope === "role" ? role : null;
    const mtime = writeNote(this.requireProject(), scope, folder, path, body);
    this.recordAccess(scope, folder, path, "write", who, Math.floor(mtime));
    this.recordVersion(scope, folder, path, who, body, Math.floor(mtime));
    return folder;
  }

  /** Writes a note as "Cleanup" and returns the change row for undo. `before` is null for a new note. */
  private cleanupWrite(cleanupId: string, scope: NoteScope, role: string | null, path: string, body: string, before: string | null): CleanupChangeRow {
    const folder = this.putCleanupNote(scope, role, path, body);
    return { cleanupId, scope, role: folder, path, before, after: body };
  }

  cleanupUndoRequest(id: string): Record<string, never> {
    const project = this.requireProject();
    const store = this.store!;
    const cleanup = store.getCleanup(id);
    if (!cleanup) throw new Error("That cleanup is not known");
    if (cleanup.undoneAt !== null) throw new Error("That cleanup was already undone");
    const who: Person = { id: null, name: "Cleanup" };
    let putBack = 0;
    let skipped = 0;
    const failures: string[] = [];
    for (const c of store.cleanupChanges(id)) {
      let current: string;
      try {
        current = readNote(project, c.scope, c.role, c.path);
      } catch {
        skipped++;
        continue;
      }
      if (current !== c.after) {
        skipped++;
        continue;
      }
      try {
        if (c.before === null) trashNote(project, store, c.scope, c.role, c.path, { by: "Cleanup", reason: "undo" });
        else this.putCleanupNote(c.scope, c.role, c.path, c.before);
        putBack++;
      } catch (e) {
        failures.push(`${c.path}: ${(e as Error).message}`);
      }
    }
    const rows: TrashRow[] = [];
    for (const t of store.trashByCleanup(id)) {
      try {
        rows.push(restoreTrash(project, store, t.id));
      } catch (e) {
        failures.push(`${t.path}: ${(e as Error).message}`);
      }
    }
    for (const row of rows) {
      if (row.kind === "note") {
        const scope = row.scope as NoteScope;
        const mtime = Math.floor(statSync(resolveNote(project, scope, row.role, row.path)).mtimeMs);
        this.recordAccess(scope, row.role, row.path, "write", who, mtime);
        this.recordVersion(scope, row.role, row.path, who, row.body ?? "", mtime);
      } else {
        this.recordArtifactAccess(row.path, "write", who);
      }
    }
    if (rows.length > 0) this.emitTrash();
    if (rows.length + putBack > 0) {
      this.emitNotes();
      this.emitArtifacts();
    }
    if (rows.length + putBack === 0) {
      throw new Error(`Nothing could be undone: ${skipped} skipped because they changed since${failures.length ? `; ${failures.join("; ")}` : ""}`);
    }
    store.markCleanupUndone(id, Date.now());
    let text = `Undid cleanup: ${rows.length} restored, ${putBack} ${putBack === 1 ? "note" : "notes"} put back`;
    if (skipped > 0) text += `, ${skipped} skipped because they changed since`;
    if (failures.length > 0) text += `, ${failures.length} failed (${failures.join("; ")})`;
    this.logMessage(null, who, "memory", text);
    return {};
  }

  trashRestoreRequest(ids: string[]): { restored: number; failed: { id: string; error: string }[] } {
    const project = this.requireProject();
    const store = this.store!;
    const failed: { id: string; error: string }[] = [];
    const rows = [];
    for (const id of ids) {
      try {
        rows.push(restoreTrash(project, store, id));
      } catch (e) {
        failed.push({ id, error: (e as Error).message });
      }
    }
    for (const row of rows) {
      if (row.kind === "note") {
        const scope = row.scope as NoteScope;
        const mtime = Math.floor(statSync(resolveNote(project, scope, row.role, row.path)).mtimeMs);
        this.recordAccess(scope, row.role, row.path, "write", YOU, mtime);
        this.recordVersion(scope, row.role, row.path, YOU, row.body ?? "", mtime);
      } else if (row.kind === "artifact") {
        this.recordArtifactAccess(row.path, "write", YOU);
      }
    }
    if (rows.length > 0) {
      const text = rows.length === 1 ? `You restored ${rows[0]!.kind} ${rows[0]!.path}` : `You restored ${rows.length} items`;
      const arts = rows.every((r) => r.kind === "artifact");
      this.logMessage(null, { id: null, name: arts ? "Artifacts" : "Notes" }, arts ? "artifact" : "memory", text);
      if (rows.some((r) => r.kind === "note")) this.emitNotes();
      if (rows.some((r) => r.kind === "artifact")) this.emitArtifacts();
      if (rows.some((r) => r.kind === "screenshot")) this.emitScreenshots();
      this.emitTrash();
    }
    return { restored: rows.length, failed };
  }

  trashEmptyRequest(): Record<string, never> {
    emptyTrash(this.requireProject(), this.store!);
    this.emitTrash();
    return {};
  }

  pinSetRequest(item: ItemRef, pinned: boolean): Record<string, never> {
    const project = this.requireProject();
    if (item.kind === "screenshot") throw new Error("screenshots cannot be pinned");
    const folder = this.checkRef(item);
    if (pinned) {
      // Pinning what is not there is an error; unpinning it is fine.
      if (item.kind === "note") readNote(project, item.scope!, folder, item.path);
      else readArtifactText(project, item.path);
    }
    this.store!.setPin({ kind: item.kind, scope: item.kind === "note" ? item.scope : null, role: folder, path: item.path }, pinned);
    if (item.kind === "note") this.emitNotes();
    else this.emitArtifacts();
    return {};
  }

  /** One line for the first message when artifacts exist and the role can list them. */
  private addArtifactsToStart(agent: AgentSession) {
    if (!this.project || !(agent.role.metalTools as string[]).includes("artifact_list")) return;
    try {
      const n = scanArtifacts(this.project).length;
      if (n > 0) agent.addStartNote(n === 1 ? "1 artifact exists; artifact_list shows it." : `${n} artifacts exist; artifact_list shows them.`);
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `could not count artifacts for ${agent.info.name}: ${(e as Error).message}` });
    }
  }

  // ---- roles ---------------------------------------------------------------

  /** Makes `set` the roles of this run. Agents that exist keep the Role they were created with. */
  private setRoles(set: RoleSet, project: string) {
    this.roleSet = set;
    this.roles = set.roles;
    this.rolesJson = JSON.stringify([this.roleSummaries(project), this.roleErrorList(project)]);
  }

  private roleSummaries(project = this.project): RoleSummary[] {
    const layers = this.roleSet?.layers;
    return [...this.roles.values()].map(
      (r): RoleSummary => ({
        name: r.name,
        title: r.title,
        icon: r.icon,
        model: r.model,
        effort: r.effort,
        tiers: r.tiers,
        integration: r.integration,
        account: r.account,
        source: r.source,
        canSpawn: [...r.canSpawn],
        description: r.description,
        tools: [...r.tools],
        allowedTools: [...r.allowedTools],
        metalTools: [...r.writtenMetalTools],
        mcpServers: r.mcpServers.map((m) => ({ ...m })),
        settingSources: [...r.settingSources],
        isolation: r.isolation,
        waitsForDesign: r.waitsForDesign,
        promptMode: r.promptMode,
        path: displayPath(r.file, project),
        layers: [...(layers?.get(r.name) ?? [r.source])],
      }),
    );
  }

  private roleErrorList(project = this.project): RoleError[] {
    return (this.roleSet?.errors ?? []).map((e) => ({ path: displayPath(e.file, project), error: e.error }));
  }

  /** The choices of the role editor: models and tools offered, plus any model a loaded role already uses. */
  private roleOptions(): RoleOptions {
    const models = ["claude-fable-5-2", "claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"];
    for (const r of this.roles.values()) if (!models.includes(r.model)) models.push(r.model);
    const tools = ["Read", "Grep", "Glob", "Edit", "Write", "Bash", "WebSearch", "WebFetch", "NotebookEdit", "TodoWrite"];
    for (const r of this.roleSet?.byLayer.builtin.values() ?? []) for (const t of r.tools) if (!tools.includes(t)) tools.push(t);
    return { models, tools, metalTools: [...METAL_TOOLS] };
  }

  /**
   * Reads the three role folders again. Sends `roles.updated` when the roles or the errors changed (always with `force`),
   * and refreshes what depends on the role names: the MCP registry's users and the workflow library. Throws, and keeps the
   * roles it had, when no valid master role is left.
   */
  private reloadRoles(force: boolean) {
    const project = this.requireProject();
    const set = loadRoleSet(project);
    if (!set.roles.has("master")) throw new Error(noMasterMessage(set, project));
    const mcpBefore = JSON.stringify(this.mcp.list());
    this.roleSet = set;
    this.roles = set.roles;
    const summaries = this.roleSummaries(project);
    const errors = this.roleErrorList(project);
    const json = JSON.stringify([summaries, errors]);
    const changed = json !== this.rolesJson;
    this.rolesJson = json;
    if (force || changed) this.emit({ event: "roles.updated", roles: summaries, roleErrors: errors });
    if (JSON.stringify(this.mcp.list()) !== mcpBefore) this.mcpChanged();
    this.reloadWorkflows();
    this.refreshRoleStale();
  }

  /** Marks every open agent whose role on disk differs from the one its session was opened with (`agent.updated` goes out where that changed). */
  private refreshRoleStale() {
    for (const agent of this.agents.values()) {
      if (!agent.isOpen) continue;
      const role = this.roles.get(agent.info.role);
      if (!role) continue;
      try {
        const r = resolveTier(role, agent.info.tier ?? "normal", this.opts.modelOverride);
        agent.setRoleStale(roleSignature(role, r.model, r.effort) !== agent.roleSig);
      } catch {
        agent.setRoleStale(true); // the role no longer has the agent's tier
      }
    }
  }

  private roleScopeDir(scope: RoleScope): string {
    const dir = scope === "global" ? join(configRoot(), "roles") : join(this.requireProject(), ".metal", "roles");
    if (resolve(dir) === resolve(builtinRolesDir())) throw new Error("the built-in roles folder is never written to");
    return dir;
  }

  /** The file of a role in one scope: the file it was loaded from, or `<name>.md` when there is none. */
  private roleScopeFile(set: RoleSet, scope: RoleScope, name: string): string {
    const dir = this.roleScopeDir(scope);
    const loaded = set.byLayer[scope].get(name);
    return loaded ? guardRoleFile(dir, loaded.file) : roleFileIn(dir, name);
  }

  /** The user opens a role: the prompt of its file and the file's version. The roles are read again first. */
  roleReadRequest(name: string): { prompt: string; updatedAt: string } {
    try {
      this.reloadRoles(false);
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `roles not reloaded: ${(e as Error).message}` });
    }
    const role = this.roles.get(name);
    if (!role) throw new Error(`there is no role "${name}". Roles: ${[...this.roles.keys()].join(", ")}.`);
    const text = readFileSync(role.file, "utf8");
    const updatedAt = roleVersion(role.file);
    return { prompt: parseRole(text, role.file, role.source).prompt, updatedAt };
  }

  /**
   * The user saves a role file in one scope. The text is built from `input`, parsed like any role file and its
   * `can_spawn` checked against the roles as they will be; any problem is an error and nothing is written. With a
   * `baseUpdatedAt` the file must still have that version, otherwise the answer carries the version on disk.
   */
  roleWriteRequest(name: string, scope: RoleScope, input: RoleInput, baseUpdatedAt: string | null): { conflict: { updatedAt: string } | null } {
    checkRoleName(name);
    const set = loadRoleSet(this.requireProject());
    const file = this.roleScopeFile(set, scope, name);
    const text = roleFileText(name, input);
    let role: Role;
    try {
      role = parseRole(text, file, scope);
    } catch (e) {
      throw new Error(withoutFile((e as Error).message, file));
    }
    const unknown = role.canSpawn.find((t) => t !== name && !set.roles.has(t));
    if (unknown !== undefined) throw new Error(`can_spawn names an unknown role "${unknown}"`);
    const exists = existsSync(file);
    if (baseUpdatedAt === null) {
      if (exists) throw new Error(`${displayPath(file, this.project)} already exists: open the role to change it`);
    } else if (exists) {
      const updatedAt = roleVersion(file);
      if (updatedAt !== baseUpdatedAt) return { conflict: { updatedAt } };
    }
    const dir = this.roleScopeDir(scope);
    mkdirSync(dir, { recursive: true });
    guardRoleFile(dir, file); // the folder exists now: check again, so a symlink made meanwhile cannot lead out
    writeRoleFile(file, text);
    this.reloadRoles(true);
    return { conflict: null };
  }

  /** The user removes the role file of one scope; a lower layer's file, if any, is in effect again. */
  roleDeleteRequest(name: string, scope: RoleScope): Record<string, never> {
    checkRoleName(name);
    const set = loadRoleSet(this.requireProject());
    const file = this.roleScopeFile(set, scope, name);
    if (!existsSync(file)) throw new Error(`there is no ${scope} file for the role "${name}"`);
    const ceases = set.roles.has(name) && !(["builtin", "global", "project"] as const).some((s) => s !== scope && set.byLayer[s].has(name));
    if (ceases) {
      if (name === "master") throw new Error('the role "master" cannot be removed: no other file defines it');
      const users = [...set.roles.values()].filter((r) => r.name !== name && r.canSpawn.includes(name)).map((r) => r.title);
      if (users.length) throw new Error(`the role "${name}" would no longer exist, and ${users.join(", ")} may start it (can_spawn). Change that first.`);
      const open = [...this.agents.values()].filter((a) => !CLOSED.includes(a.info.status) && a.info.role === name).length;
      if (open) throw new Error(`the role "${name}" would no longer exist, and ${open === 1 ? "an open agent has" : `${open} open agents have`} it. Stop ${open === 1 ? "it" : "them"} first.`);
    }
    rmSync(file);
    this.reloadRoles(true);
    return {};
  }

  /** The user changed role files by hand: read them again. */
  rolesReloadRequest(): Record<string, never> {
    this.reloadRoles(true);
    return {};
  }

  // ---- workflows -----------------------------------------------------------

  /** Reads the library again and sends it when it differs from the one sent last (or always with `force`). */
  private reloadWorkflows(force = false): Workflow[] {
    if (!this.project) return [];
    let list: Workflow[];
    try {
      list = loadWorkflows(join(configRoot(), "workflows"), this.project, new Set(this.roles.keys()), this.liveReviews());
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `workflows not listed: ${(e as Error).message}` });
      return this.workflows;
    }
    const json = JSON.stringify(list);
    this.workflows = list;
    if (force || json !== this.workflowsJson) {
      this.workflowsJson = json;
      this.emit({ event: "workflows.updated", workflows: structuredClone(list) });
    }
    return list;
  }

  /**
   * The stored reviews that still match their file. A row whose file was changed by hand or removed
   * is dropped here: the user's edit makes the file theirs.
   */
  private liveReviews(): Map<string, ReviewRow> {
    const project = this.project;
    if (!this.store || !project) return new Map();
    const rows = this.store.loadWorkflowReviews();
    const stale = new Set(staleReviews(rows, (name) => readProjectWorkflow(project, name)));
    for (const name of stale) this.store.deleteWorkflowReview(name);
    return new Map(rows.filter((r) => !stale.has(r.name)).map((r) => [r.name, r]));
  }

  private workflowScopeDir(scope: WorkflowSource): string {
    return scope === "global" ? join(configRoot(), "workflows") : projectWorkflowsDir(this.requireProject());
  }

  /** The file `<name>.yaml` of a workflow folder, checked to be inside it. */
  private workflowScopeFile(scope: WorkflowSource, name: string): string {
    const dir = this.workflowScopeDir(scope);
    if (typeof name !== "string" || name === "" || name === "." || name === ".." || /[\\/\0]/.test(name)) throw new Error(`"${name}" is not a workflow name`);
    return guardRoleFile(dir, join(dir, `${name}.yaml`), "workflow");
  }

  /**
   * The user saves a workflow file in one scope. The text is built from `input`, parsed like any workflow file and the
   * library checked as it will be after the write; any problem is an error (the loader's one-line text) and nothing is
   * written. With a `baseUpdatedAt` the file must still have that version, otherwise the answer carries the version on disk.
   * A write by the user is not a reviewed change: it ends the review of the project file.
   */
  workflowWriteRequest(name: string, scope: WorkflowSource, input: WorkflowInput, baseUpdatedAt: string | null): { conflict: { updatedAt: string } | null } {
    const project = this.requireProject();
    const file = this.workflowScopeFile(scope, name);
    const exists = existsSync(file);
    const badName = !exists || !isReadableName(name) ? checkWorkflowName(name) : null; // an existing file keeps its name, if the loader reads it
    if (badName) throw new Error(badName);
    const roles = new Set(this.roles.keys());
    const steps = normalizeDefSteps(input.steps);
    const badSteps = checkSteps(steps, roles, false);
    if (badSteps) throw new Error(badSteps);
    let text = workflowFileText(input.description, steps);
    let parsed = parseWorkflow(text, roles);
    const same = (p: ReturnType<typeof parseWorkflow>) => p.ok && p.description === input.description.trim() && JSON.stringify(p.steps) === JSON.stringify(steps);
    if (!same(parsed)) {
      text = workflowFileText(input.description, steps, true); // a text that did not read back as written: quote them all
      parsed = parseWorkflow(text, roles);
    }
    if (!parsed.ok) throw new Error(parsed.error);
    if (!same(parsed)) throw new Error("the workflow could not be written so that it reads back the same");
    // The library as it will be: this file in its scope (and, for a global file that a project file hides, the hidden one in effect).
    const layers = readLayers(join(configRoot(), "workflows"), project, roles);
    layers[scope] = [...layers[scope].filter((w) => w.name !== name), { name, source: scope, description: parsed.description, steps: parsed.steps, error: null, review: null }];
    if (scope === "global") layers.project = layers.project.filter((w) => w.name !== name);
    const after = checkLibrary(mergeLayers(layers)).find((w) => w.name === name);
    if (after?.error) throw new Error(after.error);
    if (baseUpdatedAt === null) {
      if (exists) throw new Error(`${displayPath(file, project)} already exists: open the workflow to change it`);
    } else if (exists) {
      const updatedAt = roleVersion(file);
      if (updatedAt !== baseUpdatedAt) return { conflict: { updatedAt } };
    }
    const dir = this.workflowScopeDir(scope);
    mkdirSync(dir, { recursive: true });
    guardRoleFile(dir, file, "workflow"); // the folder exists now: check again, so a symlink made meanwhile cannot lead out
    writeRoleFile(file, text);
    if (scope === "project") this.store?.deleteWorkflowReview(name);
    this.reloadWorkflows(true);
    return { conflict: null };
  }

  /** The user removes the workflow file of one scope; a file of the other scope, if any, is in effect again. */
  workflowDeleteRequest(name: string, scope: WorkflowSource): Record<string, never> {
    this.requireProject();
    const file = this.workflowScopeFile(scope, name);
    if (!existsSync(file)) throw new Error(`there is no ${scope} file for the workflow "${name}"`);
    const library = this.reloadWorkflows();
    const other: WorkflowSource = scope === "global" ? "project" : "global";
    if (!existsSync(this.workflowScopeFile(other, name))) {
      const users = library.filter((w) => !w.error && w.name !== name && w.steps.some((s) => s.kind === "workflow" && s.workflow === name)).map((w) => w.name);
      if (users.length) throw new Error(`${name} is run by ${users.join(", ")}. Change that first.`);
    }
    rmSync(file);
    if (scope === "project") {
      if (this.store?.loadWorkflowReviews().some((r) => r.name === name)) {
        this.store.deleteWorkflowReview(name);
        for (const p of [...this.approvals.values()]) if (p.workflow === name) this.finishApproval(p, "cancel");
      }
    }
    this.reloadWorkflows(true);
    return {};
  }

  /** Watches the project's workflow folder, so a file made, changed or deleted by hand shows without a restart. */
  private watchWorkflows() {
    if (this.workflowsWatcher || !this.project) return;
    const root = projectWorkflowsDir(this.project);
    try {
      mkdirSync(root, { recursive: true });
      this.workflowsWatcher = watch(root, { recursive: true }, () => {
        if (this.workflowsDebounce) clearTimeout(this.workflowsDebounce);
        this.workflowsDebounce = setTimeout(() => {
          this.workflowsDebounce = null;
          if (!this.closed) this.reloadWorkflows();
        }, this.opts.watch?.notesDebounceMs ?? 300);
      });
      this.workflowsWatcher.on("error", (e) => this.emit({ event: "log", level: "warn", message: `workflow folder not watched any more: ${(e as Error).message}` }));
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `workflow folder not watched: ${(e as Error).message}` });
    }
  }

  private stopWatchingWorkflows() {
    if (this.workflowsDebounce) clearTimeout(this.workflowsDebounce);
    this.workflowsDebounce = null;
    try {
      this.workflowsWatcher?.close();
    } catch {
      // already closed
    }
    this.workflowsWatcher = null;
  }

  /** A valid workflow by name, from the library as it is on disk now. */
  private workflowNamed(name: string): Workflow {
    const list = this.reloadWorkflows();
    const w = list.find((x) => x.name === name.trim());
    if (!w) {
      const names = list.filter((x) => !x.error).map((x) => x.name);
      throw new Error(`there is no workflow named "${name}". Workflows: ${names.join(", ") || "none"}.`);
    }
    if (w.error) throw new Error(`workflow "${w.name}" is not valid: ${w.error}`);
    return w;
  }

  /** The user starts a run under the open Master; without one, an idle Master is created for it. */
  async workflowStartRequest(name: string, input: string): Promise<{ runId: string }> {
    this.requireProject();
    const workflow = this.workflowNamed(name);
    if (workflow.review) this.acceptReview(workflow.name); // Run is the user's approval
    const master = await this.masterForRun();
    const run = this.runs.start(workflow, input, { agentId: null, name: "You" }, master);
    return { runId: run.id };
  }

  /** The user approves or rejects a workflow an agent wrote. */
  workflowReviewRequest(name: string, approve: boolean): null {
    this.requireProject();
    this.reloadWorkflows(); // drops a row whose file was changed by hand
    const row = this.store!.loadWorkflowReviews().find((r) => r.name === name);
    if (!row) throw new Error(`workflow "${name}" is not waiting for your approval`);
    if (approve) {
      this.acceptReview(name);
      return null;
    }
    const file = join(projectWorkflowsDir(this.project!), `${name}.yaml`);
    if (row.isNew || row.previous === null) rmSync(file, { force: true });
    else writeFileSync(file, row.previous);
    this.store!.deleteWorkflowReview(name);
    for (const p of [...this.approvals.values()]) if (p.workflow === name) this.finishApproval(p, "cancel");
    this.reloadWorkflows(true);
    return null;
  }

  /** The user's approval of a workflow: its review ends and the approvals of agents that wait to run it are allowed. */
  private acceptReview(name: string) {
    this.store?.deleteWorkflowReview(name);
    this.reloadWorkflows(true);
    for (const p of [...this.approvals.values()]) if (p.workflow === name) this.finishApproval(p, "allow");
  }

  workflowStopRequest(runId: string): null {
    this.runs.stop(runId);
    return null;
  }

  async workflowPauseRequest(runId: string, stepId: string | null): Promise<null> {
    await this.runs.pause(runId, stepId);
    return null;
  }

  async workflowResumeRequest(runId: string, stepId: string | null): Promise<null> {
    await this.runs.resume(runId, stepId);
    return null;
  }

  workflowGateRequest(runId: string, stepId: string, approve: boolean, note: string | null | undefined): null {
    this.runs.gate(runId, stepId, approve, note);
    return null;
  }

  workflowEditRequest(runId: string, edit: WorkflowEdit): { stepId: string } {
    return { stepId: this.runs.edit(runId, edit) };
  }

  workflowsRefresh(): null {
    this.requireProject();
    this.reloadWorkflows();
    return null;
  }

  workflowList(_agent: AgentSession): string {
    this.reloadWorkflows();
    return workflowListText(this.workflows);
  }

  workflowRead(_agent: AgentSession, name: string): string {
    const project = this.requireProject();
    const n = name.trim();
    if (!isReadableName(n)) throw new Error(`"${name}" is not a workflow name`);
    const mine = readProjectWorkflow(project, n);
    if (mine !== null) return `Project workflow ${n} (.metal/workflows/${n}.yaml):\n\n${mine}`;
    try {
      const theirs = readFileSync(join(configRoot(), "workflows", `${n}.yaml`), "utf8");
      return `Global workflow ${n} (a project copy made with workflow_create overrides it):\n\n${theirs}`;
    } catch {
      const names = this.reloadWorkflows().map((w) => w.name);
      throw new Error(`there is no workflow named "${n}". Workflows: ${names.join(", ") || "none"}.`);
    }
  }

  workflowWrite(agent: AgentSession, mode: "create" | "update", name: string, yaml: string): string {
    const project = this.requireProject();
    const bad = checkWorkflowName(name);
    if (bad) throw new Error(bad);
    const library = this.reloadWorkflows(); // also drops the review of a file changed by hand
    const current = readProjectWorkflow(project, name);
    const global = library.find((w) => w.name === name && w.source === "global");
    const globalFile = existsSync(join(configRoot(), "workflows", `${name}.yaml`));
    if (mode === "create" && current !== null) throw new Error(`the project already has a workflow named "${name}". Use workflow_update to change it.`);
    if (mode === "update" && current === null) {
      if (global || globalFile) throw new Error(`"${name}" is a global workflow; workflow_create makes a project copy that overrides it.`);
      throw new Error(`there is no workflow named "${name}" to update. workflow_create makes a new one.`);
    }
    const parsed = parseWorkflow(yaml, new Set(this.roles.keys()));
    if (!parsed.ok) throw new Error(`the workflow is not valid, nothing was written: ${parsed.error}`);
    const text = yaml.endsWith("\n") ? yaml : `${yaml}\n`;
    const dir = projectWorkflowsDir(project);
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, `${name}.yaml`), text);
    const existing = this.store!.loadWorkflowReviews().find((r) => r.name === name);
    this.store!.saveWorkflowReview(nextReview(existing, { name, text, by: agent.info.name, agentId: agent.info.id, time: localTime(), current }));
    this.reloadWorkflows(true);
    this.logMessage(agent, { id: null, name: "Workflows" }, "artifact", `${agent.info.name} ${mode === "create" ? "created" : "changed"} workflow ${name}`);
    const n = parsed.steps.length;
    const overrides = mode === "create" && (global || globalFile) ? ` It overrides the global workflow named ${name}.` : "";
    return `Saved ${name} (${n} step${n === 1 ? "" : "s"}). The user must approve it before its first run; workflow_run will ask them.${overrides}`;
  }

  roleNames(): string[] {
    return [...this.roles.keys()];
  }

  /** workflow_run: a workflow an agent wrote is first shown to the user, who allows or denies the run. */
  async workflowRun(agent: AgentSession, name: string, input: string): Promise<string> {
    this.requireProject();
    const w = this.workflowNamed(name);
    if (!w.review) return this.workflowStart(agent, name, input);
    const summary = `Run workflow ${w.name}`;
    const reason = `${w.review.by} wrote this workflow and you have not approved it yet.`;
    const decision = await agent.awaitingApproval(summary, () => this.openApproval(agent, "workflow_run", { name: w.name, input }, summary, reason, "tool", w.name));
    const now = this.reloadWorkflows().find((x) => x.name === w.name && !x.error);
    if (decision === "deny") {
      if (!now?.review) throw new Error(`the user rejected workflow ${w.name}.`); // rejected on the Workflows screen meanwhile
      return `The user did not approve workflow ${w.name}.`;
    }
    if (!now) throw new Error(`workflow ${w.name} is gone or not valid any more.`);
    if (now.review) {
      if (now.review.time !== w.review.time) throw new Error(`workflow ${w.name} was changed while you waited for the user. Call workflow_run again.`);
      this.acceptReview(w.name);
    }
    return this.workflowStart(agent, name, input);
  }

  /** Starts a run under `agent` and returns the line for the tool result; the report reaches the agent as a message when the run ends. */
  workflowStart(agent: AgentSession, name: string, input: string): string {
    this.requireProject();
    const { id } = this.runs.start(this.workflowNamed(name), input, { agentId: agent.info.id, name: agent.info.name }, agent);
    return `Workflow run ${id} started. Its status and each step's result will reach you as a message when it ends.`;
  }

  /**
   * A long result for the Master (it keeps a small context) is saved whole as a report artifact and the message carries its opening part
   * and the artifact's name. Other agents get the full text. When the artifact cannot be written the message carries the first
   * MASTER_FALLBACK_CHARS characters and the reason. `writer` is who the artifact is recorded as written by.
   */
  private cutForMaster(parent: AgentSession, writer: AgentSession, text: string, name: string, tail = ""): string {
    if (!parent.isPersistent || text.length <= MASTER_RESULT_LIMIT) return text + tail;
    try {
      this.artifactPut(writer, name, text, "report");
    } catch (e) {
      const why = (e as Error).message;
      const shown = text.slice(0, MASTER_FALLBACK_CHARS);
      return (text.length > MASTER_FALLBACK_CHARS ? `${shown}\n\n[Could not save the full text as an artifact (${why}); this is the first ${MASTER_FALLBACK_CHARS.toLocaleString("en-US")} of ${text.length.toLocaleString("en-US")} characters.]` : `${shown}\n\n[Could not save the full text as an artifact: ${why}.]`) + tail;
    }
    let head = text.slice(0, MASTER_RESULT_HEAD);
    const lineEnd = head.lastIndexOf("\n");
    if (lineEnd > 0 && text[MASTER_RESULT_HEAD] !== "\n") head = head.slice(0, lineEnd);
    // The worktree paragraph is at the end of the text: a cut must not lose it. Nor the `tail` (the "is closed" line), which is not part of the text.
    const note = writer !== parent && writer.closingNote && !head.includes(writer.closingNote) ? `\n\n${writer.closingNote}` : "";
    return `${head.trimEnd()}\n\n[Cut. ${text.length.toLocaleString("en-US")} characters in all; the full text is artifact ${name} (artifact_get).]${note}${tail}`;
  }

  /** The report of a run that `agent` started: a message to it, which wakes it when it is idle. Nothing for an agent that has ended. */
  private deliverReport(agent: AgentSession, runId: string, report: string) {
    if (!agent.isOpen && !agent.isInterrupted) return;
    try {
      agent.receive(`Workflow run ${runId} ended`, this.cutForMaster(agent, agent, report, `results/run-${runId}.md`), "Metal");
    } catch {
      // the agent ended meanwhile
    }
  }

  reportItems(agent: AgentSession, items: string[]): string {
    return this.runs.reportItems(agent, items);
  }

  workflowStatus(_agent: AgentSession, runId: string): string {
    return this.runs.statusText(runId);
  }

  /** One line for the first message when valid workflows exist and the role can list them. */
  private addWorkflowsToStart(agent: AgentSession) {
    if (!(agent.role.metalTools as string[]).includes("workflow_list")) return;
    const n = this.workflows.filter((w) => !w.error).length;
    if (n > 0) agent.addStartNote(n === 1 ? "1 workflow exists; workflow_list shows it." : `${n} workflows exist; workflow_list shows them.`);
  }

  // ---- tasks ---------------------------------------------------------------

  /** An owner named by a tool call: an agent id of this run, "me" (the caller) or, where allowed, "none". */
  private person(id: string, caller: AgentSession, allowNone: boolean): Person | null {
    const v = id.trim();
    if (v.toLowerCase() === "me") return { id: caller.info.id, name: caller.info.name };
    if (allowNone && v.toLowerCase() === "none") return null;
    const a = this.agents.get(v);
    if (!a) throw new Error(`there is no agent "${v}" in this run. Use an agent id such as a7.4, "me"${allowNone ? ' or "none"' : ""}.`);
    return { id: a.info.id, name: a.info.name };
  }

  private saveTask(task: Task) {
    this.store?.saveTask(this.board!.stored(task.id));
    this.emit({ event: "task.updated", task });
  }

  taskCreate(agent: AgentSession, input: { title: string; detail?: string; owner?: string; needs?: number[]; files?: string[]; tier?: Tier; needs_design?: boolean }): string {
    if (!this.board) throw new Error("open a project first");
    const owner = input.owner ? this.person(input.owner, agent, false) : null;
    const task = this.board.create({ title: input.title, detail: input.detail, owner, createdBy: agent.info.name, needs: input.needs, files: input.files, tier: input.tier, needsDesign: input.needs_design });
    this.saveTask(task);
    return `Created task #${task.id}.`;
  }

  taskUpdate(agent: AgentSession, input: { id: number; status?: TaskStatus; note?: string; owner?: string; title?: string; detail?: string; needs?: number[]; files?: string[]; tier?: Tier; needs_design?: boolean }): string {
    if (!this.board) throw new Error("open a project first");
    const task = this.board.update(
      input.id,
      { status: input.status, note: input.note, title: input.title, detail: input.detail, needs: input.needs, files: input.files, tier: input.tier, needsDesign: input.needs_design, owner: input.owner === undefined ? undefined : this.person(input.owner, agent, true) },
      { id: agent.info.id, name: agent.info.name },
    );
    this.saveTask(task);
    return `Task #${task.id} is ${task.status}${task.owner ? `, owner ${task.owner}` : ""}.`;
  }

  /** `spawn_agent` task_id: the needs of the task are done and its files do not overlap a running task's. Returns `message` with the "Files you own" line. */
  private checkNeedsAndFiles(id: number, message: string): string {
    const board = this.board!;
    const unmet = board.unmetNeeds(id);
    if (unmet.length) throw new Error(`task #${id} waits for ${unmet.map((t) => `#${t.id} (${t.status})`).join(", ")}; start it when they are done`);
    const files = board.get(id)?.files ?? [];
    if (!files.length) return message;
    const running = new Set<number>(this.linkingTasks);
    for (const a of this.agents.values()) if ((a.isOpen || a.isInterrupted) && typeof a.info.taskId === "number") running.add(a.info.taskId);
    running.delete(id);
    for (const other of [...running].sort((a, b) => a - b)) {
      const shared = filesOverlap(files, board.get(other)?.files ?? []);
      if (shared.length) throw new Error(`task #${id} shares files with running task #${other}: ${shared.join(", ")}; add #${other} to its needs or split the files differently`);
    }
    return `${message}\n\nFiles you own: ${files.join(", ")}`;
  }

  /** "\n\nNow free: #4 Title, ..." when `child` finished its task and that frees todo tasks; else "". Runs after `linkTask("closed")`. */
  private nowFree(child: AgentSession): string {
    const id = child.info.taskId;
    if (typeof id !== "number" || !this.board || this.board.get(id)?.status !== "done") return "";
    const freed = this.board.freedBy(id);
    return freed.length ? `\n\nNow free: ${freed.map((t) => `#${t.id} ${t.title}`).join(", ")}` : "";
  }

  /** A role that waits for design cannot start for a task whose mockups are not approved, nor without a task while one waits. */
  private checkDesignGate(role: Role, taskId: number | undefined) {
    if (!this.board) return;
    const rows = this.store?.allScreenshots() ?? [];
    if (taskId !== undefined) {
      const t = this.board.get(taskId);
      if (t?.design === "required") {
        throw new Error(`task #${taskId} waits for design approval (${designMissing(t, rows)}); it starts when the user approves the mockups on the Designs page`);
      }
      return;
    }
    const waiting = this.board.list().filter((t) => t.design === "required");
    if (waiting.length) {
      throw new Error(`pass task_id: tasks ${waiting.map((t) => `#${t.id}`).join(", ")} wait for design approval, and a ${role.title} without a task cannot be checked against them`);
    }
  }

  /** Sends the tasks that need design to the app again: a mockup was submitted, reviewed or removed. */
  private emitDesignTasks() {
    if (!this.board) return;
    for (const t of this.board.list()) if (t.needsDesign) this.emit({ event: "task.updated", task: t });
  }

  /** `design.skip`: the user releases the gate of a task without approving its mockups. */
  designSkipRequest(taskId: number): Record<string, never> {
    if (!this.board || !this.store) throw new Error("open a project first");
    if (!this.board.has(taskId)) throw new Error(`there is no task #${taskId}`);
    const store = this.store;
    const task = this.board.skipDesign(taskId);
    this.store.saveTask(this.board.stored(taskId));
    const owners = new Set<string>();
    const now = Date.now();
    for (const r of store.allScreenshots()) {
      if (r.kind !== "mockup" || r.status !== "pending" || !r.taskIds.includes(taskId)) continue;
      const open = r.taskIds.filter((id) => this.board!.stored(id)?.task.needsDesign && !this.board!.stored(id)?.designSkipped);
      if (open.length) continue;
      r.status = "skipped";
      r.decidedAt = now;
      store.saveScreenshot(r);
      owners.add(r.agentId);
    }
    const text = `The user skipped the design for task #${taskId}. Stop and report.`;
    for (const agentId of owners) {
      if (this.agentMockups(agentId).some((r) => r.status === "pending")) continue;
      if (this.mockupWaits.has(agentId)) {
        this.releaseMockupWaits([agentId], text);
        continue;
      }
      const owner = this.agents.get(agentId);
      try {
        if (owner?.isOpen) {
          owner.receive("Design skipped", text, "user");
          this.resumeForMessage(owner);
        }
      } catch {
        // the agent ended meanwhile
      }
    }
    this.logTask(`Skipped the design of task #${taskId}: ${task.title}`);
    this.saveTask(task);
    this.emitScreenshots();
    this.emitDesignTasks();
    return {};
  }

  /** `spawn_agent` task_id: the task exists and no other open agent works on it. */
  private checkTaskLink(id: number) {
    if (!this.board) throw new Error("open a project first");
    if (!this.board.get(id)) throw new Error(`task_id: there is no task #${id}. task_list shows the tasks on the board.`);
    const other = [...this.agents.values()].find((a) => (a.isOpen || a.isInterrupted) && a.info.taskId === id);
    if (other || this.linkingTasks.has(id)) throw new Error(`task_id: task #${id} is already linked to ${other?.info.name ?? "an agent that is being started"}.`);
  }

  /**
   * Keeps the status of the task an agent was started for (`AgentInfo.taskId`): `doing` with the agent as owner when it starts,
   * `done` when it reported, `blocked` with a note when it ended any other way. The task is left alone when it is gone, when
   * it names another owner (or, after the start, a status other than `doing`: somebody moved it by hand). An agent saved
   * as interrupted when the app closes never reaches `closed`, so its task stays as it is.
   */
  private linkTask(agent: AgentSession, event: "start" | "closed", result = "", blockedNote?: string) {
    const id = agent.info.taskId;
    if (typeof id !== "number" || !this.board || this.closed) return;
    const t = this.board.has(id) ? this.board.stored(id).task : undefined;
    if (!t) return;
    const me: Person = { id: agent.info.id, name: agent.info.name };
    let patch: { status: TaskStatus; note?: string };
    if (event === "start") {
      // An earlier agent linked to this task that has ended (a retry after "blocked") hands the task over; any other owner keeps it.
      const prev = t.ownerId !== null && t.ownerId !== me.id ? this.agents.get(t.ownerId) : undefined;
      const handedOver = prev !== undefined && prev.info.taskId === id && !prev.isOpen && !prev.isInterrupted;
      if ((t.ownerId !== null && t.ownerId !== me.id && !handedOver) || t.status === "done" || (t.status === "doing" && t.ownerId === me.id)) return;
      patch = { status: "doing" };
    } else {
      if (t.ownerId !== me.id || t.status !== "doing") return;
      const ending = agent.info.ending ?? null;
      if (ending === "reported" && blockedNote !== undefined) patch = { status: "blocked", note: blockedNote };
      else if (ending === "reported") patch = { status: "done" };
      else if (ending === null) return;
      else {
        const what = { unreported: "ended without a report", failed: "failed", stopped: "was stopped" }[ending];
        patch = { status: "blocked", note: `${agent.info.name} ${what}: ${result.replace(/\s+/g, " ").trim().slice(0, 200)}` };
      }
    }
    this.saveTask(this.board.update(id, { ...patch, owner: me }, me));
  }

  /** A finished agent is reopened (message_agent): its task goes back to `doing`, if it still names the agent as owner. */
  taskReopened(agent: AgentSession) {
    const id = agent.info.taskId;
    if (typeof id !== "number" || !this.board || !this.board.has(id)) return;
    const t = this.board.stored(id).task;
    if (t.ownerId !== agent.info.id || t.status === "doing") return;
    const me: Person = { id: agent.info.id, name: agent.info.name };
    this.saveTask(this.board.update(id, { status: "doing", owner: me }, me));
  }

  /** The user adds a task. */
  taskCreateRequest(title: string, detail: string, extra: { needs?: number[]; files?: string[]; tier?: Tier | null } = {}): { id: number } {
    if (!this.board) throw new Error("open a project first");
    const task = this.board.create({ title, detail, createdBy: YOU.name, needs: extra.needs, files: extra.files, tier: extra.tier });
    this.saveTask(task);
    this.logTask(`Added task #${task.id}: ${task.title}`);
    return { id: task.id };
  }

  /** The user changes a task, whoever owns it. A null field stays as it is; the owner is never changed. */
  taskUpdateRequest(id: number, patch: { title: string | null; detail: string | null; status: TaskStatus | null; note: string | null; needs?: number[] | null; files?: string[] | null; tier?: Tier | null }): Record<string, never> {
    if (!this.board) throw new Error("open a project first");
    const task = this.board.update(
      id,
      {
        title: patch.title ?? undefined,
        detail: patch.detail ?? undefined,
        status: patch.status ?? undefined,
        note: patch.note ?? undefined,
        needs: patch.needs ?? undefined,
        files: patch.files ?? undefined,
        tier: patch.tier ?? undefined,
        keepOwner: true,
      },
      YOU,
    );
    this.saveTask(task);
    this.logTask(`Changed task #${task.id}: ${task.title}`);
    return {};
  }

  /** The user removes a task. */
  taskDeleteRequest(id: number): Record<string, never> {
    if (!this.board) throw new Error("open a project first");
    const task = this.board.get(id);
    if (!task) throw new Error(`there is no task ${id}`);
    this.board.delete(id);
    this.store?.deleteTask(id);
    this.emit({ event: "tasks.removed", ids: [id] });
    this.logTask(`Removed task #${id}: ${task.title}`);
    return {};
  }

  /** The user removes every task that is done. */
  tasksClearDoneRequest(): { removed: number } {
    if (!this.board) throw new Error("open a project first");
    const ids = this.board.clearDone();
    for (const id of ids) this.store?.deleteTask(id);
    if (ids.length) {
      this.emit({ event: "tasks.removed", ids });
      this.logTask(`Removed ${ids.length} done task${ids.length === 1 ? "" : "s"}`);
    }
    return { removed: ids.length };
  }

  private logTask(text: string) {
    this.logMessage(null, { id: null, name: "Tasks" }, "memory", text);
  }

  taskList(_agent: AgentSession, status: TaskStatus | undefined): string {
    const linked = new Map<number, string>();
    for (const a of this.agents.values()) if ((a.isOpen || a.isInterrupted) && typeof a.info.taskId === "number") linked.set(a.info.taskId, a.info.name);
    return formatTasks(this.board?.list(status) ?? [], linked);
  }

  // ---- usage and lines -----------------------------------------------------

  /** The global ledger, opened when first needed. A failure to open it is a warning (once a minute); nothing waits for it. */
  private ledger(): Ledger | null {
    if (this.ledgerHandle) return this.ledgerHandle;
    if (this.closed || Date.now() < this.ledgerRetryAt) return null;
    try {
      this.ledgerHandle = new Ledger();
      if (this.project) this.ledgerHandle.closeOpenPauses(this.project, Date.now()); // a sidecar that died left its pauses open
    } catch (e) {
      this.ledgerRetryAt = Date.now() + 60_000;
      this.emit({ event: "log", level: "warn", message: `usage ledger not opened: ${(e as Error).message}` });
    }
    return this.ledgerHandle;
  }

  private withLedger(what: string, f: (l: Ledger) => void) {
    try {
      const l = this.ledger();
      if (l) f(l);
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `${what} not written to the usage ledger: ${(e as Error).message}` });
    }
  }

  private workflowName(runId: string): string | null {
    const known = this.workflowNames.get(runId);
    if (known) return known;
    const name = this.store?.loadWorkflowRun(runId)?.run.name ?? null;
    if (name) this.workflowNames.set(runId, name);
    return name;
  }

  /** The live lines figures, kept for a second so the figures of many workflow runs are made from one. */
  private linesLive() {
    if (!this.lines) return null;
    const now = Date.now();
    if (!this.linesCache || now - this.linesCache.at > 1000) this.linesCache = { at: now, value: this.lines.live() };
    return this.linesCache.value;
  }

  private startUsage(dir: string) {
    if (this.usage || !this.store) return;
    const store = this.store;
    const log = (level: "info" | "warn" | "error", message: string) => this.emit({ event: "log", level, message });
    this.lines = new LinesTracker({
      db: store.database,
      project: dir,
      get runId() {
        return store.runId;
      },
      emit: (event) => this.emit(event),
      log,
      ledger: () => this.ledger(),
      syncNow: () => this.usage?.syncNow(),
      wrote: () => this.usage?.scheduleSync(),
      roleOf: (id) => this.agents.get(id)?.info.role ?? "",
      roleTitle: (role) => this.roles.get(role)?.title ?? null,
      throttleMs: this.opts.throttle?.linesMs,
    });
    // Stored figures that counted a pull request the agent had reset onto (see `repair`): put right in the background.
    void this.lines.repair(store.loadWorktrees());
    this.usage = new UsageTracker({
      db: store.database,
      project: dir,
      get runId() {
        return store.runId;
      },
      get runNumber() {
        return store.runNumber;
      },
      prices: this.prices,
      emit: (event) => this.emit(event),
      log,
      ledger: () => this.ledger(),
      workflowName: (id) => this.workflowName(id),
      workflowLines: (runId) => {
        const live = this.linesLive();
        if (!live) return null;
        const ids = new Set([...this.agents.values()].filter((a) => a.info.workflowRun === runId).map((a) => a.info.id));
        const hits = live.agents.filter((a) => ids.has(a.agentId));
        if (hits.length === 0) return null;
        const sources = new Set(hits.map((h) => h.figure.source));
        return {
          added: hits.reduce((n, h) => n + h.figure.added, 0),
          removed: hits.reduce((n, h) => n + h.figure.removed, 0),
          files: hits.reduce((n, h) => n + h.figure.files, 0),
          commits: hits.reduce((n, h) => n + h.figure.commits, 0),
          source: sources.size > 1 ? "mixed" : hits[0]!.figure.source,
        };
      },
      sessionUsage: (account) => {
        const w = this.accountState.get(account)?.usage.find((u) => u.kind === "session");
        return w ? { percent: w.percent, resetsAt: w.resetsAt } : null;
      },
      throttleMs: this.opts.throttle?.usageMs,
      syncMs: this.opts.throttle?.syncMs,
    });
    this.reports = new UsageReports({
      db: store.database,
      project: dir,
      get runId() {
        return store.runId;
      },
      prices: this.prices,
      ledger: () => this.ledger(),
      syncNow: () => this.usage?.syncNow(),
      localRuns: () => store.allRuns(),
      pauseAtPercent: () => this.limits.pauseAtPercent,
      roleTitle: (role) => this.roles.get(role)?.title ?? null,
      accountNames: () => [...this.accounts.keys()],
      log,
    });
    // A sidecar that died left its pauses open in the ledger; they end now, before this one writes any.
    if (existsSync(ledgerPath())) this.ledger();
  }

  usageReportRequest(params: UsageReportParams): UsageReport {
    this.requireProject();
    return this.reports!.report(params);
  }

  usageExportRequest(params: UsageExportParams): { path: string; rows: number; bytes: number } {
    this.requireProject();
    return this.reports!.export(params);
  }

  usagePricesRequest(): UsagePrices {
    this.requireProject();
    return this.reports!.prices();
  }

  async linesReportRequest(params: LinesReportParams): Promise<LinesReport> {
    this.requireProject();
    return this.lines!.report(params);
  }

  // ---- search and status ---------------------------------------------------

  /** `search.query`: stored text for the palette. Never blocks the message loop (see search.ts). */
  async searchRequest(params: SearchParams): Promise<SearchResult> {
    this.requireProject();
    const store = this.store;
    if (!store) throw new Error("open a project first");
    this.storedNames = null;
    this.searcher ??= new Searcher({
      events: () => this.store?.iterateEvents() ?? [],
      messages: () => this.store?.iterateMessages() ?? [],
      earlierMessages: () => this.earlierMessageCount,
      droppedEarlierMessages: () => this.droppedEarlier,
      agentName: (id) => this.agents.get(id)?.info.name ?? (this.storedNames ??= this.store?.agentNames() ?? new Map()).get(id) ?? null,
      notes: () => (this.project ? this.notes() : []),
      readNote: (n) => readNote(this.project!, n.scope, n.role, n.path),
      artifacts: () => (this.project ? this.artifacts() : []),
      readArtifact: (a) => readArtifactText(this.project!, a.name),
    });
    return this.searcher.query(params);
  }

  /** What `status.json` shows, from the live state. `run` is null until an agent exists in this run (or one of an earlier run is open again). */
  private statusData(): StatusData {
    const agents = [...this.agents.values()];
    const runId = this.store?.runId ?? "";
    const open = agents.filter((a) => a.isOpen);
    const mine = agents.filter((a) => a.info.run === runId);
    const summary = this.gitService?.summary() ?? null;
    let run: StatusData["run"] = null;
    if (this.store && (mine.length > 0 || open.length > 0)) {
      const waiting =
        this.approvals.size + this.router.all().filter((q) => q.status === "pending" && q.targetId === USER.id).length + this.holds.length + this.store.openGateCount();
      const started = mine.map((a) => a.info.createdAt).filter((t): t is string => !!t).sort()[0] ?? null;
      run = {
        id: runId,
        number: this.store.runNumber,
        startedAt: started ?? this.runStartedAt(),
        openAgents: open.length,
        runningAgents: open.filter((a) => a.info.status === "running" || a.info.status === "starting").length,
        waiting,
        pausedAccounts: [...this.accountState.values()].filter((a) => a.paused).map((a) => a.name),
      };
    }
    return { run, branch: summary?.branch ?? null, ahead: summary?.ahead ?? 0 };
  }

  private runStartedAt(): string | null {
    const row = this.store?.runRow(this.store.runId);
    const at = row ? new Date(row.startedAt) : null;
    return at && !Number.isNaN(at.getTime()) ? localTime(at) : null;
  }

  // ---- worktrees -----------------------------------------------------------

  /** Open agents whose folder is the target: null is the shared project folder, else the worktree of that branch. */
  private workingAgents(branch: string | null): { agentId: string; name: string }[] {
    const out: { agentId: string; name: string }[] = [];
    for (const a of this.agents.values()) {
      const here = branch === null ? a.isOpen && a.info.branch === null : (a.isOpen || a.isInterrupted) && a.info.branch === branch;
      if (here) out.push({ agentId: a.info.id, name: a.info.name });
    }
    return out;
  }

  /** The git requests of the Code area (part 3). */
  git(): GitTools {
    this.requireProject();
    if (!this.gitTools) throw new Error("open a project first");
    return this.gitTools;
  }

  private branchInUse(branch: string): boolean {
    for (const a of this.agents.values()) if ((a.isOpen || a.isInterrupted) && a.info.branch === branch) return true;
    for (const a of this.reopening.keys()) if (a.info.branch === branch) return true; // an ended agent that is being reopened: its worktree must stay
    return false;
  }

  /** `in_worktree_of: "feature"`: the caller's own feature worktree, made (or made again) when needed. */
  private async featureWorkplace(caller: AgentSession, pins: string[]): Promise<{ cwd: string; branch: string; note?: string }> {
    if (caller.role.integration !== "feature") throw new Error(`in_worktree_of "feature" works only for a role with a feature branch`);
    const wt = this.worktrees;
    if (!wt || !this.project || !(await hasCommit(this.project))) throw new Error(`in_worktree_of "feature": this project is not a git repository with a commit, so there is no feature branch`);
    const had = wt.featureOf(caller.info.id);
    if (!had || had.removedAt != null) {
      if (this.checkDisk()?.low) throw new Error(`in_worktree_of "feature": not enough free disk space to make the feature folder (${sizeText(this.disk!.freeBytes)} free)`);
    }
    let row;
    try {
      row = await wt.createFeature({ id: caller.info.id, name: caller.info.name }, { pin: true });
    } catch (e) {
      throw new Error(`in_worktree_of "feature": the feature branch could not be made: ${(e as Error).message}`);
    }
    pins.push(row.branch);
    let setup: string | null = null;
    if (!had || had.removedAt != null) {
      if (had) this.lines?.reopened(row.branch);
      setup = await this.runSetup(row, null);
    }
    void this.refreshWorktrees();
    return { cwd: row.path, branch: row.branch, ...(setup ? { note: setup } : {}) };
  }

  /** The folder and branch of an agent's worktree, for a spawn with in_worktree_of. Throws a message for the spawner. */
  private async workplaceOf(agentId: string, pins: string[]): Promise<{ cwd: string; branch: string; note?: string }> {
    const target = this.agents.get(agentId.trim());
    if (!target) throw new Error(`in_worktree_of: there is no agent "${agentId}" in this run`);
    const row = target.info.branch ? this.worktrees?.get(target.info.branch) : undefined;
    if (!target.info.branch) throw new Error(`in_worktree_of: ${target.info.name} does not work in a worktree of its own`);
    if (!row) throw new Error(`in_worktree_of: the worktree of ${target.info.name} (${target.info.branch}) has been removed`);
    if (row.removedAt != null && this.worktrees) {
      // Its folder was removed to save disk, with the branch kept: it is made again for the new agent.
      if (this.checkDisk()?.low) throw new Error(`in_worktree_of: the worktree of ${target.info.name} was removed to save disk space and there is not enough free space to make it again (${sizeText(this.disk!.freeBytes)} free)`);
      const wt = this.worktrees;
      try {
        const made = await wt.restore(row.branch, { path: row.path, agentId: row.agentId, agent: row.agent, run: row.runId }, { pin: true });
        pins.push(row.branch);
        this.lines?.reopened(row.branch);
        const setup = made.restored ? await this.runSetup(made, null) : null;
        void this.refreshWorktrees();
        return { cwd: made.path, branch: made.branch, ...(setup ? { note: setup } : {}) };
      } catch (e) {
        throw new Error(`in_worktree_of: the worktree of ${target.info.name} (${row.branch}) was removed to save disk space and could not be made again: ${(e as Error).message}`);
      }
    }
    if (!existsSync(row.path)) throw new Error(`in_worktree_of: the worktree of ${target.info.name} (${row.branch}) has been removed`);
    return { cwd: row.path, branch: row.branch };
  }

  /**
   * Runs the project's setup command in a new or restored worktree and returns the line the agent gets about it (null: no command). Never
   * throws, and a failed or timed out command does not block anything. Runs outside the git queue. The top-level untracked paths it creates are
   * stored on the worktree's row: they never make it dirty and do not count as lines.
   */
  private async runSetup(row: { branch: string; path: string; agent: string }, agent: AgentSession | null): Promise<string | null> {
    const project = this.project;
    if (!project || this.closed) return null;
    const command = readSetupCommand(project);
    if (command === null) return null;
    if (!setupApproved(project, command, this.opts.setup?.configRoot)) {
      this.emitSetupState();
      return setupLine(command, "approved-missing");
    }
    agent?.preparing("running the worktree setup");
    this.emit({ event: "log", level: "info", message: `worktree setup for ${row.branch}: running ${command}` });
    const before = await untrackedTop(row.path);
    const ran = await runSetupCommand({ command, project, worktree: row.path, timeoutMs: this.opts.setup?.timeoutMs });
    const after = await untrackedTop(row.path);
    this.worktrees?.addSetupPaths(row.branch, [...after].filter((p) => !before.has(p)));
    const result: SetupResult = { branch: row.branch, agent: row.agent, ok: ran.ok, timedOut: ran.timedOut, exitCode: ran.exitCode, output: ran.output, seconds: ran.seconds, at: localTime() };
    this.setupResult = result;
    this.emitSetupState();
    if (!ran.ok) this.emit({ event: "log", level: "warn", message: `worktree setup for ${row.branch} ${ran.timedOut ? "timed out" : `failed (exit ${ran.exitCode})`}` });
    return setupLine(command, result);
  }

  /** Starts an agent. One whose role wants a worktree gets it first. */
  private launch(agent: AgentSession, text: string | null, from: string) {
    if (agent.isPaused) {
      this.parked.set(agent, { kind: "start", text, from });
      return;
    }
    if (agent.role.isolation !== "worktree" || agent.info.branch) {
      this.startNow(agent, text, from);
      return;
    }
    agent.preparing("preparing its worktree");
    this.prepareWorktree(agent)
      .then(() => {
        if (agent.isOpen) this.startNow(agent, text, from);
        else void this.worktreeClosed(agent); // stopped while it was being prepared
      })
      .catch((e) => {
        this.emit({ event: "log", level: "error", message: `could not start ${agent.info.name}: ${(e as Error).message}` });
        agent.stop(`could not start: ${(e as Error).message}`);
      });
  }

  private startNow(agent: AgentSession, text: string | null, from: string) {
    if (agent.isPaused) {
      this.parked.set(agent, { kind: "start", text, from }); // paused while it was being made ready
      return;
    }
    this.addMemoryToStart(agent);
    this.addArtifactsToStart(agent);
    this.addWorkflowsToStart(agent);
    this.linkTask(agent, "start");
    agent.start(text, from);
  }

  private async prepareWorktree(agent: AgentSession) {
    const project = this.project!;
    if (!this.worktrees || !(await hasCommit(project))) {
      this.emit({ event: "log", level: "warn", message: `${agent.info.name} works in the project folder: it is not a git repository with a commit, so there is no worktree.` });
      agent.addStartNote("Note: this project is not a git repository with at least one commit, so you work directly in the shared project folder, not on a branch of your own. Do not run git commands that change the repository.");
      return;
    }
    // Checked again right before the folder is made. The start waits for space in the queue; this only catches a disk that filled up in between.
    if (this.checkDisk()?.low) throw new Error(`low disk space (${sizeText(this.disk!.freeBytes)} free)`);
    let made: string | null = null;
    let featurePin: string | null = null;
    try {
      let from: string | undefined;
      const spawner = agent.parent;
      if (spawner && spawner.role.integration === "feature") {
        try {
          from = (await this.worktrees.createFeature({ id: spawner.info.id, name: spawner.info.name }, { pin: true })).branch;
          featurePin = from;
        } catch (e) {
          this.emit({ event: "log", level: "warn", message: `no feature branch for ${spawner.info.name}: ${(e as Error).message}` });
          agent.addStartNote(`Note: the feature branch of ${spawner.info.name} could not be made (${(e as Error).message.split("\n")[0]}), so your worktree is cut from the project branch and is not merged into a feature branch.`);
        }
      }
      const row = await this.worktrees.create(agent.role.name, { id: agent.info.id, name: agent.info.name }, { pin: true, ...(from ? { from } : {}) });
      made = row.branch;
      agent.setWorkplace(row.path, row.branch);
      const setup = await this.runSetup(row, agent);
      if (setup) agent.addStartNote(setup);
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `no worktree for ${agent.info.name}: ${(e as Error).message}` });
      agent.addStartNote(`Note: a worktree of your own could not be made (${(e as Error).message.split("\n")[0]}), so you work directly in the shared project folder. Do not run git commands that change the repository.`);
      return;
    } finally {
      if (made) this.worktrees.unpin(made);
      if (featurePin) this.worktrees.unpin(featurePin);
    }
    await this.refreshWorktrees();
  }

  /**
   * An agent that works in a worktree has closed. What the spawner waits for is its result, so this never holds that back for long:
   * an agent that shares another's worktree (in_worktree_of) has nothing to wait for, the cleanup runs on its own; the owner's
   * closing note ("branch X, N commits ahead ...") is waited for CLOSE_NOTE_MS, then the result goes without it. The clean-up
   * goes on in the background either way.
   */
  private worktreeClosing(agent: AgentSession): Promise<string> | void {
    const wt = this.worktrees;
    const branch = agent.info.branch;
    const row = wt && branch ? wt.get(branch) : undefined;
    if (!wt || !branch || !row) return;
    if (row.removedAt == null && !existsSync(row.path)) {
      // The folder is gone already: there is nothing to clean up or to wait for; the next reconcile marks the row.
      void this.refreshWorktrees();
      if (row.agentId !== agent.info.id) return;
      return Promise.resolve(`Worktree: the folder of branch ${branch} is gone; the branch is kept.`);
    }
    const closing = this.worktreeClosed(agent);
    if (row.agentId !== agent.info.id) {
      closing.catch(() => {}); // a sharer: no note, nothing to wait for
      return;
    }
    const limit = this.opts.worktrees?.closeNoteMs ?? CLOSE_NOTE_MS;
    return new Promise<string>((resolve) => {
      const timer = setTimeout(() => {
        this.emit({ event: "log", level: "warn", message: `${agent.info.name}: its worktree ${branch} took longer than ${Math.round(limit / 1000)} s to close; the result goes without the note about it` });
        resolve("");
      }, limit);
      timer.unref?.();
      closing.then(
        (note) => {
          clearTimeout(timer);
          resolve(note);
        },
        () => {
          clearTimeout(timer);
          resolve("");
        },
      );
    });
  }

  /** The clean-up of a closed agent's worktree, and the note about it for the owner's result. Never waits for the list of worktrees. */
  private async worktreeClosed(agent: AgentSession): Promise<string> {
    const wt = this.worktrees;
    const branch = agent.info.branch;
    if (!wt || !branch) return "";
    const row = wt.get(branch);
    if (!row) return "";
    if (row.kind === "feature") return ""; // the Leader's feature worktree: whoever worked in it, it stays until the user merges or removes it
    const owner = row.agentId === agent.info.id;
    let note = "";
    try {
      const result = await wt.cleanup(branch, { first: true });
      if (result === "deleted") this.markWorktreeEnd(branch, "empty"); // the session is fine and nothing was lost: a reopen makes a fresh worktree
      if (result === null) wt.invalidateSize(branch); // it stays: its size is measured again now that its agent is gone
      if (owner) {
        if (result === "deleted") note = `Worktree: branch ${branch} had no commits and no changes, so it was removed.`;
        else if (result === "removed") {
          const i = await wt.inspect(branch);
          note = `Worktree: branch ${branch}, ${i.ahead} commit${i.ahead === 1 ? "" : "s"} ahead of ${row.base}, already merged or pushed elsewhere, no uncommitted changes. The folder was removed to save disk space; the branch is kept. Starting an agent with in_worktree_of "${agent.info.id}" or reopening ${agent.info.name} makes the folder again.`;
        } else {
          const i = await wt.inspect(branch);
          note = `Worktree: branch ${branch}, ${i.ahead} commit${i.ahead === 1 ? "" : "s"} ahead of ${row.base}, ${i.dirty ? "UNCOMMITTED changes in the folder" : "no uncommitted changes"}. To have this work tested or reviewed, start the agent with in_worktree_of "${agent.info.id}".`;
        }
      }
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `worktree ${branch}: ${(e as Error).message}` });
    }
    void this.refreshWorktrees(); // never awaited here: it never rejects, and the result must not wait for the list
    return note;
  }

  /** The ended agents that worked on `branch` are told (in their stored state) how the worktree went away, for a later reopen. */
  private markWorktreeEnd(branch: string, end: "empty" | "merged" | "discarded") {
    for (const a of this.agents.values()) if (a.info.branch === branch && a.isClosed) a.setWorktreeEnd(end);
  }

  private queueWorktreeRefresh() {
    void this.refreshWorktrees();
  }

  /** Recomputes the list and sends it when it differs from the one sent before. Calls run one after another. */
  private refreshWorktrees(): Promise<void> {
    const run = this.worktreeChain.then(async () => {
      if (!this.worktrees || !this.project) return;
      const list = await this.worktrees.list();
      if (this.closed) return;
      this.syncWorktreePoll(list.length > 0);
      const json = JSON.stringify(list);
      if (json === this.worktreeJson) return;
      this.worktreeJson = json;
      this.worktreeList = list;
      this.emit({ event: "worktrees.updated", worktrees: list.map((w) => ({ ...w })) });
      this.checkDisk(); // the sizes it sums changed
    });
    this.worktreeChain = run.catch(() => {});
    return run.catch((e) => this.emit({ event: "log", level: "warn", message: `worktrees not listed: ${(e as Error).message}` }));
  }

  /** Polls while there is at least one worktree in the list; a tick is skipped while the last one still runs. */
  private syncWorktreePoll(wanted: boolean) {
    if (!wanted) {
      if (this.worktreePoll) clearInterval(this.worktreePoll);
      this.worktreePoll = null;
      return;
    }
    if (this.worktreePoll) return;
    this.worktreePoll = setInterval(() => {
      if (this.worktreePolling) return;
      this.worktreePolling = true;
      this.refreshWorktrees().finally(() => (this.worktreePolling = false));
    }, this.opts.watch?.worktreePollMs ?? 5000);
    this.worktreePoll.unref?.();
  }

  /** The user asks for the list to be recomputed now (changes made outside the app). Nothing is removed. */
  async worktreesRefresh(): Promise<null> {
    this.requireProject();
    await this.reconciling;
    await this.worktrees?.reconcile().catch((e) => this.emit({ event: "log", level: "warn", message: `worktrees not reconciled: ${(e as Error).message}` }));
    this.worktrees?.invalidate(); // changes made outside the app: look at every worktree again
    await this.refreshWorktrees();
    await this.afterGitWrite();
    this.checkDisk();
    this.emitSetupState();
    return null;
  }

  async worktreeMerge(branch: string): Promise<null> {
    if (!this.worktrees) throw new Error("open a project first");
    try {
      const isFeature = this.worktrees.get(branch)?.kind === "feature";
      await this.worktrees.merge(branch);
      if (isFeature) {
        // The package worktrees that were merged into the feature branch are in the base now: they go with it. One that is
        // not merged (a conflict, or still being worked on) holds commits that are nowhere else, so it stays, and the feature with it.
        for (const child of this.worktrees.childrenOf(branch)) {
          if (child.integrated !== "merged") continue;
          await this.worktrees.remove(child.branch, true).then(
            () => this.markWorktreeEnd(child.branch, "merged"),
            (e) => this.emit({ event: "log", level: "warn", message: `merged ${branch}, but could not remove ${child.branch}: ${(e as Error).message}` }),
          );
        }
      }
      // The merged branch is in the base now, so the worktree is clean and goes.
      const removed = await this.worktrees.cleanup(branch).catch((e) => (this.emit({ event: "log", level: "warn", message: `merged ${branch}, but could not remove it: ${(e as Error).message}` }), null));
      if (removed === "deleted") this.markWorktreeEnd(branch, "merged");
    } finally {
      await this.refreshWorktrees();
      await this.afterGitWrite();
    }
    return null;
  }

  /** The project folder's git state and lines are looked at again, for example after a merge. */
  private async afterGitWrite() {
    await this.gitService?.refresh().catch(() => {});
    await this.lines?.refreshProject();
  }

  async worktreeRemove(branch: string, force: boolean): Promise<null> {
    if (!this.worktrees) throw new Error("open a project first");
    try {
      // Without force the removal is refused for commits and changes; with force it is looked at before, to tell an empty worktree from one with work.
      const look = force ? await this.worktrees.inspect(branch).catch(() => null) : { ahead: 0, dirty: false };
      await this.worktrees.remove(branch, force);
      this.markWorktreeEnd(branch, look && look.ahead === 0 && !look.dirty ? "empty" : "discarded");
    } finally {
      await this.refreshWorktrees();
      await this.afterGitWrite();
      this.checkDisk(); // space may be free again: agents that waited for a worktree start
    }
    return null;
  }

  // ---- MCP -----------------------------------------------------------------

  /** The unavailable servers the first message names: the optional ones, and the ones the user chose to start without. */
  private optionalOnly(role: Role, names: string[], skipped: readonly string[] = []): string[] {
    return names.filter((n) => role.mcpServers.find((m) => m.name === n)?.optional || skipped.includes(n));
  }

  /** The user starts a held agent without the servers it waits for. */
  holdSkipRequest(agentId: string): Record<string, never> {
    const open = this.holds.filter((h) => h.agentId === agentId);
    if (!open.length) throw new Error(`${this.agents.get(agentId)?.info.name ?? agentId} is not waiting for an MCP server`);
    const skipped = [...new Set(open.map((h) => h.server))];
    this.resolveHolds((h) => open.includes(h), "skipped");
    const entry = this.heldStarts.find((h) => h.agent.info.id === agentId);
    if (entry) {
      entry.skipped = skipped;
      this.heldStarts = this.heldStarts.filter((h) => h !== entry);
      void this.proceed(entry).catch((e) => {
        this.emit({ event: "log", level: "error", message: `could not start ${entry.agent.info.name}: ${(e as Error).message}` });
        entry.agent.stop(`could not start: ${(e as Error).message}`);
      });
      return {};
    }
    // Paused while held: its entry waits in `parked`, and the resume (which sees no hold left) starts it.
    for (const p of this.parked.values()) if (p.kind === "held" && p.entry.agent.info.id === agentId) p.entry.skipped = skipped;
    return {};
  }

  /** The required servers of the role that are not connected for the account, after refreshing stale states. */
  private async preflight(role: Role, account: Account, agentName: string): Promise<Missing[]> {
    if (!role.mcpServers.length) return [];
    const plan = this.mcp.plan(role.mcpServers, account.name);
    if (plan.toCheck.length) {
      try {
        await this.mcp.check(account.name, plan.toCheck);
      } catch (e) {
        this.emit({ event: "log", level: "error", message: `MCP check before starting ${agentName} failed: ${(e as Error).message}` });
      }
    }
    return missingRequired(agentName, account.name, role.mcpServers, this.mcp.registered(), (n) => this.mcp.view(n, account.name));
  }

  /** Open holds first, then the resolved ones, newest first. */
  private allHolds(): Hold[] {
    return [...this.holds, ...this.resolvedHolds].map((h) => ({ ...h }));
  }

  private emitHolds() {
    this.emit({ event: "holds.updated", holds: this.allHolds() });
  }

  /** Ends the open holds that match: they move to the resolved list with their outcome. */
  private resolveHolds(match: (h: Hold) => boolean, status: "connected" | "skipped" | "cancelled") {
    const ended = this.holds.filter(match);
    if (!ended.length) return;
    const at = localTime();
    this.holds = this.holds.filter((h) => !ended.includes(h));
    this.resolvedHolds = [...ended.map((h): Hold => ({ ...h, status, resolvedAt: at })).reverse(), ...this.resolvedHolds].slice(0, MAX_RESOLVED_HOLDS);
    this.emitHolds();
  }

  private dropHolds(match: (h: Hold) => boolean) {
    const kept = this.holds.filter((h) => !match(h));
    if (kept.length === this.holds.length) return;
    this.holds = kept;
    this.emitHolds();
  }

  /** Called after every change of a server state. */
  private mcpChanged() {
    this.sendMcp();
    this.releaseHolds();
  }

  /** Sends `mcp.updated` at once, or, with a delay, once after it with the state at that moment (a check of every server sends many changes). */
  private sendMcp() {
    const delay = this.opts.watch?.mcpDebounceMs ?? 200;
    if (delay <= 0) {
      this.emit({ event: "mcp.updated", servers: this.mcp.list() });
      return;
    }
    if (this.mcpDebounce) return;
    this.mcpDebounce = setTimeout(() => {
      this.mcpDebounce = null;
      if (!this.closed) this.emit({ event: "mcp.updated", servers: this.mcp.list() });
    }, delay);
  }

  /**
   * Removes the holds whose server is connected for their account. An agent left with no hold goes
   * through the pause and concurrency gate like a new one, without restarting the run.
   */
  private releaseHolds() {
    if (!this.holds.length) return;
    const released = this.holds.filter((h) => this.mcp.view(h.server, h.account)?.state === "connected");
    if (!released.length) return;
    this.resolveHolds((h) => released.includes(h), "connected");
    for (const entry of [...this.heldStarts]) {
      const id = entry.agent.info.id;
      const left = this.holds.filter((h) => h.agentId === id);
      if (left.length) {
        entry.agent.setHeldNow(holdNow(left.map((h) => ({ server: h.server, reason: h.reason })), entry.account));
        continue;
      }
      this.heldStarts = this.heldStarts.filter((h) => h !== entry);
      void this.proceed(entry).catch((e) => {
        this.emit({ event: "log", level: "error", message: `could not start ${entry.agent.info.name}: ${(e as Error).message}` });
        entry.agent.stop(`could not start: ${(e as Error).message}`);
      });
    }
  }

  /** A held agent whose holds are all released: queued or started. */
  private async proceed(entry: HeldStart) {
    const { agent, first, parent } = entry;
    if (!agent.isOpen) return;
    const r = await this.mcp.resolveForRole(agent.role, entry.account).catch(() => ({ servers: {}, unavailable: agent.role.mcpServers.map((m) => m.name) }));
    if (!agent.isOpen) return;
    agent.setMcp(r.servers, this.optionalOnly(agent.role, r.unavailable, entry.skipped));
    if (first.restart) {
      this.continueRestart(agent, first.restart);
      return;
    }
    if (agent.isPaused) {
      this.parked.set(agent, { kind: "start", text: first.text, from: first.from });
      return;
    }
    const wait = parent ? this.gate(entry.account) : null;
    if (wait === null) {
      this.launch(agent, first.text, first.from);
      return;
    }
    agent.moveToQueue(wait);
    this.queue.push({ agent, account: entry.account, task: first.text ?? "", from: first.from });
    this.refresh();
  }

  /** After a sign-in: running sessions of that account retry the server. */
  private reconnectAgents(server: string, account: string | null) {
    for (const a of this.agents.values()) {
      if (!a.isOpen || !a.hasMcp(server) || (account !== null && a.account.name !== account)) continue;
      a.reconnectMcp(server).catch((e) => this.emit({ event: "log", level: "warn", message: `could not reconnect ${server} in ${a.info.name}: ${(e as Error).message}` }));
    }
  }

  mcpCheck(server: string | null, account: string | null): null {
    this.mcp.reload();
    this.mcp.validate(server, account);
    this.mcp.check(account, server === null ? null : [server]).catch((e) => this.emit({ event: "log", level: "error", message: `MCP check failed: ${(e as Error).message}` }));
    return null;
  }

  mcpConnect(server: string, account: string) {
    return this.mcp.connect(server, account);
  }

  async mcpSecretSet(server: string, account: string, key: string, value: string | null): Promise<null> {
    await this.mcp.setSecret(server, account, key, value);
    return null;
  }

  async mcpSignOut(server: string, account: string): Promise<null> {
    await this.mcp.signOut(server, account);
    return null;
  }

  /** Reconnects the server in every running agent that has it. */
  async mcpReconnect(server: string): Promise<null> {
    this.mcp.validate(server, null);
    const results = await Promise.allSettled([...this.agents.values()].filter((a) => a.isOpen && a.hasMcp(server)).map((a) => a.reconnectMcp(server)));
    const failed = results.find((r) => r.status === "rejected") as PromiseRejectedResult | undefined;
    if (failed) throw new Error(`could not reconnect ${server} in every session: ${(failed.reason as Error).message}`);
    return null;
  }

  // ---- registry files -----------------------------------------------------------

  private mcpScopeFile(scope: McpScope): string {
    const file = scope === "global" ? globalRegistryFile() : projectRegistryFile(this.requireProject());
    if (resolve(file) === resolve(builtinRegistryFile())) throw new Error("the built-in registry is never written to");
    return this.guardRegistryFile(file);
  }

  /** The file must stay inside its folder, also through symbolic links. */
  private guardRegistryFile(file: string): string {
    try {
      return guardRoleFile(dirname(file), file, "registry");
    } catch {
      throw new Error(`the registry file ${displayPath(file, this.project)} would be outside its folder (a symbolic link leads away)`);
    }
  }

  /** Writes a whole registry file after the checks, then reads the registry again, which sends `mcp.updated` and re-evaluates the holds. */
  private writeRegistryFile(file: string, scope: RegistrySource, text: string) {
    try {
      parseRegistry(text, file, scope);
    } catch (e) {
      throw new Error(withoutFile((e as Error).message, file));
    }
    mkdirSync(dirname(file), { recursive: true });
    this.guardRegistryFile(file); // the folder exists now: check again, so a symlink made meanwhile cannot lead out
    writeRoleFile(file, text);
    try {
      this.mcp.reload();
    } catch (e) {
      throw new Error(`${displayPath(file, this.project)} was written, but the registry could not be read again: ${(e as Error).message}`);
    }
  }

  private reloadMcpQuietly() {
    try {
      this.mcp.reload();
    } catch (e) {
      this.emit({ event: "log", level: "warn", message: `MCP registry not reloaded: ${(e as Error).message}` });
    }
  }

  /** The user opens a server: its entry in the layer that is in effect, and that file's version (null for the built-in file). */
  mcpReadRequest(name: string): { server: McpServerInput; scope: RegistrySource; updatedAt: string | null } {
    this.reloadMcpQuietly();
    const s = this.mcp.server(name);
    if (!s) throw new Error(`unknown MCP server "${name}"`);
    return { server: serverToInput(s), scope: s.source, updatedAt: s.source === "builtin" ? null : roleVersion(s.file) };
  }

  /**
   * The user saves one entry in the registry file of a scope. The whole file is read, the entry replaced or added and the
   * file written again (comments are lost). An invalid entry is an error and nothing is written. With a `baseUpdatedAt`
   * the file must still have that version, otherwise the answer carries the version on disk.
   */
  mcpWriteRequest(name: string, scope: McpScope, input: McpServerInput, baseUpdatedAt: string | null): { conflict: { updatedAt: string } | null } {
    checkServerName(name);
    const file = this.mcpScopeFile(scope);
    const missing = inputProblem(input);
    if (missing) throw new Error(missing);
    const entry = inputToServer(name, input, scope, file);
    try {
      parseRegistry(registryToml([entry]), file, scope);
    } catch (e) {
      throw new Error(withoutFile((e as Error).message, file));
    }
    if (baseUpdatedAt !== null && existsSync(file)) {
      const updatedAt = roleVersion(file);
      if (updatedAt !== baseUpdatedAt) return { conflict: { updatedAt } };
    }
    const existing = readRegistryFile(file, scope);
    const at = existing.findIndex((s) => s.name === name);
    if (baseUpdatedAt === null && at >= 0) throw new Error(`${name} is already in ${displayPath(file, this.project)}: open it to change it`);
    const next = existing.slice();
    if (at >= 0) next[at] = entry;
    else next.push(entry);
    this.writeRegistryFile(file, scope, registryToml(next));
    return { conflict: null };
  }

  /** The user removes the entry from the registry file of a scope; a lower layer's entry, if any, is in effect again. */
  mcpDeleteRequest(name: string, scope: McpScope): Record<string, never> {
    const file = this.mcpScopeFile(scope);
    const existing = readRegistryFile(file, scope);
    if (!existing.some((s) => s.name === name)) throw new Error(`there is no ${scope} entry for the server "${name}"`);
    const layers = loadRegistry(this.project).find((s) => s.name === name)?.layers ?? [];
    if (!layers.some((l) => l !== scope)) {
      const users = [...this.roles.values()].filter((r) => r.mcpServers.some((m) => m.name === name && !m.optional)).map((r) => r.title);
      if (users.length) throw new Error(`${name} would no longer exist, and ${users.join(", ")} ${users.length === 1 ? "requires" : "require"} it. Change that first.`);
    }
    this.writeRegistryFile(file, scope, registryToml(existing.filter((s) => s.name !== name)));
    return {};
  }

  /** The servers in each account's Claude profile (user scope). Never carries a value of env or headers. */
  mcpImportListRequest(): { profiles: { account: string; servers: McpImportServer[] }[] } {
    this.reloadMcpQuietly();
    const registered = this.mcp.registered();
    const profiles = [...this.accounts.values()].map((a) => ({
      account: a.name,
      servers: Object.entries(readProfileServers(profileFile(a.configDir))).map(([name, raw]): McpImportServer => {
        const p = profileImport(name, raw);
        return { name, kind: p.kind, address: p.address, secretKeys: p.secretKeys, exists: registered.has(name), problem: p.problem };
      }),
    }));
    return { profiles };
  }

  /**
   * Adds servers of one account's profile to the registry file of a scope, then stores their env values and Authorization header in the
   * Keychain for that account. A name that is in the file already, or has a problem, is skipped with the reason. No value is written to a file.
   */
  async mcpImportRequest(account: string, names: string[], scope: McpScope): Promise<{ imported: string[]; skipped: { name: string; reason: string }[] }> {
    const acct = this.accounts.get(account);
    if (!acct) throw new Error(`unknown account "${account}"`);
    const file = this.mcpScopeFile(scope);
    const profile = readProfileServers(profileFile(acct.configDir));
    const existing = readRegistryFile(file, scope);
    const skipped: { name: string; reason: string }[] = [];
    const added: { entry: ReturnType<typeof inputToServer>; secrets: Record<string, string> }[] = [];
    for (const name of new Set(names)) {
      if (!Object.hasOwn(profile, name)) {
        skipped.push({ name, reason: `not in the ${account} profile` });
        continue;
      }
      const p = profileImport(name, profile[name]);
      if (p.problem !== null || p.input === null) {
        skipped.push({ name, reason: p.problem ?? "cannot be imported" });
      } else if (existing.some((s) => s.name === name)) {
        skipped.push({ name, reason: `already in ${displayPath(file, this.project)}` });
      } else {
        added.push({ entry: inputToServer(name, p.input, scope, file), secrets: p.secrets });
      }
    }
    const imported: string[] = [];
    if (added.length) {
      this.writeRegistryFile(file, scope, registryToml([...existing, ...added.map((a) => a.entry)]));
      for (const a of added) {
        try {
          if (Object.keys(a.secrets).length) await this.mcp.setSecrets(a.entry.name, account, a.secrets);
          imported.push(a.entry.name);
        } catch (e) {
          skipped.push({ name: a.entry.name, reason: `added to the registry, but its secrets were not stored (${(e as Error).message}): set them in the server's details` });
        }
      }
    }
    return { imported, skipped };
  }

  /** A question left the pending state. Only the user's questions are visible to the app. */
  private questionResolved(q: RoutedQuestion, how: Resolution, outcome: Outcome) {
    if (how === "timeout" && q.targetId !== USER.id && !outcome.ok) {
      this.logMessage({ id: q.targetId, name: q.targetName }, { id: q.askerId, name: q.askerName }, "reply", outcome.reason);
    }
    if (q.targetId !== USER.id) return;
    const wire = toWireQuestion(q);
    this.store?.saveQuestion(wire);
    this.emit({ event: "question.answered", question: wire });
  }

  /** The agent's pending approvals end without the user's decision: it was stopped, failed or closed, or its turn ended. */
  private cancelApprovals(agent: AgentSession) {
    for (const p of [...this.approvals.values()]) if (p.agent === agent) this.finishApproval(p, "cancel");
  }

  /** The agent's `screenshot_submit` calls that wait for a verdict end without one. */
  private releaseScreenshotWaits(agent: AgentSession) {
    let any = false;
    for (const [id, w] of [...this.screenshotWaits]) {
      if (w.agent !== agent) continue;
      this.screenshotWaits.delete(id);
      w.resolve("No verdict yet. The screenshot is still pending; a rejection will arrive as a message.");
      any = true;
    }
    if (any) this.emitScreenshots();
    this.releaseMockupWaits([agent.info.id], "No verdict yet. The mockups are still pending; call mockup_wait again or report that you are waiting.");
  }

  private finishApproval(p: PendingApproval, decision: "allow" | "deny" | "cancel", always = false) {
    this.approvals.delete(p.approval.id);
    p.approval.status = decision === "allow" ? "allowed" : decision === "deny" ? "denied" : "cancelled";
    this.resolvedApprovals.push(p.approval);
    this.store?.saveApproval(p.approval);
    this.emit({ event: "approval.resolved", approval: p.approval });
    const verdict = decision === "cancel" ? "Cancelled" : decision === "deny" ? "Denied" : always ? "Allowed always for role" : "Allowed";
    this.logMessage(null, p.agent, "you", `${verdict}: ${p.approval.summary}`);
    p.resolve(decision === "allow" ? "allow" : "deny"); // a cancelled call is refused; its agent is going away

  }

  /** Adds a message to the run's log. A null party is the user. */
  private logMessage(from: LogParty | AgentSession | null, to: LogParty | AgentSession | null, kind: MessageKind, text: string) {
    const party = (p: LogParty | AgentSession | null): LogParty => (p === null ? { id: null, name: "You" } : p instanceof AgentSession ? { id: p.info.id, name: p.info.name } : p);
    const a = party(from);
    const b = party(to);
    const message: Message = { seq: this.nextSeq++, time: localTime(), fromId: a.id, from: a.name, toId: b.id, to: b.name, kind, text: clip(text, 300) };
    this.messages.push(message);
    while (this.messages.length > MAX_TIMELINE_MESSAGES) {
      const old = this.messages.shift()!;
      if (old.seq < this.earlierMessageCount) this.droppedEarlier += 1; // the earlier ones are seq 0..n-1, oldest first
    }
    this.store?.saveMessage(message);
    this.emit({ event: "message.logged", message });
  }

  private role(name: string): Role {
    const role = this.roles.get(name);
    if (!role) throw new Error(`unknown role "${name}"`);
    return role;
  }

  private agent(id: string): AgentSession {
    const agent = this.agents.get(id);
    if (!agent) throw new Error(`unknown agent ${id}`);
    return agent;
  }

  private accountFor(role: Role): Account {
    const name = role.account === "inherit" ? this.defaultAccount : role.account;
    const account = name ? this.accounts.get(name) : undefined;
    if (!account) throw new Error(`account "${name}" is not configured`);
    return account;
  }

  /** .metal/project.toml: `account = "work"`. Without it, the first configured account. */
  private readDefaultAccount(dir: string): string {
    const file = join(dir, ".metal", "project.toml");
    if (existsSync(file)) {
      const parsed = Bun.TOML.parse(readFileSync(file, "utf8")) as { account?: string };
      if (parsed.account) {
        if (!this.accounts.has(parsed.account)) throw new Error(`.metal/project.toml names an unknown account "${parsed.account}"`);
        return parsed.account;
      }
    }
    return [...this.accounts.keys()][0]!;
  }

  /**
   * Billing check before any agent uses an account: a throwaway session sends /usage, which costs
   * no model turn and yields the session's API key source and the account's usage.
   */
  private async ensureAccount(account: Account): Promise<void> {
    const seen = this.probed.get(account.name);
    if (seen && Date.now() - seen.at < PROBE_MAX_AGE_MS) {
      await seen.pending;
    } else {
      const pending = this.runProbe(account);
      this.probed.set(account.name, { at: Date.now(), pending });
      await pending;
    }
    const state = this.accountState.get(account.name)!;
    if (!state.ok) {
      this.probed.delete(account.name); // check again on the next attempt
      throw new Error(`account "${account.name}" is blocked: ${state.problem ?? "it could not be checked"}`);
    }
  }

  /** One billing/usage check; the pause threshold applies to what it found, then the account state is sent. */
  private async runProbe(account: Account): Promise<void> {
    const state = this.accountState.get(account.name)!;
    await (this.opts.probe ? this.opts.probe(account, state) : this.probe(account));
    if (this.closed) return;
    this.checkThreshold(account.name);
    this.emit({ event: "account.updated", account: { ...state } });
  }

  private async probe(account: Account): Promise<void> {
    const state = this.accountState.get(account.name)!;
    const cwd = join(tmpdir(), "metal-probe");
    mkdirSync(cwd, { recursive: true });
    const input = new InputQueue();
    let keySource: string | null = null;
    try {
      const q = query({
        prompt: input,
        options: {
          model: PROBE_MODEL,
          cwd,
          env: buildEnv(account.configDir),
          settingSources: [],
          strictMcpConfig: true,
          tools: [],
          maxTurns: 1,
        },
      });
      try {
        const info: any = await q.accountInfo();
        if (typeof info?.subscriptionType === "string") state.plan = info.subscriptionType;
      } catch {
        // the plan name is only for display
      }
      input.push("/usage");
      for await (const m of q as AsyncIterable<any>) {
        if (m.type === "system" && m.subtype === "init") keySource = m.apiKeySource ?? null;
        if (m.type === "assistant" && m.usage_report) {
          const report = m.usage_report;
          state.plan = report.subscription_type ?? state.plan;
          const limits: any[] = report.rate_limits?.limits ?? [];
          state.usage = limits
            .filter((l) => typeof l?.percent === "number")
            .map((l): UsageWindow => ({ kind: String(l.kind), percent: l.percent, resetsAt: toIso(l.resets_at) }));
          this.checkThreshold(account.name);
          // What the check read is the first point of the limit chart; the chart has no other until a rate limit event changes a figure.
          for (const u of state.usage) {
            if (u.kind === "session" || u.kind === "weekly_all") this.withLedger("limit sample", (l) => l.recordSample(account.name, u.kind, Date.now(), u.percent));
          }
        }
        if (m.type === "result") break;
      }
      input.close();
      q.close();
      state.checked = true;
      state.ok = keySource === "none";
      state.problem = state.ok
        ? null
        : keySource === null
          ? "the session did not report how it is authenticated"
          : `the session uses API key source "${keySource}", not a subscription login`;
    } catch (e) {
      input.close();
      state.checked = true;
      state.ok = false;
      state.problem = (e as Error).message;
    }
  }
}

/** The user as the writer of a note. */
/** Days a thing stays in the trash. */
const YOU: Person = { id: null, name: "You" };

/** A sender or receiver in the message log; a null id is not an agent (the user, the notes). */
interface LogParty {
  id: string | null;
  name: string;
}

/** The `now` line of a held agent. */
function holdNow(missing: readonly { server: string }[], account: string): string {
  const names = missing.map((m) => m.server);
  return `waits for MCP server${names.length > 1 ? "s" : ""} ${names.join(", ")} (${account} account)`;
}

function noMasterMessage(set: RoleSet, project: string): string {
  const broken = set.errors.filter((e) => /(^|\/)master\.md$/.test(e.file)).map((e) => `${displayPath(e.file, project)}: ${e.error}`);
  return `no valid role named "master" is defined${broken.length ? ` (${broken.join("; ")})` : ""}`;
}

/** A role for an agent read back from the store whose role is not defined any more: enough to list it. */
function stubRole(info: AgentInfo): Role {
  return {
    name: info.role,
    title: info.role,
    description: "",
    model: info.model,
    effort: null,
    account: info.account,
    tools: [],
    allowedTools: [],
    metalTools: [],
    writtenMetalTools: [],
    mcpServers: [],
    settingSources: [],
    canSpawn: [],
    isolation: "shared",
    waitsForDesign: false,
    tiers: {},
    integration: "none",
    promptMode: "append",
    prompt: "",
    source: "project",
    file: "",
  };
}

/** How many resolved holds the sidecar keeps in memory. */
const MAX_RESOLVED_HOLDS = 20;

const CLOSED: readonly AgentStatus[] = ["done", "error", "stopped"];

/** The events after which the status file may differ (it compares before it writes). */
const STATUS_EVENTS = new Set<string>(["agent.created", "agent.updated", "approval.requested", "approval.resolved", "question.asked", "question.answered", "account.updated", "holds.updated", "workflow.updated", "git.updated", "project.updated"]);

function toWireQuestion(q: RoutedQuestion): Question {
  return { id: q.id, agentId: q.askerId, agentName: q.askerName, text: q.text, time: q.time, status: q.status, answer: q.answer };
}

/** A reset time as local ISO time with the UTC offset, like every time sent to the app. */
function toIso(v: unknown): string | null {
  if (typeof v === "number") return localTime(new Date(v < 1e12 ? v * 1000 : v));
  if (typeof v === "string" && v) {
    const at = Date.parse(v);
    return Number.isNaN(at) ? v : localTime(new Date(at));
  }
  return null;
}
