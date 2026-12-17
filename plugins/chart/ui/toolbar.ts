// What the chart's toolbar fills, heads and panes share: the symbol search's ask and the open Compare dialog.
import { useSyncExternalStore } from "react";

function store<T>(start: T) {
  let value = start;
  const heard = new Set<() => void>();
  const subscribe = (hear: () => void) => {
    heard.add(hear);
    return () => heard.delete(hear);
  };
  return {
    get: () => value,
    use: () => useSyncExternalStore(subscribe, () => value),
    set: (next: T | ((was: T) => T)) => {
      value = typeof next === "function" ? (next as (was: T) => T)(value) : next;
      for (const hear of heard) hear();
    },
  };
}

/** The search's ask, a letter typed on a pane or a button; `n` makes each ask new. */
const search = store<{ key: string; n: number } | null>(null);
export const useSearch = search.use;
export const asked = search.get;
let live = false;
/** Whether a chart is live: an ask made while none is is dropped, never held for the next one. */
export const setLive = (now: boolean) => {
  live = now;
};
export const askSearch = (key: string) => {
  if (live) search.set((was) => ({ key, n: (was?.n ?? 0) + 1 }));
};
export const closeSearch = () => search.set(null);

/** The chart whose Compare dialog is open, asked by its head's Compare and its plot menu's row. */
const comparing = store<string | null>(null);
export const useComparing = comparing.use;
export const askCompare = (chart: string | null) => comparing.set(chart);
