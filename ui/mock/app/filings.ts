// SEC filings scenes over a fictional company, Quillpoint Systems (QLPT): its `get/filings` and `get/filing_sections`
// rows, and the income statement whose periods open their filings, on the kernel's columns (`taji_brokerage::reference`), the kernel's figures (events, flags, the risk-factor
// changes, a search's `summary`) stated as it would serve them.
import type { Scene, Tree } from "./scenes";

/** What the scenes take from `scenes.ts`: the paper book, the desk and `symbol`'s chart, listed and detailed as `name`. */
export type Kit = { book: string; desk: string; base: (symbol: string, name: string) => Tree };

const SYMBOL = "QLPT";
const COMPANY = "Quillpoint Systems Inc.";
const CIK = "0001987654";

type Event = { kind: "earnings" | "corporate"; title: string } | null;

/** A `get/filings` row: accepted at 16:05 New York time on `filed` (EDT April to October). */
export function filing(n: number, filed: string, form: string, title: string, more: { period?: string; items?: string[]; flags?: string[]; event?: Event; cik?: string; company?: string; symbols?: string[] } = {}) {
  const cik = more.cik ?? CIK;
  const accession = `${cik}-${filed.slice(2, 4)}-${String(n).padStart(6, "0")}`;
  return {
    accession,
    filed,
    knowable_utc: Date.parse(`${filed}T16:05:00${Number(filed.slice(5, 7)) >= 4 && Number(filed.slice(5, 7)) <= 10 ? "-04:00" : "-05:00"}`) / 1000,
    cik,
    company: more.company ?? COMPANY,
    symbols: more.symbols ?? [SYMBOL],
    form,
    period: more.period ?? null,
    title,
    items: more.items ?? [],
    flags: more.flags ?? [],
    url: `https://www.sec.gov/Archives/edgar/data/${Number(cik)}/${accession.replaceAll("-", "")}/`,
    event_kind: more.event?.kind ?? null,
    event_title: more.event?.title ?? null,
    event_id: more.event ? (more.event.kind === "corporate" ? accession : `${cik}:${more.event.title}`) : null,
  };
}

const earnings = (title: string): Event => ({ kind: "earnings", title });
const corporate = (title: string): Event => ({ kind: "corporate", title });
const RELEASE = ["2.02", "9.01"];

const Q2_10Q = filing(38, "2026-08-06", "10-Q", "Quarterly report", { period: "2026-06-30", event: earnings("Earnings, Q2 FY2026") });
const Q2_8K = filing(37, "2026-08-06", "8-K", "Earnings release", { items: RELEASE, event: earnings("Earnings, Q2 FY2026") });
export const FY25_10K = filing(12, "2026-02-19", "10-K", "Annual report", { period: "2025-12-31", event: earnings("Earnings, Q4 FY2025") });
const PACT_8K = filing(61, "2025-09-03", "8-K", "Warehouse automation pact with Tinder Robotics", { items: ["1.01"], event: corporate("Tinder Robotics agreement") });

/** QLPT's filings, newest first. */
export const FILINGS = [
  filing(41, "2026-09-14", "4", "Statement of changes in beneficial ownership"),
  Q2_10Q,
  Q2_8K,
  filing(33, "2026-07-14", "8-K", "Chief operating officer appointed", { items: ["5.02"], event: corporate("Departure of Directors or Certain Officers; Election of Directors; Appointment of Certain Officers; Compensatory Arrangements of Certain Officers") }),
  filing(29, "2026-05-07", "10-Q", "Quarterly report", { period: "2026-03-31", event: earnings("Earnings, Q1 FY2026") }),
  filing(28, "2026-05-07", "8-K", "Earnings release", { items: RELEASE, event: earnings("Earnings, Q1 FY2026") }),
  filing(24, "2026-04-24", "DEF 14A", "Definitive proxy statement", { event: corporate("Annual meeting 2026") }),
  filing(21, "2026-03-02", "SC 13G", "Passive stake: Bluewater Index Trust"),
  FY25_10K,
  filing(11, "2026-02-19", "8-K", "Earnings release", { items: RELEASE, event: earnings("Earnings, Q4 FY2025") }),
  filing(74, "2025-11-05", "10-Q", "Quarterly report", { period: "2025-09-30", event: earnings("Earnings, Q3 FY2025") }),
  filing(73, "2025-11-05", "8-K", "Earnings release", { items: RELEASE, event: earnings("Earnings, Q3 FY2025") }),
  PACT_8K,
  filing(52, "2025-08-06", "10-Q", "Quarterly report", { period: "2025-06-30", event: earnings("Earnings, Q2 FY2025") }),
  filing(51, "2025-08-06", "8-K", "Earnings release", { items: RELEASE, event: earnings("Earnings, Q2 FY2025") }),
];

