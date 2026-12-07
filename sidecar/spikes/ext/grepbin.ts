// Print short context windows around a needle in the bundled CLI binary (reads SDK code only).
const [needle, before = "200", after = "300", max = "6"] = process.argv.slice(2);
const buf = await Bun.file("node_modules/@anthropic-ai/claude-agent-sdk-darwin-arm64/claude").bytes();
const nb = new TextEncoder().encode(needle);
const seen = new Set<string>();
let from = 0, n = 0;
const B = Buffer.from(buf.buffer, buf.byteOffset, buf.byteLength);
while (n < +max) {
  const i = B.indexOf(nb, from);
  if (i < 0) break;
  from = i + nb.length;
  const s = B.subarray(Math.max(0, i - +before), i + +after).toString("latin1").replace(/[^\x20-\x7e]/g, ".");
  const key = s.slice(+before - 40, +before + 80);
  if (seen.has(key)) continue;
  seen.add(key); n++;
  console.log(`--- @${i}\n${s}`);
}
