// A scene played on a page, in the order the `Scene` doc fixes: tab, dblclick, hover, type, press, scroll, move, click, enter
// (and its key), after, drag (and drop), key; a scene with a key and no press hovers after it, on what the key opened. Shared with the eid dump; run as main, it opens
// headed Chrome on the production build, plays a scene and leaves the page open for the eye.
//
//   bun run mock/app/play.ts <scene>
import type { FrameLocator, Locator, Page } from "playwright-core";
import { stallOf } from "./kernel";
import { NOW, pointOf, SCENES, type Scene } from "./scenes";

/**
 * `scene`'s steps on `page`, loaded at `?scene=`, then the pointer parked on the viewport's foot (a held drag keeps its
 * button). `states`: the hovered state of a scene with a `hover` and no `press`, and a `move`, after the rest.
 */
export async function play(page: Page, scene: Scene, o: { states?: boolean } = {}): Promise<void> {
  // Each step acts on charts that have answered: a panel beside one follows its symbol only then (Details names the list's
  // first row before), a hover lands on rows the legend has laid out, and a click at a fixed point hits what is drawn.
  await plotted(page, scene);
  await quiet(page);
  // The page's last frame ages past the scene's silence; the link's once-a-second read says so before the steps.
  if (scene.silent) {
    await page.clock.setFixedTime(new Date(((scene.now ?? NOW) + scene.silent) * 1000));
    await page.waitForTimeout(1100);
  }
  if (scene.tab) {
    // Exactly named, else the first holding the name.
    const pick = (exact: boolean) => page.getByRole("tab", { name: scene.tab, exact });
    const tab = (await pick(true).count()) > 0 ? pick(true).first() : pick(false).first();
    if ((await tab.getAttribute("aria-selected")) !== "true") await tab.click();
  }
  // A double-click opens what the presses then act in (an indicator's settings, then its tab).
  if (scene.dblclick) await page.locator(scene.dblclick).first().dblclick();
  // The pointer rests first: the axis + is there only while it does, and a press on what shows only under it.
  const hoverAfterKey = scene.key && !scene.press?.length;
  if (scene.hover && !hoverAfterKey) await page.locator(scene.hover).first().hover({ force: true });
  if (scene.type) await page.locator(scene.type.selector).first().fill(scene.type.text);
  for (const name of scene.press ?? []) {
    // What is open wins: a menu's or a list's item (a pane's own "Ladder" button is not the menu's item), for 10 s, then
    // the page, then the link sheet's frame (`kernel.ts` `sheetFrame`). Named exactly, else a word holding it (a menu item's name holds its description; the axis +'s price is
    // a button's). Of several, the first in the document (a Select's trigger, not the swatch beside it).
    const roles = ["menuitem", "menuitemradio", "menuitemcheckbox", "option", "radio", "button", "link", "tab", "combobox", "switch"] as const;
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
    const deadline = Date.now() + 10_000;
    let found = null;
    while (!found && Date.now() < deadline) {
      found = (await open.count()) > 0 ? await pick(open, true) : await anywhere(true);
      if (!found) await page.waitForTimeout(100);
    }
    found ??= (await anywhere(true)) ?? (await anywhere(false));
    const target = (found ?? page.getByRole("button", { name })).first();
    // A found control is no stale name: acting on it waits as the page's settling does, not a caller's short default
    // (reach's 5 s), which a loaded runner's click on a present button outlasted.
    const act = found ? { timeout: 15_000 } : {};
    const opens = (await target.getAttribute("aria-haspopup", act)) !== null;
    const box = await target.boundingBox(act);
    await target.click(act);
    // A trigger's menu is open before the next press looks for its item: until then a button of that name elsewhere answers.
    if (opens) await open.first().waitFor({ timeout: 5000 }).catch(() => {});
    // The menu opened under the pointer: its item there takes the hover (and the highlight) on a move, which the browser
    // makes on its own at a time it chooses, so the pointer says it itself.
    if (opens && box) await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  }
  // What a press opened scrolls: a run's figure is there only once its row is pressed.
  if (scene.scroll) await page.locator(scene.scroll.selector).first().evaluate((el, left) => el.scrollTo({ left }), scene.scroll.left);
  if (scene.move) await page.mouse.move(...scene.move);
  // A tab's or press's reads answer before a click lands on what they draw.
  if ((scene.tab || scene.press) && scene.click) await page.waitForTimeout(300);
  if (scene.click) await page.mouse.click(...(await pointOf(page, scene.click.at)), { button: scene.click.button ?? "left" });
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
    const [x0, y0] = await pointOf(page, from);
    const [x1, y1] = !Array.isArray(by) ? await pointOf(page, by) : typeof from === "string" ? [x0 + by[0], y0 + by[1]] : by;
    if (!scene.drop) held = [x1, y1];
    await page.mouse.move(x0, y0);
    await page.mouse.down();
    await page.mouse.move(x1, y1, { steps: 8 });
    if (scene.drop) await page.mouse.up();
  }
  await page.waitForTimeout(500);
  // A pointer that rests over a view the drag moved leaves its synced crosshairs painted for the view before the other
  // charts followed it; once they have, a move to where it already is repaints them for the view as it stands.
  if (held) {
    await loaded(page);
    await quiet(page);
    await page.mouse.move(...held);
  }
  for (const key of [scene.key ?? []].flat()) await page.keyboard.press(key).then(() => page.waitForTimeout(80));
  if (scene.hover && hoverAfterKey) await page.locator(scene.hover).first().hover({ force: true });
  // Nothing hovered: the pointer rests on the viewport's empty foot; a held press (a drag never dropped) stays on its
  // button, so a row reads the pressed state under the pointer.
  if (!(scene.drag && !scene.drop)) await page.mouse.move(0, page.viewportSize()!.height - 1);
  if (o.states && scene.hover && !scene.press) await page.locator(scene.hover).first().hover();
  if (o.states && scene.move) await page.mouse.move(...scene.move, { steps: 4 });
  // What the steps asked of the kernel has answered and drawn: every image in, every chart answered, the page still.
  await loaded(page);
  await plotted(page, scene);
  await quiet(page);
  await page.waitForTimeout(1500);
}

