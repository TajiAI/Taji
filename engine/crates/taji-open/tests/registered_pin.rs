//! A read pinned to a registered source reaches the plane; a pin on an id no
//! source registered is refused before it. Its own binary: the facts table a
//! registration joins is the process's, which the library's tests list whole.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;
use taji::wire::Request;
use taji::wire::data::intercept;
use taji_brokerage::{
    Answer, DataProduct, Get, InstrumentClass, Miss, Policy, ProviderId, ReadError,
};
use taji_plugin::Cx;
use taji_plugin::vendor::{Facts, Plan, Seated, Source, Span, Unit, VendorError};
use taji_trading::hub::store::{Paid, Store};
use taji_trading::hub::{HistoryPlane, Vendors, source};

struct Pinned;

static PINNED: Facts = Facts {
    id: "pinned",
    reads: &[(
        InstrumentClass::Index,
        DataProduct::IndexDaily,
        Span::History,
    )],
    permits: 2,
    ..Facts::NONE
};

#[async_trait::async_trait]
impl Source for Pinned {
    fn facts(&self) -> &'static Facts {
        &PINNED
    }

    fn seat(&self, _: &Cx) -> Option<Seated> {
        Some(Seated {
            history: None,
            live: None,
            kept: true,
        })
    }

    async fn probe(&self, _: &Cx) -> Option<Plan> {
        None
    }

    async fn read(&self, _: &Cx, _: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource("the plane answers here".into()))
    }
}

/// Counts the reads that reach it, each refused `not_served`.
struct Counting(AtomicUsize);

#[async_trait::async_trait]
impl HistoryPlane for Counting {
    async fn fetch(&self, g: &Get, _: &Policy, _: &Paid) -> Result<Answer, ReadError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(source::not_served(g.product, None, Vec::new()))
    }

    async fn get(&self, g: &Get, _: &Policy, _: i64) -> Result<Result<Answer, Miss>, ReadError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(source::not_served(g.product, None, Vec::new()))
    }
}

#[test]
fn a_pin_on_a_registered_source_reaches_the_plane_and_on_another_id_is_refused() {
    let state = tempfile::tempdir().expect("a state dir");
    // SAFETY: this binary's one test, before any thread reads the env.
    unsafe { std::env::set_var("TAJI_STATE_DIR", state.path()) };
    Vendors::default()
        .add(
            vec![Arc::new(|| Arc::new(Pinned) as Arc<dyn Source>)],
            Vec::new(),
            Vec::new(),
        )
        .expect("registered");
    ProviderId::register("named-only").expect("an id no source holds");
    let cache = tempfile::tempdir().expect("a cache");
    let store = Store::new(cache.path().to_path_buf());
    let read = |provider: &str| {
        let counting = Arc::new(Counting(AtomicUsize::new(0)));
        let plane: Arc<dyn HistoryPlane> = counting.clone();
        let request = Request {
            method: "GET".into(),
            path: format!(
                "/get/index_daily?symbols=index:$TOY&from=2024-01-01&to=2024-02-01&provider={provider}"
            ),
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
            intercept(&request, &store, &plane, 1_800_000_000, &|_| None).expect("a data route");
        let said: Value = serde_json::from_slice(&reply.body).expect("JSON");
        (
            reply.status,
            said["error"].clone(),
            counting.0.load(Ordering::SeqCst),
        )
    };
    let pinned = ProviderId::from_wire("pinned").expect("registered");
    assert!(taji::entitlements::link::data_providers().contains(&pinned));
    assert_eq!(read("pinned"), (501, "not_served".into(), 1));
    assert_eq!(read("named-only"), (422, "not_linked".into(), 0));
    assert_eq!(read("nowhere"), (400, "bad_ask".into(), 0));
}
