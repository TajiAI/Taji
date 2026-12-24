//! The Gateway's reads besides bars as a pull keeps them: one JSON frame per
//! read, the decoded answer (`ibapi`'s own types where they serialize without
//! `time`, else a frame of the figures a row reads), read back by the hub's parse
//! with no socket. A listing is the contract IB's search resolved to, its
//! USD and ambiguity rules already applied. `request` names each call made
//! and never an account. A non-finite figure serializes null and refuses the
//! parse of its pull.

use bytes::Bytes;
use ibapi::contracts::tick_types::TickType;
use ibapi::contracts::{
    Contract, ContractDescription, ContractDetails, Expiry, MarketRule, OptionChain,
    PriceIncrement, SecurityType,
};
use ibapi::market_data::historical::{BarSize, HistogramEntry, WhatToShow};
use ibapi::news::{ArticleType, NewsArticleBody, NewsHeadline, NewsProvider};
use ibapi::scanner::ScannerData;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::traits::Raw;
use taji_plugin::vendor::brokerage::{InstrumentClass, Subject};
use time::OffsetDateTime;

use crate::contract::expiry_text;
use crate::data::{self, ChainAsk, IbkrData};
use crate::{Generic, Greeks, IbkrError, Snapshot, Tws};

/// [`Raw::format`] of a `search`: a [`SearchFrame`].
pub const SEARCH_FORMAT: &str = "ibkr.search.v1";
/// [`Raw::format`] of an `instrument`: an [`InstrumentFrame`].
pub const INSTRUMENT_FORMAT: &str = "ibkr.instrument.v1";
/// [`Raw::format`] of a `statistics`: a [`StatisticsFrame`], none for a future's range.
pub const STATISTICS_FORMAT: &str = "ibkr.statistics.v1";
/// [`Raw::format`] of a `corporate_actions`: the generic ticks, [`Generic`].
pub const CORPORATE_ACTIONS_FORMAT: &str = "ibkr.corporate_actions.v1";
/// [`Raw::format`] of a `status`: the generic ticks, [`Generic`].
pub const STATUS_FORMAT: &str = "ibkr.status.v1";
/// [`Raw::format`] of a `news`: a [`NewsFrame`].
pub const NEWS_FORMAT: &str = "ibkr.news.v1";
/// [`Raw::format`] of a `screener`: a [`ScreenFrame`].
pub const SCREENER_FORMAT: &str = "ibkr.screener.v1";

/// [`Raw::format`] of a `chains`: an option chain's [`ChainFrame`], a page per
/// root, then the hub's `{"chain_read": ...}`; a future option's [`FopFrame`].
pub const CHAINS_FORMAT: &str = "ibkr.chains.v1";

/// A `search`: what IB matched, as it sent it (an equity, index or pair
/// search), or a root's contracts before the USD and expiry cut.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchFrame {
    Found(Vec<Description>),
    Futures(Vec<ContractDetails>),
}

/// A [`ContractDescription`], which does not serialize.
#[derive(Debug, Serialize, Deserialize)]
pub struct Description {
    pub contract: Contract,
    pub derivative_security_types: Vec<SecurityType>,
}

impl From<ContractDescription> for Description {
    fn from(d: ContractDescription) -> Self {
        Self {
            contract: d.contract,
            derivative_security_types: d.derivative_security_types,
        }
    }
}

impl From<Description> for ContractDescription {
    fn from(d: Description) -> Self {
        Self {
            contract: d.contract,
            derivative_security_types: d.derivative_security_types,
        }
    }
}

/// An `instrument`: the listing, its first market rule, the shortable ticks,
/// and for a future where IB's history of it starts.
#[derive(Debug, Serialize, Deserialize)]
pub struct InstrumentFrame {
    pub details: ContractDetails,
    pub rule: Option<Rule>,
    pub ticks: Generic,
    pub earliest_utc: Option<i64>,
}

/// A [`MarketRule`]'s ladder as `(low_edge, increment)`, which does not serialize.
#[derive(Debug, Serialize, Deserialize)]
pub struct Rule {
    pub market_rule_id: i32,
    pub price_increments: Vec<(f64, f64)>,
}

