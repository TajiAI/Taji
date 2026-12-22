//! The arm form's lines: ten numbered lines, each the kernel's words,
//! measured from the key's `proposal/` copy, the plugin as it is now, the
//! account's row and the account's journal; the plugin's own words are only
//! `says`, shown last and never inside a line. A line may hold several
//! texts (one per instrument, one per parameter). `digest` is sha256 over
//! the lines and `says`: what a posted arm must name.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass, OrderWord};
use taji_plugin::OrdersDecl;
use taji_trading::Account;
use taji_trading::strategy::SourceConfig;

use super::registry::{Declared, PROPOSAL, Runner};

/// The proposal's own record in `proposal/`, beside its program and parameters.
const RECORD: &str = "proposal.json";
/// The most bytes `says` may hold.
pub const SAYS_BYTES: usize = 4 * 1024;
/// The most bytes the parameters may hold, as JSON.
pub const PARAMS_BYTES: usize = 64 * 1024;

/// A `propose` (or `check`) body, as the plugin sent it and `proposal/`
/// keeps it. No member names a plugin, a key, a version or a line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    /// The desk's id.
    pub desk: String,
    #[schemars(pattern(r"^[a-z][a-z0-9_]{0,31}$"))]
    pub name: String,
    /// The account's handle.
    pub account: String,
    pub runner: Runner,
    /// `code/<path>` or `data/<path>` of the plugin's; a `child` row's alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// What its program or process is run with, at most 64 KiB of JSON.
    pub params: serde_json::Map<String, Value>,
    pub caps: Caps,
    /// `rth`, `extended` or `all`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<taji_trading::strategy::Hours>")]
    pub hours: Option<Value>,
    /// RFC 3339: it stands disarmed from then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub expires: Option<Timestamp>,
    pub capital_usd: Decimal,
    /// The data products it reads, each one its plugin's `[grants] reads` names.
    pub reads: Vec<DataProduct>,
    pub orders: Orders,
    /// The plugin's own words, at most 4 KiB, shown last on the arm form.
    pub says: String,
}

/// A strategy's caps: 2b's per-source gate rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "StrategyCaps")]
pub struct Caps {
    /// The most dollars an order: its quantity at its reference price.
    pub notional_cap: Decimal,
    /// The most shares or contracts an order.
    pub max_contracts: Decimal,
    /// The most futures contracts an order.
    pub max_future_contracts: Decimal,
    /// The most orders a minute.
    pub max_intents_per_minute: u32,
    /// The oldest reference price an order may price against, in milliseconds.
    pub max_ref_price_age_ms: i64,
    /// By underlying: the most of it the row may hold.
    pub position_limits: BTreeMap<String, Decimal>,
}

/// What a strategy may place, in `[orders]`' words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "StrategyOrders")]
pub struct Orders {
    /// The instrument classes it may place.
    pub classes: Vec<String>,
    /// The order kinds it may place.
    pub kinds: Vec<OrderWord>,
    /// Whether it may reprice its working orders.
    pub reprice: bool,
}

impl Proposal {
    /// What its row may place.
    ///
    /// # Errors
    /// A class that is no `[orders]` word.
    pub fn declared(&self) -> Result<Declared, String> {
        let classes = (self.orders.classes.iter())
            .map(|word| {
                (InstrumentClass::ALL.into_iter())
                    .find(|c| c.wire() == word)
                    .ok_or_else(|| format!("`{word}` is no instrument class"))
            })
            .collect::<Result<BTreeSet<_>, _>>()?;
        Ok(Declared {
            classes,
            kinds: self.orders.kinds.iter().copied().collect(),
            reprice: self.orders.reprice,
        })
    }

