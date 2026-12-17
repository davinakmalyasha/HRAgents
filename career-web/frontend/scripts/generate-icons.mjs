// Tiny zero-dependency PNG icon generator (Node stdlib only: zlib).
// Draws a rounded teal square with a white "K" (5x7 bitmap, scaled) and
// emits valid PNGs for the web manifest + apple touch icon. The maskable
// variant is full-bleed with the glyph kept inside the safe zone.
// Run: npm run icons
import { deflateSync } from "node:zlib";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const outDir = join(dirname(fileURLToPath(import.meta.url)), "..", "public", "icons");
mkdirSync(outDir, { recursive: true });

const BG = [15, 118, 110]; // #0f766e
const FG = [255, 255, 255];

// 5x7 bitmap for "K" (# = filled column pixel).
const GLYPH_K = [
  "#...#",
  "#..#.",
  "#.#..",
  "##...",
  "#.#..",
  "#..#.",
  "#...#",
];

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n += 1) {
    let c = n;
    for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(buf) {
  let crc = 0xffffffff;
  for (let i = 0; i < buf.length; i += 1) {
    crc = (CRC_TABLE[(crc ^ buf[i]) & 0xff] ^ (crc >>> 8)) >>> 0;
  }
  return (crc ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body), 0);
  return Buffer.concat([len, body, crc]);
}

function encodePng(size, rgba) {
  const signature = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // colour type RGBA
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;
  const stride = size * 4 + 1;
  const raw = Buffer.alloc(stride * size);
  for (let y = 0; y < size; y += 1) {
    raw[y * stride] = 0; // filter: none
    rgba.copy(raw, y * stride + 1, y * size * 4, (y + 1) * size * 4);
  }
  const idat = deflateSync(raw, { level: 9 });
  return Buffer.concat([
    signature,
    chunk("IHDR", ihdr),
    chunk("IDAT", idat),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

function renderIcon(size, { rounded = true, glyphScale = 0.52 } = {}) {
  const rgba = Buffer.alloc(size * size * 4, 0);
  const radius = rounded ? size * 0.22 : 0;
  const half = size / 2;
  // Glyph box: width keeps the 5:7 aspect, centred in the square.
  const glyphW = Math.round(size * glyphScale * 0.62);
  const glyphH = Math.round(size * glyphScale);
  const cellW = glyphW / 5;
  const cellH = glyphH / 7;
  const ox = half - glyphW / 2;
  const oy = half - glyphH / 2;

  for (let y = 0; y < size; y += 1) {
    for (let x = 0; x < size; x += 1) {
      const dx = Math.max(radius - x, x - (size - 1 - radius), 0);
      const dy = Math.max(radius - y, y - (size - 1 - radius), 0);
      if (rounded && dx * dx + dy * dy > radius * radius) continue; // transparent corner
      const at = (y * size + x) * 4;
      // Glyph test: which bitmap cell (if any) contains this pixel?
      let r = BG[0];
      let g = BG[1];
      let b = BG[2];
      if (x >= ox && x < ox + glyphW && y >= oy && y < oy + glyphH) {
        const col = Math.min(4, Math.floor((x - ox) / cellW));
        const row = Math.min(6, Math.floor((y - oy) / cellH));
        if (GLYPH_K[row][col] === "#") {
          r = FG[0];
          g = FG[1];
          b = FG[2];
        }
      }
      rgba[at] = r;
      rgba[at + 1] = g;
      rgba[at + 2] = b;
      rgba[at + 3] = 255;
    }
  }
  return rgba;
}

const targets = [
  ["icon-192.png", 192, {}],
  ["icon-512.png", 512, {}],
  // Maskable: full-bleed background (no rounding), smaller glyph safe zone.
  ["maskable-512.png", 512, { rounded: false, glyphScale: 0.42 }],
  ["apple-touch-icon.png", 180, { rounded: false }],
];

for (const [name, size, opts] of targets) {
  const png = encodePng(size, renderIcon(size, opts));
  writeFileSync(join(outDir, name), png);
  console.log(`${name}: ${size}x${size}, ${png.length} bytes`);
}
