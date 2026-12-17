//! The shared "Smoothing" group (MA type, Length, BB StdDev): the picked MA of an indicator's output, and under `sma_bb` the SMA's `± mult·stdev` bands.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::stream::clone_fields;
use crate::ta::{Ma, Stdev};

const GROUP: &str = "Smoothing";

/// The Type select: the words are the API, [`TITLES`] the labels.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MaType {
    None,
    Sma,
    SmaBb,
    Ema,
    Rma,
    Wma,
    Vwma,
}

pub const WORDS: [&str; 7] = ["none", "sma", "sma_bb", "ema", "rma", "wma", "vwma"];
const TITLES: [&str; 7] = [
    "None",
    "SMA",
    "SMA + Bollinger Bands",
    "EMA",
    "SMMA (RMA)",
    "WMA",
    "VWMA",
];

impl MaType {
    /// The word `Ma::new` takes; `none` and `sma_bb` are not MAs of their own.
    fn ma_word(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Sma | Self::SmaBb => "sma",
            Self::Ema => "ema",
            Self::Rma => "rma",
            Self::Wma => "wma",
            Self::Vwma => "vwma",
        }
    }
}

/// The group's three properties, each with `default`, for a def's schema.
#[must_use]
pub fn properties(ma_type: MaType, ma_length: u32, bb_mult: f64) -> Map<String, Value> {
    let Value::Object(map) = json!({
        "ma_type": {
            "type": "string", "enum": WORDS, "x-titles": TITLES,
            "default": ma_type, "title": "Type", "x-group": GROUP,
        },
        "ma_length": {
            "type": "integer", "minimum": 1, "maximum": 500,
            "default": ma_length, "title": "Length", "x-group": GROUP,
            "x-active": {"ma_type": &WORDS[1..]},
        },
        "bb_mult": {
            "type": "number", "minimum": 0.001, "maximum": 50.0,
            "default": bb_mult, "title": "BB StdDev", "x-group": GROUP,
            "x-tooltip": "Only applies when 'SMA + Bollinger Bands' is selected. Determines the distance between the SMA and the bands.",
            "x-active": {"ma_type": ["sma_bb"]},
        },
    }) else {
        unreachable!("a json object")
    };
    map
}

#[derive(Debug)]
pub struct Smoothing {
    ma: Ma,
    sd: Option<Stdev>,
    mult: f64,
}

clone_fields!(Smoothing { ma, sd, mult });

impl Smoothing {
    #[must_use]
    pub fn new(ma_type: MaType, ma_length: u32, bb_mult: f64) -> Self {
        let len = ma_length as usize;
        Self {
            ma: Ma::new(ma_type.ma_word(), len),
            sd: (ma_type == MaType::SmaBb).then(|| Stdev::new(len)),
            mult: bb_mult,
        }
    }

    /// `[ma, upper, lower]`; `volume` weighs only the VWMA.
    pub fn next(&mut self, x: f64, volume: f64) -> [f64; 3] {
        let ma = self.ma.next(x, volume);
        match &mut self.sd {
            Some(sd) => {
                let dev = sd.next(x) * self.mult;
                [ma, ma + dev, ma - dev]
            }
            None => [ma, f64::NAN, f64::NAN],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::{ma_of, stdev};
    use crate::stream::testkit::bars;

    fn run(t: MaType, len: u32, mult: f64) -> (Vec<f64>, Vec<[f64; 3]>) {
        let bs = bars(300);
        let c: Vec<f64> = bs.iter().map(|b| b.close).collect();
        let v: Vec<f64> = bs.iter().map(|b| b.volume).collect();
        let mut s = Smoothing::new(t, len, mult);
        let got = c.iter().zip(&v).map(|(&x, &w)| s.next(x, w)).collect();
        (c, got)
    }

    #[test]
    fn none_is_nan_everywhere() {
        let (_, got) = run(MaType::None, 14, 2.0);
        assert!(got.iter().flatten().all(|x| x.is_nan()));
    }

    #[test]
    fn each_ma_word_is_ma_of_and_has_no_bands() {
        let bs = bars(300);
        let v: Vec<f64> = bs.iter().map(|b| b.volume).collect();
        for (t, word) in [
            (MaType::Sma, "sma"),
            (MaType::Ema, "ema"),
            (MaType::Rma, "rma"),
            (MaType::Wma, "wma"),
            (MaType::Vwma, "vwma"),
        ] {
            let (c, got) = run(t, 9, 2.0);
            let want = ma_of(word, &c, &v, 9);
            for (g, w) in got.iter().zip(&want) {
                assert!(
                    (g[0].is_nan() && w.is_nan()) || (g[0] - w).abs() <= 1e-9 * w.abs().max(1.0),
                    "{word}"
                );
                assert!(g[1].is_nan() && g[2].is_nan(), "{word}");
            }
        }
    }

    #[test]
    fn sma_bb_is_the_sma_plus_minus_population_stdev_times_mult() {
        let (c, got) = run(MaType::SmaBb, 20, 1.5);
        let (sma, sd) = (ma_of("sma", &c, &[], 20), stdev(&c, 20));
        for i in 19..c.len() {
            let dev = sd[i] * 1.5;
            assert!((got[i][0] - sma[i]).abs() < 1e-9);
            assert!((got[i][1] - (sma[i] + dev)).abs() < 1e-9);
            assert!((got[i][2] - (sma[i] - dev)).abs() < 1e-9);
        }
        assert!(got[..19].iter().flatten().all(|x| x.is_nan()));
    }

    #[test]
    fn the_words_are_the_serde_words_and_any_other_is_refused() {
        for (t, word) in [
            MaType::None,
            MaType::Sma,
            MaType::SmaBb,
            MaType::Ema,
            MaType::Rma,
            MaType::Wma,
            MaType::Vwma,
        ]
        .into_iter()
        .zip(WORDS)
        {
            assert_eq!(serde_json::to_value(t).unwrap(), json!(word));
            assert_eq!(serde_json::from_value::<MaType>(json!(word)).unwrap(), t);
        }
        for bad in ["SMA", "SMMA (RMA)", "hma", ""] {
            assert!(
                serde_json::from_value::<MaType>(json!(bad)).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn properties_carry_the_titles_defaults_and_gates() {
        let p = properties(MaType::Sma, 14, 2.0);
        assert_eq!(p["ma_type"]["default"], "sma");
        assert_eq!(
            p["ma_type"]["x-titles"].as_array().unwrap().len(),
            WORDS.len()
        );
        assert_eq!(
            p["ma_length"]["x-active"]["ma_type"]
                .as_array()
                .unwrap()
                .len(),
            6
        );
        assert_eq!(p["bb_mult"]["x-active"]["ma_type"], json!(["sma_bb"]));
        assert!(p.values().all(|f| f["x-group"] == "Smoothing"));
    }
}
