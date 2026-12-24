//! The one seat every edgartools family calls through: a family's module on
//! EDGAR's [`Worker`]. edgartools paces its requests itself and never
//! retries; every call is admitted against one process-wide budget, since SEC
//! counts per address, and a 403 or 429 holds it [`RETRY_AFTER_S`].

use std::any::Any;
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::queue::{self, Budget, Charge, Kind, Spend};
use taji_plugin::vendor::python::{self, CallError, Module, Worker};
use tokio::time::Instant;

use crate::{EdgarError, RETRY_AFTER_S};

/// One call's bound; the first carries `import edgar`.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(30);

static BUDGET: LazyLock<Arc<Budget>> = LazyLock::new(|| Budget::unlimited("edgar"));

/// The process's one budget's state: every filings read draws it.
#[must_use]
pub fn rate_limits() -> Vec<Spend> {
    vec![
        BUDGET
            .spend()
            .as_scope("requests", &["filings", "fundamentals", "holdings"]),
    ]
}

/// [`Edgar::preload`]'s module: the import alone, behind the identity check
/// every family makes (edgartools prompts on stdin for one it lacks).
const PRELOAD: Module = Module {
    key: "taji_edgar_preload",
    file: "preload.py",
    source: Cow::Borrowed(concat!(
        include_str!("preamble.py"),
        r#"
import os

if not os.environ.get("EDGAR_IDENTITY"):
    raise RuntimeError("EDGAR_IDENTITY is not set")

import edgar


def ready():
    return None
"#
    )),
};

macro_rules! module {
    ($family:literal) => {
        ::taji_plugin::vendor::python::Module {
            key: concat!("taji_edgar_", $family),
            file: concat!($family, ".py"),
            source: ::std::borrow::Cow::Borrowed(concat!(
                include_str!("preamble.py"),
                include_str!(concat!($family, ".py"))
            )),
        }
    };
}
pub(crate) use module;

/// edgartools on EDGAR's worker; each family adds its reads in its own
/// `impl Edgar` block.
pub struct Edgar {
    worker: Worker,
    budget: Arc<Budget>,
    /// A test's stand-in for whichever family is called.
    standin: Option<Module>,
    /// What a test drops only after `worker` (fields drop in order): its
    /// worker's data directory, removed once the worker has stopped.
    _held: Box<dyn Any + Send + Sync>,
}

impl Edgar {
    /// Over `worker`. Nothing starts until the first call.
    #[must_use]
    pub fn new(worker: Worker) -> Self {
        Self {
            worker,
            budget: BUDGET.clone(),
            standin: None,
            _held: Box::new(()),
        }
    }

    /// Over `worker` on a budget of its own, every call answered by `standin`
    /// where there is one, `held` dropped after the worker: a test's.
    #[doc(hidden)]
    #[must_use]
    pub fn standin(worker: Worker, standin: Option<Module>, held: impl Any + Send + Sync) -> Self {
        Self {
            worker,
            budget: Budget::unlimited("edgar"),
            standin,
            _held: Box::new(held),
        }
    }

    /// The stand-in's function `name` called with `args`, past the budget: a
    /// test's.
    ///
    /// # Errors
    /// No stand-in, or [`EdgarError::Python`] naming the failure.
    #[doc(hidden)]
    pub async fn standin_call<T: DeserializeOwned>(
        &self,
        name: &str,
        args: Value,
    ) -> Result<T, EdgarError> {
        let standin =
            (self.standin.as_ref()).ok_or_else(|| EdgarError::Python("no stand-in".into()))?;
        (self.worker.call(standin, name, args, TIMEOUT).await)
            .map_err(|e| EdgarError::Python(e.to_string()))
    }

    /// The worker's writable directory: where a 13F data set is staged.
    #[must_use]
    pub fn data(&self) -> PathBuf {
        self.worker.data()
    }

    /// `import edgar` on a lane no read runs on, so the first read skips it
    /// (0.4–1 s, 55 MB); a read meanwhile is not held behind it.
    ///
    /// # Errors
    /// [`EdgarError::Python`] where the import failed.
    pub async fn preload(&self) -> Result<(), EdgarError> {
        let module = self.standin.as_ref().unwrap_or(&PRELOAD);
        let import = self.worker.call(module, "ready", json!([]), TIMEOUT);
        python::background("edgar-preload", import)
            .await
            .map_err(|e| EdgarError::Python(e.to_string()))
    }

