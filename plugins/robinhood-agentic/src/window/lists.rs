//! Taji's two Legend watchlists on Robinhood's account: [`Lists::write`] applies a live set's [`Write`] through the
//! session's background lane, which never waits ([`Lane::Busy`] leaves it unapplied for a later tick);
//! [`Lists::read`] and [`Lists::listed`] read back on the data budget. `<window dir>/lists` keeps each slot's list id
//! and the members Taji added, so after a restart Taji's rows are not counted as the person's. Index rows are written
//! by their venue id and crypto rows by their pair id, each resolved once and cached; [`Lists::serving`] names the
//! items whose rows the page subscribes.
//!
//! A slot with no kept list takes the account's own list of its name, its rows Taji's (Robinhood refuses a second list
//! of one name), else makes one. `get_watchlists` answers `data.watchlists[]` (`id`, `display_name`, `owner_type`);
//! `get_watchlist_items` answers `data.items[]`, each row an `object_type` of `instrument` or `index` (read by
//! `symbol`) or `currency_pair` (read by `object_id`), any other type skipped. A made list's id is read back by its
//! name: `create_watchlist` declares no answer shape.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

/// The pair catalog, a pair's bare symbol (`BTCUSD`) to its id, read once and shared with the asset insights asks.
pub(crate) type Pairs = Arc<tokio::sync::OnceCell<HashMap<String, String>>>;

/// What a write did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Applied {
    Created(String),
    Changed,
    /// A list made, its id not read back yet: the write was sent all the same.
    Unlisted,
}

