import { tmpdir } from "node:os";
import { beforeEach, expect, spyOn, test } from "bun:test";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentSession } from "../src/agent";
import { MAX_TIMER_WAKES, NUDGE } from "../src/agent";
import type { Orchestrator } from "../src/orchestrator";
import { inputs, lastQueue, ROLE, rowsOf, sdk, sessions, until, useChat } from "./chat-harness";

// A parent waits for a child whose result is still on its way (the child settled, its worktree is being closed); a result for
// a parent that ended is written down; input for an agent that ends is kept and its senders are told; an agent that has
// reported still reads what waits for it.

const chat = useChat();

beforeEach(() => {
  const roles = join(chat.project, ".metal", "roles");
  writeFileSync(join(roles, "master.md"), ROLE("master", "can_spawn: [worker, lead]\n", "spawn_agent, report_result, reply"));
  writeFileSync(join(roles, "lead.md"), ROLE("lead", "can_spawn: [worker]\n", "spawn_agent, report_result, reply"));
});

async function spawn(o: Orchestrator, parent: AgentSession, role = "worker"): Promise<AgentSession> {
  const c = (await o.spawnChild(parent, role, "do it")) as AgentSession;
  sdk.init(c, `sess-${c.info.id}`);
  return c;
}

const idleMaster = async () => {
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  expect(master.info.status).toBe("idle");
  return { o, master };
};

/** A promise the test settles by hand. */
function deferred<T>() {
  let resolve!: (v: T) => void;
  const promise = new Promise<T>((r) => (resolve = r));
  return { promise, resolve };
}

/** The child has a branch, and what Metal does when it closes (the note about its worktree) waits for the test. */
function slowClose(o: Orchestrator, child: AgentSession) {
  const gate = deferred<string>();
  spyOn(o as any, "worktreeClosing").mockReturnValue(gate.promise);
  child.info.branch = "metal/run-1/worker-1";
  return gate;
}

const noteLines = (a: AgentSession) => a.events.filter((e) => e.kind === "system").map((e) => e.text);

// ---- (a) the gap between a child's end and its result -----------------------------------------------------

test("a parent whose turn ends while its child's result is on the way waits for it: not nudged, not closed, and it gets the result", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  const w = await spawn(o, lead);
  const gate = slowClose(o, w);
  w.reportResult("R1");
  sdk.result(w); // the child settles; its result waits for the closing note
  expect(w.info.status).toBe("done");
  expect(o.openWork(lead)).toEqual([{ label: "Worker #1", blocks: true }]); // settled, not delivered: still counted
  const before = inputs(lead).length;
  sdk.result(lead); // the parent's turn ends in the gap
  expect(lead.info).toMatchObject({ status: "idle", now: "waiting for Worker #1" });
  expect(inputs(lead).slice(before)).toEqual([]); // no nudge
  expect(inputs(lead)).not.toContain(NUDGE);
  gate.resolve("Worktree: branch metal/run-1/worker-1, 1 commit ahead of main.");
  await w.finished;
  await Bun.sleep(1);
  expect(inputs(lead).slice(before)).toEqual(["[Result from Worker #1 (reported)]\nR1\n\nWorktree: branch metal/run-1/worker-1, 1 commit ahead of main."]);
  expect(lead.info.status).toBe("running");
  expect(o.openWork(lead)).toEqual([]);
  lead.reportResult("all done");
  sdk.result(lead);
  expect(lead.info.status).toBe("done");
  expect(await lead.finished).toBe("all done");
});

test("report_result of the parent is refused while the settled child's result is on the way", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  const w = await spawn(o, lead);
  const gate = slowClose(o, w);
  w.reportResult("R1");
  sdk.result(w);
  expect(lead.reportResult("early")).toStartWith("Not recorded: still open: Worker #1.");
  gate.resolve("");
  await w.finished;
});

