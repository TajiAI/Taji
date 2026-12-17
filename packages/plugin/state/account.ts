// Where the page's orders go. What the page shows is every bound row of the stage (`bookRows`: the chart, the book
// panel and the toolbar's chip); what the ticket, the DOM, the axis menu and the chart's draft send to is one row of
// them. The kernel holds every bound row and no favourite (`GET /` `trading` is one subtree per handle), so the page
// picks within the stage: the row the user chose in the book chip while it is still bound, else the first bound venue
// row, else the sim one. Under `all`, Intelligent routing, the router picks each order's row, and the ticket and the
// chart's draft take the row a draft was last staged on, else the rule's; the ticket says the router picked only for
// the draft it answered for (`routeBook`), else it names that row. The choice lives in the page alone, is gone on
// reload, and is dropped when the stage (set by the account picked in the book chip) moves.
import type { components } from "@taji/wire";
import { useEffect, useSyncExternalStore } from "react";
import { stagePending, useStage, type Stage } from "./stage";
import { useNode } from "./store";

/** One linked account of the `link` node, as its Accounts row shows it. */
export type AccountRow = components["schemas"]["LinkedAccount"];
/** The `link` node: the vault, the venues and the accounts linked. */
export type LinkNode = components["schemas"]["Link"];
/** `trading/<acct>/awaiting`: the orders that account's pending approvals would place. */
export type AwaitingOrders = components["schemas"]["AwaitingOrders"];
export type AwaitingOrder = AwaitingOrders["rows"][number];

type Held = {
  chosen: { pick: string; stage: Stage } | null;
  drafted: { id: string; stage: Stage } | null;
  /** The router's last answer: the row it picked for the draft `key` weighs. */
  routed: { key: string; id: string; stage: Stage } | null;
};
let held: Held = { chosen: null, drafted: null, routed: null };
const watching = new Set<() => void>();
const hold = (next: Partial<Held>) => {
  held = { ...held, ...next };
  for (const wake of watching) wake();
};

/** The page's pick of where orders go in `stage`, by handle or `all` (Intelligent routing); `null` goes back to the rule. A pick drops the drafted row and the router's answer. None while the stage is unknown. */
export function chooseBook(pick: string | "all" | null, stage: Stage | null): void {
  if (stage === null) return;
  if (held.chosen?.pick === pick && held.chosen.stage === stage && held.drafted === null && held.routed === null) return;
  hold({ chosen: pick === null ? null : { pick, stage }, drafted: null, routed: null });
}

/** The router answered `id` for the draft `key` weighs (the ticket's key: symbol, side, type, time in force, pairs). */
export function routeBook(key: string, id: string, stage: Stage | null): void {
  if (stage === null) return;
  if (held.routed?.key !== key || held.routed.id !== id || held.routed.stage !== stage) hold({ routed: { key, id, stage } });
}

/** The row the router picked for the draft `key` weighs in `stage`, null where it has not answered for that draft. */
export function routedFor(key: string | null, stage: Stage | null, now: Held = held): string | null {
  return key !== null && now.routed?.key === key && now.routed.stage === stage ? now.routed.id : null;
}

/** The row a draft was just staged on: a single pick follows it; under `all` the book does and the pick stays. */
export function stageBook(id: string, stage: Stage | null): void {
  if (stage === null) return;
  const { chosen, drafted } = held;
  if (chosen?.stage === stage && chosen.pick !== "all") return chooseBook(id, stage);
  if (drafted?.id !== id || drafted.stage !== stage) hold({ drafted: { id, stage } });
}

/** What `stage`'s book (the row a draft goes to) and the pick are read by: under `all` the drafted row is the book's. */
export function picked(stage: Stage | null, now: Held = held): { book: string | null; pick: string | null } {
  const pick = now.chosen?.stage === stage ? now.chosen.pick : null;
  const drafted = now.drafted?.stage === stage ? now.drafted.id : null;
  return { book: pick === null || pick === "all" ? (drafted ?? pick) : pick, pick };
}

/** The bound rows the stage shows; none while it is unknown. */
export function bookRows(rows: AccountRow[], stage: Stage | null): AccountRow[] {
  return stage === null ? [] : rows.filter((row) => row.bound && row.live === (stage === "live"));
}

/** What `rows` read as one: bound while any is, else connecting, locked, failed, in that order, else unbound; null with none. */
export function rowsState(rows: AccountRow[]): AccountRow["state"] | null {
  if (rows.length === 0) return null;
  return (["bound", "connecting", "locked", "failed"] as const).find((state) => rows.some((row) => row.state === state)) ?? "unbound";
}

/** What the stage's rows (of `brokerage`, given one) read as one; null with none or while the stage is unknown. */
export function stageState(rows: AccountRow[], stage: Stage | null, brokerage?: string): AccountRow["state"] | null {
  return rowsState(stage === null ? [] : rows.filter((row) => row.live === (stage === "live") && (brokerage === undefined || row.brokerage === brokerage)));
}

/**
 * The book by the page's rule over the stage's rows, or null while none is
 * bound; given `cls`, among the rows that trade it.
 */
export function bookAccount(rows: AccountRow[], id: string | "all" | null, stage: Stage | null, cls?: string): AccountRow | null {
  const bound = bookRows(rows, stage).filter((row) => cls === undefined || row.classes.includes(cls));
  return (
    bound.find((row) => row.id === id) ??
    bound.find((row) => row.brokerage !== "sim") ??
    bound.find((row) => row.brokerage === "sim") ??
    null
  );
}

/** Where orders go: the chosen row or `all` (Intelligent routing), else `all` over two or more rows, else the one row. */
export function bookPick(rows: AccountRow[], id: string | "all" | null, stage: Stage | null): "all" | string | null {
  const bound = bookRows(rows, stage);
  if (id === "all" && bound.length > 1) return "all";
  if (id !== null && bound.some((row) => row.id === id)) return id;
  return bound.length > 1 ? "all" : (bookAccount(rows, null, stage)?.id ?? null);
}

const onPicked = (wake: () => void) => {
  watching.add(wake);
  return () => watching.delete(wake);
};
export function usePicked(): { rows: AccountRow[]; book: string | null; pick: string | null; stage: Stage | null; now: Held } {
  const link = useNode<LinkNode>("link");
  const stage = useStage();
  const now = useSyncExternalStore(
    onPicked,
    () => held,
    () => held,
  );
  // A pick made in the other stage is not carried back when the stage returns (never dropped while `ui/stage` is in flight).
  useEffect(() => {
    if (stage !== null && !stagePending() && now.chosen !== null && now.chosen.stage !== stage) chooseBook(null, stage);
  }, [now.chosen, stage]);
  return { rows: link.data?.accounts ?? [], ...picked(stage, now), stage, now };
}

export function useBookAccount(cls?: string): AccountRow | null {
  const { rows, book, stage } = usePicked();
  return bookAccount(rows, book, stage, cls);
}

export function useBookPick(): "all" | string | null {
  const { rows, pick, stage } = usePicked();
  return bookPick(rows, pick, stage);
}

/** The row the router picked for the draft `key` weighs, null where it has not answered for it. */
export function useRouted(key: string | null): string | null {
  const { stage, now } = usePicked();
  return routedFor(key, stage, now);
}
