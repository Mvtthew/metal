import { expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  buildNotes,
  formatSearch,
  latestPerName,
  readNote,
  resolveNote,
  scanNotes,
  searchNotes,
  startMemory,
  titleOf,
  validateNotePath,
  writeNote,
  type AccessRow,
} from "../src/memory";

const project = () => mkdtempSync(join(tmpdir(), "metal-mem-"));

test("path validation", () => {
  for (const ok of ["a.md", "decisions/auth.md", "a/b/c.md", "with space.md"]) expect(validateNotePath(ok)).toBe(ok);
  for (const bad of ["", "a.txt", "a", "/etc/x.md", "../x.md", "a/../x.md", "a/./x.md", ".hidden.md", "a/.git/x.md", "a//b.md", "C:/x.md", "a\\b.md", "a\0.md", "x".repeat(198) + ".md"]) {
    expect(() => validateNotePath(bad), bad).toThrow();
  }
  expect(validateNotePath("x".repeat(197) + ".md")).toHaveLength(200);
});

test("title is the first # heading or the file name", () => {
  expect(titleOf("a/b.md", "text\n# The title\n# second")).toBe("The title");
  expect(titleOf("a/b.md", "## sub\nno heading")).toBe("b");
  expect(titleOf("x.md", "#nospace")).toBe("x");
});

test("write creates folders, read returns the body, limits are enforced", () => {
  const p = project();
  writeNote(p, "shared", null, "conventions/errors.md", "# Errors\n\nNo unwrap.\n");
  expect(readFileSync(join(p, ".metal/memory/shared/conventions/errors.md"), "utf8")).toBe("# Errors\n\nNo unwrap.\n");
  expect(readNote(p, "shared", null, "conventions/errors.md")).toContain("No unwrap");
  writeNote(p, "role", "developer", "build.md", "cargo build");
  expect(readFileSync(join(p, ".metal/memory/roles/developer/build.md"), "utf8")).toBe("cargo build");
  expect(() => readNote(p, "shared", null, "missing.md")).toThrow(/no note/);
  expect(() => writeNote(p, "shared", null, "big.md", "x".repeat(100_001))).toThrow(/100000/);
  writeNote(p, "shared", null, "ok.md", "x".repeat(100_000));
  expect(() => writeNote(p, "role", "../x", "a.md", "x")).toThrow(/role name/);
  expect(() => writeNote(p, "role", null, "a.md", "x")).toThrow(/role name/);
  expect(() => writeNote(p, "shared", null, "../escape.md", "x")).toThrow();
});

test("a symlink inside the notes folder cannot lead out of it", () => {
  const p = project();
  const outside = mkdtempSync(join(tmpdir(), "metal-out-"));
  writeFileSync(join(outside, "secret.md"), "secret");
  mkdirSync(join(p, ".metal/memory/shared"), { recursive: true });
  symlinkSync(outside, join(p, ".metal/memory/shared/link"));
  expect(() => resolveNote(p, "shared", null, "link/secret.md")).toThrow(/outside/);
  expect(() => writeNote(p, "shared", null, "link/new.md", "x")).toThrow(/outside/);
  expect(scanNotes(p)).toEqual([]); // symlinks are not followed by the scan
});

test("scan lists shared notes, then each role's, with titles; hand-made files and dot folders", () => {
  const p = project();
  const mem = join(p, ".metal/memory");
  mkdirSync(join(mem, "shared/sub"), { recursive: true });
  mkdirSync(join(mem, "shared/.git"), { recursive: true });
  mkdirSync(join(mem, "roles/developer"), { recursive: true });
  mkdirSync(join(mem, "roles/Bad_Name"), { recursive: true });
  writeFileSync(join(mem, "shared/b.md"), "# B note\n");
  writeFileSync(join(mem, "shared/sub/a.md"), "no heading");
  writeFileSync(join(mem, "shared/notes.txt"), "ignored");
  writeFileSync(join(mem, "shared/.git/x.md"), "ignored");
  writeFileSync(join(mem, "roles/developer/cmd.md"), "# Commands\n");
  writeFileSync(join(mem, "roles/Bad_Name/x.md"), "ignored");
  const notes = scanNotes(p);
  expect(notes.map((n) => `${n.scope}:${n.role ?? "-"}:${n.path}:${n.title}`)).toEqual(["shared:-:b.md:B note", "shared:-:sub/a.md:a", "role:developer:cmd.md:Commands"]);
  expect(notes[0]!.size).toBe(9);
});

