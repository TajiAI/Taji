//! The wire's node bodies, built by the kernel's own builders over temp state
//! with every id and instant a constant, and written where its clients test
//! against them: `tests/fixtures/wire/<name>.json`, and `docs/reference/coverage/README.md` and
//! `docs/reference/coverage/<provider>.md` off `data/coverage`, and
//! `docs/reference/coverage/panels.md` off the hub's routing, and `schema/wire.json`
//! off [`super::answers::document`] and `packages/wire/wire.ts` off it. A shape that moves fails
//! [`the_wire_fixture_is_the_kernels`] here first; the writer is
//! `cargo test -p taji --lib wire::fixture::write_the_wire_fixture -- --ignored`.
//! The read contract (`taji_brokerage::read`) rides beside them as
//! `data-read.schema` and `data-read-examples`, typed examples no route answers yet.
//!
//! Not here: the trading nodes (`TradingRoot::boot` mints wall instants and
//! ids with no seam), the `get/<product>` answers (a venue through the hub)
//! but the typed ones off a fixed plane (`data-bars`, `data-chains`,
//! `data-quotes`, `data-series`) and a leg set's net (`data-quotes-legs`),
//! `data/hub` (empty without a socket), `series:` datasets (the catalog
//! records the caller's path), document rows (`modified_at` is an mtime).
//! One machine-bound string is set to a fixed word in [`shapes`]: the
//! summary's `path`.

use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use serde_json::{Value, json};
use taji_brokerage::{InstrumentClass, Interval, ProviderId};
use taji_pane_layout::Note;
use taji_trading::{Account, Brokerage, accounts};
use taji_types::{Adjustment, OHLCV};

fn d(v: f64) -> rust_decimal::Decimal {
    taji_types::px::from_f64(v).unwrap()
}

use super::{DeskListing, RootSource, WireRoot, agents, coverage, data};
use crate::entitlements::data_key;
use crate::entitlements::link::{keyless, linked_at, overlay, skeleton_at};
use crate::entitlements::vault;
use crate::strategies::contract;
use crate::tree::tests::{ACCOUNT, desk_id, meta, sim_model, tree};
use crate::tree::{TradingNode, Tree};
use taji_trading::hub::KeyVerdict;
use taji_trading::hub::store::{self, Fetch, Series, Store};

/// The paper row a linked Alpaca key writes; the sim row is [`ACCOUNT`], the
/// one the trading node seats. Fake ids, never a venue's.
const PAPER_ROW: &str = "alpaca_paper_0000";
/// The machine-bound string, fixed.
const DESK_PATH: &str = "/state/desks/open-drive";
/// The bridge an installed Taji registers, as `agent.bridge` reads it.
const BRIDGE: &str = "/opt/taji/resources/bin/taji";
/// A release the update page names, newer than this kernel's, as `update` reads it.
const NEWER: &str = "0.2.0";
fn day(date: &str) -> i64 {
    chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .expect("a date")
        .and_hms_opt(0, 0, 0)
        .expect("midnight")
        .and_utc()
        .timestamp()
}

fn node(tail: &str) -> String {
    format!("desk/{}/{tail}", desk_id())
}

fn write(path: PathBuf, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("the fixture's directories");
    }
    std::fs::write(path, text).expect("the fixture writes");
}

fn body(reply: &super::Reply) -> Value {
    serde_json::from_slice(&reply.body).expect("a reply body parses")
}

/// A cached SPY daily series off `provider`, as the hub writes one.
fn cached_daily(cache: &Path, provider: ProviderId, fetched_at_utc: i64) {
    let series = Series {
        symbol: "SPY".to_string(),
        class: taji_brokerage::InstrumentClass::Equity,
        interval: Interval::Daily,
        adjustment: Adjustment::SplitSpinoff,
        provider,
        session: taji_brokerage::EquitySession::Regular,
    };
    let bars: Vec<OHLCV> = (0..3)
        .map(|i| OHLCV {
            time: day("2024-01-02") + i * 86_400,
            open: d(100.0 + i as f64),
            high: d(101.5 + i as f64),
            low: d(99.0 + i as f64),
            close: d(100.5 + i as f64),
            volume: d(1_000.0),
            vwap: None,
            ..OHLCV::default()
        })
        .collect();
    Store::new(cache.to_path_buf())
        .seed(
            &series,
            &bars,
            (day("2024-01-02"), day("2024-03-01")),
            false,
            Fetch {
                at_utc: fetched_at_utc,
                from: day("2024-01-02"),
                to: day("2024-03-01"),
                rows: bars.len(),
                cost_usd: Decimal::ZERO,
            },
            None,
            None,
        )
        .expect("the cache writes");
}

/// `link` twice over one state dir: sealed with nothing linked, then an Alpaca
/// `.env` pair with its marker at Basic, the sim and paper rows, and a
/// Databento key accepted at `plan`.
fn link(state: &Path) -> (Value, Value) {
    let slot = vault::DeviceSlot {
        credential_id: b"a device credential".to_vec(),
        salt: [7; 32],
        secret: zeroize::Zeroizing::new([9; 32]),
    };
    vault::seal_at(state, None, None, Some(slot)).expect("a fresh vault seals");
    let plugins = composed();
    let mut unlocked = linked_at(
        state,
        &[],
        plugins.vendors(),
        Vec::new,
        &std::collections::BTreeMap::new(),
        &std::collections::BTreeMap::new(),
        &std::collections::BTreeMap::new(),
    );

    write(
        state.join(".env"),
        "ALPACA_API_KEY=k\nALPACA_API_SECRET=s\n",
    );
    // The marker `ceremony::write_marker_at` writes, at Basic; that writer is
    // the module's own.
    write(
        state.join("sources").join("alpaca.json"),
        &json!({
            "linked": true,
            "tier": "basic",
            "asOf": "2026-09-11",
            "method": "key",
            "account": null,
        })
        .to_string(),
    );
    let sim = Account {
        id: ACCOUNT.to_string(),
        brokerage: Brokerage::Sim,
        live: false,
        alias: accounts::default_alias(Brokerage::Sim, false, "", ""),
        tail: String::new(),
        hash: String::new(),
        kind: String::new(),
        record: String::new(),
        linked_at: "2026-09-15T00:00:00Z".to_string(),
        approved: true,
        approvals: None,
        mac: String::new(),
    };
    let paper = Account {
        id: PAPER_ROW.to_string(),
        brokerage: Brokerage::of(taji_alpaca::venue()),
        live: false,
        alias: accounts::default_alias(Brokerage::of(taji_alpaca::venue()), false, "", "0000"),
        tail: "0000".to_string(),
        hash: String::new(),
        kind: String::new(),
        record: "alpaca".to_string(),
        linked_at: "2026-09-16T00:00:00Z".to_string(),
        approved: true,
        approvals: None,
        mac: String::new(),
    };
    accounts::write(state, &sim).expect("the sim row writes");
    accounts::write(state, &paper).expect("the paper row writes");
    data_key::link_at(
        &vault::session().expect("the sealed vault is open"),
        taji_databento::provider(),
        "db-FAKE-0000",
        |_| KeyVerdict::Accepted,
    )
    .expect("the data key seals");
    std::fs::create_dir_all(state.join("sources")).expect("sources");
    std::fs::write(
        state.join("sources").join("grants.json"),
        r#"{"databento":{"equity":{"access":"realtime"},"future":{"access":"realtime"}}}"#,
    )
    .expect("the probed grants write");

    // `linked_at` asks no source, so the Databento row its grants fill is
    // read through the kernel's sources, as the kernel's `App::linked` reads it.
    let mut linked = overlay(
        &skeleton_at(
            state,
            &accounts::read_all(state),
            plugins.vendors(),
            Vec::new,
        ),
        &std::collections::BTreeMap::from([(
            sim.id.clone(),
            taji_trading::config::sim_declaration()
                .capabilities
                .traded(),
        )]),
        &std::collections::BTreeMap::new(),
        &std::collections::BTreeMap::new(),
        &std::collections::BTreeSet::new(),
        plugins.vendors(),
        || taji_trading::hub::grants::Grants::load(state),
        || crate::wire::settings::data_off(state),
        |_| false,
        |_| false,
        |p, grants| taji_trading::hub::link_tier(plugins.vendors(), None, p, grants),
        |p| crate::entitlements::link::options_at(state, p, None),
    );
    // The app decorates the link in flight and the last one's outcome onto the
    // node it serves (`App::wire_root`); no fixture run has either, so both
    // read `null`. `locks_at` is the clock's, pinned to one Unix second.
    for node in [&mut unlocked, &mut linked] {
        (node["linking"], node["last"]) = crate::entitlements::linking::Linking::default().node();
        node["vault"]["locks_at"] = json!(1_788_469_200);
    }
    (unlocked, linked)
}

/// `node` of the book over four live rows linked as the overlay writes them
/// (Schwab and IBKR both holding AMD, a Tradovate futures row, a Robinhood
/// cash row holding AAPL found at the venue), each row's `trading/<acct>/…`
/// bodies as its model serves them (`wire::book::tests::nodes`).
fn book_read(node: &str) -> Value {
    let state = tempfile::tempdir().expect("a temp state dir");
    let rows = super::book::tests::live_rows();
    for row in &rows {
        accounts::write(state.path(), row).expect("a live row writes");
    }
    let bound = rows
        .iter()
        .filter_map(|row| {
            let venue = row.brokerage.venue()?;
            Some((
                row.id.clone(),
                taji_trading::config::venue_declaration(venue)
                    .capabilities
                    .traded(),
            ))
        })
        .collect();
    let mut link = linked_at(
        state.path(),
        &accounts::read_all(state.path()),
        composed().vendors(),
        Vec::new,
        &bound,
        &std::collections::BTreeMap::new(),
        &std::collections::BTreeMap::new(),
    );
    // A strategy in force sets $50,000 of Schwab's row aside.
    for row in link["accounts"].as_array_mut().expect("the rows") {
        if row["id"] == super::book::tests::SCHWAB {
            row["allocated_usd"] = json!("50000");
        }
    }
    let nodes = super::book::tests::nodes();
    super::book::read(node, &link, super::Stage::Live, &|path| {
        nodes.get(path).cloned()
    })
    .expect("the book answers")
}

/// The desk: `DESK.md` and a note.
fn desk(dir: &Path) -> Tree {
    let id = desk_id();
    write(dir.join("DESK.md"), "only long\n");
    Tree::new(id)
        .with_meta(meta(id))
        .with_path(Some(dir.to_path_buf()))
        .with_notes(&[Note {
            at_utc: 1_788_465_400,
            author: "claude-code".to_string(),
            text: "the range never broke".to_string(),
        }])
}

/// The sim arm's `capability`: the adapter's declaration, no instant in it.
fn capability() -> Value {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (state, model) = runtime.block_on(sim_model());
    let node = TradingNode::live(vec![model], BTreeMap::new());
    let capability = node
        .read(&format!("trading/{ACCOUNT}/capability"))
        .expect("the capability node");
    drop(node);
    drop(runtime);
    drop(state);
    capability
}

