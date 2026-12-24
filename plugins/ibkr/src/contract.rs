//! A Taji symbol as an IB contract: an equity as STK, an option in either
//! spelling (OCC, TradeStation's) as OPT, a dated future as FUT, the front
//! continuous one as CONTFUT, an option on a dated future as FOP, a crypto
//! pair as CRYPTO on PAXOS, a currency pair as CASH on IDEALPRO and an index
//! as IND; [`spell`] and [`taji_symbol`] are the way back.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use ibapi::contracts::{
    Contract, ContractDetails, ContractMonth, ExpirationDate, Expiry, OptionRight as IbRight,
    SecurityType,
};
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use taji_plugin::vendor::brokerage::data_request::{dated_future_parts, is_occ};
use taji_plugin::vendor::brokerage::{
    EquitySession, Instrument, InstrumentClass, OptionRight, Subject,
};
use taji_plugin::vendor::types::px;

use crate::{IbkrError, Tws};

/// `item`'s contract as an ask: an equity is STK in USD on SMART, and the
/// night leg of a `24h` read on IB's own `OVERNIGHT` venue (its day leg is
/// SMART's extended); an option is OPT on SMART ([`instrument_contract`]),
/// which trades no `24h` session; a dated
/// future FUT and the front continuous one (`@ES`, `ES1!`) CONTFUT, each on no
/// exchange so `contract_details` lists every listing; a future option
/// [`future_option_contract`], whatever the session (Globex is the one
/// session); a pair `BTC/USD` is CRYPTO on PAXOS, a currency pair `EUR/USD`
/// CASH on IDEALPRO (base symbol, quote currency) and an index `$SPX` IND,
/// whatever the session.
///
/// # Errors
/// `Unsupported` for a holding off USD (`SHOP.CAD`), an option in `24h`, a
/// continuous future past the front, a crypto pair quoted off USD, a parent, a
/// spread or a series; `Invalid` for a currency pair that is no `BASE/QUOTE`.
pub fn contract_of(item: &Subject, session: EquitySession) -> Result<Contract, IbkrError> {
    let exchange = match session {
        EquitySession::H24 => "OVERNIGHT",
        EquitySession::Regular
        | EquitySession::Extended
        | EquitySession::Pre
        | EquitySession::Post => "SMART",
    };
    match item {
        Subject::Instrument(Instrument::Equity { symbol }) if off_usd(symbol) => {
            Err(IbkrError::Unsupported(format!(
                "{symbol} is held off USD; Taji trades USD listings on ibkr"
            )))
        }
        Subject::Instrument(Instrument::Equity { symbol }) => {
            Ok(Contract::stock(symbol).on_exchange(exchange).build())
        }
        Subject::Instrument(Instrument::Option { .. }) if session == EquitySession::H24 => {
            Err(IbkrError::Unsupported("option session 24h".into()))
        }
        Subject::Instrument(i @ (Instrument::Option { .. } | Instrument::Future { .. })) => {
            instrument_contract(i)
        }
        Subject::Instrument(Instrument::FutureOption { contract }) => {
            future_option_contract(contract)
        }
        Subject::Instrument(Instrument::Crypto { pair }) => match pair.split_once('/') {
            Some((base, "USD")) if !base.is_empty() => Ok(Contract::crypto(base).build()),
            _ => Err(IbkrError::Unsupported(format!(
                "ibkr maps a crypto pair quoted in USD (BTC/USD), not {pair}"
            ))),
        },
        Subject::Instrument(Instrument::Forex { pair }) => match pair.split_once('/') {
            Some((base, quote)) if !base.is_empty() && !quote.is_empty() => {
                Ok(Contract::forex(base, quote).build())
            }
            _ => Err(IbkrError::Invalid(format!("{pair} is no BASE/QUOTE pair"))),
        },
        Subject::Instrument(Instrument::Index { symbol }) => {
            Ok(index_contract(symbol.trim_start_matches('$')))
        }
        Subject::Continuous { spelling } => {
            match spelling
                .strip_prefix('@')
                .or_else(|| spelling.strip_suffix("1!"))
            {
                Some(root) => Ok(Contract::continuous_futures(root).on_exchange("").build()),
                None => Err(IbkrError::Unsupported(format!(
                    "ibkr maps the front continuous future (@ES, ES1!), not {spelling}"
                ))),
            }
        }
        _ => Err(IbkrError::Unsupported(format!("ibkr maps no {item}"))),
    }
}

/// An index as IND on its home venue in its currency, SMART in USD for one
/// not tabled.
pub(crate) fn index_contract(symbol: &str) -> Contract {
    let (exchange, currency) = match symbol {
        "SPX" | "NDX" | "DJI" | "RUT" => ("CBOE", "USD"),
        "DAX" => ("EUREX", "EUR"),
        "FTSE" => ("LSE", "GBP"),
        _ => ("SMART", "USD"),
    };
    Contract::index(symbol)
        .on_exchange(exchange)
        .in_currency(currency)
        .build()
}

/// IB's expiry text (`YYYYMMDD`, `YYYYMM`), empty where there is none.
pub(crate) fn expiry_text(expiry: Option<&Expiry>) -> String {
    expiry.map(ToString::to_string).unwrap_or_default()
}

/// A contract's multiplier as IB's text (`100`, `0.1`), empty where it
/// states none.
pub(crate) fn multiplier_text(c: &Contract) -> String {
    c.multiplier.map(|m| m.to_string()).unwrap_or_default()
}

/// How many units of a contract's quote make one of its currency, never below 1:
/// 100 for corn, quoted in cents. IB states the strike and ticks of a contract's
/// details in the currency, and a quote, a bar, a chain's strikes and the strike of
/// an ask as quoted, which is how Taji serves a price (ibapi's
/// `docs/wire-facts/contracts.md`, "Price magnifier units").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Magnifier(Decimal);

impl Magnifier {
    /// Off IB's `priceMagnifier`, 0 where it sent none.
    #[must_use]
    pub fn new(stated: i32) -> Self {
        Self(Decimal::from(stated.max(1)))
    }

    #[must_use]
    pub fn of(details: &ContractDetails) -> Self {
        Self::new(details.price_magnifier)
    }

    /// A minimum tick, a market rule's edge or increment, or a strike of the
    /// details, as quoted.
    #[must_use]
    pub fn price(self, stated: f64) -> Option<Decimal> {
        Some(px::from_f64(stated)?.checked_mul(self.0)?.normalize())
    }

    /// IB's multiplier as money per 1.0 of the quoted price, `None` where it
    /// states none.
    #[must_use]
    pub fn multiplier(self, stated: &str) -> Option<Decimal> {
        let stated: Decimal = stated.parse().ok()?;
        (stated > Decimal::ZERO).then(|| (stated / self.0).normalize())
    }
}

/// The details' contract as IB takes it in an ask: its strike as quoted (a corn
/// option at the details' own 4.5 draws 200, and 450 is the one its chain lists).
#[must_use]
pub fn as_quoted(details: &ContractDetails) -> Contract {
    let of = Magnifier::of(details);
    Contract {
        strike: (details.contract.strike).map(|stated| of.price(stated).map_or(stated, px::to_f64)),
        ..details.contract.clone()
    }
}

