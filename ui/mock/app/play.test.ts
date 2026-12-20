import { afterAll, beforeAll, expect, test } from "bun:test";
import { chromium, type Browser } from "playwright-core";
import { holdClock, loaded, play, screenOf, step } from "./play";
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

// A loaded runner's boot (here the app's chunks, fetched after `load`, held) left the page empty past `load`, so plotted and
// quiet: the silence passed before the link's first frame, heard then at the later time and never aged (the flaky phone-stale.gl).
test("a silent scene goes stale though the app boots late", async () => {
  const scene = SCENES.find((one) => one.id === "phone-stale")!;
  const page = await browser.newPage({ ...screenOf(scene), timezoneId: "America/Los_Angeles" });
  try {
    page.setDefaultTimeout(15_000);
    await holdClock(page, scene.now ?? NOW);
    let booting = false;
    let [asked, boot] = [() => {}, () => {}];
    const [seen, held] = [new Promise<void>((go) => (asked = go)), new Promise<void>((go) => (boot = go))];
    page.once("load", () => (booting = true));
    await page.route("**/*.js", async (route) => {
      if (booting) asked();
      if (booting) await held;
      await route.continue();
    });
    await page.goto(`${served.base.replace("//localhost", "//taji.localhost")}?scene=${scene.id}`, { waitUntil: "load" });
    await loaded(page);
    const playing = play(page, scene);
    await seen;
    boot();
    await playing;
    expect(await page.locator(".frame[data-stale]").count()).toBe(1);
  } finally {
    await page.close();
  }
}, 60_000);

// The page's time stood still while a request was out, so on a loaded runner a chunk landed steps later than on an idle one and
// a scene's timers (a notice's 6 s) ran out at a different act: the `notices` scene's rows varied run to run.
test("a step returns once what its timers asked of the network has landed", async () => {
  const page = await browser.newPage();
  try {
    await holdClock(page, NOW);
    let [asked, answer] = [() => {}, () => {}];
    const [seen, held] = [new Promise<void>((go) => (asked = go)), new Promise<void>((go) => (answer = go))];
    await page.route("http://taji.test/", (route) =>
      route.fulfill({ contentType: "text/html", body: '<script>setTimeout(() => fetch("/late").then(() => (window.late = Date.now())), 10)</script>' }),
    );
    await page.route("http://taji.test/late", async (route) => {
      asked();
      await held;
      await route.fulfill({ body: "landed" });
    });
    await page.goto("http://taji.test/");
    const stepping = step(page);
    await seen;
    // Five of the browser's frames with the request out: a step that did not wait for it would be frames of the page's time on.
    for (let k = 0; k < 5; k++)
      await page.evaluate(() => new Promise<void>((done) => void (window as unknown as { __pwClock: { builtins: { requestAnimationFrame: typeof requestAnimationFrame } } }).__pwClock.builtins.requestAnimationFrame(() => done())));
    answer();
    await stepping;
    // The answer landed in the frame whose timer asked, the first of the step's.
    expect(await page.evaluate((now) => (window as unknown as { late: number }).late - now * 1000, NOW)).toBe(16);
  } finally {
    await page.close();
  }
}, 60_000);
