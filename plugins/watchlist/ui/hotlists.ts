// The hotlists, each asked of `get/screener` by its id; the
// kernel names the provider and its scan (`products::HOTLISTS`), and refuses a list no linked provider ranks.
import { rowOf } from "@taji/kit/screener/rows";
import { specOf } from "@taji/kit/chart/instrument";
import { classOf } from "@taji/kit/state/item";
import type { LinkNode } from "@taji/plugin";
import type { WatchRow } from "@taji/kit/desk/rows";

/** The Sources: each region's countries in its order, each country's pills (its exchanges; USA alone leads with
 *  an all-exchanges pill). */
export const REGIONS: [region: string, countries: [country: string, pills: string[]][]][] = [
  ["North America", [["USA", ["US Exchanges", "NASDAQ", "NYSE", "NYSE ARCA", "OTC"]], ["Canada", ["CSE", "NEO", "TSX", "TSXV"]]]],
  [
    "Europe",
    [
      ["Austria", ["VIE"]], ["Belgium", ["EURONEXTBRU"]], ["Bulgaria", ["BSESOF"]], ["Switzerland", ["BX", "SIX"]], ["Croatia", ["ZSE"]],
      ["Cyprus", ["CSECY"]], ["Czech Republic", ["PSECZ"]], ["Germany", ["DUS", "FWB", "HAM", "HAN", "LS", "LSX", "MUN", "SWB", "TRADEGATE", "XETR"]],
      ["Denmark", ["OMXCOP"]], ["Estonia", ["OMXTSE"]], ["Spain", ["BME"]], ["Finland", ["OMXHEX"]], ["France", ["EURONEXTPAR"]],
      ["Greece", ["ATHEX"]], ["Hungary", ["BET"]], ["Ireland", ["EURONEXTDUB"]], ["Iceland", ["OMXICE"]], ["Italy", ["EUROTLX", "MIL"]],
      ["Lithuania", ["OMXVSE"]], ["Latvia", ["OMXRSE"]], ["Luxembourg", ["LUXSE"]], ["Netherlands", ["EURONEXTAMS"]], ["Norway", ["EURONEXTOSE"]],
      ["Poland", ["GPW", "NEWCONNECT"]], ["Portugal", ["EURONEXTLIS"]], ["Serbia", ["BELEX"]], ["Russia", ["RUS"]], ["Romania", ["BVB"]],
      ["Sweden", ["NGM", "OMXSTO"]], ["Slovenia", ["LJSE"]], ["Slovakia", ["BSSE"]], ["Turkey", ["BIST"]], ["United Kingdom", ["AQUIS", "LSE", "LSIN"]],
    ],
  ],
  [
    "Middle East / Africa",
    [
      ["UAE", ["ADX", "DFM"]], ["Bahrain", ["BAHRAIN"]], ["Egypt", ["EGX"]], ["Israel", ["TASE"]], ["Kenya", ["NSEKE"]], ["Kuwait", ["KSE"]],
      ["Morocco", ["CSEMA"]], ["Nigeria", ["NSENG"]], ["Qatar", ["QSE"]], ["Saudi Arabia", ["TADAWUL"]], ["Tunisia", ["BVMT"]], ["South Africa", ["JSE"]],
    ],
  ],
  [
    "Mexico and South America",
    [["Argentina", ["BYMA"]], ["Brazil", ["BMFBOVESPA"]], ["Chile", ["BCS"]], ["Colombia", ["BVC"]], ["Mexico", ["BIVA", "BMV"]], ["Peru", ["BVL"]], ["Venezuela", ["BVCV"]]],
  ],
  [
    "Asia / Pacific",
    [
      ["Australia", ["ASX"]], ["Bangladesh", ["DSEBD"]], ["China", ["SSE", "SZSE"]], ["Hong Kong", ["HKEX"]], ["Indonesia", ["IDX"]],
      ["India", ["BSE", "NSE"]], ["Japan", ["NAG", "TSE"]], ["South Korea", ["KRX"]], ["Sri Lanka", ["CSELK"]], ["Malaysia", ["MYX"]],
      ["New Zealand", ["NZX"]], ["Philippines", ["PSE"]], ["Pakistan", ["PSX"]], ["Singapore", ["SGX"]], ["Thailand", ["SET"]],
      ["Taiwan", ["TPEX", "TWSE"]], ["Vietnam", ["HNX", "HOSE", "UPCOM"]],
    ],
  ],
];
const COUNTRIES = REGIONS.flatMap(([, countries]) => countries);
/** A market pill: an exchange's code, or USA's US Exchanges. */
export type Pill = string;