/// IB's expiry text as the field: empty is none, and text that reads as no
/// date or month is sent as given.
pub(crate) fn expiry_field(text: &str) -> Option<Expiry> {
    (!text.is_empty()).then(|| {
        text.parse()
            .unwrap_or_else(|_| Expiry::Unknown(text.to_owned()))
    })
}

/// Text a venue or an order names, which states no kind, as an item: the one
/// edge where the kind is read off the spelling.
///
/// # Errors
/// `Invalid` for text no item reads.
pub fn untyped(text: &str) -> Result<Subject, IbkrError> {
    let text = text.trim().to_uppercase();
    Subject::of_row(InstrumentClass::of_symbol(&text), &text).map_err(IbkrError::Invalid)
}

/// `NQZ26 C30750` as FOP: the root, the future's month and the strike and
/// right, on no exchange so `contract_details` lists every class; a third
/// token (`NQZ26 C30500 Q1A`) is the trading class asked.
fn future_option_contract(symbol: &str) -> Result<Contract, IbkrError> {
    let refused = || {
        IbkrError::Invalid(format!(
            "{symbol} is no <dated future> <C|P><strike> [<class>]"
        ))
    };
    let mut words = symbol.split(' ');
    let (Some(future), Some(rest)) = (words.next(), words.next()) else {
        return Err(refused());
    };
    let trading_class = words.next().unwrap_or_default().to_string();
    let (root, year, month) = dated_future_parts(future).ok_or_else(refused)?;
    let right = match rest.as_bytes().first() {
        Some(b'C') => IbRight::Call,
        Some(b'P') => IbRight::Put,
        _ => return Err(refused()),
    };
    Ok(Contract {
        symbol: root.into(),
        security_type: Some(SecurityType::FuturesOption),
        last_trade_date_or_contract_month: expiry_field(&format!("{year}{month:02}")),
        strike: Some(rest[1..].parse().map_err(|_| refused())?),
        right: Some(right),
        exchange: "".into(),
        currency: "USD".into(),
        trading_class,
        ..Contract::default()
    })
}

/// A future option's third token: its trading class where that is not the
/// root's own (a weekly's or a serial's), else nothing.
pub(crate) fn class_token(contract: &Contract) -> String {
    let class = contract.trading_class.as_str();
    if class.is_empty() || class == contract.symbol.as_str() {
        String::new()
    } else {
        format!(" {class}")
    }
}

/// Taji's spelling of a contract IB answered: a stock its symbol, a dated
/// future `<root><month code><yy>` off IB's local symbol (`MNQZ6` →
/// `MNQZ26`), else off the last-trade date (a month early for CL and NG), a
/// continuous future `@<root>`, a future option its future's spelling,
/// `<C|P><strike>` and its class off the root's own, the future's month off
/// the local symbol's first word (`LOZ6` on CL → `CLZ26`), else off the date:
/// a weekly's is its own month, so [`future_option_spelling`] asks IB instead
/// wherever it can; anything else IB's local symbol.
#[must_use]
pub fn spell(contract: &Contract) -> String {
    const MONTHS: &[u8; 12] = b"FGHJKMNQUVXZ";
    match contract.security_type {
        Some(SecurityType::FuturesOption) => {
            let right = match contract.right {
                Some(IbRight::Call) => 'C',
                Some(IbRight::Put) => 'P',
                _ => return contract.local_symbol.clone(),
            };
            let local = contract.local_symbol.split(' ').next().unwrap_or_default();
            let future = match dated_future_parts(local) {
                Some((_, year, month)) => format!(
                    "{}{}{:02}",
                    contract.symbol,
                    MONTHS[usize::from(month) - 1] as char,
                    year % 100
                ),
                None => spell(&Contract {
                    security_type: Some(SecurityType::Future),
                    local_symbol: String::new(),
                    ..contract.clone()
                }),
            };
            format!(
                "{future} {right}{}{}",
                contract.strike.unwrap_or_default(),
                class_token(contract)
            )
        }
        Some(SecurityType::Stock) | None => contract.symbol.to_string(),
        Some(SecurityType::Future) => {
            if let Some((root, year, month)) = dated_future_parts(&contract.local_symbol) {
                let code = MONTHS[usize::from(month) - 1] as char;
                return format!("{root}{code}{:02}", year % 100);
            }
            let date = expiry_text(contract.last_trade_date_or_contract_month.as_ref());
            match (
                date.get(2..4),
                date.get(4..6).and_then(|m| m.parse::<usize>().ok()),
            ) {
                (Some(yy), Some(month @ 1..=12)) => {
                    format!("{}{}{yy}", contract.symbol, MONTHS[month - 1] as char)
                }
                _ => contract.symbol.to_string(),
            }
        }
        Some(SecurityType::ContinuousFuture) => format!("@{}", contract.symbol),
        _ => contract.local_symbol.clone(),
    }
}

/// Taji's symbol for a contract [`contract_of`] maps by its fields: a crypto
/// or currency pair `<base>/<currency>`, an index `$<symbol>`, a stock or option
/// off USD `<symbol or OCC>.<currency>` (that alone names the US listing), else
/// its symbol.
#[must_use]
pub fn taji_symbol(contract: &Contract) -> String {
    match contract.security_type {
        Some(SecurityType::Stock | SecurityType::Option) if contract.currency.as_str() != "USD" => {
            let words = occ_words(contract).unwrap_or_else(|| contract.symbol.to_string());
            format!("{words}.{}", contract.currency)
        }
        Some(SecurityType::Crypto | SecurityType::ForexPair) => {
            format!("{}/{}", contract.symbol, contract.currency)
        }
        Some(SecurityType::Index) => format!("${}", contract.symbol),
        _ => contract.symbol.to_string(),
    }
}

/// `symbol` is [`taji_symbol`]'s name for a stock or option off USD. IB spells a US
/// class with a space (`BRK B`), so no USD listing ends in `.` and three letters.
fn off_usd(symbol: &str) -> bool {
    symbol
        .rsplit_once('.')
        .is_some_and(|(_, c)| c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase()))
}

