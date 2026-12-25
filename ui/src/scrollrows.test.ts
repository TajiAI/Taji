// A list's row starts no transition as its hover changes: a list scrolled under a still pointer hovers a row after row,
// and a fade each left a frame in nine unpainted at 120 Hz (`feel_walk.sh`, "scroll the watchlist").
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { sources } from "./sources";

/** The rows of the lists that scroll. */
const ROWS = /\.(?:wl|ix|ox|dm|sr)-row(?![\w-])/;

/** Each rule of `css` that gives such a row, or its `::before` or `::after`, a transition of its own. */
export function fading(css: string): string[] {
  return [...css.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([^{};]+)\{([^{}]*)\}/g)].flatMap(([, prelude, body]) => {
    if (!/(?:^|;)\s*transition(?:-property)?\s*:(?!\s*none)/.test(body!)) return [];
    const subject = prelude!.split(/[\s>+~]+/).at(-1)!;
    return ROWS.test(subject) ? [prelude!.trim()] : [];
  });
}

test("fading names a row's own transition, and passes a part of a row's", () => {
  expect(fading(":where(.dock-app,.ix-row),:where(.wl-row)::after{transition:background-color 1s}")).toHaveLength(1);
  expect(fading(".ix-row{color:red;transition-property:color}")).toHaveLength(1);
  expect(fading(".wl-row:active::after{transition-duration:0s} .wl-row .bar{transition:width 1s} .ix-row{transition:none}")).toEqual([]);
});

test("no sheet fades a scrolling list's row", () => {
  const sheets = sources().filter(([, file]) => file.endsWith(".css"));
  expect(sheets.length).toBeGreaterThan(20);
  expect(sheets.flatMap(([root, file]) => fading(readFileSync(join(root, file), "utf8")).map((rule) => `${file}: ${rule}`))).toEqual([]);
});
