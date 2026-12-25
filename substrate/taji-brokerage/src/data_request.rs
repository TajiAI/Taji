//! The canonical data request a dataset is keyed by, the providers that can answer it, and the
//! static ranking over them.

use std::sync::{PoisonError, RwLock, RwLockReadGuard};

use serde::{Deserialize, Serialize};
use taji_types::{Adjustment, Timeframe};

use crate::calendar::SessionCalendar;
use crate::capabilities::{DataProduct, EquitySession};

const DAY: i64 = 86_400;

/// The tier a dataset is stored at; a read at any timeframe reads its [`Self::of`] tier and
/// aggregates on the way out. A seconds read folds the 1 s tier; a minute's and up never read
/// it, the vendor's minute standing as given. Intraday bars count from the chart session's open, and every
/// open but CME crypto's sits on a half hour, so a 5m and a 30m tier tile those sessions; a
/// 1h or 4h tier's bars start where its session opens (09:30), off the clock's grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Interval {
    OneSecond,
    OneMinute,
    FiveMinute,
    HalfHour,
    Hour,
    FourHour,
    Daily,
}

impl Interval {
    pub const ALL: [Self; 7] = [
        Self::OneSecond,
        Self::OneMinute,
        Self::FiveMinute,
        Self::HalfHour,
        Self::Hour,
        Self::FourHour,
        Self::Daily,
    ];

    /// Every tier from the minute up: what a provider serving no seconds declares.
    pub const FROM_MINUTE: [Self; 6] = [
        Self::OneMinute,
        Self::FiveMinute,
        Self::HalfHour,
        Self::Hour,
        Self::FourHour,
        Self::Daily,
    ];

    pub fn wire(self) -> &'static str {
        match self {
            Self::OneSecond => "1s",
            Self::OneMinute => "1m",
            Self::FiveMinute => "5m",
            Self::HalfHour => "30m",
            Self::Hour => "1h",
            Self::FourHour => "4h",
            Self::Daily => "D",
        }
    }

    /// Whether the tier's bars start off the clock's grid, counted from their
    /// session's open (`hub::bar_start`) rather than a UTC boundary.
    #[must_use]
    pub const fn is_hours(self) -> bool {
        matches!(self, Self::Hour | Self::FourHour)
    }

    pub fn from_wire(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|i| i.wire() == word)
    }

    pub fn timeframe(self) -> Timeframe {
        match self {
            Self::OneSecond => Timeframe::OneSecond,
            Self::OneMinute => Timeframe::OneMinute,
            Self::FiveMinute => Timeframe::FiveMinute,
            Self::HalfHour => Timeframe::ThirtyMinute,
            Self::Hour => Timeframe::OneHour,
            Self::FourHour => Timeframe::FourHour,
            Self::Daily => Timeframe::Daily,
        }
    }

    /// The coarsest tier `tf`'s bars tile on `calendar`: 1s to 59s read 1s,
    /// 1m/2m/3m 1m, 5m/10m/15m/45m 5m, 30m/90m 30m, 1h/2h/3h 1h, 4h/8h 4h, D
    /// and coarser D. CME crypto opens at 17:02 ET, off every 5m and 30m
    /// bucket, so it reads 1m at every intraday size from the minute.
    pub fn of(tf: Timeframe, calendar: Option<SessionCalendar>) -> Self {
        let secs = tf.seconds();
        if !tf.is_intraday() {
            Self::Daily
        } else if secs % 60 != 0 {
            Self::OneSecond
        } else if calendar == Some(SessionCalendar::CmeCrypto) {
            Self::OneMinute
        } else if secs % 14_400 == 0 {
            Self::FourHour
        } else if secs % 3_600 == 0 {
            Self::Hour
        } else if secs % 1800 == 0 {
            Self::HalfHour
        } else if secs % 300 == 0 {
            Self::FiveMinute
        } else {
            Self::OneMinute
        }
    }

    /// [`Self::of`] on `item`'s calendar ([`SessionCalendar::of_item`]).
    pub fn of_item(tf: Timeframe, item: &crate::Subject) -> Self {
        Self::of(tf, SessionCalendar::of_item(item))
    }

    #[must_use]
    pub const fn is_intraday(self) -> bool {
        !matches!(self, Self::Daily)
    }

    fn max_span(self) -> i64 {
        match self {
            Self::OneSecond => DAY,
            Self::OneMinute => 3 * 366 * DAY,
            Self::FiveMinute => 15 * 366 * DAY,
            Self::HalfHour | Self::Hour | Self::FourHour | Self::Daily => 40 * 366 * DAY,
        }
    }
}

/// One canonical request: what a dataset is keyed by. `start`/`end` UTC seconds, `[start, end)`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DataRequest {
    /// The asked item: its class routes, its key is the store's text.
    pub item: crate::Subject,
    pub interval: Interval,
    pub start: i64,
    pub end: i64,
    pub adjustment: Adjustment,
    pub session: EquitySession,
}

impl DataRequest {
    /// Refuses `end <= start` and a span past the cap: `OneSecond` a day,
    /// `OneMinute` 3 × 366 days, `FiveMinute` 15 × 366, `HalfHour` and `Daily`
    /// 40 × 366. The error
    /// text is the reason, one line.
    pub fn new(
        item: &crate::Subject,
        interval: Interval,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> Result<Self, String> {
        let cap_days = interval.max_span() / DAY;
        if end - start > interval.max_span() {
            return Err(format!(
                "a {} request spans at most {cap_days} days",
                interval.wire()
            ));
        }
        Self::spanning(item, interval, start, end, adjustment)
    }

    /// [`Self::new`] without the span cap, for what a series holds over many requests.
    pub fn spanning(
        item: &crate::Subject,
        interval: Interval,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> Result<Self, String> {
        if end <= start {
            return Err(format!("end {end} is not after start {start}"));
        }
        Ok(Self {
            item: item.clone(),
            interval,
            start,
            end,
            adjustment,
            session: item.class().map_or(EquitySession::Regular, |class| {
                EquitySession::default_for(class, interval.timeframe())
            }),
        })
    }
}

/// The price bases a read takes, one list for every surface.
pub const ADJUSTMENTS: [Adjustment; 4] = [
    Adjustment::Raw,
    Adjustment::Split,
    Adjustment::SplitSpinoff,
    Adjustment::SplitDividendSpinoff,
];

/// The timeframes a data read takes, as `Display` spells them.
pub const TIMEFRAMES: [Timeframe; 10] = [
    Timeframe::OneMinute,
    Timeframe::FiveMinute,
    Timeframe::FifteenMinute,
    Timeframe::ThirtyMinute,
    Timeframe::OneHour,
    Timeframe::FourHour,
    Timeframe::Daily,
    Timeframe::Weekly,
    Timeframe::Monthly,
    Timeframe::Yearly,
];

/// The adjustment's word in a dataset id and on the wire.
pub fn adjustment_word(adjustment: Adjustment) -> &'static str {
    match adjustment {
        Adjustment::Raw => "raw",
        Adjustment::Split => "split",
        Adjustment::SplitSpinoff => "split-spinoff",
        Adjustment::SplitDividendSpinoff => "split-dividend-spinoff",
    }
}

/// `word` read back; `None` for one that is no basis.
#[must_use]
pub fn adjustment_of_word(word: &str) -> Option<Adjustment> {
    ADJUSTMENTS
        .into_iter()
        .find(|a| adjustment_word(*a) == word)
}

/// What a symbol is, for both halves of the coverage map: which provider can
/// serve its bars, and which venue will trade it. Wider than the classes an
/// order routes as: an index trades nothing itself and still has data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum InstrumentClass {
    Equity,
    Index,
    Future,
    Option,
    Crypto,
    /// An option on a dated future, the venue's own spelling (`NQZ26 C30750`).
    FutureOption,
    /// A currency pair, `EUR/USD`.
    Forex,
}

