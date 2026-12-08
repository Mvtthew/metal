import { expect, test } from "bun:test";
import { feed, sdk, sessions, useChat } from "./chat-harness";

// Streamed text (agent.delta), block ids, the activity line and tool details (callId, agent.toolDetail).

const chat = useChat();
const deltas = () => chat.events.filter((e): e is Extract<typeof e, { event: "agent.delta" }> => e.event === "agent.delta");
const assistantLines = (a: { events: { kind: string; text: string; blockId: string | null }[] }) => a.events.filter((e) => e.kind === "assistant");

test("the options ask for partial messages", async () => {
  const { master } = await chat.withMaster();
  expect(chat.queries.at(-1)!.options.includePartialMessages).toBe(true);
  expect(master.info.status).toBe("running");
});

test("text deltas become agent.delta; the finished line carries the same block id and comes after them", async () => {
  const { master } = await chat.withMaster();
  sdk.stream(master, { type: "message_start", message: { id: "msg_1" } }, { api_message_id: "msg_1" });
  sdk.blockStart(master, "msg_1", 0);
  sdk.delta(master, "msg_1", 0, "The auth module ");
  await Bun.sleep(50);
  sdk.delta(master, "msg_1", 0, "has three");
  await Bun.sleep(50);
  expect(deltas().map((d) => [d.agentId, d.blockId, d.text])).toEqual([
    [master.info.id, "msg_1:0", "The auth module "],
    [master.info.id, "msg_1:0", "has three"],
  ]);
  expect(master.info.now).toBe("writing");
  sdk.delta(master, "msg_1", 0, " files.");
  sdk.text(master, "msg_1", "The auth module has three files.");
  // The text still pending is sent before the finished line is recorded.
  const order = chat.events.filter((e) => e.event === "agent.delta" || (e.event === "agent.event" && e.entry.kind === "assistant")).map((e) => e.event);
  expect(order).toEqual(["agent.delta", "agent.delta", "agent.delta", "agent.event"]);
  expect(deltas().at(-1)!.text).toBe(" files.");
  expect(assistantLines(master)[0]).toMatchObject({ blockId: "msg_1:0", text: "The auth module has three files." });
});

test("deltas are coalesced to about 30 a second and lose no text", async () => {
  const { master } = await chat.withMaster();
  sdk.blockStart(master, "msg_2", 0);
  let sent = "";
  const t0 = Date.now();
  for (let i = 0; i < 300; i++) {
    const piece = `w${i} `;
    sent += piece;
    sdk.delta(master, "msg_2", 0, piece);
    if (i % 20 === 19) await Bun.sleep(8); // about 120 ms in all
  }
  const took = Date.now() - t0;
  await Bun.sleep(60);
  const got = deltas();
  expect(got.map((d) => d.text).join("")).toBe(sent);
  expect(got.length).toBeLessThanOrEqual(Math.ceil((took + 60) / 33) + 2);
  expect(got.length).toBeLessThan(40);
  expect(got.every((d) => d.blockId === "msg_2:0")).toBe(true);
});

test("a message with several blocks: each finished text line gets the oldest streamed block that is not finished", async () => {
  const { master } = await chat.withMaster();
  sdk.blockStart(master, "msg_3", 0, "thinking");
  sdk.delta(master, "msg_3", 0, "hmm", "thinking_delta"); // thinking is ignored
  sdk.blockStart(master, "msg_3", 1);
  sdk.delta(master, "msg_3", 1, "First part.");
  sdk.text(master, "msg_3", "First part.");
  sdk.blockStart(master, "msg_3", 3);
  sdk.delta(master, "msg_3", 3, "Second part.");
  sdk.text(master, "msg_3", "Second part.");
  expect(assistantLines(master).map((e) => e.blockId)).toEqual(["msg_3:1", "msg_3:3"]);
  expect(deltas().map((d) => [d.blockId, d.text])).toEqual([
    ["msg_3:1", "First part."],
    ["msg_3:3", "Second part."],
  ]);
});