/// A future option's Taji spelling off IB's own row for it, never the
/// option's expiry: CL's LO Dec26 expires in November on CLZ26, and NQ's
/// weekly Q1A in October trades on NQZ26. The future's month is the row's
/// `contract_month`, its class token the row's class and its strike the row's
/// as quoted, the one its chain lists. The row is asked by
/// conid, else by the contract IB sent; paper answers both and refuses the
/// fields on no exchange 200 (`held_future_option_lookups`, 2026-10-01).
///
/// # Errors
/// `Invalid` for a contract with no conid or right or a row with no
/// `contract_month`, else the last ask's error.
pub async fn future_option_spelling(tws: &dyn Tws, option: &Contract) -> Result<String, IbkrError> {
    const MONTHS: &[u8; 12] = b"FGHJKMNQUVXZ";
    let right = match option.right {
        Some(IbRight::Call) => 'C',
        Some(IbRight::Put) => 'P',
        _ => {
            return Err(IbkrError::Invalid(format!(
                "{} names no right",
                option.local_symbol
            )));
        }
    };
    if option.contract_id == 0 {
        return Err(IbkrError::Invalid(format!(
            "{} carries no conid",
            option.local_symbol
        )));
    }
    let row = match details_by_conid(tws, option.contract_id, SecurityType::FuturesOption).await {
        Ok(row) => row,
        Err(_) => tws
            .contract_details(option.clone())
            .await?
            .into_iter()
            .find(|d| d.contract.contract_id == option.contract_id)
            .ok_or_else(|| {
                IbkrError::NotFound(format!("ibkr lists no contract {}", option.contract_id))
            })?,
    };
    let contract_month = expiry_text(row.contract_month.as_ref());
    let future = (|| {
        let yy = contract_month.get(2..4)?;
        let month: usize = contract_month.get(4..6)?.parse().ok()?;
        let code = *MONTHS.get(month.checked_sub(1)?)? as char;
        let root = if row.contract.symbol.as_str().is_empty() {
            &option.symbol
        } else {
            &row.contract.symbol
        };
        Some(format!("{root}{code}{yy}"))
    })()
    .ok_or_else(|| {
        IbkrError::Invalid(format!(
            "{} reads contract month {contract_month:?}",
            option.local_symbol
        ))
    })?;
    let own = Contract {
        symbol: option.symbol.clone(),
        trading_class: if row.contract.trading_class.is_empty() {
            option.trading_class.clone()
        } else {
            row.contract.trading_class.clone()
        },
        ..Contract::default()
    };
    Ok(format!(
        "{future} {right}{}{}",
        as_quoted(&row).strike.or(option.strike).unwrap_or_default(),
        class_token(&own)
    ))
}

/// IB's details of the one contract `conid` names.
///
/// # Errors
/// `NotFound` where IB lists no such contract, or the call's own error.
pub async fn details_by_conid(
    tws: &dyn Tws,
    conid: i32,
    security_type: SecurityType,
) -> Result<ContractDetails, IbkrError> {
    let ask = Contract {
        contract_id: conid,
        security_type: Some(security_type),
        currency: "USD".into(),
        ..Contract::default()
    };
    tws.contract_details(ask)
        .await?
        .into_iter()
        .find(|d| d.contract.contract_id == conid)
        .ok_or_else(|| IbkrError::NotFound(format!("ibkr lists no contract {conid}")))
}

/// An OCC (`AAPL261218C00330000`) or TradeStation (`AAPL 261218C330`) option
/// as OPT on SMART, its class the root.
///
/// # Errors
/// `Invalid` for a symbol in neither spelling.
pub fn option_contract(symbol: &str) -> Result<Contract, IbkrError> {
    let symbol = symbol.trim().to_uppercase();
    match Instrument::of_symbol(&symbol) {
        Some(option @ Instrument::Option { .. }) => instrument_contract(&option),
        _ => Err(IbkrError::Invalid(format!(
            "{symbol} is neither an OCC nor a TradeStation option"
        ))),
    }
}

/// A contract as IB asks it, off its fields: an option OPT on SMART, `symbol` the
/// [`ib_symbol`] of its root, `tradingClass` the root and
/// `lastTradeDateOrContractMonth` its expiry (`SPXW` → SPX, class SPXW); a dated
/// future FUT in its contract month on no exchange; anything else as
/// [`contract_of`] reads its id.
///
/// # Errors
/// As [`contract_of`] for the classes it reads.
pub fn instrument_contract(instrument: &Instrument) -> Result<Contract, IbkrError> {
    match instrument {
        Instrument::Option {
            root,
            expiry,
            strike,
            right,
        } => {
            let expiry = u8::try_from(expiry.month())
                .ok()
                .zip(u8::try_from(expiry.day()).ok())
                .and_then(|(month, day)| {
                    ExpirationDate::new(u16::try_from(expiry.year()).ok()?, month, day).ok()
                })
                .ok_or_else(|| IbkrError::Invalid(format!("{expiry} is no IB expiry")))?;
            let mut out = Contract::option(
                ib_symbol(root),
                expiry,
                strike.to_f64().unwrap_or_default(),
                ib_right(*right),
            );
            out.trading_class = root.clone();
            Ok(out)
        }
        Instrument::Future { root, year, month } => Ok(Contract::futures(root.as_str())
            .expires_in(
                ContractMonth::new(*year, *month)
                    .map_err(|e| IbkrError::Invalid(format!("{root} {year}-{month:02}: {e}")))?,
            )
            .on_exchange("")
            .build()),
        other => contract_of(&Subject::Instrument(other.clone()), EquitySession::Regular),
    }
}

/// The IB symbol an option root trades on: the root, except `SPXW`, IB's
/// weekly class on the SPX symbol.
#[must_use]
pub fn ib_symbol(root: &str) -> &str {
    if root == "SPXW" { "SPX" } else { root }
}

/// The index an index option's root lists on (index bars and quotes are not
/// served; the chain needs its conid alone).
fn index_underlying(root: &str) -> Option<&'static str> {
    match root {
        "SPX" | "SPXW" => Some("SPX"),
        "XSP" => Some("XSP"),
        _ => None,
    }
}

/// OCC's unpadded spelling: root, `YYMMDD`, `C`/`P`, strike × 1000 in eight
/// digits.
#[must_use]
pub fn occ_symbol(
    root: &str,
    expiry: jiff::civil::Date,
    strike: Decimal,
    right: OptionRight,
) -> String {
    let right = match right {
        OptionRight::Call => 'C',
        OptionRight::Put => 'P',
    };
    let milli = (strike * Decimal::from(1000)).round().to_u64().unwrap_or(0);
    format!("{root}{}{right}{milli:08}", expiry.strftime("%y%m%d"))
}

/// An OPT contract as OCC ([`occ_words`]); `None` off any other type and off
/// USD, where the same OCC names the US listing.
#[must_use]
pub fn occ_of(contract: &Contract) -> Option<String> {
    if contract.currency.as_str() != "USD" {
        return None;
    }
    occ_words(contract)
}

/// IB's own local symbol with its padding dropped, else built from the fields.
fn occ_words(contract: &Contract) -> Option<String> {
    if contract.security_type != Some(SecurityType::Option) {
        return None;
    }
    if is_occ(&contract.local_symbol) {
        return Some(
            contract
                .local_symbol
                .chars()
                .filter(|c| *c != ' ')
                .collect(),
        );
    }
    let expiry = expiry_of(contract)?;
    let root = if contract.trading_class.is_empty() {
        contract.symbol.as_str()
    } else {
        contract.trading_class.as_str()
    };
    Some(occ_symbol(
        root,
        expiry,
        Decimal::try_from(contract.strike.unwrap_or_default()).ok()?,
        right_of(contract.right?),
    ))
}

/// An OPT contract's `YYYYMMDD` expiry as a date.
#[must_use]
pub fn expiry_of(contract: &Contract) -> Option<jiff::civil::Date> {
    let d = expiry_text(contract.last_trade_date_or_contract_month.as_ref());
    let d = d.get(..8)?;
    jiff::civil::Date::new(
        d[..4].parse().ok()?,
        d[4..6].parse().ok()?,
        d[6..8].parse().ok()?,
    )
    .ok()
}

