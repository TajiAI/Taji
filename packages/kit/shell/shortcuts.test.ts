import { afterAll, afterEach, beforeAll, expect, test } from "bun:test";
import { broken, setKeymap, tipKeys } from "./keymap";
import { bindKeys } from "./keys";
import { type Chord, chords, SHORTCUTS } from "./shortcuts";

// bun test has no DOM: a bare EventTarget stands in for the window, as in keys.test.ts.
const g = globalThis as unknown as Record<string, unknown>;
const saved = { window: g.window, navigator: g.navigator };
const calls: string[] = [];
let unbind = () => {};

beforeAll(() => {
  g.window = new EventTarget();
  Object.defineProperty(globalThis, "navigator", { value: { platform: "MacIntel" }, configurable: true });
  unbind = bindKeys({
    interval: (key) => calls.push(`interval ${key}`),
    symbol: () => calls.push("symbol"),
      prompt: () => calls.push("prompt"),
    askPane: () => calls.push("ask pane"),
    revert: () => calls.push("revert"),
    versions: () => calls.push("versions"),
    showTable: () => calls.push("show table"),
    indicators: () => calls.push("indicators"),
    voice: () => calls.push("voice"),
    alert: () => calls.push("alert"),
    ticket: () => calls.push("ticket"),
    undo: () => calls.push("undo"),
    redo: () => calls.push("redo"),
    dock: () => calls.push("dock"),
    dockApp: (place) => calls.push(`dock ${place}`),
    bar: () => calls.push("bar"),
    layoutStep: (step) => calls.push(`layout ${step}`),
    fullscreen: () => calls.push("fullscreen"),
    maximize: () => calls.push("maximize"),
    closePane: () => calls.push("close pane"),
    splitRight: () => calls.push("split right"),
    newLayout: () => calls.push("new layout"),
    settings: () => calls.push("settings"),
    catalog: () => calls.push("catalog"),
    shortcuts: () => calls.push("shortcuts"),
    newConversation: () => calls.push("new conversation"),
    search: () => calls.push("search"),
    chartStep: (step) => (calls.push(`chart ${step}`), true),
    autoTimeframe: () => calls.push("auto timeframe"),
    escape: () => (calls.push("escape"), true),
    keep: () => calls.push("keep"),
    editOrder: () => calls.push("edit order"),
  });
});

afterAll(() => {
  unbind();
  g.window = saved.window;
  Object.defineProperty(globalThis, "navigator", { value: saved.navigator, configurable: true });
});

afterEach(() => setKeymap({}));

const CODES: Record<string, string> = { ",": "Comma", ".": "Period", "/": "Slash", "\\": "Backslash", ";": "Semicolon", "'": "Quote", "[": "BracketLeft", "]": "BracketRight", "-": "Minus", "=": "Equal", "`": "Backquote" };

/** The calls the handler made for `chord` (`inside`: a selector the target sits within; `ctrl`: ⌃ held too), empty where it acted on nothing. */
function fire({ meta, alt, shift, key }: Chord, inside = "", repeat = false, ctrl = false): string[] {
  const letter = /^[A-Z]$/.test(key);
  const digit = /^\d$/.test(key);
  const event = Object.assign(new Event("keydown", { cancelable: true }), {
    key: letter && !shift ? key.toLowerCase() : key,
    code: letter ? `Key${key}` : digit ? `Digit${key}` : (CODES[key] ?? key),
    metaKey: meta,
    ctrlKey: ctrl,
    altKey: alt,
    shiftKey: shift,
    repeat,
  });
  const target = { closest: (selector: string) => (selector.split(",").some((part) => part.trim() === inside) ? {} : null), matches: (selector: string) => inside === ".chart" && selector === ".chart" };
  Object.defineProperty(event, "target", { value: target });
  calls.length = 0;
  (g.window as EventTarget).dispatchEvent(event);
  return [...calls];
}

const sign = ({ meta, alt, shift, key }: Chord) => `${meta ? "⌘" : ""}${alt ? "⌥" : ""}${shift ? "⇧" : ""} ${key}`;

