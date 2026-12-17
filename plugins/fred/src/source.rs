//! FRED's reads: the releases dated in a span, and a series' observations at
//! ALFRED vintages, each one gated call off the linked key's `Login`. The
//! kernel's `economic` join asks both through [`Source::read`], in the words
//! and rows of [`taji_plugin::vendor::releases`], and computes every value;
//! nothing here does.

use std::sync::{Arc, Mutex, PoisonError};

use chrono::NaiveDate;
use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::DataProduct;
use taji_plugin::vendor::brokerage::data_request::{CostClass, ProviderCap};
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::brokerage::queue::Spend;
use taji_plugin::vendor::brokerage::traits::HistoricalData;
use taji_plugin::vendor::releases::Transform::{Chg, Lin, Pc1, Pch};
use taji_plugin::vendor::releases::{
    RELEASE_DATES, Role, SERIES, START, VINTAGES, Values, dated, observed,
};
use taji_plugin::vendor::{
    CHECK_TIMEOUT, Facts, KeyVerdict, Plan, SOCKETS, Seated, Source, Span, Unit, VendorError,
};

use crate::{Client, FredError};

/// FRED's bars row.
static CAP: ProviderCap = ProviderCap {
    // Economic series alone, no bars (`taji_fred`).
    classes: &[],
    intervals: &[],
    first: &[],
    narrowed: &[],
    depth: &[],
    adjustments: &[],
    volumeless: &[],
    cost: CostClass::Free,
    // FRED documents 120 a minute per key, the client's budget.
    rate_per_min: 120,
    native: &[],
    clip_s: &[],
    basisless: false,
    forms_day: false,
};

/// Its release ids of the kernel's headline releases, and the series and
/// transform each headline event's figure is.
const VALUES: Role = Role::Values(Values {
    releases: &[
        ("nfp", 50),
        ("cpi", 10),
        ("ppi", 46),
        ("jolts", 192),
        ("eci", 11),
        ("import_prices", 188),
        ("claims", 180),
        ("gdp", 53),
        ("pce", 54),
        ("trade", 51),
        ("retail", 9),
        ("housing_starts", 27),
        ("new_home_sales", 97),
        ("durable_goods", 95),
        ("factory_orders", 95),
        ("construction", 229),
        ("industrial_production", 13),
        ("fomc", 101),
    ],
    events: &[
        ("nfp.payrolls", "PAYEMS", Chg),
        ("nfp.unemployment", "UNRATE", Lin),
        ("nfp.earnings", "CES0500000003", Pch),
        ("cpi.mom", "CPIAUCSL", Pch),
        ("cpi.yoy", "CPIAUCNS", Pc1),
        ("cpi.core_mom", "CPILFESL", Pch),
        ("cpi.core_yoy", "CPILFENS", Pc1),
        ("ppi.mom", "PPIFIS", Pch),
        ("jolts.openings", "JTSJOL", Lin),
        ("eci.qoq", "ECIALLCIV", Pch),
        ("import_prices.mom", "IR", Pch),
        ("claims.initial", "ICSA", Lin),
        ("claims.continuing", "CCSA", Lin),
        ("gdp.qoq", "A191RL1Q225SBEA", Lin),
        ("pce.price_mom", "PCEPI", Pch),
        ("pce.core_mom", "PCEPILFE", Pch),
        ("pce.core_yoy", "PCEPILFE", Pc1),
        ("pce.spending_mom", "PCE", Pch),
        ("pce.income_mom", "PI", Pch),
        ("trade.balance", "BOPGSTB", Lin),
        ("retail.mom", "RSAFS", Pch),
        ("retail.ex_auto_mom", "RSFSXMV", Pch),
        ("housing_starts.starts", "HOUST", Lin),
        ("housing_starts.permits", "PERMIT", Lin),
        ("new_home_sales.sales", "HSN1F", Lin),
        ("durable_goods.mom", "DGORDER", Pch),
        ("factory_orders.mom", "AMTMNO", Pch),
        ("construction.mom", "TTLCONS", Pch),
        ("industrial_production.mom", "INDPRO", Pch),
        ("industrial_production.capacity", "TCU", Lin),
        ("fomc.rate", "DFEDTARU", Lin),
    ],
    today: |now| {
        jiff::Timestamp::from_second(now)
            .ok()
            .and_then(|ts| ts.in_tz("America/Chicago").ok())
            .and_then(|z| {
                let d = z.date();
                NaiveDate::from_ymd_opt(
                    i32::from(d.year()),
                    u32::from(d.month().unsigned_abs()),
                    u32::from(d.day().unsigned_abs()),
                )
            })
            .unwrap_or(NaiveDate::MIN)
    },
});

