//! Databento history on the vendor's own client (`databento::HistoricalClient`; a bars read and a
//! stored product post their `get_range` themselves ([`DatabentoClient::get_range_bytes`]) to keep
//! the DBN bytes for [`parse_bars`] and a replay) behind
//! `taji_brokerage::HistoricalData` ([`bars_dataset`]): US equities from `EQUS.MINI` (daily from
//! `EQUS.SUMMARY`), dated futures and options on them from `GLBX.MDP3`, `ohlcv-1m`, native
//! `ohlcv-1h` for an equity's extended session and a future alone (`hour_tier`), and daily as
//! `ohlcv-1h` summed by Globex trade date ([`globex_days`]), indexes from `DBIX.CORE`, daily as
//! `ohlcv-1h` summed by New York date ([`et_days`]), and options folded
//! from `OPRA.PILLAR` `trades` ([`fold_trades`]), at raw (as-traded) prices only, each fetch
//! priced beforehand by `metadata.get_cost`. The first provider whose bars cost money, so
//! `fetch_cost` is what the device's budget gate reads. Beside the bars, any record schema's rows
//! off [`DatabentoClient::get_range`], each DBN record read by a [`Read`] ([`record_of`],
//! [`statistic_of`], [`imbalance_of`], [`definition_of`], [`future_definition_of`]), the free
//! catalog: the key's datasets and each one's span, and the batch endpoints
//! ([`DatabentoClient::submit_job`]) for an ask the stream refuses as [`oversize`]. They are
//! served as the hub's `databento` provider by [`source::Databento`], the source this plugin
//! registers.

#![forbid(unsafe_code)]

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bytes::Bytes;
use databento::HistoricalClient;
use databento::dbn::decode::{DecodeRecordRef as _, DynDecoder};
use databento::dbn::{
    HasRType, ImbalanceMsg, InstrumentDefMsg, InstrumentDefRec as _, OhlcvMsg, RecordHeader,
    RecordRef, SType, Schema, StatMsg, StatusMsg, UNDEF_STAT_QUANTITY, VersionUpgradePolicy,
};
use databento::historical::batch::{
    DownloadParams, JobState, ListJobsParams, SplitDuration, SubmitJobParams,
};
use databento::historical::metadata::GetCostParams;
use databento::historical::symbology::ResolveParams;
use databento::historical::timeseries::GetRangeParams;
use databento::historical::{API_VERSION, DateRange, DateTimeRange, HistoricalGateway};
use rust_decimal::Decimal;
use taji_plugin::vendor::brokerage::calendar::{self, SessionCalendar};
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::brokerage::queue::{self, Charge, Kind};
use taji_plugin::vendor::brokerage::traits::{Raw, RawBars};
use taji_plugin::vendor::brokerage::{
    BrokerageError, EquitySession, HistoricalData, InstrumentClass, Subject,
};
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe, enforce_canonical, px};

pub mod live;
mod mbo;
mod offer;
mod ratelimit;
pub mod source;
pub use ratelimit::rate_limits;

/// The plugin a binary composes: `taji::Kernel::new().add(taji_databento::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> taji_plugin::Manifest {
        taji_plugin::Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut taji_plugin::Build) {
        b.source(source::Databento::default);
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

/// The id this plugin registers its source under.
pub const ID: &str = "databento";

/// The provider [`ID`] names.
#[must_use]
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

pub const DATASET: &str = "EQUS.MINI";
pub const SUMMARY: &str = "EQUS.SUMMARY";
/// `EQUS.SUMMARY`'s first day, 2024-07-01 (`get_dataset_range`, 2026-09-24).
pub const SUMMARY_START: i64 = 1_719_792_000;
/// The field a Databento key is admitted under, and read back as a value for
/// the vendor's clients: their CRAM sign-in is a flow no marker can express.
pub const KEY: &str = "key";
/// The host Taji's own range POST sends the key to.
pub const HOSTS: &[&str] = &["hist.databento.com"];
/// [`Raw::format`] of a bars answer: one `timeseries.get_range` body, zstd DBN as the gateway sent it.
pub const BARS_FORMAT: &str = "databento.bars.v1";
/// The most symbols one `symbology.resolve` may ask.
const RESOLVE_IDS: usize = 2_000;
/// Total request timeout for historical and range HTTP calls.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

/// How `symbols` is read (`stype_in`): a raw symbol, a parent (`AAPL.OPT`,
/// every option on the root), or a continuous contract (`ES.c.0`, the front
/// month by calendar roll).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stype {
    RawSymbol,
    Parent,
    Continuous,
}

impl Stype {
    pub const ALL: [Self; 3] = [Self::RawSymbol, Self::Parent, Self::Continuous];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RawSymbol => "raw_symbol",
            Self::Parent => "parent",
            Self::Continuous => "continuous",
        }
    }

    /// The vendor client's own word for this stype_in.
    #[must_use]
    pub const fn vendor(self) -> SType {
        match self {
            Self::RawSymbol => SType::RawSymbol,
            Self::Parent => SType::Parent,
            Self::Continuous => SType::Continuous,
        }
    }

    /// `symbol` as the vendor reads it under this stype_in: a raw symbol by
    /// [`raw_symbol`], a parent as given, a continuous symbol's roll rule
    /// lower-cased (`ES.C.0` → `ES.c.0`), because an asker may type it upper
    /// case and Databento's roll letters are lower case
    /// (`databento-0.65.0/src/historical/symbology.rs`).
    #[must_use]
    pub fn symbol(self, class: InstrumentClass, symbol: &str) -> String {
        match self {
            Self::RawSymbol => raw_symbol(class, symbol),
            Self::Parent => symbol.trim().to_string(),
            Self::Continuous => match symbol.trim().split('.').collect::<Vec<_>>()[..] {
                [root, rule, rank] => format!("{root}.{}.{rank}", rule.to_lowercase()),
                _ => symbol.trim().to_string(),
            },
        }
    }
}

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

/// How one DBN record reads as a row: `None` for a record of another schema, an error for a
/// record shorter than its rtype.
pub type Read<T> = fn(&RecordRef<'_>) -> databento::dbn::Result<Option<T>>;

/// `record` as a `T`: `None` when it is of another rtype, an error when it is shorter than `T`.
pub(crate) fn typed<'a, T: HasRType<Header = RecordHeader>>(
    record: &RecordRef<'a>,
) -> databento::dbn::Result<Option<&'a T>> {
    if record.has::<T>() {
        record.try_get().map(Some)
    } else {
        Ok(None)
    }
}

/// The refusal a client that did not build answers, and why.
type Unbuilt = (fn(String) -> BrokerageError, String);

/// Where [`DatabentoClient::get_range_bytes`] posts: the vendor's client hands back the records it
/// decoded, never the bytes, so a pull keeps them by asking for itself.
struct Stream {
    client: reqwest::Client,
    url: reqwest::Url,
}

pub struct DatabentoClient {
    /// `Err` is why the vendor's client did not build, and every call answers
    /// it: `Auth` when the builder refused the key's shape, as the vendor would,
    /// else `Provider`.
    http: Result<HistoricalClient, Unbuilt>,
    stream: Result<Stream, String>,
    families: ratelimit::Families,
    login: Login,
}

impl fmt::Debug for DatabentoClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DatabentoClient").finish_non_exhaustive()
    }
}

impl DatabentoClient {
    pub fn new(login: Login) -> Self {
        Self::built(login, None, REQUEST_TIMEOUT)
    }

    /// The client against `base` instead of the vendor's gateway: a mock server.
    pub fn at(login: Login, base: &str) -> Self {
        Self::built(login, Some(base), REQUEST_TIMEOUT)
    }

    #[cfg(test)]
    fn at_with_timeout(login: Login, base: &str, timeout: Duration) -> Self {
        Self::built(login, Some(base), timeout)
    }

    fn built(login: Login, base: Option<&str>, timeout: Duration) -> Self {
        let provider = |why: String| {
            let provider: fn(String) -> BrokerageError = BrokerageError::Provider;
            (provider, format!("databento client: {why}"))
        };
        let pooled = taji_plugin::vendor::brokerage::http::pooled(reqwest::Client::builder())
            .timeout(timeout);
        let auth = |e: databento::Error| {
            let auth: fn(String) -> BrokerageError = BrokerageError::Auth;
            (auth, e.to_string())
        };
        let http = (login.reveal(KEY).map_err(|e| provider(e.to_string())))
            .and_then(|key| {
                (HistoricalClient::builder().http_client_builder(pooled))
                    .key(&*key)
                    .map_err(auth)
            })
            .and_then(|builder| match base.map(str::parse::<reqwest::Url>) {
                None => builder.build().map_err(|e| provider(e.to_string())),
                Some(Ok(url)) => builder
                    .base_url(url)
                    .build()
                    .map_err(|e| provider(e.to_string())),
                Some(Err(e)) => Err(provider(e.to_string())),
            });
        let stream = (|| {
            let url = reqwest::Url::parse(base.unwrap_or(HistoricalGateway::default().as_url()))
                .and_then(|url| url.join(&format!("v{API_VERSION}/timeseries.get_range")))
                .map_err(|e| format!("databento client: {e}"))?;
            let agent = format!("taji-databento/{}", env!("CARGO_PKG_VERSION"));
            let client = taji_plugin::vendor::brokerage::http::pooled(reqwest::Client::builder())
                .timeout(timeout)
                .user_agent(agent)
                .build()
                .map_err(|e| format!("databento client: {e}"))?;
            Ok(Stream { client, url })
        })();
        let families = if base.is_some() {
            ratelimit::Families::own()
        } else {
            ratelimit::Families::gateway()
        };
        Self {
            http,
            stream,
            families,
            login,
        }
    }

    /// The client for one call on `endpoint`, once its family's budget admits it.
    fn admit(&self, endpoint: &str) -> Result<HistoricalClient, BrokerageError> {
        let client = self.http.clone().map_err(|(refusal, why)| refusal(why))?;
        queue::admit(Kind::Read, vec![Charge::one(self.families.of(endpoint))])?;
        Ok(client)
    }

