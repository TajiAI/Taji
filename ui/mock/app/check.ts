// Plugin layer draw harness (`taji plugin check` `draw` and `budget` steps): renders each layer alone through the prod mock
// bundle in headless Chrome at 960x600 scale 1, compares the chart pane screenshot against its golden (or writes it with
// `--bless`), and prints what it saw of each layer as `LAYER <json>` for the kernel to judge (`plugin_check/draw.rs`), its
// `visible` the share of the plot's pixels that differ from the pane shot with the layer unbound. The page's clock stands
// just past the fixture's newest spot or row (`checkNow`). A
// shader layer's module comes from `input.shaders` through the mock's `/plugin/<id>/shader/<word>`; it is also drawn with
// no shader and with its `input.marks` module (one colour on every rect) to compare inside the box the mark changes, then
// opened again at `BUDGET`, the largest the window draws, and redrawn 100 times (one-pixel pans) before its `data-shader-ms`
// is read. A `taji.heatmap`, `taji.bubbles` or `taji.footprint` layer is shot once the canvas's `data-layer-shapes` names its
// raster, circles or box texts, its line carries them, and it is panned the same 100 times at `BUDGET` for the p95 of the work
// (CPU, then GPU) of the frames the pans land in. A custom layer's bundle is served from `input.packed`
// (`bun run ui/pack.ts <dir> --out <dir>`).
//
// An input whose `plugin` has `panes` (`PaneInput`, the `pane` step's) draws each pane alone instead, its pack served as the
// kernel serves a window half (`/plugin/<id>/frame`, `ui/index.js`, `ui/index.css`), and prints `PANE <json>` a pane: its
// `word`, its `hello` (the host's sentence where the frame was refused at its hello, else null), the `shapes` of the `Chart`
// it drew (`data-chart-shapes`, null where it drew none), an `error` (an uncaught exception or the `Chart`'s own
// refusal, else null), `diff` against `golden/pane.<word>.png`, `golden` (why no pixels were compared, else null) and `blessed`. The shot is `<out>/<word>.png`.
//
//   bun run mock/app/check.ts <input> <out> <golden> [--bless]
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { chromium, type Browser, type Page } from "playwright-core";
import { BUDGET_MS } from "../../../packages/plugin/layer/budget";
import type { ShaderModule } from "../../../packages/plugin/layer/shade";
import type { Indicator } from "../../../plugins/chart/ui/marks";
import { calmAnimations, seedRandoms } from "./eidrows";
import { play } from "./play";
import { serveProd } from "./prod";
import { checkNow, layerScene, paneNow, pluginPaneScene, SCENES, type CheckInput, type PaneInput, type Scene, type Tree } from "./scenes";

const rawArgs = process.argv.slice(2);
const bless = rawArgs.includes("--bless");
const positional = rawArgs.filter((a) => !a.startsWith("--"));
const [inputPath, outDir, goldenDir] = positional;
if (!inputPath || !outDir || !goldenDir) {
  throw new Error("usage: check.ts <input> <out> <golden> [--bless]");
}

const parsed = JSON.parse(readFileSync(inputPath, "utf8")) as (CheckInput & { shaders: Record<string, ShaderModule>; marks: Record<string, ShaderModule>; packed: string | null }) | PaneInput;
const paneInput = "panes" in parsed.plugin ? (parsed as PaneInput) : null;
// The layer pass's, read only where `paneInput` is null.
const input = parsed as Exclude<typeof parsed, PaneInput>;
mkdirSync(outDir, { recursive: true });
if (bless) mkdirSync(goldenDir, { recursive: true });

const PANE = '.pane[data-kind="chart"]';
const REDRAWS = 100;
/** The renderers whose layers are panned for a frame p95 (`PANNED` in `plugin_check/draw.rs`). */
const PANNED = ["taji.heatmap", "taji.bubbles", "taji.footprint"];
const VIEWPORT = { width: 960, height: 600 };
/** The page `budget` times its frames in: a 27" 5K display's window, the largest chart the window draws. */
const BUDGET = { viewport: { width: 2560, height: 1440 }, scale: 2, said: "2560x1440@2" };
// Two captures match where at most SHARE of their pixels differ by more than TOLERANCE in a channel.
const [TOLERANCE, SHARE] = [24, 0.005];
// A pixel of a shaded capture differs from its unshaded one by more than this in a channel.
const SHADED_TOLERANCE = 2;

