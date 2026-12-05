use taji_plugin::vendor::brokerage::DataProduct::{
    Bars, Chains, CorporateActions, Depth, Instrument, News, Quotes, Screener, Search, Statistics,
    Status, Trades,
};
use taji_plugin::vendor::brokerage::{
    InstrumentClass, OrderCoverage, OrderWord, SessionSet, TifWord, Tri,
};
use taji_plugin::vendor::offer::{Arrival, DataOffered, Fresh, Offer, Offered, Reach, VenueOffer};

/// What the data half offers, for `data/coverage`.
pub static OFFER: Offer = Offer {
    data: offered,
    reach: REACH,
    fresh: Some(&FRESH),
    unclassed: &[],
    classless: &[],
};

/// The data cells of the provider, audited against the vendor.
const DATA_AUDITED: &str = "2026-10-31";

const SOURCE: &str = "docs.alpaca.markets/us/openapi/market-data-api.json, trading-api.json";

fn offered(class: InstrumentClass) -> Option<DataOffered> {
    let (history, live, measured, quotes, live_1m) = match class {
        // The spot poll reads the latest trade on `feed=sip`, and on
        // `delayed_sip` once a Basic key is refused it (`plugins/alpaca/README.md`);
        // `/v2/assets`, narrowed by symbol and name, is the search, and its row
        // the `instrument`.
        InstrumentClass::Equity => (
            vec![
                Bars,
                Trades,
                Quotes,
                CorporateActions,
                News,
                Screener,
                Search,
                Instrument,
                Statistics,
            ],
            vec![Bars, Trades, Quotes, Status],
            Some("plugins/alpaca/README.md"),
            Some(true),
            // `delayed_sip` closed two SPY minutes on the Basic key, 2026-09-23.
            Some(true),
        ),
        // `OptionBars`, `OptionTrades`, `OptionSnapshots`, contracts + `OptionChain`;
        // `CryptoBars`, `CryptoTrades`, `CryptoSnapshots`, `CryptoLatestOrderbooks`,
        // `Movers` on `crypto`; each read on the paper key 2026-09-23 (`plugins/alpaca/README.md`).
        // The option stream serves trades and quotes, no bars
        // (docs.alpaca.markets/docs/real-time-option-data, read 2026-09-23).
        // An option quote is the snapshot's now read, no history. An option's
        // `instrument` is `/v2/options/contracts` (2026-10-31).
        InstrumentClass::Option => (
            vec![Bars, Trades, Chains, Instrument],
            vec![Trades, Quotes],
            Some("plugins/alpaca/README.md"),
            None,
            None,
        ),
        // Off `us-1` (Kraken US), which prints where Alpaca's own `us` venue
        // barely does (2026-10-27); orders fill on `us`. The book is the
        // latest alone, so it has no history.
        InstrumentClass::Crypto => (
            vec![Bars, Trades, Quotes, Screener],
            vec![Bars, Trades, Quotes, Depth],
            Some("plugins/alpaca/README.md"),
            None,
            Some(true),
        ),
        // `market-data-api.json` has no forex, index or futures path.
        InstrumentClass::Forex
        | InstrumentClass::Index
        | InstrumentClass::Future
        | InstrumentClass::FutureOption => (vec![], vec![], None, None, None),
    };
    Some(DataOffered {
        note: None,
        history,
        live,
        // The crypto book is the latest alone (`CryptoLatestOrderbooks`).
        realtime: if class == InstrumentClass::Crypto {
            vec![Depth]
        } else {
            Vec::new()
        },
        // SIP's pre and post minutes; `24h` adds `feed=boats`, Blue Ocean's
        // night.
        more: match class {
            InstrumentClass::Equity => &[
                "bars session=extended",
                "bars session=24h",
                "trades session=24h",
            ],
            _ => &[],
        },
        source: SOURCE,
        as_of: DATA_AUDITED,
        measured,
        quotes,
        live_1m,
    })
}

/// `OptionChain` answers the vendor's active contracts alone (`plugins/alpaca/README.md` § `data/<product>` reads).
const REACH: &[Reach] = &[(InstrumentClass::Option, Chains, None, "today")];

