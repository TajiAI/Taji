// The pane's Volatility mode: one scrolling page of two charts off `read/options/surface`.
// Volatility curves: the out-of-the-money IV by strike of each picked expiry (default the kernel's nearest 30 days),
// a colour per curve, spot dashed, a hover at a strike. ATM IV term structure: the kernel's tenors 1W to 1Y, a line over
// its gradient, a tenor the kernel cannot interpolate (`iv: null`) a gap. Drawn in SVG as the builder's payoff is.
import { useLayoutEffect, useRef, useState, type PointerEvent, type ReactNode, type RefObject } from "react";
import { INDICATIVE, Refused, refusalLine, SourceMark, textOf, usePinnedNode } from "@taji/plugin";
import { runs, surfacePath, X, type SurfaceAnswer } from "@taji/plugin/kit";
import { Filter, Title } from "./Filters";
import { shortDate, strikeText, today } from "./model";
import { Box, Dte, Underlying } from "./parts";
import { datesOf, ivText, seriesKey, TENOR_NAMES, ticks } from "./surface";
import "./surface.css";

/** A curve's colour by the order its expiry was picked: blue is Taji's gold, then its green. */
const HUES = ["var(--accent)", "var(--up)", "var(--fin-1)", "var(--fin-2)", "var(--fin-3)", "var(--fin-4)"];
const AXIS = 70;

/** The surface read at `path`, the last answer for this underlying kept while a new pick's read is pending. */
export function useSurface(underlying: string, path: string): { answer: SurfaceAnswer | undefined; error: Error | null } {
  const read = usePinnedNode<SurfaceAnswer>("chains", path);
  const last = useRef<{ of: string; answer: SurfaceAnswer } | null>(null);
  if (read.data) last.current = { of: underlying, answer: read.data };
  const kept = last.current?.of === underlying ? last.current.answer : undefined;
  return { answer: read.data ?? (read.error ? undefined : kept), error: read.error };
}

/** Who served the chain the surface is off and whether late, the feed's line when indicative, else the route's refusal. */
export function Said({ item, answer, error }: { item?: string; answer: SurfaceAnswer | undefined; error: Error | null }) {
  if (error) return <p className="ox-said">{error instanceof Refused ? refusalLine(error.status, error.body) : error.message}</p>;
  if (!answer) return null;
  return (
    <>
      <SourceMark eid="options.source" product="chains" item={item} by={[answer.provider]} delay={answer.feed === "delayed" ? { provider: answer.provider, delay_s: null } : null} />
      {answer.feed === "indicative" && (
        <p className="ox-note" data-eid="options.indicative">
          {INDICATIVE}
        </p>
      )}
    </>
  );
}

/** An element's content box, followed. */
export function useBox(ref: RefObject<HTMLElement | null>): { w: number; h: number } {
  const [box, setBox] = useState({ w: 0, h: 0 });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const take = () => setBox({ w: el.clientWidth, h: el.clientHeight });
    take();
    const observer = new ResizeObserver(take);
    observer.observe(el);
    return () => observer.disconnect();
  }, [ref]);
  return box;
}

/** The smiles in words for a screen reader: each curve's expiry and root, and its IV range. */
export function smilesWords(curves: { expiry: string; root: string; pts: readonly (readonly [number, number])[] }[], year: string): string {
  const one = (curve: (typeof curves)[number]) => {
    const ivs = curve.pts.map(([, iv]) => iv);
    return `${shortDate(curve.expiry, year)} ${curve.root}, ${ivText(Math.min(...ivs))} to ${ivText(Math.max(...ivs))}`;
  };
  return `Implied volatility by strike: ${curves.map(one).join("; ")}`;
}

/** The term structure in words for a screen reader: each tenor's ATM IV. */
export const termWords = (tenors: { tenor: string; iv: string | null }[]): string =>
  `ATM implied volatility by tenor: ${tenors.map((one) => `${TENOR_NAMES[one.tenor] ?? one.tenor} ${ivText(one.iv === null ? null : Number(one.iv))}`).join(", ")}`;

