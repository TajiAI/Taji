// The book's card in the Add pane gallery: the tab strip, the first tab lit, over rows of a name, a size and a change
// pill, a still sketch with no symbols or figures.

// Each row's name bar width and whether its change rose.
const ROWS: [number, boolean][] = [[52, true], [40, false], [60, true], [34, true]];

export default function Preview() {
  return (
    <svg viewBox="0 0 220 96" width="100%" height="100%" aria-hidden="true">
      {[0, 1, 2, 3].map((tab) => (
        <rect key={tab} x={16 + tab * 46} y={8} width={38} height={5} rx={2.5} style={{ fill: tab === 0 ? "var(--ink-2)" : "var(--ink-3)" }} />
      ))}
      <rect x={16} y={18} width={38} height={2} rx={1} style={{ fill: "var(--accent)" }} />
      <line x1={16} x2={204} y1={24} y2={24} style={{ stroke: "var(--line-strong)" }} />
      {ROWS.map(([name, up], i) => {
        const y = 28 + i * 17;
        return (
          <g key={y}>
            {i > 0 && <line x1={16} x2={204} y1={y} y2={y} style={{ stroke: "var(--line-strong)" }} />}
            <rect x={16} y={y + 6} width={name} height={5} rx={2.5} style={{ fill: "var(--ink-3)" }} />
            <rect x={110} y={y + 6} width={22} height={5} rx={2.5} style={{ fill: "var(--surface-3)" }} />
            <rect x={170} y={y + 3} width={34} height={11} rx={5.5} style={{ fill: up ? "var(--up-soft)" : "var(--down-soft)" }} />
          </g>
        );
      })}
    </svg>
  );
}
