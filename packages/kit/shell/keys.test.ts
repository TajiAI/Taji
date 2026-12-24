import { afterAll, beforeAll, expect, test } from "bun:test";
import { bindKeys, doubleTap, enter, forwardKey, forwards, type Keys, rove, rowAct } from "./keys";
import { keyChips, keyText, mac, setKeymap } from "./keymap";

// bun test has no DOM: a bare EventTarget stands in for the window.
const g = globalThis as unknown as Record<string, unknown>;
const saved = { window: g.window, navigator: g.navigator };
const calls: string[] = [];
let unbind = () => {};
/** The layout holds one chart: chartStep finds no other. */
let lone = false;
/** An overlay is open: escape closes it. */
let overlay = true;

const handlers: Keys = {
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
  chartStep: (step, onChart) => (calls.push(`chart ${step}${onChart ? " from a chart" : ""}`), lone === false),
  autoTimeframe: () => calls.push("auto timeframe"),
  escape: () => (calls.push("escape"), overlay),
  keep: () => calls.push("keep"),
  editOrder: () => calls.push("edit order"),
};

beforeAll(() => {
  g.window = new EventTarget();
  Object.defineProperty(globalThis, "navigator", { value: { platform: "MacIntel" }, configurable: true });
  unbind = bindKeys(handlers);
});

afterAll(() => {
  unbind();
  g.window = saved.window;
  Object.defineProperty(globalThis, "navigator", { value: saved.navigator, configurable: true });
});

const press = (key: string, mods: { metaKey?: boolean; shiftKey?: boolean; altKey?: boolean; code?: string; isComposing?: boolean; keyCode?: number; repeat?: boolean } = {}, tag = "BODY", taken = false) => {
  calls.length = 0;
  const event = Object.assign(new Event("keydown", { cancelable: true }), {
    key,
    metaKey: false,
    ctrlKey: false,
    altKey: false,
    shiftKey: false,
    code: "",
    ...mods,
  });
  // `CHART` is a chart's plot, `.chart`; `SCREENER` an element inside the screener; `TICKET` inside `[data-eid="tk"]`; else `tag` is the element's tag.
  const own = (part: string) => (tag === "SCREENER" ? part === '[data-eid="screener"]' : tag === "TICKET" ? part === '[data-eid="tk"]' : part === tag.toLowerCase());
  const target = {
    tagName: tag,
    closest: (selector: string) => (selector.split(",").some((part) => own(part.trim())) ? target : null),
    matches: (selector: string) => tag === "CHART" && selector === ".chart",
  };
  Object.defineProperty(event, "target", { value: target });
  if (taken) event.preventDefault();
  (g.window as EventTarget).dispatchEvent(event);
  return { calls: [...calls], prevented: event.defaultPrevented };
};

test("a bare 1, 9 or comma typed on a chart's plot opens the interval box with it; 0 is nothing", () => {
  expect(press("1", {}, "CHART")).toEqual({ calls: ["interval 1"], prevented: true });
  expect(press("9", {}, "CHART").calls).toEqual(["interval 9"]);
  expect(press(",", {}, "CHART")).toEqual({ calls: ["interval ,"], prevented: true });
  expect(press("0", {}, "CHART")).toEqual({ calls: [], prevented: false });
});

test("a bare digit or comma off the plot does nothing (WCAG 2.1.4: a bare key acts only where its widget has focus)", () => {
  for (const tag of ["BODY", "H1", "SCREENER"]) {
    expect(press("1", {}, tag), tag).toEqual({ calls: [], prevented: false });
    expect(press(",", {}, tag), tag).toEqual({ calls: [], prevented: false });
  }
});

test("a bare / opens the indicators; typed in a field it stays the field's", () => {
  expect(press("/")).toEqual({ calls: ["indicators"], prevented: true });
  expect(press("/", {}, "INPUT")).toEqual({ calls: [], prevented: false });
});

test("a digit typed in a field or the pane ticket stays there", () => {
  expect(press("1", {}, "INPUT")).toEqual({ calls: [], prevented: false });
  expect(press("1", {}, "TICKET")).toEqual({ calls: [], prevented: false });
  expect(press("/", {}, "TICKET")).toEqual({ calls: [], prevented: false });
});

