// SEC filings as the kernel serves them: `get/filings` rows (a filing, a full-text hit) and `get/filing_sections` rows (a
// filing's contents, a section's text, a 10-K's risk factors changed), `taji_brokerage::reference`'s columns. Every field
// is the kernel's; the window only places it.
import type { RowsBody } from "../state/rows";

export type Filing = {
  accession: string;
  cik: string;
  company: string | null;
  symbols: string[];
  /** SEC acceptance, UTC seconds. */
  knowable_utc: number;
  filed: string | null;
  period: string | null;
  form: string;
  title: string | null;
  /** 8-K item codes. */
  items: string[];
  /** The item codes the kernel flags as warnings (4.02 non-reliance, 5.02 departures). */
  flags: string[];
  url: string | null;
  /** The event the kernel groups the filing under. */
  event_kind: "earnings" | "corporate" | null;
  event_title: string | null;
  /** The event's identity: its accession (corporate), its filer's quarter (earnings). */
  event_id: string | null;
  snippet_before: string | null;
  snippet_hit: string | null;
  snippet_after: string | null;
};

/** A section: in the contents `text` null; read alone its text (null where extraction failed); `item1a-changes` the
 *  paragraphs `added` and `removed` against `prior_filed`'s 10-K. */
export type Section = {
  accession: string;
  id: string;
  title: string;
  level: number | null;
  text: string | null;
  added: string[];
  removed: string[];
  prior_accession: string | null;
  prior_filed: string | null;
};

/** The kernel's id of a 10-K's risk factors changed. */
export const CHANGES = "item1a-changes";

/** The rows of a `useRows` answer; none for a refusal or no answer yet. */
export const rowsOf = <T>(answer: RowsBody | undefined): T[] => (answer?.rows ?? []) as T[];

/** Who served an answer: its rows' own providers, each once in their order, else the answer's (`RowsBody.provider`, a JSON
 *  object by item where several served it). */
export function providersOf(answer: Partial<RowsBody> | undefined): string[] {
  const own = (answer?.rows ?? []).map((row) => row.provider).filter((one) => typeof one === "string");
  const { provider } = answer ?? {};
  const all = own.length ? own : provider?.startsWith("{") ? Object.values(JSON.parse(provider) as Record<string, unknown>).flat() : [provider];
  return [...new Set(all.filter((one) => typeof one === "string"))];
}

/** A search's count of every hit, its `summary.total` (one part, keyed by its symbol or `""`). */
export function totalOf(answer: RowsBody | undefined): number | null {
  const total = Object.values(answer?.summary ?? {})[0]?.total;
  return typeof total === "number" ? total : null;
}

/** A read's `summary` under `key` (a symbol, `""` a symbol-less read's), as `T`. */
export const summaryOf = <T>(answer: RowsBody | undefined, key: string): T | undefined => answer?.summary?.[key] as T | undefined;

/** The items the kernel flags across an event's filings, each once. */
export const flagsOf = (filings: Filing[]) => [...new Set(filings.flatMap((filing) => filing.flags))];

/** SEC's 8-K item names (Form 8-K, General Instructions B). */
export const ITEMS: Record<string, string> = {
  "1.01": "Material agreement",
  "1.02": "Agreement terminated",
  "2.01": "Acquisition or disposition",
  "2.02": "Results of operations",
  "2.03": "New obligation",
  "2.05": "Exit costs",
  "2.06": "Impairment",
  "3.01": "Delisting notice",
  "4.01": "Auditor change",
  "4.02": "Non-reliance on prior financials",
  "5.02": "Officers or directors",
  "5.03": "Bylaws amended",
  "5.07": "Shareholder vote",
  "7.01": "Reg FD disclosure",
  "8.01": "Other events",
  "9.01": "Exhibits",
};

const DAY = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric", year: "numeric", timeZone: "UTC" });
const STAMP = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric", year: "numeric", hour: "numeric", minute: "2-digit", timeZone: "America/New_York", timeZoneName: "short" });

/** `Aug 6, 2026` off a `YYYY-MM-DD`. */
export const dayWords = (date: string) => DAY.format(Date.parse(`${date}T00:00:00Z`));
/** SEC's acceptance in New York time. */
export const acceptedWords = (utc: number) => STAMP.format(utc * 1000);

/** The document name for a form. */
export function formName(form: string): string {
  return { "10-K": "Annual report", "10-Q": "Quarterly report", "8-K": "Current report", "4": "Insider transaction", "DEF 14A": "Proxy statement", "SC 13G": "Passive stake", "SC 13D": "Active stake" }[form] ?? form;
}

/** A filing's title, its form's name where SEC states none beyond the form (`10-Q`, `FORM 4`). */
export function titleOf({ title, form }: Filing): string {
  const said = title?.trim().toUpperCase();
  return !said || said === form.toUpperCase() || said === `FORM ${form.toUpperCase()}` ? formName(form) : title!;
}

export type FilingEvent = { id: string; title: string; kind: "earnings" | "corporate"; filed: string; filings: Filing[] };

/** The events the kernel's rows group into, by `event_id` (titles repeat), in the rows' order; `kind` keeps one kind. */
export function groupEvents(rows: Filing[], kind: "earnings" | "corporate" | ""): FilingEvent[] {
  const events = new Map<string, FilingEvent>();
  for (const row of rows) {
    if (!row.event_kind || !row.event_title || !row.event_id || !row.filed || (kind && row.event_kind !== kind)) continue;
    const held = events.get(row.event_id);
    if (held) held.filings.push(row);
    else events.set(row.event_id, { id: row.event_id, title: row.event_title, kind: row.event_kind, filed: row.filed, filings: [row] });
  }
  return [...events.values()];
}

export type TradeKind = "buy" | "sell" | "award" | "exercise" | "tax" | "gift" | "other";

/** One Form 3, 4 or 5 table line, `taji_brokerage::reference` `insider_trades`: decimals as text, a disposal's `shares`
 *  and `value` negative. */
export type Trade = {
  accession: string;
  line: number;
  issuer_cik: string;
  /** The issuer's name as the form states it. */
  issuer_name: string | null;
  symbol: string | null;
  knowable_utc: number;
  filed: string | null;
  form: string;
  insider_name: string;
  insider_cik: string | null;
  insider_role: string | null;
  director: boolean | null;
  officer: boolean | null;
  ten_percent: boolean | null;
  date: string | null;
  code: string;
  kind: TradeKind | null;
  security: string | null;
  derivative: boolean | null;
  shares: string | null;
  price: string | null;
  value: string | null;
  owned_after: string | null;
  direct: boolean | null;
  plan_10b5_1: boolean | null;
  pct_holdings_change: string | null;
  return_since: string | null;
  /** Three or more insiders bought on the open market within 30 days. */
  cluster: boolean | null;
  url: string | null;
};

export type Shown =
  | { page: "filings"; symbol: string }
  | { page: "filings-all" }
  | { page: "holdings"; symbol: string }
  | { page: "fund"; cik: string; name: string }
  | { page: "funds" }
  | { page: "stakes"; symbol: string }
  | { page: "stakes-feed" }
  | { page: "insiders"; symbol: string }
  | { page: "insider"; cik: string; name: string }
  | { page: "insiders-feed" };
