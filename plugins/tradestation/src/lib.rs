//! TradeStation WebAPI v3: market data, account reads, and equity, option and futures orders.
//!
//! # What this crate is for
//!
//! It is the vendor seam: callers above it consume bars and quotes in Taji's
//! open-stamp convention and never see a TradeStation field, a TradeStation
//! timestamp convention, or a TradeStation framing detail. Everything
//! vendor-shaped is converted here, once, at a seam that is pinned by test.
//!
//! # v3, plus four v2 paths
//!
//! The v2 generation is deprecated. The only v2 paths this crate builds are the
//! four in [`v2::V2_PREFIXES`] (symbol search, suggest, tick bars, symbol
//! lists), which v3
//! has no counterpart for; `tests/no_v2.rs` asserts no other file spells one.
//!
//! # The four vendor behaviors this crate exists to absorb
//!
//! Each was measured, not assumed. Each module names the
//! measurement behind its rules.
//!
//! 1. **Stamp convention.** TradeStation close-stamps bars; Taji
//!    open-stamps them. [`stamp`] converts at the seam, in both directions,
//!    because request bounds travel outbound and bars travel inbound.
//! 2. **Chunk framing.** Streams are HTTP/1.1 chunked and a JSON frame may span
//!    chunk boundaries -- observed at 4 of 543 frames in a raw socket capture.
//!    [`stream`] buffers across chunks and splits on newlines. A chunk-per-message
//!    reader corrupts ~1 frame in 135 *and keeps running*, which is why this is a
//!    correctness rule rather than a robustness nicety.
//! 3. **Replay on connect.** Every connect and reconnect replays a history burst
//!    and the first live frame overlaps it. [`barstream`] classifies on
//!    `IsRealtime` and treats only `BarStatus: Closed` as final.
//! 4. **Silent death.** A half-open TCP connection delivers no data and no error;
//!    a client sat on one for 161 s without noticing while the stream was still
//!    alive upstream. [`reconnect`] imposes an application read deadline, because
//!    no lower layer will.
//!
//! # Orders
//!
//! [`orders`] holds the order wire types and their pure normalization;
//! [`equity_broker`], [`options_broker`] and [`futures_broker`] are the
//! `taji_plugin::vendor::brokerage` adapters. `TsClient`'s write methods
//! (`post_json`/`delete_json`) and its [`http::Env`] (Live/Sim) are invisible to
//! market-data callers: [`http::TsClient::new`] defaults to `Env::Live`.
//!
//! # What is deliberately NOT here
//!
//! - **A withdrawal oracle for option quotes.** [`fold`] folds delta frames onto
//!   held state, but TradeStation's absent-means-unchanged encoding cannot express
//!   a bid *withdrawal*, and no captured frame shows one. The fold reports
//!   [`fold::Book::has_never_priced`] rather than inventing a value.
//!
//! # Calendar
//!
//! [`stamp::daily_session_date`] carries the crate's only calendar knowledge: it
//! maps a daily last-print instant to its ET session date and refuses rather than
//! guessing when the time of day falls outside that date's cash session.

#![forbid(unsafe_code)]

pub mod auth;
pub mod balances;
pub mod bars;
pub mod barstream;
pub mod brokerage_stream;
pub mod equity_broker;
pub mod error;
pub mod fold;
pub mod futures_broker;
pub mod groups;
pub mod hist;
pub mod http;
pub mod link;
pub mod livestream;
pub mod occ;
mod offer;
pub mod options_broker;
pub mod orders;
pub mod quotes;
pub mod ratelimit;
pub mod reconnect;
pub mod riskreward;
pub mod source;
pub mod stamp;
pub mod stream;
pub mod symbols;
pub mod v2;
pub mod venue;
pub mod venue_reads;

pub use error::{Result, TsError};
pub use http::Env;

/// The venue's id: the hub provider, the vault venue and the plugin.
pub const ID: &str = "tradestation";

/// The venue, by the id this plugin registers it under.
pub fn venue() -> taji_plugin::vendor::types::Venue {
    taji_plugin::vendor::types::Venue::register(ID).expect("a venue id")
}

/// The hub provider, by the id this plugin registers it under.
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