let browser: Browser;
try {
  browser = await chromium.launch({ channel: "chrome", headless: true });
} catch (e) {
  const msg = String(e instanceof Error ? e.message : e).split("\n")[0]!;
  console.log(`SKIP Chrome did not start: ${msg}`);
  process.exit(0);
}

// Pixels differ by OS, Chrome build and GPU, so a golden compares only on the renderer that blessed it, which
// `golden/renderer.json` names as a digest: the key itself names the blessing machine's GPU.
const renderer = await (async () => {
  const page = await browser.newPage();
  const gpu = await page.evaluate(() => {
    const gl = document.createElement("canvas").getContext("webgl");
    const info = gl?.getExtension("WEBGL_debug_renderer_info");
    return info ? String(gl!.getParameter(info.UNMASKED_RENDERER_WEBGL)) : "no WebGL";
  });
  await page.close();
  return `${process.platform}-${process.arch}, Chrome ${browser.version().split(".")[0]}, ${gpu}`;
})();
const stamp = createHash("sha256").update(renderer).digest("hex").slice(0, 12);
const stampPath = join(goldenDir, "renderer.json");
if (bless) writeFileSync(stampPath, `${JSON.stringify({ renderer: stamp })}\n`);
const blessedOn = existsSync(stampPath) ? (JSON.parse(readFileSync(stampPath, "utf8")) as { renderer?: string }).renderer : undefined;
/** Why no capture is compared with its golden here, null where they are. */
const unmatched = blessedOn !== undefined && blessedOn !== stamp ? `blessed on renderer ${blessedOn}, this is ${stamp} (${renderer})` : null;

const packed = paneInput ? paneInput.packed : input.packed;
const { base, close } = await serveProd(undefined, [], packed ? { plugins: { [parsed.plugin.id]: packed } } : undefined);

const barsOf = (tree: Tree) => Object.values(tree).find((v): v is { indicators: Indicator[] } => !!v && typeof v === "object" && "indicators" in v)!;

/** `layer`'s scene, its binding carrying `meta.shader` and the mock answering its module where `module` is given. */
function sceneOf(layer: string, module: ShaderModule | undefined): { tree: Tree; binding: string } {
  const tree = layerScene(input, layer);
  const indicator = barsOf(tree).indicators.find((one) => one.meta?.definition === layer)!;
  if (module) {
    const decl = input.plugin.layers.find((one) => one.id === layer)!;
    indicator.meta!.shader = decl.shader!;
    tree[`plugin/${input.plugin.id}/shader/${layer.slice(layer.lastIndexOf(".") + 1)}`] = module;
  }
  return { tree, binding: indicator.id };
}

/** `layer`'s scene with the layer unbound: the pane its own pixels are counted against. */
function hiddenOf(layer: string): Tree {
  const { tree, binding } = sceneOf(layer, undefined);
  const bars = barsOf(tree);
  bars.indicators = bars.indicators.filter((one) => one.id !== binding);
  for (const path of Object.keys(tree)) if (path.endsWith(`/indicators/${binding}`)) delete tree[path];
  return tree;
}