/// One list on the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub(crate) id: String,
    pub(crate) name: String,
    /// The person's own, so writable; not one they follow.
    pub(crate) custom: bool,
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
    pairs: Pairs,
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
            pairs: Pairs::default(),
            index_ids: HashMap::new(),
        }
    }

    pub(crate) fn kept(&self) -> &[Kept; 2] {
        &self.slots
    }

    /// The pair catalog read through `pairs`, shared with its other readers.
    pub(crate) fn share(&mut self, pairs: Pairs) {
        self.pairs = pairs;
    }

    /// Applies `w` through the background lane and keeps what it changed.
    ///
    /// # Errors
    ///
    /// [`Lane`]: `Busy` and `Paused` sent nothing; an index id that cannot be resolved is `Mcp`.
    pub(crate) async fn write(&mut self, s: &McpSession, w: &Write) -> Result<Applied, Lane> {
        let (list, items) = match w {
            Write::Create { slot } => return self.create(s, *slot).await,
            Write::Add { list, items } | Write::Remove { list, items } => (list, items),
        };
        let change = self.change(s, list, items).await?;
        let adding = matches!(w, Write::Add { .. });
        s.background(if adding {
            AgentCall::WatchlistAdd(change)
        } else {
            AgentCall::WatchlistRemove(change)
        })
        .await?;
        if let Some(k) = self.by_id(list) {
            for i in items {
                if adding {
                    k.members.insert(i.clone());
                } else {
                    k.members.remove(i);
                }
            }
        }
        self.save();
        Ok(Applied::Changed)
    }

    /// The slot's list: the account's own list of its name, adopted with its rows, else one made and read back by
    /// its name.
    async fn create(&mut self, s: &McpSession, slot: usize) -> Result<Applied, Lane> {
        let Some((id, adopted)) = Self::own_or_make(s, NAMES[slot]).await? else {
            return Ok(Applied::Unlisted);
        };
        let members = match adopted {
            true => {
                let read = s.read(DataCall::WatchlistItems(One::list(&id))).await;
                let items = read
                    .and_then(|frame| decode_items(&frame))
                    .map_err(Lane::Mcp)?;
                items.into_iter().collect()
            }
            false => BTreeSet::new(),
        };
        self.slots[slot] = Kept {
            id: Some(id.clone()),
            members,
        };
        self.save();
        Ok(Applied::Created(id))
    }

    /// The id of the account's own list named `name`, adopted (`true`), else of one made through the lane and read
    /// back by its name.
    pub(crate) async fn own_or_made(s: &McpSession, name: &str) -> Result<(String, bool), Lane> {
        Self::own_or_make(s, name).await?.ok_or_else(|| {
            Lane::Mcp(McpError::Shape(format!(
                "{name} was made but is not listed"
            )))
        })
    }

    /// As [`Self::own_or_made`]; `None` for a list made whose id is not read back.
    async fn own_or_make(s: &McpSession, name: &str) -> Result<Option<(String, bool)>, Lane> {
        if let Some(id) = Self::own(s, name).await? {
            return Ok(Some((id, true)));
        }
        let call = AgentCall::WatchlistCreate(WatchlistCreate::new(name).map_err(vendor)?);
        data_of("create_watchlist", &s.background(call).await?).map_err(Lane::Mcp)?;
        let made = Self::own(s, name).await.unwrap_or_else(|e| {
            log::info!("robinhood: {name} was made but not read back: {e:?}");
            None
        });
        Ok(made.map(|id| (id, false)))
    }

    /// The id of the account's own list named `name`.
    async fn own(s: &McpSession, name: &str) -> Result<Option<String>, Lane> {
        let listed = Self::listed(s).await.map_err(Lane::Mcp)?;
        Ok((listed.into_iter())
            .find(|l| l.custom && l.name == name)
            .map(|l| l.id))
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

    /// Every list on the account.
    ///
    /// # Errors
    ///
    /// The venue's refusal, or [`McpError::Shape`].
    pub(crate) async fn listed(s: &McpSession) -> Result<Vec<Listed>, McpError> {
        const TOOL: &str = "get_watchlists";
        let data = data_of(TOOL, &s.read(DataCall::Watchlists).await?)?;
        (rows_of(TOOL, &data, "watchlists")?.iter())
            .map(|row| {
                Ok(Listed {
                    id: text(TOOL, row, "id")?,
                    name: text(TOOL, row, "display_name")?,
                    custom: row["owner_type"] == "custom",
                })
            })
            .collect()
    }

    /// The slot's list is gone from the account.
    pub(crate) fn gone(&mut self, slot: usize) {
        self.slots[slot] = Kept::default();
        self.save();
    }

    /// [`pair_id`] in this catalog.
    pub(crate) async fn pair_id(
        &self,
        s: &McpSession,
        symbol: &str,
    ) -> Result<Option<String>, McpError> {
        pair_id(&self.pairs, s, symbol).await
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
        self.pairs.get()?.get(&bare(symbol))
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

/// A crypto pair's id by its symbol in any spelling (`BTC-USD`, `BTC/USD:CXBITS`), `catalog` read once.
///
/// # Errors
///
/// The venue's refusal, or [`McpError::Shape`].
pub(crate) async fn pair_id(
    catalog: &Pairs,
    s: &McpSession,
    symbol: &str,
) -> Result<Option<String>, McpError> {
    let pairs = catalog.get_or_try_init(|| pairs(s)).await?;
    Ok(pairs.get(&bare(symbol)).cloned())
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
    for row in rows_of(TOOL, &data, "items")? {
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
        answer(&server, "get_watchlists", json!({"watchlists": []}), 1).await;
        answer(&server, "create_watchlist", json!({}), 1).await;
        answer(
            &server,
            "get_watchlists",
            json!({"watchlists": [{"id": "list-1", "display_name": "Taji", "owner_type": "custom"}]}),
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
                ("get_watchlists".to_string(), json!({})),
                (
                    "create_watchlist".to_string(),
                    json!({"display_name": "Taji"})
                ),
                ("get_watchlists".to_string(), json!({})),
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

    #[tokio::test]
    async fn a_list_already_named_for_the_slot_is_adopted_with_its_rows_not_made_again() {
        let server = MockServer::start().await;
        answer(
            &server,
            "get_watchlists",
            json!({"watchlists": [
                {"id": "theirs", "display_name": "foo", "owner_type": "custom"},
                {"id": "followed", "display_name": "Taji", "owner_type": "robinhood"},
                {"id": "list-7", "display_name": "Taji", "owner_type": "custom"},
            ]}),
            1,
        )
        .await;
        answer(
            &server,
            "get_watchlist_items",
            json!({"items": [{"object_type": "instrument", "object_id": "i-aapl", "symbol": "AAPL"}]}),
            1,
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let mut lists = Lists::load(dir.path());

        let made = lists
            .write(&session(&server), &Write::Create { slot: 0 })
            .await;

        assert_eq!(made, Ok(Applied::Created("list-7".into())));
        assert_eq!(
            lists.kept()[0],
            Kept {
                id: Some("list-7".into()),
                members: BTreeSet::from([eq("AAPL")]),
            },
            "its rows are Taji's"
        );
        assert!(
            !calls(&server)
                .await
                .iter()
                .any(|(tool, _)| tool == "create_watchlist"),
            "Robinhood refuses a second list of one name"
        );
    }

    #[tokio::test]
    async fn a_made_list_is_read_back_by_its_name() {
        let server = MockServer::start().await;
        answer(&server, "get_watchlists", json!({"watchlists": []}), 1).await;
        answer(
            &server,
            "create_watchlist",
            json!({"operation": "created", "list": {"display_name": "Taji 2"}}),
            1,
        )
        .await;
        answer(
            &server,
            "get_watchlists",
            json!({"watchlists": [{"id": "list-2", "display_name": "Taji 2", "owner_type": "custom"}]}),
            1,
        )
        .await;
        let mut lists = Lists::load(tempfile::tempdir().unwrap().path());

        let made = lists
            .write(&session(&server), &Write::Create { slot: 1 })
            .await;

        assert_eq!(made, Ok(Applied::Created("list-2".into())));
        assert_eq!(lists.kept()[1].id.as_deref(), Some("list-2"));
        assert!(lists.kept()[1].members.is_empty());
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
        answer(&server, "get_watchlists", json!({"watchlists": []}), 1).await;
        answer(&server, "create_watchlist", json!({}), 1).await;
        answer(
            &server,
            "get_watchlists",
            json!({"watchlists": [{"id": "list-2", "display_name": "Taji 2", "owner_type": "custom"}]}),
            1,
        )
        .await;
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
            json!({"items": [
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
            json!({"watchlists": [
                {"id": "list-1", "display_name": "Taji", "owner_type": "custom"},
                {"id": "picks", "display_name": "Picks", "owner_type": "robinhood"},
            ]}),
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
        let listed = Lists::listed(&s).await.unwrap();
        assert_eq!(
            listed[1],
            Listed {
                id: "picks".into(),
                name: "Picks".into(),
                custom: false
            }
        );
        assert!(listed[0].custom);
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
        let lists = Lists::load(tempfile::tempdir().unwrap().path());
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
