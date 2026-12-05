// The desk's alerts on the chart: a dashed line across the plot at
// each level, two for a channel, a notch just inside the price axis; a move has no level and a drawing is its own line, so neither draws one. Hovered, the axis shows the level's tag and the
// line a tooltip: the name or message, a stopped alert's reason, the bin to delete or play to restart. Dragged, it
// moves its level in one `watches/edit`, which re-arms it; double-clicked, it opens the Edit alert dialog; right-clicked,
// the pane's menu (Stop or Restart, Edit, Delete, Alert lines, the colour). A stopped
// alert shows only with Only active alerts off. While the Create alert dialog is open its first condition's level is a
// pending line the same way (`pendingLevels`), dragged into the dialog's Value field and posting nothing. A level
// against an indicator's plot, pending or placed, draws in the strip that plot is drawn in, on the strip's axis.
import { CirclePlay, Trash2 } from "lucide-react";
import { useState, type PointerEvent } from "react";
import { useNode } from "@taji/plugin";
import { send } from "@taji/plugin/window";
import { moveAlert, removeAlert, restartAlert, type AlertForm, type Condition } from "./acts";
import { channel, moving, type Kind, type Plot, type Shape, type When } from "@taji/kit/chart/alerts";
import { dragPending, openAlert, usePending } from "./AlertDialog";
import { useCamera, type Signal } from "./frames";
import type { DrawnObject } from "./objects";
import { type Watch, type AndRow, plotsOf, watchMessage } from "@taji/kit/chart/alerts";

/** The drawing an alert is set on, `null` for a kind that takes none (the arrow opens a plain price alert). */
export function alertShape(o: DrawnObject): Shape | null {
  if (o.kind === "horizontal") return "horizontal_line";
  if (o.kind === "vertical") return "vertical_line";
  if (o.kind === "rectangle") return "rectangle";
  if (o.kind === "trendline") return o.extendLeft && o.extendRight ? "extended_line" : o.extendLeft || o.extendRight ? "ray" : "trend_line";
  if (o.kind === "drawing" && o.tool === "horizontal_ray") return "horizontal_ray";
  if (o.kind === "drawing" && o.tool === "parallel_channel") return "parallel_channel";
  return null;
}

/** Why drawing `o` takes no alert here, null when it does: its kind, or a brick chart's indices, which are no bars. */
export function noDrawingAlert(o: DrawnObject, bricked: boolean): string | null {
  if (!alertShape(o)) return "An alert takes a trend line, ray, extended line, horizontal line or ray, parallel channel, rectangle or vertical line";
  return bricked ? "Alerts on drawings need a time-based chart" : null;
}

/** A drawing's level as a row prints it: its price, a band's bounds, a vertical line's time in `time`'s words; null with none. */
export function levelWords(level: Watch["level"], fmt: (price: number) => string, time: (utc: number) => string): string | null {
  if (level == null) return null;
  if (typeof level === "number") return fmt(level);
  if ("time" in level) return time(level.time);
  return `${fmt(level.upper)} – ${fmt(level.lower)}`;
}
/** A level the Create alert dialog's first condition draws while it is open. */
export type PendingLine = { key: "price" | "upper"; price: number };
/** The dialog's first condition as typed, to the lines it draws: a condition's `price`, a channel's `upper` and `price`;
 *  none for a drawing, a move, or a bound that is a kind or no number (against the price, no positive one). */
export function pendingLevels(c: { when: When; price: string; upper: string; of?: Kind; kinds?: { price?: Kind; upper?: Kind } }, drawing: boolean): PendingLine[] {
  if (drawing || moving(c.when)) return [];
  const plot = typeof c.of === "object";
  return (channel(c.when) ? (["upper", "price"] as const) : (["price"] as const)).flatMap((key) => {
    const price = Number(c[key].replace(/,/g, ""));
    return c.kinds?.[key] === undefined && c[key].trim() !== "" && Number.isFinite(price) && (plot || price > 0) ? [{ key, price }] : [];
  });
}

/** The plot a placed alert's levels are against: an indicator source against numbers alone; null on the rest. */
const levelPlot = (watch: Watch): Plot | null =>
  typeof watch.of === "object" && watch.of && typeof watch.price === "number" && (!channel(watch.when) || typeof watch.upper === "number") ? watch.of.indicator : null;

