//! A figure with trading meaning is a kernel function served one of two ways:
//! a read field, computed on the read (`…/account`'s `unrealized`), or a pushed
//! view, a [`View`] whose rows the kernel recomputes when an input fires and
//! pushes to every socket streaming it. A view's row is the read's field off
//! the same function, never a second formula, so the two cannot disagree.
//!
//! One host task per (view word, canonical key), shared by every sink that
//! streams that key and stopped at its last ([`Host::watch`]). Rows are keyed
//! by id: a fire yields only the rows it touched, a `None` body a row gone.
//! Each sink conflates on its own: `/ws/market` keeps the latest row per id
//! and drains at most once a frame (`wire::ws::FRAME`, 16 ms), so a burst of
//! inputs is one frame and a slow client never slows the host. A seat is
//! never conflated: it computes the same function at its step.
//!
//! A view reads model state through the model's own reads and computes
//! outside any lock the order path holds; nothing on the order path reads a
//! view. Its price (`taji_trading::Marks`) is never what an order is composed
//! or gated against.
//!
//! Views: `positions` ([`positions`]), keyed by account.

pub mod positions;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use serde_json::Value;
use taji_trading::hub::HistoryPlane;
use taji_trading::{Mark, ModelEvent, TradingModel};
use tokio::sync::broadcast::{
    self,
    error::{RecvError, TryRecvError},
};
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::AbortHandle;

use crate::data::DataMessage;
use crate::wire::ws::{Stamped, Stamper};

/// One row of a view, by its id; `None` body is the row gone.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: String,
    pub body: Option<Value>,
}

pub trait View: Send + 'static {
    /// Every row as it stands, for a sink that just joined.
    fn snapshot(&self) -> Vec<Row>;
    /// The rows `fired` touched.
    fn rows(&mut self, fired: &Fired) -> Vec<Row>;
    fn inputs(&self) -> Vec<Input>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Mark,
    Node(String),
}

#[derive(Debug, Clone)]
pub enum Fired {
    Mark(Mark),
    Node(String),
}

/// Every seated model, current across a re-seat of the root.
pub type Models = Arc<dyn Fn() -> Vec<TradingModel> + Send + Sync>;

