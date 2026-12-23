//! An option chain in one shape for every provider: one [`ChainRow`] per
//! contract, quoted or a bare listing, and the [`Chain`] the hub answers.

use jiff::Timestamp;
use jiff::civil::Date;
use rust_decimal::Decimal;

use crate::data_request::ProviderId;
use crate::facts::{ExpiryType, Facts, Settlement};
use crate::intent::{Instrument, OptionRight};

/// Each index whose contracts list under more than one OCC root: the AM
/// monthlies under the index's own root, the weeklies under its `W` root, NDX's
/// under NDXP. `XSP` lists under one.
pub const INDEX_ROOTS: [(&str, &[&str]); 5] = [
    ("SPX", &["SPX", "SPXW"]),
    ("NDX", &["NDX", "NDXP"]),
    ("VIX", &["VIX", "VIXW"]),
    ("DJX", &["DJX", "DJXW"]),
    ("RUT", &["RUT", "RUTW"]),
];

/// The OCC roots `underlying`'s contracts list under, the underlying alone for
/// any but an [`INDEX_ROOTS`] index.
#[must_use]
pub fn roots_of(underlying: &str) -> Vec<String> {
    INDEX_ROOTS
        .iter()
        .find(|(index, _)| *index == underlying)
        .map_or_else(
            || vec![underlying.to_string()],
            |(_, roots)| roots.iter().map(ToString::to_string).collect(),
        )
}

/// A symbol as a chain's underlying, bare: `$SPX.X`, `$SPX` and `spx` are `SPX`.
/// Text that is no ask (a vendor's field, a stored row, a part's echo) only:
/// an ask is a [`crate::read::Subject`].
#[must_use]
pub fn bare_underlying(symbol: &str) -> String {
    let bare = symbol.trim().to_uppercase();
    let bare = bare.trim_start_matches('$');
    bare.strip_suffix(".X").unwrap_or(bare).to_string()
}

/// The underlying an OCC root's contracts are on (`SPXW` → `SPX`).
#[must_use]
pub fn underlying_of(root: &str) -> &str {
    INDEX_ROOTS
        .iter()
        .find(|(_, roots)| roots.contains(&root))
        .map_or(root, |(index, _)| index)
}

/// One contract of a chain. `contract` is its OCC-21 compact symbol,
/// `root` its OCC series (`SPX` beside `SPXW`). Every figure the vendor does
/// not state is absent: `facts` holds what the vendor states alone (its
/// `multiplier` never assumed 100), and `ts: None` is a listing with no quote.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ChainRow {
    /// The contract's OCC-21 compact id.
    pub contract: String,
    /// The underlying's bare symbol: `SPX`, never `$SPX.X`.
    pub underlying: String,
    /// The contract's OCC root: `SPXW` for an SPX weekly.
    pub root: String,
    /// The expiry date, `yyyy-mm-dd`.
    #[cfg_attr(feature = "schema", schemars(with = "crate::jiff_schema::Date"))]
    pub expiry: Date,
    /// The strike price.
    pub strike: Decimal,
    /// `Call` or `Put`.
    pub right: OptionRight,
    pub facts: Facts,
    /// Whether the vendor lists the contract as tradable; absent where it states nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tradable: Option<bool>,
    /// When the vendor quoted the row; absent for a listing with no quote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Option<crate::jiff_schema::Timestamp>")
    )]
    pub ts: Option<Timestamp>,
    /// The last print's vendor time where the vendor dates only that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Option<crate::jiff_schema::Timestamp>")
    )]
    pub last_ts: Option<Timestamp>,
    /// The best bid per share.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bid: Option<Decimal>,
    /// The best ask per share.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<Decimal>,
    /// `(bid + ask) / 2`, absent unless both sides are above zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mid: Option<Decimal>,
    /// The last trade's price per share.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<Decimal>,
    /// Contracts at the best bid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bid_size: Option<u64>,
    /// Contracts at the best ask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask_size: Option<u64>,
    /// Contracts in the last trade.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_size: Option<u64>,
    /// Contracts traded, as the vendor states it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<u64>,
    /// Contracts open, as the vendor states it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_interest: Option<u64>,
    /// Implied volatility as a fraction: `0.2` is 20%.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iv: Option<Decimal>,
    /// σ solved from the bid and from the ask, always Taji's (`computed`): no
    /// vendor states them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bid_iv: Option<Decimal>,
    /// σ solved from the ask, as `bid_iv` is from the bid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask_iv: Option<Decimal>,
    /// Per share: the option's price change for a 1.00 move in the underlying.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<Decimal>,
    /// Per share: delta's change for a 1.00 move in the underlying.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamma: Option<Decimal>,
    /// Per share, per calendar day in Taji's model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theta: Option<Decimal>,
    /// Per share, per 1.00 point of volatility in Taji's model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vega: Option<Decimal>,
    /// Per share, per 1.00 point of the rate in Taji's model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rho: Option<Decimal>,
    /// The vendor's, else Taji's model (`computed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theo: Option<Decimal>,
    /// The underlying's one-standard-deviation move to expiry, as a fraction of its price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub std_dev: Option<Decimal>,
    /// The underlying's price at expiry where a position opened at the mid breaks even: the
    /// vendor's where it states one, else Taji's (`computed`), strike ± `mid`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breakeven: Option<Decimal>,
    /// The vendor's where it states them, else Taji's model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probability: Option<Probability>,
    /// The figures Taji computed from an option model where the vendor
    /// stated none; empty, every present figure is the vendor's. Not stored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub computed: Vec<String>,
}

