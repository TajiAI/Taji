// The chain's draft: the legs a click stages, what it posts, and the order ticket's words for the staged legs.
import { decimalNumber, itemOf, textOf, type ChainRow, type trackTerms } from "@taji/plugin";
import { occOption, type DraftNode, type Net, type SpreadLeg } from "@taji/plugin/kit";
import { occOf, optionOf, type Option } from "./legs";
import { slashDate, strikeText } from "./model";

/** The legs after a click on `occ`'s `side`: a staged cell drops its leg (`more`, a shift-click, adds one to its ratio instead), the other side of a staged contract turns it, any other contract is added. */
export function clicked(legs: SpreadLeg[], occ: string, side: SpreadLeg["side"], more = false): SpreadLeg[] {
  const at = legs.findIndex((leg) => occOf(leg) === occ);
  if (at === -1) return [...legs, { instrument: itemOf("option", occ), side, ratio: 1 }];
  if (legs[at]!.side === side && more) return legs.map((leg, i) => (i === at ? { ...leg, ratio: leg.ratio + 1 } : leg));
  if (legs[at]!.side === side) return legs.filter((_, i) => i !== at);
  return legs.map((leg, i) => (i === at ? { ...leg, side } : leg));
}

/** What a click posts for the legs after it: no leg clears the draft; one is a limit on that contract, as the chart stages; more edit the draft while it `holds` this chain's legs, else stage a spread. */
export function clickVerb(next: SpreadLeg[], holds: boolean): "draft/clear" | "single" | "draft/edit" | "draft/stage" {
  return next.length === 0 ? "draft/clear" : next.length === 1 ? "single" : holds ? "draft/edit" : "draft/stage";
}

// ── Staging ──

/** The side's served quote as a limit: a bid or ask of zero or less is none (never a 0.00 limit), null to fall back. */
export function quotedLimit(row: ChainRow | undefined, side: SpreadLeg["side"]): number | null {
  const quoted = decimalNumber(side === "Buy" ? row?.ask : row?.bid);
  return quoted !== null && quoted > 0 ? quoted : null;
}

/** A spread's `spot` for `draft/stage`: the chain's own, else why not (never an option's price, never zero). */
export const spreadSpot = (quoted: number | null, underlying: string): { spot: string } | string => (quoted === null ? `No spot for ${underlying}` : { spot: quoted.toFixed(2) });

/** The stage terms a ticket the user named no price for carries. */
export type Terms = ReturnType<typeof trackTerms>;

/** One leg's `draft/stage` body, as the chain tab stages: a limit at its ask (a buy) or bid (a sell), else at its mid,
 *  else its last; its spot the last trade, else that price; `terms` spread in. Null with no price at all. */
export function singleStage(row: ChainRow | undefined, side: SpreadLeg["side"], live: boolean, terms: Terms = {}) {
  const at = quotedLimit(row, side) ?? decimalNumber(row?.mid) ?? decimalNumber(row?.last);
  if (row === undefined || at === null) return null;
  const seen = decimalNumber(row.last) ?? at;
  return { symbol: itemOf("option", row.contract), price: at.toFixed(2), spot: seen.toFixed(2), side: side.toLowerCase(), order_type: "limit", live, ...terms };
}

// ── The ticket's words ──

/** The legs by strike ascending, whatever the click order. */
export const byStrike = (legs: SpreadLeg[]): SpreadLeg[] => legs.toSorted((a, b) => Number(optionOf(a)?.strike ?? 0) - Number(optionOf(b)?.strike ?? 0));

/** A leg's contract: `11/2 590 Put`. */
export function legLine(leg: SpreadLeg): string {
  const o = optionOf(leg);
  return o ? `${slashDate(o.expiry)} ${strikeText(Number(o.strike))} ${o.right}` : "";
}

/** A leg's side: `Buy to open`, `Sell to close`. */
export const sideWords = (leg: SpreadLeg) => `${leg.side} to ${leg.effect?.toLowerCase() === "close" ? "close" : "open"}`;

/** The ticket's title: one leg `SPY 11/2 590 Put`; two of one right and expiry, bought and sold one for one,
 *  `SPY Put Credit Spread` (the kernel's net names credit or debit); anything else `SPY 3-Leg Custom`. */
export function structureName(legs: SpreadLeg[], net: Net | null | undefined): string {
  const os = legs.map(optionOf);
  if (os.length === 0 || os.some((o) => o === null)) return "";
  const [a, b] = os as Option[];
  if (os.length === 1) return `${a!.root} ${legLine(legs[0]!)}`;
  const vertical = os.length === 2 && a!.right === b!.right && a!.expiry === b!.expiry && legs[0]!.side !== legs[1]!.side && legs.every((leg) => leg.ratio === 1);
  if (vertical && net && net !== "Even") return `${a!.root} ${a!.right} ${"Credit" in net ? "Credit" : "Debit"} Spread`;
  return `${a!.root} ${os.length}-Leg Custom`;
}

/** The draft's option legs: a spread's own, else its one contract as a leg; none off an option. */
export function draftLegs(draft: DraftNode | null | undefined): SpreadLeg[] {
  if (!draft) return [];
  if (draft.legs?.length) return draft.legs;
  const option = occOption(textOf(draft.symbol));
  return option ? [{ instrument: draft.symbol, side: draft.side.toLowerCase() === "sell" ? "Sell" : "Buy", ratio: 1 }] : [];
}

/** What a click's legs post (`clickVerb`'s choice): the draft cleared, one leg staged at its quote, the held spread
 *  edited under `rev`, the draft's as read, or a new spread staged at the chain's spot; else why nothing is posted. A
 *  stage carries `terms`; the edit states none, so the kernel keeps the draft's. */
export function legsPost(
  next: SpreadLeg[],
  verbed: "draft/clear" | "single" | "draft/edit" | "draft/stage",
  o: { rowOf: (occ: string) => ChainRow | undefined; item: string; spot: number | null; live: boolean; rev?: string; terms: Terms },
): [string, object] | string {
  if (verbed === "draft/clear") return [verbed, {}];
  if (verbed === "draft/edit") return [verbed, { rev: o.rev, legs: next, live: o.live }];
  if (verbed === "single") {
    const occ = occOf(next[0]!);
    const staged = singleStage(o.rowOf(occ), next[0]!.side, o.live, o.terms);
    return staged ? ["draft/stage", staged] : `No quote for ${occ}`;
  }
  const seated = spreadSpot(o.spot, textOf(o.item));
  return typeof seated === "string" ? seated : [verbed, { symbol: o.item, ...seated, legs: next, live: o.live, ...o.terms }];
}