/** A contents row of `get/filing_sections`, its text not read. */
export const section = (id: string, title: string, level = 1) => ({ id, title, level, text: null as string | null });

/** Each opened filing's sections and the text of those the scenes show. */
const DOCUMENTS: [row: ReturnType<typeof filing>, sections: ReturnType<typeof section>[], texts: Record<string, string>][] = [
  [
    Q2_10Q,
    [
      section("item1", "Item 1. Financial statements"),
      section("note1", "Note 1. Basis of presentation", 2),
      section("note7", "Note 7. Debt", 2),
      section("item2", "Item 2. Management's discussion and analysis"),
      section("results", "Results of operations", 2),
      section("liquidity", "Liquidity and capital resources", 2),
      section("item3", "Item 3. Market risk"),
      section("item4", "Item 4. Controls and procedures"),
      section("item1a", "Item 1A. Risk factors"),
      section("item6", "Item 6. Exhibits"),
    ],
    {
      item1:
        "The condensed consolidated financial statements are unaudited and were prepared on the same basis as the annual statements in our Form 10-K for the year ended December 31, 2025.\n\nIn the opinion of management, they include every adjustment needed to state fairly the results for the interim periods shown.",
      results:
        "Revenue for the second quarter was $1.21 billion, up 14% from a year earlier, led by warehouse software subscriptions and the first deliveries under the Tinder Robotics agreement.\n\nGross margin was 41.8%, compared with 39.6% a year earlier, as subscription revenue grew faster than hardware.\n\nOperating expenses rose 9% to $322 million, mainly from engineering hires in our Lisbon and Austin offices.",
    },
  ],
  [
    Q2_8K,
    [section("item2.02", "Item 2.02 Results of operations and financial condition"), section("item9.01", "Item 9.01 Financial statements and exhibits"), section("ex-99.1", "Exhibit 99.1 Press release", 2)],
    {
      "item2.02":
        "On August 6, 2026, Quillpoint Systems Inc. issued a press release announcing its results for the quarter ended June 30, 2026. A copy of the press release is furnished as Exhibit 99.1.\n\nThe information in this Item 2.02 and Exhibit 99.1 is furnished and shall not be deemed filed for purposes of Section 18 of the Securities Exchange Act of 1934.",
    },
  ],
  [
    FY25_10K,
    [section("item1", "Item 1. Business"), section("item1a", "Item 1A. Risk factors"), section("item7", "Item 7. Management's discussion and analysis"), section("item8", "Item 8. Financial statements")],
    {
      item1:
        "Quillpoint Systems designs software and sensors that run warehouses: slotting, picking, and the robots that move stock between them. We sell subscriptions to retailers and logistics operators in 31 countries.\n\nAt December 31, 2025, we had 4,180 full-time employees, 2,240 of them in engineering.",
    },
  ],
];

/** `get/filing_sections` of `row`'s accession: its contents without `section`, else that section. */
export const sectionsKey = (row: ReturnType<typeof filing>, section?: string) => `get/filing_sections?accession=${row.accession}${section ? `&section=${section}` : ""}`;
/** `sections` as `row`'s `get/filing_sections` rows. */
export const sectionRows = (row: ReturnType<typeof filing>, sections: object[]) => ({ rows: sections.map((one) => ({ accession: row.accession, knowable_utc: row.knowable_utc, ...one })) });

