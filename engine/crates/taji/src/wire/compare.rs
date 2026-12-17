//! `POST /verb/desk/<id>/instruments/compare` ([`answer`]): a trade idea's
//! candidates priced over a stored study's session paths
//! ([`crate::study::compare`]). Each candidate's symbol becomes its item here,
//! its order is routed as the order doors route one, a spread's net is read
//! off the hub, and the answer is kept as the agent's next `cmp-<n>`.

use rust_decimal::Decimal;
use taji_brokerage::intent::{Exec, Leg, NetPrice, OcaMode, OrderKind, Stop, Tif, Tranche};
use taji_brokerage::{EquitySession, InstrumentClass, Subject};
use taji_chart_objects::DeskId;
use taji_trading::TradingModel;
use taji_trading::route::{Refusal, RouteIntent};
use uuid::Uuid;

use super::book::Stage;
use super::{
    Code, Reply, RootSource, Spawn, TradingNode, account_flags, answers, awaited, bad_ask,
    buying_power, item, money_of, route_of, sample_of,
};
use crate::study::card::Card;
use crate::study::compare::{
    self, Costed, IdeaAsk, IdeaCandidate, IdeaCompare, IdeaSplit, Priced, Session,
};
use crate::study::path::{PathLine, Reach};

/// A candidate as the route and the study read it: priced, or a spread
/// waiting on its net.
enum Read {
    Priced(Priced),
    Spread {
        label: String,
        multiplier: Decimal,
        legs: Vec<Leg>,
        cost: Costed,
    },
}

/// The comparison `body` asks for on the Desk `desk`, awaited on `spawn`.
pub(super) fn answer(root: &dyn RootSource, desk: &str, body: &[u8], spawn: &Spawn<'_>) -> Reply {
    let Some(listing) = Uuid::parse_str(desk)
        .ok()
        .and_then(|id| (root.listings().iter()).find(|listing| listing.meta.id == DeskId(id)))
    else {
        return Reply::refusal(Code::Desk, format!("no desk {desk}"));
    };
    let ask: IdeaAsk = match answers::ask(body) {
        Ok(ask) => ask,
        Err(reply) => return reply,
    };
    if let Err(why) = compare::check(&ask) {
        return bad_ask(why);
    }
    let card = match card(listing.path.as_deref(), &ask.study) {
        Ok(card) => card,
        Err(reply) => return reply,
    };
    let sessions = match sessions(&card, ask.split.as_ref(), &ask.study) {
        Ok(sessions) => sessions,
        Err(reply) => return reply,
    };
    let key = card.symbols.first().map_or_else(String::new, |symbol| {
        taji_brokerage::parse_item(symbol).map_or_else(|_| symbol.clone(), |item| item.key())
    });
    let trading = root.trading();
    let live = root.ui().stage == Stage::Live;
    let read: Result<Vec<Read>, Reply> = (ask.candidates.iter())
        .map(|candidate| candidate_read(root, trading, &ask, candidate, live))
        .collect();
    let read = match read {
        Ok(read) => read,
        Err(reply) => return reply,
    };
    // Every book reads quotes off the one hub: any is the seam a spread draft mids on.
    let quotes = trading.and_then(|trading| {
        (trading.handles().iter())
            .find_map(|handle| Some(trading.model_of(&format!("trading/{handle}/"))?.0.clone()))
    });
    let agents = root.agents();
    let (idea, basis) = (compare::idea(&ask, &key), compare::basis(&key));
    awaited(spawn, async move {
        let mut priced = Vec::with_capacity(read.len());
        for candidate in read {
            priced.push(match candidate {
                Read::Priced(priced) => priced,
                Read::Spread {
                    label,
                    multiplier,
                    legs,
                    cost,
                } => Priced::Spread {
                    label,
                    multiplier,
                    ask: net_ask(quotes.as_ref(), &legs).await,
                    cost,
                },
            });
        }
        let rows = compare::compare(&ask, &sessions, &priced);
        let kept = agents.compare(IdeaCompare {
            id: String::new(),
            study: ask.study,
            idea,
            sessions: u32::try_from(sessions.len()).unwrap_or(u32::MAX),
            basis,
            rows,
        });
        Reply::of(200, &kept)
    })
}

