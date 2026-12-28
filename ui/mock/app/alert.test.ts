// The alert window laid out in headless Chrome over the prod mock, on a phone: what a DOM test cannot see, the widths its fields and lists take.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { chromium, type Browser, type Page } from "playwright-core";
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

/** The phones it is walked on: a small Android, an iPhone SE, an iPhone 14 whole; each less than its browser's bars leave. */
const PHONES = [[360, 640], [375, 667], [390, 844]] as const;

/** What of the window and its lists stands past the screen or its own pane's sides, the window nearer the page's top or foot than 8,
 *  each button a finger at its middle misses, and the last field its middle does not scroll to. */
const astray = (page: Page): Promise<string[]> =>
  page.evaluate(() => {
    const said: string[] = [];
    const name = (one: Element) => one.closest("[data-eid]")?.getAttribute("data-eid") + " " + one.className;
    const panes = [...document.querySelectorAll<HTMLElement>(".sheet.al, .al-menu, .al-cal, .al-custom")];
    for (const pane of panes) {
      const own = pane.getBoundingClientRect();
      const room = pane.matches(".sheet") ? 8 : 0;
      if (own.left < 0 || own.right > innerWidth || own.top < room || own.bottom > innerHeight - room) said.push(`${name(pane)}: ${own.left}..${own.right} by ${own.top}..${own.bottom}`);
      for (const one of pane.querySelectorAll<HTMLElement>("*:not(.glass, .glass *)")) {
        const box = one.getBoundingClientRect();
        if (box.width && (box.left < own.left - 0.5 || box.right > own.right + 0.5)) said.push(`${name(one)}: ${box.left}..${box.right} in ${own.left}..${own.right}`);
      }
    }
    const last = panes.at(-1)!;
    const missed = (one: Element) => {
      const { left, right, top, bottom } = one.getBoundingClientRect();
      return !one.contains(document.elementFromPoint((left + right) / 2, (top + bottom) / 2));
    };
    for (const one of last.querySelectorAll<HTMLElement>(".sh-btn, .dlg-x")) if (missed(one)) said.push(`${name(one)}: out of reach`);
    const middle = last.querySelector<HTMLElement>(".al-body, .al-ask");
    if (!middle) return said;
    const was = middle.scrollTop;
    middle.scrollTop = middle.scrollHeight;
    const field = [...middle.querySelectorAll("button, input, textarea")].at(-1);
    if (field && missed(field)) said.push(`${name(field)}: not scrolled to`);
    if (middle.scrollHeight - middle.scrollTop - middle.clientHeight > 1) said.push(`${name(middle)}: does not scroll to its end`);
    middle.scrollTop = was;
    return said;
  });

/** `scene` opened, and what walks it: `look` at a view on each phone, `tap` an element by its eid (its row of these words), `key` a chord. */
async function walked(id: string, walk: (acts: { look: (view: string) => Promise<void>; tap: (eid: string, words?: string) => Promise<void>; key: (chord: string) => Promise<void>; page: Page }) => Promise<void>) {
  const { page, errors } = await openScene(browser, served.base, SCENES.find((one) => one.id === id)!, { scale: 1, settle: false });
  const look = async (view: string) => {
    for (const [width, height] of PHONES) {
      await page.setViewportSize({ width, height });
      await step(page);
      expect({ view, width, height, astray: await astray(page) }).toEqual({ view, width, height, astray: [] });
    }
  };
  const tap = async (eid: string, words?: string) => {
    const at = page.locator(`[data-eid="${eid}"]`);
    await (words ? at.getByText(words, { exact: true }) : at).click();
    await step(page);
  };
  const key = async (chord: string) => {
    await page.keyboard.press(chord);
    await step(page);
  };
  try {
    expect(errors).toEqual([]);
    await walk({ look, tap, key, page });
    expect(errors).toEqual([]);
  } finally {
    await page.close();
  }
}

beforeAll(async () => {
  // Chrome quits with its last page.
  await browser.newPage();
});

// The window was 480 wide whatever the screen, and as high as its rows whatever the page, so on a phone Create and Apply stood past its edges.
test("every view of the alert window stands whole on a phone, its buttons in reach, and Create makes the alert", () =>
  walked("phone-alert-main", async ({ look, tap, key, page }) => {
    await look("main");
    await tap("alert.condition");
    await look("conditions");
    await tap("alert.conditions", "Entering Channel");
    await tap("alert.add");
    await look("a channel and a second condition");
    await tap("alert.condition");
    await tap("alert.conditions", "Moving Up %");
    await look("a move");
    await tap("alert.trigger");
    await look("trigger");
    await key("Escape");
    await tap("alert.expiration");
    await look("expiry");
    await tap("alert.expirations", "Custom date");
    await look("a date");
    await key("Escape");
    await tap("alert.message");
    await look("message");
    await tap("alert.apply");
    await tap("alert.notify");
    await tap("alert.notify.agent");
    await look("notifications");
    await tap("alert.notify.schedule");
    await look("schedule");
    await tap("alert.notify.schedules", "Custom schedule");
    await look("a schedule");
    await tap("alert.notify.set");
    await tap("alert.apply");
    await look("main again");
    await tap("alert.ok");
    await page.locator(".sheet.al").waitFor({ state: "detached" });
  }), 120_000);

test("an alert whose message is 600 characters is edited and removed on a phone, Save and Remove in reach", () =>
  walked("phone-alert-edit", async ({ look, tap, page }) => {
    await look("edit");
    await tap("alert.message");
    await look("message");
    await tap("alert.apply");
    await tap("alert.bin");
    await look("delete");
    await tap("alert.delete.ok");
    await page.locator(".sheet.al").waitFor({ state: "detached" });
  }), 60_000);
