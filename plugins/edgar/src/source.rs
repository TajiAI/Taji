//! SEC EDGAR as a source, keyless, every product off edgartools:
//! `fundamentals` off each filing's standardized statements
//! ([`fundamentals`]), and the filings products ([`filings`], [`sections`],
//! [`insiders`], [`holdings`], [`stakes`], [`comp`], [`cusip`]). Each product family is a module here and a
//! `src/<family>` pair.

use std::collections::HashSet;
use std::future::Future;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use bytes::Bytes;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::data_request::{CostClass, ProviderCap};
use taji_plugin::vendor::brokerage::queue::Spend;
use taji_plugin::vendor::brokerage::traits::{HistoricalData, Raw};
use taji_plugin::vendor::brokerage::{DataProduct, EquitySession, InstrumentClass, Subject};
use taji_plugin::vendor::{
    Facts, Plan, ProductKey, Rows, SOCKETS, Seated, Source, Span, Stated, Unit, VendorError,
    WorkerAsk,
};

use crate::EdgarError;

mod comp;
mod cusip;
mod filings;
mod fundamentals;
mod holdings;
mod insiders;
mod raw;
mod sections;
mod stakes;

/// EDGAR's bars row.
static CAP: ProviderCap = ProviderCap {
    // Company facts alone, no bars (`plugins/edgar/README.md`).
    classes: &[],
    intervals: &[],
    first: &[],
    narrowed: &[],
    depth: &[],
    adjustments: &[],
    volumeless: &[],
    cost: CostClass::Free,
    // SEC's 10 requests a second; edgartools itself paces at 9.
    rate_per_min: 600,
    native: &[],
    clip_s: &[],
    basisless: false,
    forms_day: false,
};

/// What EDGAR declares: its products of equities, each a history, the
/// statements' kinds, and the formats its pulls keep.
pub static FACTS: Facts = Facts {
    id: "edgar",
    seat: taji_plugin::vendor::Seat::Keyless,
    reads: READS,
    words: WORDS,
    kinds: fundamentals::KINDS,
    // Its filings' income statements.
    revenue_actual: Stated::Filings,
    formats: &raw::FORMATS,
    permits: SOCKETS,
    now_only: &[
        (InstrumentClass::Equity, DataProduct::Search),
        (InstrumentClass::Index, DataProduct::Search),
        (InstrumentClass::Future, DataProduct::Search),
        (InstrumentClass::Option, DataProduct::Search),
        (InstrumentClass::Crypto, DataProduct::Search),
        (InstrumentClass::FutureOption, DataProduct::Search),
        (InstrumentClass::Forex, DataProduct::Search),
        (InstrumentClass::Equity, DataProduct::Details),
        (InstrumentClass::Index, DataProduct::Details),
        (InstrumentClass::Future, DataProduct::Details),
        (InstrumentClass::Option, DataProduct::Details),
        (InstrumentClass::Crypto, DataProduct::Details),
        (InstrumentClass::FutureOption, DataProduct::Details),
        (InstrumentClass::Forex, DataProduct::Details),
        (InstrumentClass::Equity, DataProduct::Instrument),
        (InstrumentClass::Index, DataProduct::Instrument),
        (InstrumentClass::Future, DataProduct::Instrument),
        (InstrumentClass::Option, DataProduct::Instrument),
        (InstrumentClass::Crypto, DataProduct::Instrument),
        (InstrumentClass::FutureOption, DataProduct::Instrument),
        (InstrumentClass::Forex, DataProduct::Instrument),
        (InstrumentClass::Equity, DataProduct::Screener),
        (InstrumentClass::Index, DataProduct::Screener),
        (InstrumentClass::Future, DataProduct::Screener),
        (InstrumentClass::Option, DataProduct::Screener),
        (InstrumentClass::Crypto, DataProduct::Screener),
        (InstrumentClass::FutureOption, DataProduct::Screener),
        (InstrumentClass::Forex, DataProduct::Screener),
        (InstrumentClass::Equity, DataProduct::Ipos),
        (InstrumentClass::Index, DataProduct::Ipos),
        (InstrumentClass::Future, DataProduct::Ipos),
        (InstrumentClass::Option, DataProduct::Ipos),
        (InstrumentClass::Crypto, DataProduct::Ipos),
        (InstrumentClass::FutureOption, DataProduct::Ipos),
        (InstrumentClass::Forex, DataProduct::Ipos),
    ],
    parse,
    rows,
    bars_cap: Some(&CAP),
    offer: Some(&crate::offer::OFFER),
    ..Facts::NONE
};

