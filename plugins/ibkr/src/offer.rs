use taji_plugin::vendor::brokerage::DataProduct::{
    Bars, Chains, CorporateActions, Depth, Details, Earnings, Imbalance, Instrument, News, Quotes,
    Screener, Search, Statistics, Status, Trades,
};
use taji_plugin::vendor::brokerage::OrderWord::{
    Auction, Bracket, Limit, Lit, Loc, Loo, Market, Mit, Moc, Moo, Mtl, Oco, Oto, Stop, StopLimit,
    TrailingStop, TrailingStopLimit, Vol,
};
use taji_plugin::vendor::brokerage::TifWord::{Day, Dtc, Fok, Gtc, Gtd, Gtx, Ioc, Minutes};
use taji_plugin::vendor::brokerage::{
    ConstraintWord, InstrumentClass, OrderCoverage, SessionSet, Tri,
};
use taji_plugin::vendor::offer::{DataOffered, Offer, Offered, Unclassed, VenueOffer};

/// What the data half offers, for `data/coverage`; its live path is not measured.
pub static OFFER: Offer = Offer {
    data,
    reach: &[],
    fresh: None,
    unclassed: UNCLASSED,
    classless: &[],
};

/// What the venue half offers.
pub static VENUE_OFFER: VenueOffer = VenueOffer {
    trades,
    multi_leg,
    orders,
    measured,
};

/// The data cells of the provider, audited against the vendor.
const DATA_AUDITED: &str = "2026-10-31";

const SOURCE: &str = "interactivebrokers.github.io twsapi_macunix.1050.02.zip (ibapi, OrderSamples.py); ibkrcampus.com/docs/tws-api";
const DOC: &str = "plugins/ibkr/README.md";
/// When the adapter's calls were read off `SOURCE`.
const AUDITED: &str = "2026-09-29";

const CONTRACTS: &str = "twsapi_macunix.1050.02.zip ContractSamples.py";

/// The classes `InstrumentClass` has no word for.
const UNCLASSED: &[Unclassed] = &[
    // `ContractSamples.py` `CFD`.
    ("cfd", crate::ID, true, None, CONTRACTS, AUDITED),
];

