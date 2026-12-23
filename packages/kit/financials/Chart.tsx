// The Financials' charts: bars per period (grouped or stacked) on a right axis, a line on a left axis,
// and a waterfall. Divs over a percent grid, so no measuring.
import { ChevronLeft, ChevronRight } from "lucide-react";
import { useState } from "react";
import IconAct from "../ui/IconAct";

/** `share`: an amount a share, a dividend's, whose third decimal and on are said. */
export type Unit = "money" | "count" | "ratio" | "pct" | "price" | "share";

const MINUS = "−";
const THIN = " ";
const SHARE = new Intl.NumberFormat("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 6 });

/** A figure: `100.00${THIN}B`, a unicode minus, `—` for none. */
export function figure(n: number | null, unit: Unit = "money"): string {
  if (n === null) return "—";
  const sign = n < 0 ? MINUS : "";
  const a = Math.abs(n);
  if (unit === "pct") return `${sign}${a.toFixed(2)}%`;
  if (unit === "share") return `${sign}${SHARE.format(a)}`;
  if (unit === "ratio" || unit === "price") return `${sign}${a.toFixed(2)}`;
  const [scale, word] = ([[1e12, "T"], [1e9, "B"], [1e6, "M"], [1e3, "K"]] as const).find(([at]) => a >= at) ?? [1, ""];
  if (!word) return `${sign}${unit === "count" ? Math.round(a) : a.toFixed(2)}`;
  return `${sign}${(a / scale).toFixed(unit === "count" && a < 1e6 ? 0 : 2)}${THIN}${word}`;
}

/** `signed` bars take the up colour at or over zero and the down colour under it, `color` aside. */
export type Series = { name: string; color: number; values: (number | null)[]; unit?: Unit; line?: true; signed?: true };

export const hue = (color: number) => `var(--fin-${color})`;

/** A nice step and the bounds it rounds `lo`..`hi` out to, about four steps apart, always holding zero. */
export function scale(lo: number, hi: number): { lo: number; hi: number; step: number } {
  [lo, hi] = [Math.min(0, lo), Math.max(0, hi)];
  if (hi === lo) hi = lo + 1;
  const raw = (hi - lo) / 4;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = ([1, 2, 2.5, 5, 10].find((m) => m * mag >= raw) ?? 10) * mag;
  return { lo: Math.floor(lo / step) * step, hi: Math.ceil(hi / step) * step, step };
}

const ticks = ({ lo, hi, step }: ReturnType<typeof scale>) => Array.from({ length: Math.round((hi - lo) / step) + 1 }, (_, i) => hi - i * step);

const H = 140;

function Axis({ s, unit, side }: { s: ReturnType<typeof scale>; unit: Unit; side: "l" | "r" }) {
  return (
    <div className={`fc-axis fc-axis-${side}`} aria-hidden="true">
      {ticks(s).map((v) => (
        <span key={v} style={{ top: ((s.hi - v) / (s.hi - s.lo)) * H }}>
          {unit === "pct" ? `${v.toFixed(1)}%` : figure(v, unit)}
        </span>
      ))}
    </div>
  );
}

export function Legend({ series }: { series: { name: string; color: number; signed?: true }[] }) {
  return (
    <div className="fc-legend">
      {series.map((one) => (
        <span key={one.name}>
          <i style={{ background: one.signed ? "linear-gradient(90deg, var(--up) 50%, var(--down) 50%)" : hue(one.color) }} />
          {one.name}
        </span>
      ))}
    </div>
  );
}

/** `Reported: Q2 '26 1.20, Q3 '26 —`: a series said to a reader that sees no bar. */
const seriesSaid = (name: string, periods: string[], values: (number | null)[], unit?: Unit) => `${name}: ${periods.map((period, i) => `${period} ${figure(values[i] ?? null, unit)}`).join(", ")}.`;

/** Bars (and lines) over `periods`, the last `shown` at a time, the arrows paging back through the rest. */
export function Chart({ periods, series, stacked, shown = 7, eid }: { periods: string[]; series: Series[]; stacked?: boolean; shown?: number; eid?: string }) {
  const [back, setBack] = useState(0);
  if (!periods.length || !series.length) return null;
  const end = periods.length - back;
  const from = Math.max(0, end - shown);
  const at = periods.slice(from, end);
  const n = at.length;
  const bars = series.filter((one) => !one.line);
  const lines = series.filter((one) => one.line);
  const cut = (one: Series) => one.values.slice(from, end);
  const vals = (list: Series[]) => list.flatMap((one) => cut(one).filter((v): v is number => v !== null));
  const sums = at.map((_, i) => bars.reduce((s, one) => s + Math.max(0, cut(one)[i] ?? 0), 0));
  const barScale = scale(Math.min(0, ...vals(bars)), Math.max(0, ...(stacked ? sums : vals(bars))));
  const lineScale = lines.length ? scale(Math.min(...vals(lines)), Math.max(...vals(lines))) : null;
  const y = (s: ReturnType<typeof scale>, v: number) => ((s.hi - v) / (s.hi - s.lo)) * H;
  const slot = 100 / n;
  const width = stacked ? slot * 0.55 : (slot * 0.7) / Math.max(1, bars.length);
  return (
    // A narrow pane draws every other label longer than a year's.
    <div className="fc" data-long={at.some((period) => period.length > 4) || undefined} data-eid={eid}>
      <div className="fc-row">
        <IconAct className="fc-page" label="Earlier periods" eid="financials.chart.earlier" icon={ChevronLeft} disabled={from === 0} onClick={() => setBack(back + 1)} />
        {lineScale && bars.length > 0 && <Axis s={lineScale} unit={lines[0]!.unit ?? "ratio"} side="l" />}
        <div className="fc-plot" role="img" aria-label={series.map((one) => seriesSaid(one.name, at, cut(one), one.unit)).join(" ")} style={{ height: H + 20 }}>
          {ticks(barScale).map((v) => (
            <i key={v} className="fc-grid" style={{ top: y(barScale, v) }} data-zero={v === 0 || undefined} />
          ))}
          {at.map((period, i) => {
            let stack = 0;
            return (
              // Two of its days or quarters may read alike.
              <div key={from + i}>
                {bars.map((one, k) => {
                  const v = cut(one)[i];
                  if (v === null || v === undefined) return null;
                  const [top, bottom] = stacked ? [stack + v, ((stack += v), stack - v)] : [Math.max(0, v), Math.min(0, v)];
                  const left = stacked ? i * slot + (slot - width) / 2 : i * slot + slot * 0.15 + k * width;
                  return (
                    <i
                      key={one.name}
                      className="fc-bar"
                      data-tip={`${one.name} ${figure(v, one.unit)}`}
                      style={{ left: `${left}%`, width: `calc(${width}% - ${stacked ? 0 : 2}px)`, top: y(barScale, top), height: Math.max(1, y(barScale, bottom) - y(barScale, top)), background: one.signed ? (v < 0 ? "var(--down)" : "var(--up)") : hue(one.color) }}
                    />
                  );
                })}
                <span className="fc-x" style={{ left: `${i * slot}%`, width: `${slot}%` }}>
                  {period}
                </span>
              </div>
            );
          })}
          {lineScale && (
            <svg className="fc-lines" viewBox={`0 0 100 ${H}`} preserveAspectRatio="none" style={{ height: H }} aria-hidden="true">
              {lines.map((one) => (
                <polyline
                  key={one.name}
                  fill="none"
                  stroke={hue(one.color)}
                  vectorEffect="non-scaling-stroke"
                  points={cut(one)
                    .flatMap((v, i) => (v === null ? [] : [`${(i + 0.5) * slot},${y(lineScale, v)}`]))
                    .join(" ")}
                />
              ))}
            </svg>
          )}
          {lineScale &&
            lines.flatMap((one) =>
              cut(one).flatMap((v, i) => (v === null ? [] : [<i key={`${one.name}${i}`} className="fc-dot" style={{ left: `${(i + 0.5) * slot}%`, top: y(lineScale, v), background: hue(one.color) }} />])),
            )}
        </div>
        <Axis s={bars.length ? barScale : lineScale!} unit={(bars[0] ?? lines[0])?.unit ?? "money"} side="r" />
        <IconAct className="fc-page" label="Later periods" eid="financials.chart.later" icon={ChevronRight} disabled={back === 0} onClick={() => setBack(back - 1)} />
      </div>
      <Legend series={series} />
    </div>
  );
}

/** Revenue stepped down to net income: each step a floating bar from where the last left off; `total` steps stand on zero. */
export function Waterfall({ steps }: { steps: { name: string; value: number; total?: true }[] }) {
  if (!steps.length) return null;
  let run = 0;
  const spans = steps.map((one) => {
    const [from, to] = one.total ? [0, one.value] : [run, run + one.value];
    run = one.total ? one.value : to;
    return { ...one, lo: Math.min(from, to), hi: Math.max(from, to) };
  });
  const s = scale(Math.min(...spans.map((one) => one.lo)), Math.max(...spans.map((one) => one.hi)));
  const y = (v: number) => ((s.hi - v) / (s.hi - s.lo)) * H;
  const slot = 100 / steps.length;
  return (
    <div className="fc" data-eid="financials.waterfall">
      <div className="fc-row">
        <div className="fc-plot" role="img" aria-label={`${steps.map((one) => `${one.name} ${figure(one.value)}`).join(", ")}.`} style={{ height: H + 34 }}>
          {ticks(s).map((v) => (
            <i key={v} className="fc-grid" style={{ top: y(v) }} />
          ))}
          {spans.map((one, i) => (
            <div key={one.name}>
              <i
                className="fc-bar"
                data-tip={`${one.name} ${figure(one.value)}`}
                style={{ left: `${i * slot + slot * 0.15}%`, width: `${slot * 0.7}%`, top: y(one.hi), height: Math.max(1, y(one.lo) - y(one.hi)), background: one.total ? hue(i === 0 ? 1 : 0) : one.value < 0 ? "var(--down)" : "var(--up)" }}
              />
              <span className="fc-x fc-x-wrap" style={{ left: `${i * slot}%`, width: `${slot}%` }}>
                {one.name}
              </span>
            </div>
          ))}
        </div>
        <Axis s={s} unit="money" side="r" />
      </div>
    </div>
  );
}