/// The plugins the kernel adds (`taji_open::kernel`), registered as its
/// boot registers them: the root's `plugins` rows, and each moved vendor's
/// facts admitted before a shape reads them.
pub(crate) fn composed() -> crate::plugin::Registry {
    let (wake, _) = crate::data::wake_lanes();
    let mut registry = crate::plugin::Registry::default();
    let native = std::sync::Arc::new(crate::native::Native::new(None));
    registry.add(
        std::sync::Arc::new(crate::sessions::Sessions),
        &wake,
        Some(&native),
    );
    registry.add(std::sync::Arc::new(taji_alpaca::Plugin), &wake, None);
    registry.add(std::sync::Arc::new(cboe_daily::Plugin), &wake, None);
    registry.add(std::sync::Arc::new(ssga::Plugin), &wake, None);
    registry.add(std::sync::Arc::new(taji_coinbase::Plugin), &wake, None);
    registry.add(std::sync::Arc::new(taji_kraken::Plugin), &wake, None);
    registry.add(std::sync::Arc::new(taji_bitstamp::Plugin), &wake, None);
    registry.add(std::sync::Arc::new(taji_massive::Plugin), &wake, None);
    registry.add(std::sync::Arc::new(taji_fred::Plugin), &wake, None);
    registry.add(
        std::sync::Arc::new(taji_unusual_whales::Plugin),
        &wake,
        None,
    );
    registry.add(std::sync::Arc::new(taji_fmp::Plugin), &wake, None);
    registry.add(std::sync::Arc::new(taji_databento::Plugin), &wake, None);
    registry.add(std::sync::Arc::new(taji_schwab::Plugin), &wake, None);
    registry.add(std::sync::Arc::new(taji_robinhood::Plugin), &wake, None);
    registry.add(std::sync::Arc::new(taji_yahoo::Plugin), &wake, None);
    registry.add(std::sync::Arc::new(taji_edgar::Plugin), &wake, None);
    registry.add(std::sync::Arc::new(taji_ibkr::Plugin), &wake, None);
    registry.add(std::sync::Arc::new(taji_tradovate::Plugin), &wake, None);
    registry.add(std::sync::Arc::new(taji_tradestation::Plugin), &wake, None);
    registry.add(std::sync::Arc::new(::indicators::Indicators), &wake, None);
    registry.add(
        std::sync::Arc::new(taji_discord::Discord::default()),
        &wake,
        None,
    );
    registry.add(
        std::sync::Arc::new(taji_slack::Slack::default()),
        &wake,
        None,
    );
    registry.add(
        std::sync::Arc::new(taji_webhook::Webhook::default()),
        &wake,
        None,
    );
    registry.add(
        std::sync::Arc::new(taji_imessage::IMessage::default()),
        &wake,
        None,
    );
    registry.add(
        std::sync::Arc::new(taji_openai::OpenAi::default()),
        &wake,
        None,
    );
    registry.add(
        std::sync::Arc::new(taji_gemini::Gemini::default()),
        &wake,
        None,
    );
    registry
}

/// The twenty, by file name. The caller holds [`vault::SESSION_LOCK`]: the
/// seal sets the process session.
fn shapes() -> BTreeMap<&'static str, Value> {
    vault::lock_session();
    let plugins = composed();
    let indicators = plugins.indicators();
    let state = tempfile::tempdir().expect("a temp state dir");
    let desk_dir = tempfile::tempdir().expect("a temp desk dir");
    let cache = tempfile::tempdir().expect("a temp cache");
    let id = desk_id();

    let (unlocked, linked) = link(state.path());
    cached_daily(cache.path(), taji_alpaca::provider(), 1);
    cached_daily(cache.path(), taji_databento::provider(), 2);
    let tree = desk(desk_dir.path()).with_data(Store::new(cache.path().to_path_buf()), None);
    let both = [taji_alpaca::provider(), taji_databento::provider()];
    let target = super::cache::set(
        br#"{"id": "equity/bars/D", "target_from": "2020-01-02"}"#,
        cache.path(),
        state.path(),
        &both,
    );
    assert_eq!(
        target.status,
        200,
        "{}",
        String::from_utf8_lossy(&target.body)
    );
    let cache_node = super::to_wire(super::cache::read(cache.path(), state.path(), &both));

    let mut summary = tree.summary(&node(""), true).expect("the summary");
    summary.path = Some(DESK_PATH.to_string());
    // An installed plugin turned off: the row its record lists while it is not seated.
    let records = json!({"echo": {"version": "0.1.0", "publisher": "Gate", "sha256": "0".repeat(64), "lines": [], "enabled": false}});
    std::fs::write(state.path().join("plugins.json"), records.to_string()).expect("plugins.json");
    let installed = crate::install::Installed::idle(state.path());
    let root = WireRoot {
        plugins: crate::install::listing(&plugins, &installed),
        abouts: plugins.abouts(),
        indicators: indicators.clone(),
        fields: Vec::new(),
        active: Some(id),
        desks: vec![DeskListing {
            meta: meta(id),
            path: None,
            notes: Vec::new(),
        }],
        ui: super::WindowState {
            display_tz: "America/New_York".to_string(),
            stage: super::Stage::Paper,
            floor: None,
        },
        cursor: super::Crosshair::default(),
        point: super::Pointer::default(),
        takeaway: super::Takeaway::default(),
        sources: super::ToolSources::default(),
        link: linked.clone(),
        data: data::node(
            Some(taji_alpaca::venue()),
            &store::Store::new(std::path::PathBuf::from("/cache/datasets")),
            Vec::new(),
        ),
        trading: None,
        registry: None,
        agents: std::sync::Arc::new(agents::Agents::boot(Path::new(""))),
        agent: agents::registration(
            Some("2026-09-23T13:30:00Z".to_string()),
            Path::new(BRIDGE),
            Some(&platforms()),
        ),
        update: crate::update::node(Some(NEWER)),
        busy: super::Running {
            running: Vec::new(),
            held: Vec::new(),
        },
    };
    let shapes = BTreeMap::from([
        ("root", root.root(Some(&Tree::new(id).with_meta(meta(id))))),
        (
            "plugins",
            super::to_wire(crate::install::listing(&plugins, &installed)),
        ),
        (
            "catalog",
            super::to_wire(crate::catalog::CatalogRows {
                rows: crate::catalog::Parts {
                    host: &indicators,
                    registry: &plugins,
                    world: crate::plugin::readiness::World::now(&plugins),
                }
                .rows(&crate::catalog::Kind::ALL),
            }),
        ),
        ("routes", super::to_wire(super::routes::catalog(&plugins))),
        ("link-unlocked", unlocked),
        ("link-linked", linked),
        ("link-forms", crate::entitlements::forms::read(&plugins)),
        (
            "data-datasets",
            body(&data::datasets_read(&store::Store::new(
                cache.path().to_path_buf(),
            ))),
        ),
        (
            "data-coverage",
            // Every kernel reads the keyless providers (`link::data_linked_at`).
            body(&coverage::read(
                &[
                    vec![taji_alpaca::provider()],
                    keyless(taji_trading::hub::ties::build()),
                ]
                .concat(),
                &[taji_alpaca::venue()],
                &[],
                &taji_trading::hub::grants::Grants::default(),
                &[],
            )),
        ),
        (
            "data-coverage-equity",
            super::to_wire(coverage::class_coverage(
                InstrumentClass::Equity,
                &[taji_alpaca::provider(), taji_databento::provider()],
                &taji_trading::hub::grants::Grants::default(),
                None,
            )),
        ),
        (
            "data-freshness-equity",
            super::to_wire(coverage::freshness(
                Some(InstrumentClass::Equity),
                &[taji_alpaca::provider(), taji_databento::provider()],
                &taji_trading::hub::grants::Grants::tier(taji_alpaca::provider(), "basic"),
                &[taji_databento::provider()],
            )),
        ),
        // Each panel's first paint: the stall gate's cases (`ui/mock/app/stall.ts`).
        ("first-paint", coverage::first_paint()),
        // Alpaca and Databento linked beside the keyless EDGAR and Yahoo, then
        // Massive too: the Connections scenes' two linked sets, each plan
        // real-time.
        (
            "data-panels",
            super::to_wire(coverage::panels::read(
                &[
                    taji_alpaca::provider(),
                    taji_databento::provider(),
                    taji_fred::provider(),
                    taji_edgar::provider(),
                    taji_yahoo::provider(),
                ],
                &coverage::panels::covered(),
                &plugins.abouts(),
            )),
        ),
        (
            "data-panels-massive",
            super::to_wire(coverage::panels::read(
                &[
                    taji_alpaca::provider(),
                    taji_databento::provider(),
                    taji_massive::provider(),
                    taji_fred::provider(),
                    taji_edgar::provider(),
                    taji_yahoo::provider(),
                ],
                &coverage::panels::covered(),
                &plugins.abouts(),
            )),
        ),
        ("data-cache", cache_node),
        ("desk", super::to_wire(summary)),
        ("desk-watchlist", watchlist(id)),
        ("desk-layouts", layouts(id)),
        ("desk-drawing", drawing()),
        ("desk-study", study()),
        ("trading-capability", capability()),
        ("trading-book", book_read("trading/book?stage=live")),
        (
            "trading-book-trades",
            book_read("trading/book/trades?stage=live&limit=5"),
        ),
        (
            "trading-book-fills",
            book_read("trading/book/fills?stage=live"),
        ),
        ("data-products", coverage::data_products()),
        ("data-words", coverage::data_words()),
        (
            "data-bars",
            typed_read(
                "bars?symbols=equity:SPY&timeframe=D&from=2024-01-02&to=2024-01-04&store_only=1",
                cache.path(),
            ),
        ),
        (
            "data-chains",
            typed_read("chains?symbols=equity:SPY", cache.path()),
        ),
        (
            "data-quotes",
            typed_read("quotes?symbols=equity:SPY", cache.path()),
        ),
        (
            "data-series",
            typed_read("series?symbols=series:vix1d&from=0", series_store().path()),
        ),
        (
            "data-instrument",
            typed_read("instrument?symbols=equity:SPY", cache.path()),
        ),
        (
            "data-search",
            typed_read("search?class=equity&search=SPY", cache.path()),
        ),
        (
            "data-details",
            typed_read("details?symbols=equity:SPY", cache.path()),
        ),
        (
            "data-fundamentals",
            typed_read(
                "fundamentals?symbols=equity:SPY&kind=income&at=1780272000",
                cache.path(),
            ),
        ),
        (
            "data-news",
            typed_read(
                &format!(
                    "news?symbols=equity:SPY&from={}&to={at}&at={at}",
                    CHAIN_AT - 86_400,
                    at = CHAIN_AT - 600
                ),
                cache.path(),
            ),
        ),
        (
            "data-corporate_actions",
            typed_read(
                &format!(
                    "corporate_actions?symbols=equity:SPY&from={}&to={CHAIN_AT}",
                    CHAIN_AT - 180 * 86_400
                ),
                cache.path(),
            ),
        ),
        (
            "data-screener",
            typed_read(
                "screener?class=equity&list=percent_change_gainers",
                cache.path(),
            ),
        ),
        (
            "data-statistics",
            typed_read(
                &format!(
                    "statistics?symbols=future:ESZ26&from={}&to={at}&at={at}",
                    CHAIN_AT - 86_400,
                    at = CHAIN_AT - 600
                ),
                cache.path(),
            ),
        ),
        (
            "data-imbalance",
            typed_read(
                &format!(
                    "imbalance?symbols=equity:SPY&from={}&to={CHAIN_AT}",
                    CHAIN_AT - 3_600
                ),
                cache.path(),
            ),
        ),
        (
            "data-status",
            typed_read(
                &format!(
                    "status?symbols=future:ESZ26&from={}&to={CHAIN_AT}",
                    CHAIN_AT - 3_600
                ),
                cache.path(),
            ),
        ),
        (
            "data-depth",
            typed_read(
                &format!(
                    "depth?symbols=equity:SPY&from={}&to={CHAIN_AT}",
                    CHAIN_AT - 60
                ),
                cache.path(),
            ),
        ),
        (
            "data-trades",
            typed_read(
                &format!(
                    "trades?symbols=equity:SPY&from={}&to={CHAIN_AT}",
                    CHAIN_AT - 60
                ),
                cache.path(),
            ),
        ),
        (
            "data-quotes-span",
            typed_read(
                &format!(
                    "quotes?symbols=equity:SPY&from={}&to={CHAIN_AT}",
                    CHAIN_AT - 60
                ),
                cache.path(),
            ),
        ),
        ("ws-market-status", market_status()),
        (
            "data-quotes-live",
            typed_read(
                &format!("quotes?symbols=option:{SPY_PUT}&hold=1000"),
                cache.path(),
            ),
        ),
        ("ws-market-quotes", market_quotes(cache.path())),
        ("data-quotes-legs", arrow_record(&legs_reply(cache.path()))),
        (
            "options-payoff",
            options_read(&format!(
                "payoff?symbols=spread:{SPY_PUT_VERTICAL}&greek=delta"
            )),
        ),
        (
            "options-presets",
            options_read("presets?symbols=equity:SPY&width=1"),
        ),
        (
            "options-finder",
            options_read(
                "finder?symbols=equity:SPY&expiry_from=2026-10-08&expiry_to=2026-10-31&width=1:1&limit=3",
            ),
        ),
        (
            "options-surface",
            options_read("surface?symbols=equity:SPY"),
        ),
    ]);
    vault::lock_session();
    shapes
}

