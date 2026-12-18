//! Taji's two Legend watchlists on Robinhood's account: [`Lists::write`] applies a live set's [`Write`] through the
//! session's background lane, which never waits ([`Lane::Busy`] leaves it unapplied for a later tick);
//! [`Lists::read`] and [`Lists::listed`] read back on the data budget. `<window dir>/lists` keeps each slot's list id
//! and the members Taji added, so after a restart Taji's rows are not counted as the person's. Index rows are written
//! by their venue id and crypto rows by their pair id, each resolved once and cached; [`Lists::serving`] names the
//! items whose rows the page subscribes.
//!
//! The answers' shapes are assumed until X1 records them: `create_watchlist` answers `data.id`; `get_watchlists`
//! answers `data.results[].id`; `get_watchlist_items` answers `data.results[]`, each row an `object_type` of
//! `instrument` or `index` (read by `symbol`) or `currency_pair` (read by `object_id`), any other type skipped.
#![cfg_attr(not(test), allow(dead_code))] // until the ready tick (T5c) drives it

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::dxlink::Kind;
use super::live_set::{Item, Write};
use super::tap::Subscribed;
use crate::mcp::calls::{
    AgentCall, CurrencyPairs, DataCall, McpError, One, WatchlistChange, WatchlistCreate,
    WatchlistItems, data_of, next_of, rows_of, text,
};
use crate::mcp::session::{Lane, McpSession};

/// Each slot's list name.
pub(crate) const NAMES: [&str; 2] = ["Taji", "Taji 2"];
/// `get_currency_pairs` pages read before the catalog is taken as whole.
const PAIR_PAGES: usize = 10;

/// What a write did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Applied {
    Created(String),
    Changed,
}

/// One slot's list as kept on disk.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Kept {
    pub(crate) id: Option<String>,
    /// The rows Taji added.
    pub(crate) members: BTreeSet<Item>,
}

pub(crate) struct Lists {
    path: PathBuf,
    slots: [Kept; 2],
    /// A pair's bare symbol (`BTCUSD`) to its id, once read.
    pairs: Option<HashMap<String, String>>,
    index_ids: HashMap<String, String>,
}

impl Lists {
    /// The slots kept in `dir`; none when the file is absent or unreadable.
    pub(crate) fn load(dir: &Path) -> Self {
        let path = dir.join("lists");
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let mut lines = text.lines();
        let slots = [(); 2].map(|()| lines.next().map(parse).unwrap_or_default());
        Lists {
            path,
            slots,
            pairs: None,
            index_ids: HashMap::new(),
        }
    }

    pub(crate) fn kept(&self) -> &[Kept; 2] {
        &self.slots
    }

    /// Applies `w` through the background lane and keeps what it changed.
    ///
    /// # Errors
    ///
    /// [`Lane`]: `Busy` and `Paused` sent nothing; an index id that cannot be resolved is `Mcp`.
    pub(crate) async fn write(&mut self, s: &McpSession, w: &Write) -> Result<Applied, Lane> {
        let call = match w {
            Write::Create { slot } => {
                AgentCall::WatchlistCreate(WatchlistCreate::new(NAMES[*slot]).map_err(vendor)?)
            }
            Write::Add { list, items } => {
                AgentCall::WatchlistAdd(self.change(s, list, items).await?)
            }
            Write::Remove { list, items } => {
                AgentCall::WatchlistRemove(self.change(s, list, items).await?)
            }
        };
        let value = s.background(call).await?;
        let applied = match w {
            Write::Create { slot } => {
                let id = text(
                    "create_watchlist",
                    &data_of("create_watchlist", &value).map_err(Lane::Mcp)?,
                    "id",
                )
                .map_err(Lane::Mcp)?;
                self.slots[*slot] = Kept {
                    id: Some(id.clone()),
                    members: BTreeSet::new(),
                };
                Applied::Created(id)
            }
            Write::Add { list, items } => {
                if let Some(k) = self.by_id(list) {
                    k.members.extend(items.iter().cloned());
                }
                Applied::Changed
            }
            Write::Remove { list, items } => {
                if let Some(k) = self.by_id(list) {
                    for i in items {
                        k.members.remove(i);
                    }
                }
                Applied::Changed
            }
        };
        self.save();
        Ok(applied)
    }

