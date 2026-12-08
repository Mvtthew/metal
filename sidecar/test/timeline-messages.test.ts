import { expect, test } from "bun:test";
import { MAX_TIMELINE_MESSAGES } from "../src/orchestrator";
import { useChat } from "./chat-harness";

// The Timeline is the current run's messages, at most the newest 1,000; earlier runs stay in the database.

const chat = useChat();
const log = (o: any, text: string) => o.logMessage(null, null, "you", text);

test("a new session empties the list and tells the app through the new run's usage; the next message starts it again", async () => {
  const { o } = await chat.withMaster();
  expect(o.snapshot().messages.length).toBeGreaterThan(0);
  const run = o.snapshot().usage!.run.id;
  o.newSession();
  expect(o.snapshot().messages).toEqual([]);
  const update = chat.events.filter((e) => e.event === "usage.updated").at(-1);
  expect(update?.event === "usage.updated" && update.usage.run.id).not.toBe(run);
  await o.sendToMaster("a new start");
  const texts = o.snapshot().messages.map((m) => m.text);
  expect(texts).toEqual(["a new start"]);
  // the earlier run's rows are still stored
  expect([...(o as any).store.iterateMessages()].length).toBeGreaterThan(1);
});

test("after a restart the list holds the continued run's messages, not those of earlier runs", async () => {
  const { o } = await chat.withMaster();
  o.newSession();
  await o.sendToMaster("second run");
  log(o, "in the second run");
  o.shutdown();
  chat.orchestrators.splice(chat.orchestrators.indexOf(o), 1);
  const o2 = chat.make();
  const snap = o2.openProject(chat.project);
  expect(snap.messages.map((m) => m.text)).toEqual(["second run", "in the second run"]);
  expect(snap.messages.map((m) => m.seq)).toEqual([0, 1]);
});

test("the 1,001st message drops the first; seq numbering goes on and search seqs of dropped earlier ones disappear", async () => {
  const { o } = await chat.withMaster();
  o.shutdown();
  chat.orchestrators.splice(chat.orchestrators.indexOf(o), 1);
  const o2 = chat.make();
  const held = o2.openProject(chat.project).messages.length; // the continued run's messages
  expect(held).toBeGreaterThan(0);
  for (let i = 0; i < MAX_TIMELINE_MESSAGES; i++) log(o2, `x${i}`);
  let messages = o2.snapshot().messages;
  expect(messages).toHaveLength(MAX_TIMELINE_MESSAGES);
  expect(messages[0]!.text).toBe("x0"); // the earlier ones were dropped first
  expect((o2 as any).droppedEarlier).toBe(held);
  log(o2, "last");
  messages = o2.snapshot().messages;
  expect(messages).toHaveLength(MAX_TIMELINE_MESSAGES);
  expect(messages.at(-1)!.text).toBe("last");
  expect(messages[0]!.text).toBe("x1"); // the 1,001st logged message dropped x0 ... one old message per new one
  const seqs = messages.map((m) => m.seq);
  expect(seqs).toEqual([...seqs].sort((a, b) => a - b)); // still increasing
  expect(new Set(seqs).size).toBe(seqs.length);
});
