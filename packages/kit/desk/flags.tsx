// The seven watchlist flags: the Desk's, one per symbol across every list, each colour gathering its
// symbols as a flagged list. The colours are `--flag-*` in tokens.css.
export type Flag =
  "red" | "blue" | "green" | "orange" | "purple" | "cyan" | "pink";

/** In menu order. */
export const FLAGS: { id: Flag; list: string }[] = (
  ["red", "blue", "green", "orange", "purple", "cyan", "pink"] as const
).map((id) => ({
  id,
  list: `${id[0]!.toUpperCase()}${id.slice(1)} list`,
}));

/** The flagged lists, with their counts: a colour while it holds a symbol, Red always. */
export function flaggedLists(
  flags: Record<string, Flag>,
): { id: Flag; list: string; count: number }[] {
  const counts: Partial<Record<Flag, number>> = {};
  for (const flag of Object.values(flags))
    counts[flag] = (counts[flag] ?? 0) + 1;
  return FLAGS.map((flag) => ({ ...flag, count: counts[flag.id] ?? 0 })).filter(
    (flag) => flag.count > 0 || flag.id === "red",
  );
}

/** The tab at a row's left edge, 15×29, in its flag's colour; unflagged, the header's grey. Its ribbon
 * is 12×13 with a 3px notch, 9px under a row's top: its y 8 under the row's 1px top rule. */
export const FlagTab = ({
  flag,
  className,
}: {
  flag: Flag | null;
  className?: string;
}) => (
  <svg
    className={className}
    width="15"
    height="29"
    viewBox="0 0 15 29"
    aria-hidden
    style={{ color: `var(--flag-${flag ?? "none"})` }}
  >
    <path d="M0 8h12l-3 6.5L12 21H0z" fill="currentColor" />
  </svg>
);

/** The ~12×13 flag before a flagged list's name in the Watchlists dialog. */
export const FlagChip = ({ flag }: { flag: Flag }) => (
  <svg
    className="wls-chip"
    width="12"
    height="13"
    viewBox="0 0 12 13"
    aria-hidden
    style={{ color: `var(--flag-${flag})` }}
  >
    <path d="M0 0h12l-3.5 6.5L12 13H0z" fill="currentColor" />
  </svg>
);
