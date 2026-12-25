//! `get/constituents`: an index's or a fund's members, joined by the kernel.
//! A member source states each member's symbol, weight and name, read down the
//! walk as a now answer like any product ([`super::reference`] types it);
//! [`Hub::constituents`] keeps the `limit` largest, then joins on `listings`
//! (name, sector, industry: one taxonomy on every row) and one now `quotes`
//! read of the members, each quote with its day figures as `get/quotes` states
//! them ([`crate::quotes::figures`]). A member no quote answers keeps its row,
//! its day figures null. `sources` names who gave each column, as `details`
//! does; rows run largest `weight` first, then by symbol.

use std::collections::HashMap;

use arrow::array::{Array, AsArray, RecordBatch};
use arrow::datatypes::{Decimal128Type, Int64Type};
use futures_util::StreamExt;
use rust_decimal::Decimal;
use taji_brokerage::read::dec_at;
use taji_brokerage::reference::Source;
use taji_brokerage::reference::constituents::{self as typed, Row};
use taji_brokerage::{DataProduct, Get, InstrumentClass, Policy, ProviderId, ReadError, Subject};

use super::listings::{self, Profile};
use super::store::Paid;
use super::{HistoryPlane, Hub};

/// The source of the columns `listings` states.
const LISTINGS: &str = "listings";

/// Members' days read at once, as a native read's symbols are.
const DAYS_PARALLEL: usize = 8;

/// Refuses a `constituents` ask that is not today's members of one index or
/// fund: the member source states no other day.
///
/// # Errors
/// `BadAsk` naming why.
pub(super) fn asked(g: &Get) -> Result<(), ReadError> {
    let bad = |reason: &str| {
        Err(ReadError::BadAsk {
            reason: reason.into(),
        })
    };
    let [item] = g.symbols.as_slice() else {
        return bad("get/constituents reads one index or fund");
    };
    let classes = [InstrumentClass::Index, InstrumentClass::Equity];
    if !item.class().is_some_and(|class| classes.contains(&class)) {
        return bad("get/constituents reads an index: or a fund's equity: item");
    }
    if g.from.is_some() || g.at.is_some() || g.words.contains_key("to") {
        return bad("get/constituents states today's members: it takes no at, from or to");
    }
    Ok(())
}

/// One member's quote, its day figures in place: who answered it and when
/// it was known.
#[derive(Debug, Clone, Default, PartialEq)]
struct Quoted {
    provider: Option<ProviderId>,
    last: Option<Decimal>,
    change: Option<Decimal>,
    change_pct: Option<Decimal>,
    delayed: Option<bool>,
    knowable_utc: i64,
}

/// `rows` largest `weight` first, then by symbol, a weightless one last; the
/// first `limit` of them, else all.
fn largest(mut rows: Vec<Row>, limit: Option<usize>) -> Vec<Row> {
    rows.sort_by(|a, b| {
        (b.weight.is_some().cmp(&a.weight.is_some()))
            .then(b.weight.cmp(&a.weight))
            .then(a.symbol.cmp(&b.symbol))
    });
    rows.truncate(limit.unwrap_or(usize::MAX));
    rows
}

