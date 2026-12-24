//! The tape studies: each judges the sided prints one at a time against a threshold, automatic or fixed, and returns a [`Mark`] where one holds. A print of unknown side is in no study.

use std::collections::{BTreeMap, VecDeque};

use taji_sdk::Decimal;

use taji_sdk::{Map, Words};

use crate::Prints;
pub use crate::{AbsorptionWords, LargeWords as BurstsWords, SweepsWords};

/// Samples an automatic threshold needs before it marks anything.
const MIN_SAMPLES: usize = 30;

/// Each study's words at the manifest's defaults.
macro_rules! defaults {
    ($($words:ty),*) => {$(
        impl Default for $words {
            fn default() -> Self {
                <$words>::parse(&Map::new()).expect("every word has a default")
            }
        }
    )*};
}
defaults!(AbsorptionWords, SweepsWords, BurstsWords);

/// One study's event.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub ts_ms: i64,
    pub price: Decimal,
    pub size: f64,
    pub side: i64,
    /// The threshold `size` met.
    pub threshold: f64,
    pub from_price: Option<Decimal>,
    pub prices: Option<i64>,
    pub prints: Option<i64>,
}

impl From<Mark> for crate::Absorption {
    fn from(m: Mark) -> Self {
        crate::Absorption {
            ts_utc: m.ts_ms.div_euclid(1000),
            ts_ms: m.ts_ms,
            price: m.price,
            size: m.size,
            side: m.side,
            threshold: m.threshold,
        }
    }
}

impl From<Mark> for crate::Sweeps {
    fn from(m: Mark) -> Self {
        crate::Sweeps {
            ts_utc: m.ts_ms.div_euclid(1000),
            ts_ms: m.ts_ms,
            price: m.price,
            size: m.size,
            side: m.side,
            from_price: m.from_price.expect("a sweep's mark has its first price"),
            prices: m.prices.expect("a sweep's mark has its price count"),
            threshold: m.threshold,
        }
    }
}

impl From<Mark> for crate::Large {
    fn from(m: Mark) -> Self {
        crate::Large {
            ts_utc: m.ts_ms.div_euclid(1000),
            ts_ms: m.ts_ms,
            price: m.price,
            size: m.size,
            side: m.side,
            prints: m.prints.expect("a burst's mark has its print count"),
            threshold: m.threshold,
        }
    }
}

/// A study's threshold: `fixed` where above 0, else the mean plus `sd_mult` population standard deviations of the samples of the last `sd_minutes` minutes.
#[derive(Debug)]
pub struct Auto {
    span_ms: i64,
    mult: f64,
    fixed: f64,
    samples: VecDeque<(i64, f64)>,
    sum: f64,
    squares: f64,
}

impl Auto {
    pub fn new(sd_minutes: i64, sd_mult: f64, fixed: f64) -> Self {
        Auto {
            span_ms: sd_minutes * 60_000,
            mult: sd_mult,
            fixed,
            samples: VecDeque::new(),
            sum: 0.0,
            squares: 0.0,
        }
    }

    /// A sample complete at `at_ms`; samples come in time order.
    pub fn sample(&mut self, at_ms: i64, x: f64) {
        if self.fixed > 0.0 {
            return;
        }
        self.samples.push_back((at_ms, x));
        self.sum += x;
        self.squares += x * x;
    }

    /// The threshold a print at `at_ms` is judged by; `None` under 30 samples or at 0.
    pub fn threshold(&mut self, at_ms: i64) -> Option<f64> {
        if self.fixed > 0.0 {
            return Some(self.fixed);
        }
        while let Some(&(t, x)) = self.samples.front() {
            if t > at_ms - self.span_ms {
                break;
            }
            self.samples.pop_front();
            self.sum -= x;
            self.squares -= x * x;
        }
        if self.samples.is_empty() {
            // Running sums drift; an empty set resets them exactly.
            (self.sum, self.squares) = (0.0, 0.0);
        }
        let n = self.samples.len();
        if n < MIN_SAMPLES {
            return None;
        }
        let mean = self.sum / n as f64;
        let sd = (self.squares / n as f64 - mean * mean).max(0.0).sqrt();
        Some(mean + self.mult * sd).filter(|&t| t > 0.0)
    }
}

