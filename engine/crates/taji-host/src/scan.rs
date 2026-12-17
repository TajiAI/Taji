//! A run's scans: each `scan` ask, `{product, symbols, at, from?, timeframe?,
//! adjustment?, session?, words?, provider?, limit?, credit}`, is the
//! kernel's [`Scan`] of the store as of `at` (UTC seconds), answered `{scan:
//! n}` (`n` the ask's number) and then framed `{scan, seq, symbol,
//! knowable_utc, rows}`: `seq` numbers frames from 1, and `rows` its part's
//! rows as JSON objects keyed by column, decoded as a `get` with `rows: true` decodes
//! them, at most [`FRAME`] bytes a frame, a part's rows split across as many
//! frames as it takes. Each frame spends one credit: the ask's `credit` (1 to
//! [`CREDIT`]), then each `{more: {scan, credit}}`, outstanding at most
//! [`CREDIT`], and waits for one of its scan's [`CREDIT`] places, held until
//! it is written to the process's stdin, so what a plugin sends `more` for
//! but never reads stays bounded. The end, `{scan, end, missing}`, spends none: `end` is null
//! once every symbol is read or at a `{stop: {scan}}`, else the refusal that
//! ended it, and `missing` the wire's entry for each symbol the store does
//! not hold. A row alone past [`FRAME`] is its own frame, and one past
//! `MAX_LINE` ends the scan `413 too_large`. At most [`SCANS`] are open; the
//! run's exit drops them unframed. A scan answered holds none of its run's
//! ask places.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{Map, Number, Value, json};
use taji_plugin::vendor::brokerage::{Part, Rows};
use taji_plugin::{BoxFuture, MAX_LINE, Manifest, Refusal};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::task::AbortHandle;

use crate::process::{Line, answered, lock, unknown_ask};
use crate::rows;

/// Scans a run holds open at once.
pub const SCANS: usize = 4;
/// Credit a scan holds outstanding at most.
pub const CREDIT: usize = 16;
/// A frame's bytes at most, but a row's alone.
pub const FRAME: usize = 512 * 1024;

/// What a [`Scan`] hands its scan, in order.
#[derive(Debug)]
pub enum Scanned {
    /// One page of one symbol. It names no dataset version: until a version
    /// moves with every write of its rows (2b's R1), none is shown (W0-3).
    Part(Box<Part>),
    /// A symbol the store does not hold over the span: its entry, as the
    /// wire's `missing` lists it.
    Missing(Value),
}

/// A scan's pages; an `Err` ends it with that refusal.
pub type Pages = mpsc::Receiver<Result<Scanned, Refusal>>;

/// The kernel's history read for a process's `scan` ask, its body less its
/// `credit`: its pages, or the ask's refusal. Dropping the pages ends the read.
pub type Scan = Arc<dyn Fn(Value) -> BoxFuture<'static, Result<Pages, Refusal>> + Send + Sync>;

/// `scan` held to `manifest`'s reads. Any provider may be pinned: a scan
/// reads the store alone.
pub(crate) fn granted(manifest: Manifest, scan: Scan) -> Scan {
    Arc::new(move |body: Value| {
        let refused = |r| -> BoxFuture<'static, _> { Box::pin(std::future::ready(Err(r))) };
        let Some(product) = body["product"].as_str() else {
            return refused(Refusal::new(
                400,
                "bad_ask",
                "a scan names its product, a string",
            ));
        };
        if let Err(r) = crate::granted(&manifest, product, "") {
            return refused(r);
        }
        scan(body)
    })
}

/// A scan open: its credit, its stop, and its task.
struct Held {
    credit: Arc<Semaphore>,
    stop: Arc<Notify>,
    task: AbortHandle,
}

/// A run's open scans, by number.
#[derive(Default, Clone)]
pub(crate) struct Scans(Arc<Mutex<HashMap<u64, Held>>>);