/// A contract's vendor probabilities of finishing in the money, out of it and
/// past breakeven at expiry, off historical volatility and (`_iv`) implied.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Probability {
    /// Chance of finishing in the money at expiry, off historical volatility.
    pub itm: Option<Decimal>,
    /// Chance of finishing out of the money at expiry, off historical volatility.
    pub otm: Option<Decimal>,
    /// Chance of finishing past breakeven at expiry, off historical volatility.
    pub be: Option<Decimal>,
    /// Chance of finishing in the money at expiry, off implied volatility.
    pub itm_iv: Option<Decimal>,
    /// Chance of finishing out of the money at expiry, off implied volatility.
    pub otm_iv: Option<Decimal>,
    /// Chance of finishing past breakeven at expiry, off implied volatility.
    pub be_iv: Option<Decimal>,
    /// Chance a short position profits at expiry, off implied volatility: `1 - be_iv`.
    pub be_short_iv: Option<Decimal>,
}

/// The optional columns a provider fills of a `chains` row: the contract's
/// facts, then its quote and figures. `ts` is a stamp, and `mid`, `bid_iv` and
/// `ask_iv` are always the kernel's, so none is one.
pub const CHAIN_FILLS: &[&str] = &[
    "tradable",
    "multiplier",
    "ticks",
    "spread_ticks",
    "last_trade_at",
    "first_notice",
    "settlement",
    "style",
    "expiry_type",
    "qty_step",
    "min_qty",
    "bid",
    "ask",
    "last",
    "volume",
    "open_interest",
    "bid_size",
    "ask_size",
    "last_size",
    "iv",
    "delta",
    "gamma",
    "theta",
    "vega",
    "rho",
    "theo",
    "std_dev",
    "breakeven",
    "p_itm",
    "p_otm",
    "p_be",
    "p_itm_iv",
    "p_otm_iv",
    "p_be_iv",
    "p_be_short_iv",
];

