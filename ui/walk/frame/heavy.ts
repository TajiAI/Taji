// `frame_gate.sh`'s `shader budget` row, in Taji's own window (`window/`, attached to the gate's kernel as
// `ui/walk/window.ts` launches it) on a desk whose chart (`crypto:TOY/USD` on pyfeed) has `outsider.heavy`
// bound: on WebGPU (on Linux the window draws on WebGL2, where no shader runs, and the budget's rows SKIP), panning a pixel a frame until `data-shader-ms` holds the shader's real GPU ms, printed and not judged, then, each
// pass's timestamps read as 10 ms so no verdict is this GPU's speed, until the layer's legend row shows `!` naming `budget` (60 s at most each), the shader turned off in this window alone; then the layer still draws its renderer's rects (one non-grey colour over most of the plot, whatever the display's gamut) and no other legend row shows
// `!`. An adapter without `timestamp-query` times no frame, so it SKIPs the budget's rows, as `taji plugin check`'s
// `budget` does. Closing the window quits Taji. Each check one `PASS|FAIL|SKIP  <words>` line.
//
//   bun walk/frame/heavy.ts <base url>   (env TAJI_WIRE, TAJI_STATE_DIR, TAJI_BIN)
import { createRequire } from "node:module";
import { join } from "node:path";
import { _electron, type Locator, type Page } from "playwright-core";
import { within } from "../within";

const [base] = process.argv.slice(2) as [string];
const ROOT = join(import.meta.dir, "../../..");
const WAIT = 60_000;
const CHART = '.pane[data-kind="chart"]';
const ROW = `${CHART} .r[data-name="Heavy"]`;
/** A colour whose channels differ by more than this is not grey: the shader's noise is grey, the builder's rects are not. */
const CHROMA = 64;

let failed = 0;
const line = (ok: boolean, words: string) => {
  if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"}  ${words}`);
};
const skip = (words: string) => console.log(`SKIP  ${words}`);

/** The commonest colour among a grid of `at`'s composited pixels, its share of them, and whether it is not grey (the display's gamut may shift its channels). */
async function commonest(page: Page, at: Locator): Promise<{ share: number; common: string; coloured: boolean }> {
  const shot = await at.screenshot();
  return page.evaluate(
    async ({ data, chroma }) => {
      // Decoded here, as `ui/walk/walk.ts` does: the page's CSP keeps `connect-src` to its own origin.
      const bitmap = await createImageBitmap(new Blob([Uint8Array.from(atob(data), (c) => c.charCodeAt(0))], { type: "image/png" }));
      const surface = new OffscreenCanvas(bitmap.width, bitmap.height);
      const ctx = surface.getContext("2d") as OffscreenCanvasRenderingContext2D;
      ctx.drawImage(bitmap, 0, 0);
      const pixels = ctx.getImageData(0, 0, bitmap.width, bitmap.height).data;
      const step = Math.max(1, Math.floor(Math.sqrt(bitmap.width * bitmap.height) / 90));
      const seen = new Map<string, number>();
      let all = 0;
      for (let y = 0; y < bitmap.height; y += step) {
        for (let x = 0; x < bitmap.width; x += step) {
          const i = (y * bitmap.width + x) * 4;
          const rgb = [pixels[i]!, pixels[i + 1]!, pixels[i + 2]!];
          all++;
          const key = rgb.map((c) => c.toString(16).padStart(2, "0")).join("");
          seen.set(key, (seen.get(key) ?? 0) + 1);
        }
      }
      const [common = "", n = 0] = [...seen].sort((a, b) => b[1] - a[1])[0] ?? [];
      const rgb = [0, 2, 4].map((k) => parseInt(common.slice(k, k + 2) || "0", 16));
      return { share: all ? n / all : 0, common: `#${common}`, coloured: Math.max(...rgb) - Math.min(...rgb) > chroma };
    },
    { data: shot.toString("base64"), chroma: CHROMA },
  );
}