/// What FRED declares: `economic`'s values and dates, read with no class.
pub static FACTS: Facts = Facts {
    id: crate::ID,
    seat: taji_plugin::vendor::Seat::Key { anew: false },
    unclassed: &[(DataProduct::Economic, Span::History)],
    permits: SOCKETS,
    // Its terms bar storing or caching any of its content.
    stores_none: true,
    bars_cap: Some(&CAP),
    releases: Some(VALUES),
    offer: Some(&crate::offer::OFFER),
    ..Facts::NONE
};

/// FRED as a [`Source`]: the client over the linked key's login, seated by
/// the hub, which every read goes through.
#[derive(Default)]
pub struct Fred {
    seated: Mutex<Option<Arc<Client>>>,
    /// The client a test seats in place of one over the linked key's login.
    held: Option<Arc<Client>>,
    /// The fake vendor a test's FRED dials; `None` is the vendor.
    at: Option<String>,
}

impl Fred {
    /// A FRED whose seat is `client`. Tests only.
    #[must_use]
    pub fn over(client: Client) -> Self {
        Self {
            held: Some(Arc::new(client)),
            ..Self::default()
        }
    }

    /// A FRED dialing the fake vendor at `base`. Tests only.
    #[must_use]
    pub fn at(base: &str) -> Self {
        Self {
            at: Some(base.to_string()),
            ..Self::default()
        }
    }

    /// The API's base: a test's fake vendor, else the vendor's.
    fn base(&self) -> &str {
        self.at.as_deref().unwrap_or(crate::BASE_URL)
    }

    /// A client over the linked key's login, kept warm while it lives.
    fn build(&self, cx: &Cx) -> Option<Arc<Client>> {
        if let Some(held) = &self.held {
            return Some(held.clone());
        }
        let client = Arc::new(Client::new(cx.login(None)?, self.base()));
        cx.keep_warm(&client, crate::WARM_EVERY, |c| async move {
            c.warm().await;
        });
        Some(client)
    }

    /// The seated client. A read builds none: only [`Source::seat`] does.
    ///
    /// # Errors
    /// `NoStoredCredentials` while none is seated.
    pub fn client(&self) -> Result<Arc<Client>, VendorError> {
        (self.seated.lock().unwrap_or_else(PoisonError::into_inner))
            .clone()
            .ok_or(VendorError::NoStoredCredentials)
    }
}