/** `tree` on a fresh page, played as `layer`; the page's uncaught exceptions are pushed to `errors`. */
async function opened(layer: string, tree: Tree, errors: string[] = [], size = { viewport: VIEWPORT, scale: 1 }): Promise<Page> {
  const page = await browser.newPage({ viewport: size.viewport, deviceScaleFactor: size.scale, timezoneId: "America/New_York" });
  page.on("pageerror", (e) => errors.push(e.message));
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.clock.setFixedTime(new Date((paneInput ? paneNow(paneInput) : checkNow(input)) * 1000));
  await page.addInitScript(seedRandoms);
  const body = JSON.stringify(tree);
  // Match pathname alone: a glob like "**/check/tree.json" also matches `?tree=/check/tree.json` on the document URL.
  await page.route((url) => url.pathname === "/check/tree.json", (route) => route.fulfill({ contentType: "application/json", body }));
  await page.goto(`${base}?scene=${SCENES[0]!.id}&view=desk&tree=/check/tree.json`, { waitUntil: "load", timeout: 30_000 });
  const scene: Scene = { id: layer, title: layer, url: "?view=desk", tree };
  await play(page, scene);
  await page.evaluate(calmAnimations);
  await frames(page);
  return page;
}

/** What a layer's page shows of it: read in the shot's page, its `shaderMs` and `fault` again after the pans at `BUDGET`. */
async function sight(pane: string) {
  const canvas = document.querySelector<HTMLCanvasElement>(`${pane} canvas[data-backend]`);
  const gpu = (navigator as Navigator & { gpu?: { requestAdapter(): Promise<{ features: Set<string> } | null> } }).gpu;
  return {
    backend: canvas?.dataset.backend ?? null,
    shaderMs: canvas?.dataset.shaderMs ?? null,
    labels: [...document.querySelectorAll(`${pane} .layer-label`)].map((el) => el.textContent ?? ""),
    fault: document.querySelector(`${pane} .lg-fault`)?.getAttribute("data-tip") ?? null,
    timestampQuery: !!(await gpu?.requestAdapter())?.features.has("timestamp-query"),
    shapes: canvas?.dataset.layerShapes ?? null,
  };
}

const frames = (page: Page) => page.evaluate(() => document.fonts.ready.then(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))));

/** The pane's screenshot at `path`; a custom layer's frame answers asynchronously, so its pane is shot until two shots agree. */
async function shot(page: Page, path: string, custom: boolean): Promise<void> {
  if (!custom) {
    await page.locator(PANE).first().screenshot({ path, animations: "disabled" });
    return;
  }
  await page.waitForSelector('iframe[src*="/layer/"]', { state: "attached", timeout: 10_000 });
  await settled(page, PANE, path);
}

/** `selector`'s element shot to `path` once two shots 100 ms apart agree (a frame draws on its own time), at most 20 tries. */
async function settled(page: Page, selector: string, path: string): Promise<void> {
  const pane = page.locator(selector).first();
  let last = await pane.screenshot({ animations: "disabled" });
  for (let n = 0; n < 20; n++) {
    await page.waitForTimeout(100);
    const next = await pane.screenshot({ animations: "disabled" });
    if (next.equals(last)) break;
    last = next;
  }
  await pane.screenshot({ path, animations: "disabled" });
}

type Box = { x0: number; y0: number; x1: number; y1: number };

/**
 * How many pixels of two PNGs, inside `within` (end-exclusive; the whole image without it), differ by more than
 * `tolerance` in a channel, and the box they span; decoded in `page`.
 */
async function differing(page: Page, a: string, b: string, tolerance: number, within: Box | null = null) {
  const url = (path: string) => `data:image/png;base64,${readFileSync(path).toString("base64")}`;
  return page.evaluate(
    async ([aUrl, bUrl, tol, area]) => {
      // Decode via Image rather than fetch: kernel.ts replaces window.fetch and rejects data: URLs.
      const decode = async (src: string) => {
        const img = new Image();
        img.src = src;
        await img.decode();
        const bmp = await createImageBitmap(img);
        const canvas = new OffscreenCanvas(bmp.width, bmp.height);
        const ctx = canvas.getContext("2d")!;
        ctx.drawImage(bmp, 0, 0);
        const data = ctx.getImageData(0, 0, bmp.width, bmp.height).data;
        bmp.close();
        return { w: canvas.width, h: canvas.height, data };
      };
      const [x, y] = await Promise.all([decode(aUrl as string), decode(bUrl as string)]);
      if (x.w !== y.w || x.h !== y.h) return { sameSize: false as const, aw: x.w, ah: x.h, bw: y.w, bh: y.h };
      const { x0, y0, x1, y1 } = (area as Box | null) ?? { x0: 0, y0: 0, x1: x.w, y1: x.h };
      let count = 0;
      const box = { x0: Infinity, y0: Infinity, x1: -Infinity, y1: -Infinity };
      for (let py = y0; py < y1; py++) {
        for (let px = x0; px < x1; px++) {
          const i = (py * x.w + px) * 4;
          for (let c = 0; c < 4; c++) {
            if (Math.abs(x.data[i + c]! - y.data[i + c]!) > (tol as number)) {
              count++;
              [box.x0, box.y0, box.x1, box.y1] = [Math.min(box.x0, px), Math.min(box.y0, py), Math.max(box.x1, px + 1), Math.max(box.y1, py + 1)];
              break;
            }
          }
        }
      }
      return { sameSize: true as const, differing: count, total: (x1 - x0) * (y1 - y0), box: count > 0 ? box : null };
    },
    [url(a), url(b), tolerance, within] as const,
  );
}