    /// Its gate row on its account: its caps, every class it declares
    /// allowed, each underlying it lists capped, and nothing else.
    ///
    /// # Errors
    /// A class or an `hours` that is not one.
    pub fn gate(&self) -> Result<SourceConfig, String> {
        let on = &self.account;
        let allow: Vec<String> = (self.declared()?.classes.into_iter())
            .map(|class| format!("{on}/{class:?}"))
            .collect();
        let limits: BTreeMap<String, Decimal> = (self.caps.position_limits.iter())
            .map(|(underlying, limit)| (format!("{on}/{underlying}"), *limit))
            .collect();
        serde_json::from_value(json!({
            "kill": false,
            "expires": self.expires,
            "max_intents_per_minute": self.caps.max_intents_per_minute,
            "notional_cap": self.caps.notional_cap,
            "allow": allow,
            "position_limits": limits,
            "capped_only": true,
            "hours": self.hours,
            "max_contracts": self.caps.max_contracts,
            "max_future_contracts": self.caps.max_future_contracts,
            "max_ref_price_age_ms": self.caps.max_ref_price_age_ms,
        }))
        .map_err(|e| format!("its caps: {e}"))
    }

    /// Written into `dir`'s `proposal/`, which the registry's propose made.
    ///
    /// # Errors
    /// Whatever the filesystem answered.
    pub fn write(&self, dir: &Path) -> io::Result<()> {
        let body = serde_json::to_vec(self).map_err(io::Error::other)?;
        taji_persist::write_owner_only(&record(dir), &body)
    }

    /// `dir`'s proposal, where it holds one.
    #[must_use]
    pub fn read(dir: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(record(dir)).ok()?).ok()
    }
}

fn record(dir: &Path) -> PathBuf {
    dir.join(PROPOSAL).join(RECORD)
}

/// A plugin as it is now, as the kernel holds it: never as a body says.
#[derive(Debug, Clone)]
pub struct Proposer {
    pub id: String,
    pub version: String,
    /// Its installed record's publisher.
    pub publisher: String,
    /// [`super::registry::Row::plugin_digest`]'s.
    pub digest: String,
    pub orders: Option<OrdersDecl>,
    /// Its `[grants] reads`.
    pub reads: Vec<String>,
    /// Its `[grants] net.hosts`.
    pub hosts: Vec<String>,
    /// Its package directory, which `code/` names.
    pub code: PathBuf,
    /// Its `data/`.
    pub data: PathBuf,
}

/// What the account's journal holds under a key the registry holds no row
/// for: an earlier strategy's, taken over by arming it (decision 1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Left {
    pub positions: usize,
    pub working: usize,
    pub exits: usize,
}

/// What the kernel measured for a proposal's lines.
#[derive(Debug, Clone)]
pub struct Measured<'a> {
    pub key: &'a str,
    pub account: &'a Account,
    /// The desk's name.
    pub desk: &'a str,
    pub plugin: &'a Proposer,
    /// The copy's sha256, a `child` row's.
    pub program: Option<&'a str>,
    pub left: Left,
    /// When the plugin's live grant that holds now was made; `None` for none.
    pub granted: Option<jiff::Timestamp>,
}

/// One numbered line's text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Line {
    pub n: u8,
    pub text: String,
}

/// Whether `account` arms by hand: live, or its approvals on.
#[must_use]
pub fn by_hand(account: &Account) -> bool {
    account.live || taji_trading::accounts::approvals_on(account)
}

/// The account's side word.
#[must_use]
pub fn side(account: &Account) -> &'static str {
    match taji_trading::strategy::Side::of(account.arm()) {
        taji_trading::strategy::Side::Paper => "paper",
        taji_trading::strategy::Side::Sim => "sim",
        taji_trading::strategy::Side::Live => "live",
    }
}