impl InstrumentClass {
    pub const ALL: [Self; 7] = [
        Self::Equity,
        Self::Index,
        Self::Future,
        Self::Option,
        Self::Crypto,
        Self::FutureOption,
        Self::Forex,
    ];

    pub fn wire(self) -> &'static str {
        match self {
            Self::Equity => "equity",
            Self::Index => "index",
            Self::Future => "future",
            Self::Option => "option",
            Self::Crypto => "crypto",
            Self::FutureOption => "future_option",
            Self::Forex => "forex",
        }
    }

    /// [`Self::wire`] read back; `None` for a word that is not a class.
    pub fn of_wire(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|class| class.wire() == word)
    }

    /// The classes a venue declares order capability for, in the order of the
    /// wire's order doors. Not an index (nobody routes an order to `$SPX`,
    /// options on it are `Option`) nor forex, which no built venue orders.
    pub const ORDERABLE: [Self; 5] = [
        Self::Equity,
        Self::Option,
        Self::Future,
        Self::Crypto,
        Self::FutureOption,
    ];

    #[must_use]
    pub const fn orderable(self) -> bool {
        !matches!(self, Self::Index | Self::Forex)
    }

    /// What a bars symbol is, by its spelling alone — the whole rule, and there
    /// is no symbology layer under it: `$SPX` is an index, `EUR/USD` (two
    /// ISO 4217 codes, [`FIAT`]) a forex pair, any other `BASE/QUOTE` (`BTC/USD`,
    /// `XAU/USD`) a crypto pair, `@ES`/`ES1!`/`ES.c.0` a continuous future ([`is_continuous`]), a
    /// dated contract (`MNQM6`, `ESZ26`) a future, a dated future with a right
    /// and a strike (`NQZ26 C30750`) a future option, an OCC contract
    /// ([`is_occ`]) or a brokerage's spelling of one ([`is_ts_option`]) an
    /// option; anything else an equity.
    pub fn of_symbol(symbol: &str) -> Self {
        let symbol = symbol.trim();
        if symbol.starts_with('$') {
            Self::Index
        } else if symbol
            .split_once('/')
            .is_some_and(|(base, quote)| FIAT.contains(&base) && FIAT.contains(&quote))
        {
            Self::Forex
        } else if symbol.contains('/') {
            Self::Crypto
        } else if is_future_option(symbol) {
            Self::FutureOption
        } else if is_continuous(symbol) || is_dated_future(symbol) {
            Self::Future
        } else if is_occ(symbol) || is_ts_option(symbol) {
            Self::Option
        } else {
            Self::Equity
        }
    }
}

impl crate::read::Subject {
    /// `text` a row states the `class` of (a vendor's, a venue's, the
    /// store's) as an item: a future row's continuous spelling is
    /// `continuous:`, a one-digit year two digits. Never text Taji spelled.
    ///
    /// # Errors
    /// Text the class's grammar refuses.
    pub fn of_row(class: InstrumentClass, text: &str) -> Result<Self, String> {
        let text = &two_digit_year(
            text,
            chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp(),
        );
        let kind = if class == InstrumentClass::Future && is_continuous(text) {
            "continuous"
        } else {
            class.wire()
        };
        format!("{kind}:{text}").parse()
    }
}

/// `<buy|sell>:<ratio>:<contract>` comma-joined, each contract an option: the
/// grammar of a `spread:` item's legs. The side reads
/// in any case, as a symbol key uppercases it.
///
/// # Errors
/// The first leg off the grammar, in words.
pub fn parse_legs(raw: &str) -> Result<Vec<crate::intent::Leg>, String> {
    use crate::intent::Instrument;
    legs_of(raw, |contract| {
        Instrument::of_symbol(contract)
            .filter(|i| matches!(i, Instrument::Option { .. }))
            .ok_or_else(|| format!("{contract} is not an option contract"))
    })
}

/// [`parse_legs`], each contract one an order's spread holds: an option, or a
/// dated future with its year in two digits, so no clock is read.
pub(crate) fn parse_order_legs(raw: &str) -> Result<Vec<crate::intent::Leg>, String> {
    use crate::intent::Instrument;
    legs_of(raw, |contract| {
        Instrument::of_symbol(contract)
            .filter(|i| match i {
                Instrument::Option { .. } => true,
                Instrument::Future { .. } => i.id() == contract,
                _ => false,
            })
            .ok_or_else(|| format!("{contract} is not an option or a dated future such as ESZ26"))
    })
}

fn legs_of(
    raw: &str,
    contract_of: impl Fn(&str) -> Result<crate::intent::Instrument, String>,
) -> Result<Vec<crate::intent::Leg>, String> {
    use crate::intent::{Leg, Side};
    raw.split(',')
        .map(|leg| {
            let mut parts = leg.splitn(3, ':');
            let (Some(side), Some(ratio), Some(contract)) =
                (parts.next(), parts.next(), parts.next())
            else {
                return Err(format!("{leg} is not <buy|sell>:<ratio>:<contract>"));
            };
            let side = match side.to_ascii_lowercase().as_str() {
                "buy" => Side::Buy,
                "sell" => Side::Sell,
                _ => return Err(format!("{side} is not buy or sell")),
            };
            let ratio = ratio
                .parse::<u32>()
                .ok()
                .filter(|r| *r > 0)
                .ok_or_else(|| format!("ratio {ratio} is not a whole number above zero"))?;
            Ok(Leg {
                instrument: contract_of(contract)?,
                side,
                ratio,
                effect: None,
            })
        })
        .collect()
}

