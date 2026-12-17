// Every 1-CSS-px line on whole device pixels: the prod mock (`prod.ts`) in headless Chrome at deviceScaleFactor 1 and
// 2 on `chart-sharp`. For the price's grid lines, the horizontal drawing and the flat MA, each column where the line
// shows over a clean ground (the same colour above and below its band) is read row by row as the line's share of that
// ground; the commonest such profile must be `round(dpr)` rows, each at full colour.
//
//   bun run mock/app/sharp.ts
//
// Prints each line's commonest profile and PASS or FAIL; the exit code is the FAIL count.
import { chromium } from "playwright-core";
import { HANG_MS, loaded, quiet } from "./play";
import { serveProd } from "./prod";

/** A row's share of the line's colour over its ground at which it counts as lit, and at which as full colour. */
const LIT = 0.1;
const FULL = 0.9;

type Profile = { key: string; rows: number[]; columns: number; of: number };

const app = await serveProd();
const browser = await chromium.launch({ channel: "chrome", headless: true });
let fails = 0;
const report = (verdict: "PASS" | "FAIL", line: string) => {
  if (verdict === "FAIL") fails++;
  console.log(`${verdict} ${line}`);
};

try {
  for (const dpr of [1, 2]) {
    const page = await browser.newPage({ viewport: { width: 1280, height: 832 }, deviceScaleFactor: dpr, reducedMotion: "reduce" });
    page.setDefaultTimeout(HANG_MS);
    await page.goto(`${app.base}?scene=chart-sharp`, { waitUntil: "load" });
    await loaded(page);
    await page.waitForFunction(
      () => {
        const canvas = document.querySelector<HTMLCanvasElement>("canvas[data-series]");
        const bound = document.querySelector<HTMLElement>("[data-bound]");
        return !!canvas && Number(canvas.dataset.bars) > 0 && Number(bound?.dataset.bound) >= 2 && !!document.querySelector(".gridline.h");
      },
      null,
    );
    await quiet(page);
    const png = (await page.screenshot()).toString("base64");
    const lines = await page.evaluate(
      async ({ png, dpr, LIT }) => {
        const image = await createImageBitmap(new Blob([Uint8Array.from(atob(png), (c) => c.charCodeAt(0))], { type: "image/png" }));
        const ctx = new OffscreenCanvas(image.width, image.height).getContext("2d", { willReadFrequently: true })!;
        ctx.drawImage(image, 0, 0);
        const { data, width } = ctx.getImageData(0, 0, image.width, image.height);
        const at = (x: number, y: number) => [data[(y * width + x) * 4]!, data[(y * width + x) * 4 + 1]!, data[(y * width + x) * 4 + 2]!];
        const rgb = (css: string) => {
          const probe = new OffscreenCanvas(1, 1).getContext("2d")!;
          probe.fillStyle = css;
          probe.fillRect(0, 0, 1, 1);
          return [...probe.getImageData(0, 0, 1, 1).data.slice(0, 3)];
        };
        const same = (a: number[], b: number[]) => a.every((v, k) => Math.abs(v - b[k]!) <= 3);
        /** `p`'s share of `line` over `ground`, or null where it is off that blend's path. */
        const share = (p: number[], line: number[], ground: number[]) => {
          const d = line.map((v, k) => v - ground[k]!);
          const t = d.reduce((s, v, k) => s + v * (p[k]! - ground[k]!), 0) / d.reduce((s, v) => s + v * v, 0);
          return p.every((v, k) => Math.abs(v - (ground[k]! + t * d[k]!)) <= 24) ? t : null;
        };
        const box = document.querySelector("canvas[data-series]")!.getBoundingClientRect();
        const [x0, x1] = [Math.ceil(box.left * dpr), Math.floor(box.right * dpr) - 1];
        const [y0, y1] = [Math.ceil(box.top * dpr) + 4, Math.floor(box.bottom * dpr) - 5];
        /** The rows `band` (first, last) lights, with a row's margin, column by column over clean ground. */
        const read = (line: number[], bands: [number, number][]) => {
          const profiles = new Map<string, { rows: number[]; columns: number }>();
          let of = 0;
          for (const [top, bottom] of bands)
            for (let x = x0; x <= x1; x++) {
              const ground = at(x, top - 3);
              if (!same(ground, at(x, bottom + 3)) || !same(ground, at(x, top - 2)) || !same(ground, at(x, bottom + 2))) continue;
              if (line.reduce((s, v, k) => s + (v - ground[k]!) ** 2, 0) < 900) continue;
              const rows: number[] = [];
              let clean = true;
              for (let y = top - 1; y <= bottom + 1; y++) {
                const t = share(at(x, y), line, ground);
                if (t === null) clean = false;
                else if (t > LIT) rows.push(Math.round(t * 100) / 100);
              }
              if (!clean || rows.length === 0) continue;
              of++;
              const key = `${rows.length}: ${rows.map((t) => t.toFixed(1)).join(" ")}`;
              const was = profiles.get(key) ?? { rows, columns: 0 };
              was.columns++;
              profiles.set(key, was);
            }
          const [key, top] = [...profiles].sort((a, b) => b[1].columns - a[1].columns)[0] ?? ["none", { rows: [], columns: 0 }];
          return { key, rows: top.rows, columns: top.columns, of };
        };
        /** The rows where the most columns show `line` over the plot's ground: the band a canvas line lights. */
        const locate = (line: number[]): [number, number] => {
          const ground = rgb(getComputedStyle(document.documentElement).getPropertyValue("--ground"));
          const counts: number[] = [];
          for (let y = y0; y <= y1; y++) {
            let n = 0;
            for (let x = x0; x <= x1; x++) if ((share(at(x, y), line, ground) ?? 0) > LIT) n++;
            counts.push(n);
          }
          const most = Math.max(...counts);
          const peak = counts.indexOf(most);
          let [a, b] = [peak, peak];
          while (a > 0 && counts[a - 1]! >= most / 4) a--;
          while (b < counts.length - 1 && counts[b + 1]! >= most / 4) b++;
          return [y0 + a, y0 + b];
        };
        const grid = rgb(getComputedStyle(document.documentElement).getPropertyValue("--grid"));
        const gridBands = [...document.querySelectorAll(".gridline.h")]
          .map((el) => el.getBoundingClientRect())
          .filter((r) => r.top * dpr > y0 + 4 && r.bottom * dpr < y1 - 4)
          .map((r): [number, number] => [Math.floor(r.top * dpr), Math.ceil(r.bottom * dpr) - 1]);
        const [drawing, series] = [rgb("#ff00ff"), rgb("#ffff00")];
        return {
          grid: read(grid, gridBands),
          "horizontal drawing": read(drawing, [locate(drawing)]),
          "flat MA": read(series, [locate(series)]),
        };
      },
      { png, dpr, LIT },
    );
    for (const [name, got] of Object.entries(lines) as [string, Profile][]) {
      const want = Math.max(1, Math.round(dpr));
      const ok = got.rows.length === want && got.rows.every((t) => t >= FULL);
      report(ok ? "PASS" : "FAIL", `dpr ${dpr} ${name}: ${got.rows.length} rows at ${got.rows.join(", ") || "-"} on ${got.columns} of ${got.of} clean columns, want ${want} at ${FULL}+`);
    }
    await page.close();
  }
} finally {
  await browser.close();
  await app.close();
}
process.exit(fails);
