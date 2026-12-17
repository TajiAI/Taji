// A path study's paths from entry, as the kernel summarised them: at or over the floor the 10th to 90th percentile
// shaded, the 25th to 75th darker and the median a line, never a mean; under it each case drawn singly (refs: ChartRow's
// analog fan). Drawn at a fixed 480-unit width that scales with the card.
import type { Paths } from "@taji/kit/state/study";
import { textOf } from "@taji/kit/state/item";

const MINUS = "−";
/** A return as a signed percent: `+1.2%`, `−3.4%`. */
export const pct = (v: number, digits = 1) => `${v > 0 ? "+" : v < 0 ? MINUS : ""}${Math.abs(v * 100).toFixed(digits)}%`;
/** `n` bars, the bar word singular or plural. */
export const bars = (n: number, bar: string) => `${n} ${bar}${n === 1 ? "" : "s"}`;
/** A bar's start as its UTC date, as the kernel's text form dates it: `Mar 4, 2024`. */
export const day = (utc: number) => new Intl.DateTimeFormat("en-US", { timeZone: "UTC", year: "numeric", month: "short", day: "numeric" }).format(utc * 1000);

/** Round values, about `count` of them, across `[lo, hi]`. */
export function ticks(lo: number, hi: number, count: number): number[] {
  const raw = (hi - lo) / count;
  const unit = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 5, 10].map((m) => m * unit).find((s) => s >= raw)!;
  const out: number[] = [];
  for (let i = Math.ceil(lo / step); i * step <= hi; i++) out.push(i * step);
  return out;
}

const W = 480;
const H = 200;
const LEFT = 48;
const RIGHT = 56;
const TOP = 10;
const BOTTOM = 24;
/** A value tag is drawn only this far from the one before it, in units. */
const TAG_GAP = 13;

export default function PathsFigure({ paths, bar }: { paths: Paths; bar: string }) {
  const [before = 0, after = 0] = paths.span;
  const quantiles = paths.quantiles;
  const today = paths.today;
  const values = [0, ...(quantiles ? quantiles.flatMap((at) => [at[0]!, at[4]!]) : paths.cases.flatMap((one) => one.returns)), ...(today ? [today.ret] : [])];
  const pad = (Math.max(...values) - Math.min(...values)) * 0.06 || 0.01;
  const [lo, hi] = [Math.min(...values) - pad, Math.max(...values) + pad];
  const x = (offset: number) => LEFT + ((offset + before) / Math.max(before + after, 1)) * (W - LEFT - RIGHT);
  const y = (v: number) => TOP + ((hi - v) / (hi - lo)) * (H - TOP - BOTTOM);
  const line = (at: (i: number) => number, from = 0, to = before + after) =>
    Array.from({ length: to - from + 1 }, (_, k) => `${x(from + k - before)},${y(at(from + k))}`).join(" ");
  const band = (low: number, high: number) => `${line((i) => quantiles![i]![low]!)} ${line((i) => quantiles![i]![high]!).split(" ").reverse().join(" ")}`;
  const end = quantiles?.[before + after];
  const tags: { v: number; label: string; className: string }[] = [];
  if (end) for (const [i, className] of [[2, "tag-median"], [4, "tag"], [0, "tag"]] as const) if (tags.every((tag) => Math.abs(y(tag.v) - y(end[i]!)) >= TAG_GAP)) tags.push({ v: end[i]!, label: pct(end[i]!), className });
  const caption = quantiles
    ? `${paths.n} periods from entry, ${bars(before, bar)} before to ${after} after: shaded the 10th to 90th percentile, darker the 25th to 75th, the line the median.`
    : `${paths.cases.length} cases in ${paths.n} periods, each drawn: under 30, no bands.`;
  const now =
    today &&
    `Today ${textOf(today.symbol)} is ${bars(today.offset, bar)} past its entry, ${pct(today.ret)} from it${today.percentile === null ? "" : `, at or above ${Math.round(today.percentile * 100)}% of the ${paths.n} periods there`}.`;

  return (
    <figure className="stock-fig" data-eid="stock.card.paths">
      <svg viewBox={`0 0 ${W} ${H}`} aria-hidden="true">
        {ticks(lo, hi, 6).map((t) => (
          <g key={t}>
            <line className={t === 0 ? "zero" : "grid"} x1={LEFT} x2={W - RIGHT} y1={y(t)} y2={y(t)} />
            <text x={LEFT - 6} y={y(t)} dy="0.35em" textAnchor="end">
              {pct(t, Math.abs((t * 100) % 1) > 1e-9 ? 1 : 0)}
            </text>
          </g>
        ))}
        <line className="entry" x1={x(0)} x2={x(0)} y1={TOP} y2={H - BOTTOM} />
        {quantiles ? (
          <>
            <polygon className="outer" points={band(0, 4)} />
            <polygon className="inner" points={band(1, 3)} />
            <polyline className="median" points={line((i) => quantiles[i]![2]!)} />
          </>
        ) : (
          paths.cases.map((one, k) => <polyline key={k} className="case" data-tip={`${textOf(one.symbol)} ${day(one.at)}: ${pct(one.returns.at(-1)!)}`} points={line((i) => one.returns[i]!)} />)
        )}
        {today && today.offset <= after && (
          <g className="today" data-eid="stock.card.today">
            <circle cx={x(today.offset)} cy={y(today.ret)} r={3.5} />
            <text x={x(today.offset) + 6} y={y(today.ret) - 6}>
              Today
            </text>
          </g>
        )}
        {tags.map((tag) => (
          <text key={tag.className + tag.v} className={tag.className} x={W - RIGHT + 6} y={y(tag.v)} dy="0.35em">
            {tag.label}
          </text>
        ))}
        {before > 0 && (
          <text x={x(-before)} y={H - 6} textAnchor="start">
            {`${MINUS}${before}`}
          </text>
        )}
        <text x={x(0)} y={H - 6} textAnchor="middle">
          entry
        </text>
        <text x={x(after)} y={H - 6} textAnchor="end">
          {`+${bars(after, bar)}`}
        </text>
      </svg>
      <figcaption>
        {caption}
        {now && ` ${now}`}
      </figcaption>
    </figure>
  );
}
