import { afterAll, beforeAll, expect, jest, test } from "bun:test";
import { typeToChange } from "@taji/kit/shell/keys";
import { setLayout } from "@taji/kit/shell/keymap";
import { axisDragged, axisWheelZoom, editAct, erased, holdAlt, intervalWords, keyAct, locked, magnet, noteKey, nudgeOf, paced, parseInterval, pointerOf, pressAct, resolutionOf, resting, scaleAbout, slop, snap45, spinPrice, spinText, squared, wheelAct, wheelZoom, type Quoted } from "./gesture";

const saved = Object.getOwnPropertyDescriptor(globalThis, "navigator");
const platform = (value: string) => Object.defineProperty(globalThis, "navigator", { value: { platform: value }, configurable: true });
// The events below press ⌘ as Meta: the platform is a Mac whatever runs the suite.
beforeAll(() => platform("MacIntel"));
afterAll(() => {
  if (saved) Object.defineProperty(globalThis, "navigator", saved);
});

/** A chart that trades, both sides quoted. */
const QUOTED: Quoted = { bid: 1, ask: 1, trade: null };

const wheel = (deltaY: number, mods: Partial<{ deltaX: number; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean }> = {}) => ({
  deltaX: 0,
  deltaY,
  deltaMode: 0,
  ctrlKey: false,
  metaKey: false,
  shiftKey: false,
  ...mods,
});

test("a wheel notch widens bars ×1.1 and narrows them ×0.9, one notch at most an event", () => {
  expect(wheelZoom(-100, 0, false)).toBeCloseTo(1.1, 9);
  expect(wheelZoom(100, 0, false)).toBeCloseTo(0.9, 9);
  expect(wheelZoom(-50, 0, false)).toBeCloseTo(1.1 ** 0.5, 9);
  // The blind's three-tick wheel, one event Taji read as ~3.3 notches: the ×1.08, within its frames' 2%.
  expect(wheelZoom(-330, 0, false)).toBeCloseTo(1.1, 9);
  expect(wheelZoom(330, 0, false)).toBeCloseTo(0.9, 9);
  expect(wheelZoom(-2, 0, true)).toBeCloseTo(1.1 ** 0.2, 9);
});

test("a bare wheel zooms time about the plot's right edge, up zooming in; Cmd or Ctrl about the cursor", () => {
  const up = wheelAct(wheel(-100), 300, 800);
  expect(up).toMatchObject({ at: 800 });
  expect(up && "zoom" in up && up.zoom).toBeGreaterThan(1);
  expect(wheelAct(wheel(100), 300, 800)).toMatchObject({ at: 800 });
  expect(wheelAct(wheel(-100, { metaKey: true }), 300, 800)).toMatchObject({ at: 300 });
  expect(wheelAct(wheel(-2, { ctrlKey: true }), 300, 800)).toMatchObject({ at: 300 });
});

test("Shift + wheel and a trackpad's sideways swipe pan time", () => {
  expect(wheelAct(wheel(40, { shiftKey: true }), 300, 800)).toEqual({ pan: -40 });
  expect(wheelAct(wheel(2, { deltaX: 30 }), 300, 800)).toEqual({ pan: -30 });
  expect(wheelAct(wheel(0), 300, 800)).toBeNull();
});

test("a wheel on the price axis scales about the cursor's price, which stays put", () => {
  const [v0, v1] = scaleAbout([100, 200], 120, 2);
  expect([v0, v1]).toEqual([80, 280]);
  expect((120 - v0) / (v1 - v0)).toBeCloseTo((120 - 100) / 100, 9);
});

test("Shift snaps a line's screen angle to 45°, its length the cursor's projection", () => {
  const from = { x: 100, y: 100 };
  expect(snap45(from, { x: 200, y: 104 })).toEqual({ x: 200, y: 100 });
  expect(snap45(from, { x: 103, y: 30 })).toEqual({ x: 100, y: 30 });
  const d = snap45(from, { x: 190, y: 12 });
  expect(d.x - from.x).toBeCloseTo(-(d.y - from.y), 9);
  expect(d.x - from.x).toBeCloseTo((90 + 88) / 2, 9);
  // On a bar grid the end lands on a bar and the angle still holds.
  const g = snap45(from, { x: 190, y: 12 }, (x) => Math.round(x / 10) * 10);
  expect(g.x).toBe(190);
  expect(g.y).toBe(10);
});

