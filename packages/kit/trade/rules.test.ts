import { expect, test } from "bun:test";
import type { WireSpec } from "../chart/instrument";
import { editAfter, edits, fieldCommit, fieldsHeld, grid, heldOff, outsideRth, placeAfter, settleField, sidePrice, sidesOf } from "./rules";

const MNQ: WireSpec = { item: "future:MNQZ26", class: "future", price_format: "decimal", trades_as: { Future: { root: "MNQ", year: 2026, month: 12 } }, facts: { multiplier: "2", ticks: [{ from: "0", increment: "0.25" }] } };

test("grid: the draft's own instrument gives the tick and multiplier whatever chart is focused", () => {
  const g = grid(MNQ, null, "21480.5", "21480.5", "future");
  expect([g.tick, g.spec.multiplier, g.digits]).toEqual([0.25, 2, 2]);
  // No instrument: the price's decimals, as before.
  expect(grid(null, null, "1.2345", "1.2345", "equity").digits).toBe(4);
});

test("placeAfter: a refused edit places nothing; an accepted one places", async () => {
  let placed = 0;
  const place = async () => (placed++, { status: 202 });
  expect(await placeAfter(Promise.resolve({ status: 422 }), place)).toBe(null);
  expect(placed).toBe(0);
  expect(await placeAfter(Promise.resolve({ status: 200 }), place)).toEqual({ status: 202 });
  expect(await placeAfter(Promise.resolve(), place)).toEqual({ status: 202 });
});

test("edits: a refused edit still in flight vetoes the place; once settled it vetoes no later press", async () => {
  const held = edits<{ status: number }>();
  let placed = 0;
  const place = async () => (placed++, { status: 202 });
  let answer!: (a: { status: number }) => void;
  held.track(new Promise((done) => (answer = done)));
  const pressed = placeAfter(held.now(), place);
  answer({ status: 422 });
  expect(await pressed).toBe(null);
  expect(await placeAfter(held.now(), place)).toEqual({ status: 202 });
  expect(placed).toBe(1);
  // A later edit replaces the one tracked; the earlier one settling does not clear it.
  let late!: (a: { status: number }) => void;
  const first = held.track(Promise.resolve({ status: 200 }));
  held.track(new Promise((done) => (late = done)));
  await first;
  const second = placeAfter(held.now(), place);
  late({ status: 422 });
  expect(await second).toBe(null);
});

test("editAfter: an edit names its own edit in flight's rev, else the rev shown; a stale one refused, the place waiting on it places nothing", async () => {
  type A = { status: number; body: unknown };
  const held = edits<A>();
  const named: string[] = [];
  let answer!: (a: A) => void;
  held.track(new Promise((done) => (answer = done)));
  const second = editAfter(held, "r1", async (rev) => (named.push(rev), { status: 200, body: { rev: "r3" } }));
  answer({ status: 200, body: { rev: "r2" } });
  await second;
  expect(named).toEqual(["r2"]);
  await editAfter(held, "r1", async (rev) => (named.push(rev), { status: 409, body: { error: "stale_draft" } }));
  expect(named).toEqual(["r2", "r1"]);
  let placed = 0;
  const stale = editAfter(held, "r1", async () => ({ status: 409, body: { error: "stale_draft" } }));
  expect(await placeAfter(held.now(), async () => (placed++, { status: 202, body: null }))).toBe(null);
  await stale;
  expect(placed).toBe(0);
});

test("settleField: Enter's refused edit puts the node's value back in the field; an accepted one leaves it", async () => {
  // The price typed 101 over a draft at 100, refused: the field and what it posted read 100 again.
  let shown = "101";
  await settleField(Promise.resolve({ status: 422 }), () => "100", (back) => (shown = back));
  expect(shown).toBe("100");
  shown = "101";
  await settleField(Promise.resolve({ status: 200 }), () => "101", () => (shown = "reset"));
  await settleField(undefined, () => "100", () => (shown = "reset"));
  expect(shown).toBe("101");
});