/** How the shot at `shotPath` differs from `golden/<name>.png` past the tolerance, null where it does not; under `--bless`, it becomes the golden. */
async function againstGolden(page: Page, shotPath: string, name: string): Promise<string | null> {
  const goldenPath = join(goldenDir, `${name}.png`);
  if (bless) {
    copyFileSync(shotPath, goldenPath);
    return null;
  }
  if (!existsSync(goldenPath)) return `no golden/${name}.png; run with --bless and commit it`;
  if (blessedOn === undefined) return "no golden/renderer.json; run with --bless and commit it";
  if (unmatched) return null;
  const d = await differing(page, shotPath, goldenPath, TOLERANCE);
  if (!d.sameSize) return `${d.aw}x${d.ah}, the golden ${d.bw}x${d.bh}`;
  if (d.differing / d.total > SHARE) return `${d.differing} of ${d.total} pixels differ (${((d.differing / d.total) * 100).toFixed(2)}%), over 0.5%`;
  return null;
}

/** How long a pane's frame has to greet its host: the host's own `HELLO_MS`, plus a beat. */
const GREET_MS = 12_000;

/** Each pane of the plugin drawn alone: shot to `<out>/<word>.png`, judged against `golden/pane.<word>.png`, one `PANE <json>` line a pane. */
async function drawPanes(draw: PaneInput): Promise<void> {
  for (const { kind } of draw.plugin.panes) {
    const word = kind.slice(kind.indexOf(".") + 1);
    const where = `.pane[data-kind="${kind}"]`;
    const errors: string[] = [];
    const page = await opened(kind, pluginPaneScene(draw, kind), errors);
    let seen: { hello: string | null; shapes: { rects: number; labels: number } | null; said: string | null } = { hello: null, shapes: null, said: null };
    const outPath = join(outDir, `${word}.png`);
    try {
      // The host swaps a refused frame for its sentence; one that greeted sets `data-framed` on its own document.
      const frame = page.frameLocator(`${where} iframe.framed`);
      const refusal = page.locator(`${where} [data-eid="framed.off"]`);
      const deadline = Date.now() + GREET_MS;
      let greeted = false;
      while (!greeted && Date.now() < deadline && (await refusal.count()) === 0) {
        greeted = (await frame.locator("html[data-framed]").count()) > 0;
        if (!greeted) await page.waitForTimeout(100);
      }
      if (!greeted && (await refusal.count()) === 0) errors.push(`${kind}'s frame did not greet its host in ${GREET_MS / 1000} s`);
      await settled(page, where, outPath);
      const chart = frame.locator("[data-chart-shapes]").first();
      seen = {
        hello: (await refusal.count()) > 0 ? await refusal.first().innerText() : null,
        shapes: (await chart.count()) > 0 ? JSON.parse((await chart.getAttribute("data-chart-shapes"))!) : null,
        said: (await frame.locator(".chart-said").count()) > 0 ? await frame.locator(".chart-said").first().innerText() : null,
      };
    } finally {
      await page.close();
    }
    const blank = await browser.newPage();
    try {
      const diff = await againstGolden(blank, outPath, `pane.${word}`);
      console.log(`PANE ${JSON.stringify({ word, shapes: seen.shapes, hello: seen.hello, error: errors[0] ?? seen.said, diff, golden: unmatched, blessed: bless, viewport: `${VIEWPORT.width}x${VIEWPORT.height}` })}`);
    } finally {
      await blank.close();
    }
  }
}

