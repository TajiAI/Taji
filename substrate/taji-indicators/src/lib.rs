//! Indicator math, one implementation: the chart's kernel and every plugin
//! compute their numbers from these functions. An indicator is
//! [`Bars`] and its source column in, one column per output out, NaN the
//! `na`. [`defs::DEFS`] is every built-in's definition, [`defs::by_name`] its
//! lookup by the chart's names and params JSON. Each is a [`stream::Stream`]
//! (O(1) per bar, `make`) and its `compute` a loop over it; outputs are
//! unshifted, [`defs::drawn`] places them by `Def::offsets`.

#![forbid(unsafe_code)]

/// Module `$m`'s `compute` as a [`Compute`].
macro_rules! compute {
    ($m:ident) => {
        |bars, src, params| {
            let p: $m::Params =
                serde::Deserialize::deserialize(params).map_err(|e| e.to_string())?;
            Ok($m::compute(bars, src, &p))
        }
    };
}

pub mod anchor;
pub mod defs;
pub mod manifest;
pub mod primitives;

pub mod accdist;
pub mod adr;
pub mod adx;
pub mod adx_dmi;
pub mod alligator;
pub mod alma;
pub mod aroon;
pub mod aroon_osc;
pub mod atr;
pub mod awesome;
pub mod bb_percent_b;
pub mod bbtrend;
pub mod bbw;
pub mod bollinger;
pub mod bop;
pub mod bull_bear_power;
pub mod cci;
pub mod chaikin_osc;
pub mod chande_kroll_stop;
pub mod chandelier_exit;
pub mod chop;
pub mod cmf;
pub mod cmo;
pub mod cog;
pub mod connors_rsi;
pub mod coppock;
pub mod dema;
pub mod demarker;
pub mod donchian;
pub mod dpo;
pub mod drawings;
pub mod efi;
pub mod ema;
pub mod envelope;
pub mod eom;
pub mod fisher;
pub mod footprint;
pub mod highest;
pub mod hma;
pub mod hv;
pub mod ichimoku;
pub mod kama;
pub mod kcw;
pub mod keltner;
pub mod klinger;
pub mod kst;
pub mod lowest;
pub mod lsma;
pub mod ma_cross;
pub mod ma_ribbon;
pub mod macd;
pub mod mass_index;
pub mod mcginley;
pub mod median;
pub mod mfi;
pub mod momentum;
pub mod nvi;
pub mod obv;
pub mod opening_range;
pub mod parabolic_sar;
pub mod pivot_point_levels;
pub mod pmo;
pub mod ppo;
pub mod premarket_range;
pub mod prior_day_levels;
pub mod pullback_ma;
pub mod pvi;
pub mod pvo;
pub mod pvt;
pub mod pzo;
pub mod rci;
pub mod rci_ribbon;
pub mod relative_volume;
pub mod rma;
pub mod roc;
pub mod rsi;
pub mod rvgi;
pub mod rvi;
pub mod rwi;
pub mod sma;
pub mod smi;
pub mod smi_ergodic;
pub mod smi_ergodic_osc;
pub mod smoothing;
pub mod special_k;
pub mod statistics;
pub mod stc;
pub mod stdev;
pub mod stoch_rsi;
pub mod stochastic;
pub mod stream;
pub mod supertrend;
pub mod swma;
pub mod szo;
pub mod ta;
pub mod tema;
pub mod trend_strength;
pub mod trix;
pub mod tsi;
pub mod twap;
pub mod ulcer_index;
pub mod ultimate;
pub mod vhf;
pub mod volatility_stop;
pub mod volume;
pub mod vortex;
pub mod vwap;
pub mod vwma;
pub mod vzo;
pub mod williams_r;
pub mod wma;
pub mod woodies_cci;

/// The bars an indicator reads beyond its source. A field a side does not
/// hold is empty (the SDK's undeclared volume, a side without sessions), and
/// an indicator that needs it answers NaN.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bars<'a> {
    /// UTC seconds of each bar's open.
    pub time: &'a [i64],
    pub open: &'a [f64],
    pub high: &'a [f64],
    pub low: &'a [f64],
    pub close: &'a [f64],
    pub volume: &'a [f64],
    /// The trading day each bar belongs to, `yyyymmdd`.
    pub session_date: &'a [f64],
    /// `0.0` premarket, `1.0` regular, `2.0` postmarket.
    pub session_phase: &'a [f64],
    /// The session's scheduled regular open, UTC seconds.
    pub regular_open: &'a [f64],
    /// The host saw the first bar open its session.
    pub opens_session: bool,
    /// Each bar's [`stream::Bar::events`].
    pub events: &'a [u8],
}

/// An indicator over bars, its source and its params as JSON (missing fields
/// default, unknown ones refused): one column per output.
pub type Compute = fn(&Bars, &[f64], &serde_json::Value) -> Result<Vec<Vec<f64>>, String>;
