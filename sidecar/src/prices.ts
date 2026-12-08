// The price table: what a token costs at per-token API prices, so token counts can become an ESTIMATE of cost.
// Nothing is billed per token (all usage runs on flat-fee subscriptions); the table is a data file the user edits.
// Three layers, lowest first, merged by model name like the tool-server registry:
//   registry/prices.toml (or METAL_PRICES_FILE), ~/.config/metal/prices.toml, <project>/.metal/prices.toml.
// The shipped file has no active rows: a model without a row is priced by the SDK's own cost, see usage.ts.
import { existsSync, readFileSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { isAbsolute, join, relative, resolve } from "node:path";
import { configRoot } from "./env";

export type PriceLayer = "builtin" | "global" | "project";

export interface PriceRow {
  /** USD per million tokens. */
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite5m: number;
  cacheWrite1h: number;
  layer: PriceLayer;
}

export interface PriceTable {
  /** Lower case model name to row. */
  models: Map<string, PriceRow & { model: string }>;
  /** Lower case alias to the model name it stands for. */
  aliases: Map<string, string>;
  /** USD per 1000 web search requests. */
  webSearchPer1k: number;
}

export interface PriceFileInfo {
  layer: PriceLayer;
  /** As shown to the user: relative to the project, `~/...`, or absolute. */
  path: string;
  file: string;
  exists: boolean;
}

export interface TokenCounts {
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite: number;
  /** The part of `cacheWrite` with a one-hour lifetime. */
  cacheWrite1h: number;
  webSearch: number;
}

export const NO_TOKENS: TokenCounts = { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, cacheWrite1h: 0, webSearch: 0 };

const MODEL_KEYS = new Set(["input", "output", "cache_read", "cache_write_5m", "cache_write_1h"]);
const TOP_KEYS = new Set(["web_search_per_1k", "models", "aliases"]);

/** The line (counting from 1) of the first occurrence of `needle`, or null. */
function lineOf(text: string, needle: string): number | null {
  const i = text.indexOf(needle);
  return i < 0 ? null : text.slice(0, i).split("\n").length;
}

function number(text: string, where: string, key: string, v: unknown): number {
  if (typeof v !== "number" || !Number.isFinite(v) || v < 0) {
    const line = lineOf(text, key);
    throw new Error(`${where}: "${key}" must be a number of 0 or more${line ? ` (line ${line})` : ""}`);
  }
  return v;
}

/** Defaults that are multiples of the input price, without the float noise of 3 x 0.1. */
const exact = (n: number) => Math.round(n * 1e6) / 1e6;

export interface ParsedPrices {
  models: Map<string, PriceRow & { model: string }>;
  aliases: Map<string, string>;
  webSearchPer1k: number | null;
}

/** Reads one price file. Throws an Error that names the problem and the line; the file is then not used at all. */
export function parsePrices(text: string, layer: PriceLayer): ParsedPrices {
  let raw: Record<string, unknown>;
  try {
    raw = Bun.TOML.parse(text) as Record<string, unknown>;
  } catch (e) {
    throw new Error(`not valid TOML: ${(e as Error).message.split("\n")[0]}`);
  }
  for (const k of Object.keys(raw)) {
    if (!TOP_KEYS.has(k)) throw new Error(`unknown key "${k}"${lineOf(text, k) ? ` (line ${lineOf(text, k)})` : ""}`);
  }
  const out: ParsedPrices = { models: new Map(), aliases: new Map(), webSearchPer1k: null };
  if (raw.web_search_per_1k !== undefined) out.webSearchPer1k = number(text, "web_search_per_1k", "web_search_per_1k", raw.web_search_per_1k);
  const models = raw.models ?? {};
  if (typeof models !== "object" || models === null || Array.isArray(models)) throw new Error('"models" must be a table');
  for (const [name, row] of Object.entries(models as Record<string, unknown>)) {
    if (typeof row !== "object" || row === null || Array.isArray(row)) throw new Error(`models."${name}" must be a table`);
    const r = row as Record<string, unknown>;
    for (const k of Object.keys(r)) {
      if (!MODEL_KEYS.has(k)) throw new Error(`models."${name}": unknown key "${k}"${lineOf(text, k) ? ` (line ${lineOf(text, k)})` : ""}`);
    }
    if (r.input === undefined || r.output === undefined) throw new Error(`models."${name}" needs "input" and "output"${lineOf(text, name) ? ` (line ${lineOf(text, name)})` : ""}`);
    const input = number(text, `models."${name}"`, "input", r.input);
    const output = number(text, `models."${name}"`, "output", r.output);
    out.models.set(name.toLowerCase(), {
      model: name,
      input,
      output,
      cacheRead: r.cache_read === undefined ? exact(input * 0.1) : number(text, `models."${name}"`, "cache_read", r.cache_read),
      cacheWrite5m: r.cache_write_5m === undefined ? exact(input * 1.25) : number(text, `models."${name}"`, "cache_write_5m", r.cache_write_5m),
      cacheWrite1h: r.cache_write_1h === undefined ? exact(input * 2) : number(text, `models."${name}"`, "cache_write_1h", r.cache_write_1h),
      layer,
    });
  }
  const aliases = raw.aliases ?? {};
  if (typeof aliases !== "object" || aliases === null || Array.isArray(aliases)) throw new Error('"aliases" must be a table');
  for (const [alias, target] of Object.entries(aliases as Record<string, unknown>)) {
    if (typeof target !== "string" || target === "") throw new Error(`aliases."${alias}" must be a model name${lineOf(text, alias) ? ` (line ${lineOf(text, alias)})` : ""}`);
    out.aliases.set(alias.toLowerCase(), target);
  }
  return out;
}

/** The estimate for a row of tokens at a price row, in USD (not rounded). Cache writes of unknown lifetime are priced at the 5-minute rate. */
export function priceOf(row: PriceRow, t: TokenCounts, webSearchPer1k: number): number {
  const w1h = Math.min(Math.max(t.cacheWrite1h, 0), t.cacheWrite);
  return (
    (t.input * row.input + t.output * row.output + t.cacheRead * row.cacheRead + (t.cacheWrite - w1h) * row.cacheWrite5m + w1h * row.cacheWrite1h) / 1_000_000 +
    (t.webSearch * webSearchPer1k) / 1000
  );
}

/** Four decimals, as every money figure on the wire. */
export function round4(n: number): number {
  return Math.round(n * 10_000) / 10_000;
}

export class PriceBook {
  private cached: PriceTable | null = null;
  private signature = "";
  private checkedAt = 0;
  /** What was already warned about (file and its modification time), so a broken file warns once per change. */
  private warned = new Set<string>();

  constructor(
    private deps: {
      project: () => string | null;
      log: (level: "info" | "warn" | "error", message: string) => void;
      /** Milliseconds since the epoch; tests replace it. */
      now?: () => number;
    },
  ) {}

  /** The three files, lowest layer first. */
  files(): PriceFileInfo[] {
    const project = this.deps.project();
    const builtin = process.env.METAL_PRICES_FILE ?? resolve(import.meta.dir, "..", "..", "registry", "prices.toml");
    const global = join(configRoot(), "prices.toml");
    const list: { layer: PriceLayer; file: string; path: string }[] = [
      { layer: "builtin", file: builtin, path: process.env.METAL_PRICES_FILE ? builtin : "registry/prices.toml" },
      { layer: "global", file: global, path: shortHome(global) },
    ];
    if (project) list.push({ layer: "project", file: join(project, ".metal", "prices.toml"), path: ".metal/prices.toml" });
    return list.map((f) => ({ ...f, exists: existsSync(f.file) }));
  }

  /** The merged table. Files are looked at again when one changed, checked at most once a second. */
  table(force = false): PriceTable {
    const now = (this.deps.now ?? Date.now)();
    if (!force && this.cached && now - this.checkedAt < 1000) return this.cached;
    this.checkedAt = now;
    const files = this.files();
    const signature = files.map((f) => `${f.file}:${f.exists ? statSync(f.file).mtimeMs : "-"}`).join("|");
    if (!force && this.cached && signature === this.signature) return this.cached;
    this.signature = signature;
    const table: PriceTable = { models: new Map(), aliases: new Map(), webSearchPer1k: 0 };
    for (const f of files) {
      if (!f.exists) continue;
      const key = `${f.file}:${statSync(f.file).mtimeMs}`;
      try {
        const parsed = parsePrices(readFileSync(f.file, "utf8"), f.layer);
        for (const [k, v] of parsed.models) table.models.set(k, v);
        for (const [k, v] of parsed.aliases) table.aliases.set(k, v);
        if (parsed.webSearchPer1k !== null) table.webSearchPer1k = parsed.webSearchPer1k;
      } catch (e) {
        if (!this.warned.has(key)) {
          this.warned.add(key);
          this.deps.log("warn", `prices file ${f.path} is not used: ${(e as Error).message}`);
        }
      }
    }
    this.cached = table;
    return table;
  }

  /** The row for a model id: the alias table first, then the exact name, then the longest row name that is a prefix of it. */
  lookup(model: string): (PriceRow & { model: string }) | null {
    const t = this.table();
    return lookupPrice(t, model);
  }

  /** The full name an alias stands for (`sonnet` gives `claude-sonnet-5-5`); the input when it is no alias. */
  resolve(model: string): string {
    return this.table().aliases.get(model.toLowerCase()) ?? model;
  }
}

export function lookupPrice(t: PriceTable, model: string): (PriceRow & { model: string }) | null {
  const name = (t.aliases.get(model.toLowerCase()) ?? model).toLowerCase();
  const exact = t.models.get(name);
  if (exact) return exact;
  let best: (PriceRow & { model: string }) | null = null;
  for (const [k, row] of t.models) {
    if (name.startsWith(k) && (!best || k.length > best.model.length)) best = row;
  }
  return best;
}

function shortHome(file: string): string {
  const rel = relative(homedir(), file);
  return rel !== "" && !rel.startsWith("..") && !isAbsolute(rel) ? `~/${rel}` : file;
}
