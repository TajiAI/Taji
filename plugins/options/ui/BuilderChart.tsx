// The payoff chart: `options/payoff`'s curves over the underlying,
// a P&L axis on the left and the Greek's on the right. Expiration P&L solid, green above zero and red below over their
// fills; current P&L dotted in the accent; each what-if in its line style; the Greek dashed in
// orange; spot a dashed vertical; the breakevens grey dots. Zoom out, Zoom in and Reset chart view; the hover reads
// each curve, the underlying price and the probability below • above it.
import { Minus, Plus, RotateCcw } from "@taji/plugin/kit";
import { useLayoutEffect, useRef, useState, type PointerEvent } from "react";
import { at, greekName, whatIfName, type Greek, type Pair, type PayoffAnswer, type WhatIf } from "./legs";
import { greek as greekText, minus, money, price } from "./model";
import "./strategy.css";

const [LEFT, RIGHT, TOP, FOOT] = [60, 56, 12, 24];
const DASH: Record<WhatIf["style"], string | undefined> = { dot: "1 3", dash: "6 4", solid: undefined };

/** Four or five round steps across `lo..hi`. */
export function ticks(lo: number, hi: number, n = 4): number[] {
  const raw = (hi - lo) / n || 1;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].map((k) => k * mag).find((k) => k >= raw)!;
  const out = [];
  for (let v = Math.ceil(lo / step) * step; v <= hi + 1e-9; v += step) out.push(Math.round(v / step) * step);
  return out;
}
const num = (pairs: Pair[]) => pairs.map(([x, y]) => [Number(x), Number(y)] as [number, number]);
/** A Greek's decimals: gamma's figures sit in the thousandths (−0.0157 would read −0.02), the rest in hundredths. */
const GREEK_DECIMALS: Record<Greek, number> = { delta: 2, gamma: 4, theta: 2, vega: 2, rho: 2 };
/** A Greek's figure on the strip and the hover: a plain number, never dollars. */
export const greekFigure = (g: Greek, n: number) => greekText(n, GREEK_DECIMALS[g]);
/** The Greek axis's steps as plain numbers, as many decimals as a step needs. */
export const greekTick = (n: number) => minus(n.toLocaleString("en-US", { maximumFractionDigits: 6 }));

