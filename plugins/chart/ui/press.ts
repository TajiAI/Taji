// The plot's presses that outlive their pointerdown, followed on the window: the price axis's drag (on the phone a double
// tap there is Auto again), and the phone's fingers: a second turns the first's press into a pinch of
// time about their centre, the one left when one lifts pans on, and a still long press is the right click.
import { axisDragged } from "./gesture";
import { dragScale } from "./scale";
import type { TimeScale } from "./timescale";

/** A finger held this long within `HOLD_PX` is the right click, as in Base UI's ContextMenu. */
export const HOLD_MS = 500;
const HOLD_PX = 8;
/** Two taps on the price axis this close together are a double tap. */
export const TAP_MS = 350;

type XY = { x: number; y: number };
/** A press as the window follows it: a pointer event, or the finger a pinch left behind. */
export type Press = { pointerId: number; clientX: number; clientY: number; timeStamp: number };

/**
 * `e`'s pointer followed until it lifts: `move` with each of its moves, `up` once, with its release, or with null when the
 * answered stop ends it first. On the window's capture: an order line's grip stops its own events' bubbling.
 */
export function track(e: Pick<Press, "pointerId">, move: (e: PointerEvent) => void, up: (e: PointerEvent | null) => void): () => void {
  let on = true;
  const moved = (m: PointerEvent) => m.pointerId === e.pointerId && move(m);
  const lifted = (u: PointerEvent) => u.pointerId === e.pointerId && end(u);
  const end = (u: PointerEvent | null) => {
    if (!on) return;
    on = false;
    removeEventListener("pointermove", moved, true);
    removeEventListener("pointerup", lifted, true);
    removeEventListener("pointercancel", lifted, true);
    up(u);
  };
  addEventListener("pointermove", moved, true);
  addEventListener("pointerup", lifted, true);
  addEventListener("pointercancel", lifted, true);
  return () => end(null);
}

/**
 * A press on the price axis, `h` px tall from client y `top`, the axis's window `start`: its drag scales that about its
 * middle (`scale`), a touch's double tap (`tapped`, where taps count) is Auto again (`auto`), and `end` once it is let go.
 * A click, a double-click or the right-click for the axis menu is no drag: Auto stays on. Answers its stop.
 */
export function axisDrag(
  e: PointerEvent,
  top: number,
  h: number,
  start: [number, number],
  tapped: ((t: number) => boolean) | null,
  on: { scale: (window: [number, number]) => void; auto: () => void; end: () => void },
): () => void {
  const press = { x: e.clientX, y: e.clientY };
  const { button, pointerType } = e;
  const from = e.clientY - top;
  let dragged = false;
  return track(
    e,
    (m) => {
      dragged ||= axisDragged(button, press, { x: m.clientX, y: m.clientY }, pointerType);
      if (dragged) on.scale(dragScale(start, from, m.clientY - top, h));
    },
    (u) => {
      on.end();
      if (u?.type === "pointerup" && !dragged && pointerType === "touch" && tapped?.(u.timeStamp)) on.auto();
    },
  );
}

/** A double tap's count: true for a tap at `t` ms within `TAP_MS` of the one before, which it then forgets. */
export function taps(): (t: number) => boolean {
  let last = -Infinity;
  return (t) => {
    const twice = t - last < TAP_MS;
    last = twice ? -Infinity : t;
    return twice;
  };
}

/** Two fingers' spread and their centre's client x. */
export type Pair = { d: number; x: number };
const pairOf = ([a, b]: XY[]): Pair => ({ d: Math.hypot(a!.x - b!.x, a!.y - b!.y) || 1, x: (a!.x + b!.x) / 2 });

/** `time` pinched from `was` to `now`, plot x being client x less `left`: the bar under the fingers' centre stays under it. */
export function pinched(time: TimeScale, was: Pair, now: Pair, left: number): void {
  time.zoom(now.d / was.d, was.x - left);
  time.scroll(now.x - was.x);
}

/**
 * The fingers on the plot, told each touch's press: the first is the pane's own (answered false); a second ends that
 * press (`stop`) and pinches (`pinch`, from the pair as it was to as it is), and the finger left when one of the pair
 * lifts pans on (`pan`). A third is no one's.
 */
export function fingers(on: { stop: () => void; pinch: (was: Pair, now: Pair) => void; pan: (at: Press) => void }): (e: PointerEvent) => boolean {
  const down = new Map<number, XY>();
  let was: Pair | null = null;
  const move = (e: PointerEvent) => {
    if (!down.has(e.pointerId)) return;
    down.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (!was) return;
    const now = pairOf([...down.values()]);
    on.pinch(was, now);
    was = now;
  };
  const lift = (e: PointerEvent) => {
    if (!down.delete(e.pointerId)) return;
    if (was) {
      was = null;
      const [[pointerId, p]] = [...down] as [[number, XY]];
      on.pan({ pointerId, clientX: p.x, clientY: p.y, timeStamp: e.timeStamp });
    }
    if (down.size) return;
    removeEventListener("pointermove", move, true);
    removeEventListener("pointerup", lift, true);
    removeEventListener("pointercancel", lift, true);
  };
  return (e) => {
    if (down.size >= 2) return true;
    if (!down.size) {
      addEventListener("pointermove", move, true);
      addEventListener("pointerup", lift, true);
      addEventListener("pointercancel", lift, true);
    }
    down.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (down.size === 1) return false;
    on.stop();
    was = pairOf([...down.values()]);
    return true;
  };
}

/**
 * A still press: `open` once `e`'s finger has held `HOLD_MS` within `HOLD_PX`, unless it lifts or the answered cancel
 * comes first. Opened, the finger's release neither picks from the menu it opened nor dismisses it: the click it ends on
 * is swallowed, until the next press or key.
 */
export function longPress(e: PointerEvent, open: () => void): () => void {
  const from = { x: e.clientX, y: e.clientY };
  const stop = track(
    e,
    (m) => Math.hypot(m.clientX - from.x, m.clientY - from.y) >= HOLD_PX && stop(),
    () => clearTimeout(timer),
  );
  const timer = setTimeout(() => {
    stop();
    held();
    open();
  }, HOLD_MS);
  return stop;
}

function held(): void {
  const swallow = (c: Event) => {
    c.preventDefault();
    c.stopImmediatePropagation();
    done();
  };
  const done = () => {
    removeEventListener("click", swallow, true);
    removeEventListener("pointerdown", done, true);
    removeEventListener("keydown", done, true);
  };
  addEventListener("click", swallow, true);
  addEventListener("pointerdown", done, true);
  addEventListener("keydown", done, true);
}
