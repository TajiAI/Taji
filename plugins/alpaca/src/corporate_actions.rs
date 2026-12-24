//! Alpaca Corporate Actions — every event type that changes a holding.
//!
//! `GET https://data.alpaca.markets/v1/corporate-actions` returns corporate
//! actions bucketed by type. Read: `cash_dividends`, `stock_dividends`, the
//! price-adjusting `forward_splits`/`reverse_splits`, `spin_offs`, the three
//! merger buckets, `name_changes` and `worthless_removals`. `unit_splits` is
//! intentionally NOT requested — see the note in
//! [`AlpacaClient::corporate_actions_raw`].
//!
//! Field names are Alpaca's v1 reference (docs.alpaca.markets/reference/
//! corporateactions-1); the dividend and split shapes were verified
//! against AAPL on 2026-06-22, the merger and rename shapes probed on FB, XLNX
//! and TWTR on 2026-10-26 (`tests/corporate_actions_live.rs`).
//!
//! Auth + pagination + retry reuse the shared raw fetch; the request batches
//! `symbols` (comma-separated) and paginates via `next_page_token`. The answer is
//! kept as sent ([`FORMAT`]) and read by [`parse_pages`].

use bytes::Bytes;
use chrono::NaiveDate;
use serde::Deserialize;
use taji_plugin::vendor::brokerage::BrokerageError;
use taji_plugin::vendor::brokerage::traits::Raw;

use crate::AlpacaClient;

/// [`Raw::format`] of [`AlpacaClient::corporate_actions_raw`].
pub const FORMAT: &str = "alpaca.corporate_actions.v1";

/// Which split bucket a [`StockSplit`] came from. `unit_split` is excluded —
/// a unit separation is not a price-adjusting split (see the deferral note in
/// [`AlpacaClient::corporate_actions_raw`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitKind {
    Forward,
    Reverse,
}

impl SplitKind {
    /// On-disk label written to the `splits/` parquet `kind` column.
    pub fn as_str(self) -> &'static str {
        match self {
            SplitKind::Forward => "forward",
            SplitKind::Reverse => "reverse",
        }
    }
}

/// A cash dividend event (one row of the `dividends/` tier). `rate` is cash
/// paid per share. `record_date`/`payable_date` are optional (Alpaca omits
/// them for some pending/announced actions).
#[derive(Debug, Clone, PartialEq)]
pub struct CashDividend {
    pub symbol: String,
    pub ex_date: NaiveDate,
    pub record_date: Option<NaiveDate>,
    pub payable_date: Option<NaiveDate>,
    pub rate: f64,
    pub special: bool,
    pub foreign: bool,
    pub process_date: NaiveDate,
    pub cusip: Option<String>,
}

/// A stock split event (one row of the `splits/` tier). The split ratio is
/// `new_rate / old_rate` (forward > 1, reverse < 1); the consumer computes it.
#[derive(Debug, Clone, PartialEq)]
pub struct StockSplit {
    pub symbol: String,
    pub ex_date: NaiveDate,
    pub old_rate: f64,
    pub new_rate: f64,
    pub kind: SplitKind,
    pub record_date: Option<NaiveDate>,
    pub payable_date: Option<NaiveDate>,
    pub process_date: NaiveDate,
    pub cusip: Option<String>,
}