impl From<&MarketRule> for Rule {
    fn from(rule: &MarketRule) -> Self {
        Self {
            market_rule_id: rule.market_rule_id,
            price_increments: (rule.price_increments.iter())
                .map(|band| (band.low_edge, band.increment))
                .collect(),
        }
    }
}

impl From<Rule> for MarketRule {
    fn from(rule: Rule) -> Self {
        Self {
            market_rule_id: rule.market_rule_id,
            price_increments: (rule.price_increments.into_iter())
                .map(|(low_edge, increment)| PriceIncrement {
                    low_edge,
                    increment,
                })
                .collect(),
        }
    }
}

/// A `statistics` by its kind: `stats`' generic ticks, the `histogram`, a
/// daily series (`hv`, `iv`, `fee_rate`), or a future's open interest.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatisticsFrame {
    Ticks(Generic),
    Histogram(Vec<HistogramEntry>),
    Series(Vec<SeriesBar>),
    OpenInterest(Option<f64>),
}

/// A daily statistic bar: its UTC second and the four figures a row reads.
#[derive(Debug, Serialize, Deserialize)]
pub struct SeriesBar {
    pub ts_utc: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
}

/// A `news`: the account's providers and each headline with the body that
/// landed in time.
#[derive(Debug, Serialize, Deserialize)]
pub struct NewsFrame {
    pub providers: Vec<NewsProvider>,
    pub headlines: Vec<Headline>,
}

/// A headline, its time in UTC seconds (`time`'s serde follows feature flags,
/// and a pull is kept forever).
#[derive(Debug, Serialize, Deserialize)]
pub struct Headline {
    pub time: i64,
    pub provider_code: String,
    pub article_id: String,
    pub headline: String,
    pub extra_data: String,
    pub body: Option<Body>,
}

/// An article's body: binary ones are base64, as IB sent them.
#[derive(Debug, Serialize, Deserialize)]
pub struct Body {
    pub binary: bool,
    pub text: String,
}

impl Headline {
    /// The headline and its body as `ibapi` states them.
    ///
    /// # Errors
    /// `Api` for a time no instant has.
    pub fn article(&self) -> Result<(NewsHeadline, Option<NewsArticleBody>), IbkrError> {
        let time = OffsetDateTime::from_unix_timestamp(self.time)
            .map_err(|e| IbkrError::Api(format!("a headline's time: {e}")))?;
        let article = NewsHeadline {
            time: Some(time),
            provider_code: self.provider_code.clone(),
            article_id: self.article_id.clone(),
            headline: self.headline.clone(),
            extra_data: Some(self.extra_data.clone()).filter(|e| !e.is_empty()),
        };
        let body = self.body.as_ref().map(|body| NewsArticleBody {
            article_type: if body.binary {
                ArticleType::Binary
            } else {
                ArticleType::Text
            },
            article_text: body.text.clone(),
        });
        Ok((article, body))
    }
}

/// A `screener`: the scanner's XML parameters, or the ranked rows.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenFrame {
    Params(String),
    Rows(Vec<ScannerData>),
}

/// An [`OptionChain`] row as IB sent it, which does not serialize.
#[derive(Debug, Serialize, Deserialize)]
pub struct Secdef {
    pub underlying_contract_id: i32,
    pub trading_class: String,
    pub multiplier: String,
    pub exchange: String,
    pub expirations: Vec<Expiry>,
    pub strikes: Vec<f64>,
}

impl From<&OptionChain> for Secdef {
    fn from(c: &OptionChain) -> Self {
        Self {
            underlying_contract_id: c.underlying_contract_id,
            trading_class: c.trading_class.clone(),
            multiplier: c.multiplier.clone(),
            exchange: c.exchange.clone(),
            expirations: c.expirations.clone(),
            strikes: c.strikes.clone(),
        }
    }
}

/// One root's chain: the underlying IB listed, its SMART row of the class
/// (`expirations` as `YYYY-MM-DD`), and on a dated ask the underlying's
/// snapshot and each contract IB listed inside the ask.
#[derive(Debug, Serialize, Deserialize)]
pub struct ChainFrame {
    pub underlying: Contract,
    pub trading_class: String,
    pub multiplier: String,
    pub exchange: String,
    pub expirations: Vec<String>,
    pub strikes: Vec<f64>,
    pub last: Option<Snapshot>,
    pub contracts: Vec<ContractFrame>,
}

