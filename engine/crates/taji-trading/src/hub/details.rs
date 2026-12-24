//! `get/details`: one instrument's details row composed off the linked
//! sources. Each source maps its own answers in its `sources/<provider>.rs`
//! (`details_rows` over the reads its `DETAILS_FROM` names); [`Hub::details`]
//! asks them in parallel and keeps, per column, the first stated value in
//! [`Ties::details`]' order for the class and the column's group, the user's list
//! ([`super::preferred`]) before it, within one source the first of its rows
//! (each read's) that states it. `listings`
//! (FinanceDatabase, [`listings::detailed`]) states identity and profile after
//! every vendor, for a read of today: with nothing linked Symbol info still
//! fills. `sources` names who gave each column.

use std::collections::BTreeMap;
use std::sync::Arc;

use arrow::array::{Array, ArrayRef, RecordBatch, new_null_array};
use serde_json::Value;
use taji_brokerage::data_request::Ties;
use taji_brokerage::details::exchange_word;
use taji_brokerage::reference::Source;
use taji_brokerage::reference::details::{self as typed, Row};
use taji_brokerage::{
    DataProduct, EquitySession, Get, InstrumentClass, Policy, ProviderId, ReadError,
};

use super::products::{self, ProductRefusal, Span, Unit};
use super::store::Paid;
use super::{HistoryPlane, Hub, listings, plugin, reference, ties};
pub(crate) use taji_plugin::vendor::read::{place, text};

/// The column groups, in [`ranks`]' order.
const GROUPS: [&str; 4] = ["identity", "profile", "contract", "stats"];

/// A `details` column's group word.
fn group(column: &str) -> &'static str {
    match column {
        "sector" | "industry" | "description" | "ceo" | "headquarters" | "employees"
        | "founded_year" | "homepage" | "logo_url" => "profile",
        "price_decimals"
        | "price_fraction"
        | "session_hours"
        | "session_liquid_hours"
        | "session_time_zone"
        | "expiry_date"
        | "underlying"
        | "strike"
        | "right" => "contract",
        "market_cap" | "pe" | "pb" | "eps_ttm" | "beta" | "shares_outstanding" | "float"
        | "high_52w" | "low_52w" | "high_52w_date" | "low_52w_date" | "avg_volume_10d"
        | "avg_volume_30d" | "avg_volume_2w" | "avg_volume_3m" | "avg_volume_1y"
        | "dividend_yield" | "dividend_per_share" | "ex_dividend_date" | "next_earnings" => "stats",
        _ => "identity",
    }
}

/// [`Ties::details`]' order for `class` and `group`, best first.
fn order(ties: &Ties, class: InstrumentClass, group: &str) -> &'static [&'static str] {
    (ties.details.iter())
        .find(|(c, g, _)| (*c, *g) == (class, group))
        .map_or(&[], |(.., order)| order)
}

/// Every provider [`Ties::details`] names for `class`, once, in first-named
/// order.
fn providers(ties: &Ties, class: InstrumentClass) -> Vec<ProviderId> {
    let mut providers = Vec::new();
    for (_, _, order) in ties.details.iter().filter(|(c, ..)| *c == class) {
        for provider in order.iter().filter_map(|id| ProviderId::from_wire(id)) {
            if !providers.contains(&provider) {
                providers.push(provider);
            }
        }
    }
    providers
}

/// Whether `provider`'s facts read `class`'s details.
fn states(provider: ProviderId, class: InstrumentClass) -> bool {
    (products::reads(provider).iter())
        .any(|(of, product, _)| (*of, *product) == (class, DataProduct::Details))
}

/// The source after every vendor in identity and profile.
const LISTINGS: &str = "listings";

/// Whether `listings` states `group`.
fn listed(group: &str) -> bool {
    matches!(group, "identity" | "profile")
}