/// `members`, a member source's rows, each with its listing and quote: per
/// column the one input that states it (`name` the listing's, else the
/// member source's), known when the latest of its inputs was, and every
/// input known by `cut` at the latest, a read at now being known at it.
fn compose(
    members: Vec<Row>,
    member_source: Option<ProviderId>,
    listed: &HashMap<String, Profile>,
    quoted: &HashMap<String, Quoted>,
    cut: i64,
) -> Vec<Row> {
    (members.into_iter())
        .map(|member| {
            let listing = listed.get(&member.symbol);
            let quote = quoted.get(&member.symbol);
            let mut sources = Vec::new();
            let mut stated = |column: &str, provider: Option<&str>, stated: bool| {
                if let (true, Some(provider)) = (stated, provider) {
                    sources.push(Source {
                        column: column.into(),
                        provider: provider.into(),
                    });
                }
            };
            let from_member = member_source.map(ProviderId::wire);
            let from_quote = quote.and_then(|q| q.provider).map(ProviderId::wire);
            let listed_name = listing.and_then(|l| l.name.clone());
            let name_source = if listed_name.is_some() {
                Some(LISTINGS)
            } else {
                from_member
            };
            let name = listed_name.or(member.name);
            let sector = listing.and_then(|l| l.sector.clone());
            let industry = listing.and_then(|l| l.industry.clone());
            let (last, change, change_pct, delayed) = quote.map_or((None, None, None, None), |q| {
                (q.last, q.change, q.change_pct, q.delayed)
            });
            stated("name", name_source, name.is_some());
            stated("sector", Some(LISTINGS), sector.is_some());
            stated("industry", Some(LISTINGS), industry.is_some());
            stated("weight", from_member, member.weight.is_some());
            stated("last", from_quote, last.is_some());
            stated("change", from_quote, change.is_some());
            stated("change_pct", from_quote, change_pct.is_some());
            stated("delayed", from_quote, delayed.is_some());
            let knowable_utc = (listing.map(|l| l.built_utc).into_iter())
                .chain(quote.map(|q| q.knowable_utc))
                .fold(member.knowable_utc, i64::max)
                .min(cut);
            Row {
                symbol: member.symbol,
                name,
                sector,
                industry,
                weight: member.weight,
                last,
                change,
                change_pct,
                delayed,
                knowable_utc,
                sources,
            }
        })
        .collect()
}

/// `batch`, the member source's [`typed`] rows, as rows.
fn members(batch: &RecordBatch) -> Vec<Row> {
    let column = |name: &str| {
        batch
            .column_by_name(name)
            .expect("the constituents schema's")
    };
    let (symbol, name) = (
        column("symbol").as_string::<i32>(),
        column("name").as_string::<i32>(),
    );
    let weight = column("weight").as_primitive::<Decimal128Type>();
    let knowable = column("knowable_utc").as_primitive::<Int64Type>();
    (0..batch.num_rows())
        .map(|i| Row {
            symbol: symbol.value(i).to_string(),
            name: name.is_valid(i).then(|| name.value(i).to_string()),
            weight: dec_at(weight, i),
            knowable_utc: knowable.value(i),
            ..Row::default()
        })
        .collect()
}

impl Hub {
    /// `batch`, the members of one index or fund as `member_source` states
    /// them, the `limit` [`largest`] joined at `cut` ([`compose`]) on their
    /// listings and one now quotes read through this hub's walk, unpinned; a
    /// quote read refused whole leaves every member's day figures null.
    ///
    /// # Errors
    /// A joined row the schema refuses, in words.
    pub(super) async fn constituents(
        &self,
        batch: &RecordBatch,
        member_source: Option<ProviderId>,
        limit: Option<usize>,
        cut: i64,
        policy: &Policy,
    ) -> Result<RecordBatch, String> {
        let members = largest(members(batch), limit);
        let symbols: Vec<String> = members.iter().map(|m| m.symbol.clone()).collect();
        let listed = listings::profiles(&self.store, symbols.clone()).unwrap_or_else(|why| {
            log::warn!("constituents: no listings: {why}");
            HashMap::new()
        });
        let items: Vec<Subject> = (symbols.iter())
            .filter_map(|s| Subject::of_row(InstrumentClass::Equity, s).ok())
            .collect();
        let quoted = self.quoted_members(items, cut, policy).await;
        typed::to_batch(&compose(members, member_source, &listed, &quoted, cut))
            .map_err(|e| e.to_string())
    }

