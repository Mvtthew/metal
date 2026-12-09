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
  expect(() => b.create({ title: "x", detail: "x".repeat(2001), createdBy: "m" })).toThrow(/2000/);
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
  expect(() => b.update(1, { note: "x".repeat(2001) }, a4)).toThrow(/2000/);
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
