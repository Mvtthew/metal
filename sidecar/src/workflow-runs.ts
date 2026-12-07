// Runs of workflows: starts the agents of steps as their needs are done, waits at gates, and keeps
// the run's state, log and stored copy. What to do next is decided by `decide` in workflow.ts.
import type { AgentSession, IncomingQuestion, Waitable } from "./agent";
import { clip } from "./permissions";
import { localTime, type Event, type Workflow, type WorkflowEdit, type WorkflowItem, type WorkflowRun, type WorkflowRunStep, type WorkflowStepStatus } from "./protocol";
import type { Store, StoredWorkflowRun } from "./store";
import { MAX_CHANGES, MAX_RUN_DEPTH, agentsToPause, agentsToResume, applyEdit, checkItems, childRunInput, childWorkflow, clearEndedPauses, decide, failureNote, interruptRun, interruptedReport, itemCount, itemsOutcome, itemsResult, leafResults, newItems, resultSources, runReport, runStatusText, stepMessage, stopInterruptedRun, stepPauseError, pauseScope, wireResult } from "./workflow";

export interface RunsHost {
  emit(event: Event): void;
  store(): Store | null;
  /** Starts the agent of a step as a child of `parent`. Rejects with a message for the log when it cannot be started. */
  startStepAgent(
    parent: AgentSession,
    spec: { role: string; task: string; message: string; inWorktreeOf?: string; run: string; step: string; item?: number; reportItems?: boolean },
  ): Promise<AgentSession>;
  /** Stops an agent the way the user's Stop does, with the agents it started. */
  stopAgent(agent: AgentSession): void;
  /** Pauses an agent the way the user's Pause does. Rejects when its state does not allow it. */
  pauseAgent(agent: AgentSession): Promise<void>;
  /** Resumes a paused agent the way the user's Resume does; an interrupted one is resumed after the restart, with its interrupted descendants. */
  resumeAgent(agent: AgentSession): Promise<void>;
  /** The agent with this id, open, interrupted or closed; undefined when it is not known. */
  agent(id: string): AgentSession | undefined;
  /** The names of the roles that exist. */
  roles(): ReadonlySet<string>;
  /** The workflow library as it is on disk now. */
  library(): readonly Workflow[];
}

interface Live {
  run: WorkflowRun;
  parent: AgentSession;
  /** The full text each step reported; an item's result is under "<step id>#<item index>". */
  results: Map<string, string>;
  /** The items each source step reported (the last report), by step id. */
  reported: Map<string, string[]>;
  /** The agent of each item that was started, by "<step id>#<item index>". */
  itemAgents: Map<string, AgentSession>;
  /** The agent of each agent step that was started. */
  agents: Map<string, AgentSession>;
  /** Resolves with the report of the run when it has ended. */
  done: Promise<string>;
  finish: (text: string) => void;
}

const itemKey = (stepId: string, index: number) => `${stepId}#${index}`;

const SKIPPED_WORD: Partial<Record<WorkflowStepStatus, string>> = { failed: "failed", skipped: "was skipped", stopped: "was stopped" };

export class WorkflowRuns {
  private live = new Map<string, Live>();
  private closed = false;

  constructor(private host: RunsHost) {}

  /** Runs that an earlier sidecar left running (it did not end cleanly) are marked interrupted. Called once, when the store is opened. */
  recoverInterrupted() {
    this.host.store()?.interruptWorkflowRuns((run) => interruptRun(run, localTime()));
  }

  /** The newest runs of the project, newest first. */
  recent(limit = 20): WorkflowRun[] {
    return this.host.store()?.loadWorkflowRuns(limit).map((r) => r.run) ?? [];
  }

  /** Stops waiting and reacting: the sidecar is closing. The runs that are running are saved as interrupted. */
  shutdown() {
    this.closed = true;
    this.host.store()?.interruptWorkflowRuns((run) => interruptRun(run, localTime()));
  }

  start(workflow: Workflow, input: string, by: { agentId: string | null; name: string }, parent: AgentSession): Run {
    const live = this.create(workflow, input, by, parent, null);
    this.save(live);
    this.advance(live);
    return { id: live.run.id, waitable: this.waitableOf(live) };
  }