/// A view built: its word and the view.
type Built = (&'static str, Box<dyn View>);

type Key = (&'static str, String);

struct Running {
    view: Arc<Mutex<Box<dyn View>>>,
    sinks: Vec<(u64, UnboundedSender<DataMessage>)>,
    task: AbortHandle,
}

pub struct Host {
    models: Models,
    plane: Arc<dyn HistoryPlane>,
    changes: Stamper,
    running: Mutex<HashMap<Key, Running>>,
    runtime: tokio::runtime::Handle,
    me: Weak<Host>,
    /// The kernel's indicator pushes, which `/ws/market`'s `indicators` streams join.
    indicators: Arc<crate::indicators::Sinks>,
}

/// Held while a sink streams; dropping it leaves the host, the last one
/// stopping it.
pub struct Watch {
    host: Weak<Host>,
    key: Key,
    request_id: u64,
}

impl Watch {
    #[must_use]
    pub fn request_id(&self) -> u64 {
        self.request_id
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let Some(host) = self.host.upgrade() else {
            return;
        };
        let mut running = host.lock();
        let Some(view) = running.get_mut(&self.key) else {
            return;
        };
        view.sinks.retain(|(id, _)| *id != self.request_id);
        if view.sinks.is_empty() {
            let stopped = running.remove(&self.key);
            // Outside the lock, which the task's own [`Exit`] takes.
            drop(running);
            if let Some(stopped) = stopped {
                stopped.task.abort();
            }
        }
    }
}

/// Held by a host's task: however it ends (returned, panicked, aborted) its
/// entry goes, its sinks closing, unless a newer host took the key.
struct Exit {
    host: Weak<Host>,
    key: Key,
    view: Arc<Mutex<Box<dyn View>>>,
}

impl Drop for Exit {
    fn drop(&mut self) {
        if let Some(host) = self.host.upgrade() {
            let mut running = host.lock();
            if running
                .get(&self.key)
                .is_some_and(|r| Arc::ptr_eq(&r.view, &self.view))
            {
                running.remove(&self.key);
            }
        }
    }
}

/// Above the pipeline's request ids, which share a socket's pending map.
static NEXT_ID: AtomicU64 = AtomicU64::new(1 << 63);

impl Host {
    pub fn new(
        models: impl Fn() -> Vec<TradingModel> + Send + Sync + 'static,
        plane: Arc<dyn HistoryPlane>,
        changes: Stamper,
        runtime: tokio::runtime::Handle,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            models: Arc::new(models),
            plane,
            changes,
            running: Mutex::default(),
            runtime,
            me: me.clone(),
            indicators: Arc::default(),
        })
    }

    #[must_use]
    pub fn indicators(&self) -> &Arc<crate::indicators::Sinks> {
        &self.indicators
    }

    /// The plane the views read, which `/ws/market`'s tick streams open on.
    #[must_use]
    pub fn plane(&self) -> &Arc<dyn HistoryPlane> {
        &self.plane
    }

    /// `word` on `key` into `sink`: its snapshot first, then each fire's rows,
    /// as [`DataMessage::Rows`]. `Err` the status and word refusing it.
    ///
    /// # Errors
    /// 400 `product` for a word no view has, or a key it does not take; 404
    /// for a key it has no row for.
    pub fn watch(
        &self,
        word: &str,
        key: &str,
        sink: UnboundedSender<DataMessage>,
    ) -> Result<Watch, (u16, String)> {
        self.join(word, key, sink, || self.build(word, key))
    }

    /// [`Self::watch`], the view built by `build` when no host runs `key`.
    fn join(
        &self,
        word: &str,
        key: &str,
        sink: UnboundedSender<DataMessage>,
        build: impl FnOnce() -> Result<(&'static str, Box<dyn View>), (u16, String)>,
    ) -> Result<Watch, (u16, String)> {
        let request_id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let mut running = self.lock();
        let key = match running.keys().find(|(w, k)| *w == word && k == key) {
            Some(key) => key.clone(),
            None => {
                let (word, view) = build()?;
                let key = (word, key.to_string());
                // Subscribed here, not in the task: a mark sent once `watch`
                // returns is heard however late the task first runs.
                let marks = view
                    .inputs()
                    .contains(&Input::Mark)
                    .then(|| self.marks())
                    .flatten();
                let view = Arc::new(Mutex::new(view));
                let task = self
                    .runtime
                    .spawn(run(
                        self.me.clone(),
                        key.clone(),
                        view.clone(),
                        self.changes.subscribe(),
                        marks,
                    ))
                    .abort_handle();
                running.insert(
                    key.clone(),
                    Running {
                        view,
                        sinks: Vec::new(),
                        task,
                    },
                );
                key
            }
        };
        let view = running.get_mut(&key).expect("inserted above");
        let rows = view.view.lock().expect("never poisoned").snapshot();
        let _ = sink.send(DataMessage::Rows { request_id, rows });
        view.sinks.push((request_id, sink));
        Ok(Watch {
            host: self.me.clone(),
            key,
            request_id,
        })
    }

    fn build(&self, word: &str, key: &str) -> Result<Built, (u16, String)> {
        match word {
            "positions" => {
                if !(self.models)().iter().any(|m| m.account() == key) {
                    return Err((404, format!("no account {key}")));
                }
                Ok((
                    "positions",
                    Box::new(positions::Positions::new(key, self.models.clone())),
                ))
            }
            _ => Err((400, "product".into())),
        }
    }

    fn marks(&self) -> Option<broadcast::Receiver<Mark>> {
        Some((self.models)().first()?.marks().subscribe())
    }

    fn send(&self, key: &Key, rows: &[Row]) {
        if let Some(view) = self.lock().get(key) {
            for (request_id, sink) in &view.sinks {
                let _ = sink.send(DataMessage::Rows {
                    request_id: *request_id,
                    rows: rows.to_vec(),
                });
            }
        }
    }

    /// How many hosts run, for a test to see two sinks share one.
    #[cfg(test)]
    fn running(&self) -> usize {
        self.lock().len()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Key, Running>> {
        self.running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// One view's host: each input fired into its rows, fanned out. A lag on
/// either input fires the view's first node, which recomputes every row.
async fn run(
    host: Weak<Host>,
    key: Key,
    view: Arc<Mutex<Box<dyn View>>>,
    mut changes: broadcast::Receiver<Stamped>,
    mut marks: Option<broadcast::Receiver<Mark>>,
) {
    let _exit = Exit {
        host: host.clone(),
        key: key.clone(),
        view: view.clone(),
    };
    let inputs = view.lock().expect("never poisoned").inputs();
    let nodes: Vec<String> = inputs
        .iter()
        .filter_map(|input| match input {
            Input::Node(path) => Some(path.clone()),
            Input::Mark => None,
        })
        .collect();
    let all = nodes.first().cloned().map(Fired::Node);
    loop {
        if marks.is_none() && inputs.contains(&Input::Mark) {
            marks = host.upgrade().and_then(|host| host.marks());
        }
        let fired = tokio::select! {
                got = changes.recv() => match got {
                    Ok(Stamped(_, ModelEvent::Changed { path })) if nodes.contains(&path) => Fired::Node(path),
                    Ok(_) => continue,
                    Err(RecvError::Lagged(_)) => match &all { Some(all) => all.clone(), None => continue },
                    Err(RecvError::Closed) => return,
                },
                got = next_mark(&mut marks) => match got {
                    Ok(mark) => Fired::Mark(mark),
                    Err(RecvError::Lagged(_)) => match &all { Some(all) => all.clone(), None => continue },
                    // The root re-seated: the next loop takes the new one's.
                    Err(RecvError::Closed) => {
                        marks = None;
                        continue;
                    }
                },
        };
        // A burst of marks is one fire per symbol, its latest.
        let mut batch = vec![fired];
        if matches!(batch[0], Fired::Mark(_))
            && let Some(marks) = marks.as_mut()
        {
            loop {
                match marks.try_recv() {
                    Ok(mark) => {
                        batch.retain(|f| !matches!(f, Fired::Mark(m) if m.symbol == mark.symbol));
                        batch.push(Fired::Mark(mark));
                    }
                    Err(TryRecvError::Lagged(_)) => batch.extend(all.clone()),
                    Err(_) => break,
                }
            }
        }
        let rows: Vec<Row> = {
            let mut view = view.lock().expect("never poisoned");
            batch.iter().flat_map(|fired| view.rows(fired)).collect()
        };
        let Some(host) = host.upgrade() else {
            return;
        };
        if !rows.is_empty() {
            host.send(&key, &rows);
        }
    }
}

async fn next_mark(marks: &mut Option<broadcast::Receiver<Mark>>) -> Result<Mark, RecvError> {
    match marks {
        Some(marks) => marks.recv().await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use rust_decimal::Decimal;
    use taji_brokerage::intent::Side;
    use tokio::sync::mpsc;

    use super::*;
    use crate::tree::tests::{ACCOUNT, sim_model};

    /// A sim book holding AMD and RKLB, its `Marks` feeding both.
    pub(crate) async fn held() -> (tempfile::TempDir, TradingModel) {
        let (dir, model) = sim_model().await;
        for (symbol, spot) in [("AMD", 21_310), ("RKLB", 1_260)] {
            model.mark(symbol, Decimal::new(spot, 2), jiff::Timestamp::now());
            model
                .place_at_market(
                    &format!("equity:{symbol}").parse().unwrap(),
                    Side::Buy,
                    Decimal::from(100),
                    false,
                )
                .await
                .expect("the sim fills at market");
        }
        model.marks().sync();
        let now = jiff::Timestamp::now().as_second();
        for (symbol, close) in [("AMD", 21_310), ("RKLB", 1_260)] {
            (model.marks()).tick(symbol, Decimal::new(close, 2), now);
        }
        (dir, model)
    }

    /// A plane linking nothing: every read refused.
    struct Unlinked;

    impl HistoryPlane for Unlinked {}

    pub(crate) fn unlinked() -> Arc<dyn HistoryPlane> {
        Arc::new(Unlinked)
    }

    pub(crate) fn host_over(model: &TradingModel, changes: &Stamper) -> Arc<Host> {
        let model = model.clone();
        Host::new(
            move || vec![model.clone()],
            unlinked(),
            changes.clone(),
            tokio::runtime::Handle::current(),
        )
    }

    async fn next(sink: &mut mpsc::UnboundedReceiver<DataMessage>) -> Vec<Row> {
        match tokio::time::timeout(Duration::from_secs(2), sink.recv()).await {
            Ok(Some(DataMessage::Rows { rows, .. })) => rows,
            Ok(Some(_)) => panic!("rows, not another message"),
            Ok(None) => panic!("the host dropped the sink"),
            Err(_) => panic!("no rows within 2 s"),
        }
    }

    fn ids(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|row| row.id.as_str()).collect()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn positions_answer_a_snapshot_then_only_touched_rows() {
        let (_dir, model) = held().await;
        let changes = Stamper::booted();
        let host = host_over(&model, &changes);
        let (sink, mut rows) = mpsc::unbounded_channel();
        let _watch = host.watch("positions", ACCOUNT, sink).unwrap();
        let (amd, rklb, totals) = (
            format!("{ACCOUNT}/AMD"),
            format!("{ACCOUNT}/RKLB"),
            format!("{ACCOUNT}/*"),
        );
        let snapshot = next(&mut rows).await;
        assert_eq!(
            ids(&snapshot),
            [amd.as_str(), rklb.as_str(), totals.as_str()]
        );
        let unrealized = |row: &Row| -> Decimal {
            row.body.as_ref().unwrap()["unrealized"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap()
        };
        assert_eq!(
            unrealized(&snapshot[2]),
            unrealized(&snapshot[0]) + unrealized(&snapshot[1]),
            "the totals' unrealized is the rows' since entry"
        );

        model
            .marks()
            .tick("AMD", Decimal::new(22_000, 2), 1_790_000_000);
        let touched = next(&mut rows).await;
        assert_eq!(
            ids(&touched),
            [amd.as_str(), totals.as_str()],
            "RKLB is untouched"
        );
        assert_eq!(touched[0].body.as_ref().unwrap()["mark"], "220.00");
    }

    /// A row with no mark states no open P&L, so a total over it would
    /// understate: the totals' `unrealized` is `null` while one is unpriced.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_unpriced_row_leaves_the_totals_unstated() {
        let (_dir, model) = held().await;
        let (host, tsla) = (
            host_over(&model, &Stamper::booted()),
            format!("{ACCOUNT}/TSLA"),
        );
        model.mark("TSLA", Decimal::new(25_000, 2), jiff::Timestamp::now());
        model
            .place_at_market(
                &"equity:TSLA".parse().unwrap(),
                Side::Buy,
                Decimal::from(10),
                false,
            )
            .await
            .expect("the sim fills at market");
        let (sink, mut rows) = mpsc::unbounded_channel();
        let _watch = host.watch("positions", ACCOUNT, sink).unwrap();
        let snapshot = next(&mut rows).await;
        let body = |id: &str| {
            snapshot
                .iter()
                .find(|row| row.id == id)
                .and_then(|row| row.body.clone())
                .unwrap_or_else(|| panic!("{id} in {snapshot:?}"))
        };
        assert!(body(&tsla)["unrealized"].is_null(), "{snapshot:?}");
        assert!(
            body(&format!("{ACCOUNT}/*"))["unrealized"].is_null(),
            "{snapshot:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn two_sinks_share_one_host_and_the_last_stops_it() {
        let (_dir, model) = held().await;
        let host = host_over(&model, &Stamper::booted());
        let (one, mut heard_one) = mpsc::unbounded_channel();
        let (two, mut heard_two) = mpsc::unbounded_channel();
        let first = host.watch("positions", ACCOUNT, one).unwrap();
        let second = host.watch("positions", ACCOUNT, two).unwrap();
        assert_eq!(host.running(), 1);
        next(&mut heard_one).await;
        next(&mut heard_two).await;

        model.marks().tick("RKLB", Decimal::new(1_300, 2), 1);
        assert_eq!(next(&mut heard_one).await, next(&mut heard_two).await);
        drop(first);
        assert_eq!(host.running(), 1);
        drop(second);
        assert_eq!(host.running(), 0);
    }

    /// The row a socket hears is the account read's, field for field.
    /// One thread: the host's task cannot run between `watch` and the tick.
    #[tokio::test]
    async fn a_positions_row_is_the_account_reads() {
        let (_dir, model) = held().await;
        let host = host_over(&model, &Stamper::booted());
        let (sink, mut rows) = mpsc::unbounded_channel();
        let _watch = host.watch("positions", ACCOUNT, sink).unwrap();
        next(&mut rows).await;
        model
            .marks()
            .tick("AMD", Decimal::new(22_000, 2), 1_790_000_000);
        let streamed = next(&mut rows).await.remove(0).body.unwrap();

        let account = model.read(&format!("trading/{ACCOUNT}/account")).unwrap();
        let read = &account["positions"][0];
        assert_eq!(read["as_of"], "2026-09-21T14:13:20Z", "{read}");
        for field in [
            "symbol",
            "item",
            "net",
            "basis",
            "mark",
            "unrealized",
            "day_pnl",
            "pct",
            "ticks",
            "pnl_per_point",
            "tick",
            "as_of",
            "liveness",
            "unconfirmed",
        ] {
            assert_eq!(streamed[field], read[field], "{field}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_closed_row_is_sent_gone() {
        let (_dir, model) = held().await;
        let changes = Stamper::booted();
        let host = host_over(&model, &changes);
        let (sink, mut rows) = mpsc::unbounded_channel();
        let _watch = host.watch("positions", ACCOUNT, sink).unwrap();
        next(&mut rows).await;
        model
            .place_at_market(
                &"equity:RKLB".parse().unwrap(),
                Side::Sell,
                Decimal::from(100),
                false,
            )
            .await
            .expect("the sim fills at market");
        let _ = changes.send(ModelEvent::Changed {
            path: format!("trading/{ACCOUNT}/account"),
        });
        let fired = next(&mut rows).await;
        let gone = fired
            .iter()
            .find(|row| row.id == format!("{ACCOUNT}/RKLB"))
            .unwrap();
        assert_eq!(gone.body, None, "{fired:?}");
    }

    /// A symbol opened and closed between two account fires still goes.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_row_a_mark_sent_is_sent_gone_when_it_closes() {
        let (_dir, model) = held().await;
        let changes = Stamper::booted();
        let host = host_over(&model, &changes);
        let (sink, mut rows) = mpsc::unbounded_channel();
        let _watch = host.watch("positions", ACCOUNT, sink).unwrap();
        next(&mut rows).await;
        let tsla = format!("{ACCOUNT}/TSLA");
        model.mark("TSLA", Decimal::new(25_000, 2), jiff::Timestamp::now());
        model
            .place_at_market(
                &"equity:TSLA".parse().unwrap(),
                Side::Buy,
                Decimal::from(10),
                false,
            )
            .await
            .expect("the sim fills at market");
        model.marks().sync();
        model.marks().tick("TSLA", Decimal::new(25_100, 2), 1);
        let sent = next(&mut rows).await;
        assert!(ids(&sent).contains(&tsla.as_str()), "{sent:?}");
        model
            .place_at_market(
                &"equity:TSLA".parse().unwrap(),
                Side::Sell,
                Decimal::from(10),
                false,
            )
            .await
            .expect("the sim fills at market");
        let _ = changes.send(ModelEvent::Changed {
            path: format!("trading/{ACCOUNT}/account"),
        });
        let fired = next(&mut rows).await;
        let gone = fired.iter().find(|row| row.id == format!("{ACCOUNT}/TSLA"));
        assert_eq!(gone.map(|row| &row.body), Some(&None), "{fired:?}");
    }

    struct Doomed;

    impl View for Doomed {
        fn snapshot(&self) -> Vec<Row> {
            Vec::new()
        }
        fn rows(&mut self, _: &Fired) -> Vec<Row> {
            panic!("the view died");
        }
        fn inputs(&self) -> Vec<Input> {
            vec![Input::Node("doomed".into())]
        }
    }

    /// A host whose task dies leaves no entry: its sinks close and the next
    /// watcher starts a live one.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dead_host_is_dropped() {
        let changes = Stamper::booted();
        let host = Host::new(
            Vec::new,
            unlinked(),
            changes.clone(),
            tokio::runtime::Handle::current(),
        );
        let (sink, mut rows) = mpsc::unbounded_channel();
        let _watch = host
            .join("doomed", "k", sink, || Ok(("doomed", Box::new(Doomed))))
            .unwrap();
        next(&mut rows).await;
        let _ = changes.send(ModelEvent::Changed {
            path: "doomed".into(),
        });
        let closed = tokio::time::timeout(Duration::from_secs(2), rows.recv()).await;
        assert!(matches!(closed, Ok(None)), "the dead host's sink closes");
        assert_eq!(host.running(), 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_unknown_account_or_view_is_refused() {
        let (_dir, model) = held().await;
        let host = host_over(&model, &Stamper::booted());
        let refused = |word, key| host.watch(word, key, mpsc::unbounded_channel().0).err();
        assert_eq!(
            refused("positions", "nobody"),
            Some((404, "no account nobody".into()))
        );
        assert_eq!(refused("ticker", ACCOUNT), Some((400, "product".into())));
    }
}
