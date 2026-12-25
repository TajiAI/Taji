// A desk chat's running turn as the island draws it: pure over the folded transcript, so a test can run it.
import type { components } from "@taji/wire";
import type { Hand } from "../../link/flows";
import { type Item, panesNamed, postedOf, type Tool, type Transcript } from "../transcript";

type Approval = components["schemas"]["Approval"];

export const HUSH_MS = 2600;
export type Row = { text: string; running: boolean; waiting?: true };
/** The shown desk's turn as the island draws it: `lit` the panes its calls named, `wrote` those its posts added or changed, `at` the pane its latest call worked in
 *  and whether that call wrote, `answered` whether it posted a takeaway,
 *  `sourced` whether it posted `ui/sources`, `images` its question's images as data URLs, `chat` the chat it follows. */
export type Turn = {
  live: boolean;
  ask: string | null;
  row: Row | null;
  lit: number[];
  wrote: number[];
  at: { pane: number; wrote: boolean; call: number } | null;
  answered: boolean;
  sourced: boolean;
  images: string[];
  chat: { session: string; agent: string } | null;
};
export const IDLE: Turn = { live: false, ask: null, row: null, lit: [], wrote: [], at: null, answered: false, sourced: false, images: [], chat: null };

/** The chat's last non-steer question, its images and the items after it; with none, null, [] and every item. */
export function turnOf(chat: Transcript): { ask: string | null; images: string[]; items: Item[] } {
  const at = chat.items.findLastIndex((item) => item.kind === "user" && !item.steer);
  const asked = chat.items[at];
  return asked?.kind === "user" ? { ask: asked.text, images: asked.images ?? [], items: chat.items.slice(at + 1) } : { ask: null, images: [], items: chat.items };
}

/** In the last plan, its first in-progress entry, else its last completed, else its first; running unless completed. With
 *  no plan or an emptied one, the hand's `last` words, running; else none. */
export function rowOf(items: Item[], last: string | null): Row | null {
  const plan = items.findLast((item) => item.kind === "plan");
  const entries = plan?.kind === "plan" ? plan.entries : [];
  const entry = entries.find((one) => one.status === "in_progress") ?? entries.findLast((one) => one.status === "completed") ?? entries[0];
  if (entry) return { text: entry.content, running: entry.status !== "completed" };
  return last === null ? null : { text: last, running: true };
}

/** Every tool item's `panesNamed` (`chart` the desk's one chart), in first-named order, once each, kept where `held` holds it. */
export function panesOf(items: Item[], agent: string | null, desk: string, held: number[], chart: number | null = null): number[] {
  const named = items.flatMap((item) => (item.kind === "tool" ? panesNamed(item, agent, desk, chart) : []));
  return [...new Set(named)].filter((pane) => held.includes(pane));
}

/** The panes `items`' posts added or changed, in first-named order, once each: every one that did not fail, save a
 *  `focus_pane`, by `panesNamed`. A pane since closed stays named. */
export function wroteOf(items: Item[], agent: string | null, desk: string, chart: number | null = null): number[] {
  const wrote = (item: Tool) => {
    const route = item.status === "failed" ? undefined : postedOf(item, agent)?.route;
    return route !== undefined && route !== `desk/${desk}/layout/focus_pane`;
  };
  return [...new Set(items.flatMap((item) => (item.kind === "tool" && wrote(item) ? panesNamed(item, agent, desk, chart) : [])))];
}

/** The last tool item naming a pane `held` holds: its last such pane, whether it posted a `verb/`, and its index in `items`; null with none. */
export function atOf(items: Item[], agent: string | null, desk: string, held: number[], chart: number | null = null): Turn["at"] {
  for (let call = items.length - 1; call >= 0; call--) {
    const item = items[call]!;
    if (item.kind !== "tool") continue;
    const pane = panesNamed(item, agent, desk, chart).findLast((one) => held.includes(one));
    if (pane !== undefined) return { pane, wrote: postedOf(item, agent) !== null, call };
  }
  return null;
}

/** Whether a tool item is a post to `route` (`ui/takeaway`, `ui/sources`). */
export const postedIn = (items: Item[], agent: string | null, route: string): boolean => items.some((item) => item.kind === "tool" && postedOf(item, agent)?.route === route);

/** What an `asking` or `needs_you` hand waits on: a pending approval its chat parked, else its `why`; null for any other state. */
export function waitingOf(hand: Pick<Hand, "session" | "state" | "why"> | undefined, approvals: Approval[] | undefined): string | null {
  if (hand?.state === "needs_you") return hand.why ?? "Waiting for you";
  if (hand?.state !== "asking") return null;
  const held = approvals?.find((one) => one.state === "pending" && one.agent?.session === hand.session);
  if (held) return `Waiting for your approval · ${held.act}`;
  return hand.why ? `Waiting for you · ${hand.why}` : "Waiting for you";
}
