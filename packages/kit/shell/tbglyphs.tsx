// The top bar's own glyphs, drawn by us: a 28×28 box, 1px butt-capped strokes on half-pixels,
// free ends on whole ones, so they stay crisp at 1× (the bar style menu's row glyphs are 28px,
// packages/kit/ui/glyphs.test.tsx holds the rule).
import type { ReactElement } from "react";

/** How a pane draws its bars: the pane `view`'s `style`. */
export type Style =
  | "candles"
  | "bars"
  | "hollow_candles"
  | "volume_candles"
  | "line"
  | "line_markers"
  | "step_line"
  | "area"
  | "hlc_area"
  | "baseline"
  | "columns"
  | "high_low"
  | "heikin"
  | "renko"
  | "line_break"
  | "kagi"
  | "point_figure"
  | "range";

/** The styles built on ticks: in the menu, never drawn. */
export type TickStyle = "volume_footprint" | "tpo" | "session_volume_profile";

type Props = { size?: number };

/** `round` keeps round caps for a glyph whose shape is open curves. */
function glyph(body: ReactElement, fill = false, round = false) {
  return ({ size = 28 }: Props) => (
    <svg width={size} height={size} viewBox="0 0 28 28" fill={fill ? "currentColor" : "none"} stroke="currentColor" strokeWidth={1} strokeLinecap={round ? "round" : "butt"} strokeLinejoin={round ? "round" : "miter"} aria-hidden>
      {body}
    </svg>
  );
}

/** Indicators: three columns under a rising line. */
export const Indicators = glyph(<path d="M6.5 23V17.5h3V23M12.5 23V14.5h3V23M18.5 23V11.5h3V23M5 14.5l6-5 5 3 7.5-7M19 5.5h4.5V10" />);

/** Create alert: a clock face, its hand turned left, a plus over its open lower right. */
export const Alert = glyph(<path d="M13.5 22.5A8 8 0 1 1 21.5 14.5M13.5 9v5.5H10M7.35 4.75L4.05 8.2M19.35 4.75l3.3 3.45M19.5 16v9M15 20.5h9" />);

export const Undo = glyph(<path d="M8.5 9.5h9a5 5 0 0 1 0 10H10M11.5 6.5l-3 3 3 3" />);
export const Redo = glyph(<path d="M19.5 9.5h-9a5 5 0 0 0 0 10H18M16.5 6.5l3 3-3 3" />);

/** Quick search: a lens with a spark in it. */
export const Quick = glyph(<path d="M18.2 18.2l5.3 5.3M19.5 12a7.5 7.5 0 1 1-15 0 7.5 7.5 0 0 1 15 0zM12.5 7.5l-2.5 5h4l-2.5 5" />);

/** Settings: a hexagon round a ring. */
export const Gear = glyph(<path d="M14 4.5l8.5 4.75v9.5L14 23.5l-8.5-4.75v-9.5zM17 14a3 3 0 1 1-6 0 3 3 0 0 1 6 0z" />);

export const Fullscreen = glyph(<path d="M5.5 11V5.5H11M17 5.5h5.5V11M22.5 17v5.5H17M11 22.5H5.5V17" />);

export const Star = glyph(<path d="M14 5.5l2.6 5.4 5.9.8-4.3 4.1 1 5.8-5.2-2.8-5.2 2.8 1-5.8-4.3-4.1 5.9-.8z" />);
export const StarOn = glyph(<path d="M14 5.5l2.6 5.4 5.9.8-4.3 4.1 1 5.8-5.2-2.8-5.2 2.8 1-5.8-4.3-4.1 5.9-.8z" />, true);

/** The right bar's top three, drawn in its 44px box at a 1px stroke; `size` 28
 *  crops the box to the glyph's middle 28 units, the stroke still 1px. */
function bar(body: ReactElement) {
  return ({ size = 44 }: Props = {}) => (
    <svg width={size} height={size} viewBox={size === 28 ? "8 8 28 28" : "0 0 44 44"} fill="none" stroke="currentColor" strokeWidth={1} aria-hidden>
      {body}
    </svg>
  );
}
/** Watchlist, details, and news: a pennant, two lines on it. */
export const Watchlist = bar(<path d="M12.5 11.5h19v22l-9.5-4.5-9.5 4.5zM16 16.5h12M16 22.5h12" />);
/** Alerts: an alarm clock, its hands at three and its two bells. */
export const Alarm = bar(<path d="M33 22a10.5 10.5 0 1 1-21 0 10.5 10.5 0 0 1 21 0zM22.5 16v8.5h5.5M9.5 13.5l4-4M35.5 13.5l-4-4" />);

/** The bottom bar's Maximize chart: two corners out, 18px; Restore chart, the same corners in. */
export function Maximize({ on }: { on: boolean }) {
  return (
    <svg width={18} height={18} viewBox="0 0 18 18" fill="none" stroke="currentColor" strokeWidth={1} aria-hidden>
      <path d={on ? "M10.5 2v5.5H16M7.5 16v-5.5H2" : "M10 2.5h5.5V8M8 15.5H2.5V10"} />
    </svg>
  );
}