/// One socket per key, each subscribe additive (`plugins/alpaca/README.md` § `data/<product>` reads, § Bar basis and feeds). No
/// `at_once`: a Basic key's socket holds 30 symbols (`ratelimit.rs`
/// `BASIC_SYMBOLS`), a paid one any, so the cap is the plan's. A crypto minute closes whether it printed or not
/// (`plugins/alpaca/README.md` § `data/<product>` reads); an equity's night tape is Blue Ocean's (`plugins/alpaca/README.md`
/// § Bar basis and feeds), its day hours and an option's unmeasured.
const FRESH: Fresh = Fresh {
    how: Arrival::Stream,
    every_s: None,
    at_once: &[],
    hours: &[
        (
            InstrumentClass::Equity,
            "SIP's day; trades and 1m bars the 20:00–04:00 ET night too, off Blue Ocean (`overnight` 15 min late)",
        ),
        (InstrumentClass::Crypto, "all day"),
    ],
    plan_only: false,
    delayed_why: Some("Basic plan; a paid plan is as it happens"),
};

/// What the venue half offers.
pub static VENUE_OFFER: VenueOffer = VenueOffer {
    trades,
    multi_leg,
    orders,
    measured,
};

const DOC: &str = "plugins/alpaca/README.md";
const TRADING: &str = "docs.alpaca.markets/us/openapi/trading-api.json";
const AUDITED: &str = "2026-09-22";

/// Per `plugins/alpaca/README.md` § Trades; the trading spec names no forex.
fn trades(class: InstrumentClass) -> Option<bool> {
    use InstrumentClass::{Crypto, Equity, Forex, Future, Option as Opt};
    match class {
        Equity | Opt | Crypto => Some(true),
        Future | Forex => Some(false),
        _ => None,
    }
}

/// Per `plugins/alpaca/README.md` § Trades.
fn multi_leg(class: InstrumentClass) -> Option<bool> {
    (class == InstrumentClass::Option).then_some(true)
}

fn measured(class: InstrumentClass) -> Option<&'static str> {
    matches!(
        class,
        InstrumentClass::Equity | InstrumentClass::Option | InstrumentClass::Crypto
    )
    .then_some(DOC)
}

fn orders(class: InstrumentClass) -> Option<Offered> {
    use OrderWord::{
        Bracket, Limit, Loc, Loo, Market, Moc, Moo, Oco, Oto, Stop, StopLimit, TrailingStop,
    };
    use TifWord::{Day, Fok, Gtc, Ioc};
    let coverage = |kinds: &[OrderWord],
                    tifs: &[TifWord],
                    sessions: SessionSet,
                    notional: bool,
                    fractional: bool,
                    short: Tri| OrderCoverage {
        kinds: kinds.to_vec(),
        tifs: tifs.to_vec(),
        sessions,
        notional,
        fractional,
        short,
        constraints: Vec::new(),
    };
    let orders = match class {
        // `CreateOrderRequest`: loo/loc/moo/moc are limit or market on
        // opg/cls; `notional` or fractional `qty`; `extended_hours`, 24/5
        // overnight; a short opens through `position_intent`.
        InstrumentClass::Equity => coverage(
            &[
                Market,
                Limit,
                Stop,
                StopLimit,
                TrailingStop,
                Moc,
                Moo,
                Loo,
                Loc,
                Bracket,
                Oto,
                Oco,
            ],
            &[Day, Gtc, Ioc, Fok],
            SessionSet::all(),
            true,
            true,
            Tri::Yes,
        ),
        // docs.alpaca.markets/docs/options-trading-overview: regular hours
        // ("Not supported: Extended hours"); Level 1 sells to open a covered
        // call or cash-secured put.
        InstrumentClass::Option => coverage(
            &[Market, Limit, Stop, StopLimit],
            &[Day, Gtc],
            SessionSet::regular_only(),
            false,
            false,
            Tri::Yes,
        ),
        // docs.alpaca.markets/docs/crypto-trading: "24 hours everyday", "All
        // cryptocurrency assets are fractionable", "Cryptocurrencies can not be
        // sold short".
        InstrumentClass::Crypto => coverage(
            &[Market, Limit, StopLimit],
            &[Gtc, Ioc],
            SessionSet::all(),
            true,
            true,
            Tri::No,
        ),
        // Alpaca's `asset_class` names no future.
        InstrumentClass::Future => coverage(&[], &[], SessionSet::none(), false, false, Tri::No),
        _ => return None,
    };
    Some(Offered {
        orders,
        source: TRADING,
        as_of: AUDITED,
    })
}
