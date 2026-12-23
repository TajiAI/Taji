//! `GET /read/options/{payoff,presets,finder,surface}`: the option chain pane's
//! figures, each one chain or legs read through the hub and Taji's math in
//! `taji_brokerage` (`spread`, `presets`, `finder`, `surface`). Answered on
//! the connection thread, as `data::intercept` is: each is a vendor read.

use crate::wire::Code;
use std::collections::BTreeMap;

use arrow::array::{Array, TimestampMicrosecondArray};
use jiff::civil::Date;
use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::json;
use taji_brokerage::chain::{ChainRow, bare_underlying};
use taji_brokerage::facts::Facts;
use taji_brokerage::finder::Candidate;
use taji_brokerage::intent::{Instrument, Leg, NetPrice};
use taji_brokerage::presets::{Group, Outlook, Preset};
use taji_brokerage::spread::{self, Greek, NetLeg, NetQuote, Payoff, WHAT_IFS, WhatIf};
use taji_brokerage::surface::{Atm, Smile, Tenor, Volume};
use taji_brokerage::{
    DataProduct, Get, InstrumentClass, Policy, ProviderId, ReadError, Subject, finder, presets,
    surface,
};
use taji_trading::hub::HistoryPlane;
use taji_trading::hub::store::chain::{PERIODS, period};

use super::Reply;
use super::data::{Words, bad_ask, preferred, read_refusal};

/// A spread's net market: its legs' net `bid`/`ask`/`mid` at `ts`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SpreadQuote {
    #[serde(flatten)]
    pub net: NetQuote,
    /// The legs' summed `theo`, sold legs negative, to the cent a half away
    /// from zero; `null` where a leg has none.
    pub theo: Option<Decimal>,
}

/// One leg of a priced spread: its quoted chain row.
#[derive(Debug, Serialize, JsonSchema)]
pub struct QuotedLeg {
    #[serde(flatten)]
    pub leg: NetLeg,
    /// (ask - bid) / mid x 100 as a chain row's, at its column's 10 places;
    /// `null` without both sides.
    pub spread_pct: Option<Decimal>,
}

/// A `spread:` item of 1 to 4 legs of one expiry, priced and valued at expiry
/// and, off Taji's option model, before it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PricedSpread {
    /// Who quoted the legs.
    pub provider: &'static str,
    /// Which of the provider's feeds quoted the legs.
    pub feed: Option<String>,
    /// Whether that feed runs late, so every figure here does, as a quote row's `delayed`.
    pub delayed: bool,
    /// How many seconds late, as a quote row's `delay_s`; `null` live or where the provider
    /// states none.
    pub delay_s: Option<i64>,
    /// The item the legs are on, `<kind>:<text>` (`index:$SPX` for an `SPXW` leg).
    pub underlying: String,
    /// The price the legs were modelled at: the underlying's last trade, or the
    /// one parity implies for an index's option quoted since the index shut, as
    /// on `get/chains`; `null` with none.
    pub spot: Option<Decimal>,
    pub quote: SpreadQuote,
    /// The signed per-share price the payoff is bought at (`net`, default the
    /// mid); a credit is negative.
    pub net: Decimal,
    /// `net` x `qty` x `multiplier` in dollars; a credit is negative.
    pub net_cost: Decimal,
    /// Combos.
    pub qty: Decimal,
    /// The shares one contract covers: what turns a per-share price into dollars.
    pub multiplier: Decimal,
    pub legs: Vec<QuotedLeg>,
    pub payoff: Payoff,
}

/// A ready-made setup alone, with no chain to lay it on.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PresetList {
    /// Every ready-made setup, as leg templates in widths from the strike nearest spot.
    pub presets: Vec<Preset>,
}

/// A setup laid on a chain's expiry.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LaidPreset {
    /// The setup's word, as the finder's `types` takes it where `finder` is `true`.
    pub id: &'static str,
    /// The setup as the Strategy builder names it.
    pub name: &'static str,
    /// `directional`, `income`, `volatility`, `neutral` or `hedging`.
    pub group: Group,
    /// The view it takes: `bullish`, `slightly_bullish`, `bearish`, `slightly_bearish`, `either_direction`, `range_bound` or `near_strike`.
    pub outlook: Outlook,
    /// One of the Strategy finder's types.
    pub finder: bool,
    /// The draft's legs; `null` for a setup holding shares and where the chain
    /// lists no strike that far out.
    pub legs: Option<Vec<Leg>>,
    /// The legs' signed mid.
    pub net: Option<Decimal>,
    /// At `net`; `null` unquoted.
    pub payoff: Option<Payoff>,
    /// Why `legs` is `null`.
    pub note: Option<String>,
}

/// The presets laid on one chain read.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LaidPresets {
    /// The chain's underlying, bare (`SPX` for `$SPX.X`).
    pub underlying: String,
    /// Who answered the chain.
    pub provider: Option<&'static str>,
    /// Which of the provider's feeds quoted the chain.
    pub feed: Option<String>,
    /// The underlying's last trade the chain read states, what the strikes are laid around.
    pub spot: Decimal,
    /// The expiry they are laid on, `yyyy-mm-dd`.
    #[schemars(with = "String")]
    pub expiry: Date,
    /// Listed strikes a width.
    pub width: usize,
    pub presets: Vec<LaidPreset>,
}

/// The ready-made option setups: bare, or with `symbols` laid on a chain.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Presets {
    Bare(PresetList),
    Laid(LaidPresets),
}

