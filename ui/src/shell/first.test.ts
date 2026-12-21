import { expect, test } from "bun:test";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import { continueWelcome, decide, firstRun, heldRefusal, nextStep, opening, stepsFor, UNDECIDED, WELCOMED, type Doors } from "./first";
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
    const decided = () => decide(UNDECIDED, { data: [desk], error: null }, { data: fresh, error: null }, setting<boolean>(WELCOMED, false)).first;
    expect(decided()).toBe(true);
    expect(continueWelcome()).toBe("desk");
    expect(setting<boolean>(WELCOMED, false)).toBe(true);
    // The next launch reads the kept setting: still one desk and no venue, no welcome.
    expect(decided()).toBe(false);
    keep(WELCOMED, null);
    await Bun.sleep(0);
  } finally {
    globalThis.fetch = real;
  }
});

test("past the welcome the desk waits on desks alone, not on link; before it, on both", () => {
  const pending = { data: undefined, error: null };
  const desks = { data: [desk], error: null };
  expect(decide(UNDECIDED, desks, pending, true)).toMatchObject({ first: false, decided: true });
  expect(decide(UNDECIDED, pending, pending, true)).toBe(UNDECIDED);
  expect(decide(UNDECIDED, desks, pending, false)).toBe(UNDECIDED);
});

const doors = (over: Partial<Doors> = {}): Doors => ({ first: false, connections: false, settings: false, accounts: false, catalog: false, ...over });

test("the welcome is the opening view on a first run, else the doors in order", () => {
  expect(opening(doors({ first: true, connections: true }))).toBe("first");
  expect(opening(doors({ connections: true }))).toBe("connections");
  expect(opening(doors({ settings: true }))).toBe("settings");
  expect(opening(doors({ accounts: true }))).toBe("accounts");
  expect(opening(doors({ catalog: true }))).toBe("catalog");
  expect(opening(doors())).toBe("desk");
});

test("the steps: agents only where Taji registers apps, the seal only on an unsealed vault, then accounts and plugins", () => {
  expect(stepsFor({ platforms: true, unsealed: true })).toEqual(["agents", "seal", "accounts", "plugins"]);
  expect(stepsFor({ platforms: false, unsealed: true })).toEqual(["seal", "accounts", "plugins"]);
  expect(stepsFor({ platforms: true, unsealed: false })).toEqual(["agents", "accounts", "plugins"]);
  expect(stepsFor({ platforms: false, unsealed: false })).toEqual(["accounts", "plugins"]);
});

test("each step leads to the next, the last to the desk", () => {
  const steps = stepsFor({ platforms: true, unsealed: true });
  expect(nextStep(steps, "agents")).toBe("seal");
  expect(nextStep(steps, "seal")).toBe("accounts");
  expect(nextStep(steps, "accounts")).toBe("plugins");
  expect(nextStep(steps, "plugins")).toBe("desk");
  expect(nextStep(stepsFor({ platforms: true, unsealed: false }), "agents")).toBe("accounts");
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
