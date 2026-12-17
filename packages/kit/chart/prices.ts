// A chart's price window as another pane maps prices on it, by the chart's instrument (`future:NQZ26`): the price at
// its price pane's bottom and top, and that pane's client-px top and bottom. Window render state only.
import { useSyncExternalStore } from "react";

export type Prices = { p0: number; p1: number; top: number; bottom: number };

const windows = new Map<string, Prices>();
const heard = new Set<() => void>();

/** `symbol`'s window, the last published winning; `null` takes it away. */
export function publishPrices(symbol: string, prices: Prices | null): void {
  const was = windows.get(symbol);
  if (prices === null ? !was : was && was.p0 === prices.p0 && was.p1 === prices.p1 && was.top === prices.top && was.bottom === prices.bottom) return;
  if (prices === null) windows.delete(symbol);
  else windows.set(symbol, prices);
  for (const hear of heard) hear();
}

const subscribe = (hear: () => void) => {
  heard.add(hear);
  return () => void heard.delete(hear);
};

export const pricesNow = (symbol: string): Prices | null => windows.get(symbol) ?? null;

/** `symbol`'s published window, re-rendering the caller on each change; null where no chart publishes it. */
export function usePrices(symbol: string | null): Prices | null {
  const now = () => (symbol === null ? null : pricesNow(symbol));
  return useSyncExternalStore(subscribe, now, now);
}

/** `price`'s client y on `prices`. */
export const yOf = ({ p0, p1, top, bottom }: Prices, price: number): number => bottom + ((price - p0) / (p1 - p0)) * (top - bottom);
