// The watchlist's picked row, per chart the pane follows (the desk's while none): the `watchlist` pane writes it, the
// `details` pane reads it, so panes of one chart share it and another chart's do not. A pick holds while its chart shows
// the picked symbol, or the one it was picked over until the chart takes the pick; any other symbol (set from another chart, a linked chart's fan, an
// agent) ends it, so Details follows the chart again.
import { useEffect, useSyncExternalStore } from "react";
import { useNode } from "@taji/plugin";

type Held = { symbol: string; over: string | null };
const held = new Map<string, Held>();
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => (listeners.add(listener), () => void listeners.delete(listener));

const keyOf = (deskId: string, chart: string | null) => chart ?? deskId;
const valid = (one: Held | undefined, shown: string | null): one is Held => !!one && (shown === null || shown === one.over || shown === one.symbol);

/** Picks `symbol` on the chart the pane follows, which shows `shown` now; null clears. */
export function pick(deskId: string, chart: string | null, symbol: string | null, shown: string | null): void {
  const key = keyOf(deskId, chart);
  const was = held.get(key);
  if (symbol === null ? !was : was?.symbol === symbol && was.over === shown) return;
  if (symbol === null) held.delete(key);
  else held.set(key, { symbol, over: shown });
  listeners.forEach((one) => one());
}

/** The chart took `symbol` (its `set_symbol` answered 200): from now any other symbol, `over` included, ends the pick. */
export function arrived(deskId: string, chart: string | null, symbol: string): void {
  const key = keyOf(deskId, chart);
  if (held.get(key)?.symbol === symbol) held.set(key, { symbol, over: symbol });
}

/** The picked row of the chart the pane follows (`chart`, a node), null with none or once its chart shows another symbol. */
export function usePicked(deskId: string | null, chart: string | null): string | null {
  const shown = useNode<{ symbol: string | null }>(chart ? `${chart}/view` : null).data?.symbol ?? null;
  const key = deskId ? keyOf(deskId, chart) : null;
  const now = () => {
    const one = key === null ? undefined : held.get(key);
    return valid(one, shown) ? one.symbol : null;
  };
  const picked = useSyncExternalStore(subscribe, now, now);
  const stale = key !== null && held.has(key) && picked === null;
  useEffect(() => {
    if (stale) pick(deskId!, chart, null, shown);
  }, [stale, deskId, chart, shown]);
  return picked;
}