test("Shift locks a move to the axis with the larger travel", () => {
  expect(locked(30, -10, true)).toEqual({ dx: 30, dy: 0 });
  expect(locked(5, -10, true)).toEqual({ dx: 0, dy: -10 });
  expect(locked(5, -10, false)).toEqual({ dx: 5, dy: -10 });
});

test("the pane's keys: arrows pan a bar or a tenth, Cmd arrows zoom, Alt picks or draws a tool, a scale, an alert or a note, or resets", () => {
  const key = (key: string, code: string, m: Partial<{ metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean }> = {}) =>
    keyAct({ key, code, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...m }, 120);
  expect(key("ArrowLeft", "ArrowLeft")).toEqual({ pan: -1 });
  expect(key("ArrowRight", "ArrowRight", { metaKey: true })).toEqual({ pan: 12 });
  expect(key("ArrowUp", "ArrowUp", { ctrlKey: true })).toMatchObject({ zoom: expect.any(Number) });
  expect((key("ArrowDown", "ArrowDown", { metaKey: true }) as { zoom: number }).zoom).toBeLessThan(1);
  expect(key("ArrowUp", "ArrowUp")).toBeNull();
  expect(key("®", "KeyR", { altKey: true })).toBe("reset");
  expect(key("‰", "KeyR", { altKey: true, shiftKey: true })).toEqual({ tool: "rect" });
  expect(key("†", "KeyT", { altKey: true })).toEqual({ tool: "trend" });
  // The Keyboard shortcuts › Indicators and drawings: Alt+T, Alt+F and Alt+Shift+R arm a tool; Alt+H, J, V and C draw at the crosshair.
  expect(key("ƒ", "KeyF", { altKey: true })).toEqual({ tool: "fib" });
  expect(key("˙", "KeyH", { altKey: true })).toEqual({ draw: "hline" });
  expect(key("∆", "KeyJ", { altKey: true })).toEqual({ draw: "hray" });
  expect(key("√", "KeyV", { altKey: true })).toEqual({ draw: "vline" });
  expect(key("ç", "KeyC", { altKey: true })).toEqual({ draw: "cross" });
  // Cmd+Alt+H is macOS's Hide Others, and a Cmd chord is never the pane's.
  expect(key("˙", "KeyH", { altKey: true, metaKey: true })).toBeNull();
  expect(key("©", "KeyG", { altKey: true })).toBe("date");
  expect(key("å", "KeyA", { altKey: true })).toBe("alert");
  expect(key("˜", "KeyN", { altKey: true })).toBe("note");
  expect(key("π", "KeyP", { altKey: true })).toEqual({ scale: "percent" });
  expect(key("¬", "KeyL", { altKey: true })).toEqual({ scale: "log" });
  // The Invert scale.
  expect(key("ˆ", "KeyI", { altKey: true })).toBe("invert");
  expect(key("ˆ", "KeyI", { altKey: true, shiftKey: true })).toBeNull();
  // The Switch between sessions and Add symbol to active watchlist.
  expect(key("´", "KeyE", { altKey: true, shiftKey: true })).toBe("session");
  expect(key("´", "KeyE", { altKey: true })).toBeNull();
  expect(key("∑", "KeyW", { altKey: true })).toBe("watch");
  // ⌘⌥W is macOS's Close All.
  expect(key("∑", "KeyW", { altKey: true, metaKey: true })).toBeNull();
});

test("The moves and chart keys: ⌥ arrows move further, ⌥⇧ arrows to the first or last bar, ⌘⌥Q resets time, ⇧F and ⇧T", () => {
  const key = (key: string, code: string, m: Partial<{ metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean }> = {}) =>
    keyAct({ key, code, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...m }, 120);
  expect(key("ArrowLeft", "ArrowLeft", { altKey: true })).toEqual({ pan: -12 });
  expect(key("ArrowRight", "ArrowRight", { altKey: true })).toEqual({ pan: 12 });
  expect(key("ArrowLeft", "ArrowLeft", { altKey: true, shiftKey: true })).toBe("first");
  expect(key("ArrowRight", "ArrowRight", { altKey: true, shiftKey: true })).toBe("last");
  expect(key("ArrowUp", "ArrowUp", { altKey: true, shiftKey: true })).toEqual({ heat: 1 });
  expect(key("ArrowDown", "ArrowDown", { altKey: true, shiftKey: true })).toEqual({ heat: -1 });
  expect(key("œ", "KeyQ", { metaKey: true, altKey: true })).toBe("time");
  expect(key("F", "KeyF", { shiftKey: true })).toBe("fullscreen");
  expect(key("T", "KeyT", { shiftKey: true })).toBe("ticket");
  // Another Shift letter stays the symbol search's, and so do B and S where the chart does not trade.
  expect(key("S", "KeyS", { shiftKey: true })).toBeNull();
  expect(key("Q", "KeyQ", { shiftKey: true })).toBeNull();
  // ⌘⌥← and → are the desk's layouts (packages/kit/shell/keys.ts), never the pane's.
  expect(key("ArrowLeft", "ArrowLeft", { metaKey: true, altKey: true })).toBeNull();
});

