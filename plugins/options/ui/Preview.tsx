// The Option chain's card in the Add pane gallery: calls left and puts right of a strike column, rows of a bid and an ask
// chip, the in-the-money side shaded, a still sketch with no strikes or prices.

const ROWS = 5;

export default function Preview() {
  const row = (i: number) => 14 + i * 16;
  return (
    <svg viewBox="0 0 220 96" width="100%" height="100%" aria-hidden="true">
      <rect x={16} y={4} width={60} height={4} rx={2} style={{ fill: "var(--ink-3)" }} />
      <rect x={144} y={4} width={60} height={4} rx={2} style={{ fill: "var(--ink-3)" }} />
      <rect x={90} y={2} width={40} height={92} rx={3} style={{ fill: "var(--surface-2)" }} />
      <rect x={16} y={row(0) - 4} width={74} height={32} style={{ fill: "var(--surface-2)" }} />
      <rect x={130} y={row(3) - 4} width={74} height={32} style={{ fill: "var(--surface-2)" }} />
      {Array.from({ length: ROWS }, (_, i) => (
        <g key={i}>
          <rect x={20} y={row(i)} width={24} height={8} rx={4} style={{ fill: "var(--dom-bid)" }} />
          <rect x={50} y={row(i)} width={24} height={8} rx={4} style={{ fill: "var(--dom-ask)" }} />
          <rect x={102} y={row(i) + 2} width={16} height={4} rx={2} style={{ fill: "var(--ink-3)" }} />
          <rect x={146} y={row(i)} width={24} height={8} rx={4} style={{ fill: "var(--dom-bid)" }} />
          <rect x={176} y={row(i)} width={24} height={8} rx={4} style={{ fill: "var(--dom-ask)" }} />
        </g>
      ))}
    </svg>
  );
}
