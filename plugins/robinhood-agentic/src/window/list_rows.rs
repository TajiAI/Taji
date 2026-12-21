//! Taji's futures list, [`NAME`], in a watchlist widget of its own (X7 b, the decision of 2026-12-20): a dated
//! future's quotes or trades held off chart 1's main ride the row of its root (`/MNQ`), whose `Quote`, `Trade` and
//! `Summary` the page subscribes once the row is drawn. The list is made through the MCP (`create_watchlist`), but its
//! rows are window actions ([`RowPage`]): `add_to_watchlist` and `remove_from_watchlist` take no future. At most
//! [`CAP`] rows, all drawn with no scroll, as Taji never scrolls a list.
//!
//! [`FutureRows`] plans each ready tick (pure, time in ms): an add for each held root without a row, a remove for each
//! row no hold wants. [`FutureList::tick`] runs the plan's writes, adds first, each spending a steer
//! ([`steer::Budget`]) and the lists' 6 a minute ([`McpSession::window_list_write`]) on a visible page; what either
//! budget turns away waits for a later tick. A row whose remove missed [`MISSES`] times in a row stays, counted, and is
//! not removed again until the page next loads ([`FutureList::loaded`]). A contract
//! whose root has no room, whose add missed [`MISSES`] times in a row, or whose own rows the page has not subscribed
//! [`UNRENDERED_MS`] after its row's add or the last reload (a back month: the row streams its front) is refused with
//! that cause and its holds lapsed once; a refusal leaves once the contract is drawn, a no-room one once room returns,
//! a missed one after [`MISSED_MS`], when its root is tried again; a root's misses outlast its holds by as long.
//! `<window dir>/futures-list` keeps the list's id and Taji's rows.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use taji_plugin::BoxFuture;
use taji_plugin::vendor::brokerage::data_request::{future_root, is_dated_future};
use tokio::time::Instant;

use super::cdp::CdpError;
use super::dxlink::Kind;
use super::legend::Miss;
use super::lists::Lists;
use super::refusals::{Cause, Refusals};
use super::steer;
use super::stream::{WindowStream, locked};
use super::tap::Subscribed;
use crate::mcp::session::{Lane, McpSession};

/// The list's name, and its widget's list chooser's.
pub(crate) const NAME: &str = "Taji futures";
/// Rows the widget draws with no scroll: it draws about 26 (X7 b).
pub(crate) const CAP: usize = 25;
/// How long a contract on a row may go unsubscribed after its add or the last reload.
const UNRENDERED_MS: u64 = 30_000;
/// Adds of a root missed in a row before its contracts are refused.
const MISSES: u32 = 3;
/// How long a root whose adds missed is refused before it is tried again: the window's longest retry wait.
pub(crate) const MISSED_MS: u64 = 300_000;

/// A dated contract's root as its row is named: `/MNQH27` is `/MNQ`.
fn root_of(contract: &str) -> Option<String> {
    let bare = contract.strip_prefix('/').filter(|b| is_dated_future(b))?;
    Some(format!("/{}", future_root(bare)?))
}

/// The dated contracts whose `Quote` or `Trade` rows the page subscribes, without the exchange (`/MNQH27:XCME`),
/// resolving a continuous row subscription (`/MNQ:XCME{cfmc=category}`) via the widget's `fronts` (`/MNQ` -> `/MNQH27`).
fn drawn(subs: &Subscribed, fronts: &BTreeMap<String, String>) -> BTreeSet<String> {
    (subs.since.keys())
        .filter(|(kind, symbol)| {
            matches!(kind, Kind::Quote | Kind::Trade) && symbol.starts_with('/')
        })
        .map(|(_, symbol)| {
            let bare = symbol.split([':', '{']).next().unwrap_or(symbol);
            fronts
                .get(bare)
                .cloned()
                .unwrap_or_else(|| bare.to_string())
        })
        .collect()
}

/// One tick's writes, adds first, and the contracts whose holds lapse.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Plan {
    pub(crate) adds: Vec<String>,
    pub(crate) removes: Vec<String>,
    /// Each once, as it is refused.
    pub(crate) lapse: BTreeSet<String>,
}

/// Which roots Taji's futures list carries, over the task's lives.
#[derive(Debug, Default)]
pub(crate) struct FutureRows {
    /// Taji's rows, each root with when its add landed.
    members: BTreeMap<String, u64>,
    /// Each contract on a row the page does not stream, since when.
    unseen: BTreeMap<String, u64>,
    refused: BTreeMap<String, Cause>,
    /// Adds missed in a row, by root, with when the last missed.
    misses: BTreeMap<String, (u32, u64)>,
    /// Each root whose adds missed [`MISSES`] times in a row, since when.
    barred: BTreeMap<String, u64>,
    /// Removes missed in a row, by root.
    stuck: BTreeMap<String, u32>,
    /// Rows whose remove missed [`MISSES`] times in a row, not removed again until the page next loads.
    kept: BTreeSet<String>,
}