test("the owner's closing note is waited for 5 s at most; a sharer's result does not wait for its worktree at all", async () => {
  const { o, master } = await idleMaster();
  (o as any).opts.worktrees = { closeNoteMs: 40 };
  const cleaning = deferred<boolean>(); // a cleanup that is stuck behind other git work
  const fake = {
    get: (branch: string) => ({ branch, base: "main", agentId: owner.info.id, path: tmpdir(), agent: "x", runId: "run-1" }),
    cleanup: () => cleaning.promise,
    inspect: async () => ({ ahead: 1, dirty: false, junk: false }),
    list: async () => [],
    invalidate: () => {},
    featureOf: () => undefined,
  };
  let owner!: AgentSession;
  const real = (o as any).worktrees;
  (o as any).worktrees = fake;
  try {
    const lead = await spawn(o, master, "lead");
    owner = await spawn(o, lead);
    owner.info.branch = "metal/run-1/worker-1";
    const sharer = await spawn(o, lead);
    sharer.info.branch = "metal/run-1/worker-1"; // in_worktree_of: the row belongs to `owner`

    sharer.reportResult("S");
    sdk.result(sharer);
    await sharer.finished; // at once, although the cleanup is stuck
    await Bun.sleep(1);
    expect(lead.pendingInput()).toEqual(["[Result from Worker #2 (reported)]\nS"]); // Lead's turn is open: the result waits in its inbox

    const started = Date.now();
    owner.reportResult("O");
    sdk.result(owner);
    expect(await owner.finished).toBe("O"); // no note: it took longer than the limit
    expect(Date.now() - started).toBeGreaterThanOrEqual(30);
    expect(owner.closingNote).toBeNull();
    expect(chat.events.some((e) => e.event === "log" && e.level === "warn" && e.message.includes("took longer than"))).toBe(true);
    cleaning.resolve(false); // the clean-up goes on in the background and ends without anyone waiting
    await Bun.sleep(5);
  } finally {
    (o as any).worktrees = real;
  }
});

// ---- (b) a result for a parent that has ended ---------------------------------------------------------------

test("a result for a parent that ended is recorded as not delivered, in the parent's log and the app's", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  const w = await spawn(o, lead);
  const gate = slowClose(o, w);
  w.reportResult("R1");
  sdk.result(w); // settled, result on the way
  lead.stop("stopped for the test"); // the parent ends in the gap; the settled child is not stopped again
  expect(w.info.status).toBe("done");
  gate.resolve("");
  await w.finished;
  await Bun.sleep(1);
  expect(noteLines(lead)).toContain("Result from Worker #1 was not delivered: Lead #1 had ended");
  expect(chat.events.some((e) => e.event === "log" && e.level === "warn" && e.message === "Result from Worker #1 was not delivered: Lead #1 had ended")).toBe(true);
  expect(lead.pendingInput()).toEqual([]);
  expect((o as any).awaited.has(lead)).toBe(false); // nothing is left to wait for
});

test("a parent that stops a child gets no message and no note; a parent that ends stops its open children without a trace", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  const a = await spawn(o, lead);
  const b = await spawn(o, lead);
  o.messageChild(lead, "Worker #1", "never mind"); // a message from the parent that the child does not read
  const before = inputs(lead).length;
  o.stopChild(lead, "Worker #1");
  expect(a.info.status).toBe("stopped");
  lead.stop("done with it");
  expect(b.info.status).toBe("stopped");
  await Bun.sleep(5);
  expect(inputs(lead).slice(before)).toEqual([]);
  expect(lead.pendingInput()).toEqual([]);
  expect(noteLines(lead).filter((t) => t.includes("not delivered"))).toEqual([]);
  expect((o as any).awaited.size).toBe(0);
});

// ---- (c) input for an agent that ends -----------------------------------------------------------------------

