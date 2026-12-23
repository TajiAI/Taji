// A study's moves in bins of its unit (price, or a path's end returns in percent) beside the base, as the kernel bins them: each bin's periods a bar, the base's
// share of the same n a dashed outline, the entry and the median marked, each tail counted from the bins it holds, the base's bars past either edge counted in
// the key. Every figure carries its unit. Drawn at a fixed 480-unit width that scales with the card.
import type { Distribution, Edge, Spec, Tally } from "@taji/kit/state/study";
import { axisTicks } from "@taji/plugin/kit";

/** A tally's 95% interval as the kernel serves it, in percent; empty where it has none. */
export const between = (t: Tally) => (t.interval ? `${Math.round(100 * t.interval[0]!)}–${Math.round(100 * t.interval[1]!)}%` : "");

/** `41 of 64 (52–75%)`. */
export const counted = (t: Tally) => `${t.hits} of ${t.n}${t.interval ? ` (${between(t)})` : ""}`;

const MINUS = "−";
/** A move in price units: `+10`, `−62.5`, `+1,234.25`. */
export const signed = (v: number) => {
  const r = Math.round(v * 100) / 100;
  return `${r > 0 ? "+" : r < 0 ? MINUS : ""}${Math.abs(r).toLocaleString("en-US", { maximumFractionDigits: 2 })}`;
};

/** The base's name: a touch study's base is the same span from each session open. */
export function baseWord(hit: Spec["hit"]): string {
  return typeof hit === "object" && hit !== null && "touches" in hit ? "Each session open" : "Base";
}

/** Each tail as whole bins: the bin edge nearest the 25th (75th) percentile, a tie away from the median, and the periods past it. */
export function tails(d: Distribution) {
  const clamp = (i: number) => Math.min(Math.max(i, 0), d.counts.length);
  const lo = clamp(Math.ceil((d.quantiles[1]! - d.from) / d.width - 0.5));
  const hi = clamp(Math.floor((d.quantiles[3]! - d.from) / d.width + 0.5));
  const sum = (counts: number[]) => counts.reduce((a, b) => a + b, 0);
  return {
    below: { edge: d.from + lo * d.width, count: sum(d.counts.slice(0, lo)) },
    above: { edge: d.from + hi * d.width, count: sum(d.counts.slice(hi)) },
  };
}

/** A signed dollar figure, whole dollars: `+$497`, `−$1,204`. */
export const usd = (v: number) => {
  const r = Math.round(v);
  return `${r > 0 ? "+" : r < 0 ? MINUS : ""}$${Math.abs(r).toLocaleString("en-US")}`;
};
/** The class that colours a figure by its sign. */
export const sign = (v: number) => (v > 0 ? "edge-up" : v < 0 ? "edge-down" : "");

const W = 480;
const H = 186;
const SIDE = 8;
/** Room for three label rows over the bars: the tails, the median, the entry; a label down among the bars is hidden by them. */
const TOP = 56;
const BOTTOM = 22;

