// The page's one keyboard listener: the global keys of the Keyboard shortcuts panel, by the live keymap (`keymap.ts`).
// A bare digit or comma typed on a chart's plot opens its interval box, the command key is app-level, and tapped twice alone
// (⌘ on a Mac, Ctrl elsewhere) it toggles the focused chart's auto timeframe. A key
// the focused pane took (`plugins/chart/ui/gesture.ts` keyAct) arrives prevented and is left alone.
import { is, keysOf, mac, WINDOW_KEYS } from "./keymap";

/** A bare key typed on a chart's plot: a letter opens the symbol search holding it, a digit 1-9 or a comma the interval box. */
export function typeToChange(key: string): { search: string } | { interval: string } | null {
  if (/^[a-z]$/i.test(key)) return { search: key.toUpperCase() };
  if (/^[1-9,]$/.test(key)) return { interval: key };
  return null;
}

/** Enter as the user's act: the Enter that confirms an IME's composition is the IME's (`isComposing`, React's on its
 *  `nativeEvent`; 229 where the engine has already cleared it). */
export function enter(event: { key: string; keyCode?: number; isComposing?: boolean; nativeEvent?: { isComposing: boolean } }): boolean {
  return event.key === "Enter" && !(event.nativeEvent ?? event).isComposing && event.keyCode !== 229;
}

/** A row that acts as a button, spread beside its `onClick`: a tab stop whose Enter or Space, pressed on the row itself
 *  (a control inside keeps its own keys), runs `run`; with no `run` the row stays inert. */
export function rowAct(run: (() => void) | undefined): { tabIndex?: 0; onKeyDown?: (event: Parameters<typeof enter>[0] & { target: unknown; currentTarget: unknown; preventDefault(): void }) => void } {
  if (!run) return {};
  return {
    tabIndex: 0,
    onKeyDown: (event) => {
      if (event.target !== event.currentTarget || !(enter(event) || event.key === " ")) return;
      event.preventDefault();
      run();
    },
  };
}

/** A roving list's next index for `key` from `at` among `count` rows: ↑/↓ a step, stopping at the ends; Home/End the
 *  first and the last; null for any other key. */
export function rove(key: string, at: number, count: number): number | null {
  if (count === 0) return null;
  if (key === "ArrowDown") return Math.min(at + 1, count - 1);
  if (key === "ArrowUp") return Math.max(at - 1, 0);
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  return null;
}

