//! One account's open rows and their totals, each read off the account node
//! `…/account` serves: a row `<acct>/<symbol>` is
//! `{account, symbol, item, net, basis, mark, unrealized, day_pnl, pct, ticks, pnl_per_point, tick, as_of, liveness, unconfirmed}`,
//! the totals `<acct>/*` `{unrealized, day}`, `unrealized` the rows' own
//! summed (since entry; `day.unrealized` is since the prior close), `null`
//! while a row states none: a partial sum would understate. A mark
//! fires its symbol's row and the totals; the account node fires every row and
//! drops the closed.

use std::collections::BTreeSet;

use rust_decimal::Decimal;
use serde_json::{Value, json};

use super::{Fired, Input, Models, Row, View};

const FIELDS: [&str; 14] = [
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
];

pub struct Positions {
    account: String,
    models: Models,
    /// The symbols the last fire sent, so a closed one is sent gone.
    held: BTreeSet<String>,
}

impl Positions {
    pub(super) fn new(account: &str, models: Models) -> Self {
        let mut view = Self {
            account: account.to_string(),
            models,
            held: BTreeSet::new(),
        };
        view.held = view.node().map(|node| symbols(&node)).unwrap_or_default();
        view
    }

    fn node(&self) -> Option<Value> {
        (self.models)()
            .into_iter()
            .find(|model| model.account() == self.account)?
            .read(&format!("trading/{}/account", self.account))
    }

    fn rows_of(&self, node: &Value, only: Option<&str>) -> Vec<Row> {
        let mut rows: Vec<Row> = node["positions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| only.is_none_or(|symbol| p["symbol"] == symbol))
            .map(|p| {
                let mut body = json!({ "account": self.account });
                for field in FIELDS {
                    body[field] = p[field].clone();
                }
                Row {
                    id: format!(
                        "{}/{}",
                        self.account,
                        p["symbol"].as_str().unwrap_or_default()
                    ),
                    body: Some(body),
                }
            })
            .collect();
        let open = node["positions"].as_array().map_or(&[][..], Vec::as_slice);
        let unrealized = (!open.is_empty())
            .then(|| {
                open.iter()
                    .map(|p| p["unrealized"].as_str()?.parse::<Decimal>().ok())
                    .sum::<Option<Decimal>>()
            })
            .flatten()
            .map(|total| total.to_string());
        rows.push(Row {
            id: format!("{}/*", self.account),
            body: Some(json!({ "unrealized": unrealized, "day": node["day"] })),
        });
        rows
    }
}

fn symbols(node: &Value) -> BTreeSet<String> {
    node["positions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["symbol"].as_str().map(str::to_string))
        .collect()
}

impl View for Positions {
    fn snapshot(&self) -> Vec<Row> {
        self.node()
            .map(|node| self.rows_of(&node, None))
            .unwrap_or_default()
    }

    fn rows(&mut self, fired: &Fired) -> Vec<Row> {
        let Some(node) = self.node() else {
            return Vec::new();
        };
        match fired {
            Fired::Mark(mark) if symbols(&node).contains(&mark.symbol) => {
                self.held.insert(mark.symbol.clone());
                self.rows_of(&node, Some(&mark.symbol))
            }
            Fired::Mark(_) => Vec::new(),
            Fired::Node(_) => {
                let now = symbols(&node);
                let mut rows = self.rows_of(&node, None);
                rows.extend(self.held.difference(&now).map(|symbol| Row {
                    id: format!("{}/{symbol}", self.account),
                    body: None,
                }));
                self.held = now;
                rows
            }
        }
    }

    fn inputs(&self) -> Vec<Input> {
        vec![
            Input::Mark,
            Input::Node(format!("trading/{}/account", self.account)),
        ]
    }
}