/**
 * The document and every image it will fetch have loaded. Not `networkidle`: playwright-core 1.65.1 waits on it for every
 * child frame, and a layer's sandboxed frame (`/plugin/<id>/layer/<name>`) at times never reports one, with no request in
 * flight. A lazy image off the viewport is not fetched at all in WebKit (Chrome fetches it from further out), so it is not
 * waited for.
 */
const loaded = (page: Page) =>
  page
    .waitForFunction(
      () => {
        const seen = (img: HTMLImageElement) => {
          const box = img.getBoundingClientRect();
          return box.width > 0 && box.bottom > 0 && box.right > 0 && box.top < innerHeight && box.left < innerWidth;
        };
        return document.readyState === "complete" && [...document.images].every((img) => img.complete || (img.loading === "lazy" && !seen(img)));
      },
      undefined,
      { timeout: 15_000 },
    )
    .then(() => {});

/** What `find` matches first in the page, else in the link sheet's frame (`kernel.ts` `sheetFrame`), waited for as a press is. */
async function pageOrSheet(page: Page, find: (scope: Page | FrameLocator) => Locator): Promise<Locator> {
  const sheet = page.frameLocator("iframe.mock-sheet");
  const deadline = Date.now() + 10_000;
  while (Date.now() < deadline) {
    for (const scope of [page, sheet]) {
      const one = find(scope);
      if ((await one.count()) > 0) return one.first();
    }
    await page.waitForTimeout(100);
  }
  return find(page).first();
}

/** The scene holds its desk's layout read for good (`stall: Infinity`): the bare pane is its settled frame. */
const layoutHeld = (scene: Scene) =>
  Object.keys(scene.tree).some((at) => /^desk\/[^/]+\/layout$/.test(at) && stallOf(scene.stall, at) === Infinity);

/**
 * Every chart pane has answered: its canvas has picked a backend, its load is over, and a pane that drew bars shows its
 * price ticks. A chart that answers with no bars (stalled, refused) is as settled as one that draws; refused by name after 15 s.
 */
const plotted = (page: Page, scene: Scene) =>
  page
    .waitForFunction(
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
      { timeout: 15_000 },
    )
    .then(() => {});

/** The document has stopped changing for 600 ms (a mutation of any node or attribute restarts the count); refused by name after 15 s. */
export const quiet = (page: Page) =>
  page
    .evaluate(
      ({ gap, limit }) =>
        new Promise<void>((done, fail) => {
          let timer = setTimeout(finish, gap);
          const watch = new MutationObserver(() => {
            clearTimeout(timer);
            timer = setTimeout(finish, gap);
          });
          watch.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
          const giveUp = setTimeout(() => (watch.disconnect(), clearTimeout(timer), fail(new Error(`the page kept changing for ${limit} ms`))), limit);
          function finish() {
            watch.disconnect();
            clearTimeout(giveUp);
            done();
          }
        }),
      { gap: 600, limit: 15_000 },
    );

if (import.meta.main) {
  const { chromium } = await import("playwright-core");
  const { serveProd } = await import("./prod");
  const scene = SCENES.find((one) => one.id === process.argv[2]);
  if (!scene) throw new Error(`no scene "${process.argv[2]}"`);
  const app = await serveProd();
  const browser = await chromium.launch({ channel: "chrome", headless: false });
  const page = await browser.newPage({ viewport: { width: scene.width ?? 1280, height: scene.height ?? 832 } });
  await page.clock.setFixedTime(new Date((scene.now ?? NOW) * 1000));
  await page.goto(`${app.base}?scene=${scene.id}`, { waitUntil: "networkidle" });
  await play(page, scene, { states: true });
  console.log(`${scene.id} played; close the window to end`);
  await new Promise((done) => browser.on("disconnected", done));
  await app.close();
}
