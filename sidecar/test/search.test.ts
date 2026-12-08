import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { Request, SearchResult, type AgentEvent, type Artifact, type Message, type Note } from "../src/protocol";
import { SNIPPET_CHARS, Searcher, countMatches, fold, queryWords, snippetOf, type SearchDeps } from "../src/search";
import { Store } from "../src/store";

// Palette search over stored text: folding, matching, snippets, caps, the budget, cancellation, the caches, the store iterators and the request.

const T = "2026-12-07T22:00:00.000+01:00";
const event = (n: number, text: string, extra: Partial<AgentEvent> = {}): AgentEvent => ({ agentId: "a1.1", seq: n, time: T, kind: "assistant", text, tool: null, from: null, blockId: null, callId: null, attachments: [], ...extra });
const message = (seq: number, text: string, extra: Partial<Message> = {}): Message => ({ seq, time: T, fromId: "a1.1", from: "Leader #1", toId: "a1.2", to: "Developer #2", kind: "spawn", text, ...extra });
const note = (path: string, extra: Partial<Note> = {}): Note => ({ scope: "shared", role: null, path, title: path, size: 10, updatedAt: T, writers: [], readers: [], ...extra });
const artifact = (name: string, extra: Partial<Artifact> = {}): Artifact => ({ name, kind: "other", size: 10, createdAt: T, updatedAt: T, writers: [], readers: [], ...extra });

function deps(over: Partial<SearchDeps> = {}): SearchDeps {
  return {
    events: () => [],
    messages: () => [],
    earlierMessages: () => 0,
    agentName: (id) => (id === "a1.1" ? "Developer #1" : null),
    notes: () => [],
    readNote: () => "",
    artifacts: () => [],
    readArtifact: () => "",
    yieldNow: async () => {},
    ...over,
  };
}
const params = (query: string, over: Record<string, unknown> = {}) => ({ query, kinds: ["activity", "message", "note", "artifact"] as ("activity" | "message" | "note" | "artifact")[], limit: 30, searchId: 1, ...over });

test("folding: case, accents and Polish letters", () => {
  expect(fold("Zażółć")).toBe("zazolc");
  expect(fold("ZAŻÓŁĆ GĘŚLĄ jaźń")).toBe("zazolc geslą jazn".replace("ą", "a"));
  expect(fold("Crème Brûlée")).toBe("creme brulee");
  expect(fold("Straße")).toBe("strasse");
  expect(fold("Œuvre Ærø")).toBe("oeuvre aero");
  expect(fold("é")).toBe("e"); // a decomposed accent
  expect(queryWords("  Redis   redis  KEY ")).toEqual(["redis", "key"]);
  expect(countMatches(fold("Zażółć gęślą jaźń"), queryWords("zazolc"))).toBe(1);
});

test("every word must occur, in any order, and occurrences are counted", () => {
  const text = fold("Use the Redis key; the key expires. redis again");
  expect(countMatches(text, ["redis", "key"])).toBe(2 + 2);
  expect(countMatches(text, ["key", "redis"])).toBe(4);
  expect(countMatches(text, ["redis", "postgres"])).toBe(0);
  expect(countMatches(text, ["aaa"])).toBe(0);
});