/// Per class where the brief states one: tick-by-tick takes no option, L1
/// samples stocks, futures and indices at 250 ms and options at 100 ms. A
/// `reqMktData` snapshot answers any class's quote on request.
fn data(class: InstrumentClass) -> Option<DataOffered> {
    let (history, live) = match class {
        // `reqHistoricalData`, `reqHistoricalTicks`, scanner, news, WSH,
        // `reqMatchingSymbols`, `reqHistoricalSchedule`, `reqContractDetails`
        // with `reqMarketRule`, generic ticks 165/233/236/411 (statistics),
        // 456 (dividends) and 49 (halted); `reqRealTimeBars`, tick-by-tick,
        // `reqMktDepth`, ticks 225 (imbalance) and 49. Fundamentals left the
        // TWS API in 10.47.
        InstrumentClass::Equity => (
            vec![
                Bars,
                Trades,
                Quotes,
                Screener,
                News,
                Earnings,
                Search,
                Instrument,
                Statistics,
                CorporateActions,
                Status,
            ],
            vec![Bars, Trades, Quotes, Depth, Imbalance, Status],
        ),
        // Open interest off generic tick 588.
        InstrumentClass::Future => (
            vec![Bars, Trades, Quotes, Search, Instrument, Statistics],
            vec![Bars, Trades, Quotes, Depth],
        ),
        // `reqSecDefOptParams` with per-expiry `reqContractDetails`,
        // snapshots with ticks 13/83 and `calculateImpliedVolatility`/
        // `calculateOptionPrice`; `reqHistoricalTicks` and `reqRealTimeBars`
        // on OPT; no expired option has history.
        InstrumentClass::Option => (
            vec![Bars, Quotes, Trades, Chains, Search, Instrument],
            vec![Bars, Quotes, Chains],
        ),
        // Scanner on `IND.US` (`ScannerSubscriptionSamples`).
        InstrumentClass::Index => (vec![Bars, Search, Instrument, Screener], vec![Bars, Quotes]),
        // PAXOS: `reqMktData` and `reqMktDepth` serve crypto.
        InstrumentClass::Crypto => (
            vec![Bars, Trades, Quotes, Search, Instrument],
            vec![Bars, Trades, Quotes, Depth],
        ),
        // `reqSecDefOptParams` on the FUT with its `futFopExchange`; FOP
        // `reqHistoricalData` `keepUpToDate` and `reqRealTimeBars` take any
        // contract (`ContractSamples.py` `FOP`), 2026-10-31. The live chain
        // is a `reqMktData` per contract built off those rows.
        InstrumentClass::FutureOption => (
            vec![Bars, Quotes, Chains, Instrument],
            vec![Bars, Quotes, Chains],
        ),
        // MIDPOINT `reqHistoricalData` on IDEALPRO (TRADES lists no forex),
        // volume 0; built, unmeasured. `keepUpToDate` and `reqRealTimeBars` take
        // MIDPOINT (`what_to_show`), `reqMktData` a CASH contract,
        // `reqMatchingSymbols` and `reqContractDetails` any (2026-10-31).
        InstrumentClass::Forex => (vec![Bars, Search, Instrument, Details], vec![Bars, Quotes]),
    };
    Some(DataOffered {
        note: None,
        history,
        live,
        realtime: vec![Quotes],
        // `useRTH=0`; `24h` adds the `OVERNIGHT` exchange.
        more: match class {
            InstrumentClass::Equity => &[
                "bars session=extended",
                "bars session=24h",
                "trades session=24h",
                "statistics kind",
                "statistics period",
                "earnings filter",
                "screener scan",
                "screener filter",
            ],
            InstrumentClass::Index => &["screener scan", "screener filter"],
            InstrumentClass::Option | InstrumentClass::FutureOption => &[
                "chains live expiry",
                "chains live right",
                "chains live strike_min",
                "chains live strike_max",
            ],
            _ => &[],
        },
        source: SOURCE,
        as_of: DATA_AUDITED,
        // The paper walk's `bars`, `data`, `future`, `optdata` and `index`
        // phases, 2026-09-30 (an AAPL call's BID_ASK ticks): history and
        // quotes. Live bars are measured for none of them: paper, RTH
        // 2026-11-02, refused AAPL, SPX and a SPY call 420 realtime and 354
        // delayed. That is the login's missing subscription, not IB's lack,
        // so `live_1m` stays `None`.
        measured: matches!(
            class,
            InstrumentClass::Equity
                | InstrumentClass::Future
                | InstrumentClass::Index
                | InstrumentClass::Option
        )
        .then_some(DOC),
        // The delayed point quote answered AAPL and `$SPX.X` on paper,
        // 2026-09-30.
        quotes: matches!(class, InstrumentClass::Equity | InstrumentClass::Index).then_some(true),
        live_1m: None,
    })
}

