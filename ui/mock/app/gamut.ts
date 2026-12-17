// The chart's Display-P3 pipeline on real screens: the prod mock (`prod.ts`) in the worktree's Electron, a window on
// the built-in (wide-gamut) display on `chart-p3` (up candles `color(display-p3 0 1 0)`, outside sRGB), on WebGPU and
// then `&gl=1`, then on an attached display without P3 (SKIP where there is none). Each run asserts the canvas's
// `data-backend` and `data-color-space` (what its context reports), on WebGPU its `data-format` and
// `data-tone-mapping` (half-float and extended on the HDR built-in display, 8-bit and standard off it), then draws the
// canvas into a 2D canvas of the space under test and reads it back: the up candles' commonest green must be P3's pure
// green, not its sRGB clamp, and on the sRGB screen the down candles must hold `--down`'s hex exactly. On each display
// the art pages' canvases (`ART`) must report that display's space.
//
//   bun run mock/app/gamut.ts
//
// Prints PASS, FAIL or SKIP per check; the exit code is the FAIL count.
import type { ElectronApplication, Page } from "playwright-core";
import { launch, openWindow } from "./electron";
import { serveProd } from "./prod";

/** Display-P3's pure green in P3 bytes, and sRGB's green (where a clamped output lands) in P3 bytes. */
const P3_GREEN = [0, 255, 0];
const CLAMPED = [117, 251, 76];
/** `--down`, which an sRGB screen must draw exactly. */
const DOWN = [242, 54, 69];

const app = await serveProd();
let fails = 0;
const report = (verdict: "PASS" | "FAIL" | "SKIP", line: string) => {
  if (verdict === "FAIL") fails++;
  console.log(`${verdict} ${line}`);
};
const near = (a: number[], b: number[], by: number) => a.every((v, k) => Math.abs(v - b[k]!) <= by);

type Read = { backend?: string; space?: string; format?: string; toneMapping?: string; gamut: boolean; hdr: boolean; green: { rgb: number[]; n: number } | null; down: number };

const open = (el: ElectronApplication, where: "internal" | "external", query: string): Promise<Page | null> => openWindow(el, app.base, where, query);

/** A window `where` on the scene, read once its bars are drawn; null where no such display is attached. */
async function run(el: ElectronApplication, where: "internal" | "external", query: string, space: "display-p3" | "srgb"): Promise<Read | null> {
  const page = await open(el, where, `chart-p3${query}`);
  if (!page) return null;
  await page.waitForFunction(
    () => {
      const canvas = document.querySelector<HTMLCanvasElement>("canvas[data-series]");
      return !!canvas && Number(canvas.dataset.bars) > 0 && !!canvas.dataset.colorSpace;
    },
    null,
    { timeout: 30_000 },
  );
  const read = await page.evaluate(async ({ space, down: [dr, dg, db] }) => {
    const canvas = document.querySelector<HTMLCanvasElement>("canvas[data-series]")!;
    // A presented frame reads back empty: a wheel has the pane draw in the next frame, read after it in that frame.
    const box = canvas.getBoundingClientRect();
    canvas.dispatchEvent(new WheelEvent("wheel", { deltaY: -100, clientX: box.left + box.width / 2, clientY: box.top + box.height / 2, bubbles: true, cancelable: true }));
    await new Promise((done) => requestAnimationFrame(done));
    const copy = document.createElement("canvas");
    [copy.width, copy.height] = [canvas.width, canvas.height];
    const ctx = copy.getContext("2d", { colorSpace: space, willReadFrequently: true })!;
    ctx.drawImage(canvas, 0, 0);
    const data = ctx.getImageData(0, 0, copy.width, copy.height, { colorSpace: space }).data;
    const greens = new Map<number, number>();
    let down = 0;
    for (let at = 0; at < data.length; at += 4) {
      const [r, g, b] = [data[at]!, data[at + 1]!, data[at + 2]!];
      const key = (r << 16) | (g << 8) | b;
      if (g > r + 64 && g > b + 64) greens.set(key, (greens.get(key) ?? 0) + 1);
      if (r === dr && g === dg && b === db) down++;
    }
    const top = [...greens].sort((a, b) => b[1] - a[1])[0];
    return {
      backend: canvas.dataset.backend,
      space: canvas.dataset.colorSpace,
      format: canvas.dataset.format,
      toneMapping: canvas.dataset.toneMapping,
      gamut: matchMedia("(color-gamut: p3)").matches,
      hdr: matchMedia("(dynamic-range: high)").matches,
      green: top ? { rgb: [top[0] >> 16, (top[0] >> 8) & 255, top[0] & 255], n: top[1] } : null,
      down,
    };
  }, { space, down: DOWN });
  await page.close();
  return read;
}

