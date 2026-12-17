// The Calendar's card in the Add pane gallery: the week's day strip, today lit, over a day's rows of a time and an event.

export default function Preview() {
  return (
    <svg viewBox="0 0 220 96" width="100%" height="100%" aria-hidden="true">
      {[0, 1, 2, 3, 4].map((day) => (
        <g key={day}>
          <rect x={16 + day * 38} y={6} width={32} height={22} rx={5} style={{ fill: day === 2 ? "var(--surface-3)" : "var(--surface-2)" }} />
          <rect x={24 + day * 38} y={11} width={16} height={4} rx={2} style={{ fill: "var(--ink-3)" }} />
          <rect x={27 + day * 38} y={19} width={10} height={4} rx={2} style={{ fill: day === 2 ? "var(--ink)" : "var(--ink-2)" }} />
        </g>
      ))}
      <rect x={16} y={38} width={44} height={4} rx={2} style={{ fill: "var(--ink-2)" }} />
      {[118, 92, 136].map((event, i) => {
        const y = 50 + i * 15;
        return (
          <g key={y}>
            <rect x={16} y={y + 3} width={26} height={4} rx={2} style={{ fill: "var(--ink-3)" }} />
            <rect x={52} y={y + 3} width={event} height={4} rx={2} style={{ fill: "var(--ink-2)" }} />
            <rect x={190} y={y + 1} width={14} height={8} rx={4} style={{ fill: "var(--surface-3)" }} />
          </g>
        );
      })}
    </svg>
  );
}