/** What each `route` row's chord does, by the key it was pressed with. */
const ACTS: Record<string, (key: string) => string> = {
  interval: (key) => `interval ${key}`,
  intervalComma: () => "interval ,",
  indicators: () => "indicators",
  voice: () => "voice",
  symbol: () => "symbol",
  prompt: () => "prompt",
  askPane: () => "ask pane",
  revert: () => "revert",
  versions: () => "versions",
  showTable: () => "show table",
  undo: () => "undo",
  redo: () => "redo",
  redoY: () => "redo",
  fullscreen: () => "fullscreen",
  alert: () => "alert",
  ticket: () => "ticket",
  dock: () => "dock",
  dockApp: (key) => `dock ${key}`,
  bar: () => "bar",
  layoutNext: () => "layout 1",
  layoutPrev: () => "layout -1",
  maximize: () => "maximize",
  closePane: () => "close pane",
  splitRight: () => "split right",
  newLayout: () => "new layout",
  settings: () => "settings",
  catalog: () => "catalog",
  shortcuts: () => "shortcuts",
  shortcutsAsk: () => "shortcuts",
  newConversation: () => "new conversation",
  search: () => "search",
  chartNext: () => "chart 1",
  chartPrev: () => "chart -1",
  escape: () => "escape",
  keep: () => "keep",
  editOrder: () => "edit order",
};

/** The bare printing keys: they act only on a chart's plot (WCAG 2.1.4). */
const PLOT = new Set(["interval", "intervalComma"]);

const rows = Object.entries(SHORTCUTS).filter(([, row]) => [row.via].flat().includes("route" as never));

test("every route row has an expectation, and no expectation outlives its row", () => {
  expect(rows.map(([id]) => id).sort()).toEqual(Object.keys(ACTS).sort());
});

test("each route row's chord runs its row's action and nothing else", () => {
  for (const [id, row] of rows) {
    const all = chords(row.keys);
    expect(all.length, id).toBeGreaterThan(0);
    for (const chord of all) expect(fire(chord, PLOT.has(id) ? ".chart" : ""), `${id}: ${row.keys}`).toEqual([ACTS[id]!(chord.key)]);
  }
});

test("the chords the handler acts on are exactly the route rows', and on a Mac none with ⌃ held", () => {
  const named = Object.values(SHORTCUTS).flatMap((row) => chords(row.keys).map((chord) => chord.key));
  const keys = new Set([..."ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789", ...Object.keys(CODES), ...named]);
  const acting: string[] = [];
  for (const key of keys) {
    for (let bits = 0; bits < 16; bits++) {
      const chord = { ctrl: false, meta: !!(bits & 1), alt: !!(bits & 2), shift: !!(bits & 4), key };
      if (fire(chord, ".chart", false, !!(bits & 8)).length) acting.push(`${bits & 8 ? "⌃" : ""}${sign(chord)}`);
    }
  }
  // ? acts whatever Shift reports (it is shifted on most layouts), so ⇧? acts beside the row's bare ?.
  const shifted = chords(SHORTCUTS.shortcutsAsk.keys).map((chord) => sign({ ...chord, shift: true }));
  expect(acting.sort()).toEqual([...rows.flatMap(([, row]) => chords(row.keys).map(sign)), ...shifted].sort());
});

test("⌘W, ⌘\\, ⌘T, ⌘,, ⌘/, ⌘N, ⌘F and ⌘S act from a text field, and not from a dialog, an alertdialog, the order ticket or as a repeat", () => {
  for (const id of ["closePane", "splitRight", "newLayout", "settings", "shortcuts", "newConversation", "search", "keep"] as const) {
    const chord = chords(SHORTCUTS[id].keys)[0]!;
    const act = ACTS[id]!(chord.key);
    expect(fire(chord, "input"), id).toEqual([act]);
    expect(fire(chord, "textarea"), id).toEqual([act]);
    for (const inside of ['[role="dialog"]:not([data-eid="shortcuts"])', '[role="alertdialog"]', '[data-eid="tk"]']) expect(fire(chord, inside), `${id} ${inside}`).toEqual([]);
    expect(fire(chord, "", true), id).toEqual([]);
  }
});

test("a held route key acts once, but for undo, redo and the layout and chart steps", () => {
  const steps = new Set(["undo", "redo", "redoY", "layoutNext", "layoutPrev", "chartNext", "chartPrev"]);
  for (const [id, row] of rows) {
    for (const chord of chords(row.keys)) expect(fire(chord, ".chart", true), `${id}: ${row.keys}`).toEqual(steps.has(id) ? [ACTS[id]!(chord.key)] : []);
  }
});

const press = (chord: Partial<Chord>, inside = "") => fire({ ctrl: false, meta: false, alt: false, shift: false, key: "K", ...chord }, inside);

test("a moved route key acts off its new chord, and its old one does nothing", () => {
  setKeymap({ prompt: "⌘ ⇧ J" });
  expect(broken()).toEqual({});
  expect(press({ meta: true, shift: true, key: "J" })).toEqual(["prompt"]);
  expect(press({ meta: true })).toEqual([]);
});

