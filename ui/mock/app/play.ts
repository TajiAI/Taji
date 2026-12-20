// A scene played on a page, in the order the `Scene` doc fixes: tab, dblclick, hover, type, press, scroll, move, click, enter
// (and its key), after, drag (and drop), key; a scene with a key and no press hovers after it, on what the key opened. Shared with the eid dump; run as main, it opens
// headed Chrome on the production build, plays a scene and leaves the page open for the eye.
//
//   bun run mock/app/play.ts <scene>
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import type { Browser, BrowserContextOptions, Frame, FrameLocator, Locator, Page, Request } from "playwright-core";
import { bounded } from "./bounded";
import { calmAnimations, pinHost, readRows } from "./eidrows";
import { stallOf } from "./kernel";
import { NOW, pointOf, PRICE_AXIS, SCENES, type Scene, type Target } from "./scenes";

/** The one deadline of every wait here and in `reach.ts`: a hang guard, not a measure of speed. Never 0: no deadline hung a run for an hour. */
export const HANG_MS = 60_000;
// Every wait inside `play` has its own bound and its first refusal ends it: a play past this waits on a page that stopped answering.
const PLAY_MS = 4 * HANG_MS;

/** One step of a page's time, the unit each wait here counts in: the span a document stands unchanged to be quiet. */
const STEP_MS = 600;
/** The steps a wait takes before it is refused. */
const STEPS = HANG_MS / STEP_MS;
const FRAME_MS = 16;

/** Each page whose clock is held, with its requests in flight. */
const held = new WeakMap<Page, Set<Request>>();

/**
 * Playwright's clock on the window (playwright-core 1.66.0's `__pwClock`): its timers, the task it posts between two of
 * them, and the real `requestAnimationFrame` and `setTimeout`; and the page's work pending on the browser's time (`heldDocument`).
 */
type Clock = {
  __pending?: number;
  __pwClock: {
    controller: {
      _firstTimer(): { callAt: number } | null;
      _now: { ticks: number };
      _replayLogOnce(): void;
      _embedder: { postTask(task: () => void): void };
    };
    builtins: { requestAnimationFrame: typeof requestAnimationFrame; setTimeout: typeof setTimeout };
  };
};

/**
 * `page`'s clock installed at `now` (UTC s) and paused, before its first document: `Date`, `performance.now`, every timer and
 * `requestAnimationFrame` stand still until `step` moves them, in every frame, so what a page's timer does (a notice closing
 * after 6 s) comes after the same acts on any machine. Each later document starts at the time the steps have reached.
 */
export async function holdClock(page: Page, now: number): Promise<void> {
  // Installed in the past: the pause jumps forward to `now`, and refuses a time the running clock has passed.
  await page.clock.install({ time: 0 });
  await page.clock.pauseAt(new Date(now * 1000));
  await page.addInitScript(heldDocument);
  const flying = new Set<Request>();
  page.on("request", (one) => flying.add(one));
  page.on("requestfinished", (one) => flying.delete(one));
  page.on("requestfailed", (one) => flying.delete(one));
  held.set(page, flying);
  // A press or a move settles before the next act: the page renders what it heard (React posts its render as a task, which
  // the browser runs after the input it holds) and the browser hands a move over at its next frame.
  for (const [device, acts] of [
    [page.mouse, ["click", "dblclick", "down", "move", "up", "wheel"]],
    [page.keyboard, ["down", "insertText", "press", "type", "up"]],
  ] as const) {
    const of = device as unknown as Record<string, (...args: unknown[]) => Promise<void>>;
    for (const name of acts) {
      const act = of[name]!.bind(device);
      of[name] = async (...args) => {
        await act(...args);
        await settle(page);
      };
    }
  }
}

