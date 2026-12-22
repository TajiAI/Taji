import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { copiesLit, copyText, csvOf, stepCell } from "./TableView";

test("a copy says whether the clipboard took it: a rejected write, or no clipboard at all, is a failure", async () => {
  const written: string[] = [];
  expect(await copyText("1.25", { writeText: async (text) => void written.push(text) })).toBe(true);
  expect(written).toEqual(["1.25"]);
  expect(await copyText("1.25", { writeText: () => Promise.reject(new DOMException("denied", "NotAllowedError")) })).toBe(false);
  expect(await copyText("1.25", undefined as never)).toBe(false);
});

// 100 bars, 8 cells (Date, then 7 columns); bars 60-70 are on screen.
const VIEW = { bars: 100, cells: 8, lo: 60, hi: 70 };

test("stepCell: up is a newer bar, down an older; left and right a cell; Home and End the row's ends; both stop at the edges", () => {
  const at = (lit: { at: number; k: number }, key: string) => stepCell(lit, key, VIEW);
  expect(at({ at: 65, k: 3 }, "ArrowUp")).toEqual({ at: 66, k: 3 });
  expect(at({ at: 65, k: 3 }, "ArrowDown")).toEqual({ at: 64, k: 3 });
  expect(at({ at: 65, k: 3 }, "ArrowLeft")).toEqual({ at: 65, k: 2 });
  expect(at({ at: 65, k: 3 }, "ArrowRight")).toEqual({ at: 65, k: 4 });
  expect(at({ at: 65, k: 3 }, "Home")).toEqual({ at: 65, k: 0 });
  expect(at({ at: 65, k: 3 }, "End")).toEqual({ at: 65, k: 7 });
  expect(at({ at: 65, k: 0 }, "ArrowLeft")).toEqual({ at: 65, k: 0 });
  expect(at({ at: 65, k: 7 }, "ArrowRight")).toEqual({ at: 65, k: 7 });
  expect(stepCell({ at: 99, k: 1 }, "ArrowUp", { ...VIEW, lo: 90, hi: 99 })).toEqual({ at: 99, k: 1 });
  expect(stepCell({ at: 0, k: 1 }, "ArrowDown", { ...VIEW, lo: 0, hi: 9 })).toEqual({ at: 0, k: 1 });
});

test("stepCell: a lit row scrolled off screen first clamps to the rows on screen, then steps; other keys are not its", () => {
  expect(stepCell({ at: 10, k: 2 }, "ArrowDown", VIEW)).toEqual({ at: 59, k: 2 });
  expect(stepCell({ at: 90, k: 2 }, "ArrowUp", VIEW)).toEqual({ at: 71, k: 2 });
  expect(stepCell({ at: 10, k: 2 }, "Home", VIEW)).toEqual({ at: 60, k: 0 });
  expect(stepCell({ at: 65, k: 3 }, "a", VIEW)).toBeNull();
  expect(stepCell({ at: 65, k: 3 }, "Enter", VIEW)).toBeNull();
});

test("the keyboard ring is the lit cell's, inset, and only on keyboard focus; the table draws none", () => {
  const css = readFileSync(join(import.meta.dir, "tableview.css"), "utf8");
  expect(css).toContain(".tvt-grid:focus-visible{outline:none}");
  expect(css).toContain(".tvt-grid:focus-visible [data-lit]{outline:1.5px solid var(--focus-ring);outline-offset:-1.5px}");
});

test("copiesLit: Enter and ⌘C or Ctrl+C copy the lit cell, but a copy with text selected is the selection's", () => {
  const key = (k: string, mod: { metaKey?: boolean; ctrlKey?: boolean } = {}) => ({ key: k, metaKey: false, ctrlKey: false, ...mod });
  expect(copiesLit(key("Enter"), false)).toBe(true);
  expect(copiesLit(key("Enter"), true)).toBe(true);
  expect(copiesLit(key("c", { metaKey: true }), false)).toBe(true);
  expect(copiesLit(key("c", { ctrlKey: true }), false)).toBe(true);
  expect(copiesLit(key("c", { metaKey: true }), true)).toBe(false);
  expect(copiesLit(key("c"), false)).toBe(false);
});

test("the CSV holds raw numbers, each column once, its times ISO 8601 or UNIX seconds", () => {
  const T = 1_797_829_200;
  const rows = [
    { t: T, o: 143, h: 143.5, l: 142.9, c: 143.38, v: 221_220 },
    { t: T + 60, o: 143.38, h: 143.44, l: 143.3, c: 143.41, v: 1_250_000.5 },
  ];
  const groups = [
    { title: "Volume", outputs: [{ name: "Volume", v: [221_220, 1_250_000.5], format: "volume" }] },
    { title: "SMA (9)", outputs: [{ name: "SMA", v: [null, 143.395], format: "price" }] },
  ];
  const f = { rows, groups, price: (v: number) => v.toFixed(2), symbol: "SPY", exchange: "AMEX" } as never;
  expect(csvOf(f, "iso").split("\n")).toEqual([
    "time,SPY · AMEX Open,SPY · AMEX High,SPY · AMEX Low,SPY · AMEX Close,SPY · AMEX Change,SPY · AMEX Change %,SPY · AMEX Volume,SMA (9) SMA",
    "2026-12-21T05:00:00Z,143,143.5,142.9,143.38,,,221220,",
    "2026-12-21T05:01:00Z,143.38,143.44,143.3,143.41,0.03,0.0209234203,1250000.5,143.395",
    "",
  ]);
  expect(csvOf(f, "unix").split("\n")[1]).toStartWith(`${T},143,`);
});
