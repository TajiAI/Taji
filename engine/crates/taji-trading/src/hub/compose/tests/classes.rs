//! The composed bars read proven per instrument class on a fake plane: three
//! linked members, their stored series staggered with a hole, each tape at its
//! own price so a bar says who served it. Each class's days are its own
//! calendar's: equity, index and option sessions, futures Globex with its halt
//! and the weekend, crypto round the clock through a weekend. Forex is out of
//! scope. An equity on another basis sitting out where a held corporate action
//! tells the two apart is proven by
//! `an_unpinned_read_has_every_provider_listing_its_class_as_a_member` and
//! `a_split_only_member_fills_a_default_read_where_no_spinoff_tells_them_apart`.

use std::ops::Range;

use taji_brokerage::calendar::{self, SessionCalendar};

use super::*;

struct Case {
    class: InstrumentClass,
    item: &'static str,
    /// Best ranked first.
    members: [ProviderId; 3],
    /// The last one only held in the store, never asked: Databento is paid,
    /// its fetch refuses `fetch_first`.
    last_stored_only: bool,
}

fn cases() -> &'static [Case; 6] {
    static CASES: std::sync::LazyLock<[Case; 6]> = std::sync::LazyLock::new(|| {
        [
            Case {
                class: InstrumentClass::Equity,
                item: "equity:AAPL",
                members: [
                    taji_tradestation::provider(),
                    taji_alpaca::provider(),
                    taji_schwab::provider(),
                ],
                last_stored_only: false,
            },
            Case {
                class: InstrumentClass::Index,
                item: "index:$SPX",
                members: [
                    taji_tradestation::provider(),
                    taji_yahoo::provider(),
                    taji_massive::provider(),
                ],
                last_stored_only: false,
            },
            Case {
                class: InstrumentClass::Future,
                item: "future:ESZ26",
                members: [
                    taji_tradestation::provider(),
                    taji_massive::provider(),
                    taji_ibkr::provider(),
                ],
                last_stored_only: false,
            },
            Case {
                class: InstrumentClass::Option,
                item: "option:SPY260925C00660000",
                members: [
                    taji_tradestation::provider(),
                    taji_alpaca::provider(),
                    taji_yahoo::provider(),
                ],
                last_stored_only: false,
            },
            Case {
                class: InstrumentClass::Crypto,
                item: "crypto:BTC/USD",
                members: [
                    taji_tradestation::provider(),
                    taji_alpaca::provider(),
                    taji_massive::provider(),
                ],
                last_stored_only: false,
            },
            Case {
                class: InstrumentClass::FutureOption,
                item: "future_option:NQZ26 C30750",
                members: [
                    taji_tradestation::provider(),
                    taji_ibkr::provider(),
                    taji_databento::provider(),
                ],
                last_stored_only: true,
            },
        ]
    });
    &CASES
}

/// The fixture's five session dates: Thursday, Friday, then a weekend before
/// Monday to Wednesday.
const DATES: [jiff::civil::Date; 5] = [
    jiff::civil::date(2026, 9, 17),
    jiff::civil::date(2026, 9, 18),
    jiff::civil::date(2026, 9, 21),
    jiff::civil::date(2026, 9, 22),
    jiff::civil::date(2026, 9, 23),
];

impl Case {
    /// Fixture day `n`'s `[open, close)` on the class's own calendar: its
    /// session on [`DATES`] (a Globex one opens the evening before and halts at
    /// 17:00 ET), or for crypto the ET day `n` days from [`DATES`]'s first,
    /// midnight to midnight with no gap, a Saturday and a Sunday among them.
    fn stretch(&self, n: usize) -> (i64, i64) {
        let subject: Subject = self.item.parse().expect("an item");
        let midnight = |date: jiff::civil::Date| {
            (date.at(0, 0, 0, 0).in_tz("America/New_York"))
                .expect("an ET midnight")
                .timestamp()
        };
        let (open, close) = match SessionCalendar::of_item(&subject) {
            Some(SessionCalendar::UsEquities) => {
                let class = subject.class().expect("a class");
                let session =
                    calendar::us_session(class, &subject.key(), DATES[n]).expect("a session date");
                (session.open, session.close)
            }
            Some(cal) => calendar::hours(cal, DATES[n]).expect("a trading date"),
            None => {
                let days = jiff::Span::new().days(i64::try_from(n).expect("a day"));
                let date = DATES[0].checked_add(days).expect("a date");
                (midnight(date), midnight(date.tomorrow().expect("a date")))
            }
        };
        (open.as_second(), close.as_second())
    }
}

const ADJUSTMENTS: [Adjustment; 4] = [
    Adjustment::Raw,
    Adjustment::Split,
    Adjustment::SplitSpinoff,
    Adjustment::SplitDividendSpinoff,
];