test("input queued for an agent that ends is kept in its pending input; the agents that sent it are told, the user's messages are reported", async () => {
  const { o, master } = await idleMaster();
  const w = await spawn(o, master); // its first turn is open
  w.receive("Message from Master", "use the other file", "Master"); // inbox
  w.sendFromUser("and one more thing", [], false); // the user's queue
  expect(lastQueue(chat.events, w.info.id)).toEqual(["and one more thing"]);
  const before = inputs(master).length;
  sdk.result(w, "error_max_turns"); // a failed turn: nothing is delivered, the agent ends
  expect(w.info.status).toBe("error");
  expect(w.queueItems()).toEqual([]);
  expect(lastQueue(chat.events, w.info.id)).toEqual([]);
  expect(w.pendingInput()).toEqual(["[Message from Master]\nuse the other file", "and one more thing"]);
  // the sender is told, in its own inbox (Master is idle: it starts a turn with it)
  expect(inputs(master).slice(before)[0]).toBe("[Not delivered: Worker #1 has ended. message_agent reopens it.]");
  expect(master.events.filter((e) => e.from === "Metal").at(-1)!.text).toBe("Not delivered: Worker #1 has ended. message_agent reopens it.");
  // the user's message is reported the way the app reports problems, and in the agent's own log
  expect(chat.events.some((e) => e.event === "log" && e.level === "warn" && e.message.startsWith("A message you queued for Worker #1 was not delivered"))).toBe(true);
  expect(w.events.some((e) => e.kind === "error" && e.text.includes("not delivered"))).toBe(true);

  // it was saved with the agent: a restart reads it back
  const id = w.info.id;
  o.shutdown();
  chat.orchestrators.splice(chat.orchestrators.indexOf(o), 1);
  const o2 = chat.make();
  o2.openProject(chat.project);
  expect(sessions(o2).get(id)!.pendingInput()).toEqual(["[Message from Master]\nuse the other file", "and one more thing"]);
});

test("only an agent that is still open is told, and Metal's own notes are not answered", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  const w = await spawn(o, lead);
  w.receive("Message from Metal", "a note", "Metal");
  w.receive("Message from Lead #1", "hello", "Lead #1");
  const leadBefore = inputs(lead).length;
  const masterBefore = inputs(master).length;
  w.stop("stopped for the test");
  expect(w.pendingInput()).toHaveLength(2);
  // Lead #1 is told once; Master is not involved (a stopped child's result goes to Lead #1)
  expect(inputs(lead).slice(leadBefore)).toEqual([]); // its turn is open: the note waits in its inbox
  expect(lead.pendingInput().filter((p) => p.startsWith("[Not delivered"))).toEqual(["[Not delivered: Worker #1 has ended. message_agent reopens it.]"]);
  expect(inputs(master).slice(masterBefore)).toEqual([]);
});

// ---- (d) an agent that has reported still reads what waits for it ---------------------------------------------

test("an agent that reported and has input waiting gets it in one more turn before it settles; a second report replaces the first", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  expect(lead.reportResult("first")).toBe("Result recorded. End your turn now.");
  lead.receive("Question q1.1 from Master", "one more thing?", "Master"); // arrives during the turn
  const before = inputs(lead).length;
  sdk.result(lead);
  expect(lead.info.status).toBe("running"); // not settled
  expect(inputs(lead).slice(before)).toEqual(["[Question q1.1 from Master]\none more thing?"]);
  expect(lead.pendingInput()).toEqual([]);
  expect(lead.reportResult("second")).toBe("Result recorded. End your turn now.");
  sdk.result(lead);
  expect(lead.info).toMatchObject({ status: "done", now: "finished" });
  expect(await lead.finished).toBe("second"); // the last report is the result
});

test("without a second report, the first one stands after the extra turn", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  lead.reportResult("first");
  lead.receive("Message from Master", "fyi", "Master");
  sdk.result(lead);
  expect(lead.info.status).toBe("running");
  sdk.result(lead); // the extra turn ends without a report
  expect(lead.info.status).toBe("done");
  expect(await lead.finished).toBe("first");
  expect(inputs(lead)).not.toContain(NUDGE);
});