test("⌘⇧T alone is the symbol, ⌘K never; ⌘\\ by its physical key splits, a bare \\ and a bare . nothing", () => {
  expect(press("T", { metaKey: true, shiftKey: true }).calls).toEqual(["symbol"]);
  expect(press("k", { metaKey: true }).calls).not.toContain("symbol");
  expect(press("#", { metaKey: true, code: "Backslash" })).toEqual({ calls: ["split right"], prevented: true });
  expect(press("\\")).toEqual({ calls: [], prevented: false });
  expect(press(".")).toEqual({ calls: [], prevented: false });
});

test("⌘⇧L, a bare L and ⌘L do nothing", () => {
  expect(press("L", { metaKey: true, shiftKey: true })).toEqual({ calls: [], prevented: false });
  expect(press("l").calls).toEqual([]);
  expect(press("l", { metaKey: true })).toEqual({ calls: [], prevented: false });
});

test("⌘Z undoes, ⌘⇧Z redoes, ⌘K is the prompt; a bare Z nothing", () => {
  expect(press("z", { metaKey: true })).toEqual({ calls: ["undo"], prevented: true });
  expect(press("Z", { metaKey: true, shiftKey: true })).toEqual({ calls: ["redo"], prevented: true });
  expect(press("k", { metaKey: true }).calls).toEqual(["prompt"]);
  expect(press("z")).toEqual({ calls: [], prevented: false });
});

test("a letter binding reads the printed Latin letter, else the physical key's: a Cyrillic layout's ⌘K, ⌘Z, ⌘⇧T; an AZERTY ⌘Z by its letter", () => {
  expect(press("л", { metaKey: true, code: "KeyK" }).calls).toEqual(["prompt"]);
  expect(press("я", { metaKey: true, code: "KeyZ" }).calls).toEqual(["undo"]);
  expect(press("Е", { metaKey: true, shiftKey: true, code: "KeyT" }).calls).toEqual(["symbol"]);
  expect(press("z", { metaKey: true, code: "KeyW" }).calls).toEqual(["undo"]);
  expect(press("j", { metaKey: true, code: "KeyZ" }).calls).toEqual([]);
  expect(press("®", { metaKey: true, altKey: true, code: "KeyR" }).calls).toEqual(["revert"]);
  expect(press("©", { metaKey: true, altKey: true, code: "KeyG" }).calls).toEqual(["show table"]);
  expect(press("√", { metaKey: true, altKey: true, code: "KeyV" }).calls).toEqual(["versions"]);
  expect(press("Ω", { metaKey: true, altKey: true, code: "KeyZ" }).calls).toEqual([]);
});

test("⌘Z in a field is the field's own undo", () => {
  expect(press("z", { metaKey: true }, "INPUT")).toEqual({ calls: [], prevented: false });
});

test("⌘⌥B shows the dock by its physical key, ⌘B the left bar; ⇧⌘B and a bare B nothing", () => {
  expect(press("∫", { metaKey: true, altKey: true, code: "KeyB" })).toEqual({ calls: ["dock"], prevented: true });
  expect(press("b", { metaKey: true, code: "KeyB" })).toEqual({ calls: ["bar"], prevented: true });
  expect(press("B", { metaKey: true, shiftKey: true, code: "KeyB" })).toEqual({ calls: [], prevented: false });
  expect(press("b", { code: "KeyB" })).toEqual({ calls: [], prevented: false });
});

test("⌘⌥→ and ⌘⌥← step the layout; ⌘→ and a bare → nothing", () => {
  expect(press("ArrowRight", { metaKey: true, altKey: true })).toEqual({ calls: ["layout 1"], prevented: true });
  expect(press("ArrowLeft", { metaKey: true, altKey: true }).calls).toEqual(["layout -1"]);
  expect(press("ArrowRight", { metaKey: true })).toEqual({ calls: [], prevented: false });
  expect(press("ArrowRight")).toEqual({ calls: [], prevented: false });
});