test("snippets: whole short text, a window with ellipses, the first match, accents, surrogate pairs", () => {
  expect(snippetOf("short text with redis", ["redis"])).toBe("short text with redis");
  const long = "x".repeat(300) + " Redis " + "y".repeat(300);
  const s = snippetOf(long, ["redis"]);
  expect(s.length).toBeLessThanOrEqual(SNIPPET_CHARS);
  expect(s.startsWith("…") && s.endsWith("…")).toBe(true);
  expect(s).toContain("Redis");
  // The match at the very start: no front ellipsis.
  const head = snippetOf("Redis " + "y".repeat(400), ["redis"]);
  expect(head.startsWith("Redis")).toBe(true);
  expect(head.endsWith("…")).toBe(true);
  expect(head.length).toBe(SNIPPET_CHARS);
  // The match at the very end: no back ellipsis.
  const tail = snippetOf("y".repeat(400) + " redis", ["redis"]);
  expect(tail.endsWith("redis")).toBe(true);
  expect(tail.startsWith("…")).toBe(true);
  // The first of several words, and a text whose folding changes lengths ("ß" before the match).
  const odd = snippetOf("ß".repeat(200) + " Zażółć " + "z".repeat(200), ["zazolc"]);
  expect(odd).toContain("Zażółć");
  expect(snippetOf("b ".repeat(200) + "alpha beta", ["alpha", "beta"])).toContain("alpha");
  const emoji = snippetOf("😀".repeat(200) + " needle " + "😀".repeat(200), ["needle"]);
  expect(emoji).toContain("needle");
  expect(emoji).not.toMatch(/[\ud800-\udbff](?![\udc00-\udfff])/); // no lone half of a pair
  expect(emoji).not.toMatch(/(?<![\ud800-\udbff])[\udc00-\udfff]/);
});

test("hits of every kind with the wire fields, newest first; a line's text is a whole line", async () => {
  const s = new Searcher(
    deps({
      events: () => [event(41, "newer: Using one MULTI on the Redis key", { time: "2026-12-07T22:03:00.000+01:00" }), event(40, "older redis line"), event(39, "nothing here")],
      messages: () => [{ message: message(8, "Build the Redis counter store behind trait CounterStore."), stored: 8, earlierRank: -1 }],
      notes: () => [note("notes/redis-local-setup.md", { writers: [{ agentId: null, name: "Tester #1", time: T }] }), note("notes/other.md")],
      readNote: (n) => (n.path.includes("redis") ? "redis redis\nRedis x\nredis-cli redis REDIS" : "unrelated"),
      artifacts: () => [artifact("dev/store.diff", { writers: [{ agentId: "a1.1", name: "Developer #1", time: T }] })],
      readArtifact: () => "+ let key = Redis;\n".repeat(14),
    }),
  );
  const r = await s.query(params("redis"));
  expect(SearchResult.parse(r)).toEqual(r);
  expect(r.partial).toBe(false);
  expect(r.truncated).toBe(false);
  expect(r.hits.map((h) => [h.kind, h.title])).toEqual([
    ["activity", "Developer #1 says"],
    ["activity", "Developer #1 says"],
    ["message", "Leader #1 to Developer #2 (spawn)"],
    ["note", "notes/redis-local-setup.md"],
    ["artifact", "dev/store.diff"],
  ]);
  expect(r.hits[0]).toMatchObject({ agentId: "a1.1", agentName: "Developer #1", seq: 41, time: "2026-12-07T22:03:00.000+01:00", count: 1, scope: null, role: null, path: null });
  expect(r.hits[1]!.seq).toBe(40);
  expect(r.hits[2]).toMatchObject({ agentId: "a1.1", agentName: "Leader #1", seq: 8, count: 1 });
  expect(r.hits[3]).toMatchObject({ agentId: null, agentName: "Tester #1", seq: null, count: 6, scope: "shared", role: null, path: "notes/redis-local-setup.md" });
  expect(r.hits[4]).toMatchObject({ agentId: "a1.1", agentName: "Developer #1", count: 14, scope: null, path: "dev/store.diff" });
});