/// A spin-off event (one row of the `spinoffs/` tier), **keyed on the
/// price-adjusted PARENT** (`source_symbol`) with the parent's `ex_date`.
///
/// A spin-off retroactively re-bases the parent's price history (Alpaca serves
/// it on the current `split,spin-off` basis), exactly like a split — so the
/// parent is the symbol whose bars must be re-fetched and whose pre-2016 segment
/// must be re-anchored. `new_symbol` is the distributed child.
///
/// `source_rate`/`new_rate` are **share-quantity** ratios (child shares
/// distributed per parent share) recorded for
/// provenance ONLY. They are NOT a price-adjustment factor: the parent's price
/// adjustment is Alpaca's server-side `split,spin-off` basis (the cross-vintage
/// anchor factor `F`), never `source_rate`/`new_rate`. Using a quantity
/// ratio as a price factor is the error this comment guards.
///
/// Field shape of the live `/v1/corporate-actions` `?types=spin_off` response
/// (probed 2026-06-28 on the GEHC, GEV, SOLV, SNDK and Q spin-offs).
/// `record_date`/`payable_date`/`source_cusip`/`new_cusip` are optional (absent
/// for GEV/SOLV); `source_rate`/`new_rate` were present on every observed row
/// (required, mirroring [`StockSplit`]).
#[derive(Debug, Clone, PartialEq)]
pub struct SpinOff {
    /// The price-adjusted parent — the `spinoffs/` tier key (= the filename).
    pub source_symbol: String,
    /// The distributed child entity.
    pub new_symbol: String,
    /// The parent's ex-date — the staleness/boundary key.
    pub ex_date: NaiveDate,
    /// Provenance only (share quantity, NOT a price factor).
    pub source_rate: f64,
    /// Provenance only (share quantity, NOT a price factor).
    pub new_rate: f64,
    pub record_date: Option<NaiveDate>,
    pub payable_date: Option<NaiveDate>,
    pub process_date: NaiveDate,
    pub source_cusip: Option<String>,
    pub new_cusip: Option<String>,
}

/// A stock dividend: `rate` is the vendor's, its share semantics unprobed.
#[derive(Debug, Clone, PartialEq)]
pub struct StockDividend {
    pub symbol: String,
    pub ex_date: NaiveDate,
    pub record_date: Option<NaiveDate>,
    pub payable_date: Option<NaiveDate>,
    pub rate: f64,
    pub process_date: NaiveDate,
    pub cusip: Option<String>,
}

/// Which merger bucket a [`Merger`] came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergerKind {
    Cash,
    Stock,
    StockAndCash,
}

impl MergerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MergerKind::Cash => "cash",
            MergerKind::Stock => "stock",
            MergerKind::StockAndCash => "stock_and_cash",
        }
    }
}

/// A merger. Probed: XLNX into AMD has `acquiree_rate` 1 and an `acquirer_rate`
/// in AMD shares per XLNX share; TWTR's cash `rate` is per share, held here as
/// `cash_rate`.
#[derive(Debug, Clone, PartialEq)]
pub struct Merger {
    pub kind: MergerKind,
    pub acquiree_symbol: String,
    pub acquirer_symbol: Option<String>,
    pub acquiree_rate: Option<f64>,
    pub acquirer_rate: Option<f64>,
    pub cash_rate: Option<f64>,
    pub effective_date: Option<NaiveDate>,
    pub payable_date: Option<NaiveDate>,
    pub process_date: NaiveDate,
}

/// A rename; Alpaca answers it on either the old or the new symbol.
#[derive(Debug, Clone, PartialEq)]
pub struct NameChange {
    pub old_symbol: String,
    pub new_symbol: String,
    pub process_date: NaiveDate,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorthlessRemoval {
    pub symbol: String,
    pub process_date: NaiveDate,
}

/// One page (or the merged result) of a corporate-actions query.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CorporateActions {
    pub dividends: Vec<CashDividend>,
    pub splits: Vec<StockSplit>,
    pub spinoffs: Vec<SpinOff>,
    pub stock_dividends: Vec<StockDividend>,
    pub mergers: Vec<Merger>,
    pub name_changes: Vec<NameChange>,
    pub worthless_removals: Vec<WorthlessRemoval>,
}

// ============================================================================
// Wire models (the unit-test seam — network-free `parse_corporate_actions`)
// ============================================================================

#[derive(Deserialize)]
struct RawCaResponse {
    corporate_actions: RawCaBuckets,
}

