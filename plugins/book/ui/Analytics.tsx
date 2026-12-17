// The Analytics tab: the kernel's win rate, profit factor, expectancy and
// average R:R over a Performance chart of its cumulative P&L and drawdowns.
import { useLayoutEffect, useState, type ReactNode } from "react";
import { perfTicks } from "./history";
import type { AnalyticsNode } from "@taji/kit/book/trades";

const MINUS = "−";
const TWO = new Intl.NumberFormat("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
// A ratio prints as 0 where it is 0.0003: two places at most, trailing zeros dropped.
const RATIO = new Intl.NumberFormat("en-US", { maximumFractionDigits: 2 });
// A wire decimal is formatted as text, never through a float.
const fmt = (f: Intl.NumberFormat, x: number | string) => f.format(x as number | `${number}`).replace("-", MINUS);
// The scale writes its zero bare.
const tick = (t: number) => (Math.abs(t) < 1e-9 ? "0" : fmt(TWO, t));

const SCALE = 90;
const PAD = 12;

/** Each drawdown as the first and last point its bar spans: from its peak to the last point under it; one whose peak
 *  is not on the curve has no bar. */
export function spans(points: { at: number; pnl: number }[], drawdowns: AnalyticsNode["drawdowns"]): [number, number][] {
  let cursor = 0;
  return drawdowns.flatMap((d): [number, number][] => {
    let start = d.peak_at === null ? 0 : points.findIndex((p, i) => i >= cursor && p.at === d.peak_at);
    if (start < 0) return [];
    // Closes in the peak's second: the peak is the last of them before the fall.
    while (d.peak_at !== null && points[start + 1]?.at === d.peak_at && points[start + 1]!.pnl >= points[start]!.pnl) start++;
    const back = d.recovered_at === null ? -1 : points.findIndex((p, i) => i > start && p.at === d.recovered_at);
    const end = back < 0 ? points.length - 1 : back - 1;
    cursor = end + 1;
    return [[start, end]];
  });
}

function Chart({ curve, drawdowns, zone }: { curve: AnalyticsNode["curve"]; drawdowns: AnalyticsNode["drawdowns"]; zone: string }) {
  const [box, setBox] = useState<HTMLDivElement | null>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  useLayoutEffect(() => {
    if (!box) return;
    const observer = new ResizeObserver(([entry]) => setSize({ w: entry!.contentRect.width, h: entry!.contentRect.height }));
    observer.observe(box);
    return () => observer.disconnect();
  }, [box]);

  const points = curve.map((p) => ({ at: p.at, pnl: Number(p.pnl) }));
  const values = [0, ...points.map((p) => p.pnl)];
  // The P&L spans the plot inside PAD px each side; the scale labels what the whole plot shows.
  const plotH = size.h - 24;
  const [min, max] = [Math.min(...values), Math.max(...values)];
  const span = max - min || 1;
  const perPx = span / (plotH - 2 * PAD);
  const ticks = perfTicks(min - PAD * perPx, max + PAD * perPx, plotH);
  const plotW = size.w - SCALE;
  const x = (i: number) => PAD + ((plotW - 2 * PAD) * (i + 0.5)) / points.length;
  const y = (v: number) => PAD + (max - v) / perPx;
  const last = points.at(-1)!;
  const month = new Intl.DateTimeFormat("en-US", { timeZone: zone, month: "short" });
  const day = new Intl.DateTimeFormat("en-US", { timeZone: zone, day: "numeric" });
  const downs = spans(points, drawdowns);

  return (
    <div className="tp-perf-plot" ref={setBox}>
      {size.w > SCALE && (
        <svg width={size.w} height={size.h}>
          {ticks.map((t) => (
            <g key={t}>
              <line className="tp-perf-grid" x1={0} x2={plotW} y1={y(t)} y2={y(t)} />
              <text className="tp-perf-tick" x={plotW + 8} y={y(t)} dy="0.35em">
                {tick(t)}
              </text>
            </g>
          ))}
          {downs.map(([a, b]) => (
            <rect key={a} className="tp-perf-down" x={x(a)} width={x(b) - x(a)} y={plotH - PAD + 4} height={3} />
          ))}
          <polyline className="tp-perf-line" points={points.map((p, i) => `${x(i)},${y(p.pnl)}`).join(" ")} />
          {points.map((p, i) => (
            <circle key={i} className="tp-perf-dot" cx={x(i)} cy={y(p.pnl)} r={3.5} />
          ))}
          {points.map((p, i) => {
            const prev = points[i - 1];
            const newMonth = !prev || month.format(prev.at * 1000) !== month.format(p.at * 1000);
            if (prev && day.format(prev.at * 1000) === day.format(p.at * 1000) && !newMonth) return null;
            return (
              <text key={i} className="tp-perf-time" data-month={newMonth} x={x(i)} y={size.h - PAD} textAnchor="middle">
                {newMonth ? month.format(p.at * 1000) : day.format(p.at * 1000)}
              </text>
            );
          })}
          <rect className="tp-perf-tag" x={plotW + 2} y={y(last.pnl) - 9} width={fmt(TWO, curve.at(-1)!.pnl).length * 7 + 12} height={18} />
          <text className="tp-perf-tag-v" x={plotW + 8} y={y(last.pnl)} dy="0.35em">
            {fmt(TWO, curve.at(-1)!.pnl)}
          </text>
        </svg>
      )}
    </div>
  );
}

/** The four stats, "—" each with no closed trade, blank while unread. */
const LABELS = ["Profitable trades", "Profit factor", "Expectancy", "Average R:R"];

/** One account's analytics as the kernel states them; undefined while unread, null with no account to read. */
export default function Analytics({ figures, zone, name, account }: { figures: AnalyticsNode | null | undefined; zone: string; name?: ReactNode; account?: string }) {
  const a = figures && figures.trades > 0 ? figures : null;
  const ratio = (text: string | null) => (text === null ? "—" : fmt(RATIO, text));
  const values: ReactNode[] =
    figures === undefined
      ? LABELS.map(() => null)
      : a === null
      ? LABELS.map(() => "—")
      : [
          <>
            {a.win_rate === null ? "—" : `${fmt(TWO, a.win_rate)}%`} <span className="tp-stat-n">{`${a.wins}/${a.trades}`}</span>
          </>,
          ratio(a.profit_factor),
          a.expectancy === null ? (
            "—"
          ) : (
            <>
              {fmt(TWO, a.expectancy)}
              <small> USD</small>
            </>
          ),
          ratio(a.reward_risk),
        ];
  return (
    <div className="tp-ana" data-eid={account ? `trading.analytics.${account}` : "trading.analytics"}>
      {name && <div className="tp-perf-head">{name}</div>}
      <div className="tp-stats">
        {LABELS.map((label, i) => (
          <span key={label} className="tp-stat">
            <span className="tp-stat-lb">{label}</span>
            <span className="tp-stat-v">{values[i]}</span>
          </span>
        ))}
      </div>
      <div className="tp-perf-head">Performance</div>
      {figures === undefined ? null : a === null ? (
        <div className="tp-empty">Not enough data to show</div>
      ) : (
        <>
          <div className="tp-perf-legend">
            <span>Cumulative PnL</span>
            <span>Run-ups and drawdowns</span>
          </div>
          <Chart curve={a.curve} drawdowns={a.drawdowns} zone={zone} />
        </>
      )}
    </div>
  );
}