    /// `ohlcv-1s`, `ohlcv-1m`, `ohlcv-1h` or `ohlcv-1d` by timeframe, else `Err(BrokerageError::Provider(..))`.
    pub fn schema(timeframe: Timeframe) -> Result<&'static str, BrokerageError> {
        match timeframe {
            Timeframe::OneSecond => Ok("ohlcv-1s"),
            Timeframe::OneMinute => Ok("ohlcv-1m"),
            Timeframe::OneHour => Ok("ohlcv-1h"),
            Timeframe::Daily => Ok("ohlcv-1d"),
            other => Err(BrokerageError::Provider(format!(
                "databento serves 1s, 1m, 1h and D only, not {other}"
            ))),
        }
    }

    /// `timeseries.get_range` over `[start, end)` UTC seconds, `symbol` (comma-joined for
    /// several) read as `stype_in`, each record through `read`. The range filters on the schema's
    /// index timestamp (`ts_recv` for the book, trade and definition schemas, `ts_event` for
    /// ohlcv; dbn `record.rs` `index_ts`).
    #[allow(clippy::too_many_arguments)]
    pub async fn get_range<T>(
        &self,
        dataset: &str,
        schema: &str,
        stype_in: Stype,
        symbol: &str,
        start: i64,
        end: i64,
        read: Read<T>,
    ) -> Result<Vec<T>, BrokerageError> {
        const ENDPOINT: &str = "timeseries.get_range";
        let params = GetRangeParams::builder()
            .dataset(dataset)
            .symbols(symbol)
            .schema(schema_of(schema)?)
            .date_time_range(span(start, end)?)
            .stype_in(stype_in.vendor())
            .build();
        let mut client = self.admit(ENDPOINT)?;
        let mut decoder = client
            .timeseries()
            .get_range(&params)
            .await
            .map_err(|e| self.failed(ENDPOINT, e))?;
        let mut rows = Vec::new();
        while let Some(record) = decoder
            .decode_record_ref()
            .await
            .map_err(|e| self.failed(ENDPOINT, e.into()))?
        {
            rows.extend(read(&record).map_err(dbn_failed)?);
        }
        Ok(rows)
    }

    /// `timeseries.get_range` over `[start, end)` UTC seconds as the gateway sent it (zstd DBN),
    /// and the call as a pull's `request` entry: the form, never the key.
    pub async fn get_range_bytes(
        &self,
        dataset: &str,
        schema: &str,
        stype_in: Stype,
        symbol: &str,
        start: i64,
        end: i64,
    ) -> Result<(Bytes, serde_json::Value), BrokerageError> {
        const ENDPOINT: &str = "timeseries.get_range";
        schema_of(schema)?;
        let nanos = |secs: i64| (i128::from(secs) * 1_000_000_000).to_string();
        let form = [
            ("dataset", dataset.to_string()),
            ("schema", schema.to_string()),
            ("encoding", "dbn".to_string()),
            ("compression", "zstd".to_string()),
            ("stype_in", stype_in.as_str().to_string()),
            ("stype_out", "instrument_id".to_string()),
            ("symbols", symbol.to_string()),
            ("start", nanos(start)),
            ("end", nanos(end)),
        ];
        self.admit(ENDPOINT)?;
        let stream = self
            .stream
            .as_ref()
            .map_err(|why| BrokerageError::Provider(why.clone()))?;
        let network =
            |e: &dyn fmt::Display| BrokerageError::Network(format!("databento {ENDPOINT}: {e}"));
        let response = (self.login)
            .send(
                (stream.client.post(stream.url.clone()))
                    .basic_auth(self.login.secret(KEY), None::<&str>)
                    .header(reqwest::header::ACCEPT, "application/octet-stream")
                    .form(&form),
            )
            .await
            .map_err(|e| network(&e))?;
        if let Some(warning) = response.headers().get("x-warning") {
            log::warn!(
                "databento {ENDPOINT}: {}",
                String::from_utf8_lossy(warning.as_bytes())
            );
        }
        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            let detail = serde_json::from_str::<serde_json::Value>(&text)
                .map(|body| body["detail"].clone())
                .unwrap_or_default();
            let (case, message) = match (detail.as_str(), detail["message"].as_str()) {
                (Some(message), _) | (None, Some(message)) => (detail["case"].as_str(), message),
                (None, None) => (None, text.as_str()),
            };
            return Err(self.api_failed(ENDPOINT, status.as_u16(), case, message));
        }
        let body = response.bytes().await.map_err(|e| network(&e))?;
        let params: serde_json::Map<String, serde_json::Value> = form
            .into_iter()
            .map(|(name, value)| (name.into(), value.into()))
            .collect();
        let request =
            serde_json::json!({"method": "POST", "url": stream.url.as_str(), "params": params});
        Ok((body, request))
    }

    /// `metadata.get_cost` in USD for exactly what [`get_range`](Self::get_range) would buy.
    pub async fn get_cost(
        &self,
        dataset: &str,
        schema: &str,
        stype_in: Stype,
        symbol: &str,
        start: i64,
        end: i64,
    ) -> Result<Decimal, BrokerageError> {
        const ENDPOINT: &str = "metadata.get_cost";
        let params = GetCostParams::builder()
            .dataset(dataset)
            .symbols(symbol)
            .schema(schema_of(schema)?)
            .date_time_range(span(start, end)?)
            .stype_in(stype_in.vendor())
            .build();
        let usd = self
            .admit(ENDPOINT)?
            .metadata()
            .get_cost(&params)
            .await
            .map_err(|e| self.failed(ENDPOINT, e))?;
        // The vendor's client parses the body to `f64` itself; its shortest round-trip text is
        // the figure the gateway wrote.
        taji_plugin::vendor::types::px::from_f64(usd)
            .ok_or_else(|| BrokerageError::Provider(format!("databento {ENDPOINT}: cost {usd}")))
    }

    /// `metadata.list_datasets`: every dataset this key may read.
    pub async fn list_datasets(&self) -> Result<Vec<String>, BrokerageError> {
        const ENDPOINT: &str = "metadata.list_datasets";
        self.admit(ENDPOINT)?
            .metadata()
            .list_datasets(None)
            .await
            .map_err(|e| self.failed(ENDPOINT, e))
    }

    /// `metadata.get_dataset_range`: `dataset`'s whole span, UTC seconds.
    pub async fn get_dataset_range(&self, dataset: &str) -> Result<(i64, i64), BrokerageError> {
        const ENDPOINT: &str = "metadata.get_dataset_range";
        let range = self
            .admit(ENDPOINT)?
            .metadata()
            .get_dataset_range(dataset)
            .await
            .map_err(|e| self.failed(ENDPOINT, e))?;
        Ok((range.start.unix_timestamp(), range.end.unix_timestamp()))
    }

    /// `symbology.resolve` (unbilled) over `[start, end)`: the contract `symbol`, read as
    /// `stype_in`, was on each interval, asked twice because `GLBX.MDP3` answers a continuous
    /// symbol only as an `instrument_id` (422 `symbology_invalid_request` for `raw_symbol`,
    /// 2026-09-29): symbol to ids, then the ids to raw symbols over the same span.
    pub async fn resolve(
        &self,
        dataset: &str,
        symbol: &str,
        stype_in: Stype,
        start: jiff::civil::Date,
        end: jiff::civil::Date,
    ) -> Result<Vec<Contract>, BrokerageError> {
        let ids = self
            .resolve_once(
                dataset,
                symbol,
                stype_in.vendor(),
                SType::InstrumentId,
                start,
                end,
            )
            .await?;
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut asked: Vec<&str> = ids.iter().map(|m| m.resolves_to.as_str()).collect();
        asked.sort_unstable();
        asked.dedup();
        let mut names = Vec::new();
        for chunk in asked.chunks(RESOLVE_IDS) {
            names.extend(
                self.resolve_once(
                    dataset,
                    &chunk.join(","),
                    SType::InstrumentId,
                    SType::RawSymbol,
                    start,
                    end,
                )
                .await?,
            );
        }
        Ok(named(&ids, &names))
    }

    /// Every interval of one `symbology.resolve`, ordered by key then start. A symbol the
    /// vendor did not find has none.
    async fn resolve_once(
        &self,
        dataset: &str,
        symbols: &str,
        stype_in: SType,
        stype_out: SType,
        start: jiff::civil::Date,
        end: jiff::civil::Date,
    ) -> Result<Vec<Mapping>, BrokerageError> {
        const ENDPOINT: &str = "symbology.resolve";
        let params = ResolveParams::builder()
            .dataset(dataset)
            .symbols(symbols)
            .stype_in(stype_in)
            .stype_out(stype_out)
            .date_range(DateRange::from((naive(start)?, naive(end)?)))
            .build();
        let resolution = self
            .admit(ENDPOINT)?
            .symbology()
            .resolve(&params)
            .await
            .map_err(|e| self.failed(ENDPOINT, e))?;
        let civil = |year: i32, month: u8, day: u8| {
            jiff::civil::Date::new(year as i16, month as i8, day as i8)
                .map_err(|e| BrokerageError::Provider(format!("databento {ENDPOINT}: {e}")))
        };
        let mut mappings = Vec::new();
        for (symbol, intervals) in resolution.mappings {
            for interval in intervals {
                mappings.push(Mapping {
                    symbol: symbol.clone(),
                    resolves_to: interval.symbol,
                    from: civil(
                        interval.start_date.year(),
                        interval.start_date.month().into(),
                        interval.start_date.day(),
                    )?,
                    to: civil(
                        interval.end_date.year(),
                        interval.end_date.month().into(),
                        interval.end_date.day(),
                    )?,
                });
            }
        }
        mappings.sort_by(|a, b| (&a.symbol, a.from).cmp(&(&b.symbol, b.from)));
        Ok(mappings)
    }

    /// `batch.submit_job`: the same ask as [`get_range`](Self::get_range), written by the
    /// vendor to one DBN file (`split_duration=none`) for [`read_job`](Self::read_job).
    pub async fn submit_job(
        &self,
        dataset: &str,
        schema: &str,
        stype_in: Stype,
        symbol: &str,
        start: i64,
        end: i64,
    ) -> Result<Job, BrokerageError> {
        const ENDPOINT: &str = "batch.submit_job";
        let params = SubmitJobParams::builder()
            .dataset(dataset)
            .symbols(symbol)
            .schema(schema_of(schema)?)
            .date_time_range(span(start, end)?)
            .stype_in(stype_in.vendor())
            .split_duration(SplitDuration::None)
            .build();
        let job = self
            .admit(ENDPOINT)?
            .batch()
            .submit_job(&params)
            .await
            .map_err(|e| match e {
                // Refused, or never sent: no job, nothing billed.
                databento::Error::Api(ref api) if api.status_code.is_client_error() => {
                    self.failed(ENDPOINT, e)
                }
                databento::Error::Http(ref http) if http.is_connect() => self.failed(ENDPOINT, e),
                // Sent and not confirmed (a 5xx, a timeout, a body that did not
                // read): the job may be queued and billed.
                other => BrokerageError::AckedUnconfirmed(format!(
                    "{SUBMIT_UNCONFIRMED}: databento {ENDPOINT} answered and its job did not read ({other})"
                )),
            })?;
        Ok(Job {
            id: job.id,
            state: job.state.as_str().to_string(),
        })
    }

    /// This ask's newest job not expired, submitted by any process: `batch.list_jobs`,
    /// then `batch.get_job_details` for each listed job, newest first, until one asked for
    /// exactly this dataset, schema, stype_in, symbols and span.
    #[allow(clippy::too_many_arguments)]
    pub async fn find_job(
        &self,
        dataset: &str,
        schema: &str,
        stype_in: Stype,
        symbol: &str,
        start: i64,
        end: i64,
    ) -> Result<Option<Job>, BrokerageError> {
        const LIST: &str = "batch.list_jobs";
        const DETAILS: &str = "batch.get_job_details";
        let schema = schema_of(schema)?;
        let symbols = |list: &str| {
            let mut symbols: Vec<String> = list.split(',').map(str::to_string).collect();
            symbols.sort();
            symbols
        };
        let wanted = symbols(symbol);
        let mut listed = self
            .admit(LIST)?
            .batch()
            .list_jobs(&ListJobsParams::default())
            .await
            .map_err(|e| self.failed(LIST, e))?;
        listed.sort_by_key(|job| std::cmp::Reverse(job.ts_received));
        for short in listed.iter().filter(|job| job.state != JobState::Expired) {
            let job = self
                .admit(DETAILS)?
                .batch()
                .get_job_details(&short.id)
                .await
                .map_err(|e| self.failed(DETAILS, e))?;
            if job.dataset == dataset
                && job.schema == schema
                && job.stype_in == stype_in.vendor()
                && job.start.unix_timestamp() == start
                && job.end.unix_timestamp() == end
                && symbols(&job.symbols.to_api_string()) == wanted
            {
                return Ok(Some(Job {
                    id: job.id,
                    state: job.state.as_str().to_string(),
                }));
            }
        }
        Ok(None)
    }

    /// `batch.list_jobs` unfiltered: every job but the expired ones, whatever its
    /// state; a state the vendor's client does not know fails the listing.
    pub async fn list_jobs(&self) -> Result<Vec<Job>, BrokerageError> {
        const ENDPOINT: &str = "batch.list_jobs";
        let params = ListJobsParams::default();
        let jobs = self
            .admit(ENDPOINT)?
            .batch()
            .list_jobs(&params)
            .await
            .map_err(|e| self.failed(ENDPOINT, e))?;
        Ok(jobs
            .into_iter()
            .map(|job| Job {
                id: job.id,
                state: job.state.as_str().to_string(),
            })
            .collect())
    }

    /// A done job's DBN files (`batch.list_files`), each downloaded under the system's temp
    /// directory and read through `read`. The vendor's client retries a broken download itself.
    pub async fn read_job<T>(&self, id: &str, read: Read<T>) -> Result<Vec<T>, BrokerageError> {
        let mut rows = Vec::new();
        self.job_files(id, |body| {
            rows.extend(decode(body, read)?);
            Ok(())
        })
        .await?;
        Ok(rows)
    }

    /// [`read_job`](Self::read_job)'s files as the vendor wrote them, one entry each.
    pub async fn read_job_bytes(&self, id: &str) -> Result<Vec<Bytes>, BrokerageError> {
        let mut files = Vec::new();
        self.job_files(id, |mut body| {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut body, &mut bytes)
                .map_err(|e| BrokerageError::Provider(format!("databento batch download: {e}")))?;
            files.push(Bytes::from(bytes));
            Ok(())
        })
        .await?;
        Ok(files)
    }

    /// Each DBN file of a done job, downloaded and handed to `each` open.
    async fn job_files(
        &self,
        id: &str,
        mut each: impl FnMut(std::fs::File) -> Result<(), BrokerageError>,
    ) -> Result<(), BrokerageError> {
        const LIST: &str = "batch.list_files";
        const DOWNLOAD: &str = "batch download";
        let files = self
            .admit(LIST)?
            .batch()
            .list_files(id)
            .await
            .map_err(|e| self.failed(LIST, e))?;
        // A directory of this read's own, removed on every exit: the vendor's
        // download skips a file already there at the expected size.
        static READS: AtomicU64 = AtomicU64::new(0);
        struct Gone(std::path::PathBuf);
        impl Drop for Gone {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = Gone(std::env::temp_dir().join(format!(
            "taji-databento-{}-{}",
            std::process::id(),
            READS.fetch_add(1, Ordering::Relaxed)
        )));
        for file in files.iter().filter(|f| f.filename.ends_with(".dbn.zst")) {
            let params = DownloadParams::builder()
                .output_dir(dir.0.clone())
                .job_id(id)
                .filename_to_download(&file.filename)
                .build();
            let paths = self
                .admit(DOWNLOAD)?
                .batch()
                .download(&params)
                .await
                .map_err(|e| self.failed(DOWNLOAD, e))?;
            for path in paths {
                each(std::fs::File::open(&path).map_err(|e| {
                    BrokerageError::Provider(format!("databento {DOWNLOAD}: {e}"))
                })?)?;
            }
        }
        Ok(())
    }
}

/// A DBN body, zstd or plain, through `read`, upgraded to the current DBN version.
pub fn decode<T>(dbn: impl std::io::Read, read: Read<T>) -> Result<Vec<T>, BrokerageError> {
    let mut decoder =
        DynDecoder::new_inferred(dbn, VersionUpgradePolicy::UpgradeToV3).map_err(dbn_failed)?;
    let mut rows = Vec::new();
    while let Some(record) = decoder.decode_record_ref().map_err(dbn_failed)? {
        rows.extend(read(&record).map_err(dbn_failed)?);
    }
    Ok(rows)
}

fn dbn_failed(e: databento::dbn::Error) -> BrokerageError {
    BrokerageError::Provider(format!("databento dbn: {e}"))
}

fn schema_of(schema: &str) -> Result<Schema, BrokerageError> {
    schema
        .parse()
        .map_err(|_| BrokerageError::Provider(format!("databento has no {schema} schema")))
}

/// `[start, end)` UTC seconds as the vendor's range.
fn span(start: i64, end: i64) -> Result<DateTimeRange, BrokerageError> {
    let at = |secs: i64| {
        chrono::DateTime::from_timestamp(secs, 0)
            .ok_or_else(|| BrokerageError::Provider(format!("{secs} is not a time")))
    };
    Ok(DateTimeRange::from((at(start)?, at(end)?)))
}

fn naive(date: jiff::civil::Date) -> Result<chrono::NaiveDate, BrokerageError> {
    chrono::NaiveDate::from_ymd_opt(
        i32::from(date.year()),
        date.month() as u32,
        date.day() as u32,
    )
    .ok_or_else(|| BrokerageError::Provider(format!("{date} is not a date")))
}

impl DatabentoClient {
    /// One failed call on `endpoint` as the hub reads it: a 429 holds the family 60 s (the
    /// vendor's client keeps `Retry-After` to itself), a refusal is [`refused`]'s, no answer is
    /// `Network`.
    fn failed(&self, endpoint: &str, e: databento::Error) -> BrokerageError {
        match e {
            databento::Error::Api(api) => self.api_failed(
                endpoint,
                api.status_code.as_u16(),
                api.case.as_deref(),
                &api.message,
            ),
            databento::Error::Http(e) => {
                BrokerageError::Network(format!("databento {endpoint}: {e}"))
            }
            other => BrokerageError::Provider(format!("databento {endpoint}: {other}")),
        }
    }

