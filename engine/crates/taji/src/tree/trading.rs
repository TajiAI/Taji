//! `trading/<account>/…`, a root node of the wire. The trading models are
//! app-wide, so their subtrees hang off the root rather than off one Desk: one
//! subtree per bound account, keyed by its handle — the [`TradingModel`]'s own
//! nodes plus `ticket`, the face the App composes from that row's draft and the
//! gate's last verdict on it; or a loaded snapshot's pinned `trading.json`
//! read as data. Through a carry reboot's flight a row the flight keeps
//! bound answers off its model, read and never written, until the old root
//! quiesces (its journal closed, its read model refolded over every event it
//! took); then off its book as that model rendered it then, its order history
//! and `trading/exits` beside it, read as a recording is. No row is
//! the default: a client names the handle. `trading/exits` is the one node
//! across accounts here: what Taji holds itself, and in its `notices` what
//! boot could not resume. The book across accounts, `trading/book`, is the
//! wire's, composed over these reads (`crate::wire::book`).

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Map, Value};
use taji_brokerage::Subject;
use taji_trading::{Claim, Known, TradingModel};

/// The trading subtree the root carries: one model per bound account with its
/// ticket beside it, or a recording with no model behind it.
#[derive(Clone)]
pub struct TradingNode {
    /// Every bound account's model, in link order.
    models: Vec<TradingModel>,
    /// A loaded snapshot's `trading.json` — the subtree as it was pinned, one
    /// row per handle. `read` walks it by path; `describe` takes the model's
    /// prose over it.
    pinned: Option<Value>,
    /// `trading/<account>/ticket` per handle; a handle with nothing staged is
    /// absent and reads `{"staged": false}`. The verdict is the App's, not the model's.
    tickets: BTreeMap<String, Value>,
    /// Each row a flight keeps bound, its subtree as its model last rendered
    /// it (`TradingModel::snapshot_with_history`): read where no model
    /// answers, as `pinned`.
    preserved: Arc<BTreeMap<String, Value>>,
    /// Each row a flight keeps bound while its old root still runs: read
    /// where no seated model answers, never written ([`Self::model_of`]
    /// leaves it, so a verb on it is `settling`).
    settling: Vec<TradingModel>,
    /// `trading/exits` as the kept rows' root last rendered it, read while no
    /// model answers it.
    exits: Option<Value>,
}

/// `orders`' query words: `working=1`, and `limit` on the whole list alone;
/// `Err` is the 400's words.
pub fn orders_query(query: &str) -> Result<(bool, usize), &'static str> {
    let working = match super::word(query, "working") {
        None => false,
        Some("1") => true,
        Some(_) => return Err("working is 1"),
    };
    if working && super::word(query, "limit").is_some() {
        return Err("limit reads the whole list, not working=1");
    }
    Ok((working, limit_of(query)?))
}

/// A list's `limit`: 1..=10,000, default 500.
pub(crate) fn limit_of(query: &str) -> Result<usize, &'static str> {
    match super::word(query, "limit").map(str::parse) {
        None => Ok(500),
        Some(Ok(limit @ 1..=10_000)) => Ok(limit),
        Some(_) => Err("limit is 1..10000"),
    }
}

/// The 400's words for a bad query on a trading node that takes one: `orders`,
/// `trades` (`limit`), and `analytics`, which takes no `limit`; the book's
/// (`crate::wire::book::query_error`).
pub fn query_error(node: &str, query: &str) -> Option<&'static str> {
    if crate::wire::book::is_book(node) {
        crate::wire::book::query_error(node, query)
    } else if node.ends_with("/orders") {
        orders_query(query).err()
    } else if node.ends_with("/trades") {
        limit_of(query).err()
    } else if node.ends_with("/analytics") {
        super::word(query, "limit").map(|_| "analytics reads every trade, no limit")
    } else {
        None
    }
}

impl TradingNode {
    #[must_use]
    pub fn live(models: Vec<TradingModel>, tickets: BTreeMap<String, Value>) -> Self {
        Self {
            models,
            pinned: None,
            tickets,
            preserved: Arc::default(),
            settling: Vec::new(),
            exits: None,
        }
    }

    /// Beside the models, the rows a flight keeps bound off their rendered
    /// books; a handle a model answers reads the model.
    #[must_use]
    pub fn with_preserved(mut self, preserved: Arc<BTreeMap<String, Value>>) -> Self {
        self.preserved = preserved;
        self
    }