test("per-kind caps, truncated, and the total never exceeds the limit", async () => {
  const many = Array.from({ length: 100 }, (_, i) => event(100 - i, `redis line ${100 - i}`));
  const msgs = Array.from({ length: 100 }, (_, i) => ({ message: message(100 - i, `redis message ${i}`), stored: 100 - i, earlierRank: -1 }));
  const s = new Searcher(deps({ events: () => many, messages: () => msgs }));
  const r = await s.query(params("redis", { kinds: ["activity", "message"], limit: 8 }));
  expect(r.hits.filter((h) => h.kind === "activity").map((h) => h.seq)).toEqual([100, 99, 98, 97]); // newest first, ceil(8 / 2) each
  expect(r.hits.filter((h) => h.kind === "message")).toHaveLength(4);
  expect(r.truncated).toBe(true);
  // ceil(30 / 4) = 8 per kind would make 32: the list is cut to 30.
  const four = new Searcher(deps({ events: () => many, messages: () => msgs, notes: () => [], artifacts: () => [] }));
  const r2 = await four.query(params("redis", { limit: 30 }));
  expect(r2.hits.length).toBeLessThanOrEqual(30);
  const r3 = await four.query(params("redis", { limit: 500, kinds: ["activity"] }));
  expect(r3.hits).toHaveLength(50); // at most 50 whatever is asked
  expect(r3.truncated).toBe(true);
  // Nothing beyond the cap: not truncated.
  const exact = await new Searcher(deps({ events: () => many.slice(0, 3) })).query(params("redis", { kinds: ["activity"], limit: 3 }));
  expect(exact.hits).toHaveLength(3);
  expect(exact.truncated).toBe(false);
});

test("a query under two characters, blank, or without kinds is an empty result and reads nothing", async () => {
  let reads = 0;
  const s = new Searcher(deps({ events: () => (reads++, []), messages: () => (reads++, []), notes: () => (reads++, []), artifacts: () => (reads++, []) }));
  for (const q of ["", " ", "a", "  r  ", "́́"]) {
    const r = await s.query(params(q));
    expect(r).toMatchObject({ query: q, hits: [], partial: false, truncated: false });
  }
  expect((await s.query(params("redis", { kinds: [] }))).hits).toEqual([]);
  expect(reads).toBe(0);
  expect(Request.safeParse({ id: 1, method: "search.query", params: params("redis") }).success).toBe(true);
});

test("accents and case: Zażółć is found by zazolc, and the other way round", async () => {
  const s = new Searcher(deps({ events: () => [event(1, "Zażółć gęślą jaźń")] }));
  expect((await s.query(params("zazolc", { kinds: ["activity"] }))).hits).toHaveLength(1);
  expect((await s.query(params("ZAŻÓŁĆ", { kinds: ["activity"] }))).hits).toHaveLength(1);
  expect((await s.query(params("zazolc GESLA", { kinds: ["activity"] }))).hits[0]!.snippet).toBe("Zażółć gęślą jaźń");
  expect((await s.query(params("zazolc postgres", { kinds: ["activity"] }))).hits).toHaveLength(0);
});

test("the time budget stops the scan: partial, and the rows after it are not read", async () => {
  let now = 0;
  let read = 0;
  function* rows() {
    for (let i = 0; i < 200_000; i++) {
      read++;
      yield event(i, "nothing to see");
    }
  }
  const s = new Searcher(deps({ events: () => rows(), clock: () => now, yieldNow: async () => void (now += 100), budgetMs: 250 }));
  const r = await s.query(params("redis", { kinds: ["activity"] }));
  expect(r.partial).toBe(true);
  expect(read).toBeLessThan(5000);
  // A scan that finishes inside the budget is not partial.
  now = 0;
  const done = await new Searcher(deps({ events: () => [event(1, "redis")], clock: () => now, yieldNow: async () => void (now += 100) })).query(params("redis", { kinds: ["activity"] }));
  expect(done.partial).toBe(false);
});

test("a real 200 000-row scan gives the event loop turns and ends inside the budget", async () => {
  function* rows() {
    for (let i = 0; i < 200_000; i++) yield event(i, "padding padding padding " + i);
  }
  const s = new Searcher(deps({ events: () => rows(), yieldNow: undefined }));
  let ticks = 0;
  const timer = setInterval(() => ticks++, 1);
  const r = await s.query(params("zzz-not-there", { kinds: ["activity"] }));
  clearInterval(timer);
  expect(r.hits).toEqual([]);
  expect(r.tookMs).toBeLessThan(1500); // the budget is 250 ms; a slow machine may overshoot by one chunk, never by seconds
  expect(r.partial || r.tookMs < 250).toBe(true);
  if (r.tookMs > 20) expect(ticks).toBeGreaterThan(0); // other work was served meanwhile
});

