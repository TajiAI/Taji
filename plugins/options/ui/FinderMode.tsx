// The pane's Strategy finder: the inputs (`FinderInputs`) read `read/options/finder`,
// whose ranked results fill a 13-column table, sortable by any header here; a row's click opens its
// details (`FinderDetails`), whose Edit strategy stages its legs on the draft: nothing is sent or saved from here.
import { ArrowDown, ArrowUp } from "lucide-react";
import { Fragment, useId, useState, type ReactNode } from "react";
import { decimalNumber } from "@taji/kit/state/arrow";
import { textOf } from "@taji/kit/state/item";
import { Refused, useNode } from "@taji/plugin";
import { refusalLine } from "@taji/kit/trade/refusal";
import type { SpreadLeg } from "@taji/kit/trade/ticket";
import FinderDetails from "./FinderDetails";
import FinderInputs, { ASK, finderPath, type Ask } from "./FinderInputs";
import { optionOf } from "./legs";
import { DASH, minus, money, price, shortDate } from "./model";
import { INDICATIVE } from "@taji/kit/options/surface";
import { Underlying } from "./parts";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { sortLine } from "@taji/kit/ui/sortLine";
import "./finder.css";

/** One result as the route answers it: dollars per combo, `theo`/`bid`/`ask` signed per share. */
export type Candidate = {
  type: string;
  name: string;
  expiry: string;
  days: number;
  legs: SpreadLeg[];
  formula: string[];
  max_profit: string | null;
  max_loss: string | null;
  reward_risk: string | null;
  breakevens: string[];
  theo: string;
  bid: string;
  ask: string;
  spread_pct: string;
  expected_payoff: string;
  win_rate: string | null;
  max_loss_90: string;
  max_loss_99: string;
  vertices: [string, string][];
  moneyness: string;
};
export type Found = {
  underlying: string;
  provider: string | null;
  feed: "opra" | "indicative" | null;
  spot: string;
  from: string;
  to: string;
  range: [number, number];
  candidates: Candidate[];
  evaluated: number;
  capped: boolean;
  cap: number;
};

/** A leg spread wider than this is red. */
const WIDE_PCT = 15;

/** Dollars: `1,925.00`, a loss `−175.00`. */
export const dollars = (n: number | null) => (n === null ? DASH : money(n));
export const signedPrice = (text: string) => minus(price(Number(text)));
/** A loss, negative; `null` (the route's unbounded) Unlimited. */
export const loss = (text: string | null) => (text === null ? "Unlimited" : dollars(-Number(text)));
export const expiryText = (d: string) => `${shortDate(d)}, ${d.slice(0, 4)}`;

type Column = { id: string; name: string; w: number; left?: boolean; tip?: string; key: (c: Candidate) => number | string; cell: (c: Candidate) => ReactNode };
/** The columns at their widths (Max loss, Reward/Risk and Breakeven at Max profit's). */
const COLUMNS: Column[] = [
  { id: "expiry", name: "Expiration", w: 124, left: true, key: (c) => c.expiry, cell: (c) => expiryText(c.expiry) },
  { id: "days", name: "Days", w: 67, key: (c) => c.days, cell: (c) => String(c.days) },
  { id: "type", name: "Strategy type", w: 126, left: true, key: (c) => c.name, cell: (c) => <span data-tip={c.name}>{c.name}</span> },
  {
    id: "formula",
    name: "Formula",
    w: 148,
    left: true,
    tip: "Option legs composition",
    key: (c) => c.formula.join(" "),
    cell: (c) => c.formula.map((one) => (
      <span key={one} className="fx-chip">
        {one}
      </span>
    )),
  },
  { id: "max_profit", name: "Max profit", w: 119, key: (c) => decimalNumber(c.max_profit) ?? Infinity, cell: (c) => (c.max_profit === null ? "Unlimited" : dollars(Number(c.max_profit))) },
  { id: "max_loss", name: "Max loss", w: 119, key: (c) => (c.max_loss === null ? -Infinity : -Number(c.max_loss)), cell: (c) => loss(c.max_loss) },
  { id: "reward_risk", name: "Reward/Risk", w: 119, key: (c) => decimalNumber(c.reward_risk) ?? -Infinity, cell: (c) => (c.reward_risk === null ? "—" : price(Number(c.reward_risk))) },
  { id: "breakevens", name: "Breakeven", w: 130, tip: "Breakeven price levels", key: (c) => decimalNumber(c.breakevens[0] ?? null) ?? Infinity, cell: (c) => c.breakevens.map((one) => price(Number(one))).join(", ") || "—" },
  { id: "theo", name: "Theo price", w: 110, tip: "The legs' theoretical prices summed: each the vendor's where it states one, else Taji's model at the leg's IV", key: (c) => Number(c.theo), cell: (c) => signedPrice(c.theo) },
  { id: "bid", name: "Bid", w: 67, key: (c) => Number(c.bid), cell: (c) => signedPrice(c.bid) },
  { id: "ask", name: "Ask", w: 68, key: (c) => Number(c.ask), cell: (c) => signedPrice(c.ask) },
  {
    id: "spread_pct",
    name: "Bid-ask spread",
    w: 137,
    key: (c) => Number(c.spread_pct),
    cell: (c) => <span className={Number(c.spread_pct) > WIDE_PCT ? "fx-wide" : undefined}>{price(Number(c.spread_pct))}%</span>,
  },
  { id: "expected_payoff", name: "Exp payoff", w: 126, tip: "Expected payoff", key: (c) => Number(c.expected_payoff), cell: (c) => dollars(Number(c.expected_payoff)) },
];
const TOTAL = COLUMNS.reduce((sum, one) => sum + one.w, 0);
/** A result's row: its root too, SPX's and SPXW's same strikes on one date being two. */
export const keyOf = (c: Candidate) => `${c.type}|${c.expiry}|${c.legs.map((leg) => optionOf(leg)?.root ?? "").join(",")}|${c.formula.join(",")}`;

