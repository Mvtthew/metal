import { expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  GET_LIMIT_CHARS,
  MAX_ARTIFACT_BYTES,
  buildArtifacts,
  clipForApp,
  formatArtifacts,
  guessKind,
  pageText,
  readArtifactText,
  resolveArtifact,
  scanArtifacts,
  validateArtifactName,
  writeArtifact,
  type ArtifactAccessRow,
} from "../src/artifacts";

const project = () => mkdtempSync(join(tmpdir(), "metal-art-"));

test("name validation", () => {
  for (const ok of ["a", "plan-v2.md", "reports/auth-map.md", "a/b/c.diff", "x_y.z-1", "a..b", "x".repeat(120)]) expect(validateArtifactName(ok)).toBe(ok);
  const bad = ["", "/etc/x", "../x", "a/../x", "a/./x", ".", "..", ".hidden", "a/.git/x", "a//b", "a/", "with space.md", "a\\b", "a\0b", "caf\u00e9.md", "x".repeat(121), "C:/x"];
  for (const name of bad) expect(() => validateArtifactName(name), JSON.stringify(name)).toThrow();
});

test("a name cannot lead out of the folder, also through a symlink", () => {
  const p = project();
  const outside = mkdtempSync(join(tmpdir(), "metal-art-out-"));
  mkdirSync(join(p, ".metal/artifacts"), { recursive: true });
  symlinkSync(outside, join(p, ".metal/artifacts/link"));
  expect(() => resolveArtifact(p, "link/x.md")).toThrow(/outside/);
  expect(() => writeArtifact(p, "link/x.md", "x")).toThrow(/outside/);
  expect(() => resolveArtifact(p, "../x.md")).toThrow();
  expect(resolveArtifact(p, "ok/x.md")).toBe(join(p, ".metal/artifacts/ok/x.md"));
});

test("write, read and list round trip; the folder is made on demand", () => {
  const p = project();
  expect(scanArtifacts(p)).toEqual([]); // no folder yet
  const w = writeArtifact(p, "reports/a.md", "# A\nh\u00e9llo\n");
  expect(w.size).toBe(Buffer.byteLength("# A\nh\u00e9llo\n"));
  expect(readArtifactText(p, "reports/a.md")).toBe("# A\nh\u00e9llo\n");
  writeArtifact(p, "reports/a.md", "new"); // overwrite
  expect(readArtifactText(p, "reports/a.md")).toBe("new");
  expect(scanArtifacts(p).map((f) => [f.name, f.size])).toEqual([["reports/a.md", 3]]);
});

test("unknown name: the error lists up to 10 existing names", () => {
  const p = project();
  expect(() => readArtifactText(p, "nope.md")).toThrow(/no artifacts yet/);
  for (let i = 0; i < 12; i++) writeArtifact(p, `f${String(i).padStart(2, "0")}.md`, "x");
  let message = "";
  try {
    readArtifactText(p, "nope.md");
  } catch (e) {
    message = (e as Error).message;
  }
  expect(message).toContain("f00.md");
  expect(message).toContain("f09.md");
  expect(message).not.toContain("f10.md");
  expect(message).toContain("2 more");
});

test("size limit is 1 MB of UTF-8 bytes", () => {
  const p = project();
  writeArtifact(p, "max.txt", "a".repeat(MAX_ARTIFACT_BYTES));
  expect(() => writeArtifact(p, "big.txt", "a".repeat(MAX_ARTIFACT_BYTES + 1))).toThrow(/1 MB/);
  // 400 000 three-byte characters are 1.2 MB although they are fewer than 1 000 000 characters.
  expect(() => writeArtifact(p, "wide.txt", "\u20ac".repeat(400_000))).toThrow(/1 MB/);
  expect(scanArtifacts(p).map((f) => f.name)).toEqual(["max.txt"]);
});

test("paging", () => {
  const text = "0123456789".repeat(5); // 50 characters
  expect(pageText(text)).toBe(text);
  const first = pageText(text, 0, 20);
  expect(first).toBe(`${text.slice(0, 20)}\n[30 more characters remain. Call artifact_get again with offset 20 to continue.]`);
  expect(pageText(text, 20, 20)).toContain("offset 40");
  expect(pageText(text, 40, 20)).toBe(text.slice(40));
  expect(pageText(text, 0, 50)).toBe(text);
  // The limit is capped.
  const long = "x".repeat(GET_LIMIT_CHARS + 5);
  expect(pageText(long, 0, 1_000_000)).toContain(`offset ${GET_LIMIT_CHARS}`);
  expect(pageText(long).startsWith("x".repeat(GET_LIMIT_CHARS) + "\n[5 more")).toBe(true);
  expect(() => pageText(text, 50)).toThrow(/past the end/);
  expect(() => pageText(text, -1)).toThrow();
  expect(pageText("", 0)).toBe("");
});