/** A plot's frame: an image named `label`, dotted grid at `ys`, their labels on the right axis, labels under it at `xs`, a hover tip. */
export function Frame({ eid, label, w, h, ys, yText, xs, tip, onMove, children }: { eid: string; label: string; w: number; h: number; ys: { at: number; v: number }[]; yText: (v: number) => string; xs: { at: number; label: string }[]; tip: { x: number; y: number; body: ReactNode } | null; onMove: (x: number | null, y: number) => void; children: ReactNode }) {
  const move = (event: PointerEvent<SVGSVGElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    const x = event.clientX - box.left;
    onMove(x <= w - AXIS ? x : null, event.clientY - box.top);
  };
  return (
    <div className="vx-plot" data-eid={eid} style={{ height: h + 30 }}>
      <svg width={w} height={h} role="img" aria-label={label} onPointerMove={move} onPointerLeave={() => onMove(null, 0)}>
        {ys.map((y) => (
          <line key={y.v} className="vx-grid" x1={0} x2={w - AXIS} y1={y.at} y2={y.at} />
        ))}
        {children}
      </svg>
      {ys.map((y) => (
        <span key={y.v} className="vx-y" style={{ top: y.at, left: w - AXIS + 10 }}>
          {yText(y.v)}
        </span>
      ))}
      {xs.map((x) => (
        <span key={`${x.label}${x.at}`} className="vx-x" data-eid="options.x" style={{ left: Math.max(x.at, 3.5 * x.label.length), top: h + 8 }}>
          {x.label}
        </span>
      ))}
      {tip && (
        <div className="ox-tip" style={{ left: Math.min(tip.x + 12, w - AXIS - 200), top: Math.max(0, tip.y - 20) }}>
          {tip.body}
        </div>
      )}
    </div>
  );
}

function ExpiryPicker({ dates, picked, fixed, onPick, onReset }: { dates: { expiry: string; dte: number }[]; picked: string[]; fixed: boolean; onPick: (dates: string[]) => void; onReset: () => void }) {
  const [open, setOpen] = useState(false);
  const [search, setSearch] = useState("");
  const year = today().slice(0, 4);
  const word = (d: string) => shortDate(d, year);
  const row = (one: { expiry: string; dte: number }) => {
    const on = picked.includes(one.expiry);
    const sole = on && picked.length === 1;
    return (
      <button
        key={one.expiry}
        type="button"
        aria-pressed={on}
        aria-label={word(one.expiry)}
        className="ox-check vx-pick"
        disabled={sole}
        onClick={() => onPick(on ? picked.filter((d) => d !== one.expiry) : [...picked, one.expiry])}
      >
        <Box state={on ? "on" : "off"} />
        <span className="ox-date">{word(one.expiry)}</span>
        <Dte dte={one.dte} />
      </button>
    );
  };
  const listed = dates.filter((one) => word(one.expiry).toLowerCase().includes(search.toLowerCase()));
  const many = picked.length > 1;
  return (
    <span className="vx-exp" data-tip={many ? ["Expiration", ...picked.map(word)].join(", ") : undefined} data-tip-side="bottom">
      <Filter eid="vol.expiry" label={many ? "Expiration" : null} value={many ? null : word(picked[0] ?? "")} open={open} onOpen={setOpen}>
        <Title>Expiration</Title>
        <input className="ox-field ox-search" aria-label="Search" placeholder="Search" value={search} onChange={(event) => setSearch(event.target.value)} />
        <div className="ox-list">
          {listed.filter((one) => picked.includes(one.expiry)).map(row)}
          <hr className="ox-rule" />
          {listed.filter((one) => !picked.includes(one.expiry)).map(row)}
        </div>
        {!fixed && (
          <div className="ox-foot">
            <button type="button" className="ox-item" onClick={onReset}>
              Reset
            </button>
          </div>
        )}
      </Filter>
      {many && <b className="vx-count">{picked.length}</b>}
      {many && (
        <button type="button" className="ox-btn vx-clear" aria-label="Reset expirations" data-tip="Reset expirations" data-eid="options.vol.reset" onClick={onReset}>
          <X size={16} strokeWidth={1.75} />
        </button>
      )}
    </span>
  );
}