/// The legs of [`spy_put_vertical`] as a `spread:` item spells them.
pub(super) const SPY_PUT_VERTICAL: &str = "sell:1:SPY261016P00500000,buy:1:SPY261016P00495000";

/// The chain's instant, which the options routes read at.
pub(super) const CHAIN_AT: i64 = 1_791_469_800;

/// A plane answering every chain with [`chain_rows`] at 501.25 and every
/// legs read with its legs [`modelled`] there, both off an `indicative` feed.
pub(super) struct ChainPlane;

#[async_trait::async_trait]
impl taji_trading::hub::HistoryPlane for ChainPlane {
    async fn fetch(
        &self,
        ask: &taji_brokerage::Get,
        _policy: &taji_brokerage::Policy,
        _: &taji_trading::hub::store::Paid,
    ) -> Result<taji_brokerage::Answer, taji_brokerage::ReadError> {
        use taji_brokerage::{Answer, DataProduct, Part, Rows, Source};
        let rows = if ask.product == DataProduct::Chains {
            let rows = chain_rows();
            let symbol = ask.symbols.first().map(|s| s.key()).unwrap_or_default();
            let spot = taji_types::px::from_f64(501.25);
            let meta = taji_brokerage::read::ChainMeta {
                underlying: taji_brokerage::chain::bare_underlying(&symbol),
                provider: Some(taji_tradestation::provider()),
                snapshot_dt: CHAIN_AT * 1_000_000,
                spot,
                expiries: taji_brokerage::chain::with_atm(
                    taji_brokerage::chain::Chain::expiries_of(
                        &rows,
                        jiff::civil::date(2026, 10, 8),
                    ),
                    &rows,
                    spot,
                ),
                feed: Some("indicative".into()),
            };
            Rows::Batch(taji_brokerage::read::chain_batch(meta, &rows).expect("a chain batch"))
        } else {
            let mut net = match ask.symbols.first() {
                Some(taji_brokerage::Subject::Spread(legs)) => modelled(legs),
                _ => spy_put_vertical(),
            };
            net.spot = Some(rust_decimal::Decimal::new(50125, 2));
            net.feed = Some("indicative".into());
            Rows::Legs(net)
        };
        Ok(Answer {
            product: ask.product,
            parts: vec![Part {
                tried: Vec::new(),
                symbol: ask.symbols.first().cloned(),
                class: Some(InstrumentClass::Option),
                provider: Some(taji_tradestation::provider()),
                source: Source::Vendor,
                fetched_at_utc: Some(CHAIN_AT),
                through_utc: None,
                count: 1,
                clamped: false,
                rows,
                error: None,
                cost_usd: None,
                segments: Vec::new(),
            }],
            missing: Vec::new(),
        })
    }
}

/// `GET /read/options/<tail>` over [`ChainPlane`] at [`CHAIN_AT`].
pub(super) fn options_read(tail: &str) -> Value {
    let request = super::Request {
        method: "GET".into(),
        path: format!("/read/options/{tail}"),
        body: Vec::new(),
        token: None,
        scope: taji_plugin::Scope::Local,
        hand: false,
        nonce: None,
        origin: None,
        upgrade: None,
        ws_key: None,
        accept_encoding: None,
        chat: None,
        client: None,
        by: None,
        asked: None,
        pane: None,
    };
    let reply =
        super::options::intercept(&request, &ChainPlane, CHAIN_AT).expect("an options route");
    assert_eq!(reply.status, 200, "{tail}: {}", body(&reply));
    body(&reply)
}

/// SPY's puts and calls on two expiries at three strikes, quoted at a fixed
/// instant but the 505 put of the second, a listing.
pub(super) fn chain_rows() -> Vec<taji_brokerage::chain::ChainRow> {
    use rust_decimal::Decimal;
    use taji_brokerage::chain::ChainRow;
    use taji_brokerage::facts::{ExpiryType, Style};
    let at: jiff::Timestamp = "2026-10-08T14:30:00Z".parse().expect("an instant");
    let mut rows = Vec::new();
    for (expiry, kind) in [
        ("261016", ExpiryType::Regular),
        ("261023", ExpiryType::Weekly),
    ] {
        for strike in [495, 500, 505] {
            for (right, intrinsic) in [("C", 501 - strike), ("P", strike - 501)] {
                let contract = format!("SPY{expiry}{right}00{strike}000");
                let mut row = ChainRow::listing("SPY", &contract).expect("an OCC contract");
                row.facts.multiplier = Some(Decimal::ONE_HUNDRED);
                row.facts.style = Some(Style::American);
                row.facts.expiry_type = Some(kind);
                if !(expiry == "261023" && strike == 505 && right == "P") {
                    let away = if right == "P" {
                        strike - 495
                    } else {
                        505 - strike
                    };
                    let bid = Decimal::from(intrinsic.max(0)) + Decimal::new(120 + 10 * away, 2);
                    row.ts = Some(at);
                    row.bid = Some(bid);
                    row.ask = Some(bid + Decimal::new(10, 2));
                    row.volume = Some(1_200);
                    row.open_interest = Some(8_400);
                    row.iv = Some(Decimal::new(182, 3));
                }
                rows.push(row.with_mid());
            }
        }
    }
    rows
}

/// `GET /get/<tail>` over [`TypedPlane`] on the store at `cache`, at
/// [`CHAIN_AT`], as its [`arrow_record`].
fn typed_read(tail: &str, cache: &Path) -> Value {
    arrow_record(&typed_reply(tail, cache))
}

/// [`typed_read`]'s reply.
fn typed_reply(tail: &str, cache: &Path) -> super::Reply {
    let store = Store::new(cache.to_path_buf());
    get_reply(tail, &store, TypedPlane::new(store.clone()))
}

/// `get/quotes?symbols=spread:` [`SPY_PUT_VERTICAL`] over [`ChainPlane`] at [`CHAIN_AT`].
fn legs_reply(cache: &Path) -> super::Reply {
    get_reply(
        &format!("quotes?symbols=spread:{SPY_PUT_VERTICAL}"),
        &Store::new(cache.to_path_buf()),
        ChainPlane,
    )
}

/// `GET /get/<tail>` over `hub` at [`CHAIN_AT`], asserted 200.
fn get_reply(
    tail: &str,
    store: &Store,
    hub: impl taji_trading::hub::HistoryPlane + 'static,
) -> super::Reply {
    let request = super::Request {
        method: "GET".into(),
        path: format!("/get/{tail}"),
        body: Vec::new(),
        token: None,
        scope: taji_plugin::Scope::Local,
        hand: false,
        nonce: None,
        origin: None,
        upgrade: None,
        ws_key: None,
        accept_encoding: None,
        chat: None,
        client: None,
        by: None,
        asked: None,
        pane: None,
    };
    let hub: std::sync::Arc<dyn taji_trading::hub::HistoryPlane> = std::sync::Arc::new(hub);
    let reply = data::intercept(&request, store, &hub, CHAIN_AT, &|_| None).expect("a data route");
    assert_eq!(
        reply.status,
        200,
        "{tail}: {}",
        String::from_utf8_lossy(&reply.body)
    );
    reply
}

/// An Arrow answer as the fixture records it: its content type, schema as
/// `[name, type, nullable]`, metadata, row count, and its first five rows
/// pretty-printed.
fn arrow_record(reply: &super::Reply) -> Value {
    let batch = taji_brokerage::read::decode_ipc(&reply.body).expect("an IPC stream");
    let mut record = batch_record(&batch);
    record["content_type"] = reply.content_type.into();
    record
}

/// A batch as [`arrow_record`] records it, less the content type. `json`
/// names the `Utf8` columns holding a JSON object or array in any row, the
/// cells `no_answer_admits_untyped_json` holds to its list.
fn batch_record(batch: &arrow::array::RecordBatch) -> Value {
    use arrow::array::AsArray;
    let schema = batch.schema();
    let json: Vec<&str> = (schema.fields().iter().zip(batch.columns()))
        .filter(|(field, column)| {
            *field.data_type() == arrow::datatypes::DataType::Utf8
                && (column.as_string::<i32>().iter().flatten()).any(|cell| {
                    matches!(
                        serde_json::from_str::<Value>(cell),
                        Ok(Value::Object(_) | Value::Array(_))
                    )
                })
        })
        .map(|(field, _)| field.name().as_str())
        .collect();
    let head = batch.slice(0, batch.num_rows().min(5));
    json!({
        "schema": schema
            .fields()
            .iter()
            .map(|f| json!([f.name(), f.data_type().to_string(), f.is_nullable()]))
            .collect::<Vec<_>>(),
        "metadata": schema.metadata().iter().collect::<BTreeMap<_, _>>(),
        "json": json,
        "rows": batch.num_rows(),
        "pretty": arrow::util::pretty::pretty_format_batches(&[head])
            .expect("the rows print")
            .to_string(),
    })
}

/// A plane over a store: its held bars and tables, [`ChainPlane`]'s chain
/// now, SPY's quote now and its ticks off Alpaca, Databento's
/// [`tick_answer`]s, and a live feed of [`SPY_PUT`]'s print then book, its
/// senders held so no symbol lapses.
pub(super) struct TypedPlane(Store, std::sync::Mutex<Vec<taji_trading::hub::TickTx>>);

impl TypedPlane {
    pub(super) fn new(store: Store) -> Self {
        Self(store, std::sync::Mutex::default())
    }
}

#[async_trait::async_trait]
impl taji_trading::hub::HistoryPlane for TypedPlane {
    fn now(&self) -> jiff::Timestamp {
        jiff::Timestamp::from_second(CHAIN_AT).expect("an instant")
    }

    async fn get(
        &self,
        g: &taji_brokerage::Get,
        policy: &taji_brokerage::Policy,
        now: i64,
    ) -> Result<Result<taji_brokerage::Answer, taji_brokerage::Miss>, taji_brokerage::ReadError>
    {
        taji_trading::hub::answer(self, &self.0, g, policy, now).await
    }

    fn stream(
        &self,
        ask: &taji_brokerage::StreamAsk,
        _policy: &taji_brokerage::Policy,
    ) -> Result<taji_trading::hub::Feed, taji_brokerage::ReadError> {
        use taji_trading::hub::{Feed, TickEvent};
        assert_eq!(
            ask.symbols.iter().map(|s| s.key()).collect::<Vec<_>>(),
            [SPY_PUT],
            "the one live feed"
        );
        let (tx, feed) = Feed::fed(
            ask.product,
            &ask.symbols[0],
            ask.session
                .unwrap_or(taji_brokerage::EquitySession::Regular),
            taji_alpaca::provider(),
        );
        let (trade, quote) = put_ticks();
        tx.send(TickEvent::Trade(trade)).expect("held");
        tx.send(TickEvent::Quote(quote)).expect("held");
        self.1
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(tx);
        Ok(feed)
    }