test("The crosshair's keys: ⇧← and ⇧→ a bar, Home and End the first and last bar on screen; with ⌘ or ⌥ they are not", () => {
  const key = (key: string, m: Partial<{ metaKey: boolean; altKey: boolean; shiftKey: boolean }> = {}) =>
    keyAct({ key, code: key, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...m }, 120);
  expect(key("ArrowLeft", { shiftKey: true })).toEqual({ cross: -1 });
  expect(key("ArrowRight", { shiftKey: true })).toEqual({ cross: 1 });
  expect(key("Home")).toEqual({ cross: "first" });
  expect(key("End")).toEqual({ cross: "last" });
  expect(key("Home", { metaKey: true })).toBeNull();
  expect(key("End", { shiftKey: true })).toBeNull();
  expect(key("ArrowLeft", { shiftKey: true, metaKey: true })).toBeNull();
});

test("The trading keys where the chart trades: ⇧B and ⇧S market, ⇧⌥B and ⇧⌥S limit, ⇧D the DOM", () => {
  const key = (key: string, code: string, m: Partial<{ altKey: boolean; shiftKey: boolean }> = {}, trades: Quoted | null = QUOTED) =>
    keyAct({ key, code, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...m }, 120, trades);
  expect(key("B", "KeyB", { shiftKey: true })).toEqual({ market: "Buy" });
  expect(key("S", "KeyS", { shiftKey: true })).toEqual({ market: "Sell" });
  // Option rewrites the letter on a Mac ("ı", "Í"): the layout names the key's letter.
  setLayout(QWERTY);
  expect(key("ı", "KeyB", { shiftKey: true, altKey: true })).toEqual({ limit: "Buy" });
  expect(key("Í", "KeyS", { shiftKey: true, altKey: true })).toEqual({ limit: "Sell" });
  setLayout(null);
  expect(key("D", "KeyD", { shiftKey: true })).toBe("dom");
  expect(key("T", "KeyT", { shiftKey: true })).toBe("ticket");
  expect(key("B", "KeyB", { shiftKey: true }, null)).toBeNull();
  expect(key("ı", "KeyB", { shiftKey: true, altKey: true }, null)).toBeNull();
  // A market key sends nothing off a side with no live quote; a limit needs none.
  expect(key("B", "KeyB", { shiftKey: true }, { bid: 1, ask: null, trade: null })).toEqual({ unquoted: "Buy" });
  expect(key("S", "KeyS", { shiftKey: true }, { bid: 1, ask: null, trade: null })).toEqual({ market: "Sell" });
  expect(key("S", "KeyS", { shiftKey: true }, { bid: null, ask: null, trade: null })).toEqual({ unquoted: "Sell" });
  // A last trade alone sends no market order: the ticket shows it as Last, never as a side's price.
  expect(key("B", "KeyB", { shiftKey: true }, { bid: null, ask: null, trade: { price: 351.9 } })).toEqual({ unquoted: "Buy" });
  expect(key("S", "KeyS", { shiftKey: true }, { bid: null, ask: null, trade: { price: 351.9 } })).toEqual({ unquoted: "Sell" });
  setLayout(QWERTY);
  expect(key("ı", "KeyB", { shiftKey: true, altKey: true }, { bid: null, ask: null, trade: null })).toEqual({ limit: "Buy" });
  setLayout(null);
  // Bare ⌥B and ⌥S stay unbound.
  expect(key("∫", "KeyB", { altKey: true })).toBeNull();
});

test("the magnet takes the bar's open, high, low or close nearest the pointer", () => {
  const row = { t: 0, o: 10, h: 14, l: 9, c: 12, v: 1 };
  expect(magnet(row, 13.4)).toBe(14);
  expect(magnet(row, 11.2)).toBe(12);
  expect(magnet(row, 3)).toBe(9);
});