/** The country whose pill `pill` is; an unknown pill is USA's. */
export const countryOf = (pill: Pill): [string, string[]] => COUNTRIES.find(([, pills]) => pills.includes(pill)) ?? COUNTRIES[0]!;
export const isPill = (pill: unknown): pill is Pill => COUNTRIES.some(([, pills]) => pills.includes(pill as string));

export const LISTS = [
  "Volume Gainers",
  "Percent Change Gainers",
  "Percent Change Losers",
  "Percent Range Gainers",
  "Percent Range Losers",
  "Gap Gainers",
  "Gap Losers",
  "Percent Gap Gainers",
  "Percent Gap Losers",
] as const;
export type Hotlist = (typeof LISTS)[number];

/** A list's id on the wire: `get/screener?list=`, which the kernel asks of a linked provider's own ranked scan
 *  (`products::HOTLISTS`); a list no provider ranks answers 501 `not_served`. */
export const listId = (list: Hotlist): string => list.toLowerCase().replace(/ /g, "_");

const ALL: Pill = "US Exchanges";

export const UNSERVED = "No linked provider ranks this list";
export const UNLINKED = "Link a provider in Connections to see this list";
export const ALL_OFF = "Every linked provider's data is off: turn one on in Connections to see this list";

/** What a list no serving provider ranks says (`not_served`): with nothing linked, where to link one; with every linked
 *  provider switched off (`dataOn`), where to turn one on. */
export function unservedLine(link: Pick<LinkNode, "venues" | "data"> | undefined): string {
  if (link === undefined) return UNSERVED;
  const data = (link.data ?? {}) as Record<string, { enabled?: boolean } | null | undefined>;
  const linked = new Set([...Object.keys(link.venues ?? {}), ...Object.keys(data).filter((key) => data[key])]);
  if (linked.size === 0) return UNLINKED;
  return [...linked].every((key) => data[key]?.enabled === false) ? ALL_OFF : UNSERVED;
}

/** The hotlist holds 20. */
const ROWS = 20;

/** The `screener` query for `list` on `pill`: its id, 20 (a provider's own default may be fewer), and the
 *  pill as its market but for US Exchanges, every US listing. */
export function queryOf(list: Hotlist, pill: Pill): string {
  return String(new URLSearchParams({ class: "equity", list: listId(list), limit: String(ROWS), ...(pill === ALL ? {} : { market: pill }) }));
}

/** The answer's first 20 rows in the provider's rank, as watchlist rows: what the scan states, every other figure null. Null when it holds none. */
export function hotRows(answer: unknown, list: Hotlist): WatchRow[] | null {
  const rows = (answer as { rows?: unknown } | null)?.rows;
  if (!Array.isArray(rows)) return null;
  const raws = rows.filter((raw): raw is Record<string, unknown> => !!raw && typeof raw === "object");
  // One answer may hold several lists, each row naming its own in the `list` column: the list's rows, none when
  // it holds none of them; an answer naming no row's list is the list's whole.
  const id = listId(list);
  const tagged = raws.some((raw) => typeof raw.list === "string");
  const seen = new Set<string>();
  const out = (tagged ? raws.filter((raw) => raw.list === id) : raws).flatMap((raw) => {
    const one = rowOf(raw);
    if (!one || seen.has(one.item)) return [];
    seen.add(one.item);
    const n = (v: unknown) => (typeof v === "number" ? v : null);
    const change = raw.change == null ? null : Number(raw.change);
    return [
      {
        symbol: one.item,
        class: classOf(one.item),
        instrument: specOf(null),
        last: n(one.values.price),
        prev_close: null,
        change: change !== null && Number.isFinite(change) ? change : null,
        change_pct: n(one.values.chg),
        volume: n(one.values.vol),
        session_close: null,
        ext_change: null,
        ext_change_pct: null,
        source: null,
        refused: null,
        added: [],
      },
    ];
  });
  return out.length ? out.slice(0, ROWS) : null;
}
