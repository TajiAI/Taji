// What the Plugins sheet shows, a module store so an act that leaves it (the link sheet's) comes back to the same place.
import { useSyncExternalStore } from "react";
import { openView } from "@taji/plugin/window";

export type Tab = "discover" | "yours";
export const CATEGORIES = [
  { value: "all", name: "All" },
  { value: "tools", name: "Tools" },
  { value: "brokers", name: "Brokers" },
  { value: "data", name: "Market data" },
  { value: "agents", name: "Agents" },
  { value: "reach", name: "Reach you" },
  { value: "voice", name: "Voice" },
] as const;
export type Category = (typeof CATEGORIES)[number]["value"];

export type Shown = {
  open: boolean;
  tab: Tab;
  category: Category;
  query: string;
  /** Whether the results of `query` show: not while its words wait on Agents for an agent to connect. */
  searching: boolean;
  /** The tool whose detail shows, `row:<id>` or `offer:<id>`. */
  picked: string | null;
};

const FRESH: Shown = { open: false, tab: "discover", category: "all", query: "", searching: false, picked: null };
let shown = FRESH;
const heard = new Set<() => void>();
const listen = (wake: () => void) => (heard.add(wake), () => void heard.delete(wake));
const now = () => shown;
export const useShown = () => useSyncExternalStore(listen, now, now);
export const go = (change: Partial<Shown>) => {
  shown = { ...shown, ...change };
  for (const wake of heard) wake();
};

/** The `data-eid` focused last in the sheet: what takes the focus back when the sheet shows again. */
let at: string | null = null;
export const lastFocus = () => at;
export const keepFocus = (eid: string | null) => void (at = eid);

let asked = false;
/** Whether the sheet closed on the ask, whose words wait in the composer: it takes the focus. */
export const wasAsked = () => asked;

/** How many times the sheet was opened: what it asks for once an opening is asked by this. */
let opened = 0;
export const openings = () => opened;

export const openApps = () => {
  at = null;
  asked = false;
  opened += 1;
  go({ ...FRESH, open: true });
};
export const closeApps = () => go(FRESH);
export const closeAsked = () => {
  asked = true;
  closeApps();
};

export const search = (query: string) => go({ query, searching: query.trim() !== "", picked: null });

/** One Escape: out of the detail, then the search, then the sheet. */
export const stepBack = () => (shown.picked ? go({ picked: null }) : shown.query ? search("") : closeApps());

/** Closes the sheet on `provider`'s page in Connections. */
export const connections = (provider: string) => {
  closeApps();
  void import("../../connections/Page").then((page) => page.pick({ kind: "provider", key: provider }));
  openView("connections");
};
