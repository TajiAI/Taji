//! A seat's hours and the one check of an order against them: the seat's screen
//! and the gate's row ([`crate::gate::SourceConfig::hours`]) both call [`admitted`].

use jiff::Timestamp;
use taji_brokerage::calendar::{self, SessionCalendar};
use taji_brokerage::capabilities::EquitySession;
use taji_brokerage::intent::{Exec, OrderKind};

/// When a seat may act: `all` is every minute its class trades, a crypto
/// pair's or a future's Globex session.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Hours {
    Rth,
    Extended,
    All,
}

impl std::fmt::Display for Hours {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Rth => "rth",
            Self::Extended => "extended",
            Self::All => "all",
        })
    }
}

/// A seat's hours bound when an order can fill, not when it is sent: inside
/// them any word is admitted, outside them only an entry that rests at the venue
/// (any but one that takes the market on arrival: market, market-to-limit).
/// The session is judged first: a resting pre, post, extended (an option's curb)
/// or `24h` order acts outside RTH by definition, so RTH hours admit only the
/// regular session, and no hours reach `24h`.
/// RTH is the day's session up to but not including its close (13:00 on a half
/// day; an index's and an index or ETF option's run later, [`calendar::us_session`]),
/// extended is 04:00 to four hours past the equities close (US equities' family
/// only), `all` is every minute the instrument trades ([`calendar::trades_at`]); a
/// closed day is outside all of them. A crypto or forex pair has no RTH or
/// extended session, so it is never inside those hours
/// ([`crate::gate::GateConfig::validate_live_caps`] refuses such a row).
#[must_use]
pub fn admitted(hours: Hours, kind: &OrderKind, at: Timestamp) -> bool {
    let session = kind.session();
    if session == EquitySession::H24 || (hours == Hours::Rth && session != EquitySession::Regular) {
        return false;
    }
    let (class, id) = (kind.class(), kind.instrument().id());
    let cal = SessionCalendar::of_class(class, &id);
    let within = match hours {
        Hours::Rth => cal
            .and_then(|cal| {
                let date = calendar::session_at(cal, at)?.date;
                cal.session_lagging(date, calendar::close_lag(class, &id))
            })
            .is_some_and(|s| (s.open..s.close).contains(&at)),
        Hours::Extended => cal
            .and_then(|cal| calendar::extended(cal, calendar::session_at(cal, at)?.date))
            .is_some_and(|(open, close)| (open..close).contains(&at)),
        Hours::All => calendar::trades_at(&id, class, at),
    };
    within || !matches!(kind.entry(), Some(Exec::Market | Exec::Mtl))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use taji_brokerage::intent::OrderWord;
    use taji_brokerage::intent::{Instrument, OptionRight, Side, Stop, Tif, Trail, Tranche};

    /// 2026-07-06, a Monday session, at `hh:mm` ET (EDT, UTC-4).
    fn et(hh: i8, mm: i8) -> Timestamp {
        jiff::civil::date(2026, 7, 6)
            .at(hh, mm, 0, 0)
            .in_tz("America/New_York")
            .unwrap()
            .timestamp()
    }

    fn option(root: &str) -> Instrument {
        Instrument::Option {
            root: root.into(),
            expiry: jiff::civil::date(2026, 7, 17),
            strike: Decimal::new(500, 0),
            right: OptionRight::Call,
        }
    }

    fn equity() -> Instrument {
        Instrument::Equity {
            symbol: "XSP".into(),
        }
    }

    fn order(instrument: Instrument, entry: Exec, session: EquitySession) -> OrderKind {
        OrderKind::Order {
            instrument,
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(entry),
            exits: vec![],
            tif: Tif::Day,
            session,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        }
    }

    fn limit() -> Exec {
        Exec::Limit(Decimal::ONE)
    }

    /// Pre, post, an option's curb and its overnight act outside RTH whenever they rest, so
    /// RTH hours admit only the regular session, for an equity and an option alike.
    #[test]
    fn rth_admits_only_the_regular_session() {
        use EquitySession::{Extended, H24, Post, Pre, Regular};
        let refused = [
            (equity(), Pre, et(8, 30)),
            (equity(), Post, et(17, 0)),
            (option("SPY"), Extended, et(16, 10)),
            (option("SPY"), H24, et(22, 0)),
        ];
        for (instrument, session, at) in refused {
            let kind = order(instrument, limit(), session);
            assert!(!admitted(Hours::Rth, &kind, at), "{kind:?}");
        }
        assert!(admitted(
            Hours::Rth,
            &order(equity(), limit(), Regular),
            et(17, 0)
        ));
    }

    /// Extended hours reach pre, post and an option's curb; no hours reach `24h`.
    #[test]
    fn extended_and_all_refuse_only_the_24h_session() {
        use EquitySession::{Extended, H24, Post, Pre};
        for (instrument, session, at) in [
            (equity(), Pre, et(8, 30)),
            (equity(), Post, et(17, 0)),
            (option("SPY"), Extended, et(16, 10)),
        ] {
            let kind = order(instrument, limit(), session);
            assert!(admitted(Hours::Extended, &kind, at), "{kind:?}");
        }
        for hours in [Hours::Extended, Hours::All] {
            for instrument in [equity(), option("SPY")] {
                let kind = order(instrument, limit(), H24);
                assert!(!admitted(hours, &kind, et(22, 0)), "{hours} {kind:?}");
            }
        }
    }

    /// An index or ETF option's RTH runs to 16:15 ET; a single stock's ends at 16:00.
    #[test]
    fn an_options_rth_runs_to_its_close_lag() {
        let at = et(16, 10);
        let spy = order(option("SPY"), Exec::Market, EquitySession::Regular);
        assert!(admitted(Hours::Rth, &spy, at));
        let aapl = order(option("AAPL"), Exec::Market, EquitySession::Regular);
        assert!(!admitted(Hours::Rth, &aapl, at));
    }

    /// Outside the hours every entry that rests at the venue is admitted, auctions and
    /// trailing stops among them; one that takes the market on arrival is not.
    #[test]
    fn outside_the_hours_only_a_market_entry_is_refused() {
        let at = et(8, 0);
        let px = Decimal::ONE;
        let trail = Trail::Amount(px);
        for entry in [
            limit(),
            Exec::Stop(px),
            Exec::StopLimit {
                stop: px,
                limit: px,
            },
            Exec::Moo,
            Exec::Moc,
            Exec::Loo(px),
            Exec::Loc(px),
            Exec::TrailingStop(trail),
            Exec::TrailingStopLimit {
                trail,
                limit_offset: px,
            },
            Exec::Mit(px),
            Exec::Lit {
                trigger: px,
                limit: px,
            },
            Exec::Auction(px),
        ] {
            let kind = order(equity(), entry, EquitySession::Regular);
            assert!(admitted(Hours::Rth, &kind, at), "{kind:?}");
        }
        for entry in [Exec::Market, Exec::Mtl] {
            let kind = order(equity(), entry, EquitySession::Regular);
            assert!(!admitted(Hours::Rth, &kind, at), "{kind:?}");
        }
        let tranche = Tranche {
            qty: Decimal::ONE,
            take: Some(px),
            stop: Stop {
                price: px,
                limit: None,
                adjust: None,
            },
            oca: Default::default(),
        };
        for (entry, rests) in [(limit(), true), (Exec::Market, false)] {
            let mut kind = order(equity(), entry, EquitySession::Regular);
            if let OrderKind::Order { exits, .. } = &mut kind {
                *exits = vec![tranche.clone(), tranche.clone()];
            }
            assert_eq!(kind.word(), OrderWord::MultiBracket);
            assert_eq!(admitted(Hours::Rth, &kind, at), rests, "{kind:?}");
        }
    }

    /// A crypto or forex pair has no RTH and no extended session, so neither hours is ever
    /// inside them; `all` is every minute the pair trades.
    #[test]
    fn a_pair_has_no_rth_or_extended_session() {
        let at = et(10, 30);
        for instrument in [
            Instrument::Crypto {
                pair: "BTC/USD".into(),
            },
            Instrument::Forex {
                pair: "EUR/USD".into(),
            },
        ] {
            let kind = order(instrument, Exec::Market, EquitySession::Regular);
            assert!(!admitted(Hours::Rth, &kind, at), "{kind:?}");
            assert!(!admitted(Hours::Extended, &kind, at), "{kind:?}");
            assert!(admitted(Hours::All, &kind, at), "{kind:?}");
        }
    }
}