/// How long after the first paint edgartools is imported: its 0.4–1 s of
/// CPU then runs past the first paint's reach and boot's probes.
const PAINT_SETTLE: Duration = Duration::from_secs(10);

const READS: &[(InstrumentClass, DataProduct, Span)] = &[
    (
        InstrumentClass::Equity,
        DataProduct::Fundamentals,
        Span::History,
    ),
    (InstrumentClass::Equity, DataProduct::Filings, Span::History),
    (
        InstrumentClass::Equity,
        DataProduct::FilingSections,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::InsiderTrades,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Holdings,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::OwnershipStakes,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::ExecutiveComp,
        Span::History,
    ),
];

const WORDS: &[(DataProduct, Span, &str)] = &[
    (DataProduct::Fundamentals, Span::History, "kind"),
    (DataProduct::Filings, Span::History, "forms"),
    (DataProduct::Filings, Span::History, "items"),
    (DataProduct::Filings, Span::History, "period"),
    (DataProduct::Filings, Span::History, "text"),
    (DataProduct::OwnershipStakes, Span::History, "forms"),
];

fn error(e: EdgarError) -> VendorError {
    match e {
        EdgarError::RateLimited { retry_after_s } => VendorError::RateLimited {
            retry_after_ms: retry_after_s * 1000,
        },
        e => VendorError::Vendor(format!("edgar: {e}")),
    }
}

/// EDGAR as a [`Source`]: edgartools on its Python worker, built at the
/// first seat (boot's) and kept, which every read goes through.
#[derive(Default)]
pub struct Edgar {
    /// Built once: a kernel with no Python says so once and seats none.
    seated: OnceLock<Option<Arc<crate::Edgar>>>,
    /// Whether the first paint started edgartools' import ([`Source::painted`]).
    painted: AtomicBool,
    /// Held while a 13F data set loads, so one loads at a time ([`holdings`]).
    sets: tokio::sync::Mutex<()>,
    /// The edgartools a test seats in place of the worker's.
    held: Option<Arc<crate::Edgar>>,
}

impl Edgar {
    /// An EDGAR whose seat is `edgar`. Tests only.
    #[must_use]
    pub fn over(edgar: Arc<crate::Edgar>) -> Self {
        Self {
            held: Some(edgar),
            ..Self::default()
        }
    }

    /// A test's stand-in where it seats one, else edgartools on a worker
    /// reaching SEC's hosts alone, its environment the `User-Agent` this
    /// install declared to SEC and edgartools' own pace, under SEC's 10 a
    /// second; none where this kernel has no state dir or no Python.
    fn build(&self, cx: &Cx) -> Option<Arc<crate::Edgar>> {
        if let Some(held) = &self.held {
            return Some(held.clone());
        }
        let env = vec![
            ("EDGAR_IDENTITY".into(), contact_agent(&cx.home()?)),
            ("EDGAR_RATE_LIMIT_PER_SEC".into(), "9".into()),
        ];
        let Some(worker) = cx.worker(WorkerAsk {
            hosts: crate::HOSTS,
            env,
        }) else {
            log::warn!("hub: edgartools not seated (no Python worker)");
            return None;
        };
        Some(Arc::new(crate::Edgar::new(worker)))
    }

    /// The seated edgartools. A read builds none: only [`Source::seat`] does.
    fn client(&self) -> Result<Arc<crate::Edgar>, VendorError> {
        (self.seated.get().cloned().flatten()).ok_or(VendorError::NoStoredCredentials)
    }
}