export default function BuilderChart({ answer, whatIfs, greek, height, compact = false, eid }: { answer: PayoffAnswer; whatIfs: WhatIf[]; greek: Greek | null; height: number; compact?: boolean; eid: string }) {
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(560);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const observer = new ResizeObserver(() => setWidth(el.clientWidth || 560));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  const [zoom, setZoom] = useState(1);
  const [hover, setHover] = useState<number | null>(null);

  const p = answer.payoff;
  const vertices = num(p.vertices);
  const current = num(p.current);
  const curveOf = (w: WhatIf) => p.what_ifs.find((one) => one.days === w.days && Number(one.iv_shift_pct) === w.iv);
  const ifs = whatIfs.filter((w) => w.on && curveOf(w)).map((w) => ({ w, curve: num(curveOf(w)!.curve) }));
  const greekCurve = greek && p.greek ? num(p.greek) : [];
  const spot = answer.spot === null ? null : Number(answer.spot);
  if (vertices.length < 2) return null;

  const [lo, hi] = [vertices[0]![0], vertices.at(-1)![0]];
  const centre = spot !== null && spot > lo && spot < hi ? spot : (lo + hi) / 2;
  const half = (hi - lo) / 2 / zoom;
  const x0 = Math.max(lo, Math.min(centre - half, hi - 2 * half));
  const x1 = x0 + 2 * half;
  const seen = (pts: [number, number][]) => pts.filter(([x]) => x >= x0 && x <= x1).map(([, y]) => y);
  const expAt = (x: number) => at(p.vertices, x) ?? 0;
  const ys = [0, expAt(x0), expAt(x1), ...vertices.filter(([x]) => x > x0 && x < x1).map(([, y]) => y), ...seen(current), ...ifs.flatMap((one) => seen(one.curve))];
  const [yLo, yHi] = [Math.min(...ys), Math.max(...ys)];
  const pad = (yHi - yLo || 1) * 0.08;
  const [y0, y1] = [yLo - pad, yHi + pad];
  const gs = seen(greekCurve);
  const [g0, g1] = gs.length ? [Math.min(...gs), Math.max(...gs)] : [0, 1];
  const gpad = (g1 - g0 || Math.abs(g1) || 1) * 0.08;

  const right = greekCurve.length ? RIGHT : 12;
  const plotW = Math.max(40, width - LEFT - right);
  const plotH = height - TOP - FOOT;
  const px = (x: number) => LEFT + ((x - x0) / (x1 - x0)) * plotW;
  const py = (y: number) => TOP + (1 - (y - y0) / (y1 - y0)) * plotH;
  const pg = (g: number) => TOP + (1 - (g - (g0 - gpad)) / (g1 + gpad - (g0 - gpad))) * plotH;
  const line = (pts: [number, number][], y = py) => pts.map(([x, v]) => `${px(x).toFixed(1)},${y(v).toFixed(1)}`).join(" ");
  const expiry: [number, number][] = [[x0, expAt(x0)], ...vertices.filter(([x]) => x > x0 && x < x1), [x1, expAt(x1)]];
  const fill = `${px(x0)},${py(0)} ${line(expiry)} ${px(x1)},${py(0)}`;
  const zero = py(0);
  const clip = `${eid}-clip`;

  const move = (event: PointerEvent<SVGSVGElement>) => {
    const rect = event.currentTarget.getBoundingClientRect();
    const x = x0 + ((event.clientX - rect.left - LEFT) / plotW) * (x1 - x0);
    setHover(x >= x0 && x <= x1 ? x : null);
  };
  const [below, above] = hover === null ? [null, null] : [at(p.probability, hover), at(p.probability_above, hover)];
  const tip = hover !== null && (
    <div className="ox-tip ob-tip" data-eid={`${eid}.tip`} style={{ left: Math.min(px(hover) + 12, width - 190), top: TOP + 8 }}>
      <div className="ox-tip-row">
        <i className="cur" />
        <span>Current P&L</span>
        <b>{at(p.current, hover) === null ? "—" : money(at(p.current, hover)!)}</b>
        <small>USD</small>
      </div>
      <div className="ox-tip-row">
        <i className="exp" />
        <span>Expiration P&L</span>
        <b>{money(expAt(hover))}</b>
        <small>USD</small>
      </div>
      {ifs.map(({ w }) => (
        <div key={w.id} className="ox-tip-row">
          <i className="if" />
          <span>{whatIfName(w)}</span>
          <b>{money(at(curveOf(w)!.curve, hover) ?? 0)}</b>
          <small>USD</small>
        </div>
      ))}
      {greek && greekCurve.length > 0 && (
        <div className="ox-tip-row">
          <i className="greek" />
          <span>{greekName(greek)}</span>
          <b>{greekFigure(greek, at(p.greek!, hover) ?? 0)}</b>
        </div>
      )}
      <div className="ob-tip-mid">
        <b>{price(hover)}</b> <small>USD</small>
        <div className="ob-tip-cap">Underlying price</div>
      </div>
      <div className="ob-tip-prob">
        <span>←</span>
        <b>{below === null ? "—" : `${(below * 100).toFixed(1)}%`}</b>
        <span>•</span>
        <b>{above === null ? "—" : `${(above * 100).toFixed(1)}%`}</b>
        <span>→</span>
        <div className="ob-tip-cap">Probability</div>
      </div>
    </div>
  );

  return (
    <div className="ob-chart" ref={box} data-eid={eid} style={{ height }}>
      <svg width={width} height={height} role="img" aria-label="Payoff chart" onPointerMove={move} onPointerLeave={() => setHover(null)}>
        <defs>
          <clipPath id={`${clip}-up`}>
            <rect x={LEFT} y={TOP} width={plotW} height={Math.max(0, zero - TOP)} />
          </clipPath>
          <clipPath id={`${clip}-down`}>
            <rect x={LEFT} y={zero} width={plotW} height={Math.max(0, TOP + plotH - zero)} />
          </clipPath>
          <clipPath id={`${clip}-plot`}>
            <rect x={LEFT} y={TOP} width={plotW} height={plotH} />
          </clipPath>
        </defs>
        {ticks(y0, y1).map((v) => (
          <g key={`y${v}`}>
            <line className="ob-grid" x1={LEFT} x2={LEFT + plotW} y1={py(v)} y2={py(v)} />
            <text className="ob-ax" x={LEFT - 8} y={py(v) + 4} textAnchor="end">
              {money(v)}
            </text>
          </g>
        ))}
        {ticks(x0, x1, compact ? 2 : 6).map((v) => (
          <g key={`x${v}`}>
            <line className="ob-grid" x1={px(v)} x2={px(v)} y1={TOP} y2={TOP + plotH} />
            <text className="ob-ax" x={px(v)} y={height - 6} textAnchor="middle">
              {v.toLocaleString("en-US", { maximumFractionDigits: 2 })}
            </text>
          </g>
        ))}
        {greekCurve.length > 0 &&
          ticks(g0 - gpad, g1 + gpad).map((v) => (
            <text key={`g${v}`} className="ob-ax" x={LEFT + plotW + 8} y={pg(v) + 4}>
              {greekTick(v)}
            </text>
          ))}
        <g clipPath={`url(#${clip}-plot)`}>
          <polygon className="ob-gain" points={fill} clipPath={`url(#${clip}-up)`} />
          <polygon className="ob-loss" points={fill} clipPath={`url(#${clip}-down)`} />
          <line className="ob-zero" x1={LEFT} x2={LEFT + plotW} y1={zero} y2={zero} />
          {spot !== null && spot >= x0 && spot <= x1 && <line className="ob-spot" data-eid={`${eid}.spot`} x1={px(spot)} x2={px(spot)} y1={TOP} y2={TOP + plotH} />}
          {ifs.map(({ w, curve }) => (
            <polyline key={w.id} className="ob-if" points={line(curve)} strokeDasharray={DASH[w.style]} data-eid={`${eid}.whatif`} />
          ))}
          <polyline className="ob-exp up" points={line(expiry)} clipPath={`url(#${clip}-up)`} />
          <polyline className="ob-exp down" points={line(expiry)} clipPath={`url(#${clip}-down)`} />
          {current.length > 0 && <polyline className="ob-cur" points={line(current)} data-eid={`${eid}.current`} />}
          {greekCurve.length > 0 && <polyline className="ob-greek" points={line(greekCurve, pg)} data-eid={`${eid}.greek`} />}
          {p.breakevens.map(Number).map((b) => (
            <circle key={b} className="ob-be" cx={px(b)} cy={zero} r={4} />
          ))}
          {hover !== null && <line className="ob-cross" x1={px(hover)} x2={px(hover)} y1={TOP} y2={TOP + plotH} />}
        </g>
      </svg>
      {!compact && (
        <div className="ob-zoom">
          <button type="button" className="ox-icon" aria-label="Zoom out" data-tip="Zoom out" data-eid={`${eid}.zoom-out`} disabled={zoom <= 1} onClick={() => setZoom((z) => Math.max(1, z / 1.5))}>
            <Minus size={16} strokeWidth={1.75} />
          </button>
          <button type="button" className="ox-icon" aria-label="Zoom in" data-tip="Zoom in" data-eid={`${eid}.zoom-in`} onClick={() => setZoom((z) => Math.min(20, z * 1.5))}>
            <Plus size={16} strokeWidth={1.75} />
          </button>
          <button type="button" className="ox-icon" aria-label="Reset chart view" data-tip="Reset chart view" data-eid={`${eid}.reset`} disabled={zoom === 1} onClick={() => setZoom(1)}>
            <RotateCcw size={16} strokeWidth={1.75} />
          </button>
        </div>
      )}
      {tip}
    </div>
  );
}