export default function FinderMode({ chart, underlying: item, onUnderlying, onEdited }: { chart: string | null; underlying: string; onUnderlying: (item: string) => void; onEdited: () => void }) {
  const underlying = textOf(item);
  const [ask, setAsk] = useState<Ask>(ASK);
  const read = useNode<Found>(finderPath(item, ask));
  const found = read.data ?? null;
  const [sort, setSort] = useState<{ id: string; dir: 1 | -1 } | null>(null);
  // The open row is the underlying's it was opened on: another underlying, or this one again later, opens none.
  const [opened, setOpened] = useState<{ of: string; key: string } | null>(null);
  const open = opened?.of === underlying ? opened.key : null;
  const setOpen = (key: string | null) => setOpened(key === null ? null : { of: underlying, key });

  const uid = useId();

  const column = sort ? COLUMNS.find((one) => one.id === sort.id)! : null;
  const rows = found
    ? column
      ? found.candidates.toSorted((a, b) => {
          const [x, y] = [column.key(a), column.key(b)];
          return (x < y ? -1 : x > y ? 1 : 0) * sort!.dir;
        })
      : found.candidates
    : [];
  // A header's click sorts ascending, then descending, then back to the route's order (expected payoff).
  const [sortSaid, setSortSaid] = useSaid();
  const sortBy = ({ id, name }: Column) => {
    const to = sort?.id !== id ? { id, dir: 1 as const } : sort.dir === 1 ? { id, dir: -1 as const } : null;
    setSort(to);
    setSortSaid(sortLine(name, to ? (to.dir === 1 ? "ascending" : "descending") : null));
  };

  const head = <Underlying chart={chart} underlying={item} onUnderlying={onUnderlying} />;

  const table = (found || read.pending) && (
    <div className="fx-table" data-eid="options.finder.table" tabIndex={-1}>
      <div className="fx-grid" role="table" aria-label="Strategies" style={{ width: TOTAL }}>
        <div className="fx-head" role="row">
          {COLUMNS.map((one) => (
            <div key={one.id} className="fx-hcol" role="columnheader" aria-sort={sort?.id === one.id ? (sort.dir === 1 ? "ascending" : "descending") : undefined}>
              <button
                type="button"
                className={`fx-hcell${one.left ? " left" : ""}`}
                style={{ width: one.w }}
                data-eid={`options.finder.head.${one.id}`}
                data-tip={one.tip}
                data-tip-side="top"
                onClick={() => sortBy(one)}
              >
                {one.name}
                {sort?.id === one.id && sort.dir === -1 ? <ArrowDown size={14} strokeWidth={1.75} className="fx-arrow" /> : <ArrowUp size={14} strokeWidth={1.75} className="fx-arrow" />}
              </button>
            </div>
          ))}
        </div>
        {!found && (
          <div className="fx-row loading" role="row" data-eid="options.finder.loading" aria-busy="true">
            {COLUMNS.map((one) => (
              <div key={one.id} className={`fx-cell${one.left ? " left" : ""}`} role="cell" style={{ width: one.w }}>
                {DASH}
              </div>
            ))}
          </div>
        )}
        {rows.map((c, at) => {
          const key = keyOf(c);
          const on = open === key;
          const detailsId = `${uid}-${at}`;
          return (
            <Fragment key={key}>
              <div
                className={`fx-row${on ? " on" : ""}`}
                data-eid="options.finder.row"
                data-formula={c.formula.join(" ")}
                role="row"
                onClick={() => setOpen(on ? null : key)}
              >
                {COLUMNS.map((one, i) => (
                  <div key={one.id} className={`fx-cell${one.left ? " left" : ""}`} role="cell" style={{ width: one.w }} data-eid={`options.finder.cell.${one.id}`}>
                    {/* The keyboard's way in: its Enter or Space click bubbles to the row's onClick, which the pointer uses. */}
                    {i === 0 ? (
                      <button type="button" className="fx-open" aria-expanded={on} aria-controls={detailsId}>
                        {one.cell(c)}
                      </button>
                    ) : (
                      one.cell(c)
                    )}
                  </div>
                ))}
              </div>
              {on && found && (
                <div id={detailsId} role="row">
                  <div role="cell" aria-colspan={COLUMNS.length}>
                    <FinderDetails underlying={item} found={found} c={c} onEdited={onEdited} />
                  </div>
                </div>
              )}
            </Fragment>
          );
        })}
      </div>
    </div>
  );

  const refused = read.error;
  return (
    <div className="ox-chain" data-eid="options.finder">
      <FinderInputs head={head} ask={ask} onAsk={setAsk} />
      <Said className="said-unseen" said={sortSaid} />
      {found?.feed === "indicative" && (
        <p className="ox-note" data-eid="options.indicative">
          {INDICATIVE}
        </p>
      )}
      {found?.capped && (
        <p className="ox-note" data-eid="options.finder.capped">
          Capped: the first {found.evaluated.toLocaleString("en-US")} candidates evaluated, later expirations unread; narrow the filters
        </p>
      )}
      {refused ? (
        <p className="ox-said">{refused instanceof Refused ? refusalLine(refused.status, refused.body) : refused.message}</p>
      ) : found === null ? (
        table
      ) : found.candidates.length === 0 ? (
        <p className="ox-said">No strategies for {underlying} under these filters</p>
      ) : (
        table
      )}
    </div>
  );
}