export type Keys = {
  /** Bare `1`–`9` or `,` (`typeToChange`) typed on a chart's plot: the focused chart's interval box, opened with the key. */
  interval: (key: string) => void;
  /** ⌘⇧T: the toolbar's symbol search. */
  symbol: () => void;
  /** ⌘K: the composer shown and focused (the conversation's when it is on screen). */
  prompt: () => void;
  /** ⌘⇧K: the focused pane's Ask, as its head's button. */
  askPane: () => void;
  /** ⌘⌥G: the focused faulted pane's stored rows, or back to its fault, as its fault view's Show as table. */
  showTable: () => void;
  /** ⌘⌥R: the focused written tool seated at its newest older version that runs, as a fault view's Revert. */
  revert: () => void;
  /** ⌘⌥V: the focused written tool's versions, as its trigger's menu. */
  versions: () => void;
  /** Bare `/`: the focused chart's Indicators. */
  indicators: () => void;
  /** Voice on or off, from anywhere a fenced dialog does not hold the key, fields and plots included. */
  voice: () => void;
  /** ⌥A off the plot (the plot's own takes it there, at the crosshair): the focused chart's Create alert. */
  alert: () => void;
  /** ⇧T off the plot (the plot's own takes it there): the order ticket on the chart the window watches. */
  ticket: () => void;
  /** ⌘Z: the kernel's undo of the last chart edit. */
  undo: () => void;
  /** ⌘⇧Z, or ⌘Y: its redo. */
  redo: () => void;
  /** ⇧F: fullscreen, or back. */
  fullscreen: () => void;
  /** ⌘⌥B: the dock shown, focus on its first app. */
  dock: () => void;
  /** ⌥1–⌥9 (by physical key): the dock's app at that place, clicked. */
  dockApp: (place: number) => void;
  /** ⌘B: the left bar open or closed. */
  bar: () => void;
  /** ⌘⌥→ / ⌘⌥←: the desk's next or previous layout. */
  layoutStep: (step: 1 | -1) => void;
  /** ⌥↵ (Toggle maximize chart): the focused chart alone on the canvas, or back. */
  maximize: () => void;
  /** ⌘W: the focused pane closed; nothing with none focused. */
  closePane: () => void;
  /** ⌘\: a new pane of the focused pane's kind on its right; nothing with none focused. */
  splitRight: () => void;
  /** ⌘T: a new layout, as the layout tabs' `+` makes. */
  newLayout: () => void;
  /** ⌘, (macOS's settings key): Connections, the app's settings. */
  settings: () => void;
  /** ⌘⇧C: the Catalog page. */
  catalog: () => void;
  /** ⌘/, or a bare ?: the shortcuts sheet open, or closed again. */
  shortcuts: () => void;
  /** ⌘N (a chat app's new chat): a new conversation on the desk shown. */
  newConversation: () => void;
  /** ⌘F: the left bar's search, the bar shown. */
  search: () => void;
  /** F6 / ⇧F6: from a chart's plot (`onChart`) the layout's next or previous chart focused, from anywhere else its first or
   *  last; false where there is none. */
  chartStep: (step: 1 | -1, onChart: boolean) => boolean;
  /** ⌘ (Ctrl off a Mac) tapped twice: the focused chart's auto timeframe on or off. */
  autoTimeframe: () => void;
  /** Esc, once nothing nearer took it (a field, a popup, the chart's own cancel): the topmost overlay closed; false where none is open. */
  escape: () => boolean;

  /** ⌘E: the open approval's order into the ticket, as its Edit in ticket; nothing with none. */
  editOrder: () => void;

  /** ⌘S, from a field too: the shown answer docked on the desk; nothing with none. */
  keep: () => void;
};

/** A dialog, an alertdialog and the ticket (floating or pane) and Confirm keep every key, the window's ⌘W, ⌘T, ⌘\ and ⌘, included;
 *  the shortcuts sheet, a dialog the page stays live beside so a key can be tried there, keeps none. */
const FENCED = '[role="dialog"]:not([data-eid="shortcuts"]), [role="alertdialog"], [data-eid="tk"]';

/** A field and `FENCED` keep their own keys. */
export const OWNED = `input, textarea, [contenteditable], ${FENCED}`;

/** Whether a framed pane (`frame/boot.tsx`) forwards a key pressed on `target` to the window, as this window would route
 *  it: a window key unless `FENCED` holds it, any other key unless `OWNED` does. */
export const forwards = (event: Pick<KeyboardEvent, "key" | "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">, target: Element | null) =>
  !target?.closest?.(windowKey(event) ? FENCED : OWNED);

/** The window key the event is, which acts from a field, having none of its own: a `WINDOW_KEYS` row by the live keymap, or
 *  the fixed ⌘/ and ⌘,, ⌘/ by its physical key so another layout still reaches it. */
export function windowKey(event: Pick<KeyboardEvent, "key" | "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">): (typeof WINDOW_KEYS)[number] | "shortcuts" | "settings" | null {
  const row = WINDOW_KEYS.find((id) => is(event, id));
  if (row) return row;
  if (!(mac() ? event.metaKey : event.ctrlKey) || event.altKey || event.shiftKey) return null;
  return event.code === "Slash" ? "shortcuts" : event.key === "," ? "settings" : null;
}

/** A tap is the command key (⌘ on a Mac, Ctrl elsewhere; Meta there is the OS's own) down and up within `TAP_MS`, no other key between; two taps' ups within `TAPS_MS` are a double tap. */
const TAP_MS = 300;
const TAPS_MS = 400;

