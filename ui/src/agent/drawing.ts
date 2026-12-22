// Each desk's drawing: the view its chat's agent is writing, which `<Chat>` publishes as the transcript folds and the answers
// (`shell/Answers.tsx`) and the call's card (`cards.tsx`) draw where the finished answer will stand. It ends when its answer
// is in the layout, and which call each answer came of is kept, so what drew it draws the answer in the same elements.
import { hashKey, replaceEqualDeep } from "@tanstack/react-query";
import { useLayoutEffect, useSyncExternalStore } from "react";
import type { Answer } from "@taji/kit/shell/layout";
import { drawingOf, type Drawing, type Transcript } from "./transcript";

const drawings = new Map<string, Drawing>();
/** The answers each desk held at its running turn's first drawing: none of them is a later call's. */
const before = new Map<string, Set<number>>();
/** The call each answer came of, by `<desk>/<pane>`. */
const came = new Map<string, string>();
const heard = new Set<() => void>();
const wake = () => heard.forEach((hear) => hear());
const listen = (hear: () => void) => (heard.add(hear), () => void heard.delete(hear));

/** Whether `call`'s answer has been in the layout: it is never drawn again. */
export const answered = (call: string) => [...came.values()].includes(call);
/** The call answer `paneId` came of. */
export const callOf = (deskId: string, paneId: number) => came.get(`${deskId}/${paneId}`);

/** Desk `deskId`'s drawing as `chat` now has it, over the `answers` its layout holds. */
export function publishDrawing(deskId: string, chat: Transcript, answers: Answer[]): void {
  const was = drawings.get(deskId);
  const now = drawingOf(chat, deskId, was?.call ?? null, answered);
  if (!chat.busy) before.delete(deskId);
  else if (now && !before.has(deskId)) {
    const held = new Set(answers.map((one) => one.pane_id));
    before.set(deskId, held);
    // A restarted kernel counts pane ids anew from those it holds: one gone may name another answer.
    for (const key of came.keys()) if (key.startsWith(`${deskId}/`) && !held.has(Number(key.slice(deskId.length + 1)))) came.delete(key);
  }
  // The parts already drawn keep their objects, and a frame that adds none wakes nobody.
  const next = now && replaceEqualDeep(was, now);
  if (next === (was ?? null)) return;
  if (next) drawings.set(deskId, next);
  else drawings.delete(deskId);
  wake();
}

/** The answer `drawing` became, no other call's: one of its call's panes once it says them, else one opened since with its
 *  props (the kernel keeps a view's props as sent, their keys in its own order). */
function answerOf(deskId: string, drawing: Drawing, answers: Answer[]): Answer | undefined {
  const free = answers.filter((one) => callOf(deskId, one.pane_id) === undefined);
  const own = free.find((one) => drawing.panes?.includes(one.pane_id));
  const since = free.filter((one) => one.kind === "taji.view" && !before.get(deskId)?.has(one.pane_id)).sort((a, b) => a.pane_id - b.pane_id);
  if (own || !since.length) return own;
  const props = hashKey([drawing.props]);
  return since.find((one) => hashKey([one.props]) === props);
}

/** Desk `deskId`'s drawing, or null where it is not `call`'s: a frame that adds to another call's renders nothing here. */
export const useDrawn = (deskId: string, call?: string): Drawing | null =>
  useSyncExternalStore(listen, () => {
    const one = drawings.get(deskId);
    return one && (call === undefined || one.call === call) ? one : null;
  });

/** `useDrawn` beside the layout's `answers`: null once one of them is what it became, which is then `landed`, for the one
 *  render before the store keeps it (`callOf`). */
export function useDrawing(deskId: string, answers: Answer[] | undefined, call?: string): { drawing: Drawing | null; landed: { paneId: number; call: string } | null } {
  const drawing = useDrawn(deskId, call);
  const from = drawing?.call;
  const paneId = drawing && answerOf(deskId, drawing, answers ?? [])?.pane_id;
  useLayoutEffect(() => {
    if (from === undefined || paneId == null) return;
    came.set(`${deskId}/${paneId}`, from);
    if (drawings.get(deskId)?.call === from) drawings.delete(deskId);
    wake();
  }, [deskId, paneId, from]);
  return drawing && paneId != null ? { drawing: null, landed: { paneId, call: drawing.call } } : { drawing, landed: null };
}

/** The pane `call`'s view opened as; null before it has. */
export function paneOfCall(deskId: string, call: string): number | null {
  const at = [...came].find(([key, one]) => one === call && key.startsWith(`${deskId}/`))?.[0];
  return at === undefined ? null : Number(at.slice(deskId.length + 1));
}