/** A stopped alert's reason as the Alerts list prints it. */
export const STOPPED: Record<Exclude<Watch["state"], "active">, string> = {
  paused: "Stopped manually",
  triggered: "Stopped — Triggered",
  expired: "Stopped — Expired",
};
/** The line's tooltip: a pause reads apart from the list; triggered and expired keep the list's words. */
const TIP_STOPPED = { ...STOPPED, paused: "Stopped — Manually" };

/** The dialog's form for `watch`: its message empty while it is the default, so an edit keeps it following the price. */
export function formOf(watch: Watch): AlertForm {
  // A move has no level, nor a plot a number: a switch to a value starts from the spot.
  const price = typeof watch.price === "number" ? watch.price : (watch.spot ?? 0);
  const upper = typeof watch.upper === "number" ? watch.upper : price;
  const kind = (one: number | Kind | null) => (one === null || typeof one === "number" ? undefined : one);
  const kinds = { price: kind(watch.price), upper: kind(watch.upper) };
  const condition = (one: AndRow): Condition => ({ when: one.when, price: one.price ?? 0, upper: one.upper ?? one.price ?? 0, value: one.value, bars: one.bars });
  return {
    symbol: watch.symbol,
    when: watch.when,
    price,
    upper,
    ...(moving(watch.when) ? { value: watch.value ?? undefined, bars: watch.bars ?? undefined } : {}),
    ...(watch.drawing ? { drawing: watch.drawing } : {}),
    ...(watch.of && watch.of !== "price" ? { of: watch.of } : {}),
    ...(kinds.price || kinds.upper ? { kinds } : {}),
    interval: watch.interval ?? null,
    ...(watch.session ? { session: watch.session } : {}),
    and: (watch.and ?? []).map(condition),
    trigger: watch.trigger,
    expires_utc: watch.expires_utc,
    message: watch.message === watchMessage(watch) ? "" : watch.message,
    name: watch.name ?? "",
    notify: watch.notify,
  };
}

