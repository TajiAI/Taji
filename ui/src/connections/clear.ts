// A full-window page's clearance for the link sheet: while the sheet is open (not a phone's, which docks to the foot),
// the page's right padding that keeps its content out from under the sheet; null while it is shut.
import { useLayoutEffect, useState, type RefObject } from "react";
import { useLinkOpen } from "../link/Sheet";
import { onPhone } from "@taji/plugin/host";

/** The link sheet's 420 px and 32 px of air before it: nothing sits under it. */
const SHEET_CLEAR = 420 + 32;

export function useSheetClear(main: RefObject<HTMLElement | null>): number | null {
  const sheet = useLinkOpen() && !onPhone();
  const [clear, setClear] = useState<number | null>(null);
  useLayoutEffect(() => {
    const box = main.current;
    if (!box) return;
    const occupied = sheet ? SHEET_CLEAR : null;
    const measure = () => {
      setClear(occupied !== null ? Math.max(32, box.getBoundingClientRect().right - (window.innerWidth - occupied)) : null);
    };
    measure();
    // `clear` moves the observed box: a frame later, not inside the delivery.
    let frame = 0;
    const watch = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(measure);
    });
    watch.observe(box);
    window.addEventListener("resize", measure);
    return () => {
      watch.disconnect();
      cancelAnimationFrame(frame);
      window.removeEventListener("resize", measure);
    };
  }, [sheet, main]);
  return clear;
}
