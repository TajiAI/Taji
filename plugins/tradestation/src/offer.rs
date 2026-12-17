use taji_plugin::vendor::brokerage::DataProduct::{
    Bars, Chains, Depth, Details, Instrument, Quotes, Search, Statistics, Trades,
};
use taji_plugin::vendor::brokerage::OrderWord::{
    Bracket, Limit, Loc, Loo, Market, Moc, Moo, Oco, Oto, Stop, StopLimit, TrailingStop,
};
use taji_plugin::vendor::brokerage::TifWord::{Day, Fok, Gtc, Gtd, Ioc};
use taji_plugin::vendor::brokerage::{
    ConstraintWord, InstrumentClass, OrderCoverage, OrderWord, SessionSet, TifWord, Tri,
};
use taji_plugin::vendor::offer::{Arrival, DataOffered, Fresh, Offer, Offered, Reach, VenueOffer};

/// What the data half offers, for `data/coverage`.
pub static OFFER: Offer = Offer {
    data,
    reach: REACH,
    fresh: Some(&FRESH),
    unclassed: &[],
    classless: &[],
};

/// What the venue half offers.
pub static VENUE_OFFER: VenueOffer = VenueOffer {
    trades,
    multi_leg,
    orders,
    measured,
};

const TS_OPENAPI: &str = "api.tradestation.com/docs/specification/ (v3 OpenAPI)";
/// The data cells of the provider, audited against the vendor.
const DATA_AUDITED: &str = "2026-10-31";

/// The order cells, audited against the vendor.
const ORDERS_AUDITED: &str = "2026-09-22";

const DOC: &str = "plugins/tradestation/README.md";

fn data(class: InstrumentClass) -> Option<DataOffered> {
    let (history, live, measured, quotes, live_1m) = match class {
        // `quotes/{symbols}` answers now alone, so no class has quote history.
        // barcharts, v2 symbol search, v3 symbol details; stream/barcharts, stream/quotes,
        // stream/marketdepth, v2 tickbars, all symbol-generic (the audit of
        // 2026-09-28). The point quote answered AAPL,
        // `$SPX.X`, NQZ26 and an SPY contract on SIM 2026-09-23, and the bar
        // stream closed an AAPL and a `$SPX.X` minute (`tradestation.md`).
        InstrumentClass::Equity => (
            vec![Bars, Search, Instrument, Statistics],
            vec![Bars, Quotes, Depth, Trades],
            Some(DOC),
            Some(true),
            Some(true),
        ),
        // The v2 search's `C=IDX`; the v3 symbol details. `statistics` is the
        // point quote's figures (`an_index_quote_is_the_vendors_object`).
        InstrumentClass::Index => (
            vec![Bars, Search, Instrument, Statistics],
            vec![Bars, Quotes],
            Some(DOC),
            Some(true),
            Some(true),
        ),
        // A dated future's bar stream is the 2026-08-06 `NQU26` capture;
        // quotes, stream/quotes, stream/marketdepth and tickbars take a future
        // too, and the v3 symbol details its tick and point value.
        InstrumentClass::Future => (
            vec![Bars, Instrument, Statistics],
            vec![Bars, Quotes, Depth, Trades],
            Some(DOC),
            Some(true),
            Some(true),
        ),
        // barcharts on an OCC contract (SIM 2026-09-23), expirations/strikes;
        // stream/barcharts, stream/options/chains, quotes, stream/marketdepth
        // and the v3 symbol details.
        InstrumentClass::Option => (
            vec![Bars, Chains, Instrument],
            vec![Bars, Chains, Quotes, Depth],
            Some(DOC),
            Some(true),
            None,
        ),
        // cryptopairs symbolnames and a BTCUSD point quote, read on SIM
        // 2026-09-24; BTCUSD barcharts 1m and daily and stream/barcharts 1m
        // on SIM 2026-09-30. `symbols/BTCUSD` answers AssetType FOREX on GDAX
        // (SIM and live, 2026-10-31), so the v3 symbol details serve it.
        InstrumentClass::Crypto => (
            vec![Bars, Search, Instrument, Details],
            vec![Bars, Quotes],
            Some(DOC),
            Some(true),
            Some(true),
        ),
        // `quotes/NQZ26 C30750` and the v2 search `C=FO&R=NQZ26`, the chain,
        // on SIM 2026-09-24; the v3 option endpoints refuse the class, and
        // stream/quotes takes the contract as the point quote does.
        // barcharts 1m, 5m, 30m and daily on `ESZ26 C7600`, 2026-10-31, where
        // `symbols/ESZ26 C7600` answers AssetType FUTUREOPTION and
        // `quotes/ESZ26 C7600` answers (SIM and live); its symbol details state
        // no expiry or strike (2026-11-01). stream/barcharts on `ESZ26 P7700`
        // (SIM 2026-11-02, Globex open) sent `Open` updates, then `Closed` at
        // the minute's turn.
        InstrumentClass::FutureOption => (
            vec![Bars, Chains, Search, Instrument, Details],
            vec![Bars, Quotes],
            Some(DOC),
            Some(true),
            Some(true),
        ),
        // barcharts 1m, 5m, 30m and daily on `EURUSD`, 2026-10-31, where
        // `symbols/EURUSD` answers AssetType FOREX and `quotes/EURUSD` answers
        // a real Bid and Ask (SIM and live); `stream/quotes` is symbol-generic;
        // no bar stream is measured.
        InstrumentClass::Forex => (
            vec![Bars, Search, Instrument, Details],
            vec![Quotes],
            Some(DOC),
            Some(true),
            None,
        ),
    };
    Some(DataOffered {
        note: None,
        history,
        live,
        realtime: if class == InstrumentClass::Forex {
            vec![Quotes]
        } else {
            Vec::new()
        },
        // barcharts `sessiontemplate` `USEQ24Hour`, which carries no overnight
        // bars (plugins/tradestation/README.md, 2026-09-28), an option's
        // `USOptPreAndPost` (2026-12-02); stream/options/chains' `expiration`.
        more: match class {
            InstrumentClass::Equity => &["bars session=extended"],
            InstrumentClass::Option => &["bars session=extended", "chains live expiry"],
            _ => &[],
        },
        source: TS_OPENAPI,
        as_of: DATA_AUDITED,
        measured,
        quotes,
        live_1m,
    })
}

