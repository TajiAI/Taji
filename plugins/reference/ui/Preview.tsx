// The reference panes' cards in the Add pane gallery: News, Financials and Filings, still sketches in tokens with no words or figures.

/** The News card: headline rows, each a time, a logo dot, a headline bar and a provider bar. */
export function NewsPreview() {
  const rows = [112, 92, 120, 102];
  return (
    <svg viewBox="0 0 220 96" width="100%" height="100%" aria-hidden="true">
      {rows.map((w, i) => {
        const y = 8 + i * 21;
        return (
          <g key={y}>
            {i > 0 && <line x1={16} x2={204} y1={y} y2={y} style={{ stroke: "var(--line-strong)" }} />}
            <rect x={16} y={y + 8} width={22} height={4} rx={2} style={{ fill: "var(--ink-3)" }} />
            <circle cx={48} cy={y + 10} r={4} style={{ fill: "var(--surface-3)" }} />
            <rect x={58} y={y + 7.5} width={w} height={5} rx={2.5} style={{ fill: "var(--ink-2)" }} />
            <rect x={184} y={y + 8} width={20} height={4} rx={2} style={{ fill: "var(--ink-3)" }} />
          </g>
        );
      })}
    </svg>
  );
}

/** The Financials card: tabs over two statement and chart cards. */
export function FinancialsPreview() {
  const bars = [14, 20, 26, 34, 42];
  return (
    <svg viewBox="0 0 220 96" width="100%" height="100%" aria-hidden="true">
      {[0, 1, 2, 3].map((tab) => (
        <rect key={tab} x={16 + tab * 46} y={8} width={36} height={5} rx={2.5} style={{ fill: tab === 0 ? "var(--ink-2)" : "var(--ink-3)" }} />
      ))}
      <rect x={16} y={17} width={36} height={2} rx={1} style={{ fill: "var(--accent)" }} />
      <rect x={16} y={26} width={90} height={62} rx={5} style={{ fill: "var(--surface-2)" }} />
      {bars.map((h, i) => (
        <rect key={i} x={25 + i * 15} y={78 - h} width={9} height={h} rx={2} style={{ fill: i === bars.length - 1 ? "var(--accent)" : "var(--up)" }} />
      ))}
      <rect x={114} y={26} width={90} height={62} rx={5} style={{ fill: "var(--surface-2)" }} />
      {[0, 1, 2, 3].map((row) => (
        <g key={row}>
          <rect x={122} y={36 + row * 12} width={38 - (row % 2) * 8} height={4} rx={2} style={{ fill: "var(--ink-2)" }} />
          <rect x={174} y={36 + row * 12} width={22} height={4} rx={2} style={{ fill: "var(--surface-3)" }} />
        </g>
      ))}
    </svg>
  );
}

/** The Filings card: filter pills over a grid of filing cards, each a form chip and title lines. */
export function FilingsPreview() {
  const cards: [number, number][] = [[16, 26], [82, 26], [148, 26], [16, 59], [82, 59], [148, 59]];
  return (
    <svg viewBox="0 0 220 96" width="100%" height="100%" aria-hidden="true">
      {[0, 1, 2].map((pill) => (
        <rect key={pill} x={16 + pill * 38} y={8} width={32} height={10} rx={5} style={{ fill: pill === 0 ? "var(--surface-3)" : "var(--surface-2)" }} />
      ))}
      {cards.map(([x, y], i) => (
        <g key={`${x}-${y}`}>
          <rect x={x} y={y} width={56} height={27} rx={4} style={{ fill: "var(--surface-2)" }} />
          <rect x={x + 6} y={y + 6} width={16} height={5} rx={2} style={{ fill: i === 0 ? "var(--accent)" : "var(--surface-3)" }} />
          <rect x={x + 6} y={y + 15} width={40} height={4} rx={2} style={{ fill: "var(--ink-2)" }} />
          <rect x={x + 6} y={y + 21} width={26} height={3} rx={1.5} style={{ fill: "var(--ink-3)" }} />
        </g>
      ))}
    </svg>
  );
}
