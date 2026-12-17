// A pane head laid out in headless Chrome over the prod mock: what a DOM test cannot see, the widths its flex gives.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { chromium, type Browser } from "playwright-core";
import { loaded, play, screenOf } from "./play";
import { serveProd } from "./prod";
import { NOW, SCENES } from "./scenes";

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
  const page = await browser.newPage(screenOf(scene));
  try {
    page.setDefaultTimeout(15_000);
    await page.clock.setFixedTime(new Date((scene.now ?? NOW) * 1000));
    await page.goto(`${served.base}?scene=${scene.id}`, { waitUntil: "load" });
    await loaded(page);
    await play(page, scene);
    const head = page.locator('.pane[data-kind="taji.table"] .pane-head');
    const [badge, reach, room] = await Promise.all([head.locator(".badge").boundingBox(), head.locator('[data-eid="pane.reach"]').boundingBox(), head.boundingBox()]);
    expect(await head.locator(".badge").evaluate((one) => one.scrollWidth > one.clientWidth)).toBe(true);
    expect(badge!.width).toBeGreaterThan(0);
    expect(reach!.width).toBeGreaterThan(room!.width / 8);
  } finally {
    await page.close();
  }
}, 60_000);
