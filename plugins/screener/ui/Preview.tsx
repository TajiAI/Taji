// The Screener's card in the Add pane gallery: a row of filter pills over a table of a ticker chip and figures.

const PILLS = [34, 40, 30, 46];
const ROWS: [number, boolean][] = [[26, true], [32, true], [22, false], [28, true]];

export default function Preview() {
  return (
    <svg viewBox="0 0 220 96" width="100%" height="100%" aria-hidden="true">
      {PILLS.map((w, i) => {
        const x = 16 + PILLS.slice(0, i).reduce((sum, one) => sum + one + 6, 0);
        return <rect key={x} x={x} y={6} width={w} height={14} rx={7} style={{ fill: "var(--surface-2)", stroke: "var(--line-strong)" }} />;
      })}
      <rect x={16} y={30} width={188} height={62} rx={6} style={{ fill: "var(--surface-2)" }} />
      {ROWS.map(([chip, up], i) => {
        const y = 36 + i * 14;
        return (
          <g key={y}>
            {i > 0 && <line x1={24} x2={196} y1={y - 2} y2={y - 2} style={{ stroke: "var(--line-strong)" }} />}
            <rect x={24} y={y + 2} width={chip} height={8} rx={2} style={{ fill: "var(--surface-3)" }} />
            <rect x={96} y={y + 4} width={30} height={4} rx={2} style={{ fill: "var(--ink-3)" }} />
            <rect x={140} y={y + 4} width={22} height={4} rx={2} style={{ fill: up ? "var(--up-list)" : "var(--down)" }} />
            <rect x={174} y={y + 4} width={22} height={4} rx={2} style={{ fill: "var(--ink-3)" }} />
          </g>
        );
      })}
    </svg>
  );
}
