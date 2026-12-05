// What the order ticket (floating or pane) yields to: the Option chain's own ticket (`LegTicket`) while it draws, and
// a draft the DOM places at once.
import { useSyncExternalStore } from "react";

/** How many Option chain `LegTicket`s are drawn (two chain panes can each draw one): the order ticket stays closed while any is. */
let legTickets = 0;
const chainListeners = new Set<() => void>();
/** A `LegTicket` drawn; call what this answers when it is no longer drawn. */
export function legTicketDrawn(): () => void {
  legTickets += 1;
  chainListeners.forEach((one) => one());
  return () => {
    legTickets -= 1;
    chainListeners.forEach((one) => one());
  };
}
export const chainShown = () => legTickets > 0;
const onChain = (listener: () => void) => (chainListeners.add(listener), () => void chainListeners.delete(listener));
export function useChainShown(): boolean {
  return useSyncExternalStore(
    onChain,
    chainShown,
    () => false,
  );
}

/** Drafts the DOM is placing at once, by `symbol|replaces`: the ticket never opens over them. */
const placing = new Set<string>();
const placingListeners = new Set<() => void>();
/** `key` marked while the DOM's act on it runs; the act calls what this answers when it settles, seen or not. */
export function markDomDraft(key: string): () => void {
  placing.add(key);
  placingListeners.forEach((one) => one());
  return () => {
    placing.delete(key);
    placingListeners.forEach((one) => one());
  };
}

/** Whether a staged draft, by `symbol|replaces`, opens the ticket: every draft but one the DOM is placing. */
export const opensTicket = (key: string) => !placing.has(key);
const onPlacing = (listener: () => void) => (placingListeners.add(listener), () => void placingListeners.delete(listener));
export function useOpensTicket(key: string | null): boolean {
  return useSyncExternalStore(
    onPlacing,
    () => key === null || opensTicket(key),
    () => true,
  );
}