    /// The slot's list as Robinhood holds it; a kept member it lacks is no longer Taji's.
    ///
    /// # Errors
    ///
    /// The slot holds no list, the venue's refusal, or [`McpError::Shape`].
    pub(crate) async fn read(
        &mut self,
        s: &McpSession,
        slot: usize,
    ) -> Result<Vec<Item>, McpError> {
        let Some(id) = self.slots[slot].id.clone() else {
            return Err(McpError::Vendor(format!("{} has no list", NAMES[slot])));
        };
        let items = decode_items(&s.read(DataCall::WatchlistItems(One::list(&id))).await?)?;
        let members = &mut self.slots[slot].members;
        let before = members.len();
        members.retain(|m| items.contains(m));
        if members.len() != before {
            self.save();
        }
        Ok(items)
    }

    /// Every list id on the account.
    ///
    /// # Errors
    ///
    /// The venue's refusal, or [`McpError::Shape`].
    pub(crate) async fn listed(s: &McpSession) -> Result<Vec<String>, McpError> {
        const TOOL: &str = "get_watchlists";
        let data = data_of(TOOL, &s.read(DataCall::Watchlists).await?)?;
        (rows_of(TOOL, &data, "results")?.iter())
            .map(|row| text(TOOL, row, "id"))
            .collect()
    }

    /// The slot's list is gone from the account.
    pub(crate) fn gone(&mut self, slot: usize) {
        self.slots[slot] = Kept::default();
        self.save();
    }

    /// A crypto pair's id by its symbol in any spelling (`BTC-USD`, `BTC/USD:CXBITS`), the catalog read once.
    ///
    /// # Errors
    ///
    /// The venue's refusal, or [`McpError::Shape`].
    pub(crate) async fn pair_id(
        &mut self,
        s: &McpSession,
        symbol: &str,
    ) -> Result<Option<String>, McpError> {
        if self.pairs.is_none() {
            self.pairs = Some(pairs(s).await?);
        }
        Ok(self.pair(symbol).cloned())
    }

    /// The items whose row the page subscribes: a `Quote` names an equity or, once the pairs are read, a pair; a
    /// `Trade` with no `Quote` an index.
    pub(crate) fn serving(&self, subs: &Subscribed) -> BTreeSet<Item> {
        let quoted = |symbol: &String| subs.since.contains_key(&(Kind::Quote, symbol.clone()));
        (subs.since.keys())
            .filter_map(|(kind, symbol)| match kind {
                Kind::Quote => Some(self.pair(symbol).map_or_else(
                    || Item::Equity(symbol.clone()),
                    |id| Item::Crypto {
                        pair_id: id.clone(),
                    },
                )),
                Kind::Trade if !quoted(symbol) => Some(Item::Index(symbol.clone())),
                _ => None,
            })
            .collect()
    }

    fn pair(&self, symbol: &str) -> Option<&String> {
        self.pairs.as_ref()?.get(&bare(symbol))
    }

    fn by_id(&mut self, id: &str) -> Option<&mut Kept> {
        (self.slots.iter_mut()).find(|k| k.id.as_deref() == Some(id))
    }

    /// The tool's change for `items`, all of one kind (E17).
    async fn change(
        &mut self,
        s: &McpSession,
        list: &str,
        items: &[Item],
    ) -> Result<WatchlistChange, Lane> {
        let mut values = Vec::new();
        for item in items {
            values.push(match (item, &items[0]) {
                (Item::Equity(symbol), Item::Equity(_)) => symbol.clone(),
                (Item::Crypto { pair_id }, Item::Crypto { .. }) => pair_id.clone(),
                (Item::Index(symbol), Item::Index(_)) => {
                    self.index_id(s, symbol).await.map_err(Lane::Mcp)?
                }
                _ => return Err(vendor("a watchlist change names one kind of item".into())),
            });
        }
        let items = match items.first() {
            Some(Item::Equity(_)) => WatchlistItems::Symbols(values),
            Some(Item::Crypto { .. }) => WatchlistItems::CurrencyPairIds(values),
            _ => WatchlistItems::IndexIds(values),
        };
        WatchlistChange::new(list, items).map_err(vendor)
    }

