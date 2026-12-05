// The details' Seasonals: each of the last three years' daily closes as its
// change since the year's first close, over one Jan..Dec span, no price axis; the current year thick with an end dot.
// The years are the kernel's `GET /read/seasonals`; where its bars read is refused, the empty state.
import { useLayoutEffect, useRef, useState } from "react";
import { symbolsWord } from "@taji/kit/state/item";
import { Refused, Unserved, useNode } from "@taji/plugin";
import { hue, Legend } from "@taji/kit/financials/Chart";
import { Section } from "./Sections";

const DAY = 86_400;
/** The plot and its time axis, 142 + 28. */
const [PLOT, AXIS] = [142, 28];
/** The month labels: at the 230 pane, and at 316. */
const NARROW = [0, 6];
const WIDE = [0, 4, 8];
/** Dashed time lines a quarter apart, mid-month, between the labels. */
const GRID = [1, 4, 7, 10];
const MONTH = new Intl.DateTimeFormat("en-US", { month: "short", timeZone: "UTC" });

export type Year = { year: number; points: [x: number, pct: number][]; current?: true };

/** `GET /read/seasonals`: newest year first, `pct` percent as decimal text. */
export type SeasonalsBody = { symbol: string; years: { year: number; current: boolean; points: [x: number, pct: string][] }[] };

export const seasonalsPath = (item: string) => `seasonals?${symbolsWord(item)}`;

const at = (month: number) => (Date.UTC(2023, month, 1) - Date.UTC(2023, 0, 1)) / (365 * DAY * 1000);

/** An element's width, kept as it resizes. */
export function useWidth() {
  const ref = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current!;
    const seen = new ResizeObserver(() => setWidth(el.clientWidth));
    seen.observe(el);
    return () => seen.disconnect();
  }, []);
  return [ref, width] as const;
}

export function Plot({ years }: { years: Year[] }) {
  const [ref, width] = useWidth();
  const values = years.flatMap((one) => one.points.map(([, v]) => v));
  const [lo, hi] = [Math.min(0, ...values), Math.max(0, ...values)];
  const pad = (hi - lo) * 0.08 || 1;
  const y = (v: number) => ((hi + pad - v) / (hi - lo + 2 * pad)) * PLOT;
  const months = width >= 260 ? WIDE : NARROW;
  const current = years.find((one) => one.current);
  const last = current?.points.at(-1);
  return (
    <div className="sz" ref={ref} data-eid="details.seasonals.chart">
      <svg
        className="sz-plot"
        viewBox={`0 0 100 ${PLOT}`}
        preserveAspectRatio="none"
        style={{ height: PLOT }}
        role="img"
        aria-label={`Change since each year's first close: ${years.map((one) => one.year).join(", ")}${current && last ? `; ${current.year} so far ${last[1].toFixed(2)}%` : ""}`}
      >
        {GRID.map((m) => (
          <line key={m} className="sz-grid" x1={(at(m) + 14 / 365) * 100} x2={(at(m) + 14 / 365) * 100} y1={0} y2={PLOT} vectorEffect="non-scaling-stroke" />
        ))}
        <line className="sz-zero" x1={0} x2={100} y1={y(0)} y2={y(0)} vectorEffect="non-scaling-stroke" />
        {[...years].reverse().map((one) => (
          <polyline key={one.year} fill="none" stroke={hue(years.indexOf(one))} strokeWidth={one === current ? 3 : 1.5} strokeLinejoin="round" vectorEffect="non-scaling-stroke" points={one.points.map(([x, v]) => `${x * 100},${y(v)}`).join(" ")} />
        ))}
      </svg>
      {current && last && <i className="sz-dot" style={{ left: `${last[0] * 100}%`, top: y(last[1]), background: hue(years.indexOf(current)) }} />}
      {years.map((one) => {
        const end = one.points.at(-1);
        return end && <i key={one.year} className="sz-end" data-year={one.year} style={{ left: `${end[0] * 100}%`, top: y(end[1]) }}>{one.year}</i>;
      })}
      <div className="sz-axis" style={{ height: AXIS }}>
        {months.map((m) => (
          <span key={m} style={{ left: `${at(m) * 100}%` }} data-first={m === 0 || undefined}>
            {MONTH.format(Date.UTC(2023, m, 1))}
          </span>
        ))}
      </div>
    </div>
  );
}

export type View = { kind: "served"; years: Year[] } | { kind: "refused"; error: Refused } | { kind: "empty" | "error"; line: string };

/** What the read draws: the kernel's years; the empty state where the read is refused (no provider serves the bars); a
 *  line where it answered none or failed; `null` while pending. */
export function seasonalsView(read: { data: SeasonalsBody | undefined; error: Error | null }): View | null {
  if (read.error instanceof Refused) return { kind: "refused", error: read.error };
  if (read.error) return { kind: "error", line: read.error.message };
  if (!read.data) return null;
  const years = read.data.years.map((one): Year => {
    const points = one.points.map(([x, pct]) => [x, Number(pct)] as [number, number]);
    return one.current ? { year: one.year, points, current: true } : { year: one.year, points };
  });
  return years.length ? { kind: "served", years } : { kind: "empty", line: "No daily bars" };
}

/** The equity `item`'s Seasonals; nothing while the read is pending. */
export default function Seasonals({ item }: { item: string }) {
  const read = useNode<SeasonalsBody>(seasonalsPath(item));
  const view = seasonalsView(read);
  if (!view) return null;
  return (
    <Section title="Seasonals" eid="details.seasonals" more={{ label: "More seasonals", item }}>
      {view.kind === "refused" ? (
        <Unserved label="Seasonals" error={view.error} />
      ) : "years" in view ? (
        <>
          <Plot years={view.years} />
          <Legend series={view.years.map((one, i) => ({ name: String(one.year), color: i }))} />
        </>
      ) : (
        <p className="dx-said" data-eid="details.seasonals.said">
          {view.line}
        </p>
      )}
    </Section>
  );
}