/** Each art page's canvas: the welcome's drawing (`art.ts`), Connections' particle cloud (`morph.ts`). */
const ART = [
  ["first", "canvas.art"],
  ["connections", "canvas.morph-gl"],
] as const;

/** Each art canvas `where` must report `space` (`data-color-space`); false where no such display is attached. */
async function art(el: ElectronApplication, where: "internal" | "external", label: string, space: "display-p3" | "srgb"): Promise<boolean> {
  for (const [scene, selector] of ART) {
    const page = await open(el, where, scene);
    if (!page) return false;
    const read = await page
      .waitForFunction((selector) => document.querySelector<HTMLCanvasElement>(selector)?.dataset.colorSpace ?? null, selector, { timeout: 30_000 })
      .then((handle) => handle.jsonValue())
      .catch(() => null);
    const still = await page.evaluate(() => matchMedia("(prefers-reduced-motion: reduce)").matches);
    await page.close();
    if (read === null && still && scene === "connections") report("SKIP", `${label}: ${selector} on ${scene}: the screen asks for reduced motion, so no cloud is drawn`);
    else report(read === space ? "PASS" : "FAIL", `${label}: ${selector} on ${scene} reports ${read ?? "no data-color-space"}, want ${space}`);
  }
  return true;
}

/** The up candles' read: PASS only on P3's own green; a clamp, or anything else, is a FAIL naming what it read. */
function green(label: string, read: Read): void {
  const what = read.green ? `rgb(${read.green.rgb.join(",")}) on ${read.green.n} px` : "no green pixel";
  if (read.green && near(read.green.rgb, P3_GREEN, 6)) report("PASS", `${label}: up candles read P3 green, ${what}`);
  else if (read.green && near(read.green.rgb, CLAMPED, 6)) report("FAIL", `${label}: up candles clamped to sRGB, ${what}`);
  else report("FAIL", `${label}: up candles read neither P3 green nor its sRGB clamp, ${what}`);
}

const { el, quit } = await launch();
try {
  for (const [label, query, backend] of [["webgpu", "", "webgpu"], ["gl", "&gl=1", "webgl2"]] as const) {
    const read = await run(el, "internal", query, "display-p3");
    if (!read) {
      report("FAIL", `${label}: no built-in display attached`);
      continue;
    }
    if (!read.gamut) {
      report("FAIL", `${label}: the built-in display does not match (color-gamut: p3)`);
      continue;
    }
    report(read.backend === backend ? "PASS" : "FAIL", `${label}: data-backend ${read.backend}, want ${backend}`);
    report(read.space === "display-p3" ? "PASS" : "FAIL", `${label}: data-color-space ${read.space}, want display-p3`);
    if (backend === "webgpu") {
      if (!read.hdr) report("FAIL", `${label}: the built-in display does not match (dynamic-range: high)`);
      report(read.format === "rgba16float" ? "PASS" : "FAIL", `${label}: data-format ${read.format}, want rgba16float`);
      report(read.toneMapping === "extended" ? "PASS" : "FAIL", `${label}: data-tone-mapping ${read.toneMapping}, want extended`);
    }
    green(label, read);
  }
  if (!(await art(el, "internal", "art p3", "display-p3"))) report("FAIL", "art p3: no built-in display attached");
  const read = await run(el, "external", "", "srgb");
  if (!read) report("SKIP", "srgb: no external display attached");
  else if (read.gamut) report("SKIP", "srgb: the external display matches (color-gamut: p3)");
  else {
    report(read.backend === "webgpu" ? "PASS" : "FAIL", `srgb: data-backend ${read.backend}, want webgpu`);
    report(read.space === "srgb" ? "PASS" : "FAIL", `srgb: data-color-space ${read.space}, want srgb`);
    report(read.format === "bgra8unorm" ? "PASS" : "FAIL", `srgb: data-format ${read.format}, want bgra8unorm`);
    report(read.toneMapping === "standard" ? "PASS" : "FAIL", `srgb: data-tone-mapping ${read.toneMapping}, want standard`);
    report(read.down > 0 ? "PASS" : "FAIL", `srgb: down candles hold rgb(${DOWN.join(",")}) exactly on ${read.down} px`);
    await art(el, "external", "art srgb", "srgb");
  }
} finally {
  await quit();
  await app.close();
}
process.exit(fails);
