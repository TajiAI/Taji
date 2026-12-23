// The kit's sheets in headless Chrome: what a DOM test cannot see, a row wider than its card and which rule a control takes.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { chromium, type Browser } from "playwright-core";
import { renderToStaticMarkup } from "react-dom/server";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
const { Act } = await import("@taji/plugin");
const { Dropdown, LevelTable, NumberInput, Slider } = await import("@taji/plugin/kit");

const PACKAGES = join(import.meta.dir, "../../../packages");
const sheets = (...files: string[]) => files.map((file) => readFileSync(join(PACKAGES, file), "utf8")).join("\n");

let browser: Browser;
beforeAll(async () => {
  browser = await chromium.launch({ channel: "chrome", headless: true });
});
afterAll(() => browser?.close());

/** Each row at `width` px: whether every cell is inside it, and whether the distance is under the price. */
async function laid(width: number) {
  const rows = [
    { label: "52-week high", tone: "up" as const, price: 26_300.25 },
    { label: "Gamma flip and prior day's settlement", tone: "accent" as const, price: 26_100.5 },
    { label: "Put wall", tone: "down" as const, price: 9_183.75 },
  ];
  const css = sheets("kit/tokens.css", "kit/base.css", "kit/ui/said.css", "plugin/kit/view/levels.css");
  const page = await browser.newPage();
  try {
    await page.setContent(`<style>${css}</style><div id="box" style="width:${width}px">${renderToStaticMarkup(<LevelTable last={26_222.25} item="future:NQZ26" rows={rows} />)}</div>`);
    return await page.evaluate(() => {
      const box = document.getElementById("box")!.getBoundingClientRect();
      return [...document.querySelectorAll("tbody tr")].map((tr) => {
        const [label, distance, price] = [...tr.children].map((cell) => {
          const text = document.createRange();
          text.selectNodeContents(cell);
          return text.getBoundingClientRect();
        });
        return { inside: [label!, distance!, price!].every((one) => one.left >= box.left && one.right <= box.right), under: distance!.top >= price!.bottom, clear: label!.right <= Math.min(distance!.left, price!.left) || label!.bottom <= distance!.top };
      });
    });
  } finally {
    await page.close();
  }
}

test("a level's row never runs past its container: the distance is beside the price where both fit, and under it where they do not", async () => {
  for (const width of [160, 213, 245]) expect([width, await laid(width)]).toEqual([width, Array(3).fill({ inside: true, under: true, clear: true })]);
  for (const width of [360, 760]) expect([width, await laid(width)]).toEqual([width, Array(3).fill({ inside: true, under: false, clear: true })]);
}, 60_000);

/** Each native control of `body` as drawn under a frame's sheets, with the rules `frame/kit.css` adds to the kit's or without. */
async function looks(body: string, added = true) {
  const frame = readFileSync(join(import.meta.dir, "../../src/frame/kit.css"), "utf8").replace(/@import[^;]*;/g, "");
  const page = await browser.newPage();
  try {
    await page.setContent(`<style>${sheets("kit/tokens.css", "kit/base.css", "kit/ui/view/view.css")}${added ? frame : "#root{display:flex;flex-direction:column}"}</style><style>.mine{background:rgb(1, 2, 3)}</style><div id="root">${body}</div>`);
    return await page.evaluate(() =>
      [...document.querySelectorAll("#root :is(select, textarea, input, button)")].map((one) => {
        const { colorScheme, accentColor, backgroundColor, color, borderTopColor, borderTopWidth, borderTopLeftRadius, fontFamily, fontSize, height, padding } = getComputedStyle(one);
        return { colorScheme, accentColor, backgroundColor, color, borderTopColor, borderTopWidth, borderTopLeftRadius, fontFamily, fontSize, height, padding };
      }),
    );
  } finally {
    await page.close();
  }
}

test("a bare control in a frame takes the kit's ground, ink, rim and type, and any class of the pane's wins; the kit's own are as they were", async () => {
  const [select, field, area, button] = await looks("<select><option>1D</option></select><input><textarea></textarea><button>Run</button>");
  const kit = { colorScheme: "dark", backgroundColor: "rgba(255, 255, 255, 0.04)", borderTopColor: "rgb(79, 79, 79)", borderTopWidth: "1px", borderTopLeftRadius: "8px", fontFamily: expect.stringContaining("Geist"), fontSize: "14px" };
  for (const one of [select, field, area]) expect(one).toMatchObject(kit);
  expect(button).toMatchObject({ ...kit, backgroundColor: "rgba(255, 255, 255, 0.06)" });
  const [range] = await looks('<input type="range">');
  expect(range).toMatchObject({ accentColor: "rgb(216, 180, 106)" });
  const classed = await looks('<select class="mine"></select><textarea class="mine"></textarea><input class="mine"><button class="mine">Run</button>');
  expect(classed.map((one) => one.backgroundColor)).toEqual(Array(4).fill("rgb(1, 2, 3)"));
  const own = renderToStaticMarkup(
    <>
      <Act>Run</Act>
      <NumberInput label="Lots" value={5} />
      <Slider label="Days" value={5} min={0} max={10} step={1} />
      <Dropdown label="Bar" value="1D" options={[{ value: "1D", label: "1D" }]} onValueChange={() => {}} />
    </>,
  );
  const drawn = await looks(own);
  expect(drawn.length).toBeGreaterThan(3);
  expect(drawn).toEqual(await looks(own, false));
}, 60_000);