impl FutureRows {
    /// The plan for the dated contracts `held` (`/MNQH27`), those of chart 1's `main` root its own, `drawn` the
    /// contracts the page subscribes, room for `cap` rows, the page last reloaded at `reloaded`.
    pub(crate) fn plan(
        &mut self,
        held: &BTreeSet<String>,
        main: Option<&str>,
        drawn: &BTreeSet<String>,
        cap: usize,
        reloaded: u64,
        now: u64,
    ) -> Plan {
        let listed: Vec<(&String, String)> = (held.iter())
            .filter_map(|c| Some((c, root_of(c)?)))
            .filter(|(_, root)| Some(root.as_str()) != main)
            .collect();
        self.barred.retain(|_, at| now < *at + MISSED_MS);
        let barred = &self.barred;
        self.refused.retain(|c, cause| {
            !drawn.contains(c)
                && (*cause != Cause::Missed
                    || root_of(c).is_some_and(|root| barred.contains_key(&root)))
        });
        self.unseen
            .retain(|c, _| held.contains(c) && !drawn.contains(c));
        let mut lapse = BTreeSet::new();
        for (c, root) in &listed {
            if drawn.contains(*c) || self.refused.contains_key(*c) {
                continue;
            }
            let since = *self.unseen.entry((*c).clone()).or_insert(now);
            let Some(added) = self.members.get(root) else {
                continue;
            };
            if now >= since.max(*added).max(reloaded) + UNRENDERED_MS {
                self.unseen.remove(*c);
                refuse(&mut self.refused, &mut lapse, c, Cause::Unrendered);
            }
        }
        let wanting: Vec<&(&String, String)> = (listed.iter())
            .filter(|(c, _)| !self.refused.contains_key(*c))
            .collect();
        let wanted: BTreeSet<&String> = wanting.iter().map(|(_, root)| root).collect();
        self.misses
            .retain(|root, (_, at)| wanted.contains(root) || now < *at + MISSED_MS);
        let removes: Vec<String> = (self.members.keys())
            .filter(|root| !wanted.contains(root) && !self.kept.contains(*root))
            .cloned()
            .collect();
        let mut room = cap.saturating_sub(self.members.len() - removes.len());
        let mut adds = Vec::new();
        for root in wanted
            .into_iter()
            .filter(|r| !self.members.contains_key(*r))
        {
            let cause = if self.barred.contains_key(root) {
                Cause::Missed
            } else if room == 0 {
                Cause::NoRoom
            } else {
                room -= 1;
                adds.push(root.clone());
                continue;
            };
            for (c, _) in wanting.iter().filter(|(_, r)| r == root) {
                refuse(&mut self.refused, &mut lapse, c, cause);
            }
        }
        if room > 0 {
            self.refused.retain(|_, cause| *cause != Cause::NoRoom);
        }
        Plan {
            adds,
            removes,
            lapse,
        }
    }

    /// An add of `root` landed (`ok`) or missed; the [`MISSES`]th miss in a row bars it for [`MISSED_MS`].
    pub(crate) fn added(&mut self, root: &str, ok: bool, now: u64) {
        if ok {
            self.members.insert(root.to_string(), now);
            self.misses.remove(root);
            return;
        }
        let (misses, at) = self.misses.entry(root.to_string()).or_default();
        *misses += 1;
        *at = now;
        if *misses >= MISSES {
            self.misses.remove(root);
            self.barred.insert(root.to_string(), now);
        }
    }

    /// A remove of `root` landed (`ok`) or missed; a row whose remove missed [`MISSES`] times in a row is kept.
    pub(crate) fn removed(&mut self, root: &str, ok: bool) {
        if ok {
            self.members.remove(root);
            self.stuck.remove(root);
            return;
        }
        let stuck = self.stuck.entry(root.to_string()).or_default();
        *stuck += 1;
        if *stuck >= MISSES {
            log::warn!("robinhood: {root}'s row on {NAME} was not removed; it is left there");
            self.stuck.remove(root);
            self.kept.insert(root.to_string());
        }
    }

    /// The roots the rows carry.
    pub(crate) fn carried(&self) -> BTreeSet<String> {
        self.members.keys().cloned().collect()
    }

    /// Each contract refused now, with its cause.
    pub(crate) fn refused(&self) -> impl Iterator<Item = (String, Cause)> + '_ {
        self.refused.iter().map(|(c, cause)| (c.clone(), *cause))
    }
}