test("⌘⇧K asks about the focused pane and ⌘K the agent, each apart from the other", () => {
  expect(press({ meta: true, shift: true })).toEqual(["ask pane"]);
  expect(press({ meta: true })).toEqual(["prompt"]);
  expect(press({ meta: true, shift: true }, "input")).toEqual([]);
});

test("a moved window key still acts from a field, and its old chord does nothing", () => {
  setKeymap({ closePane: "⌘ ⇧ X" });
  expect(broken()).toEqual({});
  expect(press({ meta: true, shift: true, key: "X" }, "input")).toEqual(["close pane"]);
  expect(press({ meta: true, key: "W" }, "input")).toEqual([]);
  expect(press({ meta: true, key: "W" })).toEqual([]);
});

test("the bare ? opens the shortcuts until its row moves, then its new chord does and ? does nothing; cleared, no key does", () => {
  const ask = (chord: Partial<Chord>) => fire({ ctrl: false, meta: false, alt: false, shift: false, key: "K", ...chord });
  expect(ask({ key: "?", shift: true })).toEqual(["shortcuts"]);
  setKeymap({ shortcutsAsk: "⌘ ⇧ J" });
  expect(broken()).toEqual({});
  expect(ask({ meta: true, shift: true, key: "J" })).toEqual(["shortcuts"]);
  expect(ask({ key: "?", shift: true })).toEqual([]);
  expect(ask({ key: "?" })).toEqual([]);
  setKeymap({ shortcutsAsk: null });
  expect(ask({ key: "?", shift: true })).toEqual([]);
});

test("a cleared key acts on no chord", () => {
  setKeymap({ bar: null });
  expect(press({ meta: true, key: "B" })).toEqual([]);
});

test("a key's ARIA form is its chord's, and a pointer gesture has none", () => {
  expect(tipKeys("symbol")).toEqual({ "data-tip-keys": "⌘ ⇧ T", "aria-keyshortcuts": "Meta+Shift+T" });
  expect(tipKeys("buyLimit")["aria-keyshortcuts"]).toBe("Alt+Shift+B");
  expect(tipKeys("maximize")["aria-keyshortcuts"]).toBe("Alt+Enter");
  expect(tipKeys("dockApp")["aria-keyshortcuts"]).toBe([1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => `Alt+${n}`).join(" "));
  expect(tipKeys("cloneDrag")["aria-keyshortcuts"]).toBeUndefined();
  expect(tipKeys("autoTimeframe")["aria-keyshortcuts"]).toBeUndefined();
  expect(tipKeys("dockApp", { nth: 3 })).toEqual({ "data-tip-keys": "⌥ 3", "aria-keyshortcuts": "Alt+3" });
});

test("off a Mac ⌘ is Control in ARIA's form, as the keys bind it there", () => {
  expect(tipKeys("bar", {}, false)["aria-keyshortcuts"]).toBe("Control+B");
  expect(tipKeys("symbol", {}, false)["aria-keyshortcuts"]).toBe("Control+Shift+T");
});

test("⌃ is Control in ARIA's form on a Mac and off one", () => {
  expect(tipKeys("hideDrawings", {}, true)["aria-keyshortcuts"]).toBe("Control+Alt+H");
  expect(tipKeys("hideDrawings", {}, false)["aria-keyshortcuts"]).toBe("Control+Alt+H");
});

test("a pane's control not on the focused pane names no key: the key acts on the focused one", () => {
  expect(tipKeys("closePane", { here: false })).toEqual({});
});

test("the written pane's Show as table, Revert and Versions hold chords no other row holds", () => {
  const same = (a: Chord, b: Chord) => a.ctrl === b.ctrl && a.meta === b.meta && a.alt === b.alt && a.shift === b.shift && a.key === b.key;
  for (const id of ["showTable", "revert", "versions"] as const) {
    const own = chords(SHORTCUTS[id].keys);
    const holders = Object.entries(SHORTCUTS).filter(([other, row]) => other !== id && chords(row.keys).some((chord) => own.some((mine) => same(chord, mine))));
    expect(holders.map(([other]) => other), id).toEqual([]);
  }
  expect([SHORTCUTS.showTable.keys, SHORTCUTS.revert.keys, SHORTCUTS.versions.keys]).toEqual(["⌘ ⌥ G", "⌘ ⌥ R", "⌘ ⌥ V"]);
});
