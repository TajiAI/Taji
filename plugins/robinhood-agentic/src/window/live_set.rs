//! Which held symbols Taji's two Legend watchlists carry, so the page subscribes their rows: pure, each 5 s ready tick
//! (`ROBINHOOD-UNIFIED.md` § The live-set algorithm), with time a parameter in ms. [`LiveSet::observe`] names the
//! members the page serves; [`LiveSet::want`] places trades symbols before quotes, evicting only for room the least
//! recently wanted member no trades hold wants and resident 60 s, and returns at most one [`Write`] and the symbols to
//! refuse. The person's rows are kept and counted. A member unserved 30 s after its add or the last reload is
//! unrendered: the list's cap falls to its served count and the member goes. A trades symbol with no room is refused
//! and lapsed once; a list with none served is [`Widget::Drift`], never written again. Each refusal leaves when room
//! returns. A member read back missing twice, or an item whose add the venue refused, is never added to that list
//! again, and one whose remove the venue refused is never removed again. A list read back gone is recreated once a
//! day; the second loss is `Drift`.
//!
//! Choices the algorithm leaves open: a day is a rolling 24 h; coalescing is no write within 10 s of the last; a write
//! counts toward the day cap once acked, a list made but not read back and one made outside [`LiveSet::want`] too
//! ([`LiveSet::spent`]); quotes take room newest ask first and evict only members no hold wants; room
//! is a free row or an evictable member on a written list; a cap is restored by the first observe after a read-back
//! or reload with the whole list served; a gone list's members are placed again like any unlisted symbol; a member
//! kept from before a restart counts as added at the restart.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::mem::discriminant;

const UNRENDERED_MS: u64 = 30_000;
const RESIDENT_MS: u64 = 60_000;
const COALESCE_MS: u64 = 10_000;
const READ_MS: u64 = 300_000;
const DAY_MS: u64 = 24 * 3600 * 1000;
const DAY_WRITES: usize = 200;

/// A watchlist row's instrument.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Item {
    Equity(String),
    Index(String),
    Crypto { pair_id: String },
}

/// One list write; an `Add` or `Remove` carries one [`Item`] kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Write {
    Create { slot: usize },
    Add { list: String, items: Vec<Item> },
    Remove { list: String, items: Vec<Item> },
}

/// A list's watchlist widget on Taji's layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Widget {
    Missing,
    Showing,
    /// It shows none of Taji's rows; the words say why.
    Drift(String),
}

/// Why a trades symbol is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cause {
    NoRoom,
    /// The venue refused to add it to a list.
    Refused,
    Unrendered,
}

/// One ready tick's output.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Tick {
    pub(crate) write: Option<Write>,
    /// Every symbol refused now; an entry stays until room returns.
    pub(crate) refused: BTreeMap<Item, Cause>,
    /// Trades holds to lapse, each once, as it enters `refused`.
    pub(crate) lapse: BTreeSet<Item>,
    /// The slots whose list is due a read-back.
    pub(crate) read: Vec<usize>,
}

pub(crate) struct ListState {
    id: Option<String>,
    /// Taji's members, each with when its add was acked.
    members: BTreeMap<Item, u64>,
    /// The person's rows.
    mine: BTreeSet<Item>,
    /// Members unrendered, to remove.
    stale: BTreeSet<Item>,
    /// How often each Taji member was read back missing; it is re-added once.
    lost: BTreeMap<Item, u32>,
    /// Items whose add the venue refused.
    denied_add: BTreeSet<Item>,
    /// Items whose remove the venue refused; never sent again.
    denied_remove: BTreeSet<Item>,
    rows: usize,
    cap: usize,
    widget: Widget,
    mounted_ms: u64,
    read_ms: u64,
    read_now: bool,
    served: usize,
    removed: bool,
    recheck: bool,
    recreated_ms: Option<u64>,
    create: bool,
}

struct Wanted {
    asked: u64,
    last: u64,
}

pub(crate) struct LiveSet {
    lists: [ListState; 2],
    lru: BTreeMap<Item, Wanted>,
    /// Each acked write over the last day, oldest first.
    day: VecDeque<u64>,
    refused: BTreeMap<Item, Cause>,
    inflight: bool,
    written_ms: Option<u64>,
    reloaded_ms: Option<u64>,
}

