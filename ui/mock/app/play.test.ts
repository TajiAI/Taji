import { afterAll, beforeAll, expect, test } from "bun:test";
import { chromium, type Browser, type Page, type Route } from "playwright-core";
import { readRows } from "./eidrows";
import { holdClock, loaded, play, screenOf, step } from "./play";
import { serveProd } from "./prod";
import { NOW, SCENES, type Scene } from "./scenes";

let served: Awaited<ReturnType<typeof serveProd>>;
let browser: Browser;
beforeAll(async () => {
  served = await serveProd();
  browser = await chromium.launch({ channel: "chrome", headless: true });
});
// Tests run with reduced motion: the live orb's frame loop would hold every step of the page's time to a real frame.
const open = (o: Parameters<Browser["newPage"]>[0] = {}) => browser.newPage({ reducedMotion: "reduce", ...o });
afterAll(async () => {
  await browser?.close();
  await served?.close();
});

// A loaded runner's boot (here the app's chunks, fetched after `load`, held) left the page empty past `load`, so plotted and
// quiet: the silence passed before the link's first frame, heard then at the later time and never aged (the flaky phone-stale.gl).
test("a silent scene goes stale though the app boots late", async () => {
  const scene = SCENES.find((one) => one.id === "phone-stale")!;
  const page = await open({ ...screenOf(scene), timezoneId: "America/Los_Angeles" });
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
  const page = await open();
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
    // The answer landed a tick after the timer that asked (`play.ts` `heldDocument`), however long the network took.
    expect(await page.evaluate((now) => (window as unknown as { late: number }).late - now * 1000, NOW)).toBe(11);
  } finally {
    await page.close();
  }
}, 60_000);

// A click's point waited 5 s of real time for its element, which only the page's held clock draws (spy-table-copied's
// Table view row: `Bounding box: Timeout 5000ms exceeded`).
test("a click waits on the page's time for the element it names", async () => {
  const page = await open();
  try {
    await holdClock(page, NOW);
    await page.route("http://taji.test/", (route) =>
      route.fulfill({
        contentType: "text/html",
        body: "<script>setTimeout(() => document.body.append(Object.assign(document.createElement('button'), { id: 'late', textContent: 'Late', onclick: () => (window.clicked = true) })), 7000)</script>",
      }),
    );
    await page.goto("http://taji.test/");
    await play(page, { id: "late-click", title: "", url: "", tree: {}, click: { at: "#late" } } as unknown as Scene);
    expect(await page.evaluate(() => (window as unknown as { clicked: boolean }).clicked)).toBe(true);
  } finally {
    await page.close();
  }
}, 60_000);

// Chrome resolves an auto margin to the px of the layout pass that last placed the box, stale after a pass that reused
// cached results; which passes ran hung on the machine's load (the ladder head's held row read 89 px or 0).
test("a row reads an auto margin as auto", async () => {
  const page = await open();
  try {
    // On localhost, a secure context: the rows hash with `crypto.subtle`.
    await page.route("http://localhost/rows", (route) =>
      route.fulfill({ contentType: "text/html", body: '<div style="display:flex;width:200px"><span data-eid="held" style="margin-left:auto">x</span></div>' }),
    );
    await page.goto("http://localhost/rows");
    await page.evaluate(readRows, { root: null, props: true });
    const rows = await page.evaluate(() => JSON.parse((window as unknown as { __rows: string }).__rows) as string[][]);
    expect(JSON.parse(rows.find((row) => row[0] === "held")![5]!)["margin-left"]).toBe("auto");
  } finally {
    await page.close();
  }
}, 60_000);

/** A fresh page on a held clock at `http://taji.test/`, its document `body` and each other path answered by `routes`. */
async function heldAt(body: string, routes: Record<string, (route: Route) => Promise<void>> = {}) {
  const page = await open();
  await holdClock(page, NOW);
  await page.route("http://taji.test/", (route) => route.fulfill({ contentType: "text/html", body }));
  for (const [path, answer] of Object.entries(routes)) await page.route(`http://taji.test${path}`, answer);
  await page.goto("http://taji.test/");
  return page;
}

