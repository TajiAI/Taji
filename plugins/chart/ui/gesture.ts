// The chart's wheel, trackpad and keyboard gestures as the Advanced
// Charts maps them, pure but for the keyboard's layout map: what a gesture asks for,
// which Pane runs on its time scale.
import { decimalsOf } from "@taji/kit/chart/instrument";
import type { Quoted } from "@taji/kit/trade/rules";
import { is, letterOf } from "@taji/kit/shell/keymap";
import { enter } from "@taji/kit/shell/keys";
import type { ShortcutId } from "@taji/kit/shell/shortcuts";
import type { Row } from "@taji/plugin";

type Wheel = { deltaX: number; deltaY: number; deltaMode: number; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean };
type Keys = { key: string; code: string; metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean; repeat?: boolean };
type XY = { x: number; y: number };

/** Zoom by `zoom` about plot x `at`, or pan by `pan` screen px (positive moves the bars right). */
export type WheelAct = { zoom: number; at: number } | { pan: number } | null;
export type KeyAct =
  | { pan: number }
  | { cross: -1 | 1 | "first" | "last" }
  | { zoom: number }
  | { heat: -1 | 1 }
  | { tool: "trend" | "fib" | "rect" }
  | { draw: "hline" | "hray" | "vline" | "cross" }
  | { scale: "percent" | "log" }
  | "invert"
  | "hideDrawings"
  | "reset"
  | "date"
  | "alert"
  | "note"
  | "session"
  | "watch"
  | "first"
  | "last"
  | "time"
  | "fullscreen"
  | "ticket"
  | "dom"
  | { market: "Buy" | "Sell" }
  /** A market key on a side with no bid or ask: refused, no order at a price the kernel did not state. */
  | { unquoted: "Buy" | "Sell" }
  | { limit: "Buy" | "Sell" }
  /** A repeat of a key that acts once: taken, so it reaches neither the symbol search nor the window, and does nothing. */
  | "held"
  | null;

/** Cmd/Ctrl + ↑/↓'s zoom step. */
export const ZOOM_STEP = 1.25;

/**
 * The wheel's zoom: ×1.1 per notch (100 px) in, ×0.9 out, at most one notch an event:
 * one mouse-wheel event moves ×1.08 where an uncapped 1.1 per 100 px would move ×1.36.
 * A pinch (Chromium sends one as ctrl+wheel) counts ×10.
 */
export function wheelZoom(deltaY: number, deltaMode: number, pinch: boolean): number {
  // A line-mode wheel (deltaMode 1) is taken as a third of a notch a line.
  const raw = -deltaY * (deltaMode === 1 ? 1 / 3 : deltaMode ? 1 : 0.01) * (pinch ? 10 : 1);
  const notches = pinch ? raw : Math.max(-1, Math.min(1, raw));
  return notches > 0 ? 1.1 ** notches : 0.9 ** -notches;
}

/**
 * A wheel over the price axis: its zoom, or null for an event with no vertical delta (a sideways swipe), which scales
 * nothing and so must not turn Auto off.
 */
export const axisWheelZoom = (deltaY: number, deltaMode: number, pinch: boolean): number | null => (deltaY === 0 ? null : wheelZoom(deltaY, deltaMode, pinch));

/**
 * A press by `pointerType` that moves less than this far, in CSS px and in any direction, is a click. A mouse or pen
 * moves a px or two between press and release (the hand's tremor, a trackpad's click jolt), and a drag meant as one
 * passes 4 px in its first frame. A finger's contact patch, about a centimetre across, flattens as it presses and rolls
 * as it lifts, carrying its centre several px with no intent: 10 px holds that and is still under a phone drag's first frame.
 */
export const slop = (pointerType: string): number => (pointerType === "touch" ? 10 : 4);

/**
 * Whether a press on the price axis has become a drag of its scale: the left button only, and only once the pointer has
 * left the click's {@link slop} radius. A click, a double-click or a right-click for the menu leaves Auto on.
 */
export function axisDragged(button: number, from: XY, to: XY, pointerType: string): boolean {
  return button === 0 && Math.hypot(to.x - from.x, to.y - from.y) >= slop(pointerType);
}

/** A bare wheel zooms about the plot's right edge, Cmd/Ctrl about the cursor; Shift or a sideways swipe pans. */
export function wheelAct(e: Wheel, cursorX: number, plotW: number): WheelAct {
  const px = e.deltaMode === 1 ? 16 : e.deltaMode ? plotW : 1;
  const sideways = Math.abs(e.deltaX) > Math.abs(e.deltaY);
  if (e.shiftKey || sideways) {
    const d = sideways ? e.deltaX : e.deltaY;
    return d ? { pan: -d * px } : null;
  }
  if (!e.deltaY) return null;
  return { zoom: wheelZoom(e.deltaY, e.deltaMode, e.ctrlKey), at: e.ctrlKey || e.metaKey ? cursorX : plotW };
}