/// A listed option, its snapshot (`None` where a refusal ended the snapshots
/// before it) and the greeks IB computed off its mid where the snapshot had
/// none.
#[derive(Debug, Serialize, Deserialize)]
pub struct ContractFrame {
    pub contract: Contract,
    pub snapshot: Option<Snapshot>,
    pub computed: Option<Greeks>,
}

/// A dated future's option chain: the future IB listed and the option classes
/// it lists on it. `price_magnifier` is the future's, `None` where the frame was
/// kept without it.
#[derive(Debug, Serialize, Deserialize)]
pub struct FopFrame {
    pub future: Contract,
    #[serde(default)]
    pub price_magnifier: Option<i32>,
    pub classes: Vec<Secdef>,
}

/// The first document of `pages`, whose bodies may hold several back to back.
///
/// # Errors
/// `Api` for none, or one that is not a `T`.
pub fn frame<T: DeserializeOwned>(pages: &[Bytes]) -> Result<T, IbkrError> {
    let first = pages
        .iter()
        .find_map(|body| {
            serde_json::Deserializer::from_slice(body)
                .into_iter::<T>()
                .next()
        })
        .ok_or_else(|| IbkrError::Api("no answer".into()))?;
    first.map_err(|e| IbkrError::Api(format!("a stored frame: {e}")))
}

fn call(method: &str, params: Value) -> Value {
    json!({ "method": method, "url": "tws", "params": params })
}

fn contract_words(c: &Contract) -> Value {
    json!({
        "conid": c.contract_id,
        "symbol": c.symbol.as_str(),
        "local_symbol": c.local_symbol,
        "security_type": security_type_text(c),
        "exchange": c.exchange.as_str(),
        "currency": c.currency.as_str(),
    })
}

fn keep<T: Serialize>(
    format: &'static str,
    request: Vec<Value>,
    frame: &T,
) -> Result<Raw, IbkrError> {
    let page = serde_json::to_vec(frame).map_err(|e| IbkrError::Api(format!("a page: {e}")))?;
    Ok(Raw {
        format,
        request,
        pages: vec![Bytes::from(page)],
    })
}

/// A read that asks the Gateway nothing: no calls, no pages.
#[must_use]
pub const fn nothing(format: &'static str) -> Raw {
    Raw {
        format,
        request: Vec::new(),
        pages: Vec::new(),
    }
}

impl IbkrData {
    /// `pattern` matched, as [`IbkrData::search`] reads it, under [`SEARCH_FORMAT`].
    ///
    /// # Errors
    /// As [`IbkrData::search`].
    pub async fn search_raw(&self, pattern: &str) -> Result<Raw, IbkrError> {
        let found = self.search(pattern).await?;
        keep(
            SEARCH_FORMAT,
            vec![call("reqMatchingSymbols", json!({ "pattern": pattern }))],
            &SearchFrame::Found(found.into_iter().map(Description::from).collect()),
        )
    }

    /// `root`'s contracts as IB sent them, under [`SEARCH_FORMAT`].
    ///
    /// # Errors
    /// As [`data::future_contracts`]: `NotFound` when none survives
    /// [`data::listed_futures`].
    pub async fn future_search_raw(&self, root: &str) -> Result<Raw, IbkrError> {
        let (root, ask) = data::future_ask(root);
        let request = call("reqContractDetails", contract_words(&ask));
        let listed = self.tws().await?.contract_details(ask).await?;
        data::listed_futures(
            listed.clone(),
            &root,
            taji_plugin::clock::now()
                .to_zoned_datetime(jiff::tz::TimeZone::system())
                .date(),
        )?;
        keep(SEARCH_FORMAT, vec![request], &SearchFrame::Futures(listed))
    }