/// Each group the build's [`Ties::details`] orders for `class`, as its word,
/// and its sources' wire names, `listings` after every vendor where it states
/// the group of a class it holds.
#[must_use]
pub fn ranks(class: InstrumentClass) -> Vec<(&'static str, Vec<&'static str>)> {
    let held = listings::CLASSES.contains(&class);
    (GROUPS.into_iter())
        .filter_map(|group| {
            let mut names = order(ties::build(), class, group).to_vec();
            if held && listed(group) {
                names.push(LISTINGS);
            }
            (!names.is_empty()).then_some((group, names))
        })
        .collect()
}

/// Why each of `unlinked` passes over a `details` ask for `class`.
fn not_linked(unlinked: &[ProviderId], class: InstrumentClass) -> Vec<(ProviderId, String)> {
    let why = format!("not linked (states {} details)", class.wire());
    unlinked.iter().map(|p| (*p, why.clone())).collect()
}

/// A `details` ask's refusal for `class` with nothing linked.
#[must_use]
pub fn unlinked(class: InstrumentClass) -> ReadError {
    super::source::not_served(
        DataProduct::Details,
        Some(class),
        not_linked(&providers(ties::build(), class), class),
    )
}

/// The reads `provider`'s `details_rows` maps.
fn reads(provider: ProviderId) -> &'static [DataProduct] {
    super::plugin::facts(provider).map_or(&[], |facts| facts.details_from)
}

/// `provider`'s `details_rows` over its answers, each `(product, body)`,
/// known from the latest fetch among them: its `source`'s mapping of them
/// at once ([`plugin::Source::details_rows`]), else each through its facts'
/// `rows`.
fn mapped(
    provider: ProviderId,
    source: Option<&dyn plugin::Source>,
    answered: &[(DataProduct, Value)],
) -> Vec<Row> {
    let seen = answered
        .iter()
        .filter_map(|(_, body)| body["fetched_at_utc"].as_i64())
        .max()
        .unwrap_or_else(|| taji_types::clock::now().as_second());
    if let Some(rows) = source.and_then(|source| source.details_rows(answered, seen)) {
        return rows;
    }
    let inputs = |product: DataProduct| -> Vec<Value> {
        answered
            .iter()
            .filter(|(p, _)| *p == product)
            .flat_map(|(_, body)| reference::inputs(provider, product, body))
            .collect()
    };
    let Some(facts) = super::plugin::facts(provider) else {
        return Vec::new();
    };
    (facts.details_from.iter())
        .flat_map(|&product| inputs(product))
        .flat_map(|raw| plugin::Row::of((facts.rows)(DataProduct::Details, &raw, seen)))
        .collect()
}