impl crate::read::Filled for ChainRow {
    fn filled(&self) -> Vec<&'static str> {
        let f = &self.facts;
        let p = self.probability.as_ref();
        let stated = |of: fn(&Probability) -> Option<Decimal>| p.and_then(of).is_some();
        [
            ("tradable", self.tradable.is_some()),
            ("multiplier", f.multiplier.is_some()),
            ("ticks", f.ticks.is_some()),
            ("spread_ticks", f.spread_ticks.is_some()),
            ("last_trade_at", f.last_trade_at.is_some()),
            ("first_notice", f.first_notice.is_some()),
            ("settlement", f.settlement.is_some()),
            ("style", f.style.is_some()),
            ("expiry_type", f.expiry_type.is_some()),
            ("qty_step", f.qty_step.is_some()),
            ("min_qty", f.min_qty.is_some()),
            ("bid", self.bid.is_some()),
            ("ask", self.ask.is_some()),
            ("last", self.last.is_some()),
            ("volume", self.volume.is_some()),
            ("open_interest", self.open_interest.is_some()),
            ("bid_size", self.bid_size.is_some()),
            ("ask_size", self.ask_size.is_some()),
            ("last_size", self.last_size.is_some()),
            ("iv", self.iv.is_some()),
            ("delta", self.delta.is_some()),
            ("gamma", self.gamma.is_some()),
            ("theta", self.theta.is_some()),
            ("vega", self.vega.is_some()),
            ("rho", self.rho.is_some()),
            ("theo", self.theo.is_some()),
            ("std_dev", self.std_dev.is_some()),
            ("breakeven", self.breakeven.is_some()),
            ("p_itm", stated(|p| p.itm)),
            ("p_otm", stated(|p| p.otm)),
            ("p_be", stated(|p| p.be)),
            ("p_itm_iv", stated(|p| p.itm_iv)),
            ("p_otm_iv", stated(|p| p.otm_iv)),
            ("p_be_iv", stated(|p| p.be_iv)),
            ("p_be_short_iv", stated(|p| p.be_short_iv)),
        ]
        .into_iter()
        .filter_map(|(name, on)| on.then_some(name))
        .collect()
    }
}

impl ChainRow {
    /// A listing of `contract` under `underlying`, every other field absent;
    /// `None` for a spelling [`Instrument::of_symbol`] does not read as an option.
    #[must_use]
    pub fn listing(underlying: &str, contract: &str) -> Option<Self> {
        let Instrument::Option {
            root,
            expiry,
            strike,
            right,
        } = Instrument::of_symbol(contract)?
        else {
            return None;
        };
        let instrument = Instrument::Option {
            root: root.clone(),
            expiry,
            strike,
            right,
        };
        Some(Self::new(
            instrument.id(),
            underlying,
            root,
            expiry,
            strike,
            right,
        ))
    }

    /// A listing of `contract` as given, every other field absent: a future
    /// option's spelling (`NQZ26 C28750`) under its trading class `root`.
    #[must_use]
    pub fn new(
        contract: String,
        underlying: &str,
        root: String,
        expiry: Date,
        strike: Decimal,
        right: OptionRight,
    ) -> Self {
        Self {
            contract,
            underlying: underlying.to_string(),
            root,
            expiry,
            strike,
            right,
            facts: Facts::default(),
            tradable: None,
            ts: None,
            last_ts: None,
            bid: None,
            ask: None,
            mid: None,
            last: None,
            bid_size: None,
            ask_size: None,
            last_size: None,
            volume: None,
            open_interest: None,
            iv: None,
            bid_iv: None,
            ask_iv: None,
            delta: None,
            gamma: None,
            theta: None,
            vega: None,
            rho: None,
            theo: None,
            std_dev: None,
            breakeven: None,
            probability: None,
            computed: Vec::new(),
        }
    }

    /// Taji's `breakeven`: the strike plus (a call) or less (a put) the `mid`, the price
    /// a position is opened at; absent without one.
    #[must_use]
    pub fn model_breakeven(&self) -> Option<Decimal> {
        let call = self.right == OptionRight::Call;
        self.mid.map(|mid| {
            if call {
                self.strike + mid
            } else {
                self.strike - mid
            }
        })
    }

    /// `mid` off both sides, the one place it is derived; a side absent or not
    /// above zero leaves it absent.
    #[must_use]
    pub fn with_mid(mut self) -> Self {
        self.mid = match (self.bid, self.ask) {
            (Some(bid), Some(ask)) if bid > Decimal::ZERO && ask > Decimal::ZERO => {
                Some((bid + ask) / Decimal::TWO)
            }
            _ => None,
        };
        self
    }

    #[must_use]
    pub fn instrument(&self) -> Instrument {
        Instrument::of_symbol(&self.contract).unwrap_or(Instrument::Option {
            root: self.root.clone(),
            expiry: self.expiry,
            strike: self.strike,
            right: self.right,
        })
    }
}