impl Scans {
    /// Answers scan ask `n` in `place`, and frames it on its task once its
    /// answer is queued.
    pub(crate) fn ask(
        &self,
        n: u64,
        mut body: Value,
        open: Option<&Scan>,
        stdin: &mpsc::UnboundedSender<Line>,
        place: OwnedSemaphorePermit,
    ) {
        let refuse = |r: Refusal, place| {
            let _ = stdin.send(Line::Line(answered(n, Err(r)), Some(place)));
        };
        let Some(open) = open else {
            return refuse(unknown_ask("scan"), place);
        };
        let credit = match credit(&mut body) {
            Ok(credit) => credit,
            Err(r) => return refuse(r, place),
        };
        let knowable = rows::knowable(body["at"].as_i64(), crate::source::now_s());
        // Held while it spawns: a scan that ends at once removes itself after.
        let mut scans = lock(&self.0);
        if scans.contains_key(&n) {
            let open = format!("scan {n} is open: number each ask anew");
            return refuse(Refusal::new(400, "bad_ask", open), place);
        }
        if scans.len() >= SCANS {
            let full = format!("{SCANS} scans are open, the most a plugin holds: stop one first");
            return refuse(Refusal::new(429, "scans", full), place);
        }
        let (credit, stop) = (Arc::new(Semaphore::new(credit)), Arc::new(Notify::new()));
        let scan = Framing {
            n,
            knowable,
            credit: credit.clone(),
            unwritten: Arc::new(Semaphore::new(CREDIT)),
            stop: stop.clone(),
            stdin: stdin.clone(),
        };
        let task = tokio::spawn(self.clone().serve(scan, open(body), place));
        let task = task.abort_handle();
        scans.insert(n, Held { credit, stop, task });
    }

    /// A `more` or a `stop` the run said, unasked.
    ///
    /// # Errors
    /// Why it was dropped, for the run's log.
    pub(crate) fn said(&self, key: &str, body: &Value) -> Result<(), String> {
        let n = body["scan"]
            .as_u64()
            .ok_or_else(|| format!("a {key} names its scan, an integer"))?;
        let scans = lock(&self.0);
        let held = scans
            .get(&n)
            .ok_or_else(|| format!("scan {n} is not open"))?;
        if key == "stop" {
            held.stop.notify_one();
            return Ok(());
        }
        let asked = (body["credit"].as_u64())
            .and_then(|credit| usize::try_from(credit).ok())
            .filter(|credit| (1..=CREDIT).contains(credit))
            .ok_or_else(|| format!("more's credit is 1 to {CREDIT}"))?;
        let room = CREDIT - held.credit.available_permits().min(CREDIT);
        held.credit.add_permits(asked.min(room));
        if asked > room {
            return Err(format!(
                "scan {n}: credit past {CREDIT} outstanding, {} of {asked} taken",
                room
            ));
        }
        Ok(())
    }

    /// Drops every scan unframed: the run is over.
    pub(crate) fn close(&self) {
        for (_, held) in lock(&self.0).drain() {
            held.task.abort();
        }
    }

    /// Answers the ask in `place` once `opened` reads, then frames each page
    /// its credit allows until the read ends, a refusal ends it or a `stop`.
    async fn serve(
        self,
        scan: Framing,
        opened: BoxFuture<'static, Result<Pages, Refusal>>,
        place: OwnedSemaphorePermit,
    ) {
        let n = scan.n;
        let mut pages = match opened.await {
            Ok(pages) => pages,
            Err(r) => {
                let _ = (scan.stdin).send(Line::Line(answered(n, Err(r)), Some(place)));
                lock(&self.0).remove(&n);
                return;
            }
        };
        let ok = answered(n, Ok(json!({ "scan": n })));
        let _ = scan.stdin.send(Line::Line(ok, Some(place)));
        let (mut seq, mut missing) = (0, Vec::new());
        let end = 'scan: loop {
            let page = tokio::select! {
                () = scan.stop.notified() => break None,
                page = pages.recv() => page,
            };
            let part = match page {
                None => break None,
                Some(Err(r)) => break Some(r),
                Some(Ok(Scanned::Missing(entry))) => {
                    missing.push(entry);
                    continue;
                }
                Some(Ok(Scanned::Part(part))) => part,
            };
            let rows = match json_rows(&part) {
                Ok(rows) => rows,
                Err(r) => break Some(r),
            };
            for frame in frames(&scan, &part, rows, &mut seq) {
                let frame = match frame {
                    Ok(frame) => frame,
                    Err(r) => break 'scan Some(r),
                };
                tokio::select! {
                    () = scan.stop.notified() => break 'scan None,
                    credit = scan.credit.acquire() => match credit {
                        Ok(credit) => credit.forget(),
                        Err(_) => break 'scan None,
                    },
                }
                let place = tokio::select! {
                    () = scan.stop.notified() => break 'scan None,
                    place = scan.unwritten.clone().acquire_owned() => match place {
                        Ok(place) => place,
                        Err(_) => break 'scan None,
                    },
                };
                let _ = scan.stdin.send(Line::Line(frame, Some(place)));
            }
        };
        let end = end.map_or(
            Value::Null,
            |r| json!({ "status": r.status, "error": r.error, "reason": r.reason }),
        );
        let end = json!({ "scan": n, "end": end, "missing": missing });
        let _ = scan.stdin.send(Line::Line(end.to_string(), None));
        lock(&self.0).remove(&n);
    }
}