#[derive(Deserialize, Default)]
struct RawCaBuckets {
    #[serde(default)]
    cash_dividends: Vec<RawDividend>,
    #[serde(default)]
    forward_splits: Vec<RawSplit>,
    #[serde(default)]
    reverse_splits: Vec<RawSplit>,
    #[serde(default)]
    spin_offs: Vec<RawSpinOff>,
    #[serde(default)]
    stock_dividends: Vec<RawStockDividend>,
    #[serde(default)]
    cash_mergers: Vec<RawMerger>,
    #[serde(default)]
    stock_mergers: Vec<RawMerger>,
    #[serde(default)]
    stock_and_cash_mergers: Vec<RawMerger>,
    #[serde(default)]
    name_changes: Vec<RawNameChange>,
    #[serde(default)]
    worthless_removals: Vec<RawWorthlessRemoval>,
    // `unit_splits` is deliberately absent: it is not requested, and its wire
    // shape is incompatible with `RawSplit` (unit separations carry
    // `old_symbol`/`new_symbol`/`effective_date`, not `symbol`/`ex_date`). serde
    // ignores any `unit_splits` key Alpaca returns rather than failing to decode.
}

#[derive(Deserialize)]
struct RawDividend {
    symbol: String,
    ex_date: String,
    #[serde(default)]
    record_date: Option<String>,
    #[serde(default)]
    payable_date: Option<String>,
    rate: f64,
    #[serde(default)]
    special: bool,
    #[serde(default)]
    foreign: bool,
    process_date: String,
    #[serde(default)]
    cusip: Option<String>,
}

#[derive(Deserialize)]
struct RawSplit {
    symbol: String,
    ex_date: String,
    old_rate: f64,
    new_rate: f64,
    #[serde(default)]
    record_date: Option<String>,
    #[serde(default)]
    payable_date: Option<String>,
    process_date: String,
    #[serde(default)]
    cusip: Option<String>,
}

/// Wire shape of one `spin_offs` row. Field names captured verbatim from the
/// live `?types=spin_off` response (see [`SpinOff`] for provenance). `id` and
/// `due_bill_redemption_date` appear on some rows and are ignored (serde drops
/// unknown keys here — `RawCaResponse` does not set `deny_unknown_fields`).
#[derive(Deserialize)]
struct RawSpinOff {
    source_symbol: String,
    new_symbol: String,
    ex_date: String,
    source_rate: f64,
    new_rate: f64,
    process_date: String,
    #[serde(default)]
    record_date: Option<String>,
    #[serde(default)]
    payable_date: Option<String>,
    #[serde(default)]
    source_cusip: Option<String>,
    #[serde(default)]
    new_cusip: Option<String>,
}

// The newer buckets' raw fields are all optional: an item missing a required
// one is dropped alone, never failing the page's decode.

#[derive(Deserialize)]
struct RawStockDividend {
    #[serde(default)]
    symbol: Option<String>,
    #[serde(default)]
    ex_date: Option<String>,
    #[serde(default)]
    record_date: Option<String>,
    #[serde(default)]
    payable_date: Option<String>,
    #[serde(default)]
    rate: Option<f64>,
    #[serde(default)]
    process_date: Option<String>,
    #[serde(default)]
    cusip: Option<String>,
}

/// One row of any merger bucket: `cash_mergers` names its cash `rate`,
/// `stock_and_cash_mergers` `cash_rate`.
#[derive(Deserialize)]
struct RawMerger {
    #[serde(default)]
    acquiree_symbol: Option<String>,
    #[serde(default)]
    acquirer_symbol: Option<String>,
    #[serde(default)]
    acquiree_rate: Option<f64>,
    #[serde(default)]
    acquirer_rate: Option<f64>,
    #[serde(default)]
    rate: Option<f64>,
    #[serde(default)]
    cash_rate: Option<f64>,
    #[serde(default)]
    effective_date: Option<String>,
    #[serde(default)]
    payable_date: Option<String>,
    #[serde(default)]
    process_date: Option<String>,
}

#[derive(Deserialize)]
struct RawNameChange {
    #[serde(default)]
    old_symbol: Option<String>,
    #[serde(default)]
    new_symbol: Option<String>,
    #[serde(default)]
    process_date: Option<String>,
}

#[derive(Deserialize)]
struct RawWorthlessRemoval {
    #[serde(default)]
    symbol: Option<String>,
    #[serde(default)]
    process_date: Option<String>,
}

fn parse_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