#[taji_plugin::async_trait]
impl Source for Edgar {
    fn facts(&self) -> &'static Facts {
        &FACTS
    }

    /// Keyless: linked wherever the kernel has Python, the seated edgartools
    /// kept; it serves reads alone. Its worker starts on the first call.
    fn seat(&self, cx: &Cx) -> Option<Seated> {
        let kept = self.seated.get().is_some();
        self.seated.get_or_init(|| self.build(cx)).as_ref()?;
        Some(Seated {
            history: None,
            live: None,
            kept,
        })
    }

    /// No key, so no plan to learn: the hub keeps no grants for EDGAR.
    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        None
    }

    fn history(&self, _cx: &Cx) -> Result<Arc<dyn HistoricalData>, VendorError> {
        Err(VendorError::NoSource("edgar serves no bars".into()))
    }

    async fn read(&self, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        Box::pin(read(self, cx, ask)).await
    }

    async fn raw_read(&self, cx: &Cx, ask: &Unit) -> Option<Result<Raw, VendorError>> {
        Box::pin(raw_read(self, cx, ask)).await
    }

    async fn download_quote(&self, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        holdings::quote(self, cx, ask).await
    }

    fn rate_limits(&self) -> Vec<(String, Vec<Spend>)> {
        vec![("process".into(), crate::rate_limits())]
    }

    /// [`PAINT_SETTLE`] later edgartools is imported in the background
    /// ([`crate::Edgar::preload`]), once per hub.
    fn painted(&self, cx: &Cx) {
        if self.painted.swap(true, Ordering::AcqRel) {
            return;
        }
        let Ok(edgar) = self.client() else {
            return;
        };
        cx.spawn(async move {
            tokio::time::sleep(PAINT_SETTLE).await;
            if let Err(why) = edgar.preload().await {
                log::warn!("hub: edgartools did not preload: {why}");
            }
        });
    }
}

/// edgartools' `EDGAR_IDENTITY`, `Taji <16 hex>@taji.is`: SEC asks a
/// contact of every client; the id names this install, never its user.
/// Minted once, kept in `<home>/edgar-agent`.
fn contact_agent(home: &Path) -> String {
    let file = home.join("edgar-agent");
    if let Ok(held) = std::fs::read_to_string(&file) {
        let held = held.trim();
        if !held.is_empty() {
            return held.to_string();
        }
    }
    // The id names this install to the vendor: it must differ per install, pin or not.
    #[allow(clippy::disallowed_methods)]
    let id = uuid::Uuid::new_v4().simple().to_string();
    let minted = format!("Taji {}@taji.is", &id[..16]);
    if let Err(e) = std::fs::create_dir_all(home).and_then(|()| std::fs::write(&file, &minted)) {
        log::warn!("contact agent not kept: {e}");
    }
    minted
}

/// One answer frame's typed rows of `product`.
fn rows(product: DataProduct, raw: &Value, seen: i64) -> Rows {
    match product {
        DataProduct::Fundamentals => Rows::Fundamentals(fundamentals::fundamentals_rows(raw, seen)),
        DataProduct::Filings => Rows::Filings(filings::filings_rows(raw, seen)),
        DataProduct::FilingSections => {
            Rows::FilingSections(sections::filing_sections_rows(raw, seen))
        }
        DataProduct::InsiderTrades => Rows::InsiderTrades(insiders::insider_trades_rows(raw, seen)),
        DataProduct::Holdings => Rows::Holdings(holdings::holdings_rows(raw, seen)),
        DataProduct::OwnershipStakes => Rows::OwnershipStakes(stakes::stakes_rows(raw, seen)),
        DataProduct::ExecutiveComp => Rows::ExecutiveComp(comp::comp_rows(raw, seen)),
        _ => Rows::None,
    }
}

/// The range key a listing of EDGAR's is stored under, `words` naming it.
fn listing_key(product: DataProduct, words: String) -> ProductKey {
    ProductKey {
        provider: crate::provider(),
        product,
        class: InstrumentClass::Equity,
        symbol: Some(words),
        session: EquitySession::Regular,
        asked: None,
    }
}