test("an agent that reported and whose turn failed settles with its input kept, not delivered", async () => {
  const { o, master } = await idleMaster();
  const lead = await spawn(o, master, "lead");
  lead.reportResult("first");
  lead.receive("Message from Master", "fyi", "Master");
  sdk.result(lead, "error_max_turns");
  expect(lead.info.status).toBe("error");
  expect(lead.pendingInput()).toEqual(["[Message from Master]\nfyi"]);
});

// ---- (e) the wait tool ---------------------------------------------------------------------------------------

/** A worker of the Master whose first turn is open. */
const worker = async () => {
  const { o, master } = await idleMaster();
  return { o, master, w: await spawn(o, master) };
};
const timerLines = (a: AgentSession) => inputs(a).filter((i) => typeof i === "string" && /^\[(Timer|Wait expired)\]/.test(i));

test("the wait tool exists for a role with report_result and takes a reason and minutes", async () => {
  const { w } = await worker();
  const tools = ((w as any).metalServer().instance as any)._registeredTools as Record<string, { description: string; handler: (a: any, x: any) => Promise<any> }>;
  expect(Object.keys(tools)).toContain("wait");
  expect(tools.wait!.description).toBe("Wait without spending tokens. Call it once, as the last thing in your turn, then end the turn: you are woken by any message, or after `minutes` if given. Do not check again or call wait again in the same turn; check when you are woken.");
  const res = await tools.wait!.handler({ reason: "the CI run", minutes: 30 }, {});
  expect(res.isError).toBeUndefined();
  expect(res.content[0].text).toStartWith("Waiting for the CI run.");
  expect(w.info.waiting).toMatchObject({ reason: "the CI run" });
  expect(w.info.waiting!.until).toMatch(/^\d{4}-\d\d-\d\dT/);
});

test("a wait idles the agent at the end of its turn: no nudge, no close; the app is told what for and until when", async () => {
  const { w } = await worker();
  w.waitCall("the benchmark", 30);
  expect(w.info.waiting?.reason).toBe("the benchmark");
  const before = inputs(w).length;
  sdk.result(w);
  expect(w.info).toMatchObject({ status: "idle", now: "waiting for the benchmark" });
  expect(inputs(w).slice(before)).toEqual([]);
  const updated = chat.events.filter((e) => e.event === "agent.updated" && e.agent.id === w.info.id).at(-1) as any;
  expect(updated.agent.waiting.reason).toBe("the benchmark");
  expect(updated.agent.waiting.until).toBe(w.info.waiting!.until);
  sdk.result(w); // a second turn end changes nothing
  expect(w.info.status).toBe("idle");
});

test("a leading \"waiting for\" / \"wait for\" / \"waiting on\" and a trailing full stop are dropped from the reason", async () => {
  const { w } = await worker();
  for (const [given, shown] of [
    ["waiting for ready.txt to appear", "ready.txt to appear"],
    ["Waiting for the CI run.", "the CI run"],
    ["WAIT FOR an answer...", "an answer"],
    ["  waiting on the deploy. ", "the deploy"],
    ["the benchmark", "the benchmark"],
    ["waiting for", "waiting for"], // nothing left: the reason as given
    ["waiting forever for a reply", "waiting forever for a reply"], // not a lead-in
  ] as const) {
    const answer = w.waitCall(given, 30);
    expect(w.info.waiting?.reason).toBe(shown);
    expect(w.waitState()?.reason).toBe(shown);
    expect(answer).toStartWith(`Waiting for ${shown}. End your turn now`);
    sdk.result(w); // the turn ends: the next call is the first of a new turn
    expect(w.info.now).toBe(`waiting for ${shown}`);
    w.sendFromUser("go on", [], false);
  }
});

