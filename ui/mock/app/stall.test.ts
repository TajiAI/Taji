import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import FIRST_PAINT from "../../../engine/crates/taji/tests/fixtures/wire/first-paint.json";
import { sources } from "../../src/sources";
import { SCENES } from "./scenes";
import { butDoor, CASES, countsOf, judge, overBudget, queryOf } from "./stall";

/** Every `.ts`/`.tsx` of the window's sources but the tests, as one text. */
const source = sources()
  .map(([root, file]) => (/\.tsx?$/.test(file) && !/\.test\.tsx?$/.test(file) ? readFileSync(join(root, file), "utf8") : ""))
  .join("\n");

test("every first-paint.json row is a case over a scene in SCENES, its shot one too", () => {
  expect(CASES.map((one) => one.id)).toEqual(FIRST_PAINT.map((one) => one.id));
  expect(new Set(CASES.map((one) => one.id)).size).toBe(CASES.length);
  for (const one of CASES) {
    expect([one.id, one.scene, SCENES.some((scene) => scene.id === one.scene)]).toEqual([one.id, one.scene, true]);
    if (one.shot !== null) expect([one.id, one.shot, SCENES.some((scene) => scene.id === one.shot)]).toEqual([one.id, one.shot, true]);
  }
});

test("every case's root is in ui/src: its data-eid, or where it has none its class", () => {
  for (const one of CASES) {
    const said = one.root_eid === null ? (one.root ?? "").replace(/^\./, "") : one.root_eid;
    const found = one.root_eid === null ? new RegExp(`className="${said}[" ]`).test(source) : source.includes(`data-eid="${said}"`) || source.includes(`eid="${said}"`);
    expect([one.id, said, found]).toEqual([one.id, said, true]);
  }
});

test("every case's paths are regex sources, its modes' queries pick the reads they hold", () => {
  for (const one of CASES) for (const path of [...one.door, ...one.hop2_paths]) expect(() => new RegExp(path)).not.toThrow();
  const held = new RegExp(butDoor(["desks$", "link$"]));
  expect(["desks", "link", "desk/d1/layout", "ui", "get/news"].map((at) => held.test(at))).toEqual([false, false, true, true, true]);
  expect(butDoor([])).toBe("all");
  const watchlist = CASES.find((one) => one.id === "watchlist")!;
  expect(new URLSearchParams(queryOf(watchlist, "refused")!).get("refuse")).toBe(butDoor(watchlist.door));
  expect(new URLSearchParams(queryOf(watchlist, "hop2")!).get("stall")).toBe(`(?:${watchlist.hop2_paths.join("|")})`);
  expect(queryOf({ ...watchlist, hop2_paths: [] }, "hop2")).toBeNull();
  // A case naming its own reads refuses those alone; contended, every read past the door answers late.
  const accounts = CASES.find((one) => one.id === "accounts")!;
  expect(new URLSearchParams(queryOf(accounts, "refused")!).get("refuse")).toBe("(?:^trading/book)");
  expect(new URLSearchParams(queryOf(watchlist, "contended")!).get("stall")).toBe(`3000:${butDoor(watchlist.door)}`);
  for (const one of CASES) for (const path of one.refuse) expect(() => new RegExp(path)).not.toThrow();
});

test("a case borrowing its reads names who says their refusal, and a whole case says none", () => {
  for (const one of CASES) expect([one.id, one.whole && (one.refused.length > 0 || one.refused_by.length > 0)]).toEqual([one.id, false]);
  expect(CASES.filter((one) => one.whole).map((one) => one.id)).toEqual(["first", "chart-events", "news", "ticket"]);
});

test("a forbidden word fails unless the answered page held it in the same element with the same text, as many times", () => {
  const range = { word: "—", at: "[calendar.week]", text: "Oct 12 — 18" };
  const served = { word: "—", at: "[advanced.row] > td:3", text: "—" };
  const answered = [range, served, served];
  // The range's dash and a served row's are the answered page's own: no pending word, in any mode.
  expect(judge("stalled", [range], answered)).toEqual({ failed: [], excused: ['"—" at [calendar.week] ("Oct 12 — 18")'] });
  expect(judge("hop2", [served, served], answered).failed).toEqual([]);
  // Past the answered page's own, or where it showed a figure, or in other words, it fails.
  expect(judge("refused", [served, served, served], answered).failed).toEqual(['forbidden "—" ×1 (at [advanced.row] > td:3 "—")']);
  expect(judge("stalled", [{ word: "—", at: "[trading.money] > span:0", text: "—" }], answered).failed).toEqual(['forbidden "—" ×1 (at [trading.money] > span:0 "—")']);
  expect(judge("stalled", [{ ...range, text: "Oct 12 — 18 · 3 events" }], answered).failed.length).toBe(1);
  expect(judge("hop2", [{ word: "No chart", at: "[ladder]", text: "No chart" }], answered).failed).toEqual(['forbidden "No chart" ×1 (at [ladder] "No chart")']);
  expect(judge("answered", [served], [])).toEqual({ failed: [], excused: [] });
  expect(countsOf(answered)).toEqual({ "—": 3 });
});

test("a case's refusal mark is its own, never a class every title wears", () => {
  for (const one of CASES) for (const sel of one.refused) expect([one.id, sel, /^\.t-[a-z]+$/.test(sel)]).toEqual([one.id, sel, false]);
});

test("the frame is in budget held within one frame's time of mount, however many callbacks ran; a long first frame is not", () => {
  expect(overBudget({ ms: 10.6, frames: 1 })).toBe(false);
  expect(overBudget({ ms: 12.4, frames: 2 })).toBe(false);
  expect(overBudget({ ms: 95.7, frames: 1 })).toBe(true);
  expect(overBudget({ ms: 114.4, frames: 8 })).toBe(true);
  expect(overBudget({ ms: 17, frames: 2 })).toBe(true);
});

test("a borrowed refusal is said by the panel it is borrowed from, its selector scoped under that panel", () => {
  for (const one of CASES) for (const sel of one.refused_by) expect([one.id, sel, /^\[data-eid="[^"]+"\](\[[^\]]+\])* >? ?\[data-eid=/.test(sel)]).toEqual([one.id, sel, true]);
});