    /// `module.name(*args)`, within `timeout`.
    ///
    /// # Errors
    /// [`EdgarError::RateLimited`] on SEC's 403 or 429 (the module's
    /// `RateLimited`) and, unsent, while the budget is held;
    /// [`EdgarError::Python`] naming any other failure.
    pub(crate) async fn run<T: DeserializeOwned>(
        &self,
        module: &Module,
        name: &str,
        args: Value,
        timeout: Duration,
    ) -> Result<T, EdgarError> {
        queue::admit(Kind::Read, vec![Charge::one(&self.budget)]).map_err(|held| {
            EdgarError::RateLimited {
                retry_after_s: held.retry_after_ms().div_ceil(1000),
            }
        })?;
        let module = self.standin.as_ref().unwrap_or(module);
        match self.worker.call(module, name, args, timeout).await {
            Ok(done) => Ok(done),
            Err(CallError::RateLimited) => {
                self.budget
                    .hold(Instant::now() + Duration::from_secs(RETRY_AFTER_S));
                Err(EdgarError::RateLimited {
                    retry_after_s: RETRY_AFTER_S,
                })
            }
            Err(CallError::Python(why) | CallError::Worker(why)) => Err(EdgarError::Python(why)),
        }
    }

    /// [`Edgar::run`]'s answer as JSON text: what a family's types read, and
    /// the answer as it first enters Rust.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub(crate) async fn run_json(
        &self,
        module: &Module,
        name: &str,
        args: Value,
        timeout: Duration,
    ) -> Result<String, EdgarError> {
        let answer: Value = self.run(module, name, args, timeout).await?;
        Ok(answer.to_string())
    }
}

/// `text`, an answer's JSON, as a `T`.
///
/// # Errors
/// [`EdgarError::Decode`] where it is not one.
pub(crate) fn decode<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, EdgarError> {
    serde_json::from_str(text).map_err(|e| EdgarError::Decode(e.to_string()))
}

/// [`Edgar::standin`] over the repo's Python, `TAJI_PYTHON` else `make
/// setup`'s `.python`, as an unconfined worker on a data directory removed
/// with it, every call answered by `source` under `key`: this crate's tests'.
#[cfg(test)]
pub(crate) fn standin(key: &'static str, source: impl Into<Cow<'static, str>>) -> Edgar {
    let data = tempfile::tempdir().expect("a data dir");
    let worker = Worker::direct(&taji_python::dev_home(), &[], data.path()).expect("a worker");
    let module = Module {
        key,
        file: "standin.py",
        source: source.into(),
    };
    Edgar::standin(worker, Some(module), data)
}