    /// Beside the models, the rows a flight keeps bound whose old root has
    /// not quiesced yet, read off their own models; and the exits the kept
    /// rows' root last rendered.
    #[must_use]
    pub fn with_settling(mut self, models: Vec<TradingModel>, exits: Option<Value>) -> Self {
        self.settling = models;
        self.exits = exits;
        self
    }

    /// The seated models, then the settling ones: every model a read answers off.
    fn readers(&self) -> impl Iterator<Item = &TradingModel> {
        self.models.iter().chain(&self.settling)
    }

    /// A snapshot boot's `trading.json`: there is no model to read from, and
    /// the recording is what those nodes answered when it was made.
    #[must_use]
    pub fn pinned(trading: Value) -> Self {
        Self {
            models: Vec::new(),
            pinned: Some(trading),
            tickets: BTreeMap::new(),
            preserved: Arc::default(),
            settling: Vec::new(),
            exits: None,
        }
    }

    /// Every handle this node answers for: the bound rows, or what a recording
    /// pinned.
    #[must_use]
    pub fn handles(&self) -> Vec<String> {
        match &self.pinned {
            Some(pinned) => pinned
                .as_object()
                .map(|rows| rows.keys().cloned().collect())
                .unwrap_or_default(),
            None => {
                let mut handles: Vec<String> = self
                    .readers()
                    .map(|model| model.account().to_string())
                    .collect();
                for handle in self.preserved.keys() {
                    if !handles.contains(handle) {
                        handles.push(handle.clone());
                    }
                }
                handles
            }
        }
    }