try {
  if (paneInput) await drawPanes(paneInput);
  for (const layer of paneInput ? [] : input.layers) {
    const module = input.shaders[layer];
    const renderer = input.plugin.layers.find((one) => one.id === layer)!.renderer;
    const custom = renderer.startsWith("ui/");
    const panned = PANNED.includes(renderer);
    const { tree, binding } = sceneOf(layer, module);
    const outPath = join(outDir, `${layer}.png`);
    let page = await opened(layer, tree);
    let seen: Awaited<ReturnType<typeof sight>>;
    let panP95: number | null = null;
    let plot: Box;
    // A windowed read answers after the first frame: the shot and the pans wait for the shapes, which the judgement misses where they never come.
    // A footprint's upload says `texts:0` until its box texts are drawn, so it waits for a number.
    const shaped = async (on: Page) => {
      if (!panned) return;
      const ready = renderer === "taji.footprint" ? `${binding}:texts:[1-9]` : `${binding}:`;
      await on
        .waitForFunction(([pane, ready]) => new RegExp(ready).test(document.querySelector<HTMLElement>(`${pane} canvas[data-backend]`)?.dataset.layerShapes ?? ""), [PANE, ready] as const, { timeout: 10_000 })
        .catch(() => {});
      await frames(on);
    };
    try {
      await shaped(page);
      await shot(page, outPath, custom);
      const [pane, canvas] = [(await page.locator(PANE).first().boundingBox())!, (await page.locator(`${PANE} canvas[data-backend]`).first().boundingBox())!];
      plot = { x0: Math.round(canvas.x - pane.x), y0: Math.round(canvas.y - pane.y), x1: Math.round(canvas.x - pane.x + canvas.width), y1: Math.round(canvas.y - pane.y + canvas.height) };
      seen = await page.evaluate(sight, PANE);
      if (module || panned) {
        await page.close();
        page = await opened(layer, tree, [], BUDGET);
        if (custom) await page.waitForSelector('iframe[src*="/layer/"]', { state: "attached", timeout: 10_000 });
        await shaped(page);
        const canvas = (await page.locator(`${PANE} canvas[data-backend]`).first().boundingBox())!;
        await page.mouse.move(canvas.x + canvas.width / 2, canvas.y + canvas.height / 2);
        // One frame loop names every frame, its first before the first pan, and times each frame's work on the real clock:
        // from the loop's callback, first in its frame, to the end of the frame's last callback or the GPU finishing the
        // frame's last submit. `clock.setFixedTime` makes rAF Playwright's timer on a 16 ms grid in whole ms, so the gap
        // between two frames times that grid, not the draw.
        await page.evaluate(
          () =>
            new Promise<void>((started) => {
              const w = window as unknown as { __start: number[]; __end: number[]; __pwClock: { builtins: { performance: Performance } } };
              const now = () => w.__pwClock.builtins.performance.now();
              const [start, end]: number[][] = [(w.__start = []), (w.__end = [])];
              const done = (k: number) => (end[k] = Math.max(end[k] ?? 0, now()));
              const raf = window.requestAnimationFrame;
              window.requestAnimationFrame = (run) =>
                raf((t) => {
                  run(t);
                  done(start.length - 1);
                });
              const submit = GPUQueue.prototype.submit;
              GPUQueue.prototype.submit = function (buffers) {
                submit.call(this, buffers);
                const k = start.length - 1;
                void this.onSubmittedWorkDone().then(() => done(k));
              };
              const loop = () => {
                start.push(now());
                started();
                requestAnimationFrame(loop);
              };
              requestAnimationFrame(loop);
            }),
        );
        const landed: number[] = [];
        for (let n = 0; n < REDRAWS; n++) {
          await page.mouse.wheel(n % 2 ? -1 : 1, 0);
          // The loop's index of the first frame after the wheel. Two rAF callbacks of one frame need not share a timestamp
          // (Playwright's clock), so the frame is named by the loop's own count.
          landed.push(
            await page.evaluate(
              () =>
                new Promise<number>((done) => {
                  const start = (window as unknown as { __start: number[] }).__start;
                  const n = start.length;
                  const wait = () => (start.length > n ? done(n) : requestAnimationFrame(wait));
                  requestAnimationFrame(wait);
                }),
            ),
          );
        }
        // GPU timestamps and the last submits resolve after their frame.
        await page.waitForTimeout(500);
        const { start, end } = await page.evaluate(() => {
          const w = window as unknown as { __start: number[]; __end: number[] };
          return { start: w.__start, end: w.__end };
        });
        const took = landed.map((k) => end[k]! - start[k]!).sort((a, b) => a - b);
        panP95 = took[Math.min(took.length - 1, Math.floor(took.length * 0.95))]!;
        const timed = await page.evaluate(sight, PANE);
        seen = { ...seen, shaderMs: timed.shaderMs, fault: timed.fault };
      }
    } finally {
      await page.close();
    }

    let unshadedSame = false;
    page = await browser.newPage();
    try {
      if (module) {
        const capture = async (shade: ShaderModule | undefined, path: string) => {
          const one = await opened(layer, sceneOf(layer, shade).tree);
          try {
            await shot(one, path, custom);
          } finally {
            await one.close();
          }
        };
        const plainPath = join(outDir, `${layer}.unshaded.png`);
        const markPath = join(outDir, `${layer}.mark.png`);
        await capture(undefined, plainPath);
        await capture(input.marks[layer], markPath);
        // Only where the shader draws: elsewhere a pixel is the same scene's either way, and counting the whole pane let
        // a small layer's change fall under SHARE and unrelated pixels stand in for one.
        const drawn = await differing(page, markPath, plainPath, SHADED_TOLERANCE);
        const box = drawn.sameSize ? drawn.box : null;
        // Up to a line's worth each way is the same: a shade returning `in.base` still moves the pixels of a line crossing
        // its rects (its own pass reorders them against it), so "pixel for pixel" would pass every identity shader, where
        // any shade that changes a colour moves a rect's area.
        const same = box && (await differing(page, outPath, plainPath, SHADED_TOLERANCE, box));
        unshadedSame = !same || (same.sameSize && same.differing <= box.x1 - box.x0 + (box.y1 - box.y0));
      }

      const hiddenPath = join(outDir, `${layer}.hidden.png`);
      const bare = await opened(layer, hiddenOf(layer));
      try {
        await shot(bare, hiddenPath, false);
      } finally {
        await bare.close();
      }
      const own = await differing(page, outPath, hiddenPath, TOLERANCE, plot);
      const visible = own.sameSize ? own.differing / own.total : 0;

      const diff = await againstGolden(page, outPath, layer);
      const { shapes, ...rest } = seen;
      const said = (kind: string) => shapes?.split(" ").find((one) => one.startsWith(`${binding}:${kind}:`))?.split(":") ?? null;
      const raster = said("raster");
      const [w, h] = raster ? raster[2]!.split("x").map(Number) : [];
      const circles = said("circles");
      const texts = said("texts");
      const drew = {
        raster: raster ? { w, h } : null,
        visible,
        circles: circles ? Number(circles[2]) : null,
        texts: texts ? Number(texts[2]) : null,
        panP95: panned ? panP95 : null,
      };
      console.log(`LAYER ${JSON.stringify({ layer, binding, ...rest, ...drew, diff, golden: unmatched, blessed: bless, unshadedSame, budgetMs: BUDGET_MS, viewport: BUDGET.said })}`);
    } finally {
      await page.close();
    }
  }
} finally {
  await browser.close();
  await close();
}