fn refuse(
    refused: &mut BTreeMap<String, Cause>,
    lapse: &mut BTreeSet<String>,
    contract: &str,
    cause: Cause,
) {
    if refused.insert(contract.to_string(), cause).is_none() {
        lapse.insert(contract.to_string());
    }
}

/// The page's row writes on Taji's futures list, each a miss or done.
pub(crate) trait RowPage: Sync {
    fn add_row<'a>(&'a self, root: &'a str) -> BoxFuture<'a, Result<(), Miss>>;
    fn remove_row<'a>(&'a self, root: &'a str) -> BoxFuture<'a, Result<(), Miss>>;
}

/// What a ready tick reads and writes: the seated login's session (none: nothing is written), the steer budget, the
/// stream, the refusals, the page's subscriptions, chart 1's main, and whether a widget shows the list on a visible
/// page.
pub(crate) struct Ticking<'a> {
    pub(crate) session: Option<&'a McpSession>,
    pub(crate) budget: &'a Mutex<steer::Budget>,
    pub(crate) stream: &'a WindowStream,
    pub(crate) refusals: &'a Refusals,
    pub(crate) subs: &'a Subscribed,
    /// Each future root (`/MNQ`) drawn in Taji's futures widget -> its dated front contract (`/MNQH27`).
    pub(crate) fronts: &'a BTreeMap<String, String>,
    pub(crate) main: Option<&'a str>,
    pub(crate) shown: bool,
    pub(crate) visible: bool,
    pub(crate) reloaded: u64,
    pub(crate) now: u64,
}

/// Taji's futures list on the account and its rows.
pub(crate) struct FutureList {
    path: PathBuf,
    id: Option<String>,
    rows: FutureRows,
}

impl FutureList {
    /// The list kept in `dir`, its rows Taji's, as added at 0; none when the file is absent or unreadable.
    pub(crate) fn load(dir: &Path) -> Self {
        let path = dir.join("futures-list");
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let mut words = text.lines().next().unwrap_or_default().split('\t');
        let id = (words.next())
            .filter(|id| !id.is_empty() && *id != "-")
            .map(str::to_string);
        let members = words.map(|root| (root.to_string(), 0)).collect();
        FutureList {
            path,
            id,
            rows: FutureRows {
                members,
                ..FutureRows::default()
            },
        }
    }

    /// The page loaded: a row whose removes missed is tried again.
    pub(crate) fn loaded(&mut self) {
        self.rows.kept.clear();
    }

