// The plot menu's Chart template ▸: a name and the pane's view as chart Settings edits it (style, its box, the price
// axis's side, `view.settings`), kept in the kernel's settings as the indicator templates are. Applying one is a single
// `set_view`, one undo step. It never carries the Trading and Alerts tabs' rows: a template must not hide a pane's
// working orders, executions or alert lines (a safety exception).
import { useMemo, useSyncExternalStore } from "react";
import { setView, keep, onSettings, setting } from "@taji/plugin";
import type { Post } from "@taji/plugin/window";
import type { Style } from "@taji/kit/shell/tbglyphs";
import type { ChartSettings } from "@taji/kit/chart/view";

export type ChartView = { style: Style; box: number | null; axis: "right" | "left"; settings: Partial<ChartSettings> };
export type ChartTemplate = { name: string; view: ChartView };

const KEPT = "taji.chart.templates";

const isObject = (one: unknown): one is Record<string, unknown> => typeof one === "object" && one !== null;
/** The well-shaped templates of what storage held; anything else is dropped. */
export const chartTemplatesOf = (held: unknown): ChartTemplate[] =>
  (Array.isArray(held) ? held : []).filter(
    (one): one is ChartTemplate =>
      isObject(one) &&
      typeof one.name === "string" &&
      isObject(one.view) &&
      typeof one.view.style === "string" &&
      (one.view.box === null || typeof one.view.box === "number") &&
      (one.view.axis === "right" || one.view.axis === "left") &&
      isObject(one.view.settings),
  );

const held = () => setting<unknown>(KEPT, null);
/** The saved templates, every pane's list following a save or delete in any of them. */
export function useChartTemplates(): ChartTemplate[] {
  const kept = useSyncExternalStore(onSettings, held, held);
  return useMemo(() => chartTemplatesOf(kept), [kept]);
}
export const writeChartTemplates = (all: ChartTemplate[]) => keep(KEPT, all);

/** The styles a box sizes (`ChartSettings.tsx`'s box rows, and range bars). */
const BOXED: ReadonlySet<Style> = new Set(["renko", "kagi", "point_figure", "range"]);
/** The order, execution and alert rows, which a template neither keeps nor applies. */
const unsafe = (key: string) => key === "orders" || key === "executions" || key.startsWith("alert_");
export const safe = (settings: Partial<ChartSettings>) => Object.fromEntries(Object.entries(settings).filter(([key]) => !unsafe(key))) as Partial<ChartSettings>;

/** What Save keeps of the pane's view, absent picks at the kernel's defaults; the box only for a box style. */
export const chartTemplateOf = (name: string, view: { style?: Style; box?: number | null; axis?: "right" | "left"; settings?: Partial<ChartSettings> }): ChartTemplate => {
  const style = view.style ?? "candles";
  return { name, view: { style, box: BOXED.has(style) ? (view.box ?? null) : null, axis: view.axis ?? "right", settings: safe({ ...view.settings }) } };
};

/** The one post applying `template` on `chart`, its box as kept (the kernel snaps it to the tick in `view.box_size`); a
 *  template kept before the safety rule loses its order and alert rows here. */
export function applyChartPost(chart: string, template: ChartTemplate): Post {
  const { style, box, axis, settings } = template.view;
  return setView(chart, { style, box: BOXED.has(style) ? box : null, axis, settings: safe(settings) });
}

/** `all` without the template named `name`. */
export const droppedChart = (all: ChartTemplate[], name: string) => all.filter((one) => one.name !== name);
