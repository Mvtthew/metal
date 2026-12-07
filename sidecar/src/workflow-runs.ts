// Runs of workflows: starts the agents of steps as their needs are done, waits at gates, and keeps
// the run's state, log and stored copy. What to do next is decided by `decide` in workflow.ts.
import type { AgentSession, IncomingQuestion, Waitable } from "./agent";
import { clip } from "./permissions";
import { localTime, type Event, type Workflow, type WorkflowRun, type WorkflowRunStep, type WorkflowStepStatus } from "./protocol";
import type { Store } from "./store";
import { MAX_CHANGES, decide, failureNote, interruptRun, resultSources, runReport, runStatusText, stepMessage, wireResult } from "./workflow";

export interface RunsHost {
  emit(event: Event): void;
  store(): Store | null;
  /** Starts the agent of a step as a child of `parent`. Rejects with a message for the log when it cannot be started. */
  startStepAgent(parent: AgentSession, spec: { role: string; task: string; message: string; inWorktreeOf?: string; run: string; step: string }): Promise<AgentSession>;
  /** Stops an agent the way the user's Stop does, with the agents it started. */
  stopAgent(agent: AgentSession): void;
}

interface Live {
  run: WorkflowRun;
  parent: AgentSession;
  /** The full text each step reported. */
  results: Map<string, string>;
  /** The agent of each agent step that was started. */
  agents: Map<string, AgentSession>;
  /** Resolves with the report of the run when it has ended. */
  done: Promise<string>;
  finish: (text: string) => void;
}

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
      steps: workflow.steps.map((s) => ({ ...structuredClone(s), status: "pending", agentIds: [], startedAt: null, endedAt: null, result: null, note: null })),
      changes: [{ time, text: `${by.name} started run ${number} from the ${workflow.source} workflow ${workflow.name}` }],
    };
    const live: Live = { run, parent, results: new Map(), agents: new Map(), done, finish };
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

  /** An agent closed: the runs it is the parent of stop, since nobody is left to receive their results. */
  parentClosed(agent: AgentSession) {
    if (this.closed) return;
    for (const live of [...this.live.values()]) if (live.parent === agent) this.stopRun(live, `${agent.info.name} closed`);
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
    const d = decide(run.steps);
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
    for (const id of d.start) {
      const s = step(id);
      s.status = "running";
      s.startedAt = time;
      this.log(live, `${s.title} started`);
    }
    if (d.over) {
      run.status = d.over;
      run.endedAt = time;
      run.note = d.over === "failed" ? failureNote(run.steps) : null;
      live.finish(runReport(run, live.results));
    }
    this.save(live);
    for (const id of d.start) void this.runStep(live, id);
  }

  /** Starts the agent of a step and follows it to its end. */
  private async runStep(live: Live, stepId: string) {
    await Promise.resolve(); // never act inside the loop of `advance`
    const step = live.run.steps.find((s) => s.id === stepId)!;
    let agent: AgentSession;
    try {
      const sources = resultSources(live.run.steps, step.id).filter((id) => live.results.has(id));
      const message = stepMessage(
        step.prompt,
        live.run.input,
        sources.map((id) => ({ title: live.run.steps.find((s) => s.id === id)!.title, result: live.results.get(id)! })),
      );
      let inWorktreeOf: string | undefined;
      if (step.inWorktreeOf) {
        inWorktreeOf = live.agents.get(step.inWorktreeOf)?.info.id;
        if (!inWorktreeOf) throw new Error(`the agent of step "${step.inWorktreeOf}" is not known`);
      }
      agent = await this.host.startStepAgent(live.parent, { role: step.role!, task: step.prompt, message, inWorktreeOf, run: live.run.id, step: step.id });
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
    void agent.finished.then((text) => this.agentFinished(live, step, agent, text));
  }

  private agentFinished(live: Live, step: WorkflowRunStep, agent: AgentSession, text: string) {
    if (this.closed || step.status !== "running") return;
    const status = agent.info.status;
    if (status === "done") this.settleStep(live, step, "done", null, text);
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
    this.log(live, status === "done" ? `${step.title} finished` : `${step.title} failed: ${note}`);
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
    this.host.store()?.saveWorkflowRun(live.run, Object.fromEntries(live.results));
    this.host.emit({ event: "workflow.updated", run: structuredClone(live.run) });
  }
}

export interface Run {
  id: string;
  waitable: Waitable;
}
