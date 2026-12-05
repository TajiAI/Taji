// What each provider's data is, per class, as a comparison sheet: what it
// costs, how far back each kind of history reaches, how fresh each live feed
// arrives, and which reference sets it carries. `data/coverage` names what is
// offered; `data/coverage/<class>` dates each history; `data/freshness` times
// a linked feed. A cell is null where the provider offers nothing.
import type { Coverage } from "../data/model";
import type { FreshRow } from "@taji/kit/connections/fresh";
import type { DataRow } from "./model";
import { lagWords } from "@taji/kit/connections/fresh";

export type DataCell = { text: string; linked: boolean } | null;
type DataFacet = { id: string; label: string; cells: Record<string, DataCell> };
type DataSheet = { providers: string[]; groups: [string, DataFacet[]][] };

export const HISTORY: [string, string, string | null][] = [
  ["Daily bars", "bars", "D"],
  ["Minute bars", "bars", "1m"],
  ["Trades", "trades", null],
  ["Quotes", "quotes", null],
  ["Order book", "depth", null],
];
export const LIVE: [string, string][] = [
  ["Bars", "bars"],
  ["Trades", "trades"],
  ["Quotes", "quotes"],
  ["Order book", "depth"],
  ["Imbalance", "imbalance"],
  ["Trading status", "status"],
];
export const REFERENCE: [string, string][] = [
  ["Fundamentals", "fundamentals"],
  ["Earnings", "earnings"],
  ["News", "news"],
  ["Corporate actions", "corporate_actions"],
  ["Option chains", "chains"],
  ["Screener", "screener"],
  ["Statistics", "statistics"],
  ["Profile and stats", "details"],
  ["Filings", "filings"],
  ["Filing sections", "filing_sections"],
  ["Insider trades", "insider_trades"],
  ["Institutional holdings", "holdings"],
  ["Ownership stakes", "ownership_stakes"],
  ["Executive pay", "executive_comp"],
];

const year = (date: string | null | undefined): string | null => (date ? date.slice(0, 4) : null);

/** How far back a provider's history of one kind reaches: bars off the row's depth, the rest where the class sheet dates it. */
function reach(row: DataRow, cov: Coverage | undefined, product: string, granularity: string | null): string | null {
  if (product === "bars") {
    const depth = row.depth[granularity ?? ""];
    if (!depth) return null;
    return "since_utc" in depth ? `Since ${new Date(depth.since_utc * 1000).getUTCFullYear()}` : `Last ${depth.rolling_days} days`;
  }
  const dated = cov?.rows.find((one) => one.product === product && one.granularity === granularity);
  const from = year(dated?.sources.find((one) => one.source === row.provider)?.from ?? dated?.extend.find((one) => one.link === row.provider)?.from);
  return from && `Since ${from}`;
}

export function dataSheet(rows: DataRow[], cov: Coverage | undefined, fresh: FreshRow[], cls: string, order: string[], only: string | null): DataSheet {
  const here = rows
    .filter((row) => row.class === cls && row.offered_data && (row.serves || row.offered_data.history.length + row.offered_data.live.length + row.offered_data.realtime.length > 0))
    .filter((row) => only === null || row.provider === only)
    .sort((a, b) => Number(b.linked) - Number(a.linked) || order.indexOf(a.provider) - order.indexOf(b.provider));
  const facet = (id: string, label: string, cell: (row: DataRow) => string | null): DataFacet => ({
    id,
    label,
    cells: Object.fromEntries(
      here.map((row) => {
        const text = cell(row);
        return [row.provider, text === null ? null : { text, linked: row.linked }];
      }),
    ),
  });
  const lagOf = (row: DataRow, product: string): number | undefined =>
    fresh.find((one) => one.class === cls && one.product === product)?.sources.find((one) => one.source === row.provider)?.lag_s;

  const access = [
    facet("cost", "Cost", (row) => (row.cost === "free" ? "Free" : row.cost === "metered" ? "Pay per use" : row.cost)),
    facet("rate", "Requests", (row) => (row.rate_per_min ? `${row.rate_per_min.toLocaleString("en-US")} / min` : null)),
  ];
  const history = HISTORY.map(([label, product, granularity]) =>
    facet(`history.${product}${granularity ? `.${granularity}` : ""}`, label, (row) => {
      const has = granularity
        ? row.offered_data!.history.includes("bars") && row.intervals.includes(granularity)
        : row.offered_data!.history.includes(product);
      if (!has) return null;
      return reach(row, cov, product, granularity) ?? "Offered";
    }),
  );
  const live = LIVE.map(([label, product]) =>
    facet(`live.${product}`, label, (row) => {
      const offered = row.offered_data!;
      if (offered.live.includes(product)) {
        const lag = row.linked ? lagOf(row, product) : undefined;
        return lag === undefined ? "Streamed" : lagWords(lag);
      }
      return offered.realtime.includes(product) ? "Snapshot" : null;
    }),
  );
  const reference = REFERENCE.map(([label, product]) =>
    facet(`ref.${product}`, label, (row) => (row.offered_data!.history.includes(product) ? "" : null)),
  );
  const drawn = (facets: DataFacet[]) => facets.filter((one) => Object.values(one.cells).some((cell) => cell !== null));
  const groups: [string, DataFacet[]][] = [
    ["Access", drawn(access)],
    ["History", drawn(history)],
    ["Live", drawn(live)],
    ["Reference", drawn(reference)],
  ];
  return { providers: here.map((row) => row.provider), groups: groups.filter(([, facets]) => facets.length) };
}