impl LiveSet {
    /// Both lists by stored id, each widget drawing `rows`.
    pub fn new(ids: [Option<String>; 2], rows: usize) -> Self {
        LiveSet {
            lists: ids.map(|id| ListState {
                id,
                members: BTreeMap::new(),
                mine: BTreeSet::new(),
                stale: BTreeSet::new(),
                lost: BTreeMap::new(),
                denied_add: BTreeSet::new(),
                denied_remove: BTreeSet::new(),
                rows,
                cap: rows,
                widget: Widget::Missing,
                mounted_ms: 0,
                read_ms: 0,
                read_now: false,
                served: 0,
                removed: false,
                recheck: false,
                recreated_ms: None,
                create: false,
            }),
            lru: BTreeMap::new(),
            day: VecDeque::new(),
            refused: BTreeMap::new(),
            inflight: false,
            written_ms: None,
            reloaded_ms: None,
        }
    }

    /// Both lists as kept before a restart, by stored id and Taji's members, each taken as added at `now_ms`, so they
    /// are not counted as the person's rows.
    pub fn kept(lists: [(Option<String>, BTreeSet<Item>); 2], rows: usize, now_ms: u64) -> Self {
        let ids = [lists[0].0.clone(), lists[1].0.clone()];
        let mut s = LiveSet::new(ids, rows);
        for (l, (_, members)) in s.lists.iter_mut().zip(lists) {
            l.members = members.into_iter().map(|m| (m, now_ms)).collect();
        }
        s
    }

    /// The slot's list is `id` from `now_ms`, `members` Taji's rows on it (an adopted list's).
    pub fn created(&mut self, slot: usize, id: String, members: &BTreeSet<Item>, now_ms: u64) {
        let l = &mut self.lists[slot];
        l.id = Some(id);
        l.members = members.iter().map(|m| (m.clone(), now_ms)).collect();
    }

    /// The slot's widget shows its list from `now_ms`.
    pub fn mounted(&mut self, slot: usize, now_ms: u64) {
        let l = &mut self.lists[slot];
        l.widget = Widget::Showing;
        l.mounted_ms = now_ms;
        l.read_ms = now_ms;
    }

    pub fn widget(&self, slot: usize) -> &Widget {
        &self.lists[slot].widget
    }

    /// Whether the slot's list is to be made by the next [`Write::Create`] of [`LiveSet::want`].
    pub fn create_pending(&self, slot: usize) -> bool {
        self.lists[slot].create
    }

    pub fn cap(&self, slot: usize) -> usize {
        self.lists[slot].cap
    }

    /// Whether the day's writes are spent.
    pub fn capped(&self, now_ms: u64) -> bool {
        self.day.iter().filter(|t| now_ms < **t + DAY_MS).count() >= DAY_WRITES
    }

    /// The members the page serves, from the items with a row subscription (`Quote`; `Trade` for an index), as of a
    /// reload at `reloaded_ms`.
    pub fn observe(
        &mut self,
        subs: &BTreeSet<Item>,
        reloaded_ms: Option<u64>,
        visible: bool,
        now_ms: u64,
    ) -> BTreeSet<Item> {
        let reloaded = reloaded_ms > self.reloaded_ms;
        self.reloaded_ms = self.reloaded_ms.max(reloaded_ms);
        let reload = self.reloaded_ms.unwrap_or(0);
        let aged = |since: u64| now_ms >= since.max(reload) + UNRENDERED_MS;
        let mut serving = BTreeSet::new();
        for (slot, l) in self.lists.iter_mut().enumerate() {
            if l.id.is_none() || l.widget != Widget::Showing {
                continue;
            }
            l.recheck |= reloaded;
            let served: BTreeSet<Item> = (l.members.keys().chain(&l.mine))
                .filter(|i| subs.contains(*i))
                .cloned()
                .collect();
            if served.is_empty() {
                if visible && aged(l.mounted_ms) && l.members.values().any(|s| aged(*s)) {
                    l.widget = Widget::Drift(format!("{} shows none of its rows", name(slot)));
                    continue;
                }
            } else {
                if l.recheck && served.len() == l.members.len() + l.mine.len() {
                    l.cap = l.rows;
                    l.recheck = false;
                }
                let unrendered: Vec<Item> = (l.members.iter())
                    .filter(|(m, s)| !served.contains(*m) && !l.stale.contains(*m) && aged(**s))
                    .map(|(m, _)| m.clone())
                    .collect();
                if !unrendered.is_empty() {
                    l.stale.extend(unrendered);
                    l.cap = served.len();
                    // A fall seen since the reload or read-back: that one restored nothing.
                    l.recheck = false;
                }
            }
            if served.len() < l.served && !l.removed && aged(0) {
                l.read_now = true;
            }
            l.served = served.len();
            l.removed = false;
            serving.extend(served);
        }
        serving
    }