  /** Makes a run and registers it; the caller saves it and calls `advance`. `from` is the step (and item) of a parent run that starts it as a child. */
  private create(workflow: Workflow, input: string, by: { agentId: string | null; name: string }, parent: AgentSession, from: { live: Live; step: WorkflowRunStep; item: WorkflowItem | null; paused: boolean } | null): Live {
    const store = this.host.store();
    if (!store) throw new Error("open a project first");
    const number = store.nextWorkflowNumber();
    const time = localTime();
    let finish!: (text: string) => void;
    const done = new Promise<string>((r) => (finish = r));
    const source = `the ${workflow.source} workflow ${workflow.name}`;
    const run: WorkflowRun = {
      id: `w${number}`,
      number,
      name: workflow.name,
      status: "running",
      input,
      startedBy: by,
      parentAgentId: parent.info.id,
      parentRunId: from?.live.run.id ?? null,
      parentStepId: from?.step.id ?? null,
      parentItem: from?.item?.index ?? null,
      startedAt: time,
      endedAt: null,
      note: null,
      steps: workflow.steps.map((s) => ({ ...structuredClone(s), workflow: s.workflow ?? null, status: "pending", items: null, agentIds: [], childRunIds: [], startedAt: null, endedAt: null, result: null, note: null, paused: false })),
      changes: [
        {
          time,
          text: from
            ? `Run ${from.live.run.id} started run ${number} from ${source} (step ${from.step.title}${from.item ? `, item ${from.item.index}` : ""})`
            : `${by.name} started run ${number} from ${source}`,
        },
      ],
      paused: from?.paused === true,
    };
    const live: Live = { run, parent, results: new Map(), reported: new Map(), itemAgents: new Map(), agents: new Map(), done, finish };
    this.live.set(run.id, live);
    return live;
  }

  /** What to wait for to see a run end. A run of an earlier process has ended already. */
  waitable(runId: string): Waitable {
    const live = this.live.get(runId);
    if (live) return this.waitableOf(live);
    const stored = this.host.store()?.loadWorkflowRun(runId);
    if (!stored) throw new Error(`there is no workflow run "${runId}"`);
    const results = new Map(Object.entries(stored.results));
    const text = stored.run.status === "interrupted" ? interruptedReport(stored.run, results) : runReport(stored.run, results);
    return { finished: Promise.resolve(text), owns: () => false, earlyText: () => "" };
  }

  statusText(runId: string): string {
    const live = this.live.get(runId);
    if (live) return runStatusText(live.run, live.results);
    const stored = this.host.store()?.loadWorkflowRun(runId);
    if (!stored) throw new Error(`there is no workflow run "${runId}"`);
    return runStatusText(stored.run, new Map(Object.entries(stored.results)));
  }

  /** The user answers a gate. */
  gate(runId: string, stepId: string, approve: boolean, note: string | null | undefined) {
    const live = this.running(runId);
    const step = live.run.steps.find((s) => s.id === stepId);
    if (!step) throw new Error(`run ${runId} has no step "${stepId}"`);
    if (step.kind !== "gate") throw new Error(`${step.title} is not a gate`);
    if (step.status !== "gate") throw new Error(`${step.title} is not waiting for an answer (it is ${step.status})`);
    const extra = note?.trim() ? `: ${note.trim()}` : "";
    step.status = approve ? "done" : "failed";
    step.endedAt = localTime();
    step.note = `${approve ? "Approved by you" : "Rejected by you"}${extra}`;
    this.log(live, `${step.title} ${approve ? "approved" : "rejected"} by you${extra}`);
    this.save(live);
    this.advance(live);
  }

  /** The levels of child runs above a run: 0 for a top-level run. */
  private depth(live: Live): number {
    let depth = 0;
    for (let l: Live | undefined = live; l?.run.parentRunId; l = this.live.get(l.run.parentRunId)) depth += 1;
    return depth;
  }

  /** The child runs of a step that are interrupted (a step that was paused keeps them so until it is resumed). */
  private interruptedChildrenOf(live: Live, stepId: string): StoredWorkflowRun[] {
    const step = live.run.steps.find((s) => s.id === stepId);
    const store = this.host.store();
    return (step?.childRunIds ?? []).flatMap((id) => (this.live.has(id) ? [] : [store?.loadWorkflowRun(id)].filter((r): r is StoredWorkflowRun => !!r && r.run.status === "interrupted")));
  }

  /** The live child runs of a step. */
  private childrenOf(live: Live, stepId: string): Live[] {
    const step = live.run.steps.find((s) => s.id === stepId);
    return (step?.childRunIds ?? []).flatMap((id) => this.live.get(id) ?? []);
  }

  /** The user stops a run. One that has ended already is left alone. */
  stop(runId: string, note = "Stopped by you") {
    const live = this.live.get(runId);
    if (!live) {
      const stored = this.host.store()?.loadWorkflowRun(runId);
      if (!stored) throw new Error(`there is no workflow run "${runId}"`);
      if (stored.run.status === "interrupted") this.stopStored(stored, note);
      return;
    }
    this.stopRun(live, note);
  }

  /** An interrupted run is stopped: it and its interrupted child runs end as stopped, and so do their agents that are interrupted. */
  private stopStored(stored: StoredWorkflowRun, note: string) {
    const store = this.host.store();
    if (!store || this.live.has(stored.run.id)) return;
    const run = stopInterruptedRun(stored.run, localTime(), note);
    store.saveWorkflowRun(run, stored.results, stored.reported);
    this.host.emit({ event: "workflow.updated", run: structuredClone(run) });
    for (const s of run.steps) {
      for (const id of [...s.agentIds, ...(s.items ?? []).flatMap((i) => (i.agentId ? [i.agentId] : []))]) {
        const agent = this.host.agent(id);
        if (agent?.isInterrupted) this.host.stopAgent(agent);
      }
    }
    for (const child of store.interruptedWorkflowRuns()) if (child.run.parentRunId === run.id) this.stopStored(child, `Stopped with run ${run.id}`);
    this.childEnded(run, new Map(Object.entries(stored.results)));
  }

