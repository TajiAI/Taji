// The Volatility and Volume modes' reads over `read/options/surface`: the read's path, its answer's shape and a line's runs between gaps.

export type Smile = { expiry: string; root: string; dte: number; points: [string, string][] };

export type Atm = { expiry: string; root: string; dte: number; iv: string };

export type Tenor = { tenor: string; days: number; iv: string | null; from: string[] };

export type VolumeRow = { expiry: string; root: string; strike: string; calls: number | null; puts: number | null };

/** `as_of` when the chain read stood, RFC 3339, `null` where it holds no row. */
export type SurfaceAnswer = { underlying: string; provider: string | null; feed: string | null; spot: string; as_of?: string | null; smiles: Smile[]; atm: Atm[]; tenors: Tenor[]; volume: VolumeRow[] };

/** `item` the underlying (`index:$SPX`); `expiries` the smiles asked, sorted (none: the kernel's expiry nearest 30 days); `around` strikes each side of spot
 * the kernel's count centred on it, `null` every strike the chain lists. */
export const surfacePath = (item: string, expiries: string[] = [], around: number | null = null) =>
  `options/surface?symbols=${encodeURIComponent(item)}&strikes=${around === null ? "all" : 2 * around}${expiries.length ? `&expiries=${expiries.toSorted().join(",")}` : ""}`;

/** The runs of indices whose value is a number: a `null` between two is a gap, not zero. */
export function runs(values: (number | null)[]): number[][] {
  const out: number[][] = [];
  values.forEach((v, i) => {
    if (v === null) return;
    const last = out.at(-1);
    if (last && last.at(-1) === i - 1) last.push(i);
    else out.push([i]);
  });
  return out;
}

/** What an `indicative` feed's chain says, as the skill has the agent say it. */
export const INDICATIVE = "Indicative prices, not the market";