test("⌘Y redoes as ⌘⇧Z does; a bare Y nothing", () => {
  expect(press("y", { metaKey: true })).toEqual({ calls: ["redo"], prevented: true });
  expect(press("y")).toEqual({ calls: [], prevented: false });
});

test("⇧F is fullscreen; ⌘S keeps the shown answer, not the page; a bare F does nothing", () => {
  expect(press("F", { shiftKey: true, code: "KeyF" })).toEqual({ calls: ["fullscreen"], prevented: true });
  expect(press("s", { metaKey: true, code: "KeyS" })).toEqual({ calls: ["keep"], prevented: true });
  expect(press("f", { code: "KeyF" })).toEqual({ calls: [], prevented: false });
});

test("⌥A is the focused chart's Create alert; the plot's own ⌥A, taken there, is left alone", () => {
  expect(press("å", { altKey: true, code: "KeyA" })).toEqual({ calls: ["alert"], prevented: true });
  expect(press("å", { altKey: true, code: "KeyA" }, "BODY", true)).toEqual({ calls: [], prevented: true });
  expect(press("Å", { altKey: true, shiftKey: true, code: "KeyA" })).toEqual({ calls: [], prevented: false });
});

test("⇧T off the plot is the watched chart's order ticket; the plot's own, taken there, is left alone, and a field's T is the field's", () => {
  expect(press("T", { shiftKey: true, code: "KeyT" })).toEqual({ calls: ["ticket"], prevented: true });
  expect(press("T", { shiftKey: true, code: "KeyT" }, "CHART", true)).toEqual({ calls: [], prevented: true });
  expect(press("T", { shiftKey: true, code: "KeyT" }, "INPUT")).toEqual({ calls: [], prevented: false });
  expect(press("T", { shiftKey: true, code: "KeyT" }, "TICKET")).toEqual({ calls: [], prevented: false });
});

test("a key the focused pane already took, or one typed in a field, is left alone", () => {
  expect(press("F", { shiftKey: true, code: "KeyF" }, "BODY", true).calls).toEqual([]);
});

test("inside the screener the chart's undo and redo are not the chart's; ⌘K still is", () => {
  expect(press("z", { metaKey: true }, "SCREENER")).toEqual({ calls: [], prevented: false });
  expect(press("z", { metaKey: true, shiftKey: true }, "SCREENER")).toEqual({ calls: [], prevented: false });
  expect(press("y", { metaKey: true }, "SCREENER")).toEqual({ calls: [], prevented: false });
  expect(press("k", { metaKey: true }, "SCREENER")).toEqual({ calls: ["prompt"], prevented: true });
});

test("NumPad / opens the indicators as / does", () => {
  expect(press("/", { code: "NumpadDivide" })).toEqual({ calls: ["indicators"], prevented: true });
});

test("⌥↵ maximizes the chart; ⌘↵ and a bare ↵ nothing", () => {
  expect(press("Enter", { altKey: true })).toEqual({ calls: ["maximize"], prevented: true });
  expect(press("Enter", { metaKey: true })).toEqual({ calls: [], prevented: false });
  expect(press("Enter")).toEqual({ calls: [], prevented: false });
});

test("F6 and ⇧F6 on a chart's plot step the charts, and from anywhere else outside a field reach one; Tab is the browser's", () => {
  expect(press("F6", {}, "CHART")).toEqual({ calls: ["chart 1 from a chart"], prevented: true });
  expect(press("F6", { shiftKey: true }, "CHART")).toEqual({ calls: ["chart -1 from a chart"], prevented: true });
  expect(press("F6", {}, "H1")).toEqual({ calls: ["chart 1"], prevented: true });
  expect(press("F6", { shiftKey: true })).toEqual({ calls: ["chart -1"], prevented: true });
  expect(press("F6", {}, "INPUT")).toEqual({ calls: [], prevented: false });
  expect(press("Tab", {}, "CHART")).toEqual({ calls: [], prevented: false });
  expect(press("Tab", { shiftKey: true }, "CHART")).toEqual({ calls: [], prevented: false });
});