test("the app's read is cut at 200 000 characters", () => {
  expect(clipForApp("abc")).toEqual({ body: "abc", truncated: false });
  const r = clipForApp("x".repeat(200_001));
  expect(r.truncated).toBe(true);
  expect(r.body).toHaveLength(200_000);
  expect(clipForApp("x".repeat(200_000)).truncated).toBe(false);
});

test("kind guess", () => {
  expect(guessKind("a.diff")).toBe("diff");
  expect(guessKind("x/b.PATCH")).toBe("diff");
  expect(guessKind("plan.md")).toBe("other");
  expect(guessKind("diff")).toBe("other");
});

test("buildArtifacts: hand-made file, deleted file, writers and readers, order", () => {
  const p = project();
  writeArtifact(p, "plan.md", "# plan");
  writeArtifact(p, "by-hand.diff", "--- a");
  const files = scanArtifacts(p);
  const t = Date.now();
  const rows = [
    { name: "plan.md", kind: "plan" as const, createdAt: t - 5000 },
    { name: "gone.md", kind: "report" as const, createdAt: t - 5000 },
  ];
  const acc = (name: string, kind: "read" | "write", agent: string, at: number, run = "run-2", agentId: string | null = "a1"): ArtifactAccessRow => ({ name, kind, runId: run, agentId, agent, at });
  const access = [
    acc("plan.md", "write", "Planner #1", t - 3000),
    acc("plan.md", "read", "Dev #1", t - 2000, "run-1", "a4"),
    acc("plan.md", "read", "Dev #1", t - 1000),
    acc("plan.md", "read", "You", t, "run-2", null),
    acc("gone.md", "write", "X", t),
  ];
  const list = buildArtifacts(files, rows, access, "run-2");
  expect(list.map((a) => a.name).sort()).toEqual(["by-hand.diff", "plan.md"]); // gone.md dropped
  const plan = list.find((a) => a.name === "plan.md")!;
  expect(plan.kind).toBe("plan");
  expect(plan.size).toBe(6);
  expect(plan.writers).toMatchObject([{ agentId: "a1", name: "Planner #1" }]);
  expect(plan.readers.map((r) => r.name)).toEqual(["You", "Dev #1"]); // one per name, newest first
  expect(plan.readers[1]!.agentId).toBe("a1"); // the newest Dev #1 read is of this run
  expect(plan.createdAt < plan.updatedAt).toBe(true);
  const hand = list.find((a) => a.name === "by-hand.diff")!;
  expect(hand).toMatchObject({ kind: "diff", writers: [], readers: [] });
  // A read of an earlier run has no agent id.
  expect(buildArtifacts(files, rows, access, "run-9").find((a) => a.name === "plan.md")!.readers.every((r) => r.agentId === null)).toBe(true);
});

test("buildArtifacts sorts newest updatedAt first", () => {
  const files = [
    { name: "old.md", size: 1, mtimeMs: 1_000_000, createdMs: 1_000_000 },
    { name: "new.md", size: 1, mtimeMs: 2_000_000, createdMs: 2_000_000 },
  ];
  expect(buildArtifacts(files, [], [], "run-1").map((a) => a.name)).toEqual(["new.md", "old.md"]);
});

test("scan skips dot files, symlinks and names that cannot be asked for", () => {
  const p = project();
  writeArtifact(p, "ok.md", "x");
  const dir = join(p, ".metal/artifacts");
  writeFileSync(join(dir, ".hidden"), "x");
  writeFileSync(join(dir, "with space.md"), "x");
  symlinkSync(join(dir, "ok.md"), join(dir, "link.md"));
  expect(scanArtifacts(p).map((f) => f.name)).toEqual(["ok.md"]);
  rmSync(join(dir, "ok.md"));
  expect(scanArtifacts(p)).toEqual([]);
});

test("formatArtifacts", () => {
  expect(formatArtifacts([])).toBe("No artifacts yet.");
  const p = project();
  writeArtifact(p, "a.md", "abc");
  const list = buildArtifacts(scanArtifacts(p), [], [{ name: "a.md", kind: "write", runId: "r", agentId: "a1", agent: "Dev #1", at: 1 }], "r");
  expect(formatArtifacts(list)).toMatch(/^a\.md \| other \| by Dev #1 \| 3 bytes \| updated \d{4}-/);
  expect(formatArtifacts(buildArtifacts(scanArtifacts(p), [], [], "r"))).toContain("by someone outside Metal");
  expect(readFileSync(join(p, ".metal/artifacts/a.md"), "utf8")).toBe("abc");
});
