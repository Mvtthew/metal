import { expect, test } from "bun:test";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { InputQueue } from "../src/agent";
import { MAX_ATTACHMENT_BYTES, messageContent, prepareAttachments, sniffImage } from "../src/attachments";
import { inputs, lastQueue, sdk, sessions, useChat, userLines } from "./chat-harness";

// Image attachments: the type is read from the bytes, limits, the copy in .metal/attachments, and the content array.

const chat = useChat();
const PNG = Buffer.from("89504e470d0a1a0a0000000d49484452", "hex");
const JPEG = Buffer.from("ffd8ffe000104a464946", "hex");
const GIF = Buffer.from("474946383961010001", "hex");
const WEBP = Buffer.concat([Buffer.from("RIFF"), Buffer.from([0x24, 0, 0, 0]), Buffer.from("WEBPVP8 ")]);
const file = (name: string, bytes: Uint8Array | string) => {
  const p = join(chat.base, name);
  writeFileSync(p, bytes);
  return p;
};
const copies = () => {
  const dir = join(chat.project, ".metal", "attachments");
  return existsSync(dir) ? readdirSync(dir, { recursive: true }).map(String).filter((f) => !f.endsWith(".gitignore") && f.includes("-")) : [];
};

test("the type comes from the first bytes, not the name", () => {
  expect(sniffImage(PNG)).toBe("image/png");
  expect(sniffImage(JPEG)).toBe("image/jpeg");
  expect(sniffImage(GIF)).toBe("image/gif");
  expect(sniffImage(Buffer.from("474946383761", "hex"))).toBe("image/gif");
  expect(sniffImage(WEBP)).toBe("image/webp");
  expect(sniffImage(Buffer.from("%PDF-1.7 more bytes"))).toBeNull();
  expect(sniffImage(Buffer.from("RIFF....WAVEfmt "))).toBeNull();
  expect(sniffImage(new Uint8Array())).toBeNull();
});

test("a good image is copied into .metal/attachments/<run>/<id>-<name> and the copy's path is used", async () => {
  const { o, master } = await chat.withMaster();
  sdk.result(master);
  const shot = file("Screen Shot.png", PNG);
  await o.sendToMaster("look", [shot]);
  const line = userLines(master).at(-1)!;
  expect(line.attachments).toHaveLength(1);
  const a = line.attachments[0]!;
  expect(a).toMatchObject({ name: "Screen Shot.png", mediaType: "image/png" });
  expect(a.path.startsWith(join(chat.project, ".metal", "attachments", "run-1") + "/")).toBe(true);
  expect(a.path).toMatch(/\/[0-9a-z]+-Screen Shot\.png$/);
  expect(readFileSync(a.path)).toEqual(PNG);
  // the folder keeps itself out of git
  expect(readFileSync(join(chat.project, ".metal", "attachments", ".gitignore"), "utf8")).toBe("*\n");
  // the session got text plus a base64 image block read at delivery
  const content = inputs(master).at(-1) as any[];
  expect(content).toEqual([
    { type: "text", text: "look" },
    { type: "image", source: { type: "base64", media_type: "image/png", data: PNG.toString("base64") } },
  ]);
});

test("a queued message keeps its images and they are read when it is delivered", async () => {
  const { o, master } = await chat.withMaster();
  await o.sendToMaster("see this", [file("a.jpg", JPEG), file("b.gif", GIF)]);
  const queued = o.snapshot().queues[0]!.items[0]!;
  expect(queued.attachments.map((a) => [a.name, a.mediaType])).toEqual([["a.jpg", "image/jpeg"], ["b.gif", "image/gif"]]);
  expect(lastQueue(chat.events, master.info.id)).toEqual(["see this"]);
  sdk.result(master);
  const content = inputs(master).at(-1) as any[];
  expect(content.map((b) => b.type)).toEqual(["text", "image", "image"]);
  expect(content[1].source.media_type).toBe("image/jpeg");
  expect(userLines(master).at(-1)!.attachments.map((a) => a.name)).toEqual(["a.jpg", "b.gif"]);
});

test("every check fails the whole request with a clear message, and nothing is queued or copied", async () => {
  const { o, master } = await chat.withMaster();
  const good = file("good.png", PNG);
  const cases: [string[], RegExp][] = [
    [[join(chat.base, "missing.png")], /missing\.png: the file does not exist/],
    [[chat.base], /not a file/],
    [[file("notes.png", "not an image at all, only text")], /notes\.png: not a PNG, JPEG, GIF or WebP/],
    [[file("doc.pdf", "%PDF-1.4 ...")], /doc\.pdf: not a PNG/],
    [[good, file("big.png", Buffer.concat([PNG, Buffer.alloc(MAX_ATTACHMENT_BYTES)]))], /big\.png: .* more than the 5 MB limit/],
    [Array.from({ length: 11 }, () => good), /at most 10 images/],
  ];
  for (const [paths, message] of cases) {
    await expect(o.sendToMaster("x", paths)).rejects.toThrow(message);
    expect(() => o.sendToAgent(master.info.id, "x", paths)).toThrow(message);
  }
  expect(copies()).toEqual([]);
  expect(master.queueItems()).toEqual([]);
  expect(o.snapshot().queues).toEqual([]);
  expect(o.snapshot().messages.filter((m) => m.text === "x")).toEqual([]);
  // exactly 10 and exactly 5 MB are fine
  const ten = Array.from({ length: 10 }, (_, i) => file(`ok${i}.png`, PNG));
  await o.sendToMaster("ten", ten);
  expect(master.queueItems()[0]!.attachments).toHaveLength(10);
  expect(new Set(master.queueItems()[0]!.attachments.map((a) => a.path)).size).toBe(10);
  const edge = file("edge.png", Buffer.concat([PNG, Buffer.alloc(MAX_ATTACHMENT_BYTES - PNG.length)]));
  expect(prepareAttachments([edge], chat.project, "run-1", () => "x")).toHaveLength(1);
});

test("a new Master's first message carries its images", async () => {
  const o = chat.make();
  o.openProject(chat.project);
  await o.sendToMaster("start here", [file("first.webp", WEBP)]);
  const master = sessions(o).get(o.snapshot().agents[0]!.id)!;
  const content = inputs(master).at(-1) as any[];
  expect(content.map((b) => b.type)).toEqual(["text", "image"]);
  expect(content[1].source.media_type).toBe("image/webp");
  expect(userLines(master)[0]).toMatchObject({ text: "start here", attachments: [{ name: "first.webp", mediaType: "image/webp" }] });
});

test("the content array has no text block for an empty text, and a file that vanished becomes a note", () => {
  const dir = join(chat.base, "m");
  mkdirSync(dir, { recursive: true });
  const p = join(dir, "x.png");
  writeFileSync(p, PNG);
  const att = { path: p, name: "x.png", mediaType: "image/png" };
  expect(messageContent("", [att]).map((b: any) => b.type)).toEqual(["image"]);
  expect(messageContent("hi", [])).toEqual([{ type: "text", text: "hi" }]);
  expect(messageContent("hi", [{ ...att, path: join(dir, "gone.png") }])).toEqual([
    { type: "text", text: "hi" },
    { type: "text", text: "[The image x.png could not be read.]" },
  ]);
  const q = new InputQueue();
  q.push("plain");
  q.push("", [att]);
  const items = (q as any).items as { message: { content: unknown } }[];
  expect(items[0]!.message.content).toBe("plain");
  expect((items[1]!.message.content as any[]).map((b) => b.type)).toEqual(["image"]);
});