/// Within [`SEAM_PRICE`] of each other, best ranked first.
const NEAR: [i64; 3] = [10_000, 10_010, 10_020];

/// A hub linking a case's members off one tape each, its store in memory: a
/// test builds a rig for each case and basis or day.
struct Rig {
    hub: Arc<Hub>,
    tapes: [Arc<Tape>; 3],
    prices: [i64; 3],
    case: &'static Case,
    adjustment: Option<Adjustment>,
    /// The basis [`Self::hold`] stores on: the asked one unless set.
    stored: Option<Adjustment>,
    /// Each fixture day's `[open, close)`.
    spans: [(i64, i64); 5],
}

impl Rig {
    fn new(case: &'static Case, adjustment: Option<Adjustment>, prices: [i64; 3]) -> Self {
        Self::with(case, adjustment, prices, None)
    }

    /// [`Self::new`] but the tape of member `silent` has no bars: it answers
    /// every read empty.
    fn with(
        case: &'static Case,
        adjustment: Option<Adjustment>,
        prices: [i64; 3],
        silent: Option<usize>,
    ) -> Self {
        let store = crate::hub::store::Store::own_memory();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        let spans = [0, 1, 2, 3, 4].map(|n| case.stretch(n));
        let all = Self::minutes_of(&spans, 0..5);
        let tapes =
            [0, 1, 2].map(|i| Tape::of(if silent == Some(i) { &[] } else { &all }, prices[i]));
        let linked = &case.members[..3 - usize::from(case.last_stored_only)];
        for (provider, tape) in linked.iter().zip(&tapes) {
            hub.seat(*provider, tape.clone());
        }
        *lock(&hub.wanted) = linked.to_vec();
        Self {
            hub,
            tapes,
            prices,
            case,
            adjustment,
            stored: adjustment,
            spans,
        }
    }

    fn stored_on(self, stored: Option<Adjustment>) -> Self {
        Self { stored, ..self }
    }

    fn minutes_of(spans: &[(i64, i64); 5], days: Range<usize>) -> Vec<i64> {
        days.flat_map(|n| (spans[n].0..spans[n].1).step_by(60))
            .collect()
    }

    /// The minutes of fixture `days`.
    fn minutes(&self, days: Range<usize>) -> Vec<i64> {
        Self::minutes_of(&self.spans, days)
    }

    fn open(&self, n: usize) -> i64 {
        self.spans[n].0
    }

    fn close(&self, n: usize) -> i64 {
        self.spans[n].1
    }

    /// The fixture day holding `t`.
    fn day_of(&self, t: i64) -> usize {
        (0..5)
            .find(|&n| (self.open(n)..self.close(n)).contains(&t))
            .expect("a fixture minute")
    }

    /// After day 4's close, so no member's depth floor reaches the fixture.
    fn now(&self) -> i64 {
        self.close(4) + DAY
    }

    fn get(&self, days: Range<usize>) -> Get {
        Get {
            adjustment: self.adjustment,
            ..ask_item(
                self.case.item,
                self.open(days.start),
                self.close(days.end - 1),
            )
        }
    }

    fn order(&self) -> Vec<ProviderId> {
        member_order_at(&self.hub, &self.get(0..5), self.now())
    }

    /// Member `i`'s minutes of `days`, as one fetch.
    fn hold(&self, i: usize, days: Range<usize>) {
        let subject: Subject = self.case.item.parse().expect("an item");
        let asked = Get {
            adjustment: self.stored,
            ..self.get(0..1)
        };
        let basis = series_basis(&asked, &Policy::default(), &subject, self.case.members[i]);
        stored_item(
            &self.hub,
            (&subject.key(), self.case.class),
            self.case.members[i],
            &self.minutes(days.clone()),
            self.prices[i],
            self.now() - 1,
            (self.open(days.start), self.close(days.end - 1)),
            basis,
            EquitySession::Regular,
        );
    }

    /// The worst-ranked holds days 0-1, the middle days 1-2, the best day 4
    /// alone: day 3 is held by none and the best ranked fills it.
    fn staggered(&self) {
        self.hold(2, 0..2);
        self.hold(1, 1..3);
        self.hold(0, 4..5);
    }

    fn staggered_segments(&self) -> Vec<Segment> {
        let [best, middle, worst] = self.case.members;
        vec![
            segment(worst, self.open(0), self.open(1)),
            segment(middle, self.open(1), self.close(2)),
            segment(best, self.close(2), self.close(4)),
        ]
    }