/// `symbol`'s one details row off the sources' rows: per column the first
/// source, `preferred` then its group's `ties` order for `class`, whose first
/// row stating it does, else `listing` in identity and profile, the venue in the common
/// word; known when the latest of them was.
fn compose(
    ties: &Ties,
    preferred: &[ProviderId],
    class: InstrumentClass,
    symbol: &str,
    answers: &[(ProviderId, Row)],
    listing: Option<&Row>,
) -> RecordBatch {
    let batch = |row: &Row| {
        let row = Row {
            exchange: row.exchange.as_deref().map(exchange_word),
            ..row.clone()
        };
        typed::to_batch(&[row]).expect("a mapped row keeps its keys")
    };
    let rows: Vec<(ProviderId, RecordBatch)> = answers
        .iter()
        .map(|(provider, row)| (*provider, batch(row)))
        .collect();
    let listed_row = listing.map(batch);
    let mut sources = Vec::new();
    let knowable_utc = (answers.iter().map(|(_, r)| r))
        .chain(listing)
        .map(|r| r.knowable_utc)
        .max()
        .unwrap_or_default();
    let own = typed::to_batch(&[Row {
        symbol: symbol.to_string(),
        knowable_utc,
        ..Row::default()
    }])
    .expect("a symbol and an instant");
    let schema = typed::schema();
    let mut columns: Vec<ArrayRef> = schema
        .fields()
        .iter()
        .map(|field| {
            let name = field.name().as_str();
            // `item` is the read's to name ([`reference::answer`]), no source's.
            if matches!(name, "symbol" | "item" | "knowable_utc" | "sources") {
                return Arc::clone(own.column_by_name(name).expect("the schema's"));
            }
            let stated = (preferred.iter().map(|p| p.wire()))
                .chain(order(ties, class, group(name)).iter().copied())
                .find_map(|ranked| {
                    rows.iter()
                        .filter(|(provider, _)| provider.wire() == ranked)
                        .filter_map(|(provider, batch)| {
                            Some((provider.wire(), batch.column_by_name(name)?))
                        })
                        .find(|(_, column)| column.is_valid(0))
                })
                .or_else(|| {
                    let column = listed_row.as_ref()?.column_by_name(name)?;
                    (listed(group(name)) && column.is_valid(0)).then_some((LISTINGS, column))
                });
            match stated {
                Some((source, column)) => {
                    sources.push(Source {
                        column: name.into(),
                        provider: source.into(),
                    });
                    column.slice(0, 1)
                }
                None => new_null_array(field.data_type(), 1),
            }
        })
        .collect();
    let stated = typed::to_batch(&[Row {
        symbol: symbol.to_string(),
        knowable_utc,
        sources,
        ..Row::default()
    }])
    .expect("a symbol and an instant");
    columns[schema.index_of("sources").expect("the schema's")] =
        Arc::clone(stated.column_by_name("sources").expect("the schema's"));
    RecordBatch::try_new(schema, columns).expect("the details schema's columns")
}

/// The first row of `batch`'s `sources`, each column and its provider in order.
///
/// # Panics
/// On a batch of no `details` schema.
#[must_use]
pub fn sources_of(batch: &RecordBatch) -> Vec<(String, String)> {
    use arrow::array::AsArray;
    let list = batch
        .column_by_name("sources")
        .expect("the schema's")
        .as_list::<i32>();
    let stated = list.value(0);
    let stated = stated.as_struct();
    let text = |name: &str| {
        let words = stated.column_by_name(name).expect("a source's");
        words.as_string::<i32>()
    };
    let (column, provider) = (text("column"), text("provider"));
    (0..stated.len())
        .map(|i| (column.value(i).into(), provider.value(i).into()))
        .collect()
}

/// A refusal in words, for the source's `skipped` reason.
fn refusal_words(refused: ReadError) -> String {
    match refused {
        ReadError::NotServed { skipped, .. } => skipped
            .into_iter()
            .map(|s| s.reason)
            .collect::<Vec<_>>()
            .join("; "),
        ReadError::NotLinked { .. } => "not linked".into(),
        ReadError::FetchFirst { .. } => "metered: fetch first".into(),
        e => super::reason(&e).to_string(),
    }
}