  /**
   * The user pauses a step (`stepId`) or the run (null). A step that is pending does not start while paused; the open agents
   * of a running step (or of every running step, for the run) are paused. Resolves when they are.
   */
  async pause(runId: string, stepId: string | null): Promise<void> {
    const live = this.running(runId);
    if (stepId === null) {
      if (!live.run.paused) {
        live.run.paused = true;
        this.log(live, "You paused the run");
      }
    } else {
      const step = this.stepOf(live, stepId);
      const bad = stepPauseError(step);
      if (bad) throw new Error(bad);
      if (!step.paused) {
        step.paused = true;
        this.log(live, `You paused step ${step.title}`);
      }
    }
    this.save(live);
    await this.touchAgents(live, stepId, "pause");
  }

  /**
   * The user resumes a step or the run: the flag is cleared, the agents the pause paused (any paused agent of the step,
   * for the run those of steps that are not paused themselves) are resumed, and the engine decides again.
   */
  async resume(runId: string, stepId: string | null): Promise<void> {
    if (!this.live.has(runId)) {
      const stored = this.host.store()?.loadWorkflowRun(runId);
      if (stored?.run.status === "interrupted") {
        if (stepId !== null) throw new Error("Resume the run first.");
        this.resumeStored(runId);
        return;
      }
    }
    const live = this.running(runId);
    if (stepId === null) {
      if (live.run.paused) {
        live.run.paused = false;
        this.log(live, "You resumed the run");
      }
    } else {
      const step = this.stepOf(live, stepId);
      const bad = stepPauseError(step);
      if (bad) throw new Error(bad);
      if (step.paused) {
        step.paused = false;
        this.log(live, `You resumed step ${step.title}`);
      }
    }
    this.save(live);
    this.advance(live); // a step that was held back starts
    await this.touchAgents(live, stepId, "resume");
  }

  private stepOf(live: Live, stepId: string): WorkflowRunStep {
    const step = live.run.steps.find((s) => s.id === stepId);
    if (!step) throw new Error(`run ${live.run.id} has no step "${stepId}"`);
    return step;
  }

  /** The open agents started for a step: its own, or one per item. */
  private openAgentsOf(live: Live, stepId: string): AgentSession[] {
    const own = live.agents.get(stepId);
    const items = [...live.itemAgents].filter(([key]) => key.startsWith(`${stepId}#`)).map(([, a]) => a);
    return [...(own ? [own] : []), ...items].filter((a) => a.isOpen || a.isInterrupted);
  }

  private async touchAgents(live: Live, stepId: string | null, op: "pause" | "resume") {
    const scope = pauseScope(live.run.steps, stepId, op);
    const sessions = scope.flatMap((id) => this.openAgentsOf(live, id));
    const views = sessions.map((a) => ({ id: a.info.id, status: a.info.status }));
    const byId = new Map(sessions.map((a) => [a.info.id, a]));
    const ids = op === "pause" ? agentsToPause(views) : agentsToResume(views); // in the order they are to be touched
    const children = scope.flatMap((id) => this.childrenOf(live, id));
    if (op === "resume") for (const stored of scope.flatMap((id) => this.interruptedChildrenOf(live, id))) this.continueRun(stored, live.parent);
    await Promise.allSettled([
      ...ids.map((id) => (op === "pause" ? this.host.pauseAgent(byId.get(id)!) : this.host.resumeAgent(byId.get(id)!))),
      ...children.map((child) => this.cascade(child, op)),
    ]);
  }

  /** A pause or resume of a parent run or step reaches its child run, and the child's own children. */
  private async cascade(child: Live, op: "pause" | "resume") {
    const run = child.run;
    if (run.status !== "running") return;
    const paused = op === "pause";
    if ((run.paused === true) !== paused) {
      run.paused = paused;
      this.log(child, paused ? `Paused with run ${run.parentRunId}` : `Resumed with run ${run.parentRunId}`);
    }
    this.save(child);
    if (!paused) this.advance(child);
    await this.touchAgents(child, null, op);
  }

  /** An agent that starts for a step that is paused (or in a run that is) is paused as soon as it exists. */
  private pauseIfHeld(live: Live, step: WorkflowRunStep, agent: AgentSession) {
    if (live.run.paused || step.paused) void this.host.pauseAgent(agent).catch(() => {});
  }

