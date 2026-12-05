// Fund holdings and ownership stakes scenes over Quillpoint Systems (QLPT): `get/holdings` and `get/ownership_stakes`
// rows on the kernel's columns (`taji_brokerage::reference`), the kernel's figures (value, change, status, % of shares
// out, % of class, the `summary`) stated as it would serve them; the funds directory and the market's latest 13Ds beside them.
import type { Kit } from "./filings";
import type { Scene, Tree } from "./scenes";

const SYMBOL = "QLPT";
const COMPANY = "Quillpoint Systems Inc.";
const CUSIP = "74839Q105";
const ISSUER_CIK = "0001987654";
const SHARES_OUT = 80_000_000;
const sec = (cik: string, n: number) => `https://www.sec.gov/Archives/edgar/data/${Number(cik)}/${cik}26${String(n).padStart(6, "0")}/`;

type Filer = { name: string; cik: string };
const filer = (name: string, cik: string): Filer => ({ name, cik });
const BLUEWATER = filer("Bluewater Index Trust", "0003001001");
const LARCHMONT = filer("Larchmont Ridge Partners", "0003001002");
const OSTRAVA = filer("Ostrava Capital Partners", "0002001006");
const KESTREL = filer("Kestrel Activist Partners", "0003001004");

const QUARTER = "2026-06-30";
const Q2_PRICE = 242.1;
/** A 13F line at the quarter's close: the kernel's value, change and status, % of portfolio and % of shares out. */
function holding(by: Filer, at: { symbol: string | null; cusip: string; issuer: string }, shares: number, change: number, status: string, price = Q2_PRICE, pctOfPortfolio = 0) {
  const before = shares - change;
  return {
    accession: `${by.cik}-26-000041`,
    filer_cik: by.cik,
    filer_name: by.name,
    quarter: QUARTER,
    knowable_utc: Date.parse("2026-08-14T04:00:00Z") / 1000,
    filed: "2026-08-13",
    symbol: at.symbol,
    cusip: at.cusip,
    issuer: at.issuer,
    class_title: "COM",
    put_call: null,
    principal: false,
    shares: String(shares),
    value: (shares * price).toFixed(2),
    change_shares: String(change),
    change_pct: status === "new" ? null : ((change / before) * 100).toFixed(2),
    status,
    pct_of_portfolio: pctOfPortfolio.toFixed(2),
    pct_of_shares_out: at.symbol === SYMBOL ? ((shares / SHARES_OUT) * 100).toFixed(2) : null,
  };
}
const QLPT = { symbol: SYMBOL, cusip: CUSIP, issuer: COMPANY };

/** QLPT's holders in its newest held quarter, the largest first. */
const HOLDERS = [
  holding(BLUEWATER, QLPT, 9_840_000, 210_000, "added"),
  holding(OSTRAVA, QLPT, 6_850_000, -150_000, "reduced"),
  holding(LARCHMONT, QLPT, 6_120_000, -480_000, "reduced"),
  holding(filer("Cedarline Asset Management", "0003001003"), QLPT, 3_410_000, 3_410_000, "new"),
  holding(filer("Northgate Teachers' Pension Fund", "0003001005"), QLPT, 2_980_000, 120_000, "added"),
  holding(KESTREL, QLPT, 2_400_000, 900_000, "added"),
  holding(filer("Fairhaven Quantitative", "0003001006"), QLPT, 1_950_000, 0, "unchanged"),
  holding(filer("Pinecrest Advisors", "0003001007"), QLPT, 0, -1_200_000, "sold_out"),
];
/** `summary.quarters`: every held quarter, the counts against the one before (null on the first). */
const QUARTERS = (
  [
    ["2024-09-30", "71.20", 812, null, null, null, null],
    ["2024-12-31", "72.05", 826, 44, 292, 240, 27],
    ["2025-03-31", "72.90", 841, 39, 301, 236, 25],
    ["2025-06-30", "73.60", 858, 46, 288, 249, 29],
    ["2025-09-30", "74.85", 879, 52, 310, 238, 31],
    ["2025-12-31", "76.10", 902, 55, 322, 229, 24],
    ["2026-03-31", "77.30", 921, 43, 305, 257, 26],
    [QUARTER, "78.40", 944, 48, 311, 262, 21],
  ] as const
).map(([quarter, institutional_pct, holders, fresh, added, reduced, sold_out]) => ({ quarter, institutional_pct, holders, new: fresh, added, reduced, sold_out }));
const SYMBOL_SUMMARY = { [SYMBOL]: { cusip: CUSIP, quarters: QUARTERS, latest_filed: "2026-08-14", published: "2026-08-31" } };