/// The Strategy finder over one chain read: the best candidates by expected
/// payoff.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Finding {
    /// The chain's underlying, bare (`SPX` for `$SPX.X`).
    pub underlying: String,
    /// Who answered the chain.
    pub provider: Option<&'static str>,
    /// Which of the provider's feeds quoted the chain.
    pub feed: Option<String>,
    /// The underlying's last trade the chain read states, what `range` is a percent from.
    pub spot: Decimal,
    /// When the chain read's figures stood, its `snapshot_dt`: its newest
    /// row's quote time, else when it was fetched; `null` where it holds no row.
    #[schemars(with = "Option<String>")]
    pub as_of: Option<jiff::Timestamp>,
    /// The expiries asked, `yyyy-mm-dd`.
    #[schemars(with = "String")]
    pub from: Date,
    /// The last expiry asked, `yyyy-mm-dd`.
    #[schemars(with = "String")]
    pub to: Date,
    /// The expected price range, percent from spot.
    pub range: (f64, f64),
    /// Best first by expected payoff, at most the ask's `limit`.
    pub candidates: Vec<Candidate>,
    /// Candidates priced; at `cap`, `capped` and the rest unread.
    pub evaluated: usize,
    /// Whether `evaluated` reached `cap`.
    pub capped: bool,
    /// The most candidates one ask prices.
    pub cap: usize,
}

/// One underlying's volatility and volume off one chain read.
#[derive(Debug, Serialize, JsonSchema)]
pub struct VolatilitySurface {
    /// The chain's underlying, bare (`SPX` for `$SPX.X`).
    pub underlying: String,
    /// Who answered the chain.
    pub provider: Option<&'static str>,
    /// Which of the provider's feeds quoted the chain.
    pub feed: Option<String>,
    /// The underlying's last trade the chain read states.
    pub spot: Decimal,
    /// When the chain read's figures stood, its `snapshot_dt`: its newest
    /// row's quote time, else when it was fetched; `null` where it holds no row.
    #[schemars(with = "Option<String>")]
    pub as_of: Option<jiff::Timestamp>,
    pub smiles: Vec<Smile>,
    pub atm: Vec<Atm>,
    pub tenors: Vec<Tenor>,
    /// Calls' and puts' volume by expiry and strike.
    pub volume: Vec<Volume>,
}

/// The words one of this module's routes takes, `None` for any other route.
fn takes(route: &str) -> Option<&'static [&'static str]> {
    Some(match route {
        "/read/options/payoff" => &["symbols", "qty", "net", "what_if", "greek", "provider"],
        "/read/options/presets" => &["symbols", "expiry", "width", "provider"],
        "/read/options/finder" => &[
            "symbols",
            "provider",
            "period",
            "expiry_from",
            "expiry_to",
            "range",
            "types",
            "volume",
            "width",
            "moneyness",
            "symmetric",
            "spread_pct",
            "strikes",
            "limit",
        ],
        "/read/options/surface" => &["symbols", "provider", "expiries", "dte_to", "strikes"],
        _ => return None,
    })
}

/// Why `route` refuses the first of `words` it does not take, `None` when it takes each.
pub(crate) fn refused<'a>(route: &str, mut words: impl Iterator<Item = &'a str>) -> Option<String> {
    let takes = takes(route)?;
    let word = words.find(|word| !takes.contains(word))?;
    Some(format!(
        "{} takes {}; not {word}",
        &route[1..],
        takes.join(", ")
    ))
}

/// The routes this module answers, `None` for any other.
#[must_use]
pub fn intercept(request: &super::Request, hub: &dyn HistoryPlane, now: i64) -> Option<Reply> {
    let now = jiff::Timestamp::from_second(now).unwrap_or_else(|_| taji_types::clock::now());
    if request.method != "GET" {
        return None;
    }
    let (route, query) = request
        .path
        .split_once('?')
        .unwrap_or((request.path.as_str(), ""));
    let words = Words::new(query);
    if let Some((word, item)) =
        (super::data::REPLACED.iter()).find(|(word, _)| words.field(word).is_some())
    {
        return Some(bad_ask(format!(
            "{word} is no word: the item names it, as {item}"
        )));
    }
    takes(route)?;
    let asked = (query.split('&')).filter_map(|pair| Some(pair.split_once('=')?.0));
    if let Some(why) = refused(route, asked) {
        return Some(bad_ask(why));
    }
    Some(
        match route {
            "/read/options/payoff" => payoff(&words, hub, now),
            "/read/options/presets" => presets_read(&words, hub, now),
            "/read/options/finder" => finder_read(&words, hub, now),
            _ => surface_read(&words, hub, now),
        }
        .unwrap_or_else(|reply| reply),
    )
}

/// `low:high`, either a number.
fn pair(words: &Words, key: &str) -> Result<Option<(f64, f64)>, Reply> {
    words
        .field(key)
        .map(|raw| {
            raw.split_once(':')
                .and_then(|(a, b)| Some((a.parse::<f64>().ok()?, b.parse::<f64>().ok()?)))
                .filter(|(a, b)| a.is_finite() && b.is_finite() && a <= b)
                .ok_or_else(|| bad_ask(format!("{key} {raw}: low:high")))
        })
        .transpose()
}

/// `low:high` with either end empty, whole numbers.
fn bounds(words: &Words, key: &str) -> Result<(Option<f64>, Option<f64>), Reply> {
    let Some(raw) = words.field(key) else {
        return Ok((None, None));
    };
    let bad = || bad_ask(format!("{key} {raw}: low:high, either end empty"));
    let (a, b) = raw.split_once(':').ok_or_else(bad)?;
    let end = |s: &str| {
        (!s.is_empty())
            .then(|| s.parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0))
            .map_or(Ok(None), |x| x.map(Some).ok_or_else(bad))
    };
    Ok((end(a)?, end(b)?))
}

fn count(words: &Words, key: &str, default: usize, max: usize) -> Result<usize, Reply> {
    words.field(key).map_or(Ok(default), |raw| {
        raw.parse::<usize>()
            .ok()
            .filter(|n| (1..=max).contains(n))
            .ok_or_else(|| bad_ask(format!("{key} {raw}: 1 to {max}")))
    })
}

/// The New York session date at `now`.
fn today(now: jiff::Timestamp) -> Date {
    now.in_tz("America/New_York")
        .map_or(Date::MIN, |z| z.date())
}

/// One chain off the hub: its rows, spot, when it stood and who answered.
struct Read {
    underlying: String,
    provider: Option<ProviderId>,
    rows: Vec<ChainRow>,
    spot: Option<Decimal>,
    as_of: Option<jiff::Timestamp>,
    feed: Option<String>,
}

