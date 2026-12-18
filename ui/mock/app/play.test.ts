import { afterAll, beforeAll, expect, test } from "bun:test";
import { chromium, type Browser } from "playwright-core";
import { loaded, play, quiet, screenOf } from "./play";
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
// quiet: the clock jumped before the link's first frame, heard then at the jumped time, which a fixed clock never ages (the flaky phone-stale.gl).
test("a silent scene goes stale though the app boots after the page has gone quiet", async () => {
  const scene = SCENES.find((one) => one.id === "phone-stale")!;
  const page = await browser.newPage({ ...screenOf(scene), timezoneId: "America/Los_Angeles" });
  try {
    page.setDefaultTimeout(15_000);
    await page.clock.setFixedTime(new Date((scene.now ?? NOW) * 1000));
    let booting = false;
    let boot!: () => void;
    const held = new Promise<void>((go) => (boot = go));
    page.once("load", () => (booting = true));
    await page.route("**/*.js", async (route) => {
      if (booting) await held;
      await route.continue();
    });
    await page.goto(`${served.base.replace("//localhost", "//taji.localhost")}?scene=${scene.id}`, { waitUntil: "load" });
    await loaded(page);
    const playing = play(page, scene);
    // Two quiet spans of the empty page, the second begun after play's own began: play is past its quiet before the app boots.
    await quiet(page);
    await quiet(page);
    boot();
    await playing;
    expect(await page.locator(".frame[data-stale]").count()).toBe(1);
  } finally {
    await page.close();
  }
}, 60_000);