/// What a scan's task frames with.
struct Framing {
    n: u64,
    /// The instant its rows were knowable at: its `at`, else now.
    knowable: i64,
    credit: Arc<Semaphore>,
    /// Its [`CREDIT`] places, each a frame's until written.
    unwritten: Arc<Semaphore>,
    stop: Arc<Notify>,
    stdin: mpsc::UnboundedSender<Line>,
}

/// The ask's `credit`, taken out of `body`: 1 to [`CREDIT`].
fn credit(body: &mut Value) -> Result<usize, Refusal> {
    let credit = (body.as_object_mut())
        .and_then(|body| body.remove("credit"))
        .and_then(|credit| credit.as_u64())
        .and_then(|credit| usize::try_from(credit).ok())
        .filter(|credit| (1..=CREDIT).contains(credit));
    credit.ok_or_else(|| Refusal::new(400, "bad_ask", format!("a scan's credit is 1 to {CREDIT}")))
}

/// `part`'s rows as JSON objects keyed by column: a batch's as a `get` with
/// `rows: true` decodes them, a `series:` row `{t, knowable_utc, <column>}`,
/// `409 columns` where a column is named `t` or `knowable_utc`.
fn json_rows(part: &Part) -> Result<Vec<Value>, Refusal> {
    match &part.rows {
        Rows::Batch(batch) => {
            let mut rows = Vec::new();
            rows::append_batch(batch, &mut rows)
                .map_err(|why| Refusal::new(502, "bad_reply", why))?;
            Ok(rows)
        }
        Rows::Series { columns, .. }
            if columns
                .iter()
                .any(|c| matches!(c.as_str(), "t" | "knowable_utc")) =>
        {
            let symbol = part.symbol.as_ref().map(ToString::to_string);
            Err(Refusal::new(
                409,
                "columns",
                format!(
                    "{} has a column named t or knowable_utc, a scan row's own keys",
                    symbol.as_deref().unwrap_or("the series")
                ),
            ))
        }
        Rows::Series {
            columns,
            t,
            knowable_utc,
            values,
        } => Ok((t.iter().zip(knowable_utc).enumerate())
            .map(|(i, (t, knowable))| {
                let mut row = Map::with_capacity(columns.len() + 2);
                row.insert("t".into(), (*t).into());
                row.insert("knowable_utc".into(), (*knowable).into());
                for (column, values) in columns.iter().zip(values) {
                    let value = (values.get(i).copied())
                        .and_then(Number::from_f64)
                        .map_or(Value::Null, Value::Number);
                    row.insert(column.clone(), value);
                }
                Value::Object(row)
            })
            .collect()),
        Rows::Native(rows) => Ok(rows.clone()),
        Rows::Legs(_) => Err(Refusal::new(
            400,
            "bad_ask",
            "a scan reads no quotes of legs",
        )),
    }
}

