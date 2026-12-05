// A finder result's details: Quick overview and Risk analysis off the finder's
// row, Legs details and the payoff mini chart off `read/options/payoff` for its legs (the expiry payoff, today's
// dotted, the probability of finishing below dashed, the expected range shaded). Edit strategy stages the legs on the
// draft (one contract a limit at its natural, as the chain stages) and opens Strategy builder; it saves the result
// as a strategy, which Taji does not.
import { useState } from "react";
import { spell } from "@taji/kit/chart/instrument";
import { itemOf } from "@taji/kit/state/item";
import { STAGE_LOADING, useNode, useStage, verb, Refused } from "@taji/plugin";
import { useBookAccount } from "@taji/plugin/window";
import { useScoped } from "@taji/kit/ui/scoped";
import { refusalLine } from "@taji/kit/trade/refusal";
import { dollars, loss, signedPrice, type Candidate, type Found } from "./FinderMode";
import { occOf, optionOf, payoffPath, type Pair, type PayoffAnswer } from "./legs";
import { percent } from "@taji/kit/book/rows";
import { chipDate, pct, price, strikeText } from "./model";
import { DetailRows, Dte } from "./parts";
import { ticks } from "./BuilderChart";
import Act from "@taji/kit/ui/Act";

const n = (text: string | undefined | null) => (text === undefined || text === null || text === "" ? null : Number(text));

export function Chart({ answer, spot, range }: { answer: PayoffAnswer; spot: number; range: [number, number] }) {
  const payoff = answer.payoff;
  const [W, H, L, R, T, B] = [560, 170, 64, 48, 10, 28];
  const pts = (curve: Pair[]) => curve.map(([x, y]) => [Number(x), Number(y)] as const);
  const vertices = pts(payoff.vertices);
  const current = pts(payoff.current);
  const probability = pts(payoff.probability);
  const [lo, hi] = [spot * (1 + range[0] / 100), spot * (1 + range[1] / 100)];
  const span = [vertices[0]![0], vertices.at(-1)![0], lo, hi, spot];
  const pad = (Math.max(...span) - Math.min(...span)) * 0.06;
  const [x0, x1] = [Math.min(...span) - pad, Math.max(...span) + pad];
  // Past its outer vertices an expiry payoff runs straight on: each end extends along its last segment.
  const edge = (a: readonly [number, number], b: readonly [number, number], x: number) => [x, a[1] + ((b[1] - a[1]) * (x - a[0])) / (b[0] - a[0] || 1)] as const;
  const line = vertices.length > 1 ? [edge(vertices[0]!, vertices[1]!, x0), ...vertices, edge(vertices.at(-2)!, vertices.at(-1)!, x1)] : vertices;
  const ys = [...line, ...current].map(([, y]) => y);
  const [yMin, yMax] = [Math.min(0, ...ys), Math.max(0, ...ys)];
  const px = (x: number) => L + ((x - x0) / (x1 - x0)) * (W - L - R);
  const py = (y: number) => T + (1 - (y - yMin) / (yMax - yMin || 1)) * (H - T - B);
  const pp = (p: number) => T + (1 - p) * (H - T - B);
  const path = (curve: readonly (readonly [number, number])[], y = py) => curve.map(([x, v]) => `${px(x).toFixed(1)},${y(v).toFixed(1)}`).join(" ");
  const zero = py(0);
  const band = (at: number, words: string) => (
    <g key={words}>
      <line className="fx-band-edge" x1={px(at)} x2={px(at)} y1={T} y2={H - B} />
      <rect className="fx-band-tag" x={px(at) - 18} y={H - B - 18} width={36} height={16} rx={3} />
      <text className="fx-band-word" x={px(at)} y={H - B - 6} textAnchor="middle">
        {words}
      </text>
    </g>
  );
  const sign = (p: number) => `${p > 0 ? "+" : p < 0 ? "−" : ""}${Math.abs(p)}%`;
  return (
    <svg className="fx-chart" viewBox={`0 0 ${W} ${H}`} width="100%" data-eid="options.finder.payoff" role="img" aria-label={`Payoff at expiration across ${price(x0)} to ${price(x1)}, the expected range ${sign(range[0])} to ${sign(range[1])} shaded`}>
      <defs>
        <clipPath id="fx-above">
          <rect x={0} y={0} width={W} height={zero} />
        </clipPath>
        <clipPath id="fx-below">
          <rect x={0} y={zero} width={W} height={H} />
        </clipPath>
      </defs>
      <rect className="fx-band" x={px(lo)} y={T} width={Math.max(0, px(hi) - px(lo))} height={H - T - B} />
      <line className="ox-zero" x1={L} x2={W - R} y1={zero} y2={zero} />
      <line className="ox-spot" x1={px(spot)} x2={px(spot)} y1={T} y2={H - B} />
      {probability.length > 0 && <polyline className="fx-prob" points={path(probability, pp)} />}
      {current.length > 0 && <polyline className="fx-now" points={path(current)} />}
      <polyline className="fx-gain" points={path(line)} clipPath="url(#fx-above)" />
      <polyline className="fx-loss" points={path(line)} clipPath="url(#fx-below)" />
      {band(lo, sign(range[0]))}
      {band(hi, sign(range[1]))}
      <text className="ox-ax" x={L - 8} y={py(yMax) + 4} textAnchor="end">
        {price(yMax)}
      </text>
      <text className="ox-ax" x={L - 8} y={zero + 4} textAnchor="end">
        0.00
      </text>
      {probability.length > 0 && (
        <>
          <text className="ox-ax" x={W - R + 8} y={pp(1) + 4}>
            100%
          </text>
          <text className="ox-ax" x={W - R + 8} y={pp(0) + 4}>
            0%
          </text>
        </>
      )}
      {ticks(x0, x1, 6).map((x) => (
        <text key={x} className="ox-ax" x={px(x)} y={H - 8} textAnchor="middle">
          {strikeText(x)}
        </text>
      ))}
    </svg>
  );
}

