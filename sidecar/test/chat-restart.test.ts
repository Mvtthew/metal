import { expect, test } from "bun:test";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentSession } from "../src/agent";
import { ROLE_RESTART_NOTE } from "../src/agent";
import { ROLE, inputs, sdk, sessions, useChat, userLines } from "./chat-harness";

// "Restart with current role settings": the role is read again, the agent takes it, its session is closed and the same
// conversation opened with the stored session id and a fresh system prompt.

const chat = useChat();
const roleFile = (name: string) => join(chat.project, ".metal", "roles", `${name}.md`);
const updated = (id: string) => chat.events.filter((e) => e.event === "agent.updated" && e.agent.id === id).map((e) => (e as any).agent);

/** The role file changes on disk: a new model, one more tool and a new prompt line. */
function editMaster(model = "claude-opus-5-5") {
  writeFileSync(roleFile("master"), `---\nname: master\nmodel: ${model}\neffort: high\ntools: [Read, Grep]\nmetal_tools: [spawn_agent, report_result, reply]\ncan_spawn: [worker]\n---\nYou are master, version two.\n`);
}

test("a changed role file marks the open agents stale; a restart clears it", async () => {
  const { o, master } = await chat.withMaster();
  const id = master.info.id;
  expect(master.info.roleStale).toBe(false);
  editMaster();
  o.rolesReloadRequest();
  expect(master.info.roleStale).toBe(true);
  expect(updated(id).at(-1).roleStale).toBe(true);
  expect(o.snapshot().agents[0]!.roleStale).toBe(true);
  // a reload that changes nothing sends nothing new
  const n = updated(id).length;
  o.rolesReloadRequest();
  expect(updated(id).length).toBe(n);
  // putting the old file back makes it current again
  writeFileSync(roleFile("master"), ROLE("master", "can_spawn: [worker]\n", "spawn_agent, report_result, reply"));
  o.rolesReloadRequest();
  expect(master.info.roleStale).toBe(false);
  editMaster();
  o.rolesReloadRequest();
  await o.agentRestartRequest(id);
  expect(master.info.roleStale).toBe(false);
  expect(updated(id).at(-1).roleStale).toBe(false);
  // an agent of another role is not touched by a change of this one
  const worker = (await (o as any).startChild(master, "worker", "t", "t", { fanOut: false })) as AgentSession;
  editMaster("claude-sonnet-5-5");
  o.rolesReloadRequest();
  expect(worker.info.roleStale).toBe(false);
  expect(master.info.roleStale).toBe(true);
});

test("restart mid-turn: the role is rebound, the session is resumed with a fresh prompt, and the agent is told", async () => {
  const { o, master } = await chat.withMaster();
  const id = master.info.id;
  const first = chat.queries.at(-1)!;
  editMaster();
  const approval = (master as any).awaitingApproval("Bash: ls", () => o.requestApproval(master, "Bash", { command: "ls" })) as Promise<string>;
  expect(master.info.status).toBe("needs_approval");
  await o.agentRestartRequest(id);
  expect(await approval).toBe("deny"); // pending approvals are cancelled
  expect(o.snapshot().approvals.at(-1)!.status).toBe("cancelled");
  expect(first.closed).toBe(1);
  expect(master.info).toMatchObject({ model: "claude-opus-5-5", effort: "high", tools: ["Read", "Grep", "spawn_agent", "report_result", "reply", "stop_agent", "message_agent", "agent_status", "wait"], sessionId: "sess-1", roleStale: false });
  await Bun.sleep(20);
  expect(chat.queries.length).toBe(2);
  const second = chat.queries.at(-1)!;
  expect(second.options).toMatchObject({ resume: "sess-1", model: "claude-opus-5-5", effort: "high", tools: ["Read", "Grep"] });
  expect(second.options.systemPrompt).toMatchObject({ type: "preset", preset: "claude_code", snapshot: false });
  expect(second.options.systemPrompt.append).toContain("version two");
  expect(inputs(master).at(-1)).toBe(ROLE_RESTART_NOTE);
  expect(master.info).toMatchObject({ status: "running", now: "thinking" });
  // the first session ending does not end the agent
  await Bun.sleep(10);
  expect(master.isOpen).toBe(true);
  expect(master.events.some((e) => e.kind === "system" && /restarted/.test(e.text))).toBe(true);
  expect(userLines(master).map((e) => e.text)).toEqual(["hello"]); // the note is not a user line
});

test("restart of an idle agent: reopened without a message, still idle", async () => {
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  expect(master.info.status).toBe("idle");
  editMaster();
  await o.agentRestartRequest(master.info.id);
  await Bun.sleep(20);
  expect(chat.queries.length).toBe(2);
  expect(chat.queries.at(-1)!.options.resume).toBe("sess-1");
  expect(inputs(master)).toEqual([]); // the new session was sent nothing
  expect(master.info).toMatchObject({ status: "idle", now: "waiting for a message", model: "claude-opus-5-5" });
  // and it takes the next message as usual
  await o.sendToMaster("go on");
  expect(inputs(master).at(-1)).toBe("go on");
});

