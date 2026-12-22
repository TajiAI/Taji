import { expect, test } from "bun:test";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Rect } from "../src/agent";
import { readPlace } from "../src/place";

const LAPTOP: Rect = { x: 0, y: 25, width: 1440, height: 875 };
const DEFAULT = { bounds: { x: 0, y: 25, width: 1440, height: 875 }, maximized: false, fullScreen: false };
const file = join(mkdtempSync(join(tmpdir(), "place-")), "place.json");
const read = (kept: unknown) => {
  writeFileSync(file, typeof kept === "string" ? kept : JSON.stringify(kept));
  return readPlace(file, () => LAPTOP, LAPTOP);
};

test("no file, one cut short, or one that holds no place opens at the default, in the display", () => {
  expect(readPlace(join(file, "none"), () => LAPTOP, LAPTOP)).toEqual(DEFAULT);
  for (const kept of ['{"bounds":{"x":1', "null", "[]", { bounds: { x: 0, y: 25, width: 200, height: 500 }, maximized: 1 }]) expect(read(kept)).toEqual(DEFAULT);
});

test("a place left on a larger display is shrunk and moved into the one there is, its title bar in reach", () => {
  const at = (bounds: Rect) => read({ bounds }).bounds;
  expect(at({ x: 100, y: 50, width: 2200, height: 1300 })).toEqual(LAPTOP);
  expect(at({ x: 200, y: -700, width: 1000, height: 800 })).toEqual({ x: 200, y: 25, width: 1000, height: 800 });
  expect(at({ x: 1420, y: 100, width: 800, height: 600 })).toEqual({ x: 640, y: 100, width: 800, height: 600 });
  // Partly off the display by the user's own hand, its title bar still in reach: left there.
  const parked = { x: -400, y: 300, width: 900, height: 700 };
  expect(at(parked)).toEqual(parked);
});