test("from the second wait call in a turn the result tells the model to end its turn; the last call still wins; a new turn counts again", async () => {
  const { w } = await worker();
  const again = "You already called wait in this turn. End your turn now; check again when you are woken.";
  expect(w.waitCall("the first", 10)).toStartWith("Waiting for the first.");
  expect(w.waitCall("the second", 20)).toBe(again);
  expect(w.waitCall("the third", 30)).toBe(again);
  expect(w.waitState()).toMatchObject({ reason: "the third", span: 30, timed: true });
  expect(w.info.waiting?.reason).toBe("the third");
  sdk.result(w);
  expect(w.info).toMatchObject({ status: "idle", now: "waiting for the third" });
  w.sendFromUser("wake up", [], false);
  expect(w.waitCall("the fourth", 5)).toStartWith("Waiting for the fourth."); // a new turn
  expect(w.waitCall("the fifth", 5)).toBe(again);
});

test("a wait without minutes shows no time", async () => {
  const { w } = await worker();
  const answer = w.waitCall("an answer from the user");
  expect(answer).toStartWith("Waiting for an answer from the user.");
  expect(w.info.waiting).toEqual({ reason: "an answer from the user", until: null });
});

test("the timer wakes the agent through the gate: refused, it keeps the wake until a slot is free; then it gets the timer message", async () => {
  const { o, w } = await worker();
  w.waitCall("the CI run", 0.001); // 60 ms
  sdk.result(w);
  expect(w.info.now).toBe("waiting for the CI run");
  const gate = spyOn(o as any, "mayWake").mockReturnValue(false);
  await until("the refused wake", () => w.info.now === "has input, waits for a slot");
  expect(gate).toHaveBeenCalled();
  expect(timerLines(w)).toEqual([]); // nothing was sent
  expect(w.events.at(-1)).toMatchObject({ kind: "user", from: "Metal" });
  expect(w.events.at(-1)!.text).toBe("Timer: the CI run: 0.001 min have passed.");
  gate.mockRestore();
  w.wakeNow();
  expect(timerLines(w)).toEqual(["[Timer] the CI run: 0.001 min have passed."]);
  expect(w.info).toMatchObject({ status: "running", waiting: null });
});

test("a timer wake on a free slot starts the turn", async () => {
  const { w } = await worker();
  w.waitCall("the CI run", 0.001);
  sdk.result(w);
  await until("the timer message", () => timerLines(w).length > 0);
  expect(timerLines(w)).toEqual(["[Timer] the CI run: 0.001 min have passed."]);
  expect(w.info.status).toBe("running");
});

test("a message ends the wait and its timer: an agent's note, the user's message", async () => {
  const { o, master, w } = await worker();
  w.waitCall("the CI run", 0.001);
  sdk.result(w);
  w.receive("Message from Master", "stop waiting, it is green", "Master");
  expect(w.info).toMatchObject({ status: "running", waiting: null });
  expect(inputs(w).at(-1)).toBe("[Message from Master]\nstop waiting, it is green");
  expect(w.waitState()).toBeNull();
  await Bun.sleep(100); // the old timer would have fired by now
  expect(timerLines(w)).toEqual([]);

  const second = await spawn(o, master);
  second.waitCall("an answer", 10);
  sdk.result(second);
  second.sendFromUser("here is the answer", [], false);
  expect(second.info).toMatchObject({ status: "running", waiting: null });
  expect(second.waitState()).toBeNull();
});

test("a message that arrives in the turn of the wait call goes out at its end and clears the wait", async () => {
  const { w } = await worker();
  w.waitCall("the CI run", 30);
  w.receive("Message from Master", "never mind", "Master"); // the turn is open: waits in the inbox
  const before = inputs(w).length;
  sdk.result(w);
  expect(inputs(w).slice(before)).toEqual(["[Message from Master]\nnever mind"]);
  expect(w.info).toMatchObject({ status: "running", waiting: null });
});

