// The mini-monitors, one pane each in a window of its own (`main.ts` `openMonitor`): the main page's ask validated
// across the bridge, the bounds kept in `taji.monitor.window`, and the windows open, `MAX_OPEN` at most, keyed by pane.
import type { Rect } from "./agent";

export type MonitorAsk = { desk: string; pane: number; title: string };

export const MIN_WIDTH = 260;
export const MIN_HEIGHT = 160;
export const MAX_OPEN = 4;
const SIZE = { width: 340, height: 240 };
const ID = /^[\w.:-]{1,128}$/;

/** The main page's ask for a mini-monitor: `desk` held to `ID`, `pane` a pane id, `title` clipped, any other member dropped. */
export function monitorAskOf(value: unknown): MonitorAsk | null {
  if (typeof value !== "object" || value === null) return null;
  const { desk, pane, title } = value as Record<string, unknown>;
  if (typeof desk !== "string" || !ID.test(desk) || !Number.isSafeInteger(pane) || (pane as number) < 0 || typeof title !== "string" || !title) return null;
  return { desk, pane: pane as number, title: title.slice(0, 128) };
}

const isRect = (r: unknown): r is Rect =>
  typeof r === "object" && r !== null && (["x", "y", "width", "height"] as const).every((k) => Number.isFinite((r as Rect)[k]));

/** How far a window opens from one already in its place, down and right, or up and left where its display has no room for that. */
const STEP = 24;

/** Where a window opens: `at`, clear of the `open` ones. */
export function placed(kept: unknown, on: (r: Rect) => Rect, home: Rect, open: Rect[]): Rect {
  const at = alone(kept, on, home);
  const area = on(at);
  const way = (from: number, size: number, end: number) => (from + size + STEP * open.length <= end ? STEP : -STEP);
  const [right, down] = [way(at.x, at.width, area.x + area.width), way(at.y, at.height, area.y + area.height)];
  // Half a step, not the same point: a display scaled by a fraction gives a window's bounds back rounded.
  while (open.some((one) => Math.abs(one.x - at.x) < STEP / 2 && Math.abs(one.y - at.y) < STEP / 2)) {
    at.x += right;
    at.y += down;
  }
  return at;
}

/** The kept bounds where they overlap the work area `on` matches them to, else the default size centred on `home`. */
function alone(kept: unknown, on: (r: Rect) => Rect, home: Rect): Rect {
  if (isRect(kept) && kept.width >= MIN_WIDTH && kept.height >= MIN_HEIGHT) {
    const area = on(kept);
    const across = Math.min(kept.x + kept.width, area.x + area.width) - Math.max(kept.x, area.x);
    const down = Math.min(kept.y + kept.height, area.y + area.height) - Math.max(kept.y, area.y);
    if (across > 0 && down > 0) return { ...kept };
  }
  const width = Math.min(SIZE.width, home.width);
  const height = Math.min(SIZE.height, home.height);
  return { x: Math.round(home.x + (home.width - width) / 2), y: Math.round(home.y + (home.height - height) / 2), width, height };
}

/** What the registry asks of a `BrowserWindow`. */
export type MonitorWindow = {
  on(event: "closed", listener: () => void): unknown;
  close(): void;
  setAlwaysOnTop(onTop: boolean): void;
};

export function monitors<W extends MonitorWindow>() {
  const held = new Map<unknown, { ask: MonitorAsk; window: W }>();
  return {
    /** The pane's window, `make`'s where it has none (`opened`); null when `MAX_OPEN` others are open. */
    open(ask: MonitorAsk, make: () => W): { window: W; opened: boolean } | null {
      const one = held.get(ask.pane);
      if (one) return { window: one.window, opened: false };
      if (held.size >= MAX_OPEN) return null;
      const window = make();
      held.set(ask.pane, { ask, window });
      window.on("closed", () => void (held.get(ask.pane)?.window === window && held.delete(ask.pane)));
      return { window, opened: true };
    },
    get: (pane: unknown): W | null => held.get(pane)?.window ?? null,
    closeAll() {
      const all = [...held.values()];
      held.clear();
      for (const { window } of all) window.close();
    },
    setOnTop(pane: unknown, onTop: unknown) {
      if (typeof onTop === "boolean") held.get(pane)?.window.setAlwaysOnTop(onTop);
    },
    list: (): MonitorAsk[] => [...held.values()].map(({ ask }) => ask),
  };
}
