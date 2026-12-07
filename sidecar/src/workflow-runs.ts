// Runs of workflows: starts the agents of steps as their needs are done, waits at gates, and keeps
// the run's state, log and stored copy. What to do next is decided by `decide` in workflow.ts.
import type { AgentSession, IncomingQuestion, Waitable } from "./agent";
import { clip } from "./permissions";
import { localTime, type Event, type Workflow, type WorkflowEdit, type WorkflowItem, type WorkflowRun, type WorkflowRunStep, type WorkflowStepStatus } from "./protocol";
import type { Store } from "./store";
import { MAX_CHANGES, agentsToPause, agentsToResume, applyEdit, checkItems, clearEndedPauses, decide, failureNote, interruptRun, itemCount, itemsOutcome, itemsResult, newItems, resultSources, runReport, runStatusText, stepMessage, stepPauseError, pauseScope, wireResult } from "./workflow";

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
  /** Resumes a paused agent the way the user's Resume does. */
  resumeAgent(agent: AgentSession): Promise<void>;
  /** The names of the roles that exist. */
  roles(): ReadonlySet<string>;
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

  /** Runs that an earlier sidecar left running are stopped. Called once, when the store is opened. */
  recoverInterrupted() {
    this.host.store()?.interruptWorkflowRuns((run) => interruptRun(run, localTime()));
  }

  /** The newest runs of the project, newest first. */
  recent(limit = 20): WorkflowRun[] {
    return this.host.store()?.loadWorkflowRuns(limit).map((r) => r.run) ?? [];
  }

  /** Stops waiting and reacting: the sidecar is closing. The stored runs stay `running`, so the next open marks them interrupted. */
  shutdown() {
    this.closed = true;
  }

  start(workflow: Workflow, input: string, by: { agentId: string | null; name: string }, parent: AgentSession): Run {
    const store = this.host.store();
    if (!store) throw new Error("open a project first");
    const number = store.nextWorkflowNumber();
    const time = localTime();
    let finish!: (text: string) => void;
    const done = new Promise<string>((r) => (finish = r));
    const run: WorkflowRun = {
      id: `w${number}`,
      number,
      name: workflow.name,
      status: "running",
      input,
      startedBy: by,
      parentAgentId: parent.info.id,
      startedAt: time,
      endedAt: null,
      note: null,
      steps: workflow.steps.map((s) => ({ ...structuredClone(s), status: "pending", items: null, agentIds: [], startedAt: null, endedAt: null, result: null, note: null, paused: false })),
      changes: [{ time, text: `${by.name} started run ${number} from the ${workflow.source} workflow ${workflow.name}` }],
      paused: false,
    };
    const live: Live = { run, parent, results: new Map(), reported: new Map(), itemAgents: new Map(), agents: new Map(), done, finish };
    this.live.set(run.id, live);
    this.save(live);
    this.advance(live);
    return { id: run.id, waitable: this.waitableOf(live) };
  }

  /** What to wait for to see a run end. A run of an earlier process has ended already. */
  waitable(runId: string): Waitable {
    const live = this.live.get(runId);
    if (live) return this.waitableOf(live);
    const stored = this.host.store()?.loadWorkflowRun(runId);
    if (!stored) throw new Error(`there is no workflow run "${runId}"`);
    return { finished: Promise.resolve(runReport(stored.run, new Map(Object.entries(stored.results)))), owns: () => false, earlyText: () => "" };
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

  /** The user stops a run. One that has ended already is left alone. */
  stop(runId: string, note = "Stopped by you") {
    const live = this.live.get(runId);
    if (!live) {
      if (!this.host.store()?.loadWorkflowRun(runId)) throw new Error(`there is no workflow run "${runId}"`);
      return;
    }
    this.stopRun(live, note);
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
    return [...(own ? [own] : []), ...items].filter((a) => a.isOpen);
  }

  private async touchAgents(live: Live, stepId: string | null, op: "pause" | "resume") {
    const sessions = pauseScope(live.run.steps, stepId, op).flatMap((id) => this.openAgentsOf(live, id));
    const views = sessions.map((a) => ({ id: a.info.id, status: a.info.status }));
    const byId = new Map(sessions.map((a) => [a.info.id, a]));
    const ids = op === "pause" ? agentsToPause(views) : agentsToResume(views); // in the order they are to be touched
    await Promise.allSettled(ids.map((id) => (op === "pause" ? this.host.pauseAgent(byId.get(id)!) : this.host.resumeAgent(byId.get(id)!))));
  }

  /** An agent that starts for a step that is paused (or in a run that is) is paused as soon as it exists. */
  private pauseIfHeld(live: Live, step: WorkflowRunStep, agent: AgentSession) {
    if (live.run.paused || step.paused) void this.host.pauseAgent(agent).catch(() => {});
  }

  /** The user edits the steps of a run that have not started. Returns the id of the step added, changed, the new gate, or removed. */
  edit(runId: string, edit: WorkflowEdit): string {
    const live = this.live.get(runId);
    if (!live) {
      if (!this.host.store()?.loadWorkflowRun(runId)) throw new Error(`there is no workflow run "${runId}"`);
      throw new Error(`Run ${runId} is over.`);
    }
    if (live.run.status !== "running") throw new Error(`Run ${runId} is over.`);
    const result = applyEdit(live.run.steps, edit, { roles: this.host.roles(), reported: new Set(live.reported.keys()) });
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
    for (const live of [...this.live.values()]) if (live.parent === agent) this.stopRun(live, `${agent.info.name} closed`);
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
    return `Recorded ${itemCount(checked.items.length)}.`;
  }

  /** True when another step names the step in for_each. */
  private isSource(live: Live, stepId: string): boolean {
    return live.run.steps.some((s) => s.forEach === stepId);
  }

  // ---- engine ----------------------------------------------------------------

  private running(runId: string): Live {
    const live = this.live.get(runId);
    if (!live) {
      const stored = this.host.store()?.loadWorkflowRun(runId);
      if (!stored) throw new Error(`there is no workflow run "${runId}"`);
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
    }
    this.save(live);
    for (const id of d.start) {
      const s = step(id);
      if (!s.forEach) void this.runStep(live, id);
    }
    for (const s of eachSteps) for (const item of s.items!) void this.runItem(live, s, item);
    if (again) this.advance(live); // a step without items is done: what needs it may go on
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

  private settleStep(live: Live, step: WorkflowRunStep, status: "done" | "failed", note: string | null, result: string | null) {
    if (this.closed || step.status !== "running" || live.run.status !== "running") return;
    step.status = status;
    step.endedAt = localTime();
    step.note = note;
    if (result !== null) {
      live.results.set(step.id, result);
      step.result = wireResult(result);
    }
    if (status === "failed") this.log(live, `${step.title} failed: ${note}`);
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
    for (const s of run.steps) {
      if (s.status !== "pending" && s.status !== "running" && s.status !== "gate") continue;
      const agent = live.agents.get(s.id);
      if (s.status === "running" && agent?.isOpen) open.push(agent);
      for (const item of s.items ?? []) {
        if (item.status !== "pending" && item.status !== "running") continue;
        const itemAgent = live.itemAgents.get(itemKey(s.id, item.index));
        if (itemAgent?.isOpen) open.push(itemAgent);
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
    for (const agent of open) if (agent.isOpen) this.host.stopAgent(agent);
  }

  private waitableOf(live: Live): Waitable {
    const stepOf = (agentId: string) => live.run.steps.find((s) => s.agentIds.includes(agentId));
    return {
      finished: live.done,
      owns: (askerId) => stepOf(askerId) !== undefined,
      earlyText: (q: IncomingQuestion) => {
        const step = stepOf(q.askerId);
        const who = step ? `${q.askerName} (step ${step.title}) asks` : `Meanwhile ${q.askerName} asks`;
        return `Workflow run ${live.run.id} has not ended. ${who} (question ${q.id}): ${q.text}\nAnswer with reply (id "${q.id}"), then call workflow_status with run_id "${live.run.id}" and wait true to wait for the run again.`;
      },
    };
  }

  private log(live: Live, text: string) {
    live.run.changes.push({ time: localTime(), text });
    if (live.run.changes.length > MAX_CHANGES) live.run.changes.splice(0, live.run.changes.length - MAX_CHANGES);
  }

  private save(live: Live) {
    clearEndedPauses(live.run);
    this.host.store()?.saveWorkflowRun(live.run, Object.fromEntries(live.results));
    this.host.emit({ event: "workflow.updated", run: structuredClone(live.run) });
  }
}

export interface Run {
  id: string;
  waitable: Waitable;
}
