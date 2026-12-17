// One chart pane's settings, `view.settings` (taji-pane-layout `settings.rs`): what
// the chart Settings dialog edits. The dialog previews its draft here, the
// window's alone, until Ok posts it in one `set_view` or Cancel drops it.
import { useSyncExternalStore } from "react";
import type { LineStyle } from "@taji/kit/chart/Sheet";
import type { ChartSettings } from "@taji/kit/chart/view";
import { useNode } from "@taji/plugin";

/** The kernel's defaults (`ChartSettings::default`), for a view that predates the field. */
export const DEFAULTS: ChartSettings = {
  prev_close_colors: false,
  body: true,
  body_up: "#1fc7a0",
  body_down: "#ff4d5e",
  wick: true,
  wick_up: "#1fc7a0",
  wick_down: "#ff4d5e",
  border: true,
  border_up: "#1fc7a0",
  border_down: "#ff4d5e",
  bar_up: "#1fc7a0",
  bar_down: "#ff4d5e",
  hlc_bars: false,
  line_color: "#2962ff",
  area_line: "#2962ff",
  hlc_high: "#00bcd4",
  hlc_low: "#e91e63",
  hlc_close: "#2962ff",
  baseline_top: "#1fc7a0",
  baseline_bottom: "#ff4d5e",
  baseline_level: 50,
  column_up: "#1fc7a0",
  column_down: "#ff4d5e",
  column_prev_close: true,
  high_low_color: "#2962ff",
  brick_up: "#1fc7a0",
  brick_down: "#ff4d5e",
  line_break_lines: 3,
  pnf_reversal: 3,
  pnf_one_step_back: false,
  box_percent: null,
  precision: null,
  logo: true,
  title: true,
  title_source: "description",
  ohlc: true,
  bar_change: true,
  volume: false,
  day_change: false,
  indicator_titles: true,
  indicator_inputs: true,
  indicator_values: true,
  indicators_folded: false,
  scale_modes: "hover",
  plus_button: true,
  // From here to no_overlap, the factory Labels and Lines.
  countdown: true,
  last_value: true,
  last_line: true,
  high_low_value: false,
  high_low_line: false,
  ext_value: true,
  ext_line: true,
  symbol_label: false,
  prev_close_value: false,
  prev_close_line: false,
  bid_ask_value: false,
  bid_ask_line: false,
  indicator_labels: false,
  indicator_value_labels: true,
  no_overlap: true,
  day_of_week: true,
  scale_price_only: false,
  auto_timeframe: true,
  auto_min_px: 1.5,
  auto_max_px: 30,
  auto_ladder: ["1m", "5m", "15m", "1h", "4h", "D", "W", "M"],
  background_type: "solid",
  background: "#0f0f0f",
  background_top: "#1f1f1f",
  grid_v: true,
  grid_v_color: "#3c3c3c",
  grid_v_style: "dotted",
  grid_h: true,
  grid_h_color: "#3c3c3c",
  grid_h_style: "dotted",
  separator_color: "#2e2e2e",
  crosshair_color: "#8c8c8c",
  crosshair_style: "dashed",
  scale_text: "#b8b8b8",
  nav_buttons: "hover",
  orders: true,
  executions: true,
  alert_lines: true,
  alert_color: "#dbdbdb",
  alert_active_only: true,
  alert_sound: true,
  alert_volume: 50,
  alert_hide_toasts: true,
  session_breaks: false,
  events_dividends: true,
  events_splits: true,
  events_earnings: true,
  events_news: true,
  events_insiders: false,
  events_filings: false,
  events_earnings_breaks: false,
};

const previews = new Map<string, Partial<ChartSettings>>();
const listeners = new Set<() => void>();
const told = () => listeners.forEach((one) => one());
const subscribe = (listener: () => void) => (listeners.add(listener), () => void listeners.delete(listener));

/** The dialog's draft drawn on `chart` before it is posted; `null` drops it. */
export function preview(chart: string, draft: Partial<ChartSettings> | null): void {
  if (draft) previews.set(chart, draft);
  else previews.delete(chart);
  told();
}

/** The view's settings alone, so the rest of the view renders nothing here. */
const settingsOf = (view: { settings?: Partial<ChartSettings> }) => view.settings;

/** What `chart` draws by: the kernel's settings under the dialog's draft. */
export function useChartSettings(chart: string): ChartSettings {
  const kept = useNode<{ settings?: Partial<ChartSettings> }, Partial<ChartSettings> | undefined>(`${chart}/view`, settingsOf).data;
  const held = () => previews.get(chart);
  // The server snapshot lets a test render the legend to markup.
  const draft = useSyncExternalStore(subscribe, held, held);
  return { ...DEFAULTS, ...kept, ...draft };
}

/** On and off in px; dashed is the crosshair's. */
const DASH: Record<LineStyle, [on: number, off: number]> = { solid: [1, 0], dashed: [4.5, 6.5], dotted: [1, 3] };

/** A 1px line's background in `color` and `style`, running `to` (CSS draws the grid and crosshair from these). */
export function stroke(color: string, style: LineStyle, to: "right" | "bottom"): string {
  const [on, off] = DASH[style];
  return off === 0 ? color : `repeating-linear-gradient(to ${to},${color} 0 ${on}px,transparent ${on}px ${on + off}px)`;
}

/**
 * The ground `f` of the way down the pane, which the legend's fold and an axis foot's A and L lie on so no box shows
 * round them: a gradient's colour there, as the browser blends a legacy colour's gradient in sRGB; null on the default
 * ground, which the tokens draw.
 */
export function groundAt(look: ChartSettings, f: number): string | null {
  if (look.background === DEFAULTS.background && look.background_type === DEFAULTS.background_type && look.background_top === DEFAULTS.background_top) return null;
  if (look.background_type !== "gradient") return look.background;
  const top = Math.round((1 - Math.min(Math.max(f, 0), 1)) * 1000) / 10;
  return `color-mix(in srgb, ${look.background_top} ${top}%, ${look.background})`;
}

/** The pane's CSS for what differs from the defaults, which the stylesheet's tokens already draw. */
export function lookStyle(look: ChartSettings): Record<string, string> {
  const changed = (...keys: (keyof ChartSettings)[]) => keys.some((key) => look[key] !== DEFAULTS[key]);
  const css: Record<string, string> = {};
  if (changed("background", "background_type", "background_top"))
    css.background = look.background_type === "gradient" ? `linear-gradient(${look.background_top},${look.background})` : look.background;
  if (changed("grid_h_color", "grid_h_style")) css["--grid-h"] = stroke(look.grid_h_color, look.grid_h_style, "right");
  if (changed("grid_v_color", "grid_v_style")) css["--grid-v"] = stroke(look.grid_v_color, look.grid_v_style, "bottom");
  if (changed("crosshair_color", "crosshair_style")) {
    css["--crosshair"] = look.crosshair_color;
    css["--xh-h"] = stroke(look.crosshair_color, look.crosshair_style, "right");
    css["--xh-v"] = stroke(look.crosshair_color, look.crosshair_style, "bottom");
  }
  if (changed("separator_color")) css["--separator"] = look.separator_color;
  if (changed("scale_text")) css["--axis-ink"] = look.scale_text;
  if (changed("alert_color")) css["--alert"] = look.alert_color;
  return css;
}