test("a nudge is a bar sideways or a tick up and down, ten with Shift", () => {
  expect(nudgeOf("ArrowLeft", false, 0.01)).toEqual({ di: -1, dp: 0 });
  expect(nudgeOf("ArrowRight", true, 0.01)).toEqual({ di: 10, dp: 0 });
  expect(nudgeOf("ArrowUp", false, 0.25)).toEqual({ di: 0, dp: 0.25 });
  expect(nudgeOf("ArrowDown", true, 0.25)).toEqual({ di: 0, dp: -2.5 });
  expect(nudgeOf("Enter", false, 0.01)).toBeNull();
});

test("the Coordinates spinner steps a drawing's price one tick on the tick's grid, ten with Shift, at the pane's digits", () => {
  expect(spinText(187, 0.25, 2)).toBe("187.00");
  expect(spinPrice("187.00", true, false, 0.25, 2)).toBe("187.25");
  expect(spinPrice("187.00", false, true, 0.25, 2)).toBe("184.50");
  expect(spinText(187.2, 0.01, 2)).toBe("187.20");
  expect(spinPrice("187.20", true, false, 0.01, 2)).toBe("187.21");
  expect(spinPrice("187.20", true, true, 0.01, 2)).toBe("187.30");
  // Off the grid, a step lands on the next tick that way.
  expect(spinPrice("187.13", true, false, 0.25, 2)).toBe("187.25");
  expect(spinPrice("187.13", false, false, 0.25, 2)).toBe("187.00");
  // A tick finer than the pane's digits is still written whole.
  expect(spinPrice("0.5", true, false, 0.0001, 2)).toBe("0.5001");
  expect(spinPrice("abc", true, false, 0.01, 2)).toBeNull();
});

test("the interval box reads every word, to the kernel's word", () => {
  // What the box named each word.
  const words: [string, string][] = [["5", "5m"], ["12", "12m"], ["1000", "1000m"], ["120", "2h"], ["240", "4h"], ["2h", "2h"], ["1H", "1h"], ["24h", "24h"], ["24H", "24h"], ["5m", "5M"], ["5M", "5M"], ["1d", "D"], ["365D", "365D"], ["W", "W"], ["1w", "W"], ["3W", "3W"], ["52W", "52W"], ["M", "M"], ["1M", "M"], ["12M", "12M"], ["5S", "5s"], ["1s", "1s"], ["30S", "30s"], ["59S", "59s"], ["60", "1h"]];
  for (const [word, tf] of words) expect(parseInterval(word)).toBe(tf);
  for (const refused of ["13M", "1441", "25h", "366D", "53W", "0", "5T", "1Y", "2Y", "60S", "0S", "S5"]) expect(parseInterval(refused)).toBeNull();

  expect(parseInterval("5")).toBe("5m");
  expect(parseInterval("7")).toBe("7m");
  expect(parseInterval("60")).toBe("1h");
  expect(parseInterval("1h")).toBe("1h");
  expect(parseInterval("3H")).toBe("3h");
  expect(parseInterval("D")).toBe("D");
  expect(parseInterval("1d")).toBe("D");
  expect(parseInterval("2D")).toBe("2D");
  expect(parseInterval("2w")).toBe("2W");
  // Uppercased as it is, a lower m is months.
  expect(parseInterval("3m")).toBe("3M");
  expect(parseInterval("1440")).toBe("24h");
  for (const refused of ["", "1T", "100R", "1441", "25H", "366D", "53W", "13M", "0", "1Y", "60S"]) expect(parseInterval(refused)).toBeNull();
});

test("an interval reads in the words and as its box writes it", () => {
  expect(intervalWords("5s")).toBe("5 seconds");
  expect(intervalWords("1s")).toBe("1 second");
  expect(intervalWords("15m")).toBe("15 minutes");
  expect(intervalWords("1h")).toBe("1 hour");
  expect(intervalWords("D")).toBe("1 day");
  expect(intervalWords("3M")).toBe("3 months");
  expect(resolutionOf("5s")).toBe("5S");
  expect([resolutionOf("5m"), resolutionOf("4h"), resolutionOf("D"), resolutionOf("2W"), resolutionOf("Y")]).toEqual(["5", "240", "D", "2W", "12M"]);
});