export default function DistributionFigure({ distribution, all, base, edge }: { distribution: Distribution; all: Tally; base: string; edge?: Edge | null }) {
  const { from, width, counts, quantiles } = distribution;
  const percent = distribution.unit === "percent";
  const at = (v: number) => `${signed(v)}${percent ? "%" : " pts"}`;
  const end = from + counts.length * width;
  const x = (v: number) => SIDE + ((v - from) / (end - from)) * (W - 2 * SIDE);
  const most = Math.max(...counts, ...distribution.base, 1);
  const y = (count: number) => H - BOTTOM - (count / most) * (H - TOP - BOTTOM);
  const median = quantiles[2]!;
  const { below, above } = tails(distribution);
  const beyond = [distribution.below > 0 && `${distribution.below} below`, distribution.above > 0 && `${distribution.above} above`].filter(Boolean).join(" and ");
  // Over several symbols the kernel bins no base.
  const based = distribution.base.length > 0;
  const outline = distribution.base.map((count, i) => `${i === 0 ? "M" : "L"}${x(from + i * width)},${y(count)}H${x(from + (i + 1) * width)}`).join("") + `V${y(0)}H${x(from)}Z`;
  const of = (count: number) => `${count} of ${all.n}`;
  const lo = (i: number) => from + (i + 1) * width <= 0;

  return (
    <figure className="stock-fig" data-eid="stock.card.distribution">
      {edge && (
        <dl className="dist-edge">
          <div>
            <dt>Win rate</dt>
            <dd>{`${Math.round((100 * edge.wins) / all.n)}%`}</dd>
            <dd>
              <small>{of(edge.wins)}</small>
            </dd>
          </div>
          <div>
            <dt>{`EV, ${edge.side}`}</dt>
            <dd className={sign(percent ? edge.ret : edge.points)}>{percent ? at(edge.ret * 100) : edge.usd === null ? `${signed(edge.points)} pts` : usd(edge.usd)}</dd>
            <dd>
              <small>{percent || edge.usd === null ? "before costs" : `a contract · ${signed(edge.points)} pts, before costs`}</small>
            </dd>
            {edge.net && (
              <>
                <dd className={`dist-net ${sign(percent ? edge.net.ret : (edge.net.points ?? edge.net.ret))}`}>
                  {percent ? at(edge.net.ret * 100) : edge.net.points == null ? `${signed(edge.net.ret * 100)}%` : edge.net.usd === null ? `${signed(edge.net.points)} pts` : usd(edge.net.usd)}
                </dd>
                <dd>
                  <small>{`net of the quoted spread · ${edge.net.n} of ${all.n} periods`}</small>
                </dd>
              </>
            )}
          </div>
        </dl>
      )}
      <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`${all.n} ${percent ? `end returns in ${width}% bins` : `moves in bins of ${width.toLocaleString("en-US")} pts`}; median ${at(median)}`}>
        <line className="grid" x1={SIDE} x2={W - SIDE} y1={y(0)} y2={y(0)} />
        {counts.map((count, i) => (
          <rect
            key={i}
            className={`dist-bar ${lo(i) ? "dist-lo" : "dist-hi"}`}
            x={x(from + i * width) + 0.5}
            width={Math.max(x(from + width) - x(from) - 1, 0.5)}
            y={y(count)}
            height={y(0) - y(count)}
          />
        ))}
        {based && <path className="dist-base" d={outline} />}
        {from <= 0 && 0 <= end && (
          <g className="dist-entry">
            <line x1={x(0)} x2={x(0)} y1={TOP - 6} y2={y(0)} />
            <text x={x(0)} y={TOP - 10} textAnchor="middle">
              entry
            </text>
          </g>
        )}
        <g className="dist-median">
          <line x1={x(median)} x2={x(median)} y1={TOP - 22} y2={y(0)} />
          <text x={x(median)} y={TOP - 26} textAnchor="middle">{`median ${at(median)}`}</text>
        </g>
        <g className="dist-tail">
          <line x1={x(below.edge)} x2={x(below.edge)} y1={y(0)} y2={y(0) + 6} />
          <line x1={x(above.edge)} x2={x(above.edge)} y1={y(0)} y2={y(0) + 6} />
          <text x={SIDE} y={12}>{`under ${at(below.edge)}: ${of(below.count)}`}</text>
          <text x={W - SIDE} y={12} textAnchor="end">{`${at(above.edge)} or higher: ${of(above.count)}`}</text>
        </g>
        {axisTicks(from, end, 6).map((tick) => (
          <text key={tick} x={x(tick)} y={H - 4} textAnchor="middle">
            {at(tick)}
          </text>
        ))}
      </svg>
      <p className="dist-key">
        {counts.some((_, i) => lo(i)) && <span className="dist-key-lo">below entry</span>}
        {counts.some((_, i) => !lo(i)) && <span className="dist-key-hi">at or above entry</span>}
        {based && <span className="dist-key-base">{`${base.toLowerCase()}${beyond && `, ${beyond} the bins`}`}</span>}
      </p>
      <p className="dist-stats">{[`Hit ${counted(all)}`, all.test && `${base} ${of(all.test.base_hits)}`, `Median ${at(median)}`].filter(Boolean).join(" · ")}</p>
    </figure>
  );
}
