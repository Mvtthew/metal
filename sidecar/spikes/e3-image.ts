// Spike E3: image content block in a streaming-input user message.
import { query } from "@anthropic-ai/claude-agent-sdk";
import { deflateSync } from "node:zlib";
import { InputQueue, baseOptions, log, observe } from "./common";

const CWD = "/private/tmp/claude-502/s/734572389245/scratchpad/spike-cwd";
function crc32(buf: Uint8Array) {
  let c, crc = ~0;
  for (const b of buf) { c = (crc ^ b) & 0xff; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; crc = (crc >>> 8) ^ c; }
  return ~crc >>> 0;
}
function chunk(type: string, data: Uint8Array) {
  const out = Buffer.alloc(12 + data.length);
  out.writeUInt32BE(data.length, 0); out.write(type, 4, "ascii"); Buffer.from(data).copy(out, 8);
  out.writeUInt32BE(crc32(out.subarray(4, 8 + data.length)), 8 + data.length);
  return out;
}
function solidPng(w: number, h: number, [r = 0, g = 0, b = 0]: number[]) {
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = 2;
  const row = Buffer.alloc(1 + w * 3); for (let i = 0; i < w; i++) { row[1 + i * 3] = r; row[2 + i * 3] = g; row[3 + i * 3] = b; }
  const raw = Buffer.concat(Array.from({ length: h }, () => row));
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", new Uint8Array())]);
}
const data = solidPng(32, 32, [255, 0, 0]).toString("base64");

const input = new InputQueue();
const q = query({ prompt: input, options: baseOptions("personal", { cwd: CWD, maxTurns: 1 }) });
const timer = setTimeout(() => { log("e3", "TIMEOUT"); q.close(); }, 90_000);
// InputQueue.push only takes text; bypass by pushing a raw message through the private items/waiters path.
const msg = {
  type: "user",
  parent_tool_use_id: null,
  message: { role: "user", content: [
    { type: "text", text: "What colour is this image? One word." },
    { type: "image", source: { type: "base64", media_type: "image/png", data } },
  ] },
};
const w = (input as any).waiters.shift();
if (w) w({ value: msg, done: false }); else (input as any).items.push(msg);
for await (const m of q) {
  if (m.type === "stream_event") continue;
  log("e3", observe("personal", "E3", m));
  if (m.type === "result") input.close();
}
clearTimeout(timer);