/// One `(expiry, root)` the rows list, `dte` whole days from the ask's session.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Expiry {
    #[cfg_attr(feature = "schema", schemars(with = "crate::jiff_schema::Date"))]
    pub expiry: Date,
    pub root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settlement: Option<Settlement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expiry_type: Option<ExpiryType>,
    pub dte: u32,
    /// The strike nearest the spot, the lower on a tie ([`with_atm`]); null
    /// without a spot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub atm_strike: Option<Decimal>,
}

impl Expiry {
    /// One `(expiry, root)` a provider's listing names, `dte` whole days from
    /// `today`; nothing else stated.
    #[must_use]
    pub fn listed(expiry: Date, root: String, today: Date) -> Expiry {
        Expiry {
            expiry,
            root,
            settlement: None,
            expiry_type: None,
            dte: u32::try_from(today.until(expiry).map_or(0, |span| span.get_days())).unwrap_or(0),
            atm_strike: None,
        }
    }
}

/// `get/chains`' body. `expiries` is derived from `rows`, or on `strikes=0`
/// from the provider's listing.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Chain {
    pub underlying: String,
    #[serde(with = "provider_word")]
    pub provider: ProviderId,
    pub spot: Option<Decimal>,
    pub ts: Timestamp,
    pub expiries: Vec<Expiry>,
    pub rows: Vec<ChainRow>,
    pub warnings: Vec<String>,
    /// Which of the provider's feeds quoted `rows`, as [`crate::read::ChainMeta`]
    /// carries it.
    #[serde(default)]
    pub feed: Option<String>,
}

impl Chain {
    /// Each distinct `(expiry, root)` ascending, its first row's settlement and
    /// type.
    #[must_use]
    pub fn expiries_of(rows: &[ChainRow], today: Date) -> Vec<Expiry> {
        let mut out: Vec<Expiry> = Vec::new();
        for row in rows {
            if out
                .iter()
                .any(|e| e.expiry == row.expiry && e.root == row.root)
            {
                continue;
            }
            out.push(Expiry {
                settlement: row.facts.settlement,
                expiry_type: row.facts.expiry_type,
                ..Expiry::listed(row.expiry, row.root.clone(), today)
            });
        }
        out.sort_by(|a, b| a.expiry.cmp(&b.expiry).then_with(|| a.root.cmp(&b.root)));
        out
    }
}

/// `expiries` with each `(expiry, root)`'s `atm_strike` filled off `rows`: the
/// strike nearest `spot`, the lower on a tie; null without a spot above zero.
#[must_use]
pub fn with_atm(
    mut expiries: Vec<Expiry>,
    rows: &[ChainRow],
    spot: Option<Decimal>,
) -> Vec<Expiry> {
    let spot = spot.filter(|s| *s > Decimal::ZERO);
    for e in &mut expiries {
        e.atm_strike = spot.and_then(|spot| {
            rows.iter()
                .filter(|r| r.expiry == e.expiry && r.root == e.root)
                .map(|r| r.strike)
                .min_by(|a, b| (*a - spot).abs().cmp(&(*b - spot).abs()).then(a.cmp(b)))
        });
    }
    expiries
}

/// A row's figures off its quote and the underlying, every one the
/// kernel's; `_pct` is ×100, and a figure with a
/// null input is null.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowFigures {
    pub intrinsic: Option<Decimal>,
    pub time_value: Option<Decimal>,
    pub to_breakeven_pct: Option<Decimal>,
    pub distance: Option<Decimal>,
    pub distance_pct: Option<Decimal>,
    pub spread_pct: Option<Decimal>,
    pub bid_yield_pct: Option<Decimal>,
    pub ask_yield_pct: Option<Decimal>,
    pub bid_yield_ann_pct: Option<Decimal>,
    pub ask_yield_ann_pct: Option<Decimal>,
    pub iv_spread: Option<Decimal>,
}