    /// Bars uncut off the store where `ask.at` is unnamed; every other read
    /// the fixture's own rows.
    async fn fetch(
        &self,
        ask: &taji_brokerage::Get,
        policy: &taji_brokerage::Policy,
        paid: &store::Paid,
    ) -> Result<taji_brokerage::Answer, taji_brokerage::ReadError> {
        use taji_brokerage::DataProduct::{
            CorporateActions, Depth, Details, Earnings, Fundamentals, Imbalance, Instrument, News,
            Quotes, Screener, Search, Statistics, Status, Trades,
        };
        if ask.at.is_none() {
            return taji_trading::hub::held_bars(&self.0, ask, policy, false);
        }
        if let Some(answer) = each_symbol(ask) {
            return Ok(answer);
        }
        let span = ask.from.is_some();
        let rows = match ask.product {
            Instrument | Search | Fundamentals | News | CorporateActions | Screener | Earnings => {
                return Ok(reference_answer(ask));
            }
            Details => return Ok(details_answer(ask)),
            Statistics | Imbalance | Status | Depth => return Ok(tick_answer(ask)),
            Trades => taji_brokerage::read::trades_batch(&[spy_trade(2), spy_trade(1)]),
            Quotes if span => {
                let rows: Vec<_> = [spy_quote(2), spy_quote(1)]
                    .iter()
                    .map(|q| {
                        taji_brokerage::read::QuoteRow::of_ticks(
                            "SPY",
                            Some(taji_alpaca::provider()),
                            Some(q),
                            None,
                        )
                    })
                    .collect();
                taji_brokerage::read::quotes_batch(&rows)
            }
            Quotes => {
                taji_brokerage::read::quotes_batch(&[taji_brokerage::read::QuoteRow::of_ticks(
                    "SPY",
                    Some(taji_alpaca::provider()),
                    Some(&spy_quote(1)),
                    Some(&spy_trade(2)),
                )])
            }
            _ => return ChainPlane.fetch(ask, policy, paid).await,
        };
        Ok(taji_brokerage::Answer {
            product: ask.product,
            parts: vec![taji_brokerage::Part {
                tried: Vec::new(),
                symbol: Some(crate::it("equity:SPY")),
                class: Some(InstrumentClass::Equity),
                provider: Some(taji_alpaca::provider()),
                source: taji_brokerage::Source::Vendor,
                fetched_at_utc: Some(CHAIN_AT),
                through_utc: span.then_some(CHAIN_AT),
                count: rows.num_rows(),
                clamped: false,
                rows: taji_brokerage::Rows::Batch(rows),
                error: None,
                cost_usd: None,
                segments: Vec::new(),
            }],
            missing: Vec::new(),
        })
    }
}

/// The symbol [`TypedPlane`] refuses on a several-symbol read, spelled to be
/// both an equity's and a dated future's.
pub(super) const REFUSED: &str = "NOPZ26";

/// A reference or tick read over several symbols, each answered as it is
/// alone; [`REFUSED`] is its `not_served` entry. `None` for any other ask.
fn each_symbol(ask: &taji_brokerage::Get) -> Option<taji_brokerage::Answer> {
    use taji_brokerage::DataProduct::{
        CorporateActions, Depth, Details, Earnings, Fundamentals, Imbalance, Instrument, News,
        Statistics, Status,
    };
    let one: fn(&taji_brokerage::Get) -> taji_brokerage::Answer = match ask.product {
        Instrument | Fundamentals | News | CorporateActions | Earnings => reference_answer,
        Details => details_answer,
        Statistics | Imbalance | Status | Depth => tick_answer,
        _ => return None,
    };
    if ask.symbols.len() < 2 {
        return None;
    }
    let mut answer = taji_brokerage::Answer {
        product: ask.product,
        parts: Vec::new(),
        missing: Vec::new(),
    };
    for symbol in &ask.symbols {
        if symbol.key() == REFUSED {
            answer.missing.push(taji_brokerage::Missing {
                product: ask.product,
                symbol: symbol.clone(),
                timeframe: None,
                error: taji_brokerage::ReadError::NotServed {
                    tried: Vec::new(),
                    product: ask.product,
                    class: Some(symbol.class().unwrap_or(InstrumentClass::Equity)),
                    skipped: Vec::new(),
                    reason: format!("{}: unknown", symbol.key()),
                },
            });
            continue;
        }
        let alone = taji_brokerage::Get {
            symbols: vec![symbol.clone()],
            ..ask.clone()
        };
        answer.parts.extend(one(&alone).parts);
    }
    Some(answer)
}

/// The short leg of [`SPY_PUT_VERTICAL`].
const SPY_PUT: &str = "SPY261016P00500000";

/// [`SPY_PUT`]'s print and then its book off Alpaca, at its [`chain_rows`]
/// quote.
fn put_ticks() -> (taji_brokerage::TradeTick, taji_brokerage::QuoteTick) {
    let put = |mut tick: Value| {
        tick["symbol"] = SPY_PUT.into();
        tick["class"] = "option".into();
        tick
    };
    let mut trade = put(json!(spy_trade(2)));
    trade["price"] = "1.75".into();
    trade["size"] = "4".into();
    let mut quote = put(json!(spy_quote(1)));
    for (field, word) in [
        ("bid_price", "1.70"),
        ("ask_price", "1.80"),
        ("bid_size", "40"),
        ("ask_size", "25"),
    ] {
        quote[field] = word.into();
    }
    (
        serde_json::from_value(trade).expect("a trade"),
        serde_json::from_value(quote).expect("a quote"),
    )
}

/// `/ws/market`'s `quotes` stream on SPY as [`super::ws`]'s pump frames it:
/// the client's ask, the `rows` frame (its header and Arrow) off SPY's print
/// then book with its day at [`CHAIN_AT`], and the symbol's status frame.
fn market_quotes(cache: &Path) -> Value {
    use taji_brokerage::Update;
    let plane = TypedPlane::new(Store::new(cache.to_path_buf()));
    let mut quoted = data::Quoted::default();
    quoted.fold(&Update::Trade(spy_trade(2)));
    let mut row = quoted
        .fold(&Update::Quote(spy_quote(1)))
        .expect("SPY's row");
    let at = jiff::Timestamp::from_second(CHAIN_AT).expect("an instant");
    let spy = ["equity:SPY".parse().expect("an item")];
    crate::block_on(data::Days::default().fill(std::slice::from_mut(&mut row), &spy, &plane, at));
    let status = super::ws::addressed(
        super::ws::live_status(taji_alpaca::provider(), None, None),
        "q1",
        "equity:SPY".into(),
    );
    json!({
        "ask": {"type": "stream", "id": "q1", "product": "quotes", "symbols": ["equity:SPY"]},
        "rows": {
            "header": {"type": "rows", "id": "q1", "history": false},
            "arrow": batch_record(&taji_brokerage::read::quotes_batch(&[row])),
        },
        "status": status,
    })
}

/// SPY's quote off Alpaca, quoted `ago` seconds before [`CHAIN_AT`] and
/// received a second later.
fn spy_quote(ago: i64) -> taji_brokerage::QuoteTick {
    let ns = |secs: i64| (secs * 1_000_000_000).to_string();
    serde_json::from_value(json!({"symbol": "SPY", "class": "equity",
        "provider": "alpaca", "bid_price": "501.24", "ask_price": "501.26", "bid_size": "300",
        "ask_size": "200", "ts_event": ns(CHAIN_AT - ago), "ts_init": ns(CHAIN_AT - ago + 1),
        "delayed": false}))
    .expect("a quote")
}

/// SPY's print off Alpaca, `ago` seconds before [`CHAIN_AT`] and received
/// then.
fn spy_trade(ago: i64) -> taji_brokerage::TradeTick {
    let ns = |secs: i64| (secs * 1_000_000_000).to_string();
    serde_json::from_value(json!({"symbol": "SPY", "class": "equity",
        "provider": "alpaca", "price": "501.25", "size": "100", "exchange": "V",
        "conditions": [], "ts_event": ns(CHAIN_AT - ago), "ts_init": ns(CHAIN_AT - ago),
        "delayed": false}))
    .expect("a trade")
}

/// A tick product's body as Databento answers it, its records as the
/// source keeps them (`ts_recv_ns` the instant Databento received one, the
/// read's cut): ESZ26's settlement and its open interest, the second received
/// after the fixture's `at`, which cuts it; SPY's two opening imbalances;
/// ESZ26's open; SPY's book, two levels.
fn tick_answer(ask: &taji_brokerage::Get) -> taji_brokerage::Answer {
    let at = |secs: i64, mut row: Value| {
        let ns = secs * 1_000_000_000;
        row["ts_recv_ns"] = ns.into();
        row["ts_event_ns"] = (ns - 1_250_000).into();
        row["ts_utc"] = secs.into();
        row["publisher_id"] = 1.into();
        row["instrument_id"] = 1001.into();
        row
    };
    let rows = match ask.product {
        taji_brokerage::DataProduct::Statistics => vec![
            at(
                CHAIN_AT - 50_400,
                json!({"dataset": "GLBX.MDP3", "stat_type": 3,
                "price": "5791.25", "quantity": null, "ts_ref_ns": (CHAIN_AT - 86_400) * 1_000_000_000,
                "update_action": 1, "stat_flags": 1, "channel_id": 1, "sequence": 1}),
            ),
            at(
                CHAIN_AT - 300,
                json!({"dataset": "GLBX.MDP3", "stat_type": 9,
                "price": null, "quantity": "2000000", "ts_ref_ns": (CHAIN_AT - 86_400) * 1_000_000_000,
                "update_action": 1, "stat_flags": 0, "channel_id": 1, "sequence": 2}),
            ),
        ],
        taji_brokerage::DataProduct::Imbalance => [(3_900, "4100"), (3_840, "2600")]
            .map(|(ago, imbalance)| {
                at(
                    CHAIN_AT - ago,
                    json!({"ref_price": "501.10", "cont_book_clr_price": "501.12",
                    "auct_interest_clr_price": "501.11", "paired_qty": "1250000",
                    "total_imbalance_qty": imbalance, "side": "B", "auction_type": "O",
                    "auction_time_ns": (CHAIN_AT - 3_600) * 1_000_000_000}),
                )
            })
            .to_vec(),
        taji_brokerage::DataProduct::Status => vec![at(
            CHAIN_AT - 1_800,
            json!({"action": 7,
            "reason": 0, "trading_event": 0, "is_trading": "Y", "is_quoting": "Y",
            "is_short_sell_restricted": "~"}),
        )],
        _ => vec![at(
            CHAIN_AT - 1,
            json!({"action": "A", "side": "B", "depth": 0,
            "price": "501.24", "size": 300, "flags": 128, "sequence": 3, "levels": [
                {"bid_px": "501.24", "ask_px": "501.26", "bid_sz": 300, "ask_sz": 200, "bid_ct": 3, "ask_ct": 2},
                {"bid_px": "501.23", "ask_px": "501.27", "bid_sz": 900, "ask_sz": 400, "bid_ct": 6, "ask_ct": 4}]}),
        )],
    };
    let body = json!({"provider": "databento", "fetched_at_utc": CHAIN_AT, "rows": rows});
    taji_trading::hub::native_answer(ask, &body)
}

/// `symbol`'s asset off Alpaca, as `instrument` and `search` read it.
fn asset(symbol: &str) -> Value {
    json!({"symbol": symbol, "name": "SPDR S&P 500 ETF Trust", "exchange": "ARCA",
        "class": "us_equity", "status": "active", "tradable": true, "shortable": true,
        "fractionable": true, "marginable": true, "cusip": "000000AA0",
        "price_increment": "0.01", "min_trade_increment": "0.000000001"})
}

