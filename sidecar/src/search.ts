// `search.query`: the stored text the ⌘K palette cannot see itself (transcripts, messages, note and artifact bodies).
// Titles, names and metadata are searched in the app. This is a scan in code, not SQL LIKE and not FTS5: matching folds case
// and accents with Unicode rules (SQLite LIKE is ASCII only), the volume of one project is small, and a scan has nothing to
// backfill. It runs in chunks and gives the event loop back between them, so other requests are served meanwhile, it stops
// after a time budget (`partial`), and a newer `searchId` stops an older scan.
import type { AgentEvent, Artifact, Message, Note, SearchHit, SearchKind, SearchParams, SearchResult } from "./protocol";

export const BUDGET_MS = 250;
/** Rows tested between two looks at the clock and the event loop. */
export const CHUNK_ROWS = 500;
export const MAX_LIMIT = 50;
export const MIN_QUERY_CHARS = 2;
export const SNIPPET_CHARS = 160;
/** Where in the snippet the first match starts, when the text is cut at the front. */
const LEAD = 50;
/** Cached note and artifact text, in characters, before the cache is dropped. */
const CACHE_CHARS = 16_000_000;
/** Characters of body tested in one chunk of notes or artifacts. */
const CHUNK_CHARS = 400_000;
const CHUNK_FILES = 25;

const KIND_ORDER: SearchKind[] = ["activity", "message", "note", "artifact"];

const SPECIAL: Record<string, string> = { ł: "l", đ: "d", ø: "o", ð: "d", ħ: "h", ı: "i", ß: "ss", æ: "ae", œ: "oe", þ: "th" };
const ASCII = /^[\x00-\x7f]*$/;

/** Case and accents folded: `Zażółć` becomes `zazolc`. Applied to the query and to the text. */
export function fold(s: string): string {
  if (ASCII.test(s)) return s.toLocaleLowerCase();
  return s
    .normalize("NFD")
    .replace(/\p{M}+/gu, "")
    .toLocaleLowerCase()
    .replace(/[łđøðħıßæœþ]/g, (c) => SPECIAL[c]!);
}

/** The words of a query, folded, without repeats. */
export function queryWords(query: string): string[] {
  return [...new Set(fold(query.trim()).split(/\s+/).filter(Boolean))];
}

/** Occurrences of the words in already folded text, or 0 when any word is missing (every word must occur). */
export function countMatches(folded: string, words: readonly string[]): number {
  let total = 0;
  for (const w of words) {
    let n = 0;
    for (let at = folded.indexOf(w); at >= 0; at = folded.indexOf(w, at + w.length)) n++;
    if (n === 0) return 0;
    total += n;
  }
  return total;
}

/** Folds text and keeps, for each character of the result, where it came from in the original (for the snippet). */
function foldWithMap(orig: string): { folded: string; at: number[] } {
  let folded = "";
  const at: number[] = [];
  let i = 0;
  for (const ch of orig) {
    const f = fold(ch);
    for (let k = 0; k < f.length; k++) at.push(i);
    folded += f;
    i += ch.length;
  }
  return { folded, at };
}

/** One line of text, whitespace collapsed. */
export function oneLine(text: string): string {
  return text.replace(/\s+/g, " ").trim();
}

/**
 * At most `SNIPPET_CHARS` characters of the one-line `text` around the first match of any word, with "…" at a cut end.
 * `text` must be the one-line text the match was found in.
 */
export function snippetOf(text: string, words: readonly string[]): string {
  let at = -1;
  if (ASCII.test(text)) {
    const lower = text.toLocaleLowerCase();
    for (const w of words) {
      const i = lower.indexOf(w);
      if (i >= 0 && (at < 0 || i < at)) at = i;
    }
  } else {
    const { folded, at: map } = foldWithMap(text);
    for (const w of words) {
      const i = folded.indexOf(w);
      if (i >= 0 && (at < 0 || map[i]! < at)) at = map[i]!;
    }
  }
  if (text.length <= SNIPPET_CHARS) return text;
  let start = Math.max(0, Math.max(at, 0) - LEAD);
  let end = Math.min(text.length, start + SNIPPET_CHARS);
  start = Math.max(0, end - SNIPPET_CHARS);
  // A cut end is shown as "…" in place of its last character; never inside a surrogate pair.
  const cutFront = start > 0;
  const cutBack = end < text.length;
  let from = cutFront ? start + 1 : start;
  let to = cutBack ? end - 1 : end;
  if (isLow(text.charCodeAt(from))) from++;
  if (isHigh(text.charCodeAt(to - 1))) to--;
  return (cutFront ? "…" : "") + text.slice(from, to) + (cutBack ? "…" : "");
}

const isHigh = (c: number) => c >= 0xd800 && c <= 0xdbff;
const isLow = (c: number) => c >= 0xdc00 && c <= 0xdfff;

