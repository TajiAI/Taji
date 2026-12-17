// Chapter 5's split desk in headless Chrome over the prod mock: Distribution's ticks and key and Like today's figure each lie
// whole in their pane. From `ui/`: `bun test --timeout 300000 ./mock/app/siteEdge.e2e.ts`.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { chromium, type Browser, type Locator } from "playwright-core";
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

type Box = { x: number; y: number; width: number; height: number };
const box = async (one: Locator) => (await one.boundingBox())!;
const inside = (inner: Box, outer: Box) =>
  inner.x >= outer.x - 0.5 && inner.y >= outer.y - 0.5 && inner.x + inner.width <= outer.x + outer.width + 0.5 && inner.y + inner.height <= outer.y + outer.height + 0.5;

test.each([
  [1440, 900],
  [1280, 800],
])("in site-edge-split at %ix%i Distribution's ticks and key and Like today's figure lie inside their panes", async (width, height) => {
  const { page } = await openScene(browser, app.base, { ...SCENES.find((one) => one.id === "site-edge-split")!, width, height }, { scale: 1, settle: true });
  const body = (pane: number) => page.locator(`section.pane[data-pane-id="${pane}"] .pane-body`);
  const distribution = await box(body(30));
  const figure = body(30).locator('[data-eid="stock.card.distribution"]');
  const ticks = await figure.locator("svg text").all();
  expect(ticks.length).toBeGreaterThan(0);
  for (const tick of ticks) expect({ tick: await tick.textContent(), in: inside(await box(tick), distribution) }).toEqual({ tick: await tick.textContent(), in: true });
  expect(inside(await box(figure.locator(".dist-key")), distribution)).toBe(true);
  expect(inside(await box(body(32).locator('[data-eid="stock.card.like"]')), await box(body(32)))).toBe(true);
  await page.close();
}, 120_000);