/** The window `[v0, v1]` scaled by `factor` about `v`, which keeps its place on the axis. */
export function scaleAbout([v0, v1]: [number, number], v: number, factor: number): [number, number] {
  return [v - (v - v0) * factor, v + (v1 - v) * factor];
}

/**
 * `to` moved so the line from `from` lies at a multiple of 45° on screen, its
 * length `to`'s projection on that direction; `grid` puts a non-vertical end's
 * x on a bar, and y follows it so the angle holds.
 */
export function snap45(from: XY, to: XY, grid: (x: number) => number = (x) => x): XY {
  const [dx, dy] = [to.x - from.x, to.y - from.y];
  const angle = Math.round(Math.atan2(dy, dx) / (Math.PI / 4)) * (Math.PI / 4);
  const [ux, uy] = [Math.cos(angle), Math.sin(angle)];
  const length = dx * ux + dy * uy;
  if (Math.abs(ux) < 1e-9) return { x: from.x, y: from.y + length * Math.round(uy) };
  const x = grid(from.x + length * ux);
  return { x, y: from.y + (x - from.x) * Math.round(uy / ux) };
}

/** A move's travel; with Shift only the axis that travelled further. */
export function locked(dx: number, dy: number, shift: boolean): { dx: number; dy: number } {
  if (!shift) return { dx, dy };
  return Math.abs(dx) >= Math.abs(dy) ? { dx, dy: 0 } : { dx: 0, dy };
}

/** The arrow keys' pace: the first press steps at once, any more within `ms` as one step at its end (five
 *  ← in 8ms move two bars, settled by +147ms). The step run is the last one given. A held key's
 *  repeats (`held`) step each, at the system's repeat rate. */
export function paced(ms: number): (step: () => void, held?: boolean) => void {
  let until = -Infinity;
  let owed: (() => void) | null = null;
  return (step, held = false) => {
    if (held) return step();
    if (owed) return void (owed = step);
    const now = performance.now();
    if (now >= until) {
      until = now + ms;
      return step();
    }
    owed = step;
    setTimeout(() => {
      const run = owed!;
      owed = null;
      until = performance.now() + ms;
      run();
    }, until - now);
  };
}

/** Tells `set` whether Alt is held, off `target`'s Alt keys, and not held on its blur (a release elsewhere never arrives); answers its stop. */
export function holdAlt(target: Pick<EventTarget, "addEventListener" | "removeEventListener">, set: (held: boolean) => void): () => void {
  const key = (event: Event) => (event as KeyboardEvent).key === "Alt" && set(event.type === "keydown");
  const lost = () => set(false);
  target.addEventListener("keydown", key);
  target.addEventListener("keyup", key);
  target.addEventListener("blur", lost);
  return () => {
    target.removeEventListener("keydown", key);
    target.removeEventListener("keyup", key);
    target.removeEventListener("blur", lost);
  };
}

/** Each ask `land`ed once it rests `ms` unchanged, a repeat arming nothing; null drops the wait and lands at once. */
export function resting(ms: number, land: (ask: string | null) => void, timers: { set: (run: () => void, ms: number) => unknown; clear: (at: unknown) => void } = { set: setTimeout, clear: (at) => clearTimeout(at as number) }): (ask: string | null) => void {
  let last: string | null = null;
  let at: unknown;
  return (ask) => {
    if (ask === last) return;
    last = ask;
    timers.clear(at);
    at = ask === null ? undefined : timers.set(() => land(ask), ms);
    if (ask === null) land(null);
  };
}

/** The chart's rows (`keyAct` in `SHORTCUTS`) and their answers on `bars` visible bars, in precedence order: a bar's pan,
 *  or a tenth of the screen's. */
const chartRows = (bars: number) =>
  ({
    resetTime: "time",
    hideDrawings: "hideDrawings",
    firstBar: "first",
    lastBar: "last",
    panLeftAlt: { pan: -bars / 10 },
    panRightAlt: { pan: bars / 10 },
    rectTool: { tool: "rect" },
    resetView: "reset",
    session: "session",
    buyLimit: { limit: "Buy" },
    sellLimit: { limit: "Sell" },
    trendTool: { tool: "trend" },
    fibTool: { tool: "fib" },
    hline: { draw: "hline" },
    hray: { draw: "hray" },
    vline: { draw: "vline" },
    crossline: { draw: "cross" },
    goTo: "date",
    alert: "alert",
    note: "note",
    watch: "watch",
    percentScale: { scale: "percent" },
    logScale: { scale: "log" },
    invertScale: "invert",
    crossLeft: { cross: -1 },
    crossRight: { cross: 1 },
    fullscreen: "fullscreen",
    ticket: "ticket",
    dom: "dom",
    buy: { market: "Buy" },
    sell: { market: "Sell" },
    crossFirst: { cross: "first" },
    crossLast: { cross: "last" },
    panLeft: { pan: -1 },
    panRight: { pan: 1 },
    panLeftFar: { pan: -bars / 10 },
    panRightFar: { pan: bars / 10 },
    heatBrighter: { heat: 1 },
    heatDimmer: { heat: -1 },
    zoomIn: { zoom: ZOOM_STEP },
    zoomOut: { zoom: 1 / ZOOM_STEP },
  }) satisfies Partial<Record<ShortcutId, KeyAct>>;