    /// The model a `trading/<account>/…` path names, with the tail under it.
    /// `None` for a path no bound account answers.
    #[must_use]
    pub fn model_of<'a>(&'a self, node: &'a str) -> Option<(&'a TradingModel, &'a str)> {
        self.models.iter().find_map(|model| {
            let tail = node.strip_prefix(&format!("trading/{}/", model.account()))?;
            Some((model, tail))
        })
    }

    /// Any seated model, for an act on the root they share; `None` with none seated.
    #[must_use]
    pub fn seated(&self) -> Option<&TradingModel> {
        self.models.first()
    }

    /// The accounts holding a position in `symbol`, or a working order on it —
    /// rule 2's "the row that owns it" (`taji_trading::route`).
    #[must_use]
    pub fn holders(&self, symbol: &str) -> Vec<String> {
        self.models
            .iter()
            .filter(|model| {
                let view = model.symbol(symbol);
                !view.position_qty.is_zero() || !view.orders.is_empty()
            })
            .map(|model| model.account().to_string())
            .collect()
    }

    /// `TradingModel::instrument` off the first model, `None` with none.
    pub async fn instrument(
        &self,
        provider: taji_brokerage::ProviderId,
        class: taji_brokerage::InstrumentClass,
        symbol: &str,
    ) -> Option<Value> {
        self.models
            .first()?
            .instrument(provider, class, symbol)
            .await
    }

    /// `TradingModel::claim` off the first model, which shares its root with
    /// every seated one; `Ok(None)` with none seated, where nothing is placed.
    /// An order placed as `id` already is judged by the account it is on
    /// (`TradingModel::known`), which kept what it was `asked` in.
    ///
    /// # Errors
    /// [`Known`], why nothing is placed under `id`.
    pub async fn claim(
        &self,
        id: uuid::Uuid,
        by: &taji_trading::Actor,
        account: Option<&str>,
        legs: Option<
            &[(
                &taji_brokerage::intent::Instrument,
                taji_brokerage::intent::Side,
            )],
        >,
        asked: uuid::Uuid,
    ) -> Result<Option<Claim>, Known> {
        let Some(model) = self.models.first() else {
            return Ok(None);
        };
        let said = match model.claim(id, by, account, legs).await {
            Ok(claim) => return Ok(Some(claim)),
            Err(said) => said,
        };
        if let Known::Placed { account: on } = &said
            && let Some(on) = self.models.iter().find(|model| model.account() == on)
            && let Some(judged) = on.known(id, by, account, legs, Some(asked)).await
        {
            return Err(judged);
        }
        Err(said)
    }

    /// The whole subtree: every bound row's model with its ticket beside it,
    /// keyed by handle, else what a recording pinned.
    #[must_use]
    pub fn value(&self) -> Value {
        if let Some(pinned) = &self.pinned {
            return pinned.clone();
        }
        let mut rows: Map<String, Value> = self
            .readers()
            .map(|model| {
                let mut row = model.snapshot();
                row["ticket"] = self.ticket(model.account());
                (model.account().to_string(), row)
            })
            .collect();
        for (handle, book) in self.preserved.iter() {
            if !rows.contains_key(handle) {
                let mut row = without_history(book);
                row["ticket"] = self.ticket(handle);
                rows.insert(handle.clone(), row);
            }
        }
        Value::Object(rows)
    }

    fn ticket(&self, account: &str) -> Value {
        self.tickets
            .get(account)
            .cloned()
            .unwrap_or_else(|| crate::wire::to_wire(crate::trading::ticket::Ticket::unstaged()))
    }

    /// The body at a `trading/<account>/…` path, or `None` for no node.
    /// `fills`, `orders`, `trades` and `analytics` take a time bound; every
    /// other node answers a query as no node, as it did before.
    #[must_use]
    pub fn read(&self, tail: &str) -> Option<Value> {
        let (node, query) = tail.split_once('?').unwrap_or((tail, ""));
        if node.ends_with("/orders") {
            return self.orders(node, query);
        }
        if node.ends_with("/trades") {
            let limit = limit_of(query).ok()?;
            let mut rows: Vec<taji_brokerage::trips::RoundTrip> =
                serde_json::from_value(super::in_range(&self.node(node)?, query, "last_at")?)
                    .ok()?;
            let rows_total = rows.len();
            rows.truncate(limit);
            return serde_json::to_value(taji_trading::RoundTrips { rows, rows_total }).ok();
        }
        if let Some(account) = node.strip_suffix("/analytics") {
            if query_error(node, query).is_some() {
                return None;
            }
            let rows = super::in_range(
                &self.node(&format!("{account}/trades"))?,
                query,
                "closed_at",
            )?;
            let trades: Vec<taji_brokerage::trips::RoundTrip> =
                serde_json::from_value(rows).ok()?;
            return serde_json::to_value(taji_brokerage::trips::analytics(&trades)).ok();
        }
        if node.ends_with("/fills") && tail.contains('?') {
            return super::in_range(&self.node(node)?, query, "at");
        }
        self.node(tail)
    }

    /// `orders`: every order of ours, terminal included (a recording holds
    /// only the working set), bounded, newest first with the undated
    /// venue-held rows ahead, cut at `limit`; `working=1` the working set as
    /// the node holds it. Either is an [`taji_trading::Orders`] of the rows as
    /// the model rendered them: a row is never parsed back, so one that no
    /// longer would (an item an older build journaled) is served all the same.
    fn orders(&self, node: &str, query: &str) -> Option<Value> {
        let (working, limit) = orders_query(query).ok()?;
        let every = if working {
            self.node(node)?
        } else {
            self.node(&format!("{node}/history"))
                .or_else(|| self.node(node))?
        };
        let Value::Array(mut rows) = super::in_range(&every, query, "at_utc")? else {
            return None;
        };
        let rows_total = rows.len();
        if !working {
            rows.sort_by_key(|row| std::cmp::Reverse(row["at_utc"].as_i64().unwrap_or(i64::MAX)));
            rows.truncate(limit);
        }
        Some(serde_json::json!({ "rows": rows, "rows_total": rows_total }))
    }

    fn node(&self, tail: &str) -> Option<Value> {
        if self.models.is_empty() && self.pinned.is_some() {
            return self.read_pinned(tail);
        }
        if let Some(account) = self.ticket_of(tail) {
            return Some(self.ticket(&account));
        }
        if tail == "trading/exits" {
            return self
                .readers()
                .next()
                .map(|model| model.exits().node())
                .or_else(|| self.exits.clone());
        }
        self.readers()
            .find_map(|model| model.read(tail))
            .or_else(|| self.read_preserved(tail))
    }

    /// One line about a `trading/<account>/…` node, from whichever subtree is
    /// seated: the model's when there is one, the recording's when there is not.
    #[must_use]
    pub fn describe(&self, tail: &str) -> Option<String> {
        if self.ticket_of(tail).is_some() {
            let ticket = self.read(tail)?;
            return Some(ticket["header"].as_str().map_or_else(
                || "no ticket".to_string(),
                |header| format!("the ticket: {header}"),
            ));
        }
        if self.models.is_empty() && self.pinned.is_some() {
            return taji_trading::describe_trading_node(
                self.pinned_tail(tail)?.1,
                &self.read_pinned(tail)?,
            );
        }
        self.readers()
            .find_map(|model| model.describe(tail))
            .or_else(|| {
                let (_, rest) = split_tail(tail)?;
                taji_trading::describe_trading_node(rest, &self.read_preserved(tail)?)
            })
    }

    /// The handle a `trading/<account>/ticket` tail names, when a row answers
    /// for it — the one trading node the App composes rather than the model.
    fn ticket_of(&self, tail: &str) -> Option<String> {
        let account = tail.strip_prefix("trading/")?.strip_suffix("/ticket")?;
        self.handles().into_iter().find(|handle| handle == account)
    }

    /// A `trading/<account>/…` tail against a recording: that handle's pinned
    /// row and what is left under it. `None` when nothing was pinned, or when
    /// the tail names a handle the recording has no row for.
    fn pinned_tail<'a>(&'a self, tail: &'a str) -> Option<(&'a Value, &'a str)> {
        let (account, rest) = split_tail(tail)?;
        let pinned = self.pinned.as_ref()?.get(account)?;
        Some((pinned, rest))
    }

    /// A `trading/<account>/…` tail against a recording, read as data: the
    /// same paths [`TradingModel::read`] answers, and no model to answer them.
    fn read_pinned(&self, tail: &str) -> Option<Value> {
        let (pinned, rest) = self.pinned_tail(tail)?;
        walk(pinned, rest)
    }

    /// A `trading/<account>/…` tail against a row a flight keeps bound, read
    /// as a recording is.
    fn read_preserved(&self, tail: &str) -> Option<Value> {
        let (account, rest) = split_tail(tail)?;
        let book = self.preserved.get(account)?;
        if rest == "ticket" {
            return Some(self.ticket(account));
        }
        walk(book, rest)
    }
}