#[must_use]
pub fn right_of(right: IbRight) -> OptionRight {
    match right {
        IbRight::Call => OptionRight::Call,
        IbRight::Put => OptionRight::Put,
    }
}

#[must_use]
pub fn ib_right(right: OptionRight) -> IbRight {
    match right {
        OptionRight::Call => IbRight::Call,
        OptionRight::Put => IbRight::Put,
    }
}

/// The underlying a chain is asked on, and its type: a stock through its
/// listing; an index root through CBOE's index, for its conid alone.
///
/// # Errors
/// As [`listing`], or `NotFound` for an index IB does not list.
pub async fn underlying_of(
    tws: &dyn Tws,
    symbol: &str,
) -> Result<(Contract, SecurityType), IbkrError> {
    let root = symbol.trim().to_uppercase();
    let Some(index) = index_underlying(&root) else {
        let stock = Subject::Instrument(Instrument::Equity { symbol: root });
        return Ok((listing(tws, &stock).await?.contract, SecurityType::Stock));
    };
    let ask = Contract {
        symbol: index.into(),
        security_type: Some(SecurityType::Index),
        exchange: "CBOE".into(),
        currency: "USD".into(),
        ..Contract::default()
    };
    let conid = tws
        .contract_details(ask.clone())
        .await?
        .first()
        .map(|d| d.contract.contract_id)
        .ok_or_else(|| IbkrError::NotFound(format!("ibkr lists no {index} index on CBOE")))?;
    Ok((
        Contract {
            contract_id: conid,
            ..ask
        },
        SecurityType::Index,
    ))
}

/// `contract_details` once per symbol, held for the process: a conid does not
/// move.
pub struct Resolver {
    tws: Arc<dyn Tws>,
    held: Mutex<HashMap<String, ContractDetails>>,
}

impl Resolver {
    #[must_use]
    pub fn new(tws: Arc<dyn Tws>) -> Self {
        Self {
            tws,
            held: Mutex::default(),
        }
    }

    /// The one USD listing `symbol` names, conid filled in.
    ///
    /// # Errors
    /// `NotFound` for none, `Ambiguous` for several, or the call's own error.
    pub async fn resolve(&self, item: &Subject) -> Result<Contract, IbkrError> {
        let key = item.key();
        if let Some(held) = self.lock().get(&key) {
            return Ok(held.contract.clone());
        }
        let mut details = listing(self.tws.as_ref(), item).await?;
        details.contract = as_quoted(&details);
        let contract = details.contract.clone();
        self.lock().insert(key, details);
        Ok(contract)
    }

    /// [`Resolver::resolve`] on a contract's fields ([`instrument_contract`]), held under its id.
    ///
    /// # Errors
    /// As [`Resolver::resolve`].
    pub async fn contract(&self, instrument: &Instrument) -> Result<Contract, IbkrError> {
        let key = instrument.id();
        if let Some(held) = self.lock().get(&key) {
            return Ok(held.contract.clone());
        }
        let mut details = listed(self.tws.as_ref(), &key, instrument_contract(instrument)?).await?;
        details.contract = as_quoted(&details);
        let contract = details.contract.clone();
        self.lock().insert(key, details);
        Ok(contract)
    }

    /// A resolved contract's time zone and trading hours, as its details
    /// read; `None` when it was never resolved here or IB named no hours.
    #[must_use]
    pub fn hours(&self, conid: i32) -> Option<(String, Vec<String>)> {
        self.lock()
            .values()
            .find(|d| d.contract.contract_id == conid && !d.trading_hours.is_empty())
            .map(|d| (d.time_zone_id.clone(), d.trading_hours.clone()))
    }

