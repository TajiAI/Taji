//! Taji's [`CHARTS`] chart widgets on its Legend layout, each a [`Chart`] with its own `Candle` series on the page's
//! one socket. Pure: [`Charts::want`] places each held bars symbol on the chart that carries it, else the
//! first with a free slot, else the first that evicts a comparison, and gives a history read at another interval than
//! 1m, an equity's daily implied volatility among them, a chart no live hold rides, kept while its needs last and
//! a minute past its answer. A future's quotes, trades and book and a book's main ride chart 1 alone, the chart Level 2
//! is on. One steer a tick: the first chart's, in order, that has one.

use std::collections::BTreeSet;

use taji_plugin::vendor::brokerage::DataProduct;
use taji_plugin::vendor::brokerage::data_request::Interval;

use super::chart::{Chart, ChartHolds, Steer};
use super::refusals::Cause;

/// The chart widgets Taji's layout carries: chart 1 and two more for history and further mains (cost: ~17 MB
/// heap a chart, 120 frames a second at 3).
pub(crate) const CHARTS: usize = 3;

/// Chooses each chart's main and comparisons over ready ticks.
#[derive(Debug)]
pub(crate) struct Charts {
    charts: Vec<Chart>,
    /// The chart a read at another interval than 1m rides while its needs last and a minute past its answer.
    read: Option<usize>,
    /// The symbols read on the read's chart at the last want.
    reads: BTreeSet<String>,
    /// The live bars symbols placed on each chart at the last want.
    placed: Vec<BTreeSet<String>>,
    /// A chart other than the read's takes another bars symbol.
    room: bool,
    /// A chart no live hold rides, or the read's, is there for a read.
    free: bool,
    /// The first chart no live hold rides, else chart 1.
    idle: usize,
    refused: Vec<(DataProduct, String, Cause)>,
}

impl Default for Charts {
    fn default() -> Self {
        Self::new(CHARTS)
    }
}

/// Whether `holds` hold a future's quotes, trades or book or a book, which ride chart 1's main.
fn ticked(holds: &ChartHolds) -> bool {
    [
        &holds.future_quotes,
        &holds.future_trades,
        &holds.future_depth,
        &holds.crypto_depth,
        &holds.equity_depth,
    ]
    .iter()
    .any(|set| !set.is_empty())
}

impl Charts {
    /// The page's `n` charts, 1 to [`CHARTS`]: a build that missed adding one leaves it out.
    pub(crate) fn new(n: usize) -> Self {
        let n = n.clamp(1, CHARTS);
        Self {
            charts: (0..n).map(|_| Chart::default()).collect(),
            read: None,
            reads: BTreeSet::new(),
            placed: vec![BTreeSet::new(); n],
            room: true,
            free: true,
            idle: 0,
            refused: Vec::new(),
        }
    }