export default function FinderDetails({ underlying, found, c, onEdited }: { underlying: string; found: Found; c: Candidate; onEdited: () => void }) {
  const read = useNode<PayoffAnswer>(payoffPath(c.legs, new Set(), null, null, [], null));
  const answer = read.data ?? null;
  const rule = useBookAccount();
  const stage = useStage();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useScoped<string | null>(c, null);
  const spot = Number(found.spot);

  const rows = (title: string, items: [string, string][]) => <DetailRows ruled heading={title} items={items} />;

  // One contract stages as the chain stages it, a limit at its natural; more stage the spread at the kernel's net.
  const edit = async () => {
    if (rule === null || stage === null || busy) return;
    const live = stage === "live";
    const one = c.legs.length === 1 ? c.legs[0]! : null;
    const px = one ? Math.abs(Number(c.ask)).toFixed(2) : null;
    const body = one
      ? { symbol: one.instrument, price: px, spot: px, side: one.side.toLowerCase(), order_type: "limit", live }
      : { symbol: underlying, spot: found.spot, legs: c.legs, live };
    setBusy(true);
    setSaid(null);
    const answered = await verb(`trading/${rule.id}/draft/stage`, body);
    setBusy(false);
    if (answered.status === 200) onEdited();
    else setSaid(refusalLine(answered.status, answered.body));
  };

  // The payoff answer spells a leg's instrument in serde's enum form, the finder's legs as items.
  const legRows = answer?.legs.map((leg) => ({ ...leg, instrument: itemOf("option", spell(leg.instrument)) })) ?? c.legs.map((leg) => ({ ...leg, row: null, spread_pct: null }));
  const refused = read.error;
  return (
    <div className="fx-details" data-eid="options.finder.details" onClick={(event) => event.stopPropagation()}>
      <div className="ox-dhead">
        <span className="fx-dname">{c.name}</span>
        <Dte dte={c.days} />
        <span className="ox-dte grey">{chipDate(c.expiry)}</span>
      </div>
      {rows("Quick overview", [
        ["Underlying price", price(spot)],
        ["Theo price", signedPrice(c.theo)],
        ["Bid", signedPrice(c.bid)],
        ["Ask", signedPrice(c.ask)],
        ["Breakeven", c.breakevens.map((one) => price(Number(one))).join(", ") || "—"],
        ["Probability of profit", pct(n(c.win_rate))],
      ])}
      {rows("Risk analysis", [
        ["Exp payoff", dollars(Number(c.expected_payoff))],
        ["Max profit", c.max_profit === null ? "Unlimited" : dollars(Number(c.max_profit))],
        ["Max loss (90%)", loss(c.max_loss_90)],
        ["Max loss (99%)", loss(c.max_loss_99)],
        ["Reward/Risk", c.reward_risk === null ? "—" : price(Number(c.reward_risk))],
      ])}
      <div className="fx-group">
        <div className="ox-dtitle">Legs details</div>
        <div className="fx-legs" role="table">
          <div className="fx-lhead" role="row">
            {["Action", "Q", "Strike", "Bid", "Ask", "Spread"].map((name) => (
              <span key={name} role="columnheader">
                {name}
              </span>
            ))}
          </div>
          {legRows.map((leg) => {
            const o = optionOf(leg);
            return (
              <div key={occOf(leg)} className="fx-lrow" role="row" data-eid="options.finder.leg">
                <span role="cell" className={`fx-act ${leg.side === "Buy" ? "long" : "short"}`}>{leg.side === "Buy" ? "Long" : "Short"}</span>
                <span role="cell">{leg.ratio}</span>
                <span role="cell" className="fx-strike">{o ? `${strikeText(Number(o.strike))} ${o.right}` : occOf(leg)}</span>
                <span role="cell">{price(n(leg.row?.bid))}</span>
                <span role="cell">{price(n(leg.row?.ask))}</span>
                <span role="cell">{percent(n(leg.spread_pct))}</span>
              </div>
            );
          })}
        </div>
      </div>
      {refused ? (
        <p className="ox-said">{refused instanceof Refused ? refusalLine(refused.status, refused.body) : refused.message}</p>
      ) : answer?.payoff && answer.payoff.vertices.length > 0 ? (
        <Chart answer={answer} spot={spot} range={found.range} />
      ) : null}
      <Act
        variant="safe"
        className="ob-full"
        eid="options.finder.edit"
        disabled={stage === null || rule === null || busy}
        data-tip={stage === null ? STAGE_LOADING : rule === null ? "No account to stage on" : undefined}
        onClick={() => void edit()}
      >
        Edit strategy
      </Act>
      {said && <p className="ox-said">{said}</p>}
    </div>
  );
}