/// A reference read's body as its source answered it, fetched at
/// [`CHAIN_AT`]: SPY's asset off Alpaca; two quarterly income statements off
/// Massive, each knowable the day after its filing (the fixture reads them at
/// 2026-06-01, which cuts the second); two Alpaca stories, the second
/// updated after the fixture's `at`, which cuts it; SPY's two dividends off
/// Massive; Alpaca's movers and most actives; two Massive quarters of earnings,
/// the second not yet reported, so known at the fetch.
fn reference_answer(ask: &taji_brokerage::Get) -> taji_brokerage::Answer {
    let symbol = ask.symbols.first().map_or("SPY".into(), |s| s.key());
    let symbol = symbol.as_str();
    let story = |id: i64, headline: &str, created: &str, updated: &str| {
        json!({"id": id, "headline": headline, "summary": "", "author": "Example author",
            "content": "<p>...</p>", "source": "example",
            "url": format!("https://example.com/news/{id}"), "symbols": [symbol],
            "created_at": created, "updated_at": updated})
    };
    // A vendor's action id is per symbol: another symbol's ids differ.
    let dividend = |id: &str, declared: &str, ex: &str, paid: &str, amount: f64| {
        let id = if symbol == "SPY" {
            id.to_string()
        } else {
            format!("{id}-{symbol}")
        };
        json!({"kind": "dividend", "id": id, "ticker": symbol, "declaration_date": declared,
            "ex_dividend_date": ex, "record_date": ex, "pay_date": paid,
            "cash_amount": amount, "currency": "USD", "frequency": 4,
            "distribution_type": "recurring"})
    };
    // A story is on one symbol's part alone: another symbol's ids differ.
    let first = 1_001
        + if symbol == "SPY" {
            0
        } else {
            100 * i64::from(symbol.as_bytes()[0])
        };
    let body = match ask.product {
        taji_brokerage::DataProduct::News => json!({"provider": "alpaca",
            "fetched_at_utc": CHAIN_AT, "rows": [
            story(first, "Example headline", "2026-10-08T12:30:00Z", "2026-10-08T12:30:00Z"),
            story(first + 1, "Another example headline", "2026-10-08T13:30:00Z", "2026-10-08T14:25:00Z")]}),
        taji_brokerage::DataProduct::CorporateActions => json!({"provider": "massive",
            "fetched_at_utc": CHAIN_AT, "rows": [
            dividend("DIV-1", "2026-06-19", "2026-06-20", "2026-07-31", 1.5),
            dividend("DIV-2", "2026-09-18", "2026-09-19", "2026-10-30", 1.75)]}),
        taji_brokerage::DataProduct::Screener => json!({"provider": "alpaca",
            "fetched_at_utc": CHAIN_AT, "market_type": "stocks",
            "last_updated": "2026-10-08T14:29:00Z",
            "gainers": [
                {"symbol": "ABCD", "price": 4.12, "change": 1.37, "percent_change": 49.82},
                {"symbol": "WXYZ", "price": 11.5, "change": 2.9, "percent_change": 33.72}],
            "losers": [{"symbol": "QRST", "price": 2.05, "change": -1.1, "percent_change": -34.92}],
            "most_actives": [{"symbol": "SPY", "volume": 31250000, "trade_count": 412000}]}),
        taji_brokerage::DataProduct::Fundamentals => json!({"provider": "massive",
            "fetched_at_utc": CHAIN_AT, "rows": [
            {"kind": "income", "tickers": [symbol], "timeframe": "quarterly",
             "period_end": "2025-03-31", "filing_date": "2025-04-30", "fiscal_year": 2025,
             "fiscal_quarter": 1, "revenue": 800000, "cost_of_revenue": 500000},
            {"kind": "income", "tickers": [symbol], "timeframe": "quarterly",
             "period_end": "2026-03-31", "filing_date": "2026-04-30", "fiscal_year": 2026,
             "fiscal_quarter": 1, "revenue": 1000000, "cost_of_revenue": 600000,
             "consolidated_net_income_loss": 250000},
            {"kind": "income", "tickers": [symbol], "timeframe": "quarterly",
             "period_end": "2026-06-30", "filing_date": "2026-07-30", "fiscal_year": 2026,
             "fiscal_quarter": 2, "revenue": 1100000, "net_income": 260000}]}),
        taji_brokerage::DataProduct::Instrument => json!({"provider": "alpaca",
            "fetched_at_utc": CHAIN_AT, "rows": [{"symbol": symbol, "raw": asset(symbol)}]}),
        taji_brokerage::DataProduct::Earnings => json!({"provider": "massive",
            "fetched_at_utc": CHAIN_AT, "rows": [
            {"ticker": symbol, "date": "2026-07-30", "time": "16:30:00", "date_status": "confirmed",
             "fiscal_year": 2026, "fiscal_period": "Q2", "estimated_eps": 1.1, "actual_eps": 1.25},
            {"ticker": symbol, "date": "2026-10-29", "time": "16:30:00", "date_status": "projected",
             "fiscal_year": 2026, "fiscal_period": "Q3", "estimated_eps": 1.3}]}),
        _ => json!({"provider": "alpaca", "fetched_at_utc": CHAIN_AT, "rows": [asset(symbol)]}),
    };
    taji_trading::hub::native_answer(ask, &body)
}

/// SPY's details as the hub composes them: one row, each column's source
/// named.
fn details_answer(ask: &taji_brokerage::Get) -> taji_brokerage::Answer {
    use taji_brokerage::reference::details::{Row, to_batch};
    let symbol = ask.symbols.first().map_or("SPY".into(), |s| s.key());
    let row = Row {
        symbol: symbol.clone(),
        knowable_utc: CHAIN_AT,
        name: Some("SPDR S&P 500 ETF Trust".into()),
        kind: Some("etf".into()),
        exchange: Some("AMEX".into()),
        cusip: Some("000000AA0".into()),
        tradable: Some(true),
        pe: Some(rust_decimal::Decimal::new(275, 1)),
        ex_dividend_date: "2026-09-19".parse().ok(),
        sources: [
            ("name", "alpaca"),
            ("exchange", "alpaca"),
            ("cusip", "alpaca"),
            ("tradable", "alpaca"),
            ("kind", "schwab"),
            ("pe", "schwab"),
            ("ex_dividend_date", "schwab"),
        ]
        .map(|(column, provider)| taji_brokerage::reference::Source {
            column: column.into(),
            provider: provider.into(),
        })
        .into(),
        ..Row::default()
    };
    taji_brokerage::Answer {
        product: ask.product,
        parts: vec![taji_brokerage::Part {
            tried: Vec::new(),
            symbol: ask.symbols.first().cloned(),
            class: Some(InstrumentClass::Equity),
            provider: None,
            source: taji_brokerage::Source::Vendor,
            fetched_at_utc: Some(CHAIN_AT),
            through_utc: None,
            count: 1,
            clamped: false,
            rows: taji_brokerage::Rows::Batch(to_batch(&[row]).expect("a details row")),
            error: None,
            cost_usd: None,
            segments: Vec::new(),
        }],
        missing: Vec::new(),
    }
}

/// A store holding one registered table, `vix1d`: two daily closes knowable
/// at 20:00 New York.
fn series_store() -> tempfile::TempDir {
    use taji_trading::hub::store::{Available, Custom, Kind, Origin, Provenance, Table};
    let cache = tempfile::tempdir().expect("a temp cache");
    let table = Table {
        columns: vec!["value".to_string()],
        rows: vec![
            (day("2024-01-02"), vec![13.2]),
            (day("2024-01-03"), vec![14.1]),
        ],
    };
    let provenance = Provenance {
        id: store::custom_id("vix1d", 1),
        origin: Origin::Custom(Custom {
            name: "vix1d".to_string(),
            version: 1,
            sha256: "aa00000000000000000000000000000000000000000000000000000000000011".to_string(),
            kind: Kind::Series,
            columns: table.columns.clone(),
            source: "CBOE daily file".to_string(),
            url: None,
            how: None,
            available: Some(Available::LocalTime {
                local_time: "20:00".to_string(),
                zone: "America/New_York".to_string(),
            }),
            from_utc: Some(day("2024-01-02")),
            to_utc: Some(day("2024-01-03")),
            arrived: Vec::new(),
        }),
        fetched_at_utc: 0,
        cost_usd: Decimal::ZERO,
        rows: 2,
        desk_id: desk_id().to_string(),
    };
    store::write_table(cache.path(), &provenance, &table).expect("the table");
    cache
}

/// One `/ws/market` `status` frame: subscription `b1` on SPY's extended 1m
/// bars, live off Alpaca, its history TradeStation's then Alpaca's.
fn market_status() -> Value {
    use crate::tree::{Provenance, Source};
    use taji_brokerage::Segment;
    use taji_types::LivenessState;
    let segment = |provider, from_utc, to_utc| Segment {
        provider,
        from_utc,
        to_utc,
    };
    let record = Provenance {
        source: Some(Source::Provider(taji_alpaca::provider())),
        error: None,
        liveness: LivenessState::Live,
        delay_s: None,
        last_tick_utc: Some(CHAIN_AT),
        session: Some("extended"),
        adjusted: Some(true),
        gaps: Vec::new(),
        segments: vec![
            segment(
                taji_tradestation::provider(),
                CHAIN_AT - 2 * 86_400,
                CHAIN_AT - 86_400,
            ),
            segment(taji_alpaca::provider(), CHAIN_AT - 86_400, CHAIN_AT),
        ],
        older: None,
        older_error: None,
        partial: false,
        prev_close: Some(rust_decimal::Decimal::new(68_512, 2)),
        spent: vec![taji_tradestation::provider(), taji_alpaca::provider()],
    };
    let key = crate::data::SubscriptionKey::new(
        crate::it("equity:SPY"),
        taji_types::Timeframe::OneMinute,
    );
    let scope = |name: &'static str, draws| {
        taji_brokerage::queue::Budget::new(name, 200, std::time::Duration::from_secs(60))
            .spend()
            .as_scope(name, draws)
    };
    let logins = [
        taji_trading::LoginLimits {
            provider: taji_alpaca::provider(),
            login: "0000A".into(),
            limits: vec![
                scope("data", &["bars", "quotes"]),
                scope("trading", &["orders", "account"]),
            ],
        },
        taji_trading::LoginLimits {
            provider: taji_tradestation::provider(),
            login: "0000B".into(),
            limits: vec![scope("bar_credits", &["bars"])],
        },
    ];
    let candidate = |provider, reason: Option<&'static str>| taji_trading::hub::source::Candidate {
        provider,
        serves: reason.is_none(),
        tier: Some(taji_brokerage::data_request::Access::Realtime),
        basis: taji_types::Adjustment::SplitSpinoff,
        reason,
    };
    let providers = [
        candidate(taji_alpaca::provider(), None),
        candidate(taji_tradestation::provider(), None),
        candidate(taji_databento::provider(), Some("not_linked")),
    ];
    let status = super::ws::sourced(
        super::ws::status(&record),
        super::limits::drawn(&logins, &record.spent, "bars", key.symbol.class()),
        providers.iter().map(super::ws::candidate).collect(),
        Vec::new(),
        None,
    );
    super::to_wire(super::ws::addressed(status, "b1", key.symbol().to_string()))
}

/// The SPY 500/495 put vertical sold for a credit, off [`chain_rows`].
pub(super) fn spy_put_vertical() -> taji_brokerage::spread::Net {
    use taji_brokerage::intent::{Leg, Side};
    let legs: Vec<Leg> = [
        (Side::Sell, "SPY261016P00500000"),
        (Side::Buy, "SPY261016P00495000"),
    ]
    .into_iter()
    .map(|(side, contract)| Leg {
        instrument: match format!("option:{contract}").parse() {
            Ok(taji_brokerage::Subject::Instrument(option)) => option,
            other => panic!("an option: {other:?}"),
        },
        side,
        ratio: 1,
        effect: None,
    })
    .collect();
    modelled(&legs)
}

/// `legs` priced off [`chain_rows`].
fn modelled(legs: &[taji_brokerage::intent::Leg]) -> taji_brokerage::spread::Net {
    let chain = chain_rows();
    let rows: Vec<_> = legs
        .iter()
        .filter_map(|leg| {
            chain
                .iter()
                .find(|row| row.contract == leg.instrument.id())
                .cloned()
        })
        .collect();
    taji_brokerage::spread::Net {
        net: taji_brokerage::spread::net(legs, &rows).expect("every leg quoted"),
        legs: legs
            .iter()
            .zip(rows)
            .map(|(leg, row)| taji_brokerage::spread::NetLeg {
                instrument: leg.instrument.clone(),
                side: leg.side,
                ratio: leg.ratio,
                row: taji_trading::hub::products::stated_row(row),
            })
            .collect(),
        provider: taji_tradestation::provider(),
        spot: None,
        feed: None,
    }
}

