// The ticket's words as a person reads them, composed from the kernel's
// `ticket` and `draft` nodes.
import { EQUITY, fmtPrice, groupText, named, precision, type Cls } from "@taji/kit/chart/instrument";
import { named as providerName } from "@taji/kit/link/forms";
import { classOf, textOf } from "@taji/kit/state/item";
import type { Quoted } from "@taji/kit/trade/rules";
import type { DraftNode, Figure, Fill, Greeks, Net, Preview, TicketNode } from "@taji/kit/trade/ticket";

/** The symbol as a person reads it: an option's `AAPL 17 Oct 25 190 C`, else as the kernel spells it. */
export function symbolName(ticket: TicketNode, draft: DraftNode): string {
  const text = textOf(draft.symbol);
  return (ticket.class === "Option" && named(text, { ...EQUITY, class: "option" })) || text;
}

/** What `item` trades at, `Now 185.05 · Bid 185.04 · Ask 185.06`, each price only where the quote has one; null with none.
 *  A stale quote says `Last`. */
export function nowLine(item: string, quote: Quoted & { stale?: true }): string | null {
  const prices = ([[quote.stale ? "Last" : "Now", quote.trade?.price ?? null], ["Bid", quote.bid], ["Ask", quote.ask]] as const).flatMap(([word, px]) => (px === null ? [] : [{ word, px }]));
  if (prices.length === 0) return null;
  const spec = { ...EQUITY, class: classOf(item) as Cls };
  const digits = precision(prices.map(({ px }) => ({ o: px, h: px, l: px, c: px })), spec);
  return prices.map(({ word, px }) => `${word} ${fmtPrice(px, spec, digits)}`).join(" · ");
}

/** The Confirm's fill line: `would fill at 185.10`, a spread's `would fill at 0.50 credit`, `rests`, `would expire`. */
export function fillLine(fill: Fill): string {
  if (fill.verdict === "fills" && fill.price !== null)
    return `would fill at ${fill.model === "net_mid" ? netText(fill.price) : groupText(fill.price)}`;
  return fill.verdict === "expires" ? "would expire" : "rests";
}

/** A draft's net in words: `2.15 debit`, `0.50 credit`, `even`. */
export function netWords(net: Net): string {
  return net === "Even" ? "even" : "Debit" in net ? netText(net.Debit) : netText(`-${net.Credit}`);
}

/** A signed net in words: negative a credit. */
function netText(signed: string): string {
  const n = Number(signed);
  if (n === 0) return "even";
  return `${groupText(signed.replace("-", ""))} ${n < 0 ? "credit" : "debit"}`;
}

/** A vendor's figure at two decimals, `—` where it sends none. */
export const figure = (x: Figure) => (x === null ? "—" : Number(x).toFixed(2).replace("-", "−"));
/** A fraction as a percent at one decimal: `0.28` is `28.0%`. */
export const ivText = (x: Figure) => (x === null ? "—" : `${(Number(x) * 100).toFixed(1)}%`);

/** What each label of the facts block means, one sentence for its tooltip; `by` is the caption. */
export const FACT_WORDS: Record<string, string> = {
  IV: "The yearly move in the stock this option's price implies, as a percent.",
  Δ: "How much the option's price moves for a $1 move in the stock.",
  Γ: "How much Δ changes for a $1 move in the stock.",
  Θ: "What the option loses in price each day as expiry nears, all else unchanged.",
  V: "How much the option's price moves for a 1-point change in implied volatility.",
  ρ: "How much the price moves for a 1-point change in interest rates.",
  Theo: "The option's theoretical price.",
  σ: "One standard-deviation move of the underlying by expiry, as a fraction of its price, off implied volatility.",
  ITM: "The chance this leg finishes in the money at expiry.",
  BE: "The chance this contract is worth at least its current price at expiry.",
  Net: "The legs' figures added up by side and ratio: how the whole spread moves.",
  by: "Whose figures these are; the ones Taji modelled are named.",
};

/** Each field a leg's `computed` may name, in wire order, as the facts block labels it. */
const MODELLED: Record<string, string> = {
  iv: "IV",
  delta: "Δ",
  gamma: "Γ",
  theta: "Θ",
  vega: "V",
  rho: "ρ",
  theo: "Theo",
  std_dev: "σ",
  probability: "ITM BE",
};

/** The ticket's facts block: each leg's figures in leg order, each leg's IV-based probabilities (`null` where the vendor sends none; the HV-based ride the wire only), their net, and whose they are; the leg's own name is the caller's. */
export function factLines(greeks: Greeks | null): { leg: string[]; odds: (string | null)[]; net: string; by: string } | null {
  if (!greeks) return null;
  const leg = greeks.legs.map((g) =>
    [`IV ${ivText(g.iv)}`, `Δ ${figure(g.delta)}`, `Γ ${figure(g.gamma)}`, `Θ ${figure(g.theta)}`, `V ${figure(g.vega)}`, `Theo ${figure(g.theo)}`, `σ ${figure(g.std_dev)}`].join("  "),
  );
  const odds = greeks.legs.map(({ probability: p }) => (p ? `ITM ${ivText(p.itm_iv)}  BE ${ivText(p.be_iv)}` : null));
  const n = greeks.net;
  const net = [`Δ ${figure(n.delta)}`, `Γ ${figure(n.gamma)}`, `Θ ${figure(n.theta)}`, `V ${figure(n.vega)}`, `ρ ${figure(n.rho)}`].join("  ");
  const modelled = Object.entries(MODELLED)
    .filter(([field]) => greeks.legs.some((g) => g.computed?.includes(field)))
    .map(([, label]) => label);
  const by = `${providerName(greeks.provider)}'s figures${modelled.length ? `; ${modelled.join(" ")} modelled by Taji` : ""}`;
  return { leg, odds, net, by };
}

/** The Confirm's preview lines: the fill, a spread's net and payoff, one contract's dollars a point (a share's $1 left out), then what the venue refused and every warning; a venue that serves no preview says nothing. */
export function previewLines(p: Preview): string[] {
  const lines: string[] = [];
  if (p.fill) lines.push(fillLine(p.fill));
  if (p.net) lines.push(`net ${netText(p.net.mid)}${p.natural ? ` · natural ${netText(p.natural)}` : ""}${p.feed === "delayed" ? " · delayed" : ""}`);
  if (p.payoff) {
    const loss = p.payoff.max_loss === null ? "max loss unbounded" : `max loss $${groupText(p.payoff.max_loss)}`;
    const even = p.payoff.breakevens.map(groupText).join(", ");
    lines.push(even ? `${loss} · breakeven ${even}` : loss);
  }
  const multiplier = p.contract?.multiplier;
  if (!p.net && multiplier && Number(multiplier) !== 1) lines.push(`$${groupText(multiplier)} a point`);
  if (p.venue?.error) lines.push(p.venue.error);
  return [...lines, ...(p.warnings ?? [])];
}
