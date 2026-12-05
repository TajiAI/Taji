//! EDGAR's stored products kept raw. A pull keeps what a read's body is made of
//! and nothing else, so [`super::parse`] rebuilds the body with no Python, no
//! network and no store:
//!
//! - `{"at": <s>}`, the instant the read decided its filings at;
//! - the filer's index: the store's listing as an array (`[]` with none held),
//!   then each edgartools call's JSON, arrays of filings, as Python sent it,
//!   both cut to the filings the read takes ([`Pages::narrow`]);
//! - a page per filing the read went on to read, Python's JSON naming its
//!   `accession` (or the answer a stored body held of it, or
//!   `{"accession", "failed": true}` where the call failed and the body leaves
//!   it out);
//! - lookups the body joins: `{"symbols": {cusip: symbol}}`,
//!   `{"sectors": {symbol: sector}}`, and `insider_trades`' `{"rest_after"}`.
//!
//! A product's `assemble` walks the pages and answers [`Step::Need`] with the
//! next call it lacks: the live read makes it and asks again, so the body of a
//! read and of its replay are one function's.

use std::collections::HashSet;

use crate::{Filing, Who};
use bytes::Bytes;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::traits::Raw;

use super::Edgar;
use super::filings::newest_first;
use super::{accession_of, error, merged};
use taji_plugin::Cx;
use taji_plugin::vendor::VendorError;

pub(crate) const FILINGS_FORMAT: &str = "edgar.filings.v1";
pub(crate) const FUNDAMENTALS_FORMAT: &str = "edgar.fundamentals.v1";
pub(crate) const INSIDER_TRADES_FORMAT: &str = "edgar.insider_trades.v1";
pub(crate) const HOLDINGS_FORMAT: &str = "edgar.holdings.v1";
pub(crate) const OWNERSHIP_STAKES_FORMAT: &str = "edgar.ownership_stakes.v1";
pub(crate) const EXECUTIVE_COMP_FORMAT: &str = "edgar.executive_comp.v1";

pub(crate) const FORMATS: [&str; 6] = [
    FILINGS_FORMAT,
    FUNDAMENTALS_FORMAT,
    INSIDER_TRADES_FORMAT,
    HOLDINGS_FORMAT,
    OWNERSHIP_STAKES_FORMAT,
    EXECUTIVE_COMP_FORMAT,
];

/// The call a body still lacks.
pub(super) enum Need {
    Statements(String),
    Ownership(Filing),
    Schedule(Filing),
    Comp(Filing),
    Report(Filing),
    Symbols(Vec<String>),
    Sectors(Vec<String>),
}

impl Need {
    fn name(&self) -> String {
        match self {
            Self::Statements(a) => format!("statements of {a}"),
            Self::Ownership(f) | Self::Schedule(f) | Self::Comp(f) | Self::Report(f) => {
                format!("the page of {}", f.accession)
            }
            Self::Symbols(_) => "the CUSIP symbols".into(),
            Self::Sectors(_) => "the sectors".into(),
        }
    }
}

pub(super) enum Step<T = Value> {
    Done(T),
    Need(Box<Need>),
}

impl Step {
    /// The body, or the page a replay lacks.
    pub(super) fn done(self) -> Result<Value, String> {
        match self {
            Self::Done(body) => Ok(body),
            Self::Need(need) => Err(format!("the pages lack {}", need.name())),
        }
    }
}

/// `step`'s value, else `step` itself returned as the caller's.
macro_rules! ready {
    ($step:expr) => {
        match $step? {
            $crate::source::raw::Step::Done(done) => done,
            $crate::source::raw::Step::Need(need) => {
                return Ok($crate::source::raw::Step::Need(need));
            }
        }
    };
}
pub(super) use ready;

/// A `request` entry for one edgartools call.
pub(super) fn call(name: &str, params: Value) -> Value {
    json!({ "method": "edgartools", "call": name, "params": params })
}

pub(super) fn who_json(who: &Who) -> Value {
    match who {
        Who::Symbol(symbol) => json!(symbol),
        Who::Cik(cik) => json!({ "cik": cik }),
    }
}

fn unreadable(e: impl std::fmt::Display) -> VendorError {
    VendorError::Vendor(format!("edgar: answer unreadable: {e}"))
}

/// A pull's pages, each with the text it came as and the `request` entry of
/// the call that made it.
pub(super) struct Pages {
    request: Vec<Value>,
    texts: Vec<String>,
    values: Vec<Value>,
}

impl Pages {
    /// A read's, deciding its filings at `at`.
    pub(super) fn new(at: i64) -> Self {
        let mut pages = Self {
            request: Vec::new(),
            texts: Vec::new(),
            values: Vec::new(),
        };
        pages
            .push(json!({ "op": "at" }), json!({ "at": at }).to_string())
            .expect("json");
        pages
    }

    /// A stored pull's: its body is the pages back to back, so one page or
    /// many are the same run of JSON documents.
    pub(super) fn of(bytes: &[Bytes]) -> Result<Self, String> {
        let joined: Vec<u8> = bytes.iter().flat_map(|b| b.iter().copied()).collect();
        let values = serde_json::Deserializer::from_slice(&joined)
            .into_iter::<Value>()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        if values.first().and_then(|at| at["at"].as_i64()).is_none() {
            return Err("no instant in the pages".into());
        }
        Ok(Self {
            request: Vec::new(),
            texts: values.iter().map(Value::to_string).collect(),
            values,
        })
    }

    /// The pull's answer in `format`, one page per `request` entry.
    pub(super) fn into_raw(self, format: &'static str) -> Raw {
        Raw {
            format,
            request: self.request,
            pages: self.texts.into_iter().map(Bytes::from).collect(),
        }
    }