    /// The tick's write, if any, for the symbols with a trades hold and those with a quote hold.
    pub fn want(&mut self, trades: &BTreeSet<Item>, quotes: &BTreeSet<Item>, now_ms: u64) -> Tick {
        for item in trades.iter().chain(quotes) {
            let w = (self.lru.entry(item.clone())).or_insert(Wanted {
                asked: now_ms,
                last: now_ms,
            });
            w.last = now_ms;
        }
        let lists = &self.lists;
        self.lru
            .retain(|i, w| w.last == now_ms || lists.iter().any(|l| l.members.contains_key(i)));

        let mut adds: [Vec<Item>; 2] = Default::default();
        let mut removes: [Vec<Item>; 2] = Default::default();
        let mut free = [0; 2];
        for i in 0..2 {
            if !self.usable(i) {
                continue;
            }
            let l = &self.lists[i];
            removes[i] = (l.stale.iter())
                .filter(|m| !l.denied_remove.contains(*m))
                .cloned()
                .collect();
            let used = l.members.len() + l.mine.len() - l.stale.len();
            free[i] = l.cap.saturating_sub(used);
            for _ in l.cap..used {
                let Some(v) = self.victim(i, trades, quotes, &removes, true, now_ms) else {
                    break;
                };
                removes[i].push(v);
            }
        }

        let mut lapse = BTreeSet::new();
        for t in self.by_recency(trades) {
            if self.listed(t, &removes) {
                self.refused.remove(t);
                continue;
            }
            if self.refused.get(t) == Some(&Cause::Unrendered) {
                continue;
            }
            if let Some(i) = (0..2).find(|&i| free[i] > 0 && self.fits(i, t, &removes)) {
                adds[i].push(t.clone());
                free[i] -= 1;
            } else if let Some((i, v)) = self.evict(t, trades, quotes, &removes, true, now_ms) {
                removes[i].push(v);
                adds[i].push(t.clone());
            } else {
                if !self.refused.contains_key(t) {
                    lapse.insert(t.clone());
                }
                let cause = if self.lists.iter().any(|l| l.stale.contains(t)) {
                    Cause::Unrendered
                } else if self.lists.iter().any(|l| l.denied_add.contains(t)) {
                    Cause::Refused
                } else {
                    Cause::NoRoom
                };
                self.refused.entry(t.clone()).or_insert(cause);
                continue;
            }
            self.refused.remove(t);
        }
        for q in self.by_recency(quotes) {
            if trades.contains(q) || self.listed(q, &removes) {
                continue;
            }
            if let Some(i) = (0..2).find(|&i| free[i] > 0 && self.fits(i, q, &removes)) {
                adds[i].push(q.clone());
                free[i] -= 1;
            } else if let Some((i, v)) = self.evict(q, trades, quotes, &removes, false, now_ms) {
                removes[i].push(v);
                adds[i].push(q.clone());
            }
        }
        let room = (0..2).any(|i| {
            self.usable(i)
                && (free[i] > 0
                    || self
                        .victim(i, trades, quotes, &removes, true, now_ms)
                        .is_some())
        });
        if room {
            self.refused.retain(|t, _| trades.contains(t));
        }

        let quiet = self.written_ms.is_some_and(|w| now_ms < w + COALESCE_MS);
        let write = if self.inflight || quiet || self.capped(now_ms) {
            None
        } else {
            (0..2)
                .find(|&slot| self.lists[slot].create)
                .map(|slot| Write::Create { slot })
                .or_else(|| self.first(&adds, |list, items| Write::Add { list, items }))
                .or_else(|| self.first(&removes, |list, items| Write::Remove { list, items }))
        };
        if write.is_some() {
            self.inflight = true;
            self.written_ms = Some(now_ms);
        }
        let read = (0..2)
            .filter(|&i| self.usable(i))
            .filter(|&i| self.lists[i].read_now || now_ms >= self.lists[i].read_ms + READ_MS)
            .collect();
        Tick {
            write,
            refused: self.refused.clone(),
            lapse,
            read,
        }
    }

    /// The outcome of `want`'s write; one not `ok` (a busy or paused lane) is retried later.
    pub fn acked(&mut self, w: &Write, ok: bool, now_ms: u64) {
        self.inflight = false;
        if !ok {
            return;
        }
        self.spent(now_ms);
        match w {
            Write::Create { slot } => self.lists[*slot].create = false,
            Write::Add { list, items } => {
                if let Some(l) = self.by_id(list) {
                    l.members.extend(items.iter().map(|i| (i.clone(), now_ms)));
                }
            }
            Write::Remove { list, items } => {
                if let Some(l) = self.by_id(list) {
                    for i in items {
                        l.members.remove(i);
                        l.stale.remove(i);
                        l.denied_remove.remove(i);
                    }
                    l.removed = true;
                }
            }
        }
    }

