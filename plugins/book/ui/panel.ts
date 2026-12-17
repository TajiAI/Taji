// The book pane's state: its scope (the charted symbol across every account, or Everything) and its tab, keyed per
// pane in the kernel's settings (`<key>.<desk>.<pane>`), falling back to the kind's last pick (`<key>`) read once at
// mount and kept on its own per-pane key.
import { useEffect, useState, useSyncExternalStore } from "react";
import { keepPane, keepPaneOwn, onSettings, paneKey, paneSetting, setting } from "@taji/plugin";

export type Tab = "positions" | "orders" | "history" | "balance" | "activity" | "trades" | "analytics";
/** The charted symbol across every account of the stage, or Everything: the tabs. */
export type Scope = "symbol" | "everything";

const TABS: Tab[] = ["positions", "orders", "history", "balance", "activity", "trades", "analytics"];
const SCOPES: Scope[] = ["symbol", "everything"];

function own<T extends string>(key: string, place: string, among: T[]): T | null {
  if (!place) return null;
  const value = setting<unknown>(paneKey(key, place), null);
  return among.includes(value as T) ? (value as T) : null;
}

function held<T extends string>(key: string, place: string, among: T[], fallback: T): T {
  const value = paneSetting<unknown>(key, place, null);
  return among.includes(value as T) ? (value as T) : fallback;
}

// `taji.trading` is the Trading settings' (`@taji/plugin`'s `trade/settings.ts`), so the pane's tab has a key of its own.
const TAB = "taji.trading.tab";
const SCOPE = "taji.trading.scope";

export function useTrading(place: string): { tab: Tab; scope: Scope } {
  const [initialTab] = useState(() => held(TAB, place, TABS, "positions"));
  const [initialScope] = useState(() => held(SCOPE, place, SCOPES, "symbol"));
  useEffect(() => {
    keepPaneOwn(TAB, place, initialTab);
    keepPaneOwn(SCOPE, place, initialScope);
  }, [place, initialTab, initialScope]);
  const getTab = () => own(TAB, place, TABS) ?? initialTab;
  const getScope = () => own(SCOPE, place, SCOPES) ?? initialScope;
  const tab = useSyncExternalStore(onSettings, getTab, getTab);
  const scope = useSyncExternalStore(onSettings, getScope, getScope);
  return { tab, scope };
}

export const setTab = (place: string, tab: Tab) => keepPane(TAB, place, tab);
export const setScope = (place: string, scope: Scope) => keepPane(SCOPE, place, scope);
