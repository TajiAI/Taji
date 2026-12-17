import { afterAll, afterEach, beforeAll, expect, test } from "bun:test";
import { broken, keysOf, setKeymap } from "@taji/kit/shell/keymap";
import { type Chord, chords, SHORTCUTS, type ShortcutId } from "@taji/kit/shell/shortcuts";
import { editAct, keyAct, ZOOM_STEP } from "./gesture";

const saved = Object.getOwnPropertyDescriptor(globalThis, "navigator");
const platform = (value: string) => Object.defineProperty(globalThis, "navigator", { value: { platform: value }, configurable: true });
// The events below press ⌘ as Meta: the platform is a Mac whatever runs the suite.
beforeAll(() => platform("MacIntel"));
afterAll(() => {
  if (saved) Object.defineProperty(globalThis, "navigator", saved);
});

const CODES: Record<string, string> = { ",": "Comma", ".": "Period", "/": "Slash", "\\": "Backslash", ";": "Semicolon", "'": "Quote", "[": "BracketLeft", "]": "BracketRight", "-": "Minus", "=": "Equal", "`": "Backquote" };

/** `asCtrl`: ⌘ pressed as Ctrl, as off a Mac. */
const eventOf = ({ ctrl, meta, alt, shift, key }: Chord, asCtrl = false) => {
  const letter = /^[A-Z]$/.test(key);
  return {
    key: letter && !shift ? key.toLowerCase() : key,
    code: letter ? `Key${key}` : /^\d$/.test(key) ? `Digit${key}` : (CODES[key] ?? key),
    metaKey: meta && !asCtrl,
    ctrlKey: ctrl || (meta && asCtrl),
    altKey: alt,
    shiftKey: shift,
  };
};

const sign = ({ ctrl, meta, alt, shift, key }: Chord) => `${ctrl ? "⌃" : ""}${meta ? "⌘" : ""}${alt ? "⌥" : ""}${shift ? "⇧" : ""} ${key}`;

/** keyAct's answer for each of its rows, on 120 visible bars with trading on. */
const KEY_ACTS = {
  panLeft: { pan: -1 },
  panRight: { pan: 1 },
  panLeftFar: { pan: -12 },
  panRightFar: { pan: 12 },
  panLeftAlt: { pan: -12 },
  panRightAlt: { pan: 12 },
  firstBar: "first",
  lastBar: "last",
  heatBrighter: { heat: 1 },
  heatDimmer: { heat: -1 },
  zoomIn: { zoom: ZOOM_STEP },
  zoomOut: { zoom: 1 / ZOOM_STEP },
  crossLeft: { cross: -1 },
  crossRight: { cross: 1 },
  crossFirst: { cross: "first" },
  crossLast: { cross: "last" },
  resetView: "reset",
  resetTime: "time",
  goTo: "date",
  note: "note",
  watch: "watch",
  session: "session",
  percentScale: { scale: "percent" },
  logScale: { scale: "log" },
  invertScale: "invert",
  trendTool: { tool: "trend" },
  fibTool: { tool: "fib" },
  rectTool: { tool: "rect" },
  hline: { draw: "hline" },
  hray: { draw: "hray" },
  vline: { draw: "vline" },
  crossline: { draw: "cross" },
  ticket: "ticket",
  dom: "dom",
  buy: { market: "Buy" },
  sell: { market: "Sell" },
  buyLimit: { limit: "Buy" },
  sellLimit: { limit: "Sell" },
  fullscreen: "fullscreen",
  alert: "alert",
  hideDrawings: "hideDrawings",
};

const EDIT_ACTS = { escape: "cancel", remove: "delete", removeDel: "delete", copy: "copy", cut: "cut", paste: "paste" };

const rowsOf = (via: string) => Object.entries(SHORTCUTS).filter(([, row]) => [row.via].flat().includes(via as never));

afterEach(() => setKeymap({}));

/** Both dispatchers over a row set: each row's live chord answers its act (⌘ as Ctrl too), and the chords that answer, ⌘ or ⌃
 *  held but never both, are exactly the rows' and their ⌘ rows' as Ctrl. */