    /// `items`' quotes now, each by its symbol with its day figures as
    /// `get/quotes` states them; none for a member no provider quotes.
    async fn quoted_members(
        &self,
        items: Vec<Subject>,
        cut: i64,
        policy: &Policy,
    ) -> HashMap<String, Quoted> {
        let clock = taji_types::clock::now();
        let read = Get {
            at: Some(clock.as_second()),
            ..Get::new(DataProduct::Quotes, items, cut)
        };
        let unpinned = Policy {
            provider: None,
            prefer: None,
            ..*policy
        };
        let answer = match HistoryPlane::fetch(self, &read, &unpinned, &Paid::default()).await {
            Ok(answer) => answer,
            Err(e) => {
                log::warn!("constituents: no quotes: {}", super::reason(&e));
                return HashMap::new();
            }
        };
        let rows: Vec<_> = (answer.parts.iter())
            .filter_map(|part| Some((part.symbol.clone()?, super::get::quote_row(part)?)))
            .collect();
        let plane: &dyn HistoryPlane = self;
        // Collected first: a lazy `map` held across the await is a future
        // rustc cannot prove `Send` for.
        let days: Vec<_> = rows
            .into_iter()
            .map(|(item, row)| async move {
                let last = row
                    .last
                    .map(|price| (price, row.last_ts.unwrap_or(row.ts) / 1_000_000));
                let (change, change_pct) = match crate::quotes::day(plane, &item, clock).await {
                    Ok(day) => {
                        let figures = crate::quotes::figures(&day, last, clock);
                        (figures.change, figures.change_pct)
                    }
                    Err(e) => {
                        log::warn!("constituents: no day for {item}: {}", super::reason(&e));
                        (None, None)
                    }
                };
                let quote = Quoted {
                    provider: row.provider,
                    last: row.last,
                    change,
                    change_pct,
                    delayed: row.delayed,
                    knowable_utc: row.ts_init / 1_000_000_000,
                };
                (item.key(), quote)
            })
            .collect();
        futures_util::stream::iter(days)
            .buffer_unordered(DAYS_PARALLEL)
            .collect()
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    fn member(symbol: &str, weight: Option<&str>, name: Option<&str>) -> Row {
        Row {
            symbol: symbol.into(),
            name: name.map(Into::into),
            weight: weight.map(d),
            knowable_utc: 100,
            ..Row::default()
        }
    }

    fn sources(row: &Row) -> Vec<(&str, &str)> {
        (row.sources.iter())
            .map(|s| (s.column.as_str(), s.provider.as_str()))
            .collect()
    }

    /// The listing names and classes, the member source weighs, the quote
    /// prices; a member none lists or quotes keeps its row with nulls, and
    /// rows run by weight, then symbol, a weightless one last.
    #[test]
    fn constituents_join_each_column_off_its_one_source() {
        let ssga = taji_alpaca::provider();
        let quoter = taji_tradestation::provider();
        let listed = HashMap::from([(
            "AAPL".to_string(),
            Profile {
                name: Some("Apple Inc.".into()),
                sector: Some("Information Technology".into()),
                industry: Some("Computers & Hardware".into()),
                built_utc: 50,
            },
        )]);
        let quoted = HashMap::from([(
            "AAPL".to_string(),
            Quoted {
                provider: Some(quoter),
                last: Some(d("200")),
                change: Some(d("2")),
                change_pct: Some(d("1.0101")),
                delayed: Some(false),
                knowable_utc: 150,
            },
        )]);
        let members = vec![
            member("ZZZ", Some("0.5"), None),
            member("BRK.B", Some("1.6"), Some("BERKSHIRE HATHAWAY INC CL B")),
            member("AAPL", Some("6.9"), Some("APPLE INC")),
            member("NOW", None, None),
            member("ABC", Some("0.5"), None),
        ];
        let rows = compose(largest(members, None), Some(ssga), &listed, &quoted, 120);
        let symbols: Vec<&str> = rows.iter().map(|r| r.symbol.as_str()).collect();
        assert_eq!(symbols, ["AAPL", "BRK.B", "ABC", "ZZZ", "NOW"]);
        let aapl = &rows[0];
        assert_eq!(
            (
                aapl.name.as_deref(),
                aapl.sector.as_deref(),
                aapl.industry.as_deref(),
                aapl.weight,
                aapl.last,
                aapl.change_pct,
                aapl.delayed,
                aapl.knowable_utc,
            ),
            (
                Some("Apple Inc."),
                Some("Information Technology"),
                Some("Computers & Hardware"),
                Some(d("6.9")),
                Some(d("200")),
                Some(d("1.0101")),
                Some(false),
                120,
            ),
            "a quote landing after the read's instant is known at it"
        );
        assert_eq!(
            sources(aapl),
            [
                ("name", "listings"),
                ("sector", "listings"),
                ("industry", "listings"),
                ("weight", "alpaca"),
                ("last", "tradestation"),
                ("change", "tradestation"),
                ("change_pct", "tradestation"),
                ("delayed", "tradestation"),
            ]
        );
        let brk = &rows[1];
        assert_eq!(
            (
                brk.name.as_deref(),
                brk.sector.as_deref(),
                brk.last,
                brk.change,
                brk.knowable_utc,
            ),
            (Some("BERKSHIRE HATHAWAY INC CL B"), None, None, None, 100)
        );
        assert_eq!(sources(brk), [("name", "alpaca"), ("weight", "alpaca")]);
        assert_eq!(sources(&rows[4]), []);
        assert!(typed::to_batch(&rows).is_ok());
    }

    use std::sync::Arc;
    use taji_brokerage::data_request::{CostClass, ProviderCap};
    use taji_brokerage::{Answer, QuoteTick, TradeTick};
    use taji_plugin::Cx;
    use taji_plugin::vendor::{Facts, Plan, Seated, Source as Vendor, Span, Unit, VendorError};

    /// No bars, as `cboe-daily`'s row: the walk orders the sources that
    /// carry a bars table row.
    static NO_BARS: ProviderCap = ProviderCap {
        classes: &[],
        intervals: &[],
        first: &[],
        narrowed: &[],
        depth: &[],
        adjustments: &[],
        volumeless: &[],
        cost: CostClass::Free,
        rate_per_min: 0,
        native: &[],
        clip_s: &[],
        basisless: false,
        forms_day: false,
    };

    /// A member source of `$SPX` and the fund `SIMF`, as `ssga` answers them.
    struct Members;

    static MEMBERS: Facts = Facts {
        id: "toy-members",
        reads: &[
            (InstrumentClass::Index, DataProduct::Constituents, Span::Now),
            (
                InstrumentClass::Equity,
                DataProduct::Constituents,
                Span::Now,
            ),
        ],
        permits: 2,
        bars_cap: Some(&NO_BARS),
        ..Facts::NONE
    };

    /// A keyless equity quoter, its quotes the hub's test ones
    /// ([`Hub::answer_quotes`]).
    struct Quotes;

    static QUOTES: Facts = Facts {
        id: "toy-quotes",
        reads: &[(InstrumentClass::Equity, DataProduct::Quotes, Span::Now)],
        permits: 2,
        bars_cap: Some(&NO_BARS),
        ..Facts::NONE
    };

    fn seated() -> Option<Seated> {
        Some(Seated {
            history: None,
            live: None,
            kept: true,
        })
    }

    #[async_trait::async_trait]
    impl Vendor for Members {
        fn facts(&self) -> &'static Facts {
            &MEMBERS
        }
        fn seat(&self, _: &Cx) -> Option<Seated> {
            seated()
        }
        async fn probe(&self, _: &Cx) -> Option<Plan> {
            None
        }
        async fn read(&self, _: &Cx, ask: &Unit) -> Result<serde_json::Value, VendorError> {
            let asked = ask.symbol().unwrap_or_default();
            if asked != "$SPX" && asked != "SIMF" {
                return Err(VendorError::NoSource(format!(
                    "toy-members reads $SPX and SIMF, not {asked}"
                )));
            }
            assert_eq!(ask.limit, None, "the source is never told the cut");
            Ok(serde_json::json!({"rows": [
                {"symbol": "BRK.B", "name": "BERKSHIRE HATHAWAY INC CL B", "weight": "1.62",
                 "knowable_utc": 100},
                {"symbol": "AAPL", "name": "APPLE INC", "weight": "6.9", "knowable_utc": 100},
                {"symbol": "ZZZZQ", "name": null, "weight": "0.01", "knowable_utc": 100},
            ]}))
        }
    }