export interface SearchDeps {
  /** Every stored transcript line, newest first. */
  events(): Iterable<AgentEvent>;
  /** Every stored message, newest first (see `Store.iterateMessages`). */
  messages(): Iterable<{ message: Message; stored: number; earlierRank: number }>;
  /** How many messages of earlier runs the app holds (the newest ones, numbered 0 to n-1 from the oldest). */
  earlierMessages(): number;
  /** How many of those, the oldest, were dropped from the app's list since (it holds the newest 1,000 only). */
  droppedEarlierMessages?(): number;
  agentName(id: string): string | null;
  notes(): Note[];
  readNote(note: Note): string;
  artifacts(): Artifact[];
  readArtifact(artifact: Artifact): string;
  /** Milliseconds, monotonic. Tests replace it. */
  clock?: () => number;
  /** Gives the event loop a turn. Tests replace it. */
  yieldNow?: () => Promise<void>;
  budgetMs?: number;
}

interface Source {
  kind: SearchKind;
  cap: number;
  hits: SearchHit[];
  /** Hits beyond the cap exist. */
  extra: boolean;
  done: boolean;
  /** Tests a chunk of rows or files. */
  step(): void;
}

const defaultYield = () => new Promise<void>((r) => setImmediate(r));

const EMPTY = (params: SearchParams, tookMs = 0): SearchResult => ({ query: params.query, searchId: params.searchId, tookMs, partial: false, truncated: false, hits: [] });

export class Searcher {
  /** The highest `searchId` seen; a scan with a lower id stops. */
  private latest = Number.NEGATIVE_INFINITY;
  private cache = new Map<string, { stamp: string; text: string; folded: string }>();
  private cacheChars = 0;

  constructor(private deps: SearchDeps) {}

  async query(params: SearchParams): Promise<SearchResult> {
    const clock = this.deps.clock ?? (() => performance.now());
    const pause = this.deps.yieldNow ?? defaultYield;
    const budget = this.deps.budgetMs ?? BUDGET_MS;
    const started = clock();
    if (params.searchId > this.latest) this.latest = params.searchId;
    const stale = () => this.latest > params.searchId;

    const words = [...params.query.trim()].length < MIN_QUERY_CHARS ? [] : queryWords(params.query);
    const kinds = KIND_ORDER.filter((k) => params.kinds.includes(k));
    const limit = Math.max(0, Math.min(params.limit, MAX_LIMIT));
    if (!words.length || !kinds.length || limit === 0) return EMPTY(params);
    const cap = Math.ceil(limit / kinds.length);

    const sources = kinds.map((k) => this.source(k, cap, words));
    let partial = false;
    for (;;) {
      const active = sources.filter((s) => !s.done);
      if (!active.length) break;
      for (const s of active) s.step();
      if (sources.every((s) => s.done)) break;
      await pause(); // a request that arrived meanwhile (a newer search, anything else) is read now
      if (stale() || clock() - started >= budget) {
        partial = true;
        break;
      }
    }

    let truncated = sources.some((s) => s.extra);
    const lists = sources.map((s) => {
      const hits = s.kind === "note" || s.kind === "artifact" ? sortByCount(s.hits) : s.hits;
      if (hits.length > s.cap) truncated = true;
      return hits.slice(0, s.cap);
    });
    // The caps can add up to a little more than `limit` (ceil): the longest list gives up its last hit until it fits.
    for (let total = lists.reduce((n, l) => n + l.length, 0); total > limit; total--) {
      let longest = 0;
      lists.forEach((l, i) => {
        if (l.length >= lists[longest]!.length) longest = i;
      });
      lists[longest]!.pop();
      truncated = true;
    }
    return { query: params.query, searchId: params.searchId, tookMs: Math.max(0, Math.round(clock() - started)), partial, truncated, hits: lists.flat() };
  }

  private source(kind: SearchKind, cap: number, words: string[]): Source {
    switch (kind) {
      case "activity":
        return this.activity(cap, words);
      case "message":
        return this.messages(cap, words);
      case "note":
        return this.files("note", cap, words);
      case "artifact":
        return this.files("artifact", cap, words);
    }
  }

  private activity(cap: number, words: string[]): Source {
    const s: Source = { kind: "activity", cap, hits: [], extra: false, done: false, step: () => {} };
    let it: Iterator<AgentEvent> | null = null;
    const names = new Map<string, string>();
    const nameOf = (id: string) => {
      let n = names.get(id);
      if (n === undefined) names.set(id, (n = this.deps.agentName(id) ?? id));
      return n;
    };
    s.step = () => {
      it ??= this.deps.events()[Symbol.iterator]();
      for (let i = 0; i < CHUNK_ROWS; i++) {
        const r = it.next();
        if (r.done) return void (s.done = true);
        const e = r.value;
        if (e.kind === "result" || !e.text) continue; // the turn totals are bookkeeping, not something said
        if (!countMatches(fold(e.text), words)) continue;
        if (s.hits.length >= cap) {
          s.extra = true;
          return void (s.done = true);
        }
        const name = nameOf(e.agentId);
        s.hits.push({
          kind: "activity",
          agentId: e.agentId,
          agentName: name,
          seq: e.seq,
          time: e.time,
          title: activityTitle(e, name),
          snippet: snippetOf(oneLine(e.text), words),
          count: 1,
          scope: null,
          role: null,
          path: null,
        });
      }
    };
    return s;
  }

