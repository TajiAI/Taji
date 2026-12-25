//! One account's measured execution sample for one class, off its journal fold:
//! the mean adverse gap between a stop-triggered fill and the stop in force,
//! and the share of ended limit entries that filled. What a route row's
//! all-in estimate reads.

use rust_decimal::{Decimal, RoundingStrategy};
use stadium::event::TerminalState;
use taji_brokerage::Fill;
use taji_brokerage::data_request::InstrumentClass;
use taji_brokerage::execution::LegRole;
use taji_brokerage::intent::{Exec, OrderKind, Side};

use crate::read_model::{AccountView, OrderView};

/// The newest fills, or ended limits, a sample reads.
pub const SAMPLE: usize = 40;
/// Below this many, a figure is not stated.
pub const MIN: usize = 20;

/// One account's measured sample for one class, off its journal fold.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sample {
    /// Mean adverse stop-fill gap in price units, `None` under MIN fills.
    pub points: Option<Decimal>,
    pub fills: u32,
    /// Share of ended limit entries that filled, 0–1, `None` under MIN.
    pub fill_rate: Option<Decimal>,
    pub limits: u32,
}

#[must_use]
pub fn measure(view: &AccountView, class: InstrumentClass) -> Sample {
    let gaps: Vec<Decimal> = view
        .fills
        .iter()
        .rev()
        .filter_map(|fill| {
            let order = view.orders.get(&fill.id)?;
            (order.intent.kind.class() == class).then(|| gap(fill, order))?
        })
        .take(SAMPLE)
        .collect();
    let mut ended: Vec<(i64, bool)> = view
        .orders
        .values()
        .filter(|o| o.intent.kind.class() == class)
        .filter(|o| matches!(o.intent.kind.entry(), Some(Exec::Limit(_))))
        .filter_map(|o| {
            let filled = match o.terminal?.0 {
                TerminalState::Filled | TerminalState::PartiallyFilled => true,
                TerminalState::Canceled | TerminalState::Expired => false,
                TerminalState::Rejected | TerminalState::Unknown => return None,
            };
            Some((o.stamps.ended.unwrap_or(o.at.as_second()), filled))
        })
        .collect();
    ended.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    ended.truncate(SAMPLE);
    let points = (gaps.len() >= MIN).then(|| {
        (gaps.iter().sum::<Decimal>() / Decimal::from(gaps.len()))
            .round_dp_with_strategy(4, RoundingStrategy::MidpointAwayFromZero)
    });
    let fill_rate = (ended.len() >= MIN).then(|| {
        let filled = ended.iter().filter(|(_, f)| *f).count();
        (Decimal::from(filled) / Decimal::from(ended.len()))
            .round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
    });
    Sample {
        points,
        fills: gaps.len() as u32,
        fill_rate,
        limits: ended.len() as u32,
    }
}

