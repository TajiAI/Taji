// What the strip's Remove acts on: the focused pane's drawings and indicators,
// which that pane registers. Each removal is the post the agent's tool makes, its row off its list before it.
import { send } from "@taji/plugin/window";
import { useSyncExternalStore } from "react";
import { deleteObject, removeIndicator } from "./acts";
import { deleteDrawing } from "./drawact";

export type Removable = { chart: string; drawings: string[]; indicators: string[] };

let focused: Removable | null = null;
const heard = new Set<() => void>();

/** The focused pane's lists; a pane that loses focus or closes clears its own. */
export function setRemovable(next: Removable | null, chart?: string): void {
  if (next === null && chart !== undefined && focused?.chart !== chart) return;
  if (next && focused && next.chart === focused.chart && same(next.drawings, focused.drawings) && same(next.indicators, focused.indicators)) return;
  focused = next;
  for (const hear of heard) hear();
}

const same = (a: string[], b: string[]) => a.length === b.length && a.every((one, at) => one === b[at]);

const onRemovable = (hear: () => void) => {
  heard.add(hear);
  return () => heard.delete(hear);
};
export const useRemovable = () =>
  useSyncExternalStore(
    onRemovable,
    () => focused,
  );

/** Removes the focused pane's drawings but those in `keep` (the locked ones), its indicators, or both. */
export async function removeAll(drawings: boolean, indicators: boolean, keep: ReadonlySet<string> = new Set()): Promise<void> {
  const at = focused;
  if (!at) return;
  const posts = [
    ...(drawings ? at.drawings.filter((id) => !keep.has(id)).map((id) => () => deleteDrawing(at.chart, id, deleteObject(at.chart, id))) : []),
    ...(indicators ? at.indicators.map((id) => () => send(removeIndicator(at.chart, id))) : []),
  ];
  for (const post of posts) await post();
}