    /// One write sent at `now_ms`, counted toward the day cap.
    pub fn spent(&mut self, now_ms: u64) {
        while self.day.front().is_some_and(|t| now_ms >= t + DAY_MS) {
            self.day.pop_front();
        }
        self.day.push_back(now_ms);
    }

    /// The venue refused `w`: an add's items are never added to its list again, as if read back missing twice, and a
    /// remove's are never removed again.
    pub fn rejected(&mut self, w: &Write) {
        self.inflight = false;
        match w {
            Write::Add { list, items } => {
                if let Some(l) = self.by_id(list) {
                    l.lost.extend(items.iter().map(|i| (i.clone(), 2)));
                    l.denied_add.extend(items.iter().cloned());
                }
            }
            Write::Remove { list, items } => {
                if let Some(l) = self.by_id(list) {
                    l.denied_remove.extend(items.iter().cloned());
                }
            }
            Write::Create { .. } => {}
        }
    }

    /// The slot's list as read: its items, or `None` when its id is gone.
    pub fn read_back(&mut self, slot: usize, items: Option<Vec<Item>>, now_ms: u64) {
        let l = &mut self.lists[slot];
        l.read_ms = now_ms;
        l.read_now = false;
        let Some(items) = items else {
            l.id = None;
            l.members.clear();
            l.mine.clear();
            l.stale.clear();
            l.lost.clear();
            l.denied_add.clear();
            l.denied_remove.clear();
            if l.recreated_ms.is_some_and(|t| now_ms < t + DAY_MS) {
                l.widget = Widget::Drift(format!("{} was deleted twice in a day", name(slot)));
            } else {
                l.recreated_ms = Some(now_ms);
                l.create = true;
                l.widget = Widget::Missing;
            }
            return;
        };
        let items: BTreeSet<Item> = items.into_iter().collect();
        let gone: Vec<Item> = (l.members.keys())
            .filter(|m| !items.contains(*m))
            .cloned()
            .collect();
        for m in gone {
            l.members.remove(&m);
            l.stale.remove(&m);
            l.denied_remove.remove(&m);
            *l.lost.entry(m).or_default() += 1;
        }
        l.mine = (items.into_iter())
            .filter(|i| !l.members.contains_key(i))
            .collect();
        l.recheck = true;
    }

    fn usable(&self, i: usize) -> bool {
        self.lists[i].id.is_some() && self.lists[i].widget == Widget::Showing
    }

    fn by_id(&mut self, id: &str) -> Option<&mut ListState> {
        (self.lists.iter_mut()).find(|l| l.id.as_deref() == Some(id))
    }

    fn listed(&self, item: &Item, removes: &[Vec<Item>; 2]) -> bool {
        (0..2).any(|i| {
            let l = &self.lists[i];
            self.usable(i)
                && !removes[i].contains(item)
                && (l.members.contains_key(item) || l.mine.contains(item))
        })
    }

    /// Whether `item` may be added to list `i`: not leaving it, nor read back missing twice.
    fn fits(&self, i: usize, item: &Item, removes: &[Vec<Item>; 2]) -> bool {
        self.usable(i)
            && !removes[i].contains(item)
            && self.lists[i].lost.get(item).is_none_or(|n| *n < 2)
    }

    /// List `i`'s member to evict: no trades hold's, resident 60 s, least recently wanted, one no quote hold wants
    /// first, and a quote-only one if `quote_only`.
    fn victim(
        &self,
        i: usize,
        trades: &BTreeSet<Item>,
        quotes: &BTreeSet<Item>,
        removes: &[Vec<Item>; 2],
        quote_only: bool,
        now_ms: u64,
    ) -> Option<Item> {
        (self.lists[i].members.iter())
            .filter(|(m, since)| {
                now_ms >= **since + RESIDENT_MS
                    && !self.lists[i].denied_remove.contains(*m)
                    && !trades.contains(*m)
                    && (quote_only || !quotes.contains(*m))
                    && !removes[i].contains(*m)
            })
            .min_by_key(|(m, _)| (quotes.contains(*m), self.lru.get(*m).map_or(0, |w| w.last)))
            .map(|(m, _)| m.clone())
    }

    /// The eviction that makes room for `item`, across both lists.
    fn evict(
        &self,
        item: &Item,
        trades: &BTreeSet<Item>,
        quotes: &BTreeSet<Item>,
        removes: &[Vec<Item>; 2],
        quote_only: bool,
        now_ms: u64,
    ) -> Option<(usize, Item)> {
        (0..2)
            .filter(|&i| self.fits(i, item, removes))
            .filter_map(|i| {
                let v = self.victim(i, trades, quotes, removes, quote_only, now_ms)?;
                let key = (quotes.contains(&v), self.lru.get(&v).map_or(0, |w| w.last));
                Some((key, i, v))
            })
            .min()
            .map(|(_, i, v)| (i, v))
    }