/**
 * Run in each document of a held page (`addInitScript`), after the clock's own scripts:
 * - Its time starts at 0. Replaying the clock's log moves it by the real time between `install` and `pauseAt`, which the
 *   machine's load decides (and React's 300 ms throttle of a Suspense reveal counts from 0).
 * - Each fetch and read of a body is answered by a timer of the page's clock set as it is asked: the mock kernel answers a
 *   fetch with a `Response` made in the page, whose body is read on the browser's time, so two reads, or a read and a chunk,
 *   would land in the order the machine's load gives; their timers answer them in the order they were asked.
 * - `__pending` counts the page's work on the browser's time: each read until it settles, each `import()` of the build
 *   until its chunk runs (`prod.ts` `importsTold`), each stylesheet added until it loads (Vite's preload of a chunk's CSS
 *   waits for it). The clock's task between two timers it fires waits for it to be 0, as `settle` does before the first,
 *   so a read has settled when its timer fires and a chunk has run before the next.
 */
function heldDocument(): void {
  const page = globalThis as unknown as Clock & { __imported(url: string, load: () => Promise<unknown>): Promise<unknown>; __started(url: string): void };
  const { controller, builtins } = page.__pwClock;
  controller._replayLogOnce();
  controller._now.ticks = 0;
  let reads = 0;
  let sheets = 0;
  const importing = new Set<string>();
  Object.defineProperty(page, "__pending", { get: () => reads + sheets + importing.size });
  const post = controller._embedder.postTask;
  controller._embedder.postTask = (task) => {
    const wait = () => (page.__pending ? builtins.setTimeout(wait, 1) : post(task));
    wait();
  };
  // A chunk that has run is not waited for again: an `import()` of it waits for what its run awaits, on the page's time.
  const started = new Set<string>();
  page.__imported = (url, load) => {
    if (started.has(url)) return load();
    importing.add(url);
    return load().finally(() => importing.delete(url));
  };
  page.__started = (url) => {
    started.add(url);
    importing.delete(url);
  };
  new MutationObserver((changes) => {
    for (const change of changes)
      for (const node of change.addedNodes)
        if (node instanceof HTMLLinkElement && node.rel === "stylesheet" && node.isConnected && !node.sheet) {
          sheets++;
          const loaded = () => {
            sheets--;
            node.removeEventListener("load", loaded);
            node.removeEventListener("error", loaded);
          };
          node.addEventListener("load", loaded);
          node.addEventListener("error", loaded);
        }
  }).observe(document, { childList: true, subtree: true });
  const timer = window.setTimeout;
  const held = <T>(run: () => Promise<T>): Promise<T> => {
    reads++;
    const settled = run().finally(() => reads--);
    return new Promise((answer) => timer(answer, 0)).then(() => settled);
  };
  const fetched = window.fetch.bind(window);
  window.fetch = ((input: RequestInfo | URL, init?: RequestInit) => held(() => fetched(input, init))) as typeof fetch;
  for (const kind of [Response, Request, Blob] as unknown as { prototype: Record<string, unknown> }[])
    for (const name of ["arrayBuffer", "blob", "bytes", "formData", "json", "text"]) {
      const read = kind.prototype[name];
      if (typeof read !== "function") continue;
      kind.prototype[name] = function (this: unknown) {
        return held(() => read.call(this) as Promise<unknown>);
      };
    }
}

/**
 * `ms` of `page`'s time: moved on a held clock, waited out on a free one (the film's own, a page with none). A held clock moves
 * to its next timer, a frame at most, and before the first move and after each the page is let `settle` on real time, as no
 * move takes what the browser does along: the app boots, and an act lands, on real time before the first move, and
 * Playwright's clock lets the event loop run between the timers it fires, so a request a timer's render sent would land
 * before the next timer or after it as the machine's load has it. So what the page's boot, an act, a timer or the network
 * brings lands before the time that follows it, and the page's timers find the same page on any machine.
 */
export async function step(page: Page, ms = STEP_MS): Promise<void> {
  if (!held.has(page)) return void (await new Promise((done) => setTimeout(done, ms)));
  for (let left = ms, next = await settle(page); left > 0; next = await settle(page)) {
    const by = Math.min(left, FRAME_MS, Math.max(1, next));
    await page.clock.runFor(by);
    left -= by;
  }
}

/**
 * Every request the page sent has answered, every read, chunk and stylesheet it began has landed (`heldDocument`), and the browser
 * has drawn a frame since; then the ms to the page's next timer.
 */
