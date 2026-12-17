// SEC depth scenes over the fictional QLPT: the kernel's 8-K flags, a 10-K's risk factors changed, the market's insider
// buys and 8-K filings on the chart, the income statement's vintages and the proxy's pay table, stated as the kernel would serve them.
import { filing, FILINGS, FY25_10K, INCOME, incomeKey, section, sectionRows, sectionsKey, type Kit } from "./filings";
import { HALVORSEN, insidersKey, trade, type Person } from "./ownership";
import type { Scene, Tree } from "./scenes";

const SYMBOL = "QLPT";
const COMPANY = "Quillpoint Systems Inc.";

/** The 4.02 notice; the 5.02 departure flagged in the rows already filed. */
const NON_RELIANCE = filing(88, "2026-09-22", "8-K", "Non-reliance on previously issued financial statements", { items: ["4.02"], flags: ["4.02"], event: { kind: "corporate", title: "FY2024 restatement" } });
const FLAGGED = [NON_RELIANCE, ...FILINGS.map((row) => (row.items.includes("5.02") ? { ...row, flags: ["5.02"] } : row))];

/** The 10-K's contents, then its risk factors changed against the prior 10-K. */
const RISK_SECTIONS = [section("item1", "Item 1. Business"), section("item1a", "Item 1A. Risk factors"), section("item1a-changes", "Risk factors: what changed", 2), section("item7", "Item 7. Management's discussion and analysis"), section("item8", "Item 8. Financial statements")];
const RISK_DIFF = {
  id: "item1a-changes",
  title: "Item 1A. Risk factors: what changed",
  level: 2,
  prior_accession: "0001987654-25-000009",
  prior_filed: "2025-02-20",
  added: [
    "Our agreement with Tinder Robotics makes us dependent on a single supplier for autonomous carts; a delay in its deliveries could postpone revenue at the 40 customer sites it covers.",
    "New tariffs on imported sensors and actuators could raise our hardware costs faster than we can reprice subscriptions.",
    "We identified a material weakness in our internal control over revenue recognition for multi-site contracts.",
  ],
  removed: ["We depend on a small number of logistics customers for most of our revenue; the loss of any one could materially reduce our results."],
};

/** An open-market buy in another company, priced off its close `last`. */
const buyIn = (symbol: string, issuer: string, name: string, last: number) => (date: string, who: Person, shares: number, price: number, owned: number, cluster = false) =>
  trade(date, who, "P", shares, price, owned, { symbol, issuer, name, last, cluster });
const HRBL = buyIn("HRBL", "1870021", "Harbor Bloom Inc.", 48.2);
const VNTM = buyIn("VNTM", "1870022", "Ventum Energy Corp.", 131.5);
const ASGV = buyIn("ASGV", "1870023", "Ashgrove Bancorp", 27.9);
const QLPT = buyIn(SYMBOL, "1987654", COMPANY, 262.4);
const CRLG = buyIn("CRLG", "1870011", "Coral Ledger Corp.", 66.8);
const person = (name: string, cik: string, role: string, box: "officer" | "director" | "ten_percent"): Person => ({ name, cik, role, [box]: true });

/** Every company's open-market buys of $100K or more, newest first; QLPT's three a cluster. */
const BUYS = [
  HRBL("2026-09-18", person("Renata Castellanos", "2002001", "Chief Executive Officer", "officer"), 30_000, 44.1, 210_000),
  HRBL("2026-09-16", person("Owen Pritchard", "2002002", "Director", "director"), 8_000, 45.05, 40_000),
  VNTM("2026-09-15", person("Lena Brandt", "2002003", "Chief Financial Officer", "officer"), 4_000, 128.4, 22_000),
  ASGV("2026-09-12", person("Kofi Mensah", "2002004", "Director", "director"), 50_000, 25.6, 150_000),
  QLPT("2026-09-11", HALVORSEN, 12_000, 241.3, 58_400, true),
  QLPT("2026-09-09", person("Tomas Whitfield", "2001004", "Director", "director"), 5_000, 238.75, 21_000, true),
  QLPT("2026-09-04", person("Marisol Okafor", "2001001", "Chief Executive Officer", "officer"), 20_000, 236.1, 412_000, true),
  CRLG("2026-08-27", HALVORSEN, 4_000, 61.15, 22_000),
  VNTM("2026-08-24", person("Arjun Mehta", "2002005", "10% owner", "ten_percent"), 60_000, 119.8, 4_260_000),
];

/** The 10-K/A restating FY2024 after the 4.02 notice, and the 10-Q restating Q1 2025's comparative. */
const RESTATING_10KA = filing(90, "2026-10-13", "10-K/A", "Amended annual report", { period: "2024-12-31" });
const Q1_26_10Q = FILINGS.find((row) => row.form === "10-Q" && row.period === "2026-03-31")!;
const RESTATEMENTS: [period: string, end: string, line: string, first: number, by: typeof RESTATING_10KA][] = [
  ["annual", "2024-12-31", "revenue", 4.12e9, RESTATING_10KA],
  ["annual", "2024-12-31", "gross_profit", 1.68e9, RESTATING_10KA],
  ["quarterly", "2025-03-31", "revenue", 1.08e9, Q1_26_10Q],
];
/** `INCOME` with every vintage, as SEC EDGAR serves it: each restated line as first reported, then its restated row. */
const VINTAGED = {
  rows: INCOME.rows.flatMap((row) => {
    const was = RESTATEMENTS.find(([period, end, line]) => row.period === period && row.period_end_date === end && row.line === line);
    if (!was) return [row];
    const [, , , first, by] = was;
    return [{ ...row, value: String(first) }, { ...row, knowable_utc: by.knowable_utc, accession: by.accession, restated: true }];
  }),
};

