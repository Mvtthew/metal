// Shared set-up of the 1.1.0 chat tests: a project with a Master, an orchestrator whose SDK sessions are fakes, and builders for SDK messages.
import { Database } from "bun:sqlite";
import { afterEach, beforeEach, expect, spyOn } from "bun:test";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession, RESULT_BATCH_MS } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { Event as EventSchema, Snapshot, type Event } from "../src/protocol";

export const ROLE = (name: string, extra = "", tools = "report_result, reply", model = "claude-haiku-5-5") =>
  `---\nname: ${name}\nmodel: ${model}\ntools: [Read]\nmetal_tools: [${tools}]\n${extra}---\nYou are ${name}.\n`;

export interface FakeQuery {
  options: any;
  owner: AgentSession;
  closed: number;
  interrupts: number;
  stopped: string[];
  stopFails: boolean;
  /** What the fake does when interrupted: the turn ends with an error result, as the SDK's does. */
  endTurnOnInterrupt: boolean;
  [Symbol.asyncIterator](): AsyncIterator<never>;
  close(): void;
  interrupt(): Promise<void>;
  stopTask(id: string): Promise<void>;
}

export interface Chat {
  base: string;
  project: string;
  events: Event[];
  queries: FakeQuery[];
  orchestrators: Orchestrator[];
  make(): Orchestrator;
  /** An orchestrator that has the project open and a Master with an open session whose first turn has begun. */
  withMaster(): Promise<{ o: Orchestrator; master: AgentSession }>;
}

