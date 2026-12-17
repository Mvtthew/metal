import { expect, test } from "bun:test";
import { TaskBoard, formatTasks } from "../src/tasks";

const a4 = { id: "a4", name: "Developer #1" };

test("ids count up from 1; create stores title, detail and the creator", () => {
  const b = new TaskBoard("run-1");
  const t = b.create({ title: " Token storage ", detail: "in the keychain", createdBy: "Leader #1" });
  expect(t).toMatchObject({ id: 1, title: "Token storage", detail: "in the keychain", status: "todo", ownerId: null, owner: null, createdBy: "Leader #1", note: null });
  expect(b.create({ title: "Second", createdBy: "Master" }).id).toBe(2);
  expect(b.create({ title: "x", detail: "  ", createdBy: "Master" }).detail).toBeNull();
  expect(() => b.create({ title: "", createdBy: "m" })).toThrow(/empty/);
  expect(() => b.create({ title: "x".repeat(201), createdBy: "m" })).toThrow(/200/);
  expect(() => b.create({ title: "x", detail: "x".repeat(4001), createdBy: "m" })).toThrow(/4000/);
});

test("moving to doing with no owner makes the caller the owner; an explicit owner is kept", () => {
  const b = new TaskBoard("run-1");
  b.create({ title: "one", createdBy: "m" });
  b.create({ title: "two", createdBy: "m", owner: { id: "a7", name: "Tester #1" } });
  expect(b.update(1, { status: "doing" }, a4)).toMatchObject({ status: "doing", ownerId: "a4", owner: "Developer #1" });
  expect(b.update(2, { status: "doing" }, a4)).toMatchObject({ ownerId: "a7", owner: "Tester #1" });
  // A patch that clears the owner while moving to doing still ends with the caller as owner.
  b.create({ title: "three", createdBy: "m" });
  expect(b.update(3, { status: "doing", owner: null }, a4)).toMatchObject({ ownerId: "a4" });
  expect(b.update(1, { owner: { id: "a8", name: "Tester #2" } }, a4)).toMatchObject({ ownerId: "a8", owner: "Tester #2" });
  expect(b.update(1, { owner: null }, a4)).toMatchObject({ ownerId: null, owner: null });
});

test("update changes status, note, title, detail; an empty note clears it; unknown id fails", () => {
  const b = new TaskBoard("run-1");
  b.create({ title: "one", createdBy: "m" });
  const t = b.update(1, { status: "blocked", note: "waits for the decision", title: "uno", detail: "d" }, a4);
  expect(t).toMatchObject({ status: "blocked", note: "waits for the decision", title: "uno", detail: "d" });
  expect(b.update(1, { note: "" }, a4).note).toBeNull();
  expect(b.update(1, { detail: "" }, a4).detail).toBeNull();
  expect(() => b.update(9, {}, a4)).toThrow(/no task 9/);
  expect(() => b.update(1, { note: "x".repeat(4001) }, a4)).toThrow(/4000/);
  expect(() => b.update(1, { title: " " }, a4)).toThrow(/empty/);
  expect(b.get(1)!.updatedAt >= b.get(1)!.createdAt).toBe(true);
});

test("an owner from an earlier run keeps its name but not its id; ids continue after a reload", () => {
  const b = new TaskBoard("run-1");
  b.create({ title: "one", createdBy: "m", owner: { id: "a4", name: "Developer #1" } });
  b.create({ title: "two", createdBy: "m" });
  const stored = [b.stored(1), b.stored(2)];
  expect(b.list()[0]!.ownerId).toBe("a4");
  const next = new TaskBoard("run-2", stored);
  expect(next.list()[0]).toMatchObject({ ownerId: null, owner: "Developer #1" });
  expect(next.list()[1]).toMatchObject({ ownerId: null, owner: null });
  expect(next.create({ title: "three", createdBy: "m" }).id).toBe(3);
  // The new run sets an owner again: the id is valid again.
  expect(next.update(1, { owner: { id: "a2", name: "Developer #1" } }, a4).ownerId).toBe("a2");
});

test("list filters by status and formats compactly", () => {
  const b = new TaskBoard("run-1");
  b.create({ title: "one", createdBy: "m" });
  b.create({ title: "two", createdBy: "m", owner: { id: "a4", name: "Developer #1" } });
  b.update(2, { status: "blocked", note: "waits" }, a4);
  expect(b.list("blocked").map((t) => t.id)).toEqual([2]);
  expect(formatTasks(b.list())).toBe("#1 [todo] one\n#2 [blocked] (Developer #1 a4) two - waits");
  expect(formatTasks([])).toBe("No tasks.");
});