/// Convert a raw response into typed actions. Rows whose *required* dates
/// (`ex_date`, `process_date`) don't parse are dropped with a `warn!`;
/// optional dates degrade to `None`.
fn parse_corporate_actions(raw: RawCaResponse) -> CorporateActions {
    let mut dividends = Vec::new();
    for d in raw.corporate_actions.cash_dividends {
        let (Some(ex_date), Some(process_date)) =
            (parse_date(&d.ex_date), parse_date(&d.process_date))
        else {
            log::warn!(
                "corporate-actions: dropping dividend for {} with unparseable required date(s)",
                d.symbol
            );
            continue;
        };
        dividends.push(CashDividend {
            symbol: d.symbol,
            ex_date,
            record_date: d.record_date.as_deref().and_then(parse_date),
            payable_date: d.payable_date.as_deref().and_then(parse_date),
            rate: d.rate,
            special: d.special,
            foreign: d.foreign,
            process_date,
            cusip: d.cusip,
        });
    }

    let mut splits = Vec::new();
    for (kind, raws) in [
        (SplitKind::Forward, raw.corporate_actions.forward_splits),
        (SplitKind::Reverse, raw.corporate_actions.reverse_splits),
    ] {
        for s in raws {
            let (Some(ex_date), Some(process_date)) =
                (parse_date(&s.ex_date), parse_date(&s.process_date))
            else {
                log::warn!(
                    "corporate-actions: dropping split for {} with unparseable required date(s)",
                    s.symbol
                );
                continue;
            };
            splits.push(StockSplit {
                symbol: s.symbol,
                ex_date,
                old_rate: s.old_rate,
                new_rate: s.new_rate,
                kind,
                record_date: s.record_date.as_deref().and_then(parse_date),
                payable_date: s.payable_date.as_deref().and_then(parse_date),
                process_date,
                cusip: s.cusip,
            });
        }
    }

    let mut spinoffs = Vec::new();
    for so in raw.corporate_actions.spin_offs {
        let (Some(ex_date), Some(process_date)) =
            (parse_date(&so.ex_date), parse_date(&so.process_date))
        else {
            log::warn!(
                "corporate-actions: dropping spin-off {}->{} with unparseable required date(s)",
                so.source_symbol,
                so.new_symbol
            );
            continue;
        };
        spinoffs.push(SpinOff {
            source_symbol: so.source_symbol,
            new_symbol: so.new_symbol,
            ex_date,
            source_rate: so.source_rate,
            new_rate: so.new_rate,
            record_date: so.record_date.as_deref().and_then(parse_date),
            payable_date: so.payable_date.as_deref().and_then(parse_date),
            process_date,
            source_cusip: so.source_cusip,
            new_cusip: so.new_cusip,
        });
    }

    let day = |d: &Option<String>| d.as_deref().and_then(parse_date);
    let mut stock_dividends = Vec::new();
    for d in raw.corporate_actions.stock_dividends {
        let (Some(symbol), Some(ex_date), Some(rate), Some(process_date)) = (
            d.symbol.clone(),
            day(&d.ex_date),
            d.rate,
            day(&d.process_date),
        ) else {
            log::warn!(
                "corporate-actions: dropping a stock dividend of {:?} missing a required field",
                d.symbol
            );
            continue;
        };
        stock_dividends.push(StockDividend {
            symbol,
            ex_date,
            record_date: day(&d.record_date),
            payable_date: day(&d.payable_date),
            rate,
            process_date,
            cusip: d.cusip,
        });
    }

    let mut mergers = Vec::new();
    for (kind, raws) in [
        (MergerKind::Cash, raw.corporate_actions.cash_mergers),
        (MergerKind::Stock, raw.corporate_actions.stock_mergers),
        (
            MergerKind::StockAndCash,
            raw.corporate_actions.stock_and_cash_mergers,
        ),
    ] {
        for m in raws {
            let (Some(acquiree_symbol), Some(process_date)) =
                (m.acquiree_symbol.clone(), day(&m.process_date))
            else {
                log::warn!(
                    "corporate-actions: dropping a merger of {:?} missing a required field",
                    m.acquiree_symbol
                );
                continue;
            };
            mergers.push(Merger {
                kind,
                acquiree_symbol,
                acquirer_symbol: m.acquirer_symbol,
                acquiree_rate: m.acquiree_rate,
                acquirer_rate: m.acquirer_rate,
                cash_rate: m.cash_rate.or(m.rate),
                effective_date: day(&m.effective_date),
                payable_date: day(&m.payable_date),
                process_date,
            });
        }
    }

    let mut name_changes = Vec::new();
    for n in raw.corporate_actions.name_changes {
        let (Some(old_symbol), Some(new_symbol), Some(process_date)) = (
            n.old_symbol.clone(),
            n.new_symbol.clone(),
            day(&n.process_date),
        ) else {
            log::warn!(
                "corporate-actions: dropping a rename of {:?} missing a required field",
                n.old_symbol
            );
            continue;
        };
        name_changes.push(NameChange {
            old_symbol,
            new_symbol,
            process_date,
        });
    }

    let mut worthless_removals = Vec::new();
    for w in raw.corporate_actions.worthless_removals {
        let (Some(symbol), Some(process_date)) = (w.symbol.clone(), day(&w.process_date)) else {
            log::warn!(
                "corporate-actions: dropping a worthless removal of {:?} missing a required field",
                w.symbol
            );
            continue;
        };
        worthless_removals.push(WorthlessRemoval {
            symbol,
            process_date,
        });
    }

    CorporateActions {
        dividends,
        splits,
        spinoffs,
        stock_dividends,
        mergers,
        name_changes,
        worthless_removals,
    }
}