/// `stored` then each row of `fresh` it lacks, each row once by `id`: what a
/// listing holds after a call, and how a replay rebuilds it.
fn merged<T>(stored: Vec<T>, fresh: Vec<T>, id: impl Fn(&T) -> String) -> Vec<T> {
    let mut seen = HashSet::new();
    let mut rows: Vec<T> = stored.into_iter().filter(|r| seen.insert(id(r))).collect();
    rows.extend(fresh.into_iter().filter(|r| seen.insert(id(r))));
    rows
}

/// What `list` lists: its rows, and each call's `request` entry with the
/// answer as Python sent it, none where the rows come from elsewhere.
struct Fresh<T> {
    rows: Vec<T>,
    pages: Vec<(Value, String)>,
}

/// A listing as [`listing_with`] read it.
struct Listed<T> {
    rows: Vec<T>,
    /// The store's rows alone.
    stored: Vec<T>,
    /// `list`'s calls, none where the held listing was reused.
    pages: Vec<(Value, String)>,
}

/// `key`'s listing, each row once by `id`: the store's where it is listed
/// through `at` or still reusable at it ([`Cx::reusable`]) (a later `at`, else now), else
/// the store's with what `list` lists after the held
/// listing's end (`None` with none held) appended, the listing then through
/// the instant `list` was asked. Its rows are undated (`ts_utc` 0): the
/// span is what the listing is complete through.
async fn listing_with<T, F, Fut>(
    cx: &Cx,
    key: &ProductKey,
    at: i64,
    id: impl Fn(&T) -> String,
    list: F,
) -> Result<Listed<T>, VendorError>
where
    T: Serialize + DeserializeOwned + Clone,
    F: FnOnce(Option<i64>) -> Fut,
    Fut: Future<Output = Result<Fresh<T>, VendorError>>,
{
    let through = cx.range(key).map(|(_, to)| to);
    let stored: Vec<T> = match through {
        Some(_) => merged(
            cx.load(key, 0, i64::MAX)
                .map_err(|e| VendorError::Vendor(format!("edgar: {e}")))?
                .iter()
                .filter_map(|(_, row)| serde_json::from_str(row).ok())
                .collect(),
            Vec::new(),
            &id,
        ),
        None => Vec::new(),
    };
    let asked = taji_plugin::clock::now().as_second();
    if through
        .is_some_and(|through| at <= through || cx.reusable(key.product, through, at.max(asked)))
    {
        return Ok(Listed {
            rows: stored.clone(),
            stored,
            pages: Vec::new(),
        });
    }
    let fresh = list(through).await?;
    let rows = merged(stored.clone(), fresh.rows, &id);
    let written: Vec<(i64, String)> = rows[stored.len()..]
        .iter()
        .filter_map(|row| Some((0, serde_json::to_string(row).ok()?)))
        .collect();
    if let Err(why) = cx.write(key, &written, (0, asked), asked) {
        log::warn!("edgar: a listing was not stored ({why})");
    }
    Ok(Listed {
        rows,
        stored,
        pages: fresh.pages,
    })
}

/// [`listing_with`]'s rows, for a listing whose calls nothing keeps.
async fn listing<T, F, Fut>(
    cx: &Cx,
    key: &ProductKey,
    at: i64,
    id: impl Fn(&T) -> String,
    list: F,
) -> Result<Vec<T>, VendorError>
where
    T: Serialize + DeserializeOwned + Clone,
    F: FnOnce(Option<i64>) -> Fut,
    Fut: Future<Output = Result<Vec<T>, VendorError>>,
{
    let kept = listing_with(cx, key, at, id, |through| async move {
        Ok(Fresh {
            rows: list(through).await?,
            pages: Vec::new(),
        })
    })
    .await?;
    Ok(kept.rows)
}

/// `item` as EDGAR's ticker map names it: an equity's ticker; `None` for any
/// other item.
fn spell(item: &Subject) -> Option<String> {
    (item.class() == Some(InstrumentClass::Equity)).then(|| item.key())
}