test("a newer searchId stops an older scan", async () => {
  let read = 0;
  function* rows() {
    for (let i = 0; i < 100_000; i++) {
      read++;
      yield event(i, "padding");
    }
  }
  let newer: Promise<unknown> | null = null;
  let s!: Searcher;
  s = new Searcher(
    deps({
      events: () => rows(),
      yieldNow: async () => {
        // Between two chunks of the first search, the request for the next one arrives.
        newer ??= s.query(params("zzzz", { searchId: 2, kinds: ["note"] }));
      },
    }),
  );
  const first = await s.query(params("zzzz", { searchId: 1, kinds: ["activity"] }));
  expect(first.partial).toBe(true);
  expect(first.searchId).toBe(1);
  expect(read).toBeLessThanOrEqual(1000);
  expect(((await newer) as unknown as SearchResult).searchId).toBe(2);
  // An older id arriving after a newer one is stopped at its first look.
  const late = await s.query(params("zzzz", { searchId: 1, kinds: ["activity"] }));
  expect(late.partial).toBe(true);
});

test("notes and artifacts: occurrences, order by count then newest, role notes, nested paths", async () => {
  const bodies: Record<string, string> = {
    "a.md": "redis",
    "b.md": "redis redis redis",
    "c.md": "redis redis redis",
    "roles/x.md": "Redis and redis",
    "deep/er/file.txt": "redis redis",
  };
  const s = new Searcher(
    deps({
      notes: () => [
        note("a.md"),
        note("b.md", { updatedAt: "2026-12-07T20:00:00.000+01:00" }),
        note("c.md", { updatedAt: "2026-12-07T21:00:00.000+01:00" }),
        note("x.md", { scope: "role", role: "tester" }),
      ],
      readNote: (n) => bodies[n.scope === "role" ? `roles/${n.path}` : n.path]!,
      artifacts: () => [artifact("deep/er/file.txt", { writers: [{ agentId: null, name: "You", time: T }] })],
      readArtifact: (a) => bodies[a.name]!,
    }),
  );
  const r = await s.query(params("redis", { kinds: ["note", "artifact"] }));
  expect(r.hits.map((h) => [h.kind, h.path, h.count])).toEqual([
    ["note", "c.md", 3],
    ["note", "b.md", 3],
    ["note", "x.md", 2],
    ["note", "a.md", 1],
    ["artifact", "deep/er/file.txt", 2],
  ]);
  expect(r.hits[2]).toMatchObject({ scope: "role", role: "tester" });
  expect(r.hits[4]).toMatchObject({ agentName: "You", agentId: null, title: "deep/er/file.txt" });
});

test("note bodies are cached by path and change time; a change on disk is picked up; binary files are skipped", async () => {
  let reads = 0;
  let stamp = "2026-12-07T21:00:00.000+01:00";
  let body = "first redis";
  const s = new Searcher(
    deps({
      notes: () => [note("n.md", { updatedAt: stamp })],
      readNote: () => (reads++, body),
      artifacts: () => [artifact("img.bin")],
      readArtifact: () => "PNG\0\0redis",
    }),
  );
  expect((await s.query(params("redis", { kinds: ["note"] }))).hits[0]!.count).toBe(1);
  await s.query(params("redis", { kinds: ["note"], searchId: 2 }));
  expect(reads).toBe(1);
  body = "second redis redis";
  stamp = "2026-12-07T21:30:00.000+01:00";
  expect((await s.query(params("redis", { kinds: ["note"], searchId: 3 }))).hits[0]!.count).toBe(2);
  expect(reads).toBe(2);
  expect((await s.query(params("redis", { kinds: ["artifact"], searchId: 4 }))).hits).toEqual([]);
});

// ---- the store iterators and the request, on a scratch project -------------------------------------------------------

let base: string;
let project: string;
let saved: string | undefined;
const spies: { mockRestore(): void }[] = [];
const all: Orchestrator[] = [];

