use taji_plugin::vendor::brokerage::DataProduct::{
    Bars, Chains, Depth, Instrument, Quotes, Screener, Search,
};
use taji_plugin::vendor::brokerage::OrderWord::{
    Bracket, Limit, Loc, Market, Moc, Oco, Oto, Stop, StopLimit, TrailingStop, TrailingStopLimit,
};
use taji_plugin::vendor::brokerage::TifWord::{
    Day, EndOfMonth, EndOfWeek, Fok, Gtc, Gtd, Ioc, NextEndOfMonth,
};
use taji_plugin::vendor::brokerage::{
    ConstraintWord, InstrumentClass, OrderCoverage, SessionSet, Tri,
};
use taji_plugin::vendor::offer::{DataOffered, Offer, Offered, VenueOffer};

/// What the data half offers, for `data/coverage`; its live path is not measured.
pub static OFFER: Offer = Offer {
    data,
    reach: &[],
    fresh: None,
    unclassed: &[],
    classless: &[],
};

/// What the venue half offers; it declares no measured orders.
pub static VENUE_OFFER: VenueOffer = VenueOffer {
    trades,
    multi_leg,
    orders,
    measured: |_| None,
};

/// The data cells of the provider, audited against the vendor.
const DATA_AUDITED: &str = "2026-10-31";

const DOC: &str = "plugins/schwab/README.md";
/// The day an index, future and option `pricehistory` and the index's
/// `LEVELONE_EQUITIES` and `CHART_EQUITY` were last measured.
const MEASURED: &str = "2026-11-02";

/// Schwab's own spec is behind the developer portal's login; the vendor doc's
/// M lines (2026-10-20, 2026-10-29, 2026-11-02) are keyed reads of the paths
/// and `/quotes` entries it names, not of every cell here.
const SOURCE: &str = "github.com/alexgolec/schwab-py schwab/client/base.py, schwab/streaming.py, schwab/orders/common.py";
/// The order cells' sources: the PORTAL's examples and schwab-py's builders.
const ORDERS_SOURCE: &str = "developer.schwab.com order examples and request schema; github.com/alexgolec/schwab-py schwab/orders/; github.com/tom-hirt/schwaby schwaby/orders/";
const ORDERS_AUDITED: &str = "2026-10-01";

fn data(class: InstrumentClass) -> Option<DataOffered> {
    let (history, live, realtime, more): (_, _, _, &[&str]) = match class {
        // `pricehistory` (`needExtendedHoursData`), `/movers`, `/instruments`
        // (its projections and `/{cusip}`), `/markets`, `/quotes`;
        // `CHART_EQUITY`, `LEVELONE_EQUITIES`, `NYSE_BOOK`/`NASDAQ_BOOK`.
        // The `fundamental` projection fits no `fundamentals` kind
        // (`plugins/schwab/README.md` § Data).
        InstrumentClass::Equity => (
            vec![Bars, Screener, Search, Instrument],
            vec![Bars, Quotes, Depth],
            vec![Quotes],
            &["bars session=extended"],
        ),
        // `/chains`, `/expirationchain`, `/quotes`; `LEVELONE_OPTIONS`,
        // `OPTIONS_BOOK`.
        // `pricehistory` on a padded OCC contract answers while it is listed
        // (an expired one is empty), measured 2026-11-02.
        InstrumentClass::Option => (vec![Chains, Bars], vec![Quotes, Depth], vec![Quotes], &[]),
        // `pricehistory` on `/ESZ26` and `/ES` (measured 2026-11-02),
        // `CHART_FUTURES`, `LEVELONE_FUTURES`, `/quotes`.
        InstrumentClass::Future => (vec![Bars], vec![Bars, Quotes], vec![Quotes], &[]),
        InstrumentClass::FutureOption => (vec![], vec![Quotes], vec![Quotes], &[]),
        // `pricehistory` on `$SPX` and `LEVELONE_EQUITIES` on `$SPX`, a first
        // frame (both measured 2026-11-02); `/quotes` on `$SPX`
        // (2026-10-29, `realtime=true`). `CHART_EQUITY` on `$SPX` took `SUBS`
        // and sent no row in three closing minutes (2026-11-02): absent, and
        // `live_1m` false.
        InstrumentClass::Index => (vec![Bars], vec![Quotes], vec![Quotes], &[]),
        InstrumentClass::Forex => (vec![], vec![], vec![], &[]),
        // The Trader API lists no crypto asset type.
        InstrumentClass::Crypto => (vec![], vec![], vec![], &[]),
    };
    let measured = matches!(
        class,
        InstrumentClass::Index | InstrumentClass::Future | InstrumentClass::Option
    );
    Some(DataOffered {
        note: None,
        history,
        live,
        realtime,
        more,
        source: SOURCE,
        as_of: if measured { MEASURED } else { DATA_AUDITED },
        measured: measured.then_some(DOC),
        quotes: (class == InstrumentClass::Index).then_some(true),
        live_1m: (class == InstrumentClass::Index).then_some(false),
    })
}