export function Smiles({ answer, order, w }: { answer: SurfaceAnswer; order: string[]; w: number }) {
  const H = 372;
  const [at, setAt] = useState<{ x: number; y: number } | null>(null);
  // A curve per expiry and root: a date asked brings every root's smile on it (SPX and SPXW).
  const curves = answer.smiles.map((smile) => ({ ...smile, key: seriesKey(smile.expiry, smile.root), hue: HUES[Math.max(0, order.indexOf(smile.expiry)) % HUES.length]!, pts: smile.points.map(([k, iv]) => [Number(k), Number(iv)] as const) }));
  const all = curves.flatMap((one) => one.pts);
  if (all.length === 0) return <p className="ox-said">No implied volatility for {answer.underlying} on this expiry</p>;
  const [x0, x1] = [Math.min(...all.map(([k]) => k)), Math.max(...all.map(([k]) => k))];
  const ys = ticks(0, Math.max(...all.map(([, iv]) => iv)));
  const top = ys.at(-1)!;
  const plotW = w - AXIS;
  const px = (k: number) => ((k - x0) / (x1 - x0 || 1)) * plotW;
  const py = (iv: number) => 8 + (1 - iv / top) * (H - 16);
  const spot = Number(answer.spot);
  const strikes = [...new Set(all.map(([k]) => k))].sort((a, b) => a - b);
  const near = at && strikes.reduce((best, k) => (Math.abs(px(k) - at.x) < Math.abs(px(best) - at.x) ? k : best));
  const year = today().slice(0, 4);
  return (
    <Frame
      eid="options.vol.smiles"
      label={smilesWords(curves, year)}
      w={w}
      h={H}
      ys={ys.map((v) => ({ at: py(v), v }))}
      yText={ivText}
      xs={ticks(x0, x1, 7)
        .filter((k) => k >= x0 && k <= x1)
        .map((k) => ({ at: px(k), label: strikeText(k) }))}
      tip={
        near === null || near === undefined
          ? null
          : {
              x: px(near),
              y: at!.y,
              body: (
                <>
                  {curves.map((one) => {
                    const iv = one.pts.find(([k]) => k === near)?.[1];
                    return (
                      <div key={one.key} className="ox-tip-row">
                        <i style={{ background: one.hue }} />
                        <b>
                          {shortDate(one.expiry)}, {one.expiry.slice(0, 4)} ({one.dte}) {one.root}
                        </b>
                        <b>{ivText(iv ?? null)}</b>
                      </div>
                    );
                  })}
                  <div className="vx-tip-at">
                    {strikeText(near)}
                    <span>Strike</span>
                  </div>
                </>
              ),
            }
      }
      onMove={(x, y) => setAt(x === null ? null : { x, y })}
    >
      {spot >= x0 && spot <= x1 && <line className="vx-spot" x1={px(spot)} x2={px(spot)} y1={0} y2={H} data-eid="options.vol.spot" />}
      {near !== null && near !== undefined && <line className="vx-cross" x1={px(near)} x2={px(near)} y1={0} y2={H} />}
      {curves.map((one) => (
        <polyline key={one.key} className="vx-line" data-eid="options.vol.curve" data-expiry={one.expiry} stroke={one.hue} points={one.pts.map(([k, iv]) => `${px(k)},${py(iv)}`).join(" ")}>
          <title>{shortDate(one.expiry, year)}</title>
        </polyline>
      ))}
      {curves.map((one) => {
        const [k, iv] = one.pts.at(-1)!;
        return (
          <text key={one.key} className="vx-end" x={px(k)} y={py(iv) - 6} textAnchor="end">
            {shortDate(one.expiry, year)} {one.root}
          </text>
        );
      })}
      {near !== null &&
        near !== undefined &&
        curves.map((one) => {
          const iv = one.pts.find(([k]) => k === near)?.[1];
          return iv === undefined ? null : <circle key={one.key} className="vx-dot" cx={px(near)} cy={py(iv)} r={3.5} fill={one.hue} />;
        })}
    </Frame>
  );
}

