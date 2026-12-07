import { describe, expect, test } from "bun:test";
import { Router, RouterError, USER, type RoutedQuestion } from "../src/router";

const explorer = { id: "a2", name: "Explorer #1" };
const other = { id: "a3", name: "Explorer #2" };
const master = { id: "a1", name: "Master" };

function make(opts: { timeoutMs?: number; maxPerPair?: number } = {}) {
  const resolved: RoutedQuestion[] = [];
  const router = new Router({ now: () => "t", onResolved: (q) => resolved.push(q), ...opts });
  return { router, resolved };
}

describe("router", () => {
  test("answer round trip", async () => {
    const { router, resolved } = make();
    const { question, outcome } = router.ask(explorer, master, "Which file?");
    expect(question).toMatchObject({ id: "q1", askerId: "a2", targetId: "a1", status: "pending", answer: null });
    expect(router.pendingFor("a1").map((q) => q.id)).toEqual(["q1"]);
    router.reply("a1", "q1", "README.md");
    expect(await outcome).toEqual({ ok: true, answer: "README.md" });
    expect(question).toMatchObject({ status: "answered", answer: "README.md" });
    expect(router.pendingFor("a1")).toEqual([]);
    expect(resolved.map((q) => q.id)).toEqual(["q1"]);
    router.dispose();
  });

  test("ids count up and the user can be the target", async () => {
    const { router } = make();
    router.ask(explorer, master, "a");
    const { question, outcome } = router.ask(explorer, USER, "b");
    expect(question.id).toBe("q2");
    router.reply("user", "q2", "yes");
    expect(await outcome).toEqual({ ok: true, answer: "yes" });
    router.dispose();
  });

  test("a question expires after the timeout", async () => {
    const { router, resolved } = make({ timeoutMs: 20 });
    const { question, outcome } = router.ask(explorer, master, "Hello?");
    const o = await outcome;
    expect(o.ok).toBe(false);
    expect(o.ok === false && o.reason).toContain("No answer came from Master");
    expect(question.status).toBe("expired");
    expect(resolved).toHaveLength(1);
    expect(() => router.reply("a1", "q1", "late")).toThrow(/expired/);
  });

  test("a wait cycle is refused, directly and through a third agent", () => {
    const { router } = make();
    router.ask(explorer, master, "from explorer");
    expect(() => router.ask(master, explorer, "back")).toThrow(RouterError);
    expect(() => router.ask(master, explorer, "back")).toThrow(/q1 with reply/);
    // A (a3) waits on explorer (a2), which waits on master (a1): master asking a3 closes the loop.
    router.ask(other, explorer, "chain");
    expect(() => router.ask(master, other, "loop")).toThrow(/deadlock/);
    // An answered question no longer blocks.
    router.reply("a1", "q1", "ok");
    router.reply("a2", "q2", "ok");
    expect(() => router.ask(master, explorer, "now fine")).not.toThrow();
    router.dispose();
  });

  test("you cannot ask yourself", () => {
    const { router } = make();
    expect(() => router.ask(master, master, "me?")).toThrow(RouterError);
  });

  test("at most five questions per asker and target", () => {
    const { router } = make();
    for (let i = 0; i < 5; i++) {
      const { question } = router.ask(explorer, master, `q ${i}`);
      router.reply("a1", question.id, "ok");
    }
    expect(() => router.ask(explorer, master, "sixth")).toThrow(/already asked Master 5 questions/);
    // Another target, and another asker, have their own budget.
    expect(() => router.ask(explorer, USER, "to user")).not.toThrow();
    expect(() => router.ask(other, master, "other asker")).not.toThrow();
    router.dispose();
  });

  test("reply by the wrong agent, unknown id and double reply are refused", async () => {
    const { router } = make();
    const { question, outcome } = router.ask(explorer, master, "Which?");
    expect(() => router.reply("a3", "q1", "mine")).toThrow(/not addressed to you/);
    expect(() => router.reply("a2", "q1", "self")).toThrow(/not addressed to you/);
    expect(() => router.reply("a1", "q9", "x")).toThrow(/no question q9/);
    expect(question.status).toBe("pending");
    router.reply("a1", "q1", "A");
    expect(() => router.reply("a1", "q1", "B")).toThrow(/already answered/);
    expect(await outcome).toEqual({ ok: true, answer: "A" });
    router.dispose();
  });

  test("when the target closes, its pending questions fail and the ones it asked are dropped", async () => {
    const { router, resolved } = make();
    const incoming = router.ask(explorer, master, "to master");
    const outgoing = router.ask(master, other, "from master");
    const toUser = router.ask(master, USER, "master to user");
    const changed = router.agentClosed("a1");
    expect(changed.map((q) => q.id).sort()).toEqual(["q1", "q2", "q3"]);
    expect(await incoming.outcome).toEqual({ ok: false, reason: "Master has finished" });
    expect((await outgoing.outcome).ok).toBe(false);
    expect((await toUser.outcome).ok).toBe(false);
    expect([incoming.question, outgoing.question, toUser.question].map((q) => q.status)).toEqual(["expired", "expired", "expired"]);
    expect(resolved).toHaveLength(3);
    // Closing again changes nothing, and the closed agent's questions no longer block asking.
    expect(router.agentClosed("a1")).toEqual([]);
    expect(() => router.ask(other, explorer, "ok")).not.toThrow();
    router.dispose();
  });

  test("the live limits apply to the next ask; a waiting question keeps its timeout", async () => {
    const limits = { asksPerPair: 1, askTimeoutMinutes: 10 };
    const resolved: [string, string][] = [];
    const router = new Router({ now: () => "t", limits: () => limits, onResolved: (q, how) => resolved.push([q.id, how]) });
    const first = router.ask(explorer, master, "one");
    router.reply("a1", "q1", "ok");
    expect(() => router.ask(explorer, master, "two")).toThrow(/already asked Master 1 questions/);
    limits.asksPerPair = 2;
    const second = router.ask(explorer, master, "two");
    expect(await first.outcome).toEqual({ ok: true, answer: "ok" });
    limits.askTimeoutMinutes = 0.0003; // 18 ms, for the next ask only
    const third = router.ask(other, master, "three");
    const o = await third.outcome;
    expect(o.ok === false && o.reason).toContain("No answer came from Master within");
    expect(second.question.status).toBe("pending");
    expect(resolved).toEqual([["q1", "answered"], ["q3", "timeout"]]);
    router.dispose();
  });
});