test("typed on the chart: a letter opens the search, a digit or a comma the interval box; then Enter on 1, 5 is 15m", () => {
  expect(typeToChange("a")).toEqual({ search: "A" });
  expect(typeToChange(",")).toEqual({ interval: "," });
  expect(typeToChange("0")).toBeNull();
  const opened = typeToChange("1");
  expect(opened).toEqual({ interval: "1" });
  expect(parseInterval(`${(opened as { interval: string }).interval}5`)).toBe("15m");
});

test("editing keys: Escape cancels, Delete or Backspace removes, Cmd or Ctrl+C, +X and +V copy, cut and paste", () => {
  const key = (key: string, m: Partial<{ metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean }> = {}) =>
    editAct({ key, code: "", metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...m });
  expect(key("Escape")).toBe("cancel");
  expect(key("Delete")).toBe("delete");
  expect(key("Backspace")).toBe("delete");
  expect(key("c", { metaKey: true })).toBe("copy");
  expect(key("v", { ctrlKey: true })).toBe("paste");
  expect(key("x", { metaKey: true })).toBe("cut");
  expect(key("c")).toBeNull();
  expect(key("v", { metaKey: true, altKey: true })).toBeNull();
});

test("a cursor's press: Cmd-drag on a drawing clones it, a bare drag moves it, Shift on the plot measures", () => {
  expect(pressAct(false, true, true)).toBe("clone");
  expect(pressAct(false, false, true)).toBe("move");
  expect(pressAct(true, false, false)).toBe("measure");
  expect(pressAct(false, false, false)).toBeNull();
});

test("Alt held over a drawing tool is the demonstration cursor; over the cursor tool it is the strip's pick", () => {
  expect(pointerOf(true, true, "cross")).toBe("demonstration");
  expect(pointerOf(true, false, "dot")).toBe("dot");
  expect(pointerOf(false, true, "arrow")).toBe("arrow");
});

test("Shift squares a rectangle or a Gann box on its larger side, and makes an ellipse a circle", () => {
  expect(squared({ x: 0, y: 0 }, { x: 30, y: -10 })).toEqual({ x: 30, y: -30 });
  expect(squared({ x: 10, y: 10 }, { x: 0, y: 14 })).toEqual({ x: 0, y: 20 });
  // An ellipse's third point at half its axis, on the side the pointer is.
  expect(squared({ x: 0, y: 0 }, { x: 40, y: 0 }, { x: 20, y: 7 })).toEqual({ x: 20, y: 20 });
  expect(squared({ x: 0, y: 0 }, { x: 40, y: 0 }, { x: 20, y: -7 })).toEqual({ x: 20, y: -20 });
});

test("Cmd + Eraser cuts a brush stroke where it passes, dropping a lone point", () => {
  const pts = [0, 10, 20, 30, 40, 50, 60].map((x) => ({ x, y: 0 }));
  expect(erased(pts, 30, 0, 5)).toEqual([[0, 1, 2], [4, 5, 6]]);
  expect(erased(pts, 10, 0, 5)).toEqual([[2, 3, 4, 5, 6]]);
  expect(erased(pts, 100, 0, 5)).toEqual([[0, 1, 2, 3, 4, 5, 6]]);
});

test("a text drawing's keys: Enter posts, Shift+Enter breaks, Escape drops; a table's Tab and Shift+Tab move between cells", () => {
  expect(noteKey({ key: "Enter", shiftKey: false }, false)).toBe("post");
  expect(noteKey({ key: "Enter", shiftKey: true }, false)).toEqual({ insert: "\n" });
  expect(noteKey({ key: "Enter", shiftKey: false, isComposing: true }, false)).toBeNull();
  expect(noteKey({ key: "Escape", shiftKey: false }, true)).toBe("cancel");
  expect(noteKey({ key: "Tab", shiftKey: false }, true)).toEqual({ insert: "\t" });
  expect(noteKey({ key: "Tab", shiftKey: true }, true)).toBe("back");
  expect(noteKey({ key: "Tab", shiftKey: false }, false)).toBeNull();
});

test("Snap to indicators: the magnet takes an indicator's value there when it is nearer than the bar's", () => {
  const row = { t: 0, o: 10, h: 12, l: 9, c: 11, v: 0 };
  expect(magnet(row, 10.6)).toBe(11);
  expect(magnet(row, 10.6, [10.55])).toBe(10.55);
});