/// The card of the study `id` stored in the Desk's `dir`: 404 `not_found`
/// for none, or one that ended with no card; 409 `stored_older` for one an
/// older Taji stored or whose spec no longer reads.
fn card(dir: Option<&std::path::Path>, id: &str) -> Result<Card, Reply> {
    let run = (dir.zip(Uuid::parse_str(id).ok()))
        .and_then(|(dir, uuid)| crate::study::runs::study(dir, uuid))
        .ok_or_else(|| Reply::refusal(Code::NotFound, format!("no study {id} on this desk")))?;
    if let Some(refused) = run.refused {
        return Err(refused.into());
    }
    let card = run
        .card
        .ok_or_else(|| Reply::refusal(Code::NotFound, format!("study {id} has no card")))?;
    Ok(card)
}

/// Each session from the entry close: the first path row's lines, or with
/// `split` its side's own.
fn sessions(card: &Card, split: Option<&IdeaSplit>, id: &str) -> Result<Vec<Session>, Reply> {
    let no_sessions = || {
        Reply::refusal(
            Code::NoSessions,
            format!("no session of study {id} has a full path"),
        )
    };
    let paths = (card.rows.iter())
        .filter_map(|row| row.paths.as_ref())
        .find(|paths| !paths.lines.is_empty())
        .ok_or_else(no_sessions)?;
    let lines: Vec<&PathLine> = match split {
        None => paths.lines.iter().collect(),
        Some(IdeaSplit { index, above }) => {
            let split = card.splits.get(*index).ok_or_else(|| {
                bad_ask(format!(
                    "split {index}: the study has {} splits",
                    card.splits.len()
                ))
            })?;
            let [over, under] = split.lines.as_ref().ok_or_else(no_sessions)?;
            (if *above { over } else { under }).iter().collect()
        }
    };
    let from = |offsets: &[f64]| offsets.get(paths.span[0]..).unwrap_or_default().to_vec();
    let sessions: Vec<Session> = (lines.into_iter())
        .map(|line| Session {
            closes: from(&line.returns),
            reach: Reach {
                lows: from(&line.reach.lows),
                highs: from(&line.reach.highs),
            },
        })
        .collect();
    if sessions.is_empty() {
        return Err(no_sessions());
    }
    Ok(sessions)
}

/// One candidate's label, route and point value; 400 for a symbol that is
/// no item, or an item that is no future or equity.
fn candidate_read(
    root: &dyn RootSource,
    trading: Option<&TradingNode>,
    ask: &IdeaAsk,
    candidate: &IdeaCandidate,
    live: bool,
) -> Result<Read, Reply> {
    let side = ask.side.0;
    Ok(match candidate {
        IdeaCandidate::Item { symbol, qty, price } => {
            let subject = item(symbol)?;
            let class = subject.class();
            let instrument = match &subject {
                Subject::Instrument(instrument)
                    if matches!(
                        class,
                        Some(InstrumentClass::Future | InstrumentClass::Equity)
                    ) =>
                {
                    instrument.clone()
                }
                _ => {
                    return Err(bad_ask(format!(
                        "{symbol}: an item is a future or an equity"
                    )));
                }
            };
            // The idea's exits moved by the same percent from this item's price.
            let at = |px: Decimal| *price * px / ask.entry;
            let kind = OrderKind::Order {
                instrument,
                side,
                qty: *qty,
                entry: Some(Exec::Limit(*price)),
                exits: vec![Tranche {
                    qty: *qty,
                    take: Some(at(ask.take)),
                    stop: Stop {
                        price: at(ask.stop),
                        limit: None,
                        adjust: None,
                    },
                    oca: OcaMode::default(),
                }],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            };
            let (intent, cost) = costed(root, trading, &kind, live);
            Read::Priced(Priced::Item {
                label: compare::item_label(&subject, *qty, side, intent.micro),
                units_per_point: if class == Some(InstrumentClass::Equity) {
                    Some(Decimal::ONE)
                } else {
                    intent.point_value
                },
                cost,
            })
        }
        IdeaCandidate::Spread {
            symbol, qty, legs, ..
        } => {
            let underlying = item(symbol)?;
            let kind = OrderKind::Spread {
                legs: legs.clone(),
                qty: *qty,
                net: NetPrice::Even,
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: Vec::new(),
            };
            let (intent, cost) = costed(root, trading, &kind, live);
            let multiplier = intent.point_value.ok_or_else(|| {
                Reply::refusal(
                    Code::NoMultiplier,
                    format!("{symbol}: the legs state no multiplier"),
                )
            })?;
            let today = (taji_types::clock::now().in_tz("America/New_York"))
                .map_or(jiff::civil::Date::MIN, |now| now.date());
            Read::Spread {
                label: compare::spread_label(&underlying.key(), legs, *qty, today),
                multiplier,
                legs: legs.clone(),
                cost,
            }
        }
        IdeaCandidate::Event { .. } => Read::Priced(Priced::Event),
    })
}