/// `OrderSamples.py`; the Web API `tif` enum (DTC and GTX among it) and
/// `goodTillDate`, a date and time. Per-class sessions are read for equities
/// and crypto alone. A bare `SELL` with nothing held opens a
/// short (tws-api order actions); `SSHORT`, institutional only, is unsent.
fn orders(class: InstrumentClass) -> Option<Offered> {
    let tifs = vec![Day, Gtc, Gtd, Ioc, Fok, Dtc, Gtx];
    let orders = match class {
        // `outsideRth`, `includeOvernight`, order conditions;
        // `OrderSamples` `TrailingStopLimit`, `MarketIfTouched`,
        // `LimitIfTouched`, `MarketToLimit` and `AtAuction` (MTL on AUC).
        InstrumentClass::Equity => OrderCoverage {
            kinds: vec![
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
                TrailingStopLimit,
                Mit,
                Lit,
                Mtl,
                Auction,
            ],
            tifs,
            sessions: SessionSet::all(),
            // Whole shares at the limit or ref price: IB refuses `cashQty`
            // (10244, paper 2026-10-01).
            notional: true,
            // Order conditions and flags, `exchange`, the pegs (`REL`,
            // `MIDPRICE`, `PEG MID/BEST/MKT/BENCH`, `PASSV REL`),
            // `displaySize`, `hidden`, `discretionaryAmt`, adjusted stops,
            // `scale*`, `algoStrategy`/`algoParams` (`algo_builders.rs`); IB
            // has no add-liquidity or book-only flag, and a block order and a
            // delta hedge are an option's.
            constraints: ConstraintWord::ALL
                .into_iter()
                .filter(|word| {
                    !word.declared_only()
                        && !matches!(
                            word,
                            ConstraintWord::AddLiquidity
                                | ConstraintWord::BookOnly
                                | ConstraintWord::Block
                                | ConstraintWord::DeltaHedge
                                | ConstraintWord::CrossExpiry
                        )
                })
                .collect(),
            // `[10243] Fractional-sized order cannot be placed via API`, paper 2026-10-01.
            fractional: false,
            short: Tri::Yes,
        },
        // `order_builder` `volatility`, `block_order`, the hedge child; a
        // constraint whose builder names OPT on its `Products:` line. Not held
        // and sweep-to-fill are refused on OPT (10297, 10267; paper
        // 2026-09-30 and 2026-10-01).
        InstrumentClass::Option => OrderCoverage {
            kinds: vec![
                Market,
                Limit,
                Stop,
                StopLimit,
                TrailingStop,
                Vol,
                Bracket,
                Oto,
                Oco,
            ],
            tifs,
            sessions: SessionSet {
                h24: false,
                ..SessionSet::all()
            },
            constraints: ConstraintWord::ALL
                .into_iter()
                .filter(|word| {
                    !word.stock_only()
                        && !word.declared_only()
                        && !matches!(
                            word,
                            ConstraintWord::Oca
                                | ConstraintWord::NotHeld
                                | ConstraintWord::SweepToFill
                                | ConstraintWord::CrossExpiry
                        )
                })
                .collect(),
            short: Tri::Yes,
            ..OrderCoverage::default()
        },
        // `OrderSamples.py` is contract-agnostic: a trailing stop and
        // trail-limit, a market-if-touched, the conditions and flags ride FUT
        // as STK; a word whose builder names
        // STK alone, a peg and a scale ladder do not. Algos per product off
        // interactivebrokers.com/en/trading/ordertypes.php (2026-09-30): FUT
        // AD, Adaptive, Dark Ice, the PoVs, TWAP, VWAP; FOP AD. FOP
        // (`ContractSamples.py`) takes FUT's words.
        InstrumentClass::Future | InstrumentClass::FutureOption => OrderCoverage {
            kinds: vec![
                Market,
                Limit,
                Stop,
                StopLimit,
                TrailingStop,
                TrailingStopLimit,
                Mit,
                Bracket,
                Oto,
                Oco,
            ],
            tifs,
            constraints: ConstraintWord::ALL
                .into_iter()
                .filter(|word| {
                    (!word.stock_only() || *word == ConstraintWord::ShowOnly)
                        && !word.declared_only()
                        && !matches!(
                            word,
                            ConstraintWord::Peg
                                | ConstraintWord::PegOffset
                                | ConstraintWord::Scale
                                | ConstraintWord::Block
                                | ConstraintWord::DeltaHedge
                                | ConstraintWord::Oca
                                | ConstraintWord::CrossExpiry
                        )
                })
                .collect(),
            short: Tri::Yes,
            ..OrderCoverage::default()
        },
        // PAXOS (tws-api/cryptocurrency.html): MKT on IOC, LMT on IOC or
        // `Minutes`, a market buy on `cashQty`. IB's Paxos risk disclosure
        // (form 4249, §11): "Short sales of digital assets are prohibited."
        InstrumentClass::Crypto => OrderCoverage {
            kinds: vec![Market, Limit],
            tifs: vec![Ioc, Minutes],
            notional: true,
            fractional: true,
            short: Tri::No,
            ..OrderCoverage::default()
        },
        _ => return None,
    };
    Some(Offered {
        orders,
        source: SOURCE,
        as_of: AUDITED,
    })
}

/// A `BAG` combo.
fn multi_leg(class: InstrumentClass) -> Option<bool> {
    matches!(
        class,
        InstrumentClass::Equity | InstrumentClass::Option | InstrumentClass::Future
    )
    .then_some(true)
}

/// `plugins/ibkr/README.md` § Orders; `FOP` is a contract type of `ContractSamples.py`.
fn trades(class: InstrumentClass) -> Option<bool> {
    matches!(
        class,
        InstrumentClass::Equity
            | InstrumentClass::Option
            | InstrumentClass::Future
            | InstrumentClass::Crypto
            | InstrumentClass::FutureOption
    )
    .then_some(true)
}

/// Paper 2026-09-30 (`plugins/ibkr/README.md`): AAPL's DAY, GTC and IOC acked; a
/// bare SELL shorted MNQZ26; the crypto walk's limits and notional market acked.
fn measured(class: InstrumentClass) -> Option<&'static str> {
    matches!(
        class,
        InstrumentClass::Equity | InstrumentClass::Future | InstrumentClass::Crypto
    )
    .then_some(DOC)
}
