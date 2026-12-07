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