test("search is case-insensitive over path and body, shows up to 3 lines, lists everything for an empty query, caps at 50", () => {
  const p = project();
  writeNote(p, "shared", null, "auth/tokens.md", "# Tokens\nline Keychain one\nnothing\nkeychain two\nKEYCHAIN three\nkeychain four\n");
  writeNote(p, "shared", null, "keychain-layout.md", "# Layout\nno body match\n");
  writeNote(p, "shared", null, "other.md", "# Other\n");
  writeNote(p, "role", "developer", "mine.md", "# Mine\nkeychain here\n");
  writeNote(p, "role", "tester", "theirs.md", "# Theirs\nkeychain there\n");
  const shared = { scope: "shared" as const, role: null };
  const r = searchNotes(p, [shared, { scope: "role", role: "developer" }], "KeyChain");
  expect(r.hits.map((h) => `${h.scope}:${h.path}`)).toEqual(["shared:auth/tokens.md", "shared:keychain-layout.md", "role:mine.md"]);
  expect(r.hits[0]!.lines).toEqual([
    { line: 2, text: "line Keychain one" },
    { line: 4, text: "keychain two" },
    { line: 5, text: "KEYCHAIN three" },
  ]);
  expect(r.hits[1]!.lines).toEqual([]); // matched by path only
  expect(searchNotes(p, [shared], "").hits).toHaveLength(3);
  expect(formatSearch(r, "KeyChain")).toContain("[shared] auth/tokens.md - Tokens\n  2: line Keychain one");
  expect(formatSearch(searchNotes(p, [shared], "zzz"), "zzz")).toBe('No notes match "zzz".');
  for (let i = 0; i < 55; i++) writeNote(p, "shared", null, `many/n${i}.md`, "# n\n");
  const all = searchNotes(p, [shared], "");
  expect(all.hits).toHaveLength(50);
  expect(all.total).toBe(58);
  expect(formatSearch(all, "")).toContain("8 more notes");
});

const row = (over: Partial<AccessRow>): AccessRow => ({ scope: "shared", role: null, path: "a.md", kind: "read", runId: "run-2", agentId: "a1", agent: "Leader #1", at: 1000, ...over });

test("accesses: one entry per name, latest time, newest first; agent id only for the current run", () => {
  const rows = [
    row({ at: 1000 }),
    row({ at: 3000 }),
    row({ agent: "Developer #1", agentId: "a4", at: 2000 }),
    row({ agent: "Developer #1", agentId: "a9", runId: "run-1", at: 500 }),
    row({ agent: "Explorer #1", agentId: "a2", runId: "run-1", at: 4000 }),
  ];
  const r = latestPerName(rows, "run-2");
  expect(r.map((a) => [a.name, a.agentId])).toEqual([["Explorer #1", null], ["Leader #1", "a1"], ["Developer #1", "a4"]]);
  expect(r[1]!.time).toMatch(/^\d{4}-\d\d-\d\dT.*[+-]\d\d:\d\d$/);
});

test("buildNotes joins accesses to files and ignores accesses of files that are gone", () => {
  const files = [
    { scope: "shared" as const, role: null, path: "a.md", title: "A", size: 3, mtimeMs: 5000 },
    { scope: "role" as const, role: "developer", path: "a.md", title: "A2", size: 4, mtimeMs: 6000 },
  ];
  const rows = [
    row({ kind: "write", agent: "You", agentId: null }),
    row({ kind: "read" }),
    row({ scope: "role", role: "developer", agent: "Developer #1", agentId: "a4", kind: "read" }),
    row({ path: "gone.md", kind: "write" }),
  ];
  const notes = buildNotes(files, rows, "run-2");
  expect(notes).toHaveLength(2);
  expect(notes[0]).toMatchObject({ scope: "shared", role: null, path: "a.md", title: "A", size: 3 });
  expect(notes[0]!.writers.map((w) => w.name)).toEqual(["You"]);
  expect(notes[0]!.readers.map((w) => w.name)).toEqual(["Leader #1"]);
  expect(notes[1]!.readers.map((w) => w.name)).toEqual(["Developer #1"]);
  expect(notes[1]!.writers).toEqual([]);
});

test("start memory: full text when short, a list when over 6000 characters, one line for shared notes", () => {
  const short = [{ path: "cmd.md", title: "Commands", body: "# Commands\ncargo build\n" }];
  const a = startMemory("Developer", short, 3, true, true);
  expect(a.injected).toEqual(["cmd.md"]);
  expect(a.text).toContain("## Developer memory");
  expect(a.text).toContain("### cmd.md\n# Commands\ncargo build");
  expect(a.text).toContain("There are 3 shared notes in this project. Use memory_search");
  const big = [{ path: "a.md", title: "A", body: "x".repeat(3001) }, { path: "b.md", title: "B", body: "y".repeat(3000) }];
  const b = startMemory("Developer", big, 1, true, true);
  expect(b.injected).toEqual([]);
  expect(b.text).toContain("- a.md: A\n- b.md: B");
  expect(b.text).toContain("memory_read");
  expect(b.text).not.toContain("xxx");
  expect(b.text).toContain("There is 1 shared note");
  const exactly = [{ path: "a.md", title: "A", body: "x".repeat(6000) }];
  expect(startMemory("D", exactly, 0, true, true).injected).toEqual(["a.md"]);
  expect(startMemory("D", [], 0, true, true).text).toBe("");
  expect(startMemory("D", [], 2, true, false).text).not.toContain("memory_search");
});

test("writeNote returns the file time, and two writes in one millisecond still differ", () => {
  const p = project();
  let previous = writeNote(p, "shared", null, "t.md", "one");
  for (let i = 0; i < 30; i++) {
    const next = writeNote(p, "shared", null, "t.md", `v${i}`);
    expect(Math.floor(next)).toBeGreaterThan(Math.floor(previous));
    previous = next;
  }
});
