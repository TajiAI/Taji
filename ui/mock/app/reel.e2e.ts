import { afterAll, beforeAll, test } from "bun:test";
import { chromium, type Browser } from "playwright-core";
import { loaded } from "./play";
import { serveProd } from "./prod";
import { filmClock } from "./reel";
import { NOW } from "./scenes";

let app: Awaited<ReturnType<typeof serveProd>>;
let browser: Browser;
beforeAll(async () => {
  app = await serveProd();
  browser = await chromium.launch({ channel: "chrome", headless: true });
}, 120_000);
afterAll(async () => {
  await browser.close();
  await app.close();
});

// A float fades in on a WAAPI animation motion starts at `performance.now()`. Faked from the clock's install, that runs
// ahead of a later document's animation timeline, so the fade waits there at opacity 0 while the float takes presses.
test("a float a second document opens on the film's clock is drawn", async () => {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await filmClock(page, NOW);
  const open = async () => {
    await page.goto(`${app.base}?scene=agent-tool`, { waitUntil: "load" });
    await loaded(page);
    await page.locator('[data-eid="agent"]').waitFor();
  };
  await open();
  // The case itself, not a settle: the second document starts its timeline seconds after the clock's install.
  await page.waitForTimeout(3000);
  await open();
  // The fade ends drawn, else the hang guard refuses it.
  await page.waitForFunction(() => getComputedStyle(document.querySelector('[data-eid="agent"]')!.closest(".float")!).opacity === "1");
}, 120_000);
