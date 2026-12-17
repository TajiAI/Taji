// The ladder's card in the Add pane gallery: price rows, ask depth right of the centre column above the last price and
// bid depth left of it below, a still sketch with no prices or sizes.

// Each row's depth bar width, top down: the asks above the last price's row, the bids below it.
const ASKS = [30, 52, 22, 40];
const BIDS = [44, 26, 58, 34];

export default function Preview() {
  const row = (i: number) => 10 + i * 9.5;
  return (
    <svg viewBox="0 0 220 96" width="100%" height="100%" aria-hidden="true">
      <rect x={92} y={2} width={36} height={92} rx={3} style={{ fill: "var(--surface-2)" }} />
      {[...ASKS, 0, ...BIDS].map((_, i) => (
        <rect key={i} x={102} y={row(i) - 1.5} width={16} height={3} rx={1.5} style={{ fill: "var(--ink-3)" }} />
      ))}
      <rect x={98} y={row(4) - 3.5} width={24} height={7} rx={3.5} style={{ fill: "var(--ink-2)" }} />
      {ASKS.map((w, i) => (
        <rect key={`a${i}`} x={130} y={row(i) - 2.5} width={w} height={5} rx={2.5} style={{ fill: "var(--dom-ask)" }} />
      ))}
      {BIDS.map((w, i) => (
        <rect key={`b${i}`} x={90 - w} y={row(i + 5) - 2.5} width={w} height={5} rx={2.5} style={{ fill: "var(--dom-bid)" }} />
      ))}
    </svg>
  );
}
