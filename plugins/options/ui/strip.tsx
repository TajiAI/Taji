// The head's option statistics for the underlying, in Barchart's order: IV, IV Rank, IV Pctl, HV, P/C Vol, P/C OI, Opt Vol
// and OI, then the providers (and Taji, where it worked one out) and stamp once at the end, each row naming its provider. Before a read, the kernel's sentence
// for `statistics` with its Link. Each figure's tip defines it and says which provider stated it or whose statements the
// kernel derived it from; a figure missing is `—`, its tip naming who serves it. A fork carries it, so it imports `@taji/plugin` alone.
import { Act, asOfIn, clockIn, compactNumber, providerName } from "@taji/plugin";

/** One `statistics` Arrow row, as far as the strip reads it: `price` the figure, `computed` `["price"]` where the kernel
 *  derived it, `provider` whose row it is. */
export type StatRow = { stat: string; price: string | null; ts_event: number; computed: string[]; provider: string | null };
/** The strip's `statistics` ask for `item` at `now`, a week back so a long weekend still holds each stat's newest row. */
export const statAsk = (item: string, now: number) => `symbols=${encodeURIComponent(item)}&from=${new Date(now - 7 * 86_400_000).toISOString().slice(0, 10)}`;
/** `get/statistics`' answer: its rows. */
export type StatRead = { rows: StatRow[] };
/** A provider's `data/coverage` row on the underlying's class, its `fills` the stats it states. */
export type StatSource = { provider: string; fills: string[] };
/** `statistics`' readiness on the underlying's class: the kernel's `sentence` and what a link would ready. */
export type StatReady = { state: string; sentence: string; missing: { product: string; span: string; providers: string[] }[] };

/** `inputs`: a derived figure's, what the kernel derives it from off one provider (`taji-brokerage` `derived.rs`). */
type Cell = { label: string; name: string; says: string; stats: string[]; inputs?: string[]; shown: (n: number) => string };
const pct = (n: number) => `${(n * 100).toFixed(1)}%`;
const whole = (n: number) => n.toFixed(0);
const ratio = (n: number) => n.toFixed(2);
const count = (n: number) => compactNumber(n)!;
const CELLS: Cell[] = [
  { label: "IV", name: "implied volatility", says: "Implied volatility: the yearly move option prices imply", stats: ["iv"], shown: pct },
  { label: "IV Rank", name: "IV rank", says: "Today's IV in its 52-week range, 0 to 100", stats: ["iv_rank"], inputs: ["iv"], shown: whole },
  { label: "IV Pctl", name: "IV percentile", says: "Share of the last 252 sessions below today's IV", stats: ["iv_percentile"], inputs: ["iv"], shown: whole },
  { label: "HV", name: "historical volatility", says: "Historical volatility: the yearly move of daily closes", stats: ["hv"], shown: pct },
  { label: "P/C Vol", name: "put/call volume", says: "Puts traded today over calls traded", stats: ["put_call_volume"], inputs: ["call_volume", "put_volume"], shown: ratio },
  { label: "P/C OI", name: "put/call open interest", says: "Open puts over open calls", stats: ["put_call_oi"], inputs: ["call_oi", "put_oi"], shown: ratio },
  { label: "Opt Vol", name: "option volume", says: "Calls and puts traded today", stats: ["call_volume", "put_volume"], shown: count },
  { label: "OI", name: "open interest", says: "Calls and puts open", stats: ["call_oi", "put_oi"], shown: count },
];
/** Every stat the strip shows. */
const SHOWN = new Set(CELLS.flatMap((cell) => cell.stats));
/** Whether `source` serves `cell`: it states the cell's stats, or every input the kernel derives it from. */
const serves = (source: StatSource, cell: Cell) => [cell.stats, cell.inputs ?? []].some((need) => need.length > 0 && need.every((stat) => source.fills.includes(stat)));
const DAY = new Intl.DateTimeFormat("en-US", { timeZone: "UTC", weekday: "short", month: "short", day: "numeric" });
const and = new Intl.ListFormat("en", { type: "conjunction" });

/** How the kernel came by a derived figure off `who`'s statements, in words. */
function derivedFrom(stat: string, who: string, has: (stat: string) => boolean): string {
  const whose = who.endsWith("s") ? `${who}'` : `${who}'s`;
  if (stat === "iv_rank") return has("iv_high_52w") && has("iv_low_52w") ? `Worked out by Taji from ${whose} stated 52-week range` : `Worked out by Taji from ${whose} daily IV over 252 sessions`;
  if (stat === "iv_percentile") return `Worked out by Taji from ${whose} daily IV over 252 sessions`;
  if (stat === "put_call_volume") return `Worked out by Taji from ${whose} call and put volume`;
  return `Worked out by Taji from ${whose} call and put open interest`;
}

