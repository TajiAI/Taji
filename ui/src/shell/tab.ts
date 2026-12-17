// The phone bar's tab, a module store so a sheet over the desk (the order's answer) can show Positions; its own
// module so the ticket need not import the frame.
import { useSyncExternalStore } from "react";

export type Tab = "desk" | "positions" | "chats" | "more";

let now: Tab = "desk";
const heard = new Set<() => void>();
export function showTab(tab: Tab) {
  now = tab;
  for (const wake of heard) wake();
}
const read = () => now;
const listen = (wake: () => void) => (heard.add(wake), () => void heard.delete(wake));
export const useTab = () => useSyncExternalStore(listen, read, read);