test("F6 on a lone chart finds no other chart and is left to the browser", () => {
  lone = true;
  expect(press("F6", {}, "CHART")).toEqual({ calls: ["chart 1 from a chart"], prevented: false });
  lone = false;
});

test("F6 has one owner: Base UI's toast stack, listening on the window first, never takes it while the chart step is bound, and takes it once that row moves", () => {
  const toast = (event: Event) => {
    if ((event as KeyboardEvent).key !== "F6") return;
    event.preventDefault();
    calls.push("toast");
  };
  unbind();
  (g.window as EventTarget).addEventListener("keydown", toast);
  unbind = bindKeys(handlers);
  try {
    expect(press("F6", {}, "CHART")).toEqual({ calls: ["chart 1 from a chart"], prevented: true });
    expect(press("F6", { shiftKey: true }, "H1")).toEqual({ calls: ["chart -1"], prevented: true });
    lone = true;
    expect(press("F6", {}, "CHART")).toEqual({ calls: ["chart 1 from a chart"], prevented: false });
    lone = false;
    expect(press("F6", {}, "INPUT")).toEqual({ calls: ["toast"], prevented: true });
    setKeymap({ chartNext: "⌘ ⌥ K" });
    expect(press("F6", {}, "CHART")).toEqual({ calls: ["toast"], prevented: true });
  } finally {
    setKeymap({});
    lone = false;
    (g.window as EventTarget).removeEventListener("keydown", toast);
    unbind();
    unbind = bindKeys(handlers);
  }
});

test("Esc closes the topmost overlay; with none open it is left alone", () => {
  expect(press("Escape")).toEqual({ calls: ["escape"], prevented: true });
  overlay = false;
  expect(press("Escape")).toEqual({ calls: ["escape"], prevented: false });
  overlay = true;
});

test("Esc the chart took (a tool, draft or measure cancelled, a drawing deselected) is not also the overlay's", () => {
  expect(press("Escape", {}, "BODY", true)).toEqual({ calls: [], prevented: true });
});

test("Esc typed in a field or dialog, or during IME composition, stays theirs", () => {
  expect(press("Escape", {}, "INPUT")).toEqual({ calls: [], prevented: false });
  expect(press("Escape", {}, "TEXTAREA")).toEqual({ calls: [], prevented: false });
  expect(press("Escape", { isComposing: true })).toEqual({ calls: [], prevented: false });
  expect(press("Escape", { keyCode: 229 })).toEqual({ calls: [], prevented: false });
});

test("Esc with a modifier closes nothing", () => {
  expect(press("Escape", { shiftKey: true })).toEqual({ calls: [], prevented: false });
  expect(press("Escape", { metaKey: true })).toEqual({ calls: [], prevented: false });
});

test("a shortcut reads in Mac glyphs on a Mac, elsewhere in words joined by ' + '", () => {
  for (const keys of ["⌘ V", "⌥ A", "⌥ ⇧ B", "⇧ T", "⌥ ⌘ Q", "⌘ Double click"]) expect(keyText(keys, true)).toBe(keys);
  expect(keyText("⌘ V", false)).toBe("Ctrl + V");
  expect(keyText("⌥ A", false)).toBe("Alt + A");
  expect(keyText("⌥ ⇧ B", false)).toBe("Alt + Shift + B");
  expect(keyText("⇧ T", false)).toBe("Shift + T");
  expect(keyText("⇧T", false)).toBe("Shift + T");
  expect(keyText("⇧Esc", false)).toBe("Shift + Esc");
  expect(keyText("⌥ ⌘ Q", false)).toBe("Ctrl + Alt + Q");
  expect(keyText("⌃ ⌥ H", false)).toBe("Ctrl + Alt + H");
  expect(keyText("⌥ ↵", false)).toBe("Alt + Enter");
  expect(keyText("⌫", false)).toBe("Backspace");
  expect(keyText("⌘ Double click", false)).toBe("Ctrl + Double click");
  expect(keyText("Double click", false)).toBe("Double click");
});