/// `symbols`' one underlying's chain, off `provider` where the words name one.
fn chain(
    words: &Words,
    hub: &dyn HistoryPlane,
    chain_words: BTreeMap<String, String>,
) -> Result<Read, Reply> {
    let symbol = words
        .field("symbols")
        .ok_or_else(|| bad_ask("symbols is required"))?;
    let items = taji_brokerage::parse_symbols(symbol).map_err(bad_ask)?;
    let [item] = items.as_slice() else {
        return Err(bad_ask(format!(
            "symbols {symbol}: one symbol, a chain is one underlying's"
        )));
    };
    let provider = words.provider(&taji_persist::state_dir())?;
    chain_of(item, provider, hub, chain_words)
}

/// `item`'s chain in the window `chain_words` picks, off `provider` where it is `Some`.
fn chain_of(
    item: &Subject,
    provider: Option<ProviderId>,
    hub: &dyn HistoryPlane,
    chain_words: BTreeMap<String, String>,
) -> Result<Read, Reply> {
    // The answer's key.
    let underlying = bare_underlying(&item.key());
    let now = taji_types::clock::now().as_second();
    let g = Get {
        words: chain_words,
        at: Some(now),
        ..Get::new(DataProduct::Chains, vec![item.clone()], now)
    };
    let policy = Policy {
        provider,
        prefer: preferred(DataProduct::Chains, InstrumentClass::Option),
        ..Policy::default()
    };
    let paid = taji_trading::hub::store::Paid::default();
    let part = match taji_trading::hub::sole_part(crate::block_on(hub.fetch(&g, &policy, &paid))) {
        Ok(part) => part,
        Err(refused) => return Err(read_refusal(refused)),
    };
    let Some((batch, Ok(rows))) = part
        .rows
        .batch()
        .map(|batch| (batch, taji_brokerage::read::chain_rows(batch)))
    else {
        return Err(Reply::refusal(
            Code::NoChain,
            "the chain read answered no chain",
        ));
    };
    let said = |key| taji_brokerage::read::meta::of(batch, key);
    let as_of = (batch.column_by_name("snapshot_dt"))
        .and_then(|column| column.as_any().downcast_ref::<TimestampMicrosecondArray>())
        .filter(|column| !column.is_empty())
        .and_then(|column| jiff::Timestamp::from_microsecond(column.value(0)).ok());
    Ok(Read {
        underlying,
        provider: part.provider,
        rows,
        as_of,
        feed: said(taji_brokerage::read::meta::FEED).map(str::to_string),
        spot: said(taji_brokerage::read::meta::SPOT).and_then(|spot| spot.parse().ok()),
    })
}

fn spot_of(read: &Read) -> Result<Decimal, Reply> {
    read.spot.ok_or_else(|| {
        Reply::refusal(
            Code::NoSpot,
            format!(
                "{} states no spot for {}",
                provider_word(read.provider),
                read.underlying
            ),
        )
    })
}

/// Whether a figure off `provider`'s `feed` of `product` runs late, and by how many seconds
/// ([`taji_trading::hub::delay_s`]).
fn late(
    provider: ProviderId,
    product: DataProduct,
    feed: Option<&str>,
    hub: &dyn HistoryPlane,
) -> (bool, Option<i64>) {
    if !feed.is_some_and(taji_trading::hub::delayed_feed) {
        return (false, None);
    }
    let grants = hub.grants();
    let delay_s =
        taji_trading::hub::delay_s(provider, InstrumentClass::Option, Some(product), &grants);
    (true, delay_s)
}

fn provider_word(provider: Option<ProviderId>) -> &'static str {
    provider.map_or("the provider", ProviderId::wire)
}

/// The listed expiry nearest 30 days out.
fn month_out(rows: &[ChainRow], today: Date) -> Option<Date> {
    rows.iter()
        .map(|r| r.expiry)
        .min_by_key(|e| (today.until(*e).map_or(i32::MAX, |s| s.get_days()) - 30).abs())
}

/// The root of `rows` listing the most contracts on `expiry`: an index's
/// monthly and weekly end apart on one third Friday, so a preset takes one.
fn root_on(rows: &[ChainRow], expiry: Date) -> Option<&str> {
    let mut listed: BTreeMap<&str, usize> = BTreeMap::new();
    for row in rows.iter().filter(|r| r.expiry == expiry) {
        *listed.entry(&row.root).or_default() += 1;
    }
    (listed.into_iter())
        .max_by_key(|&(_, contracts)| contracts)
        .map(|(root, _)| root)
}

/// What a payoff answers legs that are no options ending together.
const ONE_EXPIRY: &str = "a payoff takes option legs that end together: one expiry, settled alike (SPX at the open, SPXW at the close)";

/// `legs`' net off one read of `provider`'s chain on their expiry: the hub's
/// legs read ([`taji_trading::hub::read_net`]) picks its own quoter and takes
/// no pin.
fn net_off(
    provider: ProviderId,
    legs: &[Leg],
    hub: &dyn HistoryPlane,
) -> Result<spread::Net, Reply> {
    let expiry = |leg: &Leg| match &leg.instrument {
        Instrument::Option { expiry, .. } => Some(*expiry),
        _ => None,
    };
    let (day, item) = (legs.first())
        .and_then(|leg| {
            let item = Subject::Instrument(leg.instrument.clone()).underlying()?;
            Some((expiry(leg)?, item))
        })
        .filter(|(day, _)| legs.iter().all(|leg| expiry(leg) == Some(*day)))
        .ok_or_else(|| bad_ask(ONE_EXPIRY))?;
    let words = BTreeMap::from([
        ("expiry".to_string(), day.to_string()),
        ("strikes".to_string(), "all".to_string()),
    ]);
    let read = chain_of(&item, Some(provider), hub, words)?;
    let net = spread::net(legs, &read.rows).ok_or_else(|| {
        Reply::refusal(
            Code::NoSource,
            format!(
                "{} quotes no bid and ask for every leg",
                provider_word(read.provider)
            ),
        )
    })?;
    let row = |leg: &Leg| {
        let id = leg.instrument.id();
        read.rows.iter().find(|row| row.contract == id).cloned()
    };
    Ok(spread::Net {
        net,
        legs: (legs.iter())
            .filter_map(|leg| {
                Some(NetLeg {
                    instrument: leg.instrument.clone(),
                    side: leg.side,
                    ratio: leg.ratio,
                    row: row(leg)?,
                })
            })
            .collect(),
        provider: read.provider.unwrap_or(provider),
        spot: read.spot,
        feed: read.feed,
    })
}