test("sub-agent streams, thinking and tool input are not streamed", async () => {
  const { master } = await chat.withMaster();
  sdk.stream(master, { type: "content_block_start", index: 0, content_block: { type: "text" } }, { api_message_id: "m", parent_tool_use_id: "toolu_x" });
  sdk.stream(master, { type: "content_block_delta", index: 0, delta: { type: "text_delta", text: "sub" } }, { api_message_id: "m", parent_tool_use_id: "toolu_x" });
  sdk.delta(master, "m", 1, "thought", "thinking_delta");
  sdk.stream(master, { type: "content_block_delta", index: 2, delta: { type: "input_json_delta", partial_json: '{"a"' } }, { api_message_id: "m" });
  await Bun.sleep(50);
  expect(deltas()).toEqual([]);
});

test("without partial messages a finished line still gets a stable block id", async () => {
  const { master } = await chat.withMaster();
  sdk.text(master, "msg_9", "one");
  sdk.text(master, "msg_9", "two");
  const ids = assistantLines(master).map((e) => e.blockId);
  expect(ids[0]).toMatch(/^msg_9:/);
  expect(ids[1]).toMatch(/^msg_9:/);
  expect(new Set(ids).size).toBe(2);
});

test("pending text is sent when the turn ends or is interrupted, and not stored", async () => {
  const { o, master } = await chat.withMaster();
  sdk.blockStart(master, "msg_4", 0);
  sdk.delta(master, "msg_4", 0, "a");
  sdk.delta(master, "msg_4", 0, "b"); // held back by the 30 per second limit
  sdk.result(master);
  expect(deltas().map((d) => d.text).join("")).toBe("ab");
  expect(master.events.some((e) => e.text.includes("ab"))).toBe(false);
  expect(o.eventsOf(master.info.id).some((e) => e.text === "ab")).toBe(false);
  // an interrupt flushes too
  sdk.blockStart(master, "msg_5", 0);
  sdk.delta(master, "msg_5", 0, "c");
  sdk.delta(master, "msg_5", 0, "d");
  await master.interrupt();
  expect(deltas().map((d) => d.text).join("")).toBe("abcd");
});

test("after a tool result the activity goes back to thinking, and nowSince is stamped when it changes", async () => {
  const { master } = await chat.withMaster();
  sdk.tool(master, "msg_t", "toolu_1", "Bash", { command: "ls" });
  expect(master.info.now).toBe("Bash: ls");
  const during = master.info.nowSince;
  expect(during).toMatch(/^\d{4}-\d\d-\d\dT/);
  await Bun.sleep(5);
  sdk.toolResult(master, "toolu_1", [{ type: "text", text: "a.txt" }]);
  expect(master.info.now).toBe("thinking");
  expect(master.info.nowSince).not.toBe(during);
  const before = master.info.nowSince;
  await Bun.sleep(5);
  sdk.toolResult(master, "toolu_none", "x"); // no change of text, no new stamp
  expect(master.info.nowSince).toBe(before);
  expect(chat.events.filter((e) => e.event === "agent.updated").at(-1)).toMatchObject({ agent: { now: "thinking" } });
});

