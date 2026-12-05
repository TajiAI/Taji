// The frame's one switch to the phone's arrangement: a touch screen under 700px wide (a foldable's 382 to 951px crosses it
// live; a desktop window that narrow keeps the window's frame), or a phone on its side, which is wider (844x390) but no taller
// than 500px. `ui/src/shell/compact.css` holds the same two queries.
import { useSyncExternalStore } from "react";

const COMPACT = "(max-width: 699.98px) and (pointer: coarse)";
const LANDSCAPE = "(pointer: coarse) and (max-height: 499.98px)";

/** `compact` the header, strip, one pane and the bar; `landscape` the front pane alone; null the window's frame. */
export type Compact = "compact" | "landscape" | null;

const now = (): Compact => (matchMedia(LANDSCAPE).matches ? "landscape" : matchMedia(COMPACT).matches ? "compact" : null);
const onChange = (told: () => void) => {
  const queries = [COMPACT, LANDSCAPE].map((query) => matchMedia(query));
  for (const query of queries) query.addEventListener("change", told);
  return () => queries.forEach((query) => query.removeEventListener("change", told));
};

export const useCompact = (): Compact => useSyncExternalStore(onChange, now, () => null);