test("a key's chips: one per modifier, its glyph on a Mac and its word elsewhere, then the rest as one", () => {
  expect(keyChips("⌘ ⇧ Z", true)).toEqual(["⌘", "⇧", "Z"]);
  expect(keyChips("⌘ ⇧ Z", false)).toEqual(["Ctrl", "Shift", "Z"]);
  expect(keyChips("⌥ ⌘ S", false)).toEqual(["Ctrl", "Alt", "S"]);
  expect(keyChips("⌘ Double click", true)).toEqual(["⌘", "Double click"]);
  expect(keyChips("⌘ Double tap", false)).toEqual(["Ctrl", "Double tap"]);
  expect(keyChips("Double click", true)).toEqual(["Double click"]);
  expect(keyChips("⌥ ↵", true)).toEqual(["⌥", "↵"]);
  expect(keyChips("⌥ ↵", false)).toEqual(["Alt", "Enter"]);
});

test("the command key tapped twice is a double tap; slow, held or spread taps are not", () => {
  let now = 0;
  const tap = (taps: ReturnType<typeof doubleTap>, held: number, gap = 0) => {
    now += gap;
    taps.down("Meta");
    now += held;
    return taps.up("Meta");
  };
  const quick = doubleTap(() => now, true);
  expect([tap(quick, 80), tap(quick, 80, 150)]).toEqual([false, true]);
  // A third tap starts over.
  expect(tap(quick, 80, 100)).toBe(false);
  const held = doubleTap(() => now, true);
  expect([tap(held, 80), tap(held, 350, 50)]).toEqual([false, false]);
  const spread = doubleTap(() => now, true);
  expect([tap(spread, 80), tap(spread, 80, 400)]).toEqual([false, false]);
});

test("⌘ with a key between, or the window's blur between the taps, is no double tap", () => {
  const chord = doubleTap(() => 0, true);
  chord.down("Meta");
  chord.up("Meta");
  chord.down("Meta");
  chord.down("k");
  expect(chord.up("Meta")).toBe(false);
  const away = doubleTap(() => 0, true);
  away.down("Meta");
  away.up("Meta");
  // ⌘Tab: the window blurs on the second ⌘ and hears no keyup until it is back.
  away.down("Meta");
  away.reset();
  expect(away.up("Meta")).toBe(false);
});

test("a double tap is Meta on a Mac and Control elsewhere; the other key does nothing", () => {
  const twice = (taps: ReturnType<typeof doubleTap>, key: string) => {
    taps.down(key);
    taps.up(key);
    taps.down(key);
    return taps.up(key);
  };
  expect(twice(doubleTap(() => 0, true), "Meta")).toBe(true);
  expect(twice(doubleTap(() => 0, true), "Control")).toBe(false);
  expect(twice(doubleTap(() => 0, false), "Control")).toBe(true);
  expect(twice(doubleTap(() => 0, false), "Meta")).toBe(false);
});

const lift = (key: string) => {
  calls.length = 0;
  (g.window as EventTarget).dispatchEvent(Object.assign(new Event("keyup"), { key }));
  return [...calls];
};

test("the window's ⌘ double tap toggles the auto timeframe; ⌘K or a blur between the taps does not", () => {
  press("Meta", { metaKey: true });
  lift("Meta");
  press("Meta", { metaKey: true });
  expect(lift("Meta")).toEqual(["auto timeframe"]);
  press("Meta", { metaKey: true });
  lift("Meta");
  press("Meta", { metaKey: true });
  press("k", { metaKey: true });
  expect(lift("Meta")).toEqual([]);
  press("Meta", { metaKey: true });
  lift("Meta");
  press("Meta", { metaKey: true });
  (g.window as EventTarget).dispatchEvent(new Event("blur"));
  expect(lift("Meta")).toEqual([]);
});

const forwarded = (init: KeyboardEventInit) => {
  calls.length = 0;
  forwardKey(init);
  return [...calls];
};

test("⌥1–⌥9 click the dock's app at that place by the physical key; ⌥0 and ⌘⌥1 nothing", () => {
  expect(press("¡", { altKey: true, code: "Digit1" })).toEqual({ calls: ["dock 1"], prevented: true });
  expect(press("ª", { altKey: true, code: "Digit9" })).toEqual({ calls: ["dock 9"], prevented: true });
  expect(press("º", { altKey: true, code: "Digit0" })).toEqual({ calls: [], prevented: false });
  expect(press("¡", { metaKey: true, altKey: true, code: "Digit1" })).toEqual({ calls: [], prevented: false });
});

