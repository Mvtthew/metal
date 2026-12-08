import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { PriceBook, lookupPrice, parsePrices, priceOf, type PriceTable } from "../src/prices";
import { totalsOf, type Group } from "../src/usage";

let base: string;
let project: string;
let saved: Record<string, string | undefined>;
let logs: string[];
let now: number;
const ENV = ["METAL_CONFIG_DIR", "METAL_PRICES_FILE"];

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-prices-"));
  project = join(base, "project");
  mkdirSync(join(project, ".metal"), { recursive: true });
  mkdirSync(join(base, "config"), { recursive: true });
  saved = Object.fromEntries(ENV.map((k) => [k, process.env[k]]));
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_PRICES_FILE = join(base, "builtin.toml");
  logs = [];
  now = 1_000_000;
});

afterEach(() => {
  for (const k of ENV) {
    if (saved[k] === undefined) delete process.env[k];
    else process.env[k] = saved[k];
  }
  rmSync(base, { recursive: true, force: true });
});

const book = () => new PriceBook({ project: () => project, log: (_l, m) => logs.push(m), now: () => now });
const EXAMPLE = readFileSync(resolve(import.meta.dir, "..", "..", "fixtures", "protocol", "files", "prices.example.toml"), "utf8");
const group = (pm: string, t: Partial<Group["t"]>, over: Partial<Group> = {}): Group => ({
  pm,
  sdkOk: false,
  sdkMicro: 0,
  turns: 1,
  t: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, cacheWrite1h: 0, webSearch: 0, ...t },
  ...over,
});

test("the shipped file has no active price rows", () => {
  delete process.env.METAL_PRICES_FILE;
  const shipped = readFileSync(resolve(import.meta.dir, "..", "..", "registry", "prices.toml"), "utf8");
  expect(parsePrices(shipped, "builtin")).toEqual({ models: new Map(), aliases: new Map(), webSearchPer1k: null });
  expect(book().files()[0]).toMatchObject({ layer: "builtin", path: "registry/prices.toml", exists: true });
  expect(book().table().models.size).toBe(0);
});

test("the example file: defaults for the cache prices, exact, prefix and alias lookup", () => {
  writeFileSync(process.env.METAL_PRICES_FILE!, EXAMPLE);
  const b = book();
  const t = b.table();
  expect(t.webSearchPer1k).toBe(10);
  expect(b.lookup("claude-sonnet-5-5")).toMatchObject({ input: 3, output: 15, cacheRead: 0.3, cacheWrite5m: 3.75, cacheWrite1h: 6, layer: "builtin" });
  expect(b.lookup("claude-haiku-5-5")).toMatchObject({ cacheRead: 0.1 });
  expect(b.lookup("claude-sonnet-5-5-20261101")?.model).toBe("claude-sonnet-5-5");
  expect(b.lookup("claude-sonnet-5-5[1m]")?.model).toBe("claude-sonnet-5-5");
  expect(b.lookup("opus")?.model).toBe("claude-opus-5-5");
  expect(b.resolve("sonnet")).toBe("claude-sonnet-5-5");
  expect(b.lookup("claude-fable-5-2")).toBeNull();
  expect(b.lookup("claude-sonnet-4")).toBeNull();
  // The longest prefix wins.
  writeFileSync(process.env.METAL_PRICES_FILE!, `[models."claude-x"]\ninput = 1\noutput = 2\n[models."claude-x-fast"]\ninput = 5\noutput = 6\n`);
  now += 2000;
  expect(book().lookup("claude-x-fast-2")?.input).toBe(5);
  expect(book().lookup("claude-x-2")?.input).toBe(1);
});

test("layers: the user's file replaces a model of the same name; the project's replaces the user's; others stay", () => {
  writeFileSync(process.env.METAL_PRICES_FILE!, EXAMPLE);
  writeFileSync(join(base, "config", "prices.toml"), `[models."claude-sonnet-5-5"]\ninput = 2\noutput = 10\n`);
  writeFileSync(join(project, ".metal", "prices.toml"), `web_search_per_1k = 5\n[models."claude-sonnet-5-5"]\ninput = 1\noutput = 4\n[models."claude-new"]\ninput = 9\noutput = 9\n`);
  const t = book().table();
  expect(t.models.get("claude-sonnet-5-5")).toMatchObject({ input: 1, output: 4, layer: "project" });
  expect(t.models.get("claude-opus-5-5")).toMatchObject({ input: 5, layer: "builtin" });
  expect(t.models.get("claude-new")).toMatchObject({ layer: "project" });
  expect(t.webSearchPer1k).toBe(5);
  expect(book().files().map((f) => [f.layer, f.exists])).toEqual([["builtin", true], ["global", true], ["project", true]]);
});

