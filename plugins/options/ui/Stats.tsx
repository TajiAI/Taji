// The head's option statistics for the underlying, in Barchart's order: IV, IV Rank, IV Pctl, HV, P/C Vol, P/C OI, Opt Vol
// and OI, then the providers and stamp once at the end. One `statistics` read, unranged: each stat from the best-ranked
// linked provider holding it, each row naming it; it is asked only while a linked, on provider states some figure
// (`data/coverage` `fills.statistics`), else the strip is the readiness line naming who would. Each figure's tip defines
// it and says which provider stated it or whose statements the kernel derived it from; a figure missing is `—`, its tip
// naming who serves it.
import { classOf } from "@taji/kit/state/item";
import { asOfIn, clockIn } from "@taji/kit/state/time";
import { compact } from "@taji/kit/desk/figures";
import { named } from "@taji/kit/link/forms";
import { linkForm, needOn, turnedOff, type SourceCoverage } from "@taji/kit/connections/readiness";
import { refusalLine } from "@taji/kit/trade/refusal";
import Act from "@taji/kit/ui/Act";
import { Refused, useDisplayTz, useNode, useProduct, type LinkNode } from "@taji/plugin";
import { openLink, openView } from "@taji/plugin/window";

/** One `statistics` Arrow row, as far as the strip reads it: `price` the figure, `computed` `["price"]` where the kernel
 *  derived it, `provider` whose row it is. */
export type StatRow = { stat: string; price: string | null; ts_event: number; computed: string[]; provider: string | null };
/** `get/statistics`' answer: its rows. */
export type StatRead = { rows: StatRow[] };
/** A provider's `data/coverage` row on the underlying's class, its `fills` the stats it states. */
export type StatSource = Pick<SourceCoverage, "provider" | "linked"> & { fills: string[] };

/** `inputs`: a derived figure's, what the kernel derives it from off one provider (`taji-brokerage` `derived.rs`). */
type Cell = { label: string; name: string; says: string; stats: string[]; inputs?: string[]; shown: (n: number) => string };
const pct = (n: number) => `${(n * 100).toFixed(1)}%`;
const whole = (n: number) => n.toFixed(0);
const ratio = (n: number) => n.toFixed(2);
const count = (n: number) => compact(n)!;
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
/** Every stat the strip shows: a provider stating none of them serves it nothing. */
const SHOWN = new Set(CELLS.flatMap((cell) => cell.stats));
const states = (source: StatSource) => source.fills.some((stat) => SHOWN.has(stat));
/** Whether `source` serves `cell`: it states the cell's stats, or every input the kernel derives it from. */
const serves = (source: StatSource, cell: Cell) => [cell.stats, cell.inputs ?? []].some((need) => need.length > 0 && need.every((stat) => source.fills.includes(stat)));
const and = new Intl.ListFormat("en", { type: "conjunction" });

/** How the kernel came by a derived figure off `who`'s statements, in words. */
function derivedFrom(stat: string, who: string, has: (stat: string) => boolean): string {
  const whose = who.endsWith("s") ? `${who}'` : `${who}'s`;
  if (stat === "iv_rank") return has("iv_high_52w") && has("iv_low_52w") ? `From ${whose} stated 52-week range` : `From ${whose} daily IV over 252 sessions`;
  if (stat === "iv_percentile") return `From ${whose} daily IV over 252 sessions`;
  if (stat === "put_call_volume") return `From ${whose} call and put volume`;
  return `From ${whose} call and put open interest`;
}

/** The strip over the kernel's `read` (null before it is read) and each provider's `sources` row on the class. */
export function Strip({ read, sources, off, zone, now, onLink }: { read: StatRead | null; sources: StatSource[]; off: ReadonlySet<string>; zone: string; now: number; onLink: (provider: string) => void }) {
  if (read === null) {
    if (sources.some((one) => one.linked && !off.has(one.provider) && states(one))) return null;
    const would = sources.filter((one) => states(one) && (!one.linked || off.has(one.provider))).map((one) => one.provider).sort();
    if (would.length === 0) return null;
    return (
      <p className="oxs oxs-need" data-eid="options.stats.need">
        <span>{needOn({ product: "statistics", span: "now", providers: would }, null, off)}</span>
        <Act className="oxs-link" eid="options.stats.link" onClick={() => onLink(would[0]!)}>
          Link
        </Act>
      </p>
    );
  }
  if (read.rows.length === 0) return null;
  // The newest row of each stat.
  const newest = new Map<string, StatRow>();
  for (const row of read.rows) if ((newest.get(row.stat)?.ts_event ?? -Infinity) < row.ts_event) newest.set(row.stat, row);
  const shown = [...newest.values()].filter((row) => SHOWN.has(row.stat));
  const providers = new Set(shown.flatMap((row) => (row.provider === null ? [] : [row.provider])));
  const who = (row: StatRow) => named(row.provider ?? "");
  const value = (stat: string) => {
    const price = newest.get(stat)?.price;
    return price == null ? null : Number(price);
  };
  const at = Math.max(...[...newest.values()].map((row) => row.ts_event)) / 1e6;
  const day = (ms: number) => new Date(ms).toLocaleDateString("en-CA", { timeZone: zone });
  const stamp = day(at) === day(now) ? clockIn(zone)(at) : asOfIn(zone)(at / 1000);
  const tipOf = (cell: Cell, values: number[] | null) => {
    if (values === null) {
      const them = sources.filter((one) => !providers.has(one.provider) && serves(one, cell)).map((one) => one.provider).sort().map(named);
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
        via {and.format([...providers].map(named).sort())} · {stamp}
      </span>
    </div>
  );
}

/** The strip for `underlying`, an item: the kernel's read and the coverage its readiness comes from. */
export default function Stats({ underlying }: { underlying: string }) {
  const cls = classOf(underlying);
  const coverage = useNode<{ data: SourceCoverage[] }>("data/coverage").data;
  const link = useNode<LinkNode>("link").data;
  const forms = useNode<{ forms: { plugin: string; form: string }[] }>("link/forms").data?.forms;
  const zone = useDisplayTz();
  const off = turnedOff(link);
  const sources = (coverage?.data ?? []).filter((row) => row.class === cls).map((row) => ({ provider: row.provider, linked: row.linked, fills: row.fills?.statistics ?? [] }));
  const served = sources.some((one) => one.linked && !off.has(one.provider) && states(one));
  const read = useProduct<StatRead>("statistics", served ? `symbols=${encodeURIComponent(underlying)}` : null);
  if (read.error)
    return (
      <p className="oxs oxs-need" data-eid="options.stats.refused">
        {read.error instanceof Refused ? refusalLine(read.error.status, read.error.body) : read.error.message}
      </p>
    );
  const onLink = (provider: string) => {
    const form = linkForm(provider, off, forms);
    if (form) openLink(form);
    else openView("connections");
  };
  return <Strip read={served ? (read.data ?? null) : null} sources={sources} off={off} zone={zone} now={Date.now()} onLink={onLink} />;
}