const electron = createRequire(join(ROOT, "window/package.json"))("electron") as string;
const app = await within(_electron.launch({ executablePath: electron, args: [join(ROOT, "window")], chromiumSandbox: true, env: { ...process.env } as Record<string, string> }), 60_000, "Electron's launch");
try {
  const page = await within(app.firstWindow(), 60_000, "the first window");
  await page.waitForURL((u) => u.toString().startsWith(`${base}/app/`), { timeout: 60_000 });
  // `data-backend` reads `…` until the renderer has started.
  const canvas = page.locator(`${CHART} canvas[data-backend^="webg"]`).first();
  await canvas.waitFor({ timeout: WAIT });
  const backend = await canvas.getAttribute("data-backend");
  // Chromium ships WebGPU off on Linux, so Taji's window draws on WebGL2 there, where no shader runs and none is over budget.
  const shaded = backend === "webgpu";
  if (!shaded && process.platform !== "linux") throw new Error(`the chart draws on ${backend}, where no shader runs`);
  // Maximized (⌥↵ on the focused pane): the desk's grid leaves the chart too narrow to show its legend's names.
  let box = (await canvas.boundingBox())!;
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await page.keyboard.press("Alt+Enter");
  await page.waitForFunction(() => document.querySelectorAll('[data-eid="pane"]:not([inert])').length === 1, null, { timeout: WAIT });
  await page.locator(ROW).waitFor({ timeout: WAIT });

  const timed = shaded && (await page.evaluate(async () => !!(await navigator.gpu?.requestAdapter())?.features.has("timestamp-query")));
  if (!timed) {
    skip(`outsider.heavy's legend row shows ! naming budget: ${shaded ? "the adapter has no timestamp-query, so no frame is timed" : `the chart draws on ${backend} on Linux, where no shader runs`}`);
    skip("the layer still draws its renderer's rects, not the shader's grey noise, once over budget: never over it here");
  } else {
    box = (await canvas.boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    const fault = page.locator(`${ROW} .lg-fault`);
    let [said, ms, frames] = ["", "", 0];
    const pan = async (until: () => boolean) => {
      for (const end = Date.now() + WAIT; !until() && Date.now() < end; frames++) {
        await page.mouse.wheel(frames % 2 ? -1 : 1, 0);
        await page.evaluate(() => new Promise(requestAnimationFrame));
        ms ||= (await canvas.getAttribute("data-shader-ms")) ?? "";
        said = (await fault.count()) ? ((await fault.getAttribute("data-tip")) ?? "") : "";
      }
    };
    await pan(() => ms !== "");
    line(ms !== "", `outsider.heavy's pass is timed on this GPU: data-shader-ms ${ms || "never set"}`);
    await page.evaluate(() => {
      const { prototype } = (globalThis as unknown as { GPUBuffer: { prototype: { usage: number; getMappedRange(...at: number[]): ArrayBuffer } } }).GPUBuffer;
      const mapped = prototype.getMappedRange;
      prototype.getMappedRange = function (...at) {
        const range = mapped.apply(this, at);
        // MAP_READ | COPY_DST: the chart's timestamps alone, in ns.
        if (this.usage === 0x9) new BigUint64Array(range).forEach((_, i, times) => void (times[i] = BigInt(i) * 10_000_000n));
        return range;
      };
    });
    await pan(() => said.includes("budget"));
    line(said.includes("budget"), `outsider.heavy's legend row shows ! naming budget after ${frames} one-pixel pans: ${said ? JSON.stringify(said) : `none within ${WAIT / 1000} s`}`);

    // Off is held in the window: the next draws are the builder's opaque rects in their own colour.
    await page.mouse.wheel(1, 0);
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
    const { share, common, coloured } = await commonest(page, canvas);
    line(share > 0.4 && coloured, `the layer still draws its renderer's rects, not the shader's grey noise: one non-grey colour covers ${(share * 100).toFixed(0)}% of the plot's sampled pixels, ${common}`);
  }

  const others = await page.locator(`.r:not([data-name="Heavy"]) .lg-fault`).evaluateAll((keys) => keys.map((key) => `${key.closest(".r")?.getAttribute("data-name")}: ${key.getAttribute("data-tip")}`));
  line(others.length === 0, `no other legend row shows !${others.length ? `: ${others.join("; ")}` : ""}`);
} catch (e) {
  line(false, `the shader budget row threw: ${String(e)}`);
} finally {
  await within(app.close(), 60_000, "Electron's close").catch(() => app.process().kill("SIGKILL"));
}
process.exit(failed);
