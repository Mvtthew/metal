import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { Event as EventSchema, Request, Response } from "../src/protocol";

const dir = resolve(import.meta.dir, "..", "..", "fixtures", "protocol");
const read = (f: string) => JSON.parse(readFileSync(join(dir, f), "utf8"));

test("the trash, pin and cleanup fixtures parse", () => {
  for (const f of ["request.trash_put.json", "request.trash_restore.json", "request.trash_empty.json", "request.pin_set.json", "request.cleanup_run.json", "request.cleanup_undo.json", "request.cleanup_settings_set.json"]) {
    expect(Request.safeParse(read(f)).success, f).toBe(true);
  }
  expect(Request.parse(read("request.cleanup_run.json"))).toMatchObject({ method: "cleanup.run", params: { target: "role", role: "developer", mode: "clean" } });
  for (const f of ["response.cleanup_run.json", "response.trash_restore.json"]) expect(Response.safeParse(read(f)).success, f).toBe(true);
  for (const f of ["event.trash_updated.json", "event.cleanup_finished.json", "event.cleanup_settings_updated.json"]) expect(EventSchema.safeParse(read(f)).success, f).toBe(true);
  expect(EventSchema.parse(read("event.cleanup_finished.json"))).toMatchObject({ event: "cleanup.finished", trigger: "auto", savedChars: 1450, runId: null });
});