    /// `item`'s listing as [`IbkrData::instrument`] reads it, and for `earliest`
    /// where IB's history of it starts, under [`INSTRUMENT_FORMAT`].
    ///
    /// # Errors
    /// As [`IbkrData::instrument`].
    pub async fn instrument_raw(&self, item: &Subject, earliest: bool) -> Result<Raw, IbkrError> {
        let (details, rule, ticks) = self.instrument(item).await?;
        let words = contract_words(&details.contract);
        let mut request = vec![call("reqContractDetails", words.clone())];
        if let Some(id) = details.market_rule_ids.first() {
            request.push(call("reqMarketRule", json!({ "id": id })));
        }
        if details.contract.security_type == Some(SecurityType::Stock) {
            request.push(call(
                "reqMktData",
                json!({ "contract": words.clone(), "generic_ticks": "236" }),
            ));
        }
        let earliest_utc = if earliest {
            request.push(call("reqHeadTimestamp", words));
            (self.head_timestamp(item).await)
                .ok()
                .map(OffsetDateTime::unix_timestamp)
        } else {
            None
        };
        keep(
            INSTRUMENT_FORMAT,
            request,
            &InstrumentFrame {
                rule: rule.as_ref().map(Rule::from),
                details,
                ticks,
                earliest_utc,
            },
        )
    }

    /// `item`'s `generic` ticks as [`IbkrData::ticks`] reads them, under `format`:
    /// the frame is the [`Generic`] they fold to.
    ///
    /// # Errors
    /// As [`IbkrData::ticks`].
    pub async fn ticks_raw(
        &self,
        format: &'static str,
        item: &Subject,
        generic: &'static [&'static str],
        done: &'static [TickType],
    ) -> Result<Raw, IbkrError> {
        let ticks = Generic::of(self.ticks(item, generic, done).await?);
        keep(format, vec![ticks_call(item, generic)], &ticks)
    }

    /// `item`'s `statistics` `stats` ticks, under [`STATISTICS_FORMAT`].
    ///
    /// # Errors
    /// As [`IbkrData::ticks`].
    pub async fn stats_raw(
        &self,
        item: &Subject,
        generic: &'static [&'static str],
    ) -> Result<Raw, IbkrError> {
        let ticks = Generic::of(self.ticks(item, generic, &[]).await?);
        keep(
            STATISTICS_FORMAT,
            vec![ticks_call(item, generic)],
            &StatisticsFrame::Ticks(ticks),
        )
    }

    /// `item`'s volume by price over `period`, under [`STATISTICS_FORMAT`].
    ///
    /// # Errors
    /// As [`IbkrData::histogram`].
    pub async fn histogram_raw(&self, item: &Subject, period: BarSize) -> Result<Raw, IbkrError> {
        let entries = self.histogram(item, period).await?;
        keep(
            STATISTICS_FORMAT,
            vec![call(
                "reqHistogramData",
                json!({ "symbol": item.key(), "period": period.to_string() }),
            )],
            &StatisticsFrame::Histogram(entries),
        )
    }

    /// `item`'s daily `what` series over `[from, to)`, under [`STATISTICS_FORMAT`].
    ///
    /// # Errors
    /// As [`IbkrData::stat_bars`].
    pub async fn series_raw(
        &self,
        item: &Subject,
        what: WhatToShow,
        from: i64,
        to: i64,
    ) -> Result<Raw, IbkrError> {
        let bars = self.stat_bars(item, what, from, to).await?;
        let bars = bars
            .iter()
            .map(|bar| SeriesBar {
                ts_utc: data::bar_utc(bar),
                open: bar.open,
                high: bar.high,
                low: bar.low,
                close: bar.close,
            })
            .collect();
        keep(
            STATISTICS_FORMAT,
            vec![call(
                "reqHistoricalData",
                json!({ "symbol": item.key(), "what_to_show": what.to_string(),
                        "from": from, "to": to }),
            )],
            &StatisticsFrame::Series(bars),
        )
    }

    /// A future's open interest, `null` where IB sent none, under [`STATISTICS_FORMAT`].
    ///
    /// # Errors
    /// As [`IbkrData::open_interest`].
    pub async fn open_interest_raw(&self, item: &Subject) -> Result<Raw, IbkrError> {
        let oi = self.open_interest(item).await?;
        keep(
            STATISTICS_FORMAT,
            vec![ticks_call(item, &["588"])],
            &StatisticsFrame::OpenInterest(oi),
        )
    }

    /// `item`'s headlines as [`IbkrData::news`] reads them, under [`NEWS_FORMAT`].
    ///
    /// # Errors
    /// As [`IbkrData::news`].
    pub async fn news_raw(
        &self,
        item: &Subject,
        from: i64,
        to: i64,
        limit: usize,
    ) -> Result<Raw, IbkrError> {
        let (providers, headlines) = self.news(item, from, to, limit).await?;
        let mut request = vec![call("reqNewsProviders", json!({}))];
        if !providers.is_empty() && limit > 0 {
            let codes: Vec<&str> = providers.iter().map(|p| p.code.as_str()).collect();
            request.push(call(
                "reqHistoricalNews",
                json!({ "symbol": item.key(), "providers": codes, "from": from, "to": to,
                        "total": limit }),
            ));
        }
        // A headline IB stamped with no time is not kept.
        let headlines = headlines
            .into_iter()
            .filter_map(|(article, body)| {
                let time = article.time?.unix_timestamp();
                if body.is_some() {
                    request.push(call(
                        "reqNewsArticle",
                        json!({ "provider_code": article.provider_code,
                                "article_id": article.article_id }),
                    ));
                }
                Some(Headline {
                    time,
                    provider_code: article.provider_code,
                    article_id: article.article_id,
                    headline: article.headline,
                    extra_data: article.extra_data.unwrap_or_default(),
                    body: body.map(|b| Body {
                        binary: b.article_type == ArticleType::Binary,
                        text: b.article_text,
                    }),
                })
            })
            .collect();
        keep(
            NEWS_FORMAT,
            request,
            &NewsFrame {
                providers,
                headlines,
            },
        )
    }

    /// IB's scanner parameters, an XML document, under [`SCREENER_FORMAT`].
    ///
    /// # Errors
    /// The Gateway's.
    pub async fn scan_params_raw(&self) -> Result<Raw, IbkrError> {
        let xml = self.tws().await?.scanner_parameters().await?;
        keep(
            SCREENER_FORMAT,
            vec![call("reqScannerParameters", json!({}))],
            &ScreenFrame::Params(xml),
        )
    }

    /// `scan` over `class`'s US listings as [`data::screener`] reads it, under
    /// [`SCREENER_FORMAT`].
    ///
    /// # Errors
    /// As [`data::screener`].
    pub async fn scan_raw(
        &self,
        class: InstrumentClass,
        scan: &str,
        filter: &[(String, String)],
        rows: i32,
    ) -> Result<Raw, IbkrError> {
        let found = data::screener(self.tws().await?.as_ref(), class, scan, filter, rows).await?;
        keep(
            SCREENER_FORMAT,
            vec![call(
                "reqScannerSubscription",
                json!({ "class": class.wire(), "scan_code": scan, "filter": filter,
                        "rows": rows }),
            )],
            &ScreenFrame::Rows(found),
        )
    }
}

