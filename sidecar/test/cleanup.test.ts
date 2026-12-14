import { describe, expect, test } from "bun:test";
import {
  type CleanupArtifact,
  type CleanupNote,
  isScratch,
  isUnreadStale,
  missingPaths,
  noteKey,
  planArtifactCleanup,
  planNoteCleanup,
} from "../src/cleanup";

const DAY = 86_400_000;
const NOW = 100 * DAY;
const rules = { now: NOW, unreadRuns: 20, unreadDays: 14 };

function note(p: Partial<CleanupNote> & { path: string }): CleanupNote {
  return {
    scope: "shared",
    role: null,
    body: `body of ${p.path}`,
    pinned: false,
    lastAccessAt: null,
    runsSinceAccess: 0,
    ...p,
  };
}

describe("noteKey", () => {
  test("distinguishes scope, role and path", () => {
    expect(noteKey({ scope: "shared", role: null, path: "a" })).not.toBe(noteKey({ scope: "role", role: "x", path: "a" }));
  });
});

describe("rule 1 empty", () => {
  test("trashes empty and whitespace, not pinned", () => {
    const plan = planNoteCleanup(
      [note({ path: "a", body: "" }), note({ path: "b", body: " \n\t\n" }), note({ path: "c", body: "", pinned: true })],
      rules,
    );
    expect(plan.trash).toEqual([
      { scope: "shared", role: null, path: "a", reason: "empty" },
      { scope: "shared", role: null, path: "b", reason: "empty" },
    ]);
  });
});

describe("rule 2 duplicates", () => {
  test("normalises line endings and whitespace", () => {
    const plan = planNoteCleanup([note({ path: "a", body: "x\r\ny\r\n" }), note({ path: "bb", body: "  x\ny" })], rules);
    expect(plan.trash).toEqual([{ scope: "shared", role: null, path: "bb", reason: "duplicate of a" }]);
  });
  test("pinned wins, and is not trashed itself", () => {
    const plan = planNoteCleanup(
      [note({ path: "a", body: "same", lastAccessAt: 5 }), note({ path: "zzz", body: "same", pinned: true })],
      rules,
    );
    expect(plan.trash.map((t) => [t.path, t.reason])).toEqual([["a", "duplicate of zzz"]]);
  });
  test("two pinned duplicates are both kept", () => {
    const plan = planNoteCleanup([note({ path: "a", body: "s", pinned: true }), note({ path: "b", body: "s", pinned: true })], rules);
    expect(plan.trash).toEqual([]);
  });
  test("most recently accessed wins over shorter path; null is oldest", () => {
    const plan = planNoteCleanup(
      [
        note({ path: "a", body: "s", lastAccessAt: 1 }),
        note({ path: "bbb", body: "s", lastAccessAt: 9 }),
        note({ path: "c", body: "s", lastAccessAt: null }),
      ],
      rules,
    );
    expect(plan.trash.map((t) => [t.path, t.reason]).sort()).toEqual([
      ["a", "duplicate of bbb"],
      ["c", "duplicate of bbb"],
    ]);
  });
  test("then shortest path, then alphabetical", () => {
    const p1 = planNoteCleanup([note({ path: "bb", body: "s" }), note({ path: "a", body: "s" })], rules);
    expect(p1.trash[0]?.path).toBe("bb");
    const p2 = planNoteCleanup([note({ path: "b", body: "s" }), note({ path: "a", body: "s" })], rules);
    expect(p2.trash[0]).toMatchObject({ path: "b", reason: "duplicate of a" });
  });
  test("different scope or role is not a duplicate", () => {
    const plan = planNoteCleanup(
      [
        note({ path: "a", body: "s" }),
        note({ path: "a", body: "s", scope: "role", role: "r1" }),
        note({ path: "a", body: "s", scope: "role", role: "r2" }),
      ],
      rules,
    );
    expect(plan.trash).toEqual([]);
  });
});

describe("rule 3 unread stale", () => {
  const stale = { lastAccessAt: NOW - 15 * DAY, runsSinceAccess: 20 };
  test("isUnreadStale conditions", () => {
    expect(isUnreadStale(note({ path: "a", ...stale }), rules)).toBe(true);
    expect(isUnreadStale(note({ path: "a", ...stale, pinned: true }), rules)).toBe(false);
    expect(isUnreadStale(note({ path: "a", ...stale, lastAccessAt: null }), rules)).toBe(false);
    expect(isUnreadStale(note({ path: "a", ...stale, runsSinceAccess: 19 }), rules)).toBe(false);
    expect(isUnreadStale(note({ path: "a", ...stale, lastAccessAt: NOW - 14 * DAY }), rules)).toBe(false);
  });
  test("plan trashes with reason", () => {
    const plan = planNoteCleanup([note({ path: "a", ...stale, runsSinceAccess: 25 })], rules);
    expect(plan.trash).toEqual([{ scope: "shared", role: null, path: "a", reason: "not read for 25 runs" }]);
  });
});