/// The kernel's one spelling of a vendor's symbol: trimmed, uppercased, and an
/// index `$<ROOT>`, a brokerage's and a gateway venue's `$<ROOT>.X` read as it.
#[must_use]
pub fn canonical_symbol(symbol: &str) -> String {
    let symbol = symbol.trim().to_ascii_uppercase();
    match symbol.strip_suffix(".X") {
        Some(root) if symbol.starts_with('$') => root.to_string(),
        _ => symbol,
    }
}

/// ISO 4217 List One (six-group.com, published 2026-09-17, fetched 2026-10-03)
/// less its `X` codes: metals, SDR, test and no-currency, none a forex pair.
pub(crate) const FIAT: &[&str] = &[
    "AED", "AFN", "ALL", "AMD", "AOA", "ARS", "AUD", "AWG", "AZN", "BAM", "BBD", "BDT", "BHD",
    "BIF", "BMD", "BND", "BOB", "BOV", "BRL", "BSD", "BTN", "BWP", "BYN", "BZD", "CAD", "CDF",
    "CHE", "CHF", "CHW", "CLF", "CLP", "CNY", "COP", "COU", "CRC", "CUP", "CVE", "CZK", "DJF",
    "DKK", "DOP", "DZD", "EGP", "ERN", "ETB", "EUR", "FJD", "FKP", "GBP", "GEL", "GHS", "GIP",
    "GMD", "GNF", "GTQ", "GYD", "HKD", "HNL", "HTG", "HUF", "IDR", "ILS", "INR", "IQD", "IRR",
    "ISK", "JMD", "JOD", "JPY", "KES", "KGS", "KHR", "KMF", "KPW", "KRW", "KWD", "KYD", "KZT",
    "LAK", "LBP", "LKR", "LRD", "LSL", "LYD", "MAD", "MDL", "MGA", "MKD", "MMK", "MNT", "MOP",
    "MRU", "MUR", "MVR", "MWK", "MXN", "MXV", "MYR", "MZN", "NAD", "NGN", "NIO", "NOK", "NPR",
    "NZD", "OMR", "PAB", "PEN", "PGK", "PHP", "PKR", "PLN", "PYG", "QAR", "RON", "RSD", "RUB",
    "RWF", "SAR", "SBD", "SCR", "SDG", "SEK", "SGD", "SHP", "SLE", "SOS", "SRD", "SSP", "STN",
    "SVC", "SYP", "SZL", "THB", "TJS", "TMT", "TND", "TOP", "TRY", "TTD", "TWD", "TZS", "UAH",
    "UGX", "USD", "USN", "UYI", "UYU", "UYW", "UZS", "VED", "VES", "VND", "VUV", "WST", "YER",
    "ZAR", "ZMW", "ZWG",
];

/// A continuous future, a roll no one can hold: `@ES`, `ES1!`, `ES.c.0` in
/// any case (a symbol key uppercases it).
#[must_use]
pub fn is_continuous(symbol: &str) -> bool {
    symbol.starts_with('@')
        || symbol.ends_with('!')
        || symbol
            .to_ascii_lowercase()
            .rsplit_once(".c.")
            .is_some_and(|(root, n)| {
                !root.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
            })
}

/// `<dated future> <C|P><strike>`, a brokerage's spelling (`NQZ26 C30750`),
/// and a third token, the trading class, off the root's standard one (the gateway venue's
/// weekly `NQZ26 C30500 Q1A`).
#[must_use]
pub fn is_future_option(symbol: &str) -> bool {
    let mut words = symbol.split(' ');
    let (Some(future), Some(contract)) = (words.next(), words.next()) else {
        return false;
    };
    let class = words.next();
    if words.next().is_some()
        || class.is_some_and(|class| {
            !(2..=4).contains(&class.len())
                || !class
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        })
    {
        return false;
    }
    let Some(strike) = contract
        .strip_prefix('C')
        .or_else(|| contract.strip_prefix('P'))
    else {
        return false;
    };
    is_dated_future(future)
        && strike.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && strike.parse::<f64>().is_ok()
}

/// A dated futures contract, `^[A-Z0-9]{1,3}[FGHJKMNQUVXZ][0-9]{1,2}$` with a
/// letter in the root (`6EZ26`, `M2KZ26`): a root, a month code and a one- or
/// two-digit year. No equity ticker ends in a digit.
#[must_use]
pub fn is_dated_future(symbol: &str) -> bool {
    let bytes = symbol.as_bytes();
    let digits = bytes
        .iter()
        .rev()
        .take_while(|b| b.is_ascii_digit())
        .count();
    let Some(month_at) = bytes.len().checked_sub(digits + 1) else {
        return false;
    };
    (1..=2).contains(&digits)
        && (1..=3).contains(&month_at)
        && b"FGHJKMNQUVXZ".contains(&bytes[month_at])
        && bytes[..month_at]
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && bytes[..month_at].iter().any(u8::is_ascii_uppercase)
}

/// A continuous spelling's calendar rank: `@NQ`, `NQ1!` and `NQ.c.0` the
/// front, 0; `NQ2!` and `NQ.c.1` 1; `None` off the grammar.
#[must_use]
pub fn continuous_rank(spelling: &str) -> Option<u32> {
    if spelling.starts_with('@') {
        return Some(0);
    }
    if let Some(head) = spelling.strip_suffix('!') {
        let root = head.trim_end_matches(|c: char| c.is_ascii_digit());
        return head[root.len()..].parse::<u32>().ok()?.checked_sub(1);
    }
    spelling
        .to_ascii_lowercase()
        .rsplit_once(".c.")?
        .1
        .parse()
        .ok()
}

/// A future's or future option's root: `ESZ26`, `@ES`, `ES1!`, `ES.c.0` and
/// `ESZ26 C6500` are `ES`; `None` for anything else.
#[must_use]
pub fn future_root(symbol: &str) -> Option<&str> {
    let symbol = symbol.trim();
    let first = symbol.split(' ').next()?;
    let root = if is_dated_future(first) && (first == symbol || is_future_option(symbol)) {
        let head = first.trim_end_matches(|c: char| c.is_ascii_digit());
        &head[..head.len() - 1]
    } else if !is_continuous(symbol) {
        return None;
    } else if let Some(root) = symbol.strip_prefix('@') {
        root
    } else if let Some(head) = symbol.strip_suffix('!') {
        head.trim_end_matches(|c: char| c.is_ascii_digit())
    } else {
        &symbol[..symbol.to_ascii_lowercase().rfind(".c.")?]
    };
    (!root.is_empty()).then_some(root)
}