/// `row`'s [`RowFigures`] at `spot` (used only above zero), `dte` the days to
/// its expiry; the annualized yields are null at 0 or no `dte`.
#[must_use]
pub fn figures(row: &ChainRow, spot: Option<Decimal>, dte: Option<u32>) -> RowFigures {
    let hundred = Decimal::ONE_HUNDRED;
    let k = row.strike;
    let s = spot.filter(|s| *s > Decimal::ZERO);
    let call = row.right == OptionRight::Call;
    let intrinsic = s.map(|s| (if call { s - k } else { k - s }).max(Decimal::ZERO));
    let breakeven = row.breakeven.or_else(|| row.model_breakeven());
    let yield_pct = |side: Option<Decimal>| Some(side? / s? * hundred);
    let annual = |y: Option<Decimal>| {
        let dte = dte.filter(|d| *d > 0)?;
        Some(y? * Decimal::from(365) / Decimal::from(dte))
    };
    let (bid_yield_pct, ask_yield_pct) = (yield_pct(row.bid), yield_pct(row.ask));
    RowFigures {
        intrinsic,
        time_value: row
            .mid
            .zip(intrinsic)
            .map(|(mid, i)| (mid - i).max(Decimal::ZERO)),
        to_breakeven_pct: breakeven.zip(s).map(|(b, s)| (b - s) / s * hundred),
        distance: s.map(|s| (k - s).abs()),
        distance_pct: s.map(|s| (k - s).abs() / s * hundred),
        spread_pct: row
            .bid
            .zip(row.ask)
            .zip(row.mid)
            .map(|((bid, ask), mid)| (ask - bid) / mid * hundred),
        bid_yield_pct,
        ask_yield_pct,
        bid_yield_ann_pct: annual(bid_yield_pct),
        ask_yield_ann_pct: annual(ask_yield_pct),
        iv_spread: row.ask_iv.zip(row.bid_iv).map(|(a, b)| a - b),
    }
}

/// [`ProviderId`] as its wire word, the word every other body names it by.
pub mod provider_word {
    use crate::data_request::ProviderId;