test("minutes above the limit are cut and the tool result says so; the limit is a setting", async () => {
  const { o, w } = await worker();
  o.limits.maxWaitMinutes = 5;
  const answer = w.waitCall("the deploy", 60);
  expect(answer).toContain("60 minutes is more than the limit: cut to 5.");
  expect(w.waitState()).toMatchObject({ span: 5, timed: true });
  expect(w.waitState()!.expiresMs - Date.now()).toBeGreaterThan(4.9 * 60_000);
  expect(w.waitState()!.expiresMs - Date.now()).toBeLessThanOrEqual(5 * 60_000);
  expect(w.waitCall("the deploy", 3)).not.toContain("cut");
  expect(w.waitState()!.span).toBe(3);
  o.setLimit("global", "maxWaitMinutes", null, 7);
  expect(o.limits.maxWaitMinutes).toBe(7);
});

test("a wait without minutes expires after the limit and wakes the agent with [Wait expired]", async () => {
  const { o, w } = await worker();
  spyOn(o, "maxWaitMinutes").mockReturnValue(0.001); // the limit is whole minutes; the host answers a few milliseconds here
  w.waitCall("the user's answer");
  sdk.result(w);
  await until("the expiry", () => timerLines(w).length > 0);
  expect(timerLines(w)).toEqual(["[Wait expired] the user's answer: no message came in 0.001 min."]);
  expect(w.info.status).toBe("running");
});

test("report_result clears a wait; wait is refused once the agent has reported", async () => {
  const { w } = await worker();
  w.waitCall("the CI run", 30);
  expect(w.reportResult("done")).toBe("Result recorded. End your turn now.");
  expect(w.info.waiting).toBeNull();
  expect(w.waitState()).toBeNull();
  const refused = w.waitCall("more", 5);
  expect(refused).toStartWith("Not waiting: you have already reported");
  expect(w.waitState()).toBeNull();
  sdk.result(w);
  expect(w.info).toMatchObject({ status: "done", ending: "reported" });
});

test(`${MAX_TIMER_WAKES} timer wakes in a row in which the agent called nothing but wait end it without a report`, async () => {
  const { w } = await worker();
  const fire = () => (w as any).fireWait((w as any).waiting);
  w.waitCall("the CI run", 30);
  sdk.result(w);
  for (let i = 1; i < MAX_TIMER_WAKES; i++) {
    fire();
    expect(w.info.status).toBe("running");
    sdk.tool(w, "m", `w${i}`, "mcp__metal__wait", { reason: "the CI run", minutes: 30 }); // only wait
    w.waitCall("the CI run", 30);
    sdk.result(w);
    expect(w.info).toMatchObject({ status: "idle", now: "waiting for the CI run" });
  }
  fire();
  w.waitCall("the CI run", 30);
  sdk.result(w); // the 20th
  expect(w.info.status).toBe("done");
  expect(w.info.now).toContain("waited too long");
  expect(w.info.ending).toBe("unreported");
  expect(w.info.waiting).toBeNull();
});

test("a timer turn in which the agent used another tool, or a message of any kind, starts the count over", async () => {
  const { w } = await worker();
  const fire = () => (w as any).fireWait((w as any).waiting);
  w.waitCall("poll", 30);
  sdk.result(w);
  for (let i = 0; i < MAX_TIMER_WAKES - 1; i++) {
    fire();
    w.waitCall("poll", 30);
    sdk.result(w);
  }
  expect((w as any).timerStreak).toBe(MAX_TIMER_WAKES - 1);
  fire();
  sdk.tool(w, "m", "t1", "Bash", { command: "gh run view" }); // it did something
  w.waitCall("poll", 30);
  sdk.result(w);
  expect(w.info.status).toBe("idle");
  expect((w as any).timerStreak).toBe(0);
  for (let i = 0; i < 5; i++) {
    fire();
    w.waitCall("poll", 30);
    sdk.result(w);
  }
  expect((w as any).timerStreak).toBe(5);
  w.receive("Message from Master", "hello", "Master"); // a message of any kind
  sdk.result(w); // not a wait this time: nudged
  expect((w as any).timerStreak).toBe(0);
});

// ---- (f) restart --------------------------------------------------------------------------------------------