/// Tumbling windows on the UTC grid summing each side's traded size; each closed window is two samples, its buy size and its sell size, and a silent one two zeros.
#[derive(Debug)]
pub struct Windows {
    len: i64,
    /// The open window's start, its buy size and its sell size.
    open: Option<(i64, f64, f64)>,
}

impl Windows {
    pub fn new(window_s: f64) -> Self {
        Windows {
            len: ms(window_s),
            open: None,
        }
    }

    /// Adds a sided print, first sampling into `auto` every window it closes.
    pub fn add(&mut self, p: &Prints, auto: &mut Auto) {
        let start = p.ts_ms.div_euclid(self.len) * self.len;
        let (at, buy, sell) = match self.open {
            Some((at, buy, sell)) if at == start => (at, buy, sell),
            Some((at, buy, sell)) => {
                auto.sample(at + self.len, buy);
                auto.sample(at + self.len, sell);
                // Silent windows ending before `auto`'s span of this print would be dropped unread.
                let horizon = (start - auto.span_ms).div_euclid(self.len) * self.len;
                let mut silent = (at + self.len).max(horizon);
                while silent < start {
                    auto.sample(silent + self.len, 0.0);
                    auto.sample(silent + self.len, 0.0);
                    silent += self.len;
                }
                (start, 0.0, 0.0)
            }
            None => (start, 0.0, 0.0),
        };
        self.open = Some(match p.side {
            1 => (at, buy + p.size, sell),
            _ => (at, buy, sell + p.size),
        });
    }
}

/// A study's words in milliseconds, at least 1.
fn ms(seconds: f64) -> i64 {
    ((seconds * 1000.0).round() as i64).max(1)
}

/// Size traded into one price that held: per price and aggressor side, the prints of the last `window_s` seconds; a trade through the price empties it.
#[derive(Debug)]
pub struct Absorption {
    len: i64,
    auto: Auto,
    windows: Windows,
    /// Buy aggressors' prints by price, then sell aggressors'.
    buys: BTreeMap<Decimal, VecDeque<(i64, f64)>>,
    sells: BTreeMap<Decimal, VecDeque<(i64, f64)>>,
}

impl Absorption {
    pub fn new(words: &AbsorptionWords) -> Self {
        Absorption {
            len: ms(words.window_s),
            auto: Auto::new(words.sd_minutes, words.sd_mult, words.min_volume),
            windows: Windows::new(words.window_s),
            buys: BTreeMap::new(),
            sells: BTreeMap::new(),
        }
    }

    /// Judges a print; a mark is of the passive side, and empties its entry.
    pub fn take(&mut self, p: &Prints) -> Option<Mark> {
        if !matches!(p.side, 1 | -1) {
            return None;
        }
        self.windows.add(p, &mut self.auto);
        let horizon = p.ts_ms - self.len;
        let fresh = |q: &VecDeque<(i64, f64)>| q.back().is_some_and(|&(t, _)| t > horizon);
        // An entry whose prints have all aged out is dropped too: it would be emptied on its next print.
        self.buys.retain(|&price, q| price >= p.price && fresh(q));
        self.sells.retain(|&price, q| price <= p.price && fresh(q));
        let entries = if p.side == 1 {
            &mut self.buys
        } else {
            &mut self.sells
        };
        let entry = entries.entry(p.price).or_default();
        entry.push_back((p.ts_ms, p.size));
        while entry.front().is_some_and(|&(t, _)| t <= horizon) {
            entry.pop_front();
        }
        let size: f64 = entry.iter().map(|e| e.1).sum();
        let threshold = self.auto.threshold(p.ts_ms)?;
        if size < threshold {
            return None;
        }
        entries.remove(&p.price);
        Some(Mark {
            ts_ms: p.ts_ms,
            price: p.price,
            size,
            side: -p.side,
            threshold,
            from_price: None,
            prices: None,
            prints: None,
        })
    }
}