    /// [`failed`] of the gateway's `status` answer to `endpoint`, its error body's `case` and `message`.
    fn api_failed(
        &self,
        endpoint: &str,
        status: u16,
        case: Option<&str>,
        message: &str,
    ) -> BrokerageError {
        if status == 429 {
            let wait = Duration::from_secs(60);
            self.families
                .of(endpoint)
                .hold(tokio::time::Instant::now() + wait);
            return BrokerageError::RateLimited {
                retry_after_ms: wait.as_millis() as u64,
            };
        }
        refused(status, case, message).unwrap_or_else(|| {
            BrokerageError::Provider(format!(
                "databento {endpoint}: {status} {}",
                head(message, 200)
            ))
        })
    }
}

/// A refusal in the vendor's words (`case` the machine word, `message` the sentence): 401 and
/// 403 are the key's, except a 403 naming a missing license, which is the span's and as
/// `Refused` as a 400 or a 422, whose body is `case: message`.
#[must_use]
pub fn refused(status: u16, case: Option<&str>, message: &str) -> Option<BrokerageError> {
    let body = || {
        head(
            &case.map_or_else(|| message.to_string(), |case| format!("{case}: {message}")),
            200,
        )
    };
    match status {
        403 if case == Some("license_not_found_unauthorized") => Some(BrokerageError::Refused {
            status,
            body: body(),
        }),
        401 | 403 => Some(BrokerageError::Auth(message.trim().to_string())),
        400 | 422 => Some(BrokerageError::Refused {
            status,
            body: body(),
        }),
        _ => None,
    }
}

/// What a refusal's body says: a JSON body's `detail.message`, bare `detail` or
/// `message` (`{"detail":{"case":"auth_authentication_failed","message":"Authentication
/// failed.",…}}`, measured 2026-09-24), else the body's head, trimmed.
#[must_use]
pub fn words(body: &str) -> String {
    let said = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            [&v["detail"]["message"], &v["detail"], &v["message"]]
                .into_iter()
                .find_map(|w| w.as_str().map(str::to_string))
        });
    said.unwrap_or_else(|| head(body, 200)).trim().to_string()
}

fn head(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Bars in time order, one per time, held to `timeframe`'s grid.
fn canonical(mut bars: Vec<OHLCV>, timeframe: Timeframe) -> Vec<OHLCV> {
    enforce_canonical(&mut bars, timeframe, "databento");
    bars.sort_by_key(|b| b.time);
    bars.dedup_by_key(|b| b.time);
    bars
}

/// One `ohlcv-*` record as a bar: prices at 1e-9, `ts_event` the interval's start.
pub fn bar_of(record: &RecordRef<'_>) -> databento::dbn::Result<Option<OHLCV>> {
    Ok(typed::<OhlcvMsg>(record)?.map(|ohlcv| OHLCV {
        time: (ohlcv.hd.ts_event as i64).div_euclid(1_000_000_000),
        open: scaled(ohlcv.open),
        high: scaled(ohlcv.high),
        low: scaled(ohlcv.low),
        close: scaled(ohlcv.close),
        volume: Decimal::from(ohlcv.volume),
        vwap: None,
        ..OHLCV::default()
    }))
}

/// One interval of a `symbology.resolve` answer: `symbol` the vendor's key (the asked symbol,
/// or for a parent each contract's raw symbol), `[from, to)` its `d0` and `d1`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Mapping {
    symbol: String,
    resolves_to: String,
    from: jiff::civil::Date,
    to: jiff::civil::Date,
}

/// One interval of [`DatabentoClient::resolve`]: the contract `symbol` was, by id and by
/// raw symbol (`None` where the second ask did not name the id), over `[from, to)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contract {
    pub symbol: String,
    pub instrument_id: String,
    pub raw_symbol: Option<String>,
    pub from: jiff::civil::Date,
    pub to: jiff::civil::Date,
}

/// Each of `ids` (symbol to `instrument_id`) with the raw symbol `names` (`instrument_id` to
/// `raw_symbol`) gives its id on the interval's first day.
fn named(ids: &[Mapping], names: &[Mapping]) -> Vec<Contract> {
    ids.iter()
        .map(|id| Contract {
            symbol: id.symbol.clone(),
            instrument_id: id.resolves_to.clone(),
            raw_symbol: names
                .iter()
                .find(|n| n.symbol == id.resolves_to && n.from <= id.from && id.from < n.to)
                .map(|n| n.resolves_to.clone()),
            from: id.from,
            to: id.to,
        })
        .collect()
}

/// The word for a submit that may have been billed and named no job.
pub const SUBMIT_UNCONFIRMED: &str = "databento_submit_unconfirmed";

/// One batch job: its id and state (`queued`, `processing`, `done`, `expired`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: String,
    pub state: String,
}

/// Whether a `get_range` refusal is the streaming size limit, the one refusal a batch job
/// answers.
#[must_use]
pub fn oversize(err: &BrokerageError) -> bool {
    match err {
        BrokerageError::Refused { status: 422, body } => {
            let body = body.to_lowercase();
            body.contains("batch") || body.contains("size")
        }
        _ => false,
    }
}

/// Whether a refusal is the vendor finding none of the asked symbols (422, `plugins/databento/README.md`
/// § Futures and options), the vendor's `not_listed`.
#[must_use]
pub fn unlisted(err: &BrokerageError) -> bool {
    matches!(err, BrokerageError::Refused { status: 422, body }
        if body.to_lowercase().contains("none of the symbols could be resolved"))
}

/// One book level of an `mbp-*` or `cmbp-1` record, `bid_px_NN`..`ask_pb_NN` (dbn `BidAskPair`,
/// `ConsolidatedBidAskPair`). A side with no price is `None`, never zero; the counts are the
/// venue book's (`mbp-*`) and the publishers the consolidated book's (`cmbp-1`), each `None` on
/// the other.
#[derive(Debug, Clone, PartialEq)]
pub struct Level {
    pub bid_px: Option<Decimal>,
    pub ask_px: Option<Decimal>,
    pub bid_sz: u64,
    pub ask_sz: u64,
    pub bid_ct: Option<u64>,
    pub ask_ct: Option<u64>,
    pub bid_pb: Option<u16>,
    pub ask_pb: Option<u16>,
}

/// One `trades`, `mbp-1`, `mbp-10` or `cmbp-1` record as the vendor carries it (dbn `TradeMsg`,
/// `Mbp1Msg`, `Mbp10Msg`, `Cmbp1Msg`): nanosecond stamps, the price at 1e-9 exactly (`None` for
/// `UNDEF_PRICE`), and `levels` empty for trades, one for `mbp-1`/`cmbp-1`, ten for `mbp-10`.
/// `cmbp-1` carries no `depth` or `sequence`.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub ts_recv_ns: i64,
    pub ts_event_ns: i64,
    pub publisher_id: u16,
    pub instrument_id: u32,
    pub action: String,
    pub side: String,
    pub depth: Option<u8>,
    pub price: Option<Decimal>,
    pub size: u64,
    pub flags: u8,
    pub sequence: Option<u32>,
    pub levels: Vec<Level>,
}

/// dbn's `UNDEF_PRICE` (`i64::MAX`), a price the record does not carry.
const UNDEF_PRICE: i64 = i64::MAX;

/// A price at 1e-9 (dbn's `FIXED_PRICE_SCALE`), exactly.
fn scaled(price: i64) -> Decimal {
    Decimal::new(price, 9).normalize()
}

/// A price at 1e-9, `None` for `UNDEF_PRICE`.
pub(crate) fn fixed(price: i64) -> Option<Decimal> {
    (price != UNDEF_PRICE).then(|| scaled(price))
}

/// A nanosecond stamp, `None` for `UNDEF_TIMESTAMP` (`u64::MAX`).
fn stamp(ns: u64) -> Option<i64> {
    i64::try_from(ns).ok()
}

fn char_of(c: std::ffi::c_char) -> String {
    (c as u8 as char).to_string()
}

/// One `trades`, `mbp-1`, `mbp-10` or `cmbp-1` record as a [`Record`], else `None`.
pub fn record_of(record: &RecordRef<'_>) -> databento::dbn::Result<Option<Record>> {
    use databento::dbn::{BidAskPair, Cmbp1Msg, Mbp1Msg, Mbp10Msg, TradeMsg};
    macro_rules! book {
        ($msg:expr, $levels:expr) => {{
            let msg = $msg;
            Record {
                ts_recv_ns: msg.ts_recv as i64,
                ts_event_ns: msg.hd.ts_event as i64,
                publisher_id: msg.hd.publisher_id,
                instrument_id: msg.hd.instrument_id,
                action: char_of(msg.action),
                side: char_of(msg.side),
                depth: Some(msg.depth),
                price: fixed(msg.price),
                size: u64::from(msg.size),
                flags: msg.flags.raw(),
                sequence: Some(msg.sequence),
                levels: $levels,
            }
        }};
    }
    let venue = |pair: &BidAskPair| Level {
        bid_px: fixed(pair.bid_px),
        ask_px: fixed(pair.ask_px),
        bid_sz: u64::from(pair.bid_sz),
        ask_sz: u64::from(pair.ask_sz),
        bid_ct: Some(u64::from(pair.bid_ct)),
        ask_ct: Some(u64::from(pair.ask_ct)),
        bid_pb: None,
        ask_pb: None,
    };
    if let Some(msg) = typed::<TradeMsg>(record)? {
        return Ok(Some(book!(msg, Vec::new())));
    }
    if let Some(msg) = typed::<Mbp1Msg>(record)? {
        return Ok(Some(book!(msg, msg.levels.iter().map(venue).collect())));
    }
    if let Some(msg) = typed::<Mbp10Msg>(record)? {
        return Ok(Some(book!(msg, msg.levels.iter().map(venue).collect())));
    }
    let Some(msg) = typed::<Cmbp1Msg>(record)? else {
        return Ok(None);
    };
    Ok(Some(Record {
        ts_recv_ns: msg.ts_recv as i64,
        ts_event_ns: msg.hd.ts_event as i64,
        publisher_id: msg.hd.publisher_id,
        instrument_id: msg.hd.instrument_id,
        action: char_of(msg.action),
        side: char_of(msg.side),
        depth: None,
        price: fixed(msg.price),
        size: u64::from(msg.size),
        flags: msg.flags.raw(),
        sequence: None,
        levels: msg
            .levels
            .iter()
            .map(|pair| Level {
                bid_px: fixed(pair.bid_px),
                ask_px: fixed(pair.ask_px),
                bid_sz: u64::from(pair.bid_sz),
                ask_sz: u64::from(pair.ask_sz),
                bid_ct: None,
                ask_ct: None,
                bid_pb: Some(pair.bid_pb),
                ask_pb: Some(pair.ask_pb),
            })
            .collect(),
    }))
}

/// One `status` record as a [`Status`], else `None`.
pub fn status_of(record: &RecordRef<'_>) -> databento::dbn::Result<Option<Status>> {
    Ok(typed::<StatusMsg>(record)?.map(|msg| Status {
        ts_recv_ns: msg.ts_recv as i64,
        ts_event_ns: msg.hd.ts_event as i64,
        publisher_id: msg.hd.publisher_id,
        instrument_id: msg.hd.instrument_id,
        action: msg.action,
        reason: msg.reason,
        trading_event: msg.trading_event,
        is_trading: char_of(msg.is_trading),
        is_quoting: char_of(msg.is_quoting),
        is_short_sell_restricted: char_of(msg.is_short_sell_restricted),
    }))
}

/// One `statistics` record as a [`Statistic`], else `None`.
pub fn statistic_of(record: &RecordRef<'_>) -> databento::dbn::Result<Option<Statistic>> {
    Ok(typed::<StatMsg>(record)?.map(|msg| Statistic {
        ts_recv_ns: msg.ts_recv as i64,
        ts_event_ns: msg.hd.ts_event as i64,
        publisher_id: msg.hd.publisher_id,
        instrument_id: msg.hd.instrument_id,
        ts_ref_ns: stamp(msg.ts_ref),
        price: fixed(msg.price),
        quantity: Some(msg.quantity).filter(|q| *q != UNDEF_STAT_QUANTITY),
        sequence: msg.sequence,
        stat_type: msg.stat_type,
        channel_id: msg.channel_id,
        update_action: msg.update_action,
        stat_flags: msg.stat_flags,
    }))
}

/// One `imbalance` record as an [`Imbalance`], else `None`; a size of `u32::MAX` (dbn's
/// `UNDEF_ORDER_SIZE`) is `None`.
pub fn imbalance_of(record: &RecordRef<'_>) -> databento::dbn::Result<Option<Imbalance>> {
    let size = |q: u32| Some(q).filter(|q| *q != u32::MAX);
    Ok(typed::<ImbalanceMsg>(record)?.map(|msg| Imbalance {
        ts_recv_ns: msg.ts_recv as i64,
        ts_event_ns: msg.hd.ts_event as i64,
        publisher_id: msg.hd.publisher_id,
        instrument_id: msg.hd.instrument_id,
        ref_price: fixed(msg.ref_price),
        auction_time_ns: stamp(msg.auction_time),
        cont_book_clr_price: fixed(msg.cont_book_clr_price),
        auct_interest_clr_price: fixed(msg.auct_interest_clr_price),
        ssr_filling_price: fixed(msg.ssr_filling_price),
        ind_match_price: fixed(msg.ind_match_price),
        upper_collar: fixed(msg.upper_collar),
        lower_collar: fixed(msg.lower_collar),
        paired_qty: size(msg.paired_qty),
        total_imbalance_qty: size(msg.total_imbalance_qty),
        market_imbalance_qty: size(msg.market_imbalance_qty),
        unpaired_qty: size(msg.unpaired_qty),
        auction_type: char_of(msg.auction_type),
        side: char_of(msg.side),
        auction_status: msg.auction_status,
        freeze_status: msg.freeze_status,
        num_extensions: msg.num_extensions,
        unpaired_side: char_of(msg.unpaired_side),
        significant_imbalance: char_of(msg.significant_imbalance),
    }))
}

