//! The `statistics` product's rows as indicators: each plots the `price` of
//! the newest row knowable by the bar's close, held until the next, NaN
//! before the first.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::defs::Read;

/// The `statistics` rows of `stat`, cut to `price`.
fn stat(stat: &str) -> Read {
    Read {
        product: "statistics",
        words: json!({ "stat": stat }),
        columns: &["price"],
    }
}

/// Params of an indicator that takes none.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NoParams {}

/// Implied volatility and, beside it, historical volatility: rows state both
/// as fractions, the pane plots percent.
pub mod iv {
    use super::{Deserialize, Read, Serialize, Value, stat};
    use crate::Bars;
    use crate::stream::{self, Bar, Stream};

    #[derive(Clone, Debug, Deserialize, Serialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct Params {
        /// Plot historical volatility.
        pub hv: bool,
    }

    impl Default for Params {
        fn default() -> Self {
            Self { hv: true }
        }
    }

    /// Both rows, whatever `hv`, as the script read them.
    #[must_use]
    pub fn products(_: &Value) -> Vec<Read> {
        vec![stat("iv"), stat("hv")]
    }

    #[derive(Clone, Debug)]
    pub struct State {
        hv: bool,
        last: [f64; 2],
    }

    impl Stream for State {
        type Params = Params;
        const OUTPUTS: &'static [&'static str] = &["iv", "hist"];

        fn new(p: &Params) -> Self {
            Self {
                hv: p.hv,
                last: [f64::NAN; 2],
            }
        }

        fn product(&mut self, k: usize, last: &[f64], _rows: &[f64]) {
            self.last[k] = last[0];
        }

        fn next(&mut self, _bar: &Bar, _src: f64, out: &mut [f64]) {
            out[0] = self.last[0] * 100.0;
            out[1] = if self.hv {
                self.last[1] * 100.0
            } else {
                f64::NAN
            };
        }
    }

    /// No rows in a batch: NaN throughout.
    #[must_use]
    pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
        stream::run::<State>(bars, src, p)
    }
}

/// A stream plotting one statistic's `price` as stated, its one output
/// named `$output`.
macro_rules! held {
    ($output:literal) => {
        #[derive(Clone, Debug)]
        pub struct State(f64);

        impl Stream for State {
            type Params = Params;
            const OUTPUTS: &'static [&'static str] = &[$output];

            fn new(_: &Params) -> Self {
                Self(f64::NAN)
            }

            fn product(&mut self, _k: usize, last: &[f64], _rows: &[f64]) {
                self.0 = last[0];
            }

            fn next(&mut self, _bar: &Bar, _src: f64, out: &mut [f64]) {
                out[0] = self.0;
            }
        }

        /// No rows in a batch: NaN throughout.
        #[must_use]
        pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
            stream::run::<State>(bars, src, p)
        }
    };
}

/// 0 at the 52-week low of implied volatility, 100 at its high.
pub mod iv_rank {
    use super::{Read, Value, stat};
    use crate::Bars;
    use crate::stream::{self, Bar, Stream};

    pub use super::NoParams as Params;

    #[must_use]
    pub fn products(_: &Value) -> Vec<Read> {
        vec![stat("iv_rank")]
    }

    held!("rank");
}

/// The share of the past 252 sessions whose implied volatility closed below
/// the day's, in percent.
pub mod iv_percentile {
    use super::{Read, Value, stat};
    use crate::Bars;
    use crate::stream::{self, Bar, Stream};

    pub use super::NoParams as Params;

    #[must_use]
    pub fn products(_: &Value) -> Vec<Read> {
        vec![stat("iv_percentile")]
    }

    held!("percentile");
}

/// Put over call, of the options' volume or of their open interest.
pub mod put_call {
    use super::{Deserialize, Read, Serialize, Value, stat};
    use crate::Bars;
    use crate::stream::{self, Bar, Stream};

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Basis {
        #[default]
        Volume,
        OpenInterest,
    }

    #[derive(Clone, Debug, Default, Deserialize, Serialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct Params {
        pub basis: Basis,
    }

    /// The basis's statistic; params its step refuses read nothing.
    #[must_use]
    pub fn products(params: &Value) -> Vec<Read> {
        Params::deserialize(params).map_or_else(
            |_| Vec::new(),
            |p| {
                vec![stat(match p.basis {
                    Basis::Volume => "put_call_volume",
                    Basis::OpenInterest => "put_call_oi",
                })]
            },
        )
    }

    held!("ratio");
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::stream::{Bar, Stream};

    /// `S` over three bars, `row` handed before the second; its outputs per bar.
    fn run<S: Stream>(p: &S::Params, rows: &[(usize, f64)]) -> Vec<Vec<f64>> {
        let mut s = S::new(p);
        let mut out = vec![f64::NAN; S::OUTPUTS.len()];
        (0..3)
            .map(|i| {
                if i == 1 {
                    for &(k, price) in rows {
                        s.product(k, &[price], &[price]);
                    }
                }
                s.next(&Bar::default(), f64::NAN, &mut out);
                out.clone()
            })
            .collect()
    }

    fn nan(v: &[f64]) -> bool {
        v.iter().all(|x| x.is_nan())
    }

    #[test]
    fn statistics_iv_plots_both_rows_in_percent_and_hv_off_plots_nan() {
        let got = run::<iv::State>(&iv::Params::default(), &[(0, 0.15), (1, 0.12)]);
        assert!(nan(&got[0]));
        assert_eq!(got[1], [15.0, 12.0]);
        assert_eq!(got[2], [15.0, 12.0], "held");
        let off = run::<iv::State>(&iv::Params { hv: false }, &[(0, 0.15), (1, 0.12)]);
        assert_eq!(off[2][0], 15.0);
        assert!(off[2][1].is_nan());
    }

    #[test]
    fn statistics_rank_percentile_and_put_call_plot_the_row_as_stated() {
        let rank = run::<iv_rank::State>(&NoParams {}, &[(0, 25.0)]);
        assert!(nan(&rank[0]) && rank[1] == [25.0] && rank[2] == [25.0]);
        let pct = run::<iv_percentile::State>(&NoParams {}, &[(0, 40.0)]);
        assert!(nan(&pct[0]) && pct[2] == [40.0]);
        let pc = run::<put_call::State>(&put_call::Params::default(), &[(0, 1.25)]);
        assert!(nan(&pc[0]) && pc[2] == [1.25]);
    }

    #[test]
    fn statistics_reads_name_their_stat_and_put_call_its_basis() {
        let words = |reads: Vec<Read>| -> Vec<Value> {
            reads
                .into_iter()
                .map(|r| {
                    assert_eq!((r.product, r.columns), ("statistics", &["price"][..]));
                    r.words
                })
                .collect()
        };
        assert_eq!(
            words(iv::products(&json!({"hv": false}))),
            [json!({"stat": "iv"}), json!({"stat": "hv"})]
        );
        assert_eq!(
            words(iv_rank::products(&json!({}))),
            [json!({"stat": "iv_rank"})]
        );
        assert_eq!(
            words(iv_percentile::products(&json!({}))),
            [json!({"stat": "iv_percentile"})]
        );
        assert_eq!(
            words(put_call::products(&json!({}))),
            [json!({"stat": "put_call_volume"})]
        );
        assert_eq!(
            words(put_call::products(&json!({"basis": "open_interest"}))),
            [json!({"stat": "put_call_oi"})]
        );
        assert!(put_call::products(&json!({"basis": "delta"})).is_empty());
    }
}