  /** The user edits the steps of a run that have not started. Returns the id of the step added, changed, the new gate, or removed. */
  edit(runId: string, edit: WorkflowEdit): string {
    const live = this.live.get(runId);
    if (!live) {
      const stored = this.host.store()?.loadWorkflowRun(runId);
      if (!stored) throw new Error(`there is no workflow run "${runId}"`);
      if (stored.run.status === "interrupted") throw new Error(interruptedNote(stored.run));
      throw new Error(`Run ${runId} is over.`);
    }
    if (live.run.status !== "running") throw new Error(`Run ${runId} is over.`);
    const workflows = new Set(this.host.library().filter((w) => !w.error).map((w) => w.name));
    const result = applyEdit(live.run.steps, edit, { roles: this.host.roles(), reported: new Set(live.reported.keys()), workflows, own: live.run.name });
    if (!result.ok) throw new Error(result.error);
    live.run.steps = result.steps;
    this.log(live, result.change);
    this.save(live);
    this.advance(live); // a step that is ready starts, a gate opens, a run with nothing left ends
    return result.stepId;
  }

  /** An agent closed: the runs it is the parent of stop, since nobody is left to receive their results. */
  parentClosed(agent: AgentSession) {
    if (this.closed) return;
    for (const live of [...this.live.values()]) if (live.parent === agent && !live.run.parentRunId) this.stopRun(live, `${agent.info.name} closed`); // child runs stop with their parent
    for (const stored of this.host.store()?.interruptedWorkflowRuns() ?? []) {
      if (stored.run.parentAgentId === agent.info.id && !stored.run.parentRunId) this.stopStored(stored, `${agent.info.name} closed`);
    }
  }

  /** A source step's agent reports the items for the steps that run once per item; a second call replaces the first. Returns the line for the tool result. */
  reportItems(agent: AgentSession, items: readonly string[]): string {
    const runId = agent.info.workflowRun;
    const live = runId ? this.live.get(runId) : undefined;
    const step = live?.run.steps.find((s) => s.id === agent.info.workflowStep);
    if (!live || !step || !this.isSource(live, step.id) || agent.info.workflowItem != null) throw new Error("no step of a workflow run uses your items, so there is nothing to report");
    if (live.run.status !== "running" || step.status !== "running") throw new Error("your step has ended, so the items can no longer be changed");
    const checked = checkItems(items);
    if (!checked.ok) throw new Error(checked.error);
    live.reported.set(step.id, checked.items);
    this.save(live); // kept with the run: a continued run still needs them
    return `Recorded ${itemCount(checked.items.length)}.`;
  }

  /** True when another step names the step in for_each. */
  private isSource(live: Live, stepId: string): boolean {
    return live.run.steps.some((s) => s.forEach === stepId);
  }

  // ---- continuing an interrupted run --------------------------------------------

  /** True when the agent belongs to a step that is paused: resuming its family does not resume it, "Resume step" does. */
  keepsInterrupted(agent: AgentSession): boolean {
    const runId = agent.info.workflowRun;
    if (!runId) return false;
    const run = this.live.get(runId)?.run ?? this.host.store()?.loadWorkflowRun(runId)?.run;
    const step = run?.steps.find((s) => s.id === agent.info.workflowStep);
    return step?.paused === true && (step.status === "running" || step.status === "gate");
  }

  /** Agents have been resumed after the restart: the interrupted runs they started, or that their agents work for, go on. */
  agentsResumed(agents: readonly AgentSession[]) {
    const store = this.host.store();
    if (this.closed || !store) return;
    const ids = new Set(agents.map((a) => a.info.id));
    const runs = new Set(agents.flatMap((a) => (a.info.workflowRun ? [a.info.workflowRun] : [])));
    for (const stored of store.interruptedWorkflowRuns()) {
      if (this.live.has(stored.run.id) || (!ids.has(stored.run.parentAgentId) && !runs.has(stored.run.id))) continue;
      try {
        this.resumeStored(stored.run.id);
      } catch (e) {
        this.host.emit({ event: "log", level: "warn", message: `run ${stored.run.id} was not continued: ${(e as Error).message}` });
      }
    }
  }

  /**
   * Continues an interrupted run. A child run continues its top-most interrupted ancestor, which continues it. The agent that
   * started the run must not be closed; when it is interrupted it is resumed first, with the agents it started.
   */
  private resumeStored(runId: string): void {
    if (this.live.has(runId)) return; // already going: also what a resumed agent finds when it resumes its runs
    const store = this.host.store();
    const stored = store?.loadWorkflowRun(runId);
    if (!store || !stored) throw new Error(`there is no workflow run "${runId}"`);
    if (stored.run.status !== "interrupted") throw new Error(`run ${runId} is ${stored.run.status}`);
    const up = stored.run.parentRunId ? store.loadWorkflowRun(stored.run.parentRunId) : null;
    if (up?.run.status === "interrupted") return this.resumeStored(up.run.id);
    const parent = this.host.agent(stored.run.parentAgentId);
    if (!parent || !(parent.isOpen || parent.isInterrupted)) throw new Error("The agent that started this run has ended; the run cannot continue.");
    if (parent.isInterrupted) {
      this.host.resumeAgent(parent).catch(() => {}); // it also resumes the runs of the agents it resumes
      if (this.live.has(runId)) return;
    }
    const live = this.continueRun(stored, parent);
    if (live.run.parentRunId || !(parent.role.metalTools as string[]).includes("workflow_status")) return;
    try {
      parent.send(`Workflow run ${live.run.id} (${live.run.name}) was continued after the restart. Call workflow_status with wait to get its result.`, "Metal");
    } catch {
      // the agent has finished meanwhile
    }
  }