async function settle(page: Page): Promise<number> {
  const flying = held.get(page)!;
  return bounded("the step's requests", (async () => {
    for (;;) {
      while (flying.size) await new Promise((done) => setTimeout(done, 5));
      const next = await page.evaluate(async () => {
        const { builtins, controller } = (window as unknown as Clock).__pwClock;
        // A frame, then a task posted after what is queued: React's scheduler posts its work as such a message.
        const posted = () =>
          new Promise((done) => {
            const { port1, port2 } = new MessageChannel();
            port1.onmessage = done;
            port2.postMessage(null);
          });
        do await new Promise((done) => builtins.requestAnimationFrame(done)).then(posted);
        while ((window as unknown as Clock).__pending);
        return (controller._firstTimer()?.callAt ?? Infinity) - controller._now.ticks;
      });
      if (!flying.size) return next;
    }
  })(), HANG_MS).catch((e) => {
    throw new Error(`${why(e)}: ${[...flying].map((one) => one.url()).join(" ")}`);
  });
}

/** `met`, asked as the page stands and after each step of its time; refused as `what` after `STEPS`. */
export async function until(page: Page, what: string, met: () => Promise<boolean>): Promise<void> {
  for (let n = 0; !(await met()); n++) {
    if (n === STEPS) throw new Error(`${what} after ${HANG_MS} ms of the page's time`);
    await step(page);
  }
}

/** `locator` matches, waited for on the page's time. */
const there = async (page: Page, locator: Locator): Promise<Locator> => {
  await until(page, `no ${locator}`, async () => (await locator.count()) > 0);
  return locator;
};

/** `at`'s page point once what it names is drawn (a selector's element shown, a price axis's ticks), waited for on the page's time. */
async function pointAt(page: Page, at: Target): Promise<[number, number]> {
  if (typeof at === "string") await until(page, `no ${at} shown`, () => page.locator(at).first().isVisible());
  else if (!Array.isArray(at)) await there(page, page.locator(PRICE_AXIS).first().locator(".tk").nth(1));
  return pointOf(page, at);
}

/** The fonts in and two of the page's frames run. */
export async function drawn(page: Page, at: Page | Frame = page): Promise<void> {
  await at.evaluate(() => document.fonts.ready.then(() => {}));
  await step(page, 2 * FRAME_MS);
}

/**
 * One row per `[data-eid]` element of `at` (`eidrows.ts` `readRows`), settled: the fonts in, then the same rows three times,
 * two of the page's frames before each and `gap` ms of real time between, which is the browser's to settle in (a late layout, a
 * style still gliding on the compositor).
 */
export async function settledRows(page: Page, at: Page | Frame, o: { root: string | null; tries: number; gap: number; props?: boolean }): Promise<string[][]> {
  await at.evaluate(() => void delete (window as unknown as { __rows?: string }).__rows);
  for (let i = 0, agreed = 0; i <= o.tries; i++) {
    if (i) await new Promise((done) => setTimeout(done, o.gap));
    await drawn(page, at);
    // Three equal reads: a page whose frames stall under load (a menu's check still gliding) agrees twice only by standing still.
    agreed = (await at.evaluate(readRows, { root: o.root, props: o.props })) ? agreed + 1 : 0;
    if (agreed === 2) return at.evaluate(() => JSON.parse((window as unknown as { __rows: string }).__rows) as string[][]);
  }
  throw new Error(`no three dumps ${o.gap} ms apart agreed in ${o.tries} tries`);
}