test("placeAfter: no place while a field shows text no commit posted", async () => {
  const fields = fieldsHeld();
  let text = "101";
  let posted = "100";
  const done = fields.hold(() => text !== posted);
  let placed = 0;
  const place = async () => (placed++, { status: 202 });
  expect(await placeAfter(Promise.resolve(), place, fields.unposted)).toBe("unposted");
  posted = text;
  expect(await placeAfter(Promise.resolve(), place, fields.unposted)).toEqual({ status: 202 });
  text = "junk";
  done();
  expect(fields.unposted()).toBe(false);
  expect(placed).toBe(1);
});

test("fieldCommit: Esc abandons the typed text; Enter or blur posts a changed number", () => {
  expect(fieldCommit("101", "100", false, true)).toBe(null);
  expect(fieldCommit(" 101 ", "100", false, false)).toBe("101");
  expect(fieldCommit("100", "100", false, false)).toBe(null);
  expect(fieldCommit("-1", "100", false, false)).toBe(null);
  expect(fieldCommit("", "100", true, false)).toBe("");
});

test("fieldsHeld: two tickets' fields of one id each hold their own guard; one unmounting keeps the other's", () => {
  const fields = fieldsHeld();
  const docked = fields.hold(() => true);
  const floating = fields.hold(() => false);
  floating();
  expect(fields.unposted()).toBe(true);
  docked();
  expect(fields.unposted()).toBe(false);
});

test("heldOff: the RTH box and the exits' toggles take the kernel's disabled controls and their reason", () => {
  const BRACKET = "an extended-hours entry cannot carry a bracket";
  const paired = {
    session: [
      { value: "regular", on: true, disabled: false },
      { value: "extended", on: false, disabled: true, reason: BRACKET },
      { value: "24h", on: false, disabled: true, reason: BRACKET },
    ],
    exits: { disabled: false },
  };
  expect(heldOff(paired, "regular")).toEqual({ rth: BRACKET, exits: null });
  // Ticked, the box always unticks.
  expect(heldOff(paired, "extended").rth).toBeNull();
  const asked = { session: [{ value: "extended", on: true, disabled: false }], exits: { disabled: true, reason: BRACKET } };
  expect(heldOff(asked, "extended")).toEqual({ rth: null, exits: BRACKET });
  expect(heldOff(undefined, "regular")).toEqual({ rth: null, exits: null });
});

test("outsideRth: ticked, the box asks for the kernel's session holding the hour (24h at night); unticked, regular", () => {
  expect(outsideRth({ outside_rth: "24h" }, true)).toBe("24h");
  expect(outsideRth({ outside_rth: "extended" }, true)).toBe("extended");
  expect(outsideRth({ outside_rth: "24h" }, false)).toBe("regular");
});

test("sidePrice: a side's price is its side of the book, else the session's last trade, else none", () => {
  const book = { bid: 713.4, ask: 713.5, trade: { price: 713.47 } };
  expect([sidePrice(book, "buy"), sidePrice(book, "sell")]).toEqual([713.5, 713.4]);
  const night = { bid: null, ask: null, trade: { price: 713.47 } };
  expect([sidePrice(night, "buy"), sidePrice(night, "sell")]).toEqual([713.47, 713.47]);
  expect(sidePrice({ bid: null, ask: null, trade: null }, "buy")).toBeNull();
});

test("sidesOf: with no book the ticket shows the one last trade, never Sell = Buy at it", () => {
  expect(sidesOf({ bid: null, ask: null, trade: { price: 351.9 } })).toEqual({ sell: null, buy: null, last: 351.9 });
  expect(sidesOf({ bid: 713.4, ask: 713.5, trade: { price: 713.47 } })).toEqual({ sell: 713.4, buy: 713.5, last: null });
  expect(sidesOf({ bid: 713.4, ask: null, trade: { price: 713.47 } })).toEqual({ sell: 713.4, buy: 713.47, last: null });
  expect(sidesOf({ bid: null, ask: null, trade: null })).toEqual({ sell: null, buy: null, last: null });
});