/// Dollars 1.0 of price is worth on a contract: its size by `price_scale` of <https://databento.com/docs/examples/instrument-definitions/contract-notional>.
fn multiplier(msg: &InstrumentDefMsg) -> Option<Decimal> {
    let positive = |raw| fixed(raw).filter(|v| *v > Decimal::ZERO);
    let size = positive(msg.unit_of_measure_qty)?;
    let scale = if msg.main_fraction == u8::MAX {
        let figure = |raw| positive(raw).map(px::to_f64);
        let tick_value = figure(msg.min_price_increment_amount)? / figure(msg.display_factor)?;
        let scale = tick_value / (figure(msg.min_price_increment)? * px::to_f64(size));
        let power = 10_f64.powf(scale.log10().round());
        if (scale - power).abs() <= 1e-9 * scale.max(power) {
            power
        } else {
            let off = |convention: &f64| (scale / convention).log10().abs();
            [1.0, 0.01]
                .into_iter()
                .min_by(|a, b| off(a).total_cmp(&off(b)))
                .filter(|nearest| off(nearest) < 1.0)?
        }
    } else {
        0.01
    };
    Some(size.checked_mul(px::from_f64(scale)?)?.normalize())
}

/// One listed `definition` record as a [`Definition`]; a record with no strike
/// (`UNDEF_PRICE`) or no expiration (`UNDEF_TIMESTAMP`) is not a listed option and is `None`.
pub fn definition_of(record: &RecordRef<'_>) -> databento::dbn::Result<Option<Definition>> {
    Ok(typed::<InstrumentDefMsg>(record)?.and_then(|msg| {
        Some(Definition {
            ts_event_ns: msg.hd.ts_event as i64,
            publisher_id: msg.hd.publisher_id,
            instrument_id: msg.hd.instrument_id,
            raw_symbol: msg.raw_symbol().ok()?.to_string(),
            underlying: msg.underlying().ok()?.to_string(),
            expiration_ns: stamp(msg.expiration)?,
            strike_price: fixed(msg.strike_price)?,
            instrument_class: char_of(msg.instrument_class),
            multiplier: multiplier(msg),
        })
    }))
}

/// One outright future's `definition` record as a [`FutureDefinition`]; a spread
/// (`instrument_class` not `F`) or a record with no expiration or tick is `None`.
pub fn future_definition_of(
    record: &RecordRef<'_>,
) -> databento::dbn::Result<Option<FutureDefinition>> {
    Ok(typed::<InstrumentDefMsg>(record)?
        .filter(|msg| msg.instrument_class as u8 == b'F')
        .and_then(|msg| {
            Some(FutureDefinition {
                ts_recv_ns: msg.ts_recv as i64,
                instrument_id: msg.hd.instrument_id,
                raw_symbol: msg.raw_symbol().ok()?.to_string(),
                exchange: msg.exchange().ok()?.to_string(),
                expiration_ns: stamp(msg.expiration)?,
                tick: fixed(msg.min_price_increment)?,
                multiplier: multiplier(msg),
            })
        }))
}

/// One `definition` record (dbn `InstrumentDefMsg`): an instrument listed that
/// day, stamps in nanoseconds, the strike at 1e-9, the multiplier `None` where
/// the record does not give it.
#[derive(Debug, Clone, PartialEq)]
pub struct Definition {
    pub ts_event_ns: i64,
    pub publisher_id: u16,
    pub instrument_id: u32,
    pub raw_symbol: String,
    pub underlying: String,
    pub expiration_ns: i64,
    pub strike_price: Decimal,
    pub instrument_class: String,
    pub multiplier: Option<Decimal>,
}

/// One outright future's `definition` record: when it was sent, the contract,
/// its expiration, tick (`min_price_increment`, at 1e-9) and multiplier, `None`
/// where the record does not give it.
#[derive(Debug, Clone, PartialEq)]
pub struct FutureDefinition {
    pub ts_recv_ns: i64,
    pub instrument_id: u32,
    pub raw_symbol: String,
    pub exchange: String,
    pub expiration_ns: i64,
    pub tick: Decimal,
    pub multiplier: Option<Decimal>,
}

/// One `statistics` record (dbn `StatMsg`): a value the venue published, by
/// `stat_type` (settlement, open interest, session high and low, …); a price or
/// quantity it does not carry is `None`.
#[derive(Debug, Clone, PartialEq)]
pub struct Statistic {
    pub ts_recv_ns: i64,
    pub ts_event_ns: i64,
    pub publisher_id: u16,
    pub instrument_id: u32,
    pub ts_ref_ns: Option<i64>,
    pub price: Option<Decimal>,
    pub quantity: Option<i64>,
    pub sequence: u32,
    pub stat_type: u16,
    pub channel_id: u16,
    pub update_action: u8,
    pub stat_flags: u8,
}

/// One `status` record (dbn `StatusMsg`): a venue's trading state for one
/// instrument. `action`, `reason` and `trading_event` are the vendor's codes;
/// the three states are `Y`, `N` or `~` (unknown).
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub ts_recv_ns: i64,
    pub ts_event_ns: i64,
    pub publisher_id: u16,
    pub instrument_id: u32,
    pub action: u16,
    pub reason: u16,
    pub trading_event: u16,
    pub is_trading: String,
    pub is_quoting: String,
    pub is_short_sell_restricted: String,
}

/// One `imbalance` record (dbn `ImbalanceMsg`): an auction's imbalance as the
/// venue publishes it; a price or size it does not carry is `None`.
#[derive(Debug, Clone, PartialEq)]
pub struct Imbalance {
    pub ts_recv_ns: i64,
    pub ts_event_ns: i64,
    pub publisher_id: u16,
    pub instrument_id: u32,
    pub ref_price: Option<Decimal>,
    pub auction_time_ns: Option<i64>,
    pub cont_book_clr_price: Option<Decimal>,
    pub auct_interest_clr_price: Option<Decimal>,
    pub ssr_filling_price: Option<Decimal>,
    pub ind_match_price: Option<Decimal>,
    pub upper_collar: Option<Decimal>,
    pub lower_collar: Option<Decimal>,
    pub paired_qty: Option<u32>,
    pub total_imbalance_qty: Option<u32>,
    pub market_imbalance_qty: Option<u32>,
    pub unpaired_qty: Option<u32>,
    pub auction_type: String,
    pub side: String,
    pub auction_status: u8,
    pub freeze_status: u8,
    pub num_extensions: u8,
    pub unpaired_side: String,
    pub significant_imbalance: String,
}

/// The dataset a class's bars are bought from: `EQUS.SUMMARY` for an equity's
/// daily bar (the consolidated session bar; `EQUS.MINI`'s is about 5% of the
/// volume), `EQUS.MINI` for its intraday bars, CME Globex's `GLBX.MDP3` for a
/// dated future or an option on one, `DBIX.CORE` for an index, `OPRA.PILLAR`
/// for an option.
pub fn bars_dataset(
    class: InstrumentClass,
    timeframe: Timeframe,
) -> Result<&'static str, BrokerageError> {
    match class {
        InstrumentClass::Equity if timeframe == Timeframe::Daily => Ok(SUMMARY),
        InstrumentClass::Equity => Ok(DATASET),
        InstrumentClass::Future | InstrumentClass::FutureOption => Ok("GLBX.MDP3"),
        InstrumentClass::Index => Ok("DBIX.CORE"),
        InstrumentClass::Option => Ok("OPRA.PILLAR"),
        other => Err(BrokerageError::Provider(format!(
            "databento serves no {} bars",
            other.wire()
        ))),
    }
}

/// The schema a class's bars are bought as: an option's `trades`, because
/// `OPRA.PILLAR` `ohlcv-*` is one bar per publisher and none is consolidated
/// (measured 2026-09-23), folded by [`fold_trades`]; a future's daily
/// `ohlcv-1h`, summed by [`globex_days`], because `ohlcv-1d` buckets by UTC
/// date (Databento OHLCV docs, fetched 2026-10-30) and so holds the next
/// session's first hours, as does a future option's and, by New York date
/// ([`et_days`]), an index's; else `ohlcv-*`. An option's seconds are none: only
/// its minutes are folded off the prints.
fn bars_schema(
    class: InstrumentClass,
    timeframe: Timeframe,
) -> Result<&'static str, BrokerageError> {
    let ohlcv = DatabentoClient::schema(timeframe)?;
    Ok(match class {
        InstrumentClass::Option if timeframe == Timeframe::OneSecond => {
            return Err(BrokerageError::Provider(
                "databento folds an option's minutes off its prints, not its seconds".into(),
            ));
        }
        InstrumentClass::Option => "trades",
        InstrumentClass::Future | InstrumentClass::FutureOption | InstrumentClass::Index
            if timeframe == Timeframe::Daily =>
        {
            "ohlcv-1h"
        }
        _ => ohlcv,
    })
}

/// How a daily ask is bought as hours ([`bars_schema`]) and summed to days.
#[derive(Clone, Copy)]
enum Days {
    /// A future's or future option's Globex trade dates ([`globex_days`]).
    Globex(SessionCalendar),
    /// An index's New York dates ([`et_days`]).
    Et,
}

/// How a `class` daily ask of `symbol` is bought as hours, else `None`.
fn daily_hours(class: InstrumentClass, symbol: &str, timeframe: Timeframe) -> Option<Days> {
    if timeframe != Timeframe::Daily {
        return None;
    }
    match class {
        InstrumentClass::Future | InstrumentClass::FutureOption => {
            SessionCalendar::of_class(class, symbol)
                .filter(|cal| cal.globex().is_some())
                .map(Days::Globex)
        }
        InstrumentClass::Index => Some(Days::Et),
        _ => None,
    }
}

/// The `[start, end)` an ask over bar stamps `[start, end)` buys: a Globex
/// day's hours from its session's open the evening before; a New York day's
/// through its midnight, which falls after the UTC midnight its stamp is, but
/// not past `now`; else as asked.
fn bought_span(days: Option<Days>, start: i64, end: i64, now: i64) -> (i64, i64) {
    let utc_date = |t: i64| {
        jiff::Timestamp::from_second(t)
            .ok()
            .map(|t| t.to_zoned_datetime(jiff::tz::TimeZone::UTC).date())
    };
    match days {
        None => (start, end),
        Some(Days::Globex(cal)) => {
            let open = utc_date(start).and_then(|date| cal.globex()?.opens(date));
            (open.map_or(start, |open| open.as_second().min(start)), end)
        }
        Some(Days::Et) => {
            let midnight = utc_date(end + 86_399)
                .and_then(|date| date.in_tz("America/New_York").ok())
                .map_or(end, |at| at.timestamp().as_second());
            (start, end.max(midnight.min(now)))
        }
    }
}

/// `hours` (`ohlcv-1h`, in time order) as the days `day` puts them in: an hour's
/// day is its stamp and the instant its last hour has been served by, `None`
/// for an hour in no day. A day not fully served by `now` is none: the vendor
/// serves an hour at its end, and the store keeps a short day as whole.
fn fold_days(hours: &[OHLCV], now: i64, day: impl Fn(i64) -> Option<(i64, i64)>) -> Vec<OHLCV> {
    let mut days: Vec<(i64, i64, OHLCV)> = Vec::new();
    for hour in hours {
        let Some((stamp, served)) = day(hour.time) else {
            continue;
        };
        match days.last_mut() {
            Some((at, _, bar)) if *at == stamp => bar.merge_bar(hour),
            _ => days.push((stamp, served, *hour)),
        }
    }
    days.into_iter()
        .filter(|(_, served, _)| *served <= now)
        .map(|(time, _, bar)| OHLCV { time, ..bar })
        .collect()
}

/// `hours` (`ohlcv-1h`, in time order) as New York days: each the vendor's hours
/// that start on one ET date, stamped at its UTC midnight as every daily bar. A
/// day is served once its date has ended.
#[must_use]
pub fn et_days(hours: &[OHLCV], now: i64) -> Vec<OHLCV> {
    fold_days(hours, now, |t| {
        let date = jiff::Timestamp::from_second(t)
            .ok()?
            .in_tz("America/New_York")
            .ok()?
            .date();
        let stamp = date.to_zoned_datetime(jiff::tz::TimeZone::UTC).ok()?;
        let ended = date.tomorrow().ok()?.in_tz("America/New_York").ok()?;
        Some((stamp.timestamp().as_second(), ended.timestamp().as_second()))
    })
}

/// `hours` (`ohlcv-1h`, in time order) as `cal`'s Globex days: each the
/// vendor's hours its trade date's session holds ([`calendar::trade_date`]),
/// the hour a session opens inside (bitcoin's 17:02 ET) that session's,
/// stamped at the trade date's UTC midnight as every daily bar. An hour in no
/// session is in no day. Every Globex open and close falls on an hour or
/// inside a halt to the next open, so no hour holds two sessions' trades.
/// A day is served once its closing hour has ended: a grains 14:20 ET close
/// read at 14:30 is none.
#[must_use]
pub fn globex_days(hours: &[OHLCV], cal: SessionCalendar, now: i64) -> Vec<OHLCV> {
    fold_days(hours, now, |t| {
        let date = calendar::trade_date(cal, t * 1_000_000)
            .or_else(|| calendar::trade_date(cal, (t + 3_599) * 1_000_000))?;
        let close = calendar::hours(cal, date)?.1.as_second();
        let midnight = date.to_zoned_datetime(jiff::tz::TimeZone::UTC).ok()?;
        Some((
            midnight.timestamp().as_second(),
            close + (-close).rem_euclid(3_600),
        ))
    })
}

/// Consolidated bars off `trades` records: prints (`action` `T`, a price, a
/// size) in `(ts_event, ts_recv)` order, bucketed by `ts_event` into 1m
/// bars with a size-weighted `vwap`; a daily bar folds the minutes. A bucket
/// with no print has no bar; any other timeframe answers none.
#[must_use]
pub fn fold_trades(records: &[Record], timeframe: Timeframe) -> Vec<OHLCV> {
    let period_ns: i64 = match timeframe {
        Timeframe::OneMinute => 60_000_000_000,
        Timeframe::Daily => {
            return taji_plugin::vendor::types::aggregate(
                &fold_trades(records, Timeframe::OneMinute),
                Timeframe::Daily,
            );
        }
        _ => return Vec::new(),
    };
    let mut prints: Vec<(&Record, Decimal)> = records
        .iter()
        .filter(|r| r.action == "T" && r.size > 0)
        .filter_map(|r| r.price.map(|px| (r, px)))
        .collect();
    prints.sort_by_key(|(r, _)| (r.ts_event_ns, r.ts_recv_ns));
    let mut bars: Vec<(OHLCV, Decimal)> = Vec::new();
    for (record, px) in prints {
        let time = record.ts_event_ns.div_euclid(period_ns) * period_ns / 1_000_000_000;
        let size = Decimal::from(record.size);
        match bars.last_mut() {
            Some((bar, notional)) if bar.time == time => {
                bar.high = bar.high.max(px);
                bar.low = bar.low.min(px);
                bar.close = px;
                bar.volume += size;
                *notional += px * size;
            }
            _ => bars.push((
                OHLCV {
                    time,
                    open: px,
                    high: px,
                    low: px,
                    close: px,
                    volume: size,
                    vwap: None,
                    ..OHLCV::default()
                },
                px * size,
            )),
        }
    }
    let mut bars: Vec<OHLCV> = bars
        .into_iter()
        // Sizes are positive, so each bar's volume is.
        .map(|(bar, notional)| OHLCV {
            vwap: Some(notional / bar.volume),
            ..bar
        })
        .collect();
    enforce_canonical(&mut bars, timeframe, "databento");
    bars
}

