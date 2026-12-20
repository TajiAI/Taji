use taji_plugin::vendor::Span;
use taji_plugin::vendor::brokerage::DataProduct::{Bars, Quotes};
use taji_plugin::vendor::brokerage::{
    InstrumentClass, OrderCoverage, OrderWord, SessionSet, TifWord, Tri,
};
use taji_plugin::vendor::offer::{Arrival, DataOffered, Fresh, Offer, Offered, VenueOffer};

/// What the data half offers, for `data/coverage`.
pub static OFFER: Offer = Offer {
    data: offered,
    reach: &[],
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

const RH_TOOLS: &str = "the vendor's tools/list";
const DOC: &str = "plugins/robinhood-agentic/README.md";
/// The data cells of the provider, audited against the vendor.
const DATA_AUDITED: &str = "2026-10-31";
const AUDITED: &str = "2026-12-17";

/// Each cell is what [`crate::source::READS`] serve of `class`: `realtime` its `Now` reads, a quote or the book
/// answered on request; the MCP and the Legend window offer nothing Taji does not read.
fn offered(class: InstrumentClass) -> Option<DataOffered> {
    let read = |span| {
        (crate::source::READS.iter())
            .filter(|(c, _, s)| *c == class && *s == span)
            .map(|(_, product, _)| *product)
            .collect()
    };
    // Equity daily bars, measured 2026-08-21; `instrument` (tradability) 2026-09-28; an index's and a currency pair's
    // `search` 2026-09-28; the BTC-USD pair's `instrument` 2026-09-28.
    let measured = match class {
        InstrumentClass::Equity | InstrumentClass::Index | InstrumentClass::Crypto => Some(DOC),
        _ => None,
    };
    Some(DataOffered {
        note: None,
        history: read(Span::History),
        live: read(Span::Live),
        realtime: read(Span::Now),
        // `get_equity_historicals` `bounds: extended | 24_5`; the fundamentals
        // tool picked by `kind`; a scan by id.
        // An option's 24h bars are `get_option_historicals` `bounds: 24_5` (an
        // SPXW 6800C `30minute` answered post and overnight bars, 2026-11-19);
        // the tool has no extended word.
        more: match class {
            InstrumentClass::Equity => &[
                "bars session=extended",
                "bars session=24h",
                "fundamentals kind",
                "screener scan",
            ],
            InstrumentClass::Option => &["bars session=24h"],
            _ => &[],
        },
        source: RH_TOOLS,
        as_of: DATA_AUDITED,
        measured,
        quotes: None,
        // `rh-mcp-rate-probe minute`, NVDA 2026-09-24: each polled minute final
        // within 3 s of its end (`plugins/robinhood-agentic/README.md`).
        live_1m: (class == InstrumentClass::Equity).then_some(true),
    })
}

/// A quote is asked every 1.5 s, the poll rotating 20 a call over at most 60 held a class (the plugin's `mcp::poll`);
/// 1m bars are polled twice a second, the vendor's own cap per call (`plugins/robinhood-agentic/README.md` § As a hub
/// history provider). The poll asks
/// `bounds: extended`, whose minutes run 04:00 ET into the post-market, and an equity's minutes
/// `24_5` overnight (`plugins/robinhood-agentic/README.md` § As a hub history provider;
/// the plugin's `mcp::poll::live_bounds`); an equity's quotes and book over the 24/5 day
/// (`plugins/robinhood-agentic/README.md`, `get_equity_quotes`). An option's minute and quote and an index's value
/// are asked once a second, in the regular session alone.
const FRESH: Fresh = Fresh {
    how: Arrival::Poll,
    every_s: Some(1.5),
    at_once: &[
        (Bars, crate::mcp::MAX_SYMBOLS_PER_CALL),
        (Quotes, crate::mcp::MAX_QUOTE_HOLDS),
    ],
    hours: &[
        (
            InstrumentClass::Equity,
            "quotes, books and 1m bars Sun 20:00–Fri 20:00 ET",
        ),
        (InstrumentClass::Option, "09:30–16:00 ET"),
        (InstrumentClass::Index, "09:30–16:00 ET"),
    ],
    plan_only: false,
    delayed_why: None,
};

/// Per `plugins/robinhood-agentic/README.md` § Trades; no futures, and the `tools/list` names no forex.
fn trades(class: InstrumentClass) -> Option<bool> {
    use InstrumentClass::{Crypto, Equity, Forex, Future, Option as Opt};
    match class {
        Equity | Opt | Crypto => Some(true),
        Future | Forex => Some(false),
        _ => None,
    }
}

/// Per `plugins/robinhood-agentic/README.md` § Trades: `place_option_order` takes 1 to 4 legs.
fn multi_leg(class: InstrumentClass) -> Option<bool> {
    (class == InstrumentClass::Option).then_some(true)
}

/// Equities only: no option or crypto order shape is measured.
fn measured(class: InstrumentClass) -> Option<&'static str> {
    (class == InstrumentClass::Equity).then_some(DOC)
}