/** The strip over the kernel's `read` (null before it is read), its `ready` on the class (null before it is read) and each provider's `sources` row on the class; a Link only with `onLink`. */
export function Strip({ read, ready, sources, zone, now, onLink }: { read: StatRead | null; ready: StatReady | null; sources: StatSource[]; zone: string; now: number; onLink?: (provider: string) => void }) {
  if (read === null) {
    if (ready === null || ready.state === "ready" || ready.sentence === "") return null;
    const provider = ready.missing[0]?.providers[0];
    return (
      <p className="oxs oxs-need" data-eid="options.stats.need">
        <span>{ready.sentence}</span>
        {provider && onLink && (
          <Act className="oxs-link" eid="options.stats.link" onClick={() => onLink(provider)}>
            Link
          </Act>
        )}
      </p>
    );
  }
  if (read.rows.length === 0) return null;
  // The newest row of each stat.
  const newest = new Map<string, StatRow>();
  for (const row of read.rows) if ((newest.get(row.stat)?.ts_event ?? -Infinity) < row.ts_event) newest.set(row.stat, row);
  const shown = [...newest.values()].filter((row) => SHOWN.has(row.stat));
  const providers = new Set(shown.flatMap((row) => (row.provider === null ? [] : [row.provider])));
  const who = (row: StatRow) => providerName(row.provider ?? "");
  const value = (stat: string) => {
    const price = newest.get(stat)?.price;
    return price == null ? null : Number(price);
  };
  const at = Math.max(...[...newest.values()].map((row) => row.ts_event)) / 1e6;
  const day = (ms: number) => new Date(ms).toLocaleDateString("en-CA", { timeZone: zone });
  // A day's figure is stamped at its UTC midnight, in New York the evening before.
  const stamp = at % 86_400_000 === 0 ? DAY.format(at) : day(at) === day(now) ? clockIn(zone)(at) : asOfIn(zone)(at / 1000);
  const tipOf = (cell: Cell, values: number[] | null) => {
    if (values === null) {
      const them = sources.filter((one) => !providers.has(one.provider) && serves(one, cell)).map((one) => one.provider).sort().map(providerName);
      return `${cell.says}\n${them.length > 0 ? `${and.format(them)} ${them.length === 1 ? "serves" : "serve"} ${cell.name}` : `No provider serves ${cell.name}`}`;
    }
    const lines = [cell.says];
    if (cell.stats[0] === "iv_rank") {
      const [low, high] = [value("iv_low_52w"), value("iv_high_52w")];
      if (low !== null && high !== null) lines.push(`52-week low ${pct(low)} · high ${pct(high)}`);
    }
    if (cell.stats.length === 2) lines.push(`Calls ${cell.shown(values[0]!)} · Puts ${cell.shown(values[1]!)}`);
    const derived = cell.stats.find((stat) => newest.get(stat)?.computed.includes("price"));
    lines.push(derived ? derivedFrom(derived, who(newest.get(derived)!), (stat) => newest.has(stat)) : `Stated by ${who(newest.get(cell.stats[0]!)!)}`);
    return lines.join("\n");
  };
  return (
    <div className="oxs" role="group" aria-label="Option statistics" data-eid="options.stats">
      {CELLS.map((cell) => {
        const parts = cell.stats.map(value);
        // A total is shown only whole: one side missing is no total.
        const values = parts.every((one) => one !== null) ? (parts as number[]) : null;
        return (
          <span key={cell.label} className="oxs-cell" tabIndex={0} data-eid="options.stat" data-stat={cell.stats.join(" ")} data-none={values === null || undefined} data-tip={tipOf(cell, values)} data-tip-side="bottom">
            <span className="oxs-l">{cell.label}</span>
            <span className="oxs-v">{values === null ? "—" : cell.shown(values.reduce((sum, one) => sum + one, 0))}</span>
          </span>
        );
      })}
      <span className="oxs-via" data-eid="options.stats.via">
        {and.format([...[...providers].map(providerName).sort(), ...(shown.some((row) => row.computed.includes("price")) ? ["Taji"] : [])])} · {stamp}
      </span>
    </div>
  );
}