    pub fn serialize<S: serde::Serializer>(p: &ProviderId, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(p.wire())
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<ProviderId, D::Error> {
        let word = <String as serde::Deserialize>::deserialize(d)?;
        ProviderId::register(&word).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn expiries_are_each_date_and_root_once_ascending() {
        let row = |c: &str| ChainRow::listing("SPX", c).unwrap();
        let rows = [
            row("SPXW261016P05700000"),
            row("SPX261016P05700000"),
            row("SPXW261009C05800000"),
            row("SPXW261009P05800000"),
            row("SPX261120C06000000"),
        ];
        let expiries = Chain::expiries_of(&rows, date(2026, 10, 9));
        let seen: Vec<(Date, &str, u32)> = expiries
            .iter()
            .map(|e| (e.expiry, e.root.as_str(), e.dte))
            .collect();
        assert_eq!(
            seen,
            [
                (date(2026, 10, 9), "SPXW", 0),
                (date(2026, 10, 16), "SPX", 7),
                (date(2026, 10, 16), "SPXW", 7),
                (date(2026, 11, 20), "SPX", 42),
            ]
        );
    }

    #[test]
    fn a_listing_round_trips_with_no_quote_key() {
        let row = ChainRow::listing("SPY", "SPY261016P00500000").unwrap();
        let json = serde_json::to_value(&row).unwrap();
        for key in [
            "ts",
            "bid",
            "ask",
            "mid",
            "last",
            "volume",
            "open_interest",
            "iv",
            "delta",
        ] {
            assert!(json.get(key).is_none(), "{key}");
        }
        assert_eq!(json["contract"], "SPY261016P00500000");
        assert_eq!(serde_json::from_value::<ChainRow>(json).unwrap(), row);
    }

    #[test]
    fn an_index_lists_under_its_weekly_root_too() {
        assert_eq!(roots_of("VIX"), ["VIX", "VIXW"]);
        assert_eq!(roots_of("NDX"), ["NDX", "NDXP"]);
        assert_eq!(roots_of("XSP"), ["XSP"]);
        assert_eq!(underlying_of("RUTW"), "RUT");
    }

    fn quoted(contract: &str) -> ChainRow {
        let d = |v: i64| Some(Decimal::new(v, 2));
        let mut row = ChainRow::listing("SPY", contract).unwrap();
        (row.bid, row.ask, row.theo) = (d(200), d(240), d(230));
        (row.bid_iv, row.ask_iv) = (d(20), d(26));
        row.with_mid()
    }

    /// Worked by hand at S 100, bid 2.00, ask 2.40 (mid 2.20), theo 2.30, 30 days.
    #[test]
    fn figures_of_a_call_and_a_put() {
        let d = |v: i64, scale: u32| Some(Decimal::new(v, scale));
        let spot = d(100, 0);
        let call = figures(&quoted("SPY261016C00098000"), spot, Some(30));
        assert_eq!(call.intrinsic, d(2, 0));
        assert_eq!(call.time_value, d(20, 2));
        assert_eq!(call.to_breakeven_pct, d(20, 2));
        assert_eq!((call.distance, call.distance_pct), (d(2, 0), d(2, 0)));
        // 0.40 / 2.20 * 100
        assert_eq!(
            call.spread_pct,
            Some(Decimal::new(40, 2) / Decimal::new(220, 2) * Decimal::ONE_HUNDRED)
        );
        assert_eq!(
            (call.bid_yield_pct, call.ask_yield_pct),
            (d(2, 0), d(24, 1))
        );
        // 2 * 365 / 30
        assert_eq!(
            call.bid_yield_ann_pct,
            Some(Decimal::from(730) / Decimal::from(30))
        );
        assert_eq!(call.iv_spread, d(6, 2));
        let put = figures(&quoted("SPY261016P00098000"), spot, Some(30));
        assert_eq!(put.intrinsic, d(0, 0));
        assert_eq!(put.time_value, d(220, 2));
        assert_eq!(put.to_breakeven_pct, d(-420, 2));
    }

    #[test]
    fn figures_are_null_where_an_input_is() {
        let spot = Some(Decimal::new(100, 0));
        let row = quoted("SPY261016C00098000");
        let bare = figures(&row, None, Some(30));
        assert_eq!(bare.intrinsic, None);
        assert_eq!(bare.distance_pct, None);
        assert_eq!(bare.bid_yield_pct, None);
        assert_eq!(bare.to_breakeven_pct, None);
        assert_eq!(bare.spread_pct, figures(&row, spot, None).spread_pct);
        assert_eq!(figures(&row, Some(Decimal::ZERO), Some(30)).intrinsic, None);
        for dte in [None, Some(0)] {
            let f = figures(&row, spot, dte);
            assert_eq!((f.bid_yield_ann_pct, f.ask_yield_ann_pct), (None, None));
            assert!(f.bid_yield_pct.is_some());
        }
        let mut no_mid = row.clone();
        no_mid.mid = None;
        let f = figures(&no_mid, spot, Some(30));
        assert_eq!((f.time_value, f.to_breakeven_pct), (None, None));
        no_mid.bid = None;
        assert_eq!(figures(&no_mid, spot, Some(30)).spread_pct, None);
        no_mid.ask_iv = None;
        assert_eq!(figures(&no_mid, spot, Some(30)).iv_spread, None);
    }

    #[test]
    fn the_atm_strike_is_the_nearest_the_lower_on_a_tie() {
        let rows: Vec<ChainRow> = [
            "SPY261016C00095000",
            "SPY261016C00100000",
            "SPY261016P00105000",
        ]
        .iter()
        .map(|c| ChainRow::listing("SPY", c).unwrap())
        .collect();
        let expiries = Chain::expiries_of(&rows, date(2026, 10, 9));
        let at = |spot: Option<i64>| {
            with_atm(expiries.clone(), &rows, spot.map(|s| Decimal::new(s, 1)))[0].atm_strike
        };
        assert_eq!(at(Some(1010)), Some(Decimal::new(100, 0)));
        assert_eq!(at(Some(1025)), Some(Decimal::new(100, 0)));
        assert_eq!(at(Some(1026)), Some(Decimal::new(105, 0)));
        assert_eq!(at(None), None);
    }

    #[test]
    fn mid_is_both_sides_or_none() {
        let mut row = ChainRow::listing("SPY", "SPY261016P00500000").unwrap();
        row.bid = Some(Decimal::new(120, 2));
        row.ask = Some(Decimal::new(130, 2));
        assert_eq!(row.clone().with_mid().mid, Some(Decimal::new(125, 2)));
        row.bid = Some(Decimal::ZERO);
        assert_eq!(row.with_mid().mid, None);
    }
}