impl Hub {
    /// `get/details`: the named provider, else every linked one the hub's
    /// [`Ties::details`] or the user's list names for the class, all asked at
    /// once, composed into one row ([`compose`]) with the symbol's listing
    /// unless named or past. A source that answers nothing, or a listed one not
    /// linked, is skipped with why; none answering and no
    /// listing is the refusal. `known` is the read's own instant (a now
    /// read's `to`, the instant it is cut at), when a row a provider answers now is
    /// known.
    pub(super) async fn details(
        &self,
        ask: &Unit,
        named: Option<ProviderId>,
        known: i64,
    ) -> Result<RecordBatch, ProductRefusal> {
        let linked = self.linked();
        let preferred = match named {
            Some(_) => Vec::new(),
            None => super::preferred(&self.state_dir, DataProduct::Details, ask.class),
        };
        let mut ranked = providers(self.ties, ask.class);
        for &p in preferred.iter().filter(|p| states(**p, ask.class)) {
            if !ranked.contains(&p) {
                ranked.push(p);
            }
        }
        let mut skipped: Vec<(ProviderId, String)> = Vec::new();
        let mut none_asked = false;
        let asked: Vec<ProviderId> = match named {
            Some(provider) if !linked.contains(&provider) => {
                return Err(ProductRefusal::NotLinked(provider));
            }
            Some(provider) => vec![provider],
            None => {
                for &provider in linked.iter().filter(|p| !ranked.contains(p)) {
                    skipped.push((provider, format!("states no {} details", ask.class.wire())));
                }
                let (asked, mut unlinked): (Vec<_>, Vec<_>) =
                    ranked.iter().copied().partition(|p| linked.contains(p));
                let off = self.off();
                for &p in unlinked.iter().filter(|p| off.contains(p)) {
                    if preferred.contains(&p) {
                        skipped.push((p, super::source::off_words(p)));
                    }
                }
                none_asked = asked.is_empty();
                unlinked.retain(|p| {
                    let said = off.contains(p) && preferred.contains(p);
                    !said && (none_asked || preferred.contains(p))
                });
                skipped.extend(not_linked(&unlinked, ask.class));
                asked
            }
        };
        // Collected first: a lazy `map` held across the await is a future
        // rustc cannot prove `Send` for.
        let reads: Vec<_> = asked
            .iter()
            .map(|&provider| async move {
                use futures_util::FutureExt;
                let read = std::panic::AssertUnwindSafe(self.source_details(provider, ask, known));
                let answer = read.catch_unwind().await;
                (provider, answer.unwrap_or_else(|_| Err("panicked".into())))
            })
            .collect();
        let answered = futures_util::future::join_all(reads).await;
        let now = taji_types::clock::now().as_second();
        let at_now = products::unit_at(ask, now).is_none();
        let mut answers = Vec::new();
        for (provider, answer) in answered {
            match answer {
                Ok(rows) => answers.extend(rows.into_iter().map(|mut row| {
                    // At now, a vendor answer landing during the read is known at it.
                    if at_now {
                        row.knowable_utc = row.knowable_utc.min(known);
                    }
                    (provider, row)
                })),
                Err(why) => skipped.push((provider, why)),
            }
        }
        let symbol = &ask.symbol().unwrap_or_default();
        // The table describes today; a named provider is that source alone.
        let listing = (named.is_none() && at_now)
            .then(|| listings::detailed(&self.store, ask.class, symbol))
            .flatten();
        if answers.is_empty() && listing.is_none() {
            if none_asked
                && let Some((p, _)) =
                    (self.unseated().into_iter()).find(|(p, _)| ranked.contains(p))
            {
                return Err(ProductRefusal::NotLinked(p));
            }
            return Err(ProductRefusal::NotServed {
                product: DataProduct::Details,
                class: Some(ask.class),
                skipped,
                continuous: Vec::new(),
            });
        }
        Ok(compose(
            self.ties,
            &preferred,
            ask.class,
            symbol,
            &answers,
            listing.as_ref(),
        ))
    }

