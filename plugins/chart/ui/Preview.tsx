// The chart's card in the Add pane gallery: candles over a dotted grid, a still sketch with no prices.

// Each candle's open and close as y in the 220x96 box (smaller is higher); its wick reaches 3 to 7 past both.
const BARS: [number, number][] = [
  [80, 70], [70, 77], [77, 62], [62, 52], [52, 59], [59, 44], [44, 37],
  [37, 47], [47, 54], [54, 39], [39, 27], [27, 34], [34, 22], [22, 16],
];

export default function Preview() {
  return (
    <svg viewBox="0 0 220 96" width="100%" height="100%" aria-hidden="true">
      <g style={{ stroke: "var(--line-strong)", strokeDasharray: "1 3" }}>
        {[24, 48, 72].map((y) => <line key={y} x1={0} x2={220} y1={y} y2={y} />)}
        {[55, 110, 165].map((x) => <line key={x} x1={x} x2={x} y1={0} y2={96} />)}
      </g>
      {BARS.map(([open, close], i) => {
        const [top, bottom] = [Math.min(open, close), Math.max(open, close)];
        const x = 22 + i * 13.5;
        const hue = close < open ? "var(--up)" : "var(--down)";
        return (
          <g key={x} style={{ fill: hue, stroke: hue }}>
            <line x1={x} x2={x} y1={top - 3 - (i % 3) * 2} y2={bottom + 7 - (i % 3) * 2} />
            <rect x={x - 4} y={top} width={8} height={bottom - top} style={{ stroke: "none" }} />
          </g>
        );
      })}
    </svg>
  );
}

/** The Alerts card: the Alerts | Log tabs over rows of a state dot, a symbol, a condition and a state pill. */
export function AlertsPreview() {
  const rows: [number, number, boolean][] = [[34, 70, true], [42, 56, true], [28, 64, false], [38, 50, true]];
  return (
    <svg viewBox="0 0 220 96" width="100%" height="100%" aria-hidden="true">
      <rect x={16} y={6} width={40} height={12} rx={6} style={{ fill: "var(--surface-3)" }} />
      <rect x={26} y={10.5} width={20} height={3} rx={1.5} style={{ fill: "var(--ink-2)" }} />
      <rect x={66} y={10.5} width={18} height={3} rx={1.5} style={{ fill: "var(--ink-3)" }} />
      {rows.map(([name, rule, on], i) => {
        const y = 26 + i * 17;
        return (
          <g key={y}>
            <line x1={16} x2={204} y1={y} y2={y} style={{ stroke: "var(--line-strong)" }} />
            <circle cx={22} cy={y + 8.5} r={3} style={{ fill: on ? "var(--up)" : "var(--ink-3)" }} />
            <rect x={32} y={y + 5.5} width={name} height={6} rx={3} style={{ fill: "var(--ink-3)" }} />
            <rect x={84} y={y + 6.5} width={rule} height={4} rx={2} style={{ fill: "var(--surface-3)" }} />
            <rect x={176} y={y + 3} width={28} height={11} rx={5.5} style={{ fill: on ? "var(--up-soft)" : "var(--surface-3)" }} />
          </g>
        );
      })}
    </svg>
  );
}

/** The Data table card: ruled header cells over OHLC and change rows. */
export function TablePreview() {
  const rows = [true, false, true, true];
  return (
    <svg viewBox="0 0 220 96" width="100%" height="100%" aria-hidden="true">
      <line x1={16} x2={204} y1={8} y2={8} style={{ stroke: "var(--line-strong)" }} />
      <rect x={16} y={13} width={34} height={5} rx={2.5} style={{ fill: "var(--ink-2)" }} />
      {[68, 102, 136, 174].map((x) => (
        <rect key={x} x={x} y={13} width={22} height={5} rx={2.5} style={{ fill: "var(--ink-2)" }} />
      ))}
      <line x1={58} x2={58} y1={8} y2={92} style={{ stroke: "var(--line-strong)" }} />
      {rows.map((up, i) => {
        const y = 24 + i * 17;
        return (
          <g key={y}>
            <line x1={16} x2={204} y1={y} y2={y} style={{ stroke: "var(--line-strong)" }} />
            <rect x={16} y={y + 6} width={32} height={5} rx={2.5} style={{ fill: "var(--ink-3)" }} />
            {[68, 102, 136].map((x) => (
              <rect key={x} x={x} y={y + 6} width={24} height={5} rx={2.5} style={{ fill: "var(--surface-3)" }} />
            ))}
            <rect x={174} y={y + 6} width={24} height={5} rx={2.5} style={{ fill: up ? "var(--up)" : "var(--down)" }} />
          </g>
        );
      })}
    </svg>
  );
}