/// A dated contract's one label, `{root}{M}{yy}` (`("ES", 2026, 12)` → `ESZ26`); a month
/// off 1-12 (a hand-written body) spells `?`, which no parser or venue takes.
#[must_use]
pub fn dated_future_id(root: &str, year: u16, month: u8) -> String {
    let code = usize::from(month)
        .checked_sub(1)
        .and_then(|m| b"FGHJKMNQUVXZ".get(m))
        .map_or('?', |c| char::from(*c));
    format!("{root}{code}{:02}", year % 100)
}

/// Untyped `text` (a vendor's, a venue's, a chart's) with a one-digit-year
/// dated future's year in two digits, its decade read from `at` (seconds)
/// ([`dated_future_parts_at`]); a typed item takes two digits only.
fn two_digit_year(text: &str, at: i64) -> String {
    use chrono::Datelike;
    let upper = text.trim().to_ascii_uppercase();
    let one_digit = upper.bytes().rev().take_while(u8::is_ascii_digit).count() == 1;
    let year = chrono::DateTime::from_timestamp(at, 0)
        .and_then(|t| u16::try_from(t.year()).ok())
        .filter(|_| one_digit);
    match year.and_then(|year| dated_future_parts_at(&upper, year)) {
        Some((root, year, _)) => {
            let code = &upper[root.len()..=root.len()];
            format!("{root}{code}{:02}", year % 100)
        }
        None => text.trim().to_string(),
    }
}

/// A dated contract's root, year and month (`MNQZ26` → `("MNQ", 2026, 12)`).
/// A two-digit year is `20yy`; a one-digit year is this decade's year ending
/// in it, the next decade's when that year is past (`ESZ6` in 2027 is 2036).
#[must_use]
pub fn dated_future_parts(symbol: &str) -> Option<(&str, u16, u8)> {
    use chrono::Datelike;
    let this_year = u16::try_from(
        chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).year(),
    )
    .ok()?;
    dated_future_parts_at(symbol, this_year)
}

/// [`dated_future_parts`] as read in `this_year`.
#[must_use]
pub fn dated_future_parts_at(symbol: &str, this_year: u16) -> Option<(&str, u16, u8)> {
    if !is_dated_future(symbol) {
        return None;
    }
    let head = symbol.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits: u16 = symbol[head.len()..].parse().ok()?;
    let (root, code) = head.split_at(head.len() - 1);
    let month = b"FGHJKMNQUVXZ"
        .iter()
        .position(|m| code.as_bytes()[0] == *m)?;
    let year = if symbol.len() - head.len() == 2 {
        2000 + digits
    } else {
        let year = this_year - this_year % 10 + digits;
        if year < this_year { year + 10 } else { year }
    };
    Some((root, year, u8::try_from(month + 1).ok()?))
}

/// An OCC contract symbol — root of 1–6 letters, `YYMMDD`, `C`/`P`, strike ×
/// 1000 in eight digits (`AAPL260925C00120000`) — with the OCC-21 padding
/// spaces (`SPXW  260925P05000000`) dropped.
#[must_use]
pub fn is_occ(symbol: &str) -> bool {
    let symbol: Vec<u8> = symbol.bytes().filter(|b| *b != b' ').collect();
    let Some(root_len) = symbol.len().checked_sub(15) else {
        return false;
    };
    let (root, rest) = symbol.split_at(root_len);
    (1..=6).contains(&root.len())
        && root.iter().all(u8::is_ascii_uppercase)
        && rest[..6].iter().all(u8::is_ascii_digit)
        && matches!(rest[6], b'C' | b'P')
        && rest[7..].iter().all(u8::is_ascii_digit)
}

/// A brokerage's option contract, `<root> <yymmdd><C|P><strike>`
/// (`AAPL 261218C300`, `SPXW 261218P5000`), the strike in dollars.
#[must_use]
pub fn is_ts_option(symbol: &str) -> bool {
    let Some((root, contract)) = symbol.split_once(' ') else {
        return false;
    };
    let contract = contract.as_bytes();
    (1..=6).contains(&root.len())
        && root.bytes().all(|b| b.is_ascii_uppercase())
        && contract.len() > 7
        && contract[..6].iter().all(u8::is_ascii_digit)
        && matches!(contract[6], b'C' | b'P')
        && contract[7..]
            .iter()
            .all(|b| b.is_ascii_digit() || *b == b'.')
        && std::str::from_utf8(&contract[7..]).is_ok_and(|k| k.parse::<f64>().is_ok())
}

/// A data provider Taji can be linked to, interned by plugin id. NOT
/// `taji_types::Venue`: `Venue` names the order path.
/// [`Self::SYNTHETIC`] is never linked: it is the provenance of a generated
/// series, so a sidecar never names a vendor over bars no vendor sent.
/// [`Self::COMPOSITE`] is never linked either: the source of a summed book.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProviderId(&'static str);

static REGISTERED: RwLock<Vec<&'static str>> = RwLock::new(Vec::new());

fn registered() -> RwLockReadGuard<'static, Vec<&'static str>> {
    REGISTERED.read().unwrap_or_else(PoisonError::into_inner)
}

impl std::fmt::Debug for ProviderId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.wire(), f)
    }
}

impl Serialize for ProviderId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.wire())
    }
}

impl<'de> Deserialize<'de> for ProviderId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let id = String::deserialize(deserializer)?;
        Self::register(&id).map_err(serde::de::Error::custom)
    }
}

impl ProviderId {
    /// The provenance of a generated series, never linked.
    pub const SYNTHETIC: Self = Self("synthetic");
    /// The source of a book the hub sums from several providers', never linked.
    pub const COMPOSITE: Self = Self("composite");

    /// `id`'s provider, interned once per process.
    ///
    /// # Errors
    /// `not a provider id: <id>` where `id` is not [`taji_types::is_plugin_id`];
    /// past 65,536 registered ids.
    pub fn register(id: &str) -> Result<Self, String> {
        if !taji_types::is_plugin_id(id) {
            return Err(format!("not a provider id: {id}"));
        }
        if let Some(p) = Self::from_wire(id) {
            return Ok(p);
        }
        let mut table = REGISTERED.write().unwrap_or_else(PoisonError::into_inner);
        if let Some(&held) = table.iter().find(|held| **held == id) {
            return Ok(Self(held));
        }
        // Decodes intern, so bound the table at 65,536 entries.
        if table.len() >= 65_536 {
            return Err("registered provider table is full".to_string());
        }
        let leaked: &'static str = Box::leak(id.to_owned().into_boxed_str());
        table.push(leaked);
        Ok(Self(leaked))
    }

