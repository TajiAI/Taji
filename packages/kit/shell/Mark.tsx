// Taji's mark, the one brand glyph: three rising bars on an accent tile.
export default function Mark({ size = 18 }: { size?: number }) {
  return (
    <svg className="tb-mark" width={size} height={size} viewBox="0 0 18 18" aria-hidden="true" style={{ flex: "none", fill: "var(--accent)" }}>
      <rect className="tile" width="18" height="18" rx="4" style={{ fill: "var(--accent-soft)" }} />
      <rect x="4.5" y="9" width="2" height="4.5" rx="1" opacity=".55" />
      <rect x="8" y="6.5" width="2" height="7" rx="1" opacity=".8" />
      <rect x="11.5" y="4" width="2" height="9.5" rx="1" />
    </svg>
  );
}