    #[async_trait::async_trait]
    impl Vendor for Quotes {
        fn facts(&self) -> &'static Facts {
            &QUOTES
        }
        fn seat(&self, _: &Cx) -> Option<Seated> {
            seated()
        }
        async fn probe(&self, _: &Cx) -> Option<Plan> {
            None
        }
        async fn read(&self, _: &Cx, _: &Unit) -> Result<serde_json::Value, VendorError> {
            Err(VendorError::NoSource(
                "toy-quotes reads quotes alone".into(),
            ))
        }
    }

    fn get(rt: &tokio::runtime::Runtime, hub: &Hub, symbols: &[&str]) -> Result<Answer, ReadError> {
        cut(rt, hub, symbols, None)
    }

    fn cut(
        rt: &tokio::runtime::Runtime,
        hub: &Hub,
        symbols: &[&str],
        limit: Option<usize>,
    ) -> Result<Answer, ReadError> {
        let now = taji_types::clock::now().as_second();
        let symbols = symbols.iter().map(|s| s.parse().unwrap()).collect();
        let g = Get {
            limit,
            ..Get::new(DataProduct::Constituents, symbols, now)
        };
        let answer = rt.block_on(hub.get(&g, &Policy::default(), now))?;
        Ok(answer.expect("rows, not a miss"))
    }

    /// Through the hub: the member source's rows down the walk, joined on the
    /// listings and the quotes, a fund's as an index's; `limit` is the largest
    /// by weight, no other quoted; an index it does not state is `not_served`
    /// naming it and why; two indices are the ask's fault.
    #[test]
    fn a_member_source_is_joined_through_the_hub() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let store = super::super::store::Store::new(tmp.path().to_path_buf());
        listings::embed(&store).unwrap();
        let hub = Hub::sourced(
            Vec::new(),
            vec![Arc::new(Members), Arc::new(Quotes)],
            rt.handle().clone(),
            store,
        );
        let (members, quoter) = (
            ProviderId::from_wire("toy-members").unwrap(),
            ProviderId::from_wire("toy-quotes").unwrap(),
        );
        super::super::fake::reseat(&hub, members);
        super::super::fake::reseat(&hub, quoter);
        hub.answer_quotes(
            Some(QuoteTick {
                volume: None,
                day: None,
                symbol: "AAPL".into(),
                class: InstrumentClass::Equity,
                provider: quoter,
                bid_price: Some(d("199.9")),
                ask_price: Some(d("200.1")),
                bid_size: None,
                ask_size: None,
                ts_event: None,
                ts_init: 1,
                delayed: Some(true),
                halted: None,
                session: None,
            }),
            Some(TradeTick {
                symbol: "AAPL".into(),
                class: InstrumentClass::Equity,
                provider: quoter,
                price: d("200"),
                size: None,
                exchange: None,
                conditions: Vec::new(),
                ts_event: None,
                ts_init: 1,
                delayed: Some(true),
                last_eligible: None,
                aggressor: None,
                off_exchange: None,
                bid: None,
                ask: None,
                side: None,
            }),
        );

        let answer = get(&rt, &hub, &["index:$SPX"]).expect("answered");
        let [part] = answer.parts.as_slice() else {
            panic!("one part: {answer:?}");
        };
        assert_eq!(part.provider, Some(members));
        let batch = part.rows.batch().expect("rows");
        assert_eq!(batch.schema(), typed::schema());
        let text = |column: &str| -> Vec<Option<String>> {
            let column = batch.column_by_name(column).unwrap().as_string::<i32>();
            column.iter().map(|v| v.map(str::to_string)).collect()
        };
        let s = |v: &str| Some(v.to_string());
        assert_eq!(text("symbol"), [s("AAPL"), s("BRK.B"), s("ZZZZQ")]);
        let listed = listings::profiles(&hub.store, vec!["AAPL".into(), "BRK.B".into()]).unwrap();
        assert_eq!(
            text("sector")[..2],
            [
                listed["AAPL"].sector.clone(),
                listed["BRK.B"].sector.clone()
            ]
        );
        assert!(
            text("sector")[0].is_some(),
            "the bundled listings class AAPL"
        );
        assert_eq!(text("name")[2], None);
        let last = batch
            .column_by_name("last")
            .unwrap()
            .as_primitive::<Decimal128Type>();
        assert_eq!(
            (0..3).map(|i| dec_at(last, i)).collect::<Vec<_>>(),
            [Some(d("200")), None, None],
            "a member no quote answers keeps its row"
        );
        let delayed = batch.column_by_name("delayed").unwrap().as_boolean();
        assert_eq!((delayed.value(0), delayed.is_null(1)), (true, true));
        let quoted = super::super::details::sources_of(&batch.slice(0, 1));
        assert!(quoted.contains(&("weight".into(), "toy-members".into())));
        assert!(quoted.contains(&("last".into(), "toy-quotes".into())));
        assert!(quoted.contains(&("sector".into(), "listings".into())));

        let symbols = |limit| -> Vec<String> {
            let answer = cut(&rt, &hub, &["equity:SIMF"], limit).expect("answered");
            let column = answer.parts[0].rows.batch().unwrap().column(0).clone();
            let column = column.as_string::<i32>();
            column.iter().map(|v| v.unwrap().to_string()).collect()
        };
        let asked = hub.quote_asks().len();
        assert_eq!(symbols(Some(1)), ["AAPL"], "the file lists BRK.B first");
        assert_eq!(hub.quote_asks()[asked..], [["AAPL"]]);
        assert_eq!(symbols(None), ["AAPL", "BRK.B", "ZZZZQ"]);

        match get(&rt, &hub, &["index:$NDX"]) {
            Err(ReadError::NotServed { skipped, .. }) => assert!(
                skipped
                    .iter()
                    .any(|s| s.provider == members && s.reason.contains("$NDX")),
                "{skipped:?}"
            ),
            other => panic!("not served: {other:?}"),
        }
        assert!(matches!(
            get(&rt, &hub, &["index:$SPX", "index:$NDX"]),
            Err(ReadError::BadAsk { .. })
        ));
    }

    #[test]
    fn constituents_ask_one_index_or_fund_now() {
        let spx: Subject = "index:$SPX".parse().unwrap();
        let ndx: Subject = "index:$NDX".parse().unwrap();
        let g = Get::new(DataProduct::Constituents, vec![spx.clone()], 10);
        assert!(asked(&g).is_ok());
        let of = |item: &str| {
            asked(&Get::new(
                DataProduct::Constituents,
                vec![item.parse().unwrap()],
                10,
            ))
        };
        assert!(of("equity:XLK").is_ok());
        for other in ["crypto:BTC/USD", "forex:EUR/USD", "future:ESZ26"] {
            match of(other) {
                Err(ReadError::BadAsk { reason }) => assert!(
                    reason.contains("index:") && reason.contains("equity:"),
                    "{other}: {reason}"
                ),
                other => panic!("a 400: {other:?}"),
            }
        }
        for refused in [
            Get::new(DataProduct::Constituents, vec![spx.clone(), ndx], 10),
            Get::new(DataProduct::Constituents, Vec::new(), 10),
            Get {
                from: Some(1),
                ..g.clone()
            },
            Get {
                at: Some(1),
                ..g.clone()
            },
            Get {
                words: [("to".to_string(), "1".to_string())].into(),
                ..g.clone()
            },
        ] {
            assert!(
                matches!(asked(&refused), Err(ReadError::BadAsk { .. })),
                "{refused:?}"
            );
        }
        for word in ["at", "from", "to"] {
            assert!(
                super::super::products::query_word(DataProduct::Constituents, word).is_err(),
                "{word}"
            );
        }
    }
}