  /** Makes the stored run live again, picks up what its steps were doing and lets the engine decide. */
  private continueRun(stored: StoredWorkflowRun, parent: AgentSession): Live {
    const run = structuredClone(stored.run);
    run.status = "running";
    run.endedAt = null;
    run.paused = false;
    let finish!: (text: string) => void;
    const done = new Promise<string>((r) => (finish = r));
    const live: Live = { run, parent, results: new Map(Object.entries(stored.results)), reported: new Map(Object.entries(stored.reported ?? {})), itemAgents: new Map(), agents: new Map(), done, finish };
    for (const s of run.steps) {
      for (const item of s.items ?? []) {
        const agent = item.agentId ? this.host.agent(item.agentId) : undefined;
        if (agent) live.itemAgents.set(itemKey(s.id, item.index), agent);
      }
      const own = s.items ? undefined : this.host.agent(s.agentIds.at(-1) ?? "");
      if (own) live.agents.set(s.id, own);
    }
    this.live.set(run.id, live);
    this.log(live, "Continued by you");
    this.save(live);
    const running = run.steps.filter((s) => s.status === "running");
    for (const s of running) this.attach(live, s);
    this.advance(live);
    return live;
  }

  /** What a step that was running goes on with: its agents, its child runs, the items that had not started. */
  private attach(live: Live, step: WorkflowRunStep) {
    if (step.status !== "running") return;
    if (!step.items) {
      if (step.kind === "workflow") this.attachChild(live, step, null, step.childRunIds?.at(-1) ?? null);
      else this.attachAgent(live, step, null);
      return;
    }
    for (const item of step.items) {
      if (item.status === "pending") void (step.kind === "workflow" ? this.runChild(live, step, item) : this.runItem(live, step, item));
      else if (item.status === "running") step.kind === "workflow" ? this.attachChild(live, step, item, item.runId ?? null) : this.attachAgent(live, step, item);
    }
  }

  /** Follows the agent of a step (or item) again; one that ended while the app was closed is replaced by a new one. */
  private attachAgent(live: Live, step: WorkflowRunStep, item: WorkflowItem | null) {
    const agent = item ? live.itemAgents.get(itemKey(step.id, item.index)) : live.agents.get(step.id);
    if (!agent || !(agent.isOpen || agent.isInterrupted)) {
      if (agent) this.log(live, `${step.title}${item ? ` item ${item.index}` : ""}: Started again: its agent ended while the app was closed`);
      if (item) {
        item.status = "pending";
        item.agentId = null;
        void this.runItem(live, step, item);
      } else void this.runStep(live, step.id);
      return;
    }
    if (agent.isInterrupted) {
      if (step.paused !== true) this.host.resumeAgent(agent).catch((e) => this.log(live, `${agent.info.name} was not resumed: ${(e as Error).message.split("\n")[0]}`));
    } else this.pauseIfHeld(live, step, agent);
    void agent.finished.then((text) => (item ? this.itemAgentFinished(live, step, item, agent, text) : this.agentFinished(live, step, agent, text)));
  }

  /** Follows the child run of a step (or item) again: an interrupted one continues, one that has ended settles the step from its stored report. */
  private attachChild(live: Live, step: WorkflowRunStep, item: WorkflowItem | null, childId: string | null) {
    const stored = childId ? this.host.store()?.loadWorkflowRun(childId) : null;
    if (!childId || !stored) {
      if (item) item.status = "pending";
      void this.runChild(live, step, item);
      return;
    }
    if (this.live.has(childId)) return; // it ends through `runEnded`
    if (stored.run.status === "interrupted") {
      if (step.paused !== true) this.continueRun(stored, live.parent); // a paused step keeps it until "Resume step"
    } else this.childEnded(stored.run, new Map(Object.entries(stored.results)));
  }

  // ---- engine ----------------------------------------------------------------

  private running(runId: string): Live {
    const live = this.live.get(runId);
    if (!live) {
      const stored = this.host.store()?.loadWorkflowRun(runId);
      if (!stored) throw new Error(`there is no workflow run "${runId}"`);
      if (stored.run.status === "interrupted") throw new Error(interruptedNote(stored.run));
      throw new Error(`run ${runId} is ${stored.run.status}`);
    }
    if (live.run.status !== "running") throw new Error(`run ${runId} is ${live.run.status}`);
    return live;
  }