test("messages queued before a restart stay queued while the restarted turn runs", async () => {
  const { o, master } = await chat.withMaster();
  o.sendToAgent(master.info.id, "queued earlier");
  await o.agentRestartRequest(master.info.id);
  await Bun.sleep(20);
  expect(inputs(master).at(-1)).toBe(ROLE_RESTART_NOTE);
  expect(master.queueItems().map((i) => i.text)).toEqual(["queued earlier"]);
  sdk.result(master);
  expect(inputs(master).at(-1)).toBe("queued earlier");
});

test("a paused agent stays paused; its resume message mentions the restart", async () => {
  const { o, master } = await chat.withMaster();
  const worker = (await (o as any).startChild(master, "worker", "t", "t", { fanOut: false })) as AgentSession;
  sdk.init(worker, "sess-w");
  await o.pauseAgent(worker.info.id);
  const queries = chat.queries.length;
  writeFileSync(roleFile("worker"), ROLE("worker", "", "report_result, reply", "claude-sonnet-5-5"));
  await o.agentRestartRequest(worker.info.id);
  await Bun.sleep(20);
  expect(worker.info.status).toBe("paused");
  expect(worker.info.model).toBe("claude-sonnet-5-5");
  expect(chat.queries.length).toBe(queries); // nothing opens while it is paused
  await o.resumeAgent(worker.info.id);
  await Bun.sleep(30);
  expect(worker.info.status).toBe("running");
  expect(chat.queries.length).toBe(queries + 1);
  expect(chat.queries.at(-1)!.options).toMatchObject({ resume: "sess-w", model: "claude-sonnet-5-5" });
  expect(inputs(worker).at(-1)).toBe(`You were paused by the user. ${ROLE_RESTART_NOTE}`);
});

test("the model override still wins over the role's model", async () => {
  const o = chat.make();
  (o as any).opts.modelOverride = "claude-haiku-5-5";
  o.openProject(chat.project);
  await o.sendToMaster("hello");
  const master = sessions(o).get(o.snapshot().agents[0]!.id)!;
  sdk.init(master, "sess-1");
  editMaster("claude-opus-5-5");
  o.rolesReloadRequest();
  expect(master.info.roleStale).toBe(true); // the tools and prompt changed
  await o.agentRestartRequest(master.info.id);
  await Bun.sleep(20);
  expect(master.info.model).toBe("claude-haiku-5-5");
  expect(chat.queries.at(-1)!.options.model).toBe("claude-haiku-5-5");
  // only the model changes in the file: nothing to restart for
  writeFileSync(roleFile("master"), (await Bun.file(roleFile("master")).text()).replace("claude-opus-5-5", "claude-sonnet-5-5"));
  o.rolesReloadRequest();
  expect(master.info.roleStale).toBe(false);
});

test("restart is refused for an agent that has no session, has finished, or whose role is gone", async () => {
  const { o, master } = await chat.withMaster();
  const worker = (await (o as any).startChild(master, "worker", "t", "t", { fanOut: false })) as AgentSession;
  await expect(o.agentRestartRequest(worker.info.id)).rejects.toThrow(/has not started yet/); // no init seen: no session id
  sdk.init(worker, "sess-w");
  o.stop(worker.info.id);
  await expect(o.agentRestartRequest(worker.info.id)).rejects.toThrow(/has finished/);
  await expect(o.agentRestartRequest("a9.9")).rejects.toThrow(/unknown agent/);
  expect(chat.queries.length).toBe(2);
  // an interrupted agent is resumed, not restarted
  o.shutdown();
  chat.orchestrators.pop();
  const again = chat.make();
  again.openProject(chat.project);
  await expect(again.agentRestartRequest(master.info.id)).rejects.toThrow(/Resume it first/);
});

test("a restart whose role needs an MCP server that is missing holds the agent like any start", async () => {
  const { o, master } = await chat.withMaster();
  writeFileSync(roleFile("master"), `---\nname: master\nmodel: claude-haiku-5-5\ntools: [Read]\nmetal_tools: [report_result, reply]\nmcp_servers:\n  - name: ghost\n---\nYou are master.\n`);
  await o.agentRestartRequest(master.info.id);
  await Bun.sleep(30);
  expect(master.info.status).toBe("held");
  expect(master.info.sessionId).toBe("sess-1");
  expect(chat.queries.length).toBe(1); // no new session opened
});

test("a role that replaces the system prompt gets a custom prompt with snapshot false on restart, and the first session has none", async () => {
  writeFileSync(roleFile("master"), `---\nname: master\nmodel: claude-haiku-5-5\ntools: [Read]\nmetal_tools: [report_result, reply]\nprompt_mode: replace\n---\nYou are only this.\n`);
  const { o, master } = await chat.withMaster();
  expect(typeof chat.queries.at(-1)!.options.systemPrompt).toBe("string"); // the first session keeps the SDK's default recording
  await o.agentRestartRequest(master.info.id);
  await Bun.sleep(20);
  expect(chat.queries.at(-1)!.options.systemPrompt).toMatchObject({ type: "custom", snapshot: false });
  expect(chat.queries.at(-1)!.options.systemPrompt.prompt).toContain("You are only this.");
});