/// One side taking successive prices fast: per aggressor side, the prints of the last `window_s` seconds whose prices never retreat.
#[derive(Debug)]
pub struct Sweeps {
    len: i64,
    prices: i64,
    auto: Auto,
    windows: Windows,
    /// Buy aggressors' run, then sell aggressors'.
    buys: VecDeque<(i64, Decimal, f64)>,
    sells: VecDeque<(i64, Decimal, f64)>,
}

impl Sweeps {
    pub fn new(words: &SweepsWords) -> Self {
        Sweeps {
            len: ms(words.window_s),
            prices: words.prices,
            auto: Auto::new(words.sd_minutes, words.sd_mult, words.min_volume),
            windows: Windows::new(words.window_s),
            buys: VecDeque::new(),
            sells: VecDeque::new(),
        }
    }

    /// Judges a print; a mark empties its side's run.
    pub fn take(&mut self, p: &Prints) -> Option<Mark> {
        if !matches!(p.side, 1 | -1) {
            return None;
        }
        self.windows.add(p, &mut self.auto);
        let horizon = p.ts_ms - self.len;
        let run = if p.side == 1 {
            &mut self.buys
        } else {
            &mut self.sells
        };
        // A run's prices are monotone, so its last print is its furthest.
        let retreats = run.back().is_some_and(|&(_, last, _)| {
            if p.side == 1 {
                p.price < last
            } else {
                p.price > last
            }
        });
        if retreats {
            run.clear();
        }
        while run.front().is_some_and(|&(t, _, _)| t <= horizon) {
            run.pop_front();
        }
        run.push_back((p.ts_ms, p.price, p.size));
        let mut distinct = 1;
        for (a, b) in run.iter().zip(run.iter().skip(1)) {
            distinct += i64::from(a.1 != b.1);
        }
        if distinct < self.prices {
            return None;
        }
        let size: f64 = run.iter().map(|e| e.2).sum();
        let threshold = self.auto.threshold(p.ts_ms)?;
        if size < threshold {
            return None;
        }
        let from_price = run.front().map(|e| e.1);
        run.clear();
        Some(Mark {
            ts_ms: p.ts_ms,
            price: p.price,
            size,
            side: p.side,
            threshold,
            from_price,
            prices: Some(distinct),
            prints: None,
        })
    }
}

/// A run of same-side prints standing for one aggressor's order.
#[derive(Debug)]
struct Burst {
    side: i64,
    first_ms: i64,
    last_ms: i64,
    /// When the last print was received: the stream's clock is a receipt clock.
    last_received_ms: i64,
    last_price: Decimal,
    size: f64,
    prints: i64,
}

/// A same-side burst as one order: consecutive prints of one side, each within `gap_ms` of the one before and never retreating in price. Each closed burst is a sample and, at the threshold, a mark.
#[derive(Debug)]
pub struct Bursts {
    gap: i64,
    single: bool,
    auto: Auto,
    open: Option<Burst>,
}

impl Bursts {
    pub fn new(words: &BurstsWords) -> Self {
        Bursts {
            gap: words.gap_ms,
            single: words.single,
            auto: Auto::new(words.sd_minutes, words.sd_mult, words.min_volume),
            open: None,
        }
    }

    /// Takes a print received the instant it printed, as a replay is.
    pub fn take(&mut self, p: &Prints) -> Option<Mark> {
        self.take_received(p, p.ts_ms)
    }

