//! Taji's [`Ties`], the one item that writes an order among its vendors,
//! and its [`NO_ADAPTER`] rows, each vendor it audits and has no adapter for.
//! `taji_open::kernel` hands the ties to the kernel (`taji::Kernel::ties`).

#![forbid(unsafe_code)]

use taji_brokerage::data_request::Ties;
use taji_brokerage::{DataProduct, InstrumentClass};
use taji_plugin::vendor::offer::NoAdapter;

pub static NO_ADAPTER: &[NoAdapter] = &[];

pub static BUILD: Ties = Ties {
    seat: &[
        "massive",
        "unusual-whales",
        "ibkr",
        "alpaca",
        "fred",
        "databento",
        "tradestation",
        "tradovate",
        "edgar",
        "yahoo",
        "cboe-daily",
        "ssga",
        "coinbase",
        "kraken",
        "bitstamp",
        "robinhood-web",
        "schwab",
        "robinhood-agentic",
    ],
    listed: &[
        "alpaca",
        "tradestation",
        "robinhood-agentic",
        "ibkr",
        "schwab",
        "tradovate",
        "databento",
        "massive",
        "unusual-whales",
        "robinhood-web",
        "fred",
        "edgar",
        "cboe-daily",
        "ssga",
        "coinbase",
        "kraken",
        "bitstamp",
        "yahoo",
    ],
    board: &[
        "alpaca",
        "tradestation",
        "robinhood-agentic",
        "robinhood-web",
        "ibkr",
        "schwab",
        "tradovate",
        "databento",
        "massive",
        "unusual-whales",
        "edgar",
        "fred",
        "cboe-daily",
        "ssga",
        "coinbase",
        "kraken",
        "bitstamp",
        "yahoo",
    ],
    table: &[
        "alpaca",
        "tradestation",
        "databento",
        "robinhood-agentic",
        "robinhood-web",
        "massive",
        "unusual-whales",
        "ibkr",
        "schwab",
        "tradovate",
        "edgar",
        "fred",
        "yahoo",
        "cboe-daily",
        "ssga",
        "coinbase",
        "kraken",
        "bitstamp",
    ],
    place: &[
        ("alpaca", 2), // After TradeStation and every other equal.
        ("tradestation", 0),
        ("databento", 0),
        ("robinhood-agentic", 0),
        ("robinhood-web", 1), // Below Robinhood agentic.
        ("massive", 0),
        ("unusual-whales", 0),
        ("ibkr", 1), // A point waits up to 5 s on its snapshot.
        ("schwab", 0),
        ("tradovate", 0),
        ("edgar", 0),
        ("fred", 0),
        ("yahoo", 3), // Unofficial: after every other.
        ("cboe-daily", 0),
        ("ssga", 0),
        ("coinbase", 0),
        ("kraken", 0),
        ("bitstamp", 0),
    ],
    // A delayed or unknown plan ranks a provider later (`grants::rank`).
    // Tradovate streams no bars: the md socket needs a CME sub-vendor agreement.
    stream: &[
        ("databento", 0),
        ("massive", 0),
        ("unusual-whales", 1), // After Databento and Massive, as `OptionFlow`'s reference row.
        // Gated: a real-time plan (1) ahead of Robinhood Web's 2; an unknown
        // one (11) and a delayed one (21) behind it.
        ("tradestation", 1),
        ("robinhood-web", 2), // A 250 ms push ahead of a 2/s poll.
        ("robinhood-agentic", 3),
        ("ibkr", 4), // Behind Robinhood's proven poll.
        ("alpaca", 5),
        ("schwab", 5), // Real-time or delayed as the account is entitled, unmeasured.
        ("coinbase", 5),
        ("kraken", 5),
        ("bitstamp", 5),
        ("yahoo", 30), // Unofficial: `rank` adds 10 a plan step, at most 20.
    ],
    // A crypto `instrument` lists every provider that states one:
    // TradeStation, which cannot trade crypto, states its facts last, so a
    // ticket sees a venue's first. A future option's `instrument` is IBKR's
    // before TradeStation's, which states no expiry or strike.
    reference: &[
        (
            DataProduct::News,
            None,
            &["alpaca", "massive", "ibkr", "robinhood-web", "yahoo"],
        ),
        (
            DataProduct::CorporateActions,
            None,
            &["massive", "alpaca", "databento", "ibkr", "yahoo"],
        ),
        (DataProduct::Ipos, None, &["massive", "yahoo"]),
        (
            DataProduct::OptionFlow,
            None,
            &["massive", "databento", "unusual-whales"],
        ),
        // Orders each `economic` role's holders (the calendar's, the values');
        // a holder this row does not name comes after, by id.
        (DataProduct::Economic, None, &["yahoo", "fred"]),
        (
            DataProduct::Statistics,
            None,
            &[
                "databento",
                "alpaca",
                "ibkr",
                "massive",
                "unusual-whales",
                "tradestation",
                "robinhood-web",
                "yahoo",
            ],
        ),
        (
            DataProduct::Imbalance,
            None,
            &["databento", "massive", "ibkr"],
        ),
        (
            DataProduct::Fundamentals,
            None,
            &[
                "edgar",
                "massive",
                "robinhood-agentic",
                "robinhood-web",
                "yahoo",
            ],
        ),
        (
            DataProduct::Status,
            None,
            &["databento", "alpaca", "massive", "ibkr", "tradestation"],
        ),
        (
            DataProduct::Depth,
            None,
            &[
                "databento",
                "ibkr",
                "schwab",
                "tradestation",
                "tradovate",
                "alpaca",
                "robinhood-agentic",
                "robinhood-web",
            ],
        ),
        (
            DataProduct::Instrument,
            Some(InstrumentClass::Crypto),
            &[
                "robinhood-agentic",
                "robinhood-web",
                "massive",
                "ibkr",
                "alpaca",
                "tradestation",
            ],
        ),
        (
            DataProduct::Instrument,
            Some(InstrumentClass::FutureOption),
            &["ibkr", "tradestation"],
        ),
    ],
    // Yahoo is unofficial.
    last: &["yahoo"],
    // On a plan it opens first.
    live_first: &["databento"],
    // The ranking for symbol details: Yahoo last among vendors in every
    // group it states.
    details: {
        use InstrumentClass::{Crypto, Equity, Future, FutureOption, Index, Option};
        &[
            (
                Equity,
                "identity",
                &[
                    "tradestation",
                    "alpaca",
                    "schwab",
                    "ibkr",
                    "massive",
                    "robinhood-agentic",
                    "robinhood-web",
                    "yahoo",
                ],
            ),
            (
                Equity,
                "profile",
                &[
                    "robinhood-agentic",
                    "robinhood-web",
                    "massive",
                    "ibkr",
                    "yahoo",
                ],
            ),
            (
                Equity,
                "contract",
                &[
                    "tradestation",
                    "ibkr",
                    "alpaca",
                    "schwab",
                    "massive",
                    "robinhood-agentic",
                    "robinhood-web",
                    "yahoo",
                ],
            ),
            (
                Equity,
                "stats",
                &[
                    "robinhood-agentic",
                    "robinhood-web",
                    "schwab",
                    "massive",
                    "tradestation",
                    "yahoo",
                ],
            ),
            (
                Index,
                "identity",
                &["tradestation", "ibkr", "massive", "yahoo"],
            ),
            (
                Index,
                "contract",
                &["tradestation", "ibkr", "massive", "yahoo"],
            ),
            (Index, "stats", &["tradestation", "yahoo"]),
            (
                Future,
                "identity",
                &["tradestation", "tradovate", "ibkr", "massive", "yahoo"],
            ),
            (
                Future,
                "contract",
                &["tradestation", "tradovate", "ibkr", "massive", "yahoo"],
            ),
            (Future, "stats", &["tradestation", "yahoo"]),
            (Option, "identity", &["tradestation", "ibkr", "massive"]),
            (Option, "contract", &["tradestation", "ibkr", "massive"]),
            (FutureOption, "identity", &["ibkr", "tradestation"]),
            (FutureOption, "contract", &["ibkr", "tradestation"]),
            (
                Crypto,
                "identity",
                &[
                    "alpaca",
                    "robinhood-agentic",
                    "robinhood-web",
                    "ibkr",
                    "massive",
                    "tradestation",
                    "yahoo",
                ],
            ),
            (Crypto, "profile", &["yahoo"]),
            (
                Crypto,
                "contract",
                &[
                    "alpaca",
                    "ibkr",
                    "massive",
                    "robinhood-agentic",
                    "robinhood-web",
                    "tradestation",
                    "yahoo",
                ],
            ),
            (Crypto, "stats", &["yahoo"]),
        ]
    },
    groups: &[
        (
            DataProduct::Earnings,
            "revenue_estimate",
            &["massive", "yahoo"],
        ),
        (
            DataProduct::Earnings,
            "revenue_actual",
            &["massive", "edgar", "yahoo"],
        ),
        (
            DataProduct::Fundamentals,
            "lines",
            &["edgar", "massive", "yahoo", "robinhood-agentic"],
        ),
    ],
    chains: &[
        "databento",
        "tradestation",
        "alpaca",
        "massive",
        "ibkr",
        "schwab",
        "robinhood-agentic",
        "tradovate",
    ],
};
