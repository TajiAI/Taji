// A chart pane's view as the kernel keeps it (`set_view`): its scale mode, its pane stack and its settings.
import type { LineStyle } from "./Sheet";

export type Mode = "linear" | "log" | "percent" | "indexed";

/** One pane as `view.panes` carries it; `log` an indicator pane's own log scale. */
export type StackPane = { main: boolean; indicators: string[]; share: number; collapsed: boolean; maximized: boolean; log?: boolean };

export type Shown = "hover" | "always" | "never";

export type ChartSettings = {
  prev_close_colors: boolean;
  body: boolean;
  body_up: string;
  body_down: string;
  wick: boolean;
  wick_up: string;
  wick_down: string;
  border: boolean;
  border_up: string;
  border_down: string;
  bar_up: string;
  bar_down: string;
  hlc_bars: boolean;
  line_color: string;
  area_line: string;
  hlc_high: string;
  hlc_low: string;
  hlc_close: string;
  baseline_top: string;
  baseline_bottom: string;
  /** Percent of the shown price range from its bottom. */
  baseline_level: number;
  column_up: string;
  column_down: string;
  column_prev_close: boolean;
  high_low_color: string;
  brick_up: string;
  brick_down: string;
  line_break_lines: number;
  pnf_reversal: number;
  /** Point & figure's One step back building, at a reversal of 1. */
  pnf_one_step_back: boolean;
  /** The Percentage LTP box, percent of the last price; null is the view's box (ATR or Traditional). */
  box_percent: number | null;
  /** Decimals the price scale prints; null is the instrument's own. */
  precision: number | null;
  logo: boolean;
  title: boolean;
  title_source: "description" | "ticker";
  ohlc: boolean;
  bar_change: boolean;
  volume: boolean;
  /** Last day change values: the symbol's change on the day, fixed while the crosshair moves. */
  day_change: boolean;
  indicator_titles: boolean;
  indicator_inputs: boolean;
  indicator_values: boolean;
  /** The legend's chevron folded the price's rows into one line of their names. */
  indicators_folded: boolean;
  scale_modes: Shown;
  plus_button: boolean;
  countdown: boolean;
  last_value: boolean;
  last_line: boolean;
  high_low_value: boolean;
  high_low_line: boolean;
  ext_value: boolean;
  ext_line: boolean;
  symbol_label: boolean;
  prev_close_value: boolean;
  prev_close_line: boolean;
  bid_ask_value: boolean;
  bid_ask_line: boolean;
  indicator_labels: boolean;
  indicator_value_labels: boolean;
  no_overlap: boolean;
  day_of_week: boolean;
  scale_price_only: boolean;
  /** The timeframe follows the zoom (`chart/autozoom.ts`): a bar narrower than `auto_min_px` takes the ladder's next coarser rung, wider than `auto_max_px` its next finer. */
  auto_timeframe: boolean;
  auto_min_px: number;
  auto_max_px: number;
  /** Finest first, each an interval word. */
  auto_ladder: string[];
  background_type: "solid" | "gradient";
  background: string;
  background_top: string;
  grid_v: boolean;
  grid_v_color: string;
  grid_v_style: LineStyle;
  grid_h: boolean;
  grid_h_color: string;
  grid_h_style: LineStyle;
  separator_color: string;
  crosshair_color: string;
  crosshair_style: LineStyle;
  scale_text: string;
  nav_buttons: Shown;
  orders: boolean;
  executions: boolean;
  alert_lines: boolean;
  alert_color: string;
  alert_active_only: boolean;
  alert_sound: boolean;
  /** Percent. */
  alert_volume: number;
  alert_hide_toasts: boolean;
  session_breaks: boolean;
  events_dividends: boolean;
  events_splits: boolean;
  events_earnings: boolean;
  events_news: boolean;
  /** Open-market insider buys and sells (Form 4) at their trade date. */
  events_insiders: boolean;
  /** 8-K filings at their filed date, their items in the tooltip. */
  events_filings: boolean;
  /** Earnings breaks: off, stored but not drawn, so its Settings row is disabled with that reason. */
  events_earnings_breaks: boolean;
};

export type SettingsTab = "symbol" | "status" | "scales" | "canvas" | "trading" | "alerts" | "events" | "sounds";