/// The query. It names no `data_quality`, so the vendor answers its default
/// `complete`: `all` adds unprocessed rows a past read must not see.
#[must_use]
pub fn query_url(data_url: &str, symbols_csv: &str, start: &str, end: &str) -> String {
    format!(
        "{data_url}/v1/corporate-actions?symbols={symbols_csv}\
         &types=cash_dividend,forward_split,reverse_split,spin_off,stock_dividend,\
         cash_merger,stock_merger,stock_and_cash_merger,name_change,worthless_removal\
         &start={start}&end={end}&limit=1000&sort=asc"
    )
}

/// Every action of `pages`, each entry of which may hold several answers back to
/// back: a live read's and a replay's one parse.
///
/// # Errors
/// A body that is not corporate actions.
pub fn parse_pages(pages: &[Bytes]) -> Result<CorporateActions, BrokerageError> {
    let mut acc = CorporateActions::default();
    for body in pages {
        for page in serde_json::Deserializer::from_slice(body).into_iter::<RawCaResponse>() {
            let page =
                parse_corporate_actions(page.map_err(|e| {
                    BrokerageError::Provider(format!("Alpaca corporate actions: {e}"))
                })?);
            acc.dividends.extend(page.dividends);
            acc.splits.extend(page.splits);
            acc.spinoffs.extend(page.spinoffs);
            acc.stock_dividends.extend(page.stock_dividends);
            acc.mergers.extend(page.mergers);
            acc.name_changes.extend(page.name_changes);
            acc.worthless_removals.extend(page.worthless_removals);
        }
    }
    Ok(acc)
}

impl AlpacaClient {
    /// Every requested action type for a batch of symbols over a date range, every
    /// page as sent. Batches `symbols` into one request (comma-separated).
    /// `start`/`end` are `YYYY-MM-DD`.
    ///
    /// `unit_split` is NOT requested: a unit *separation* (one SPAC unit → common
    /// share + warrant), not a price-adjusting split. Its wire shape
    /// (`old_symbol`/`new_symbol`/`alternate_symbol` + `effective_date`, no
    /// `symbol`/`ex_date`) would crash the `RawSplit` decode for the batch.
    ///
    /// # Errors
    /// The vendor's refusal.
    pub async fn corporate_actions_raw(
        &self,
        symbols: &[String],
        start: &str,
        end: &str,
    ) -> Result<Raw, BrokerageError> {
        let url = query_url(&self.data_url, &symbols.join(","), start, end);
        self.answered_raw(FORMAT, "corporate-actions", &url).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // AAPL's dividend and split rows' shape, the rates made up.
    const AAPL_CA_JSON: &str = r#"{
      "corporate_actions": {
        "cash_dividends": [
          {"cusip":"000000011","ex_date":"2026-05-11","foreign":false,"id":"00000001",
           "payable_date":"2026-05-14","process_date":"2026-05-14","rate":0.25,
           "record_date":"2026-05-11","special":false,"symbol":"AAPL"}
        ],
        "forward_splits": [
          {"cusip":"000000011","due_bill_redemption_date":"2026-03-03","ex_date":"2026-03-02",
           "id":"00000002","new_rate":4,"old_rate":1,"payable_date":"2026-02-27",
           "process_date":"2026-03-02","record_date":"2026-02-23","symbol":"AAPL"}
        ]
      },
      "next_page_token": null
    }"#;