/// `part`'s frames, `rows` split so each is at most [`FRAME`] bytes but a
/// row's alone, `seq` counting them; a row past `MAX_LINE` alone is the
/// last, `413 too_large`. A part of no rows is one frame.
fn frames(
    scan: &Framing,
    part: &Part,
    rows: Vec<Value>,
    seq: &mut u64,
) -> Vec<Result<String, Refusal>> {
    let symbol = part.symbol.as_ref().map(ToString::to_string);
    let symbol = json!(symbol);
    let mut rows = rows.iter().map(Value::to_string).peekable();
    let mut out = Vec::new();
    loop {
        *seq += 1;
        let mut line = format!(
            "{{\"scan\":{},\"seq\":{seq},\"symbol\":{symbol},\"knowable_utc\":{},\"rows\":[",
            scan.n, scan.knowable
        );
        let mut count = 0;
        while let Some(row) = rows.peek() {
            let grown = line.len() + usize::from(count > 0) + row.len() + "]}".len();
            if count > 0 && grown > FRAME {
                break;
            }
            if grown > MAX_LINE {
                out.push(Err(Refusal::new(
                    413,
                    "too_large",
                    format!(
                        "a row of {} is over {} MiB as one line",
                        symbol,
                        MAX_LINE >> 20
                    ),
                )));
                return out;
            }
            if count > 0 {
                line.push(',');
            }
            line.push_str(&rows.next().expect("a row peeked"));
            count += 1;
        }
        line.push_str("]}");
        out.push(Ok(line));
        if rows.peek().is_none() {
            return out;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rust_decimal::Decimal;
    use taji_brokerage::chain::ChainRow;
    use taji_brokerage::read::{ChainMeta, chain_batch};
    use taji_plugin::vendor::brokerage::{ProviderId, Source};
    use taji_types::testing::HANG;
    use tokio::sync::mpsc::error::TryRecvError;

    use super::*;

    /// A run's stdin as its pump reads it, and the ask places beside it.
    struct Run {
        stdin: mpsc::UnboundedSender<Line>,
        lines: mpsc::UnboundedReceiver<Line>,
        places: Arc<Semaphore>,
        scans: Scans,
    }

    impl Run {
        fn new() -> Self {
            let (stdin, lines) = mpsc::unbounded_channel();
            Self {
                stdin,
                lines,
                places: Arc::new(Semaphore::new(8)),
                scans: Scans::default(),
            }
        }

        /// Ask `n`, `body`, on `scan` in one of its places.
        fn ask(&self, n: u64, body: Value, scan: &Scan) {
            let place = self.places.clone().try_acquire_owned().expect("a place");
            self.scans.ask(n, body, Some(scan), &self.stdin, place);
        }

        /// The next line, its place freed as the pump frees it.
        async fn line(&mut self) -> Value {
            let line = tokio::time::timeout(HANG, self.lines.recv()).await;
            match line.expect("a line in time").expect("a line") {
                Line::Line(line, place) => {
                    drop(place);
                    serde_json::from_str(&line).expect("JSON")
                }
                Line::End => panic!("the end of its stdin"),
            }
        }
    }

    /// Each open's sender of its pages, as [`fed`] hands it to its test.
    type Opened = mpsc::Receiver<mpsc::Sender<Result<Scanned, Refusal>>>;

    /// A scan handing out what its test sends, counting its opens.
    fn fed() -> (Scan, Opened, Arc<AtomicUsize>) {
        let (senders, opened) = mpsc::channel(8);
        let opens = Arc::new(AtomicUsize::new(0));
        let counted = opens.clone();
        let scan: Scan = Arc::new(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            let (pages, read) = mpsc::channel(1);
            senders.try_send(pages).expect("a test reading opens");
            Box::pin(std::future::ready(Ok(read)))
        });
        (scan, opened, opens)
    }

    fn ask_body(credit: u64) -> Value {
        json!({ "product": "chains", "symbols": ["equity:SPY"], "at": 1_791_470_000, "credit": credit })
    }

    /// `n` rows of SPY's chain as one snapshot, every quote figure filled.
    fn snapshot(n: usize) -> Part {
        let rows: Vec<ChainRow> = (0..n)
            .map(|i| {
                let strike = 300 + i;
                let mut row = ChainRow::listing("SPY", &format!("SPY261120C{strike:05}000"))
                    .expect("an option");
                let figure = |k: i64| Some(Decimal::new(i64::try_from(i).unwrap() * 7 + k, 4));
                (row.bid, row.ask, row.mid, row.last) =
                    (figure(1), figure(2), figure(3), figure(4));
                (row.iv, row.bid_iv, row.ask_iv) = (figure(5), figure(6), figure(7));
                (row.delta, row.gamma, row.theta) = (figure(8), figure(9), figure(10));
                (row.vega, row.rho, row.theo) = (figure(11), figure(12), figure(13));
                (row.volume, row.open_interest) = (Some(1_000 + i as u64), Some(9_000));
                row
            })
            .collect();
        let meta = ChainMeta {
            underlying: "SPY".into(),
            provider: Some(ProviderId::register("alpaca").expect("an id")),
            snapshot_dt: 1_791_469_800_000_000,
            spot: Some(Decimal::new(500, 0)),
            expiries: Vec::new(),
            feed: None,
        };
        let batch = chain_batch(meta, &rows).expect("a batch");
        Part {
            symbol: Some("equity:SPY".parse().expect("an item")),
            class: None,
            provider: None,
            source: Source::Store,
            fetched_at_utc: None,
            through_utc: None,
            count: n,
            clamped: false,
            rows: Rows::Batch(batch),
            error: None,
            cost_usd: None,
            segments: Vec::new(),
            tried: Vec::new(),
        }
    }

    fn page(part: Part) -> Result<Scanned, Refusal> {
        Ok(Scanned::Part(Box::new(part)))
    }

    #[tokio::test]
    async fn a_scan_sends_no_frame_past_its_credit() {
        let mut run = Run::new();
        let (scan, mut opened, _) = fed();
        run.ask(7, ask_body(2), &scan);
        assert_eq!(run.line().await, json!({ "ask": 7, "ok": { "scan": 7 } }));
        let pages = opened.recv().await.expect("opened");
        for _ in 0..3 {
            pages.send(page(snapshot(1))).await.expect("read");
        }
        let seqs = [
            run.line().await["seq"].clone(),
            run.line().await["seq"].clone(),
        ];
        assert_eq!(seqs, [json!(1), json!(2)]);
        // The third part is taken and held for credit, so the fourth waits in
        // the channel and a fifth finds it full.
        pages.send(page(snapshot(1))).await.expect("read");
        assert!(
            pages.try_send(page(snapshot(1))).is_err(),
            "framed past its credit"
        );
        assert!(matches!(run.lines.try_recv(), Err(TryRecvError::Empty)));
        run.scans
            .said("more", &json!({ "scan": 7, "credit": 1 }))
            .expect("more");
        assert_eq!(run.line().await["seq"], json!(3));
        run.scans
            .said("more", &json!({ "scan": 7, "credit": 16 }))
            .expect("more");
        pages
            .send(Ok(Scanned::Missing(json!({ "symbol": "equity:QQQ" }))))
            .await
            .expect("read");
        drop(pages);
        assert_eq!(run.line().await["seq"], json!(4));
        assert_eq!(
            run.line().await,
            json!({ "scan": 7, "end": null, "missing": [{ "symbol": "equity:QQQ" }] })
        );
    }

    /// A frame names no `{dataset, version}`: until 2b's R1 a version can
    /// name two row states (W0-3), so none is shown to a plugin.
    #[tokio::test]
    async fn a_scan_frame_names_no_dataset_version() {
        let mut run = Run::new();
        let (scan, mut opened, _) = fed();
        run.ask(2, ask_body(1), &scan);
        assert_eq!(run.line().await["ok"], json!({ "scan": 2 }));
        let pages = opened.recv().await.expect("opened");
        pages.send(page(snapshot(1))).await.expect("read");
        let frame = run.line().await;
        let keys: Vec<&str> = frame
            .as_object()
            .expect("a frame")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["knowable_utc", "rows", "scan", "seq", "symbol"]);
    }

    /// 1,000 full chain rows, ~1 KB each, are one part: every frame stays
    /// under 512 KiB and the rows arrive whole and in order.
    #[tokio::test]
    async fn no_frame_passes_512_kib() {
        let mut run = Run::new();
        let (scan, mut opened, _) = fed();
        run.ask(1, ask_body(16), &scan);
        assert_eq!(run.line().await["ok"], json!({ "scan": 1 }));
        let pages = opened.recv().await.expect("opened");
        pages.send(page(snapshot(1_000))).await.expect("read");
        drop(pages);
        let mut strikes = Vec::new();
        let mut frames = 0;
        loop {
            let line = tokio::time::timeout(HANG, run.lines.recv()).await;
            let Some(Line::Line(line, _)) = line.expect("a line in time") else {
                panic!("its stdin ended");
            };
            assert!(line.len() <= FRAME, "a frame of {} bytes", line.len());
            let frame: Value = serde_json::from_str(&line).expect("JSON");
            if frame.get("end").is_some() {
                assert_eq!(frame["end"], Value::Null);
                break;
            }
            frames += 1;
            assert_eq!(frame["seq"], json!(frames));
            assert_eq!(frame["symbol"], json!("equity:SPY"));
            let rows = frame["rows"].as_array().expect("rows");
            strikes.extend(rows.iter().map(|row| row["contract"].clone()));
        }
        assert!(frames >= 2, "one part, {frames} frame");
        let asked: Vec<Value> = (0..1_000)
            .map(|i| json!(format!("SPY261120C{:05}000", 300 + i)))
            .collect();
        assert_eq!(strikes, asked);
    }

    /// `granted` holds a plugin granted chains alone to chains, whatever it
    /// pins; `tests/process.rs` holds a run's scan ask to it.
    #[tokio::test]
    async fn granted_scans_only_a_read_product() {
        let manifest = Manifest::try_parse(
            "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"bin\"]\n\n[grants]\nreads = [\"chains\"]\n",
        )
        .expect("a manifest");
        let (scan, _opened, opens) = fed();
        let scan = granted(manifest, scan);
        let bars = json!({ "product": "bars", "symbols": ["equity:SPY"], "at": 1, "provider": "databento" });
        let refused = scan(bars).await.expect_err("refused");
        assert_eq!(
            (refused.status, refused.error.as_str()),
            (403, "not_granted")
        );
        assert_eq!(opens.load(Ordering::SeqCst), 0, "the kernel was asked");
        let chains = json!({ "product": "chains", "symbols": ["equity:SPY"], "at": 1, "provider": "databento" });
        assert!(scan(chains).await.is_ok(), "chains pinned anywhere");
        assert_eq!(opens.load(Ordering::SeqCst), 1);
    }

    /// A plugin that keeps sending `more` but reads nothing has at most
    /// [`CREDIT`] frames queued unwritten: each waits for one of its scan's
    /// places, freed only once written.
    #[tokio::test(start_paused = true)]
    async fn an_unread_scan_queues_no_more_than_its_credit() {
        let mut run = Run::new();
        let (scan, mut opened, _) = fed();
        run.ask(3, ask_body(16), &scan);
        assert_eq!(run.line().await, json!({ "ask": 3, "ok": { "scan": 3 } }));
        let pages = opened.recv().await.expect("opened");
        for _ in 0..4 * CREDIT {
            let fed = pages.send(page(snapshot(1)));
            if tokio::time::timeout(HANG, fed).await.is_err() {
                break;
            }
            // Refused once 16 are outstanding: credit is clamped, never added past it.
            let _ = run.scans.said("more", &json!({ "scan": 3, "credit": 16 }));
        }
        let mut unwritten = Vec::new();
        while let Ok(line) = run.lines.try_recv() {
            unwritten.push(line);
        }
        assert!(
            unwritten.len() <= CREDIT,
            "{} frames queued unread",
            unwritten.len()
        );
    }

    /// Four scans open, each waiting on credit, hold none of the run's ask
    /// places; a fifth is refused.
    #[tokio::test]
    async fn a_scan_does_not_hold_an_ask_place() {
        let mut run = Run::new();
        let (scan, mut opened, _) = fed();
        let mut held = Vec::new();
        for n in 0..4 {
            run.ask(n, ask_body(1), &scan);
            assert_eq!(run.line().await["ok"], json!({ "scan": n }));
            let pages = opened.recv().await.expect("opened");
            pages.send(page(snapshot(1))).await.expect("read");
            assert_eq!(run.line().await["seq"], json!(1));
            pages.send(page(snapshot(1))).await.expect("read");
            held.push(pages);
        }
        assert_eq!(
            run.places.available_permits(),
            8,
            "an open scan holds a place"
        );
        run.ask(4, ask_body(1), &scan);
        let refused = run.line().await;
        assert_eq!(
            (
                &refused["ask"],
                &refused["refusal"]["status"],
                &refused["refusal"]["error"]
            ),
            (&json!(4), &json!(429), &json!("scans"))
        );
        assert_eq!(run.places.available_permits(), 8);
    }

    /// The refusal of ask `n`, as `(status, error)`.
    fn refusal(answer: &Value, n: u64) -> (i64, String) {
        assert_eq!(answer["ask"], json!(n), "{answer}");
        let refusal = &answer["refusal"];
        let error = refusal["error"].as_str().expect("an error word");
        (refusal["status"].as_i64().expect("a status"), error.into())
    }

    /// A credit outside 1 to 16 and a number still open are `400 bad_ask`,
    /// before the scan reads; a `more` past 16 outstanding is clamped.
    #[tokio::test]
    async fn a_scan_ask_out_of_its_bounds_is_refused() {
        let mut run = Run::new();
        let (scan, mut opened, opens) = fed();
        for (n, credit) in [(1, 0), (2, 17)] {
            run.ask(n, ask_body(credit), &scan);
            assert_eq!(refusal(&run.line().await, n), (400, "bad_ask".into()));
        }
        run.ask(
            3,
            json!({ "product": "chains", "symbols": ["equity:SPY"], "at": 1 }),
            &scan,
        );
        assert_eq!(refusal(&run.line().await, 3), (400, "bad_ask".into()));
        run.ask(4, ask_body(1), &scan);
        assert_eq!(run.line().await["ok"], json!({ "scan": 4 }));
        let pages = opened.recv().await.expect("opened");
        run.ask(4, ask_body(1), &scan);
        assert_eq!(refusal(&run.line().await, 4), (400, "bad_ask".into()));
        assert_eq!(opens.load(Ordering::SeqCst), 1, "a refused ask read");
        let more = run.scans.said("more", &json!({ "scan": 4, "credit": 16 }));
        assert!(more.is_err(), "past 16 outstanding taken whole");
        let held = lock(&run.scans.0)[&4].credit.available_permits();
        assert_eq!(held, CREDIT);
        drop(pages);
        assert_eq!(run.line().await["end"], Value::Null);
    }

    /// A `stop` ends the scan with no refusal, its unsent pages dropped.
    #[tokio::test]
    async fn a_stopped_scan_ends_with_no_refusal() {
        let mut run = Run::new();
        let (scan, mut opened, _) = fed();
        run.ask(5, ask_body(1), &scan);
        assert_eq!(run.line().await["ok"], json!({ "scan": 5 }));
        let pages = opened.recv().await.expect("opened");
        pages.send(page(snapshot(1))).await.expect("read");
        assert_eq!(run.line().await["seq"], json!(1));
        pages.send(page(snapshot(1))).await.expect("read");
        run.scans.said("stop", &json!({ "scan": 5 })).expect("open");
        assert_eq!(
            run.line().await,
            json!({ "scan": 5, "end": null, "missing": [] })
        );
        assert!(lock(&run.scans.0).is_empty(), "a stopped scan is open");
        let said = run.scans.said("more", &json!({ "scan": 5, "credit": 1 }));
        assert!(said.is_err(), "a more of an ended scan taken");
    }

    /// A `series:` row is keyed `t`, `knowable_utc` and its columns; a column
    /// named as either row key cannot be keyed beside it, so its part is
    /// refused rather than a value read as the row's instant.
    #[test]
    fn a_series_column_named_as_a_row_key_is_refused() {
        let series = |columns: &[&str]| {
            let mut part = snapshot(0);
            part.rows = Rows::Series {
                columns: columns.iter().map(ToString::to_string).collect(),
                t: vec![100],
                knowable_utc: vec![200],
                values: columns.iter().map(|_| vec![7.0]).collect(),
            };
            json_rows(&part)
        };
        assert_eq!(
            series(&["value"]).expect("keyed"),
            [json!({ "t": 100, "knowable_utc": 200, "value": 7.0 })]
        );
        for key in ["t", "knowable_utc"] {
            let refused = series(&["value", key]).expect_err("a row key as a column");
            assert_eq!((refused.status, refused.error.as_str()), (409, "columns"));
        }
    }

    /// A row past `MAX_LINE` as one line ends its scan `413 too_large`,
    /// the frames before it sent.
    #[tokio::test]
    async fn a_row_past_a_line_ends_its_scan_too_large() {
        let mut run = Run::new();
        let (scan, mut opened, _) = fed();
        run.ask(6, ask_body(16), &scan);
        assert_eq!(run.line().await["ok"], json!({ "scan": 6 }));
        let pages = opened.recv().await.expect("opened");
        let mut part = snapshot(0);
        part.rows = Rows::Native(vec![
            json!({ "note": "small" }),
            json!({ "note": "x".repeat(MAX_LINE) }),
        ]);
        pages.send(page(part)).await.expect("read");
        let first = run.line().await;
        assert_eq!(first["rows"], json!([{ "note": "small" }]));
        let end = run.line().await;
        assert_eq!(
            (&end["end"]["status"], &end["end"]["error"]),
            (&json!(413), &json!("too_large"))
        );
    }
}
