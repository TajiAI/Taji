// The details' Options: the ATM IV term structure 1W..1Y with hollow
// markers on a right axis, then the volatility curve of the expiry nearest 30 days by strike, both off the kernel's
// `options/surface` (the drawer's Volatility read, computed from the chain); under the first block drawn, whose chain it
// is, how late, and that an indicative feed is not the market. A refusal is its line.
import { Refused, SourceMark, useNode } from "@taji/plugin";
import { runs, surfacePath, type SurfaceAnswer, INDICATIVE } from "@taji/kit/options/surface";
import { refusalLine } from "@taji/kit/trade/refusal";
import { useWidth } from "./Seasonals";
import { OPEN_OPTIONS } from "@taji/kit/financials/reasons";
import { Section } from "./Sections";

const MORE = { label: "More on options", why: OPEN_OPTIONS };
/** The term chart: the 39px right axis, five lines 32.5 apart, the tenors' row under them. */
const TERM = { axis: 39, top: 7, pitch: 32.5, h: 161 };
/** The curve: a 70px right axis, a 148 plot over a 28 strike axis. */
const CURVE = { axis: 70, plot: 148, h: 176 };

/** A round step about `n` of which span `lo`..`hi`. */
function step(lo: number, hi: number, n: number): number {
  const raw = (hi - lo || Math.abs(hi) || 1) / n;
  const mag = 10 ** Math.floor(Math.log10(raw));
  return ([1, 2, 2.5, 5, 10].find((m) => m * mag >= raw) ?? 10) * mag;
}

function Term({ answer }: { answer: SurfaceAnswer }) {
  const [ref, w] = useWidth();
  const values = answer.tenors.map((one) => (one.iv === null ? null : Number(one.iv) * 100));
  const known = values.filter((v): v is number => v !== null);
  const [lo, hi] = [Math.min(...known), Math.max(...known)];
  // The four steps hold every value: a step rounding the top up past them is a size too small.
  let s = step(lo, hi, 4);
  while (Math.ceil(hi / s) * s - 4 * s > lo) s = step(lo, lo + 5 * s, 4);
  const top = Math.ceil(hi / s) * s;
  const lines = [0, 1, 2, 3, 4].map((k) => top - k * s);
  const plot = Math.max(0, w - TERM.axis);
  const col = plot / Math.max(1, values.length);
  const x = (i: number) => (i + 0.5) * col;
  // A tenor label is at most ~28px wide: every `skip`-th one keeps a 4px gap at any width.
  const skip = Math.max(1, Math.ceil(32 / Math.max(1, col)));
  const y = (v: number) => TERM.top + ((top - v) / (4 * s)) * 4 * TERM.pitch;
  const foot = TERM.top + 4 * TERM.pitch;
  return (
    <div className="dx" ref={ref} style={{ height: TERM.h }} data-eid="details.options.term">
      {w > 0 && known.length > 0 && (
        <svg width={w} height={TERM.h} role="img" aria-label={`ATM IV by expiry: ${answer.tenors.map((one, i) => `${one.tenor} ${values[i] === null ? "none" : `${values[i]!.toFixed(2)}%`}`).join(", ")}`}>
          {lines.map((v) => (
            <g key={v}>
              <line className="dx-grid" x1={0} x2={plot} y1={y(v)} y2={y(v)} />
              <text className="dx-y" x={w} y={y(v)}>{`${Number(v.toFixed(2))}%`}</text>
            </g>
          ))}
          {runs(values).map((run) => (
            <polyline key={run[0]} className="dx-line" points={run.map((i) => `${x(i)},${y(values[i]!)}`).join(" ")} />
          ))}
          {values.map((v, i) => v !== null && <circle key={i} className="dx-mark" cx={x(i)} cy={y(v)} r={3.5} />)}
          {answer.tenors.map((one, i) => i % skip === 0 && (
            <text key={one.tenor} className="dx-x" x={x(i)} y={foot + 15.5}>
              {one.tenor}
            </text>
          ))}
        </svg>
      )}
    </div>
  );
}