/// An unconfined [`Worker`] with `EDGAR_IDENTITY` set and no stand-in, for
/// tests calling the real `src/*.py` modules offline.
#[cfg(test)]
pub(crate) fn direct_worker() -> (Worker, tempfile::TempDir) {
    let data = tempfile::tempdir().expect("a data dir");
    let env = [
        (
            "EDGAR_IDENTITY".to_string(),
            "Taji test@example.org".to_string(),
        ),
        ("EDGAR_RATE_LIMIT_PER_SEC".to_string(), "9".to_string()),
    ];
    let worker = Worker::direct(&taji_python::dev_home(), &env, data.path()).expect("a worker");
    (worker, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITED: &str = r#"
calls = 0

class RateLimited(Exception):
    pass

def read():
    global calls
    calls += 1
    raise RateLimited("SEC answered HTTP 429")

def count():
    return calls
"#;

    const FILE: Module = Module {
        key: "taji_edgar_unused",
        file: "unused.py",
        source: Cow::Borrowed(""),
    };

    #[test]
    fn every_scope_answers_with_its_draws() {
        let all = rate_limits();
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].name.as_str(), all[0].quota), ("requests", None));
        assert!(!all[0].draws.is_empty());
    }

    async fn read(edgar: &Edgar) -> Result<(), EdgarError> {
        edgar.run(&FILE, "read", json!([]), TIMEOUT).await
    }

    /// A 429 answers its one call and holds the budget: the next is refused
    /// before it reaches Python.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn a_429_holds_the_budget_and_the_next_call_is_refused_unsent() {
        let edgar = standin("taji_edgar_limited", LIMITED);
        assert_eq!(
            read(&edgar).await,
            Err(EdgarError::RateLimited {
                retry_after_s: RETRY_AFTER_S
            })
        );
        assert!(edgar.budget.spend().held_until.is_some());
        let Err(EdgarError::RateLimited { retry_after_s }) = read(&edgar).await else {
            panic!("refused");
        };
        assert!((RETRY_AFTER_S - 1..=RETRY_AFTER_S).contains(&retry_after_s));
        assert_eq!(edgar.standin_call::<i64>("count", json!([])).await, Ok(1));
    }

    /// Whichever module a worker loads first, edgartools' retries are off once
    /// it has: a 429 retried inside Python would never reach the budget.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn every_module_loaded_first_turns_edgartools_retries_off() {
        let probe = Module {
            key: "taji_edgar_stamina",
            file: "stamina_probe.py",
            source: Cow::Borrowed(
                "import stamina\n\ndef active():\n    return stamina.is_active()\n",
            ),
        };
        let first = [
            (PRELOAD, "ready", json!([])),
            (module!("comp"), "text", json!([null])),
            (module!("cusip"), "tickers", json!([[]])),
            (module!("filings"), "text", json!([null])),
            (module!("fundamentals"), "usd", json!(["usd"])),
            (module!("holdings"), "text", json!([null])),
            (module!("insiders"), "text", json!([null])),
            (module!("sections"), "item_id", json!(["Item 1A"])),
            (module!("stakes"), "text", json!([null])),
        ];
        let mut retrying = vec![];
        for (module, name, args) in first {
            let (worker, _data) = direct_worker();
            (worker.call::<Value>(&module, name, args, TIMEOUT).await).expect(module.key);
            if worker
                .call(&probe, "active", json!([]), TIMEOUT)
                .await
                .unwrap()
            {
                retrying.push(module.key);
            }
        }
        assert_eq!(retrying, Vec::<&str>::new());
    }

    /// `pd.NA` in a nullable DataFrame's cell is `None`, never a `TypeError`
    /// or `"<NA>"`.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn a_modules_nullable_na_cells_stay_none() {
        for (module, stated, text, probe) in [
            (
                module!("comp"),
                "  Pat  Example  ",
                "Pat Example",
                Module {
                    key: "taji_edgar_comp_probe",
                    file: "comp_probe.py",
                    source: Cow::Borrowed(
                        r#"
import pandas as pd
import taji_edgar_comp as c

def check():
    assert c.text(pd.NA) is None
    assert c.dollars(pd.NA) is None
    return True
"#,
                    ),
                },
            ),
            (
                module!("filings"),
                "10-K",
                "10-K",
                Module {
                    key: "taji_edgar_filings_probe",
                    file: "filings_probe.py",
                    source: Cow::Borrowed(
                        r#"
from datetime import date
import pandas as pd
import taji_edgar_filings as f

def check():
    assert f.text(pd.NA) is None
    row = f.entry("0000000001-25-000001", "320193", "Apple Inc.", "10-K", date(2025, 10, 31), pd.NA, None, [], None)
    assert row["accepted"] is None
    return True
"#,
                    ),
                },
            ),
        ] {
            let (worker, _data) = direct_worker();
            let got: Option<String> = worker
                .call(&module, "text", json!([stated]), TIMEOUT)
                .await
                .expect(module.key);
            assert_eq!(got.as_deref(), Some(text), "{}", module.key);
            let ok: bool = worker
                .call(&probe, "check", json!([]), TIMEOUT)
                .await
                .expect(probe.key);
            assert!(ok, "{}", probe.key);
        }
    }

    /// Any other exception is named.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn another_exception_is_named() {
        let edgar = standin(
            "taji_edgar_broken",
            "def read():\n    raise ValueError('no frame')\n",
        );
        assert_eq!(
            read(&edgar).await,
            Err(EdgarError::Python("ValueError: no frame".into()))
        );
    }

    /// A read issued while a preload is out answers before the preload ends: a
    /// rendezvous, so no clock decides. The preload's load (the stand-in's
    /// second, the first on its own lane) holds until the read has answered,
    /// and the read answers only once that load is out, so a read queued
    /// behind the preload never answers. Each wait releases the GIL, as the
    /// network does.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn a_read_issued_during_a_preload_is_not_held_behind_it() {
        let edgar = standin(
            "taji_edgar_rendezvous",
            r#"
import sys
import threading

gate = sys.__dict__.setdefault(
    "taji_edgar_gate",
    {"loads": 0, "out": threading.Event(), "read": threading.Event()},
)
gate["loads"] += 1
if gate["loads"] == 2:
    gate["out"].set()
    if not gate["read"].wait(35):
        raise TimeoutError("no read answered during the preload")

said = "loaded"

def loaded():
    return said

def ready():
    return None

def read():
    if not gate["out"].wait(25):
        raise TimeoutError("the preload never loaded")
    gate["read"].set()
    return "read"
"#,
        );
        assert_eq!(
            edgar.standin_call::<String>("loaded", json!([])).await,
            Ok("loaded".into())
        );
        let (preloaded, read) = tokio::join!(
            edgar.preload(),
            edgar.run::<String>(&FILE, "read", json!([]), TIMEOUT)
        );
        assert_eq!(read, Ok("read".into()));
        assert_eq!(preloaded, Ok(()));
    }
}
