// The interactive input mode: a definition with `confirm` time and price inputs (`x-confirm` on a `timestamp` or
// `price` property) is added once the user has clicked the chart for each, a time and a price sharing an `x-inline` id in one
// click (the pair is allowed only where exactly one of each shares the id). Window state, one pick at a time; Escape adds nothing.
import { useSyncExternalStore } from "react";
import { verb } from "@taji/plugin";
import type { Post } from "@taji/plugin/window";
import { addIndicator } from "./acts";
import type { CatalogRow } from "./Catalog";
import { wordsOf, type Params, type Schema } from "./InputRows";
import { watchFocus } from "./focus";
import { acted } from "@taji/kit/chart/perf";

/** One confirm input: its key, what a click gives it and the words the prompt names it by. */
export type Ask = { key: string; kind: "time" | "price"; title: string };
/** What one click fills: one input, or the time and price of an inline pair. */
export type Step = Ask[];
export type Picking = { chart: string; row: CatalogRow; steps: Step[]; at: number; values: Params };

/** `row`'s confirm inputs as clicks, in `x-order`. */
export function stepsOf(row: CatalogRow): Step[] {
  const schema = row.schema as Schema | null;
  const props = schema?.properties ?? {};
  const asks: (Ask & { inline?: string })[] = (schema?.["x-order"] ?? []).flatMap((key) => {
    const field = props[key];
    const kind = field?.format === "timestamp" ? "time" : field?.format === "price" ? "price" : null;
    if (!field?.["x-confirm"] || !kind) return [];
    return [{ key, kind, title: field.title ?? wordsOf(key), inline: field["x-inline"] }];
  });
  const paired = (one: (typeof asks)[number]) => {
    const mates = asks.filter((other) => one.inline !== undefined && other.inline === one.inline);
    return mates.length === 2 && mates[0]!.kind !== mates[1]!.kind ? mates : null;
  };
  const steps: Step[] = [];
  const taken = new Set<string>();
  for (const one of asks) {
    if (taken.has(one.key)) continue;
    const step = (paired(one) ?? [one]).map(({ key, kind, title }) => ({ key, kind, title }));
    step.forEach((ask) => taken.add(ask.key));
    steps.push(step);
  }
  return steps;
}

/** The prompt over the chart while `picking`: what the next click sets. */
export const promptOf = (picking: Picking) => `Click the chart to set ${picking.steps[picking.at]!.map((ask) => ask.title).join(" and ")}`;

/**
 * `picking` after a click on the bar opening at `time` (UTC seconds) at `price`: the step's inputs filled (a time in UTC
 * milliseconds), then the next step, or the add once none is left.
 */
export function clickedOf(picking: Picking, time: number, price: number): { picking: Picking | null; add: Post | null } {
  const values = { ...picking.values };
  for (const ask of picking.steps[picking.at]!) values[ask.key] = ask.kind === "time" ? time * 1000 : price;
  const at = picking.at + 1;
  if (at < picking.steps.length) return { picking: { ...picking, at, values }, add: null };
  return { picking: null, add: addIndicator(picking.chart, picking.row.definition, { ...picking.row.defaults, ...values }) };
}

let picking: Picking | null = null;
const heard = new Set<() => void>();
const onKey = (event: KeyboardEvent) => event.key === "Escape" && set(null);
let unwatch: (() => void) | undefined;
/** Escape cancels from anywhere while a pick is on, whichever element holds focus; so does another chart or none taking focus (a chart or Desk switch). */
const set = (next: Picking | null) => {
  if (next && !picking) {
    window.addEventListener("keydown", onKey);
    unwatch = watchFocus((chart) => chart !== picking?.chart && set(null));
  }
  if (!next && picking) {
    window.removeEventListener("keydown", onKey);
    unwatch?.();
  }
  picking = next;
  heard.forEach((hear) => hear());
};

/** Starts picking `row`'s confirm inputs on `chart`; false when it has none, to be added as it is. */
export function startPick(chart: string, row: CatalogRow): boolean {
  const steps = stepsOf(row);
  if (steps.length === 0) return false;
  set({ chart, row, steps, at: 0, values: {} });
  return true;
}

/** A click on `chart`'s bar opening at `time` (UTC seconds) at `price`; the binding is posted once every input holds a value. */
export function pickAt(time: number, price: number): void {
  if (!picking) return;
  const { picking: next, add } = clickedOf(picking, time, price);
  set(next);
  if (add) {
    acted("indicator_add");
    void verb(add.path, add.body);
  }
}

export const cancelPick = () => set(null);

const onPicking = (hear: () => void) => (heard.add(hear), () => void heard.delete(hear));
export const usePicking = (): Picking | null =>
  useSyncExternalStore(
    onPicking,
    () => picking,
    () => picking,
  );
