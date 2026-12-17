// The favourite drawing tools: a star on an All tools row keeps the tool, and while one is kept a floating bar
// over the chart holds a 40px button per tool (a 28px glyph in 6px sides) behind a grip, dragged anywhere and kept there; the strip's star shows or
// hides it. Window state, in the kernel's settings.
import { GripVertical } from "lucide-react";
import { useEffect, useReducer, useRef, useState, useSyncExternalStore, type PointerEvent as ReactPointerEvent } from "react";
import { createPortal } from "react-dom";
import { useStrip, type ToolId } from "./tool";
import type { Glyph } from "@taji/kit/ui/glyphs";
import { keep, setting } from "@taji/plugin";

const STARS = "taji.drawings.favorites";
const SHOWN = "taji.drawings.favorites.shown";
const AT = "taji.drawings.favorites.at";
/** The bar's default top under the chart card's: the 99px in a window whose chart starts 42px down. */
const UNDER_CHART = 57;

const kept = (key: string): unknown => setting<unknown>(key, null);
/** What storage held, kept only where well shaped: the starred tools' ids, shown, the bar's place. */
export const toolStarsOf = (held: unknown): ToolId[] => (Array.isArray(held) ? held.filter((one): one is ToolId => typeof one === "string") : []);
export const placeOf = (held: unknown): { left: number; top: number } | null =>
  typeof held === "object" && held !== null && typeof (held as { left?: unknown }).left === "number" && typeof (held as { top?: unknown }).top === "number"
    ? { left: (held as { left: number }).left, top: (held as { top: number }).top }
    : null;

/** `at` held inside a `w` by `h` window for a bar `width` wide and 38px tall, kept place or drag alike. */
export const placed = (at: { left: number; top: number }, width: number, w: number, h: number) => ({
  left: Math.max(0, Math.min(w - width, at.left)),
  top: Math.max(0, Math.min(h - 38, at.top)),
});

type State = { stars: ToolId[]; shown: boolean };
let state: State | null = null;
const now = () => (state ??= { stars: toolStarsOf(kept(STARS)), shown: kept(SHOWN) !== false });
const heard = new Set<() => void>();
const hear = (one: () => void) => (heard.add(one), () => void heard.delete(one));
function set(next: State) {
  state = next;
  keep(STARS, next.stars);
  keep(SHOWN, next.shown);
  heard.forEach((one) => one());
}
export const useFavoriteDrawings = () => useSyncExternalStore(hear, now);
/** `stars` with `tool` starred at the end, or unstarred if it was. */
export const starredTools = (stars: ToolId[], tool: ToolId) => (stars.includes(tool) ? stars.filter((one) => one !== tool) : [...stars, tool]);
export const starTool = (tool: ToolId) => set({ ...now(), stars: starredTools(now().stars, tool) });
export const showFavoriteDrawings = (shown: boolean) => set({ ...now(), shown });

/** The bar, where it was dropped, else centred on the window at the height over the chart. */
export default function FavoriteDrawings({ tools, onArm }: { tools: { id: ToolId; name: string; icon: Glyph }[]; onArm: (id: ToolId) => void }) {
  const { stars, shown } = useFavoriteDrawings();
  const strip = useStrip();
  const [at, setAt] = useState(() => placeOf(kept(AT)));
  const grip = useRef<{ x: number; y: number; left: number; top: number } | null>(null);
  const [, resized] = useReducer((n: number) => n + 1, 0);
  useEffect(() => {
    addEventListener("resize", resized);
    return () => removeEventListener("resize", resized);
  }, []);
  const starred = stars.map((id) => tools.find((tool) => tool.id === id)).filter((tool) => tool !== undefined);
  if (!shown || starred.length === 0) return null;
  const width = 24 + 40 * starred.length;
  const chartTop = document.querySelector(".fr-chart")?.getBoundingClientRect().top ?? 0;
  const place = placed(at ?? { left: Math.round(innerWidth / 2 - width / 2), top: Math.round(chartTop + UNDER_CHART) }, width, innerWidth, innerHeight);
  const drag = {
    onPointerDown: (event: ReactPointerEvent<HTMLElement>) => {
      event.currentTarget.setPointerCapture(event.pointerId);
      grip.current = { x: event.clientX, y: event.clientY, ...place };
    },
    onPointerMove: (event: ReactPointerEvent<HTMLElement>) => {
      const from = grip.current;
      if (from) setAt(placed({ left: from.left + event.clientX - from.x, top: from.top + event.clientY - from.y }, width, innerWidth, innerHeight));
    },
    onPointerUp: () => {
      grip.current = null;
      keep(AT, place);
    },
  };
  return createPortal(
    <div className="drawing-bar float-bar fd-bar" role="toolbar" aria-label="Favorite drawing tools" data-eid="favorites.drawings" style={place}>
      <span className="fb-grip" role="img" aria-label="Move the toolbar" {...drag}>
        <GripVertical size={16} strokeWidth={1.75} />
      </span>
      {starred.map(({ id, name, icon: Icon }) => (
        <button key={id} type="button" className="fb-btn" data-tool={id} aria-label={name} data-tip={name} aria-pressed={strip.tool === id} onClick={() => onArm(id)}>
          <Icon />
        </button>
      ))}
    </div>,
    document.body,
  );
}