    pub const fn wire(self) -> &'static str {
        self.0
    }

    pub fn from_wire(word: &str) -> Option<Self> {
        if let Some(kernel) = [Self::SYNTHETIC, Self::COMPOSITE]
            .into_iter()
            .find(|k| k.0 == word)
        {
            return Some(kernel);
        }
        registered()
            .iter()
            .copied()
            .find(|held| *held == word)
            .map(Self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CostClass {
    Free,
    /// A subscription the vendor charges for first, then nothing a read.
    Plan,
    Metered,
}

/// How far back a provider's bars at one (class, interval) reach: from a fixed
/// first day, or over a trailing window of days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    Since(i64),
    Rolling(u32),
}

impl Depth {
    /// The earliest second a read made at `now` can start.
    #[must_use]
    pub fn start(self, now: i64) -> i64 {
        match self {
            Self::Since(first) => first,
            Self::Rolling(days) => now - i64::from(days) * DAY,
        }
    }
}

/// What a key's plan lets a provider do with a class, or one product of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Realtime,
    /// Streams `late_s` seconds behind the market.
    Delayed {
        late_s: i64,
    },
    /// History served, nothing streams.
    History,
    Refused,
}

impl Access {
    #[must_use]
    pub fn wire(self) -> &'static str {
        match self {
            Self::Realtime => "realtime",
            Self::Delayed { .. } => "delayed",
            Self::History => "history",
            Self::Refused => "refused",
        }
    }
}

/// What one provider serves of bars: its source's `Facts::bars_cap`, each
/// row from its own `plugins/<name>/README.md`. A class is listed only where
/// that doc measures it.
pub struct ProviderCap {
    /// The instrument classes this provider serves bars for. A class absent
    /// here is one a bars rank will not reach for, so an index ask never lands
    /// on an equities-only provider.
    pub classes: &'static [InstrumentClass],
    pub intervals: &'static [Interval],
    /// The bars of each intraday tier a first paint's request holds at most:
    /// its read is cut into chunks this size, all in flight at once, where
    /// the vendor answers a shorter span sooner.
    pub first: &'static [(Interval, usize)],
    /// A class's own intervals where narrower than `intervals`.
    pub narrowed: &'static [(InstrumentClass, &'static [Interval])],
    /// Where each served (class, interval) reaches back; no entry is unmeasured.
    pub depth: &'static [(InstrumentClass, Interval, Depth)],
    pub adjustments: &'static [Adjustment],
    /// Classes whose intraday bars carry no volume: last among equals.
    pub volumeless: &'static [InstrumentClass],
    pub cost: CostClass,
    pub rate_per_min: u32,
    /// The coarse tiers asked at their own size, each `(class, sessions,
    /// intervals)`: where the vendor's bars start where Taji's do. A 5m or 30m
    /// tier not here is asked at 1m and folded; a 1h or 4h tier not here is
    /// folded off the native 1h, else off the 30m tier's size. An hour tier is
    /// native where the vendor counts from the session's open, or where its
    /// fixed grid (whole UTC hours, 4h from a midnight) meets the open in both
    /// clocks; folded where the grid misses it, where a cell was probed in one
    /// clock only, and where unmeasured.
    pub native: &'static [(
        InstrumentClass,
        &'static [EquitySession],
        &'static [Interval],
    )],
    /// Seconds short of now a bars read of a class ends, where the vendor
    /// refuses one closer or its bars are out that late; a class not here
    /// runs to now. The hub holds the minute starting before it whole, so a
    /// delay's clip is the delay plus a minute.
    pub clip_s: &'static [(InstrumentClass, i64)],
    /// Its bars state no corporate-action basis, so a series of it holds none
    /// rather than the one asked.
    pub basisless: bool,
    /// Whether its source reads an equity's forming day, which a daily rank
    /// asks before any history.
    pub forms_day: bool,
}

impl ProviderCap {
    /// How far back `class` bars at `interval` reach, `None` unmeasured; a
    /// coarse intraday tier with no row of its own reaches as far as its minutes.
    #[must_use]
    pub fn depth(&self, class: InstrumentClass, interval: Interval) -> Option<Depth> {
        let row = |interval| {
            self.depth
                .iter()
                .find(|(c, i, _)| (*c, *i) == (class, interval))
                .map(|(_, _, depth)| *depth)
        };
        match interval {
            Interval::OneSecond | Interval::OneMinute | Interval::Daily => row(interval),
            Interval::FiveMinute | Interval::HalfHour | Interval::Hour | Interval::FourHour => {
                row(interval).or_else(|| row(Interval::OneMinute))
            }
        }
    }

    /// The bars of `interval` a first paint's request holds at most, `None`
    /// one request.
    #[must_use]
    pub fn first(&self, interval: Interval) -> Option<usize> {
        tier_bars(self.first, interval)
    }

    /// The intervals this provider serves `class` bars at.
    #[must_use]
    pub fn intervals_of(&self, class: InstrumentClass) -> &'static [Interval] {
        self.narrowed
            .iter()
            .find(|(narrowed, _)| *narrowed == class)
            .map_or(self.intervals, |(_, intervals)| intervals)
    }

    /// Whether `class` bars at `interval` in `session` are asked at their own
    /// size ([`Self::native`]).
    #[must_use]
    pub fn native(
        &self,
        class: InstrumentClass,
        session: EquitySession,
        interval: Interval,
    ) -> bool {
        (self.native.iter()).any(|(c, sessions, intervals)| {
            *c == class && sessions.contains(&session) && intervals.contains(&interval)
        })
    }

    /// [`Self::clip_s`] of `class`, 0 where it runs to now.
    #[must_use]
    pub fn clip_s(&self, class: InstrumentClass) -> i64 {
        (self.clip_s.iter())
            .find(|(c, _)| *c == class)
            .map_or(0, |(_, s)| *s)
    }

    /// Whether it serves `req` read as `class`. Only an equity has a
    /// corporate-action basis to match; no other class's bars change with one.
    #[must_use]
    pub fn serves(&self, req: &DataRequest, class: InstrumentClass) -> bool {
        self.classes.contains(&class)
            && self.intervals_of(class).contains(&req.interval)
            && (class != InstrumentClass::Equity || self.adjustments.contains(&req.adjustment))
    }
}