    /// [`Resolver::resolve`] on the venue `session` trades on.
    ///
    /// # Errors
    /// As [`Resolver::resolve`].
    pub async fn resolve_in(
        &self,
        item: &Subject,
        session: EquitySession,
    ) -> Result<Contract, IbkrError> {
        let asked = contract_of(item, session)?;
        let mut contract = self.resolve(item).await?;
        // A derivative keeps its listing's exchange: IB wants one beside the conid.
        if item.class() == Some(InstrumentClass::Equity) {
            contract.exchange = asked.exchange;
        }
        Ok(contract)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, ContractDetails>> {
        self.held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The details of the one USD listing (a pair's: its quote currency's)
/// `item` names; an option's, of the asked class, a future option's without a
/// class token, of its root's.
///
/// # Errors
/// `NotFound` for none, `Ambiguous` for several, `Invalid` for a future
/// option without a token whose one listing is another class, or the call's
/// own error.
pub async fn listing(tws: &dyn Tws, item: &Subject) -> Result<ContractDetails, IbkrError> {
    let ask = contract_of(item, EquitySession::Regular)?;
    listed(tws, &item.key(), ask).await
}

/// [`listing`]'s contract as IB takes it in an ask ([`as_quoted`]).
///
/// # Errors
/// As [`listing`].
pub async fn listed_contract(tws: &dyn Tws, item: &Subject) -> Result<Contract, IbkrError> {
    Ok(as_quoted(&listing(tws, item).await?))
}

/// [`listing`] of `ask`, `key` the spelling its refusals name.
async fn listed(tws: &dyn Tws, key: &str, ask: Contract) -> Result<ContractDetails, IbkrError> {
    let key = key.to_string();
    let future = matches!(
        ask.security_type,
        Some(SecurityType::Future | SecurityType::ContinuousFuture)
    );
    let fop = ask.security_type == Some(SecurityType::FuturesOption);
    let root = ask.symbol.as_str().to_string();
    let class = ask.trading_class.clone();
    // A pair lists in its quote currency (the ask's), all else in USD.
    let currency = if ask.security_type == Some(SecurityType::ForexPair) {
        ask.currency.as_str().to_string()
    } else {
        "USD".to_string()
    };
    let details = tws.contract_details(ask).await?;
    let mut usd: Vec<_> = details
        .into_iter()
        .filter(|d| d.contract.currency.as_str() == currency)
        .filter(|d| class.is_empty() || d.contract.trading_class == class)
        .collect();
    // IB lists one contract on each venue that takes it (NQZ26 on CME and on
    // QBALGO, its algo venue, paper 2026-09-30): one conid, one contract.
    usd.sort_by_key(|d| d.contract.exchange == "QBALGO");
    let mut seen = std::collections::HashSet::new();
    usd.retain(|d| seen.insert(d.contract.contract_id));
    // IB's own symbol names the standard class, as [`class_token`] reads it
    // (`EUR` where Taji's root is `6E`); the asked root where IB names none.
    let ib_root = |c: &Contract| {
        if c.symbol.as_str().is_empty() {
            root.clone()
        } else {
            c.symbol.as_str().to_string()
        }
    };
    // A future's month lists its standard class beside the weeklies: the one
    // named as the root is it.
    if fop && usd.len() > 1 {
        let standard: Vec<_> = usd
            .iter()
            .filter(|d| d.contract.trading_class == ib_root(&d.contract))
            .cloned()
            .collect();
        if standard.len() == 1 {
            usd = standard;
        }
    }
    match usd.len() {
        0 => Err(IbkrError::NotFound(format!("ibkr lists no {key} in USD"))),
        1 => {
            let found = usd.remove(0);
            // A held row spells a class off the root's with its token and the
            // root's own without, so an order must too, or the two key apart.
            let other = &found.contract.trading_class;
            let standard = ib_root(&found.contract);
            if fop && class.is_empty() && !other.is_empty() && *other != standard {
                return Err(IbkrError::Invalid(format!(
                    "{key} is IB's class {other}, not {standard}: spell it {key} {other}"
                )));
            }
            if fop && !class.is_empty() && class == standard {
                let bare = key.rsplit_once(' ').map_or(key.as_str(), |(bare, _)| bare);
                return Err(IbkrError::Invalid(format!(
                    "{class} is {standard}'s own class: spell it {bare}"
                )));
            }
            Ok(found)
        }
        _ => Err(IbkrError::Ambiguous {
            symbol: key,
            names: usd
                .iter()
                .map(|d| {
                    let c = &d.contract;
                    if fop {
                        format!(
                            "{} ({}, {})",
                            c.trading_class,
                            c.exchange,
                            expiry_text(c.last_trade_date_or_contract_month.as_ref())
                        )
                    } else if future {
                        format!(
                            "{} ({}, {})",
                            c.exchange,
                            multiplier_text(c),
                            c.trading_class
                        )
                    } else {
                        format!("{} ({})", d.long_name, c.primary_exchange.as_str())
                    }
                })
                .collect(),
        }),
    }
}

#[cfg(test)]
mod tests {

    fn it(text: &str) -> taji_plugin::vendor::brokerage::Subject {
        text.parse().expect("an item")
    }
    use ibapi::contracts::{ContractDetails, OptionRight as IbRight, SecurityType};

    use super::*;
    use crate::fake::FakeTws;
    use crate::quarterly::quarterly;

    #[test]
    fn a_contract_asks_off_its_fields() {
        let weekly =
            instrument_contract(&Instrument::of_symbol("SPXW261120P05650000").unwrap()).unwrap();
        assert_eq!(weekly.symbol.as_str(), "SPX");
        assert_eq!(weekly.trading_class, "SPXW");
        assert_eq!(
            crate::contract::expiry_text(weekly.last_trade_date_or_contract_month.as_ref()),
            "20261120"
        );
        assert_eq!(weekly.strike, Some(5650.0));
        let q = quarterly(0);
        let future = instrument_contract(&Instrument::of_symbol(&q.local("ES")).unwrap()).unwrap();
        assert_eq!(future.security_type, Some(SecurityType::Future));
        assert_eq!(
            crate::contract::expiry_text(future.last_trade_date_or_contract_month.as_ref()),
            q.ym()
        );
    }

    #[test]
    fn an_equity_maps_to_stk_on_its_sessions_venue() {
        let aapl = contract_of(&it("equity:aapl"), EquitySession::Regular).unwrap();
        assert_eq!(aapl.symbol.as_str(), "AAPL");
        assert_eq!(aapl.security_type, Some(SecurityType::Stock));
        assert_eq!(aapl.exchange.as_str(), "SMART");
        assert_eq!(aapl.currency.as_str(), "USD");
        let extended = contract_of(&it("equity:AAPL"), EquitySession::Extended).unwrap();
        assert_eq!(extended.exchange.as_str(), "SMART");
        let h24 = contract_of(&it("equity:AAPL"), EquitySession::H24).unwrap();
        assert_eq!(h24.exchange.as_str(), "OVERNIGHT");
    }

    /// `BTC/USD` is CRYPTO on PAXOS in any session, `$SPX` IND on CBOE;
    /// each spells back; a pair off USD is refused.
    #[test]
    fn a_crypto_pair_and_an_index_map_and_spell_back() {
        for session in [EquitySession::Regular, EquitySession::H24] {
            let btc = contract_of(&it("crypto:btc/usd"), session).unwrap();
            assert_eq!(
                (
                    btc.symbol.as_str(),
                    btc.security_type.clone(),
                    btc.exchange.as_str(),
                    btc.currency.as_str()
                ),
                ("BTC", Some(SecurityType::Crypto), "PAXOS", "USD")
            );
            assert_eq!(taji_symbol(&btc), "BTC/USD");
        }
        for spelled in ["$SPX.X", "$SPX"] {
            let spx = contract_of(
                &crate::contract::untyped(spelled).unwrap(),
                EquitySession::Regular,
            )
            .unwrap();
            assert_eq!(
                (
                    spx.symbol.as_str(),
                    spx.security_type.clone(),
                    spx.exchange.as_str(),
                    spx.currency.as_str()
                ),
                ("SPX", Some(SecurityType::Index), "CBOE", "USD"),
                "{spelled}"
            );
            assert_eq!(taji_symbol(&spx), "$SPX");
        }
        let aapl = contract_of(&it("equity:AAPL"), EquitySession::Regular).unwrap();
        assert_eq!(taji_symbol(&aapl), "AAPL");
        assert!(matches!(
            contract_of(&it("crypto:BTC/EUR"), EquitySession::Regular),
            Err(IbkrError::Unsupported(_))
        ));
    }

    /// `EUR/USD` is CASH on IDEALPRO in any session (base symbol, quote
    /// currency) and spells back; the lookup lists the pair in its quote
    /// currency, not USD.
    #[tokio::test]
    async fn a_currency_pair_maps_to_cash_and_lists_in_its_quote() {
        for (pair, base, quote) in [("EUR/USD", "EUR", "USD"), ("usd/jpy", "USD", "JPY")] {
            for session in [EquitySession::Regular, EquitySession::H24] {
                let c = contract_of(&crate::contract::untyped(pair).unwrap(), session).unwrap();
                assert_eq!(
                    (
                        c.symbol.as_str(),
                        c.security_type.clone(),
                        c.exchange.as_str(),
                        c.currency.as_str()
                    ),
                    (base, Some(SecurityType::ForexPair), "IDEALPRO", quote),
                    "{pair}"
                );
                assert_eq!(taji_symbol(&c), format!("{base}/{quote}"));
            }
        }
        let fake = FakeTws::default();
        let mut jpy = Contract::forex("USD", "JPY").build();
        jpy.contract_id = 7;
        fake.details(vec![ContractDetails {
            contract: jpy,
            ..ContractDetails::default()
        }]);
        let found = super::listing(&fake, &it("forex:USD/JPY")).await.unwrap();
        assert_eq!(found.contract.contract_id, 7);
        fake.details(vec![]);
        assert!(matches!(
            super::listing(&fake, &it("forex:USD/JPY")).await,
            Err(IbkrError::NotFound(_))
        ));
    }

    /// A dated future in either year spelling is FUT for its month, a front
    /// continuous one CONTFUT, each on no exchange; a later continuous one is
    /// refused.
    #[test]
    fn a_future_maps_to_its_month_or_the_front() {
        let q = quarterly(0);
        for dated in [q.id("MNQ"), q.local("MNQ").to_lowercase()] {
            let c = contract_of(
                &crate::contract::untyped(&dated).unwrap(),
                EquitySession::Regular,
            )
            .unwrap();
            assert_eq!(c.security_type, Some(SecurityType::Future), "{dated}");
            assert_eq!(c.symbol.as_str(), "MNQ");
            assert_eq!(
                crate::contract::expiry_text(c.last_trade_date_or_contract_month.as_ref()),
                q.ym()
            );
            assert_eq!(c.exchange.as_str(), "");
            assert_eq!(c.currency.as_str(), "USD");
        }
        for front in ["@ES", "ES1!"] {
            let c = contract_of(
                &crate::contract::untyped(front).unwrap(),
                EquitySession::H24,
            )
            .unwrap();
            assert_eq!(
                c.security_type,
                Some(SecurityType::ContinuousFuture),
                "{front}"
            );
            assert_eq!((c.symbol.as_str(), c.exchange.as_str()), ("ES", ""));
        }
        assert!(matches!(
            contract_of(&it("continuous:ES2!"), EquitySession::Regular),
            Err(IbkrError::Unsupported(_))
        ));
    }

    /// Taji's spelling of what IB answered: the canonical two-digit year off
    /// the local symbol, else off the date; `@<root>` for the front.
    #[test]
    fn a_contract_spells_back_canonically() {
        let q = quarterly(0);
        let (id, local) = (q.id("MNQ"), q.local("MNQ"));
        let spelled = |symbol: &str, local: &str| {
            let mut c = contract_of(
                &crate::contract::untyped(symbol).unwrap(),
                EquitySession::Regular,
            )
            .unwrap();
            c.local_symbol = local.into();
            spell(&c)
        };
        assert_eq!(spelled(&id, &local), id);
        assert_eq!(spelled(&local, &local), id);
        assert_eq!(spelled(&id, ""), id, "off the date");
        assert_eq!(spelled("@ES", &q.local("ES")), "@ES");
        assert_eq!(spelled("ES1!", ""), "@ES");
        assert_eq!(spelled("aapl", "AAPL"), "AAPL");
        assert_eq!(
            spelled("AAPL261218C00330000", "AAPL  261218C00330000"),
            "AAPL  261218C00330000"
        );
        // CL's last trade date is the month before its contract month.
        let mut cl = contract_of(
            &crate::contract::untyped(&q.id("CL")).unwrap(),
            EquitySession::Regular,
        )
        .unwrap();
        cl.last_trade_date_or_contract_month = crate::contract::expiry_field(&q.prior().ymd(19));
        assert_eq!(spell(&cl), q.prior().id("CL"));
        cl.local_symbol = q.local("CL");
        assert_eq!(spell(&cl), q.id("CL"));
    }

    /// Several USD listings of one future are named by exchange, multiplier
    /// and class; the resolved one keeps its listing's exchange.
    #[tokio::test]
    async fn a_future_resolves_on_its_listings_exchange() {
        let row = |exchange: &str, class: &str, conid: i32| {
            let mut contract = contract_of(&it("future:MNQZ26"), EquitySession::Regular).unwrap();
            contract.exchange = exchange.into();
            contract.multiplier = Some(2.0);
            contract.trading_class = class.into();
            contract.contract_id = conid;
            ContractDetails {
                contract,
                ..ContractDetails::default()
            }
        };
        let fake = Arc::new(FakeTws::default());
        fake.details(vec![row("CME", "MNQ", 1)]);
        let resolved = Resolver::new(fake.clone())
            .resolve_in(&it("future:MNQZ26"), EquitySession::Extended)
            .await
            .unwrap();
        assert_eq!(
            (resolved.contract_id, resolved.exchange.as_str()),
            (1, "CME")
        );
        assert_eq!(fake.details_asked.lock().unwrap()[0].exchange.as_str(), "");
        fake.details(vec![row("CME", "MNQ", 1), row("QBALGO", "MNQ", 2)]);
        let err = super::listing(fake.as_ref(), &it("future:MNQZ26"))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, IbkrError::Ambiguous { names, .. } if names[0] == "CME (2, MNQ)"),
            "{err}"
        );
    }

    /// IB lists one contract on each venue that takes it (NQZ26's conid on CME
    /// and on its algo venue QBALGO, paper 2026-09-30): one conid is one
    /// contract, read on the non-QBALGO row.
    #[tokio::test]
    async fn one_conid_on_two_exchanges_is_one_contract() {
        let row = |exchange: &str| {
            let mut contract = contract_of(&it("future:NQZ26"), EquitySession::Regular).unwrap();
            contract.exchange = exchange.into();
            contract.multiplier = Some(20.0);
            contract.trading_class = "NQ".into();
            contract.contract_id = 563_947_726;
            ContractDetails {
                contract,
                ..ContractDetails::default()
            }
        };
        let fake = FakeTws::default();
        fake.details(vec![row("QBALGO"), row("CME")]);
        let found = super::listing(&fake, &it("future:NQZ26")).await.unwrap();
        assert_eq!(
            (found.contract.contract_id, found.contract.exchange.as_str()),
            (563_947_726, "CME")
        );
    }

    /// `NQZ26 C30750` is FOP on the future's month, and spells back from IB's
    /// local symbol or, off another class's, from the date.
    #[test]
    fn a_future_option_maps_to_fop_and_spells_back() {
        let q = quarterly(0);
        let c = contract_of(
            &crate::contract::untyped(&format!("{} c30750", q.id("NQ")).to_lowercase()).unwrap(),
            EquitySession::H24,
        )
        .unwrap();
        assert_eq!(c.security_type, Some(SecurityType::FuturesOption));
        assert_eq!(
            (
                c.symbol.as_str(),
                crate::contract::expiry_text(c.last_trade_date_or_contract_month.as_ref()).as_str(),
                c.strike,
                c.right,
                c.exchange.as_str(),
                c.currency.as_str()
            ),
            (
                "NQ",
                q.ym().as_str(),
                Some(30750.0),
                Some(IbRight::Call),
                "",
                "USD"
            )
        );
        let spelled = |local: &str, date: &str| {
            let mut c = c.clone();
            c.local_symbol = local.into();
            c.last_trade_date_or_contract_month = crate::contract::expiry_field(date);
            spell(&c)
        };
        let spelling = format!("{} C30750", q.id("NQ"));
        assert_eq!(
            spelled(&format!("{} C30750", q.local("NQ")), &q.expiry8()),
            spelling
        );
        assert_eq!(spelled("", &q.expiry8()), spelling);
        assert_eq!(
            spelled(&format!("{} C30750", q.local("Q1A")), &q.ymd(7)),
            spelling
        );
        let put = contract_of(&it("future_option:ESH27 P6000.5"), EquitySession::Regular).unwrap();
        assert_eq!(put.right, Some(IbRight::Put));
        assert_eq!(spell(&put), "ESH27 P6000.5");
    }

    /// A future option spells the future month its row names, never its own
    /// expiry: CL's LO Dec26 expires in November on CLZ26, NQ's weekly Q1A in
    /// October trades on NQZ26.
    #[tokio::test]
    async fn a_future_option_spells_the_future_its_details_name() {
        let q = quarterly(0);
        let option =
            |conid: i32, root: &str, class: &str, local: &str, expiry: &str, strike: f64| {
                let contract = Contract {
                    contract_id: conid,
                    symbol: root.into(),
                    security_type: Some(SecurityType::FuturesOption),
                    trading_class: class.into(),
                    local_symbol: local.into(),
                    last_trade_date_or_contract_month: crate::contract::expiry_field(expiry),
                    strike: Some(strike),
                    right: Some(IbRight::Call),
                    ..Contract::default()
                };
                ContractDetails {
                    contract,
                    // IB's row names the future's month (paper, 2026-10-01).
                    contract_month: expiry_field(&q.ym()),
                    ..ContractDetails::default()
                }
            };
        let rows = [
            option(
                11,
                "CL",
                "LO",
                &format!("{} C80", q.local("LO")),
                &q.prior().ymd(17),
                80.0,
            ),
            option(
                12,
                "NQ",
                "Q1A",
                &format!("{} C30500", q.prior().prior().local("Q1A")),
                &q.prior().prior().ymd(16),
                30500.0,
            ),
            option(
                13,
                "NQ",
                "NQ",
                &format!("{} C30750", q.local("NQ")),
                &q.expiry8(),
                30750.0,
            ),
        ];
        let fake = FakeTws::default();
        *fake.by_conid.lock().unwrap() = rows.to_vec();
        let mut spelled = Vec::new();
        for row in &rows {
            spelled.push(future_option_spelling(&fake, &row.contract).await.unwrap());
        }
        // A class off the root's own is the third token.
        assert_eq!(
            spelled,
            [
                format!("{} C80 LO", q.id("CL")),
                format!("{} C30500 Q1A", q.id("NQ")),
                format!("{} C30750", q.id("NQ"))
            ]
        );
        // Without IB, LO's own month code still names CL's future.
        assert_eq!(spell(&rows[0].contract), format!("{} C80 LO", q.id("CL")));
    }

    /// A held corn option is the contract its chain lists, whichever unit IB
    /// states a position's strike in, and is asked at that strike: IB draws 200 on
    /// its details' own 4.5.
    #[tokio::test]
    async fn a_corn_option_is_held_and_asked_at_its_chains_strike() {
        let row = crate::source::fake::corn_call();
        let fake = Arc::new(FakeTws::default());
        *fake.by_conid.lock().unwrap() = vec![row.clone()];
        for strike in [4.5, 450.0] {
            let held = Contract {
                strike: Some(strike),
                ..row.contract.clone()
            };
            assert_eq!(
                future_option_spelling(fake.as_ref(), &held).await.unwrap(),
                "ZCH27 C450 OZC",
                "{strike}"
            );
        }
        let item = it("future_option:ZCH27 C450 OZC");
        let asked = contract_of(&item, EquitySession::Regular).unwrap();
        *fake.option_details.lock().unwrap() = vec![(crate::fake::option_key(&asked), vec![row])];
        let resolver = Resolver::new(fake.clone());
        let Subject::Instrument(instrument) = &item else {
            panic!("{item}")
        };
        for contract in [
            listed_contract(fake.as_ref(), &item).await.unwrap(),
            resolver.resolve(&item).await.unwrap(),
            Resolver::new(fake.clone())
                .contract(instrument)
                .await
                .unwrap(),
        ] {
            assert_eq!(
                (contract.contract_id, contract.strike, contract.multiplier),
                (100_007, Some(450.0), Some(5000.0)),
                "IB's own multiplier goes back to it"
            );
        }
    }

    /// `NQZ26 C30500 Q1A` asks FOP in the Q1A class alone, and a Q1A row
    /// spells back with it; the standard class spells two tokens.
    #[tokio::test]
    async fn a_weekly_class_is_the_third_token_both_ways() {
        let q = quarterly(0);
        let nq = q.id("NQ");
        let c = contract_of(
            &crate::contract::untyped(&format!("{nq} c30500 q1a").to_lowercase()).unwrap(),
            EquitySession::Regular,
        )
        .unwrap();
        assert_eq!(
            (
                c.symbol.as_str(),
                crate::contract::expiry_text(c.last_trade_date_or_contract_month.as_ref()).as_str(),
                c.strike,
                c.right,
                c.trading_class.as_str()
            ),
            (
                "NQ",
                q.ym().as_str(),
                Some(30500.0),
                Some(IbRight::Call),
                "Q1A"
            )
        );
        let mut held = c.clone();
        held.local_symbol = format!("{} C30500", q.local("Q1A"));
        assert_eq!(spell(&held), format!("{nq} C30500 Q1A"));
        held.trading_class = "NQ".into();
        assert_eq!(spell(&held), format!("{nq} C30500"));
        let row = |class: &str, conid: i32| {
            let mut contract = contract_of(
                &crate::contract::untyped(&format!("{nq} C30500")).unwrap(),
                EquitySession::Regular,
            )
            .unwrap();
            contract.trading_class = class.into();
            contract.exchange = "CME".into();
            contract.contract_id = conid;
            ContractDetails {
                contract,
                ..ContractDetails::default()
            }
        };
        let fake = FakeTws::default();
        fake.details(vec![row("Q1A", 1), row("NQ", 2), row("QN4", 3)]);
        let found = super::listing(
            &fake,
            &crate::contract::untyped(&format!("{nq} C30500 Q1A")).unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(found.contract.contract_id, 1);
        assert_eq!(fake.details_asked.lock().unwrap()[0].trading_class, "Q1A");
        fake.details(vec![row("NQ", 2)]);
        assert!(matches!(
            super::listing(
                &fake,
                &crate::contract::untyped(&format!("{nq} C30500 Q1A")).unwrap()
            )
            .await,
            Err(IbkrError::NotFound(_))
        ));
    }

    /// A month lists the standard class beside the weeklies: the class named
    /// as the root is picked, one other class alone is refused naming its
    /// three-token spelling (and taken under it), and several are named by
    /// class.
    #[tokio::test]
    async fn a_future_option_resolves_to_its_standard_class() {
        let row = |class: &str, conid: i32| {
            let mut contract =
                contract_of(&it("future_option:NQZ26 C30750"), EquitySession::Regular).unwrap();
            contract.trading_class = class.into();
            contract.exchange = "CME".into();
            contract.contract_id = conid;
            ContractDetails {
                contract,
                ..ContractDetails::default()
            }
        };
        let fake = FakeTws::default();
        fake.details(vec![row("Q1A", 1), row("NQ", 2), row("QN4", 3)]);
        let found = super::listing(&fake, &it("future_option:NQZ26 C30750"))
            .await
            .unwrap();
        assert_eq!(found.contract.contract_id, 2);
        assert_eq!(
            fake.details_asked.lock().unwrap()[0].security_type,
            Some(SecurityType::FuturesOption)
        );
        fake.details(vec![row("LO", 4)]);
        let err = super::listing(&fake, &it("future_option:CLZ26 C70"))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("spell it CLZ26 C70 LO"), "{err}");
        let found = super::listing(&fake, &it("future_option:CLZ26 C70 LO"))
            .await
            .unwrap();
        assert_eq!(found.contract.contract_id, 4);
        fake.details(vec![row("LO", 4), row("LO1", 5)]);
        let err = super::listing(&fake, &it("future_option:CLZ26 C70"))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, IbkrError::Ambiguous { names, .. } if names[0].starts_with("LO (CME")),
            "{err}"
        );
        // The root's own class as a token is refused: the held row reads without it.
        fake.details(vec![row("NQ", 2)]);
        let err = super::listing(&fake, &it("future_option:NQZ26 C30750 NQ"))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("spell it NQZ26 C30750"), "{err}");
        // The standard class is IB's own symbol's, as `class_token` reads it,
        // not the asked root: `XNQ` on a contract IB names `XNQ` needs no token.
        let ib_named = |class: &str, conid: i32| {
            let mut d = row(class, conid);
            d.contract.symbol = "XNQ".into();
            d
        };
        fake.details(vec![ib_named("XNQ", 6), ib_named("Q1A", 7)]);
        let found = super::listing(&fake, &it("future_option:NQZ26 C30750"))
            .await
            .unwrap();
        assert_eq!(found.contract.contract_id, 6);
        assert_eq!(class_token(&found.contract), "");
        fake.details(vec![ib_named("XNQ", 6)]);
        assert_eq!(
            super::listing(&fake, &it("future_option:NQZ26 C30750"))
                .await
                .unwrap()
                .contract
                .contract_id,
            6
        );
    }

    /// Both spellings name one OPT contract; `SPXW` is IB's weekly class on
    /// the SPX symbol; an option trades no `24h` session.
    #[test]
    fn both_option_spellings_map_to_one_opt_contract() {
        for spelled in [
            "AAPL261218C00330000",
            "AAPL 261218C330",
            "aapl  261218c00330000",
        ] {
            let c = contract_of(
                &crate::contract::untyped(spelled).unwrap(),
                EquitySession::Regular,
            )
            .unwrap();
            assert_eq!(c.security_type, Some(SecurityType::Option), "{spelled}");
            assert_eq!(c.symbol.as_str(), "AAPL");
            assert_eq!(c.trading_class, "AAPL");
            assert_eq!(
                crate::contract::expiry_text(c.last_trade_date_or_contract_month.as_ref()),
                "20261218"
            );
            assert_eq!(c.strike, Some(330.0));
            assert_eq!(c.right, Some(IbRight::Call));
            assert_eq!(c.exchange.as_str(), "SMART");
            assert_eq!(c.currency.as_str(), "USD");
        }
        let weekly =
            contract_of(&it("option:SPXW 261218P5000.5"), EquitySession::Extended).unwrap();
        assert_eq!(weekly.symbol.as_str(), "SPX");
        assert_eq!(weekly.trading_class, "SPXW");
        assert_eq!(weekly.strike, Some(5000.5));
        assert_eq!(weekly.right, Some(IbRight::Put));
        assert_eq!(
            contract_of(&it("option:SPXW  261218P05000500"), EquitySession::Regular)
                .unwrap()
                .strike,
            Some(5000.5)
        );
        assert!(matches!(
            contract_of(&it("option:AAPL261218C00330000"), EquitySession::H24),
            Err(IbkrError::Unsupported(_))
        ));
    }

    /// A held contract reads as OCC: IB's own local symbol with its padding
    /// dropped, else built from the fields; nothing off a stock.
    #[test]
    fn a_held_option_reads_as_occ() {
        let mut held = contract_of(&it("option:SPXW 261218P5000"), EquitySession::Regular).unwrap();
        assert_eq!(occ_of(&held).as_deref(), Some("SPXW261218P05000000"));
        held.local_symbol = "SPXW  261218P05000000".into();
        held.trading_class = String::new();
        assert_eq!(occ_of(&held).as_deref(), Some("SPXW261218P05000000"));
        let stock = contract_of(&it("equity:AAPL"), EquitySession::Regular).unwrap();
        assert_eq!(occ_of(&stock), None);
        let expiry = jiff::civil::date(2026, 12, 18);
        assert_eq!(
            occ_symbol("AAPL", expiry, Decimal::new(3305, 1), OptionRight::Call),
            "AAPL261218C00330500"
        );
    }

    /// Several rows for one spelling (`AAPL` beside the adjusted `AAPL7`):
    /// the asked class picks one.
    #[tokio::test]
    async fn the_asked_class_picks_one_option_row() {
        let row = |class: &str, conid: i32| {
            let mut contract =
                contract_of(&it("option:AAPL261218C00330000"), EquitySession::Regular).unwrap();
            contract.trading_class = class.into();
            contract.contract_id = conid;
            ContractDetails {
                contract,
                ..ContractDetails::default()
            }
        };
        let fake = FakeTws::default();
        fake.details(vec![row("AAPL7", 1), row("AAPL", 2)]);
        let found = super::listing(&fake, &it("option:AAPL261218C00330000"))
            .await
            .unwrap();
        assert_eq!(found.contract.contract_id, 2);
        fake.details(vec![row("AAPL", 1), row("AAPL", 2)]);
        assert!(matches!(
            super::listing(&fake, &it("option:AAPL 261218C330")).await,
            Err(IbkrError::Ambiguous { .. })
        ));
    }

    /// A stock underlying through its listing; an index root through CBOE's
    /// index for its conid alone.
    #[tokio::test]
    async fn an_underlying_is_its_stock_or_its_index() {
        let fake = FakeTws::default();
        fake.details(vec![listing(9, "NASDAQ", "USD")]);
        let (stock, kind) = underlying_of(&fake, "SHOP").await.unwrap();
        assert_eq!((stock.contract_id, kind), (9, SecurityType::Stock));
        let mut spx = ContractDetails::default();
        spx.contract.contract_id = 100_002;
        fake.details(vec![spx]);
        let (index, kind) = underlying_of(&fake, "SPXW").await.unwrap();
        assert_eq!(kind, SecurityType::Index);
        assert_eq!(
            (
                index.symbol.as_str(),
                index.exchange.as_str(),
                index.contract_id
            ),
            ("SPX", "CBOE", 100_002)
        );
        let asked = fake.details_asked.lock().unwrap().clone();
        assert_eq!(
            asked.last().unwrap().security_type,
            Some(SecurityType::Index)
        );
    }

    fn listing(conid: i32, exchange: &str, currency: &str) -> ContractDetails {
        let mut contract = Contract::stock("SHOP")
            .primary(exchange)
            .in_currency(currency)
            .build();
        contract.contract_id = conid;
        ContractDetails {
            contract,
            long_name: "SHOPIFY INC".into(),
            ..ContractDetails::default()
        }
    }

    #[tokio::test]
    async fn one_usd_listing_resolves_once_and_several_are_ambiguous() {
        let fake = Arc::new(FakeTws::default());
        fake.details(vec![listing(1, "NYSE", "USD"), listing(2, "TSE", "CAD")]);
        let resolver = Resolver::new(fake.clone());
        assert_eq!(
            resolver
                .resolve(&it("equity:shop"))
                .await
                .unwrap()
                .contract_id,
            1
        );
        fake.details(vec![]);
        assert_eq!(
            resolver
                .resolve(&it("equity:SHOP"))
                .await
                .unwrap()
                .contract_id,
            1,
            "held"
        );

        fake.details(vec![listing(1, "NYSE", "USD"), listing(3, "NASDAQ", "USD")]);
        let err = Resolver::new(fake)
            .resolve(&it("equity:SHOP"))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, IbkrError::Ambiguous { names, .. } if names.len() == 2),
            "{err}"
        );
    }
}