/// Expirations and strikes are the listed ones now (`tradestation.md` § Symbology).
const REACH: &[Reach] = &[(InstrumentClass::Option, Chains, None, "today")];

/// No symbol cap is measured. A future's session opens 18:00 ET and closes
/// 17:00 ET (`tradestation.md` § OHLCV); the other classes' stream hours are
/// unmeasured.
const FRESH: Fresh = Fresh {
    how: Arrival::Stream,
    every_s: None,
    at_once: &[],
    hours: &[(InstrumentClass::Future, "18:00–17:00 ET")],
    plan_only: false,
    delayed_why: None,
};

/// Per `tradestation.md ## Trades`; `AssetType` FOREX (`TS_OPENAPI`).
fn trades(class: InstrumentClass) -> Option<bool> {
    use InstrumentClass::{Crypto, Equity, Forex, Future, FutureOption, Option as Opt};
    match class {
        Equity | Opt | Future | FutureOption | Forex => Some(true),
        Crypto => Some(false),
        InstrumentClass::Index => None,
    }
}

/// Per `tradestation.md ## Trades`.
fn multi_leg(class: InstrumentClass) -> Option<bool> {
    (class == InstrumentClass::Option).then_some(true)
}

fn measured(class: InstrumentClass) -> Option<&'static str> {
    matches!(
        class,
        InstrumentClass::Equity
            | InstrumentClass::Option
            | InstrumentClass::Future
            | InstrumentClass::FutureOption
            | InstrumentClass::Crypto
    )
    .then_some(DOC)
}

fn orders(class: InstrumentClass) -> Option<Offered> {
    let orders =
        |kinds: &[OrderWord], tifs: &[TifWord], sessions: SessionSet, short: Tri| OrderCoverage {
            kinds: kinds.to_vec(),
            tifs: tifs.to_vec(),
            sessions,
            notional: false,
            fractional: false,
            short,
            constraints: Vec::new(),
        };
    let orders = match class {
        // `OrderRequestDefinition` OrderType and Duration (OPG/CLO make the
        // auction words), `AdvancedOptions.TrailingStop`, `ordergroups`
        // BRK/OCO, `OSOs`, DYP/GCP extended, SELLSHORT.
        InstrumentClass::Equity => orders(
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
            &[Day, Gtc, Gtd, Ioc, Fok],
            SessionSet {
                extended: true,
                ..SessionSet::regular_only()
            },
            Tri::Yes,
        ),
        // `OrderRequestDefinition` takes `AssetType` EQ, FU or OP with one
        // `Duration` list, whose per-class restrictions it does not list;
        // `AdvancedOptions.TrailingStop` names no class; `ordergroups` BRK/OCO
        // and `OSOs` are "valid for all account types". `TradeAction`:
        // SELLTOOPEN opens an option short, SELL a future's.
        InstrumentClass::Option | InstrumentClass::Future => orders(
            &[
                Market,
                Limit,
                Stop,
                StopLimit,
                TrailingStop,
                Bracket,
                Oto,
                Oco,
            ],
            &[Day, Gtc, Gtd, Ioc, Fok],
            SessionSet::none(),
            Tri::Yes,
        ),
        // `GET /v3/marketdata/symbollists/cryptopairs/symbolnames`: "while data
        // can be obtained for these symbols, they cannot be traded".
        InstrumentClass::Crypto => orders(&[], &[], SessionSet::none(), Tri::No),
        _ => return None,
    };
    // `OrderRequestDefinition.Route` and its `AdvancedOptions`, which
    // equities and futures share: `AllOrNone` ("Valid for Equities and
    // Options"), `MarketActivationRules` (trigger keys `STT`, `STTN`, `SBA`,
    // `SAB`, `DTT`, `DTTN`, `DBA`, `DAB`, `TTT`, `TTTN`, `TBA`, `TAB`),
    // `TimeActivationRules`, `PegValue`, `ShowOnlyQuantity`, `NonDisplay`,
    // `AddLiquidity`, `BookOnly`, `DiscretionaryPrice`; a future lists no
    // route.
    let constraints = match class {
        InstrumentClass::Equity => vec![
            ConstraintWord::AllOrNone,
            ConstraintWord::Activate,
            ConstraintWord::ActivateAt,
            ConstraintWord::Trigger,
            ConstraintWord::Route,
            ConstraintWord::Peg,
            ConstraintWord::ShowOnly,
            ConstraintWord::NonDisplay,
            ConstraintWord::AddLiquidity,
            ConstraintWord::BookOnly,
            ConstraintWord::DiscretionaryPrice,
        ],
        InstrumentClass::Future => vec![
            ConstraintWord::Activate,
            ConstraintWord::ActivateAt,
            ConstraintWord::ShowOnly,
        ],
        _ => Vec::new(),
    };
    Some(Offered {
        orders: OrderCoverage {
            constraints,
            ..orders
        },
        source: TS_OPENAPI,
        as_of: ORDERS_AUDITED,
    })
}