fn tier_bars(rows: &[(Interval, usize)], interval: Interval) -> Option<usize> {
    rows.iter()
        .find(|(i, _)| *i == interval)
        .map(|(_, bars)| *bars)
}

/// A bars rank's key: free before metered, volume before none, then the
/// provider's [`Ties::place`], then higher rate.
pub type RankKey = (bool, bool, u8, std::cmp::Reverse<u32>);

/// `cap`'s [`RankKey`] for `req` read as `class` at `place`, `None` where it
/// is not capable: class served, interval served, adjustment served (depth is
/// `hub::source`'s).
#[must_use]
pub fn rank_key(
    req: &DataRequest,
    class: InstrumentClass,
    cap: &ProviderCap,
    place: u8,
) -> Option<RankKey> {
    if !cap.serves(req, class) {
        return None;
    }
    let volumeless = req.interval.is_intraday() && cap.volumeless.contains(&class);
    Some((
        cap.cost == CostClass::Metered,
        volumeless,
        place,
        std::cmp::Reverse(cap.rate_per_min),
    ))
}

/// The order among providers where facts leave them equal: one per kernel,
/// handed in by the crate that composes it. No plugin ranks itself.
#[derive(Debug)]
pub struct Ties {
    /// Every provider the build names, in seat order at boot and at an
    /// unlock. One it does not name sorts after every one it names, by id.
    pub seat: &'static [&'static str],
    /// The order a device's link lists its providers in; unnamed after.
    pub listed: &'static [&'static str],
    /// The order the Connections page draws its providers in; unnamed after,
    /// by id.
    pub board: &'static [&'static str],
    /// Orders the process's bars table, read off the build's `Ties`. One it
    /// does not name sorts after every one it names.
    pub table: &'static [&'static str],
    /// Bars history: place among equals, lower first; unnamed is 9.
    pub place: &'static [(&'static str, u8)],
    /// A live upstream's rank, lower first; unnamed is 9.
    pub stream: &'static [(&'static str, u8)],
    /// Other history, best first; a classed row is read before its
    /// product's unclassed row.
    pub reference: &'static [(
        DataProduct,
        Option<InstrumentClass>,
        &'static [&'static str],
    )],
    /// After every other provider in every read but bars.
    pub last: &'static [&'static str],
    /// Ahead of every other provider in a live rank, the user's list too, and
    /// first in the linked order whenever it is linked.
    pub live_first: &'static [&'static str],
    /// `get/details`: per class and column group word, who states the group
    /// best, best first. A provider no row names for a class is not asked.
    pub details: &'static [(InstrumentClass, &'static str, &'static [&'static str])],
    /// Each joined product's field groups, each in its own order, best first.
    pub groups: &'static [(DataProduct, &'static str, &'static [&'static str])],
    /// Whose held option chain is read first; a generated one after them all.
    pub chains: &'static [&'static str],
}

impl Ties {
    /// A build that names no provider: each is ordered by id.
    pub const NONE: Self = Self {
        seat: &[],
        listed: &[],
        board: &[],
        table: &[],
        place: &[],
        stream: &[],
        reference: &[],
        last: &[],
        live_first: &[],
        details: &[],
        groups: &[],
        chains: &[],
    };

    /// Whether the build names `id`.
    #[must_use]
    pub fn names(&self, id: &str) -> bool {
        self.seat.contains(&id)
    }

    /// `id`'s place in [`Self::seat`], `seat.len()` unnamed.
    #[must_use]
    pub fn seat(&self, id: &str) -> usize {
        (self.seat.iter())
            .position(|named| *named == id)
            .unwrap_or(self.seat.len())
    }

    /// `id`'s place in [`Self::listed`], `listed.len()` unnamed.
    #[must_use]
    pub fn listed(&self, id: &str) -> usize {
        (self.listed.iter())
            .position(|named| *named == id)
            .unwrap_or(self.listed.len())
    }

    /// `id`'s place in [`Self::table`], `table.len()` unnamed.
    #[must_use]
    pub fn table(&self, id: &str) -> usize {
        (self.table.iter())
            .position(|named| *named == id)
            .unwrap_or(self.table.len())
    }

    #[must_use]
    pub fn place(&self, id: &str) -> u8 {
        rank_of(self.place, id)
    }

    #[must_use]
    pub fn stream(&self, id: &str) -> u8 {
        rank_of(self.stream, id)
    }

    /// `id`'s place in `product`'s order read as `class`, `None` where that
    /// order does not name it.
    #[must_use]
    pub fn reference(&self, product: DataProduct, class: InstrumentClass, id: &str) -> Option<u8> {
        let row = |class| {
            (self.reference.iter())
                .find(|(p, c, _)| (*p, *c) == (product, class))
                .map(|(.., order)| *order)
        };
        let order = row(Some(class)).or_else(|| row(None))?;
        let i = order.iter().position(|named| *named == id)?;
        u8::try_from(i).ok()
    }

    #[must_use]
    pub fn last(&self, id: &str) -> bool {
        self.last.contains(&id)
    }

    #[must_use]
    pub fn live_first(&self, id: &str) -> bool {
        self.live_first.contains(&id)
    }
}

/// What holds no table: [`Ties::NONE`].
impl Default for &'static Ties {
    fn default() -> Self {
        &Ties::NONE
    }
}