    async fn index_id(&mut self, s: &McpSession, symbol: &str) -> Result<String, McpError> {
        if let Some(id) = self.index_ids.get(symbol) {
            return Ok(id.clone());
        }
        let id = crate::mcp::market::index_id(s, symbol).await?;
        self.index_ids.insert(symbol.to_string(), id.clone());
        Ok(id)
    }

    fn save(&self) {
        let text: String = (self.slots.iter())
            .map(|k| format!("{}\n", line(k)))
            .collect();
        let written = (self.path.parent())
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&self.path, text));
        if let Err(e) = written {
            log::warn!(
                "robinhood window: keeping the lists at {}: {e}",
                self.path.display()
            );
        }
    }
}

fn vendor(e: String) -> Lane {
    Lane::Mcp(McpError::Vendor(e))
}

/// A slot as one line: its id (`-` for none), then each member, tab-separated.
fn line(k: &Kept) -> String {
    let id = k.id.as_deref().unwrap_or("-");
    let members = k.members.iter().map(|m| match m {
        Item::Equity(s) => format!("E:{s}"),
        Item::Index(s) => format!("I:{s}"),
        Item::Crypto { pair_id } => format!("C:{pair_id}"),
    });
    std::iter::once(id.to_string())
        .chain(members)
        .collect::<Vec<_>>()
        .join("\t")
}

fn parse(line: &str) -> Kept {
    let mut words = line.split('\t');
    let id = words
        .next()
        .filter(|id| !id.is_empty() && *id != "-")
        .map(str::to_string);
    let members = words
        .filter_map(|w| match w.split_once(':')? {
            ("E", s) => Some(Item::Equity(s.to_string())),
            ("I", s) => Some(Item::Index(s.to_string())),
            ("C", id) => Some(Item::Crypto {
                pair_id: id.to_string(),
            }),
            _ => None,
        })
        .collect();
    Kept { id, members }
}

/// A pair's symbol without its venue suffix or separators, upper-cased: `BTC/USD:CXBITS` and `BTC-USD` are `BTCUSD`.
fn bare(symbol: &str) -> String {
    let symbol = symbol.split_once(':').map_or(symbol, |(pair, _)| pair);
    symbol.replace(['-', '/'], "").to_uppercase()
}

/// The pair catalog, `get_currency_pairs` at 700 a page.
async fn pairs(s: &McpSession) -> Result<HashMap<String, String>, McpError> {
    const TOOL: &str = "get_currency_pairs";
    let mut out = HashMap::new();
    let mut cursor = None;
    for _ in 0..PAIR_PAGES {
        let frame = s
            .read(DataCall::CurrencyPairs(CurrencyPairs {
                cursor: cursor.take(),
                limit: Some(700),
            }))
            .await?;
        let data = data_of(TOOL, &frame)?;
        for row in rows_of(TOOL, &data, "results")? {
            out.insert(bare(&text(TOOL, &row, "symbol")?), text(TOOL, &row, "id")?);
        }
        cursor = next_of(&data);
        if cursor.is_none() {
            break;
        }
    }
    Ok(out)
}

