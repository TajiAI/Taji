// A watchlist figure as the list words it.

/** Short counts: `18.65 M`. */
export function compact(n: number | null): string | null {
  if (n === null) return null;
  const [scale, unit] = (
    [
      [1e12, "T"],
      [1e9, "B"],
      [1e6, "M"],
      [1e3, "K"],
    ] as const
  ).find(([at]) => Math.abs(n) >= at) ?? [1, ""];
  return unit ? `${(n / scale).toFixed(2)} ${unit}` : String(Math.round(n));
}
