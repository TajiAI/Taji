// A floating card's bottom-right corner (`base.css` `.corner`): a drag or an arrow key resizes the card, no smaller than
// `least` nor past `room()`; a double click or Enter resets it (`null`). The Agent card and the canvas's popup.
import { useRef, type PointerEvent } from "react";

export type Size = { w: number; h: number };

/** An arrow key's step in px; with Shift, four. */
const STEP = 16;

/** `size` no smaller than `least`, nor past `room`. */
export const fit = (size: Size, least: Size, room: Size): Size => ({
  w: Math.round(Math.max(least.w, Math.min(size.w, room.w))),
  h: Math.round(Math.max(least.h, Math.min(size.h, room.h))),
});

/** `size` is the card's as drawn when a drag or a key starts; `onLive` draws a drag's size as it goes (`null` once it ends); `onCommit` keeps a size, `null` the card's own. */
export default function Corner({ eid, name, size, least, room, onLive, onCommit }: { eid: string; name: string; size: () => Size; least: Size; room: () => Size; onLive: (size: Size | null) => void; onCommit: (size: Size | null) => void }) {
  const held = useRef<{ x: number; y: number; from: Size; room: Size; last: Size | null } | null>(null);
  return (
    <div
      className="corner"
      data-eid={eid}
      role="button"
      aria-label={name}
      aria-description="Arrow keys resize, Enter resets"
      tabIndex={0}
      onPointerDown={(event: PointerEvent<HTMLDivElement>) => {
        if (event.button !== 0) return;
        event.preventDefault();
        event.currentTarget.setPointerCapture(event.pointerId);
        held.current = { x: event.clientX, y: event.clientY, from: size(), room: room(), last: null };
      }}
      onPointerMove={(event) => {
        const drag = held.current;
        if (!drag) return;
        drag.last = fit({ w: drag.from.w + event.clientX - drag.x, h: drag.from.h + event.clientY - drag.y }, least, drag.room);
        onLive(drag.last);
      }}
      onLostPointerCapture={() => {
        const last = held.current?.last;
        held.current = null;
        onLive(null);
        if (last) onCommit(last);
      }}
      onDoubleClick={() => onCommit(null)}
      onKeyDown={(event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          return onCommit(null);
        }
        const step = event.shiftKey ? STEP * 4 : STEP;
        const by = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[event.key];
        if (!by) return;
        event.preventDefault();
        const from = size();
        onCommit(fit({ w: from.w + by[0]!, h: from.h + by[1]! }, least, room()));
      }}
    />
  );
}