    /// Chart `i` takes the comparisons `listed` on the page ([`Chart::adopt`]).
    pub(crate) fn adopt(&mut self, i: usize, listed: Vec<String>, now_ms: u64) {
        for symbol in listed {
            self.charts[i].adopt(symbol, now_ms);
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.charts.len()
    }

    /// The next steer for `holds` at `now_ms` and the chart it is for, updating `refused()`: a chart's chosen main is
    /// steered again unless `shown(chart, main)` says its button shows it.
    pub(crate) fn want(
        &mut self,
        holds: &ChartHolds,
        now_ms: u64,
        mut shown: impl FnMut(usize, &str) -> bool,
    ) -> Option<(usize, Steer)> {
        self.place(holds, now_ms);
        let mut step = None;
        for i in 0..self.charts.len() {
            let held = self.holds_of(i, holds);
            let chart = &mut self.charts[i];
            let wanted = match chart.want(&held, now_ms) {
                Some(Steer::Main(_)) | None => (chart.main())
                    .filter(|main| !shown(i, main))
                    .map(|main| Steer::Main(main.to_string())),
                wanted => wanted,
            };
            if let Some(wanted) = wanted {
                step = Some((i, wanted));
                break;
            }
        }
        self.refused = self.combined();
        step
    }

    /// Each live bars symbol on a chart, and the read's chart.
    fn place(&mut self, holds: &ChartHolds, now_ms: u64) {
        let live = &holds.bars;
        let ticks = ticked(holds);
        let mut ridden = vec![false; self.charts.len()];
        ridden[0] = ticks;
        for symbol in live {
            if let Some(i) = self.carrier(symbol, 0..self.charts.len()) {
                ridden[i] = true;
            }
        }
        let reads = holds.kept || !holds.reads.is_empty() || !holds.implied.is_empty();
        self.read = (self.read)
            .filter(|&i| i != 0 || !ticks)
            .or_else(|| ridden.iter().position(|ridden| !ridden))
            .filter(|_| reads);
        self.free = self.read.is_some() || ridden.contains(&false);
        self.idle = ridden.iter().position(|ridden| !ridden).unwrap_or(0);
        let open: Vec<usize> = (0..self.charts.len())
            .filter(|i| self.read != Some(*i))
            .collect();
        let mut taken = vec![0; self.charts.len()];
        let mut placed = vec![BTreeSet::new(); self.charts.len()];
        for symbol in live {
            let carried = self.carrier(symbol, open.iter().copied());
            let at = carried
                .or_else(|| (open.iter().copied()).find(|&i| self.charts[i].free() > taken[i]))
                .or_else(|| (open.iter().copied()).find(|&i| self.charts[i].evicts(live, now_ms)));
            if let Some(i) = at {
                taken[i] += usize::from(carried.is_none());
                placed[i].insert(symbol.clone());
            }
        }
        self.room = (open.iter().copied())
            .any(|i| self.charts[i].free() > taken[i] || self.charts[i].evicts(live, now_ms));
        self.reads = &holds.reads | &holds.implied;
        self.placed = placed;
    }

    /// The one chart of `among` a live hold of `symbol` rides: the one it was last placed on while that carries it, else
    /// the first that does, as a read's chart goes on showing what was read.
    fn carrier(&self, symbol: &str, among: impl Iterator<Item = usize>) -> Option<usize> {
        among
            .filter(|&i| self.charts[i].carries(symbol))
            .min_by_key(|&i| !self.placed[i].contains(symbol))
    }

    /// What chart `i` holds: the read's needs, an equity's implied volatility last among them, on the read's chart,
    /// else the live bars placed on it, and on chart 1 every tick and book hold.
    fn holds_of(&self, i: usize, holds: &ChartHolds) -> ChartHolds {
        if self.read == Some(i) {
            return ChartHolds {
                bars: holds.reads.clone(),
                implied: holds.implied.clone(),
                ..ChartHolds::default()
            };
        }
        let bars = self.placed[i].clone();
        match i {
            0 => ChartHolds {
                bars,
                reads: BTreeSet::new(),
                implied: BTreeSet::new(),
                ..holds.clone()
            },
            _ => ChartHolds {
                bars,
                ..ChartHolds::default()
            },
        }
    }

    /// Every chart's refusals: chart 1's alone but for bars, none of them while a read rides it, as a tick or book
    /// hold moves the read off it; and a full chart names its main only while no other chart takes another.
    fn combined(&self) -> Vec<(DataProduct, String, Cause)> {
        let mut out = Vec::new();
        for (i, chart) in self.charts.iter().enumerate() {
            for (product, symbol, cause) in chart.refused() {
                if (i > 0 || self.read == Some(0)) && product != DataProduct::Bars {
                    continue;
                }
                let cause = match cause {
                    Cause::Held if product == DataProduct::Bars && self.room => Cause::Carried,
                    cause => cause,
                };
                out.push((product, symbol, cause));
            }
        }
        out
    }

    /// The interval chart `i` must show: `reading`'s on the read's chart, else 1m while a live hold rides it; `None`
    /// leaves it.
    pub(crate) fn wanted(&self, i: usize, reading: Option<Interval>) -> Option<Interval> {
        if self.read == Some(i) {
            return reading;
        }
        (!self.placed.get(i)?.is_empty()).then_some(Interval::OneMinute)
    }

    /// The next chart to set to the interval it wants, a symbol it carries for that and the interval: one `shown` at
    /// another that `draws` its main, a live hold's 1m before a read's.
    pub(crate) fn due(
        &self,
        reading: Option<Interval>,
        shown: &[Option<Interval>],
        draws: impl Fn(usize) -> bool,
    ) -> Option<(usize, String, Interval)> {
        (0..self.len())
            .filter_map(|i| {
                let want = self.wanted(i, reading)?;
                let held = match self.read == Some(i) {
                    true => &self.reads,
                    false => &self.placed[i],
                };
                let symbol = held.iter().find(|symbol| self.charts[i].carries(symbol))?;
                (shown[i] != Some(want) && draws(i)).then(|| (i, symbol.clone(), want))
            })
            .min_by_key(|(_, _, want)| *want != Interval::OneMinute)
    }

    /// Whether a read at another interval than 1m has a chart: the read's, or one no live hold rides.
    pub(crate) fn free(&self) -> bool {
        self.free
    }

    /// The chart a typing into a search goes to: the first no live hold rides, else chart 1.
    pub(crate) fn idle(&self) -> usize {
        self.idle
    }

    /// Chart `i`'s main, while something holds it.
    pub(crate) fn main(&self, i: usize) -> Option<&str> {
        self.charts.get(i)?.main()
    }

    /// `step` on chart `i`, which [`Charts::want`] returned, did not land.
    pub(crate) fn missed(&mut self, i: usize, step: &Steer) {
        self.charts[i].missed(step);
    }

    /// What [`super::refusals::Refusals::chart`] needs for every chart.
    pub(crate) fn refused(&self) -> Vec<(DataProduct, String, Cause)> {
        self.refused.clone()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::time::Duration;

    use taji_plugin::vendor::brokerage::data_request::Interval;
    use tokio::time::{Instant, sleep};

    use super::super::deep_history::{
        asked, intervals, live, reloads, serve, times, until_reloads,
    };
    use super::super::stream::{WindowStream, locked};
    use super::super::tests::{
        Chrome, LAYOUT, Legend, clicks, faked, keep_layout, md_add, md_open, poll, start, tajis,
        to_ready, window,
    };
    use super::super::{Shared, TAJI};
    use super::*;
    use crate::source::RobinhoodAgentic;

    struct Rig {
        chrome: Arc<Chrome>,
        shared: Arc<Shared>,
        legend: &'static Legend,
        stream: Arc<WindowStream>,
        rh: RobinhoodAgentic,
        _dir: tempfile::TempDir,
    }

    /// A ready window on a page of three unlinked charts, the first showing `first`, its stream seated and its md
    /// socket open.
    async fn rig(first: &str) -> Rig {
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = first.into();
        *chrome.more.lock().unwrap() = vec!["AAPL".into(), "AAPL".into()];
        let (shared, dir) = window(&chrome);
        let legend = faked(&shared, Some(vec![tajis(TAJI)]));
        keep_layout(&dir);
        start(&shared, &Arc::default());
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        // A shown page polls on: steers are not refused as hidden.
        let shown = chrome.clone();
        tokio::spawn(async move {
            let mut n = 100;
            loop {
                poll(&shown, n).await;
                n += 1;
            }
        });
        let stream = Arc::new(WindowStream::window(shared.end()));
        shared.seat(&stream);
        md_open(&chrome);
        let rh = RobinhoodAgentic::with_window(shared.clone());
        Rig {
            chrome,
            shared,
            legend,
            stream,
            rh,
            _dir: dir,
        }
    }

    /// A comparison an earlier run left on a chart is neither added again nor placed on another chart, and a full
    /// chart evicts it once it has been there 60 s.
    #[test]
    fn a_comparison_left_on_the_page_is_carried_and_evictable() {
        let mut charts = Charts::new(1);
        charts.adopt(0, vec!["/ES".into(), "BTC/USD:CXBITS".into()], 0);
        let mut holds = ChartHolds {
            bars: set(&["/MES", "/ES"]),
            ..ChartHolds::default()
        };
        let mut steps = Vec::new();
        while let Some((_, step)) = charts.want(&holds, 0, |_, _| !steps.is_empty()) {
            steps.push(step);
        }
        assert_eq!(steps, [Steer::Main("/MES".into())]);

        holds.bars.extend(roots(0, 8));
        while charts
            .want(&holds, 60_000, |_, _| true)
            .is_some_and(|(_, step)| {
                steps.push(step);
                true
            })
        {}
        assert!(
            steps.contains(&Steer::Uncompare("BTC/USD:CXBITS".into())),
            "{steps:?}"
        );
        assert!(!steps.contains(&Steer::Compare("/ES".into())), "{steps:?}");
    }

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    /// `n` futures roots from `/F{from}` on.
    fn roots(from: usize, n: usize) -> Vec<String> {
        (from..from + n).map(|i| format!("/F{i}")).collect()
    }

    /// Charts whose page shows each main once steered.
    #[derive(Default)]
    struct Page {
        charts: Charts,
        shown: [Option<String>; CHARTS],
    }

    impl Page {
        /// Every steer `holds` asks at `now` until none.
        fn settle(&mut self, holds: &ChartHolds, now: u64) -> Vec<(usize, Steer)> {
            let mut steps = Vec::new();
            let shown = &mut self.shown;
            while let Some((i, step)) =
                (self.charts).want(holds, now, |i, main| shown[i].as_deref() == Some(main))
            {
                if let Steer::Main(main) = &step {
                    shown[i] = Some(main.clone());
                }
                steps.push((i, step));
                assert!(steps.len() < 50, "{steps:?}");
            }
            steps
        }
    }

    fn bars(symbols: &[String]) -> ChartHolds {
        ChartHolds {
            bars: symbols.iter().cloned().collect(),
            ..ChartHolds::default()
        }
    }

    /// A typing into a search goes to the first chart no live hold rides, chart 1 when every chart is ridden; chart 1
    /// is ridden by a future's ticks as by its bars.
    #[test]
    fn a_search_typing_goes_to_the_first_chart_no_live_hold_rides() {
        let mut page = Page::default();
        page.settle(&ChartHolds::default(), 0);
        assert_eq!(page.charts.idle(), 0, "none held");
        page.settle(&bars(&roots(0, 1)), 0);
        assert_eq!(page.charts.idle(), 1, "chart 1's bars");
        let ticks = ChartHolds {
            future_quotes: set(&["/F0"]),
            ..ChartHolds::default()
        };
        page.settle(&ticks, 0);
        assert_eq!(page.charts.idle(), 1, "chart 1's ticks");
        page.settle(&bars(&roots(0, 11)), 0);
        assert_eq!(page.charts.idle(), 2, "charts 1 and 2");
        page.settle(&bars(&roots(0, 21)), 0);
        assert_eq!(page.charts.idle(), 0, "every chart ridden: chart 1");
    }

    /// A chart with a free slot takes a new bars symbol before a full one evicts; once every chart is full, the first
    /// that evicts does, on its own comparisons alone.
    #[test]
    fn a_free_slot_wins_over_an_eviction_and_eviction_is_per_chart() {
        let mut page = Page::default();
        let first = roots(0, 10);
        let steps = page.settle(&bars(&first), 0);
        assert_eq!(steps.len(), 10);
        assert!(steps.iter().all(|(i, _)| *i == 0), "chart 1 takes ten");
        // Chart 1's comparisons let go and resident past 60 s: evictable, yet chart 2 has room.
        let mut held = vec![first[0].clone()];
        held.extend(roots(10, 1));
        let steps = page.settle(&bars(&held), 70_000);
        assert_eq!(steps, [(1, Steer::Main("/F10".into()))]);
        // Charts 2 and 3 filled by held symbols: the next evicts on chart 1, whose comparisons nothing holds.
        held.extend(roots(11, 19));
        let steps = page.settle(&bars(&held), 80_000);
        assert!(steps.iter().all(|(i, _)| *i > 0), "{steps:?}");
        assert_eq!(steps.len(), 19);
        held.extend(roots(30, 1));
        let steps = page.settle(&bars(&held), 90_000);
        assert_eq!(
            steps,
            [
                (0, Steer::Uncompare("/F1".into())),
                (0, Steer::Compare("/F30".into()))
            ]
        );
    }

    /// A full chart names its main to a new bars symbol only while every chart is full; chart 1's main alone refuses
    /// another symbol's ticks and book.
    #[test]
    fn a_full_chart_refuses_only_when_every_chart_is_full_and_ticks_are_chart_ones() {
        use crate::window::refusals::Refusals;

        let mut page = Page::default();
        let mut held = roots(0, 10);
        page.settle(&bars(&held), 0);
        let r = Refusals::default();
        r.chart(page.charts.refused());
        assert_eq!(r.why(DataProduct::Bars, "/G0"), None, "chart 2 has room");
        held.extend(roots(10, 20));
        held.push("BTC/USD:CXBITS".into());
        let steps = page.settle(&bars(&held), 1_000);
        assert_eq!(steps.len(), 20, "BTC finds no room: {steps:?}");
        r.chart(page.charts.refused());
        let full = Some("Robinhood Legend's chart is showing /F0 for another pane");
        assert_eq!(r.why(DataProduct::Bars, "BTC/USD:CXBITS").as_deref(), full);
        assert_eq!(r.why(DataProduct::Bars, "/F25"), None, "carried on chart 3");
        assert_eq!(page.charts.main(1), Some("/F10"));
        assert!(
            (page.charts.refused().iter()).all(|(p, s, _)| *p == DataProduct::Bars || s == "/F0"),
            "only chart 1's main refuses ticks and books"
        );
    }

    /// A read at another interval takes the first chart no live hold rides, chart 1 ridden by a tick hold too, and
    /// keeps it while its needs last; the others want 1m while live bars ride them. With every chart ridden, none is
    /// free.
    #[test]
    fn a_read_takes_a_chart_no_live_hold_rides_and_keeps_it() {
        let mut page = Page::default();
        let mut holds = ChartHolds {
            future_quotes: set(&["/MES"]),
            bars: set(&["/MES"]),
            ..ChartHolds::default()
        };
        page.settle(&holds, 0);
        assert_eq!(page.charts.main(0), Some("/MES"));
        holds.reads = set(&["BTC/USD:CXBITS"]);
        let steps = page.settle(&holds, 1_000);
        assert_eq!(steps, [(1, Steer::Main("BTC/USD:CXBITS".into()))]);
        assert!(page.charts.free());
        let hour = Some(Interval::Hour);
        assert_eq!(page.charts.wanted(1, hour), hour);
        assert_eq!(page.charts.wanted(0, hour), Some(Interval::OneMinute));
        assert_eq!(page.charts.wanted(2, hour), None);

        // A live hold of the read's symbol rides another chart; the read keeps its own.
        holds.bars.insert("BTC/USD:CXBITS".into());
        let steps = page.settle(&holds, 2_000);
        assert_eq!(steps, [(0, Steer::Compare("BTC/USD:CXBITS".into()))]);
        assert_eq!(page.charts.wanted(1, hour), hour);

        holds.reads.clear();
        holds.bars.extend(roots(0, 9));
        page.settle(&holds, 3_000);
        assert_eq!(
            page.charts.wanted(1, None),
            Some(Interval::OneMinute),
            "live now"
        );
        holds.bars.extend(roots(9, 10));
        page.settle(&holds, 4_000);
        assert!(!page.charts.free(), "every chart ridden");
    }

    /// An answered read keeps its chart for the live hold that follows, which so rides another, and asks no step: the
    /// next read takes the main in one, whatever the chart still compares.
    #[test]
    fn a_read_after_an_answered_one_takes_one_step() {
        let mut page = Page::default();
        let mut holds = bars(&["/MES".into()]);
        page.settle(&holds, 0);
        holds.reads = set(&["/NG"]);
        page.settle(&holds, 0);
        assert_eq!(page.charts.main(1), Some("/NG"));
        for n in 0..9 {
            page.charts.adopt(1, vec![format!("/C{n}")], 0);
        }

        holds.reads.clear();
        holds.kept = true;
        holds.bars.insert("/NG".into());
        let live = [(0, Steer::Compare("/NG".into()))];
        assert_eq!(page.settle(&holds, 1_000), live, "chart 2 is the reads'");

        holds.reads = set(&["/HG"]);
        let steps = page.settle(&holds, 2_000);
        assert_eq!(steps, [(1, Steer::Main("/HG".into()))]);
        let half = Some(Interval::HalfHour);
        let due = page
            .charts
            .due(half, &[Some(Interval::OneMinute); 3], |_| true);
        assert_eq!(due, Some((1, "/HG".into(), Interval::HalfHour)));

        holds.reads.clear();
        assert_eq!(page.settle(&holds, 60_000), []);
        holds.kept = false;
        assert_eq!(page.settle(&holds, 70_000), []);
    }

    /// A symbol read, then held live, streams from the one chart it was placed on: the chart it was read on is free for
    /// each next read, a main left there no live hold, and is not set back to 1m.
    #[test]
    fn a_symbol_held_live_leaves_the_chart_it_was_read_on_free() {
        let mut page = Page::default();
        let mut holds = ChartHolds::default();
        for (n, symbol) in ["/NG", "/HG", "/CL", "/ZC"].into_iter().enumerate() {
            let at = n as u64 * 100_000;
            holds.reads = set(&[symbol]);
            let steps = page.settle(&holds, at);
            assert_eq!(steps, [(0, Steer::Main(symbol.into()))]);

            holds.reads.clear();
            holds.kept = true;
            holds.bars.insert(symbol.into());
            page.settle(&holds, at + 1_000);
            holds.kept = false;
            assert_eq!(page.settle(&holds, at + 61_000), [], "{symbol} stays");
            assert!(page.charts.free(), "after {symbol}");
            assert_eq!(page.charts.idle(), 0);
            let (half, minute) = (Some(Interval::HalfHour), Some(Interval::OneMinute));
            let due = page.charts.due(None, &[half, minute, minute], |_| true);
            assert_eq!(due, None, "after {symbol}");
        }
    }

    /// A comparison becoming its chart's main, uncompared first, belongs to that chart throughout, not to the one it was
    /// read on, which would be set to 1m for it.
    #[test]
    fn a_comparison_becoming_the_main_stays_on_its_chart() {
        let mut page = Page::default();
        let btc = "BTC/USD:CXBITS";
        let mut holds = bars(&["/MES".into()]);
        page.settle(&holds, 0);
        holds.reads = set(&[btc]);
        assert_eq!(page.settle(&holds, 0), [(1, Steer::Main(btc.into()))]);
        holds.reads.clear();
        holds.kept = true;
        holds.bars.insert(btc.into());
        assert_eq!(page.settle(&holds, 0), [(0, Steer::Compare(btc.into()))]);

        holds.kept = false;
        holds.bars.remove("/MES");
        holds.crypto_depth = set(&[btc]);
        let steps = page.settle(&holds, 70_000);
        let main = [Steer::Uncompare(btc.into()), Steer::Main(btc.into())];
        assert_eq!(steps, main.map(|step| (0, step)));
        let (hour, minute) = (Some(Interval::Hour), Some(Interval::OneMinute));
        let due = page.charts.due(None, &[minute, hour, minute], |_| true);
        assert_eq!(due, None);
        assert!(page.charts.free());
    }

    /// The symbol a chart is set to an interval for is one it streams for a hold: a comparison, where nothing holds the main.
    #[test]
    fn a_chart_is_set_to_1m_for_a_comparison_a_live_hold_rides() {
        let mut page = Page::default();
        page.charts.adopt(0, vec!["/NQ".into()], 0);
        assert_eq!(page.settle(&bars(&["/NQ".into()]), 0), []);
        let due = page.charts.due(None, &[Some(Interval::Daily); 3], |_| true);
        assert_eq!(due, Some((0, "/NQ".into(), Interval::OneMinute)));
    }

    /// A chart live bars ride is set back to 1m before a lower chart is set to a read's interval, and one that cannot
    /// draw its symbol is never set.
    #[test]
    fn a_live_charts_interval_is_set_before_a_reads() {
        let mut page = Page::default();
        let read = ChartHolds {
            reads: set(&["BTC/USD:CXBITS"]),
            ..ChartHolds::default()
        };
        page.settle(&read, 0);
        let holds = ChartHolds {
            bars: set(&["/MES"]),
            ..read
        };
        page.settle(&holds, 1_000);
        let mains = [0, 1].map(|i| page.charts.main(i));
        assert_eq!(mains, [Some("BTC/USD:CXBITS"), Some("/MES")]);

        let (day, minute) = (Some(Interval::Daily), Some(Interval::OneMinute));
        let due = |shown: [_; CHARTS], draws: fn(usize) -> bool| {
            (page.charts.due(day, &shown, draws)).map(|(i, _, want)| (i, want))
        };
        let live = Some((1, Interval::OneMinute));
        assert_eq!(due([minute, day, None], |_| true), live);
        let read = Some((0, Interval::Daily));
        assert_eq!(due([minute, minute, None], |_| true), read);
        assert_eq!(due([minute, day, None], |i| i != 1), read);
        assert_eq!(due([day, minute, None], |_| true), None);
    }

    /// An equity's implied volatility need is a read at D: it takes a chart no live hold rides, never chart 1's live
    /// holds, and leaves chart 1 for another once a future's quotes need chart 1.
    #[test]
    fn an_equitys_implied_volatility_read_takes_a_chart_no_live_hold_rides() {
        let mut page = Page::default();
        let mut holds = ChartHolds {
            implied: set(&["SPY"]),
            ..ChartHolds::default()
        };
        assert_eq!(page.settle(&holds, 0), [(0, Steer::Main("SPY".into()))]);
        let day = Some(Interval::Daily);
        assert_eq!(page.charts.wanted(0, day), day);

        holds.future_quotes = set(&["/MES"]);
        let steps = page.settle(&holds, 1_000);
        assert_eq!(
            steps,
            [
                (0, Steer::Main("/MES".into())),
                (1, Steer::Main("SPY".into()))
            ]
        );
        assert_eq!(page.charts.wanted(1, day), day);
        assert!(page.charts.free());
    }

    /// A read on chart 1 refuses no tick or book hold: each moves the read off chart 1, so refusing one for the read's
    /// main would keep the read there.
    #[test]
    fn a_read_on_chart_1_refuses_no_tick_or_book_hold() {
        use crate::window::refusals::Refusals;

        for (read, implied) in [("BTC/USD:CXBITS", false), ("SPY", true)] {
            let mut page = Page::default();
            let mut holds = ChartHolds::default();
            match implied {
                true => holds.implied = set(&[read]),
                false => holds.reads = set(&[read]),
            }
            assert_eq!(page.settle(&holds, 0), [(0, Steer::Main(read.into()))]);
            let r = Refusals::default();
            r.chart(page.charts.refused());
            for (product, symbol) in [
                (DataProduct::Quotes, "/MES"),
                (DataProduct::Depth, "/MES"),
                (DataProduct::Depth, "ETH/USD:CXBITS"),
            ] {
                assert_eq!(r.why(product, symbol), None, "{read}: {product:?} {symbol}");
            }
            holds.future_depth = set(&["/MES"]);
            assert_eq!(
                page.settle(&holds, 1_000),
                [
                    (0, Steer::Main("/MES".into())),
                    (1, Steer::Main(read.into()))
                ],
                "{read}"
            );
        }
    }

    /// A page whose build added no further chart has one: a live hold on it leaves no chart free for a read.
    #[test]
    fn a_one_chart_page_has_no_chart_for_a_read_once_a_live_hold_rides_it() {
        let mut page = Page {
            charts: Charts::new(1),
            ..Page::default()
        };
        let mut holds = bars(&roots(0, 1));
        page.settle(&holds, 0);
        assert!(!page.charts.free());
        holds.reads = set(&["BTC/USD:CXBITS"]);
        assert_eq!(page.settle(&holds, 1_000), []);
        assert_eq!(page.charts.wanted(1, Some(Interval::Hour)), None);
    }

    /// A read at another interval than 1m is refused at once while no chart is free for it; one at 1m never is.
    #[test]
    fn a_read_is_refused_only_while_no_chart_is_free() {
        let stream = WindowStream::window(super::super::stream::tests::end());
        stream.free(false);
        assert_eq!(
            stream.read(Interval::Hour).err().as_deref(),
            Some(crate::window::refusals::LIVE_HELD)
        );
        assert!(stream.read(Interval::OneMinute).is_ok());
        assert_eq!(stream.reading(), None);
        stream.free(true);
        let reading = stream.read(Interval::Hour);
        assert!(reading.is_ok());
        assert_eq!(stream.reading(), Some(Interval::Hour));
        drop(reading);
        assert_eq!(stream.reading(), None);
    }

    /// A layout listing one chart has the other two added through Add Widgets, each unlinked as it comes up linked,
    /// before the window is ready.
    #[tokio::test(start_paused = true)]
    async fn the_missing_charts_are_added_and_unlinked_at_build() {
        use super::super::legend::tests::{Look, node, within};

        const UNLINKED: &str = "Secondary Foreground";
        let look = Look::of(|sent| {
            let presses = (sent.iter())
                .filter(|m| m["params"]["type"] == "mousePressed")
                .count();
            let chart = |k: i64, link: &str| {
                let at = 40 + 10 * k;
                let ns = vec![
                    node("button", link, at),
                    node("button", "AAPL", at + 1),
                    node("button", "Select an Interval", at + 2),
                ];
                within(&["r", &format!("c{k}")], ns)
            };
            let mut ns = vec![node("button", "Add Widgets", 5)];
            ns.extend(chart(1, UNLINKED));
            for (k, added) in [(2, 2), (3, 6)] {
                if presses >= added {
                    let linked = presses < added + 2;
                    ns.extend(chart(k, if linked { "Green" } else { UNLINKED }));
                }
            }
            if presses == 1 || presses == 5 {
                ns.push(node("button", "Add chart", 6));
            }
            if presses == 3 || presses == 7 {
                ns.push(node("menuitem", "Secondary Foreground Unlinked", 9));
            }
            ns
        });
        let chrome = Chrome::at(LAYOUT);
        *chrome.look.lock().unwrap() = Some(look);
        let (shared, dir) = window(&chrome);
        let mut one = tajis(TAJI);
        one.widgets
            .retain(|(id, _)| id != "chart-2" && id != "chart-3");
        faked(&shared, Some(vec![one]));
        keep_layout(&dir);
        start(&shared, &Arc::default());
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        assert_eq!(
            pressed(&chrome),
            [5, 6, 60, 9, 5, 6, 70, 9],
            "Add Widgets, Add chart, its link button, the unlink item; twice"
        );
    }

    /// The backend nodes pressed, in order.
    fn pressed(chrome: &Chrome) -> Vec<i64> {
        (chrome.of("DOM.getBoxModel").iter())
            .filter_map(|(p, _)| p["backendNodeId"].as_i64())
            .collect()
    }

    /// Until the page has been clicked more than `before` times.
    async fn until_clicked(chrome: &Chrome, before: usize) {
        let by = Instant::now() + Duration::from_secs(60);
        while clicks(chrome) <= before {
            assert!(Instant::now() < by, "no click past {before}");
            sleep(Duration::from_millis(100)).await;
        }
    }

    /// A chart that lists a comparison the page streams at another interval alone is not on the one it was taken to be
    /// on: it is set anew, once.
    #[tokio::test(start_paused = true)]
    async fn a_chart_whose_comparison_streams_at_another_interval_is_set_anew() {
        let r = rig("/MESH27").await;
        let _mes = live(&r.stream, "continuous:@MES").await;
        sleep(Duration::from_secs(6)).await;
        let (reloaded, before) = (reloads(&r.chrome), clicks(&r.chrome));
        *r.chrome.row.lock().unwrap() = Some("BTC Bitcoin".into());
        let _btc = live(&r.stream, "crypto:BTC/USD").await;
        until_clicked(&r.chrome, before).await;
        md_add(&r.chrome, "BTC/USD:CXBITS{=5m,a=m}");
        r.chrome.compared.lock().unwrap().push("BTC".into());
        until_reloads(&r.chrome, reloaded + 1).await;
        assert_eq!(intervals(r.legend), [Interval::OneMinute]);
        for series in ["/MES:XCME{=m,tho=false}", "BTC/USD:CXBITS{=m,a=m}"] {
            md_add(&r.chrome, series);
        }
        sleep(Duration::from_secs(60)).await;
        assert!(r.shared.ready(), "{:?}", r.shared.down());
        assert_eq!(reloads(&r.chrome), reloaded + 1);
    }

    /// Ten futures' 1m bars fill chart 1, its main and nine comparisons; the eleventh is placed on chart 2, its main,
    /// steered through chart 2's own symbol button; every steer spends the one budget.
    #[tokio::test(start_paused = true)]
    async fn the_eleventh_bars_symbol_is_placed_on_chart_two_on_the_one_budget() {
        let r = rig("AAPL").await;
        let roots = [
            "MES", "MNQ", "MYM", "M2K", "ES", "NQ", "YM", "RTY", "CL", "GC", "SI",
        ];
        let mut held = Vec::new();
        for (n, root) in roots.iter().enumerate() {
            *r.chrome.row.lock().unwrap() = Some(format!("/{root} Future"));
            let before = clicks(&r.chrome);
            held.push(live(&r.stream, &format!("continuous:@{root}")).await);
            sleep(Duration::from_secs(1)).await;
            until_clicked(&r.chrome, before).await;
            md_add(
                &r.chrome,
                &format!("/{root}:XCME{{=m,tho=false,a=m,cfmc=category}}"),
            );
            match n {
                0 => *r.chrome.symbol.lock().unwrap() = format!("/{root}H27"),
                10 => r.chrome.more.lock().unwrap()[0] = format!("/{root}H27"),
                _ => (r.chrome.compared.lock().unwrap()).push(format!("/{root}")),
            }
            sleep(Duration::from_secs(8)).await;
            assert!(r.shared.ready(), "{root}: {:?}", r.shared.down());
        }
        sleep(Duration::from_secs(30)).await;
        let pressed = pressed(&r.chrome);
        let count = |b: i64| pressed.iter().filter(|p| **p == b).count();
        assert_eq!(count(11), 1, "chart 1's symbol button once: {pressed:?}");
        assert_eq!(count(13), 9, "chart 1's comparisons menu nine times");
        assert_eq!(count(51), 1, "chart 2's symbol button once");
        assert_eq!(
            (count(53), count(61)),
            (0, 0),
            "nothing else on charts 2 and 3"
        );
        assert_eq!(locked(&r.shared.budget).spent(), 11, "one budget");
        assert!(r.shared.ready(), "{:?}", r.shared.down());
    }

    /// With live 1m bars riding chart 1, an hour read of another symbol takes chart 2, which no live hold rides: its
    /// main steered, chart-2 alone set to the hour through the MCP, one reload, then answered off its rows.
    #[tokio::test(start_paused = true)]
    async fn an_hour_read_takes_a_chart_no_live_hold_rides() {
        let r = rig("/MESH27").await;
        let _mes = live(&r.stream, "continuous:@MES").await;
        sleep(Duration::from_secs(10)).await;
        assert_eq!(clicks(&r.chrome), 0, "chart 1 shows /MES");
        *r.chrome.row.lock().unwrap() = Some("BTC Bitcoin".into());
        let (answer, ()) = tokio::join!(asked(&r.rh, "crypto:BTC/USD", "1h"), async {
            until_clicked(&r.chrome, 0).await;
            md_add(&r.chrome, "BTC/USD:CXBITS{=m,a=m}");
            r.chrome.more.lock().unwrap()[0] = "BTC".into();
            until_reloads(&r.chrome, 2).await;
            serve(&r.chrome, "BTC/USD:CXBITS{=h,a=m}", &[1, 2]);
        });
        assert_eq!(times(answer), [3_600, 7_200]);
        assert!(pressed(&r.chrome).contains(&51), "chart 2's symbol button");
        let set = r.legend.set.lock().unwrap().clone();
        assert!(set.contains(&("chart-2".into(), Interval::Hour)), "{set:?}");
        assert!(
            !set.contains(&("chart-1".into(), Interval::Hour)),
            "{set:?}"
        );
        assert!(r.shared.ready(), "{:?}", r.shared.down());
    }
}
