// Insider trades scenes over Quillpoint Systems (QLPT): `get/insider_trades` rows on the kernel's columns
// (`taji_brokerage::reference`), the kernel's figures (value, holdings change, return since, cluster, the `summary`)
// stated as it would serve them.
import type { Kit } from "./filings";
import type { Scene, Tree } from "./scenes";

const SYMBOL = "QLPT";
const ISSUER = "1987654";
const NAME = "Quillpoint Systems Inc.";
/** QLPT's close at the read, which the kernel's `return_since` reads. */
const LAST = 262.4;

/** An insider: SEC's reporting-owner CIK, the role the form states, and its relationship boxes. */
export type Person = { name: string; cik: string; role: string; officer?: true; director?: true; ten_percent?: true };
const OKAFOR: Person = { name: "Marisol Okafor", cik: "2001001", role: "Chief Executive Officer", officer: true, director: true };
const LINDQVIST: Person = { name: "Dev Lindqvist", cik: "2001002", role: "Chief Financial Officer", officer: true };
export const HALVORSEN: Person = { name: "Priya Halvorsen", cik: "2001003", role: "Director", director: true };
const WHITFIELD: Person = { name: "Tomas Whitfield", cik: "2001004", role: "Director", director: true };
const SZABO: Person = { name: "Hana Szabo", cik: "2001005", role: "General Counsel", officer: true };
const OSTRAVA: Person = { name: "Ostrava Capital Partners", cik: "2001006", role: "10% owner", ten_percent: true };

const KIND = { P: "buy", S: "sell", A: "award", M: "exercise", F: "tax", G: "gift" } as const;
let n = 0;
/** A Form 4 line filed two days after `date`: `shares` signed, the kernel's value, holdings change and return since at `last`. */
export function trade(
  date: string,
  who: Person,
  code: keyof typeof KIND,
  shares: number,
  price: number | null,
  owned: number,
  more: { plan?: boolean; cluster?: boolean; symbol?: string; issuer?: string; name?: string; last?: number } = {},
) {
  const accession = `000${who.cik}-${date.slice(2, 4)}-${String(++n).padStart(6, "0")}`;
  const filed = new Date(Date.parse(`${date}T00:00:00Z`) + 2 * 86_400_000).toISOString().slice(0, 10);
  return {
    accession,
    line: 1,
    issuer_cik: more.issuer ?? ISSUER,
    issuer_name: more.name ?? NAME,
    symbol: more.symbol ?? SYMBOL,
    knowable_utc: Date.parse(`${filed}T21:30:00Z`) / 1000,
    filed,
    form: "4",
    insider_name: who.name,
    insider_cik: who.cik,
    insider_role: who.role,
    director: who.director ?? false,
    officer: who.officer ?? false,
    ten_percent: who.ten_percent ?? false,
    date,
    code,
    kind: KIND[code],
    security: "Common Stock",
    derivative: code === "M",
    shares: String(shares),
    price: price === null ? null : price.toFixed(2),
    value: price === null ? null : (shares * price).toFixed(2),
    owned_after: String(owned),
    direct: true,
    plan_10b5_1: more.plan ?? false,
    pct_holdings_change: ((shares / (owned - shares)) * 100).toFixed(2),
    return_since: price === null ? null : (((more.last ?? LAST) / price - 1) * 100).toFixed(2),
    cluster: more.cluster ?? false,
    url: `https://www.sec.gov/Archives/edgar/data/${more.issuer ?? ISSUER}/${accession.replaceAll("-", "")}/`,
  };
}
type Row = ReturnType<typeof trade>;

/** QLPT's open-market trades, newest first; the first four a cluster buy, two of them on one day. */
const OPEN = [
  trade("2026-09-11", HALVORSEN, "P", 12_000, 241.3, 58_400, { cluster: true }),
  trade("2026-09-09", WHITFIELD, "P", 5_000, 238.75, 21_000, { cluster: true }),
  trade("2026-09-09", SZABO, "P", 1_500, 239.1, 42_700, { cluster: true }),
  trade("2026-09-04", OKAFOR, "P", 20_000, 236.1, 412_000, { cluster: true }),
  trade("2026-08-20", LINDQVIST, "S", -8_000, 252.4, 96_500, { plan: true }),
  trade("2026-06-15", SZABO, "S", -3_500, 228.9, 41_200, { plan: true }),
  trade("2026-05-12", OSTRAVA, "S", -150_000, 219.5, 6_850_000),
  trade("2026-03-03", OKAFOR, "P", 10_000, 201.2, 392_000),
  trade("2025-11-18", LINDQVIST, "S", -6_000, 214, 104_500, { plan: true }),
];
const ALL = [
  ...OPEN,
  trade("2026-02-27", OKAFOR, "A", 40_000, null, 382_000),
  trade("2026-02-27", LINDQVIST, "F", -4_100, 199.8, 110_500),
  trade("2025-12-19", WHITFIELD, "G", -1_000, null, 16_000),
].sort((a, b) => b.date.localeCompare(a.date));

