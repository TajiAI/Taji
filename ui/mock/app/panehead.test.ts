// A pane head laid out in headless Chrome over the prod mock: what a DOM test cannot see, the widths its flex gives.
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

// A verdict wider than the head leaves took the whole of it, and the hosts after it were laid out 0px wide.
test("a stored table's head whose verdict is wider than the head leaves still draws the hosts its written plugin reaches beside it", async () => {
  const scene = SCENES.find((one) => one.id === "written-source-tested")!;
  const { page } = await openScene(browser, served.base, scene, { scale: 1, settle: false });
  try {
    const head = page.locator('.pane[data-kind="taji.table"] .pane-head');
    const [badge, reach, room] = await Promise.all([head.locator(".badge").boundingBox(), head.locator('[data-eid="pane.reach"]').boundingBox(), head.boundingBox()]);
    expect(await head.locator(".badge").evaluate((one) => one.scrollWidth > one.clientWidth)).toBe(true);
    expect(badge!.width).toBeGreaterThan(0);
    expect(reach!.width).toBeGreaterThan(room!.width / 8);
  } finally {
    await page.close();
  }
}, 60_000);