/// A contract's IB type code (`STK`), empty where it names none.
fn security_type_text(c: &Contract) -> String {
    c.security_type
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_default()
}

fn option_words(c: &Contract) -> Value {
    let mut words = contract_words(c);
    words["expiry"] = expiry_text(c.last_trade_date_or_contract_month.as_ref()).into();
    words["right"] = c.right.map(|r| r.as_str()).into();
    words["trading_class"] = c.trading_class.clone().into();
    words
}

/// `root`'s chain under [`CHAINS_FORMAT`], one page: with `snapshots` the
/// contracts `ask` keeps, each snapshotted ([`data::chain_quotes`]), else the
/// listing alone ([`data::chain_contracts`] undated).
///
/// # Errors
/// As [`data::chain_quotes`] and [`data::chain_contracts`].
pub async fn chain_root_raw(
    tws: &dyn Tws,
    root: &str,
    ask: &ChainAsk,
    snapshots: bool,
) -> Result<Raw, IbkrError> {
    let chain = if snapshots {
        data::chain_quotes(tws, root, ask).await?
    } else {
        data::chain_contracts(tws, root, &ChainAsk::default()).await?
    };
    let under = contract_words(&chain.underlying_contract);
    let mut request = vec![
        call("reqContractDetails", under.clone()),
        call(
            "reqSecDefOptParams",
            json!({ "symbol": chain.underlying_contract.symbol.as_str(),
                    "security_type": security_type_text(&chain.underlying_contract),
                    "conid": chain.conid }),
        ),
    ];
    if chain.underlying_snapshot.is_some() {
        request.push(call(
            "reqMktData",
            json!({ "contract": under, "snapshot": true }),
        ));
    }
    request
        .extend((chain.asked.iter()).map(|asked| call("reqContractDetails", option_words(asked))));
    let snapshotted = chain.snapshotted;
    request.extend((chain.contracts.iter().take(snapshotted)).map(|c| {
        call(
            "reqMktData",
            json!({ "contract": contract_words(&c.contract), "snapshot": true }),
        )
    }));
    let contracts: Vec<ContractFrame> = (chain.contracts.into_iter().enumerate())
        .map(|(i, c)| ContractFrame {
            computed: c.greeks.filter(|_| c.greeks_source == Some("computed")),
            snapshot: (i < snapshotted).then_some(c.snapshot),
            contract: c.contract,
        })
        .collect();
    for c in contracts.iter().filter(|c| c.computed.is_some()) {
        request.push(call(
            "calculateImpliedVolatility",
            contract_words(&c.contract),
        ));
    }
    keep(
        CHAINS_FORMAT,
        request,
        &ChainFrame {
            underlying: chain.underlying_contract,
            trading_class: chain.trading_class,
            multiplier: chain.multiplier,
            exchange: chain.exchange,
            expirations: chain.expirations.iter().map(ToString::to_string).collect(),
            strikes: chain.strikes,
            last: chain.underlying_snapshot,
            contracts,
        },
    )
}