    fn save(&self) {
        let line = std::iter::once(self.id.clone().unwrap_or_else(|| "-".into()))
            .chain(self.rows.members.keys().cloned())
            .collect::<Vec<_>>()
            .join("\t");
        let written = (self.path.parent())
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&self.path, format!("{line}\n")));
        if let Err(e) = written {
            log::warn!(
                "robinhood window: keeping {NAME} at {}: {e}",
                self.path.display()
            );
        }
    }

    /// The list on the account: the kept one while the account lists it, else its own list named [`NAME`] (adopted,
    /// `true`) or one made. A list the account no longer lists takes its rows with it.
    ///
    /// # Errors
    ///
    /// [`Lane`]: a busy or paused lane sent nothing.
    pub(crate) async fn make(&mut self, s: &McpSession) -> Result<bool, Lane> {
        if let Some(id) = &self.id {
            let listed = Lists::listed(s).await.map_err(Lane::Mcp)?;
            if listed.iter().any(|l| l.id == *id) {
                return Ok(true);
            }
            log::info!("robinhood: {NAME} is gone from the account");
            self.rows.members.clear();
        }
        let (id, adopted) = Lists::own_or_made(s, NAME).await?;
        self.id = Some(id);
        self.save();
        Ok(adopted)
    }

    /// One ready tick: the plan for the futures the stream holds, its writes run on `page` while a widget shows the
    /// list on a visible page, then the refusals and lapses written; the health sentence, if any.
    ///
    /// # Errors
    ///
    /// The client's, from a write.
    pub(crate) async fn tick(
        &mut self,
        page: &dyn RowPage,
        at: &Ticking<'_>,
    ) -> Result<Option<String>, CdpError> {
        let holds = at.stream.chart_holds();
        let held = &holds.future_quotes | &holds.future_trades;
        let writable = at.shown && self.id.is_some();
        let cap = if writable { CAP } else { 0 };
        let plan = self.rows.plan(
            &held,
            at.main,
            &drawn(at.subs, at.fronts),
            cap,
            at.reloaded,
            at.now,
        );
        let writes = (plan.adds.iter().map(|root| (root, true)))
            .chain(plan.removes.iter().map(|root| (root, false)));
        let mut wrote = false;
        for (root, add) in writes {
            if !writable || !at.visible {
                break;
            }
            if add && self.rows.members.len() >= CAP {
                continue;
            }
            // Checked before the lane's charge, so a capped steer budget spends none of the lists'.
            let spent = {
                let mut budget = locked(at.budget);
                let now = Instant::now();
                budget.capped(now).is_none()
                    && at.session.is_some_and(McpSession::window_list_write)
                    && budget.spend(now).is_ok()
            };
            if !spent {
                break;
            }
            let done = match add {
                true => page.add_row(root).await,
                false => page.remove_row(root).await,
            };
            let ok = match done {
                Err(Miss::Cdp(e)) => return Err(e),
                Err(m) => {
                    log::info!("robinhood: {root}'s row on {NAME} (add: {add}) missed: {m:?}");
                    false
                }
                Ok(()) => true,
            };
            wrote = true;
            match add {
                true => self.rows.added(root, ok, at.now),
                false => self.rows.removed(root, ok),
            }
        }
        if wrote {
            self.save();
        }
        // Refused before lapsed, so the re-ask a lapse brings is routed elsewhere.
        at.refusals
            .future_rows(self.rows.carried(), self.rows.refused());
        at.stream.lapse_futures(&plan.lapse);
        Ok(match (&self.id, at.shown) {
            (None, _) => Some(format!(
                "Robinhood has not made Taji's watchlist {NAME} yet, so futures off the chart go to your other providers"
            )),
            (Some(_), false) => Some(format!(
                "Robinhood Legend shows no watchlist on {NAME}, so futures off the chart go to your other providers"
            )),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::time::Duration;

    use serde_json::{Value, json};
    use taji_plugin::vendor::TickEvent;
    use taji_plugin::vendor::brokerage::{DataProduct, Subject};
    use tokio::sync::broadcast;
    use wiremock::matchers::{body_partial_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::mcp::session::tests::session_primed;
    use crate::window::stream::tests::end;

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    /// A page whose every write lands, unless its root is in `missing`; each write logged.
    #[derive(Default)]
    struct FakePage {
        log: Mutex<Vec<(String, bool)>>,
        missing: BTreeSet<String>,
    }

    impl FakePage {
        fn write(&self, root: &str, add: bool) -> Result<(), Miss> {
            self.log.lock().unwrap().push((root.to_string(), add));
            match self.missing.contains(root) {
                true => Err(Miss::NotThere("the symbol's row")),
                false => Ok(()),
            }
        }

        fn taken(&self) -> Vec<(String, bool)> {
            std::mem::take(&mut *self.log.lock().unwrap())
        }
    }

    impl RowPage for FakePage {
        fn add_row<'a>(&'a self, root: &'a str) -> BoxFuture<'a, Result<(), Miss>> {
            Box::pin(async move { self.write(root, true) })
        }
        fn remove_row<'a>(&'a self, root: &'a str) -> BoxFuture<'a, Result<(), Miss>> {
            Box::pin(async move { self.write(root, false) })
        }
    }

    /// The page subscribing `Quote` and `Trade` of each of `contracts` on the exchange.
    fn subscribed(contracts: &[&str]) -> Subscribed {
        let since = (contracts.iter())
            .flat_map(|c| [Kind::Quote, Kind::Trade].map(|k| ((k, format!("{c}:XCME")), 0)))
            .collect();
        Subscribed {
            since,
            last_row: HashMap::new(),
        }
    }

    /// A list kept in `dir` as made, with no rows.
    fn made(dir: &Path) -> FutureList {
        std::fs::write(dir.join("futures-list"), "list-f\n").unwrap();
        FutureList::load(dir)
    }

    struct Rig {
        budget: Mutex<steer::Budget>,
        stream: WindowStream,
        refusals: Refusals,
        session: McpSession,
        fronts: BTreeMap<String, String>,
        page: FakePage,
        dir: tempfile::TempDir,
    }

    fn rig() -> Rig {
        Rig {
            budget: Mutex::default(),
            stream: WindowStream::window(end()),
            refusals: Refusals::default(),
            // Nothing listens: a window write sends nothing.
            session: session_primed("http://127.0.0.1:9".into(), Duration::from_secs(5)),
            fronts: BTreeMap::new(),
            page: FakePage::default(),
            dir: tempfile::tempdir().unwrap(),
        }
    }

    impl Rig {
        fn at<'a>(&'a self, subs: &'a Subscribed, main: Option<&'a str>, now: u64) -> Ticking<'a> {
            Ticking {
                session: Some(&self.session),
                budget: &self.budget,
                stream: &self.stream,
                refusals: &self.refusals,
                subs,
                fronts: &self.fronts,
                main,
                shown: true,
                visible: true,
                reloaded: 0,
                now,
            }
        }

        fn hold(&self, contract: &str, product: DataProduct) -> broadcast::Receiver<TickEvent> {
            let item: Subject = format!("future:{contract}").parse().unwrap();
            self.stream.hold_ticks(&item, product).unwrap()
        }

        fn why(&self, product: DataProduct, contract: &str) -> Option<String> {
            let ask = taji_plugin::vendor::brokerage::Get {
                product,
                provider: None,
                class: None,
                symbols: vec![format!("future:{contract}").parse().unwrap()],
                timeframe: None,
                adjustment: None,
                session: None,
                words: std::collections::BTreeMap::new(),
                limit: None,
                from: None,
                to: 0,
                at: None,
            };
            self.refusals.refuses(product, &ask)
        }
    }

    fn quote_row(symbol: &str, bid: f64) -> Value {
        json!({"askPrice": bid + 0.25, "askTime": 1_800_000_000_000_i64, "bidPrice": bid, "bidTime": 1_800_000_000_000_i64, "eventSymbol": symbol, "eventType": "Quote"})
    }

    /// A future held off the chart's main gets its root's row, which streams it once drawn; the main's own root takes
    /// no row; the hold's end removes the row.
    #[tokio::test(start_paused = true)]
    async fn a_future_off_the_main_is_added_streams_and_its_row_leaves_with_its_hold() {
        let r = rig();
        let mut list = made(r.dir.path());
        let main = r.hold("MESH27", DataProduct::Quotes);
        let mut quotes = r.hold("MNQH27", DataProduct::Quotes);
        let trades = r.hold("MNQH27", DataProduct::Trades);
        let none = Subscribed::default();

        let note = list
            .tick(&r.page, &r.at(&none, Some("/MES"), 0))
            .await
            .unwrap();
        assert_eq!(note, None);
        assert_eq!(
            r.page.taken(),
            [("/MNQ".to_string(), true)],
            "never the main's root"
        );
        assert_eq!(list.rows.carried(), set(&["/MNQ"]));
        assert_eq!(r.why(DataProduct::Quotes, "MNQH27"), None, "carried");
        assert_eq!(
            FutureList::load(r.dir.path()).rows.carried(),
            set(&["/MNQ"]),
            "kept"
        );

        let drawn = subscribed(&["/MNQH27"]);
        list.tick(&r.page, &r.at(&drawn, Some("/MES"), 5_000))
            .await
            .unwrap();
        assert!(r.page.taken().is_empty(), "nothing more to write");
        r.stream.deliver_ticks(vec![quote_row("/MNQH27", 21000.0)]);
        match quotes.try_recv() {
            Ok(TickEvent::Quote(q)) => assert_eq!(q.symbol, "MNQH27"),
            other => panic!("{other:?}"),
        }

        drop((quotes, trades));
        list.tick(&r.page, &r.at(&drawn, Some("/MES"), 10_000))
            .await
            .unwrap();
        assert_eq!(r.page.taken(), [("/MNQ".to_string(), false)]);
        assert!(list.rows.carried().is_empty());
        assert_eq!(FutureList::load(r.dir.path()).rows.carried(), set(&[]));
        drop(main);
    }

    /// The 26th root finds no room: its contracts are refused and lapsed once, and the refusal leaves once a row frees.
    #[tokio::test(start_paused = true)]
    async fn the_26th_root_is_refused_no_room_until_a_row_frees() {
        let mut rows = FutureRows::default();
        let roots: Vec<String> = (0..26)
            .map(|i| format!("/R{}", char::from(b'A' + i)))
            .collect();
        let held: BTreeSet<String> = roots.iter().map(|r| format!("{r}H27")).collect();
        let plan = rows.plan(&held, None, &BTreeSet::new(), CAP, 0, 0);
        assert_eq!(plan.adds.len(), CAP);
        assert_eq!(plan.lapse, set(&["/RZH27"]), "lapsed once");
        for root in &plan.adds {
            rows.added(root, true, 0);
        }
        let refused: Vec<_> = rows.refused().collect();
        assert_eq!(refused, [("/RZH27".to_string(), Cause::NoRoom)]);
        let mut drawn = held.clone();
        drawn.remove("/RZH27");
        let again = rows.plan(&held, None, &drawn, CAP, 0, 1_000);
        assert_eq!(again, Plan::default(), "not lapsed again, nothing written");

        let mut fewer = held.clone();
        fewer.remove("/RAH27");
        fewer.remove("/RZH27");
        let plan = rows.plan(&fewer, None, &fewer, CAP, 0, 2_000);
        assert_eq!(plan.removes, ["/RA"]);
        assert_eq!(rows.refused().count(), 0, "room returned");
    }

    /// Writes spend the lists' 6 a minute, adds first; what it turns away waits for a later tick.
    #[tokio::test(start_paused = true)]
    async fn writes_past_six_a_minute_wait_for_a_later_tick() {
        let r = rig();
        let mut list = made(r.dir.path());
        let roots = ["/ES", "/NQ", "/CL", "/GC", "/RTY", "/YM", "/ZB", "/SI"];
        let holds: Vec<_> = (roots.iter())
            .map(|root| r.hold(&format!("{}H27", &root[1..]), DataProduct::Trades))
            .collect();
        let none = Subscribed::default();
        list.tick(&r.page, &r.at(&none, None, 0)).await.unwrap();
        assert_eq!(r.page.taken().len(), 6, "six a minute");
        list.tick(&r.page, &r.at(&none, None, 5_000)).await.unwrap();
        assert!(r.page.taken().is_empty(), "the budget is spent");
        assert_eq!(
            r.why(DataProduct::Trades, "ZBH27"),
            None,
            "waiting, not refused"
        );

        tokio::time::advance(Duration::from_secs(61)).await;
        let contracts: Vec<String> = roots.iter().map(|root| format!("{root}H27")).collect();
        let drawn = subscribed(&contracts.iter().map(String::as_str).collect::<Vec<_>>());
        list.tick(&r.page, &r.at(&drawn, None, 66_000))
            .await
            .unwrap();
        let rest = r.page.taken();
        assert_eq!(rest.len(), 2);
        assert!(rest.iter().all(|(_, add)| *add));
        assert_eq!(list.rows.carried().len(), 8);
        drop(holds);
    }

    /// A row write spends a steer before any click; a capped steer budget writes nothing and spends none of the lists',
    /// the add waiting, not refused, for a tick after the budget frees.
    #[tokio::test(start_paused = true)]
    async fn a_row_write_spends_a_steer_and_waits_while_the_steer_budget_is_capped() {
        let r = rig();
        let mut list = made(r.dir.path());
        let _h = r.hold("MNQH27", DataProduct::Quotes);
        let none = Subscribed::default();
        for _ in 0..20 {
            locked(&r.budget).spend(Instant::now()).unwrap();
        }
        list.tick(&r.page, &r.at(&none, None, 0)).await.unwrap();
        assert!(r.page.taken().is_empty(), "capped: no click");
        assert_eq!(locked(&r.budget).spent(), 20);
        assert_eq!(
            r.why(DataProduct::Quotes, "MNQH27"),
            None,
            "waiting, not refused"
        );

        tokio::time::advance(Duration::from_secs(61)).await;
        list.tick(&r.page, &r.at(&none, None, 61_000))
            .await
            .unwrap();
        assert_eq!(r.page.taken(), [("/MNQ".to_string(), true)]);
        assert_eq!(locked(&r.budget).spent(), 21, "the add spent one");
    }

    /// A root's misses outlast its holds: a hold dropped and taken again does not reset the count toward the bar.
    #[test]
    fn a_roots_misses_survive_its_hold_leaving() {
        let mut rows = FutureRows::default();
        let held = set(&["/CLF27"]);
        let none = BTreeSet::new();
        for t in [0, 5_000] {
            assert_eq!(rows.plan(&held, None, &none, CAP, 0, t).adds, ["/CL"]);
            rows.added("/CL", false, t);
        }
        assert_eq!(
            rows.plan(&none, None, &none, CAP, 0, 10_000),
            Plan::default()
        );
        assert_eq!(rows.plan(&held, None, &none, CAP, 0, 15_000).adds, ["/CL"]);
        rows.added("/CL", false, 15_000);
        let barred = rows.plan(&held, None, &none, CAP, 0, 20_000);
        assert!(barred.adds.is_empty(), "the third miss bars it");
        assert_eq!(
            rows.refused().collect::<Vec<_>>(),
            [("/CLF27".to_string(), Cause::Missed)]
        );

        let mut rows = FutureRows::default();
        rows.added("/CL", false, 0);
        rows.added("/CL", false, 5_000);
        rows.plan(&none, None, &none, CAP, 0, 5_000 + MISSED_MS);
        rows.added("/CL", false, 5_000 + MISSED_MS);
        assert_eq!(
            rows.plan(&held, None, &none, CAP, 0, 5_000 + MISSED_MS)
                .adds,
            ["/CL"],
            "aged out: counted afresh"
        );
    }

    /// A row whose remove missed three times in a row is kept, counted for room and not removed again until the page
    /// next loads.
    #[test]
    fn a_row_whose_remove_missed_three_times_is_kept_and_counted() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("futures-list"), "list-f\t/MNQ\n").unwrap();
        let mut list = FutureList::load(dir.path());
        let none = BTreeSet::new();
        for t in 0..3 {
            assert_eq!(
                list.rows.plan(&none, None, &none, CAP, 0, t).removes,
                ["/MNQ"]
            );
            list.rows.removed("/MNQ", false);
        }
        assert_eq!(
            list.rows.plan(&none, None, &none, CAP, 0, 3),
            Plan::default(),
            "no fourth try"
        );
        assert_eq!(list.rows.carried(), set(&["/MNQ"]), "still drawn");
        let held: BTreeSet<String> = (0..25)
            .map(|i| format!("/R{}H27", char::from(b'A' + i)))
            .collect();
        let plan = list.rows.plan(&held, None, &none, CAP, 0, 4);
        assert_eq!(plan.adds.len(), CAP - 1, "the kept row takes room");
        assert_eq!(plan.lapse, set(&["/RYH27"]));

        list.loaded();
        assert_eq!(
            list.rows.plan(&none, None, &none, CAP, 0, 5).removes,
            ["/MNQ"],
            "tried again"
        );
    }

    /// A contract its root's row does not stream within 30 s (a back month) is refused and lapsed once; a miss three
    /// times in a row refuses the root's contracts; a hidden page writes nothing.
    #[tokio::test(start_paused = true)]
    async fn an_unstreamed_contract_or_a_root_never_added_is_refused_and_lapsed_once() {
        let r = rig();
        let mut list = made(r.dir.path());
        let mut back = r.hold("MNQM27", DataProduct::Quotes);
        let front = r.hold("MNQH27", DataProduct::Quotes);
        let none = Subscribed::default();
        let mut at = r.at(&none, None, 0);
        at.visible = false;
        list.tick(&r.page, &at).await.unwrap();
        assert!(r.page.taken().is_empty(), "hidden");

        list.tick(&r.page, &r.at(&none, None, 1_000)).await.unwrap();
        assert_eq!(
            r.page.taken(),
            [("/MNQ".to_string(), true)],
            "one row a root"
        );
        let drawn = subscribed(&["/MNQH27"]);
        list.tick(&r.page, &r.at(&drawn, None, 30_000))
            .await
            .unwrap();
        assert_eq!(r.why(DataProduct::Quotes, "MNQM27"), None, "not yet");
        list.tick(&r.page, &r.at(&drawn, None, 31_000))
            .await
            .unwrap();
        assert_eq!(
            r.why(DataProduct::Quotes, "MNQM27").as_deref(),
            Some("Robinhood Legend's watchlist is not drawing this symbol's row")
        );
        assert_eq!(r.why(DataProduct::Quotes, "MNQH27"), None);
        assert!(
            matches!(back.try_recv(), Err(broadcast::error::TryRecvError::Closed)),
            "lapsed"
        );
        assert!(r.page.taken().is_empty(), "the front keeps the row");

        let r = rig();
        let mut list = made(r.dir.path());
        let page = FakePage {
            missing: set(&["/CL"]),
            ..FakePage::default()
        };
        let mut cl = r.hold("CLF27", DataProduct::Trades);
        for t in 0..4 {
            list.tick(&page, &r.at(&none, None, t * 5_000))
                .await
                .unwrap();
        }
        assert_eq!(page.taken().len(), 3, "three misses, then none");
        let missed = "Robinhood Legend could not add this future's row to Taji's watchlist";
        assert_eq!(r.why(DataProduct::Trades, "CLF27").as_deref(), Some(missed));
        assert!(matches!(
            cl.try_recv(),
            Err(broadcast::error::TryRecvError::Closed)
        ));
        drop(front);

        // The page's misses are its own, not Robinhood's refusal: the root is tried again after the backoff.
        let _cl = r.hold("CLF27", DataProduct::Trades);
        list.tick(&page, &r.at(&none, None, 10_000 + MISSED_MS - 1))
            .await
            .unwrap();
        assert!(page.taken().is_empty(), "barred until the backoff ends");
        assert_eq!(r.why(DataProduct::Trades, "CLF27").as_deref(), Some(missed));
        list.tick(&page, &r.at(&none, None, 10_000 + MISSED_MS))
            .await
            .unwrap();
        assert_eq!(page.taken(), [("/CL".to_string(), true)], "tried again");
        assert_eq!(
            r.why(DataProduct::Trades, "CLF27"),
            None,
            "waiting, not refused"
        );
    }

    /// A list never made or no widget showing it writes nothing and says why; a hidden window refuses a future no row
    /// carries, never the main's.
    #[tokio::test(start_paused = true)]
    async fn no_list_or_widget_writes_nothing_and_says_why() {
        let r = rig();
        let none = Subscribed::default();
        let mut list = FutureList::load(r.dir.path());
        let note = list.tick(&r.page, &r.at(&none, None, 0)).await.unwrap();
        assert!(
            note.unwrap()
                .contains("has not made Taji's watchlist Taji futures")
        );
        let _h = r.hold("MNQH27", DataProduct::Quotes);
        let mut list = made(r.dir.path());
        let mut at = r.at(&none, None, 0);
        at.shown = false;
        let note = list.tick(&r.page, &at).await.unwrap();
        assert!(note.unwrap().contains("shows no watchlist on Taji futures"));
        assert!(r.page.taken().is_empty());
        assert_eq!(
            r.why(DataProduct::Quotes, "MNQH27").as_deref(),
            Some("Taji's Robinhood watchlists are full"),
            "no widget, no room"
        );

        let r = rig();
        r.refusals.chart(vec![
            (DataProduct::Quotes, "/MES".into(), Cause::Held),
            (DataProduct::Quotes, "/MESH27".into(), Cause::Held),
        ]);
        assert_eq!(
            r.why(DataProduct::Quotes, "MESM27").as_deref(),
            Some("Robinhood Legend's chart is showing /MES for another pane"),
            "the main's root, a back month"
        );
        assert_eq!(r.why(DataProduct::Quotes, "MNQH27"), None, "another root");
        r.refusals
            .block(Some(super::super::refusals::Blocked::Hidden));
        assert_eq!(r.why(DataProduct::Quotes, "MESH27"), None, "the main's");
        assert_eq!(
            r.why(DataProduct::Quotes, "MNQH27").as_deref(),
            Some("Robinhood Legend is hidden and cannot switch symbols")
        );
        r.refusals.future_rows(set(&["/MNQ"]), []);
        assert_eq!(r.why(DataProduct::Quotes, "MNQH27"), None, "carried");
    }

    /// `tool` answers `data` once.
    async fn answer(server: &MockServer, tool: &str, data: Value) {
        Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(
                json!({"method": "tools/call", "params": {"name": tool}}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"jsonrpc": "2.0", "id": 1, "result": {"structuredContent": {"data": data}}}),
            ))
            .up_to_n_times(1)
            .expect(1)
            .mount(server)
            .await;
    }

    fn listing(lists: &[(&str, &str)]) -> Value {
        let rows: Vec<Value> = (lists.iter())
            .map(|(id, name)| json!({"id": id, "display_name": name, "owner_type": "custom"}))
            .collect();
        json!({ "watchlists": rows })
    }

    /// The list is made through the MCP and kept by id; a kept list the account no longer lists is made again, its
    /// rows gone with it.
    #[tokio::test]
    async fn the_list_is_made_through_the_mcp_and_made_again_once_gone() {
        let server = MockServer::start().await;
        answer(&server, "get_watchlists", listing(&[("theirs", "Picks")])).await;
        answer(&server, "create_watchlist", json!({})).await;
        answer(&server, "get_watchlists", listing(&[("list-f", NAME)])).await;
        let s = session_primed(server.uri(), Duration::from_secs(5));
        let dir = tempfile::tempdir().unwrap();
        let mut list = FutureList::load(dir.path());
        assert_eq!(list.make(&s).await, Ok(false), "made");
        assert_eq!(FutureList::load(dir.path()).id.as_deref(), Some("list-f"));

        std::fs::write(dir.path().join("futures-list"), "list-f\t/MNQ\n").unwrap();
        let mut list = FutureList::load(dir.path());
        answer(&server, "get_watchlists", listing(&[("other", NAME)])).await;
        answer(&server, "get_watchlists", listing(&[("other", NAME)])).await;
        assert_eq!(list.make(&s).await, Ok(true), "adopted by name");
        let kept = FutureList::load(dir.path());
        assert_eq!(kept.id.as_deref(), Some("other"));
        assert!(kept.rows.carried().is_empty());
    }

    /// A continuous row in `Taji futures` subscribes `/MNQ:XCME{cfmc=category}` while its widget gridcell shows
    /// `/MNQH27` (measured live 2026-12-21): the front contract is drawn and never refused unrendered, while a back
    /// month `/MNQM27` still is.
    #[test]
    fn continuous_row_subscription_draws_its_front_contract_only() {
        let mut since = HashMap::new();
        since.insert((Kind::Quote, "/MNQ:XCME{cfmc=category}".to_string()), 0);
        let subs = Subscribed {
            since,
            last_row: HashMap::new(),
        };
        let fronts = BTreeMap::from([("/MNQ".to_string(), "/MNQH27".to_string())]);
        let got = drawn(&subs, &fronts);
        assert!(got.contains("/MNQH27"), "front contract drawn: {got:?}");
        assert!(!got.contains("/MNQM27"), "back month not drawn");
    }
}