/** Open-market `rows`' figures, as the kernel sums them (a sell's value negative). */
function figures(rows: Row[]) {
  const sum = (list: Row[]) => list.reduce((s, one) => s + Number(one.value), 0);
  const buys = rows.filter((one) => one.code === "P");
  const sells = rows.filter((one) => one.code === "S");
  return {
    buys: sum(buys).toFixed(2),
    sells: sum(sells).toFixed(2),
    net_shares: String(rows.reduce((s, one) => s + Number(one.shares), 0)),
    net_value: sum(rows).toFixed(2),
    buyers: new Set(buys.map((one) => one.insider_cik)).size,
    sellers: new Set(sells.map((one) => one.insider_cik)).size,
  };
}
/** The kernel's `summary` for QLPT at 2026-09-30: nets over 3, 6 and 12 months, the last 8 quarters oldest first. */
const SUMMARY = (() => {
  const since = (months: number) => {
    const at = new Date("2026-09-30T00:00:00Z");
    at.setUTCMonth(at.getUTCMonth() - months);
    return at.toISOString().slice(0, 10);
  };
  const within = (months: number) => figures(OPEN.filter((one) => one.date > since(months)));
  const year = within(12);
  const quarters = ["2024-10", "2025-01", "2025-04", "2025-07", "2025-10", "2026-01", "2026-04", "2026-07"].map((start) => {
    const [y, m] = start.split("-").map(Number) as [number, number];
    const end = m === 10 ? `${y + 1}-01` : `${y}-${String(m + 3).padStart(2, "0")}`;
    return { quarter: `${y}Q${(m + 2) / 3}`, ...figures(OPEN.filter((one) => one.date >= start && one.date < end)) };
  });
  return { [SYMBOL]: { net_value_3m: within(3).net_value, net_value_6m: within(6).net_value, net_value_12m: year.net_value, buyers_12m: year.buyers, sellers_12m: year.sellers, cluster_buyers: 4, quarters } };
})();

/** Priya Halvorsen's trades in every company she files for. */
const PERSON = [
  OPEN[0]!,
  trade("2026-08-27", HALVORSEN, "P", 4_000, 61.15, 22_000, { symbol: "CRLG", issuer: "1870011", name: "Coral Ledger Corp.", last: 66.8 }),
  trade("2026-05-19", { ...HALVORSEN, role: "Chair of the audit committee" }, "S", -2_500, 47.4, 9_800, { symbol: "MDWF", issuer: "1870012", name: "Meadowfield Holdings Inc.", last: 44.1, plan: true }),
  trade("2025-12-08", HALVORSEN, "P", 6_000, 52.9, 18_000, { symbol: "CRLG", issuer: "1870011", name: "Coral Ledger Corp.", last: 66.8 }),
];

const NOT_SERVED = { status: 501, body: { error: "not_served", product: "insider_trades", class: "equity", skipped: [], reason: "" } };

/** The insider reads' keys, as the window asks them. */
export const insidersKey = (query: string) => `get/insider_trades?${query}`;

export function ownershipScenes({ book, base, desk }: Kit): Scene[] {
  const tree: Tree = {
    ...base(SYMBOL, "Quillpoint Systems Inc."),
    // Any other pick: every line, with the symbol's summary.
    "get/insider_trades": { rows: ALL, summary: SUMMARY },
    [insidersKey(`symbols=equity:${SYMBOL}&kinds=buy,sell`)]: { rows: OPEN, summary: SUMMARY },
    [insidersKey(`class=equity&insider=${HALVORSEN.cik}`)]: { rows: PERSON },
  };
  const view = `desk/${desk}/chart/1/view`;
  const held = tree[view] as { settings?: object };
  const marked = { ...tree, [view]: { ...held, settings: { ...held.settings, events_insiders: true } } };
  const scene = (id: string, title: string, press: string[], more: Partial<Scene> = {}): Scene => ({ id, title, url: "?view=desk", book, tree, width: 1600, press: ["Metrics", ...press], ...more });
  return [
    scene(
      "insiders-page",
      "Insider trades on QLPT: net value over 3, 6 and 12 months, buyers vs sellers, the cluster-buy badge; net open-market value by quarter, net selling quarters in red; the trades with holdings change, return since, 10b5-1 and Form 4 links; Open-market picked",
      ["Insider trades"],
    ),
    scene("insiders-stalled", "Insider trades on QLPT while `get/insider_trades` is unanswered: the filters and the trades table's head, no rows", ["Insider trades"], { stall: { "get/insider_trades": Infinity } }),
    scene("insiders-person", "One insider's trades in every company she files for: a director clicked in QLPT's trades", ["Insider trades", "Priya Halvorsen"]),
    {
      id: "insiders-chart-markers",
      title: "Chart settings › Events › Insider trades on: open-market buys (B) and sells (S) on their trade dates; a buy clicked: insider, role, shares, value",
      url: "?view=desk",
      tree: marked,
      book,
      press: ["Insider buy, Priya Halvorsen"],
    },
    scene("insiders-unserved", "Insider trades when nothing linked serves them: the empty state", ["Insider trades"], { unread: { "get/insider_trades": NOT_SERVED } }),
  ];
}