test("⌘⇧V turns voice on or off from a field and a plot too, taking the key; a fenced dialog leaves it, and a bare t is a letter", () => {
  const voice = { metaKey: true, shiftKey: true, code: "KeyV" };
  expect(press("V", voice)).toEqual({ calls: ["voice"], prevented: true });
  expect(press("V", voice, "TEXTAREA")).toEqual({ calls: ["voice"], prevented: true });
  expect(press("V", voice, "INPUT")).toEqual({ calls: ["voice"], prevented: true });
  expect(press("V", voice, "CHART")).toEqual({ calls: ["voice"], prevented: true });
  expect(press("V", voice, "TICKET")).toEqual({ calls: [], prevented: false });
  expect(press("v", { metaKey: true, code: "KeyV" }).calls).toEqual([]);
  expect(press("t", { code: "KeyT" })).toEqual({ calls: [], prevented: false });
});

test("a held ⌘⇧V turns voice over once: the repeats are taken and run nothing", () => {
  expect(press("V", { metaKey: true, shiftKey: true, code: "KeyV", repeat: false })).toEqual({ calls: ["voice"], prevented: true });
  expect(press("V", { metaKey: true, shiftKey: true, code: "KeyV", repeat: true })).toEqual({ calls: [], prevented: true });
});

test("a forwarded key reaches the window's bindings: the symbol, the prompt, the pane's Ask, indicators, Create alert, the ticket, dock, left bar, maximize, fullscreen and Esc", () => {
  expect(forwarded({ key: "T", code: "KeyT", metaKey: true, shiftKey: true })).toEqual(["symbol"]);
  expect(forwarded({ key: "k", code: "KeyK", metaKey: true })).toEqual(["prompt"]);
  expect(forwarded({ key: "K", code: "KeyK", metaKey: true, shiftKey: true })).toEqual(["ask pane"]);
  expect(forwarded({ key: "/" })).toEqual(["indicators"]);
  // A frame never opens the microphone: ⌘⇧V needs focus outside it.
  expect(forwarded({ key: "V", code: "KeyV", metaKey: true, shiftKey: true })).toEqual([]);
  // A framed plugin never seats nor toggles a pane through the window's token.
  expect(forwarded({ key: "®", code: "KeyR", metaKey: true, altKey: true })).toEqual([]);
  expect(forwarded({ key: "©", code: "KeyG", metaKey: true, altKey: true })).toEqual([]);
  expect(forwarded({ key: "å", code: "KeyA", altKey: true })).toEqual(["alert"]);
  expect(forwarded({ key: "∫", code: "KeyB", metaKey: true, altKey: true })).toEqual(["dock"]);
  expect(forwarded({ key: "b", code: "KeyB", metaKey: true })).toEqual(["bar"]);
  expect(forwarded({ key: "Enter", altKey: true })).toEqual(["maximize"]);
  expect(forwarded({ key: "w", code: "KeyW", metaKey: true })).toEqual(["close pane"]);
  expect(forwarded({ key: "w", code: "KeyW", metaKey: true, repeat: true })).toEqual([]);
  expect(forwarded({ key: "F", code: "KeyF", shiftKey: true })).toEqual(["fullscreen"]);
  expect(forwarded({ key: "T", code: "KeyT", shiftKey: true })).toEqual(["ticket"]);
  expect(forwarded({ key: "Escape" })).toEqual(["escape"]);
  expect(forwarded({ key: "5" })).toEqual([]);
  expect(forwarded({ key: "," })).toEqual([]);
});

test("a forwarded key reaches no edit and nothing that reads the focused element: undo, redo, layout steps, F6", () => {
  for (const init of [
    { key: "z", code: "KeyZ", metaKey: true },
    { key: "Z", code: "KeyZ", metaKey: true, shiftKey: true },
    { key: "y", code: "KeyY", metaKey: true },
    { key: "ArrowRight", metaKey: true, altKey: true },
    { key: "F6" },
  ]) {
    expect(forwarded(init)).toEqual([]);
  }
});

