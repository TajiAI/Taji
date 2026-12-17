// Each chart pane's acts by its chart node: the toolbar reaches the focused one's, a bottom bar its own, as they act.
import type { PaneApi } from "./Pane";

const apis = new Map<string, PaneApi>();

export function setApi(chart: string, api: PaneApi | null): void {
  if (api) apis.set(chart, api);
  else apis.delete(chart);
}

export const apiOf = (chart: string | null): PaneApi | null => (chart && apis.get(chart)) || null;
