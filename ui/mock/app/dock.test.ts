// The hidden dock in headless Chrome over the prod mock: what a DOM test cannot see, the 8px between the shown dock and its edge.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { chromium, type Browser } from "playwright-core";
import { openScene, step } from "./play";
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

// The shown dock stops short of its edge and its handle let the pointer through, so a pointer resting between them left
// the dock, which hid, and met the handle again, which showed it: open and shut twice a second.
for (const [edge, id] of [["right", "gex-pill"], ["bottom", "prompt-orb-aside"]] as const) {
  test(`a pointer resting on the ${edge} dock's handle, short of the dock, keeps it shown, and its apps take the press`, async () => {
    const { page } = await openScene(browser, served.base, SCENES.find((one) => one.id === id)!, { scale: 1, settle: true });
    try {
      const handle = (await page.locator('[data-eid="dock.handle"]').boundingBox())!;
      const shown = () => page.locator(".dock-rail[data-shown]").count();
      if (edge === "right") await page.mouse.move(handle.x + handle.width - 6, handle.y + handle.height / 2);
      else await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height - 6);
      const saw: number[] = [];
      for (let ms = 0; ms < 1500; ms += 100) {
        await step(page, 100);
        saw.push(await shown());
      }
      expect(saw).toEqual(saw.map(() => 1));
      const app = (await page.locator(".dock-app").first().boundingBox())!;
      const [right, foot] = [app.x + app.width - 2, app.y + app.height - 2];
      for (const [x, y] of [[app.x + 2, app.y + app.height / 2], [right, app.y + app.height / 2], [app.x + app.width / 2, app.y + 2], [app.x + app.width / 2, foot]] as const)
        expect(await page.evaluate(([px, py]) => !!document.elementFromPoint(px, py)?.closest(".dock-app"), [x, y] as const)).toBe(true);
      // The app beside the handle's middle, which the handle would cover were it over the dock.
      const middle = edge === "right" ? ([app.x + app.width - 2, handle.y + handle.height / 2] as const) : ([handle.x + handle.width / 2, app.y + app.height - 2] as const);
      expect(await page.evaluate(([px, py]) => !!document.elementFromPoint(px, py)?.closest(".dock"), middle)).toBe(true);
    } finally {
      await page.close();
    }
  }, 60_000);
}