/** The rows that send an order: only where the chart trades (`trades`, its quote), else their letters open the symbol search. */
const ORDERS: ShortcutId[] = ["buy", "sell", "buyLimit", "sellLimit"];

/**
 * A key on the focused pane, by the live keymap with ⌘ as Ctrl too: `pan` in bars (negative is earlier), `zoom` about
 * the right edge, `tool` arms a drawing tool, `draw` draws one at the crosshair at once, `cross` steps the crosshair.
 * A market order is refused off a side with no bid or ask (`unquoted`), a last trade alone included; a limit is at the crosshair.
 */
export type { Quoted };

export function keyAct(e: Keys, visibleBars: number, trades: Quoted | null = null): KeyAct {
  const act = keyOnce(e, visibleBars, trades);
  // A held key repeats a move of the view alone: a second order, tool or toggle is never the hold's.
  return !e.repeat || !act || (typeof act === "object" && ("pan" in act || "zoom" in act || "cross" in act)) ? act : "held";
}

function keyOnce(e: Keys, visibleBars: number, trades: Quoted | null): KeyAct {
  const rows = chartRows(visibleBars);
  const id = (Object.keys(rows) as (keyof typeof rows)[]).find((row) => is(e, row, true));
  if (!id) return null;
  if (!ORDERS.includes(id)) return rows[id];
  const { letter, known } = letterOf(e);
  // An order is never sent off a guessed letter.
  if (trades === null || (letter !== null && !known)) return null;
  if (id !== "buy" && id !== "sell") return rows[id];
  const side = rows[id].market;
  return (side === "Buy" ? trades.ask : trades.bid) === null ? { unquoted: side } : { market: side };
}

/** An editing key on the focused pane, by the live keymap with ⌘ as Ctrl too: Escape, fixed, cancels. */
export function editAct(e: Keys): "cancel" | "delete" | "copy" | "cut" | "paste" | null {
  if (e.key === "Escape") return "cancel";
  if (is(e, "remove", true) || is(e, "removeDel", true)) return "delete";
  if (is(e, "copy", true)) return "copy";
  if (is(e, "cut", true)) return "cut";
  if (is(e, "paste", true)) return "paste";
  return null;
}

/** A cursor's press: on a drawing it drags it, a copy with Cmd/Ctrl; on the empty plot Shift measures. */
export function pressAct(shift: boolean, cmd: boolean, onDrawing: boolean): "move" | "clone" | "measure" | null {
  if (onDrawing) return cmd ? "clone" : "move";
  return shift ? "measure" : null;
}

/** The bar's open, high, low or close nearest `price`, or one of `more` (Snap to indicators' values there): Cmd/Ctrl's magnet. */
export function magnet(row: Row, price: number, more: number[] = []): number {
  return [row.o, row.h, row.l, row.c, ...more].reduce((best, v) => (Math.abs(v - price) < Math.abs(best - price) ? v : best));
}

/** The plot's pointer: Alt held over a drawing tool is the demonstration cursor, else the strip's pick. */
export const pointerOf = <P extends string>(alt: boolean, drawing: boolean, pointer: P): P | "demonstration" => (alt && drawing ? "demonstration" : pointer);

/**
 * Shift on a box or a circle, on screen: with two points `to` moved so the box
 * from `from` is square (its larger side); with `c`, a third point on the
 * perpendicular through `from`→`to`'s middle at half its length, so an
 * ellipse on those axes is a circle.
 */
export function squared(from: XY, to: XY, c?: XY): XY {
  if (c) {
    const [mx, my] = [(from.x + to.x) / 2, (from.y + to.y) / 2];
    const [dx, dy] = [(to.x - from.x) / 2, (to.y - from.y) / 2];
    const side = Math.sign((c.x - mx) * -dy + (c.y - my) * dx) || 1;
    return { x: mx - dy * side, y: my + dx * side };
  }
  const [dx, dy] = [to.x - from.x, to.y - from.y];
  const side = Math.max(Math.abs(dx), Math.abs(dy));
  return { x: from.x + (Math.sign(dx) || 1) * side, y: from.y + (Math.sign(dy) || 1) * side };
}

/**
 * Cmd/Ctrl + Eraser on a stroke: the runs of point indices left once every
 * point within `r` px of the pointer goes; a run of one point is dropped.
 */