/** The reads a scene opening `row` answers: its contents, and each shown section's text. */
const opened = ([row, sections, texts]: (typeof DOCUMENTS)[number]): Tree => ({
  [sectionsKey(row)]: sectionRows(row, sections),
  ...Object.fromEntries(Object.entries(texts).map(([id, text]) => [sectionsKey(row, id), sectionRows(row, [{ ...sections.find((one) => one.id === id)!, text }])])),
});

/** A full-text hit: `row` with its snippet; a hit carries no event. */
const hit = (row: ReturnType<typeof filing>, before: string, word: string, after: string) => ({ ...row, event_kind: null, event_title: null, event_id: null, snippet_before: before, snippet_hit: word, snippet_after: after });

const HITS = [
  hit(Q2_10Q, "…the first deliveries under the Tinder Robotics agreement and growth in ", "warehouse", " software subscriptions…"),
  hit(FY25_10K, "…a disruption at a single customer ", "warehouse", " could delay recognition of subscription revenue for that site…"),
  hit(PACT_8K, "…entered into a master agreement with Tinder Robotics Inc. to deploy autonomous ", "warehouse", " carts across 40 customer sites over three years…"),
];
const OTHERS = [
  hit(filing(19, "2026-08-12", "10-Q", "Quarterly report", { cik: "0001765432", company: "Coral Logistics Corp.", symbols: ["CRLG"], period: "2026-06-30" }), "…we opened two bonded ", "warehouse", " sites near the Panama Canal and leased a third…"),
  hit(filing(8, "2026-07-30", "8-K", "Lease agreement", { cik: "0001654321", company: "Meadowfield Foods Inc.", symbols: ["MDWF"], items: ["1.01"] }), "…a fifteen-year lease of a refrigerated ", "warehouse", " in Joliet, Illinois, beginning January 2027…"),
  hit(filing(27, "2026-05-14", "10-Q", "Quarterly report", { cik: "0001543210", company: "Tinder Robotics Inc.", symbols: ["TNDR"], period: "2026-03-31" }), "…revenue from ", "warehouse", " automation customers was 62% of the total, led by our agreement with Quillpoint Systems…"),
];

type Filed = ReturnType<typeof filing>;
const FY23_10K = filing(10, "2024-02-22", "10-K", "Annual report", { period: "2023-12-31" });
const FY24_10K =filing(9, "2025-02-20", "10-K", "Annual report", { period: "2024-12-31" });
const Q1_25_10Q = filing(30, "2025-05-08", "10-Q", "Quarterly report", { period: "2025-03-31" });
const tenQ = (period: string) => FILINGS.find((row) => row.form === "10-Q" && row.period === period)!;

/** A QLPT `get/fundamentals` income row as SEC EDGAR serves it: one vintage of one line, read off `from`. */
const incomeRow =(from: Filed, period: string, period_end_date: string, fiscal_year: number, fiscal_quarter: number | null, line: string, value: number, restated = false) => ({
  symbol: SYMBOL,
  knowable_utc: from.knowable_utc,
  kind: "income",
  period,
  period_end_date,
  fiscal_year,
  fiscal_quarter,
  line,
  value: String(Math.round(value)),
  unit: "usd",
  growth_pct: null,
  accession: from.accession,
  restated,
});

/** QLPT's income statement as `get/fundamentals?kind=income` answers it, each period off the filing that reported it (a
 *  fourth quarter off the 10-K). */