  private messages(cap: number, words: string[]): Source {
    const s: Source = { kind: "message", cap, hits: [], extra: false, done: false, step: () => {} };
    let it: Iterator<{ message: Message; stored: number; earlierRank: number }> | null = null;
    s.step = () => {
      it ??= this.deps.messages()[Symbol.iterator]();
      const held = this.deps.earlierMessages();
      const dropped = this.deps.droppedEarlierMessages?.() ?? 0;
      for (let i = 0; i < CHUNK_ROWS; i++) {
        const r = it.next();
        if (r.done) return void (s.done = true);
        const { message: m, stored, earlierRank } = r.value;
        if (!countMatches(fold(m.text), words)) continue;
        if (s.hits.length >= cap) {
          s.extra = true;
          return void (s.done = true);
        }
        // The app holds the current run's messages only: it numbers the earlier ones 0..n-1 from the oldest; the ones written since keep their stored seq; those of other runs are not in the timeline.
        const seq = earlierRank === -1 ? stored : earlierRank >= 0 && earlierRank < held - dropped ? held - 1 - earlierRank : null;
        s.hits.push({
          kind: "message",
          agentId: m.fromId,
          agentName: m.from,
          seq,
          time: m.time,
          title: `${m.from} to ${m.to} (${m.kind})`,
          snippet: snippetOf(oneLine(m.text), words),
          count: 1,
          scope: null,
          role: null,
          path: null,
        });
      }
    };
    return s;
  }

  /** Notes and artifacts: every file is tested (the best ones come first, not the newest), in chunks. */
  private files(kind: "note" | "artifact", cap: number, words: string[]): Source {
    const s: Source = { kind, cap, hits: [], extra: false, done: false, step: () => {} };
    let list: (Note | Artifact)[] | null = null;
    let next = 0;
    s.step = () => {
      list ??= kind === "note" ? this.deps.notes() : this.deps.artifacts();
      let chars = 0;
      for (let n = 0; next < list.length && n < CHUNK_FILES && chars < CHUNK_CHARS; n++, next++) {
        const item = list[next]!;
        const body = this.body(kind, item);
        if (body === null) continue;
        chars += body.text.length;
        const count = countMatches(body.folded, words);
        if (!count) continue;
        const writer = item.writers[0] ?? null;
        const isNote = kind === "note";
        const note = item as Note;
        const path = isNote ? note.path : (item as Artifact).name;
        s.hits.push({
          kind,
          agentId: writer?.agentId ?? null,
          agentName: writer?.name ?? null,
          seq: null,
          time: item.updatedAt,
          title: path,
          snippet: snippetOf(oneLine(body.text), words),
          count,
          scope: isNote ? note.scope : null,
          role: isNote ? note.role : null,
          path,
        });
      }
      if (next >= list.length) s.done = true;
    };
    return s;
  }

  /** The text of a note or artifact and its folded form, read again only when its change time or size moved. Null when unreadable or binary. */
  private body(kind: "note" | "artifact", item: Note | Artifact): { text: string; folded: string } | null {
    const key = kind === "note" ? `n\0${(item as Note).scope}\0${(item as Note).role ?? ""}\0${(item as Note).path}` : `a\0${(item as Artifact).name}`;
    const stamp = `${item.updatedAt}\0${item.size}`;
    const hit = this.cache.get(key);
    if (hit && hit.stamp === stamp) return hit;
    let text: string;
    try {
      text = kind === "note" ? this.deps.readNote(item as Note) : this.deps.readArtifact(item as Artifact);
    } catch {
      this.cache.delete(key);
      return null;
    }
    if (text.slice(0, 8192).includes("\0")) return null; // binary
    const folded = fold(oneLine(text));
    if (hit) this.cacheChars -= hit.text.length + hit.folded.length;
    if (this.cacheChars > CACHE_CHARS) {
      this.cache.clear();
      this.cacheChars = 0;
    }
    const entry = { stamp, text, folded };
    this.cache.set(key, entry);
    this.cacheChars += text.length + folded.length;
    return entry;
  }
}

function activityTitle(e: AgentEvent, name: string): string {
  switch (e.kind) {
    case "assistant":
      return `${name} says`;
    case "user":
      return `${e.from && e.from !== "you" ? e.from : "You"} to ${name}`;
    case "tool":
      return `${name} used ${e.tool ?? "a tool"}`;
    case "tool_result":
      return `${e.tool ?? "Tool"} result for ${name}`;
    case "error":
      return `${name} error`;
    default:
      return `${name} (${e.kind})`;
  }
}

function sortByCount(hits: SearchHit[]): SearchHit[] {
  const at = (h: SearchHit) => (h.time ? Date.parse(h.time) || 0 : 0);
  return [...hits].sort((a, b) => b.count - a.count || at(b) - at(a) || (a.path ?? "").localeCompare(b.path ?? ""));
}