/// `trading/<account>/<rest>`'s account and rest.
fn split_tail(tail: &str) -> Option<(&str, &str)> {
    let rest = tail.strip_prefix("trading/")?;
    Some(rest.split_once('/').unwrap_or((rest, "")))
}

/// A rendered row as its model's `snapshot` reads, its `history` left out.
fn without_history(book: &Value) -> Value {
    let mut row = book.clone();
    if let Some(row) = row.as_object_mut() {
        row.remove("history");
    }
    row
}

/// What a rendered row answers under `rest`: the paths [`TradingModel::read`]
/// answers, read off its body. A recording holds the working orders alone, so
/// a bounded `orders` reads those; a kept book holds every order under
/// `history` too.
fn walk(pinned: &Value, rest: &str) -> Option<Value> {
    let row = |list: &Value, key: &str, want: &str| {
        list.as_array()?
            .iter()
            .find(|row| row[key] == want)
            .cloned()
    };
    Some(match rest {
        "" => without_history(pinned),
        "orders/history" => pinned.get("history")?.clone(),
        "account" | "orders" | "draft" | "plans" | "capability" | "fills" | "trades" | "ticket" => {
            pinned.get(rest)?.clone()
        }
        _ => {
            if let Some(id) = rest.strip_prefix("orders/") {
                // An intent id names an order of ours; the venue's own id
                // names a row it holds that this app did not place. Two keys,
                // the working orders first, then the history a kept row's book
                // carries (terminal orders too, as its model answered them).
                ["orders", "history"].iter().find_map(|list| {
                    row(&pinned[*list], "intent_id", id)
                        .or_else(|| row(&pinned[*list], "order_id", id))
                })?
            } else if let Some(rest) = rest.strip_prefix("plans/") {
                let (segment, label) = match rest.split_once("/legs/") {
                    Some((segment, label)) => (segment, Some(label)),
                    None => (rest, None),
                };
                let key = taji_trading::unescape(segment)
                    .parse::<Subject>()
                    .ok()?
                    .key();
                let plan = pinned["plans"].as_array()?.iter().find(|plan| {
                    plan["symbol"]
                        .as_str()
                        .and_then(|item| item.parse::<Subject>().ok())
                        .is_some_and(|item| item.key() == key)
                })?;
                match label {
                    None => plan.clone(),
                    Some(label) => row(&plan["legs"], "label", label)?,
                }
            } else {
                let symbol = rest.strip_prefix("account/positions/")?;
                row(&pinned["account"]["positions"], "symbol", symbol)?
            }
        }
    })
}