#[taji_plugin::async_trait]
impl Source for Fred {
    fn facts(&self) -> &'static Facts {
        &FACTS
    }

    /// A client over the linked key's login, built anew at each seat, so a
    /// relink's key is the one read; it serves reads alone. No key, nothing.
    fn seat(&self, cx: &Cx) -> Option<Seated> {
        let client = self.build(cx);
        let linked = client.is_some();
        *self.seated.lock().unwrap_or_else(PoisonError::into_inner) = client;
        linked.then_some(Seated {
            history: None,
            live: None,
            kept: false,
        })
    }

    /// A FRED key grants no class: its one read is class-less.
    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        Some(Plan::new())
    }

    fn history(&self, _cx: &Cx) -> Result<Arc<dyn HistoricalData>, VendorError> {
        Err(VendorError::NoSource("fred serves no bars".into()))
    }

    /// The host of the API its key is sent to.
    fn hosts(&self) -> Vec<String> {
        (reqwest::Url::parse(self.base()).ok())
            .and_then(|url| url.host_str().map(str::to_owned))
            .into_iter()
            .collect()
    }

    /// FRED's one `series` GET on `login`: `Accepted`, `Refused` in FRED's
    /// words, else `Unreachable`. No plan: a FRED key grants no class.
    async fn check(&self, login: &Login) -> Option<(KeyVerdict, Option<Plan>)> {
        let client = Client::new(login.clone(), self.base());
        let verdict = match tokio::time::timeout(CHECK_TIMEOUT, client.check()).await {
            Ok(Ok(())) => KeyVerdict::Accepted,
            Ok(Err(FredError::Refused(words))) => KeyVerdict::Refused(words),
            _ => KeyVerdict::Unreachable,
        };
        Some((verdict, None))
    }

    /// [`RELEASE_DATES`]' releases, else [`SERIES`]' observations at
    /// [`VINTAGES`] from [`START`], as FRED answered them.
    async fn read(&self, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        let word = |key: &str| ask.words.get(key).map(String::as_str);
        if let Some(span) = word(RELEASE_DATES) {
            let (first, last) = span
                .split_once(',')
                .ok_or_else(|| VendorError::Ask(format!("{RELEASE_DATES}: first,last")))?;
            let (first, last) = (date(first)?, date(last)?);
            let client = self.client()?;
            let dates = cx
                .call(async { client.release_dates(first, last).await.map_err(trading) })
                .await?;
            return Ok(json!({ "rows": dates.iter().map(dated).collect::<Vec<_>>() }));
        }
        if let Some(series) = word(SERIES) {
            let vintages = (word(VINTAGES).unwrap_or_default().split(','))
                .map(date)
                .collect::<Result<Vec<_>, _>>()?;
            let start = date(word(START).unwrap_or_default())?;
            let client = self.client()?;
            let held = cx
                .call(async { (client.vintages(series, &vintages, start).await).map_err(trading) })
                .await?;
            return Ok(json!({ "rows": held.iter().map(observed).collect::<Vec<_>>() }));
        }
        Err(VendorError::NoSource(format!(
            "fred reads no {} {}",
            ask.class.wire(),
            ask.product.wire()
        )))
    }

    /// Each live key's budget, by its label.
    fn rate_limits(&self) -> Vec<(String, Vec<Spend>)> {
        crate::rate_limits()
    }
}

fn date(text: &str) -> Result<NaiveDate, VendorError> {
    text.parse()
        .map_err(|_| VendorError::Ask(format!("fred: {text:?} is no date")))
}

/// A FRED refusal as the gate carries it: a rate limit holds later calls.
fn trading(e: FredError) -> VendorError {
    match e {
        FredError::RateLimited { retry_after_s } => VendorError::RateLimited {
            retry_after_ms: retry_after_s.saturating_mul(1000),
        },
        other => VendorError::Vendor(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use taji_plugin::vendor::releases::{ReleaseDate, Vintages, dates_of, vintages_of};

    use super::*;

    #[test]
    fn a_read_answer_reads_back_as_freds_rows() {
        let day = |d: &str| d.parse::<NaiveDate>().unwrap();
        let dates = vec![ReleaseDate {
            release_id: 10,
            release_name: "Consumer Price Index".into(),
            date: day("2026-10-14"),
        }];
        let body = json!({ "rows": dates.iter().map(dated).collect::<Vec<_>>() });
        assert_eq!(dates_of(&body).unwrap(), dates);

        let held: Vintages = BTreeMap::from([(
            day("2026-09-01"),
            BTreeMap::from([
                (day("2026-10-13"), None),
                (day("2026-10-14"), Some("300.2000".parse().unwrap())),
            ]),
        )]);
        let body = json!({ "rows": held.iter().map(observed).collect::<Vec<_>>() });
        let read = vintages_of(&body).unwrap();
        assert_eq!(read, held);
        let figure = read[&day("2026-09-01")][&day("2026-10-14")].unwrap();
        assert_eq!(figure.to_string(), "300.2000", "the scale is kept");
    }
}