/// `ask` read off edgartools where [`raw_read`] keeps no answer of it: a
/// `filings` full-text search, `filing_sections`, and `holdings` off the 13F
/// sets, none of them stored.
async fn read(source: &Edgar, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
    if ask.class != InstrumentClass::Equity {
        return Err(VendorError::NoSource(ask.product.wire().to_string()));
    }
    match ask.product {
        DataProduct::FilingSections => sections::read(source, cx, ask).await,
        DataProduct::Holdings => holdings::read(source, cx, ask).await,
        DataProduct::Filings => {
            let symbol = ask.asked.as_ref().and_then(spell);
            filings::read(source, cx, ask, symbol.as_deref()).await
        }
        _ => Err(VendorError::NoSource(ask.product.wire().to_string())),
    }
}

fn accession_of(f: &crate::Filing) -> String {
    f.accession.clone()
}

fn symbol_required() -> VendorError {
    VendorError::Vendor("a symbol is required".into())
}

/// [`read`]'s products answered raw where the store keeps them
/// (`products::kept`): Python's JSON of each call and what the body joins to
/// it ([`raw`]), [`parse`] the other half. Left to [`read`]: a text search,
/// `filing_sections` and `holdings` by symbol or the directory, which the store
/// keeps nowhere; the 13F sets and filings loaded into `holdings_13f`.
async fn raw_read(source: &Edgar, cx: &Cx, ask: &Unit) -> Option<Result<Raw, VendorError>> {
    if ask.class != InstrumentClass::Equity {
        return None;
    }
    let symbol = ask.asked.as_ref().and_then(spell);
    Some(match ask.product {
        DataProduct::Filings if !ask.words.contains_key("text") => match &symbol {
            Some(symbol) => filings::raw(source, cx, ask, symbol).await,
            None => Err(symbol_required()),
        },
        DataProduct::Fundamentals => match &symbol {
            Some(symbol) => fundamentals::raw(source, cx, ask, symbol).await,
            None => Err(symbol_required()),
        },
        DataProduct::ExecutiveComp => match &symbol {
            Some(symbol) => comp::raw(source, cx, ask, symbol).await,
            None => Err(symbol_required()),
        },
        DataProduct::InsiderTrades => insiders::raw(source, cx, ask, symbol.as_deref()).await,
        DataProduct::OwnershipStakes => stakes::raw(source, cx, ask, symbol.as_deref()).await,
        DataProduct::Holdings if ask.words.contains_key("filer") => {
            holdings::raw(source, cx, ask).await
        }
        _ => return None,
    })
}

/// The body [`raw_read`]'s `pages` answer `ask`: a live read's and a replay's
/// one parse. The instant it decided at is the first page's, not the pull's.
///
/// # Errors
/// A format this does not read, pages that lack a call, or the read's refusal.
fn parse(format: &str, pages: &[Bytes], ask: &Unit, _at_utc: i64) -> Result<Value, String> {
    let pages = raw::Pages::of(pages)?;
    let symbol = ask.asked.as_ref().and_then(spell);
    let symbol_of = || {
        symbol
            .as_deref()
            .ok_or_else(|| symbol_required().to_string())
    };
    let step = match format {
        raw::FILINGS_FORMAT => filings::assemble(&pages, ask, symbol_of()?),
        raw::FUNDAMENTALS_FORMAT => fundamentals::assemble(&pages, ask, symbol_of()?),
        raw::EXECUTIVE_COMP_FORMAT => comp::assemble(&pages, ask, symbol_of()?),
        raw::INSIDER_TRADES_FORMAT => insiders::assemble(&pages, ask, symbol.as_deref()),
        raw::OWNERSHIP_STAKES_FORMAT => stakes::assemble(&pages, ask, symbol.as_deref()),
        raw::HOLDINGS_FORMAT => holdings::assemble(&pages, ask),
        _ => return Err(format!("no parser for {format}")),
    };
    step.map_err(|e| e.to_string())?.done()
}

#[cfg(test)]
pub(crate) mod testing {
    //! EDGAR's source on a hub over edgartools' stand-ins: what this
    //! crate's source tests read through.

