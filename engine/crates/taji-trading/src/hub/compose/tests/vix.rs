//! A long `index:$VIX` 5m read composed past Schwab's 48-day minutes: the
//! deeper member (Massive, Databento) fills from its declared floor, joined
//! on price alone, since an index's bars carry no volume.

use taji_brokerage::calendar;

use super::*;

const VIX: &str = "index:$VIX";
/// Each spelling of the same index, read as one series.
const SPELLINGS: [&str; 3] = ["index:VIX", "index:VIX.X", "index:$VIX.X"];

/// `p`'s declared first index minute: the vendor's published history start.
fn floor(p: ProviderId) -> i64 {
    let depth = super::super::bars_cap(p)
        .and_then(|cap| cap.depth(InstrumentClass::Index, Interval::OneMinute));
    match depth {
        Some(Depth::Since(first)) => first,
        other => panic!("{p:?} declares no first index minute: {other:?}"),
    }
}

/// VIX's 5-minute marks of each session in `[from, to)` at `price`, no volume.
fn vix(from: i64, to: i64, price: Decimal) -> Vec<OHLCV> {
    let day = |t: i64| {
        jiff::Timestamp::from_second(t)
            .expect("an instant")
            .in_tz("America/New_York")
            .expect("ET")
            .date()
    };
    let mut date = day(from);
    let mut bars = Vec::new();
    while date <= day(to) {
        if let Some(session) = calendar::us_session(InstrumentClass::Index, "$VIX", date) {
            let (open, close) = (session.open.as_second(), session.close.as_second());
            bars.extend(
                (open.max(from)..close.min(to))
                    .step_by(300)
                    .map(|time| OHLCV {
                        time,
                        open: price,
                        high: price,
                        low: price,
                        close: price,
                        volume: Decimal::ZERO,
                        ..OHLCV::default()
                    }),
            );
        }
        date = date.tomorrow().expect("a date");
    }
    bars
}

struct Rig {
    hub: Arc<Hub>,
    schwab: Arc<Tape>,
    deeper: (ProviderId, Arc<Tape>),
    /// Seventy days past the deeper floor: Schwab's 48 days start 22 days in.
    now: i64,
    _tmp: tempfile::TempDir,
}

impl Rig {
    /// Schwab, real-time, and `deeper` serving every VIX bar from a week
    /// before `deeper`'s floor, at 20 and `price`.
    fn new(deeper: ProviderId, price: Decimal) -> Self {
        let now = floor(deeper) + 70 * DAY;
        let from = floor(deeper) - 7 * DAY;
        let (tmp, store) = store();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        hub.clock_at(now);
        let schwab = Tape::holding(vix(from, now, Decimal::from(20)));
        let tape = Tape::holding(vix(from, now, price));
        hub.seat(taji_schwab::provider(), schwab.clone());
        // Real-time, as its bind's probe measures it: Schwab ranks first.
        hub.seat_grants(
            taji_schwab::provider(),
            BTreeMap::from([(
                InstrumentClass::Index,
                Some(ClassGrant {
                    access: Some(Access::Realtime),
                    ..ClassGrant::default()
                }),
            )]),
        );
        hub.seat(deeper, tape.clone());
        *lock(&hub.wanted) = vec![taji_schwab::provider(), deeper];
        Self {
            hub,
            schwab,
            deeper: (deeper, tape),
            now,
            _tmp: tmp,
        }
    }

    fn get(&self, item: &str) -> Get {
        Get {
            timeframe: Some(Timeframe::FiveMinute),
            from: Some(floor(self.deeper.0) - 7 * DAY),
            ..Get::new(
                DataProduct::Bars,
                vec![item.parse().expect("an item")],
                self.now,
            )
        }
    }

    /// Bought where the member is metered (Databento).
    async fn read(&self, item: &str) -> Result<Part, ReadError> {
        let policy = Policy {
            buy: true,
            ..Policy::default()
        };
        let answer = self.hub.get(&self.get(item), &policy, self.now).await;
        self.hub.store.settled().expect("landed");
        super::super::super::sole_part(Ok(answer?.expect("rows, no miss")))
    }

    fn asked(&self) -> [usize; 2] {
        [self.schwab.asked().len(), self.deeper.1.asked().len()]
    }
}

/// 0.1% apart, every bar volumeless: Schwab serves its 48 days, the deeper
/// member the span before back to its floor and nothing earlier, and every
/// spelling of VIX reads that one series off the store.
#[tokio::test]
async fn a_long_vix_read_composes_from_the_deeper_member_past_schwabs_floor() {
    for deeper in [taji_massive::provider(), taji_databento::provider()] {
        let rig = Rig::new(deeper, Decimal::new(2002, 2));
        let schwab = taji_schwab::provider();
        assert_eq!(
            member_order_at(&rig.hub, &rig.get(VIX), rig.now),
            [schwab, deeper],
            "{deeper:?}"
        );
        let part = rig.read(VIX).await.unwrap_or_else(|e| panic!("{e:?}"));
        let first = floor(deeper);
        let shallow = rig.now - 48 * DAY;
        let held = vix(first, rig.now, Decimal::ZERO);
        assert_eq!(
            times(&part),
            held.iter().map(|bar| bar.time).collect::<Vec<_>>(),
            "{deeper:?}: from the floor on, nothing before"
        );
        let [early, late] = part.segments.as_slice() else {
            panic!("{deeper:?}: {:?}", part.segments);
        };
        assert_eq!((early.provider, late.provider), (deeper, schwab));
        assert!(early.from_utc >= first, "{deeper:?}: {early:?}");
        assert!(late.from_utc >= shallow, "{deeper:?}: {late:?}");
        let join = late.from_utc;
        let rows = part
            .rows
            .batch()
            .map(taji_brokerage::read::ohlcv)
            .unwrap_or_default();
        assert!(
            rows.iter().all(|bar| bar.close
                == if bar.time < join {
                    Decimal::new(2002, 2)
                } else {
                    Decimal::from(20)
                }),
            "{deeper:?}: each bar its own member's"
        );
        let asked = rig.deeper.1.asked();
        assert!(
            asked.iter().all(|&(from, _)| from >= first),
            "{deeper:?} asked before its floor: {asked:?}"
        );
        let before = rig.asked();
        for spelling in SPELLINGS {
            let again = rig.read(spelling).await.expect("the store's");
            assert_eq!(times(&again), times(&part), "{spelling}");
            assert_eq!(again.segments, part.segments, "{spelling}");
        }
        assert_eq!(rig.asked(), before, "{deeper:?}: no spelling asked again");
    }
}

/// The deeper member 1% off Schwab across every volumeless bar: the join
/// refuses on price.
#[tokio::test]
async fn a_vix_join_off_in_price_refuses_seam() {
    for deeper in [taji_massive::provider(), taji_databento::provider()] {
        let rig = Rig::new(deeper, Decimal::new(2020, 2));
        let refused = rig.read(VIX).await.expect_err("1% apart");
        let ReadError::Seam {
            providers, reason, ..
        } = &refused
        else {
            panic!("{deeper:?}: {refused:?}");
        };
        assert_eq!(providers, &[taji_schwab::provider(), deeper]);
        assert!(reason.contains("1.000% in price"), "{deeper:?}: {reason}");
    }
}
