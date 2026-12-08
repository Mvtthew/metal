// Routes questions between agents and the user. Pure bookkeeping: no SDK, no I/O.
// The router decides whether a question may be asked (cycles, budget), keeps its state and
// settles the asker's wait; delivering the question to its target is the caller's job.
import { localTime } from "./protocol";

export type QuestionState = "pending" | "answered" | "expired";

/** An agent, or the user (id "user"). */
export interface Party {
  id: string;
  name: string;
}

export const USER: Party = { id: "user", name: "the user" };

export interface RoutedQuestion {
  id: string;
  askerId: string;
  askerName: string;
  /** An agent id, or "user". */
  targetId: string;
  targetName: string;
  text: string;
  time: string;
  status: QuestionState;
  answer: string | null;
}

/** What the asker's wait ends with. */
export type Outcome = { ok: true; answer: string } | { ok: false; reason: string };

/** The question may not be asked. The message is written for the agent that tried. */
export class RouterError extends Error {}

/** Why a question left the pending state. */
export type Resolution = "answered" | "timeout" | "closed";

export interface RouterOptions {
  /** How long an asker waits for an answer. Wins over `limits`. Default 10 minutes. */
  timeoutMs?: number;
  /** Questions allowed per (asker, target) pair. Wins over `limits`. Default 5. */
  maxPerPair?: number;
  /** Live values, read at every ask so an edit applies to the next question. */
  limits?: () => { asksPerPair: number; askTimeoutMinutes: number };
  now?: () => string;
  /** The text before the counter in a question id (default "q"): ids are unique across sidecar runs when it holds the run. */
  idPrefix?: () => string;
  /** Called when a question leaves the pending state, whatever the reason. */
  onResolved?: (q: RoutedQuestion, how: Resolution, outcome: Outcome) => void;
  /** Called with the new total each time an ask is refused because it would wait in a cycle. */
  onCycleRefused?: (total: number) => void;
}

export const DEFAULT_TIMEOUT_MS = 10 * 60_000;
export const DEFAULT_MAX_PER_PAIR = 5;

function duration(ms: number): string {
  if (ms >= 60_000) {
    const m = Math.round(ms / 60_000);
    return `${m} minute${m === 1 ? "" : "s"}`;
  }
  const s = Math.max(1, Math.round(ms / 1000));
  return `${s} second${s === 1 ? "" : "s"}`;
}

export class Router {
  private questions = new Map<string, RoutedQuestion>();
  private settle = new Map<string, (o: Outcome) => void>();
  private timers = new Map<string, ReturnType<typeof setTimeout>>();
  private perPair = new Map<string, number>();
  private next = 1;

  /** The next question gets at least this number: a project that continues a run keeps the ids of its earlier questions apart. */
  seed(next: number) {
    this.next = Math.max(this.next, next);
  }
  private cyclesRefused = 0;
  private readonly now: () => string;

  constructor(private opts: RouterOptions = {}) {
    this.now = opts.now ?? (() => localTime());
  }

  /** Asks refused because of a wait cycle (not the budget), since this router was made. */
  get waitCyclesRefused(): number {
    return this.cyclesRefused;
  }

  private get timeoutMs(): number {
    const minutes = this.opts.limits?.().askTimeoutMinutes;
    return this.opts.timeoutMs ?? (minutes !== undefined ? minutes * 60_000 : DEFAULT_TIMEOUT_MS);
  }

  private get maxPerPair(): number {
    return this.opts.maxPerPair ?? this.opts.limits?.().asksPerPair ?? DEFAULT_MAX_PER_PAIR;
  }