    #[test]
    fn parse_aapl_dividend_and_split() {
        let raw: RawCaResponse = serde_json::from_str(AAPL_CA_JSON).unwrap();
        let ca = parse_corporate_actions(raw);

        assert_eq!(ca.dividends.len(), 1);
        let d = &ca.dividends[0];
        assert_eq!(d.symbol, "AAPL");
        assert_eq!(d.ex_date, NaiveDate::from_ymd_opt(2026, 5, 11).unwrap());
        assert_eq!(d.rate, 0.25);
        assert!(!d.special);
        assert_eq!(
            d.payable_date,
            Some(NaiveDate::from_ymd_opt(2026, 5, 14).unwrap())
        );
        assert_eq!(d.cusip.as_deref(), Some("000000011"));

        assert_eq!(ca.splits.len(), 1);
        let s = &ca.splits[0];
        assert_eq!(s.new_rate, 4.0);
        assert_eq!(s.old_rate, 1.0);
        assert!(matches!(s.kind, SplitKind::Forward));
        assert_eq!(s.ex_date, NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
    }

    // Regression: a live `unit_splits` bucket (the shape of the Alpaca
    // `/v1/corporate-actions` response — AACI unit separation, effective
    // 2026-09-01) carries `old_symbol`/`new_symbol`/`alternate_symbol` +
    // `effective_date` and NO `symbol`/`ex_date`. It is incompatible with
    // `RawSplit`. The whole-batch
    // decode must still succeed (serde ignores the unknown bucket) and the
    // unit split must be excluded — only the forward split survives. Before the
    // fix, requesting `unit_split` made `resp.json::<RawCaResponse>()` fail with
    // a decode error that the retry envelope mis-treated as transient, failing
    // the entire corporate-actions stage.
    #[test]
    fn ignores_unit_splits_bucket_without_decode_error() {
        let json = r#"{
          "corporate_actions": {
            "forward_splits": [
              {"cusip":"000000011","ex_date":"2026-03-02","id":"00000002","new_rate":4,
               "old_rate":1,"process_date":"2026-03-02","symbol":"AAPL"}
            ],
            "unit_splits": [
              {"alternate_cusip":"0000020A","alternate_rate":0.5,"alternate_symbol":"AACIW",
               "effective_date":"2026-09-01","id":"00000003","new_cusip":"00000013A",
               "new_rate":1,"new_symbol":"AACI","old_cusip":"0000021A","old_rate":1,
               "old_symbol":"AACIU","process_date":"2026-09-01"}
            ]
          },
          "next_page_token": null
        }"#;
        // The decode itself must not error on the symbol-less unit_splits row.
        let raw: RawCaResponse = serde_json::from_str(json).unwrap();
        let ca = parse_corporate_actions(raw);
        // Only the forward split survives; the unit separation is excluded.
        assert_eq!(ca.splits.len(), 1);
        assert!(matches!(ca.splits[0].kind, SplitKind::Forward));
        assert_eq!(ca.splits[0].symbol, "AAPL");
    }