/** The command key's double tap, off keydowns and keyups by `key` (Meta on a Mac, Control elsewhere): any other key, or `reset` (the window's blur: ⌘Tab leaves no keyup), starts over. */
export function doubleTap(now: () => number = () => performance.now(), onMac = mac()) {
  const command = onMac ? "Meta" : "Control";
  let down: number | null = null;
  let tapped: number | null = null;
  return {
    down(key: string): void {
      if (key === command) down ??= now();
      else down = tapped = null;
    },
    /** Whether this keyup ends a double tap. */
    up(key: string): boolean {
      if (key !== command || down === null) return false;
      const at = now();
      const tap = at - down <= TAP_MS;
      const second = tap && tapped !== null && at - tapped <= TAPS_MS;
      down = null;
      tapped = tap && !second ? at : null;
      return second;
    },
    reset(): void {
      down = tapped = null;
    },
  };
}

/** The fields of a key press the bindings read: a `KeyboardEvent`'s, or a forwarded one's. */
type Press = Pick<KeyboardEvent, "key" | "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey" | "isComposing" | "keyCode" | "repeat">;

/** The first binding `press` matches, run on `target` (null: none); whether it took the key, so its default is prevented.
 *  A command row matches by the live keymap (`is`); the typed interval, ?, ⌥ 1–9 and Esc by their own code. */
function route(handlers: Keys, event: Press, target: Element | null): boolean {
  // The other command key is no chord's: ⌃ on a Mac, the OS's Meta elsewhere.
  if (mac() ? event.ctrlKey : event.metaKey) return false;
  const cmd = mac() ? event.metaKey : event.ctrlKey;
  const bare = !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey;
  // A bare printing key acts only where its widget has focus (WCAG 2.1.4); the others' rows move.
  const typed = bare && target?.matches?.(".chart") ? typeToChange(event.key) : null;
  // The screener is no chart: its undo and redo keys undo and redo no chart edit.
  const screener = !!target?.closest?.('[data-eid="screener"]');
  // A held window key acts once, not per repeat.
  const anywhere = windowKey(event);
  if (anywhere) {
    if (target?.closest?.(FENCED)) return false;
    if (!event.repeat) handlers[anywhere]();
    return true;
  }
  if (target?.closest?.(OWNED)) return false;
  // A held key acts once (a toggle must not flicker), but for undo, redo and the steps, which repeat as an editor's do.
  const once = (act: () => unknown) => void (event.repeat || act());
  if (typed && "interval" in typed) once(() => handlers.interval(typed.interval));
  else if (is(event, "indicators")) once(handlers.indicators);
  // Whatever Shift reports: ? is a shifted key on most layouts and a bare one on some. Moved, the row's chord asks.
  else if (keysOf("shortcutsAsk") === "?" ? !cmd && !event.altKey && !event.ctrlKey && event.key === "?" : is(event, "shortcutsAsk")) once(handlers.shortcuts);
  else if (is(event, "symbol")) once(handlers.symbol);
  else if (is(event, "prompt")) once(handlers.prompt);
  else if (is(event, "askPane")) once(handlers.askPane);
  else if (is(event, "showTable")) once(handlers.showTable);
  else if (is(event, "revert")) once(handlers.revert);
  else if (is(event, "versions")) once(handlers.versions);
  else if (is(event, "editOrder")) once(handlers.editOrder);
  else if (!screener && is(event, "undo")) handlers.undo();
  else if (!screener && (is(event, "redo") || is(event, "redoY"))) handlers.redo();
  else if (is(event, "fullscreen")) once(handlers.fullscreen);
  else if (is(event, "alert")) once(handlers.alert);
  else if (is(event, "ticket")) once(handlers.ticket);
  else if (is(event, "dock")) once(handlers.dock);
  else if (!cmd && event.altKey && !event.shiftKey && /^Digit[1-9]$/.test(event.code)) once(() => handlers.dockApp(Number(event.code.slice(5))));
  else if (is(event, "bar")) once(handlers.bar);
  else if (is(event, "catalog")) once(handlers.catalog);
  else if (is(event, "layoutNext")) handlers.layoutStep(1);
  else if (is(event, "layoutPrev")) handlers.layoutStep(-1);
  else if (is(event, "maximize")) once(handlers.maximize);
  // Never mid-composition: Esc there cancels the IME's, not an overlay. Held, it closes one, not every layer.
  else if (bare && event.key === "Escape" && !event.isComposing && event.keyCode !== 229) return event.repeat || handlers.escape();
  // Tab stays the browser's: each plot is one stop in its order.
  else if (is(event, "chartNext")) return handlers.chartStep(1, !!target?.matches?.(".chart"));
  else if (is(event, "chartPrev")) return handlers.chartStep(-1, !!target?.matches?.(".chart"));
  else return false;
  return true;
}

