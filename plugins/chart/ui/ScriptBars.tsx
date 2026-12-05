// A script's bars panel (`drawings.bars`): one signed bar per category, a snapshot with no time axis, drawn opaque over its
// binding's whole strip, which `Pane.tsx` fits to the values (`panelFit`) and labels (`panelTick`). The strip's own legend row
// names it; nothing draws on the price region. Zero and above are solid, below zero hatched, and every value label carries
// its sign, so colour is never the only cue.
import { useId } from "react";
import { magnitude, unitText } from "@taji/plugin/layer";
import { byBinding, type Indicator, type ScriptBars as Bars } from "./marks";
import type { Strip } from "./draw";
import "./tables.css";

const COMPACT = new Set(["usd", "shares", "contracts", "count"]);
/** The narrowest slot that holds its own labels; narrower ones label every k-th. */
const LABEL_SLOT = 44;
/** The clear band at the strip's top (its 24px legend row and the tallest bar's value label) and foot (the two label lines and a negative bar's value label). */
const CLEAR_TOP = 40;
const CLEAR_FOOT = 46;

/** Each shown bars panel by binding, with its strip: eye open, on its interval, off the price region. */
export function panelsOf(indicators: Indicator[], strips: number[], hidden: ReadonlySet<string>): { id: string; k: number; bars: Bars }[] {
  return byBinding(indicators).flatMap(({ id, outputs }) => {
    const { indicator, n } = outputs[0]!;
    const bars = indicator.meta?.drawings?.bars;
    const k = strips[n]!;
    return bars && k >= 0 && !hidden.has(id) && indicator.meta!.show.interval !== false ? [{ id, k, bars }] : [];
  });
}

/** What the panel's numbers divide by, and its word: the K, M, B of its largest value for a counted unit. */
export function panelScale(b: Bars): { size: number; word: string } {
  if (!COMPACT.has(b.unit)) return { size: 1, word: "" };
  const { size, word } = magnitude(Math.max(0, ...shown(b).map(Math.abs)));
  return { size, word };
}

/** The legend's words after the strip's name: the caption, the scale's word, "estimate". */
export function panelCaption(b: Bars): string {
  return [b.caption, panelScale(b).word, b.estimate && "estimate"].filter(Boolean).join(", ");
}

/** The strip's value window: zero and every value, padded so the clear bands stay free at the top and the foot. */
export function panelFit(b: Bars, h: number): [number, number] {
  const values = shown(b);
  const lo = Math.min(0, ...values);
  let hi = Math.max(0, ...values);
  if (lo === hi) hi = 1;
  const perPx = (hi - lo) / Math.max(h - CLEAR_TOP - CLEAR_FOOT, 1);
  return [lo - perPx * CLEAR_FOOT, hi + perPx * CLEAR_TOP];
}

/** The strip's tick label: in the panel's scale to one place, else the unit's text. */
export function panelTick(b: Bars, price: (v: number) => string): (v: number) => string {
  const { size } = panelScale(b);
  return (v) => (size > 1 ? `${v < 0 ? "−" : ""}${(Math.abs(v) / size).toFixed(1)}` : unitText(v, b.unit, false, price).text);
}

const shown = (b: Bars) => b.categories.flatMap(({ value }) => (value !== null && Number.isFinite(value) ? [value] : []));

type Props = {
  indicators: Indicator[];
  /** Each indicator's strip, -1 over the price; `bands` are the strips' places in the plot, `ys` their scales and ticks. */
  strips: number[];
  bands: Strip[];
  ys: { sy: (v: number) => number; ticks: number[] }[];
  /** The plot's width. */
  w: number;
  /** The bindings the legend's eye hides. */
  hidden: ReadonlySet<string>;
  /** A price as the chart prints it. */
  price: (v: number) => string;
};

export default function ScriptBars({ indicators, strips, bands, ys, w, hidden, price }: Props) {
  return panelsOf(indicators, strips, hidden).map(({ id, k, bars }) => {
    const band = bands[k];
    const y = ys[k];
    return band && band.h > 0 && y ? <Panel key={id} id={id} bars={bars} band={band} y={y} w={w} price={price} /> : null;
  });
}

function Panel({ id, bars, band, y, w, price }: { id: string; bars: Bars; band: Strip; y: Props["ys"][number]; w: number; price: (v: number) => string }) {
  const hatch = useId();
  const at = (v: number) => y.sy(v) - band.top;
  const { size } = panelScale(bars);
  const valueText = (v: number) => (size > 1 ? `${v < 0 ? "−" : bars.signed ? "+" : ""}${(Math.abs(v) / size).toFixed(2)}` : unitText(v, bars.unit, bars.signed, price).text);
  const n = bars.categories.length;
  const slot = w / n;
  const every = slot < LABEL_SLOT ? Math.ceil(LABEL_SLOT / slot) : 1;
  const bw = Math.min(46, slot * 0.52);
  const zero = at(0);
  return (
    <div className="script-bars" data-eid="pane.bars" data-binding={id} style={{ top: band.top, height: band.h }}>
      <svg role="img" aria-label={panelCaption(bars)}>
        <defs>
          <pattern id={hatch} width={4} height={4} patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
            <line x1={0} y1={0} x2={0} y2={4} style={{ stroke: "var(--ground)", strokeWidth: 1.6 }} />
          </pattern>
        </defs>
        {y.ticks.map((v) => (v === 0 ? null : <line key={v} className="sb-grid" x1={0} x2={w} y1={at(v)} y2={at(v)} />))}
        <line className="sb-zero" x1={0} x2={w} y1={zero} y2={zero} />
        {bars.categories.map((c, i) => {
          const cx = slot * (i + 0.5);
          const labelled = i % every === 0;
          const v = c.value !== null && Number.isFinite(c.value) ? c.value : null;
          const [top, foot] = v === null ? [0, 0] : [at(Math.max(v, 0)), at(Math.min(v, 0))];
          const box = { x: cx - bw / 2, y: top, width: bw, height: Math.max(foot - top, 1.5) };
          return (
            <g key={i}>
              <title>{`${c.label}${c.sub ? ` ${c.sub}` : ""}: ${v === null ? "—" : valueText(v)}`}</title>
              {v !== null && <rect className="sb-bar" data-sign={v < 0 ? "negative" : "positive"} rx={1} {...box} />}
              {v !== null && v < 0 && <rect {...box} style={{ fill: `url(#${hatch})` }} />}
              {v !== null && labelled && (
                <text className="sb-value" x={cx} y={v >= 0 ? top - 5 : foot + 14}>
                  {valueText(v)}
                </text>
              )}
              {labelled && (
                <text className="sb-label" x={cx} y={band.h - 16}>
                  {c.label}
                </text>
              )}
              {labelled && c.sub && (
                <text className="sb-sub" x={cx} y={band.h - 3}>
                  {c.sub}
                </text>
              )}
            </g>
          );
        })}
      </svg>
    </div>
  );
}