/** Registers the hooks and returns the state they fill. Call once at the top of a test file. */
export function useChat(): Chat {
  const spies: { mockRestore(): void }[] = [];
  let saved: string | undefined;
  const chat = { events: [], queries: [], orchestrators: [] } as unknown as Chat;

  beforeEach(() => {
    AgentSession.resultBatchDefault = 0; // a result wakes an idle Master at once, unless a test sets `resultBatchMs` (batching.test.ts)
    chat.base = mkdtempSync(join(tmpdir(), "metal-chat-"));
    chat.project = join(chat.base, "project");
    mkdirSync(join(chat.project, ".metal", "roles"), { recursive: true });
    mkdirSync(join(chat.base, "config", "workflows"), { recursive: true });
    writeFileSync(join(chat.base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${chat.base}"\n`);
    const roles = join(chat.project, ".metal", "roles");
    writeFileSync(join(roles, "master.md"), ROLE("master", "can_spawn: [worker]\n", "spawn_agent, report_result, reply"));
    writeFileSync(join(roles, "worker.md"), ROLE("worker"));
    saved = process.env.METAL_CONFIG_DIR;
    process.env.METAL_CONFIG_DIR = join(chat.base, "config");
    process.env.METAL_REGISTRY_FILE = join(chat.base, "no-builtin-registry.toml");
    chat.events = [];
    chat.queries = [];
    chat.orchestrators = [];
    spies.push(
      spyOn(AgentSession.prototype as any, "openSession").mockImplementation(function (this: AgentSession, options: unknown) {
        const fake: FakeQuery = {
          options,
          owner: this,
          closed: 0,
          interrupts: 0,
          stopped: [],
          stopFails: false,
          endTurnOnInterrupt: true,
          [Symbol.asyncIterator]: () => ({ next: () => new Promise<never>(() => {}) }),
          close() {
            fake.closed += 1;
          },
          async interrupt() {
            fake.interrupts += 1;
            if (fake.endTurnOnInterrupt) (fake.owner as any).handle({ type: "result", subtype: "error_during_execution" });
          },
          async stopTask(id: string) {
            if (fake.stopFails) throw new Error("no such task");
            fake.stopped.push(id);
          },
        };
        chat.queries.push(fake);
        return fake;
      }),
    );
    chat.make = () => {
      const o = new Orchestrator((e) => chat.events.push(e), {
        watch: { worktreePollMs: 50, notesDebounceMs: 30 },
        probe: async (_a, state) => {
          state.ok = true;
          state.checked = true;
        },
      });
      chat.orchestrators.push(o);
      return o;
    };
    chat.withMaster = async () => {
      const o = chat.make();
      o.openProject(chat.project);
      await o.sendToMaster("hello");
      const master = sessions(o).get(o.snapshot().agents[0]!.id)!;
      sdk.init(master, "sess-1");
      return { o, master };
    };
  });

  afterEach(() => {
    // Every event the sidecar sent and every snapshot it can make are valid on the wire.
    for (const e of chat.events) EventSchema.parse(e);
    for (const o of chat.orchestrators) {
      Snapshot.parse(o.snapshot());
      o.shutdown();
    }
    for (const s of spies.splice(0)) s.mockRestore();
    AgentSession.resultBatchDefault = RESULT_BATCH_MS;
    if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
    else process.env.METAL_CONFIG_DIR = saved;
    delete process.env.METAL_REGISTRY_FILE;
  });

  return chat;
}

export const sessions = (o: Orchestrator) => (o as any).agents as Map<string, AgentSession>;
/** What was pushed into the agent's SDK input and not consumed (the fake query does not read it): the message contents. */
export const inputs = (a: AgentSession) => ((a as any).input.items as { message: { content: unknown } }[]).map((m) => m.message.content);
export const feed = (a: AgentSession, m: unknown) => (a as any).handle(m);
export const userLines = (a: AgentSession) => a.events.filter((e) => e.kind === "user");
export const queueEvents = (events: Event[], agentId: string) => events.filter((e) => e.event === "agent.queue" && e.agentId === agentId) as Extract<Event, { event: "agent.queue" }>[];
export const lastQueue = (events: Event[], agentId: string) => queueEvents(events, agentId).at(-1)?.items.map((i) => i.text);

/** Builders for the messages the SDK sends. */
export const sdk = {
  init: (a: AgentSession, id: string) => feed(a, { type: "system", subtype: "init", apiKeySource: "none", session_id: id }),
  result: (a: AgentSession, subtype = "success") => feed(a, { type: "result", subtype }),
  text: (a: AgentSession, id: string, text: string) => feed(a, { type: "assistant", parent_tool_use_id: null, message: { id, content: [{ type: "text", text }] } }),
  tool: (a: AgentSession, id: string, callId: string, name: string, input: unknown, msgId = "msg_tool") =>
    feed(a, { type: "assistant", parent_tool_use_id: null, message: { id: msgId, content: [{ type: "tool_use", id: callId, name, input }] } }),
  toolResult: (a: AgentSession, callId: string, content: unknown, isError = false) =>
    feed(a, { type: "user", message: { content: [{ type: "tool_result", tool_use_id: callId, content, is_error: isError }] } }),
  stream: (a: AgentSession, event: unknown, extra: Record<string, unknown> = {}) => feed(a, { type: "stream_event", event, parent_tool_use_id: null, ...extra }),
  blockStart: (a: AgentSession, msg: string, index: number, type = "text") => sdk.stream(a, { type: "content_block_start", index, content_block: { type } }, { api_message_id: msg }),
  delta: (a: AgentSession, msg: string, index: number, text: string, type = "text_delta") =>
    sdk.stream(a, { type: "content_block_delta", index, delta: type === "text_delta" ? { type, text } : { type, thinking: text } }, { api_message_id: msg }),
  system: (a: AgentSession, subtype: string, rest: Record<string, unknown>) => feed(a, { type: "system", subtype, ...rest }),
};

/** The rows of a table in the project's state database. */
export function rowsOf(project: string, sql: string): any[] {
  const db = new Database(join(project, ".metal", "state.db"), { readonly: true });
  try {
    return db.query(sql).all() as any[];
  } finally {
    db.close();
  }
}

/** The agent ends its turn the way the SDK says it: a success result. */
export function endTurn(a: AgentSession) {
  sdk.result(a);
  expect(a.info.status === "idle" || a.info.status === "running").toBe(true);
}

/** Polls until `f` returns something truthy (at most `ms`), then returns it; throws with `what` otherwise. For tests that wait for a timer. */
export async function until<T>(what: string, f: () => T | undefined | false | null, ms = 3000): Promise<T> {
  const end = Date.now() + ms;
  for (;;) {
    const v = f();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await Bun.sleep(5);
  }
}
