import { expect, test } from "bun:test";
import { writeFileSync } from "node:fs";
import { captureUrl, captureWindow, findChrome, pickWindow, type Run, type WindowInfo } from "../src/capture";

const ENV = { METAL_CHROME: "/fake/chrome" };
const PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==", "base64");

function fake(code = 0, write = true) {
  const calls: string[][] = [];
  const run: Run = async (cmd) => {
    calls.push(cmd);
    const out = cmd.find((a) => a.startsWith("--screenshot="))?.slice(13) ?? cmd.at(-1)!;
    if (write) writeFileSync(out, PNG);
    return { code, stdout: "", stderr: code ? "boom line" : "" };
  };
  return { run, calls };
}

test("captureUrl builds the browser command", async () => {
  const f = fake();
  const out = `/tmp/metal-cap-${Date.now()}.png`;
  await captureUrl({ url: "https://example.com/a", width: 1000, height: 2000, waitMs: 500 }, out, f.run, ENV);
  const c = f.calls[0]!;
  expect(c[0]).toBe("/fake/chrome");
  for (const a of ["--headless=new", "--disable-gpu", "--hide-scrollbars", "--no-first-run", "--window-size=1000,2000", "--virtual-time-budget=500", `--screenshot=${out}`]) expect(c).toContain(a);
  expect(c.some((a) => a.startsWith("--user-data-dir="))).toBe(true);
  expect(c.at(-1)).toBe("https://example.com/a");
});

test("captureUrl refuses other schemes and clamps sizes", async () => {
  const f = fake();
  await expect(captureUrl({ url: "javascript:alert(1)" }, "/tmp/x.png", f.run, ENV)).rejects.toThrow("only http");
  await expect(captureUrl({ url: "ftp://a/b" }, "/tmp/x.png", f.run, ENV)).rejects.toThrow("only http");
  expect(f.calls).toHaveLength(0);
  await captureUrl({ url: "file:///tmp/a.html", width: 10, height: 99999, waitMs: 99999 }, `/tmp/metal-cap-b-${Date.now()}.png`, f.run, ENV);
  expect(f.calls[0]).toContain("--window-size=320,10000");
  expect(f.calls[0]).toContain("--virtual-time-budget=15000");
  await captureUrl({ url: "http://a/", width: 99999, height: 1, waitMs: -5 }, `/tmp/metal-cap-c-${Date.now()}.png`, f.run, ENV);
  expect(f.calls[1]).toContain("--window-size=3840,240");
  expect(f.calls[1]).toContain("--virtual-time-budget=0");
});

test("captureUrl throws on a failing exit and a missing file", async () => {
  await expect(captureUrl({ url: "http://a/" }, `/tmp/metal-cap-d-${Date.now()}.png`, fake(1).run, ENV)).rejects.toThrow("boom line");
  await expect(captureUrl({ url: "http://a/" }, `/tmp/metal-cap-e-${Date.now()}.png`, fake(0, false).run, ENV)).rejects.toThrow("no image");
});

test("captureWindow runs screencapture and explains a failure", async () => {
  const f = fake();
  await captureWindow(42, `/tmp/metal-cap-f-${Date.now()}.png`, f.run);
  expect(f.calls[0]!.slice(0, 5)).toEqual(["/usr/sbin/screencapture", "-x", "-o", "-l", "42"]);
  await expect(captureWindow(42, `/tmp/metal-cap-g-${Date.now()}.png`, fake(0, false).run)).rejects.toThrow("Screen Recording");
});

const W = (id: number, app: string, title: string, w = 800, h = 600, layer = 0): WindowInfo => ({ id, app, title, layer, w, h });

test("pickWindow", () => {
  const ws = [W(1, "Safari", "Docs", 500, 500), W(2, "Safari", "Mail tips", 900, 700), W(3, "Safari", "bar", 900, 700, 25), W(4, "Notes", "n", 30, 30), W(5, "Finder", "f")];
  expect(pickWindow(ws, "safari").id).toBe(2);
  expect(pickWindow(ws, "Safari.app").id).toBe(2);
  expect(pickWindow(ws, "SAFARI", "docs").id).toBe(1);
  expect(() => pickWindow(ws, "Notes")).toThrow('No open window of "Notes"');
  try {
    pickWindow(ws, "Mail", "x");
  } catch (e) {
    expect((e as Error).message).toContain("Finder, Safari");
    expect((e as Error).message).toContain('"x"');
  }
  expect(() => pickWindow(ws, "Safari", "zzz")).toThrow();
});

test("findChrome order and override", () => {
  const all = (p: string) => p.includes("Chromium") || p.includes("Brave");
  expect(findChrome({}, all)).toContain("Chromium");
  expect(findChrome({ METAL_CHROME: "/x" }, all)).toBe("/x");
  expect(() => findChrome({}, () => false)).toThrow("No Chrome-family browser found. Install Google Chrome or set METAL_CHROME.");
});
