// Where the main window opens (`main.ts` `open`, and the hand-off's starting page): the bounds, maximized and full screen
// it was last left at, in a file of its own under the state dir, as the window opens before the kernel answers.
import { readFileSync, writeFileSync } from "node:fs";
import { placed, type Rect } from "./agent";

/** `CHART_LEAST` (ui/src/shell/Frame.tsx): narrower, the book chip's stage tag covers More or clips. */
export const MIN_WIDTH = 580;
/** Wide enough for the full rail (its collapse is at 1300 px). */
const SIZE = { width: 1440, height: 900 };
/** The title bar's height, and how much of its width must show, for a pointer to take it. */
const TITLE = { height: 32, width: 100 };

export type Place = { bounds: Rect; maximized: boolean; fullScreen: boolean };

/** What `keep` asks of a `BrowserWindow`. */
type PlacedWindow = {
  on(event: "resize" | "move" | "maximize" | "unmaximize" | "enter-full-screen" | "leave-full-screen" | "close", listener: () => void): unknown;
  isDestroyed(): boolean;
  isMaximized(): boolean;
  isFullScreen(): boolean;
  getNormalBounds(): Rect;
};

/** `r` as it is where it fits `area` with its title bar in reach, else shrunk and moved inside: a smaller display than the one it was left on. */
function inside(r: Rect, area: Rect): Rect {
  const across = Math.min(r.x + r.width, area.x + area.width) - Math.max(r.x, area.x);
  const fits = r.width <= area.width && r.height <= area.height;
  if (fits && across >= TITLE.width && r.y >= area.y && r.y + TITLE.height <= area.y + area.height) return r;
  const width = Math.min(r.width, area.width);
  const height = Math.min(r.height, area.height);
  const within = (at: number, from: number, to: number) => Math.min(Math.max(at, from), to);
  return { x: within(r.x, area.x, area.x + area.width - width), y: within(r.y, area.y, area.y + area.height - height), width, height };
}

/** The place kept in `file`, `on` the work area of the display nearest a rectangle and `home` the primary display's. */
export function readPlace(file: string, on: (r: Rect) => Rect, home: Rect): Place {
  let kept: Partial<Place> | null = null;
  try {
    kept = JSON.parse(readFileSync(file, "utf8")) as Partial<Place> | null;
  } catch {
    // None kept yet, or one cut short: the default place.
  }
  const bounds = placed(kept?.bounds, on, home, { least: MIN_WIDTH, size: SIZE });
  return { bounds: inside(bounds, on(bounds)), maximized: kept?.maximized === true, fullScreen: kept?.fullScreen === true };
}

/** Keeps `window`'s place in `file` as it closes and `ms` after it last moved. */
export function keepPlace(file: string, window: PlacedWindow, was: Place, ms = 500) {
  let maximized = was.maximized;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const write = () => {
    clearTimeout(timer);
    if (window.isDestroyed()) return;
    const fullScreen = window.isFullScreen();
    // A Mac's full-screen window reads as maximized too.
    if (!fullScreen) maximized = window.isMaximized();
    try {
      writeFileSync(file, JSON.stringify({ bounds: window.getNormalBounds(), maximized, fullScreen } satisfies Place));
    } catch (err) {
      console.error(`taji ui: the window's place was not kept: ${(err as Error).message}`);
    }
  };
  const soon = () => {
    clearTimeout(timer);
    timer = setTimeout(write, ms);
  };
  for (const moved of ["resize", "move", "maximize", "unmaximize", "enter-full-screen", "leave-full-screen"] as const) window.on(moved, soon);
  window.on("close", write);
}
