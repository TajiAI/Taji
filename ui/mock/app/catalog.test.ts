// The Catalog page laid out in headless Chrome over the prod mock: what a DOM test cannot see, a focused row's ring against the
// table's clipping box.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { chromium, type Browser } from "playwright-core";
import { openScene } from "./play";
import { serveProd } from "./prod";
import { SCENES } from "./scenes";

let served: Awaited<ReturnType<typeof serveProd>>;
let browser: Browser;
beforeAll(async () => {
  served = await serveProd();
  browser = await chromium.launch({ channel: "chrome", headless: true });
});
afterAll(async () => {
  await browser?.close();
  await served?.close();
});

// The row's ring was drawn outside it (offset 1px), where `.tbl`'s overflow cut its sides and the last row's bottom: a gold top line alone.
test("a keyboard-focused yours row, the last one too, draws its 3px ring whole inside the table's clipping box", async () => {
  const scene = SCENES.find((one) => one.id === "catalog-indicators-uncompiled")!;
  const { page, errors } = await openScene(browser, served.base, scene, { scale: 1, settle: true });
  try {
    await page.keyboard.press("Tab");
    const rows = page.locator('.catalog tr[data-origin="yours"]');
    expect(await rows.count()).toBe(2);
    for (const row of await rows.all()) {
      await row.focus();
      const ring = await row.evaluate((tr) => {
        const style = getComputedStyle(tr);
        const [width, offset] = [parseFloat(style.outlineWidth), parseFloat(style.outlineOffset)];
        const box = tr.getBoundingClientRect();
        const tbl = tr.closest(".tbl")!;
        const clip = tbl.getBoundingClientRect();
        const edge = getComputedStyle(tbl);
        const out = offset + width;
        return {
          focused: tr.matches(":focus-visible"),
          style: style.outlineStyle,
          width,
          inside:
            box.left - out >= clip.left + parseFloat(edge.borderLeftWidth) &&
            box.right + out <= clip.right - parseFloat(edge.borderRightWidth) &&
            box.top - out >= clip.top + parseFloat(edge.borderTopWidth) &&
            box.bottom + out <= clip.bottom - parseFloat(edge.borderBottomWidth),
        };
      });
      expect(ring).toEqual({ focused: true, style: "solid", width: 3, inside: true });
    }
    expect(errors).toEqual([]);
  } finally {
    await page.close();
  }
}, 60_000);
