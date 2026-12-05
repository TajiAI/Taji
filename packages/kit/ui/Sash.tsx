// One sash (WAI-ARIA APG window splitter): focusable separator with arrow stepping (16px, Shift 64px, or `step` alone),
// Enter/Space/double-click reset, pointer drag with live preview, and Escape to cancel a drag. The press that starts a
// drag and every key it consumes stop at the sash, so a pane it sits in (a chart's plot) never sees them; a drag marks
// it `data-drag`.
import { useRef, type CSSProperties } from "react";

export const SASH_STEP = 16;
export const SASH_BIG_STEP = 64;

export type SashOrientation = "vertical" | "horizontal";
export type SashEdge = "start" | "end";

export const clampSash = (value: number, min: number, max: number): number =>
  Math.round(Math.max(min, Math.min(value, Math.max(min, max))));

/** Next size in px for a keyboard event on a Sash, or null when the key does not resize or reset it. */
export function stepSash({
  key,
  shift = false,
  step: fixed,
  orientation = "vertical",
  edge = "start",
  value,
  min,
  max,
  defaultValue,
}: {
  key: string;
  shift?: boolean;
  /** Px per arrow key, Shift included. */
  step?: number;
  orientation?: SashOrientation;
  edge?: SashEdge;
  value: number;
  min: number;
  max: number;
  defaultValue: number;
}): number | null {
  // Enter or Space resets to the default size rather than APG's collapse.
  if (key === "Enter" || key === " ") return clampSash(defaultValue, min, max);
  const step = fixed ?? (shift ? SASH_BIG_STEP : SASH_STEP);
  const sign = edge === "start" ? -1 : 1;
  const axis = orientation === "vertical" ? { prev: "ArrowLeft", next: "ArrowRight" } : { prev: "ArrowUp", next: "ArrowDown" };
  const delta = key === axis.prev ? -step * sign : key === axis.next ? step * sign : 0;
  return delta ? clampSash(value + delta, min, max) : null;
}

export type SashProps = {
  size: number;
  min: number;
  max: number;
  defaultSize: number;
  onSize: (px: number) => void;
  /** Px per arrow key, Shift included, when 16 and 64 do not fit the unit the sash moves in (a canvas line). */
  step?: number;
  /** Called on Enter, Space or double-click when resetting clears an override rather than storing `defaultSize`. */
  onReset?: () => void;
  /** Live drag callback during pointer moves; called with `null` if Escape cancels the drag. */
  onDrag?: (px: number | null) => void;
  /** `id` of the controlled pane (`aria-controls`). */
  controls: string;
  /** Accessible name from the controlled pane (e.g. `"Watchlist width"`). */
  name: string;
  orientation?: SashOrientation;
  /** Edge of the controlled pane the sash sits on: `"start"` (left/top) grows on Left/Up; `"end"` (right/bottom) grows on Right/Down. */
  edge?: SashEdge;
  className?: string;
  style?: CSSProperties;
  eid?: string;
};

export default function Sash({
  size,
  min,
  max,
  defaultSize,
  onSize,
  step,
  onReset,
  onDrag,
  controls,
  name,
  orientation = "vertical",
  edge = "start",
  className,
  style,
  eid,
}: SashProps) {
  const drag = useRef<{ pos: number; from: number; at: number; pointerId: number } | null>(null);
  const hi = Math.max(min, max);
  const now = clampSash(size, min, hi);
  const sign = edge === "start" ? -1 : 1;

  const reset = () => (onReset ? onReset() : onSize(clampSash(defaultSize, min, hi)));

  return (
    <div
      className={className}
      style={style}
      data-eid={eid}
      role="separator"
      aria-orientation={orientation}
      aria-controls={controls}
      aria-label={name}
      aria-valuemin={Math.round(min)}
      aria-valuemax={Math.round(hi)}
      aria-valuenow={now}
      tabIndex={0}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.preventDefault();
        event.stopPropagation();
        event.currentTarget.setPointerCapture(event.pointerId);
        event.currentTarget.focus();
        event.currentTarget.dataset.drag = "";
        drag.current = { pos: orientation === "vertical" ? event.clientX : event.clientY, from: now, at: now, pointerId: event.pointerId };
      }}
      onPointerMove={(event) => {
        const held = drag.current;
        if (!held) return;
        const cur = orientation === "vertical" ? event.clientX : event.clientY;
        held.at = clampSash(held.from + sign * (cur - held.pos), min, hi);
        event.currentTarget.setAttribute("aria-valuenow", String(held.at));
        (onDrag ?? onSize)(held.at);
      }}
      onLostPointerCapture={(event) => {
        const held = drag.current;
        if (!held) return;
        drag.current = null;
        delete event.currentTarget.dataset.drag;
        // A drag ending where it began (a double-click's press, a clamped pull) pins nothing but ends its preview.
        if (held.at !== held.from) onSize(held.at);
        else {
          event.currentTarget.setAttribute("aria-valuenow", String(now));
          onDrag?.(null);
        }
      }}
      onDoubleClick={() => reset()}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          const held = drag.current;
          if (!held) return;
          event.preventDefault();
          event.stopPropagation();
          drag.current = null;
          delete event.currentTarget.dataset.drag;
          if (event.currentTarget.hasPointerCapture(held.pointerId)) {
            event.currentTarget.releasePointerCapture(held.pointerId);
          }
          event.currentTarget.setAttribute("aria-valuenow", String(held.from));
          if (onDrag) onDrag(null);
          else onSize(held.from);
          return;
        }
        if (event.metaKey || event.ctrlKey || event.altKey) return;
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          event.stopPropagation();
          reset();
          return;
        }
        const next = stepSash({
          key: event.key,
          shift: event.shiftKey,
          step,
          orientation,
          edge,
          value: now,
          min,
          max: hi,
          defaultValue: defaultSize,
        });
        if (next === null) return;
        event.preventDefault();
        event.stopPropagation();
        onSize(next);
      }}
    />
  );
}
