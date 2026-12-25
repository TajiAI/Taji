// Where the main window draws the conversation: `taji.agent`, the drawn `agent` pane's slot as
// `Canvas` publishes it, the float's kept top left, and the element the surface holds for the approvals tile while it is
// drawn. A module store, so `Frame`, the `agent` pane (`plugin.tsx`), the surface (`Agent.tsx`) and `Approvals` read one
// place without a provider between them.
import { useSyncExternalStore } from "react";
import { keep, onSettings, setting } from "@taji/plugin";
import type { LayoutNode, Node } from "@taji/kit/shell/layout";
import type { Size } from "@taji/kit/ui/Corner";
import { agentWindow, columnOf, type AgentAt } from "./popout";

const AT_KEY = "taji.agent";
const POSITION_KEY = "taji.agent.at";

export type Point = { x: number; y: number };
export type Box = Point & Size;
/** The drawn `agent` pane's body in viewport px; `shown` while the desk view shows it (its stack's active tab, no page
 *  over the canvas); `popup` when it is the layout's popup. */
export type Slot = { paneId: number; popup: boolean; rect: Box; shown: boolean };

const agentAt = (): AgentAt => columnOf(setting<unknown>(AT_KEY, ""), agentWindow() !== undefined);
export const useAgentAt = () => useSyncExternalStore(onSettings, agentAt, agentAt);

/** Where the conversation is, kept alone: what the OS window's own close says. */
export const keepAgentAt = (at: AgentAt) => keep(AT_KEY, at);
/** Shows the conversation at `at`, opening or closing its OS window on the way. */
export function showAgent(at: AgentAt) {
  if (at === "window") void agentWindow()?.open();
  else if (agentAt() === "window") void agentWindow()?.close(false);
  keepAgentAt(at);
}

const heard = new Set<() => void>();
const listen = (wake: () => void) => (heard.add(wake), () => void heard.delete(wake));
let slot: Slot | null = null;
const same = (a: Slot | null, b: Slot | null) =>
  a === b ||
  (a !== null && b !== null && a.paneId === b.paneId && a.popup === b.popup && a.shown === b.shown && a.rect.x === b.rect.x && a.rect.y === b.rect.y && a.rect.w === b.rect.w && a.rect.h === b.rect.h);

export function publishSlot(next: Slot | null) {
  if (same(slot, next)) return;
  slot = next;
  for (const wake of heard) wake();
}
let gates: HTMLElement | null = null;
/** The element under the drawn conversation's head the approvals tile docks in, `null` while none is drawn. */
export function publishGates(next: HTMLElement | null) {
  if (gates === next) return;
  gates = next;
  for (const wake of heard) wake();
}
const gatesNow = () => gates;
export const useGates = () => useSyncExternalStore(listen, gatesNow, gatesNow);
let answerEdge: number | null = null;
/** The left edge an open answer's frame opens at (`shell/Answers.tsx`), in viewport px; null while none is open. */
export function publishAnswerEdge(next: number | null) {
  if (answerEdge === next) return;
  answerEdge = next;
  for (const wake of heard) wake();
}
const edgeNow = () => answerEdge;
export const useAnswerEdge = () => useSyncExternalStore(listen, edgeNow, edgeNow);
/** Where a `w`-wide float with no kept place stands on the chart `card`: its centre, or where that would cover the answer
 *  open from `edge`, the middle of what is left of it, never past the card's own left. */
export function firstLeft(card: { left: number; centre: number; gap: number }, w: number, edge: number | null): number {
  const x = card.centre - w / 2;
  return edge === null || x + w + card.gap <= edge ? x : Math.max(card.left + card.gap, (card.left + edge - w) / 2);
}
const slotNow = () => slot;
const paneNow = () => slot?.paneId ?? null;
const shownNow = () => (slot?.shown ? slot.paneId : null);
export const useSlot = () => useSyncExternalStore(listen, slotNow, slotNow);
/** The drawn `agent` pane's id, `shown` only while the desk view shows it: read apart from `useSlot` so its rectangle's
 *  moves re-render nothing that only places. */
export const usePlacedPane = (shown = false) => useSyncExternalStore(listen, shown ? shownNow : paneNow, shown ? shownNow : paneNow);

/** The `agent` pane the conversation is drawn in: the first in the active layout's stacks in tree order, then the popup. */
export function drawnAgentOf(node: LayoutNode): number | null {
  const agent = (id: number) => node.panes.find((pane) => pane.paneId === id)?.kind === "agent";
  const walk = (at: Node): number | null => ("stack" in at ? (at.stack.panes.find(agent) ?? null) : (walk(at.split.a) ?? walk(at.split.b)));
  const placed = node.layout.kind === "tree" ? walk(node.layout.value.root) : null;
  return placed ?? (node.popup !== null && agent(node.popup) ? node.popup : null);
}

/** The float's top left: the kept one, else `first`, held so a `size` float lies in a `view`-sized window (never written back). */
export function floatAt(kept: unknown, first: Point, size: Size, view: Size): Point {
  const held = kept as Partial<Point> | null;
  const at = typeof held?.x === "number" && typeof held.y === "number" ? { x: held.x, y: held.y } : first;
  return { x: Math.max(0, Math.min(at.x, view.w - size.w)), y: Math.max(0, Math.min(at.y, view.h - size.h)) };
}
export const keptPosition = () => setting<unknown>(POSITION_KEY, null);
export const keepPosition = (at: Point) => keep(POSITION_KEY, { x: Math.round(at.x), y: Math.round(at.y) });

export type HandChat = { agent: string; session: string };
let handedChat: HandChat | null = null;
/** Shows the floating conversation on a handed-off link flow's session. */
export function showHandChat(hand: HandChat) {
  handedChat = hand;
  showAgent("float");
  for (const wake of heard) wake();
}
export function takeHandChat(): HandChat | null {
  const next = handedChat;
  handedChat = null;
  return next;
}
const handedNow = () => handedChat;
export const useHandChat = () => useSyncExternalStore(listen, handedNow, handedNow);