function Curve({ points }: { points: [string, string][] }) {
  const [ref, w] = useWidth();
  const at = points.map(([k, iv]) => [Number(k), Number(iv) * 100] as const);
  const ivs = at.map(([, v]) => v);
  const [lo, hi] = [Math.min(...ivs), Math.max(...ivs)];
  const pad = (hi - lo) * 0.12 || 1;
  const [b0, b1] = [lo - pad, hi + pad];
  const s = step(b0, b1, 3);
  const lines = Array.from({ length: Math.floor(b1 / s) - Math.ceil(b0 / s) + 1 }, (_, i) => (Math.ceil(b0 / s) + i) * s);
  const plot = Math.max(0, w - CURVE.axis);
  const [k0, k1] = [at[0]![0], at.at(-1)![0]];
  const x = (k: number) => ((k - k0) / (k1 - k0 || 1)) * plot;
  const y = (v: number) => ((b1 - v) / (b1 - b0)) * CURVE.plot;
  const count = Math.max(2, Math.floor(plot / 100));
  const labelled = Array.from({ length: count }, (_, i) => at[Math.round((i * (at.length - 1)) / count)]![0]);
  return (
    <div className="dx" ref={ref} style={{ height: CURVE.h }} data-eid="details.options.curve">
      {w > 0 && (
        <svg width={w} height={CURVE.h} role="img" aria-label={`IV by strike, ${Number(k0.toFixed(2))} to ${Number(k1.toFixed(2))}: ${lo.toFixed(2)}% to ${hi.toFixed(2)}%`}>
          {lines.map((v) => (
            <g key={v}>
              <line className="dx-grid" x1={0} x2={plot} y1={y(v)} y2={y(v)} />
              <text className="dx-y" x={w - CURVE.axis + 8} y={y(v)} data-left>{`${v.toFixed(2)}%`}</text>
            </g>
          ))}
          <polyline className="dx-line" points={at.map(([k, v]) => `${x(k)},${y(v)}`).join(" ")} />
          {labelled.map((k) => (
            <text key={k} className="dx-x" x={x(k)} y={CURVE.plot + 19} data-left>
              {Number(k.toFixed(2))}
            </text>
          ))}
        </svg>
      )}
    </div>
  );
}

/** The equity `item`'s options: nothing while the read is pending. */
export default function Options({ item }: { item: string }) {
  const { data, error } = useNode<SurfaceAnswer>(surfacePath(item));
  if (error)
    return (
      <Section title="Options" eid="details.options" more={{ ...MORE, item }}>
        <p className="dx-said">{error instanceof Refused ? refusalLine(error.status, error.body) : error.message}</p>
      </Section>
    );
  if (!data) return null;
  const smile = data.smiles[0];
  const term = data.tenors.some((one) => one.iv !== null);
  const curve = !!smile && smile.points.length > 1;
  // Under whichever block draws first.
  const note = (
    <>
      <div className="dx-src">
        <SourceMark eid="details.options.source" product="chains" item={item} by={[data.provider]} delay={data.feed === "delayed" ? { provider: data.provider, delay_s: null } : null} />
      </div>
      {data.feed === "indicative" && (
        <p className="dx-said" data-eid="details.options.indicative">
          {INDICATIVE}
        </p>
      )}
    </>
  );
  if (!term && !curve)
    return (
      <Section title="Options" eid="details.options" more={{ ...MORE, item }}>
        <p className="dx-said">No listed expiries</p>
        {note}
      </Section>
    );
  return (
    <>
      {term && (
        <Section title="ATM IV term structure" eid="details.options">
          <Term answer={data} />
          {note}
        </Section>
      )}
      {curve && (
        <Section title={`Volatility curve (${smile!.dte} days)`} eid="details.options.smile" more={{ ...MORE, item }}>
          <Curve points={smile!.points} />
          {!term && note}
        </Section>
      )}
    </>
  );
}
