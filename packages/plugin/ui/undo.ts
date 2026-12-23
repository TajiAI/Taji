// The window's one note (`Notices.tsx` draws it, a mini-monitor's head for its own pane), and what ⌘Z / ⌘⇧Z say on it: one
// post to the kernel's undo or redo for the desk, its answer naming the change the kernel's `act` does.
import { useSyncExternalStore } from "react";
import { verb } from "../state/wire";
import { said } from "@taji/kit/trade/refusal";
import { undo } from "./acts";
import { sayRefused } from "./host";

export type Note = { text: string; refused: boolean; n: number };

let note: Note | null = null;
const listeners = new Set<() => void>();

/** `text` as the note now, in place of the last; `Shell` binds it as `say`. */
export function sayNote(text: string, refused = false): void {
  note = { text, refused, n: (note?.n ?? 0) + 1 };
  listeners.forEach((wake) => wake());
}

export async function undoChart(deskId: string, redo: boolean): Promise<void> {
  const post = undo(deskId, redo);
  const answer = await verb(post.path, post.body);
  if (answer.status !== 200) return sayNote(said(answer.body), true);
  sayNote(noteText(redo, (answer.body as { act?: string | null } | null)?.act ?? null));
}

/** A seat's line (`seatSaid`, `revertBase`): what runs now in plain words, a refusal as one. */
export const sayLine = (line: string, seated: boolean): void => (seated ? sayNote(line) : sayRefused(line));

/** `desk/<id>/undo`: whether the kernel's next undo and redo would act. */
export type Undoable = { undo: boolean; redo: boolean };

/** Undo (or redo) is offered only while the kernel says it would act; an unread node offers neither. */
export const offered = (node: Undoable | undefined, redo: boolean) => node?.[redo ? "redo" : "undo"] === true;

export const noteText = (redo: boolean, act: string | null) =>
  act ? `${redo ? "Redid" : "Undid"}: ${act}` : `Nothing to ${redo ? "redo" : "undo"}`;

const onNote = (wake: () => void) => {
  listeners.add(wake);
  return () => listeners.delete(wake);
};
export const useUndoNote = () =>
  useSyncExternalStore(
    onNote,
    () => note,
  );