/** A split button's 18px chevron. */
export function Chevron() {
  return (
    <svg width={18} height={18} viewBox="0 0 18 18" fill="none" stroke="currentColor" strokeWidth={1} aria-hidden>
      <path d="M5.5 7.5l3.5 3.5 3.5-3.5" />
    </svg>
  );
}

/** The Indicators favourites trigger's chevron: an 8x4 filled path, ~1.4px thick. */
export function Caret() {
  return (
    <svg width={8} height={4} viewBox="0 0 8 4" fill="currentColor" aria-hidden>
      <path d="M0 0h2l2 2 2-2h2L4 4z" />
    </svg>
  );
}

/** Each bar style's glyph, at its place in the menu, the tick styles' too. */
export const STYLE_GLYPHS: Record<Style | TickStyle, (props: Props) => ReactElement> = {
  bars: glyph(<path d="M9.5 5v18M6 9.5h3.5M9.5 18.5H13M18.5 8v14M15 11.5h3.5M18.5 18.5H22" />),
  candles: glyph(<path d="M10.5 4v3.5M10.5 20.5V24M8.5 7.5h4v13h-4zM18.5 7v3.5M18.5 18.5V21M16.5 10.5h4v8h-4z" />),
  hollow_candles: glyph(
    <>
      <path d="M10.5 5v3.5M10.5 19.5V23M8.5 8.5h4v11h-4zM18.5 7v4.5M18.5 17.5V21" />
      <path d="M16.5 11.5h4v6h-4z" fill="currentColor" />
    </>,
  ),
  volume_candles: glyph(<path d="M8.5 5v4.5M8.5 19.5V23M7.5 9.5h2v10h-2zM18.5 6v3.5M18.5 20.5V23M14.5 9.5h8v11h-8z" />),
  line: glyph(<path d="M4 19.5l6-7 5 4 9-9" />),
  line_markers: glyph(<path d="M5.5 19l4-5M11 13l3 2.5M16.5 15l5.5-6M11.5 12.5a1.5 1.5 0 1 1-3 0 1.5 1.5 0 0 1 3 0zM16.5 16a1.5 1.5 0 1 1-3 0 1.5 1.5 0 0 1 3 0zM24.5 7.5a1.5 1.5 0 1 1-3 0 1.5 1.5 0 0 1 3 0z" />),
  step_line: glyph(<path d="M4 20.5h5.5v-6h5v3h5v-10h4.5" />),
  area: glyph(<path d="M4 18.5l6-7 5 4 9-9M4 23.5h20M7 21.5l3-3M11 21.5l4-4M16 21.5l4-4M21 21.5l3-3" />),
  hlc_area: glyph(<path d="M4 13.5l6-5 5 3 9-7M4 21.5l6-5 5 3 9-7M7 16.5l3-3M12 17.5l3-3M17 15.5l3-3M21 12.5l2-2" />),
  baseline: glyph(<path d="M4 20.5l5-8 4 3 3-6 3 4 5-6M4 14.5h2M8 14.5h2M12 14.5h2M16 14.5h2M20 14.5h2M24 14.5h1" />),
  columns: glyph(<path d="M5.5 23.5v-8h4v8M12.5 23.5v-13h4v13M19.5 23.5v-17h4v17M4 23.5h20" />),
  high_low: glyph(<path d="M8.5 6.5h4v14h-4zM16.5 9.5h4v12h-4z" />),
  volume_footprint: glyph(<path d="M14.5 4v3.5M14.5 20.5V24M9.5 7.5h10v13h-10zM9.5 11.5h10M9.5 15.5h10M14.5 7.5v13" />),
  tpo: glyph(<path d="M5.5 6.5h3v3h-3zM5.5 10.5h3v3h-3zM9.5 10.5h3v3h-3zM5.5 14.5h3v3h-3zM9.5 14.5h3v3h-3zM13.5 14.5h3v3h-3zM5.5 18.5h3v3h-3zM9.5 18.5h3v3h-3z" />),
  session_volume_profile: glyph(<path d="M5.5 4v20M5.5 6.5H12M5.5 9.5H16M5.5 12.5H21M5.5 15.5H23M5.5 18.5H17M5.5 21.5H12" />),
  heikin: glyph(<path d="M10.5 6v3.5M8.5 9.5h4v12h-4zM18.5 4v4.5M18.5 15.5v3.5M16.5 8.5h4v7h-4z" />),
  renko: glyph(<path d="M5.5 17.5h5v5h-5zM11.5 11.5h5v5h-5zM17.5 5.5h5v5h-5z" />),
  line_break: glyph(<path d="M5.5 15.5h4v7h-4zM10.5 11.5h4v4h-4zM15.5 4.5h4v7h-4zM20.5 8.5h3v5h-3z" />),
  kagi: glyph(<path d="M5 22.5h3.5v-9h4v5h4V7.5h4v6h3.5" />),
  point_figure: glyph(<path d="M6 6l4 4M10 6l-4 4M6 11l4 4M10 11l-4 4M6 16l4 4M10 16l-4 4M20.5 10a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0zM20.5 15.5a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0z" />),
  range: glyph(<path d="M7.5 22v-6M7.5 18.5H5M7.5 16.5H11M14.5 17V9M14.5 15.5H12M14.5 10.5H17M20.5 12V5M20.5 10.5H18M20.5 6.5H23M18 23.5h5" />),
};
