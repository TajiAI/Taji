// Each desk's drawing: the view its chat's agent is writing, which `<Chat>` publishes as the transcript folds and the answers
// (`shell/Answers.tsx`) and the call's card (`cards.tsx`) draw where the finished answer will stand. It ends when its answer
// is in the layout, or its call completed and the next layout read holds none (closed or kept unseen), and which call each answer came of is kept, so what drew it draws the answer in the same elements. A param
// you set meanwhile is drawn at once, still there after a look at another desk, and is on the answer before the answer takes the
// drawing's place, or as that answer is first read where the turn has ended or the desk been left since, unless the next has begun. One the finished view does not take is
// left out, and said.
import { hashKey, replaceEqualDeep } from "@tanstack/react-query";
import { useLayoutEffect, useSyncExternalStore } from "react";
import { sayRefused, setPaneProps } from "@taji/plugin";
import type { Answer, LayoutNode } from "@taji/kit/shell/layout";
import { drawingOf, inTurn, type Drawing, type Transcript } from "./transcript";

const drawings = new Map<string, Drawing>();
/** The drawing each desk's turn ended under, or the desk was left with, or whose answer the layout did not hold, drawn no more until its answer is read, its turn draws on or the
 *  next begins. */
const ended = new Map<string, Drawing>();
/** The answers each desk held at its running turn's first drawing: none of them is a later call's. */
const before = new Map<string, Set<number>>();
/** The layout each desk's drawing completed over: its answer is in the next one read, or never. */
const completed = new Map<string, LayoutNode | undefined>();
/** The call each answer came of, by `<desk>/<pane>`. */
const came = new Map<string, string>();
/** The params you set in each desk's drawing, their values by name, until an answer holds them: a call refused and written again
 *  keeps them. */
const yours = new Map<string, Record<string, unknown>>();
/** What was last posted to put `yours` on the answer, by desk: the window and the call's card both draw it. */
const posted = new Map<string, string>();
const heard = new Set<() => void>();
const wake = () => heard.forEach((hear) => hear());
const listen = (hear: () => void) => (heard.add(hear), () => void heard.delete(hear));

/** Whether `call`'s answer has been in the layout: it is never drawn again. */
export const answered = (call: string) => [...came.values()].includes(call);
/** The call answer `paneId` came of. */
export const callOf = (deskId: string, paneId: number) => came.get(`${deskId}/${paneId}`);

type Param = { type?: string; min?: number | null; max?: number | null; options?: { value: string }[] } | null;
const paramsOf = (props: unknown) => (props as { params?: Record<string, Param> | null }).params;

/** Whether `param` takes `value`, as the kernel holds it (`ViewParam::takes`, `stock_panes.rs`). */
function takes(param: Param | undefined, value: unknown): boolean {
  if (param?.type === "number") return typeof value === "number" && value >= (param.min ?? -Infinity) && value <= (param.max ?? Infinity);
  if (param?.type === "select") return param.options?.some((option) => option.value === value) === true;
  if (param?.type === "symbol") return typeof value === "string";
  return param?.type === "toggle" && typeof value === "boolean";
}

/** `props` with the params you set in desk `deskId`'s drawing, less those it does not take. */
function withYours<T>(deskId: string, props: T): T {
  const values = yours.get(deskId);
  const params = values && paramsOf(props);
  if (!params) return props;
  return { ...props, params: Object.fromEntries(Object.entries(params).map(([name, param]) => [name, takes(param, values[name]) ? { ...param, default: values[name] } : param])) };
}

/** Sets param `name` of desk `deskId`'s drawing. */
export function setDrawn(deskId: string, name: string, value: unknown): void {
  const one = drawings.get(deskId);
  if (!one) return;
  yours.set(deskId, { ...yours.get(deskId), [name]: value });
  drawings.set(deskId, { ...one, props: withYours(deskId, one.props) });
  wake();
}

/** Holds `one` as desk `deskId`'s in `to`, its parts already held keeping their objects; whether that changed anything. */
function put(to: Map<string, Drawing>, deskId: string, one: Drawing | null): boolean {
  const was = to.get(deskId) ?? null;
  const next = one && replaceEqualDeep(was, one);
  if (next === was) return false;
  if (next) to.set(deskId, next);
  else to.delete(deskId);
  return true;
}

