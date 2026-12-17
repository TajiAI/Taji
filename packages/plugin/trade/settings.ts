// The Trading settings (Chart settings › Trading): one set for every
// chart, this window's and kept in the kernel's settings. The Settings dialog previews its draft here (`previewTrading`);
// Ok keeps it (`keepTrading`), Cancel drops it. Positions and orders and
// Execution marks stay the chart's own (`plugins/chart/ui/settings.ts` `orders`,
// `executions`), which the agent sets per chart.
import { useSyncExternalStore } from "react";
import { EXECUTION, TRADING_KEY } from "@taji/kit/shell/cues";
import { keep, subscribe as onSettings, setting } from "../state/settings";

/** The unit a P&L is shown in: a percent, money or ticks. */
export type PnlUnit = "percent" | "money" | "ticks";
/** The alignment of the chart's order and position marks. */
export type Alignment = "left" | "center" | "right";

/** The settings `taji.trading` keeps, over their defaults. */
export type TradingSettings = {
  one_click: boolean;
  sound: boolean;
  /** Percent. */
  sound_volume: number;
  /** One of Taji's sounds, or the user's own by name (`ui/sounds`). */
  sound_name: string;
  rejections_only: boolean;
  reverse_button: boolean;
  project_market: boolean;
  pnl: boolean;
  pnl_positions: boolean;
  pnl_positions_unit: PnlUnit;
  pnl_brackets: boolean;
  pnl_brackets_unit: PnlUnit;
  execution_labels: boolean;
  extended_lines: boolean;
  alignment: Alignment;
};

/** The One-click trading row's ⓘ. */
export const ONE_CLICK_TIP = "Instantly place, edit, cancel orders, or close positions without confirmation";

/**
 * One-click trading is off by default; Execution sound is the
 * Filled cue's (`shell/cues.ts` `EXECUTION`).
 */
export const TRADING: TradingSettings = {
  one_click: false,
  ...EXECUTION,
  rejections_only: false,
  reverse_button: true,
  project_market: true,
  pnl: true,
  pnl_positions: true,
  pnl_positions_unit: "percent",
  pnl_brackets: false,
  pnl_brackets_unit: "money",
  execution_labels: true,
  extended_lines: true,
  alignment: "right",
};

/** The saved fields whose type is the default's; anything else (a `"false"` one-click from any wire client) is the default. */
export function held(): TradingSettings {
  const saved = setting<unknown>(TRADING_KEY, null);
  if (typeof saved !== "object" || saved === null || Array.isArray(saved)) return TRADING;
  const typed = Object.entries(saved).filter(([field, value]) => field in TRADING && typeof value === typeof TRADING[field as keyof TradingSettings]);
  return { ...TRADING, ...Object.fromEntries(typed) };
}

let kept: TradingSettings | null = null;
let draft: TradingSettings | null = null;
const listeners = new Set<() => void>();
const told = () => listeners.forEach((one) => one());
const subscribe = (listener: () => void) => (listeners.add(listener), () => void listeners.delete(listener));
// An agent's change reaches the running window; a dialog's draft stays over it.
onSettings(() => {
  kept = null;
  told();
});

/** What every surface trades by: the kept settings under the dialog's draft. */
export function tradingSettings(): TradingSettings {
  return draft ?? (kept ??= held());
}

/** The trading settings in force, drawn again on a change. */
export function useTradingSettings(): TradingSettings {
  return useSyncExternalStore(subscribe, tradingSettings, tradingSettings);
}

/** The dialog's draft, live on every surface until it is kept or dropped (`null`). */
export function previewTrading(next: TradingSettings | null): void {
  draft = next;
  told();
}

export function keepTrading(next: TradingSettings): void {
  kept = next;
  draft = null;
  keep(TRADING_KEY, next);
  told();
}