/// Five classes listed under a section: one row streaming after the close,
/// one with no previous close, one refused, two the feed has not answered.
/// A product column and a tool column are added: AAPL has a cell in each,
/// every other row none.
fn watchlist(id: taji_types::DeskId) -> Value {
    use crate::reach::tests::{Hub, landed, ranked, store, wall};
    use crate::watchlist::Quote;
    use taji_pane_layout::{ProductColumn, ToolColumn, WatchColumn};
    const AT: i64 = 1_800_000_000;
    let table = "6f1c2a40-5b7e-4d21-9a3c-0e8b7d5f4a12";
    let dir = tempfile::tempdir().expect("a temp desk dir");
    store(dir.path(), &ranked(table, AT, 1));
    let runs = crate::study::runs::Runs::default();
    let hub = Hub::default();
    hub.row("equity:AAPL", AT, 240.0, None);
    (hub.refuse.lock().unwrap()).insert(
        "index:$SPX".into(),
        "toy serves no index toy-k7.levels".into(),
    );
    let mut cells = crate::reach::Cells::default();
    let wanted = ["equity:AAPL", "index:$SPX"].map(|symbol| (wall("call_wall"), crate::it(symbol)));
    cells.ask(
        wanted,
        runs.reach(),
        || hub.reader(),
        AT,
        std::time::Instant::now(),
    );
    landed(&mut cells, runs.reach());
    let mut desk = meta(id);
    desk.watchlists.columns.extend([
        WatchColumn::Product {
            product: ProductColumn {
                label: Some("Call wall".into()),
                ..wall("call_wall")
            },
        },
        WatchColumn::Tool {
            tool: ToolColumn {
                table: table.into(),
                column: "gap".into(),
                label: Some("Movers · Gap".into()),
            },
        },
    ]);
    desk.watchlist = [
        "equity:AAPL",
        "###Futures",
        "continuous:ES.c.0",
        "crypto:BTC/USD",
        "option:AAPL260925C00120000",
        "index:$SPX",
    ]
    .map(|row| match row.strip_prefix("###") {
        Some(name) => taji_pane_layout::Listed::Section(name.into()),
        None => taji_pane_layout::Listed::Item(crate::it(row)),
    })
    .to_vec();
    Tree::new(id)
        .with_meta(desk)
        .with_studies(runs)
        .with_path(Some(dir.path().to_path_buf()))
        .with_watchlist(|symbol| match symbol.to_string().as_str() {
            "equity:AAPL" => Some(Quote {
                last: Some(d(231.5)),
                last_at: Some(1_800_000_001),
                prev_close: Some(d(228.25)),
                stated_volume: None,
                volume: Some(d(41_250_118.0)),
                session_close: Some(d(230.75)),
                extended_from: Some(1_800_000_000),
                source: Some("alpaca".into()),
                refused: None,
            }),
            "continuous:ES.c.0" => Some(Quote {
                last: Some(d(6_012.25)),
                source: Some("databento".into()),
                ..Quote::default()
            }),
            "crypto:BTC/USD" => Some(Quote {
                refused: Some("no linked provider streams quotes".into()),
                ..Quote::default()
            }),
            _ => None,
        })
        .read(&node("watchlist"))
        .expect("the watchlist")
}

/// Stock trading shelved on AAPL 5m, Options active and paneless.
fn layouts(id: taji_types::DeskId) -> Value {
    use taji_pane_layout::persist::{DeskLayoutRecord, LayoutSlot, ShelvedLayout};
    use taji_pane_layout::{PaneKindRecord, PaneRecord};
    let mut desk = taji_pane_layout::Desk::new(taji_pane_layout::PaneLayout::create());
    desk.id = id;
    desk.layouts = vec![
        LayoutSlot {
            id: 1,
            name: "Stock trading".into(),
            shelved: Some(ShelvedLayout {
                layout: DeskLayoutRecord::Empty,
                popup: None,
                panes: vec![PaneRecord {
                    pane_id: 1,
                    kind: PaneKindRecord::Chart,
                    symbol: Some(crate::it("equity:AAPL")),
                    timeframe: Some(taji_types::Timeframe::FiveMinute),
                    window: None,
                    window_label: None,
                    visible_range: None,
                    indicators: Vec::new(),
                    props: serde_json::Value::Null,
                }],
                agent_pane_provenance: BTreeMap::new(),
                chart_pane_id: Some(1),
                pane_views: BTreeMap::new(),
                popup_rect: None,
                sync: Default::default(),
            }),
        },
        LayoutSlot {
            id: 2,
            name: "Options".into(),
            shelved: None,
        },
    ];
    Tree::from_desk(&desk)
        .read(&node("layouts"))
        .expect("the layouts")
}

/// The fixture Desk's first RKLB annotation, by its stable path.
fn drawing() -> Value {
    let tree = tree();
    let oid = tree.read(&node("chart/objects")).expect("the objects")[0]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    tree.read(&node(&format!("drawings/{oid}")))
        .expect("the drawing")
}

/// A path study with splits, nearest days and bins, run over synthetic 5m sessions.
fn study() -> Value {
    use crate::study::run::tests::{near_spec, run_on, sessions_5m};
    use crate::study::runs::{RunState, StudyRun};
    let (bars, at) = sessions_5m();
    let dir = tempfile::tempdir().expect("a temp desk dir");
    let spec = near_spec(&at, &bars);
    let card = run_on(spec.clone(), &bars, dir.path()).expect("runs").card;
    super::to_wire(StudyRun {
        id: "0199a1b2-0000-7000-8000-00000000d5d1".into(),
        spec: Some(spec),
        state: RunState::Done,
        done: 1,
        of: 1,
        card: Some(card),
        reason: None,
        kept_utc: None,
        due: crate::study::runs::Due::Close,
        elapsed_ms: Some(1400),
        refused: None,
    })
}

/// `taji-register list` on a machine with three agents: one running
/// [`BRIDGE`], one the bridge an older install left, one never registered.
fn platforms() -> Vec<agents::Platform> {
    serde_json::from_value(json!([
        {"id": "claude-code", "name": "Claude Code", "config": "~/.claude.json", "registered": true, "command": BRIDGE},
        {"id": "cursor", "name": "Cursor", "config": "~/.cursor/mcp.json", "registered": true, "command": "/home/user/.taji/bin/taji-mcp"},
        {"id": "codex", "name": "Codex", "config": "~/.codex/config.toml", "registered": false, "command": null},
    ]))
    .expect("platforms")
}

/// `order-kinds.schema.json`, one `{class, schema}` row per order door in
/// [`InstrumentClass::ORDERABLE`]'s order (an array: a `Value` object sorts its
/// keys): the window's `kind.test.ts` checks its kinds against each door.
fn class_schemas() -> Vec<(String, Value)> {
    let doors = InstrumentClass::ORDERABLE
        .into_iter()
        .map(|class| json!({ "class": class.wire(), "schema": super::order_schema() }))
        .collect();
    vec![("order-kinds.schema".to_string(), Value::Array(doors))]
}

/// A `taji_brokerage::read` type as JSON Schema, inlined as
/// [`super::order_schema`] is.
fn read_schema<T: schemars::JsonSchema>() -> Value {
    let mut settings = schemars::generate::SchemaSettings::draft2020_12();
    settings.inline_subschemas = true;
    let mut schema = serde_json::to_value(settings.into_generator().into_root_schema_for::<T>())
        .expect("a schema prints");
    super::unkeyed(&mut schema);
    schema
}

/// `data-read.schema.json`, the read contract's schemas by name, and
/// `data-read-examples.json`, one `{example, schema, value}` per shape it
/// answers, each built from its types.
fn read_shapes() -> Vec<(String, Value)> {
    use taji_brokerage::{Answer, ReadError, Update};
    let schemas = json!({
        "Answer": read_schema::<Answer>(),
        "ReadError": read_schema::<ReadError>(),
        "Update": read_schema::<Update>(),
    });
    let examples = read_examples()
        .into_iter()
        .map(|(example, schema, value)| json!({"example": example, "schema": schema, "value": value}))
        .collect();
    vec![
        ("data-read.schema".to_string(), schemas),
        ("data-read-examples".to_string(), Value::Array(examples)),
    ]
}

/// The contract's examples, at 2026-10-08 14:30 UTC.
#[allow(clippy::too_many_lines)]
fn read_examples() -> Vec<(&'static str, &'static str, Value)> {
    use InstrumentClass::{Equity, Forex, Index};
    use rust_decimal::Decimal;
    use taji_brokerage::{
        Answer, Bar, DataProduct, Missing, Part, QuoteTick, ReadError, Rows, Skipped, Source,
        TradeTick, Update,
    };
    use taji_types::Timeframe;

    let at = day("2026-10-08") + 14 * 3_600 + 30 * 60;
    let dec = |n: i64, scale: u32| Some(Decimal::new(n, scale));
    let part = |symbol: Option<&str>, class, provider, source, rows: Rows, count| Part {
        tried: Vec::new(),
        symbol: symbol.map(crate::it),
        class,
        provider: Some(provider),
        source,
        fetched_at_utc: Some(at),
        through_utc: None,
        count,
        clamped: false,
        rows,
        error: None,
        cost_usd: None,
        segments: Vec::new(),
    };
    let answer = |product, parts, missing| {
        json!(Answer {
            product,
            parts,
            missing
        })
    };
    const NS: i64 = 1_000_000_000;
    let trade = |symbol: &str, class, provider, last: i64, size, ts_init: i64| TradeTick {
        symbol: symbol.into(),
        class,
        provider,
        price: Decimal::new(last, 2),
        size,
        exchange: None,
        conditions: Vec::new(),
        ts_event: Some((ts_init - 1) * NS + 250_000_000),
        ts_init: ts_init * NS,
        delayed: Some(false),
        last_eligible: None,
        aggressor: None,
        off_exchange: None,
        bid: None,
        ask: None,
        side: None,
    };
    let quote = |symbol: &str, provider, last: i64, ts_init: i64| QuoteTick {
        volume: None,
        day: None,
        symbol: symbol.into(),
        class: Equity,
        provider,
        bid_price: dec(last - 1, 2),
        ask_price: dec(last + 1, 2),
        bid_size: dec(300, 0),
        ask_size: dec(200, 0),
        ts_event: Some((ts_init - 1) * NS + 500_000_000),
        ts_init: ts_init * NS,
        delayed: Some(false),
        halted: None,
        session: None,
    };
    let native = Rows::Native;

    let msft = Missing {
        product: DataProduct::Bars,
        symbol: crate::it("equity:MSFT"),
        timeframe: None,
        error: ReadError::RateLimited {
            tried: Vec::new(),
            provider: taji_alpaca::provider(),
            rest_after: Some(1_790_000_060),
            reason: "alpaca: 429 Too Many Requests".into(),
        },
    };

    let streamed = quote("AAPL", taji_tradestation::provider(), 22_725, at - 2);
    let search = |class, symbol: &str, description: &str| {
        part(
            None,
            class,
            taji_tradestation::provider(),
            Source::Vendor,
            native(vec![json!({
                "Name": symbol, "Description": description, "ts_utc": at,
            })]),
            1,
        )
    };

    let one = taji_types::OHLCV {
        time: at,
        open: d(227.0),
        high: d(227.5),
        low: d(226.75),
        close: d(227.25),
        volume: d(18_400.0),
        vwap: Some(d(227.1)),
        ..taji_types::OHLCV::default()
    };

    vec![
        (
            "search with no class",
            "Answer",
            answer(
                DataProduct::Search,
                vec![
                    search(Some(Equity), "SPY", "SPDR S&P 500 ETF Trust"),
                    search(Some(Index), "$SPX.X", "S&P 500 Index"),
                ],
                Vec::new(),
            ),
        ),
        (
            "a whole-ask refusal",
            "ReadError",
            json!(ReadError::NotServed {
                tried: Vec::new(),
                product: taji_brokerage::DataProduct::Bars,
                class: Some(Forex),
                skipped: vec![
                    Skipped {
                        provider: taji_alpaca::provider(),
                        reason: "no forex".into(),
                        continuous: false,
                    },
                    Skipped {
                        provider: taji_databento::provider(),
                        reason: "no forex".into(),
                        continuous: false,
                    },
                ],
                reason: "alpaca: no forex; databento: no forex".into(),
            }),
        ),
        (
            "stream: closed",
            "Update",
            json!(Update::Closed {
                symbol: crate::it("equity:AAPL"),
                provider: taji_alpaca::provider(),
                timeframe: Timeframe::OneMinute,
                bar: Bar::from(one),
            }),
        ),
        (
            "stream: forming",
            "Update",
            json!(Update::Forming {
                symbol: crate::it("equity:AAPL"),
                provider: taji_alpaca::provider(),
                timeframe: Timeframe::FiveMinute,
                bar: Bar::from(one),
            }),
        ),
        ("stream: quote", "Update", json!(Update::Quote(streamed))),
        (
            "stream: trade",
            "Update",
            json!(Update::Trade(TradeTick {
                conditions: vec!["@".into()],
                ..trade(
                    "AAPL",
                    Equity,
                    taji_alpaca::provider(),
                    22_725,
                    dec(100, 0),
                    at
                )
            })),
        ),
        (
            "stream: lapsed",
            "Update",
            json!(Update::Lapsed {
                product: DataProduct::Bars,
                symbol: crate::it("equity:AAPL"),
                timeframe: Some(Timeframe::OneMinute),
                reason: "alpaca: stream closed by the vendor".into(),
            }),
        ),
        (
            "stream: refused",
            "Update",
            json!(Update::Refused(Missing {
                timeframe: Some(Timeframe::OneMinute),
                ..msft
            })),
        ),
    ]
}