function holds(via: "keyAct" | "editAct", acts: Record<string, unknown>, act: (event: ReturnType<typeof eventOf>) => unknown, always: string[] = []) {
  const rows = rowsOf(via);
  expect(rows.map(([id]) => id).sort()).toEqual(Object.keys(acts).sort());
  const live = rows.map(([id]) => [id, chords(keysOf(id as ShortcutId) ?? "")] as const);
  for (const [id, all] of live) {
    for (const chord of all) {
      expect(act(eventOf(chord)), `${id}: ${sign(chord)}`).toEqual(acts[id]);
      if (chord.meta) expect(act(eventOf(chord, true)), `${id}: ${sign(chord)} as Ctrl`).toEqual(acts[id]);
    }
  }
  const named = Object.values(SHORTCUTS).flatMap((row) => chords(row.keys).map((chord) => chord.key));
  const keys = new Set([..."ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789", ...Object.keys(CODES), ...named, " ", "PageUp", "PageDown"]);
  const acting: string[] = [];
  for (const key of keys) {
    for (let bits = 0; bits < 12; bits++) {
      const chord = { ctrl: !!(bits & 8), meta: !!(bits & 1) && !(bits & 8), alt: !!(bits & 2), shift: !!(bits & 4), key };
      if (act(eventOf(chord)) !== null) acting.push(sign(chord));
    }
  }
  const expected = live.flatMap(([, all]) => all.flatMap((chord) => (chord.meta ? [sign(chord), sign({ ...chord, meta: false, ctrl: true })] : [sign(chord)])));
  // editAct's Escape answers under any modifier.
  for (const key of always) for (let bits = 0; bits < 12; bits++) expected.push(sign({ ctrl: !!(bits & 8), meta: !!(bits & 1) && !(bits & 8), alt: !!(bits & 2), shift: !!(bits & 4), key }));
  expect([...new Set(acting)].sort()).toEqual([...new Set(expected)].sort());
}

const OVERRIDES = { trendTool: "⌃ ⌥ T", buy: "⌥ ⇧ Y", zoomIn: "⌥ ↑", panLeft: null, remove: "⌘ ⌫", copy: null };

test("keyAct answers each of its rows' chords, and only those, by default and under overrides", () => {
  holds("keyAct", KEY_ACTS, (event) => keyAct(event, 120, { bid: 1, ask: 1, trade: null }));
  setKeymap(OVERRIDES);
  expect(broken()).toEqual({});
  holds("keyAct", KEY_ACTS, (event) => keyAct(event, 120, { bid: 1, ask: 1, trade: null }));
});

test("editAct answers each of its rows' chords, and Escape under any modifier, by default and under overrides", () => {
  holds("editAct", EDIT_ACTS, editAct, ["Escape"]);
  setKeymap(OVERRIDES);
  expect(broken()).toEqual({});
  holds("editAct", EDIT_ACTS, editAct, ["Escape"]);
});

test("a moved chart key acts off its new chord alone: a ⌃ chord has no ⌘ twin", () => {
  setKeymap({ trendTool: "⌃ ⌥ T" });
  const at = (chord: Partial<Chord>) => keyAct(eventOf({ ctrl: false, meta: false, alt: false, shift: false, key: "T", ...chord }), 120);
  expect(at({ ctrl: true, alt: true })).toEqual({ tool: "trend" });
  expect(at({ meta: true, alt: true })).toBeNull();
  expect(at({ alt: true })).toBeNull();
});

test("a moved order key sends off its new chord, where the chart trades, and its old one sends nothing", () => {
  setKeymap({ buy: "⌥ ⇧ Y" });
  const at = (chord: Chord) => keyAct(eventOf(chord), 120, { bid: 1, ask: 1, trade: null });
  expect(at({ ctrl: false, meta: false, alt: true, shift: true, key: "Y" })).toEqual({ market: "Buy" });
  expect(at({ ctrl: false, meta: false, alt: false, shift: true, key: "B" })).toBeNull();
});

test("a moved remove key deletes off its new chord, and Del still deletes", () => {
  setKeymap({ remove: "⌘ ⌫" });
  const at = (chord: Partial<Chord>) => editAct(eventOf({ ctrl: false, meta: false, alt: false, shift: false, key: "Backspace", ...chord }));
  expect(at({ meta: true })).toBe("delete");
  expect(at({})).toBeNull();
  expect(at({ key: "Delete" })).toBe("delete");
});

test("off a Mac ⌘ is Ctrl: each ⌘ row answers Ctrl and never Meta", () => {
  platform("Win32");
  try {
    for (const via of ["keyAct", "editAct"] as const) {
      const act = (event: ReturnType<typeof eventOf>) => (via === "keyAct" ? keyAct(event, 120, { bid: 1, ask: 1, trade: null }) : editAct(event));
      for (const [id] of rowsOf(via)) {
        for (const chord of chords(keysOf(id as ShortcutId) ?? "").filter((c) => c.meta && !c.ctrl)) {
          expect(act(eventOf(chord, true)), `${id}: ${sign(chord)} as Ctrl`).not.toBeNull();
          expect(act(eventOf(chord)), `${id}: ${sign(chord)} as Meta`).toBeNull();
        }
      }
    }
  } finally {
    platform("MacIntel");
  }
});