export function erased(pts: XY[], px: number, py: number, r: number): number[][] {
  const runs: number[][] = [[]];
  pts.forEach((p, k) => {
    if (Math.hypot(p.x - px, p.y - py) <= r) runs.push([]);
    else runs.at(-1)!.push(k);
  });
  return runs.filter((run) => run.length > 1);
}

/**
 * A key in a text drawing's field: Enter posts (Shift+Enter a new line), but
 * the Enter that confirms an IME's composition is left to it; Escape drops it;
 * in a table Tab starts the next cell and Shift+Tab goes back to the one before.
 */
export function noteKey(e: Parameters<typeof enter>[0] & { shiftKey: boolean }, table: boolean): "post" | "cancel" | "back" | { insert: string } | null {
  if (e.key === "Escape") return "cancel";
  if (e.key === "Enter") return !enter(e) ? null : e.shiftKey ? { insert: "\n" } : "post";
  if (table && e.key === "Tab") return e.shiftKey ? "back" : { insert: "\t" };
  return null;
}

/** An arrow on a selected drawing: `di` bars sideways or `dp` in price, ×10 with Shift. */
export function nudgeOf(key: string, shift: boolean, tick: number): { di: number; dp: number } | null {
  const n = shift ? 10 : 1;
  if (key === "ArrowLeft" || key === "ArrowRight") return { di: (key === "ArrowLeft" ? -1 : 1) * n, dp: 0 };
  if (key === "ArrowUp" || key === "ArrowDown") return { di: 0, dp: (key === "ArrowDown" ? -1 : 1) * n * tick };
  return null;
}

/** A Coordinates price as the spinner writes it: at the pane's `digits`, else the tick's when finer. */
export const spinText = (price: number, tick: number, digits: number) => price.toFixed(Math.max(digits, decimalsOf(tick)));

/**
 * The Coordinates spinner's step on `text`: one tick (ten with Shift) up or down,
 * as `nudgeOf` moves the drawing, from the tick on the grid at or past it that
 * way; null on a text that is no price.
 */
export function spinPrice(text: string, up: boolean, shift: boolean, tick: number, digits: number): string | null {
  const now = Number(text);
  if (!text.trim() || !Number.isFinite(now) || !(tick > 0)) return null;
  const k = now / tick;
  const on = Math.abs(k - Math.round(k)) < 1e-6 ? Math.round(k) : up ? Math.floor(k) : Math.ceil(k);
  return spinText((on + (up ? 1 : -1) * (shift ? 10 : 1)) * tick, tick, digits);
}

/** The largest count per unit the box takes, keyed by the kernel's suffix. */
const LIMIT: Record<string, number> = { s: 59, m: 1440, h: 24, D: 365, W: 52, M: 12 };

/**
 * What the interval box's text names, as the kernel writes it (`15m`, `2h`, `D`, `3M`), else null. Read the way
 * the box reads it: case-blind, so `m` is months; bare digits are
 * minutes; a missing count is 1; `S` is seconds. Ticks and ranges are null.
 */
export function parseInterval(text: string): string | null {
  const m = /^(\d*)([SHDWM]?)$/.exec(text.trim().toUpperCase());
  if (!m || (!m[1] && !m[2])) return null;
  const n = m[1] ? Number(m[1]) : 1;
  const unit = m[2] === "" ? "m" : m[2] === "H" ? "h" : m[2] === "S" ? "s" : m[2]!;
  if (n < 1 || n > LIMIT[unit]!) return null;
  if (unit === "m") return n % 60 === 0 ? `${n / 60}h` : `${n}m`;
  if (unit === "h" || unit === "s") return `${n}${unit}`;
  return n === 1 ? unit : `${n}${unit}`;
}

const UNIT_WORDS: Record<string, string> = { s: "second", m: "minute", h: "hour", D: "day", W: "week", M: "month", Y: "year" };

/** A kernel interval in the words: `15m` "15 minutes", `D` "1 day". */
export function intervalWords(tf: string): string {
  const [, count = "", unit = ""] = /^(\d*)([smhDWMY])$/.exec(tf) ?? [];
  const n = Number(count || 1);
  return UNIT_WORDS[unit] ? `${n} ${UNIT_WORDS[unit]}${n === 1 ? "" : "s"}` : tf;
}

/** A kernel interval as the box writes it, which a comma opens it holding: `5m` "5", `1h` "60", `5s` "5S", `D` "D". */
export function resolutionOf(tf: string): string {
  const [, count = "", unit = ""] = /^(\d*)([smhDWMY])$/.exec(tf) ?? [];
  if (unit === "s") return `${count}S`;
  if (unit === "m") return count;
  if (unit === "h") return String(Number(count) * 60);
  if (unit === "Y") return "12M";
  return tf;
}