function Term({ answer, w }: { answer: SurfaceAnswer; w: number }) {
  const H = 372;
  const [at, setAt] = useState<{ x: number; y: number } | null>(null);
  const tenors = answer.tenors;
  const values = tenors.map((one) => (one.iv === null ? null : Number(one.iv)));
  const known = values.filter((v): v is number => v !== null);
  if (known.length === 0) return <p className="ox-said">No expiries to interpolate a tenor between</p>;
  const lo = Math.min(...known);
  const hi = Math.max(...known);
  const span = hi - lo || hi * 0.1 || 0.01;
  const ys = ticks(lo - span * 0.1, hi + span * 0.1);
  const [b0, b1] = [ys[0]!, ys.at(-1)!];
  const plotW = w - AXIS;
  const pad = 30;
  const px = (i: number) => pad + (i * (plotW - 2 * pad)) / Math.max(1, tenors.length - 1);
  const py = (iv: number) => 8 + (1 - (iv - b0) / (b1 - b0 || 1)) * (H - 16);
  const near = at && tenors.reduce((best, _, i) => (Math.abs(px(i) - at.x) < Math.abs(px(best) - at.x) ? i : best), 0);
  return (
    <Frame
      eid="options.vol.term"
      label={termWords(tenors)}
      w={w}
      h={H}
      ys={ys.map((v) => ({ at: py(v), v }))}
      yText={ivText}
      xs={tenors.map((one, i) => ({ at: px(i), label: one.tenor }))}
      tip={
        near === null
          ? null
          : {
              x: px(near),
              y: at!.y,
              body: (
                <div className="vx-tip-at" data-eid="options.vol.term.tip">
                  <b>{ivText(values[near] ?? null)}</b>
                  <span>{TENOR_NAMES[tenors[near]!.tenor] ?? tenors[near]!.tenor}</span>
                </div>
              ),
            }
      }
      onMove={(x, y) => setAt(x === null ? null : { x, y })}
    >
      <defs>
        <linearGradient id="vx-fade" x1="0" x2="0" y1="0" y2="1">
          <stop offset="0" className="vx-fade-top" />
          <stop offset="1" className="vx-fade-foot" />
        </linearGradient>
      </defs>
      {runs(values).map((run) => {
        const pts = run.map((i) => `${px(i)},${py(values[i]!)}`);
        return (
          <g key={run[0]}>
            {run.length > 1 && <polygon className="vx-area" points={`${px(run[0]!)},${H} ${pts.join(" ")} ${px(run.at(-1)!)},${H}`} />}
            <polyline className="vx-line vx-term" data-eid="options.vol.term.line" points={pts.length > 1 ? pts.join(" ") : `${pts[0]} ${pts[0]}`} />
          </g>
        );
      })}
      {near !== null && <line className="vx-cross" x1={px(near)} x2={px(near)} y1={0} y2={H} />}
      {near !== null && values[near] !== null && <circle className="vx-dot" cx={px(near)} cy={py(values[near]!)} r={3.5} />}
    </Frame>
  );
}

export default function Volatility({ underlying: item, onUnderlying }: { underlying: string; onUnderlying: (item: string) => void }) {
  // The picked expiries in the order picked (their colours); `null` the kernel's default.
  const [picked, setPicked] = useState<string[] | null>(null);
  const { answer, error } = useSurface(item, surfacePath(item, picked ?? []));
  const page = useRef<HTMLDivElement>(null);
  const { w } = useBox(page);
  const shown = picked ?? [...new Set(answer?.smiles.map((one) => one.expiry))];
  const width = Math.max(0, w - 40);
  const none = answer && answer.smiles.every((one) => one.points.length === 0) && answer.tenors.every((one) => one.iv === null);
  return (
    <div className="vx-page" data-eid="options.volatility" ref={page}>
      <h3 className="vx-head">Volatility curves</h3>
      <div className="ox-filters vx-tools">
        <Underlying underlying={item} onUnderlying={(picked) => (setPicked(null), onUnderlying(picked))} />
        {answer && <ExpiryPicker dates={datesOf(answer.atm)} picked={shown} fixed={picked === null} onPick={setPicked} onReset={() => setPicked(null)} />}
      </div>
      <Said item={item} answer={answer} error={error} />
      {!answer && !error && (
        <p className="pending-line" role="status" data-eid="options.vol.pending">
          Reading the volatility of {textOf(item)}…
        </p>
      )}
      {none && (
        <p className="ox-said" data-eid="options.vol.none">
          No implied volatility for {textOf(item)} right now.
        </p>
      )}
      {answer && !none && !error && width > 0 && (
        <>
          <div className="vx-chart">
            <Smiles answer={answer} order={shown} w={width} />
          </div>
          <h3 className="vx-head">ATM IV term structure</h3>
          <div className="vx-chart">
            <Term answer={answer} w={width} />
          </div>
        </>
      )}
    </div>
  );
}