test("tool and result lines carry the call id; toolDetail returns the whole input and result", async () => {
  const { o, master } = await chat.withMaster();
  const id = master.info.id;
  sdk.tool(master, "m1", "toolu_a", "Read", { file_path: "/p/a.ts", note: "x".repeat(500) });
  expect(() => o.toolDetailRequest(id, "toolu_nope")).toThrow(/no tool call/);
  const running = o.toolDetailRequest(id, "toolu_a");
  expect(running).toMatchObject({ tool: "Read", result: null, isError: false, truncated: false });
  expect(JSON.parse(running.input)).toEqual({ file_path: "/p/a.ts", note: "x".repeat(500) });
  expect(running.input).toContain('\n  "file_path"'); // pretty-printed
  const long = ["line 1", "y".repeat(1000), "line 3"].join("\n");
  sdk.toolResult(master, "toolu_a", [{ type: "text", text: long }, { type: "image", source: {} }]);
  const done = o.toolDetailRequest(id, "toolu_a");
  expect(done.result).toBe(`${long}\n<image>`);
  expect(done).toMatchObject({ isError: false, truncated: false });
  // the one-line summaries stay as they were: 400 characters for a result
  const lines = master.events.filter((e) => e.callId === "toolu_a");
  expect(lines.map((e) => e.kind)).toEqual(["tool", "tool_result"]);
  expect(lines[1]!.text.length).toBeLessThanOrEqual(401);
  // an error pairs the same way
  sdk.tool(master, "m2", "toolu_b", "Bash", { command: "false" });
  sdk.toolResult(master, "toolu_b", "boom", true);
  expect(master.events.filter((e) => e.callId === "toolu_b").map((e) => e.kind)).toEqual(["tool", "error"]);
  expect(o.toolDetailRequest(id, "toolu_b")).toMatchObject({ result: "boom", isError: true });
  expect(() => o.toolDetailRequest("a9.9", "toolu_a")).toThrow(/unknown agent/);
});

test("input and result are cut at 256 KiB and say so", async () => {
  const { o, master } = await chat.withMaster();
  const id = master.info.id;
  sdk.tool(master, "m1", "toolu_big", "Write", { content: "é".repeat(200 * 1024) }); // 400 KiB of UTF-8 in the input
  expect(o.toolDetailRequest(id, "toolu_big").truncated).toBe(true);
  expect(Buffer.byteLength(o.toolDetailRequest(id, "toolu_big").input)).toBeLessThanOrEqual(256 * 1024);
  sdk.tool(master, "m2", "toolu_out", "Bash", { command: "cat big" });
  sdk.toolResult(master, "toolu_out", "z".repeat(300 * 1024));
  const out = o.toolDetailRequest(id, "toolu_out");
  expect(out.truncated).toBe(true);
  expect(out.result!.length).toBe(256 * 1024);
  sdk.tool(master, "m3", "toolu_exact", "Bash", { command: "cat ok" });
  sdk.toolResult(master, "toolu_exact", "z".repeat(256 * 1024));
  expect(o.toolDetailRequest(id, "toolu_exact")).toMatchObject({ truncated: false });
});

test("a pause's stopped result is kept as the call's result too", async () => {
  const { o, master } = await chat.withMaster();
  sdk.tool(master, "m1", "toolu_p", "Bash", { command: "sleep 9" });
  (master as any).pausing = true;
  sdk.toolResult(master, "toolu_p", "interrupted", true);
  expect(master.events.at(-1)).toMatchObject({ kind: "tool_result", text: "stopped by the pause", callId: "toolu_p" });
  expect(o.toolDetailRequest(master.info.id, "toolu_p").isError).toBe(true);
});

test("rows stored before 1.1.0 read back with the new fields defaulted", async () => {
  const { o, master } = await chat.withMaster();
  o.shutdown();
  chat.orchestrators.pop();
  const { Database } = await import("bun:sqlite");
  const { join } = await import("node:path");
  const db = new Database(join(chat.project, ".metal", "state.db"));
  const old = { agentId: master.info.id, seq: 99, time: "t", kind: "assistant", text: "old", tool: null, from: null };
  db.query("INSERT INTO events (run_id, agent_id, seq, data) VALUES ('run-1', ?, 99, ?)").run(master.info.id, JSON.stringify(old));
  const row = JSON.parse((db.query("SELECT data FROM agents WHERE id = ?").get(master.info.id) as { data: string }).data);
  delete row.nowSince;
  delete row.roleStale;
  db.query("UPDATE agents SET data = ? WHERE id = ?").run(JSON.stringify(row), master.info.id);
  db.close();
  const again = chat.make();
  again.openProject(chat.project);
  expect(again.eventsOf(master.info.id).find((e) => e.seq === 99)).toMatchObject({ blockId: null, callId: null, attachments: [] });
  expect(again.snapshot().agents[0]).toMatchObject({ nowSince: null, roleStale: false });
  void feed;
  void sessions;
});