/// `symbol` as the class's dataset spells it under `stype_in=raw_symbol`: an OCC contract padded
/// to OPRA's 21 characters (`AAPL  260925C00340000`), a dated future's year cut to CME Globex's
/// one digit (`ESZ26` → `ESZ6`; `ESZ26` itself is 422 "None of the symbols could be resolved",
/// measured 2026-09-23), an option on one the same with its single space kept
/// (`NQZ26 C30750` → `NQZ6 C30750`; `ESZ6 C7800` resolves, the unspaced and
/// two-digit spellings do not, 2026-10-31), an index without its `$`
/// (`$SPX` → `SPX`), anything else as given.
#[must_use]
pub fn raw_symbol(class: InstrumentClass, symbol: &str) -> String {
    if class == InstrumentClass::FutureOption {
        let mut words = symbol.split_whitespace();
        let future = words
            .next()
            .map(|future| raw_symbol(InstrumentClass::Future, future));
        return future
            .into_iter()
            .chain(words.map(str::to_string))
            .collect::<Vec<_>>()
            .join(" ");
    }
    let symbol: String = symbol.trim().chars().filter(|c| *c != ' ').collect();
    match class {
        InstrumentClass::Index => symbol.trim_start_matches('$').to_string(),
        InstrumentClass::Option if symbol.len() > 15 => {
            let (root, rest) = symbol.split_at(symbol.len() - 15);
            format!("{root:<6}{rest}")
        }
        InstrumentClass::Future => {
            match taji_plugin::vendor::brokerage::dated_future_parts(&symbol) {
                Some((root, year, _)) => format!("{}{}", &symbol[..=root.len()], year % 10),
                None => symbol,
            }
        }
        _ => symbol,
    }
}

/// `item` as Databento reads it: its `stype_in` (a `continuous:` item spelled
/// `ES.c.0` is `continuous`, a `parent:` is `parent`, an instrument its raw
/// symbol) and the symbol spelled under it; `None` for an item Databento
/// names no way (another continuous spelling, a spread, a series).
#[must_use]
pub fn spell(item: &Subject) -> Option<(Stype, String)> {
    let class = item.class()?;
    let stype_in = match (taji_plugin::vendor::read::symbology(item), item) {
        (Some(word), _) => Stype::ALL.into_iter().find(|s| s.as_str() == word)?,
        (None, Subject::Instrument(_)) => Stype::RawSymbol,
        _ => return None,
    };
    Some((stype_in, stype_in.symbol(class, &item.key())))
}

/// `item`'s class, `stype_in` and key, else the refusal of an item
/// Databento names no way.
fn spelled(item: &Subject) -> Result<(InstrumentClass, Stype, String), BrokerageError> {
    match (item.class(), spell(item)) {
        (Some(class), Some((stype_in, _))) => Ok((class, stype_in, item.key())),
        _ => Err(BrokerageError::Unsupported(format!(
            "databento does not read {item}"
        ))),
    }
}

/// What a bars ask buys: the dataset, the schema, the `stype_in` and the symbol spelled under it,
/// for an instrument of `class` (the ask's own: `ES.c.0` names none).
///
/// # Errors
/// [`BrokerageError::Provider`] where no dataset serves the class at `timeframe`.
pub fn bars_target(
    class: InstrumentClass,
    timeframe: Timeframe,
    stype_in: Stype,
    symbol: &str,
) -> Result<(&'static str, &'static str, Stype, String), BrokerageError> {
    Ok((
        bars_dataset(class, timeframe)?,
        bars_schema(class, timeframe)?,
        stype_in,
        stype_in.symbol(class, symbol),
    ))
}

/// Each of `pages`, DBN, through `read`.
fn decode_pages<T>(pages: &[Bytes], read: Read<T>) -> Result<Vec<T>, BrokerageError> {
    let mut rows = Vec::new();
    for page in pages {
        rows.extend(decode(&page[..], read)?);
    }
    Ok(rows)
}

/// `item`'s bars of `timeframe` in `format`'s `pages`, as [`DatabentoClient`]'s bars read answers
/// them: a live read's and a replay's one parse. `now` is the pull's instant, the moment a day not
/// yet fully served is cut at ([`globex_days`], [`et_days`]).
///
/// # Errors
/// A format this does not read, an item no dataset serves, or a body that is not DBN.
pub fn parse_bars(
    format: &str,
    pages: &[Bytes],
    item: &Subject,
    timeframe: Timeframe,
    now: i64,
) -> Result<Vec<OHLCV>, BrokerageError> {
    if format != BARS_FORMAT {
        return Err(BrokerageError::Provider(format!(
            "databento reads no {format}"
        )));
    }
    let (class, _, key) = spelled(item)?;
    if class == InstrumentClass::Option {
        return Ok(fold_trades(&decode_pages(pages, record_of)?, timeframe));
    }
    let bars = decode_pages(pages, bar_of)?;
    Ok(match daily_hours(class, &key, timeframe) {
        None => {
            let mut bars = canonical(bars, timeframe);
            if timeframe == Timeframe::OneHour {
                bars.retain(|bar| hour_in_session(class, &key, bar.time));
            }
            bars
        }
        Some(days) => {
            let hours = canonical(bars, Timeframe::OneHour);
            let days = match days {
                Days::Globex(cal) => globex_days(&hours, cal, now),
                Days::Et => et_days(&hours, now),
            };
            canonical(days, timeframe)
        }
    })
}

/// Whether the hour stamped `time` is inside the session an hour ask is served for: an
/// equity's extended one, 04:00 ET to four hours past the close ([`calendar::extended`]), a
/// future's Globex hours (an hour a session opens inside is its own, as in [`globex_days`]).
fn hour_in_session(class: InstrumentClass, symbol: &str, time: i64) -> bool {
    let Ok(ts) = jiff::Timestamp::from_second(time) else {
        return false;
    };
    match class {
        InstrumentClass::Equity => {
            let date = ts
                .to_zoned_datetime(jiff::tz::TimeZone::get("America/New_York").unwrap())
                .date();
            calendar::extended(SessionCalendar::UsEquities, date)
                .is_some_and(|(from, to)| (from..to).contains(&ts))
        }
        InstrumentClass::Future => SessionCalendar::of_class(class, symbol).is_some_and(|cal| {
            calendar::trade_date(cal, time * 1_000_000).is_some()
                || calendar::trade_date(cal, (time + 3_599) * 1_000_000).is_some()
        }),
        _ => true,
    }
}

/// The refusal of a 1h or 4h ask Databento's clock hours do not answer as Taji's buckets: its
/// `ohlcv-1h` is native for an equity's extended session and a future's Globex hours; any other
/// class or session, and every 4h, is the hub's to fold.
fn hour_tier(
    item: &Subject,
    timeframe: Timeframe,
    session: EquitySession,
) -> Result<(), BrokerageError> {
    if !matches!(timeframe, Timeframe::OneHour | Timeframe::FourHour) {
        return Ok(());
    }
    let native = timeframe == Timeframe::OneHour
        && match item.class() {
            Some(InstrumentClass::Equity) => session == EquitySession::Extended,
            Some(InstrumentClass::Future) => {
                matches!(session, EquitySession::Regular | EquitySession::Extended)
            }
            _ => false,
        };
    if native {
        Ok(())
    } else {
        Err(taji_plugin::vendor::brokerage::unserved_tier(
            timeframe, session,
        ))
    }
}

impl DatabentoClient {
    /// `item`'s bars as the gateway sent them: one `get_range`, bought as the class's
    /// schema ([`bars_target`]) over the span a daily is built from ([`bought_span`]).
    /// `asked` is taken before the ask: an hour ending while it is answered may be no part of it.
    async fn bars_raw(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        asked: i64,
    ) -> Result<Raw, BrokerageError> {
        let (class, stype_in, key) = spelled(item)?;
        let daily = daily_hours(class, &key, timeframe);
        let (dataset, schema, stype_in, symbol) = bars_target(class, timeframe, stype_in, &key)?;
        let (from, to) = bought_span(daily, start, end, asked);
        let (body, request) = self
            .get_range_bytes(dataset, schema, stype_in, &symbol, from, to)
            .await?;
        Ok(Raw {
            format: BARS_FORMAT,
            request: vec![request],
            pages: vec![body],
        })
    }

    /// [`bars_raw`](Self::bars_raw) parsed, a daily built from hours held to `[start, end)`.
    async fn bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> Result<Vec<OHLCV>, BrokerageError> {
        let (class, _, key) = spelled(item)?;
        let asked = taji_plugin::clock::now().as_second();
        let raw = self.bars_raw(item, timeframe, start, end, asked).await?;
        let mut bars = parse_bars(raw.format, &raw.pages, item, timeframe, asked)?;
        if daily_hours(class, &key, timeframe).is_some() {
            bars.retain(|bar| (start..end).contains(&bar.time));
        }
        Ok(bars)
    }
}

impl HistoricalData for DatabentoClient {
    fn get_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> BoxFut<'_, Vec<OHLCV>> {
        self.get_bars_adjusted(item, timeframe, start, end, Adjustment::Raw)
    }

    fn get_bars_adjusted(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> BoxFut<'_, Vec<OHLCV>> {
        self.get_bars_session(
            item,
            timeframe,
            start,
            end,
            adjustment,
            EquitySession::Regular,
        )
    }

    /// `EQUS.MINI`'s minutes carry pre and post trades, so both sessions are
    /// the one tape and the hub cuts it; it is exchange-only, no overnight ATS.
    /// Its hours are native for the extended session alone ([`hour_tier`]).
    fn get_bars_session(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
        session: EquitySession,
    ) -> BoxFut<'_, Vec<OHLCV>> {
        let item = item.clone();
        Box::pin(async move {
            if adjustment != Adjustment::Raw {
                return Err(BrokerageError::Provider(
                    "databento serves raw prices only".into(),
                ));
            }
            hour_tier(&item, timeframe, session)?;
            if !matches!(session, EquitySession::Regular | EquitySession::Extended) {
                return Err(taji_plugin::vendor::brokerage::unserved_session(session));
            }
            self.bars(&item, timeframe, start, end).await
        })
    }

    /// [`get_bars_session`](Self::get_bars_session) as the gateway sent it.
    fn get_bars_session_raw(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Option<RawBars<'_>> {
        let item = item.clone();
        Some(Box::pin(async move {
            if adjustment != Adjustment::Raw {
                return Err(BrokerageError::Provider(
                    "databento serves raw prices only".into(),
                ));
            }
            hour_tier(&item, timeframe, session)?;
            if !matches!(session, EquitySession::Regular | EquitySession::Extended) {
                return Err(taji_plugin::vendor::brokerage::unserved_session(session));
            }
            let asked = taji_plugin::clock::now().as_second();
            self.bars_raw(&item, timeframe, start, end, asked).await
        }))
    }

    fn fetch_cost(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> BoxFut<'_, Decimal> {
        let spelled = spelled(item);
        Box::pin(async move {
            let (class, stype_in, key) = spelled?;
            let now = taji_plugin::clock::now().as_second();
            let (start, end) = bought_span(daily_hours(class, &key, timeframe), start, end, now);
            let (dataset, schema, stype_in, symbol) =
                bars_target(class, timeframe, stype_in, &key)?;
            self.get_cost(dataset, schema, stype_in, &symbol, start, end)
                .await
        })
    }
}

#[cfg(test)]
mod tests {