/// `get_watchlist_items`' rows as items.
fn decode_items(frame: &Value) -> Result<Vec<Item>, McpError> {
    const TOOL: &str = "get_watchlist_items";
    let data = data_of(TOOL, frame)?;
    let mut items = Vec::new();
    for row in rows_of(TOOL, &data, "results")? {
        items.push(match row["object_type"].as_str() {
            Some("instrument") => Item::Equity(text(TOOL, &row, "symbol")?),
            Some("index") => Item::Index(text(TOOL, &row, "symbol")?),
            Some("currency_pair") => Item::Crypto {
                pair_id: text(TOOL, &row, "object_id")?,
            },
            _ => continue,
        });
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;
    use wiremock::matchers::{body_partial_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::mcp::session::tests::session_primed;

    fn eq(s: &str) -> Item {
        Item::Equity(s.into())
    }

    fn coin(id: &str) -> Item {
        Item::Crypto { pair_id: id.into() }
    }

    /// `tool` answers `data`, at most `times` times.
    async fn answer(server: &MockServer, tool: &str, data: Value, times: u64) {
        Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(
                json!({"method": "tools/call", "params": {"name": tool}}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"jsonrpc": "2.0", "id": 1, "result": {"structuredContent": {"data": data}}}),
            ))
            .up_to_n_times(times)
            .expect(1..=times)
            .mount(server)
            .await;
    }

    /// Each `tools/call` sent: its tool and arguments.
    async fn calls(server: &MockServer) -> Vec<(String, Value)> {
        (server.received_requests().await.expect("recorded").iter())
            .filter_map(|r| serde_json::from_slice::<Value>(&r.body).ok())
            .filter(|b| b["method"] == "tools/call")
            .map(|b| {
                (
                    b["params"]["name"].as_str().unwrap_or_default().to_string(),
                    b["params"]["arguments"].clone(),
                )
            })
            .collect()
    }

    fn session(server: &MockServer) -> McpSession {
        session_primed(server.uri(), Duration::from_secs(5))
    }

    #[tokio::test]
    async fn a_write_through_the_lane_is_applied_and_kept() {
        let server = MockServer::start().await;
        answer(
            &server,
            "create_watchlist",
            json!({"id": "list-1", "display_name": "Taji"}),
            1,
        )
        .await;
        answer(&server, "add_to_watchlist", json!({}), 1).await;
        let dir = tempfile::tempdir().unwrap();
        let mut lists = Lists::load(dir.path());
        let s = session(&server);

        let created = lists.write(&s, &Write::Create { slot: 0 }).await;
        assert_eq!(created, Ok(Applied::Created("list-1".into())));
        let add = Write::Add {
            list: "list-1".into(),
            items: vec![eq("AAPL"), eq("MSFT")],
        };
        assert_eq!(lists.write(&s, &add).await, Ok(Applied::Changed));

        assert_eq!(
            calls(&server).await,
            [
                (
                    "create_watchlist".to_string(),
                    json!({"display_name": "Taji"})
                ),
                (
                    "add_to_watchlist".to_string(),
                    json!({"list_id": "list-1", "symbols": ["AAPL", "MSFT"]})
                ),
            ]
        );
        assert_eq!(
            lists.kept()[0],
            Kept {
                id: Some("list-1".into()),
                members: BTreeSet::from([eq("AAPL"), eq("MSFT")]),
            }
        );
        assert_eq!(lists.kept()[1], Kept::default());
    }

    #[tokio::test(start_paused = true)]
    async fn a_busy_lane_leaves_the_write_unapplied_without_waiting() {
        // Nothing listens: a call sent would be a transport error, not `Busy`.
        let s = session_primed("http://127.0.0.1:9".into(), Duration::from_secs(5));
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lists"), "list-1\n-\n").unwrap();
        let mut lists = Lists::load(dir.path());
        let order = s.ordering();
        let started = tokio::time::Instant::now();
        let add = Write::Add {
            list: "list-1".into(),
            items: vec![eq("AAPL")],
        };
        assert_eq!(lists.write(&s, &add).await, Err(Lane::Busy));
        assert_eq!(
            started.elapsed(),
            Duration::ZERO,
            "no sleep, the paused clock unmoved"
        );
        drop(order);
        assert!(lists.kept()[0].members.is_empty());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("lists")).unwrap(),
            "list-1\n-\n"
        );
    }

    #[tokio::test]
    async fn ids_and_members_survive_a_restart() {
        let server = MockServer::start().await;
        answer(&server, "create_watchlist", json!({"id": "list-2"}), 1).await;
        answer(&server, "add_to_watchlist", json!({}), 2).await;
        answer(&server, "remove_from_watchlist", json!({}), 1).await;
        let dir = tempfile::tempdir().unwrap();
        let s = session(&server);
        let mut lists = Lists::load(dir.path());
        lists.write(&s, &Write::Create { slot: 1 }).await.unwrap();
        for w in [
            Write::Add {
                list: "list-2".into(),
                items: vec![eq("AAPL"), eq("TSLA")],
            },
            Write::Add {
                list: "list-2".into(),
                items: vec![coin("pair-btc")],
            },
            Write::Remove {
                list: "list-2".into(),
                items: vec![eq("TSLA")],
            },
        ] {
            lists.write(&s, &w).await.unwrap();
        }
        let kept = lists.kept().clone();
        assert_eq!(
            kept[1].members,
            BTreeSet::from([eq("AAPL"), coin("pair-btc")])
        );

        let mut restarted = Lists::load(dir.path());
        assert_eq!(restarted.kept(), &kept);
        restarted.gone(1);
        assert_eq!(
            Lists::load(dir.path()).kept(),
            &[Kept::default(), Kept::default()]
        );
    }

    #[tokio::test]
    async fn a_read_back_maps_to_items_and_drops_a_member_the_person_removed() {
        let server = MockServer::start().await;
        answer(
            &server,
            "get_watchlist_items",
            json!({"results": [
                {"object_type": "instrument", "object_id": "i-aapl", "symbol": "AAPL"},
                {"object_type": "index", "object_id": "x-spx", "symbol": "SPX"},
                {"object_type": "currency_pair", "object_id": "pair-btc", "symbol": "BTC-USD"},
                {"object_type": "option_strategy", "object_id": "o-1"},
            ]}),
            1,
        )
        .await;
        answer(
            &server,
            "get_watchlists",
            json!({"results": [{"id": "list-1"}, {"id": "mine"}]}),
            1,
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lists"), "list-1\tE:AAPL\tE:TSLA\n-\n").unwrap();
        let mut lists = Lists::load(dir.path());
        let s = session(&server);

        let items = lists.read(&s, 0).await.unwrap();
        assert_eq!(
            items,
            [eq("AAPL"), Item::Index("SPX".into()), coin("pair-btc")]
        );
        assert_eq!(
            lists.kept()[0].members,
            BTreeSet::from([eq("AAPL")]),
            "TSLA was removed"
        );
        assert_eq!(Lists::load(dir.path()).kept(), lists.kept());
        assert_eq!(Lists::listed(&s).await.unwrap(), ["list-1", "mine"]);
        assert_eq!(
            calls(&server).await[0],
            (
                "get_watchlist_items".to_string(),
                json!({"list_id": "list-1"})
            )
        );
    }

    #[tokio::test]
    async fn pairs_are_read_once_and_name_the_served_rows() {
        let server = MockServer::start().await;
        answer(
            &server,
            "get_currency_pairs",
            json!({"next": null, "results": [{"id": "pair-btc", "symbol": "BTC-USD"}]}),
            1,
        )
        .await;
        let mut lists = Lists::load(tempfile::tempdir().unwrap().path());
        let s = session(&server);
        assert_eq!(
            lists.pair_id(&s, "BTC/USD").await.unwrap().as_deref(),
            Some("pair-btc")
        );
        assert_eq!(lists.pair_id(&s, "DOGE-USD").await.unwrap(), None);

        let key = |kind, symbol: &str| ((kind, symbol.to_string()), 0);
        let subs = Subscribed {
            since: HashMap::from([
                key(Kind::Quote, "AAPL"),
                key(Kind::Trade, "AAPL"),
                key(Kind::TradeEth, "AAPL"),
                key(Kind::Trade, "SPX"),
                key(Kind::Quote, "BTC/USD:CXBITS"),
                key(Kind::Candle, "MSFT{=m}"),
            ]),
            last_row: HashMap::new(),
        };
        assert_eq!(
            lists.serving(&subs),
            BTreeSet::from([eq("AAPL"), Item::Index("SPX".into()), coin("pair-btc")])
        );
    }
}