    /// `text`, the answer to `request`.
    ///
    /// # Errors
    /// A text that is no JSON.
    pub(super) fn push(&mut self, request: Value, text: String) -> Result<(), VendorError> {
        self.values
            .push(serde_json::from_str(&text).map_err(unreadable)?);
        self.request.push(request);
        self.texts.push(text);
        Ok(())
    }

    /// The instant the read decided at.
    pub(super) fn at(&self) -> i64 {
        self.values[0]["at"].as_i64().unwrap_or_default()
    }

    /// A filer's index: the store's rows, then each call's.
    pub(super) fn listing(
        &mut self,
        stored: &[Filing],
        fresh: Vec<(Value, String)>,
    ) -> Result<(), VendorError> {
        let held = serde_json::to_string(stored).map_err(unreadable)?;
        self.push(json!({ "op": "listing" }), held)?;
        for (request, text) in fresh {
            self.push(request, text)?;
        }
        Ok(())
    }

    /// The filings of the index pages, each once, newest first.
    ///
    /// # Errors
    /// Pages that hold no index.
    pub(super) fn filings(&self) -> Result<Vec<Filing>, VendorError> {
        let stored = self
            .values
            .get(1)
            .filter(|v| v.is_array())
            .ok_or_else(|| unreadable("no listing"))?;
        let stored: Vec<Filing> = serde_json::from_value(stored.clone()).map_err(unreadable)?;
        let calls: Vec<&String> = self.texts[2..]
            .iter()
            .zip(&self.values[2..])
            .take_while(|(_, v)| v.is_array())
            .map(|(text, _)| text)
            .collect();
        let fresh = crate::index_of(&calls).map_err(error)?;
        let mut rows = merged(stored, fresh, accession_of);
        newest_first(&mut rows);
        Ok(rows)
    }

    /// The index pages cut to what `keep` leaves of [`Pages::filings`]: what the
    /// read's body takes, so a pull does not keep the filer's whole index. `keep`
    /// is the choice `assemble` makes, whose answer off the cut pages is the same.
    ///
    /// # Errors
    /// Pages that hold no index.
    pub(super) fn narrow(
        &mut self,
        keep: impl FnOnce(Vec<Filing>) -> Vec<Filing>,
    ) -> Result<(), VendorError> {
        let kept: HashSet<String> = keep(self.filings()?)
            .into_iter()
            .map(|f| f.accession)
            .collect();
        for at in 1..self.values.len() {
            let Some(rows) = self.values[at].as_array_mut() else {
                break;
            };
            rows.retain(|row| row["accession"].as_str().is_some_and(|a| kept.contains(a)));
            self.texts[at] = self.values[at].to_string();
        }
        Ok(())
    }

    /// The page of filing `accession`.
    pub(super) fn item(&self, accession: &str) -> Option<&Value> {
        self.values
            .iter()
            .rev()
            .find(|v| v["accession"].as_str() == Some(accession))
    }

    /// The page holding `key`.
    pub(super) fn lookup(&self, key: &str) -> Option<&Value> {
        self.values.iter().rev().find_map(|v| v.get(key))
    }

    /// A page for `accession` the read took from an earlier answer.
    pub(super) fn held(&mut self, accession: &str, page: &Value) -> Result<(), VendorError> {
        self.push(
            json!({ "op": "held", "accession": accession }),
            page.to_string(),
        )
    }

    /// A page for the call on `accession` that failed.
    pub(super) fn failed(&mut self, accession: &str) -> Result<(), VendorError> {
        self.push(
            json!({ "op": "failed", "accession": accession }),
            json!({ "accession": accession, "failed": true }).to_string(),
        )
    }

    /// A lookup the body joins.
    pub(super) fn joined(&mut self, key: &str, found: Value) -> Result<(), VendorError> {
        self.push(json!({ "op": key }), json!({ key: found }).to_string())
    }
}

/// Whether `page` is a failed call's.
pub(super) fn failed(page: &Value) -> bool {
    page["failed"] == true
}

/// `need`, an edgartools call, made through the provider's gate and pushed.
///
/// # Errors
/// The vendor's refusal; an answer that names no accession of the call's.
pub(super) async fn fetch_page(
    source: &Edgar,
    cx: &Cx,
    pages: &mut Pages,
    need: &Need,
) -> Result<(), VendorError> {
    let edgar = source.client()?;
    let (name, accession, text) = match need {
        Need::Statements(accession) => (
            "statements",
            accession,
            cx.call(async { edgar.statements_json(accession).await.map_err(error) })
                .await?,
        ),
        Need::Ownership(f) => (
            "ownership",
            &f.accession,
            cx.call(async { edgar.ownership_json(f).await.map_err(error) })
                .await?,
        ),
        Need::Schedule(f) => (
            "schedule",
            &f.accession,
            cx.call(async { edgar.schedule_json(f).await.map_err(error) })
                .await?,
        ),
        Need::Comp(f) => (
            "comp",
            &f.accession,
            cx.call(async { edgar.comp_json(f).await.map_err(error) })
                .await?,
        ),
        Need::Report(f) => (
            "report",
            &f.accession,
            cx.call(async { edgar.report_json(f).await.map_err(error) })
                .await?,
        ),
        Need::Symbols(_) | Need::Sectors(_) => {
            return Err(VendorError::Vendor("edgar: a lookup is no call".into()));
        }
    };
    pages.push(call(name, json!({ "accession": accession })), text)?;
    if pages.item(accession).is_none() {
        return Err(unreadable(format!("{name} names no {accession}")));
    }
    Ok(())
}