export const INCOME = {
  rows: (
    [
      [FY23_10K, "annual", "2023-12-31", 2023, null, 3.62, 2.26],
      [FY24_10K, "annual", "2024-12-31", 2024, null, 4.05, 2.47],
      [FY25_10K, "annual", "2025-12-31", 2025, null, 4.48, 2.66],
      [Q1_25_10Q, "quarterly", "2025-03-31", 2025, 1, 1.05, 0.63],
      [tenQ("2025-06-30"), "quarterly", "2025-06-30", 2025, 2, 1.1, 0.65],
      [tenQ("2025-09-30"), "quarterly", "2025-09-30", 2025, 3, 1.13, 0.67],
      [FY25_10K, "quarterly", "2025-12-31", 2025, 4, 1.2, 0.71],
      [tenQ("2026-03-31"), "quarterly", "2026-03-31", 2026, 1, 1.16, 0.68],
      [tenQ("2026-06-30"), "quarterly", "2026-06-30", 2026, 2, 1.21, 0.7],
      [tenQ("2026-06-30"), "ttm", "2026-06-30", 2026, null, 4.71, 2.75],
    ] as const
  ).flatMap(([from, period, end, year, quarter, revenue, cost]) =>
    (
      [
        ["revenue", revenue],
        ["cost_of_revenue", -cost],
        ["gross_profit", revenue - cost],
        ["operating_income", (revenue - cost) * 0.42],
        ["consolidated_net_income_loss", (revenue - cost) * 0.31],
      ] as const
    ).map(([line, billions]) => incomeRow(from, period, end, year, quarter, line, billions * 1e9))),
};
export const incomeKey = `get/fundamentals?symbols=equity:${SYMBOL}&kind=income`;

const OPEN = ["Metrics", "Documents"];

export function filingScenes({ book, base }: Kit): Scene[] {
  const tree = (more: Tree = {}): Tree => ({ ...base(SYMBOL, COMPANY), "get/filings": { rows: FILINGS }, ...more });
  const scene = (id: string, title: string, more: Partial<Scene>): Scene => ({ id, title, url: "?view=desk", book, tree: tree(), ...more });
  return [
    scene("filings-page-events", "Filings: QLPT's events as cards under their year, All / Earnings / Corporate events, All filings; each card's filings as chips opening the viewer", { press: OPEN }),
    scene("filings-page-table", "Filings flipped to its table: one table of filings (filed, form, title with 8-K items as chips, period) under All / Annual & quarterly / Current / Insider / Ownership / Proxy", {
      press: [...OPEN, "Events"],
    }),
    scene("filings-table-stalled", "Filings flipped to its table while `get/filings` is unanswered: the form pills and the table's head, no rows", {
      press: [...OPEN, "Events"],
      stall: { "get/filings": Infinity },
    }),
    scene("filings-viewer", "A 10-Q opened from its card: form, company, period, filed, SEC acceptance, accession, Open on SEC; its sections in the rail, Results of operations' text", {
      tree: tree(opened(DOCUMENTS[0]!)),
      press: [...OPEN, "10-Q Quarterly report", "Results of operations"],
    }),
    scene("filings-viewer-8k", "An 8-K opened: its items as the rail, Item 2.02's text", { tree: tree(opened(DOCUMENTS[1]!)), press: [...OPEN, "8-K Earnings release"] }),
    scene("financials-statement-filing", "Statements: the document icon on 2025's head opens its 10-K in the right drawer", {
      tree: tree({ [incomeKey]: INCOME, [`get/filings?symbols=equity:${SYMBOL}&period=2025-12-31&forms=10-K,10-Q`]: { rows: [FY25_10K] }, ...opened(DOCUMENTS[2]!) }),
      press: ["Financials", "Statements", "2025 filing"],
    }),
    scene("filings-search-symbol", "Search on the Filings page's head: QLPT's filings holding \"warehouse\" and their count, the hit marked in its snippet, form and filed date", {
      tree: tree({ [`get/filings?symbols=equity:${SYMBOL}&text=warehouse`]: { rows: HITS, summary: { [SYMBOL]: { total: HITS.length } } } }),
      press: OPEN,
    }),
    scene("filings-search-all", "All companies: a page searching every company's filings, the count of every hit, a Company column beside the snippet, form and date", {
      tree: tree({ "get/filings?class=equity&text=warehouse&limit=100": { rows: [...HITS, ...OTHERS].sort((a, b) => b.filed.localeCompare(a.filed)), summary: { "": { total: 3854 } } } }),
      press: [...OPEN, "All companies"],
    }),
  ];
}