export default function Alerts({
  deskId,
  symbol,
  y,
  invert,
  snap,
  fmt,
  digits,
  step,
  from,
  height,
  camera,
  lines,
  activeOnly,
  onMenu,
  onGesture,
  holds,
}: {
  deskId: string;
  symbol: string;
  y: (price: number) => number;
  invert: (y: number) => number;
  snap: (price: number) => number;
  fmt: (price: number) => string;
  digits: number;
  step: number;
  from: number;
  height: number;
  camera: Signal;
  /** The Alerts tab's Alert lines: the dashed lines; the notches stay. */
  lines: boolean;
  activeOnly: boolean;
  /** A right-click on a placed line: the pane opens its menu there. */
  onMenu: (at: { x: number; y: number }, watch: Watch) => void;
  /** A line grabbed or let go: the pane hides its axis + and pointer tag while one is held. */
  onGesture: (active: boolean) => void;
  /** An indicator strip's: whether a plot is drawn in it, whose levels it draws in place of the price's. */
  holds?: (plot: Plot) => boolean;
}) {
  const here = (plot: Plot | null) => (holds ? plot !== null && holds(plot) : plot === null);
  const watches = (useNode<Watch[]>(`desk/${deskId}/watches`).data ?? []).filter(
    // A move and a drawing have no level of their own to draw.
    (watch) =>
      watch.symbol === symbol &&
      typeof watch.price === "number" &&
      !watch.drawing &&
      (holds ? here(levelPlot(watch)) : !plotsOf(watch)) &&
      (watch.state === "active" || !activeOnly),
  );
  const [drag, setDrag] = useState<{ id: string; key: "price" | "upper"; price: number; y0: number } | null>(null);
  const pending = usePending();
  const mine = pending?.symbol === symbol && here(pending.of) ? pending.lines : [];
  const [held, setHeld] = useState<{ key: "price" | "upper"; price: number; at: number; y0: number } | null>(null);
  useCamera(camera, watches.length > 0 || mine.length > 0);

  const grab = (watch: Watch, key: "price" | "upper") => ({
    onPointerDown: (event: PointerEvent<HTMLElement>) => {
      if (event.button !== 0 || (event.target as Element).closest("button")) return;
      event.stopPropagation();
      event.currentTarget.setPointerCapture(event.pointerId);
      setDrag({ id: watch.id, key, price: (watch[key] as number), y0: event.clientY });
      onGesture(true);
    },
    onPointerMove: (event: PointerEvent<HTMLElement>) => {
      if (drag?.id !== watch.id || drag.key !== key) return;
      const was = (watch[key] as number);
      setDrag({ ...drag, price: snap(invert(y(was) + event.clientY - drag.y0)) });
    },
    onPointerUp: () => {
      if (drag?.id !== watch.id) return;
      // The cache holds the new price before the drag lets go, so the line stays where it was dropped.
      if (drag.price !== watch[key]) void send(moveAlert(deskId, watch.id, key, drag.price));
      setDrag(null);
      onGesture(false);
    },
    onDoubleClick: () => openAlert({ deskId, symbol, price: watch.price as number, digits, step, watch }),
  });

  const grabPending = (line: PendingLine) => ({
    onPointerDown: (event: PointerEvent<HTMLElement>) => {
      if (event.button !== 0) return;
      event.stopPropagation();
      event.currentTarget.setPointerCapture(event.pointerId);
      setHeld({ key: line.key, price: line.price, at: y(line.price), y0: event.clientY });
      onGesture(true);
    },
    onPointerMove: (event: PointerEvent<HTMLElement>) => {
      if (held?.key !== line.key) return;
      const price = snap(invert(held.at + event.clientY - held.y0));
      setHeld({ ...held, price });
      dragPending(line.key, price);
    },
    onPointerUp: () => {
      setHeld(null);
      onGesture(false);
    },
  });

  return (
    <div className="alerts">
      {mine.map((line) => {
        const dragging = held?.key === line.key;
        const at = dragging ? held.price : line.price;
        const top = Math.round(y(at));
        if (top < from || top > from + height) return null;
        return (
          <div className={dragging ? "alertline pending dragging" : "alertline pending"} key={`pending:${line.key}`} data-eid="pane.alert.pending" style={{ top }}>
            <i className="hit" {...grabPending(line)} />
            <span className="tip" {...grabPending(line)}>
              <span className="tx">New alert</span>
            </span>
            <i className="notch" {...grabPending(line)} />
            <span className="tag">{fmt(at)}</span>
          </div>
        );
      })}
      {watches.flatMap((watch) => {
        const stopped = watch.state === "active" ? null : TIP_STOPPED[watch.state];
        const keys: ("price" | "upper")[] = channel(watch.when) && watch.upper !== null ? ["upper", "price"] : ["price"];
        return keys.map((key) => {
          const at = drag?.id === watch.id && drag.key === key ? drag.price : (watch[key] as number);
          const top = Math.round(y(at));
          if (top < from || top > from + height) return null;
          const restart = () => void send(restartAlert(deskId, watch.id, formOf(watch)));
          const remove = () => void send(removeAlert(deskId, watch.id));
          return (
            <div
              className={drag?.id === watch.id && drag.key === key ? "alertline dragging" : "alertline"}
              key={`${watch.id}:${key}`}
              data-eid="pane.alert"
              data-state={watch.state}
              data-line={lines}
              data-refused={watch.refused !== null}
              style={{ top }}
              onContextMenu={(event) => {
                event.preventDefault();
                event.stopPropagation();
                onMenu({ x: event.clientX, y: event.clientY }, watch);
              }}
            >
              <i className="hit" {...grab(watch, key)} />
              <span className="tip" data-tip={watch.refused ?? undefined} {...grab(watch, key)}>
                <span className="tx">{watch.name || watch.message}</span>
                {stopped && <span className="why" data-state={watch.state}>{` • ${stopped}`}</span>}
                <button type="button" aria-label={stopped ? "Restart alert" : "Remove alert"} onClick={stopped ? restart : remove}>
                  {stopped ? <CirclePlay size={14} strokeWidth={1.75} /> : <Trash2 size={14} strokeWidth={1.75} />}
                </button>
              </span>
              <i className="notch" {...grab(watch, key)} />
              <span className="tag">{fmt(at)}</span>
            </div>
          );
        });
      })}
    </div>
  );
}