/// `symbols`' one `spread:` item of 1 to 4 legs, priced as `get/quotes`
/// prices a `spread:`, or off the chain of the `provider` named ([`net_off`]),
/// its payoff at expiry,
/// [`spread::Payoff::model`]'s curves and [`spread::Payoff::greeks`]'.
fn payoff(words: &Words, hub: &dyn HistoryPlane, now: jiff::Timestamp) -> Result<Reply, Reply> {
    let items = taji_brokerage::parse_symbols(words.field("symbols").unwrap_or_default())
        .map_err(bad_ask)?;
    let legs = match items.as_slice() {
        [Subject::Spread(legs)] => legs.clone(),
        _ => {
            return Err(bad_ask(format!(
                "read/options/payoff takes one spread: item, not {}",
                words.field("symbols").unwrap_or_default()
            )));
        }
    };
    let qty = match words.field("qty") {
        None => Decimal::ONE,
        Some(raw) => raw
            .parse::<Decimal>()
            .ok()
            .filter(|q| *q > Decimal::ZERO)
            .ok_or_else(|| bad_ask(format!("qty {raw}: a positive number")))?,
    };
    let net_word = words
        .field("net")
        .map(|raw| {
            raw.parse::<Decimal>()
                .map_err(|_| bad_ask(format!("net {raw}: a signed price, a credit negative")))
        })
        .transpose()?;
    let what_ifs: Vec<WhatIf> = match words.field("what_if") {
        None => WHAT_IFS.to_vec(),
        Some("none") => Vec::new(),
        Some(raw) => raw
            .split(',')
            .map(|item| {
                item.split_once(':')
                    .and_then(|(d, iv)| {
                        Some(WhatIf {
                            days: d
                                .parse::<f64>()
                                .ok()
                                .filter(|d| d.is_finite() && *d >= 0.0)?,
                            iv_shift_pct: iv.parse::<f64>().ok().filter(|x| x.is_finite())?,
                        })
                    })
                    .ok_or_else(|| {
                        bad_ask(format!("what_if {item}: days:iv_shift_pct, days 0 or more"))
                    })
            })
            .collect::<Result<_, _>>()?,
    };
    let greek = words
        .field("greek")
        .map(|raw| {
            Greek::parse(raw)
                .ok_or_else(|| bad_ask(format!("greek {raw}: delta, gamma, theta, vega or rho")))
        })
        .transpose()?;
    let (quoted, product) = match words.provider(&taji_persist::state_dir())? {
        Some(provider) => (net_off(provider, &legs, hub)?, DataProduct::Chains),
        None => (
            crate::block_on(taji_trading::hub::read_net(hub, &legs)).map_err(|refused| {
                match refused {
                    ReadError::NotServed { reason, .. } => Reply::refusal(Code::NoSource, reason),
                    ReadError::BadAsk { reason } => bad_ask(format!("legs: {reason}")),
                    other => read_refusal(other),
                }
            })?,
            DataProduct::Quotes,
        ),
    };
    let signed = net_word.unwrap_or_else(|| quoted.net.mid.round_dp(4));
    let net = NetPrice::of_signed(signed);
    let rows: Vec<ChainRow> = quoted.legs.iter().map(|l| l.row.clone()).collect();
    let multiplier = rows
        .first()
        .and_then(|r| r.facts.multiplier)
        .or_else(|| {
            legs.first()
                .and_then(|l| Facts::table(&l.instrument).multiplier)
        })
        .ok_or_else(|| Reply::refusal(Code::NoMultiplier, "the legs state no multiplier"))?;
    let underlying =
        (legs.first()).and_then(|leg| Subject::Instrument(leg.instrument.clone()).underlying());
    let (mut payoff, underlying) = spread::payoff(&legs, qty, &net, multiplier)
        .zip(underlying)
        .ok_or_else(|| bad_ask(ONE_EXPIRY))?;
    if let Some(spot) = quoted.spot {
        payoff.model(&legs, qty, &net, multiplier, &rows, spot, now, &what_ifs);
        payoff.greeks(&legs, qty, multiplier, &rows, spot, now, greek);
    }
    let quote = SpreadQuote {
        net: quoted.net,
        theo: spread::net_theo(&legs, &rows),
    };
    let quoted_legs = (quoted.legs.iter())
        .map(|leg| QuotedLeg {
            spread_pct: taji_brokerage::chain::figures(&leg.row, None, None)
                .spread_pct
                .map(|p| p.round_dp(10).normalize()),
            leg: leg.clone(),
        })
        .collect();
    let (delayed, delay_s) = late(quoted.provider, product, quoted.feed.as_deref(), hub);
    Ok(Reply::of(
        200,
        &PricedSpread {
            provider: quoted.provider.wire(),
            feed: quoted.feed,
            delayed,
            delay_s,
            underlying: underlying.to_string(),
            spot: quoted.spot,
            quote,
            net: signed,
            net_cost: (signed * qty * multiplier).normalize(),
            qty,
            multiplier,
            legs: quoted_legs,
            payoff,
        },
    ))
}