pub(super) fn path(name: &str) -> PathBuf {
    Path::new(crate::CRATE_DIR)
        .join("tests/fixtures/wire")
        .join(format!("{name}.json"))
}

fn coverage_dir() -> PathBuf {
    Path::new(env!("TAJI_CHECKOUT")).join("docs/reference/coverage")
}

/// `docs/reference/coverage/README.md`, the coverage node's overview, `docs/reference/coverage/data.md`,
/// and one `docs/reference/coverage/<provider>.md` per provider word.
fn coverage_docs() -> Vec<(PathBuf, String)> {
    let node = body(&coverage::read(
        &[],
        &[],
        &[],
        &taji_trading::hub::grants::Grants::default(),
        &[],
    ));
    std::iter::once((coverage_dir().join("README.md"), coverage::render(&node)))
        .chain(coverage::providers(&node).into_iter().map(|word| {
            (
                coverage_dir().join(format!("{word}.md")),
                coverage::render_provider(&node, &word),
            )
        }))
        .chain(std::iter::once((
            coverage_dir().join("data.md"),
            coverage::render_data_grid(&node),
        )))
        .chain(std::iter::once((
            coverage_dir().join("panels.md"),
            coverage::render_panels(),
        )))
        .chain(std::iter::once((
            coverage_dir().join("ranks.md"),
            coverage::render_ranks(),
        )))
        .collect()
}

/// The kernel's own top-level `version` prints as `[VERSION]`, so a release bump rewrites no fixture.
fn text(value: &Value) -> String {
    let mut value = value.clone();
    if let Some(v) = value.get_mut("version").filter(|v| *v == crate::VERSION) {
        *v = Value::from("[VERSION]");
    }
    serde_json::to_string_pretty(&value).expect("a node prints") + "\n"
}

/// ```text
/// cargo test -p taji --lib wire::fixture::write_the_wire_fixture -- --ignored
/// ```
#[test]
#[ignore = "dev tool: writes tests/fixtures/wire/<name>.json"]
fn write_the_wire_fixture() {
    let _guard = vault::SESSION_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let shapes = shapes()
        .into_iter()
        .map(|(name, value)| (name.to_string(), value));
    for (name, value) in shapes
        .chain(class_schemas())
        .chain(read_shapes())
        .chain([plugin_rows()])
    {
        write(path(&name), &text(&value));
        println!("wrote {}", path(&name).display());
    }
    for (md, table) in coverage_docs() {
        write(md.clone(), &table);
        println!("wrote {}", md.display());
    }
    let document = super::answers::document(&composed());
    write(wire_document(), &text(&document));
    println!("wrote {}", wire_document().display());
    write(wire_ts(), &super::typescript::render(&document));
    println!("wrote {}", wire_ts().display());
    let held = std::fs::read_to_string(taji_schema()).expect("schema/taji.json reads");
    write(taji_schema(), &with_the_kernels(&held));
    println!("wrote {}", taji_schema().display());
}

fn taji_schema() -> PathBuf {
    Path::new(env!("TAJI_CHECKOUT")).join("schema/taji.json")
}

/// `held`, `schema/taji.json`'s text, its last `$defs` the kernel's: an
/// expected answer's file and `Strategy*`, spliced as text, for the rest is
/// written by hand in its own order.
fn with_the_kernels(held: &str) -> String {
    const END: &str = "\n  }\n}\n";
    let mut defs = crate::expected::defs();
    defs.extend(contract::DEFS.clone());
    let at = (defs.keys())
        .filter_map(|name| held.find(&format!("\n    \"{name}\": ")))
        .min()
        .or_else(|| held.rfind(END))
        .expect("`$defs` ends the file");
    let defs = serde_json::to_string_pretty(&defs).expect("the defs print");
    let defs = (defs.strip_prefix('{')).and_then(|defs| defs.strip_suffix("\n}"));
    let defs = defs.expect("an object").replace('\n', "\n  ");
    format!("{},{defs}{END}", held[..at].trim_end_matches(','))
}

fn wire_document() -> PathBuf {
    Path::new(env!("TAJI_CHECKOUT")).join("schema/wire.json")
}

fn wire_ts() -> PathBuf {
    Path::new(env!("TAJI_CHECKOUT")).join("packages/wire/wire.ts")
}

/// The mock's plugin rows: by id, each in-tree manifest's card, details, mark,
/// products and layers as `GET /read/plugins` lists them (its package served),
/// less `readiness`, which is the links'.
fn plugin_rows() -> (String, Value) {
    let world = crate::plugin::readiness::World::default();
    let plugins = Path::new(env!("TAJI_CHECKOUT")).join("plugins");
    let mut rows = BTreeMap::new();
    for dir in std::fs::read_dir(plugins).expect("plugins/ reads") {
        let path = dir
            .expect("a plugins/ entry")
            .path()
            .join("taji-plugin.toml");
        let Ok(toml) = std::fs::read_to_string(&path) else {
            continue;
        };
        let m = taji_plugin::Manifest::try_parse(&toml)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut layers = json!(crate::plugin::layers_of(&m, &world));
        for layer in layers.as_array_mut().expect("layer rows") {
            layer.as_object_mut().expect("a row").remove("readiness");
        }
        let row = json!({
            "id": m.id,
            "name": m.name,
            "version": m.version,
            "card": m.card.as_ref().map(crate::plugin::PluginCard::from),
            "details": crate::plugin::details_row(&m, true),
            "mark": crate::plugin::mark_row(&m),
            "products": crate::plugin::products(&m),
            "layers": layers,
        });
        rows.insert(m.id, row);
    }
    ("plugin-rows".to_string(), json!(rows))
}

/// `get/statistics`, `get/imbalance`, `get/status` and `get/depth` over two
/// symbols are one answer: each symbol's rows, each naming its symbol.
#[test]
fn the_four_tick_products_answer_two_symbols() {
    use arrow::array::AsArray;
    let _vendors = composed();
    let cache = tempfile::tempdir().expect("a cache");
    let rows = |tail: &str| {
        let request = super::Request {
            method: "GET".into(),
            path: format!("/get/{tail}"),
            body: Vec::new(),
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            asked: None,
            pane: None,
        };
        let store = Store::new(cache.path().to_path_buf());
        let hub: std::sync::Arc<dyn taji_trading::hub::HistoryPlane> =
            std::sync::Arc::new(TypedPlane::new(store.clone()));
        let reply =
            data::intercept(&request, &store, &hub, CHAIN_AT, &|_| None).expect("a data route");
        let body = String::from_utf8_lossy(&reply.body).into_owned();
        assert_eq!(reply.status, 200, "{tail}: {body}");
        let batch = taji_brokerage::read::decode_ipc(&reply.body).expect("an IPC stream");
        batch
            .column_by_name("symbol")
            .expect("symbol")
            .as_string::<i32>()
            .iter()
            .map(|s| s.unwrap_or_default().to_string())
            .collect::<Vec<_>>()
    };
    let span = format!("from={}&to={CHAIN_AT}", CHAIN_AT - 86_400);
    for (product, class, one, two) in [
        ("statistics", "future", "ESZ26", "NQZ26"),
        ("imbalance", "equity", "SPY", "QQQ"),
        ("status", "future", "ESZ26", "NQZ26"),
        ("depth", "equity", "SPY", "QQQ"),
    ] {
        let alone = rows(&format!("{product}?symbols={class}:{one}&{span}"));
        let both = rows(&format!(
            "{product}?symbols={class}:{one},{class}:{two}&{span}"
        ));
        assert!(!alone.is_empty(), "{product}");
        let named = |symbol: &str| both.iter().filter(|s| *s == symbol).count();
        assert_eq!(
            (named(one), named(two)),
            (alone.len(), alone.len()),
            "{product}: {both:?}"
        );
    }
}

/// `get/fundamentals` carries the kernel's figures: a cost negative, the
/// change on the quarter a year back, the net margin.
#[test]
fn the_fundamentals_read_carries_the_kernels_figures() {
    let _vendors = composed();
    let _guard = vault::SESSION_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let cache = tempfile::tempdir().expect("a cache dir");
    let reply = typed_reply(
        "fundamentals?symbols=equity:SPY&kind=income&at=1780272000",
        cache.path(),
    );
    let batch = taji_brokerage::read::decode_ipc(&reply.body).expect("an IPC stream");
    let figures = |column: &str| -> Vec<(String, String, Option<String>)> {
        use arrow::array::{Array, AsArray, Decimal128Array};
        let line = batch
            .column_by_name("line")
            .expect("line")
            .as_string::<i32>();
        let end = batch.column_by_name("period_end_date").expect("end");
        let end = arrow::util::display::ArrayFormatter::try_new(
            end,
            &arrow::util::display::FormatOptions::default(),
        )
        .expect("a formatter");
        let value = batch.column_by_name(column).expect("column");
        let value = value
            .as_any()
            .downcast_ref::<Decimal128Array>()
            .expect("a decimal column");
        (0..batch.num_rows())
            .map(|i| {
                (
                    line.value(i).to_string(),
                    end.value(i).to_string(),
                    taji_brokerage::read::dec_at(value, i).map(|d| d.to_string()),
                )
            })
            .collect()
    };
    let at = |rows: &[(String, String, Option<String>)], line: &str, end: &str| {
        rows.iter()
            .find(|(l, e, _)| l == line && e == end)
            .and_then(|(_, _, v)| v.clone())
    };
    let (values, growth) = (figures("value"), figures("growth_pct"));
    assert_eq!(
        at(&values, "cost_of_revenue", "2026-03-31").as_deref(),
        Some("-600000")
    );
    assert_eq!(at(&growth, "revenue", "2026-03-31").as_deref(), Some("25"));
    assert_eq!(
        at(&growth, "cost_of_revenue", "2026-03-31").as_deref(),
        Some("-20")
    );
    assert_eq!(at(&growth, "revenue", "2025-03-31"), None);
    assert_eq!(
        at(&values, "net_margin", "2026-03-31").as_deref(),
        Some("25")
    );
}

/// A `spread:` quote answers Arrow, every figure the net the hub read: the
/// set's on each leg's row, and each leg named as `kind.Spread.legs` takes
/// it beside its quoted row.
#[test]
fn a_legs_read_answers_its_net_as_arrow() {
    use arrow::array::AsArray;
    use arrow::datatypes::{Decimal128Type, TimestampMicrosecondType, UInt32Type};
    let cache = tempfile::tempdir().expect("a temp dir");
    let reply = legs_reply(cache.path());
    assert_eq!(reply.content_type, data::ARROW);
    let batch = taji_brokerage::read::decode_ipc(&reply.body).expect("an IPC stream");
    let column = |name: &str| batch.column_by_name(name).expect(name);
    let text = |name: &str, i: usize| column(name).as_string::<i32>().value(i).to_string();
    let dec = |name: &str, i: usize| {
        taji_brokerage::read::dec_at(column(name).as_primitive::<Decimal128Type>(), i)
    };
    let mut net = spy_put_vertical();
    (net.spot, net.feed) = (Some(Decimal::new(50_125, 2)), Some("indicative".into()));
    assert_eq!(
        (net.net.bid, net.net.ask, net.net.mid),
        (
            Decimal::new(-6, 1),
            Decimal::new(-4, 1),
            Decimal::new(-5, 1)
        )
    );
    assert_eq!(batch.num_rows(), net.legs.len());
    for (i, leg) in net.legs.iter().enumerate() {
        assert_eq!(text("provider", i), "tradestation");
        assert_eq!(text("feed", i), "indicative");
        assert_eq!(dec("net_bid", i), Some(net.net.bid));
        assert_eq!(dec("net_ask", i), Some(net.net.ask));
        assert_eq!(dec("net_mid", i), Some(net.net.mid));
        assert_eq!(
            column("net_ts")
                .as_primitive::<TimestampMicrosecondType>()
                .value(i),
            net.net.ts.expect("dated").as_microsecond()
        );
        assert_eq!(dec("spot", i), net.spot);
        let named: taji_brokerage::intent::Leg = serde_json::from_value(json!({
            "instrument": text("instrument", i),
            "side": text("side", i),
            "ratio": column("ratio").as_primitive::<UInt32Type>().value(i),
        }))
        .expect("a spread leg");
        assert_eq!(
            (&named.instrument, named.side, named.ratio),
            (&leg.instrument, leg.side, leg.ratio)
        );
    }
    let rows = taji_brokerage::read::chain_rows(&batch).expect("the legs' rows");
    let quoted: Vec<_> = net.legs.iter().map(|leg| leg.row.clone()).collect();
    assert_eq!(rows, quoted);
    assert_eq!(text("contract", 0), "SPY261016P00500000");
    assert_eq!(
        (rows[0].bid, rows[0].ask, rows[0].facts.multiplier),
        (
            Some(Decimal::new(170, 2)),
            Some(Decimal::new(180, 2)),
            Some(Decimal::ONE_HUNDRED)
        )
    );
}

