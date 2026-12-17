// A pointer-following tooltip's hold (WCAG 1.4.13: dismissible, hoverable, persistent), shared by `Chart`'s tip and the price chart's layer tip.
import { useEffect, useRef, useState, type RefObject } from "react";
import { useOverlay } from "../ui/overlays";
import { DWELL_MS, keeps } from "./tip";

type Point = { x: number; y: number };

/** `el`'s rect in its containing block's coordinates, where the caller's pointer is. */
function rectOf(el: HTMLElement) {
  const r = el.getBoundingClientRect();
  const parent = el.offsetParent ?? document.documentElement;
  const o = parent.getBoundingClientRect();
  return { x: r.left - o.left - parent.clientLeft, y: r.top - o.top - parent.clientTop, w: r.width, h: r.height };
}

/**
 * The hold of the tooltip `tip`, drawn while `shown`. Call `move(item, at)` on each pointer move, `item` the hovered row, cell or tile
 * (compared by `===`; null over none) and `at` the pointer in the coordinates of the tip's containing block: it answers true while a
 * pin keeps the shown item, when the caller leaves its tip as it is. `leave()` when the pointer leaves the plot. After `DWELL_MS`
 * still on an item the tip is `pinned` (it takes the pointer) until the pointer leaves the box `keeps` spans; Esc (the overlay stack's
 * topmost, `useOverlay`) makes it `hidden` until the item changes. `move` and `leave` are stable.
 */
export function useTipHold(tip: RefObject<HTMLElement | null>, shown: boolean) {
  const [hidden, setHidden] = useState(false);
  const [pinned, setPinned] = useState(false);
  const state = useRef({ item: null as unknown, pin: null as Point | null, hidden: false, timer: undefined as ReturnType<typeof setTimeout> | undefined });

  const [act] = useState(() => {
    const s = state.current;
    const pin = (at: Point | null) => {
      s.pin = at;
      setPinned(at !== null);
    };
    const hide = (yes: boolean) => {
      s.hidden = yes;
      setHidden(yes);
    };
    return {
      pin,
      hide,
      move(item: unknown, at: Point): boolean {
        if (s.pin && tip.current && keeps(s.pin, rectOf(tip.current), at)) return true;
        if (s.pin) pin(null);
        if (item !== s.item) {
          s.item = item;
          hide(false);
        }
        clearTimeout(s.timer);
        if (item !== null && !s.hidden) s.timer = setTimeout(() => pin(at), DWELL_MS);
        return false;
      },
      leave() {
        clearTimeout(s.timer);
        s.item = null;
        pin(null);
        hide(false);
      },
    };
  });

  useEffect(() => () => clearTimeout(state.current.timer), []);
  // An overlay, so Esc closes the tip alone, and a framed pane's tip hears the host's Esc through the frame's overlay depth.
  useOverlay(() => {
    clearTimeout(state.current.timer);
    act.pin(null);
    act.hide(true);
  }, shown && !hidden);

  return { hidden, pinned, move: act.move, leave: act.leave };
}
