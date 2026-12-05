// The fake kernel's option draft: `draft/stage` and `draft/edit` of one contract or a spread's legs, and `draft/clear`, as
// the kernel takes them, priced off the scene's own chain rows: a single at its limit, a spread at its net, each with the
// order door's preview (a spread's net mid and natural, the payoff at expiry over the order's qty, its collateral and
// premium as `spread::payoff` states them).
import type { Scene } from "./scenes";
import type { DraftNode, Net, SpreadLeg, TicketNode } from "@taji/kit/trade/ticket";
import type { Preview } from "@taji/kit/trade/ticket";
import { occOption } from "@taji/kit/chart/instrument";
import { textOf } from "@taji/kit/state/item";

type Row = { contract: string; strike: string; right: string; bid: string; ask: string; mid: string };
type OptionLeg = { root: string; expiry: string; strike: string; right: "Call" | "Put" };

/** A leg's contract and option, off its item as `kind.Spread.legs` spells it. */
const occOf = (leg: SpreadLeg) => textOf(leg.instrument);
const optionOf = (leg: SpreadLeg) => (occOption(occOf(leg))!.instrument as { Option: OptionLeg }).Option;
const netOf = (signed: number): Net => (signed > 0 ? { Debit: signed.toFixed(2) } : signed < 0 ? { Credit: (-signed).toFixed(2) } : "Even");
const signedOf = (net: Net | null | undefined) => (net == null ? null : net === "Even" ? 0 : "Debit" in net ? Number(net.Debit) : -Number(net.Credit));
const usd = (n: number) => `$${n.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;

/** Every chain row the scene holds, by contract. */
function rowsOf(tree: Scene["tree"]): Map<string, Row> {
  const rows = Object.entries(tree)
    .filter(([key]) => key.startsWith("get/chains"))
    .flatMap(([, answer]) => ((answer as { parts?: { rows: { rows: Row[] } }[] }).parts ?? []).flatMap((part) => part.rows.rows));
  return new Map(rows.map((row) => [row.contract, row]));
}

/** Whether a `draft/stage` or `draft/edit` body is an option's: a spread's legs, an option item, or an edit of one. */
export function legsAsked(tree: Scene["tree"], account: string, verb: string, body: Record<string, unknown>): boolean {
  const before = tree[`trading/${account}/draft`] as DraftNode | null | undefined;
  return Array.isArray(body.legs) || String(body.symbol ?? "").startsWith("option:") || (verb === "edit" && (Boolean(before?.legs?.length) || String(before?.symbol ?? "").startsWith("option:")));
}

/** `draft/clear`: no draft, no ticket. */
export function cleared(tree: Scene["tree"], account: string): string[] {
  tree[`trading/${account}/draft`] = null;
  tree[`trading/${account}/ticket`] = { staged: false };
  return [`trading/${account}/draft`, `trading/${account}/ticket`];
}

/** The option draft and ticket the body leaves, written into the tree. */
export function seatLegs(tree: Scene["tree"], account: string, verb: string, body: Record<string, unknown>, rev: string): string[] {
  const [draftPath, ticketPath] = [`trading/${account}/draft`, `trading/${account}/ticket`];
  const before = verb === "edit" ? (tree[draftPath] as DraftNode | null | undefined) : null;
  if (verb === "edit" && !before) return [];
  const rows = rowsOf(tree);
  const legs = (body.legs ?? before?.legs ?? []) as SpreadLeg[];
  const qty = Number(body.qty ?? before?.qty ?? 1);
  const tif = String(body.tif ?? before?.tif ?? "DAY").toUpperCase();
  const route = { account, alias: `Alpaca paper ····${account.slice(-4).toUpperCase()}`, live: false, rule: "auto", why: "the one paper row that trades options", fee: "0.65" };
  const base = { order_type: "limit", trail: null, pairs: [], risk_budget: null, notional: null, tif, session: "regular" as const };

  if (legs.length === 0) {
    const symbol = String(body.symbol ?? before!.symbol);
    const side = String(body.side ?? before?.side ?? "buy").toLowerCase() === "sell" ? "Sell" : "Buy";
    const price = String(body.price ?? before?.price);
    const draft: DraftNode & { rev: string } = { ...base, rev, symbol, price, spot: String(body.spot ?? before?.spot ?? price), qty: String(qty), side, legs: [], net: null };
    const cost = qty * Number(price) * 100;
    const row = rows.get(symbol.slice("option:".length));
    const [strike, put] = [Number(row?.strike ?? 0), String(row?.right ?? "").toLowerCase().startsWith("p")];
    const intrinsic = put ? strike * qty * 100 : null;
    const payoff = {
      max_gain: side === "Sell" ? cost.toFixed(2) : intrinsic === null ? null : (intrinsic - cost).toFixed(2),
      max_loss: side === "Buy" ? cost.toFixed(2) : intrinsic === null ? null : (intrinsic - cost).toFixed(2),
      collateral: side === "Sell" && intrinsic !== null ? intrinsic.toFixed(2) : null,
      premium: (side === "Sell" ? cost : -cost).toFixed(2),
      breakevens: [(put ? strike - Number(price) : strike + Number(price)).toFixed(2)],
      vertices: [],
    };
    const ticket: TicketNode = {
      staged: true,
      rev,
      header: `${symbol.slice("option:".length)} · ${side} limit`,
      class: "Option",
      prices: { entry: price, pairs: [], next_pair_qty: String(qty), defaults: null, funds_pct: null },
      order_type: "limit",
      trail: null,
      route,
      stats: [
        { label: "Quantity", value: String(qty), basis: `${qty} contract${qty === 1 ? "" : "s"}` },
        { label: "Cost", value: usd(cost), basis: `${qty} × ${price} × 100` },
      ],
      disposition: { chip: "ADVISORY · CLEAR", tone: "ok", note: `${qty} contracts, nothing refuses it` },
      drops: null,
      notice: null,
      send: `Send — ${side} ${qty} ${symbol.slice("option:".length)} LIMIT ${price}`,
      can_send: true,
      preview: { venue: null, fill: null, net: null, natural: null, payoff, contract: { multiplier: "100" }, warnings: [] },
    };
    tree[draftPath] = draft;
    tree[ticketPath] = ticket;
    return [draftPath, ticketPath];
  }

  const priced = legs.map((leg) => ({ leg, row: rows.get(occOf(leg))!, sign: leg.side === "Buy" ? 1 : -1 }));
  const quoted = priced.every(({ row }) => row !== undefined);
  const sum = (of: (row: Row, sign: number) => number) => priced.reduce((total, { row, sign, leg }) => total + sign * leg.ratio * of(row, sign), 0);
  const mid = quoted ? sum((row) => Number(row.mid)) : null;
  const natural = quoted ? sum((row, sign) => Number(sign > 0 ? row.ask : row.bid)) : null;
  // The net the body sets, else the draft's while its legs stand, else the legs' mid.
  const kept = before && !body.legs ? signedOf(before.net) : null;
  const net = body.net ? signedOf(body.net as Net)! : (kept ?? Number((mid ?? 0).toFixed(2)));
  const strikes = [...new Set(priced.map(({ leg }) => Number((optionOf(leg)).strike)))].sort((a, b) => a - b);
  const width = strikes.length > 1 ? strikes.at(-1)! - strikes[0]! : strikes[0]! / 10;
  const atExpiry = (x: number) => (priced.reduce((total, { leg, sign }) => {
    const o = optionOf(leg);
    return total + sign * leg.ratio * Math.max(0, o.right === "Call" ? x - Number(o.strike) : Number(o.strike) - x);
  }, 0) - net) * qty * 100;
  // From zero, where a put's gain is bounded, to a width past the top strike, past which a call's keeps rising.
  const xs = [...new Set([0, Math.max(0, strikes[0]! - width), ...strikes, strikes.at(-1)! + width])];
  const vertices = xs.map((x) => [x, atExpiry(x)] as const);
  const ys = vertices.map(([, y]) => y);
  const [rising, sinking] = [atExpiry(xs.at(-1)! + 1) > ys.at(-1)!, atExpiry(xs.at(-1)! + 1) < ys.at(-1)!];
  const breakevens = vertices.slice(1).flatMap(([x1, y1], i) => {
    const [x0, y0] = vertices[i]!;
    return (y0 < 0) !== (y1 < 0) && y1 !== y0 ? [x0 + ((x1 - x0) * -y0) / (y1 - y0)] : [];
  });
  const preview: Preview = {
    venue: null,
    fill: null,
    net: mid === null ? null : { mid: mid.toFixed(2) },
    natural: natural === null ? null : natural.toFixed(2),
    payoff: {
      max_gain: rising ? null : Math.max(...ys).toFixed(2),
      max_loss: sinking ? null : (-Math.min(...ys)).toFixed(2),
      collateral: net <= 0 && !sinking ? (-Math.min(...ys)).toFixed(2) : null,
      premium: (-net * qty * 100).toFixed(2),
      breakevens: breakevens.map((b) => b.toFixed(2)),
      vertices: vertices.map(([x, y]) => [x.toFixed(2), y.toFixed(2)]),
    },
    contract: { multiplier: "100" },
    warnings: [],
  };
  const netNode = netOf(net);
  const word = net < 0 ? `CREDIT ${(-net).toFixed(2)}` : `DEBIT ${net.toFixed(2)}`;
  const symbol = String(body.symbol ?? before!.symbol);
  const draft: DraftNode & { rev: string } = { ...base, rev, symbol, price: "0", spot: String(body.spot ?? before?.spot), qty: String(qty), side: "Buy", legs, net: netNode, exits: [] };
  const ticket: TicketNode = {
    staged: true,
    rev,
    header: `${symbol.split(":")[1]} · SPREAD · ${word}`,
    class: "Option",
    kind: { Spread: { legs, qty: String(qty), net: netNode, tif: tif === "GTC" ? "Gtc" : "Day" } },
    prices: { entry: Math.abs(net).toFixed(2), pairs: [], next_pair_qty: String(qty), defaults: null, funds_pct: null },
    order_type: "limit",
    trail: null,
    route,
    stats: [{ label: "Quantity", value: String(qty), basis: `${qty} combo${qty === 1 ? "" : "s"}` }],
    disposition: { chip: "ADVISORY · CLEAR", tone: "ok", note: `${qty} combo, nothing refuses it` },
    legs: priced.map(({ leg, row }) => `${leg.side === "Buy" ? "+" : "−"}${leg.ratio} ${row?.contract ?? occOf(leg)}`).join(" · "),
    drops: null,
    notice: null,
    send: `Send — ${qty} combo ${symbol.split(":")[1]} ${word.toLowerCase()}`,
    can_send: true,
    preview,
  };
  tree[draftPath] = draft;
  tree[ticketPath] = ticket;
  return [draftPath, ticketPath];
}
