// The first run's sample desk, which Connections' Your agent card shows too: a chart and its composer, a sample ask typed
// into it. `candles` draws the pictures' sample bars.
import { useEffect, useState } from "react";
import { useReducedMotion } from "motion/react";
import "./preview.css";

const SAMPLE = "Add the 50-day average. Alert me at 760.";

/** A small desk with a sample ask typed into its centred composer. */
export default function Preview({ name }: { name: string | null }) {
  const still = useReducedMotion() ?? false;
  const [typed, setTyped] = useState(still ? SAMPLE.length : 0);
  useEffect(() => {
    if (still || typed >= SAMPLE.length) return;
    const next = setTimeout(() => setTyped(typed + 1), typed === 0 ? 600 : 40);
    return () => clearTimeout(next);
  }, [still, typed]);
  return (
    <figure className="fa-preview" data-eid="first.agents.preview">
      <figcaption>
        <span>{name ? `What ${name} does on your desk` : "What your agent does on your desk"}</span>
        <span className="fa-chip">Sample</span>
      </figcaption>
      <div className="fa-mini" aria-hidden="true">
        <div className="fa-chart">
          <span className="fa-sym">SPY · 1D</span>
          <svg viewBox="0 0 400 200" preserveAspectRatio="none">
            <path className="up" d={CANDLES.up} />
            <path className="down" d={CANDLES.down} />
          </svg>
        </div>
        <div className="fa-composer" data-eid="first.agents.sample">
          {SAMPLE.slice(0, typed)}
          {typed < SAMPLE.length && <i className="fa-caret" />}
        </div>
      </div>
    </figure>
  );
}

/** Fixed sample candles off `seed`, rising then falling back, as two paths: up and down bodies with their wicks. */
export function candles(seed: number): { up: string; down: string } {
  const rand = () => (seed = (seed * 1664525 + 1013904223) >>> 0) / 4294967296;
  const n = 48;
  const step = 400 / n;
  const y = (price: number) => 200 - ((price - 680) / 115) * 200;
  const out = { up: "", down: "" };
  let close = 735;
  for (let i = 0; i < n; i++) {
    const open = close;
    const goal = 735 + 45 * Math.sin((i / (n - 1)) * Math.PI) - 30 * (i / n);
    close = open + (goal - open) * 0.3 + (rand() - 0.5) * 11;
    const high = Math.max(open, close) + rand() * 5;
    const low = Math.min(open, close) - rand() * 5;
    const x = i * step + step / 2;
    const top = y(Math.max(open, close));
    const body = Math.max(1.5, Math.abs(y(open) - y(close)));
    out[close >= open ? "up" : "down"] += `M${x.toFixed(1)} ${y(high).toFixed(1)}V${y(low).toFixed(1)}M${(x - step * 0.3).toFixed(1)} ${top.toFixed(1)}h${(step * 0.6).toFixed(1)}v${body.toFixed(1)}h${(-step * 0.6).toFixed(1)}Z`;
  }
  return out;
}

const CANDLES = candles(11);