    // The shape of the 2026-06-28 `?types=spin_off` response, the rates made up:
    //   GEHC (GE spin-off, all optional dates present + a `due_bill_redemption_date`
    //         that must be ignored),
    //   GEV  (GE spin-off, record/payable absent → None),
    //   SNDK (WDC spin-off).
    const SPIN_OFF_JSON: &str = r#"{
      "corporate_actions": {
        "spin_offs": [
          {"due_bill_redemption_date":"2026-02-04","ex_date":"2026-02-03",
           "id":"00000000-0000-0000-0000-000000000012","new_cusip":"00000014A",
           "new_rate":0.5,"new_symbol":"GEHC","payable_date":"2026-02-02",
           "process_date":"2026-02-03","record_date":"2026-01-15",
           "source_cusip":"000000012","source_rate":1,"source_symbol":"GE"},
          {"ex_date":"2026-04-01","id":"00000000-0000-0000-0000-000000000050",
           "new_cusip":"0000022A","new_rate":0.2,"new_symbol":"GEV",
           "process_date":"2026-04-01","source_cusip":"000000012","source_rate":1,
           "source_symbol":"GE"},
          {"ex_date":"2026-05-04","id":"00000000-0000-0000-0000-000000000002",
           "new_cusip":"00000015A","new_rate":0.1,"new_symbol":"SNDK",
           "payable_date":"2026-05-04","process_date":"2026-05-04",
           "record_date":"2026-04-22","source_cusip":"000000016","source_rate":1,
           "source_symbol":"WDC"}
        ]
      },
      "next_page_token": null
    }"#;

    #[test]
    fn parse_spin_off_frame_keys_on_parent() {
        let raw: RawCaResponse = serde_json::from_str(SPIN_OFF_JSON).unwrap();
        let ca = parse_corporate_actions(raw);
        // No dividends/splits in this frame; three spin-offs.
        assert!(ca.dividends.is_empty());
        assert!(ca.splits.is_empty());
        assert_eq!(ca.spinoffs.len(), 3);

        // GEHC: keyed on the PARENT (GE), parent's ex_date, all optional dates
        // present, `due_bill_redemption_date` ignored.
        let gehc = &ca.spinoffs[0];
        assert_eq!(gehc.source_symbol, "GE");
        assert_eq!(gehc.new_symbol, "GEHC");
        assert_eq!(gehc.ex_date, NaiveDate::from_ymd_opt(2026, 2, 3).unwrap());
        assert_eq!(gehc.source_rate, 1.0);
        assert_eq!(gehc.new_rate, 0.5);
        assert_eq!(
            gehc.record_date,
            Some(NaiveDate::from_ymd_opt(2026, 1, 15).unwrap())
        );
        assert_eq!(
            gehc.payable_date,
            Some(NaiveDate::from_ymd_opt(2026, 2, 2).unwrap())
        );
        assert_eq!(gehc.source_cusip.as_deref(), Some("000000012"));
        assert_eq!(gehc.new_cusip.as_deref(), Some("00000014A"));

        // GEV: same parent GE, but record/payable ABSENT → None (the frame
        // omits them for 2024 GE/MMM spin-offs).
        let gev = &ca.spinoffs[1];
        assert_eq!(gev.source_symbol, "GE");
        assert_eq!(gev.new_symbol, "GEV");
        assert_eq!(gev.ex_date, NaiveDate::from_ymd_opt(2026, 4, 1).unwrap());
        assert_eq!(gev.record_date, None);
        assert_eq!(gev.payable_date, None);

        // SNDK: parent WDC.
        let sndk = &ca.spinoffs[2];
        assert_eq!(sndk.source_symbol, "WDC");
        assert_eq!(sndk.new_symbol, "SNDK");
        assert_eq!(sndk.ex_date, NaiveDate::from_ymd_opt(2026, 5, 4).unwrap());
    }

    // The merger and rename rows are shaped as the 2026-10-26 probe's, ids,
    // cusips and rates made up; the stock dividend and worthless removal follow the reference.
    #[test]
    fn parse_reads_the_new_buckets() {
        let json = r#"{"corporate_actions":{
          "stock_dividends":[{"symbol":"SD","cusip":"000000001","rate":0.05,
            "ex_date":"2024-03-01","process_date":"2024-03-05"}],
          "cash_mergers":[{"acquiree_symbol":"TWTR","effective_date":"2026-06-01",
            "process_date":"2026-06-01","rate":50.5}],
          "stock_mergers":[{"acquiree_rate":1,"acquiree_symbol":"XLNX","acquirer_rate":1.5,
            "acquirer_symbol":"AMD","effective_date":"2026-07-01","process_date":"2026-07-01"}],
          "stock_and_cash_mergers":[{"acquiree_symbol":"SC","acquirer_symbol":"BUY",
            "acquiree_rate":1,"acquirer_rate":0.5,"cash_rate":10.5,
            "effective_date":"2024-05-01","payable_date":"2024-05-03","process_date":"2024-05-01"}],
          "name_changes":[{"new_cusip":"0000023A","new_symbol":"META","old_cusip":"0000023A",
            "old_symbol":"FB","process_date":"2026-08-03"}],
          "worthless_removals":[{"symbol":"WR","cusip":"000000002","process_date":"2024-07-01"}]
        },"next_page_token":null}"#;
        let raw: RawCaResponse = serde_json::from_str(json).unwrap();
        let ca = parse_corporate_actions(raw);
        let day = |d: &str| d.parse::<NaiveDate>().unwrap();

        assert_eq!(
            ca.stock_dividends,
            [StockDividend {
                symbol: "SD".into(),
                ex_date: day("2024-03-01"),
                record_date: None,
                payable_date: None,
                rate: 0.05,
                process_date: day("2024-03-05"),
                cusip: Some("000000001".into()),
            }]
        );
        let kinds: Vec<MergerKind> = ca.mergers.iter().map(|m| m.kind).collect();
        assert_eq!(
            kinds,
            [
                MergerKind::Cash,
                MergerKind::Stock,
                MergerKind::StockAndCash
            ]
        );
        let twtr = &ca.mergers[0];
        assert_eq!(
            (
                twtr.acquiree_symbol.as_str(),
                twtr.cash_rate,
                twtr.acquirer_symbol.as_deref()
            ),
            ("TWTR", Some(50.5), None)
        );
        assert_eq!(twtr.effective_date, Some(day("2026-06-01")));
        let xlnx = &ca.mergers[1];
        assert_eq!(
            (xlnx.acquiree_rate, xlnx.acquirer_rate, xlnx.cash_rate),
            (Some(1.0), Some(1.5), None)
        );
        assert_eq!(xlnx.acquirer_symbol.as_deref(), Some("AMD"));
        let sc = &ca.mergers[2];
        assert_eq!(
            (sc.cash_rate, sc.payable_date),
            (Some(10.5), Some(day("2024-05-03")))
        );
        assert_eq!(
            ca.name_changes,
            [NameChange {
                old_symbol: "FB".into(),
                new_symbol: "META".into(),
                process_date: day("2026-08-03"),
            }]
        );
        assert_eq!(
            ca.worthless_removals,
            [WorthlessRemoval {
                symbol: "WR".into(),
                process_date: day("2024-07-01"),
            }]
        );
    }

    #[test]
    fn a_malformed_row_drops_alone() {
        for (case, json, dividends) in [
            (
                "a dividend's ex_date",
                r#"{"corporate_actions":{"cash_dividends":[
            {"symbol":"BAD","ex_date":"not-a-date","process_date":"2026-01-01","rate":1.0}
        ]},"next_page_token":null}"#,
                0,
            ),
            (
                "a spin-off's ex_date",
                r#"{"corporate_actions":{"spin_offs":[
            {"source_symbol":"BAD","new_symbol":"CHILD","ex_date":"not-a-date",
             "process_date":"2026-01-01","source_rate":1,"new_rate":0.5}
        ]},"next_page_token":null}"#,
                0,
            ),
            (
                "a stock dividend's null rate and a rename's missing date, beside a whole dividend",
                r#"{"corporate_actions":{
          "cash_dividends":[{"symbol":"AAPL","ex_date":"2026-05-11","process_date":"2026-05-14","rate":0.25}],
          "stock_dividends":[{"symbol":"SD","ex_date":"2024-03-01","process_date":"2024-03-05","rate":null}],
          "name_changes":[{"old_symbol":"FB","new_symbol":"META"}]
        },"next_page_token":null}"#,
                1,
            ),
        ] {
            let raw: RawCaResponse = serde_json::from_str(json).unwrap();
            let ca = parse_corporate_actions(raw);
            assert_eq!(ca.dividends.len(), dividends, "{case}");
            assert!(ca.spinoffs.is_empty(), "{case}");
            assert!(ca.stock_dividends.is_empty(), "{case}");
            assert!(ca.name_changes.is_empty(), "{case}");
        }
    }
}
