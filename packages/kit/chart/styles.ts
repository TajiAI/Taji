// The chart's styles, each by its name.
import type { Style } from "../shell/tbglyphs";

export const STYLES: readonly { id: Style; name: string }[] = [
  { id: "bars", name: "Bars" },
  { id: "candles", name: "Candles" },
  { id: "hollow_candles", name: "Hollow candles" },
  { id: "volume_candles", name: "Volume candles" },
  { id: "line", name: "Line" },
  { id: "line_markers", name: "Line with markers" },
  { id: "step_line", name: "Step line" },
  { id: "area", name: "Area" },
  { id: "hlc_area", name: "HLC area" },
  { id: "baseline", name: "Baseline" },
  { id: "columns", name: "Columns" },
  { id: "high_low", name: "High-low" },
  { id: "heikin", name: "Heikin Ashi" },
  { id: "renko", name: "Renko" },
  { id: "line_break", name: "Line break" },
  { id: "kagi", name: "Kagi" },
  { id: "point_figure", name: "Point & figure" },
  { id: "range", name: "Range" },
];