/// "Order entry will only be available for the assetType 'EQUITY' and
/// 'OPTION'" (the PORTAL), so every other class trades nothing. Every member
/// of the order enums and request fields, mapped or deferred:
/// `taji_schwab::orders` (`MAPPED`, `FIELDS`). An equity takes DAY,
/// GOOD_TILL_CANCEL and FILL_OR_KILL alone (schwaby's `Duration` note); a
/// `gtd` is GOOD_TILL_CANCEL with its `cancelTime`; `Session` NORMAL, SEAMLESS,
/// AM and PM; `quantityType` DOLLARS is `notional`.
fn orders(class: InstrumentClass) -> Option<Offered> {
    let words = [
        ConstraintWord::AllOrNone,
        ConstraintWord::DoNotReduce,
        ConstraintWord::Trigger,
        ConstraintWord::Route,
        ConstraintWord::ActivateAt,
        ConstraintWord::TaxLot,
        ConstraintWord::ActivationPrice,
        ConstraintWord::StopLink,
        ConstraintWord::LimitLink,
        ConstraintWord::AllShares,
    ];
    let orders = match class {
        InstrumentClass::Equity => OrderCoverage {
            kinds: vec![
                Market,
                Limit,
                Stop,
                StopLimit,
                TrailingStop,
                TrailingStopLimit,
                Moc,
                Loc,
                Bracket,
                Oto,
                Oco,
            ],
            tifs: vec![Day, Gtc, Gtd, Fok],
            sessions: SessionSet {
                extended: true,
                pre: true,
                post: true,
                ..SessionSet::regular_only()
            },
            notional: true,
            short: Tri::Yes,
            constraints: words.to_vec(),
            ..OrderCoverage::default()
        },
        InstrumentClass::Option => OrderCoverage {
            kinds: vec![
                Market,
                Limit,
                Stop,
                StopLimit,
                TrailingStop,
                Bracket,
                Oto,
                Oco,
            ],
            tifs: vec![
                Day,
                Gtc,
                Gtd,
                Fok,
                Ioc,
                EndOfWeek,
                EndOfMonth,
                NextEndOfMonth,
            ],
            sessions: SessionSet::regular_only(),
            short: Tri::Yes,
            constraints: words
                .into_iter()
                .filter(|word| *word != ConstraintWord::LimitLink)
                .collect(),
            ..OrderCoverage::default()
        },
        InstrumentClass::Future | InstrumentClass::FutureOption | InstrumentClass::Crypto => {
            OrderCoverage::default()
        }
        // The same sentence: order entry is EQUITY and OPTION alone. An index
        // routes no order, so it has no cell.
        InstrumentClass::Forex => OrderCoverage::default(),
        InstrumentClass::Index => return None,
    };
    Some(Offered {
        orders,
        source: ORDERS_SOURCE,
        as_of: ORDERS_AUDITED,
    })
}

/// `ComplexOrderStrategyType` (VERTICAL, IRON_CONDOR, …).
fn multi_leg(class: InstrumentClass) -> Option<bool> {
    (class == InstrumentClass::Option).then_some(true)
}

/// Per `plugins/schwab/README.md` § Orders: order entry is equities and options alone.
fn trades(class: InstrumentClass) -> Option<bool> {
    match class {
        InstrumentClass::Equity | InstrumentClass::Option => Some(true),
        InstrumentClass::Future | InstrumentClass::FutureOption | InstrumentClass::Crypto => {
            Some(false)
        }
        _ => None,
    }
}