/** `name` read off the page's window. */
const read = (page: Page, name: string) => page.evaluate((key) => (window as unknown as Record<string, unknown>)[key], name);

/** A route answered after `frames` of the browser's own, as a loaded machine is late. */
const late =
  (frames: number, body: string, contentType: string) =>
  async (route: Route): Promise<void> => {
    for (let k = 0; k < frames; k++) await route.request().frame().evaluate(() => new Promise((done) => (window as unknown as { __pwClock: { builtins: { requestAnimationFrame: typeof requestAnimationFrame } } }).__pwClock.builtins.requestAnimationFrame(done)));
    await route.fulfill({ contentType, body });
  };

// A document replayed the clock's log and moved by the real time between `install` and `pauseAt`: React's 300 ms throttle of
// a Suspense reveal, counted from 0, held a pane on an idle machine and not on a loaded one (site-tools-ask's ladder).
test("a held page's time starts at 0", async () => {
  const page = await heldAt("<script>window.start = performance.now()</script>");
  try {
    expect(await read(page, "start")).toBe(0);
  } finally {
    await page.close();
  }
}, 60_000);

// The mock kernel answers with a `Response` made in the page, whose body is read on the browser's time: the quote's and the
// print's reads landed in either order, so the ladder centred on one or the other (site-tools-ask).
test("reads answer in the order they were asked", async () => {
  const page = await heldAt(
    "<script>window.order = []; new Response(new Blob([new Uint8Array(64 << 20)])).arrayBuffer().then(() => order.push('large')); new Response('small').text().then(() => order.push('small'))</script>",
  );
  try {
    await step(page, 16);
    expect(await read(page, "order")).toEqual(["large", "small"]);
  } finally {
    await page.close();
  }
}, 60_000);

// A chunk's response finishing is not its module run: a timer after the one that imported it ran before the pane mounted.
test("a chunk a timer imported has run before the next timer", async () => {
  const page = await heldAt(
    "<script>setTimeout(() => __imported(new URL('/late.js', location).href, () => import('/late.js')), 1); setTimeout(() => (window.seen = window.ran === true), 2)</script>",
    { "/late.js": late(5, "globalThis.__started?.(import.meta.url); window.ran = true;", "text/javascript") },
  );
  try {
    await step(page, 16);
    expect(await read(page, "seen")).toBe(true);
  } finally {
    await page.close();
  }
}, 60_000);

// Vite's preload of a chunk waits for its stylesheet, a load on the browser's time: the chunk was imported before the next
// timer or after it.
test("a stylesheet a timer added has loaded before the next timer", async () => {
  const page = await heldAt(
    "<script>setTimeout(() => document.head.append(Object.assign(document.createElement('link'), { rel: 'stylesheet', href: '/late.css' })), 1); setTimeout(() => (window.seen = getComputedStyle(document.documentElement).color), 2)</script>",
    { "/late.css": late(5, "html { color: rgb(1, 2, 3) }", "text/css") },
  );
  try {
    await step(page, 16);
    expect(await read(page, "seen")).toBe("rgb(1, 2, 3)");
  } finally {
    await page.close();
  }
}, 60_000);

// React posts the render of what an input changed as a task, which the browser runs after the input it holds: the click's
// move drew the crosshair before the click's press or never (chart-legend-hidden).
test("what a move posted has run before the next press", async () => {
  const page = await heldAt(
    "<script>addEventListener('pointermove', () => { const { port1, port2 } = new MessageChannel(); port1.onmessage = () => (window.drawn = true); port2.postMessage(null) }); addEventListener('pointerdown', () => (window.atPress = window.drawn === true))</script>",
  );
  try {
    await page.mouse.move(10, 10);
    await page.mouse.down();
    expect(await read(page, "atPress")).toBe(true);
  } finally {
    await page.close();
  }
}, 60_000);