    /// `set` newest ask first.
    fn by_recency<'a>(&self, set: &'a BTreeSet<Item>) -> Vec<&'a Item> {
        let mut v: Vec<&Item> = set.iter().collect();
        v.sort_by_key(|i| Reverse(self.lru.get(*i).map_or(0, |w| w.asked)));
        v
    }

    /// The first list's pending items of its first item's kind, as one write.
    fn first(
        &self,
        pending: &[Vec<Item>; 2],
        write: fn(String, Vec<Item>) -> Write,
    ) -> Option<Write> {
        let (i, head) = (0..2).find_map(|i| Some((i, pending[i].first()?)))?;
        let items = (pending[i].iter())
            .filter(|x| discriminant(*x) == discriminant(head))
            .cloned()
            .collect();
        Some(write(self.lists[i].id.clone()?, items))
    }
}

fn name(slot: usize) -> String {
    match slot {
        0 => "Taji".into(),
        n => format!("Taji {}", n + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1000;

    fn eq(s: &str) -> Item {
        Item::Equity(s.into())
    }

    fn set(names: &[&str]) -> BTreeSet<Item> {
        names.iter().map(|s| eq(s)).collect()
    }

    fn add(list: &str, names: &[&str]) -> Option<Write> {
        Some(Write::Add {
            list: list.into(),
            items: names.iter().map(|s| eq(s)).collect(),
        })
    }

    fn remove(list: &str, names: &[&str]) -> Option<Write> {
        Some(Write::Remove {
            list: list.into(),
            items: names.iter().map(|s| eq(s)).collect(),
        })
    }

    /// Lists "a" and "b", only the first `mounted` widgets showing.
    fn ready(rows: usize, mounted: usize) -> LiveSet {
        let mut s = LiveSet::new([Some("a".into()), Some("b".into())], rows);
        (0..mounted).for_each(|slot| s.mounted(slot, 0));
        s
    }

    /// One tick at `at` with its write acked.
    fn tick(s: &mut LiveSet, trades: &[&str], quotes: &[&str], at: u64) -> Tick {
        let t = s.want(&set(trades), &set(quotes), at);
        if let Some(w) = &t.write {
            s.acked(w, true, at);
        }
        t
    }

    /// A trades ask takes the last row before a quote's, which polls; one no row is left for is refused, and lapsed
    /// once.
    #[test]
    fn trades_take_room_before_quotes_and_lapse_once_where_none_is_left() {
        let mut s = ready(1, 1);
        assert_eq!(tick(&mut s, &["z"], &["a", "z"], 0).write, add("a", &["z"]));
        assert_eq!(
            tick(&mut s, &["z"], &["a", "z"], 10 * S).write,
            None,
            "a polls"
        );

        let mut s = ready(2, 1);
        let index = Item::Index("SPX".into());
        let t = s.want(&BTreeSet::from([index.clone()]), &set(&["a"]), 0);
        assert_eq!(
            t.write,
            Some(Write::Add {
                list: "a".into(),
                items: vec![index]
            }),
            "one kind a write, trades first"
        );

        let mut s = ready(1, 1);
        tick(&mut s, &["x"], &[], 0);
        let t = tick(&mut s, &["x", "y"], &[], 100 * S);
        assert_eq!((t.write, t.lapse), (None, set(&["y"])), "x keeps the row");
        assert_eq!(t.refused, BTreeMap::from([(eq("y"), Cause::NoRoom)]));
        let t = tick(&mut s, &["x", "y"], &[], 110 * S);
        assert_eq!(
            (t.write, t.lapse.len(), t.refused.len()),
            (None, 0, 1),
            "lapsed once, refused still"
        );
    }

    #[test]
    fn eviction_takes_the_least_recently_wanted_unheld_member_then_a_quote_only_one_after_60s() {
        let mut s = ready(2, 1);
        assert_eq!(
            tick(&mut s, &[], &["a", "b"], 0).write,
            add("a", &["a", "b"])
        );
        tick(&mut s, &[], &["b"], 10 * S);
        tick(&mut s, &[], &[], 20 * S);
        let t = tick(&mut s, &["t"], &[], 30 * S);
        assert_eq!(
            (t.write, t.refused),
            (None, BTreeMap::from([(eq("t"), Cause::NoRoom)])),
            "resident under 60 s"
        );
        let t = tick(&mut s, &["t"], &[], 60 * S);
        assert_eq!(t.write, add("a", &["t"]), "added before the remove");
        assert!(t.refused.is_empty(), "placed");
        assert_eq!(
            tick(&mut s, &["t"], &[], 70 * S).write,
            remove("a", &["a"]),
            "a, wanted least recently"
        );

        tick(&mut s, &["t"], &["b"], 80 * S);
        assert_eq!(
            tick(&mut s, &["t", "u"], &["b"], 90 * S).write,
            add("a", &["u"]),
            "b quote-only"
        );
        assert_eq!(
            tick(&mut s, &["t", "u"], &["b"], 100 * S).write,
            remove("a", &["b"])
        );
        let t = tick(&mut s, &["t", "u", "v"], &[], 200 * S);
        assert_eq!(t.write, None, "a trades member is never evicted");
    }

    #[test]
    fn a_member_unserved_30s_is_evicted_and_cap_falls_to_the_served_count_until_a_read_back() {
        let mut s = ready(3, 1);
        tick(&mut s, &[], &["a", "b", "c"], 0);
        assert_eq!(
            s.observe(&set(&["a", "b"]), None, true, 29 * S),
            set(&["a", "b"])
        );
        assert_eq!(tick(&mut s, &[], &["a", "b", "c"], 29 * S).write, None);
        s.observe(&set(&["a", "b"]), None, true, 30 * S);
        assert_eq!(s.cap(0), 2);
        assert_eq!(
            tick(&mut s, &[], &["a", "b", "c"], 30 * S).write,
            remove("a", &["c"])
        );
        assert_eq!(
            tick(&mut s, &[], &["a", "b", "c"], 40 * S).write,
            None,
            "c polls"
        );

        s.observe(&set(&["a", "b"]), None, true, 40 * S);
        assert_eq!(s.cap(0), 2, "served alone restores nothing");
        s.read_back(0, Some(vec![eq("a"), eq("b")]), 300 * S);
        s.observe(&set(&["a", "b"]), None, true, 305 * S);
        assert_eq!(s.cap(0), 3);
        assert_eq!(
            tick(&mut s, &[], &["a", "b", "c"], 305 * S).write,
            add("a", &["c"])
        );
    }

    #[test]
    fn a_widget_with_none_served_30s_after_mount_and_visible_drifts_and_is_never_written() {
        let mut s = ready(3, 1);
        tick(&mut s, &[], &["a"], 0);
        s.observe(&set(&[]), None, false, 30 * S);
        assert_eq!(s.widget(0), &Widget::Showing, "hidden");
        assert_eq!(s.observe(&set(&[]), None, true, 30 * S), BTreeSet::new());
        assert_eq!(
            s.widget(0),
            &Widget::Drift("Taji shows none of its rows".into())
        );
        assert_eq!(tick(&mut s, &[], &["a", "b"], 40 * S).write, None);
    }

    /// What a read back finds is the list's: the person's rows are kept and take room, and a member gone from it is
    /// added again once.
    #[test]
    fn a_read_back_keeps_the_persons_rows_and_re_adds_a_missing_member_once() {
        let mut s = ready(2, 1);
        s.read_back(0, Some(vec![eq("p")]), 0);
        assert_eq!(tick(&mut s, &[], &["a", "b"], 0).write, add("a", &["a"]));
        s.read_back(0, Some(vec![eq("p"), eq("q"), eq("a")]), 60 * S);
        assert_eq!(tick(&mut s, &[], &[], 60 * S).write, remove("a", &["a"]));
        let t = tick(&mut s, &["t"], &["p"], 120 * S);
        assert_eq!(
            (t.write, t.refused),
            (None, BTreeMap::from([(eq("t"), Cause::NoRoom)])),
            "the person's two rows fill the list"
        );

        let mut s = ready(2, 1);
        tick(&mut s, &[], &["a"], 0);
        s.read_back(0, Some(vec![]), 10 * S);
        assert_eq!(
            tick(&mut s, &[], &["a"], 10 * S).write,
            add("a", &["a"]),
            "missing"
        );
        s.read_back(0, Some(vec![]), 20 * S);
        assert_eq!(
            tick(&mut s, &[], &["a"], 20 * S).write,
            None,
            "missing again"
        );
    }

    /// Writes are paced: one a tick, of one kind, coalesced over 10 s, none while one is unacked, and 200 a day.
    #[test]
    fn writes_go_one_a_tick_of_one_kind_and_200_a_day() {
        let mut s = ready(2, 2);
        let coin = Item::Crypto {
            pair_id: "btc-usd".into(),
        };
        let trades = BTreeSet::from([coin.clone()]);
        let quotes = set(&["a", "b", "c", "d"]);
        let w = s.want(&trades, &quotes, 0).write.unwrap();
        let first = Write::Add {
            list: "a".into(),
            items: vec![coin],
        };
        assert_eq!(w, first, "one kind, trades first");
        assert_eq!(s.want(&trades, &quotes, 10 * S).write, None, "unacked");
        s.acked(&w, true, 10 * S);
        assert_eq!(s.want(&trades, &quotes, 15 * S).write, add("a", &["a"]));
        s.acked(&add("a", &["a"]).unwrap(), false, 15 * S);
        assert_eq!(s.want(&trades, &quotes, 20 * S).write, None, "coalescing");
        let w = s.want(&trades, &quotes, 25 * S).write;
        assert_eq!(w, add("a", &["a"]), "a busy lane's write retried");
        s.acked(&w.unwrap(), true, 25 * S);
        assert_eq!(
            s.want(&trades, &quotes, 35 * S).write,
            add("b", &["b", "c"])
        );

        let mut s = ready(2, 1);
        let w = remove("a", &["x"]).unwrap();
        s.acked(&w, false, 0);
        for n in 0..200 {
            s.acked(&w, true, n * S);
        }
        assert!(s.capped(DAY_MS - 1), "200 landed in the day");
        assert_eq!(tick(&mut s, &[], &["a"], DAY_MS - 1).write, None);
        assert!(!s.capped(DAY_MS), "the first aged out");
        assert_eq!(tick(&mut s, &[], &["a"], DAY_MS).write, add("a", &["a"]));
    }

    #[test]
    fn a_gone_list_is_recreated_once_a_day_and_a_second_loss_that_day_drifts() {
        let mut s = ready(2, 2);
        s.read_back(1, None, 0);
        assert_eq!(s.widget(1), &Widget::Missing);
        assert_eq!(
            tick(&mut s, &[], &[], 0).write,
            Some(Write::Create { slot: 1 })
        );
        s.created(1, "b2".into(), &BTreeSet::new(), 0);
        s.mounted(1, 10 * S);
        tick(&mut s, &[], &["a", "b", "c"], 10 * S);
        assert_eq!(
            tick(&mut s, &[], &["a", "b", "c"], 20 * S).write,
            add("b2", &["c"])
        );
        s.read_back(1, None, DAY_MS - 1);
        assert_eq!(
            s.widget(1),
            &Widget::Drift("Taji 2 was deleted twice in a day".into())
        );
        assert_eq!(tick(&mut s, &[], &[], DAY_MS).write, None);
        s.read_back(1, None, DAY_MS);
        assert_eq!(
            tick(&mut s, &[], &[], DAY_MS + 10 * S).write,
            Some(Write::Create { slot: 1 }),
            "a day on"
        );
    }

    /// An add the venue refuses is not sent to that list again, its trades hold lapsed, and is offered to the list made
    /// in its place; a remove it refuses is not sent again.
    #[test]
    fn a_write_the_venue_refuses_is_not_sent_again_on_that_list() {
        let mut s = ready(3, 1);
        let x = Item::Index("X".into());
        let trades = BTreeSet::from([x.clone()]);
        let w = s.want(&trades, &set(&["q"]), 0).write.unwrap();
        assert_eq!(
            w,
            Write::Add {
                list: "a".into(),
                items: vec![x.clone()]
            }
        );
        s.rejected(&w);
        let t = s.want(&trades, &set(&["q"]), 10 * S);
        assert_eq!(t.write, add("a", &["q"]), "the list's other adds go on");
        assert_eq!(t.refused, BTreeMap::from([(x.clone(), Cause::Refused)]));
        assert_eq!(t.lapse, BTreeSet::from([x.clone()]));

        s.acked(&t.write.unwrap(), true, 10 * S);
        s.read_back(0, None, 20 * S);
        tick(&mut s, &[], &[], 20 * S);
        s.created(0, "a2".into(), &BTreeSet::new(), 0);
        s.mounted(0, 20 * S);
        let w = s.want(&trades, &BTreeSet::new(), 30 * S).write;
        assert_eq!(
            w,
            Some(Write::Add {
                list: "a2".into(),
                items: vec![x]
            }),
            "a recreated list is offered it again"
        );

        let mut s = unrendered_y();
        let w = s.want(&set(&["x"]), &BTreeSet::new(), 40 * S).write;
        assert_eq!(w, remove("a", &["y"]));
        s.rejected(&w.unwrap());
        for at in [60, 80, 100] {
            let t = s.want(&set(&["x"]), &BTreeSet::new(), at * S);
            assert_eq!(t.write, None, "the remove not sent again at {at} s");
        }
    }

    /// Two trades on two rows, then a sort leaves one unrendered.
    fn unrendered_y() -> LiveSet {
        let mut s = ready(2, 1);
        tick(&mut s, &["x", "y"], &[], 0);
        s.observe(&set(&["x"]), None, true, 30 * S);
        s
    }

    #[test]
    fn a_trades_hold_unrendered_30s_is_refused_and_lapsed_once_whatever_asks_until_room_returns() {
        let mut s = unrendered_y();
        let t = tick(&mut s, &["x", "y"], &[], 30 * S);
        assert_eq!(t.write, remove("a", &["y"]));
        assert_eq!(t.refused, BTreeMap::from([(eq("y"), Cause::Unrendered)]));
        assert_eq!(t.lapse, set(&["y"]));
        let t = tick(&mut s, &["x"], &[], 40 * S);
        assert_eq!(
            (t.refused.len(), t.lapse.len()),
            (1, 0),
            "held after the lapse"
        );
        for at in [50, 60, 70] {
            let t = tick(&mut s, &["x", "y"], &[], at * S);
            assert_eq!(
                (t.write, t.lapse),
                (None, BTreeSet::new()),
                "asked again at {at} s"
            );
            assert_eq!(t.refused, BTreeMap::from([(eq("y"), Cause::Unrendered)]));
        }

        s.read_back(0, Some(vec![eq("x")]), 80 * S);
        s.observe(&set(&["x"]), None, true, 85 * S);
        let t = tick(&mut s, &["x"], &[], 85 * S);
        assert!(t.refused.is_empty(), "room returned");
        assert_eq!(
            tick(&mut s, &["x", "y"], &[], 95 * S).write,
            add("a", &["y"])
        );

        let mut s = unrendered_y();
        tick(&mut s, &["x", "y"], &[], 30 * S);
        s.mounted(1, 40 * S);
        let t = tick(&mut s, &["x", "y"], &[], 50 * S);
        assert_eq!(
            (t.write, t.refused),
            (None, BTreeMap::from([(eq("y"), Cause::Unrendered)])),
            "the other list's room is not offered while it is asked"
        );
    }

    /// The 30 s a member may go unrendered count from the page's last load, and one unrendered since that load keeps
    /// the cap lowered once it is removed.
    #[test]
    fn a_members_30s_unrendered_count_from_the_last_reload() {
        let mut s = ready(2, 1);
        tick(&mut s, &["x", "y"], &[], 0);
        assert_eq!(
            s.observe(&set(&[]), Some(20 * S), true, 25 * S),
            BTreeSet::new()
        );
        assert_eq!(s.widget(0), &Widget::Showing);
        s.observe(&set(&["x"]), Some(20 * S), true, 49 * S);
        assert!(tick(&mut s, &["x", "y"], &[], 49 * S).lapse.is_empty());
        s.observe(&set(&["x"]), Some(20 * S), true, 50 * S);
        assert_eq!(
            tick(&mut s, &["x", "y"], &[], 50 * S).lapse,
            set(&["y"]),
            "30 s after the reload"
        );

        let mut s = ready(2, 1);
        tick(&mut s, &["x", "y"], &[], 0);
        s.observe(&set(&["x"]), Some(0), true, 30 * S);
        assert_eq!(
            tick(&mut s, &["x", "y"], &[], 30 * S).write,
            remove("a", &["y"])
        );
        s.observe(&set(&["x"]), Some(0), true, 40 * S);
        assert_eq!(s.cap(0), 1, "the reload before it restores nothing");
        let t = tick(&mut s, &["x"], &[], 40 * S);
        assert_eq!(t.refused, BTreeMap::from([(eq("y"), Cause::Unrendered)]));
    }

    #[test]
    fn a_list_is_due_a_read_back_each_5_minutes_and_after_an_unexplained_drop() {
        let mut s = ready(2, 1);
        tick(&mut s, &[], &["a", "b"], 0);
        s.observe(&set(&["a", "b"]), None, true, 30 * S);
        assert!(tick(&mut s, &[], &["a", "b"], 30 * S).read.is_empty());
        s.observe(&set(&["a"]), None, true, 35 * S);
        assert_eq!(tick(&mut s, &[], &["a", "b"], 35 * S).read, vec![0]);
        s.read_back(0, Some(vec![eq("a"), eq("b")]), 40 * S);
        assert!(tick(&mut s, &[], &["a", "b"], 40 * S).read.is_empty());
        assert_eq!(tick(&mut s, &[], &["a", "b"], 340 * S).read, vec![0]);
    }
}