test("five arrow presses in a burst step twice: one at once, one at the window's end", () => {
  jest.useFakeTimers();
  try {
    const steps: number[] = [];
    const pace = paced(40);
    for (let k = 1; k <= 5; k++) pace(() => steps.push(k));
    expect(steps).toEqual([1]);
    jest.advanceTimersByTime(39);
    expect(steps).toEqual([1]);
    jest.advanceTimersByTime(1);
    expect(steps).toEqual([1, 5]);
    jest.advanceTimersByTime(40);
    pace(() => steps.push(6));
    expect(steps).toEqual([1, 5, 6]);
  } finally {
    jest.useRealTimers();
  }
});

test("a held arrow's repeats step each, unpaced", () => {
  const steps: number[] = [];
  const pace = paced(1000);
  pace(() => steps.push(0));
  for (let k = 1; k <= 30; k++) pace(() => steps.push(k), true);
  expect(steps.length).toBe(31);
});

test("a letter key is the letter it types, so Dvorak's and Cyrillic's work; where Option rewrites it, the key's place", () => {
  setLayout(null);
  const key = (key: string, code: string, m: Partial<{ metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean }> = {}) =>
    keyAct({ key, code, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...m }, 120, QUOTED);
  // Dvorak: T types on QWERTY's K, B on N, F on Y.
  expect(key("T", "KeyK", { shiftKey: true })).toBe("ticket");
  expect(key("B", "KeyN", { shiftKey: true })).toEqual({ market: "Buy" });
  expect(key("f", "KeyY", { altKey: true })).toEqual({ tool: "fib" });
  // QWERTY's K is Dvorak's T, never Shift+K's.
  expect(key("K", "KeyT", { shiftKey: true })).toBeNull();
  // Cyrillic types no Latin letter: the key's place decides.
  expect(key("Е", "KeyT", { shiftKey: true })).toBe("ticket");
  expect(key("р", "KeyH", { altKey: true })).toEqual({ draw: "hline" });
  const edit = (key: string, code: string) => editAct({ key, code, metaKey: true, ctrlKey: false, altKey: false, shiftKey: false });
  expect(edit("с", "KeyC")).toBe("copy");
  expect(edit("ч", "KeyX")).toBe("cut");
  expect(edit("м", "KeyV")).toBe("paste");
  // Dvorak's C sits on QWERTY's I.
  expect(edit("c", "KeyI")).toBe("copy");
  expect(edit("i", "KeyC")).toBeNull();
});

/** The letter each place types, as `navigator.keyboard.getLayoutMap()` answers. */
const layoutOf = (letters: string) => new Map([..."ABCDEFGHIJKLMNOPQRSTUVWXYZ"].map((place, k) => [`Key${place}`, letters[k]!]));
const QWERTY = layoutOf("abcdefghijklmnopqrstuvwxyz");
/** Dvorak: QWERTY's S types O, its B X, its N B, its semicolon S. */
const DVORAK = layoutOf("axje.uidchtnmbrl'poygk,qf;");

test("a trading key is never guessed from the key's QWERTY place: Option+Shift on Dvorak's O (QWERTY's S) sends no Sell", () => {
  const key = (key: string, code: string) => keyAct({ key, code, metaKey: false, ctrlKey: false, altKey: true, shiftKey: true }, 120, QUOTED);
  setLayout(DVORAK);
  expect(key("Ø", "KeyS")).toBeNull();
  expect(key("˛", "KeyB")).toBeNull();
  // Dvorak's B is QWERTY's N.
  expect(key("ˆ", "KeyN")).toEqual({ limit: "Buy" });
  setLayout(QWERTY);
  expect(key("Í", "KeyS")).toEqual({ limit: "Sell" });
  // No layout to ask: no limit, though a drawing key still takes the place.
  setLayout(null);
  expect(key("Í", "KeyS")).toBeNull();
  expect(keyAct({ key: "†", code: "KeyT", metaKey: false, ctrlKey: false, altKey: true, shiftKey: false }, 120, QUOTED)).toEqual({ tool: "trend" });
});

test("Cmd+Shift with C, X or V edits nothing", () => {
  const edit = (key: string, code: string) => editAct({ key, code, metaKey: true, ctrlKey: false, altKey: false, shiftKey: true });
  expect(edit("X", "KeyX")).toBeNull();
  expect(edit("C", "KeyC")).toBeNull();
  expect(edit("V", "KeyV")).toBeNull();
});