/// The presets, and with `symbol` each laid on one expiry around spot.
fn presets_read(
    words: &Words,
    hub: &dyn HistoryPlane,
    now: jiff::Timestamp,
) -> Result<Reply, Reply> {
    let width = count(words, "width", 2, 50)?;
    if words.field("symbols").is_none() {
        return Ok(Reply::of(
            200,
            &Presets::Bare(PresetList {
                presets: presets::PRESETS.to_vec(),
            }),
        ));
    }
    let mut chain_words = BTreeMap::from([("strikes".to_string(), (4 * width + 3).to_string())]);
    match words.field("expiry") {
        Some(expiry) => chain_words.insert("expiry".into(), expiry.into()),
        None => chain_words.insert("dte_from".into(), "0".into()),
    };
    if words.field("expiry").is_none() {
        chain_words.insert("dte_to".into(), "60".into());
    }
    let read = chain(words, hub, chain_words)?;
    let spot = spot_of(&read)?;
    let today = today(now);
    let expiry = month_out(&read.rows, today).ok_or_else(|| {
        Reply::refusal(
            Code::NoExpiry,
            format!(
                "{} lists no expiry for {}",
                provider_word(read.provider),
                read.underlying
            ),
        )
    })?;
    let root = root_on(&read.rows, expiry);
    let rows: Vec<ChainRow> = read
        .rows
        .iter()
        .filter(|r| r.expiry == expiry && Some(r.root.as_str()) == root)
        .cloned()
        .collect();
    let laid = |p: &Preset| -> LaidPreset {
        let (legs, net, payoff, note) = if p.holds_shares() {
            (None, None, None, Some(presets::NO_SHARES.to_string()))
        } else if let Some(legs) = presets::resolve(p, &rows, spot, width) {
            let net = spread::net(&legs, &rows).map(|q| q.mid);
            let multiplier = rows.first().and_then(|r| r.facts.multiplier);
            let payoff = net.zip(multiplier).and_then(|(net, m)| {
                spread::payoff(&legs, Decimal::ONE, &NetPrice::of_signed(net), m)
            });
            (Some(legs), net, payoff, None)
        } else {
            (
                None,
                None,
                None,
                Some(format!(
                    "{expiry} lists no strike {width} strikes a width out"
                )),
            )
        };
        LaidPreset {
            id: p.id,
            name: p.name,
            group: p.group,
            outlook: p.outlook,
            finder: p.finder,
            legs,
            net,
            payoff,
            note,
        }
    };
    Ok(Reply::of(
        200,
        &Presets::Laid(LaidPresets {
            underlying: read.underlying,
            provider: read.provider.map(ProviderId::wire),
            feed: read.feed,
            spot,
            expiry,
            width,
            presets: presets::PRESETS.iter().map(laid).collect(),
        }),
    ))
}

fn finder_read(
    words: &Words,
    hub: &dyn HistoryPlane,
    now: jiff::Timestamp,
) -> Result<Reply, Reply> {
    let today = today(now);
    let date = |key: &str| {
        words
            .field(key)
            .map(|raw| {
                raw.parse::<Date>()
                    .map_err(|_| bad_ask(format!("{key} {raw}: YYYY-MM-DD")))
            })
            .transpose()
    };
    let (from, to) = match (date("expiry_from")?, date("expiry_to")?) {
        (None, None) => {
            let word = words.field("period").unwrap_or("next_month");
            period(word, today)
                .ok_or_else(|| bad_ask(format!("period {word}: one of {PERIODS}")))?
        }
        (from, to) if words.field("period").is_none() => {
            (from.unwrap_or(today), to.unwrap_or(Date::MAX))
        }
        _ => {
            return Err(bad_ask("period or expiry_from/expiry_to, not both"));
        }
    };
    let mut ask = finder::Ask::default();
    if let Some(range) = pair(words, "range")? {
        ask.range = range;
    }
    if let Some(types) = words.field("types") {
        ask.types = types
            .split(',')
            .map(|id| {
                presets::by_id(id).filter(|p| p.finder).ok_or_else(|| {
                    let ids: Vec<&str> = presets::PRESETS
                        .iter()
                        .filter(|p| p.finder)
                        .map(|p| p.id)
                        .collect();
                    bad_ask(format!("types {id}: one of {}", ids.join(", ")))
                })
            })
            .collect::<Result<_, _>>()?;
    }
    let volume = bounds(words, "volume")?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        ask.volume = (volume.0.map(|v| v as u64), volume.1.map(|v| v as u64));
    }
    if let Some((lo, hi)) = pair(words, "width")? {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (lo, hi) = (lo.max(1.0) as usize, hi.max(1.0) as usize);
        if hi > 50 {
            return Err(bad_ask("width is at most 50 strikes"));
        }
        ask.width = (lo, hi);
    }
    if let Some(list) = words.field("moneyness") {
        ask.moneyness = list
            .split(',')
            .map(|w| {
                serde_json::from_value(json!(w))
                    .map_err(|_| bad_ask(format!("moneyness {w}: otm, atm or itm")))
            })
            .collect::<Result<_, _>>()?;
    }
    ask.symmetric = words.flag("symmetric")?;
    ask.spread_pct = bounds(words, "spread_pct")?;
    ask.limit = count(words, "limit", 60, 200)?;
    let strikes = words.field("strikes").unwrap_or("30").to_string();
    let read = chain(
        words,
        hub,
        BTreeMap::from([
            ("strikes".to_string(), strikes),
            ("expiry_from".to_string(), from.to_string()),
            ("expiry_to".to_string(), to.to_string()),
        ]),
    )?;
    let spot = spot_of(&read)?;
    let found = finder::find(&read.rows, spot, today, now, &ask);
    Ok(Reply::of(
        200,
        &Finding {
            underlying: read.underlying,
            provider: read.provider.map(ProviderId::wire),
            feed: read.feed,
            spot,
            as_of: read.as_of,
            from,
            to,
            range: ask.range,
            candidates: found.candidates,
            evaluated: found.evaluated,
            capped: found.capped,
            cap: found.cap,
        },
    ))
}

