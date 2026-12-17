import { expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { brotliDecompressSync, gunzipSync } from "node:zlib";
import { build } from "vite";
import { vivid } from "@taji/kit/vivid";
import { toPosix } from "./src/sources";
import { kitBuild, precompress, runtimeBuild } from "./vite.config";

test("each text file the build writes gets .br and .gz copies that decode to it, and nothing else does", () => {
  const dir = mkdtempSync(join(tmpdir(), "taji-pack-"));
  mkdirSync(join(dir, "assets"));
  const big = "export const row = { symbol: 'AAPL', last: 1 };\n".repeat(500);
  const files: [string, string | Buffer][] = [
    ["assets/app.js", big],
    ["index.html", `<!doctype html>${big}`],
    ["assets/cue.wav", Buffer.alloc(4096)],
    ["assets/glyph.png", big],
    ["assets/font.woff2", big],
    ["tiny.json", "{}"],
  ];
  for (const [name, body] of files) writeFileSync(join(dir, name), body);
  precompress(dir);
  const copies = readdirSync(dir, { recursive: true, encoding: "utf8" }).map(toPosix).filter((name) => /\.(br|gz)$/.test(name)).sort();
  expect(copies).toEqual(["assets/app.js.br", "assets/app.js.gz", "assets/cue.wav.br", "assets/cue.wav.gz", "index.html.br", "index.html.gz"]);
  for (const [name, body] of files.filter(([name]) => copies.includes(`${name}.br`))) {
    expect(brotliDecompressSync(readFileSync(join(dir, `${name}.br`))).equals(Buffer.from(body))).toBe(true);
    expect(gunzipSync(readFileSync(join(dir, `${name}.gz`))).equals(Buffer.from(body))).toBe(true);
    expect(readFileSync(join(dir, `${name}.br`)).length).toBeLessThan(readFileSync(join(dir, name)).length);
  }
});

test("the frame's kit.css carries tokens.css's Display-P3 mirror, built in", async () => {
  const dir = mkdtempSync(join(tmpdir(), "taji-kit-"));
  await build(kitBuild(dir));
  const built = readFileSync(join(dir, "kit.css"), "utf8");
  const tokens = readFileSync(new URL(import.meta.resolve("@taji/kit/tokens.css")), "utf8");
  // Every token whose sRGB colour has a vivid twin (tokens.css holds `:root` rules alone).
  const names = [...new Set([...tokens.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/(--[\w-]+):\s*([^;{}]+)[;}]/g)].filter((m) => vivid(m[2]!.trim()) !== m[2]!.trim()).map((m) => m[1]!))];
  expect(names).toContain("--up");
  // The minifier respells each colour, so the block is read for its names, each vivid.
  const p3 = built.slice(built.search(/@media\s*\(color-gamut:\s*p3\)/));
  expect(names.filter((name) => !new RegExp(`${name}:\\s*oklch\\(`).test(p3))).toEqual([]);
});

test("a written pane's boot parses only what boot keeps: Base UI is in parts.js, which plugin.js and kit.js import", async () => {
  const out = mkdtempSync(join(tmpdir(), "taji-runtime-"));
  await runtimeBuild(out);
  const dir = join(out, "frame", "runtime", readdirSync(join(out, "frame", "runtime"))[0]!);
  const js = (name: string) => readFileSync(join(dir, name), "utf8");
  const imports = (name: string) => [...new Set([...js(name).matchAll(/from "\.\/([\w-]+\.js)"/g)].map((m) => m[1]!))].sort();
  /** The bytes of `name` under a `// <path>` module header naming `@base-ui/react`. */
  const baseUi = (name: string) =>
    js(name)
      .split(/^(?=\/\/ \S+$)/m)
      .filter((part) => /^\/\/ \S*@base-ui\+react/.test(part))
      .reduce((sum, part) => sum + part.length, 0);
  expect(imports("boot.js")).toEqual(["rolldown-runtime.js", "shared.js"]);
  expect(imports("shared.js")).toEqual(["rolldown-runtime.js"]);
  // Boot keeps Base UI's CSP provider alone (`realm.tsx`); every pane mount parses boot's graph before it connects.
  expect(baseUi("boot.js") + baseUi("shared.js")).toBeLessThan(4096);
  expect(baseUi("parts.js")).toBeGreaterThan(100_000);
  for (const entry of ["plugin.js", "kit.js"]) expect(imports(entry)).toContain("parts.js");
}, 120_000);
