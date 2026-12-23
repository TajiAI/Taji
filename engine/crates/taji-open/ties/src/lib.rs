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
        "fmp",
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
        "fmp",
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
        "ibkr",
        "schwab",
        "tradovate",
        "databento",
        "massive",
        "unusual-whales",
        "fmp",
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
        "massive",
        "unusual-whales",
        "fmp",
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
        ("massive", 0),
        ("unusual-whales", 0),
        ("fmp", 3),  // Few calls a day on its free plan: after every venue's own data.
        ("ibkr", 1), // A point waits up to 5 s on its snapshot.
        ("schwab", 0),
        ("tradovate", 0),
        ("edgar", 0),
        ("fred", 0),
        ("yahoo", 4), // Unofficial: after every other.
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
        // Gated: a real-time plan (1) ahead of Robinhood's 3; an unknown
        // one (11) and a delayed one (21) behind it.
        ("tradestation", 1),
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
            &["alpaca", "massive", "ibkr", "fmp", "yahoo"],
        ),
        (
            DataProduct::CorporateActions,
            None,
            &["massive", "alpaca", "databento", "ibkr", "fmp", "yahoo"],
        ),
        (DataProduct::Ipos, None, &["massive", "fmp", "yahoo"]),
        (
            DataProduct::OptionFlow,
            None,
            &["massive", "databento", "unusual-whales"],
        ),
        // Orders each `economic` role's holders (the calendar's, the values');
        // a holder this row does not name comes after, by id. FMP's calendar
        // states estimates, Yahoo's none.
        (DataProduct::Economic, None, &["fmp", "yahoo", "fred"]),
        // EDGAR's rows are the filing; FMP's a copy of it.
        (DataProduct::InsiderTrades, None, &["edgar", "fmp"]),
        (DataProduct::ExecutiveComp, None, &["edgar", "fmp"]),
        (
            DataProduct::PoliticalTrades,
            None,
            &["robinhood-agentic", "fmp"],
        ),
        // FMP states more periods and lines than Yahoo.
        (DataProduct::Estimates, None, &["fmp", "yahoo"]),
        // Yahoo states each action's instant and the target before it.
        (DataProduct::Ratings, None, &["yahoo", "fmp"]),
        (DataProduct::Transcripts, None, &["fmp"]),
        // SSGA files its own funds and dates them.
        (DataProduct::Constituents, None, &["ssga", "fmp"]),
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
                "robinhood-agentic",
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
            &["edgar", "massive", "fmp", "robinhood-agentic", "yahoo"],
        ),
        // EDGAR states each filing's period, URL and items, which Robinhood's index lacks.
        (DataProduct::Filings, None, &["edgar", "robinhood-agentic"]),
        (
            DataProduct::FilingSections,
            None,
            &["edgar", "robinhood-agentic"],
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
            ],
        ),
        (
            DataProduct::Instrument,
            Some(InstrumentClass::Crypto),
            &[
                "robinhood-agentic",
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
    now_last: &["fmp"],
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
                    "fmp",
                    "yahoo",
                ],
            ),
            (
                Equity,
                "profile",
                &["robinhood-agentic", "massive", "ibkr", "fmp", "yahoo"],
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
                    "fmp",
                    "yahoo",
                ],
            ),
            (
                Equity,
                "stats",
                &[
                    "robinhood-agentic",
                    "schwab",
                    "massive",
                    "tradestation",
                    "fmp",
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
                    "ibkr",
                    "massive",
                    "tradestation",
                    "yahoo",
                ],
            ),
            (Crypto, "profile", &["robinhood-agentic", "yahoo"]),
            (
                Crypto,
                "contract",
                &[
                    "alpaca",
                    "ibkr",
                    "massive",
                    "robinhood-agentic",
                    "tradestation",
                    "yahoo",
                ],
            ),
            (Crypto, "stats", &["robinhood-agentic", "yahoo"]),
        ]
    },
    groups: &[
        (
            DataProduct::Earnings,
            "revenue_estimate",
            &["massive", "fmp", "yahoo"],
        ),
        (
            DataProduct::Earnings,
            "revenue_actual",
            &["massive", "edgar", "fmp", "yahoo"],
        ),
        (
            DataProduct::Fundamentals,
            "lines",
            &["edgar", "massive", "fmp", "yahoo", "robinhood-agentic"],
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