fn orders(class: InstrumentClass) -> Option<Offered> {
    use OrderWord::{Limit, Market, Stop, StopLimit};
    use TifWord::{Day, Gtc};
    let coverage =
        |sessions: SessionSet, notional: bool, fractional: bool, short: Tri| OrderCoverage {
            kinds: vec![Market, Limit, Stop, StopLimit],
            tifs: vec![Day, Gtc],
            sessions,
            notional,
            fractional,
            short,
            constraints: Vec::new(),
        };
    let none = || OrderCoverage {
        kinds: Vec::new(),
        tifs: Vec::new(),
        sessions: SessionSet::none(),
        notional: false,
        fractional: false,
        short: Tri::No,
        constraints: Vec::new(),
    };
    let orders = match class {
        // `place_equity_order`: gfd/gtc, regular/extended/all-day hours,
        // `dollar_amount` and fractional quantity, buy or sell only; and
        // `place_advanced_order`'s OCO over held shares.
        InstrumentClass::Equity => {
            let mut equity = coverage(SessionSet::all(), true, true, Tri::No);
            equity.kinds.push(OrderWord::Oco);
            equity
        }
        // `place_option_order`: whole contracts; regular hours, or CURB-overnight
        // (`regular_curb_overnight_hours`) on index chains with
        // `extended_hours_state: enabled`, limit only, never the extended
        // session; a sell leg's `position_effect: open` writes a contract
        // (Level 2 covered calls and cash-secured puts).
        InstrumentClass::Option => coverage(
            SessionSet {
                extended: false,
                ..SessionSet::all()
            },
            false,
            false,
            Tri::Yes,
        ),
        // `place_crypto_order`: `stop_loss` is the stop; stops also take gfw/gfm,
        // which Taji does not map, and gtc on a limit or stop lasts 90 days;
        // `side` is buy or sell with no margin or position word, so no short.
        InstrumentClass::Crypto => coverage(SessionSet::none(), true, true, Tri::No),
        // No tool in `tools/list` names a future or a currency pair.
        InstrumentClass::Future | InstrumentClass::Forex => none(),
        _ => return None,
    };
    Some(Offered {
        orders,
        source: RH_TOOLS,
        as_of: AUDITED,
    })
}

#[cfg(test)]
mod tests {
    use taji_plugin::vendor::brokerage::InstrumentClass;

    /// The offer says what the broker does: options of 1 to 4 legs, and no
    /// option order in the extended session (`place_option_order`).
    #[test]
    fn the_option_offer_is_the_brokers() {
        let caps = crate::mcp::broker::robinhood_agentic_capabilities();
        let option = caps.get(InstrumentClass::Option);
        assert_eq!(
            super::multi_leg(InstrumentClass::Option),
            Some(option.multi_leg)
        );
        let offered = super::orders(InstrumentClass::Option).expect("options are offered");
        assert_eq!(offered.orders.sessions, option.orders.sessions);
    }

    /// Each cell states what `READS` serve of its class: history, live, and realtime its `Now` reads.
    #[test]
    fn each_cell_is_what_reads_serve() {
        use std::collections::BTreeSet;
        use taji_plugin::vendor::Span;
        for class in InstrumentClass::ALL {
            let read = |span| -> BTreeSet<_> {
                (crate::source::READS.iter())
                    .filter(|(c, _, s)| *c == class && *s == span)
                    .map(|(_, product, _)| *product)
                    .collect()
            };
            let cells = super::offered(class).expect("every class");
            let cell = |products: Vec<_>| products.into_iter().collect::<BTreeSet<_>>();
            assert_eq!(
                (cell(cells.history), cell(cells.live), cell(cells.realtime)),
                (read(Span::History), read(Span::Live), read(Span::Now)),
                "{class:?}"
            );
        }
    }

    /// `mcp::history` serves an option's bars in the regular session and the 24h
    /// one (`bounds` `24_5`), never the extended, which the tool has no word for.
    #[test]
    fn an_options_bars_are_offered_in_the_24h_session_and_not_the_extended() {
        let option = super::offered(InstrumentClass::Option).expect("options are offered");
        assert_eq!(option.more, ["bars session=24h"]);
    }
}
