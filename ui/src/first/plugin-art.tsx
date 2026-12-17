// The Plugins step's four pictures, one per built-in plugin: drawn once from fixed seeds, so every run draws the same.
import type { ReactNode } from "react";

const seeded = (seed: number) => () => (seed = (seed * 1664525 + 1013904223) >>> 0) / 4294967296;
const line = (n: number, at: (x: number) => number) => Array.from({ length: n }, (_, x) => `${x ? "L" : "M"}${x * 4} ${at(x).toFixed(1)}`).join(" ");

function flow() {
  const r = seeded(3);
  const mid = (x: number) => 40 + Math.sin(x / 4) * 10;
  const cells: ReactNode[] = [];
  for (let x = 0; x < 30; x++)
    for (let y = 0; y < 20; y++) {
      const a = Math.max(0, 1 - Math.abs(y * 4 + 2 - mid(x * 4)) / 28) * (0.3 + r() * 0.7);
      if (a > 0.08) cells.push(<rect key={`${x}.${y}`} className={y * 4 + 2 < mid(x * 4) ? "art-down" : "art-up"} x={x * 4} y={y * 4} width="4" height="4" opacity={a.toFixed(2)} />);
    }
  return (
    <svg viewBox="0 0 120 80" preserveAspectRatio="none" aria-hidden="true">
      {cells}
      <path className="art-mark" d={line(31, (x) => mid(x * 4))} strokeWidth="1.4" fill="none" vectorEffect="non-scaling-stroke" />
    </svg>
  );
}

function gex() {
  const r = seeded(5);
  return (
    <svg viewBox="0 0 120 80" preserveAspectRatio="none" aria-hidden="true">
      <path className="art-axis" d="M60 0V80" vectorEffect="non-scaling-stroke" />
      {Array.from({ length: 16 }, (_, i) => {
        const v = Math.sin(i / 2.2 - 1.2) * (0.4 + r() * 0.6) * 52;
        return <rect key={i} className={v < 0 ? "art-down" : "art-up"} x={(v < 0 ? 60 + v : 60).toFixed(1)} y={i * 5 + 1} width={Math.abs(v).toFixed(1)} height="3.2" opacity=".85" />;
      })}
      <path className="art-mark" d="M0 26.5H120" strokeDasharray="3 3" vectorEffect="non-scaling-stroke" />
    </svg>
  );
}

function dark() {
  const r = seeded(9);
  return (
    <svg viewBox="0 0 160 100" preserveAspectRatio="xMidYMid slice" aria-hidden="true">
      <path className="art-axis art-price" d={line(41, (x) => 64 - x * 0.6 + Math.sin(x / 3) * 6)} fill="none" />
      {Array.from({ length: 26 }, (_, i) => {
        const x = r() * 160;
        const y = 64 - x * 0.15 + (r() - 0.5) * 30;
        return <circle key={i} className="art-print" cx={x.toFixed(1)} cy={y.toFixed(1)} r={(1.5 + r() ** 2 * 9).toFixed(1)} strokeWidth=".8" />;
      })}
      <path className="art-mark" d="M0 50H160" strokeDasharray="3 3" />
    </svg>
  );
}

// Each sector's ETF, its box in a 160×100 map, and its move in percent.
const SECTORS: [string, number, number, number, number, number][] = [
  ["XLK", 0, 0, 64, 52, 1.8],
  ["XLF", 64, 0, 52, 34, 0.6],
  ["XLV", 116, 0, 44, 34, -0.7],
  ["XLY", 64, 34, 40, 34, 1.1],
  ["XLC", 104, 34, 56, 34, 0.3],
  ["XLI", 0, 52, 34, 48, -0.4],
  ["XLE", 34, 52, 30, 48, -1.6],
  ["XLP", 64, 68, 32, 32, -0.2],
  ["XLU", 96, 68, 30, 32, 0.9],
  ["XLB", 126, 68, 34, 32, -0.9],
];

function sectors() {
  return (
    <div className="art-map" aria-hidden="true">
      {SECTORS.map(([etf, x, y, w, h, move]) => (
        <i
          key={etf}
          style={{
            left: `${x / 1.6}%`,
            top: `${y}%`,
            width: `${w / 1.6}%`,
            height: `${h}%`,
            background: `color-mix(in srgb, var(${move >= 0 ? "--up" : "--down"}) ${Math.round((0.18 + Math.min(Math.abs(move), 2) * 0.28) * 100)}%, transparent)`,
          }}
        >
          {etf}
          <span>{`${move > 0 ? "+" : ""}${move.toFixed(1)}%`}</span>
        </i>
      ))}
    </div>
  );
}

/** Each built-in plugin's picture, by plugin id. */
export const PLUGIN_ART: Record<string, ReactNode> = {
  "taji-orderflow": flow(),
  "taji-gex": gex(),
  "taji-darkpool": dark(),
  "taji-sectors": sectors(),
};