/// A dated future's option chain under [`CHAINS_FORMAT`].
///
/// # Errors
/// As [`data::future_option_classes`].
pub async fn fop_chain_raw(tws: &dyn Tws, future: &Subject) -> Result<Raw, IbkrError> {
    let (details, classes) = data::future_option_classes(tws, future).await?;
    let price_magnifier = Some(details.price_magnifier);
    let listed = details.contract;
    let request = vec![
        call("reqContractDetails", contract_words(&listed)),
        call(
            "reqSecDefOptParams",
            json!({ "symbol": listed.symbol.as_str(), "security_type": "FUT",
                    "conid": listed.contract_id, "fut_fop_exchange": listed.exchange.as_str() }),
        ),
    ];
    keep(
        CHAINS_FORMAT,
        request,
        &FopFrame {
            future: listed,
            price_magnifier,
            classes,
        },
    )
}

fn ticks_call(item: &Subject, generic: &[&str]) -> Value {
    call(
        "reqMktData",
        json!({ "symbol": item.key(), "generic_ticks": generic.join(",") }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stored body holds its pages back to back; no page is no answer.
    #[test]
    fn a_frame_is_the_first_document_of_the_joined_pages() {
        let joined = Bytes::from(r#"{"params":"<a/>"}{"params":"<b/>"}"#);
        let ScreenFrame::Params(xml) = frame(&[joined]).unwrap() else {
            panic!("params");
        };
        assert_eq!(xml, "<a/>");
        assert!(frame::<ScreenFrame>(&[]).is_err());
        assert!(frame::<ScreenFrame>(&[Bytes::from("{")]).is_err());
    }

    /// A headline and a ladder come back as `ibapi` states them.
    #[test]
    fn a_headline_and_a_rule_round_trip() {
        let at = OffsetDateTime::from_unix_timestamp(1_704_205_800).unwrap();
        let article = NewsHeadline {
            time: Some(at),
            provider_code: "BRFG".into(),
            article_id: "BRFG$1".into(),
            headline: "h".into(),
            extra_data: Some("x".into()),
        };
        let body = NewsArticleBody {
            article_type: ArticleType::Binary,
            article_text: "JVBERi0".into(),
        };
        let kept = Headline {
            time: at.unix_timestamp(),
            provider_code: "BRFG".into(),
            article_id: "BRFG$1".into(),
            headline: "h".into(),
            extra_data: "x".into(),
            body: Some(Body {
                binary: true,
                text: "JVBERi0".into(),
            }),
        };
        assert_eq!(kept.article().unwrap(), (article, Some(body)));
        let rule = MarketRule {
            market_rule_id: 26,
            price_increments: vec![PriceIncrement {
                low_edge: 3.0,
                increment: 0.05,
            }],
        };
        let back = MarketRule::from(Rule::from(&rule));
        assert_eq!(back.market_rule_id, 26);
        let band = &back.price_increments[0];
        assert_eq!((band.low_edge, band.increment), (3.0, 0.05));
    }
}