/** The app closes and opens again; the agent `id` is resumed and its session sent nothing yet. */
async function restartAndResume(o: Orchestrator, id: string) {
  o.shutdown();
  chat.orchestrators.splice(chat.orchestrators.indexOf(o), 1);
  const o2 = chat.make();
  o2.openProject(chat.project);
  const again = sessions(o2).get(id)!;
  expect(again.info.status).toBe("interrupted");
  await o2.resumeAgent(id);
  await until("the resumed session", () => again.info.status !== "interrupted" && again.info.status !== "starting");
  return { o2, again };
}

test("the wait is saved with the agent, and a resumed agent goes on waiting with its timer armed again", async () => {
  const { o, w } = await worker();
  w.waitCall("the CI run", 30);
  sdk.result(w);
  const stored = rowsOf(chat.project, `SELECT data FROM agents WHERE id = '${w.info.id}'`).map((r) => JSON.parse(r.data))[0];
  expect(stored.resume.waiting).toMatchObject({ reason: "the CI run", timed: true, span: 30 });
  const { again } = await restartAndResume(o, w.info.id);
  expect(again.info).toMatchObject({ status: "idle", now: "waiting for the CI run" });
  expect(again.info.waiting?.reason).toBe("the CI run");
  expect(inputs(again)).toEqual([]); // nothing was sent: it still waits
  expect(((again as any).waitTimer as unknown) !== null).toBe(true);
  expect(again.waitState()).toMatchObject({ reason: "the CI run", span: 30 });
});

test("a wait that ran out while the app was closed fires at once when the agent is resumed", async () => {
  const { o, w } = await worker();
  w.waitCall("the CI run", 30);
  (w as any).waiting.expiresMs = Date.now() - 1000;
  sdk.result(w);
  const { again } = await restartAndResume(o, w.info.id);
  expect(again.info.status).toBe("running");
  expect(inputs(again).join("\n")).toContain("[Timer] the CI run: 30 min have passed.");
  expect(again.info.waiting).toBeNull();
  expect(again.waitState()).toBeNull();
});

test("an unexpired wait is re-armed with the time that is left and then fires", async () => {
  const { o, w } = await worker();
  w.waitCall("the CI run", 30);
  (w as any).waiting.expiresMs = Date.now() + 120;
  sdk.result(w);
  const { again } = await restartAndResume(o, w.info.id);
  expect(again.info.status).toBe("idle");
  await until("the re-armed timer", () => timerLines(again).length > 0);
  expect(timerLines(again)).toEqual(["[Timer] the CI run: 30 min have passed."]);
});

test("a background command that was running when the app closed is reported lost in the resume message", async () => {
  const { o, w } = await worker();
  sdk.system(w, "background_tasks_changed", { tasks: [{ task_id: "b1", task_type: "local_bash", description: "npm run bench", start_time: 1_765_180_000_000 }] });
  sdk.result(w);
  expect(w.info.now).toBe("waiting for background: npm run bench");
  const { again } = await restartAndResume(o, w.info.id);
  expect(inputs(again)).toHaveLength(1);
  expect(inputs(again)[0]).toContain("The app was restarted.");
  expect(inputs(again)[0]).toContain("Your background command 'npm run bench' was lost when the session closed: start it again if you still need it.");
  expect(again.info.status).toBe("running");
});

test("a background command lost with the app wakes an agent that was waiting, and a second restart does not say it again", async () => {
  const { o, w } = await worker();
  sdk.system(w, "background_tasks_changed", { tasks: [{ task_id: "b1", task_type: "local_bash", description: "make ci", start_time: 1_765_180_000_000 }] });
  w.waitCall("make ci", 30);
  sdk.result(w);
  const { o2, again } = await restartAndResume(o, w.info.id);
  expect(inputs(again).join("\n")).toContain("'make ci' was lost");
  expect(again.info.waiting).toBeNull(); // the message woke it
  sdk.result(again);
  const { again: third } = await restartAndResume(o2, w.info.id);
  expect(inputs(third).join("\n")).not.toContain("was lost");
});
