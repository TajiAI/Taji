// The watchlist's card in the Add pane gallery: rows of a logo, a name and a change pill, a still sketch with no symbols.

// Each row's name bar width and whether its change rose.
const ROWS: [number, boolean][] = [[64, true], [44, false], [56, true], [38, true], [50, false]];

export default function Preview() {
  return (
    <svg viewBox="0 0 220 96" width="100%" height="100%" aria-hidden="true">
      {ROWS.map(([name, up], i) => {
        const y = 4 + i * 18;
        const hue = up ? "var(--up-list)" : "var(--down)";
        return (
          <g key={y}>
            {i > 0 && <line x1={16} x2={204} y1={y} y2={y} style={{ stroke: "var(--line-strong)" }} />}
            <circle cx={24} cy={y + 9} r={5} style={{ fill: "var(--surface-3)" }} />
            <rect x={36} y={y + 6} width={name} height={6} rx={3} style={{ fill: "var(--ink-3)" }} />
            <rect x={124} y={y + 6} width={36} height={6} rx={3} style={{ fill: "var(--surface-3)" }} />
            <rect x={170} y={y + 3} width={34} height={12} rx={6} style={{ fill: up ? "var(--up-soft)" : "var(--down-soft)" }} />
            <rect x={178} y={y + 7.5} width={18} height={3} rx={1.5} style={{ fill: hue }} />
          </g>
        );
      })}
    </svg>
  );
}

/** The Details card: a logo and a name, the last price beside its change, the day's range, then two columns of stats. */
export function DetailsPreview() {
  return (
    <svg viewBox="0 0 220 96" width="100%" height="100%" aria-hidden="true">
      <circle cx={24} cy={13} r={7} style={{ fill: "var(--surface-3)" }} />
      <rect x={36} y={10} width={58} height={6} rx={3} style={{ fill: "var(--ink-2)" }} />
      <rect x={16} y={28} width={54} height={10} rx={3} style={{ fill: "var(--ink-2)" }} />
      <rect x={78} y={29} width={34} height={8} rx={4} style={{ fill: "var(--up-soft)" }} />
      <rect x={16} y={48} width={188} height={3} rx={1.5} style={{ fill: "var(--surface-3)" }} />
      <rect x={124} y={45} width={3} height={9} rx={1.5} style={{ fill: "var(--ink-2)" }} />
      {[0, 1, 2].flatMap((row) =>
        [16, 114].map((x) => (
          <g key={`${row}-${x}`}>
            <rect x={x} y={62 + row * 11} width={34} height={4} rx={2} style={{ fill: "var(--ink-3)" }} />
            <rect x={x + 58} y={62 + row * 11} width={32} height={4} rx={2} style={{ fill: "var(--surface-3)" }} />
          </g>
        )),
      )}
    </svg>
  );
}

/** The Notes card: notes by day, each a card of lines, over the composer. */
export function NotesPreview() {
  const notes: [number, number[]][] = [[8, [150, 104]], [44, [168, 120]]];
  return (
    <svg viewBox="0 0 220 96" width="100%" height="100%" aria-hidden="true">
      {notes.map(([y, lines]) => (
        <g key={y}>
          <rect x={16} y={y} width={30} height={4} rx={2} style={{ fill: "var(--ink-3)" }} />
          <rect x={16} y={y + 8} width={188} height={22} rx={5} style={{ fill: "var(--surface-2)" }} />
          {lines.map((w, i) => (
            <rect key={w} x={24} y={y + 13 + i * 7} width={w} height={4} rx={2} style={{ fill: i === 0 ? "var(--ink-2)" : "var(--ink-3)" }} />
          ))}
        </g>
      ))}
      <rect x={16} y={82} width={188} height={12} rx={6} style={{ fill: "none", stroke: "var(--line-strong)" }} />
    </svg>
  );
}