fn surface_read(
    words: &Words,
    hub: &dyn HistoryPlane,
    now: jiff::Timestamp,
) -> Result<Reply, Reply> {
    let dte_to = count(words, "dte_to", 500, 1_000)?;
    let strikes = words.field("strikes").unwrap_or("60").to_string();
    let read = chain(
        words,
        hub,
        BTreeMap::from([
            ("strikes".to_string(), strikes),
            ("dte_from".to_string(), "0".to_string()),
            ("dte_to".to_string(), dte_to.to_string()),
        ]),
    )?;
    let spot = spot_of(&read)?;
    let today = today(now);
    let smiles: Vec<Date> = match words.field("expiries") {
        Some(list) => list
            .split(',')
            .map(|d| {
                d.parse::<Date>()
                    .map_err(|_| bad_ask(format!("expiries {d}: YYYY-MM-DD")))
            })
            .collect::<Result<_, _>>()?,
        None => month_out(&read.rows, today).into_iter().collect(),
    };
    let s = surface::surface(&read.rows, spot, today, &smiles);
    Ok(Reply::of(
        200,
        &VolatilitySurface {
            underlying: read.underlying,
            provider: read.provider.map(ProviderId::wire),
            feed: read.feed,
            spot,
            as_of: read.as_of,
            smiles: s.smiles,
            atm: s.atm,
            tenors: s.tenors,
            volume: s.volume,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::super::fixture::{CHAIN_AT, ChainPlane, SPY_PUT_VERTICAL, options_read};
    use super::*;
    use jiff::civil::date;
    use serde_json::Value;

    fn status(tail: &str) -> (u16, Value) {
        asked(&ChainPlane, tail)
    }

    fn asked(plane: &dyn HistoryPlane, tail: &str) -> (u16, Value) {
        let request = super::super::Request {
            method: "GET".into(),
            path: format!("/read/options/{tail}"),
            body: Vec::new(),
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            asked: None,
            pane: None,
        };
        let reply = intercept(&request, plane, CHAIN_AT).expect("a route");
        super::super::answers::conforms(
            "GET",
            &request.path,
            "",
            reply.status,
            "application/json",
            &String::from_utf8_lossy(&reply.body),
        )
        .unwrap_or_else(|fault| panic!("{fault}"));
        (
            reply.status,
            serde_json::from_slice(&reply.body).expect("json"),
        )
    }

    /// A one-leg short put is a `spread:` of one leg, priced at a credit; the
    /// bare contract is no payoff item.
    #[test]
    fn a_one_leg_short_spread_prices() {
        let body = options_read("payoff?symbols=spread:sell:1:SPY261016P00500000");
        assert_eq!(body["legs"].as_array().unwrap().len(), 1, "{body}");
        let net: Decimal = body["net"].to_string().trim_matches('"').parse().unwrap();
        assert!(net < Decimal::ZERO, "a credit: {body}");
        assert_eq!(body["payoff"]["breakevens"].as_array().unwrap().len(), 1);
        assert_eq!(status("payoff?symbols=option:SPY261016P00500000").0, 400);
    }

    /// The put vertical at its mid: its payoff, today's curve, the
    /// three what-ifs and the probabilities; a what-if asked replaces them;
    /// the position's greeks at spot, and a greek asked its curve.
    #[test]
    fn payoff_answers_the_curves() {
        let body = options_read(&format!("payoff?symbols=spread:{SPY_PUT_VERTICAL}"));
        assert_eq!(body["provider"], "tradestation");
        let payoff = &body["payoff"];
        assert_eq!(payoff["breakevens"].as_array().unwrap().len(), 1);
        assert!(payoff["current"].as_array().unwrap().len() > 100);
        let days: Vec<_> = payoff["what_ifs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| (w["days"].as_f64(), w["iv_shift_pct"].as_str()))
            .collect();
        assert_eq!(
            days,
            [
                (Some(5.0), Some("0")),
                (Some(0.0), Some("10")),
                (Some(0.0), Some("-10"))
            ]
        );
        let win = payoff["win_rate"].as_str().unwrap().parse::<f64>().unwrap();
        assert!(win > 0.0 && win < 1.0, "{win}");
        let one = options_read(&format!(
            "payoff?symbols=spread:{SPY_PUT_VERTICAL}&what_if=1:0&qty=2&net=-1.5"
        ));
        assert_eq!(one["payoff"]["what_ifs"].as_array().unwrap().len(), 1);
        assert_eq!(one["payoff"]["max_gain"], "300");
        assert_eq!(one["net_cost"], "-300");
        assert_eq!(body["net_cost"], "-50");
        // Each leg's spread, (ask - bid) / mid in percent, to a chain row's 10
        // places: 0.10 / 1.75 and 0.10 / 1.25.
        let spreads: Vec<_> = (body["legs"].as_array().unwrap().iter())
            .map(|leg| leg["spread_pct"].clone())
            .collect();
        assert_eq!(spreads, [json!("5.7142857143"), json!("8")], "{body}");
        // The fixture's rows state no theo, so the legs' summed theo is null.
        assert!(body["quote"]["theo"].is_null() && body["quote"]["mid"] == "-0.5");
        assert_eq!(
            status(&format!(
                "payoff?symbols=spread:{SPY_PUT_VERTICAL}&what_if=x"
            ))
            .0,
            400
        );
        assert_eq!(status("payoff?symbols=x").0, 400);
        let (status_of_legs, legs) = status(&format!("payoff?legs={SPY_PUT_VERTICAL}"));
        assert_eq!(status_of_legs, 400);
        assert!(legs.to_string().contains("spread:buy:1:"), "{legs}");
        assert_eq!(status("payoff?symbols=equity:SPY").0, 400);
        assert!(payoff.get("greek").is_none());
        assert!(payoff["greeks"]["delta"].is_string());
        let delta = options_read(&format!(
            "payoff?symbols=spread:{SPY_PUT_VERTICAL}&greek=delta"
        ));
        let curve = delta["payoff"]["greek"].as_array().unwrap();
        let xs = |a: &Value| -> Vec<Value> {
            a.as_array().unwrap().iter().map(|p| p[0].clone()).collect()
        };
        assert_eq!(
            xs(&delta["payoff"]["greek"]),
            xs(&delta["payoff"]["current"])
        );
        // A short put vertical is long the underlying: its delta is positive.
        assert!(
            curve
                .iter()
                .all(|p| p[1].as_str().unwrap().parse::<f64>().unwrap() >= 0.0)
        );
        assert_eq!(
            status(&format!(
                "payoff?symbols=spread:{SPY_PUT_VERTICAL}&greek=vanna"
            ))
            .0,
            400
        );
        assert_eq!(status("payoff?sideways=1").0, 400);
    }

    /// [`ChainPlane`]'s SPY vertical, whatever legs are asked, as `.0` serves it off its feed `.1`.
    struct Fed(ProviderId, &'static str);

    #[async_trait::async_trait]
    impl HistoryPlane for Fed {
        async fn fetch(
            &self,
            ask: &Get,
            policy: &Policy,
            paid: &taji_trading::hub::store::Paid,
        ) -> Result<taji_brokerage::Answer, ReadError> {
            let ask = Get {
                symbols: Vec::new(),
                ..ask.clone()
            };
            let mut answer = ChainPlane.fetch(&ask, policy, paid).await?;
            for part in &mut answer.parts {
                part.provider = Some(self.0);
                if let taji_brokerage::Rows::Legs(net) = &mut part.rows {
                    net.provider = self.0;
                    net.feed = Some(self.1.into());
                }
            }
            Ok(answer)
        }
    }

    fn fed(plane: &dyn HistoryPlane, tail: &str) -> Value {
        let (status, body) = asked(plane, tail);
        assert_eq!(status, 200, "{body}");
        body
    }

    /// [`ChainPlane`], its chain the pinned provider's and each strike past 495
    /// a dollar dearer than its legs' quotes, each ask kept.
    #[derive(Default)]
    struct Pinned(std::sync::Mutex<Vec<Get>>);

    #[async_trait::async_trait]
    impl HistoryPlane for Pinned {
        async fn fetch(
            &self,
            ask: &Get,
            policy: &Policy,
            paid: &taji_trading::hub::store::Paid,
        ) -> Result<taji_brokerage::Answer, ReadError> {
            self.0.lock().expect("the asks").push(ask.clone());
            let mut answer = ChainPlane.fetch(ask, policy, paid).await?;
            if ask.product != DataProduct::Chains {
                return Ok(answer);
            }
            let mut rows = super::super::fixture::chain_rows();
            for row in (rows.iter_mut()).filter(|row| row.strike > Decimal::from(495)) {
                row.bid = row.bid.map(|bid| bid + Decimal::ONE);
                row.ask = row.ask.map(|ask| ask + Decimal::ONE);
            }
            for part in &mut answer.parts {
                part.provider = policy.provider;
                let meta = taji_brokerage::read::ChainMeta {
                    underlying: "SPY".into(),
                    provider: policy.provider,
                    snapshot_dt: CHAIN_AT * 1_000_000,
                    spot: Some(Decimal::from(501)),
                    expiries: Vec::new(),
                    feed: Some("delayed".into()),
                };
                let batch = taji_brokerage::read::chain_batch(meta, &rows).expect("a chain batch");
                part.rows = taji_brokerage::Rows::Batch(batch);
            }
            Ok(answer)
        }
    }

    /// A payoff naming a provider is priced off one read of that provider's
    /// chain on the legs' expiry, never the legs read another may answer; with
    /// none it is that legs read.
    #[test]
    fn a_payoff_reads_the_provider_it_names() {
        let _vendors = super::super::fixture::composed();
        let plane = Pinned::default();
        let tail = format!("payoff?symbols=spread:{SPY_PUT_VERTICAL}");
        let body = fed(&plane, &format!("{tail}&provider=yahoo"));
        assert_eq!(
            (&body["provider"], &body["delayed"], &body["delay_s"]),
            (&json!("yahoo"), &json!(true), &json!(900)),
            "{body}"
        );
        // The short 500 put a dollar dearer than the legs read's -0.5.
        assert_eq!(
            (&body["net"], &body["spot"]),
            (&json!("-1.5"), &json!("501")),
            "{body}"
        );
        let asks = std::mem::take(&mut *plane.0.lock().expect("the asks"));
        let [ask] = asks.as_slice() else {
            panic!("one read: {asks:?}");
        };
        assert_eq!(ask.product, DataProduct::Chains);
        assert_eq!(ask.symbols, [crate::it("equity:SPY")]);
        assert_eq!(ask.words["expiry"], "2026-10-16");
        assert_eq!(ask.words["strikes"], "all");

        let body = fed(&plane, &tail);
        assert_eq!(
            (&body["provider"], &body["net"]),
            (&json!("tradestation"), &json!("-0.5")),
            "{body}"
        );
    }

    /// A provider's chain quoting a leg no bid and ask is 409 `no_source`, and
    /// legs of two expiries 400 before any read.
    #[test]
    fn a_payoff_off_a_chain_refuses_what_it_cannot_price() {
        let _vendors = super::super::fixture::composed();
        let plane = Pinned::default();
        let (status, body) = asked(
            &plane,
            "payoff?symbols=spread:buy:1:SPY261023P00505000&provider=yahoo",
        );
        assert_eq!(
            (status, &body["error"]),
            (409, &json!("no_source")),
            "{body}"
        );
        plane.0.lock().expect("the asks").clear();
        let two = "spread:buy:1:SPY261016P00500000,sell:1:SPY261023P00500000";
        let (status, body) = asked(&plane, &format!("payoff?symbols={two}&provider=yahoo"));
        assert_eq!((status, &body["error"]), (400, &json!("bad_ask")), "{body}");
        assert!(plane.0.lock().expect("the asks").is_empty());
        assert_eq!(
            asked(&plane, &format!("payoff?symbols={two}&provider=nobody")).0,
            400
        );
    }

    /// A payoff off keyless Yahoo's delayed legs says so with how late, as a quote row does; one
    /// off a live feed does not.
    #[test]
    fn a_payoff_off_delayed_legs_is_marked() {
        let _vendors = super::super::fixture::composed();
        let tail = format!("payoff?symbols=spread:{SPY_PUT_VERTICAL}");
        let live = fed(&Fed(taji_tradestation::provider(), "opra"), &tail);
        assert_eq!(
            (&live["delayed"], &live["delay_s"]),
            (&json!(false), &Value::Null)
        );
        let late = fed(&Fed(taji_yahoo::provider(), "delayed"), &tail);
        assert_eq!(
            (&late["provider"], &late["delayed"], &late["delay_s"]),
            (&json!("yahoo"), &json!(true), &json!(900))
        );
    }

    /// A payoff names the item its legs are on, an index's weekly root its index.
    #[test]
    fn a_payoff_names_what_its_legs_are_on() {
        let plane = Fed(taji_tradestation::provider(), "opra");
        for (root, item) in [("SPY", "equity:SPY"), ("SPXW", "index:$SPX")] {
            let legs = SPY_PUT_VERTICAL.replace("SPY", root);
            let body = fed(&plane, &format!("payoff?symbols=spread:{legs}"));
            assert_eq!(body["underlying"], item, "{body}");
        }
    }

    #[test]
    fn presets_list_bare_and_lay_on_a_symbol() {
        let bare = options_read("presets");
        assert_eq!(bare["presets"].as_array().unwrap().len(), 33);
        assert!(bare["presets"][0].get("net").is_none());
        let laid = options_read("presets?symbols=equity:SPY&width=1");
        assert_eq!(laid["expiry"], "2026-10-23");
        let named = |id: &str| {
            laid["presets"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["id"] == id)
                .unwrap()
                .clone()
        };
        let bull = named("bull_call_spread");
        let contracts: Vec<_> = bull["legs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["side"].clone())
            .collect();
        assert_eq!(contracts, [json!("Buy"), json!("Sell")]);
        assert!(bull["payoff"]["vertices"].is_array());
        for shares in ["covered_call", "covered_put", "protective_put"] {
            let p = named(shares);
            assert_eq!(p["note"], presets::NO_SHARES, "{shares}");
            assert!(
                p["legs"].is_null() && p["net"].is_null() && p["payoff"].is_null(),
                "{p}"
            );
        }
        assert!(named("short_iron_condor")["legs"].is_null());
    }

    /// A third Friday lists SPX and SPXW side by side: a setup never mixes them.
    #[test]
    fn a_preset_takes_one_root_of_a_day() {
        let row = |contract: &str| ChainRow::listing("SPX", contract).unwrap();
        let rows = [
            row("SPX270219C06000000"),
            row("SPXW270219C06000000"),
            row("SPXW270219C06005000"),
            row("SPX270319C06000000"),
        ];
        let on = |day: &str| root_on(&rows, day.parse().unwrap());
        assert_eq!(on("2027-02-19"), Some("SPXW"));
        assert_eq!(on("2027-03-19"), Some("SPX"));
        assert_eq!(on("2027-04-16"), None);
    }

    #[test]
    fn finder_ranks_within_its_cap() {
        let found = options_read(
            "finder?symbols=equity:SPY&expiry_from=2026-10-08&expiry_to=2026-10-31&width=1:1&limit=3",
        );
        let candidates = found["candidates"].as_array().unwrap();
        assert_eq!(candidates.len(), 3);
        assert_eq!(found["capped"], false);
        let payoffs: Vec<f64> = candidates
            .iter()
            .map(|c| c["expected_payoff"].as_str().unwrap().parse().unwrap())
            .collect();
        assert!(payoffs.windows(2).all(|w| w[0] >= w[1]), "{payoffs:?}");
        assert_eq!(status("finder?symbols=equity:SPY&period=someday").0, 400);
        assert_eq!(
            status("finder?symbols=equity:SPY&types=covered_call").0,
            400
        );
        assert_eq!(
            status("finder?symbols=equity:SPY&period=next_month&expiry_from=2026-11-01").0,
            400
        );
    }

    #[test]
    fn surface_answers_the_expiry_nearest_a_month() {
        let s = options_read("surface?symbols=equity:SPY");
        assert_eq!(s["smiles"].as_array().unwrap().len(), 1);
        assert_eq!(s["smiles"][0]["expiry"], "2026-10-23");
        assert_eq!(s["atm"].as_array().unwrap().len(), 2);
        assert_eq!(s["tenors"].as_array().unwrap().len(), 8);
        assert_eq!(s["volume"].as_array().unwrap().len(), 6);
        for ask in [
            "surface",
            "surface?symbol=SPY",
            "surface?symbols=equity:SPY,equity:QQQ",
        ] {
            let (code, body) = status(ask);
            assert_eq!(
                (code, &body["error"]),
                (400, &json!("bad_ask")),
                "{ask}: {body}"
            );
        }
    }

    /// Every answer names the feed its quotes came off.
    #[test]
    fn every_answer_names_its_feed() {
        for tail in [
            format!("payoff?symbols=spread:{SPY_PUT_VERTICAL}"),
            "presets?symbols=equity:SPY&width=1".to_string(),
            "finder?symbols=equity:SPY&expiry_from=2026-10-08&expiry_to=2026-10-31".to_string(),
            "surface?symbols=equity:SPY".to_string(),
        ] {
            assert_eq!(options_read(&tail)["feed"], "indicative", "{tail}");
        }
    }

    /// The finder and the surface state when their chain read's source
    /// answered, its `snapshot_dt`; the payoff its legs' quote time.
    #[test]
    fn every_answer_states_its_as_of() {
        let at = jiff::Timestamp::from_second(CHAIN_AT)
            .expect("an instant")
            .to_string();
        for tail in [
            "finder?symbols=equity:SPY&expiry_from=2026-10-08&expiry_to=2026-10-31",
            "surface?symbols=equity:SPY",
        ] {
            assert_eq!(options_read(tail)["as_of"], at.as_str(), "{tail}");
        }
        let payoff = options_read(&format!("payoff?symbols=spread:{SPY_PUT_VERTICAL}"));
        assert!(payoff["quote"]["ts"].is_string(), "{payoff}");
    }

    #[test]
    fn periods_read_from_today() {
        let wednesday = date(2026, 10, 14);
        assert_eq!(
            period("this_week", wednesday),
            Some((wednesday, date(2026, 10, 18)))
        );
        assert_eq!(
            period("next_month", wednesday),
            Some((date(2026, 11, 1), date(2026, 11, 30)))
        );
        assert_eq!(
            period("next_quarter", wednesday),
            Some((date(2027, 1, 1), date(2027, 3, 31)))
        );
        assert_eq!(
            period("this_month", wednesday),
            Some((wednesday, date(2026, 10, 31)))
        );
        assert_eq!(
            period("next_45_days", wednesday),
            Some((wednesday, date(2026, 11, 28)))
        );
    }
}