    /// `provider`'s rows off each of its [`reads`] it serves for the class,
    /// through the hub's store, each at the ask's `to`: every mapped row
    /// naming the symbol, else the first; `Err` names why where none answered. At a past
    /// `at` only what was stored by then answers: a vendor's answer is known
    /// when fetched, after it; a source's own call's
    /// ([`plugin::Facts::own_details`]) at `known`, as [`Hub::details`].
    async fn source_details(
        &self,
        provider: ProviderId,
        ask: &Unit,
        known: i64,
    ) -> Result<Vec<Row>, String> {
        let now = taji_types::clock::now().as_second();
        let past = products::unit_at(ask, now);
        if super::plugin::facts(provider)
            .is_some_and(|facts| facts.own_details.contains(&ask.class))
        {
            return match past {
                Some(at) => Err(products::now_only_why(DataProduct::Details, provider, at)),
                None => match &ask.asked {
                    Some(item) => match self.plugin(provider) {
                        Ok(source) => source.details(&self.cx(provider), item, known).await,
                        Err(e) => Err(e.to_string()),
                    },
                    None => Err("a symbol is required".into()),
                },
            };
        }
        let mut answered = Vec::new();
        let mut why = Vec::new();
        for &product in reads(provider) {
            if let Some(not) = products::why_not(
                provider,
                ask.class,
                product,
                None,
                EquitySession::Regular,
                Span::History,
                &[],
            ) {
                why.push(not);
                continue;
            }
            // A read at a past `to` names it as its `to` word.
            let words = match (ask.from, ask.to) {
                (None, Some(to)) => BTreeMap::from([("to".to_string(), to.to_string())]),
                _ => BTreeMap::new(),
            };
            // A `fundamentals` read with no `kind` is this composition's own
            // input (a vendor's own projection or fundamentals frame); the
            // client parse refuses a get without one.
            let read = Get {
                class: Some(ask.class),
                words,
                limit: ask.limit,
                from: ask.from,
                ..Get::new(
                    product,
                    ask.asked.iter().cloned().collect(),
                    ask.to.unwrap_or(now),
                )
            };
            let pinned = Policy {
                provider: Some(provider),
                store_only: past.is_some(),
                ..Policy::default()
            };
            // Through the plane: a read's own read, boxed `Send`.
            let read = HistoryPlane::fetch(self, &read, &pinned, &Paid::default()).await;
            match (super::sole_body(read), past) {
                (Ok(body), _) => answered.push((product, body)),
                (Err(_), Some(at)) => {
                    why.push(products::now_only_why(DataProduct::Details, provider, at))
                }
                (Err(refused), None) => {
                    why.push(format!("{}: {}", product.wire(), refusal_words(refused)));
                }
            }
        }
        if answered.is_empty() {
            return Err(why.join("; "));
        }
        let symbol = &ask.symbol().unwrap_or_default();
        let source = self.plugin(provider).ok();
        let mut rows = mapped(provider, source.as_deref(), &answered);
        if rows.is_empty() {
            return Err(format!("{} answered no row", provider.wire()));
        }
        if rows
            .iter()
            .any(|row| row.symbol.eq_ignore_ascii_case(symbol))
        {
            rows.retain(|row| row.symbol.eq_ignore_ascii_case(symbol));
        } else {
            rows.truncate(1);
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow::array::AsArray;

    fn text_at(batch: &RecordBatch, column: &str) -> Option<String> {
        let column = batch.column_by_name(column).unwrap().as_string::<i32>();
        column.is_valid(0).then(|| column.value(0).to_string())
    }

    fn pairs(stated: &[(&str, &str)]) -> Vec<(String, String)> {
        (stated.iter())
            .map(|(column, provider)| ((*column).into(), (*provider).into()))
            .collect()
    }

    fn row(name: Option<&str>, exchange: Option<&str>) -> Row {
        Row {
            symbol: "AAPL".into(),
            knowable_utc: 10,
            name: name.map(Into::into),
            exchange: exchange.map(Into::into),
            ..Row::default()
        }
    }

    /// Each column is its first ranked source's that states it, within one
    /// source its first row's, then the listing's in identity and profile alone
    /// (Yahoo last among the vendors, the listing after it), the venue in the
    /// common word; `sources` names each, and the row is known at the latest.
    #[test]
    fn a_column_is_its_first_ranked_sources_then_the_listings_and_sources_names_it() {
        let d = |s: &str| s.parse::<rust_decimal::Decimal>().ok();
        let (alpaca, massive, robinhood, schwab, tradestation, yahoo) = (
            taji_alpaca::provider(),
            taji_massive::provider(),
            taji_robinhood::provider(),
            taji_schwab::provider(),
            taji_tradestation::provider(),
            taji_yahoo::provider(),
        );
        for (case, (class, symbol), answers, listing, knowable, texts, figures, sources) in [
            (
                "a null falls to the next ranked",
                (InstrumentClass::Equity, "AAPL"),
                vec![
                    (
                        massive,
                        Row {
                            kind: Some("stock".into()),
                            industry: Some("ELECTRONIC COMPUTERS".into()),
                            knowable_utc: 30,
                            ..row(None, None)
                        },
                    ),
                    (
                        alpaca,
                        Row {
                            cusip: Some("000000AA0".into()),
                            ..row(Some("Apple Inc. Common Stock"), Some("ARCA"))
                        },
                    ),
                    (
                        robinhood,
                        Row {
                            sector: Some("Electronic Technology".into()),
                            pe: d("30.1"),
                            ..row(None, None)
                        },
                    ),
                    (tradestation, row(Some("Apple Inc"), Some("NASDAQ"))),
                ],
                None,
                30,
                &[
                    ("name", Some("Apple Inc")),
                    ("exchange", Some("NASDAQ")),
                    ("cusip", Some("000000AA0")),
                    ("kind", Some("stock")),
                    ("sector", Some("Electronic Technology")),
                    ("ceo", None),
                ][..],
                &[("pe", "30.1")][..],
                &[
                    ("name", "tradestation"),
                    ("kind", "massive"),
                    ("exchange", "tradestation"),
                    ("sector", "robinhood-agentic"),
                    ("industry", "massive"),
                    ("cusip", "alpaca"),
                    ("pe", "robinhood-agentic"),
                ][..],
            ),
            (
                "a provider the class's group does not rank never answers it",
                (InstrumentClass::Index, "$SPX"),
                vec![(robinhood, row(Some("S&P 500"), None))],
                None,
                10,
                &[("name", None), ("symbol", Some("$SPX"))][..],
                &[][..],
                &[][..],
            ),
            (
                "a provider's second row",
                (InstrumentClass::Future, "MNQU26"),
                vec![
                    (tradestation, row(Some("Micro E-mini Nasdaq"), None)),
                    (
                        tradestation,
                        Row {
                            high_52w: d("31104.5"),
                            knowable_utc: 20,
                            ..row(None, None)
                        },
                    ),
                ],
                None,
                20,
                &[("name", Some("Micro E-mini Nasdaq"))][..],
                &[("high_52w", "31104.5")][..],
                &[("name", "tradestation"), ("high_52w", "tradestation")][..],
            ),
            (
                "a venue code reads as the common word",
                (InstrumentClass::Equity, "SPY"),
                vec![(alpaca, row(None, Some("ARCA")))],
                None,
                10,
                &[("exchange", Some("AMEX"))][..],
                &[][..],
                &[("exchange", "alpaca")][..],
            ),
            (
                "the listing after a vendor, never in another group",
                (InstrumentClass::Equity, "AAPL"),
                vec![(alpaca, row(Some("Apple Inc. Common Stock"), None))],
                Some(Row {
                    sector: Some("Information Technology".into()),
                    underlying: Some("NOT A CONTRACT FACT".into()),
                    knowable_utc: 40,
                    ..row(Some("Apple Inc."), Some("NASDAQ"))
                }),
                40,
                &[
                    ("name", Some("Apple Inc. Common Stock")),
                    ("underlying", None),
                ][..],
                &[][..],
                &[
                    ("name", "alpaca"),
                    ("exchange", "listings"),
                    ("sector", "listings"),
                ][..],
            ),
            (
                "Yahoo after a vendor, the listing after Yahoo",
                (InstrumentClass::Equity, "AAPL"),
                vec![
                    (
                        yahoo,
                        Row {
                            high_52w: d("350.5"),
                            market_cap: d("3000000000000"),
                            ceo: Some("Example CEO".into()),
                            sector: Some("Technology".into()),
                            ..row(Some("Apple Inc."), Some("NASDAQ"))
                        },
                    ),
                    (
                        schwab,
                        Row {
                            high_52w: d("600.5"),
                            ..row(None, None)
                        },
                    ),
                ],
                Some(Row {
                    sector: Some("Information Technology".into()),
                    industry: Some("Computers & Hardware".into()),
                    ..row(Some("Apple Inc"), Some("NASDAQ"))
                }),
                10,
                &[][..],
                &[("high_52w", "600.5")][..],
                &[
                    ("name", "yahoo"),
                    ("exchange", "yahoo"),
                    ("sector", "yahoo"),
                    ("industry", "listings"),
                    ("ceo", "yahoo"),
                    ("market_cap", "yahoo"),
                    ("high_52w", "schwab"),
                ][..],
            ),
        ] {
            let batch = compose(
                ties::build(),
                &[],
                class,
                symbol,
                &answers,
                listing.as_ref(),
            );
            assert_eq!(
                (batch.schema(), batch.num_rows()),
                (typed::schema(), 1),
                "{case}"
            );
            for (column, want) in texts {
                assert_eq!(
                    text_at(&batch, column).as_deref(),
                    *want,
                    "{case}: {column}"
                );
            }
            for (column, want) in figures {
                let held = batch
                    .column_by_name(column)
                    .unwrap()
                    .as_primitive::<arrow::datatypes::Decimal128Type>();
                assert_eq!(
                    taji_brokerage::read::dec_at(held, 0),
                    d(want),
                    "{case}: {column}"
                );
            }
            assert_eq!(
                batch
                    .column_by_name("knowable_utc")
                    .unwrap()
                    .as_primitive::<arrow::datatypes::Int64Type>()
                    .value(0),
                knowable,
                "{case}"
            );
            assert_eq!(sources_of(&batch), pairs(sources), "{case}");
        }
    }

    /// A listed provider leads every column it states, one the build ranks last
    /// or not at all for the group; what it leaves null is the build's next.
    #[test]
    fn a_listed_provider_leads_its_columns_and_the_next_fills_the_rest() {
        let answers = [
            (
                taji_tradestation::provider(),
                row(Some("Apple Inc"), Some("NASDAQ")),
            ),
            (
                taji_yahoo::provider(),
                Row {
                    sector: Some("Technology".into()),
                    ..row(Some("Apple Inc."), None)
                },
            ),
        ];
        let sources = |preferred: &[ProviderId], class| {
            sources_of(&compose(
                ties::build(),
                preferred,
                class,
                "AAPL",
                &answers,
                None,
            ))
        };
        let equity = InstrumentClass::Equity;
        assert_eq!(
            sources(&[], equity),
            pairs(&[
                ("name", "tradestation"),
                ("exchange", "tradestation"),
                ("sector", "yahoo"),
            ])
        );
        let led = pairs(&[
            ("name", "yahoo"),
            ("exchange", "tradestation"),
            ("sector", "yahoo"),
        ]);
        assert_eq!(sources(&[taji_yahoo::provider()], equity), led);
        // One listed that answered nothing is passed over.
        assert_eq!(
            sources(&[taji_massive::provider(), taji_yahoo::provider()], equity),
            led
        );
        // The build orders no forex details: the listed one states its own.
        assert_eq!(
            sources(&[taji_yahoo::provider()], InstrumentClass::Forex),
            pairs(&[("name", "yahoo"), ("sector", "yahoo")])
        );
    }

    /// Massive on its fake and Yahoo naming every item `Yahoo's`, linked over
    /// `dir`, with Yahoo first in the person's order where `led`.
    fn massive_and_yahoo(
        rt: &tokio::runtime::Runtime,
        dir: &std::path::Path,
        led: bool,
    ) -> Arc<Hub> {
        use crate::hub::tests::{
            massive_hub_beside, massive_products, yahoo_answering, yahoo_over,
        };
        let info = |_: &str, _: &[Value]| {
            let zone = "America/New_York";
            serde_json::json!([{"symbol": "AAPL", "name": "Yahoo's", "time_zone": zone}])
        };
        let yahoo = yahoo_over(Vec::new(), yahoo_answering(info));
        if led {
            let order = serde_json::json!({"products": {"details": ["yahoo"]}});
            std::fs::write(dir.join(super::super::PREFER_FILE), order.to_string()).expect("prefer");
        }
        let hub = massive_hub_beside(rt, dir, massive_products, yahoo).0;
        hub.seat_asked();
        hub
    }

    fn asked(class: InstrumentClass, symbol: &str) -> Unit {
        Unit {
            product: DataProduct::Details,
            class,
            asked: Some(taji_brokerage::Subject::of_row(class, symbol).expect("an item")),
            from: None,
            to: None,
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        }
    }

    /// The read itself takes the person's order: Yahoo, last in the build's,
    /// names the stock once they list it first, and is skipped as off, not as
    /// one never linked, once they switch it off.
    #[test]
    fn a_details_read_is_led_by_the_persons_order_and_says_a_listed_one_is_off() {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let read = |hub: &Hub, class, symbol: &str| {
            let now = taji_types::clock::now().as_second();
            rt.block_on(hub.details(&asked(class, symbol), None, now))
        };
        let name = |hub: &Hub| {
            let batch = read(hub, InstrumentClass::Equity, "AAPL").expect("details");
            text_at(&batch, "name")
        };
        let dirs = [(); 2].map(|()| tempfile::tempdir().expect("a state dir"));
        let unlisted = massive_and_yahoo(&rt, dirs[0].path(), false);
        let hub = massive_and_yahoo(&rt, dirs[1].path(), true);
        assert_eq!(name(&unlisted).as_deref(), Some("Apple Inc."));
        assert_eq!(name(&hub).as_deref(), Some("Yahoo's"));

        let yahoo = taji_yahoo::provider();
        hub.data_off(vec![yahoo]);
        let index = read(&hub, InstrumentClass::Index, "$SPX");
        let Err(ProductRefusal::NotServed { skipped, .. }) = index else {
            panic!("no source answers the index");
        };
        let said: Vec<_> = skipped.iter().filter(|(p, _)| *p == yahoo).collect();
        assert_eq!(said, [&(yahoo, crate::hub::source::off_words(yahoo))]);
    }

    /// Yahoo is a vendor like Massive, ranked last among them, and `listings`
    /// after it in identity and profile, for the classes it holds.
    #[test]
    fn yahoo_ranks_last_among_vendors_and_listings_after_it() {
        let equity = ranks(InstrumentClass::Equity);
        let (identity, profile) = (&equity[0], &equity[1]);
        assert_eq!(
            (identity.0, identity.1.last()),
            ("identity", Some(&"listings"))
        );
        assert_eq!(
            (profile.0, &profile.1[profile.1.len() - 2..]),
            ("profile", &["yahoo", "listings"][..])
        );
        assert!(
            ranks(InstrumentClass::FutureOption)
                .iter()
                .all(|(_, names)| !names.contains(&"listings"))
        );
        for class in [
            InstrumentClass::Equity,
            InstrumentClass::Index,
            InstrumentClass::Future,
            InstrumentClass::Crypto,
        ] {
            for (group, names) in ranks(class) {
                let mut vendors = names.clone();
                if listings::CLASSES.contains(&class) && matches!(group, "identity" | "profile") {
                    assert_eq!(vendors.pop(), Some("listings"), "{class:?} {group}");
                }
                // A group no vendor states is `listings` alone.
                if let Some(last) = vendors.last() {
                    assert_eq!(*last, "yahoo", "{class:?} {group}");
                }
            }
        }
    }

    #[test]
    fn every_ranked_provider_maps_its_reads() {
        for class in InstrumentClass::ALL {
            for provider in providers(ties::build(), class) {
                assert!(!reads(provider).is_empty(), "{provider:?}");
            }
        }
        assert!(providers(ties::build(), InstrumentClass::Forex).is_empty());
    }
}
