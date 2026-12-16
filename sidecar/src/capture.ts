// Capture tools: a page in a headless Chrome-family browser, or an open window of a Mac app.
// The process runner is a parameter so tests never start a browser.
import { existsSync, mkdtempSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

export interface RunResult {
  code: number;
  stdout: string;
  stderr: string;
}
export type Run = (cmd: string[], opts?: { timeoutMs?: number }) => Promise<RunResult>;

/** The real runner: Bun.spawn with a timeout (the process is killed when it runs out). */
export const defaultRun: Run = async (cmd, opts) => {
  const timeoutMs = opts?.timeoutMs ?? 30_000;
  const proc = Bun.spawn(cmd, { stdout: "pipe", stderr: "pipe", stdin: "ignore" });
  let timedOut = false;
  const timer = setTimeout(() => {
    timedOut = true;
    proc.kill();
  }, timeoutMs);
  try {
    const [stdout, stderr, code] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text(), proc.exited]);
    return { code: timedOut ? 124 : code, stdout, stderr: timedOut ? `${stderr}\ntimed out after ${timeoutMs} ms` : stderr };
  } finally {
    clearTimeout(timer);
  }
};

const CHROME_PATHS = [
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "/Applications/Chromium.app/Contents/MacOS/Chromium",
  "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
  "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
];

export function findChrome(env: Record<string, string | undefined> = process.env, exists: (p: string) => boolean = existsSync): string {
  if (env.METAL_CHROME) return env.METAL_CHROME;
  const found = CHROME_PATHS.find((p) => exists(p));
  if (!found) throw new Error("No Chrome-family browser found. Install Google Chrome or set METAL_CHROME.");
  return found;
}

const clamp = (v: number, lo: number, hi: number) => Math.round(Math.min(hi, Math.max(lo, Number.isFinite(v) ? v : lo)));
const tail = (s: string) => s.trim().split("\n").slice(-6).join("\n").slice(-600);

function checkOutput(path: string, code: number, stderr: string, what: string, hint = "") {
  const size = existsSync(path) ? statSync(path).size : 0;
  if (code !== 0 || size === 0) {
    const why = code !== 0 ? `exit code ${code}` : "no image was written";
    throw new Error(`${what} failed (${why})${tail(stderr) ? `: ${tail(stderr)}` : ""}${hint ? ` ${hint}` : ""}`);
  }
}

export interface CaptureUrlArgs {
  url: string;
  width?: number;
  height?: number;
  waitMs?: number;
}

export async function captureUrl(args: CaptureUrlArgs, outPath: string, run: Run = defaultRun, env: Record<string, string | undefined> = process.env): Promise<void> {
  let parsed: URL;
  try {
    parsed = new URL(args.url);
  } catch {
    throw new Error(`"${args.url}" is not a valid URL`);
  }
  if (!["http:", "https:", "file:"].includes(parsed.protocol)) throw new Error(`only http, https and file URLs can be captured, not ${parsed.protocol}`);
  const width = clamp(args.width ?? 1280, 320, 3840);
  const height = clamp(args.height ?? 800, 240, 10000);
  const waitMs = clamp(args.waitMs ?? 2000, 0, 15000);
  const chrome = findChrome(env);
  const profile = mkdtempSync(join(tmpdir(), "metal-chrome-"));
  try {
    const r = await run(
      [chrome, "--headless=new", "--disable-gpu", "--hide-scrollbars", "--no-first-run", `--user-data-dir=${profile}`, `--window-size=${width},${height}`, `--virtual-time-budget=${waitMs}`, `--screenshot=${outPath}`, parsed.href],
      { timeoutMs: 30_000 },
    );
    checkOutput(outPath, r.code, r.stderr, "The browser capture");
  } finally {
    rmSync(profile, { recursive: true, force: true });
  }
}

export interface WindowInfo {
  id: number;
  app: string;
  title: string;
  layer: number;
  w: number;
  h: number;
}

const LIST_SCRIPT = `ObjC.import('CoreGraphics');
const list = ObjC.deepUnwrap(ObjC.castRefToObject($.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly | $.kCGWindowListExcludeDesktopElements, 0)));
JSON.stringify(list.map(function (x) { var b = x.kCGWindowBounds || {}; return { id: x.kCGWindowNumber, app: x.kCGWindowOwnerName || "", title: x.kCGWindowName || "", layer: x.kCGWindowLayer, w: b.Width || 0, h: b.Height || 0 }; }));`;

export async function listWindows(run: Run = defaultRun): Promise<WindowInfo[]> {
  const r = await run(["osascript", "-l", "JavaScript", "-e", LIST_SCRIPT], { timeoutMs: 15_000 });
  if (r.code !== 0) throw new Error(`Listing the open windows failed: ${tail(r.stderr)}`);
  // osascript prints the result of the last expression; a log line may come first.
  const text = r.stdout.trim();
  try {
    return JSON.parse(text) as WindowInfo[];
  } catch {
    throw new Error(`Listing the open windows gave no JSON: ${text.slice(0, 200)}`);
  }
}

/** The app name as compared and remembered: lower case, without a trailing ".app". */
export const appKey = (app: string): string => app.trim().toLowerCase().replace(/\.app$/, "");

export function pickWindow(windows: readonly WindowInfo[], app: string, windowTitle?: string): WindowInfo {
  const want = appKey(app);
  const title = windowTitle?.trim().toLowerCase();
  const candidates = windows.filter(
    (w) => w.layer === 0 && appKey(w.app) === want && (!title || w.title.toLowerCase().includes(title)) && w.w >= 50 && w.h >= 50,
  );
  if (candidates.length === 0) {
    const apps = [...new Set(windows.filter((w) => w.layer === 0 && w.w >= 50 && w.h >= 50).map((w) => w.app))].sort();
    throw new Error(`No open window of "${app}"${title ? ` with "${windowTitle}" in its title` : ""}. Apps that have windows: ${apps.join(", ") || "none"}.`);
  }
  return candidates.reduce((best, w) => (w.w * w.h > best.w * best.h ? w : best));
}

export async function captureWindow(windowId: number, outPath: string, run: Run = defaultRun): Promise<void> {
  const r = await run(["/usr/sbin/screencapture", "-x", "-o", "-l", String(windowId), outPath], { timeoutMs: 15_000 });
  checkOutput(outPath, r.code, r.stderr, "The window capture", "Metal may need the Screen Recording permission: System Settings > Privacy & Security > Screen & System Audio Recording.");
}