  /** Applies what `decide` says and ends the run when nothing is left. */
  private advance(live: Live) {
    const run = live.run;
    if (this.closed || run.status !== "running") return;
    const d = decide(run.steps, { runPaused: run.paused === true });
    const time = localTime();
    const step = (id: string) => run.steps.find((s) => s.id === id)!;
    for (const id of d.skip) {
      const s = step(id);
      const broken = s.needs.map(step).find((n) => n.status in SKIPPED_WORD)!;
      s.status = "skipped";
      s.endedAt = time;
      s.note = `${broken.title} ${broken.kind === "gate" && broken.status === "failed" ? "was rejected" : SKIPPED_WORD[broken.status]}`;
      this.log(live, `${s.title} skipped: ${s.note}`);
    }
    for (const id of d.openGates) {
      const s = step(id);
      s.status = "gate";
      s.startedAt = time;
      this.log(live, `${s.title} waits for your approval`);
    }
    const eachSteps: WorkflowRunStep[] = [];
    let again = false;
    let ended = false;
    for (const id of d.start) {
      const s = step(id);
      s.status = "running";
      s.startedAt = time;
      if (!s.forEach) {
        this.log(live, `${s.title} started`);
        continue;
      }
      const texts = live.reported.get(s.forEach) ?? [];
      s.items = newItems(texts);
      if (texts.length === 0) {
        s.status = "done";
        s.endedAt = time;
        s.note = "No items";
        s.result = "";
        live.results.set(s.id, "");
        this.log(live, `${s.title} has no items`);
        again = true;
      } else {
        this.log(live, `${s.title} started for ${itemCount(texts.length)}`);
        eachSteps.push(s);
      }
    }
    if (d.over) {
      run.status = d.over;
      run.endedAt = time;
      run.note = d.over === "failed" ? failureNote(run.steps) : null;
      live.finish(runReport(run, live.results));
      ended = true;
    }
    this.save(live);
    for (const id of d.start) {
      const s = step(id);
      if (s.forEach) continue;
      void (s.kind === "workflow" ? this.runChild(live, s, null) : this.runStep(live, id));
    }
    for (const s of eachSteps) for (const item of s.items!) void (s.kind === "workflow" ? this.runChild(live, s, item) : this.runItem(live, s, item));
    if (again) this.advance(live); // a step without items is done: what needs it may go on
    if (ended) this.runEnded(live);
  }

  /** The child run of a workflow step (or of one of its items) is started and followed to its end. */
  private async runChild(live: Live, step: WorkflowRunStep, item: WorkflowItem | null) {
    await Promise.resolve(); // never act inside the loop of `advance`
    if (this.closed || live.run.status !== "running" || step.status !== "running" || (item && item.status !== "pending")) return;
    const fail = (note: string) => (item ? this.settleItem(live, step, item, "failed", note, null) : this.settleStep(live, step, "failed", note, null));
    if (this.depth(live) + 1 > MAX_RUN_DEPTH) return fail(`Workflows can be nested ${MAX_RUN_DEPTH} levels deep at most.`);
    const found = childWorkflow(this.host.library(), step.workflow!);
    if (!found.ok) return fail(found.note);
    const sources = resultSources(live.run.steps, step.id).filter((id) => live.results.has(id));
    const before = sources.map((id) => ({ title: live.run.steps.find((s) => s.id === id)!.title, result: live.results.get(id)! }));
    const input = childRunInput(live.run.input, step.prompt, before, item ? { index: item.index, total: step.items!.length, text: item.text } : undefined);
    let child: Live;
    try {
      child = this.create(found.workflow, input, live.run.startedBy, live.parent, { live, step, item, paused: live.run.paused === true || step.paused === true });
    } catch (e) {
      return fail((e as Error).message.split("\n")[0]!);
    }
    step.childRunIds = [...(step.childRunIds ?? []), child.run.id];
    if (item) {
      item.status = "running";
      item.runId = child.run.id;
    }
    this.log(live, `${step.title} started run ${child.run.number}${item ? ` for item ${item.index}` : ""}`);
    this.save(live);
    this.save(child);
    this.advance(child);
  }

  /** A run has ended: the step (or item) of its parent run that started it ends with it. */
  private runEnded(child: Live) {
    this.childEnded(child.run, child.results);
  }

  /** The run `run` (live or stored) has ended: the step (or item) of its parent run that started it ends with it. */
  private childEnded(run: WorkflowRun, results: ReadonlyMap<string, string>) {
    if (this.closed || !run.parentRunId || !run.parentStepId) return;
    const parent = this.live.get(run.parentRunId);
    const step = parent?.run.steps.find((s) => s.id === run.parentStepId);
    if (!parent || !step) return;
    const result = run.status === "done" ? leafResults(run.steps, results) : null;
    const note = run.status === "failed" ? `Run ${run.id} failed: ${run.note ?? "a step did not finish"}` : run.status === "stopped" ? `Run ${run.id} was stopped` : null;
    const status = run.status === "done" ? "done" : run.status === "failed" ? "failed" : "stopped";
    if (run.parentItem != null) {
      const item = step.items?.find((i) => i.index === run.parentItem);
      if (item) this.settleItem(parent, step, item, status, note, result);
    } else this.settleStep(parent, step, status, note, result);
  }

