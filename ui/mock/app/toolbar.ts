// The top bar's floor, measured: its content's width in the production page's headless Chrome at a window
// narrower than any floor (the tablist at its 96px floor, the Trade group's chips at their last fold), then a
// window sweep, down and up, in which no item may overlap another or leave the bar while the bar is as wide as
// `FOLD_FLOOR` (Toolbar.tsx).
//
//   bun run mock/app/toolbar.ts [scene id...]       (default: tabs-layouts tabs-overflow bar-threads)
//
// Per scene a line of the measured width and one line per failing window width; the exit code is the FAIL count. The
// measured width must fit `FOLD_FLOOR` (378px, the bar inside a 390px phone viewport).
import { HANG_MS, loaded, quiet } from "./play";
import { serveProd } from "./prod";

/** Phone width: every item at its least fold. */
const LEAST = 390;
/** The window widths swept, widest first; the sweep then returns up the same list. */
const WINDOWS = [1900, 1700, 1500, 1300, 1100, 1000, 950, 900, 880, 850, 820, 800, 780, 760, 740, 725, 640, 580, 500, 440, 390];

async function main() {
  const { chromium } = await import("playwright-core");
  const { FOLD_FLOOR } = await import("../../src/shell/Toolbar");
  const ids = process.argv.slice(2);
  const scenes = ids.length ? ids : ["tabs-layouts", "tabs-overflow", "bar-threads"];
  const { base, close } = await serveProd();
  const browser = await chromium.launch({ channel: "chrome", headless: true });
  let fails = 0;
  const fail = (line: string) => (fails++, console.log(`FAIL ${line}`));
  try {
    for (const scene of scenes) {
      const page = await browser.newPage({ viewport: { width: LEAST, height: 900 } });
      page.setDefaultTimeout(HANG_MS);
      const errors: string[] = [];
      page.on("pageerror", (error) => errors.push(String(error)));
      await page.goto(`${base}?scene=${scene}`);
      await page.waitForSelector(".lt-list");
      await loaded(page);
      await quiet(page);

      const need = await page.evaluate(() => document.querySelector<HTMLElement>('[data-eid="toolbar"]')!.scrollWidth);
      await page.close();
      console.log(`${scene} needs ${need}px (floor ${FOLD_FLOOR})`);
      if (need > FOLD_FLOOR) fail(`${scene}: the bar needs ${need}px, past the floor ${FOLD_FLOOR}`);

      const sweep = await browser.newPage({ viewport: { width: WINDOWS[0]!, height: 900 } });
      sweep.setDefaultTimeout(HANG_MS);
      await sweep.goto(`${base}?scene=${scene}`);
      await sweep.waitForSelector(".lt-list");
      await loaded(sweep);
      for (const width of [...WINDOWS, ...WINDOWS.toReversed().slice(1)]) {
        await sweep.setViewportSize({ width, height: 900 });
        await loaded(sweep);
        await quiet(sweep);
        const seen = await sweep.evaluate(() => {
          const bar = document.querySelector<HTMLElement>('[data-eid="toolbar"]')!;
          const box = bar.getBoundingClientRect();
          const items = [...bar.children]
            .map((el) => el as HTMLElement)
            .filter((el) => el.checkVisibility() && el.getBoundingClientRect().width > 0)
            // The symbol's pill runs over the divider after it.
            .filter((el) => !(el.classList.contains("tb-divw") && el.previousElementSibling?.classList.contains("tb-pill")))
            .map((el) => ({ id: el.dataset.eid ?? el.className, box: el.getBoundingClientRect() }));
          const over = items.flatMap((a, i) => items.slice(i + 1).filter((b) => a.box.right > b.box.left + 0.5 && b.box.right > a.box.left + 0.5).map((b) => `${a.id} over ${b.id}`));
          const out = items.filter((item) => item.box.right > box.right + 0.5 || item.box.left < box.left - 0.5).map((item) => `${item.id} outside the bar`);
          return { client: bar.clientWidth, scroll: bar.scrollWidth, problems: [...over, ...out] };
        });
        if (seen.client < FOLD_FLOOR) continue;
        if (seen.problems.length || seen.scroll > seen.client) fail(`${scene} at ${width}px (bar ${seen.client}, content ${seen.scroll}): ${seen.problems.join("; ") || "overflows"}`);
      }
      await sweep.close();
      for (const error of errors) fail(`${scene}: page error ${error}`);
    }
  } finally {
    await browser.close();
    await close();
  }
  console.log(fails === 0 ? "PASS" : `${fails} FAIL`);
  process.exit(fails);
}

if (import.meta.main) await main();