const stock = (symbol: string | null, cusip: string, issuer: string) => ({ symbol, cusip, issuer });
/** Larchmont's 13F-HR for the quarter: a line with no symbol for its CUSIP among them. */
const PORTFOLIO = [
  holding(LARCHMONT, stock("TNDR", "88653R102", "Tinder Robotics Inc."), 11_200_000, 0, "unchanged", 118.4, 8.95),
  holding(LARCHMONT, QLPT, 6_120_000, -480_000, "reduced", Q2_PRICE, 10.0),
  holding(LARCHMONT, stock("CRLG", "21872P104", "Coral Logistics Corp."), 14_500_000, 14_500_000, "new", 61.2, 5.99),
  holding(LARCHMONT, stock("HRBR", "41163K108", "Harborview Semiconductor Corp."), 2_650_000, 650_000, "added", 302.5, 5.41),
  holding(LARCHMONT, stock("MDWF", "58291A106", "Meadowfield Foods Inc."), 9_800_000, 2_100_000, "added", 46.3, 3.06),
  holding(LARCHMONT, stock(null, "02134X201", "Altona Health Systems Holdings"), 4_100_000, 4_100_000, "new", 88.75, 2.46),
  holding(LARCHMONT, stock("SLVM", "82811L105", "Silverline Mining Ltd."), 0, -3_300_000, "sold_out", 21.4, 0),
];
const FUND_SUMMARY = {
  "": {
    value: "14820000000",
    positions: 64,
    top10_pct: "48.60",
    turnover: "18.20",
    sectors: (
      [
        ["Technology", "34.10"],
        ["Industrials", "21.40"],
        ["Health care", "14.90"],
        ["Consumer", "12.20"],
        ["Financials", "9.80"],
        ["Other", "7.60"],
      ] as const
    ).map(([name, pct]) => ({ name, pct })),
  },
};

/** One reporting person of a 13D or 13G; `amends` the filer's original, `pct_of_class` null on a text-era filing. */
function stake(by: Filer, n: number, filed: string, form: string, event_date: string | null, shares: number | null, more: { purpose?: string; amends?: string } = {}) {
  const accession = `${by.cik}-${filed.slice(2, 4)}-${String(n).padStart(6, "0")}`;
  return {
    accession,
    issuer_cik: ISSUER_CIK,
    issuer_name: COMPANY,
    cusip: shares === null ? null : CUSIP,
    symbol: SYMBOL,
    knowable_utc: Date.parse(`${filed}T21:00:00Z`) / 1000,
    filed,
    form,
    filer_name: by.name,
    filer_cik: by.cik,
    event_date,
    shares: shares === null ? null : String(shares),
    pct_of_class: shares === null ? null : ((shares / SHARES_OUT) * 100).toFixed(2),
    active: form.includes("13D"),
    purpose: more.purpose ?? null,
    amends: more.amends ?? null,
    url: sec(by.cik, n),
  };
}
const K1 = stake(KESTREL, 3, "2026-06-01", "SCHEDULE 13D", "2026-05-22", 4_040_000, {
  purpose: "The Reporting Persons acquired the Shares because they believe them undervalued and intend to discuss capital allocation with management and the Board.",
});
const K2 = stake(KESTREL, 7, "2026-07-20", "SCHEDULE 13D/A", "2026-07-16", 4_160_000, { amends: K1.accession });
const K3 = stake(KESTREL, 11, "2026-09-08", "SCHEDULE 13D/A", "2026-09-04", 4_480_000, {
  amends: K1.accession,
  purpose: "The Reporting Persons intend to urge the Board to separate the robotics hardware unit and may nominate two directors at the 2027 annual meeting.",
});
const B1 = stake(BLUEWATER, 4, "2025-02-13", "SCHEDULE 13G", "2024-12-31", 8_710_000);
const B2 = stake(BLUEWATER, 9, "2026-02-12", "SCHEDULE 13G/A", "2025-12-31", 9_630_000, { amends: B1.accession });
const O1 = stake(OSTRAVA, 2, "2024-02-09", "SC 13G", null, null);
const O2 = stake(OSTRAVA, 5, "2026-02-10", "SCHEDULE 13G/A", "2025-12-31", 7_000_000, { amends: O1.accession });
const STAKES = [K3, K2, K1, B2, O2, B1, O1];