/// `p`'s lines as `m` measured them, in order; line 10 only where something
/// was left under the key.
#[must_use]
pub fn lines(p: &Proposal, m: &Measured) -> Vec<Line> {
    let (plugin, handle) = (&m.plugin.id, &m.account.id);
    let mut out = Vec::new();
    let mut line = |n: u8, text: String| out.push(Line { n, text });

    let approvals = if taji_trading::accounts::approvals_on(m.account) {
        ", approvals on"
    } else {
        ""
    };
    line(
        1,
        format!(
            "{} ({handle}), {}{approvals}; on desk {}",
            m.account.alias,
            side(m.account),
            m.desk
        ),
    );
    if side(m.account) == "live" {
        line(
            1,
            match m.granted {
                Some(at) => format!("{plugin} is opted in to trade live since {}", local(at)),
                None => format!("{plugin} is not opted in to trade live"),
            },
        );
    }

    line(
        2,
        match (p.runner, m.program) {
            (Runner::Child, Some(digest)) => {
                format!("Runs {digest} in the sandbox, started by Taji")
            }
            _ => format!("Runs in {plugin}'s own process"),
        },
    );
    line(
        2,
        format!("{plugin} {} ({})", m.plugin.version, m.plugin.digest),
    );

    let caps = &p.caps;
    line(
        3,
        format!(
            "At most ${} an order, {} shares or contracts an order, {} futures an order, {} orders a minute",
            caps.notional_cap.normalize(),
            caps.max_contracts.normalize(),
            caps.max_future_contracts.normalize(),
            caps.max_intents_per_minute
        ),
    );
    for (underlying, limit) in &caps.position_limits {
        line(
            3,
            format!("Only {underlying}: at most {} held", limit.normalize()),
        );
    }

    if let Some(hours) = p.hours.as_ref().and_then(Value::as_str) {
        line(
            4,
            match hours {
                "rth" => "Only in regular trading hours".into(),
                "extended" => "Only in regular and extended hours".into(),
                "all" => "Only while its market trades, at any hour".into(),
                other => format!("Only {other}"),
            },
        );
    }
    line(
        4,
        match p.expires {
            Some(at) => format!("Until {}", local(at)),
            None => "Until you disarm it".into(),
        },
    );
    if (p.orders.kinds.iter()).any(|k| !matches!(k, OrderWord::Market | OrderWord::Mtl)) {
        line(
            4,
            "While Taji is not running, an entry resting at the venue can fill; only exits the venue holds protect it until Taji starts again".into(),
        );
    }

    let kinds: Vec<&str> = p.orders.kinds.iter().map(|k| k.wire()).collect();
    line(
        5,
        format!("Places {} as {}", listed(&p.orders.classes), listed(&kinds)),
    );
    line(
        5,
        if p.orders.reprice {
            "May reprice"
        } else {
            "Never reprices"
        }
        .into(),
    );

    let reads: Vec<&str> = p.reads.iter().map(|r| r.wire()).collect();
    line(
        6,
        if reads.is_empty() {
            "Reads no data".into()
        } else {
            format!("Reads {}", listed(&reads))
        },
    );
    line(
        6,
        format!("Sets aside ${} of {handle}", p.capital_usd.normalize()),
    );

    let underlyings: Vec<&String> = caps.position_limits.keys().collect();
    line(
        7,
        format!(
            "Sees {handle}'s positions, working orders and fills on {}, yours included",
            listed(&underlyings)
        ),
    );
    if p.runner == Runner::Process {
        line(
            7,
            if m.plugin.hosts.is_empty() {
                format!("{plugin} can send what it sees to no host")
            } else {
                format!(
                    "{plugin} can send what it sees to {}",
                    listed(&m.plugin.hosts)
                )
            },
        );
    }

    if p.params.is_empty() {
        line(8, "No parameters".into());
    }
    for (name, value) in &p.params {
        line(8, format!("{name} = {value}"));
    }

    line(
        9,
        match p.program.as_deref() {
            Some(program) if program.starts_with("data/") => {
                format!("Built by {plugin}; Taji cannot vouch for how")
            }
            _ => format!("Shipped in {plugin}'s package"),
        },
    );

    let Left {
        positions,
        working,
        exits,
    } = m.left;
    if positions + working + exits > 0 {
        line(
            10,
            format!(
                "Takes over {positions} positions, {working} working orders and {exits} held exits left by an earlier strategy {}",
                m.key
            ),
        );
    }
    out
}

/// sha256 over `lines` and `says`.
#[must_use]
pub fn digest(lines: &[Line], says: &str) -> String {
    let body = json!({"lines": lines, "says": says}).to_string();
    crate::install::sha256(body.as_bytes())
}

/// `at` on this machine's clock face.
fn local(at: Timestamp) -> String {
    at.to_zoned_datetime(jiff::tz::TimeZone::system())
        .strftime("%Y-%m-%d %H:%M %Z")
        .to_string()
}

/// `a, b and c`.
fn listed<T: AsRef<str>>(words: &[T]) -> String {
    let words: Vec<&str> = words.iter().map(AsRef::as_ref).collect();
    match words.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => words.concat(),
    }
}