    use std::collections::BTreeMap;
    use std::sync::Arc;

    use serde_json::Value;
    use taji_plugin::Cx;
    use taji_plugin::vendor::Unit;
    use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass, ProviderId};
    use taji_plugin::vendor::python::{CallError, Worker};
    use taji_trading::hub::store::Store;
    use taji_trading::hub::{Hub, Vendors, fake};

    /// A hub with EDGAR's source seated as boot seats it, and its store.
    pub(crate) struct Seat {
        pub(crate) hub: Arc<Hub>,
        pub(crate) store: Store,
    }

    impl Seat {
        /// The [`Cx`] the hub hands `p`'s source.
        pub(crate) fn cx(&self, p: ProviderId) -> Cx {
            fake::cx(&self.hub, p)
        }
    }

    /// EDGAR over `answer(name, args)`, edgartools' functions stood in for,
    /// on a budget of its own.
    pub(crate) fn edgar_fake(
        answer: impl Fn(&str, &Value) -> Result<Value, CallError> + Send + Sync + 'static,
    ) -> crate::Edgar {
        crate::Edgar::standin(
            Worker::fake(move |_, name, args| answer(name, args)),
            None,
            (),
        )
    }

    /// What a stand-in answers a function it lacks.
    pub(crate) fn no_function(name: &str) -> CallError {
        CallError::Python(format!("AttributeError: no {name}"))
    }

    /// [`edgar_seated`] over a fresh store in the test's runtime.
    pub(crate) fn edgar_over(library: crate::Edgar) -> (Seat, Arc<super::Edgar>) {
        edgar_seated(
            tokio::runtime::Handle::current(),
            Store::temp(),
            Arc::new(library),
        )
    }

    /// A hub over `store` with the built-in sources and EDGAR's over
    /// `library`, seated as boot seats it, and that source.
    pub(crate) fn edgar_seated(
        runtime: tokio::runtime::Handle,
        store: Store,
        library: Arc<crate::Edgar>,
    ) -> (Seat, Arc<super::Edgar>) {
        let edgar = Arc::new(super::Edgar::over(library));
        let mut sources = Vendors::builtin().seat().0;
        sources.push(edgar.clone());
        let hub = Hub::sourced(Vec::new(), sources, runtime, store.clone());
        fake::reseat(&hub, crate::provider());
        (Seat { hub, store }, edgar)
    }

    /// A now-ask of `product` for `class`, `symbol` none.
    pub(crate) fn now_ask(product: DataProduct, class: InstrumentClass) -> Unit {
        Unit {
            product,
            class,
            asked: None,
            from: None,
            to: None,
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taji_trading::hub::Hub;
    use taji_trading::hub::store::Store;

    /// A read before any seat (a kernel with no Python) refuses as
    /// unlinked and builds no edgartools: only [`Source::seat`] does.
    #[tokio::test]
    async fn a_read_on_no_seat_refuses_and_builds_none() {
        let edgar = Arc::new(Edgar::default());
        let hub = Hub::sourced(
            Vec::new(),
            vec![edgar.clone()],
            tokio::runtime::Handle::current(),
            Store::temp(),
        );
        let mut ask = testing::now_ask(DataProduct::Fundamentals, InstrumentClass::Equity);
        ask.asked = "equity:AAPL".parse().ok();
        ask.words.insert("kind".into(), "income".into());
        let refused = edgar
            .raw_read(&taji_trading::hub::fake::cx(&hub, crate::provider()), &ask)
            .await;
        assert!(
            matches!(refused, Some(Err(VendorError::NoStoredCredentials))),
            "{refused:?}"
        );
        assert!(edgar.seated.get().is_none());
    }

    #[test]
    fn the_contact_agent_is_minted_once_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let first = contact_agent(dir.path());
        assert!(
            first.starts_with("Taji ") && first.ends_with("@taji.is"),
            "{first}"
        );
        assert_eq!(first.len(), "Taji ".len() + 16 + "@taji.is".len());
        assert_eq!(contact_agent(dir.path()), first);
    }
}