const ROLE = `---\nname: master\nmodel: claude-haiku-5-5\ntools: [Read]\nmetal_tools: [report_result, reply]\n---\nYou are master.\n`;

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-search-"));
  project = join(base, "project");
  mkdirSync(join(project, ".metal", "roles"), { recursive: true });
  mkdirSync(join(base, "config", "workflows"), { recursive: true });
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n`);
  writeFileSync(join(project, ".metal", "roles", "master.md"), ROLE);
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml");
  spies.push(
    spyOn(AgentSession.prototype as any, "openSession").mockImplementation(() => ({
      [Symbol.asyncIterator]: () => ({ next: () => new Promise<never>(() => {}) }),
      close() {},
      interrupt: async () => {},
    })),
  );
});

afterEach(() => {
  for (const o of all.splice(0)) o.shutdown();
  for (const s of spies.splice(0)) s.mockRestore();
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
});

test("Store.iterateEvents: newest first across pages and runs, ids presented, bad rows skipped", () => {
  const first = new Store(project); // run-1: old ids (a1)
  for (let i = 0; i < 1200; i++) first.saveEvent(event(i, `line ${i}`, { agentId: "a1" }));
  first.close();
  const second = new Store(project); // run-2
  second.saveEvent(event(0, "from run two", { agentId: "a2.1" }));
  second.database.query("INSERT INTO events (run_id, agent_id, seq, data) VALUES ('run-2', 'a2.1', 99, 'not json')").run();
  const got = [...second.iterateEvents()];
  second.close();
  expect(got).toHaveLength(1201);
  expect(got[0]!.text).toBe("from run two");
  expect(got[1]).toMatchObject({ text: "line 1199", agentId: "a1.1" }); // `a1` of run-1 is presented as a1.1
  expect(got.at(-1)!.text).toBe("line 0");
});

test("Store.iterateMessages: the app holds only the current run's messages; the rest is rank -2", () => {
  const first = new Store(project);
  for (let i = 0; i < 700; i++) first.saveMessage(message(i, `m${i}`, { fromId: "a1", toId: "a2" }));
  first.close();
  const second = new Store(project); // a new run: nothing of run-1 is loaded
  expect(second.loadMessages(500, second.runId)).toEqual([]);
  second.saveMessage(message(700, "mine"));
  const got = [...second.iterateMessages()];
  expect(got[0]).toMatchObject({ stored: 700, earlierRank: -1 });
  expect(got[1]).toMatchObject({ stored: 699, earlierRank: -2 });
  expect(got[1]!.message).toMatchObject({ fromId: "a1.1", toId: "a1.2" });
  expect(got.at(-1)).toMatchObject({ stored: 0, earlierRank: -2 });
  expect(got).toHaveLength(701);
  second.close();
});

test("Store.iterateMessages: a continued run is loaded whole (newest 500) and ranked from the newest", () => {
  const first = new Store(project);
  first.saveAgent({ id: "a1", name: "Master", role: "master", account: "me", status: "running", task: "t", now: "", parentId: null, depth: 0, cwd: project, branch: null, model: "m", run: "run-1", tools: [] } as any);
  for (let i = 0; i < 700; i++) first.saveMessage(message(i, `m${i}`, { fromId: "a1", toId: "a2" }));
  first.close();
  const second = new Store(project); // the Master is open: run-1 continues
  expect(second.runId).toBe("run-1");
  const loaded = second.loadMessages(500, second.runId); // what the app is given at open
  second.saveMessage(message(700, "mine"));
  const got = [...second.iterateMessages()];
  expect(got[0]).toMatchObject({ stored: 700, earlierRank: -1 });
  expect(got[1]).toMatchObject({ stored: 699, earlierRank: 0 });
  expect(got.at(-1)).toMatchObject({ stored: 0, earlierRank: 699 });
  // The same order and window as loadMessages: the app numbers its newest 500 earlier messages 0..499.
  expect(loaded.map((m) => m.text)).toEqual(got.filter((g) => g.earlierRank >= 0 && g.earlierRank < 500).map((g) => g.message.text).reverse());
  second.close();
});

test("search.query on a project: transcripts, messages (with the app's seq), notes, artifacts; errors without a project", async () => {
  const o = new Orchestrator(() => {}, { probe: async (_a, state) => void ((state.ok = true), (state.checked = true)) });
  all.push(o);
  await expect(o.searchRequest(params("redis"))).rejects.toThrow(/open a project/);
  // An earlier run, with a transcript, messages and agents of its own.
  const early = new Store(project);
  early.saveAgent({ id: "a1.2", name: "Tester #1", role: "master", account: "me", status: "done", task: "t", now: "", parentId: null, depth: 0, cwd: project, branch: null, model: "m", run: "run-1", tools: [] } as any);
  early.saveEvent(event(5, "The Redis server runs on 6380", { agentId: "a1.2" }));
  for (let i = 0; i < 3; i++) early.saveMessage(message(i, i === 1 ? "start redis please" : `other ${i}`));
  early.close();
  mkdirSync(join(project, ".metal", "memory", "shared", "notes"), { recursive: true });
  writeFileSync(join(project, ".metal", "memory", "shared", "notes", "redis-setup.md"), "# Redis setup\nrun redis-server; then redis-cli\n");
  mkdirSync(join(project, ".metal", "artifacts", "dev"), { recursive: true });
  writeFileSync(join(project, ".metal", "artifacts", "dev", "store.diff"), "+ redis key\n");
  o.openProject(project);
  await o.ready();
  await o.sendToMaster("please use redis for the counter");
  const r = await o.searchRequest(params("REDIS"));
  expect(SearchResult.parse(r)).toEqual(r);
  const by = (k: string) => r.hits.filter((h) => h.kind === k);
  expect(by("activity").map((h) => [h.agentName, h.snippet])).toEqual([
    [expect.stringContaining("Master"), "please use redis for the counter"],
    ["Tester #1", "The Redis server runs on 6380"],
  ]);
  expect(by("activity")[1]).toMatchObject({ agentId: "a1.2", seq: 5, title: "Tester #1 says" });
  // The earlier run's messages are not in the app's Timeline (it holds the current run's only): a hit has no seq to jump to.
  expect(by("message").map((h) => [h.seq, h.title])).toEqual([[3, "You to Master (you)"], [null, "Leader #1 to Developer #2 (spawn)"]]);
  expect(by("note")[0]).toMatchObject({ path: "notes/redis-setup.md", count: 3, scope: "shared", agentName: null });
  expect(by("artifact")[0]).toMatchObject({ path: "dev/store.diff", count: 1 });
  expect(o.snapshot().messages.find((m) => m.text === "start redis please")).toBeUndefined();
  expect(o.snapshot().messages.find((m) => m.text === "please use redis for the counter")!.seq).toBe(by("message")[0]!.seq!);
  // A note changed on disk is found at once.
  writeFileSync(join(project, ".metal", "memory", "shared", "notes", "redis-setup.md"), "changed: nothing");
  await Bun.sleep(5);
  expect((await o.searchRequest(params("redis", { searchId: 2, kinds: ["note"] }))).hits).toEqual([]);
});

test("search.query fixtures parse, and the request fixture is what the schema accepts", () => {
  const dir = resolve(import.meta.dir, "..", "..", "fixtures", "protocol");
  const request = JSON.parse(readFileSync(join(dir, "request.search_query.json"), "utf8"));
  const parsed = Request.parse(request);
  expect(parsed.method).toBe("search.query");
  const response = JSON.parse(readFileSync(join(dir, "response.search_query.json"), "utf8"));
  const result = SearchResult.parse(response.result);
  expect(result.hits.map((h) => h.kind)).toEqual(["activity", "message", "note", "artifact"]);
  expect(result.hits[2]!.count).toBe(6);
  expect(result.hits[3]!.count).toBe(14);
  expect(response.id).toBe(request.id);
  expect(result.searchId).toBe(request.params.searchId);
});
