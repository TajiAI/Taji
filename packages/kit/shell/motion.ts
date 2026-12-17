import type { Transition } from "motion/react";

/** The hover settle: critically damped, no overshoot, the bulk of the move in 300 ms. */
export const settle: Transition = { type: "spring", bounce: 0, visualDuration: 0.3 };

/** A hidden surface's slide: a drawer's long deceleration (iOS's sheet curve), its bulk early and its last pixels slow. */
export const drawer = (): Transition => ({ duration: durOf("--dur-drawer"), ease: [0.32, 0.72, 0, 1] });

const durs = new Map<string, number>();
let watched = false;

/** A `--dur-*` token in seconds, read off the root once and again only once the reduced-motion preference turns
 *  (`tokens.css` collapses them under it): a render never forces a style read. The build's minifier respells `420ms`
 *  as `.42s`, so the unit is read too. */
export function durOf(name: string): number {
  if (!watched) {
    watched = true;
    matchMedia("(prefers-reduced-motion: reduce)").addEventListener("change", () => durs.clear());
  }
  let seconds = durs.get(name);
  if (seconds === undefined) {
    const value = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
    durs.set(name, (seconds = parseFloat(value) / (value.endsWith("ms") ? 1000 : 1)));
  }
  return seconds;
}