test("a sideways swipe over the price axis scales nothing, so Auto stays on; a vertical one zooms as the wheel does", () => {
  expect(axisWheelZoom(0, 0, false)).toBeNull();
  expect(axisWheelZoom(-100, 0, false)).toBeCloseTo(1.1, 9);
});

test("a price-axis press drags the scale with the left button once it leaves the click radius", () => {
  const at = { x: 100, y: 200 };
  expect(axisDragged(0, at, { x: 101, y: 201 }, "mouse")).toBe(false);
  expect(axisDragged(0, at, { x: 102, y: 203 }, "mouse")).toBe(false);
  expect(axisDragged(0, at, { x: 100, y: 204 }, "mouse")).toBe(true);
  expect(axisDragged(0, at, { x: 103, y: 197 }, "mouse")).toBe(true);
  // A right-click carried onto its menu, a middle press.
  expect(axisDragged(2, at, { x: 80, y: 260 }, "mouse")).toBe(false);
  expect(axisDragged(1, at, { x: 100, y: 260 }, "mouse")).toBe(false);
});

test("a finger's click radius is wider than a mouse's or a pen's", () => {
  expect([slop("mouse"), slop("pen"), slop("touch")]).toEqual([4, 4, 10]);
  const at = { x: 100, y: 200 };
  // A finger's 6 px roll on lifting is still a tap; a mouse's is a drag.
  expect(axisDragged(0, at, { x: 106, y: 200 }, "touch")).toBe(false);
  expect(axisDragged(0, at, { x: 106, y: 200 }, "mouse")).toBe(true);
  expect(axisDragged(0, at, { x: 100, y: 210 }, "touch")).toBe(true);
});

test("Alt held is its keys' word, any other key's none, and a blur lets it go", () => {
  const target = new EventTarget();
  const said: boolean[] = [];
  const stop = holdAlt(target, (held) => said.push(held));
  const key = (type: string, key: string) => target.dispatchEvent(Object.assign(new Event(type), { key }));
  key("keydown", "Alt");
  key("keydown", "a");
  key("keyup", "Alt");
  key("keydown", "Alt");
  target.dispatchEvent(new Event("blur"));
  expect(said).toEqual([true, false, true, false]);
  stop();
  key("keydown", "Alt");
  expect(said).toHaveLength(4);
});

test("a reshape's ask is read once it rests, never per move, and its end drops the wait", () => {
  const armed = new Map<number, () => void>();
  let n = 0;
  const timers = { set: (run: () => void) => (armed.set(++n, run), n), clear: (at: unknown) => void armed.delete(at as number) };
  const landed: (string | null)[] = [];
  const ask = resting(50, (one) => landed.push(one), timers);
  for (const at of ["a=1", "a=2", "a=3", "a=3"]) ask(at);
  expect(landed).toEqual([]);
  expect([...armed.keys()]).toEqual([3]);
  armed.get(3)!();
  expect(landed).toEqual(["a=3"]);
  ask("a=4");
  ask(null);
  expect(armed.size).toBe(0);
  expect(landed).toEqual(["a=3", null]);
  ask(null);
  expect(landed).toEqual(["a=3", null]);
});

test("a held key repeats only what moves the view: an order, a tool or a toggle fires once", () => {
  setLayout(null);
  const held = (key: string, code: string, m: Partial<{ metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean }> = {}) =>
    keyAct({ key, code, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, repeat: true, ...m }, 120, QUOTED);
  // Held, not null: the pane still takes the repeat, so its letter never falls through to the symbol search.
  expect(held("B", "KeyB", { shiftKey: true })).toBe("held");
  expect(held("S", "KeyS", { shiftKey: true, altKey: true })).toBe("held");
  expect(held("T", "KeyT", { shiftKey: true })).toBe("held");
  expect(held("f", "KeyF", { altKey: true })).toBe("held");
  expect(held("a", "KeyA", { altKey: true })).toBe("held");
  expect(held("˙", "KeyH", { ctrlKey: true, altKey: true })).toBe("held");
  expect(held("ArrowUp", "ArrowUp", { altKey: true, shiftKey: true })).toBe("held");
  expect(held("q", "KeyQ")).toBeNull();
  expect(held("ArrowLeft", "ArrowLeft")).toEqual({ pan: -1 });
  expect(held("ArrowUp", "ArrowUp", { metaKey: true })).toEqual({ zoom: 1.25 });
  expect(held("ArrowRight", "ArrowRight", { shiftKey: true })).toEqual({ cross: 1 });
});