/// A stop-triggered fill's adverse gap to the stop in force, a better price
/// negative; `None` for any other fill.
fn gap(fill: &Fill, order: &OrderView) -> Option<Decimal> {
    let OrderKind::Order { entry, exits, .. } = &order.intent.kind else {
        return None;
    };
    let stop = match fill.leg.map(|l| (l.role, l.tranche.unwrap_or(0))) {
        Some((LegRole::Stop, t)) => order
            .sl_now
            .get(&t)
            .copied()
            .or_else(|| exits.get(t as usize).map(|x| x.stop.price))?,
        Some((LegRole::Take, _)) => return None,
        None | Some((LegRole::Entry, _)) => match entry {
            Some(Exec::Stop(p)) => order.stop_now.unwrap_or(*p),
            Some(Exec::StopLimit { stop, .. }) => order.stop_now.unwrap_or(*stop),
            _ => return None,
        },
    };
    Some(match fill.side {
        Side::Sell => stop - fill.price,
        Side::Buy => fill.price - stop,
    })
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;

    use stadium::error::JournalError;
    use stadium::event::{Event, EventId, EventKind, TerminalSource};
    use stadium::halt::{HaltRecord, HaltScope, HaltTaxonomy};
    use taji_brokerage::intent::{Instrument, OrderIntent, OrderSource, Stop, Tif, Tranche};
    use taji_brokerage::{EquitySession, FillSource};
    use uuid::Uuid;

    use super::*;
    use crate::read_model::{HaltReads, JournalReads, ReadModel, VenueHeld};

    const ACCOUNT: &str = "tradestation_paper_0000";

    struct Journal(Vec<Event>);

    impl JournalReads for Journal {
        fn events<'a>(
            &'a self,
            _account: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<Event>, JournalError>> + Send + 'a>> {
            let events = self.0.clone();
            Box::pin(async move { Ok(events) })
        }
    }

    struct NoHalt;

    impl HaltReads for NoHalt {
        fn blocking(&self, _scope: &HaltScope) -> Option<(HaltScope, HaltTaxonomy)> {
            None
        }

        fn halt_of(&self, _scope: &HaltScope) -> Option<HaltRecord> {
            None
        }

        fn halt_reason(&self, _scope: &HaltScope) -> Option<String> {
            None
        }
    }

    /// The account's view as the read model folds `events` off its journal.
    async fn view(events: Vec<Event>) -> AccountView {
        let model = ReadModel::new(
            Arc::new(Journal(events)),
            Arc::new(NoHalt),
            vec![ACCOUNT.to_string()],
            Arc::new(VenueHeld::default()),
        );
        model.refolded(ACCOUNT).await.expect("folded")
    }

    fn event(kind: EventKind) -> Event {
        let ts = taji_types::clock::now();
        Event {
            id: EventId(0),
            stream_id: ACCOUNT.to_string(),
            ts,
            committed_at: ts,
            kind,
        }
    }

    fn intent(instrument: Instrument, entry: Exec, exits: Vec<Tranche>) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_types::ids::mint("intent"),
            account: ACCOUNT.to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::from(100),
            ref_price_asof: taji_types::clock::now(),
            kind: OrderKind::Order {
                instrument,
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(entry),
                exits,
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    fn filled(
        intent_id: Uuid,
        instrument: &Instrument,
        side: Side,
        price: Decimal,
        role: Option<LegRole>,
    ) -> Event {
        event(EventKind::LegFilled {
            intent_id,
            broker: "sim".into(),
            order_id: format!("ord-{intent_id}"),
            instrument_id: instrument.id(),
            side,
            price,
            quantity: Decimal::ONE,
            fee: None,
            fee_in_kind: None,
            execution_id: format!("exec-{intent_id}-{role:?}"),
            fill_source: FillSource::BrokerWire,
            role,
            tranche: None,
        })
    }

    /// `n` bought-and-stopped brackets on `instrument`, each stop leg filled
    /// 0.25 below its 100 stop.
    fn stopped_out(instrument: &Instrument, n: usize) -> Vec<Event> {
        (0..n)
            .flat_map(|_| {
                let exits = vec![Tranche {
                    qty: Decimal::ONE,
                    take: Some(Decimal::from(110)),
                    stop: Stop {
                        price: Decimal::from(100),
                        limit: None,
                        adjust: None,
                    },
                    oca: Default::default(),
                }];
                let intent = intent(instrument.clone(), Exec::Market, exits);
                let id = intent.intent_id;
                vec![
                    event(EventKind::IntentReceived { intent }),
                    filled(
                        id,
                        instrument,
                        Side::Buy,
                        Decimal::from(105),
                        Some(LegRole::Entry),
                    ),
                    filled(
                        id,
                        instrument,
                        Side::Sell,
                        Decimal::new(9975, 2),
                        Some(LegRole::Stop),
                    ),
                ]
            })
            .collect()
    }

    fn future() -> Instrument {
        Instrument::of_symbol("ESZ26").expect("a future")
    }

    /// `n` QQQ buys at a 100 limit, the first `took` of them filled there and
    /// the rest canceled.
    fn ended_limits(n: usize, took: usize) -> Vec<Event> {
        let instrument = Instrument::Equity {
            symbol: "QQQ".into(),
        };
        (0..n)
            .flat_map(|i| {
                let intent = intent(instrument.clone(), Exec::Limit(Decimal::from(100)), vec![]);
                let id = intent.intent_id;
                let state = if i < took {
                    TerminalState::Filled
                } else {
                    TerminalState::Canceled
                };
                let mut rows = vec![
                    event(EventKind::IntentReceived { intent }),
                    event(EventKind::OrderAcked {
                        intent_id: id,
                        broker: "sim".into(),
                        order_id: format!("ord-{id}"),
                        native_id: None,
                    }),
                ];
                if i < took {
                    rows.push(filled(id, &instrument, Side::Buy, Decimal::from(100), None));
                }
                rows.push(event(EventKind::OrderTerminated {
                    intent_id: id,
                    order_id: format!("ord-{id}"),
                    state,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                }));
                rows
            })
            .collect()
    }

    /// A class's sample is its own: the mean gap of its stop fills, stated from
    /// 20 of them, and the share of its ended limits that filled.
    #[tokio::test]
    async fn a_sample_states_its_own_classs_stop_gap_from_20_fills_and_its_limits_fill_rate() {
        for (case, events, class, want) in [
            (
                "25 stop fills",
                stopped_out(&future(), 25),
                InstrumentClass::Future,
                Sample {
                    points: Some(Decimal::new(2500, 4)),
                    fills: 25,
                    fill_rate: None,
                    limits: 0,
                },
            ),
            (
                "19 stop fills, under the 20",
                stopped_out(&future(), 19),
                InstrumentClass::Future,
                Sample {
                    points: None,
                    fills: 19,
                    fill_rate: None,
                    limits: 0,
                },
            ),
            (
                "25 stop fills of another class",
                stopped_out(&future(), 25),
                InstrumentClass::Equity,
                Sample::default(),
            ),
            (
                "30 ended limits, 21 of them filled",
                ended_limits(30, 21),
                InstrumentClass::Equity,
                Sample {
                    points: None,
                    fills: 0,
                    fill_rate: Some(Decimal::new(70, 2)),
                    limits: 30,
                },
            ),
        ] {
            let sample = measure(&view(events).await, class);
            assert_eq!(sample, want, "{case}");
        }
    }
}