test("a forwarded key dispatches no DOM event, and with no keymap bound reaches nothing", () => {
  let heard = 0;
  const count = () => void heard++;
  (g.window as EventTarget).addEventListener("keydown", count);
  forwarded({ key: "k", code: "KeyK", metaKey: true });
  (g.window as EventTarget).removeEventListener("keydown", count);
  expect(heard).toBe(0);
  unbind();
  expect(forwarded({ key: "k", code: "KeyK", metaKey: true })).toEqual([]);
});

test("Enter is the user's act, but the Enter that confirms an IME's composition is the IME's", () => {
  expect(enter({ key: "Enter", keyCode: 13 })).toBe(true);
  expect(enter({ key: "Enter", keyCode: 13, nativeEvent: { isComposing: false } })).toBe(true);
  expect(enter({ key: "Enter", keyCode: 13, isComposing: true })).toBe(false);
  expect(enter({ key: "Enter", keyCode: 13, nativeEvent: { isComposing: true } })).toBe(false);
  expect(enter({ key: "Enter", keyCode: 229 })).toBe(false);
  expect(enter({ key: "a", keyCode: 65 })).toBe(false);
});

test("a row with an act is a tab stop and Enter or Space on the row itself runs it; no act, another key, or a control inside's key does nothing", () => {
  expect(rowAct(undefined)).toEqual({});
  let acted = 0;
  const { tabIndex, onKeyDown } = rowAct(() => void acted++);
  const press = (key: string, own = true) => {
    const row = {};
    const event = { key, target: own ? row : {}, currentTarget: row, prevented: false, preventDefault: () => void (event.prevented = true) };
    onKeyDown!(event);
    return event.prevented;
  };
  expect(tabIndex).toBe(0);
  expect([press("Enter"), press(" ")]).toEqual([true, true]);
  expect(acted).toBe(2);
  expect([press("a"), press("Enter", false)]).toEqual([false, false]);
  expect(acted).toBe(2);
});

test("a framed pane forwards a window key but from a dialog or the ticket, and any other key but from a field too", () => {
  const at = (inside: string | null) => ({ closest: (selector: string) => (inside && selector.split(", ").includes(inside) ? {} : null) }) as unknown as Element;
  const press = (key: string, code: string, m: Partial<KeyboardEvent> = {}) => ({ key, code, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...(mac() ? { metaKey: true } : { ctrlKey: true }), ...m });
  const close = press("w", "KeyW");
  expect([forwards(close, at(null)), forwards(close, at("textarea")), forwards(close, at('[role="dialog"]:not([data-eid="shortcuts"])')), forwards(close, at('[data-eid="tk"]'))]).toEqual([true, true, false, false]);
  // ⌘Z in a field is the field's undo, never the chart's.
  const undo = press("z", "KeyZ");
  expect([forwards(undo, at(null)), forwards(undo, at("textarea")), forwards(undo, at("[contenteditable]"))]).toEqual([true, false, false]);
  const bare = press("a", "KeyA", { metaKey: false, ctrlKey: false });
  expect([forwards(bare, at(null)), forwards(bare, at("textarea")), forwards(bare, at('[role="alertdialog"]')), forwards(bare, null)]).toEqual([true, false, false, true]);
});

test("rove steps a list by ↑/↓ without wrapping, Home/End to its ends, and ignores other keys", () => {
  expect(rove("ArrowDown", 0, 3)).toBe(1);
  expect(rove("ArrowDown", 2, 3)).toBe(2);
  expect(rove("ArrowUp", 0, 3)).toBe(0);
  expect(rove("ArrowUp", 2, 3)).toBe(1);
  expect(rove("Home", 2, 3)).toBe(0);
  expect(rove("End", 0, 3)).toBe(2);
  expect(rove("Tab", 0, 3)).toBeNull();
  expect(rove("ArrowDown", 0, 0)).toBeNull();
});