/** QLPT's summary compensation table off its 2026 proxy, the total the one it states; a column it leaves blank null. */
const PROXY = FILINGS.find((row) => row.form === "DEF 14A")!;
const COMP = (
  [
    [2025, "Marisol Okafor", "Chief Executive Officer", 1_050_000, 0, 9_800_000, 2_400_000, 1_890_000, 86_000],
    [2025, "Dev Lindqvist", "Chief Financial Officer", 640_000, 0, 3_100_000, 750_000, 710_000, 41_000],
    [2025, "Hana Szabo", "General Counsel", 520_000, 0, 1_850_000, null, 480_000, 33_000],
    [2025, "Rui Tanaka", "Chief Operating Officer", 580_000, 250_000, 2_600_000, null, 560_000, 37_000],
    [2024, "Marisol Okafor", "Chief Executive Officer", 1_000_000, 0, 8_200_000, 2_100_000, 1_420_000, 79_000],
    [2024, "Dev Lindqvist", "Chief Financial Officer", 610_000, 0, 2_700_000, 650_000, 540_000, 38_000],
    [2024, "Hana Szabo", "General Counsel", 495_000, 0, 1_600_000, null, 370_000, 30_000],
  ] as const
).map(([year, name, title, salary, bonus, stock, option, nonEquity, other]) => ({
  accession: PROXY.accession,
  symbol: SYMBOL,
  knowable_utc: PROXY.knowable_utc,
  filed: PROXY.filed,
  year,
  name,
  title,
  salary: String(salary),
  bonus: String(bonus),
  stock_awards: String(stock),
  option_awards: option === null ? null : String(option),
  non_equity: String(nonEquity),
  other: String(other),
  total: String(salary + bonus + stock + (option ?? 0) + nonEquity + other),
}));

export function secDepthScenes({ book, base, desk }: Kit): Scene[] {
  const tree = (more: Tree = {}): Tree => ({ ...base(SYMBOL, COMPANY), ...more });
  const scene = (id: string, title: string, press: string[], more: Tree = {}): Scene => ({ id, title, url: "?view=desk", book, tree: tree(more), width: 1600, press: ["Metrics", ...press] });
  const view = `desk/${desk}/chart/1/view`;
  const plain = tree();
  const held = plain[view] as { settings?: object };
  const marked = { ...plain, [view]: { ...held, settings: { ...held.settings, events_filings: true } }, [`get/filings?symbols=equity:${SYMBOL}&forms=8-K`]: { rows: FLAGGED.filter((row) => row.form === "8-K") } };
  return [
    scene("insiders-feed", "Insider buys in every company (Insider trades' All companies): $100K+ picked, open-market only, any role; QLPT's three a cluster", ["Insider trades", "All companies"], {
      // The QLPT page the feed is opened from, passed through on the way.
      [insidersKey(`symbols=equity:${SYMBOL}&kinds=buy,sell`)]: { rows: [] },
      [insidersKey("class=equity&kinds=buy&min_value=100000")]: { rows: BUYS },
    }),
    {
      id: "events-chart-markers",
      title: "Chart settings › Events › SEC filings on: 8-K filings at their filed dates (the 4.02 and 5.02 ones in the warning colour); one hovered: its items in the tooltip",
      url: "?view=desk",
      tree: marked,
      book,
      hover: '[data-kind="filing"][aria-label^="8-K, flagged, Officers or directors"]',
    },
    scene("filings-flags", "Filings with the kernel's flags: the 4.02 non-reliance notice and the 5.02 officer change as warning chips on their cards", ["Documents"], { "get/filings": { rows: FLAGGED } }),
    scene("filings-risk-diff", "The FY2025 10-K opened on Risk factors: what changed: the paragraphs added and removed against the prior 10-K (a kernel diff)", ["Documents", "10-K Annual report", "Risk factors: what changed"], {
      "get/filings": { rows: FLAGGED },
      [sectionsKey(FY25_10K)]: sectionRows(FY25_10K, RISK_SECTIONS),
      [sectionsKey(FY25_10K, "item1")]: sectionRows(FY25_10K, [{ ...RISK_SECTIONS[0]!, text: "Quillpoint Systems designs software and sensors that run warehouses." }]),
      [sectionsKey(FY25_10K, "item1a-changes")]: sectionRows(FY25_10K, [RISK_DIFF]),
    }),
    // These open on the Financials pane, which scenes.ts lays in place of Details.
    { ...scene("financials-first-reported", "Statements with Latest | As first reported: FY2024 revenue and gross profit restated (a dot), the revenue dot clicked: the first-reported and restated figures with both filings", [], { [incomeKey]: VINTAGED }), press: ["Financials", "Statements", "Restated: Total revenue 2024"] },
    { ...scene("executives-tab", "Financials › Executives: the proxy's summary compensation table by fiscal year, salary through total", [], { [`get/executive_comp?symbols=equity:${SYMBOL}`]: { rows: COMP } }), press: ["Financials", "Executives"] },
    { ...scene("executives-stalled", "Financials › Executives while `get/executive_comp` is unanswered: the table's head, Executive through Total, no rows", []), press: ["Financials", "Executives"], stall: { "get/executive_comp": Infinity } },
  ];
}
