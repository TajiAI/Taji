// Chapter 6's scenes in headless Chrome over the prod mock: the 700 px Submit chip takes its press, and the alert toast
// keeps off the agent's proposal card. From `ui/`: `bun test --timeout 300000 ./mock/app/siteTrade.e2e.ts`.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { chromium, type Browser } from "playwright-core";
import { PACKED } from "./packed";
import { openScene } from "./play";
import { serveProd } from "./prod";
import { SCENES } from "./scenes";

let app: Awaited<ReturnType<typeof serveProd>>;
let browser: Browser;
beforeAll(async () => {
  app = await serveProd(undefined, [], { plugins: PACKED });
  browser = await chromium.launch({ channel: "chrome", headless: true });
}, 300_000);
afterAll(async () => {
  await browser.close();
  await app.close();
});

const open = (id: string, width: number, height: number) => openScene(browser, app.base, { ...SCENES.find((one) => one.id === id)!, width, height }, { scale: 1, settle: true });

// The pill group wider than the plot beside the drawing strip still clears the strip, so the Submit chip takes the press.
test("at 700x900 the chart's Submit chip places the agent's proposal", async () => {
  const { page } = await open("site-trade-placed", 700, 900);
  expect(await page.locator('[data-eid="agent.proposal"]').getAttribute("data-state")).toBe("placed");
  await page.close();
}, 120_000);

test.each([
  ["site-trade-choice", 1440, 900],
  ["site-trade-choice", 1280, 800],
  ["site-trade-alert", 1440, 900],
  ["site-trade-alert", 1280, 800],
])("in %s at %ix%i the alert toast covers none of the agent's proposal card", async (id, width, height) => {
  const { page } = await open(id, width, height);
  const toast = (await page.locator('[data-eid="alert.toast"]').boundingBox())!;
  const card = (await page.locator('[data-eid="agent.proposal"]').boundingBox())!;
  const meets = toast.x < card.x + card.width && card.x < toast.x + toast.width && toast.y < card.y + card.height && card.y < toast.y + toast.height;
  expect(meets).toBe(false);
  await page.close();
}, 120_000);
