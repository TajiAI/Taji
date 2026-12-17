import { expect, test } from "bun:test";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import { boardFoot, boardGo, continueWelcome, firstRun, heldRefusal, opening, WELCOMED, type Doors } from "./first";
import type { DeskRow } from "@taji/kit/shell/layout";
import { keep, setting, type LinkNode } from "@taji/plugin";

const fresh = { ...(root.link as unknown as LinkNode), accounts: [], venues: {} } as LinkNode;
const desk: DeskRow = { id: "d", name: "d", active: true, notes: 0 };
const second: DeskRow = { id: "e", name: "e", active: false, notes: 0 };

test("the one desk Taji opens on is still a first run", () => {
  expect(firstRun([], fresh)).toBe(true);
  expect(firstRun([desk], fresh)).toBe(true);
});

test("a second desk or a linked venue is not", () => {
  expect(firstRun([desk, second], fresh)).toBe(false);
  expect(firstRun([desk], root.link as unknown as LinkNode)).toBe(false);
});

test("a first run is over once the welcome was continued past", async () => {
  const real = globalThis.fetch;
  globalThis.fetch = (async () => Response.json({})) as unknown as typeof fetch;
  try {
    expect(firstRun([desk], fresh, setting<boolean>(WELCOMED, false))).toBe(true);
    expect(continueWelcome()).toBe("desk");
    expect(setting<boolean>(WELCOMED, false)).toBe(true);
    // The next launch reads the kept setting: still one desk and no venue, no welcome.
    expect(firstRun([desk], fresh, setting<boolean>(WELCOMED, false))).toBe(false);
    keep(WELCOMED, null);
    await Bun.sleep(0);
  } finally {
    globalThis.fetch = real;
  }
});

const doors = (over: Partial<Doors> = {}): Doors => ({ first: false, connections: false, accounts: false, catalog: false, ...over });

test("the welcome is the opening view on a first run, else the doors in order", () => {
  expect(opening(doors({ first: true, connections: true }))).toBe("first");
  expect(opening(doors({ connections: true }))).toBe("connections");
  expect(opening(doors({ accounts: true }))).toBe("accounts");
  expect(opening(doors({ catalog: true }))).toBe("catalog");
  expect(opening(doors())).toBe("desk");
});

test("the board's foot: one quiet line, a brokerage linked over free public data, nothing with nothing on", () => {
  expect(boardFoot(undefined, true)).toBe("Free public data is on.");
  expect(boardFoot(undefined, false)).toBeNull();
  expect(boardFoot("alpaca", true)).toBe("Alpaca linked.");
});

test("the foot carries no vendor's terms: they are the Terms page's alone", () => {
  const terms = (root.plugins as { id: string; terms?: string }[]).flatMap((row) => row.terms ?? []);
  expect(terms.length).toBeGreaterThan(0);
  for (const line of [boardFoot(undefined, true), boardFoot("alpaca", true)]) for (const text of terms) expect(line).not.toContain(text);
});

test("the board's act says when it goes on without connecting", () => {
  expect(boardGo("agent", false)).toBe("Continue without connecting");
  expect(boardGo("agent", true)).toBe("Continue");
  expect(boardGo("link", false)).toBe("Continue without connecting");
  expect(boardGo("link", true)).toBe("Continue to Taji");
});

test("a refusal holds through a mount's reread, which empties the read's error, until an answer lands", () => {
  const refused = new Error("read link: 500");
  let held = heldRefusal(null, { data: undefined, error: refused });
  expect(held).toBe(refused);
  // A newly mounted reader reads again: pending, no error, no data. The refusal still stands.
  held = heldRefusal(held, { data: undefined, error: null });
  expect(held).toBe(refused);
  // An answer clears it.
  expect(heldRefusal(held, { data: { accounts: [] }, error: null })).toBeNull();
  // A refusal with an answer in hand is the answer's: nothing to say.
  expect(heldRefusal(null, { data: [], error: refused })).toBeNull();
});
