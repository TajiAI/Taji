// A pane's props, posted whole and drawn on its layout row, or its answer's, before the kernel answers; a refusal undoes the drawing.
import { act, fieldPatch } from "@taji/plugin";

export function setProps(deskId: string, paneId: number, props: unknown): Promise<{ status: number; body: unknown }> {
  const key = `desk/${deskId}/layout`;
  const swap = <T,>(match: (one: T) => boolean) => (was: unknown) => (Array.isArray(was) ? was.map((one: T) => (match(one) ? { ...one, props } : one)) : was);
  return act(`desk/${deskId}/layout/set_props`, { pane: paneId, props }, [
    fieldPatch(key, "panes", swap<{ paneId: number }>((one) => one.paneId === paneId)),
    fieldPatch(key, "answers", swap<{ pane_id: number }>((one) => one.pane_id === paneId)),
  ]);
}