    fn it(text: &str) -> taji_plugin::vendor::brokerage::Subject {
        text.parse().expect("an item")
    }
    use super::*;

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_plugin::vendor::types::px::from_f64(v).unwrap()
    }

    /// The vendor's client refuses any key not 32 characters long.
    const KEY: &str = "test-databento-key-fake-00000000";
    pub(crate) const LOOPBACK: &[&str] = &["127.0.0.1"];

    /// `key` admitted toward `hosts`, its value a declared reveal.
    pub(crate) fn login(key: &str, hosts: &[&str]) -> Login {
        taji_plugin::vendor::brokerage::egress::Egress::new().admit(
            taji_plugin::vendor::brokerage::egress::Grant {
                plugin: "databento",
                record: "databento",
                identity: &[crate::KEY],
                fields: vec![(crate::KEY, zeroize::Zeroizing::new(key.to_owned()))],
                hosts,
                reveal: &[crate::KEY],
            },
        )
    }

    /// One frame through the vendor's own encoder, then `read`.
    fn through<R: databento::dbn::encode::DbnEncodable, T>(msg: &R, read: Read<T>) -> Option<T> {
        use databento::dbn::encode::EncodeRecord as _;
        let mut frame = Vec::new();
        databento::dbn::encode::dbn::RecordEncoder::new(&mut frame)
            .encode_record(msg)
            .expect("encode");
        let mut decoder = databento::dbn::decode::dbn::RecordDecoder::new(frame.as_slice());
        read(&decoder.decode_ref().expect("decode").expect("a record")).expect("a whole record")
    }

    /// A record whose header claims fewer bytes than its rtype's struct is an error, not a panic.
    #[test]
    fn a_record_shorter_than_its_rtype_is_an_error() {
        use databento::dbn::encode::{EncodeRecord as _, dbn::Encoder};
        use databento::dbn::{Metadata, RecordHeader, rtype};
        let metadata = Metadata::builder()
            .dataset("GLBX.MDP3")
            .schema(Some(Schema::Ohlcv1H))
            .start(0)
            .stype_in(Some(SType::RawSymbol))
            .stype_out(SType::InstrumentId)
            .build();
        let mut body = Vec::new();
        let mut encoder = Encoder::new(&mut body, &metadata).unwrap();
        let start = encoder.get_ref().len();
        let mut msg = OhlcvMsg::default_for_schema(Schema::Ohlcv1H);
        msg.hd = RecordHeader::new::<OhlcvMsg>(rtype::OHLCV_1H, 1, 1, 0);
        encoder.encode_record(&msg).unwrap();
        let short = 40;
        body.truncate(start + short);
        body[start] = (short / 4) as u8;
        assert!(short < std::mem::size_of::<OhlcvMsg>());
        let err = decode(body.as_slice(), bar_of).expect_err("a short record is refused");
        assert!(err.to_string().contains("insufficient length"), "{err}");
    }

    /// A definition with no strike or no expiration is no listed option.
    #[test]
    fn a_definition_without_strike_or_expiration_is_not_listed() {
        use databento::dbn::{RecordHeader, rtype};
        let listed = InstrumentDefMsg {
            hd: RecordHeader::new::<InstrumentDefMsg>(rtype::INSTRUMENT_DEF, 30, 1002, 7),
            expiration: 1_792_108_800_000_000_000,
            strike_price: 340_000_000_000,
            instrument_class: b'C' as std::ffi::c_char,
            ..Default::default()
        };
        let call = through(&listed, definition_of).expect("listed");
        assert_eq!(
            (call.strike_price, call.instrument_id, call.instrument_class),
            (d(340.0), 1002, "C".to_string())
        );
        let unstruck = InstrumentDefMsg {
            strike_price: i64::MAX,
            ..listed.clone()
        };
        assert_eq!(through(&unstruck, definition_of), None);
        let undated = InstrumentDefMsg {
            expiration: u64::MAX,
            ..listed
        };
        assert_eq!(through(&undated, definition_of), None);
    }

    /// The ten futures of Databento's contract-notional page, their records synthetic, then
    /// records it gives no scale: each is listed, its multiplier the dollars of 1.0 of price.
    #[test]
    fn a_futures_multiplier_is_its_contract_size_in_dollars_of_its_price() {
        use databento::dbn::{RecordHeader, rtype};
        const NONE: f64 = f64::NAN;
        const DECIMAL: u8 = u8::MAX;
        // Symbol, contract size, main fraction, tick, tick amount, display factor, multiplier.
        type Row = (&'static str, f64, u8, f64, f64, f64, Option<f64>);
        let table: [Row; 16] = [
            ("ZCZ6", 5_000.0, 8, 0.25, 1.0, 0.01, Some(50.0)),
            ("MZCZ6", 500.0, 8, 0.5, 1.0, 0.01, Some(5.0)),
            ("HEV6", 40_000.0, DECIMAL, 0.025, 0.01, 0.001, Some(400.0)),
            ("ZLZ6", 60_000.0, DECIMAL, 0.01, 0.06, 0.01, Some(600.0)),
            ("ZNZ6", 100_000.0, 32, 0.015625, 0.001, 1.0, Some(1_000.0)),
            ("SIZ6", 5_000.0, DECIMAL, 0.005, 0.005, 0.001, Some(5_000.0)),
            ("GCZ6", 100.0, DECIMAL, 0.1, 1.0, 0.1, Some(100.0)),
            ("CLV6", 1_000.0, DECIMAL, 0.01, 0.1, 0.01, Some(1_000.0)),
            ("ESU6", 50.0, DECIMAL, 0.25, 0.125, 0.01, Some(50.0)),
            (
                "6EU6",
                125_000.0,
                DECIMAL,
                0.00005,
                0.000625,
                0.0001,
                Some(125_000.0),
            ),
            ("no amount", 5_000.0, DECIMAL, 0.25, NONE, 0.01, None),
            ("an amount of 0", 5_000.0, DECIMAL, 0.25, 0.0, 0.01, None),
            (
                "no display factor",
                5_000.0,
                DECIMAL,
                0.25,
                0.125,
                NONE,
                None,
            ),
            ("no size", NONE, DECIMAL, 0.25, 0.125, 0.01, None),
            ("a fraction, no size", NONE, 8, 0.25, 1.0, 0.01, None),
            (
                "20 times the contract",
                50.0,
                DECIMAL,
                0.25,
                2.5,
                0.01,
                None,
            ),
        ];
        let raw = |v: f64| {
            if v.is_nan() {
                i64::MAX
            } else {
                (v * 1e9).round() as i64
            }
        };
        let read = table.map(|(name, size, main_fraction, tick, amount, display, _)| {
            let msg = InstrumentDefMsg {
                hd: RecordHeader::new::<InstrumentDefMsg>(rtype::INSTRUMENT_DEF, 1, 1, 0),
                instrument_class: b'F' as std::ffi::c_char,
                expiration: 1_797_552_000_000_000_000,
                unit_of_measure_qty: raw(size),
                main_fraction,
                min_price_increment: raw(tick),
                min_price_increment_amount: raw(amount),
                display_factor: raw(display),
                ..Default::default()
            };
            let listed = through(&msg, future_definition_of);
            (name, listed.map(|future| future.multiplier))
        });
        assert_eq!(
            read,
            table.map(|(name, .., want)| (name, Some(want.map(d))))
        );
    }

    /// A usage key asking OPRA past its licensed end, as measured 2026-09-24.
    #[test]
    fn a_missing_license_is_the_spans_refusal_not_the_keys() {
        let license = Some("license_not_found_unauthorized");
        let said =
            "A live data license is required to access OPRA.PILLAR data after 2026-09-23T13:30Z.";
        assert!(matches!(
            refused(403, license, said),
            Some(BrokerageError::Refused { status: 403, body }) if body.starts_with("license_not_found_unauthorized: ")
        ));
        assert!(matches!(
            refused(403, None, "{}"),
            Some(BrokerageError::Auth(_))
        ));
        assert!(matches!(
            refused(401, license, said),
            Some(BrokerageError::Auth(_))
        ));
        assert!(matches!(
            refused(422, None, "x"),
            Some(BrokerageError::Refused { status: 422, .. })
        ));
        assert!(refused(500, None, "").is_none());
    }

    #[test]
    fn a_422_resolving_none_of_the_symbols_is_unlisted() {
        let refused = |status, body: &str| BrokerageError::Refused {
            status,
            body: body.into(),
        };
        assert!(unlisted(&refused(
            422,
            "symbology_invalid_request: None of the symbols could be resolved"
        )));
        assert!(!unlisted(&refused(
            422,
            "data_end_after_available_end: the end is after the available end"
        )));
        assert!(!unlisted(&refused(
            400,
            "None of the symbols could be resolved"
        )));
    }

    #[test]
    fn only_a_422_naming_the_size_limit_submits_a_job() {
        let refused = |status, body: &str| BrokerageError::Refused {
            status,
            body: body.into(),
        };
        assert!(oversize(&refused(
            422,
            "Request size exceeds the limit; use batch download"
        )));
        assert!(!oversize(&refused(
            422,
            "data_end_after_available_end: the end is after the available end"
        )));
        assert!(!oversize(&refused(400, "size")));
        assert!(!oversize(&BrokerageError::Auth(
            "databento refused the key".into()
        )));
    }

    fn bar(time: i64, o: f64, h: f64, l: f64, c: f64, v: f64) -> OHLCV {
        OHLCV {
            time,
            open: d(o),
            high: d(h),
            low: d(l),
            close: d(c),
            volume: d(v),
            vwap: None,
            ..OHLCV::default()
        }
    }

    /// A 1e-9 fixed-point price reads exactly, past f64's 15 digits; volume
    /// is the vendor's `u64`, so never fractional.
    #[test]
    fn a_fixed_price_is_exact() {
        assert_eq!(
            fixed(100_000_000_012_345_678)
                .map(|p| p.to_string())
                .as_deref(),
            Some("100000000.012345678")
        );
        assert_eq!(
            fixed(300_000_000).map(|p| p.to_string()).as_deref(),
            Some("0.3")
        );
        assert_eq!(fixed(i64::MAX), None);
    }

    /// 2026-09-15 00:00Z, a Tuesday in EDT.
    const TUESDAY: i64 = 1_789_430_400;

    /// A flat-ish hour `h` hours from [`TUESDAY`]'s midnight, priced off `c`.
    fn hour(h: i64, c: f64) -> OHLCV {
        bar(TUESDAY + h * 3_600, c, c + 1.0, c - 1.0, c, 10.0)
    }

    /// A future's day is its Globex session's hours: ES's from Monday's 18:00
    /// EDT hour through Tuesday's 16:00 one is Tuesday's, the 18:00 hour
    /// Wednesday's, the 17:00 one, inside the halt, no day's; bitcoin's 17:00
    /// hour, holding its 17:02 open, the next day's.
    #[test]
    fn a_futures_day_is_its_globex_sessions_hours() {
        let hours: Vec<OHLCV> = (-2..=22).map(|h| hour(h, 100.0 + h as f64)).collect();
        let later = i64::MAX;
        let es = globex_days(&hours, SessionCalendar::CmeEquityIndexFutures, later);
        assert_eq!(
            es,
            [
                bar(TUESDAY, 98.0, 121.0, 97.0, 120.0, 230.0),
                bar(TUESDAY + 86_400, 122.0, 123.0, 121.0, 122.0, 10.0),
            ]
        );
        let btc = globex_days(&hours[22..], SessionCalendar::CmeCrypto, later);
        assert_eq!(
            btc,
            [
                bar(TUESDAY, 120.0, 121.0, 119.0, 120.0, 10.0),
                bar(TUESDAY + 86_400, 121.0, 123.0, 120.0, 122.0, 20.0),
            ]
        );
    }

    /// A day whose closing hour the vendor has not served yet is none: ZC's
    /// Tuesday, opened Monday 20:00 EDT and closed 14:20, read at 14:30 is no
    /// day, at 15:01, past its 14:00 hour's end, Tuesday's.
    #[test]
    fn a_day_before_its_closing_hour_ends_is_none() {
        let hours: Vec<OHLCV> = (0..=18).map(|h| hour(h, 100.0)).collect();
        let zc = |now| globex_days(&hours, SessionCalendar::CmeGrains, now);
        assert_eq!(zc(TUESDAY + 18 * 3_600 + 1_800), []);
        let days: Vec<i64> = zc(TUESDAY + 19 * 3_600 + 60)
            .iter()
            .map(|d| d.time)
            .collect();
        assert_eq!(days, [TUESDAY]);
    }

    /// `hours` as the gateway streams `GLBX.MDP3` `ohlcv-1h`.
    fn hours_dbn(hours: &[OHLCV]) -> Vec<u8> {
        ohlcv_dbn(Schema::Ohlcv1H, databento::dbn::rtype::OHLCV_1H, hours)
    }

    /// `bars` as the gateway streams `schema`'s records, `rtype` their header's.
    fn ohlcv_dbn(schema: Schema, rtype: u8, hours: &[OHLCV]) -> Vec<u8> {
        use databento::dbn::encode::{EncodeRecord as _, dbn::Encoder};
        use databento::dbn::{Metadata, RecordHeader};
        let metadata = Metadata::builder()
            .dataset("GLBX.MDP3")
            .schema(Some(schema))
            .start(0)
            .stype_in(Some(SType::RawSymbol))
            .stype_out(SType::InstrumentId)
            .build();
        let nanos = |px: Decimal| (px * Decimal::from(1_000_000_000)).try_into().unwrap();
        let mut out = Vec::new();
        let mut encoder = Encoder::new(&mut out, &metadata).unwrap();
        for h in hours {
            let ts = u64::try_from(h.time).unwrap() * 1_000_000_000;
            let msg = OhlcvMsg {
                hd: RecordHeader::new::<OhlcvMsg>(rtype, 1, 1, ts),
                open: nanos(h.open),
                high: nanos(h.high),
                low: nanos(h.low),
                close: nanos(h.close),
                volume: h.volume.try_into().unwrap(),
            };
            encoder.encode_record(&msg).unwrap();
        }
        zstd(&out)
    }

    /// An `ohlcv` record states OHLCV alone; a bar folded off an option's prints
    /// states their `vwap`.
    #[test]
    fn each_classs_bars_fill_what_facts_declares() {
        use crate::source::tests::holds;
        use taji_plugin::vendor::brokerage::DataProduct::Bars;
        let pages = [Bytes::from(hours_dbn(&[hour(7, 90.0), hour(8, 100.0)]))];
        for item in [
            "equity:AAPL",
            "future:ESZ26",
            "index:SPX",
            "future_option:ESZ26 C7800",
        ] {
            let item = it(item);
            let bars = parse_bars(BARS_FORMAT, &pages, &item, Timeframe::OneMinute, 0).unwrap();
            assert_eq!(bars.len(), 2, "{item}");
            holds(item.class().unwrap(), Bars, &bars);
        }
        let print = |ns: i64, price: f64, size: u64| Record {
            ts_recv_ns: ns,
            ts_event_ns: ns,
            publisher_id: 1,
            instrument_id: 1,
            action: "T".into(),
            side: "N".into(),
            depth: None,
            price: Some(d(price)),
            size,
            flags: 0,
            sequence: None,
            levels: Vec::new(),
        };
        let bars = fold_trades(
            &[
                print(TUESDAY * 1_000_000_000, 1.5, 2),
                print(TUESDAY * 1_000_000_000 + 1, 2.0, 1),
            ],
            Timeframe::OneMinute,
        );
        assert_eq!(bars.len(), 1);
        holds(InstrumentClass::Option, Bars, &bars);
    }

    /// A future option's D is its Globex day's hours, as its future's, under its
    /// one-digit-year, spaced spelling (`ESZ6 C7800` resolved 2026-10-31).
    #[tokio::test]
    async fn a_future_options_daily_is_bought_as_its_sessions_hours() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        let server = MockServer::start().await;
        Mock::given(matchers::path("/v0/timeseries.get_range"))
            .and(matchers::body_string_contains("dataset=GLBX.MDP3"))
            .and(matchers::body_string_contains("symbols=ESZ6+C7800"))
            .and(matchers::body_string_contains("stype_in=raw_symbol"))
            .and(matchers::body_string_contains("schema=ohlcv-1h"))
            .and(matchers::body_string_contains("start=1789423200000000000"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_bytes(hours_dbn(&[hour(-2, 100.0), hour(20, 110.0)])),
            )
            .expect(1)
            .mount(&server)
            .await;
        let (client, item) = (at(&server, KEY), it("future_option:ESZ26 C7800"));
        assert_eq!(
            client
                .get_bars(&item, Timeframe::Daily, TUESDAY, TUESDAY + 86_400)
                .await
                .unwrap(),
            [bar(TUESDAY, 100.0, 111.0, 99.0, 110.0, 20.0)]
        );
    }

    /// Unbilled calls only (`symbology.resolve`, `metadata.get_cost`), key from
    /// `DATABENTO_API_KEY`: the spellings resolve and the asks price. Run with
    /// `cargo test -p taji-databento -- --ignored live_`.
    #[tokio::test]
    #[ignore = "needs DATABENTO_API_KEY"]
    async fn live_the_new_classes_resolve_and_price() {
        let client = DatabentoClient::new(login(
            &std::env::var("DATABENTO_API_KEY").expect("a key"),
            HOSTS,
        ));
        let day = jiff::civil::date(2026, 10, 28);
        let (from, to) = (day, day.tomorrow().unwrap());
        for (dataset, class, key) in [
            ("DBIX.CORE", InstrumentClass::Index, "$SPX"),
            ("GLBX.MDP3", InstrumentClass::FutureOption, "ESZ26 C7800"),
        ] {
            let symbol = raw_symbol(class, key);
            let found = client
                .resolve(dataset, &symbol, Stype::RawSymbol, from, to)
                .await
                .unwrap();
            assert!(!found.is_empty(), "{symbol} on {dataset}");
        }
        let (start, end) = (1_793_145_600, 1_793_145_600 + 86_400);
        for item in ["index:SPX", "future_option:ESZ26 C7800"] {
            for timeframe in [Timeframe::OneMinute, Timeframe::Daily] {
                let cost = client
                    .fetch_cost(&it(item), timeframe, start, end)
                    .await
                    .unwrap();
                assert!(cost > Decimal::ZERO, "{item} {timeframe}");
            }
        }
    }

    #[test]
    fn each_class_is_spelled_as_its_dataset_reads_it() {
        use InstrumentClass::{Equity, Future, Option};
        assert_eq!(
            raw_symbol(Option, "AAPL260925C00340000"),
            "AAPL  260925C00340000"
        );
        assert_eq!(
            raw_symbol(Option, "AAPL  260925C00340000"),
            "AAPL  260925C00340000"
        );
        assert_eq!(raw_symbol(Future, "ESZ26"), "ESZ6");
        assert_eq!(raw_symbol(Future, "MNQZ26"), "MNQZ6");
        assert_eq!(raw_symbol(Future, "ESZ6"), "ESZ6");
        assert_eq!(raw_symbol(Equity, "AAPL"), "AAPL");
    }

    /// `ESZ6 C7800` resolved on `GLBX.MDP3` and `SPX` on `DBIX.CORE`
    /// (`symbology.resolve`, 2026-10-31); `ESZ26 C7800`, `ESZ6C7800` and `$SPX` did not.
    #[test]
    fn a_future_option_keeps_its_space_and_an_index_loses_its_dollar() {
        use InstrumentClass::{FutureOption, Index};
        assert_eq!(raw_symbol(FutureOption, "ESZ26 C7800"), "ESZ6 C7800");
        assert_eq!(raw_symbol(FutureOption, "NQZ26 C30750"), "NQZ6 C30750");
        assert_eq!(raw_symbol(FutureOption, "NQZ6 C30750"), "NQZ6 C30750");
        assert_eq!(raw_symbol(FutureOption, " ESZ26  P7800 "), "ESZ6 P7800");
        assert_eq!(raw_symbol(Index, "$SPX"), "SPX");
        assert_eq!(raw_symbol(Index, "VIX"), "VIX");
        assert_eq!(
            spell(&it("future_option:ESZ26 C7800")),
            Some((Stype::RawSymbol, "ESZ6 C7800".into()))
        );
        assert_eq!(
            spell(&it("index:SPX")),
            Some((Stype::RawSymbol, "SPX".into()))
        );
    }

    #[test]
    fn an_index_is_bought_off_dbix_core_and_a_future_option_off_globex() {
        use InstrumentClass::{FutureOption, Index};
        let (minute, daily) = (Timeframe::OneMinute, Timeframe::Daily);
        assert_eq!(bars_dataset(Index, minute).unwrap(), "DBIX.CORE");
        assert_eq!(bars_dataset(Index, daily).unwrap(), "DBIX.CORE");
        assert_eq!(bars_dataset(FutureOption, minute).unwrap(), "GLBX.MDP3");
        assert_eq!(bars_dataset(FutureOption, daily).unwrap(), "GLBX.MDP3");
        assert_eq!(bars_schema(Index, minute).unwrap(), "ohlcv-1m");
        assert_eq!(bars_schema(Index, daily).unwrap(), "ohlcv-1h");
        assert_eq!(bars_schema(FutureOption, minute).unwrap(), "ohlcv-1m");
        assert_eq!(bars_schema(FutureOption, daily).unwrap(), "ohlcv-1h");
        assert!(bars_dataset(InstrumentClass::Forex, minute).is_err());
    }

    /// 2026-09-15 is EDT: the New York date Tuesday runs from 04:00Z to
    /// Wednesday's 04:00Z, so the evening hours past the UTC midnight are Tuesday's.
    #[test]
    fn an_index_day_is_its_new_york_dates_hours() {
        let hours: Vec<OHLCV> = [0, 3, 4, 13, 20, 24, 27, 28]
            .into_iter()
            .map(|h| hour(h, 100.0 + h as f64))
            .collect();
        let monday = bar(TUESDAY - 86_400, 100.0, 104.0, 99.0, 103.0, 20.0);
        let tuesday = bar(TUESDAY, 104.0, 128.0, 103.0, 127.0, 50.0);
        let wednesday = bar(TUESDAY + 86_400, 128.0, 129.0, 127.0, 128.0, 10.0);
        let ended = TUESDAY + 28 * 3_600;
        assert_eq!(
            et_days(&hours, i64::MAX),
            [monday, tuesday, wednesday],
            "stamped at UTC midnight"
        );
        // A date not over is none; Tuesday ends with Wednesday's 04:00Z hour.
        assert_eq!(et_days(&hours, ended - 1), [monday]);
        assert_eq!(et_days(&hours, ended), [monday, tuesday]);
        // EST: January's New York date starts at 05:00Z.
        let january = 1_768_435_200; // 2026-01-15T00:00Z
        let winter = [4, 5]
            .map(|h| bar(january + h * 3_600, 1.0, 2.0, 0.5, 1.5, 1.0))
            .to_vec();
        let days = et_days(&winter, i64::MAX);
        assert_eq!(
            days.iter().map(|d| d.time).collect::<Vec<_>>(),
            [january - 86_400, january]
        );
    }

    #[test]
    fn a_dated_future_is_bought_off_globex_in_its_one_digit_year() {
        let class = InstrumentClass::of_symbol("ESZ26");
        let minute = Timeframe::OneMinute;
        assert_eq!(bars_dataset(class, minute).unwrap(), "GLBX.MDP3");
        assert_eq!(bars_dataset(class, Timeframe::Daily).unwrap(), "GLBX.MDP3");
        assert_eq!(raw_symbol(class, "ESZ26"), "ESZ6");
        assert_eq!(
            bars_dataset(InstrumentClass::Equity, minute).unwrap(),
            DATASET
        );
        assert_eq!(
            bars_dataset(InstrumentClass::Equity, Timeframe::Daily).unwrap(),
            "EQUS.SUMMARY"
        );
        for class in [InstrumentClass::Crypto, InstrumentClass::Forex] {
            assert!(bars_dataset(class, minute).is_err(), "{class:?}");
        }
    }

    #[test]
    fn an_option_is_bought_as_trades() {
        use InstrumentClass::{Equity, Option};
        assert_eq!(bars_schema(Option, Timeframe::OneMinute).unwrap(), "trades");
        assert_eq!(
            bars_schema(Equity, Timeframe::OneMinute).unwrap(),
            "ohlcv-1m"
        );
        assert!(bars_schema(Option, Timeframe::FiveMinute).is_err());
        assert_eq!(
            bars_dataset(Option, Timeframe::OneMinute).unwrap(),
            "OPRA.PILLAR"
        );
    }

    /// A continuous ask buys off the class it declares, under its own
    /// `stype_in` and roll letters, never the raw symbol's guess.
    #[test]
    fn a_continuous_bars_ask_is_bought_as_continuous() {
        let minute = Timeframe::OneMinute;
        assert_eq!(
            bars_target(InstrumentClass::Future, minute, Stype::Continuous, "ES.C.0").unwrap(),
            (
                "GLBX.MDP3",
                "ohlcv-1m",
                Stype::Continuous,
                "ES.c.0".to_string()
            )
        );
        assert_eq!(
            bars_target(InstrumentClass::Future, minute, Stype::RawSymbol, "ESZ26").unwrap(),
            (
                "GLBX.MDP3",
                "ohlcv-1m",
                Stype::RawSymbol,
                "ESZ6".to_string()
            )
        );
    }

    #[test]
    fn each_stype_in_is_the_vendors_and_spells_its_symbol() {
        for stype_in in Stype::ALL {
            assert_eq!(stype_in.vendor().as_str(), stype_in.as_str());
        }
        let future = InstrumentClass::Future;
        assert_eq!(Stype::Continuous.symbol(future, "ES.C.0"), "ES.c.0");
        assert_eq!(Stype::Parent.symbol(future, "ES.FUT"), "ES.FUT");
        assert_eq!(Stype::RawSymbol.symbol(future, "ESZ26"), "ESZ6");
    }

    #[test]
    fn schema_maps_1s_1m_1h_and_daily() {
        assert_eq!(
            DatabentoClient::schema(Timeframe::OneSecond).unwrap(),
            "ohlcv-1s"
        );
        assert_eq!(
            DatabentoClient::schema(Timeframe::OneMinute).unwrap(),
            "ohlcv-1m"
        );
        assert_eq!(
            DatabentoClient::schema(Timeframe::OneHour).unwrap(),
            "ohlcv-1h"
        );
        assert!(DatabentoClient::schema(Timeframe::FourHour).is_err());
        assert_eq!(
            DatabentoClient::schema(Timeframe::Daily).unwrap(),
            "ohlcv-1d"
        );
        assert!(DatabentoClient::schema(Timeframe::FiveMinute).is_err());
    }

    /// A 1 s ask is bought as `ohlcv-1s` and read as its records; an option's seconds
    /// are refused, its bars being folded off prints by the minute.
    #[tokio::test]
    async fn a_one_second_ask_is_bought_as_ohlcv_1s() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        let server = MockServer::start().await;
        let bars = [
            bar(TUESDAY, 100.0, 101.0, 99.0, 100.5, 7.0),
            bar(TUESDAY + 3, 100.5, 100.5, 100.0, 100.0, 2.0),
        ];
        Mock::given(matchers::path("/v0/timeseries.get_range"))
            .and(matchers::body_string_contains("dataset=EQUS.MINI"))
            .and(matchers::body_string_contains("schema=ohlcv-1s"))
            .and(matchers::body_string_contains("symbols=AAPL"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(ohlcv_dbn(
                Schema::Ohlcv1S,
                databento::dbn::rtype::OHLCV_1S,
                &bars,
            )))
            .expect(1)
            .mount(&server)
            .await;
        let client = at(&server, KEY);
        assert_eq!(
            client
                .get_bars(
                    &it("equity:AAPL"),
                    Timeframe::OneSecond,
                    TUESDAY,
                    TUESDAY + 10
                )
                .await
                .unwrap(),
            bars
        );
        let option = it("option:AAPL260925C00340000");
        let refused = client
            .get_bars(&option, Timeframe::OneSecond, TUESDAY, TUESDAY + 10)
            .await;
        assert!(refused.is_err(), "{refused:?}");
    }

    /// An equity's extended 1h is bought as `EQUS.MINI` `ohlcv-1h`; the hours before 04:00 ET and
    /// from 20:00 ET (the vendor's tape holds them) are no part of the session.
    #[tokio::test]
    async fn an_equitys_extended_hour_is_native_and_cut_to_its_session() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        let server = MockServer::start().await;
        Mock::given(matchers::path("/v0/timeseries.get_range"))
            .and(matchers::body_string_contains("dataset=EQUS.MINI"))
            .and(matchers::body_string_contains("schema=ohlcv-1h"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(hours_dbn(&[
                hour(7, 90.0),
                hour(8, 100.0),
                hour(13, 101.0),
                hour(23, 102.0),
                hour(24, 103.0),
            ])))
            .expect(2)
            .mount(&server)
            .await;
        let (client, aapl) = (at(&server, KEY), it("equity:AAPL"));
        let (from, to) = (TUESDAY, TUESDAY + 86_400 + 3_600);
        let bars = client
            .get_bars_session(
                &aapl,
                Timeframe::OneHour,
                from,
                to,
                Adjustment::Raw,
                EquitySession::Extended,
            )
            .await
            .unwrap();
        let times: Vec<i64> = bars.iter().map(|b| b.time - TUESDAY).collect();
        assert_eq!(times, [8 * 3_600, 13 * 3_600, 23 * 3_600]);
        assert_eq!(bars[0], hour(8, 100.0));

        let raw = client
            .get_bars_session_raw(
                &aapl,
                Timeframe::OneHour,
                from,
                to,
                Adjustment::Raw,
                EquitySession::Extended,
            )
            .expect("a raw read")
            .await
            .unwrap();
        assert_eq!(raw.request[0]["params"]["schema"], "ohlcv-1h");
        assert_eq!(
            parse_bars(raw.format, &raw.pages, &aapl, Timeframe::OneHour, 0).unwrap(),
            bars
        );
    }

    /// A future's 1h is `GLBX.MDP3` `ohlcv-1h` as given; the 17:00 ET hour, inside the halt,
    /// and the weekend's hours are outside Globex.
    #[tokio::test]
    async fn a_futures_hour_is_native_and_cut_to_globex_hours() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        let server = MockServer::start().await;
        Mock::given(matchers::path("/v0/timeseries.get_range"))
            .and(matchers::body_string_contains("dataset=GLBX.MDP3"))
            .and(matchers::body_string_contains("schema=ohlcv-1h"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(hours_dbn(&[
                hour(-2, 100.0),
                hour(20, 110.0),
                hour(21, 999.0),
                hour(22, 120.0),
            ])))
            .expect(2)
            .mount(&server)
            .await;
        let (client, es) = (at(&server, KEY), it("future:ESZ26"));
        for session in [EquitySession::Regular, EquitySession::Extended] {
            let bars = client
                .get_bars_session(
                    &es,
                    Timeframe::OneHour,
                    TUESDAY - 7_200,
                    TUESDAY + 86_400,
                    Adjustment::Raw,
                    session,
                )
                .await
                .unwrap();
            assert_eq!(
                bars,
                [hour(-2, 100.0), hour(20, 110.0), hour(22, 120.0)],
                "{session:?}"
            );
        }
    }

    /// Every other 1h ask and every 4h one is the hub's to fold: refused before any request.
    #[tokio::test]
    async fn every_other_hour_ask_and_every_4h_is_refused_unsent() {
        let server = wiremock::MockServer::start().await;
        let client = at(&server, KEY);
        let (from, to) = (TUESDAY, TUESDAY + 86_400);
        let folded = |err: BrokerageError| {
            assert!(
                matches!(&err, BrokerageError::Unsupported(m) if m.contains("fold from 30m")),
                "{err:?}"
            );
        };
        let sessions = [
            EquitySession::Regular,
            EquitySession::Extended,
            EquitySession::H24,
            EquitySession::Pre,
            EquitySession::Post,
        ];
        for session in sessions {
            for item in ["equity:AAPL", "future:ESZ26"] {
                let (item, tf) = (it(item), Timeframe::FourHour);
                let ask = client.get_bars_session(&item, tf, from, to, Adjustment::Raw, session);
                folded(ask.await.unwrap_err());
                let raw =
                    client.get_bars_session_raw(&item, tf, from, to, Adjustment::Raw, session);
                folded(raw.expect("a raw read").await.unwrap_err());
            }
            for item in [
                "index:SPX",
                "future_option:ESZ26 C7800",
                "option:AAPL260925C00340000",
            ] {
                let ask = client.get_bars_session(
                    &it(item),
                    Timeframe::OneHour,
                    from,
                    to,
                    Adjustment::Raw,
                    session,
                );
                folded(ask.await.unwrap_err());
            }
            if session != EquitySession::Extended {
                let ask = client.get_bars_session(
                    &it("equity:AAPL"),
                    Timeframe::OneHour,
                    from,
                    to,
                    Adjustment::Raw,
                    session,
                );
                folded(ask.await.unwrap_err());
            }
            if !matches!(session, EquitySession::Regular | EquitySession::Extended) {
                let raw = client.get_bars_session_raw(
                    &it("future:ESZ26"),
                    Timeframe::OneHour,
                    from,
                    to,
                    Adjustment::Raw,
                    session,
                );
                folded(raw.expect("a raw read").await.unwrap_err());
            }
        }
        folded(
            client
                .get_bars(&it("equity:AAPL"), Timeframe::OneHour, from, to)
                .await
                .unwrap_err(),
        );
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[test]
    fn debug_hides_the_key() {
        let client = DatabentoClient::new(login(KEY, LOOPBACK));
        assert!(!format!("{client:?}").contains("FAKEKEY"));
    }

    #[tokio::test]
    async fn adjusted_basis_is_refused_before_any_request() {
        let client = DatabentoClient::new(login(KEY, LOOPBACK));
        let err = client
            .get_bars_adjusted(
                &it("equity:AAPL"),
                Timeframe::Daily,
                0,
                86_400,
                Adjustment::SplitSpinoff,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::Provider(ref m) if m.contains("raw prices only")));
    }

    /// A key the vendor's client refuses to send is the key's refusal, and
    /// nothing reaches the vendor.
    #[tokio::test]
    async fn a_malformed_key_is_refused_unsent() {
        let server = wiremock::MockServer::start().await;
        let client = at(&server, "db-FAKE-0000");
        assert!(matches!(
            client.list_datasets().await,
            Err(BrokerageError::Auth(words)) if words.contains("32")
        ));
        assert!(server.received_requests().await.unwrap().is_empty());
        // A client that did not build for any other reason is not the key's fault.
        assert!(matches!(
            DatabentoClient::at(login(KEY, LOOPBACK), "not a url")
                .list_datasets()
                .await,
            Err(BrokerageError::Provider(_))
        ));
    }

    /// A login whose grant declared no reveal builds no vendor client: every
    /// call answers the `Provider` refusal, never the key's `Auth`, unsent.
    #[tokio::test]
    async fn a_refused_reveal_is_the_providers_refusal() {
        let server = wiremock::MockServer::start().await;
        let (_, undeclared) = taji_plugin::vendor::brokerage::egress::harness::fixed(
            "databento",
            &["key"],
            &[("key", KEY)],
        );
        let answer = DatabentoClient::at(undeclared, &server.uri())
            .list_datasets()
            .await;
        assert!(
            matches!(&answer, Err(BrokerageError::Provider(why)) if why.contains("not a declared reveal")),
            "{answer:?}"
        );
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    fn at(server: &wiremock::MockServer, key: &str) -> DatabentoClient {
        DatabentoClient::at(login(key, LOOPBACK), &server.uri())
    }

    /// `body` zstd-compressed, as the gateway streams DBN.
    pub(crate) fn zstd(body: &[u8]) -> Vec<u8> {
        use std::io::Write as _;
        let mut out = Vec::new();
        let mut writer =
            databento::dbn::encode::DynWriter::new(&mut out, databento::dbn::Compression::Zstd)
                .unwrap();
        writer.write_all(body).unwrap();
        writer.finish().unwrap();
        drop(writer);
        out
    }

    /// A refused `get_range` is the vendor's words, as the vendor's client read them.
    #[tokio::test]
    async fn a_refused_get_range_is_the_vendors_words() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        let server = MockServer::start().await;
        let body = r#"{"detail":{"case":"data_start_before_available_start","message":"start before the dataset begins","docs":"https://databento.com/docs","payload":null}}"#;
        Mock::given(matchers::path("/v0/timeseries.get_range"))
            .respond_with(ResponseTemplate::new(422).set_body_string(body))
            .mount(&server)
            .await;
        let bars = at(&server, KEY)
            .get_bars(&it("equity:AAPL"), Timeframe::Daily, 0, 86_400)
            .await;
        assert!(
            matches!(&bars, Err(BrokerageError::Refused { status: 422, body })
                if body == "data_start_before_available_start: start before the dataset begins"),
            "{bars:?}"
        );
    }

    /// A cost the gateway writes as `0.105` is the decimal `0.105`, not a double's neighbour.
    #[tokio::test]
    async fn a_cost_keeps_the_vendors_digits() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        let server = MockServer::start().await;
        Mock::given(matchers::path("/v0/metadata.get_cost"))
            .respond_with(ResponseTemplate::new(200).set_body_string("0.105"))
            .mount(&server)
            .await;
        let usd = at(&server, KEY)
            .fetch_cost(
                &it("equity:AAPL"),
                Timeframe::Daily,
                SUMMARY_START,
                SUMMARY_START + 86_400,
            )
            .await
            .unwrap();
        assert_eq!(usd.to_string(), "0.105");
    }

    /// A wrong key's answer, as measured 2026-09-24, is the key's refusal in
    /// the vendor's words.
    #[tokio::test]
    async fn a_wrong_key_is_refused_in_the_vendors_words() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        let server = MockServer::start().await;
        let wrong = r#"{"detail":{"case":"auth_authentication_failed","message":"Authentication failed.","status_code":401,"docs":"https://databento.com/docs/portal/api-keys","payload":null}}"#;
        Mock::given(matchers::path("/v0/metadata.get_cost"))
            .respond_with(ResponseTemplate::new(401).set_body_string(wrong))
            .mount(&server)
            .await;
        let priced = at(&server, KEY)
            .fetch_cost(
                &it("equity:AAPL"),
                Timeframe::Daily,
                SUMMARY_START,
                SUMMARY_START + 86_400,
            )
            .await;
        assert!(
            matches!(&priced, Err(BrokerageError::Auth(words)) if words == "Authentication failed."),
            "{priced:?}"
        );
        assert_eq!(words(wrong), "Authentication failed.");
        assert_eq!(
            words(r#"{"detail":"Not authenticated"}"#),
            "Not authenticated"
        );
        assert_eq!(words(" bad gateway \n"), "bad gateway");
    }

    /// The gateway clients of a process share one set: a refusal on one refuses the next.
    #[test]
    fn gateway_clients_share_their_budgets_and_a_mock_servers_client_does_not() {
        let budget = |client: &DatabentoClient| client.families.of("metadata.get_cost").clone();
        let gateway = budget(&DatabentoClient::new(login(KEY, LOOPBACK)));
        let same = std::sync::Arc::ptr_eq;
        assert!(same(
            &gateway,
            &budget(&DatabentoClient::new(login(KEY, LOOPBACK)))
        ));
        let mock = || {
            budget(&DatabentoClient::at(
                login(KEY, LOOPBACK),
                "http://127.0.0.1:1",
            ))
        };
        assert!(!same(&gateway, &mock()));
        assert!(!same(&mock(), &mock()));
    }

    #[tokio::test]
    async fn a_429_is_rate_limited_and_holds_its_family() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        let server = MockServer::start().await;
        Mock::given(matchers::path("/v0/batch.list_jobs"))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "7"))
            .expect(1)
            .mount(&server)
            .await;
        let client = at(&server, KEY);
        assert!(matches!(
            client.list_jobs().await,
            Err(BrokerageError::RateLimited {
                retry_after_ms: 60_000
            })
        ));
        assert!(matches!(
            client.list_jobs().await,
            Err(BrokerageError::RateLimited { retry_after_ms }) if retry_after_ms > 0
        ));
    }

    #[test]
    fn family_names_every_endpoint_the_client_calls() {
        for (endpoint, name) in [
            ("timeseries.get_range", "databento timeseries"),
            ("symbology.resolve", "databento symbology"),
            ("metadata.get_cost", "databento metadata"),
            ("metadata.list_datasets", "databento metadata"),
            ("metadata.get_dataset_range", "databento metadata"),
            ("batch.list_jobs", "databento batch-list"),
            ("batch.get_job_details", "databento batch-list"),
            ("batch.submit_job", "databento batch-submit"),
            ("batch.list_files", "databento batch-files"),
            ("batch download", "databento batch-files"),
        ] {
            assert_eq!(
                ratelimit::Families::own().of(endpoint).name(),
                name,
                "{endpoint}"
            );
        }
    }

    /// A resolve form's `symbols`, which are digits alone here.
    fn asked(body: &[u8]) -> Vec<String> {
        let body = String::from_utf8_lossy(body);
        let symbols = body
            .split('&')
            .find_map(|pair| pair.strip_prefix("symbols="))
            .unwrap();
        symbols.split("%2C").map(str::to_string).collect()
    }

    #[tokio::test]
    async fn resolve_splits_ids_past_two_thousand() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        let server = MockServer::start().await;
        let ids: Vec<String> = (0..2001).map(|i| i.to_string()).collect();
        let intervals: Vec<serde_json::Value> = ids
            .iter()
            .map(|id| serde_json::json!({"s": id, "d0": "2026-09-01", "d1": "2026-09-02"}))
            .collect();
        Mock::given(matchers::path("/v0/symbology.resolve"))
            .and(matchers::body_string_contains("stype_out=instrument_id"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"result": {"ES.c.0": intervals}, "partial": [], "not_found": []}),
            ))
            .mount(&server)
            .await;
        Mock::given(matchers::path("/v0/symbology.resolve"))
            .and(matchers::body_string_contains("stype_out=raw_symbol"))
            .respond_with(|req: &wiremock::Request| {
                let result: serde_json::Map<String, serde_json::Value> = asked(&req.body)
                    .into_iter()
                    .map(|id| {
                        let name = format!("C{id}");
                        (
                            id.to_string(),
                            serde_json::json!([{"s": name, "d0": "2026-09-01", "d1": "2026-09-02"}]),
                        )
                    })
                    .collect();
                ResponseTemplate::new(200).set_body_json(
                    serde_json::json!({ "result": result, "partial": [], "not_found": [] }),
                )
            })
            .mount(&server)
            .await;
        let day = |s: &str| s.parse::<jiff::civil::Date>().unwrap();
        let contracts = at(&server, KEY)
            .resolve(
                "GLBX.MDP3",
                "ES.c.0",
                Stype::Continuous,
                day("2026-09-01"),
                day("2026-09-02"),
            )
            .await
            .unwrap();
        let asks: Vec<usize> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| String::from_utf8_lossy(&r.body).contains("stype_out=raw_symbol"))
            .map(|r| asked(&r.body).len())
            .collect();
        assert_eq!(asks, [2000, 1]);
        assert_eq!(contracts.len(), 2001);
        assert!(
            contracts
                .iter()
                .all(|c| c.raw_symbol.as_deref() == Some(format!("C{}", c.instrument_id).as_str()))
        );
    }

    #[tokio::test]
    async fn stalled_historical_and_stream_calls_time_out() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        let server = MockServer::start().await;
        Mock::given(matchers::path("/v0/metadata.list_datasets"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(500))
                    .set_body_json(serde_json::json!(["EQUS.MINI"])),
            )
            .mount(&server)
            .await;
        Mock::given(matchers::path("/v0/timeseries.get_range"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(500))
                    .set_body_bytes(Vec::<u8>::new()),
            )
            .mount(&server)
            .await;
        let client = DatabentoClient::at_with_timeout(
            login(KEY, &["127.0.0.1"]),
            &server.uri(),
            Duration::from_millis(100),
        );
        let meta = client.list_datasets().await;
        assert!(
            matches!(meta, Err(BrokerageError::Network(_))),
            "expected Network timeout on metadata call, got {meta:?}"
        );
        let range = client
            .get_range_bytes(
                "EQUS.MINI",
                "ohlcv-1m",
                Stype::RawSymbol,
                "AAPL",
                1_700_000_000,
                1_700_000_060,
            )
            .await;
        assert!(
            matches!(range, Err(BrokerageError::Network(_))),
            "expected Network timeout on get_range call, got {range:?}"
        );
    }
}