describe("rule 4 repeated lines", () => {
  const long = "This is a long repeated line.";
  test("removes later repeats, collapses blanks, appears once", () => {
    const body = `${long}\nshort\nshort\n\n\n\n${long}\n\n\n\nend`;
    const plan = planNoteCleanup([note({ path: "a", body })], rules);
    expect(plan.trash).toEqual([]);
    expect(plan.rewrite).toEqual([
      { scope: "shared", role: null, path: "a", body: `${long}\nshort\nshort\n\n\n\n\n\nend`.replace(/\n{4,}/g, "\n\n\n") },
    ]);
  });
  test("skips code fences, headings, table rows, short lines", () => {
    const h = "# a heading that is long enough";
    const t = "| a | table | row | long enough |";
    const body = `${h}\n${h}\n${t}\n${t}\nshort\nshort\n\`\`\`\n${long}\n${long}\n\`\`\`\n${long}`;
    const plan = planNoteCleanup([note({ path: "a", body })], rules);
    expect(plan.rewrite).toEqual([]);
  });
  test("fence content does not count as seen", () => {
    const body = `\`\`\`\n${long}\n\`\`\`\n${long}`;
    expect(planNoteCleanup([note({ path: "a", body })], rules).rewrite).toEqual([]);
  });
  test("pinned notes are not rewritten", () => {
    const plan = planNoteCleanup([note({ path: "a", body: `${long}\n${long}`, pinned: true })], rules);
    expect(plan.rewrite).toEqual([]);
  });
  test("a trashed note is not also rewritten", () => {
    const plan = planNoteCleanup([note({ path: "a", body: `${long}\n${long}`, lastAccessAt: 0, runsSinceAccess: 50 })], rules);
    expect(plan.trash.length).toBe(1);
    expect(plan.rewrite).toEqual([]);
  });
});

describe("missingPaths", () => {
  const body = [
    "See `src/real.ts` and `src/gone.rs:12-40` and `src/gone.rs:3`.",
    "Also `https://example.com/a/b.html`, `src/*.ts`, `/abs/x.ts`, `~/x/y.ts`, `a b/c.ts`, `noslash.ts`, `dir/noext`, `dir/file.verylong`.",
    "Again `src/gone2.md` and `src/real.ts:1`.",
    "```",
    "`fenced/missing.ts`",
    "```",
  ].join("\n");
  test("returns only missing relative paths, deduped", () => {
    expect(missingPaths(body, (p) => p === "src/real.ts")).toEqual(["src/gone.rs", "src/gone2.md"]);
  });
});

describe("artifacts", () => {
  const ar = { now: NOW, unreadDays: 14, activeRunIds: ["live"] };
  function art(p: Partial<CleanupArtifact> & { name: string }): CleanupArtifact {
    return { kind: "report", pinned: false, lastAccessAt: null, lastWriteRunId: null, ...p };
  }
  test("isScratch", () => {
    expect(isScratch({ name: "a", kind: "diff" })).toBe(true);
    expect(isScratch({ name: "a", kind: "other" })).toBe(true);
    expect(isScratch({ name: "results/x", kind: "report" })).toBe(true);
    expect(isScratch({ name: "a", kind: "plan" })).toBe(false);
  });
  test("scratch from a finished run is trashed; active, null and pinned are not", () => {
    const out = planArtifactCleanup(
      [
        art({ name: "d1", kind: "diff", lastWriteRunId: "done" }),
        art({ name: "results/r", lastWriteRunId: "done" }),
        art({ name: "d2", kind: "diff", lastWriteRunId: "live" }),
        art({ name: "d3", kind: "diff", lastWriteRunId: null }),
        art({ name: "d4", kind: "diff", lastWriteRunId: "done", pinned: true }),
        art({ name: "plan", kind: "plan", lastWriteRunId: "done" }),
      ],
      ar,
    );
    expect(out).toEqual([
      { name: "d1", reason: "scratch from a finished run" },
      { name: "results/r", reason: "scratch from a finished run" },
    ]);
  });
  test("unused for days; scratch rule wins; null access and pinned excluded", () => {
    const out = planArtifactCleanup(
      [
        art({ name: "old", lastAccessAt: NOW - 20 * DAY }),
        art({ name: "edge", lastAccessAt: NOW - 14 * DAY }),
        art({ name: "never", lastAccessAt: null }),
        art({ name: "pin", lastAccessAt: 0, pinned: true }),
        art({ name: "both", kind: "diff", lastAccessAt: 0, lastWriteRunId: "done" }),
        art({ name: "liveold", kind: "diff", lastAccessAt: NOW - 30 * DAY, lastWriteRunId: "live" }),
      ],
      ar,
    );
    expect(out).toEqual([
      { name: "old", reason: "not used for 20 days" },
      { name: "both", reason: "scratch from a finished run" },
      { name: "liveold", reason: "not used for 30 days" },
    ]);
  });
});