    /// Its writes landed: a read after it reuses them.
    async fn read(&self, days: Range<usize>) -> Result<Part, ReadError> {
        let part = read_at(&self.hub, &self.get(days), self.now()).await;
        self.hub.store.settled().expect("landed");
        part
    }
}

/// Each bar's close in `part` as the member `owner` names for its day.
fn served_by(rig: &Rig, part: &Part, owner: impl Fn(usize) -> usize) -> Vec<Decimal> {
    times(part)
        .into_iter()
        .map(|t| Decimal::from(rig.prices[owner(rig.day_of(t))]))
        .collect()
}

fn staggered_owner(day: usize) -> usize {
    match day {
        0 => 2,
        1 | 2 => 1,
        _ => 0,
    }
}

#[tokio::test]
async fn each_instant_comes_from_the_best_ranked_holder() {
    for case in cases() {
        let class = case.class;
        let rig = Rig::new(case, None, NEAR);
        rig.staggered();
        assert_eq!(rig.order(), case.members, "{class:?}: members");
        let part = rig
            .read(0..5)
            .await
            .unwrap_or_else(|e| panic!("{class:?}: {e:?}"));
        assert_eq!(times(&part), rig.minutes(0..5), "{class:?}");
        assert_eq!(
            closes(&part),
            served_by(&rig, &part, staggered_owner),
            "{class:?}"
        );
    }
}

#[tokio::test]
async fn segments_name_each_members_span() {
    for case in cases() {
        let rig = Rig::new(case, None, NEAR);
        rig.staggered();
        let part = rig
            .read(0..5)
            .await
            .unwrap_or_else(|e| panic!("{:?}: {e:?}", case.class));
        assert_eq!(part.segments, rig.staggered_segments(), "{:?}", case.class);
    }
}

#[tokio::test]
async fn a_composed_part_states_the_class_read() {
    for case in cases() {
        let rig = Rig::new(case, None, NEAR);
        rig.staggered();
        let part = rig
            .read(0..5)
            .await
            .unwrap_or_else(|e| panic!("{:?}: {e:?}", case.class));
        assert_eq!(part.class, Some(case.class));
    }
}

#[tokio::test]
async fn a_join_within_the_seam_price_passes() {
    // 0.15% apart at each of the two joins, under 0.2%.
    for case in cases() {
        let rig = Rig::new(case, None, [10_000, 10_015, 10_030]);
        rig.staggered();
        let part = rig
            .read(0..5)
            .await
            .unwrap_or_else(|e| panic!("{:?}: {e:?}", case.class));
        assert_eq!(part.segments, rig.staggered_segments(), "{:?}", case.class);
    }
}

#[tokio::test]
async fn a_join_off_in_price_refuses_seam() {
    // The best ranked 0.3% under the middle at their join; the worst agrees
    // with the middle.
    for case in cases() {
        let class = case.class;
        let rig = Rig::new(case, None, [10_000, 10_030, 10_030]);
        rig.staggered();
        let refused = rig
            .read(0..5)
            .await
            .expect_err(&format!("{class:?}: the seam refuses"));
        let ReadError::Seam { providers, at, .. } = &refused else {
            panic!("{class:?}: {refused:?}");
        };
        assert_eq!(providers, &[case.members[0], case.members[1]], "{class:?}");
        assert_eq!(*at, rig.close(2), "{class:?}");
    }
}

#[tokio::test]
async fn a_non_equity_read_ignores_the_adjustment_asked() {
    for case in cases()
        .iter()
        .filter(|c| c.class != InstrumentClass::Equity)
    {
        let class = case.class;
        let base = Rig::new(case, None, NEAR);
        base.staggered();
        let expected = base.read(0..5).await.expect("unasked");
        for adjustment in ADJUSTMENTS {
            let rig = Rig::new(case, Some(adjustment), NEAR);
            rig.staggered();
            assert_eq!(
                rig.order(),
                case.members,
                "{class:?} {adjustment:?}: members"
            );
            let part = rig
                .read(0..5)
                .await
                .unwrap_or_else(|e| panic!("{class:?} {adjustment:?}: {e:?}"));
            assert_eq!(times(&part), times(&expected), "{class:?} {adjustment:?}");
            assert_eq!(closes(&part), closes(&expected), "{class:?} {adjustment:?}");
            assert_eq!(part.segments, expected.segments, "{class:?} {adjustment:?}");
        }
    }
}