  /** Starts the agent of a step and follows it to its end. */
  private async runStep(live: Live, stepId: string) {
    await Promise.resolve(); // never act inside the loop of `advance`
    const step = live.run.steps.find((s) => s.id === stepId)!;
    let agent: AgentSession;
    try {
      const sources = resultSources(live.run.steps, step.id).filter((id) => live.results.has(id));
      const reportFor = live.run.steps.filter((s) => s.forEach === step.id).map((s) => s.title);
      const message = stepMessage(
        step.prompt,
        live.run.input,
        sources.map((id) => ({ title: live.run.steps.find((s) => s.id === id)!.title, result: live.results.get(id)! })),
        { reportFor },
      );
      let inWorktreeOf: string | undefined;
      if (step.inWorktreeOf) {
        inWorktreeOf = live.agents.get(step.inWorktreeOf)?.info.id;
        if (!inWorktreeOf) throw new Error(`the agent of step "${step.inWorktreeOf}" is not known`);
      }
      agent = await this.host.startStepAgent(live.parent, { role: step.role!, task: step.prompt, message, inWorktreeOf, run: live.run.id, step: step.id, reportItems: reportFor.length > 0 });
    } catch (e) {
      this.settleStep(live, step, "failed", (e as Error).message.split("\n")[0]!, null);
      return;
    }
    if (this.closed) return;
    if (step.status !== "running" || live.run.status !== "running") {
      this.host.stopAgent(agent); // the run was stopped while the agent was being made
      return;
    }
    live.agents.set(step.id, agent);
    step.agentIds.push(agent.info.id);
    this.save(live);
    this.pauseIfHeld(live, step, agent);
    void agent.finished.then((text) => this.agentFinished(live, step, agent, text));
  }

  private agentFinished(live: Live, step: WorkflowRunStep, agent: AgentSession, text: string) {
    if (this.closed || step.status !== "running") return;
    const status = agent.info.status;
    if (status === "done" && this.isSource(live, step.id) && !live.reported.has(step.id)) this.settleStep(live, step, "failed", "Finished without calling report_items", text);
    else if (status === "done") this.settleStep(live, step, "done", null, text);
    else if (status === "stopped") this.settleStep(live, step, "failed", `${agent.info.name} was stopped (${agent.info.now})`, null);
    else this.settleStep(live, step, "failed", `${agent.info.name} failed: ${clip(agent.info.now, 200)}`, null);
  }

  private settleStep(live: Live, step: WorkflowRunStep, status: "done" | "failed" | "stopped", note: string | null, result: string | null) {
    if (this.closed || step.status !== "running" || live.run.status !== "running") return;
    step.status = status;
    step.endedAt = localTime();
    step.note = note;
    if (result !== null) {
      live.results.set(step.id, result);
      step.result = wireResult(result);
    }
    if (status !== "done") this.log(live, `${step.title} ${status}: ${note}`);
    else if (this.isSource(live, step.id)) this.log(live, `${step.title} reported ${itemCount(live.reported.get(step.id)?.length ?? 0)}`);
    else this.log(live, `${step.title} finished`);
    this.save(live);
    this.advance(live);
  }

  /** Starts the agent of one item of a for_each step and follows it to its end. */
  private async runItem(live: Live, step: WorkflowRunStep, item: WorkflowItem) {
    await Promise.resolve(); // never act inside the loop of `advance`
    let agent: AgentSession;
    try {
      const sources = resultSources(live.run.steps, step.id).filter((id) => live.results.has(id));
      const message = stepMessage(
        step.prompt,
        live.run.input,
        sources.map((id) => ({ title: live.run.steps.find((s) => s.id === id)!.title, result: live.results.get(id)! })),
        { item: { index: item.index, total: step.items!.length, text: item.text } },
      );
      agent = await this.host.startStepAgent(live.parent, {
        role: step.role!,
        task: `${step.prompt} [item ${item.index}: ${item.text}]`,
        message,
        run: live.run.id,
        step: step.id,
        item: item.index,
      });
    } catch (e) {
      this.settleItem(live, step, item, "failed", (e as Error).message.split("\n")[0]!, null);
      return;
    }
    if (this.closed) return;
    if (item.status !== "pending" || step.status !== "running" || live.run.status !== "running") {
      this.host.stopAgent(agent); // the run was stopped while the agent was being made
      return;
    }
    item.status = "running";
    item.agentId = agent.info.id;
    live.itemAgents.set(itemKey(step.id, item.index), agent);
    step.agentIds.push(agent.info.id);
    this.save(live);
    this.pauseIfHeld(live, step, agent);
    void agent.finished.then((text) => this.itemAgentFinished(live, step, item, agent, text));
  }

  private itemAgentFinished(live: Live, step: WorkflowRunStep, item: WorkflowItem, agent: AgentSession, text: string) {
    if (this.closed || item.status !== "running") return;
    const status = agent.info.status;
    if (status === "done") this.settleItem(live, step, item, "done", null, text);
    else if (status === "stopped") this.settleItem(live, step, item, "stopped", `${agent.info.name} was stopped (${agent.info.now})`, null);
    else this.settleItem(live, step, item, "failed", `${agent.info.name} failed: ${clip(agent.info.now, 200)}`, null);
  }