test("ids are not reused after a restart: the store's counter keeps the highest id", async () => {
  const { mkdtempSync, rmSync } = await import("node:fs");
  const { tmpdir } = await import("node:os");
  const { join } = await import("node:path");
  const { Store } = await import("../src/store");
  const dir = mkdtempSync(join(tmpdir(), "metal-counter-"));
  try {
    let store = new Store(dir);
    let b = new TaskBoard("run-1", store.loadTasks(), undefined, store.counter("task_id"));
    for (const title of ["one", "two", "three"]) store.saveTask(b.stored(b.create({ title, createdBy: "m" }).id));
    expect(store.counter("task_id")).toBe(3);
    b.delete(3);
    store.deleteTask(3);
    store.close();
    store = new Store(dir);
    b = new TaskBoard("run-2", store.loadTasks(), undefined, store.counter("task_id"));
    expect(b.create({ title: "four", createdBy: "m" }).id).toBe(4);
    // A counter of 0 (a database from before it existed) falls back to the highest stored id.
    expect(new TaskBoard("run-3", store.loadTasks(), undefined, 0).create({ title: "x", createdBy: "m" }).id).toBe(3);
    store.raiseCounter("task_id", 2); // a lower value is ignored
    expect(store.counter("task_id")).toBe(3);
    store.close();
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("formatTasks shows the open agent a task is linked to", () => {
  const b = new TaskBoard("run-1");
  b.create({ title: "one", createdBy: "m" });
  b.create({ title: "two", createdBy: "m" });
  expect(formatTasks(b.list(), new Map([[2, "Developer #1"]]))).toBe("#1 [todo] one\n#2 [todo] two [agent: Developer #1]");
});

import { filesOverlap } from "../src/tasks";

test("needs: unknown id, self, cycle", () => {
  const b = new TaskBoard("r1");
  const t1 = b.create({ title: "a", createdBy: "x" });
  expect(() => b.create({ title: "b", createdBy: "x", needs: [9] })).toThrow("#9");
  const t2 = b.create({ title: "b", createdBy: "x", needs: [t1.id, t1.id] });
  expect(t2.needs).toEqual([t1.id]);
  expect(() => b.update(t1.id, { needs: [t1.id] }, a4)).toThrow("itself");
  expect(() => b.update(t1.id, { needs: [t2.id] }, a4)).toThrow("cycle");
});

test("filesOverlap", () => {
  expect(filesOverlap(["a.ts"], ["a.ts"])).toEqual(["a.ts"]);
  expect(filesOverlap(["src/a.ts", "b.ts"], ["src/"])).toEqual(["src/a.ts"]);
  expect(filesOverlap(["src/ui/"], ["src/"])).toEqual(["src/ui/"]);
  expect(filesOverlap(["src/"], ["src/ui/"])).toEqual(["src/"]);
  expect(filesOverlap(["a.ts"], ["b.ts", "c/"])).toEqual([]);
  expect(filesOverlap(["./src/a.ts"], ["src/"])).toEqual(["src/a.ts"]);
});

test("unmetNeeds and freedBy", () => {
  const b = new TaskBoard("r1");
  const t1 = b.create({ title: "a", createdBy: "x" });
  const t2 = b.create({ title: "b", createdBy: "x" });
  const t3 = b.create({ title: "c", createdBy: "x", needs: [t1.id, t2.id] });
  expect(b.unmetNeeds(t3.id).map((t) => t.id)).toEqual([1, 2]);
  b.update(t1.id, { status: "done" }, a4);
  expect(b.freedBy(t1.id)).toEqual([]);
  b.update(t2.id, { status: "done" }, a4);
  expect(b.freedBy(t2.id).map((t) => t.id)).toEqual([3]);
  b.delete(t1.id);
  expect(b.unmetNeeds(t3.id)).toEqual([]);
});

test("files are cleaned; old stored tasks load with empty lists", () => {
  const b = new TaskBoard("r1", [{ task: { id: 1, title: "t", detail: null, status: "todo", ownerId: null, owner: null, createdBy: "x", note: null, createdAt: "x", updatedAt: "x" } as never, ownerRun: null }]);
  expect(b.get(1)!.needs).toEqual([]);
  expect(b.get(1)!.files).toEqual([]);
  const t = b.create({ title: "n", createdBy: "x", files: [" ./a.ts ", "", "a.ts", "d/"], tier: "hard" });
  expect(t.files).toEqual(["a.ts", "d/"]);
  expect(formatTasks([b.update(t.id, { needs: [1] }, a4)])).toContain("needs #1");
});
