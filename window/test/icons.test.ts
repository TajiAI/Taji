import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { inflateSync } from "node:zlib";

const at = (p: string) => readFileSync(join(import.meta.dirname, "..", p));

// RGBA, 8-bit, non-interlaced PNGs only: what the icons are exported as.
function pixels(png: Buffer): { w: number; colours: Set<string>; alphas: Set<number> } {
  let w = 0;
  let h = 0;
  const idat: Buffer[] = [];
  for (let i = 8; i < png.length; ) {
    const len = png.readUInt32BE(i);
    const type = png.toString("latin1", i + 4, i + 8);
    const body = png.subarray(i + 8, i + 8 + len);
    if (type === "IHDR") {
      w = body.readUInt32BE(0);
      h = body.readUInt32BE(4);
      expect([body[8], body[9], body[12]]).toEqual([8, 6, 0]);
    } else if (type === "IDAT") idat.push(body);
    i += 12 + len;
  }
  const raw = inflateSync(Buffer.concat(idat));
  const stride = w * 4;
  const colours = new Set<string>();
  const alphas = new Set<number>();
  let prev = Buffer.alloc(stride);
  for (let y = 0; y < h; y++) {
    const o = y * (stride + 1);
    const line = Buffer.from(raw.subarray(o + 1, o + 1 + stride));
    for (let x = 0; x < stride; x++) {
      const a = x >= 4 ? line[x - 4] : 0;
      const b = prev[x];
      const c = x >= 4 ? prev[x - 4] : 0;
      const f = raw[o];
      const p = a + b - c;
      const paeth = Math.abs(p - a) <= Math.abs(p - b) && Math.abs(p - a) <= Math.abs(p - c) ? a : Math.abs(p - b) <= Math.abs(p - c) ? b : c;
      line[x] = (line[x] + (f === 1 ? a : f === 2 ? b : f === 3 ? (a + b) >> 1 : f === 4 ? paeth : 0)) & 255;
    }
    for (let x = 0; x < stride; x += 4) {
      colours.add(line.toString("hex", x, x + 4));
      alphas.add(line[x + 3]);
    }
    prev = line;
  }
  return { w, colours, alphas };
}

const PNG = Buffer.from([0x89, 0x50, 0x4e, 0x47]);

// An .icns is a table of typed payloads after its 8-byte header; iconutil stores its 16 and 32 px non-retina reps as ARGB, not PNG.
function icnsPngs(icns: Buffer): Buffer[] {
  const out: Buffer[] = [];
  for (let i = 8; i < icns.length; ) {
    const len = icns.readUInt32BE(i + 4);
    const body = icns.subarray(i + 8, i + len);
    if (body.subarray(0, 4).equals(PNG)) out.push(body);
    i += len;
  }
  return out;
}

// An .ico is a directory of 16-byte entries pointing at PNG payloads.
function icoPngs(ico: Buffer): Buffer[] {
  return Array.from({ length: ico.readUInt16LE(4) }, (_, n) => {
    const e = 6 + n * 16;
    return ico.subarray(ico.readUInt32LE(e + 12), ico.readUInt32LE(e + 12) + ico.readUInt32LE(e + 8));
  });
}

test("the app icons are the mark, not a flat square, at every size", () => {
  const sets = [
    { name: "Taji.icns", pngs: icnsPngs(at("Taji.icns")), sizes: [32, 64, 128, 256, 512, 1024] },
    { name: "Taji.ico", pngs: icoPngs(at("Taji.ico")), sizes: [16, 24, 32, 48, 64, 256] },
  ];
  for (const { name, pngs, sizes } of sets) {
    const got = pngs.map(pixels);
    for (const g of got) expect(g.colours.size).toBeGreaterThan(1);
    expect([name, [...new Set(got.map((g) => g.w))].sort((a, b) => a - b)]).toEqual([name, sizes]);
  }
});

test("the tray image is the mark, and the macOS templates are black on transparent", () => {
  expect(pixels(at("tray/Taji.png")).colours.size).toBeGreaterThan(1);
  for (const [file, w] of [["tray/TajiTemplate.png", 16], ["tray/TajiTemplate@2x.png", 32]] as const) {
    const t = pixels(at(file));
    expect(t.w).toBe(w);
    expect(t.alphas.has(0)).toBe(true);
    expect([...t.alphas].some((a) => a > 0)).toBe(true);
    expect([...t.colours].every((c) => c.startsWith("000000") || c.endsWith("00"))).toBe(true);
  }
});