  /** An item is closed. When it was the last open one, the step ends. */
  private settleItem(live: Live, step: WorkflowRunStep, item: WorkflowItem, status: "done" | "failed" | "stopped", note: string | null, result: string | null) {
    if (this.closed || (item.status !== "pending" && item.status !== "running") || step.status !== "running" || live.run.status !== "running") return;
    item.status = status;
    item.note = note;
    if (result !== null) {
      live.results.set(itemKey(step.id, item.index), result);
      item.result = wireResult(result);
    }
    const items = step.items!;
    if (items.some((i) => i.status === "pending" || i.status === "running")) {
      this.save(live);
      return;
    }
    const outcome = itemsOutcome(items);
    const joined = itemsResult(items, new Map(items.map((i) => [i.index, live.results.get(itemKey(step.id, i.index)) ?? ""])));
    step.status = outcome.status;
    step.endedAt = localTime();
    step.note = outcome.note;
    if (outcome.status === "done" || joined) {
      live.results.set(step.id, joined);
      step.result = wireResult(joined);
    }
    this.log(live, outcome.status === "done" ? `${step.title} finished` : `${step.title} failed: ${outcome.note}`);
    this.save(live);
    this.advance(live);
  }

  private stopRun(live: Live, note: string) {
    const run = live.run;
    if (run.status !== "running") return;
    const time = localTime();
    const open: AgentSession[] = [];
    const children: Live[] = [];
    const held: StoredWorkflowRun[] = [];
    const stoppable = (a: AgentSession | undefined): a is AgentSession => !!a && (a.isOpen || a.isInterrupted);
    for (const s of run.steps) {
      if (s.status !== "pending" && s.status !== "running" && s.status !== "gate") continue;
      if (s.status === "running") {
        children.push(...this.childrenOf(live, s.id));
        held.push(...this.interruptedChildrenOf(live, s.id));
      }
      const agent = live.agents.get(s.id);
      if (s.status === "running" && stoppable(agent)) open.push(agent);
      for (const item of s.items ?? []) {
        if (item.status !== "pending" && item.status !== "running") continue;
        const itemAgent = live.itemAgents.get(itemKey(s.id, item.index));
        if (stoppable(itemAgent)) open.push(itemAgent);
        item.status = "stopped";
      }
      s.endedAt = s.startedAt ? time : null;
      s.status = "stopped";
    }
    run.status = "stopped";
    run.endedAt = time;
    run.note = note;
    this.log(live, note);
    this.save(live);
    live.finish(runReport(run, live.results));
    for (const child of children) this.stopRun(child, `Stopped with run ${run.id}`);
    for (const child of held) this.stopStored(child, `Stopped with run ${run.id}`);
    for (const agent of open) if (agent.isOpen || agent.isInterrupted) this.host.stopAgent(agent);
    this.runEnded(live);
  }

  private waitableOf(live: Live): Waitable {
    /** The run and its child runs, recursively. */
    const tree = (): Live[] => {
      const out = [live];
      for (const l of out) for (const s of l.run.steps) for (const c of this.childrenOf(l, s.id)) if (!out.includes(c)) out.push(c);
      return out;
    };
    const stepOf = (agentId: string) => {
      for (const l of tree()) {
        const step = l.run.steps.find((s) => s.agentIds.includes(agentId));
        if (step) return { step, in: l };
      }
      return undefined;
    };
    return {
      finished: live.done,
      owns: (askerId) => stepOf(askerId) !== undefined,
      earlyText: (q: IncomingQuestion) => {
        const found = stepOf(q.askerId);
        const where = found ? `step ${found.step.title}${found.in === live ? "" : `, run ${found.in.run.id}`}` : "";
        const who = found ? `${q.askerName} (${where}) asks` : `Meanwhile ${q.askerName} asks`;
        return `Workflow run ${live.run.id} has not ended. ${who} (question ${q.id}): ${q.text}\nAnswer with reply (id "${q.id}"), then call workflow_status with run_id "${live.run.id}" and wait true to wait for the run again.`;
      },
    };
  }

  private log(live: Live, text: string) {
    live.run.changes.push({ time: localTime(), text });
    if (live.run.changes.length > MAX_CHANGES) live.run.changes.splice(0, live.run.changes.length - MAX_CHANGES);
  }

  private save(live: Live) {
    if (this.closed) return; // the stored copy was marked interrupted at shutdown
    clearEndedPauses(live.run);
    this.host.store()?.saveWorkflowRun(live.run, Object.fromEntries(live.results), Object.fromEntries(live.reported));
    this.host.emit({ event: "workflow.updated", run: structuredClone(live.run) });
  }
}

/** Why a run that is interrupted cannot be paused, edited or answered. */
function interruptedNote(run: WorkflowRun): string {
  return `${run.name} was interrupted when the app closed. Resume it first.`;
}

export interface Run {
  id: string;
  waitable: Waitable;
}