let bound: Keys | null = null;

export function bindKeys(handlers: Keys): () => void {
  bound = handlers;
  const taps = doubleTap();
  const lifted = (event: KeyboardEvent) => taps.up(event.key) && handlers.autoTimeframe();
  const blurred = () => taps.reset();
  const listener = (event: KeyboardEvent) => {
    taps.down(event.key);
    const target = event.target as Element | null;
    if (event.defaultPrevented) return;
    if (route(handlers, event, target)) event.preventDefault();
  };
  // Base UI's toast stack also takes F6 on the window, before this listener when a toast is up: the chart step's F6 is
  // claimed on the way down, so a row that moves off F6 is what frees it for the stack.
  const claim = (event: KeyboardEvent) => {
    if (!(is(event, "chartNext") || is(event, "chartPrev")) || (event.target as Element | null)?.closest?.(OWNED)) return;
    event.stopImmediatePropagation();
    listener(event);
  };
  window.addEventListener("keydown", claim, true);
  window.addEventListener("keydown", listener);
  window.addEventListener("keyup", lifted);
  window.addEventListener("blur", blurred);
  return () => {
    if (bound === handlers) bound = null;
    window.removeEventListener("keydown", claim, true);
    window.removeEventListener("keydown", listener);
    window.removeEventListener("keyup", lifted);
    window.removeEventListener("blur", blurred);
  };
}

/**
 * A key a framed pane forwarded, run through the bound keymap with no DOM event: it reaches only the bindings that are
 * about the window (the symbol search, the prompt, the focused pane's Ask, indicators, Create alert, the ticket, the dock and its apps, the left bar, maximize,
 * close pane, split right, a new layout, Connections, the Catalog, the shortcuts sheet, a new conversation, the left bar's search, fullscreen, Esc, keep), never an edit or one that depends on the focused element (undo, redo, a layout
 * step, F6, auto timeframe), nor voice: a frame never opens the microphone, nor Show as table, Revert or the versions menu: a
 * framed plugin never seats a version, opens a pane's versions, nor turns a pane, through the window's token; nor Edit in
 * ticket, an approval's answer. Nothing when no keymap is bound.
 */
export function forwardKey(init: KeyboardEventInit): void {
  if (!bound) return;
  const { symbol, prompt, askPane, indicators, alert, ticket, dock, dockApp, bar, maximize, closePane, splitRight, newLayout, settings, catalog, shortcuts, newConversation, search, fullscreen, escape, keep } = bound;
  const none = () => {};
  const press: Press = {
    key: init.key ?? "",
    code: init.code ?? "",
    metaKey: init.metaKey ?? false,
    ctrlKey: init.ctrlKey ?? false,
    altKey: init.altKey ?? false,
    shiftKey: init.shiftKey ?? false,
    isComposing: init.isComposing ?? false,
    keyCode: init.keyCode ?? 0,
    repeat: init.repeat ?? false,
  };
  route({ interval: none, symbol, prompt, askPane, showTable: none, revert: none, versions: none, editOrder: none, indicators, voice: none, alert, ticket, dock, dockApp, bar, maximize, closePane, splitRight, newLayout, settings, catalog, shortcuts, newConversation, search, fullscreen, escape, undo: none, redo: none, layoutStep: none, chartStep: () => false, autoTimeframe: none, keep }, press, null);
}

/** Fullscreen mode: the window's whole screen, or back. */
export function fullscreen() {
  if (document.fullscreenElement) void document.exitFullscreen();
  else void document.documentElement.requestFullscreen();
}
