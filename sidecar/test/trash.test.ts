import { afterEach, beforeEach, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Store } from "../src/store";
import { emptyTrash, purgeTrash, restoreTrash, trashArtifact, trashNote, trashRoot } from "../src/trash";

let dir: string;
let store: Store;
const meta = { by: "me", reason: "test" };
const note = (...p: string[]) => join(dir, ".metal", "memory", ...p);
const art = (n: string) => join(dir, ".metal", "artifacts", n);

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "metal-trash-"));
  store = new Store(dir);
});
afterEach(() => {
  store.close();
  rmSync(dir, { recursive: true, force: true });
});

function put(file: string, text: string) {
  mkdirSync(join(file, ".."), { recursive: true });
  writeFileSync(file, text);
}

test("shared note: trash and restore", () => {
  put(note("shared", "a.md"), "# A\nbody");
  const row = trashNote(dir, store, "shared", null, "a.md", meta);
  expect(existsSync(note("shared", "a.md"))).toBe(false);
  expect(store.allTrash().map((r) => r.id)).toEqual([row.id]);
  expect(store.getTrash(row.id)?.body).toBe("# A\nbody");
  restoreTrash(dir, store, row.id);
  expect(readFileSync(note("shared", "a.md"), "utf8")).toBe("# A\nbody");
  expect(store.allTrash()).toEqual([]);
});

test("role note in a subfolder: folder removed then recreated", () => {
  put(note("roles", "dev", "sub", "n.md"), "x");
  const row = trashNote(dir, store, "role", "dev", "sub/n.md", meta);
  expect(existsSync(note("roles", "dev", "sub"))).toBe(false);
  expect(row.role).toBe("dev");
  restoreTrash(dir, store, row.id);
  expect(readFileSync(note("roles", "dev", "sub", "n.md"), "utf8")).toBe("x");
});

test("artifact keeps kind and createdAt", () => {
  put(art("p/x.diff"), "d");
  store.saveArtifact({ name: "p/x.diff", kind: "diff", createdAt: 1234 });
  const row = trashArtifact(dir, store, "p/x.diff", { ...meta, cleanupId: "c1" });
  expect(existsSync(art("p"))).toBe(false);
  expect(store.allArtifacts()).toEqual([]);
  expect(store.trashByCleanup("c1").length).toBe(1);
  restoreTrash(dir, store, row.id);
  expect(readFileSync(art("p/x.diff"), "utf8")).toBe("d");
  expect(store.allArtifacts()).toEqual([{ name: "p/x.diff", kind: "diff", createdAt: 1234 }]);
});

test("restore refused when taken or unknown", () => {
  put(note("shared", "a.md"), "1");
  const row = trashNote(dir, store, "shared", null, "a.md", meta);
  put(note("shared", "a.md"), "2");
  expect(() => restoreTrash(dir, store, row.id)).toThrow("a.md already exists");
  expect(store.getTrash(row.id)).not.toBeNull();
  expect(() => restoreTrash(dir, store, "nope")).toThrow("not in trash");
});

test("purge by age and empty, tolerating a missing file", () => {
  put(art("o.txt"), "o");
  put(art("n.txt"), "n");
  put(note("shared", "a.md"), "1");
  store.saveArtifact({ name: "o.txt", kind: "other", createdAt: 1 });
  const old = trashArtifact(dir, store, "o.txt", { ...meta, now: 100 });
  trashArtifact(dir, store, "n.txt", { ...meta, now: 200 });
  trashNote(dir, store, "shared", null, "a.md", { ...meta, now: 300 });
  expect(store.allTrash().map((r) => r.deletedAt)).toEqual([300, 200, 100]);
  rmSync(join(trashRoot(dir), "artifacts", old.id));
  expect(purgeTrash(dir, store, 150)).toBe(1);
  expect(store.allTrash().length).toBe(2);
  expect(emptyTrash(dir, store)).toBe(2);
  expect(store.allTrash()).toEqual([]);
});

test("pins: set, list, clear, removed on trash", () => {
  const pin = { kind: "note" as const, scope: "shared" as const, role: null, path: "a.md" };
  const rp = { kind: "note" as const, scope: "role" as const, role: "dev", path: "b.md" };
  store.setPin(pin, true);
  store.setPin(pin, true);
  store.setPin(rp, true);
  expect(store.allPins().length).toBe(2);
  expect(store.allPins()).toContainEqual(rp);
  store.setPin(rp, false);
  expect(store.allPins()).toEqual([pin]);
  put(note("shared", "a.md"), "1");
  trashNote(dir, store, "shared", null, "a.md", meta);
  expect(store.allPins()).toEqual([]);
  put(art("z.txt"), "z");
  const ap = { kind: "artifact" as const, scope: null, role: null, path: "z.txt" };
  store.setPin(ap, true);
  expect(store.allPins()).toEqual([ap]);
  trashArtifact(dir, store, "z.txt", meta);
  expect(store.allPins()).toEqual([]);
});

test(".metal/.gitignore contains trash/", () => {
  expect(readFileSync(join(dir, ".metal", ".gitignore"), "utf8")).toContain("trash/");
});