/// Compared as TEXT, as the tree's snapshot is (`tree/tests.rs`): a re-read
/// fixture would differ from the values by an ulp and pin nothing.
#[test]
fn the_wire_fixture_is_the_kernels() {
    let _guard = vault::SESSION_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let shapes = shapes()
        .into_iter()
        .map(|(name, value)| (name.to_string(), value));
    for (name, value) in shapes
        .chain(class_schemas())
        .chain(read_shapes())
        .chain([plugin_rows()])
    {
        let got = std::fs::read_to_string(path(&name)).unwrap_or_default();
        assert_eq!(
            got,
            text(&value),
            "tests/fixtures/wire/{name}.json is stale: cargo test -p taji --lib wire::fixture::write_the_wire_fixture -- --ignored"
        );
    }
    let docs = coverage_docs();
    for (md, table) in &docs {
        assert_eq!(
            std::fs::read_to_string(md).unwrap_or_default(),
            *table,
            "{} is stale: cargo test -p taji --lib wire::fixture::write_the_wire_fixture -- --ignored",
            md.display()
        );
    }
    for entry in std::fs::read_dir(coverage_dir()).expect("docs/reference/coverage reads") {
        let name = entry.expect("a docs/reference/coverage entry").file_name();
        assert!(
            docs.iter()
                .any(|(md, _)| md.file_name() == Some(name.as_os_str())),
            "docs/reference/coverage/{} is stray/stale: cargo test -p taji --lib wire::fixture::write_the_wire_fixture -- --ignored",
            name.to_string_lossy()
        );
    }
    for (name, key) in RECORDED {
        let (method, route) = key
            .split_once(' ')
            .expect("a TYPED key is `<METHOD> <route>`");
        let body = std::fs::read_to_string(path(name)).unwrap_or_default();
        super::answers::conforms(
            method,
            &route.replace(['<', '>'], ""),
            "",
            200,
            "application/json",
            &body,
        )
        .unwrap_or_else(|fault| panic!("tests/fixtures/wire/{name}.json: {fault}"));
    }
    let document = super::answers::document(&composed());
    // schemars numbers a second type of one name (`Leg2` beside `Leg`): each noun is named once.
    let schemas = document["components"]["schemas"].as_object();
    let twice: Vec<&String> = (schemas.into_iter())
        .chain([&*contract::DEFS])
        .flat_map(|held| held.keys().map(move |name| (held, name)))
        .filter(|(held, name)| {
            let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
            stem.len() < name.len() && held.contains_key(stem)
        })
        .map(|(_, name)| name)
        .collect();
    assert!(twice.is_empty(), "two types share a name: {twice:?}");
    // `assert!`, not `assert_eq!`: two megabytes either side would bury the message.
    assert!(
        std::fs::read_to_string(wire_document()).unwrap_or_default() == text(&document),
        "schema/wire.json is stale: the wire's API changed. Rerun cargo test -p taji --lib wire::fixture::write_the_wire_fixture -- --ignored, read git diff schema/wire.json, and declare each change (CONTRIBUTING.md, \"API changes\")"
    );
    assert!(
        std::fs::read_to_string(wire_ts()).unwrap_or_default()
            == super::typescript::render(&document),
        "packages/wire/wire.ts is stale: cargo test -p taji --lib wire::fixture::write_the_wire_fixture -- --ignored"
    );
    let held = std::fs::read_to_string(taji_schema()).unwrap_or_default();
    assert!(
        held == with_the_kernels(&held),
        "schema/taji.json's last $defs are stale: the strategy lane or an expected answer's file changed. Rerun cargo test -p taji --lib wire::fixture::write_the_wire_fixture -- --ignored, read git diff schema/taji.json, and declare each change (CONTRIBUTING.md, \"API changes\")"
    );
}

/// Every core operation is listed by its plain-language title, and every
/// title names an operation the document holds.
#[test]
fn every_core_operation_has_a_title() {
    let document = super::answers::document(&composed());
    let mut ops = BTreeSet::new();
    for (path, methods) in document["paths"].as_object().expect("paths") {
        for (method, op) in methods.as_object().expect("operations") {
            if op["x-taji"].get("plugin").is_some() {
                continue;
            }
            let key = format!("{} {path}", method.to_uppercase());
            let title = super::titles::TITLES.iter().find(|(k, _)| *k == key);
            assert_eq!(
                title.map(|(_, t)| json!(t)).as_ref(),
                Some(&op["summary"]),
                "{key}: add its title to wire/titles.rs"
            );
            ops.insert(key);
        }
    }
    for (key, _) in super::titles::TITLES {
        assert!(
            ops.contains(*key),
            "{key}: titled in wire/titles.rs but not served"
        );
    }
}

/// No `description` in the document carries a rustdoc intra-doc link
/// (``[`X`]``): a `///` on a served type is written for API readers.
#[test]
fn no_description_carries_an_intra_doc_link() {
    fn walk(value: &Value, at: &str, found: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for (key, value) in map {
                    match value {
                        Value::String(text) if key == "description" && text.contains("[`") => {
                            found.push(format!("{at}: {text}"));
                        }
                        _ => walk(value, &format!("{at}/{key}"), found),
                    }
                }
            }
            Value::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    walk(item, &format!("{at}/{i}"), found);
                }
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    walk(&super::answers::document(&composed()), "", &mut found);
    assert!(
        found.is_empty(),
        "descriptions with an intra-doc link (rewrite the `///` in plain words):\n{}",
        found.join("\n")
    );
}

/// The shared data product rules appear once in the OpenAPI document (the
/// `Market data` tag), never repeated per `/get/<product>` operation, and each
/// operation's one tag is its area.
#[test]
fn the_shared_data_rules_appear_once_in_the_document() {
    let document = super::answers::document(&composed());
    let printed = text(&document);
    for needle in [
        "the rules every data product shares",
        "the next page of the clamped",
        "streams instead (`hold` 100..60000 ms)",
    ] {
        assert_eq!(
            printed.matches(needle).count(),
            1,
            "`{needle}` should occur once in the document"
        );
    }
    let areas: Vec<&str> = super::routes::AREAS
        .iter()
        .map(|(name, ..)| *name)
        .collect();
    for (path, ops) in document["paths"].as_object().expect("paths") {
        for (method, op) in ops.as_object().expect("operations") {
            let tags = op["tags"].as_array().expect("tags");
            assert!(
                tags.len() == 1 && areas.contains(&tags[0].as_str().unwrap_or_default()),
                "{method} {path}: its one tag is not an area in `AREAS`: {tags:?}"
            );
        }
    }
    for product in taji_brokerage::DataProduct::ALL {
        let route = format!("/get/{}", product.wire());
        let op = &document["paths"][&route]["get"];
        assert_eq!(op["tags"], json!(["Market data"]), "{route}");
        assert!(
            !op["description"]
                .as_str()
                .unwrap_or_default()
                .contains("the rules every data product shares"),
            "{route}: operation description repeats shared rules"
        );
        assert!(
            !op["summary"]
                .as_str()
                .unwrap_or_default()
                .contains("the rules every data product shares"),
            "{route}: operation summary carries shared rules"
        );
    }
}

/// Recorded fixtures that are a typed route's answer, as (fixture name,
/// [`super::answers::TYPED`] key): each is held to its type by
/// [`the_wire_fixture_is_the_kernels`].
const RECORDED: &[(&str, &str)] = &[
    ("data-coverage", "GET /read/data/coverage"),
    ("data-coverage-equity", "GET /read/data/coverage/<class>"),
    ("data-freshness-equity", "GET /read/data/freshness/<class>"),
    ("data-panels", "GET /read/data/panels"),
    ("data-panels-massive", "GET /read/data/panels"),
    ("options-payoff", "GET /read/options/payoff"),
    ("options-presets", "GET /read/options/presets"),
    ("options-finder", "GET /read/options/finder"),
    ("options-surface", "GET /read/options/surface"),
    ("desk", "GET /read/desk/<id>"),
    ("desk-layouts", "GET /read/desk/<id>/layouts"),
    ("desk-watchlist", "GET /read/desk/<id>/watchlist"),
    ("desk-study", "GET /read/desk/<id>/studies/<study>"),
    ("data-cache", "GET /read/data/cache"),
    ("catalog", "GET /read/catalog"),
    ("link-forms", "GET /read/link/forms"),
    ("trading-book", "GET /read/trading/book"),
    ("trading-book-fills", "GET /read/trading/book/fills"),
    ("trading-book-trades", "GET /read/trading/book/trades"),
    ("trading-capability", "GET /read/trading/<acct>/capability"),
    ("link-linked", "GET /read/link"),
    ("link-unlocked", "GET /read/link"),
];

fn is_figure(key: &str) -> bool {
    key.ends_with("_usd")
        || key.ends_with("_pct")
        || matches!(key, "price" | "bid" | "ask" | "last" | "low" | "high")
}

fn shape_faults(file: &str, value: &Value, faults: &mut std::collections::BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                let fault = match inner {
                    Value::Number(_) if is_figure(key) && file != "catalog" => Some(key.as_str()),
                    // The route catalog names the statuses its refusals answer.
                    Value::Number(n)
                        if key == "status" && n.as_u64() == Some(422) && file != "routes" =>
                    {
                        Some("status")
                    }
                    Value::String(code)
                        if key == "error"
                            && !code.chars().all(|c| c.is_ascii_lowercase() || c == '_') =>
                    {
                        Some("error")
                    }
                    _ => None,
                };
                if let Some(fault) = fault {
                    faults.insert(format!("{file} {fault}"));
                }
                shape_faults(file, inner, faults);
            }
        }
        Value::Array(rows) => rows.iter().for_each(|row| shape_faults(file, row, faults)),
        _ => {}
    }
}

/// The wire's body rules over what the fixture holds:
/// money and percent figures are strings (`null` for none), an `error` is a
/// code, no body is a bare scalar, nothing is 422. The fixture records bodies,
/// not HTTP statuses, so the 422 rule reads a `status` field.
#[test]
fn the_fixture_bodies_follow_the_wire_rules() {
    let mut faults = std::collections::BTreeSet::new();
    for entry in std::fs::read_dir(path("x").parent().expect("the fixture dir")).expect("reads") {
        let file = entry.expect("an entry").path();
        let name = file
            .file_stem()
            .expect("a stem")
            .to_string_lossy()
            .to_string();
        if file.extension().is_none_or(|ext| ext != "json") || name.ends_with(".schema") {
            continue;
        }
        let body: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).expect("the fixture"))
                .expect("json");
        if !matches!(body, Value::Object(_) | Value::Array(_) | Value::String(_)) {
            faults.insert(format!("{name} top"));
        }
        shape_faults(&name, &body, &mut faults);
    }
    assert!(
        faults.is_empty(),
        "the wire's rules, broken in the fixture: {faults:?}"
    );
}