export const why = (e: unknown) => String(e instanceof Error ? e.message : e).replace(/\x1b\[[0-9;]*m/g, "").trim();

/**
 * `scene` played on a fresh page of `browser` at `base`, its randoms seeded and its clock held from its `now`, as `reach.ts`
 * and `still.ts` load it. `media` sets the page's preferences (default: motion reduced, as the eid dump's: `play` waits for
 * the page to stop changing, which a running animation never lets it). `settle` finishes the animations and lets the fonts
 * and two frames land (`drawn`); without it the page is returned the moment `play` does. `errors` are what the page raised on the way,
 * and what `play` could not do, the page then read as it stands; the page keeps collecting them.
 */
export async function openScene(
  browser: Browser,
  base: string,
  scene: Scene,
  o: { scale: number; device?: BrowserContextOptions; gl?: boolean; media?: (page: Page) => Promise<unknown>; settle: boolean },
): Promise<{ page: Page; errors: string[] }> {
  const page = await bounded("newPage", browser.newPage({ ...o.device, ...screenOf(scene), deviceScaleFactor: o.scale, timezoneId: "America/Los_Angeles" }), HANG_MS);
  page.setDefaultTimeout(HANG_MS);
  const errors: string[] = [];
  page.on("console", (m) => m.type() === "error" && errors.push(`console.error ${m.text()}`));
  page.on("pageerror", (e) => errors.push(`pageerror ${String(e.message).split("\n")[0]}`));
  try {
    await bounded("setup", (async () => {
      await (o.media ?? ((one: Page) => one.emulateMedia({ reducedMotion: "reduce" })))(page);
      await holdClock(page, scene.now ?? NOW);
      await page.addInitScript(pinHost);
      // A recorded chat (`scene.recorded`) is a file the dev server serves from `mock/app/frames/`; the build has none of them.
      // Routed only where a scene has one: with any route on, a page holding the link sheet's frame never reports the network idle
      // (playwright-core 1.65.1), which is why no wait here is on that.
      if (scene.recorded) await page.route("**/app/frames/*.jsonl", (route) => route.fulfill({ contentType: "text/plain", body: readFileSync(fileURLToPath(new URL(`./frames/${new URL(route.request().url()).pathname.split("/").pop()}`, import.meta.url)), "utf8") }));
    })(), HANG_MS);
    // A phone scene's page is on the arm's host (`main.ts` sends `localhost` there) and the offline one's on its own page: the page's load comes before such a redirect, so the offline one is waited for by its URL.
    await page.goto(`${scene.phone ? base.replace("//localhost", "//taji.localhost") : base}?scene=${scene.id}${o.gl ? "&gl=1" : ""}`, { waitUntil: "load", timeout: HANG_MS });
    if (scene.phone?.offline) await page.waitForURL("**/offline.html");
    await loaded(page);
    await bounded("play", play(page, scene, { states: true }).catch((e) => errors.push(`play ${why(e)}`)), PLAY_MS);
    if (o.settle)
      await bounded("settle", (async () => {
        await page.evaluate(calmAnimations);
        await drawn(page);
      })(), HANG_MS);
    return { page, errors };
  } catch (e) {
    await bounded("close", page.close(), HANG_MS).catch((closing) => {
      throw new Error(`${why(e)}; ${why(closing)}`);
    });
    throw e;
  }
}

/** The scene's screen: its size, and a touch screen's `hasTouch` and `isMobile` (`(pointer: coarse)` on, `(hover: hover)` off). */
export const screenOf = (scene: Scene) => ({
  viewport: { width: scene.width ?? 1280, height: scene.height ?? 832 },
  ...(scene.touch && { hasTouch: true, isMobile: true }),
});

/**
 * `scene`'s steps on `page`, loaded at `?scene=`, then the pointer parked on the viewport's foot (a held drag keeps its
 * button). `states`: the hovered state of a scene with a `hover` and no `press`, and a `move`, after the rest.
 */
export async function play(page: Page, scene: Scene, o: { states?: boolean } = {}): Promise<void> {
  // Each step acts on charts that have answered: a panel beside one follows its symbol only then (Details names the list's
  // first row before), a hover lands on rows the legend has laid out, and a click at a fixed point hits what is drawn.
  await plotted(page, scene);
  await quiet(page);
  // The page's last frame ages past the scene's silence; the link's once-a-second read says so (`Frame.tsx` `data-stale`) before the steps.
  if (scene.silent) {
    // The link's first frame is heard before the silence: an empty page not yet booted is plotted and quiet, and a frame heard after it has not aged.
    await there(page, page.locator(".frame:not([data-stale])"));
    await step(page, scene.silent * 1000);
    await there(page, page.locator(".frame[data-stale]"));
  }
  if (scene.tab) {
    // Exactly named, else the first holding the name.
    const pick = (exact: boolean) => page.getByRole("tab", { name: scene.tab, exact });
    const tab = (await pick(true).count()) > 0 ? pick(true).first() : pick(false).first();
    if ((await (await there(page, tab)).getAttribute("aria-selected")) !== "true") await tab.click();
  }
  // A double-click opens what the presses then act in (an indicator's settings, then its tab).
  if (scene.dblclick) await (await there(page, page.locator(scene.dblclick).first())).dblclick();
  // The pointer rests first: the axis + is there only while it does, and a press on what shows only under it.
  const hoverAfterKey = scene.key && !scene.press?.length;
  if (scene.hover && !hoverAfterKey) await (await there(page, page.locator(scene.hover).first())).hover({ force: true });
  if (scene.type) await (await there(page, page.locator(scene.type.selector).first())).fill(scene.type.text);
  for (const name of scene.press ?? []) {
    // What is open wins: a menu's or a list's item (a pane's own "Ladder" button is not the menu's item), then
    // the page, then the link sheet's frame (`kernel.ts` `sheetFrame`). Named exactly, else a word holding it (a menu item's name holds its description; the axis +'s price is
    // a button's). Of several, the first in the document (a Select's trigger, not the swatch beside it).
    const roles = ["menuitem", "menuitemradio", "menuitemcheckbox", "option", "gridcell", "radio", "button", "link", "tab", "combobox", "switch"] as const;
    const pick = async (scope: Page | Locator | FrameLocator, exact: boolean) => {
      // An `inert` surface (the hidden composer's input, the hidden dock) cannot be pressed: it is no match.
      const any = roles.map((role) => scope.getByRole(role, { name, exact })).reduce((all, one) => all.or(one)).and(scope.locator(":not([inert]):not([inert] *)"));
      if ((await any.count()) > 0) return any.first();
      // A Select's trigger names no field of its own: it is found by the value it shows.
      const shown = scope.getByRole("combobox").filter({ hasText: name });
      return !exact && (await shown.count()) > 0 ? shown.first() : null;
    };
    const open = page.locator('[role="menu"]:visible, [role="listbox"]:visible');
    const sheet = page.frameLocator("iframe.mock-sheet");
    const anywhere = async (exact: boolean) => (await pick(page, exact)) ?? (await pick(sheet, exact));
    // The target exists, named in full or in part, in the page or the sheet (a menu is the page's).
    await somewhere(page, (scope) => roles.map((role) => scope.getByRole(role, { name })).reduce((all, one) => all.or(one)).or(scope.getByRole("combobox").filter({ hasText: name })));
    const found = ((await open.count()) > 0 ? await pick(open, true) : await anywhere(true)) ?? (await anywhere(false));
    const target = (found ?? page.getByRole("button", { name })).first();
    // Only a menu or a list opens as `open` says; a dialog's trigger (`aria-haspopup="dialog"`) opens something else.
    const opens = ["true", "menu", "listbox"].includes((await target.getAttribute("aria-haspopup")) ?? "");
    const box = await target.boundingBox();
    await target.click();
    // A trigger's menu is open before the next press looks for its item: until then a button of that name elsewhere answers.
    if (opens) await until(page, `no menu on ${name}`, () => open.first().isVisible());
    // The menu opened under the pointer: its item there takes the hover (and the highlight) on a move, which the browser
    // makes on its own at a time it chooses, so the pointer says it itself.
    if (opens && box) await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    // What the press opened settles (a dialog takes its focus, a menu its items) before the next press acts in it.
    await loaded(page);
    await quiet(page);
  }
  // What a press opened scrolls: a run's figure is there only once its row is pressed.
  if (scene.scroll) await (await there(page, page.locator(scene.scroll.selector).first())).evaluate((el, { left, top }) => el.scrollTo({ left, top }), scene.scroll);
  if (scene.move) await page.mouse.move(...scene.move);
  // A tab's or press's reads answer before a click lands on what they draw.
  if ((scene.tab || scene.press) && scene.click) {
    await loaded(page);
    await quiet(page);
  }
  if (scene.click) await page.mouse.click(...(await pointAt(page, scene.click.at)), { button: scene.click.button ?? "left" });
  if (scene.enter) {
    await (await pageOrSheet(page, (scope) => scope.locator(scene.enter!.selector))).fill(scene.enter.text);
    if (scene.enter.key) await page.keyboard.press(scene.enter.key);
  }
  // In order: a menu's item, then a drag on what it opened. A `<summary>` has no button role, so `Details` is found by its text.
  for (const name of scene.after ?? [])
    await (
      await pageOrSheet(page, (scope) => scope.getByRole("button", { name, exact: true }).or(scope.getByRole("menuitem", { name })).or(scope.locator("summary").getByText(name, { exact: true })))
    ).click();
  let held: [number, number] | null = null;
  if (scene.drag) {
    const [from, by] = scene.drag;
    const [x0, y0] = await pointAt(page, from);
    const [x1, y1] = !Array.isArray(by) ? await pointAt(page, by) : typeof from === "string" ? [x0 + by[0], y0 + by[1]] : by;
    if (!scene.drop) held = [x1, y1];
    await page.mouse.move(x0, y0);
    await page.mouse.down();
    await page.mouse.move(x1, y1, { steps: 8 });
    if (scene.drop) await page.mouse.up();
  }
  // A pointer that rests over a view the drag moved leaves its synced crosshairs painted for the view before the other
  // charts followed it; once they have, a move to where it already is repaints them for the view as it stands.
  if (scene.drag) {
    await loaded(page);
    await quiet(page);
  }
  if (held) await page.mouse.move(...held);
  for (const key of [scene.key ?? []].flat()) {
    await page.keyboard.press(key);
    await loaded(page);
    await quiet(page);
  }
  if (scene.hover && hoverAfterKey) await (await there(page, page.locator(scene.hover).first())).hover({ force: true });
  // Nothing hovered: the pointer rests on the viewport's empty foot; a held press (a drag never dropped) stays on its
  // button, so a row reads the pressed state under the pointer.
  if (!(scene.drag && !scene.drop)) await page.mouse.move(0, page.viewportSize()!.height - 1);
  if (o.states && scene.hover && !scene.press) await (await there(page, page.locator(scene.hover).first())).hover();
  if (o.states && scene.move) await page.mouse.move(...scene.move, { steps: 4 });
  // What the steps asked of the kernel has answered and drawn: every image in, every chart answered, the page still.
  await loaded(page);
  await plotted(page, scene);
  await quiet(page);
}

/**
 * The document and every image it will fetch have loaded. Not the network's idle: playwright-core 1.65.1 waits on it for every
 * child frame, and a layer's sandboxed frame (`/plugin/<id>/layer/<name>`) at times never reports one, with no request in
 * flight. A lazy image off the viewport is not fetched at all in WebKit (Chrome fetches it from further out), so it is not
 * waited for.
 */
export const loaded = (page: Page) =>
  page
    .waitForFunction(
      () => {
        // In the viewport and in every scroller or clip around it: a lazy image a list's overflow hides is never fetched.
        const seen = (img: HTMLImageElement) => {
          const box = img.getBoundingClientRect();
          let [top, bottom, left, right] = [Math.max(box.top, 0), Math.min(box.bottom, innerHeight), Math.max(box.left, 0), Math.min(box.right, innerWidth)];
          for (let up = img.parentElement; up; up = up.parentElement) {
            const { overflowX, overflowY } = getComputedStyle(up);
            if (overflowX === "visible" && overflowY === "visible") continue;
            const clip = up.getBoundingClientRect();
            [top, bottom, left, right] = [Math.max(top, clip.top), Math.min(bottom, clip.bottom), Math.max(left, clip.left), Math.min(right, clip.right)];
          }
          return box.width > 0 && bottom > top && right > left;
        };
        return document.readyState === "complete" && [...document.images].every((img) => img.complete || (img.loading === "lazy" && !seen(img)));
      },
      undefined,
      { timeout: HANG_MS },
    )
    .then(() => {});

/** `find` matches in the page or in the link sheet's frame (a frame's locators cannot join the page's in one `or`); the failure names the page's. */
async function somewhere(page: Page, find: (scope: Page | FrameLocator) => Locator): Promise<void> {
  const scopes = [page, page.frameLocator("iframe.mock-sheet")].map((scope) => find(scope));
  await until(page, `no ${scopes[0]}`, async () => (await Promise.all(scopes.map((one) => one.count()))).some((n) => n > 0));
}

/** What `find` matches first in the page, else in the link sheet's frame (`kernel.ts` `sheetFrame`), waited for as a press is. */
async function pageOrSheet(page: Page, find: (scope: Page | FrameLocator) => Locator): Promise<Locator> {
  const sheet = page.frameLocator("iframe.mock-sheet");
  await somewhere(page, find);
  return (await find(page).count()) > 0 ? find(page).first() : find(sheet).first();
}

/** The scene holds its desk's layout read for good (`stall: Infinity`): the bare pane is its settled frame. */
const layoutHeld = (scene: Scene) =>
  Object.keys(scene.tree).some((at) => /^desk\/[^/]+\/layout$/.test(at) && stallOf(scene.stall, at) === Infinity);

/**
 * Every chart pane has answered: its canvas has picked a backend, its load is over, and a pane that drew bars shows its
 * price ticks. A chart that answers with no bars (stalled, refused) is as settled as one that draws; refused by name after the hang guard.
 */
const plotted = (page: Page, scene: Scene) =>
  until(page, "a chart had not answered", () =>
    page.evaluate(
      (desk) => {
        // On the desk, the layout answers a beat after the load (a bare `.pane` stands in until it does), unless the scene holds it for good.
        if (desk && document.querySelector(".pane:not([data-kind])")) return false;
        return [...document.querySelectorAll('.pane[data-kind="chart"]')].every((pane) => {
          const canvas = pane.querySelector<HTMLElement>("canvas[data-bars]");
          if (!canvas) return true;
          if (canvas.dataset.backend === "…" || pane.querySelector<HTMLElement>("[data-loading]")?.dataset.loading !== "false") return false;
          return Number(canvas.dataset.bars) === 0 || pane.getBoundingClientRect().height === 0 || !!pane.querySelector(".axis-p .tk");
        });
      },
      scene.url.includes("view=desk") && !layoutHeld(scene),
    ),
  );

/** The document stood unchanged through one step of the page's time (a mutation of any node or attribute is a change); refused by name after `STEPS`. */
export async function quiet(page: Page): Promise<void> {
  // Whether the document changed since this was last asked; the observer is the document's, so a new document starts its own.
  const changed = () =>
    page.evaluate(() => {
      const w = window as unknown as { __changed?: boolean };
      if (w.__changed === undefined) new MutationObserver(() => (w.__changed = true)).observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
      const was = w.__changed === true;
      w.__changed = false;
      return was;
    });
  await changed();
  for (let n = 0; n < STEPS; n++) {
    await step(page);
    if (!(await changed())) return;
  }
  throw new Error(`the page kept changing for ${HANG_MS} ms`);
}

if (import.meta.main) {
  const { chromium } = await import("playwright-core");
  const { serveProd } = await import("./prod");
  const scene = SCENES.find((one) => one.id === process.argv[2]);
  if (!scene) throw new Error(`no scene "${process.argv[2]}"`);
  const app = await serveProd();
  const browser = await chromium.launch({ channel: "chrome", headless: false });
  const page = await browser.newPage(screenOf(scene));
  page.setDefaultTimeout(HANG_MS);
  await holdClock(page, scene.now ?? NOW);
  await page.goto(`${app.base}?scene=${scene.id}`, { waitUntil: "load", timeout: HANG_MS });
  await loaded(page);
  await play(page, scene, { states: true });
  console.log(`${scene.id} played; close the window to end`);
  await new Promise((done) => browser.on("disconnected", done));
  await app.close();
}