/// `kind`'s route as the doors take it, with no venue facts: the chosen
/// row's handle and all-in, the would-be choice where the rows want one
/// named, else the refusal's words.
fn costed(
    root: &dyn RootSource,
    trading: Option<&TradingNode>,
    kind: &OrderKind,
    live: bool,
) -> (RouteIntent, Costed) {
    let holders = trading
        .map(|trading| trading.holders(&crate::trading::underlying(kind)))
        .unwrap_or_default();
    let intent = RouteIntent::of(kind, &holders, live, None);
    let routed = route_of(
        root.link(),
        &holders,
        &|account| trading.and_then(|trading| buying_power(trading, account, intent.class)),
        &|account| {
            account_flags(
                trading
                    .and_then(|trading| money_of(trading, account))
                    .as_ref(),
            )
        },
        &|_| taji_trading::route::AssetFacts::default(),
        &|account| {
            trading.map_or_else(Default::default, |trading| {
                sample_of(trading, account, intent.class)
            })
        },
        &intent,
    );
    let routed = match routed {
        Ok(route) => Ok(route),
        Err(Refusal::AccountRequired { would, .. }) => Ok(*would),
        Err(refusal) => Err(refusal.to_string()),
    };
    let cost = routed.map(|route| {
        let all_in = (route.rows.iter())
            .find(|row| row.account == route.account)
            .and_then(|row| row.cost.as_ref()?.all_in);
        (route.account, all_in)
    });
    (intent, cost)
}

/// The legs' natural ask off `quotes`' hub, or why there is none.
async fn net_ask(quotes: Option<&TradingModel>, legs: &[Leg]) -> Result<Decimal, String> {
    let quotes = quotes.ok_or("no book is up to read quotes")?;
    (quotes.net(legs).await)
        .map(|net| net.net.ask)
        .map_err(|refused| taji_trading::hub::reason(&refused).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::study::run::tests::{is_older, restamp, run_on, split_paths};
    use crate::study::stat::Finding;

    #[test]
    fn a_study_an_older_taji_stored_lists_refused_and_is_refused_on_the_whole_and_a_split_side() {
        let (bars, spec, _) = split_paths();
        let dir = tempfile::tempdir().unwrap();
        let id = run_on(spec, &bars, dir.path()).expect("runs").id;
        let Ok(current) = card(Some(dir.path()), &id) else {
            panic!("a current study's card")
        };
        let side = IdeaSplit {
            index: 0,
            above: false,
        };
        assert!(sessions(&current, None, &id).is_ok());
        assert!(sessions(&current, Some(&side), &id).is_ok());
        let listed = || {
            let runs = crate::study::runs::Runs::default();
            let desk = taji_chart_objects::DeskId(Uuid::nil());
            serde_json::to_value(&runs.list(desk, Some(dir.path())).0[0]).unwrap()
        };
        assert_eq!(listed().get("refused"), Some(&serde_json::Value::Null));
        for format in [None, Some(crate::study::card::FORMAT - 1)] {
            restamp(dir.path(), &id, format);
            let Err(refused) = card(Some(dir.path()), &id) else {
                panic!("an older study's card is refused")
            };
            is_older(&refused);
            assert_eq!(
                listed()["refused"],
                serde_json::to_value(crate::study::runs::older()).unwrap()
            );
        }
    }

    #[test]
    fn a_compare_on_a_split_side_above_the_floor_answers_its_sessions() {
        let (bars, spec, thirds) = split_paths();
        let dir = tempfile::tempdir().unwrap();
        let id = run_on(spec, &bars, dir.path()).expect("runs").id;
        let stored = crate::study::runs::study(dir.path(), id.parse().unwrap()).unwrap();
        let card = stored.card.expect("a card");
        assert!(matches!(
            card.splits[0].rows[0].scored.finding,
            Finding::Rate { .. }
        ));
        let side = IdeaSplit {
            index: 0,
            above: true,
        };
        let Ok(sessions) = sessions(&card, Some(&side), &id) else {
            panic!("the side's sessions")
        };
        assert_eq!(sessions.len(), thirds.len());
        // Each from its third-bar entry: offset 0 is the entry close itself.
        assert!(
            sessions
                .iter()
                .all(|s| s.closes[0] == 0.0 && s.reach.highs.len() == 7)
        );
    }
}