/// The plugin a binary composes: `taji::Kernel::new().add(taji_tradestation::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> taji_plugin::Manifest {
        taji_plugin::Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut taji_plugin::Build) {
        b.source(source::TradeStation::default);
        b.venue(venue::Arm);
        b.auth(link::Auth);
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

/// Every host a login's markers may reach: the token endpoint and both API hosts.
pub const HOSTS: &[&str] = &[
    "signin.tradestation.com",
    "api.tradestation.com",
    "sim-api.tradestation.com",
];

/// A login on a synthetic sign-in holding `access`, granted 127.0.0.1 only.
#[cfg(test)]
pub(crate) fn test_login(access: &str) -> taji_plugin::vendor::brokerage::egress::Login {
    use auth::{ACCESS_TOKEN, CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN};
    taji_plugin::vendor::brokerage::egress::harness::fixed(
        "tradestation",
        &[CLIENT_ID, REFRESH_TOKEN],
        &[
            (CLIENT_ID, "id"),
            (CLIENT_SECRET, "secret"),
            (REFRESH_TOKEN, "refresh"),
            (ACCESS_TOKEN, access),
        ],
    )
    .1
}

/// Past this a wait is a hang, not a slow machine.
#[cfg(test)]
pub(crate) const HANG: std::time::Duration = std::time::Duration::from_secs(60);

/// `call` on a held clock, each budget run out only once `server` has a request of its method. Nothing but the
/// budgets and the read-back's pauses moves the clock, so a budget that did not end its phase shows as time past them.
#[cfg(test)]
pub(crate) async fn budgets_out<T>(
    server: &wiremock::MockServer,
    budgets: &[(&str, std::time::Duration)],
    call: impl Future<Output = T>,
) -> T {
    use std::time::Duration;
    const STEP: Duration = Duration::from_millis(10);
    const PAUSES: Duration = Duration::from_secs(2);
    tokio::time::pause();
    let (_hold, held) = std::sync::mpsc::channel::<()>();
    tokio::task::spawn_blocking(move || held.recv_timeout(HANG));
    let began = tokio::time::Instant::now();
    let mut most = PAUSES;
    let run_out = async {
        for (n, (method, budget)) in budgets.iter().enumerate() {
            while !(server.received_requests().await.expect("recorded").iter())
                .any(|r| r.method.as_str() == *method)
            {
                tokio::task::yield_now().await;
            }
            most += *budget + STEP;
            tokio::time::advance(*budget + STEP).await;
            let pauses = if n == 0 { PAUSES } else { Duration::ZERO };
            for _ in 0..pauses.as_millis() / STEP.as_millis() {
                tokio::time::advance(STEP).await;
                for _ in 0..10 {
                    tokio::task::yield_now().await;
                }
            }
        }
        std::future::pending::<T>().await
    };
    let out = tokio::select! { biased; out = run_out => out, out = call => out };
    assert!(began.elapsed() <= most, "a budget did not end its phase");
    tokio::time::resume();
    out
}

/// Tokens with none on file whose sign-in host refuses the connection, so the
/// first token fetch fails on its transport.
#[cfg(test)]
pub(crate) fn unreachable_signin() -> auth::TokenStore {
    auth::TokenStore::new(test_login("tok"), reqwest::Client::new())
        .with_signin_base(taji_brokerage::egress::harness::REFUSED)
        .with_retry_budget(std::time::Duration::ZERO)
}

/// The one LIVE API host. Every market-data request in this crate is built
/// from this constant and a `/v3/...` suffix; see `tests/no_v2.rs`. Order-
/// execution requests are `Env`-scoped ([`http::TsClient::v3_url`]) and may
/// instead resolve against [`SIM_API_BASE`].
pub const API_BASE: &str = "https://api.tradestation.com";

/// The SIM host -- a distinct paper-trading environment, not a path prefix on
/// [`API_BASE`]. Added for order execution; no market-data code (bars,
/// streams) ever resolves against it. Every sim-side behavior this crate's
/// order-execution path relies on was measured against this host.
pub const SIM_API_BASE: &str = "https://sim-api.tradestation.com";

/// The OAuth token endpoint. A different host from [`API_BASE`] -- TradeStation
/// fronts auth with Auth0.
pub const SIGNIN_BASE: &str = "https://signin.tradestation.com";

/// The `Content-Type` the market-data streams are served with.
///
/// Note the `v2` in the media type on a `/v3` URL: it is the **stream envelope
/// version**, not the API generation, and it is not a v2 API path. Recorded here
/// because it looks exactly like the thing `tests/no_v2.rs` is meant to catch,
/// and a future reader deleting it as a v2 leftover would break stream content
/// negotiation.
pub const STREAM_CONTENT_TYPE: &str = "application/vnd.tradestation.streams.v2+json";

/// The `Content-Type` the order and position streams (`/v3/brokerage/stream/`)
/// are served with: <https://api.tradestation.com/docs/fundamentals/http-streaming>.
pub const BROKERAGE_STREAM_CONTENT_TYPE: &str = "application/vnd.tradestation.streams.v3+json";

/// Build a `/v3` URL against [`API_BASE`] -- always LIVE, never `Env`-scoped.
/// The market-data path's only URL constructor (bars, streams): none of it is
/// ever sim-capable, so there is nothing here for `Env` to select between.
/// Order-execution URLs are `Env`-scoped instead, via the instance method
/// [`http::TsClient::v3_url`], which resolves against whichever of
/// [`API_BASE`] / [`SIM_API_BASE`] the client was constructed for.
///
/// `path` is given without a leading slash: `v3_url("marketdata/barcharts/NQU26")`.
#[must_use]
pub fn v3_url(path: &str) -> String {
    format!("{API_BASE}/v3/{}", path.trim_start_matches('/'))
}

/// The index roots the API serves only as `$ROOT.X` (`plugins/tradestation/README.md`, 2026-10-26;
/// bare `$RUT` and `$OEX` pass `symbols/` but quotes, bars and chains answer "not entitled" or
/// empty); every other `$ROOT` is served bare, the guide's spelling, and `.X` on it is `NotFound`.
const DOT_X_INDEXES: &[&str] = &[
    "SPX", "NDX", "VIX", "XSP", "VIX1D", "SPXW", "VIX9D", "VIX3M", "VIX6M", "VVIX", "SKEW", "DJX",
    "NDXP", "RVX", "GVZ", "OVX", "MXEA", "RUT", "OEX", "RUTW", "MRUT", "NANOS",
];

fn index_symbol(symbol: &str) -> String {
    let root = symbol.trim_start_matches('$');
    if DOT_X_INDEXES.contains(&root) {
        format!("{symbol}.X")
    } else {
        symbol.to_string()
    }
}

/// `item` as TradeStation spells it, per its symbology guide
/// (help.tradestation.com/10_00/eng/tradestationhelp/symbology/, 2026-10-26): an
/// option in the vendor's `{root} {YYMMDD}{C|P}{strike}`, a forex or crypto pair
/// without its `/`, an index bare but for the [`DOT_X_INDEXES`], a future option
/// `<future> <C|P><strike>`, a continuous future as spelled; anything else its key.
///
/// # Errors
/// [`TsError::InvalidRequest`] for a future option with IB's class token, an
/// option no contract spells from, and a parent, spread or series.
pub fn spell(item: &taji_plugin::vendor::brokerage::Subject) -> Result<String> {
    use taji_plugin::vendor::brokerage::{Instrument as I, Subject as S};
    Ok(match item {
        S::Instrument(option @ I::Option { .. }) => {
            occ::spell(option).map_err(|e| TsError::InvalidRequest(e.to_string()))?
        }
        S::Instrument(I::Forex { pair } | I::Crypto { pair }) => pair.replace('/', ""),
        S::Instrument(I::Index { symbol }) => index_symbol(symbol),
        S::Instrument(I::FutureOption { contract }) if contract.split(' ').count() > 2 => {
            return Err(TsError::InvalidRequest(format!(
                "tradestation spells a future option <future> <C|P><strike>, no class token: {contract}"
            )));
        }
        S::Instrument(_) => item.key(),
        S::Continuous { spelling } => spelling.clone(),
        S::Parent { .. } | S::Spread(_) | S::Series { .. } => {
            return Err(TsError::InvalidRequest(format!(
                "{item} has no TradeStation symbol"
            )));
        }
    })
}

/// Refuse a comma-joined path batch that exceeds `endpoint`'s documented cap.
///
/// # Why the cap is a parameter and not a constant here
///
/// The caps are **not uniform**, and the two market-data ones are one path
/// segment apart:
///
/// | Endpoint | Cap | Constant |
/// |---|---|---|
/// | `GET /v3/marketdata/quotes/{symbols}` | 100 | [`quotes::MAX_QUOTE_SNAPSHOT_SYMBOLS`] |
/// | `GET /v3/marketdata/stream/quotes/{symbols}` | 100 | [`quotes::MAX_QUOTE_STREAM_SYMBOLS`] |
/// | `GET /v3/marketdata/symbols/{symbols}` | **50** | [`symbols::MAX_SYMBOL_DETAIL_SYMBOLS`] |
/// | `GET /v3/brokerage/stream/accounts/{accounts}/{orders,positions}` | 25 | [`brokerage_stream::MAX_STREAM_ACCOUNTS`] |
///
/// Each of those constants is its own value, and
/// none of them is an alias of another. A single crate-wide `MAX_BATCH` would be
/// wrong at three of the four call sites no matter which value it held, and the
/// 100-vs-50 pair is the specific conflation this split exists to prevent --
/// `symbols/{symbols}` and `quotes/{symbols}` take identically-shaped
/// comma-joined lists and differ only in how many entries they accept.
///
/// # Why refuse at all, when the vendor already 400s
///
/// Exceeding a cap yields a loud vendor 400, not a silent truncation, so this is
/// not a correctness fix -- it buys a better error than the vendor's (it names
/// WHICH cap, the actual count, and the endpoint) and it puts the fact that the
/// caps differ somewhere a test can pin. Today's callers stream far under: 4-8
/// option legs, or 36 futures symbols.
///
/// `noun` names what is being counted ("symbol", "account id") so the message
/// reads correctly at every call site; it is pluralized with a bare `s`, which
/// is correct for both.
pub(crate) fn enforce_batch_cap(
    count: usize,
    max: usize,
    endpoint: &str,
    noun: &str,
) -> Result<()> {
    if count > max {
        return Err(TsError::InvalidRequest(format!(
            "{count} {noun}s requested for {endpoint}, which accepts at most {max} per request \
             (the constant naming this cap cites the \
             vendor's spec line). The caps are NOT uniform across these \
             endpoints: marketdata/quotes and marketdata/stream/quotes take 100, \
             marketdata/symbols takes 50, a brokerage account list takes 25. Refusing before the \
             wire so the caller is told which cap it exceeded and by how much, instead of reading \
             a bare vendor 400."
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The caps this crate enforces are per-endpoint FACTS, not one shared
    /// number. This is the pin: if a future edit collapses them into one
    /// constant, the 50 and the 100 become equal and this fails. The policy is
    /// shared: at the cap is fine, one past it refuses, and the refusal names the
    /// count, the cap, and the endpoint.
    #[test]
    fn a_batch_is_refused_one_past_its_own_endpoints_cap() {
        assert_eq!(
            quotes::MAX_QUOTE_SNAPSHOT_SYMBOLS,
            100,
            "quote snapshot cap"
        );
        assert_eq!(quotes::MAX_QUOTE_STREAM_SYMBOLS, 100, "quote stream cap");
        assert_eq!(symbols::MAX_SYMBOL_DETAIL_SYMBOLS, 50, "symbol detail cap");
        assert_eq!(
            brokerage_stream::MAX_STREAM_ACCOUNTS,
            25,
            "stream accounts cap"
        );
        assert_ne!(
            quotes::MAX_QUOTE_SNAPSHOT_SYMBOLS,
            symbols::MAX_SYMBOL_DETAIL_SYMBOLS,
            "marketdata/quotes/{{symbols}} takes 100 and marketdata/symbols/{{symbols}} takes 50 -- \
             one path segment apart, identically-shaped comma-joined lists, and NOT the same cap"
        );

        assert!(enforce_batch_cap(50, 50, "/v3/marketdata/symbols/{symbols}", "symbol").is_ok());
        assert!(enforce_batch_cap(0, 50, "/v3/marketdata/symbols/{symbols}", "symbol").is_ok());
        let err =
            enforce_batch_cap(51, 50, "/v3/marketdata/symbols/{symbols}", "symbol").unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("51 symbols"), "{msg}");
        assert!(msg.contains("at most 50"), "{msg}");
        assert!(msg.contains("/v3/marketdata/symbols/{symbols}"), "{msg}");
    }

    /// Every base a request is built on is a host the login is granted, and
    /// the login is granted no other.
    #[test]
    fn every_url_the_client_dials_is_on_a_declared_host() {
        let dialled: Vec<String> = [SIGNIN_BASE, API_BASE, SIM_API_BASE]
            .iter()
            .map(|base| {
                let url = reqwest::Url::parse(base).expect("a URL");
                url.host_str().expect("a host").to_owned()
            })
            .collect();
        assert_eq!(dialled, HOSTS);
        let stream = barstream::stream_url(
            &"equity:AAPL".parse().expect("an item"),
            stamp::BarUnit::one_minute(),
            10,
            None,
        )
        .expect("a URL");
        assert!(stream.starts_with(API_BASE), "{stream}");
        assert!(v3_url("brokerage/accounts").starts_with(API_BASE));

        assert_eq!(
            v3_url("marketdata/barcharts/NQU26"),
            "https://api.tradestation.com/v3/marketdata/barcharts/NQU26"
        );
        assert_eq!(
            v3_url("/marketdata/quotes/MNQU26"),
            v3_url("marketdata/quotes/MNQU26"),
            "a leading slash is not doubled"
        );

        // Not a path prefix on API_BASE -- a wholly different host.
        assert_eq!(SIM_API_BASE, "https://sim-api.tradestation.com");
        assert_ne!(SIM_API_BASE, API_BASE);
        assert!(!SIM_API_BASE.starts_with(API_BASE));
        assert!(!API_BASE.starts_with(SIM_API_BASE));
    }

    /// The symbology guide's examples (help.tradestation.com/10_00/eng/tradestationhelp/symbology/)
    /// as items; the guide's aliases (`.D`, `.A`) name no item.
    #[test]
    fn the_guides_examples_are_spelled_as_the_guide_has_them() {
        for (taji, vendor) in [
            ("equity:AAPL", "AAPL"),
            ("equity:BRK.B", "BRK.B"),
            ("equity:FWRLX", "FWRLX"),
            ("equity:ABNXX", "ABNXX"),
            ("index:$SPX", "$SPX.X"),
            ("index:$INDU", "$INDU"),
            ("index:$COMP", "$COMP"),
            ("index:$DJI", "$DJI"),
            ("index:$RUT", "$RUT.X"),
            ("index:$OEX", "$OEX.X"),
            ("index:$XND", "$XND"),
            ("index:$BKX", "$BKX"),
            ("index:$XAU", "$XAU"),
            ("equity:BRK.A", "BRK.A"),
            ("equity:BAC.PL", "BAC.PL"),
            ("option:SPXW 261026C7520", "SPXW 261026C7520"),
            ("option:SPXW261026C07520000", "SPXW 261026C7520"),
            ("option:XSP261026C00727000", "XSP 261026C727"),
            ("option:BRKB261030C00512500", "BRKB 261030C512.5"),
            ("index:$VIX", "$VIX.X"),
            ("index:$VIX9D", "$VIX9D.X"),
            ("index:$SPX.X", "$SPX.X"),
            ("option:MSFT 110122C27.5", "MSFT 110122C27.5"),
            ("option:MSFT110122C00027500", "MSFT 110122C27.5"),
            ("future:ESM20", "ESM20"),
            ("continuous:@ES", "@ES"),
            ("forex:EUR/USD", "EURUSD"),
            ("crypto:BTC/USD", "BTCUSD"),
            ("future_option:NQZ26 C30750", "NQZ26 C30750"),
        ] {
            let item: taji_plugin::vendor::brokerage::Subject = taji.parse().expect(taji);
            assert_eq!(spell(&item).unwrap(), vendor, "{taji}");
        }
        for refused in [
            "future_option:NQZ26 C30750 NQ",
            "parent:ES.FUT",
            "series:vix",
        ] {
            let item: taji_plugin::vendor::brokerage::Subject = refused.parse().expect(refused);
            assert!(
                matches!(spell(&item), Err(TsError::InvalidRequest(_))),
                "{refused}"
            );
        }
    }
}
