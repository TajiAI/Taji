// `frame_gate.sh`'s `shader budget` row, in Taji's own window (`window/`, attached to the gate's kernel as
// `ui/walk/window.ts` launches it) on a desk whose chart (`crypto:TOY/USD` on pyfeed) has `outsider.heavy`
// bound: on WebGPU, panning a pixel a frame until the layer's legend row shows `!` naming `budget` (60 s at most), the
// shader turned off in this window alone; then the layer still draws its renderer colour and no other legend row shows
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
const WAIT = 30_000;
const BUDGET_WAIT = 60_000;
const CHART = '.pane[data-kind="chart"]';
const ROW = `${CHART} .r[data-name="Heavy"]`;
/** `ui/walk/frame/outsider/ui/heavy.ts`'s rect colour, opaque. */
const HEAVY = [0x2f, 0x6f, 0xd8];
/** A sampled pixel within this of `HEAVY` on every channel is the renderer's colour. */
const NEAR = 12;

let failed = 0;
const line = (ok: boolean, words: string) => {
  if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"}  ${words}`);
};
const skip = (words: string) => console.log(`SKIP  ${words}`);

/** The share of a grid of `at`'s composited pixels that are `HEAVY`, and the commonest colour among them. */
async function heavyShare(page: Page, at: Locator): Promise<{ share: number; common: string }> {
  const shot = await at.screenshot();
  return page.evaluate(
    async ({ data, want, near }) => {
      // Decoded here, as `ui/walk/walk.ts` does: the page's CSP keeps `connect-src` to its own origin.
      const bitmap = await createImageBitmap(new Blob([Uint8Array.from(atob(data), (c) => c.charCodeAt(0))], { type: "image/png" }));
      const surface = new OffscreenCanvas(bitmap.width, bitmap.height);
      const ctx = surface.getContext("2d") as OffscreenCanvasRenderingContext2D;
      ctx.drawImage(bitmap, 0, 0);
      const pixels = ctx.getImageData(0, 0, bitmap.width, bitmap.height).data;
      const step = Math.max(1, Math.floor(Math.sqrt(bitmap.width * bitmap.height) / 90));
      const seen = new Map<string, number>();
      let [hits, all] = [0, 0];
      for (let y = 0; y < bitmap.height; y += step) {
        for (let x = 0; x < bitmap.width; x += step) {
          const i = (y * bitmap.width + x) * 4;
          const rgb = [pixels[i]!, pixels[i + 1]!, pixels[i + 2]!];
          all++;
          if (rgb.every((c, k) => Math.abs(c - want[k]!) <= near)) hits++;
          const key = rgb.map((c) => c.toString(16).padStart(2, "0")).join("");
          seen.set(key, (seen.get(key) ?? 0) + 1);
        }
      }
      const common = [...seen].sort((a, b) => b[1] - a[1])[0]?.[0] ?? "";
      return { share: all ? hits / all : 0, common: `#${common}` };
    },
    { data: shot.toString("base64"), want: HEAVY, near: NEAR },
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
  if (backend !== "webgpu") throw new Error(`the chart draws on ${backend}, where no shader runs`);
  // Maximized (⌥↵ on the focused pane): the desk's grid leaves the chart too narrow to show its legend's names.
  let box = (await canvas.boundingBox())!;
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await page.keyboard.press("Alt+Enter");
  await page.waitForFunction(() => document.querySelectorAll('[data-eid="pane"]:not([inert])').length === 1, null, { timeout: WAIT });
  await page.locator(ROW).waitFor({ timeout: WAIT });

  const timed = await page.evaluate(async () => !!(await navigator.gpu?.requestAdapter())?.features.has("timestamp-query"));
  if (!timed) {
    skip("outsider.heavy's legend row shows ! naming budget: the adapter has no timestamp-query, so no frame is timed");
    skip("the layer still draws its renderer colour once over budget: never over it here");
  } else {
    box = (await canvas.boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    const fault = page.locator(`${ROW} .lg-fault`);
    const end = Date.now() + BUDGET_WAIT;
    let [said, ms, frames] = ["", "", 0];
    while (Date.now() < end) {
      await page.mouse.wheel(frames % 2 ? -1 : 1, 0);
      await page.evaluate(() => new Promise(requestAnimationFrame));
      frames++;
      ms = (await canvas.getAttribute("data-shader-ms")) ?? ms;
      said = (await fault.count()) ? ((await fault.getAttribute("data-tip")) ?? "") : "";
      if (said.includes("budget")) break;
    }
    line(said.includes("budget"), `outsider.heavy's legend row shows ! naming budget after ${frames} one-pixel pans: ${said ? JSON.stringify(said) : `none within ${BUDGET_WAIT / 1000} s`}; data-shader-ms ${ms || "never set"}`);

    // Off is held in the window: the next draws are the builder's opaque rects in their own colour.
    await page.mouse.wheel(1, 0);
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
    const { share, common } = await heavyShare(page, canvas);
    line(share > 0.4, `the layer still draws its renderer colour: ${(share * 100).toFixed(0)}% of the plot's sampled pixels near #2f6fd8, the commonest ${common}`);
  }

  const others = await page.locator(`.r:not([data-name="Heavy"]) .lg-fault`).evaluateAll((keys) => keys.map((key) => `${key.closest(".r")?.getAttribute("data-name")}: ${key.getAttribute("data-tip")}`));
  line(others.length === 0, `no other legend row shows !${others.length ? `: ${others.join("; ")}` : ""}`);
} catch (e) {
  line(false, `the shader budget row threw: ${String(e)}`);
} finally {
  await within(app.close(), 30_000, "Electron's close").catch(() => app.process().kill("SIGKILL"));
}
process.exit(failed);
