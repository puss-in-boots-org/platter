// Draws Platter's icon (a vinyl record with an amber label) and writes
// icons/*.png + icons/icon.ico.  Run: node tools/make-icon.mjs
import { writeFileSync, mkdirSync } from "node:fs";
import { deflateSync } from "node:zlib";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const out = join(dirname(fileURLToPath(import.meta.url)), "..", "icons");
mkdirSync(out, { recursive: true });

const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);

// Colour at (x, y) in -1..1 space, or null outside the disc.
function shade(x, y) {
  const r = Math.hypot(x, y), a = Math.atan2(y, x);
  if (r > 0.96 || r < 0.055) return null;
  if (r < 0.4) {
    // Label: amber with a darker rim ring and a tiny spindle ring.
    let c = mix([255, 176, 82], [255, 104, 46], (y + 0.4) / 0.8);
    if (r > 0.36) c = mix(c, [120, 50, 20], 0.55);
    if (r < 0.1) c = mix(c, [60, 30, 14], 0.35);
    return c;
  }
  let v = 22 + 6 * Math.sin(r * 140);              // grooves
  if (r > 0.93 || r < 0.44) v = 30;                // lead-in / run-out
  const sheen = Math.pow(Math.max(0, Math.cos(2 * (a + Math.PI / 4))), 6);
  v += 70 * sheen * (0.4 + 0.6 * r);
  return [v * 1.02, v * 0.96, v * 0.92];
}

function render(size) {
  const px = Buffer.alloc(size * size * 4), ss = 4;
  for (let j = 0; j < size; j++) for (let i = 0; i < size; i++) {
    let acc = [0, 0, 0], n = 0;
    for (let sj = 0; sj < ss; sj++) for (let si = 0; si < ss; si++) {
      const x = ((i + (si + 0.5) / ss) / size) * 2 - 1, y = ((j + (sj + 0.5) / ss) / size) * 2 - 1;
      const c = shade(x, y);
      if (c) { acc = acc.map((v, k) => v + c[k]); n++; }
    }
    const o = (j * size + i) * 4;
    if (n) for (let k = 0; k < 3; k++) px[o + k] = Math.min(255, Math.round(acc[k] / n));
    px[o + 3] = Math.round((n / (ss * ss)) * 255);
  }
  return px;
}

const crcTable = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
const crc = (buf) => { let c = 0xffffffff; for (const b of buf) c = crcTable[(c ^ b) & 255] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
function chunk(type, data) {
  const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
  const td = Buffer.concat([Buffer.from(type), data]);
  const c = Buffer.alloc(4); c.writeUInt32BE(crc(td));
  return Buffer.concat([len, td, c]);
}
function png(size) {
  const px = render(size), raw = Buffer.alloc((size * 4 + 1) * size);
  for (let y = 0; y < size; y++) px.copy(raw, y * (size * 4 + 1) + 1, y * size * 4, (y + 1) * size * 4);
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0); ihdr.writeUInt32BE(size, 4); ihdr[8] = 8; ihdr[9] = 6;
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}

const sizes = [16, 24, 32, 48, 64, 128, 256];
const pngs = Object.fromEntries(sizes.map((s) => [s, png(s)]));
writeFileSync(join(out, "32x32.png"), pngs[32]);
writeFileSync(join(out, "128x128.png"), pngs[128]);
writeFileSync(join(out, "icon.png"), png(512));

// ICO with PNG entries.
const head = Buffer.alloc(6); head.writeUInt16LE(1, 2); head.writeUInt16LE(sizes.length, 4);
let offset = 6 + 16 * sizes.length;
const dir = sizes.map((s) => {
  const e = Buffer.alloc(16);
  e[0] = s % 256; e[1] = s % 256; e.writeUInt16LE(1, 4); e.writeUInt16LE(32, 6);
  e.writeUInt32LE(pngs[s].length, 8); e.writeUInt32LE(offset, 12);
  offset += pngs[s].length;
  return e;
});
writeFileSync(join(out, "icon.ico"), Buffer.concat([head, ...dir, ...sizes.map((s) => pngs[s])]));
console.log("icons written to", out);