fn rank_of(rows: &[(&str, u8)], id: &str) -> u8 {
    (rows.iter())
        .find(|(named, _)| *named == id)
        .map_or(9, |(_, rank)| *rank)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(text: &str) -> crate::Subject {
        text.parse().expect("an item")
    }

    /// Each continuous spelling's calendar rank.
    #[test]
    fn a_spelling_states_its_rank() {
        for (spelling, want) in [
            ("@NQ", Some(0)),
            ("NQ1!", Some(0)),
            ("6E1!", Some(0)),
            ("NQ.c.0", Some(0)),
            ("NQ2!", Some(1)),
            ("NQ.c.1", Some(1)),
            ("NQ.v.0", None),
        ] {
            assert_eq!(continuous_rank(spelling), want, "{spelling}");
        }
    }

    #[test]
    fn new_refuses_bad_input() {
        let a = Adjustment::Raw;
        assert!(DataRequest::new(&it("equity:AAPL"), Interval::Daily, DAY, DAY, a).is_err());
        assert!(DataRequest::new(&it("equity:AAPL"), Interval::Daily, DAY, 0, a).is_err());
        assert!(
            DataRequest::new(
                &it("equity:AAPL"),
                Interval::OneMinute,
                0,
                3 * 366 * DAY + 1,
                a
            )
            .is_err()
        );
        assert!(
            DataRequest::new(&it("equity:AAPL"), Interval::OneMinute, 0, 3 * 366 * DAY, a).is_ok()
        );
        assert!(
            DataRequest::new(
                &it("equity:AAPL"),
                Interval::Daily,
                0,
                40 * 366 * DAY + 1,
                a
            )
            .is_err()
        );
        assert!(
            DataRequest::new(&it("equity:AAPL"), Interval::Daily, 0, 40 * 366 * DAY, a).is_ok()
        );
    }

    #[test]
    fn a_depth_starts_at_its_day_or_its_window() {
        assert_eq!(Depth::Since(5).start(1_000_000), 5);
        assert_eq!(Depth::Rolling(2).start(1_000_000), 1_000_000 - 2 * DAY);
    }

    #[test]
    fn an_index_has_one_spelling() {
        assert_eq!(canonical_symbol("$spx.x"), "$SPX");
        assert_eq!(canonical_symbol(" $SPX "), "$SPX");
        assert_eq!(canonical_symbol("AAPL"), "AAPL");
        assert_eq!(canonical_symbol("MNQM6"), "MNQM6");
        assert_eq!(
            canonical_symbol("AAPL260925C00120000"),
            "AAPL260925C00120000"
        );
    }

    #[test]
    fn a_symbols_class_is_its_spelling() {
        use InstrumentClass as C;
        assert_eq!(C::of_symbol("$SPX.X"), C::Index);
        for forex in ["EUR/USD", "USD/JPY"] {
            assert_eq!(C::of_symbol(forex), C::Forex, "{forex}");
        }
        for crypto in ["BTC/USD", "ETH/USD", "USDT/USD", "BTC/EUR", "XAU/USD"] {
            assert_eq!(C::of_symbol(crypto), C::Crypto, "{crypto}");
        }
        assert_eq!(C::of_wire("forex"), Some(C::Forex));
        assert!(!C::Forex.orderable());
        assert_eq!(C::of_symbol("@ES"), C::Future);
        assert_eq!(C::of_symbol("ES1!"), C::Future);
        assert_eq!(C::of_symbol("ES.c.0"), C::Future);
        assert_eq!(
            C::of_symbol("ES.C.0"),
            C::Future,
            "a symbol key uppercases it"
        );
        assert_eq!(C::of_symbol("AAPL"), C::Equity);
        assert_eq!(C::of_symbol("AAPL260925C00120000"), C::Option);
        assert_eq!(C::of_symbol("SPXW260925P05000000"), C::Option);
        assert_eq!(C::of_symbol("SPXW  260925P05000000"), C::Option);
        assert_eq!(C::of_symbol("AAPL260925X00120000"), C::Equity);
        assert_eq!(C::of_symbol("AAPL 261218C300"), C::Option);
        assert_eq!(C::of_symbol("SPXW 261218P5000.5"), C::Option);
        assert_eq!(C::of_symbol("AAPL 261218X300"), C::Equity);
        for dated in ["MNQM6", "ESZ26", "NQH18", "6EZ26", "M2KZ26", "6JH7"] {
            assert_eq!(C::of_symbol(dated), C::Future, "{dated}");
        }
        for equity in ["AMZN", "F", "GE", "6Z26", "BRK.B"] {
            assert_eq!(C::of_symbol(equity), C::Equity, "{equity}");
        }
        for future_option in [
            "NQZ26 C30750",
            "NQH27 P21000",
            "MNQZ26 C30750.5",
            "NQZ26 C30500 Q1A",
            "ESZ26 P6000 EW",
            "ESV26 C6000 EW1",
        ] {
            assert_eq!(
                C::of_symbol(future_option),
                C::FutureOption,
                "{future_option}"
            );
        }
        assert_eq!(C::of_symbol("MNQZ26"), C::Future);
        for not_one in [
            "NQZ26 X30750",
            "NQZ26 C",
            "NQ C30750",
            "NQZ26 C3075O",
            "NQZ26 C30500 Q",
            "NQZ26 C30500 Q1A2B",
            "NQZ26 C30500 q1a",
            "NQZ26 C30500 Q1A X",
        ] {
            assert_ne!(C::of_symbol(not_one), C::FutureOption, "{not_one}");
        }
        for class in C::ALL {
            assert_eq!(C::ALL.iter().filter(|c| **c == class).count(), 1);
            assert_eq!(
                class.orderable(),
                C::ORDERABLE.contains(&class),
                "{class:?}"
            );
        }
    }

    #[test]
    fn a_dated_future_reads_as_root_year_and_month() {
        assert_eq!(
            dated_future_parts_at("MNQZ26", 2026),
            Some(("MNQ", 2026, 12))
        );
        assert_eq!(dated_future_parts_at("ESH27", 2026), Some(("ES", 2027, 3)));
        assert_eq!(
            dated_future_parts_at("MNQZ6", 2026),
            Some(("MNQ", 2026, 12))
        );
        assert_eq!(dated_future_parts_at("ESF9", 2026), Some(("ES", 2029, 1)));
        assert_eq!(dated_future_parts_at("6EZ26", 2026), Some(("6E", 2026, 12)));
        assert_eq!(
            dated_future_parts_at("M2KH27", 2026),
            Some(("M2K", 2027, 3))
        );
        assert_eq!(
            dated_future_parts_at("ESZ5", 2026),
            Some(("ES", 2035, 12)),
            "2025 is past"
        );
        assert_eq!(dated_future_parts_at("ESZ5", 2029), Some(("ES", 2035, 12)));
        for not_one in ["ESA26", "@ES", "ES1!", "AAPL", "NQZ26 C30750", "ES"] {
            assert_eq!(dated_future_parts_at(not_one, 2026), None, "{not_one}");
        }
        assert!(dated_future_parts("ESZ26").is_some());
        assert_eq!(dated_future_id("ES", 2026, 12), "ESZ26");
        assert_eq!(dated_future_id("6E", 2030, 3), "6EH30");
    }

    #[test]
    fn a_futures_root_reads_off_every_spelling() {
        for (symbol, root) in [
            ("ESZ26", "ES"),
            ("MNQM6", "MNQ"),
            ("M2KH27", "M2K"),
            ("@ES", "ES"),
            ("ES1!", "ES"),
            ("6E1!", "6E"),
            ("ES.c.0", "ES"),
            ("ES.C.0", "ES"),
            ("NQZ26 C30750", "NQ"),
            ("NQZ26 C30500 Q1A", "NQ"),
        ] {
            assert_eq!(future_root(symbol), Some(root), "{symbol}");
        }
        for none in [
            "AAPL",
            "BTC/USD",
            "$SPX",
            "AAPL 261218C300",
            "@",
            "!",
            "ESZ26 X",
        ] {
            assert_eq!(future_root(none), None, "{none}");
        }
    }

    #[test]
    fn interval_of_maps_the_wire_timeframes() {
        use Timeframe as T;
        use taji_types::ohlcv::BaseUnit::{Hour, Minute};
        let tiers = [
            (
                Interval::OneMinute,
                vec![T::OneMinute, T::multi(2, Minute), T::multi(3, Minute)],
            ),
            (
                Interval::FiveMinute,
                vec![
                    T::FiveMinute,
                    T::multi(10, Minute),
                    T::FifteenMinute,
                    T::multi(45, Minute),
                ],
            ),
            (
                Interval::HalfHour,
                vec![T::ThirtyMinute, T::multi(90, Minute)],
            ),
            (
                Interval::Hour,
                vec![T::OneHour, T::multi(2, Hour), T::multi(3, Hour)],
            ),
            (Interval::FourHour, vec![T::FourHour, T::multi(8, Hour)]),
            (
                Interval::Daily,
                vec![T::Daily, T::Weekly, T::Monthly, T::Yearly],
            ),
        ];
        for (tier, tfs) in tiers {
            for tf in tfs {
                for cal in [None, Some(SessionCalendar::UsEquities)] {
                    assert_eq!(Interval::of(tf, cal), tier, "{tf:?} {cal:?}");
                }
            }
        }
        for i in Interval::ALL {
            assert_eq!(Interval::from_wire(i.wire()), Some(i));
            assert_eq!(Interval::of(i.timeframe(), None), i);
        }
    }

    /// A timeframe short of a whole minute reads the 1 s tier; a minute's
    /// never does, and a 1 s request spans a day at most.
    #[test]
    fn a_seconds_timeframe_reads_the_one_second_tier() {
        let tf = |w| Timeframe::from_word(w).unwrap();
        for w in ["1s", "5s", "15s", "45s"] {
            for cal in [None, SessionCalendar::of_symbol("BTCZ26")] {
                assert_eq!(Interval::of(tf(w), cal), Interval::OneSecond, "{w}");
            }
        }
        for (w, tier) in [
            ("1m", Interval::OneMinute),
            ("2m", Interval::OneMinute),
            ("5m", Interval::FiveMinute),
        ] {
            assert_eq!(Interval::of(tf(w), None), tier, "{w}");
        }
        assert_eq!(Interval::from_wire("1s"), Some(Interval::OneSecond));
        assert_eq!(Interval::OneSecond.timeframe(), tf("1s"));
        let aapl = it("equity:AAPL");
        let ask =
            |end| DataRequest::new(&aapl, Interval::OneSecond, 0, end, Adjustment::Raw).is_ok();
        assert!(ask(DAY));
        assert!(!ask(DAY + 1));
    }

    /// CME crypto's 17:02 ET open tiles no 5m or 30m bucket: every intraday
    /// size reads its 1m tier, D its D.
    #[test]
    fn cme_crypto_reads_one_minute_at_every_intraday_size() {
        use Timeframe as T;
        let cal = SessionCalendar::of_symbol("BTCZ26");
        assert_eq!(cal, Some(SessionCalendar::CmeCrypto));
        for tf in [
            T::OneMinute,
            T::FiveMinute,
            T::FifteenMinute,
            T::ThirtyMinute,
            T::OneHour,
            T::FourHour,
        ] {
            assert_eq!(Interval::of(tf, cal), Interval::OneMinute, "{tf:?}");
        }
        assert_eq!(Interval::of(T::Daily, cal), Interval::Daily);
        let es = SessionCalendar::of_symbol("ESZ26");
        assert_eq!(Interval::of(T::OneHour, es), Interval::Hour);
    }

    #[test]
    fn a_provider_id_is_lowercase_letters_digits_and_hyphens() {
        let long = "a".repeat(64);
        for good in ["acme", "acme-web", "a1-b2", "x", "1x", long.as_str()] {
            assert!(ProviderId::register(good).is_ok(), "{good}");
        }
        let longer = "a".repeat(65);
        for bad in [
            "",
            longer.as_str(),
            "Acme",
            "acme_live",
            "-acme",
            "acme web",
            "../x",
            "é",
        ] {
            assert_eq!(
                ProviderId::register(bad),
                Err(format!("not a provider id: {bad}")),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_provider_is_its_id_in_every_form() {
        let toy = ProviderId::register("toy-x").unwrap();
        let acme = ProviderId::register("acme-a").unwrap();
        assert_eq!(ProviderId::register("toy-x"), Ok(toy));
        assert_eq!(ProviderId::from_wire("toy-x"), Some(toy));
        let mut all = [toy, ProviderId::SYNTHETIC, acme];
        all.sort();
        let got: Vec<_> = all
            .into_iter()
            .map(|p| {
                let json = serde_json::to_string(&p).unwrap();
                assert_eq!(serde_json::from_str::<ProviderId>(&json).unwrap(), p);
                (format!("{p:?}"), json, p.wire())
            })
            .collect();
        let want: Vec<_> = ["acme-a", "synthetic", "toy-x"]
            .into_iter()
            .map(|w| (format!("{w:?}"), format!("{w:?}"), w))
            .collect();
        assert_eq!(got, want);
        assert_eq!(ProviderId::register("synthetic"), Ok(ProviderId::SYNTHETIC));
        assert_eq!(
            ProviderId::from_wire("synthetic"),
            Some(ProviderId::SYNTHETIC)
        );
        for kernel in [ProviderId::SYNTHETIC, ProviderId::COMPOSITE] {
            assert_eq!(ProviderId::register(kernel.wire()), Ok(kernel));
            assert_eq!(ProviderId::from_wire(kernel.wire()), Some(kernel));
            let json = serde_json::to_string(&kernel).unwrap();
            assert_eq!(serde_json::from_str::<ProviderId>(&json).unwrap(), kernel);
        }
        assert_eq!(ProviderId::COMPOSITE.wire(), "composite");
        assert!(serde_json::from_str::<ProviderId>("\"Alpaca\"").is_err());
        let len = registered().len();
        assert_eq!(ProviderId::from_wire("never-seen"), None);
        assert_eq!(registered().len(), len);
        let decoded = serde_json::from_str::<ProviderId>("\"never-seen\"").unwrap();
        assert_eq!(decoded.wire(), "never-seen");
        assert_eq!(ProviderId::from_wire("never-seen"), Some(decoded));
    }
}