  /**
   * Registers a pending question. Throws RouterError when it would wait in a cycle or exceed the
   * budget. `outcome` settles when the question is answered, expires, or either side closes.
   */
  ask(asker: Party, target: Party, text: string): { question: RoutedQuestion; outcome: Promise<Outcome> } {
    if (!text.trim()) throw new RouterError("the question is empty");
    if (asker.id === target.id) throw new RouterError("you cannot ask yourself");
    const maxPerPair = this.maxPerPair;
    const timeoutMs = this.timeoutMs;
    const pair = `${asker.id}>${target.id}`;
    if ((this.perPair.get(pair) ?? 0) >= maxPerPair) {
      throw new RouterError(
        `You have already asked ${target.name} ${maxPerPair} questions. Decide with what you know, or report what is missing.`,
      );
    }
    const path = this.waitPath(target.id, asker.id);
    if (path) {
      this.cyclesRefused++;
      this.opts.onCycleRefused?.(this.cyclesRefused);
      const direct = this.pendingFor(asker.id).find((q) => q.askerId === target.id);
      throw new RouterError(
        `${path.slice(0, -1).join(" waits for ")} waits for an answer from you, so asking ${target.name} would deadlock.` +
          (direct ? ` Answer its question ${direct.id} with reply instead.` : " Decide yourself or ask someone else."),
      );
    }
    this.perPair.set(pair, (this.perPair.get(pair) ?? 0) + 1);
    const question: RoutedQuestion = {
      id: `${this.opts.idPrefix?.() ?? "q"}${this.next++}`,
      askerId: asker.id,
      askerName: asker.name,
      targetId: target.id,
      targetName: target.name,
      text,
      time: this.now(),
      status: "pending",
      answer: null,
    };
    this.questions.set(question.id, question);
    const outcome = new Promise<Outcome>((res) => this.settle.set(question.id, res));
    this.timers.set(
      question.id,
      setTimeout(
        () => this.finish(question, "expired", { ok: false, reason: `No answer came from ${target.name} within ${duration(timeoutMs)}.` }, "timeout"),
        timeoutMs,
      ),
    );
    return { question, outcome };
  }

  /** Answers a pending question addressed to `callerId`. */
  reply(callerId: string, questionId: string, answer: string): RoutedQuestion {
    const q = this.questions.get(questionId);
    if (!q) throw new RouterError(`There is no question ${questionId}.`);
    if (q.targetId !== callerId) throw new RouterError(`Question ${questionId} was not addressed to you.`);
    if (q.status !== "pending") {
      throw new RouterError(
        q.status === "expired" ? `Question ${questionId} has expired; nobody is waiting for an answer.` : `Question ${questionId} is already answered.`,
      );
    }
    if (!answer.trim()) throw new RouterError("the answer is empty");
    this.finish(q, "answered", { ok: true, answer }, "answered");
    return q;
  }

  /**
   * An agent is done. Questions it was asked fail with "<name> has finished"; questions it asked
   * are dropped. Returns every question that changed.
   */
  agentClosed(agentId: string): RoutedQuestion[] {
    const hit: RoutedQuestion[] = [];
    for (const q of [...this.questions.values()]) {
      if (q.status !== "pending") continue;
      if (q.targetId === agentId) {
        this.finish(q, "expired", { ok: false, reason: `${q.targetName} has finished` }, "closed");
        hit.push(q);
      } else if (q.askerId === agentId) {
        this.finish(q, "expired", { ok: false, reason: `${q.askerName} has finished` }, "closed");
        hit.push(q);
      }
    }
    return hit;
  }

  get(id: string): RoutedQuestion | undefined {
    return this.questions.get(id);
  }

  all(): RoutedQuestion[] {
    return [...this.questions.values()];
  }

  /** Pending questions addressed to this party, oldest first. */
  pendingFor(targetId: string): RoutedQuestion[] {
    return this.all().filter((q) => q.status === "pending" && q.targetId === targetId);
  }

  /** Clears the timers; for tests and shutdown. */
  dispose() {
    for (const t of this.timers.values()) clearTimeout(t);
    this.timers.clear();
  }

  // ---- internals -----------------------------------------------------------

  private finish(q: RoutedQuestion, status: "answered" | "expired", outcome: Outcome, how: Resolution) {
    if (q.status !== "pending") return;
    q.status = status;
    q.answer = outcome.ok ? outcome.answer : null;
    const timer = this.timers.get(q.id);
    if (timer) clearTimeout(timer);
    this.timers.delete(q.id);
    const settle = this.settle.get(q.id);
    this.settle.delete(q.id);
    settle?.(outcome);
    this.opts.onResolved?.(q, how, outcome);
  }

  /** Names along a chain of pending questions from `from` to `to` (each waits on the next), or null. */
  private waitPath(from: string, to: string): string[] | null {
    const seen = new Set<string>();
    const walk = (id: string, names: string[]): string[] | null => {
      if (id === to) return names;
      if (seen.has(id)) return null;
      seen.add(id);
      for (const q of this.questions.values()) {
        if (q.status === "pending" && q.askerId === id) {
          const found = walk(q.targetId, [...names, q.targetName]);
          if (found) return found;
        }
      }
      return null;
    };
    for (const q of this.questions.values()) {
      if (q.status === "pending" && q.askerId === from) {
        const found = walk(q.targetId, [q.askerName, q.targetName]);
        if (found) return found;
      }
    }
    return null;
  }
}
