// The 1.1.0 protocol additions: attachments, streaming blocks, queued messages, background tasks, tool detail, restart.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { AgentEvent, AgentInfo, Event, Request, Response, Snapshot, ToolDetail } from "../src/protocol";

const dir = resolve(import.meta.dir, "..", "..", "fixtures", "protocol");
const read = (f: string) => JSON.parse(readFileSync(join(dir, f), "utf8"));

test("send requests default attachments and now; old fixtures still parse", () => {
  expect(Request.parse(read("request.master_send.json"))).toMatchObject({ params: { text: "Summarise this codebase.", attachments: [], now: false } });
  expect(Request.parse(read("request.agent_send.json"))).toMatchObject({ params: { attachments: [], now: false } });
  expect(Request.parse(read("request.master_send.attachments.json"))).toMatchObject({ params: { attachments: ["/Users/me/Desktop/layout.png"], now: true } });
  expect(Request.parse(read("request.agent_send.now.json"))).toMatchObject({ params: { now: true } });
});

test("the new requests parse unchanged", () => {
  for (const f of ["agent_tool_detail", "queue_edit", "queue_remove", "queue_send_now", "background_stop", "agent_restart"]) {
    const v = read(`request.${f}.json`);
    expect(Request.parse(v), f).toEqual(v);
  }
});

test("old agent events and infos get the defaults", () => {
  const old = Event.parse(read("event.agent_event_tool.json"));
  expect(old.event === "agent.event" && old.entry).toMatchObject({ blockId: null, callId: null, attachments: [] });
  const info = AgentInfo.parse(read("event.agent_updated.json").agent);
  expect(info).toMatchObject({ nowSince: null, roleStale: false });
  expect(AgentEvent.parse({ agentId: "a", seq: 1, time: "t", kind: "user", text: "x", tool: null, from: null }).attachments).toEqual([]);
});

test("the new events and responses parse unchanged", () => {
  for (const f of [
    "agent_event_assistant.block", "agent_event_tool.call", "agent_event_tool_result.call", "agent_event_user.attachments",
    "agent_delta", "agent_queue", "agent_queue.empty", "background_changed", "background_changed.empty", "agent_updated.stale", "agent_updated.ended_unreported", "agent_updated.waiting", "agent_updated.task", "agent_updated.reopened", "agent_updated.context",
  ]) {
    const v = read(`event.${f}.json`);
    expect(Event.parse(v), f).toEqual(v);
  }
  for (const f of ["response.tool_detail.json", "response.tool_detail.running.json"]) {
    const v = read(f);
    expect(Response.safeParse(v).success, f).toBe(true);
    expect(ToolDetail.parse(v.result), f).toEqual(v.result);
  }
});

test("the snapshot fixture carries queues and background tasks; an old one defaults them", () => {
  const raw = read("response.snapshot.json").result;
  const snap = Snapshot.parse(raw);
  expect(snap.queues[0]?.items[0]?.id).toBe("q3");
  expect(snap.backgroundTasks[0]?.taskId).toBe("bg_7");
  const { queues, backgroundTasks, ...older } = raw;
  expect(Snapshot.parse(older)).toMatchObject({ queues: [], backgroundTasks: [] });
});