/** Desk `deskId`'s drawing as `chat` now has it, over its `layout` as last read. */
export function publishDrawing(deskId: string, chat: Transcript, layout: LayoutNode | undefined): void {
  const answers = layout?.answers ?? [];
  const left = ended.get(deskId);
  const held = drawings.get(deskId);
  const last = held ?? left;
  const read = drawingOf(chat, deskId, last?.call ?? null, answered);
  // A desk shown again mid-turn goes on with the call it was left on, which its chat may not have drawn yet: another turn has no such call.
  const same = left !== undefined && inTurn(chat, left.call);
  if (chat.busy ? left && !same : !last) before.delete(deskId);
  if (chat.busy && read && !before.has(deskId)) {
    yours.delete(deskId);
    const ids = new Set(answers.map((one) => one.pane_id));
    before.set(deskId, ids);
    // A restarted kernel counts pane ids anew from those it holds: one gone may name another answer.
    for (const key of came.keys()) if (key.startsWith(`${deskId}/`) && !ids.has(Number(key.slice(deskId.length + 1)))) came.delete(key);
  }
  if (read?.panes && held && !held.panes) completed.set(deskId, layout);
  // With none `held`, the call had completed before its chat was replayed: this layout is the later read.
  const gone = chat.busy && read?.panes && !answerOf(deskId, read, answers) && (!held || layout !== completed.get(deskId)) ? read : null;
  const next = gone ? drawingOf(chat, deskId, null, answered) : read;
  if (gone && next) yours.delete(deskId);
  const now = next && { ...next, props: withYours(deskId, next.props) };
  const over = chat.busy ? (now ? null : (gone ?? (same ? left : null))) : last && now?.call === last.call ? now : (last ?? null);
  if ([put(drawings, deskId, chat.busy ? now : null), put(ended, deskId, over)].includes(true)) wake();
}

/** The answer `drawing` became, no other call's: one of its call's panes once it says them, else one opened since with its
 *  props (the kernel keeps a view's props as sent, their keys in its own order). */
function answerOf(deskId: string, drawing: Drawing, answers: Answer[]): Answer | undefined {
  const free = answers.filter((one) => callOf(deskId, one.pane_id) === undefined);
  const own = free.find((one) => drawing.panes?.includes(one.pane_id));
  const since = free.filter((one) => one.kind === "taji.view" && !before.get(deskId)?.has(one.pane_id)).sort((a, b) => a.pane_id - b.pane_id);
  if (own || !since.length) return own;
  const props = hashKey([drawing.props]);
  return since.find((one) => hashKey([withYours(deskId, one.props)]) === props);
}

/** Desk `deskId`'s drawing in `from`, or null where it is not `call`'s: a frame that adds to another call's renders nothing here. */
const useOne = (from: Map<string, Drawing>, deskId: string, call?: string): Drawing | null =>
  useSyncExternalStore(listen, () => {
    const one = from.get(deskId);
    return one && (call === undefined || one.call === call) ? one : null;
  });
export const useDrawn = (deskId: string, call?: string) => useOne(drawings, deskId, call);

/** Puts what you set in desk `deskId`'s drawing on the answer it became; refused, the answer stands as the agent wrote it. */
function giveYours(deskId: string, paneId: number, props: unknown): void {
  const key = hashKey([paneId, props]);
  if (posted.get(deskId) === key) return;
  posted.set(deskId, key);
  void setPaneProps(deskId, paneId, props).then(({ status, body }) => {
    // A value set since was posted after this one.
    if (posted.get(deskId) !== key) return;
    posted.delete(deskId);
    if (status === 200) return;
    yours.delete(deskId);
    sayRefused(body);
  });
}

/** Keeps `paneId` as the answer `call` became, whose drawing is over, and says what you set that its `props` do not take. */
function land(deskId: string, paneId: number, call: string, props: unknown): void {
  const left = Object.entries(yours.get(deskId) ?? {}).filter(([name, value]) => !takes(paramsOf(props)?.[name], value));
  came.set(`${deskId}/${paneId}`, call);
  yours.delete(deskId);
  if (drawings.get(deskId)?.call === call) drawings.delete(deskId);
  if (ended.get(deskId)?.call === call) {
    ended.delete(deskId);
    before.delete(deskId);
  }
  wake();
  if (left.length) sayRefused(`The finished view does not take ${left.map(([name, value]) => `${name} ${value}`).join(", ")}`);
}

/** `useDrawn` beside the layout's `answers`: null once one of them is what it became and holds what you set, which is then
 *  `landed`, for the one render before the store keeps it (`callOf`). An answer first read after its turn ended is `landed`
 *  at once, nothing being drawn in its place. */
export function useDrawing(deskId: string, answers: Answer[] | undefined, call?: string): { drawing: Drawing | null; landed: { paneId: number; call: string } | null } {
  const drawing = useDrawn(deskId, call);
  const last = useOne(ended, deskId, call);
  const made = drawing ?? last;
  const from = made?.call;
  const answer = made ? answerOf(deskId, made, answers ?? []) : undefined;
  const props = answer?.props;
  const whole = answer && withYours(deskId, answer.props);
  const owed = whole !== answer?.props && hashKey([whole]) !== hashKey([answer!.props]);
  const paneId = answer?.pane_id;
  useLayoutEffect(() => {
    if (owed) giveYours(deskId, answer!.pane_id, whole);
  });
  useLayoutEffect(() => {
    if (from !== undefined && paneId !== undefined && !owed) land(deskId, paneId, from, props);
  }, [deskId, paneId, from, owed, props]);
  return from !== undefined && paneId !== undefined && !(drawing && owed) ? { drawing: null, landed: { paneId, call: from } } : { drawing, landed: null };
}

/** The pane `call`'s view opened as; null before it has. */
export function paneOfCall(deskId: string, call: string): number | null {
  const at = [...came].find(([key, one]) => one === call && key.startsWith(`${deskId}/`))?.[0];
  return at === undefined ? null : Number(at.slice(deskId.length + 1));
}