type Company = { symbol: string | null; cusip: string; issuer: string };
const HRBL: Company = { symbol: "HRBL", cusip: "41164B103", issuer: "Harborline Bancorp" };
const VNTM: Company = { symbol: "VNTM", cusip: "92241M108", issuer: "Vantor Medical Inc." };
const ASGV: Company = { symbol: "ASGV", cusip: "04364P109", issuer: "Ashgrove Energy Corp." };
const CRLG: Company = { symbol: "CRLG", cusip: "21872P104", issuer: "Coral Logistics Corp." };

/** The directory's `summary`: the largest filers' latest reports, and the stocks funds moved most on balance. */
const fund = (filer_name: string, filer_cik: string, value: string, positions: number) => ({ filer_cik, filer_name, value, positions, quarter: "2026-06-30" });
const moved = (at: Company, net_value: string, funds_buying: number, funds_selling: number) => ({ ...at, net_value, funds_buying, funds_selling });
const DIRECTORY = {
  "": {
    funds: [
      fund("Bluewater Index Trust", "0003001001", "2410000000000", 3_612),
      fund("Northgate Advisors", "0003001006", "142000000000", 1_180),
      fund("Larchmont Ridge Partners", "0003001002", "38400000000", 214),
      fund("Cedarline Capital", "0003001005", "21700000000", 96),
      fund("Fairhaven Partners", "0003001007", "9300000000", 42),
      fund("Kestrel Activist Partners", "0003001004", "6900000000", 11),
    ],
    most_bought: [moved(QLPT, "828000000", 48, 9), moved(VNTM, "271600000", 37, 12), moved(HRBL, "254900000", 29, 8), moved(CRLG, "99100000", 21, 5)],
    most_sold: [moved(ASGV, "-257700000", 6, 41), moved({ symbol: "MDWF", cusip: "58291A106", issuer: "Meadowfield Foods Inc." }, "-129500000", 4, 26), moved({ symbol: null, cusip: "88653R201", issuer: "Tinder Robotics Holdings" }, "-109200000", 3, 19)],
  },
};

/** The market's newest 13D originals: an activist over 5%, `pct_of_class` the kernel's off the cover. */
const stake13d = (at: Company, out: number, filer: { name: string; cik: string }, k: number, filed: string, event_date: string, shares: number, purpose: string) => {
  const accession = `${filer.cik}-26-${String(k).padStart(6, "0")}`;
  return {
    accession,
    issuer_cik: "0001900000",
    issuer_name: at.issuer,
    cusip: at.cusip,
    symbol: at.symbol,
    knowable_utc: Date.parse(`${filed}T21:00:00Z`) / 1000,
    filed,
    form: "SCHEDULE 13D",
    filer_name: filer.name,
    filer_cik: filer.cik,
    event_date,
    shares: String(shares),
    pct_of_class: ((shares / out) * 100).toFixed(2),
    active: true,
    purpose,
    url: `https://www.sec.gov/Archives/edgar/data/${Number(filer.cik)}/${accession.replaceAll("-", "")}/`,
  };
};
const LATEST_13D = [
  stake13d(HRBL, 210_000_000, { name: "Fairhaven Partners", cik: "0003001007" }, 4, "2026-09-02", "2026-08-25", 13_900_000, "Seek a sale of the company or a merger with a larger regional bank."),
  stake13d({ symbol: null, cusip: "55302T104", issuer: "Marlow Shipping Holdings Ltd." }, 48_000_000, { name: "Tessaro Capital", cik: "0003001009" }, 6, "2026-08-27", "2026-08-18", 2_600_000, "Engage the board on a sale of the dry-bulk fleet."),
  stake13d(VNTM, 64_000_000, { name: "Cedarline Capital", cik: "0003001005" }, 9, "2026-08-19", "2026-08-10", 3_650_000, "Discuss margins and the board's composition with management."),
  stake13d(ASGV, 350_000_000, { name: "Arden Point Value Fund", cik: "0003001008" }, 2, "2026-08-05", "2026-07-28", 19_600_000, "Oppose the proposed acquisition of Westmark Midstream and seek a special dividend."),
];