    /// Takes a print received at `received_ms`; the mark is of the burst it closed, if any.
    pub fn take_received(&mut self, p: &Prints, received_ms: i64) -> Option<Mark> {
        if !matches!(p.side, 1 | -1) {
            return self.close();
        }
        let next = Burst {
            side: p.side,
            first_ms: p.ts_ms,
            last_ms: p.ts_ms,
            last_received_ms: received_ms,
            last_price: p.price,
            size: p.size,
            prints: 1,
        };
        if self.single {
            return self.judge(next);
        }
        if let Some(b) = &mut self.open {
            let retreats = if p.side == 1 {
                p.price < b.last_price
            } else {
                p.price > b.last_price
            };
            if b.side == p.side && p.ts_ms - b.last_ms <= self.gap && !retreats {
                b.last_ms = p.ts_ms;
                b.last_received_ms = received_ms;
                b.last_price = p.price;
                b.size += p.size;
                b.prints += 1;
                return None;
            }
        }
        let closed = self.close();
        self.open = Some(next);
        closed
    }

    /// The stream's receipt clock at `now_ms`: closes a burst received more than `gap_ms` before it.
    pub fn clock(&mut self, now_ms: i64) -> Option<Mark> {
        if self.open.as_ref()?.last_received_ms + self.gap < now_ms {
            return self.close();
        }
        None
    }

    fn close(&mut self) -> Option<Mark> {
        let burst = self.open.take()?;
        self.judge(burst)
    }

