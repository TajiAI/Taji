// ⌘Z / ⌘⇧Z: one post to the kernel's undo or redo for the desk, and its answer
// held for the focused pane's note, which names the change the kernel's `act` does.
import { useSyncExternalStore } from "react";
import { verb } from "../state/wire";
import { words } from "@taji/kit/trade/refusal";
import { undo } from "./acts";
import { say } from "./host";

/** `text` is the note's words: `Undid: delete drawing`, or that there was nothing to undo. */
export type UndoNote = { redo: boolean; refused: string | null; text: string; n: number };

let note: UndoNote | null = null;
const listeners = new Set<() => void>();

export async function undoChart(deskId: string, redo: boolean): Promise<void> {
  const post = undo(deskId, redo);
  const answer = await verb(post.path, post.body);
  const act = (answer.body as { act?: string | null } | null)?.act ?? null;
  note = {
    redo,
    refused: answer.status === 200 ? null : words(answer.body),
    text: noteText(redo, act),
    n: (note?.n ?? 0) + 1,
  };
  listeners.forEach((wake) => wake());
}

/** A refusal said on the focused pane's note where no dialog stands to say it: an indicator settings' Cancel the kernel refused. */
export function sayRefused(body: unknown): void {
  note = { redo: false, refused: words(body), text: "", n: (note?.n ?? 0) + 1 };
  listeners.forEach((wake) => wake());
}

/** A line said on the focused pane's note in plain words, never as a refusal: a seat's "Now runs @N.". */
export function sayNote(text: string): void {
  note = { redo: false, refused: null, text, n: (note?.n ?? 0) + 1 };
  listeners.forEach((wake) => wake());
}

/** A seat's line (`seatSaid`, `revertBase`): what runs now on the focused pane's note in plain words, a refusal said as one. */
export const sayLine = ({ line, seated }: { line: string; seated: boolean }): void => (seated ? sayNote(line) : say(line));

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
