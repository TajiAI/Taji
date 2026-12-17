// An agent's act's Undo (the toast's and the left bar's MCP acts'): shown while no later `changed desk/<id>/undo` frame
// says another change stands above the act on its desk. `Notices` hears the frames for the whole window (`heardUndo`).
import { useSyncExternalStore } from "react";
import { Button } from "@taji/kit/liquikit/button";

/** Each desk's newest `changed desk/<id>/undo` frame heard, and who redraws on one. */
const undoSeen = new Map<string, number>();
const undoWakes = new Set<() => void>();
export function heardUndo(path: string, seq: number): void {
  const desk = /^desk\/([^/]+)\/undo$/.exec(path)?.[1];
  if (desk === undefined || seq <= (undoSeen.get(desk) ?? 0)) return;
  undoSeen.set(desk, seq);
  undoWakes.forEach((wake) => wake());
}

const onUndoSeen = (wake: () => void) => {
  undoWakes.add(wake);
  return () => undoWakes.delete(wake);
};

/** Undo while the act is still the desk's newest change; `className` the span it stands in. */
export function UndoAct({ undo, eid, className, onUndo }: { undo: { desk: string; seq: number }; eid: string; className?: string; onUndo: () => void }) {
  const seen = useSyncExternalStore(
    onUndoSeen,
    () => undoSeen.get(undo.desk) ?? 0,
  );
  if (seen > undo.seq) return null;
  return (
    <span className={className}>
      <Button size="small" data-eid={eid} onClick={onUndo}>
        Undo
      </Button>
    </span>
  );
}
