use taji_plugin::vendor::brokerage::DataProduct::{
    ExecutiveComp, FilingSections, Filings, Fundamentals, Holdings, InsiderTrades, OwnershipStakes,
};
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::offer::{DataOffered, Offer, Reach};

/// What the source offers, for `data/coverage`; its live path is not measured.
pub static OFFER: Offer = Offer {
    data,
    reach: REACH,
    fresh: None,
    unclassed: &[],
    classless: &[],
};

const SOURCE: &str = "https://www.sec.gov/search-filings/edgar-application-programming-interfaces, \
     https://efts.sec.gov/LATEST/search-index, https://www.sec.gov/edgar/search/efts-faq.html, \
     Form 13F with its XML technical specification 2.0 (2026-09-14, fetched 2026-10-27), \
     https://www.sec.gov/edgar/filer/technical-specifications, \
     https://www.sec.gov/data-research/sec-markets-data/form-13f-data-sets, \
     https://www.sec.gov/files/33-11253-fact-sheet.pdf (Schedules 13D and 13G), \
     https://www.law.cornell.edu/cfr/text/17/229.402 (Regulation S-K Item 402(c))";
const AUDITED: &str = "2026-10-27";

/// edgartools over SEC's archives: each 10-K's and 10-Q's statements as it
/// standardizes them, at each filing's acceptance; `data.sec.gov/submissions`:
/// every filing's index row; EFTS: full-text search over filings submitted
/// since 2001 (its FAQ), 100 hits a page, no highlight (measured 2026-10-27);
/// each 13F-HR's information table, and every filer's off SEC's Form 13F
/// data sets (fetched 2026-10-27). No key, no plan. `insider_trades`: each
/// Form 3, 4 and 5's ownership XML, its fields as Form 4's General Instructions
/// (https://www.sec.gov/divisions/corpfin/topic-topics/forms/form4.pdf) and
/// the Ownership XML Technical Specification 5.5
/// (https://www.sec.gov/submit-filings/technical-specifications) define.
fn data(class: InstrumentClass) -> Option<DataOffered> {
    (class == InstrumentClass::Equity).then(|| DataOffered {
        history: vec![
            Fundamentals,
            Filings,
            FilingSections,
            InsiderTrades,
            Holdings,
            OwnershipStakes,
            ExecutiveComp,
        ],
        live: Vec::new(),
        realtime: Vec::new(),
        more: &["filings text"],
        source: SOURCE,
        as_of: AUDITED,
        measured: None,
        quotes: None,
        live_1m: None,
        note: Some(
            "edgartools' standardized statements (income, balance and cash flow off each \
             10-K and 10-Q's XBRL, us-gaap filers only), the filings index, its full-text \
             search, a filing's sections, Forms 3, 4 and 5, a filer's Form 13F-HR \
             positions with their change against the prior report, an issuer's 13F holders \
             off SEC's Form 13F data sets and the 13F-HRs filed after the newest set's window, \
             the funds directory off the data sets, Schedule 13D and 13G stakes \
             and the proxy's summary compensation table; no prices",
        ),
    })
}

/// XBRL's first filings were the large filers' fiscal periods ending after
/// 2009-06-15; a read at an instant reaches the ten years of 10-Ks and three
/// of 10-Qs before it, each value at its filing's acceptance. Forms 3, 4 and 5
/// are filed on EDGAR, in XML, from 2003-06-30.
const REACH: &[Reach] = &[
    (
        InstrumentClass::Equity,
        Fundamentals,
        Some("2009-06-15"),
        "range",
    ),
    (
        InstrumentClass::Equity,
        InsiderTrades,
        Some("2003-06-30"),
        "range",
    ),
];