test("an invalid file is skipped as a whole with one warning that names the file and the key; the lower layers still apply", () => {
  writeFileSync(process.env.METAL_PRICES_FILE!, EXAMPLE);
  const bad = join(project, ".metal", "prices.toml");
  writeFileSync(bad, `[models."claude-sonnet-5-5"]\ninput = -3\noutput = 15\n[models."claude-ok"]\ninput = 1\noutput = 1\n`);
  const b = book();
  expect(b.table().models.get("claude-sonnet-5-5")).toMatchObject({ input: 3, layer: "builtin" });
  expect(b.table().models.has("claude-ok")).toBe(false);
  expect(logs).toHaveLength(1);
  expect(logs[0]).toContain(".metal/prices.toml");
  expect(logs[0]).toContain('"input" must be a number of 0 or more (line 2)');
  now += 2000;
  b.table(); // unchanged file: no second warning
  expect(logs).toHaveLength(1);
  for (const [text, message] of [
    [`[models."a"]\ninput = 1\n`, 'needs "input" and "output"'],
    [`[models."a"]\ninput = 1\noutput = 2\ncolour = 3\n`, 'unknown key "colour"'],
    [`speed = 1\n`, 'unknown key "speed"'],
    [`[models."a"]\ninput = "3"\noutput = 2\n`, "must be a number"],
    [`[aliases]\nx = 3\n`, "must be a model name"],
    [`not toml [[[`, "not valid TOML"],
  ] as const) {
    expect(() => parsePrices(text, "project"), text).toThrow(message);
  }
});

test("the files are read again when one changes, at most once a second; usage.prices forces it", () => {
  writeFileSync(process.env.METAL_PRICES_FILE!, `[models."claude-a"]\ninput = 1\noutput = 2\n`);
  const b = book();
  expect(b.table().models.get("claude-a")?.input).toBe(1);
  writeFileSync(process.env.METAL_PRICES_FILE!, `[models."claude-a"]\ninput = 7\noutput = 2\n`);
  utimesSync(process.env.METAL_PRICES_FILE!, new Date(2030, 0, 1), new Date(2030, 0, 1));
  expect(b.table().models.get("claude-a")?.input).toBe(1); // checked less than a second ago
  now += 1500;
  expect(b.table().models.get("claude-a")?.input).toBe(7);
  writeFileSync(process.env.METAL_PRICES_FILE!, `[models."claude-a"]\ninput = 8\noutput = 2\n`);
  utimesSync(process.env.METAL_PRICES_FILE!, new Date(2031, 0, 1), new Date(2031, 0, 1));
  expect(b.table(true).models.get("claude-a")?.input).toBe(8);
  // A file that appears later is found too.
  writeFileSync(join(project, ".metal", "prices.toml"), `[models."claude-b"]\ninput = 3\noutput = 3\n`);
  now += 1500;
  expect(b.table().models.has("claude-b")).toBe(true);
});

test("the formula, against a hand-computed row with one-hour cache writes and web searches", () => {
  writeFileSync(process.env.METAL_PRICES_FILE!, EXAMPLE);
  const row = book().lookup("claude-sonnet-5-5")!;
  // input 1M * 3 + output 200k * 15 + cacheRead 4M * 0.3 + (cacheWrite 500k - 1h 200k) * 3.75 + 1h 200k * 6, then 30 searches at 10 per 1000.
  const usd = 3 + 3 + 1.2 + 0.3 * 3.75 + 0.2 * 6 + 0.3;
  expect(priceOf(row, { input: 1_000_000, output: 200_000, cacheRead: 4_000_000, cacheWrite: 500_000, cacheWrite1h: 200_000, webSearch: 30 }, 10)).toBeCloseTo(usd, 9);
  expect(usd).toBeCloseTo(9.825, 9);
  // Cache writes that no TTL field accounts for are priced at the 5-minute rate; a 1h part larger than the whole is clamped.
  expect(priceOf(row, { input: 0, output: 0, cacheRead: 0, cacheWrite: 1_000_000, cacheWrite1h: 0, webSearch: 0 }, 0)).toBeCloseTo(3.75, 9);
  expect(priceOf(row, { input: 0, output: 0, cacheRead: 0, cacheWrite: 1_000_000, cacheWrite1h: 5_000_000, webSearch: 0 }, 0)).toBeCloseTo(6, 9);
});

test("an unknown model: the SDK's cost when it is a list price, unpriced when it is a guess; null when nothing is priced", () => {
  const table: PriceTable = { models: new Map(), aliases: new Map(), webSearchPer1k: 0 };
  const listed = group("claude-fable-5-2", { input: 1000, output: 500 }, { sdkOk: true, sdkMicro: 6_310_000 });
  const guessed = group("claude-mystery", { input: 2000, output: 1000, cacheRead: 3000 });
  expect(totalsOf([listed], table)).toMatchObject({ costUsd: 6.31, unpricedTokens: 0, turns: 1 });
  expect(totalsOf([listed, guessed], table)).toMatchObject({ costUsd: 6.31, unpricedTokens: 6000 }); // a lower bound
  expect(totalsOf([guessed], table)).toMatchObject({ costUsd: null, unpricedTokens: 6000 });
  expect(totalsOf([], table)).toMatchObject({ costUsd: 0, unpricedTokens: 0 });
});

test("a price edit changes the cost of rows that are already recorded", () => {
  const table = (input: number): PriceTable => ({ models: new Map([["claude-a", { model: "claude-a", input, output: 0, cacheRead: 0, cacheWrite5m: 0, cacheWrite1h: 0, layer: "project" }]]), aliases: new Map(), webSearchPer1k: 0 });
  const old = group("claude-a", { input: 1_000_000 }, { sdkOk: true, sdkMicro: 1_000_000 });
  expect(totalsOf([old], table(2)).costUsd).toBe(2); // the user's row wins over the SDK's 1.00
  expect(totalsOf([old], table(4)).costUsd).toBe(4);
  expect(totalsOf([old], { models: new Map(), aliases: new Map(), webSearchPer1k: 0 }).costUsd).toBe(1); // row removed: the SDK's figure again
  expect(lookupPrice(table(1), "CLAUDE-A-2")?.model).toBe("claude-a");
});