/** The holders, fund and stakes reads on QLPT and Larchmont, as the pages ask them. */
const holdingsKey = (symbol: string) => `get/holdings?symbols=equity:${symbol}&limit=10000`;
const stakesKey = (symbol: string) => `get/ownership_stakes?symbols=equity:${symbol}`;

export function holdingsScenes({ book, base }: Kit): Scene[] {
  const tree: Tree = {
    ...base(SYMBOL, COMPANY),
    [holdingsKey(SYMBOL)]: { rows: HOLDERS, summary: SYMBOL_SUMMARY },
    [`get/holdings?class=equity&filer=${LARCHMONT.cik}`]: { rows: PORTFOLIO, summary: FUND_SUMMARY },
    // Its latest report is a 13F-NT: its holdings are in another manager's 13F.
    [`get/holdings?class=equity&filer=${OSTRAVA.cik}`]: { rows: [], summary: { "": { notice: { accession: `${OSTRAVA.cik}-26-000044`, form: "13F-NT", filed: "2026-08-12" } } } },
    [stakesKey(SYMBOL)]: { rows: STAKES },
    "get/holdings?class=equity": { rows: [], summary: DIRECTORY },
    "get/ownership_stakes?class=equity&forms=13D": { rows: LATEST_13D },
  };
  const scene = (id: string, title: string, press: string[], more: Partial<Scene> = {}): Scene => ({ id, title, url: "?view=desk", book, tree, width: 1600, press: ["Metrics", ...press], ...more });
  return [
    scene("holdings-page", "Fund holdings on QLPT: institutional ownership and holders, this quarter's new, added, reduced and sold out; 8 quarters charted; the 13F lag line; the holders with change and status", ["Fund holdings"]),
    scene("holdings-fund", "A holder clicked: Larchmont Ridge Partners' 13F portfolio: value, positions, top-10 concentration, turnover, sectors; holdings, new buys and sold out; a CUSIP no symbol is known for unlinked", ["Fund holdings", "Larchmont Ridge Partners"]),
    scene("holdings-fund-notice", "A holder clicked whose latest report is a 13F-NT: Ostrava Capital Partners' page states the notice and where its holdings are, no figures", ["Fund holdings", "Ostrava Capital Partners"]),
    scene("stakes-page", "Ownership stakes on QLPT: per filer an activist or passive badge, % of class over its filings (a text-era 13G as —), the 13D purpose, each amendment beside the original it amends", ["Ownership stakes"]),
    scene("funds-directory", "Funds (Fund holdings' All funds): this quarter's most bought and most sold stocks by funds, then the largest funds' value, positions and quarter; a fund opens its holdings", ["Fund holdings", "All funds"]),
    scene("stakes-feed-stalled", "The latest 13D filings while `get/ownership_stakes` is unanswered: the purpose line and the table's head, no rows", ["Ownership stakes", "All companies"], { stall: { "get/ownership_stakes": Infinity } }),
    scene("stakes-feed", "The latest 13D filings in every company (Ownership stakes' All companies): company (a CUSIP with no symbol unlinked), filer, % of class, stated purpose; a company opens its stakes", ["Ownership stakes", "All companies"]),
  ];
}