    /// Judges a closed burst against the bursts before it, then adds it to them.
    fn judge(&mut self, b: Burst) -> Option<Mark> {
        let threshold = self.auto.threshold(b.last_ms);
        self.auto.sample(b.last_ms, b.size);
        let threshold = threshold?;
        if b.size < threshold {
            return None;
        }
        Some(Mark {
            ts_ms: b.first_ms,
            price: b.last_price,
            size: b.size,
            side: b.side,
            threshold,
            from_price: None,
            prices: None,
            prints: Some(b.prints),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn print(ts_ms: i64, cents: i64, size: f64, side: i64) -> Prints {
        Prints {
            ts_utc: ts_ms.div_euclid(1000),
            ts_ms,
            price: Decimal::new(cents, 2),
            size,
            side,
        }
    }

    fn fixed(min_volume: f64) -> Absorption {
        Absorption::new(&AbsorptionWords {
            min_volume,
            ..AbsorptionWords::default()
        })
    }

    fn marks(study: &mut Absorption, tape: &[Prints]) -> Vec<Mark> {
        tape.iter().filter_map(|p| study.take(p)).collect()
    }

    #[test]
    fn a_threshold_is_the_mean_plus_k_population_sds_of_the_last_minutes_thirty_samples() {
        let mut auto = Auto::new(1, 2.0, 0.0);
        for i in 0..30 {
            auto.sample(i, 1000.0);
        }
        for i in 0..30 {
            auto.sample(50_000 + i, if i % 2 == 0 { 1.0 } else { 3.0 });
        }
        // The first 30 are over a minute before; the rest have mean 2 and population sd 1.
        let t = auto.threshold(100_000).unwrap();
        assert!((t - 4.0).abs() < 1e-9, "{t}");

        let mut auto = Auto::new(10, 2.0, 0.0);
        for i in 0..29 {
            auto.sample(i, 5.0);
        }
        assert_eq!(auto.threshold(100), None, "29 samples");
        auto.sample(29, 5.0);
        let t = auto.threshold(100).unwrap();
        assert!((t - 5.0).abs() < 1e-9, "30 samples: {t}");
    }

    #[test]
    fn a_silent_window_is_two_zero_samples() {
        let mut auto = Auto::new(10, 2.0, 0.0);
        let mut windows = Windows::new(1.0);
        windows.add(&print(500, 10000, 4.0, 1), &mut auto);
        windows.add(&print(3_200, 10000, 1.0, -1), &mut auto);
        let samples: Vec<_> = auto.samples.iter().copied().collect();
        assert_eq!(
            samples,
            [
                (1000, 4.0),
                (1000, 0.0),
                (2000, 0.0),
                (2000, 0.0),
                (3000, 0.0),
                (3000, 0.0),
            ]
        );
    }

    #[test]
    fn a_fixed_min_volume_marks_from_the_first_print() {
        let mut study = fixed(5.0);
        let mark = study.take(&print(1_000, 10000, 5.0, -1)).unwrap();
        assert_eq!((mark.size, mark.threshold), (5.0, 5.0));
    }

    #[test]
    fn size_into_a_price_that_holds_is_one_mark_of_the_passive_side() {
        let mut study = fixed(10.0);
        let got = marks(
            &mut study,
            &[
                print(1_000, 10000, 4.0, -1),
                print(1_500, 10001, 1.0, 1),
                print(2_000, 10000, 4.0, -1),
                print(2_500, 10000, 4.0, -1),
            ],
        );
        assert_eq!(
            got,
            [Mark {
                ts_ms: 2_500,
                price: Decimal::new(10000, 2),
                size: 12.0,
                side: 1,
                threshold: 10.0,
                from_price: None,
                prices: None,
                prints: None,
            }]
        );
    }

    #[test]
    fn a_trade_through_the_price_empties_it() {
        let mut study = fixed(10.0);
        let got = marks(
            &mut study,
            &[
                print(1_000, 10000, 6.0, -1),
                print(1_100, 9999, 1.0, -1),
                print(1_200, 10000, 6.0, -1),
            ],
        );
        assert_eq!(got, []);
        let mut held = fixed(10.0);
        let got = marks(
            &mut held,
            &[print(1_000, 10000, 6.0, -1), print(1_200, 10000, 6.0, -1)],
        );
        assert_eq!(got.len(), 1);
    }

    #[test]
    fn a_print_is_in_one_mark_at_most() {
        let mut study = fixed(10.0);
        let got = marks(
            &mut study,
            &[
                print(1_000, 10000, 6.0, 1),
                print(1_100, 10000, 6.0, 1),
                print(1_200, 10000, 6.0, 1),
                print(1_300, 10000, 6.0, 1),
            ],
        );
        let at: Vec<_> = got.iter().map(|m| (m.ts_ms, m.size, m.side)).collect();
        assert_eq!(at, [(1_100, 12.0, -1), (1_300, 12.0, -1)]);
    }

    #[test]
    fn a_later_print_changes_no_earlier_mark() {
        // An automatic study on a tape of quiet seconds and a burst of selling into one price.
        let mut tape = vec![];
        for s in 0..200 {
            tape.push(print(s * 1000 + 100, 10000 + s % 3, 2.0, 1));
            tape.push(print(s * 1000 + 600, 10000 - s % 3, 2.0, -1));
        }
        for i in 0..10 {
            tape.push(print(200_000 + i * 100, 10000, 20.0, -1));
        }
        let early = marks(&mut Absorption::new(&AbsorptionWords::default()), &tape);
        assert!(!early.is_empty());
        let mut longer = tape.clone();
        longer.extend((0..50).map(|i| print(201_000 + i * 50, 10010, 500.0, 1)));
        let all = marks(&mut Absorption::new(&AbsorptionWords::default()), &longer);
        assert_eq!(all[..early.len()], early[..]);
    }

    fn sweeps(min_volume: f64) -> Sweeps {
        Sweeps::new(&SweepsWords {
            min_volume,
            ..SweepsWords::default()
        })
    }

    fn sweep_marks(study: &mut Sweeps, tape: &[Prints]) -> Vec<Mark> {
        tape.iter().filter_map(|p| study.take(p)).collect()
    }

    #[test]
    fn three_rising_prices_in_a_second_over_the_threshold_is_a_buy_sweep() {
        let mut study = sweeps(10.0);
        let got = sweep_marks(
            &mut study,
            &[
                print(1_000, 10000, 4.0, 1),
                print(1_200, 10001, 4.0, 1),
                print(1_400, 10001, 1.0, 1),
                print(1_600, 10002, 4.0, 1),
            ],
        );
        assert_eq!(
            got,
            [Mark {
                ts_ms: 1_600,
                price: Decimal::new(10002, 2),
                size: 13.0,
                side: 1,
                threshold: 10.0,
                from_price: Some(Decimal::new(10000, 2)),
                prices: Some(3),
                prints: None,
            }]
        );
        // The run is emptied: the next print starts a new one.
        assert_eq!(study.take(&print(1_700, 10003, 20.0, 1)), None);
        let sell = sweep_marks(
            &mut sweeps(10.0),
            &[
                print(1_000, 10002, 4.0, -1),
                print(1_100, 10001, 4.0, -1),
                print(1_200, 10000, 4.0, -1),
            ],
        );
        assert_eq!((sell[0].side, sell[0].price), (-1, Decimal::new(10000, 2)));
        // A run older than the window has left.
        let slow = sweep_marks(
            &mut sweeps(10.0),
            &[
                print(1_000, 10000, 4.0, 1),
                print(1_600, 10001, 4.0, 1),
                print(2_200, 10002, 4.0, 1),
            ],
        );
        assert_eq!(slow, []);
    }

    #[test]
    fn a_sweep_is_three_prices_with_no_retreat_whatever_the_other_side_prints() {
        let sweep = (1, 12.0, Some(3), Some(Decimal::new(10000, 2)));
        for (case, min_volume, tape, count) in [
            (
                "two prices",
                1.0,
                vec![
                    print(1_000, 10000, 40.0, 1),
                    print(1_100, 10001, 40.0, 1),
                    print(1_200, 10001, 40.0, 1),
                ],
                0,
            ),
            (
                "two prices since the retreat",
                1.0,
                vec![
                    print(1_000, 10000, 4.0, 1),
                    print(1_100, 10001, 4.0, 1),
                    print(1_200, 10000, 4.0, 1),
                    print(1_300, 10001, 4.0, 1),
                ],
                0,
            ),
            (
                "three prices since the retreat",
                1.0,
                vec![
                    print(1_000, 10000, 4.0, 1),
                    print(1_100, 10001, 4.0, 1),
                    print(1_200, 10000, 4.0, 1),
                    print(1_300, 10001, 4.0, 1),
                    print(1_400, 10002, 4.0, 1),
                ],
                1,
            ),
            (
                "the other side's prints between, and one of no side after",
                10.0,
                vec![
                    print(1_000, 10000, 4.0, 1),
                    print(1_100, 10001, 4.0, -1),
                    print(1_200, 10001, 4.0, 1),
                    print(1_300, 9999, 4.0, -1),
                    print(1_400, 10002, 4.0, 1),
                    print(1_500, 10002, 4.0, 0),
                ],
                1,
            ),
        ] {
            let got: Vec<_> = sweep_marks(&mut sweeps(min_volume), &tape)
                .iter()
                .map(|m| (m.side, m.size, m.prices, m.from_price))
                .collect();
            assert_eq!(got, vec![sweep; count], "{case}");
        }
    }

    fn bursts(min_volume: f64, single: bool) -> Bursts {
        Bursts::new(&BurstsWords {
            min_volume,
            single,
            ..BurstsWords::default()
        })
    }

    fn burst_marks(study: &mut Bursts, tape: &[Prints]) -> Vec<Mark> {
        tape.iter().filter_map(|p| study.take(p)).collect()
    }

    #[test]
    fn fills_a_millisecond_apart_on_one_side_are_one_trade() {
        let mut study = bursts(10.0, false);
        let mut got = burst_marks(
            &mut study,
            &[
                print(1_000, 10000, 4.0, 1),
                print(1_001, 10001, 4.0, 1),
                print(1_002, 10001, 4.0, 1),
                print(1_100, 10002, 1.0, 1),
            ],
        );
        got.extend(study.clock(1_200));
        let big = Mark {
            ts_ms: 1_000,
            price: Decimal::new(10001, 2),
            size: 12.0,
            side: 1,
            threshold: 10.0,
            from_price: None,
            prices: None,
            prints: Some(3),
        };
        assert_eq!(got, [big]);
    }

    #[test]
    fn the_other_side_closes_a_burst() {
        let mut study = bursts(5.0, false);
        let got = burst_marks(
            &mut study,
            &[
                print(1_000, 10000, 4.0, 1),
                print(1_001, 10000, 4.0, 1),
                print(1_001, 10000, 9.0, -1),
            ],
        );
        assert_eq!((got.len(), got[0].size, got[0].side), (1, 8.0, 1));
        // An unknown side and a retreating price close one too, and are no burst.
        let got = burst_marks(
            &mut bursts(5.0, false),
            &[print(1_000, 10000, 6.0, 1), print(1_001, 10000, 6.0, 0)],
        );
        assert_eq!(got.len(), 1);
        let got = burst_marks(
            &mut bursts(5.0, false),
            &[print(1_000, 10001, 3.0, 1), print(1_001, 10000, 3.0, 1)],
        );
        assert_eq!(got, []);
    }

    #[test]
    fn the_clock_closes_a_quiet_burst() {
        let mut study = bursts(5.0, false);
        assert_eq!(study.take(&print(1_000, 10000, 6.0, -1)), None);
        assert_eq!(study.clock(1_001), None);
        let mark = study.clock(1_002).unwrap();
        assert_eq!((mark.ts_ms, mark.size, mark.side), (1_000, 6.0, -1));
        assert_eq!(study.clock(5_000), None);
    }

    #[test]
    fn a_burst_received_in_two_batches_closes_on_the_receipt_clock() {
        let mut study = bursts(10.0, false);
        // Received 50 ms after it printed; the batch's clock runs at its receipt.
        assert_eq!(
            study.take_received(&print(1_000, 10000, 6.0, 1), 1_050),
            None
        );
        assert_eq!(study.clock(1_050), None);
        assert_eq!(
            study.take_received(&print(1_001, 10001, 6.0, 1), 1_052),
            None
        );
        assert_eq!(study.clock(1_052), None);
        assert_eq!(study.clock(1_053), None);
        let mark = study.clock(1_054).unwrap();
        assert_eq!(
            (mark.ts_ms, mark.size, mark.side, mark.prints),
            (1_000, 12.0, 1, Some(2))
        );
    }

    #[test]
    fn single_judges_each_print() {
        let mut study = bursts(5.0, true);
        let got = burst_marks(
            &mut study,
            &[
                print(1_000, 10000, 4.0, 1),
                print(1_000, 10000, 4.0, 1),
                print(1_001, 10000, 6.0, 1),
                print(1_002, 10000, 6.0, 0),
            ],
        );
        assert_eq!(got.len(), 1);
        assert_eq!(
            (got[0].ts_ms, got[0].size, got[0].prints),
            (1_001, 6.0, Some(1))
        );
        assert_eq!(study.clock(9_000), None);
    }

    #[test]
    fn a_burst_is_judged_by_the_bursts_before_it() {
        let mut study = bursts(0.0, false);
        let mut tape: Vec<Prints> = (0..40)
            .map(|i| print(i * 100, 10000, if i % 2 == 0 { 1.0 } else { 3.0 }, 1))
            .collect();
        // Each print is its own burst; the 40 before give mean 2 and sd 1, so T = 6.
        tape.push(print(5_000, 10000, 5.0, 1));
        tape.push(print(6_000, 10000, 7.0, 1));
        tape.push(print(7_000, 10000, 1.0, 1));
        let got = burst_marks(&mut study, &tape);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].ts_ms, got[0].size), (6_000, 7.0));
        assert!((got[0].threshold - 6.0).abs() < 1.0);
        // The first 29 closed bursts give no threshold: nothing marks.
        let early = burst_marks(&mut bursts(0.0, false), &tape[..30]);
        assert_eq!(early, []);
    }
}
