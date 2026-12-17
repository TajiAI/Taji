//! The first non-na bar per plot of the `ta.ema`-seeded definitions.

use serde_json::Value;
use taji_indicators::Bars;
use taji_indicators::defs::Def;
use taji_indicators::stream::{Bar, synthetic_15m};

/// Stream bars as the batch's columns.
struct Cols {
    time: Vec<i64>,
    open: Vec<f64>,
    high: Vec<f64>,
    low: Vec<f64>,
    close: Vec<f64>,
    volume: Vec<f64>,
    date: Vec<f64>,
    phase: Vec<f64>,
    regular_open: Vec<f64>,
    opens: bool,
}

impl Cols {
    fn of(bars: &[Bar]) -> Self {
        let col = |f: fn(&Bar) -> f64| bars.iter().map(f).collect();
        Self {
            time: bars.iter().map(|b| b.time).collect(),
            open: col(|b| b.open),
            high: col(|b| b.high),
            low: col(|b| b.low),
            close: col(|b| b.close),
            volume: col(|b| b.volume),
            date: col(|b| b.date),
            phase: col(|b| b.phase),
            regular_open: col(|b| b.regular_open),
            opens: bars.first().is_some_and(|b| b.opens),
        }
    }

    fn bars(&self) -> Bars<'_> {
        Bars {
            time: &self.time,
            open: &self.open,
            high: &self.high,
            low: &self.low,
            close: &self.close,
            volume: &self.volume,
            session_date: &self.date,
            session_phase: &self.phase,
            regular_open: &self.regular_open,
            opens_session: self.opens,
            events: &[],
        }
    }
}

/// `def`'s batch over `bars`, one column per plot.
fn batch(def: &Def, bars: &[Bar], params: &Value) -> Vec<Vec<f64>> {
    let src: Vec<f64> = bars.iter().map(|b| def.source.of(b)).collect();
    (def.compute)(&Cols::of(bars).bars(), &src, params).expect("params")
}

/// Each `ta.ema`-seeded definition's first non-na bar per plot on the 15m
/// bars (`None`: never).
#[test]
fn first_values_sit_at_the_ta_ema_seeds() {
    const FIRST: &[(&str, &str, &[Option<usize>])] = &[
        ("bull_bear_power", "{}", &[Some(12)]),
        ("chaikin_osc", "{}", &[Some(9)]),
        ("dema", "{}", &[Some(16)]),
        ("efi", "{}", &[Some(13)]),
        ("envelope", r#"{"exponential": true}"#, &[Some(19); 3]),
        ("kcw", "{}", &[Some(19)]),
        ("keltner", "{}", &[Some(19); 3]),
        ("keltner", r#"{"bands_style": "range"}"#, &[Some(19); 3]),
        ("klinger", "{}", &[Some(54), Some(66)]),
        (
            "ma_ribbon",
            r#"{"ma1_type": "ema", "ma2_type": "ema", "ma3_type": "ema", "ma4_type": "ema"}"#,
            &[Some(19), Some(49), Some(99), Some(199)],
        ),
        ("macd", "{}", &[Some(33), Some(25), Some(33)]),
        ("mass_index", "{}", &[Some(25)]),
        ("mcginley", "{}", &[Some(13)]),
        ("median", "{}", &[Some(2), Some(13), Some(13), Some(4)]),
        ("nvi", "{}", &[Some(0), Some(254)]),
        (
            "obv",
            r#"{"ma_type": "ema"}"#,
            &[Some(1), Some(14), None, None],
        ),
        ("ppo", "{}", &[Some(33), Some(25), Some(33)]),
        ("pvi", "{}", &[Some(0), Some(254)]),
        ("pvo", "{}", &[Some(33), Some(25), Some(33)]),
        ("pvt", "{}", &[Some(1)]),
        ("pzo", "{}", &[Some(13)]),
        ("rvi", "{}", &[Some(19), Some(32), None, None]),
        ("smi", "{}", &[Some(13), Some(15)]),
        ("smi_ergodic", "{}", &[Some(24), Some(28)]),
        ("smi_ergodic_osc", "{}", &[Some(28)]),
        ("stc", "{}", &[Some(0)]),
        ("szo", "{}", &[Some(39)]),
        ("tema", "{}", &[Some(24)]),
        ("trix", "{}", &[Some(52)]),
        ("tsi", "{}", &[Some(37), Some(49)]),
        ("vzo", "{}", &[Some(13)]),
    ];
    let bars = synthetic_15m();
    for &(name, params, want) in FIRST {
        let def = taji_indicators::defs::by_name(name).expect("a definition");
        let cols = batch(def, &bars, &serde_json::from_str(params).expect("params"));
        let got: Vec<Option<usize>> = cols
            .iter()
            .map(|c| c.iter().position(|v| !v.is_nan()))
            .collect();
        assert_eq!(got, want, "{name} {params}");
    }
}