/// The same series, held on each provider's own basis, answer a read asking
/// another as they answer one asking none.
#[tokio::test]
async fn a_non_equity_read_asking_a_basis_reads_the_series_held() {
    for case in cases()
        .iter()
        .filter(|c| c.class != InstrumentClass::Equity)
    {
        let base = Rig::new(case, None, NEAR);
        base.staggered();
        let expected = base.read(0..5).await.expect("unasked");
        for adjustment in ADJUSTMENTS {
            let rig = Rig::new(case, Some(adjustment), NEAR).stored_on(None);
            rig.staggered();
            let part = rig
                .read(0..5)
                .await
                .unwrap_or_else(|e| panic!("{:?} {adjustment:?}: {e:?}", case.class));
            assert_eq!(
                part.segments, expected.segments,
                "{:?} {adjustment:?}",
                case.class
            );
        }
    }
}

/// The best ranked is rate limited asking its gap: the middle member fills it.
#[tokio::test]
async fn a_rate_limited_members_gap_is_filled_by_the_next() {
    for case in cases() {
        let class = case.class;
        let rig = Rig::new(case, None, NEAR);
        rig.hold(2, 0..1);
        rig.hold(0, 4..5);
        rig.tapes[0].limited.store(true, Ordering::Relaxed);
        let g = rig.get(0..5);
        let answer = rig
            .hub
            .get(&g, &Policy::default(), rig.now())
            .await
            .unwrap_or_else(|e| panic!("{class:?}: {e:?}"))
            .expect("rows, no miss");
        assert!(answer.missing.is_empty(), "{class:?}: {:?}", answer.missing);
        let [part] = answer.parts.as_slice() else {
            panic!("{class:?}: {answer:?}");
        };
        assert_eq!(times(part), rig.minutes(0..5), "{class:?}");
        let owner = |day: usize| match day {
            0 => 2,
            4 => 0,
            _ => 1,
        };
        assert_eq!(closes(part), served_by(&rig, part, owner), "{class:?}");
        let [worst, middle, best] = [2, 1, 0].map(|i| rig.case.members[i]);
        assert_eq!(
            part.segments,
            [
                segment(worst, rig.open(0), rig.close(0)),
                segment(middle, rig.close(0), rig.open(4)),
                segment(best, rig.open(4), rig.close(4)),
            ],
            "{class:?}"
        );
        assert_eq!(rig.tapes[0].asked().len(), 1, "{class:?}: asked once");
    }
}

/// The best ranked answers empty between two days the middle holds: where the
/// class has no session (an equity's night and weekend, Globex's halt and
/// weekend) that is no span to ask the others for; crypto never closes.
#[tokio::test]
async fn a_closed_stretch_answered_empty_passes_nothing_on() {
    for case in cases() {
        let class = case.class;
        let mut closed = 0;
        for n in 0..4 {
            let rig = Rig::with(case, None, NEAR, Some(0));
            let gap = (rig.close(n), rig.open(n + 1));
            if gap.0 >= gap.1 {
                continue;
            }
            closed += 1;
            rig.hold(1, n..n + 1);
            rig.hold(1, n + 1..n + 2);
            let part = rig
                .read(n..n + 2)
                .await
                .unwrap_or_else(|e| panic!("{class:?} {gap:?}: {e:?}"));
            assert_eq!(times(&part), rig.minutes(n..n + 2), "{class:?} {gap:?}");
            assert_eq!(
                part.segments,
                [segment(case.members[1], rig.open(n), rig.close(n + 1))],
                "{class:?} {gap:?}"
            );
            assert_eq!(rig.tapes[0].asked(), [gap], "{class:?}");
            for i in [1, 2] {
                let asked = rig.tapes[i].asked();
                assert!(asked.is_empty(), "{class:?} {gap:?}: member {i}: {asked:?}");
            }
        }
        assert_eq!(
            closed == 0,
            class == InstrumentClass::Crypto,
            "{class:?}: {closed} closed stretches"
        );
    }
}

/// The best ranked answers empty for a whole day the class has a session in,
/// each fixture day in turn (a crypto weekend's among them): the next member
/// is asked and its bars answer, and the next read asks neither again.
#[tokio::test]
async fn a_session_answered_empty_passes_on() {
    for case in cases() {
        let class = case.class;
        for n in 0..5 {
            let rig = Rig::with(case, None, NEAR, Some(0));
            let part = rig
                .read(n..n + 1)
                .await
                .unwrap_or_else(|e| panic!("{class:?} day {n}: {e:?}"));
            assert_eq!(times(&part), rig.minutes(n..n + 1), "{class:?} day {n}");
            assert_eq!(
                part.segments,
                [segment(case.members[1], rig.open(n), rig.close(n))],
                "{class:?} day {n}"
            );
            let asked = || [0, 1, 2].map(|i| rig.tapes[i].asked().len());
            assert_eq!(asked(), [1, 1, 0], "{class:?} day {n}");
            rig.read(n..n + 1).await.expect("the store's");
            assert_eq!(asked(), [1, 1, 0], "{class:?} day {n}: again");
        }
    }
}
