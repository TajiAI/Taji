//! A vendor linked over the wire on the shipped binary: a scratch kernel on a
//! temp state dir links the vendor's keys with the full token. A paper vendor
//! then reads bars, one quote frame and the account, and on one that takes
//! orders rests one limit buy at half the last close on a bound `live: false`
//! row and cancels it (no such row listed: `SKIP no_sim_account`; out of
//! session at a venue that rests no Day order then: `SKIP closed`). An OAuth
//! venue links on its refresh token, which the kernel seals in the scratch
//! vault, removed with the temp dir; a rotated one is never written back to
//! the keys file (sign-in tokens live in memory). A data
//! vendor, keyed or not, answers its table of reads pinned to it, each
//! asserting a property of the answer (rows, order, the asked symbol), never a
//! price. Each step prints `CELL <id> <step> <outcome>`; missing keys print
//! `CELL <id> SKIP no <ENV>` and pass. Keys come from `taji_live::env::secret`
//! one name at a time and go only into the link's body; no value, account id,
//! order id or link answer is printed.
//!
//! A keyless vendor on a Python worker seats only where the kernel finds a
//! Python (a debug build's `make setup`) and answers `not_linked` without one.
//!
//! ```text
//! cargo test -p taji-open --test vendor_live -- --ignored --nocapture
//! ```

use std::collections::HashMap;
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

use arrow::array::{Array, Decimal128Array};
use arrow::util::display::array_value_to_string;
use rust_decimal::{Decimal, RoundingStrategy};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};

mod kernel;

use kernel::{HANG, Kernel};

enum Kind {
    /// Linked by `venue/link` on its paper keys; has an account.
    Paper,
    /// Linked by `venue/oauth` on its app's key, secret and refresh token;
    /// has an account.
    Oauth,
    /// Linked by `data/link` (no link at all with no keys); answers [`Vendor::reads`].
    Data,
}

struct Vendor {
    id: &'static str,
    kind: Kind,
    /// `venue/link` or `data/link` body field and the env name its value is read under.
    keys: &'static [(&'static str, &'static str)],
    orders: bool,
    /// The venue rests a Day limit while the market is closed; else the
    /// order cell is `SKIP closed` outside the regular session (TradeStation
    /// refuses one, "Only GTC, GTC+, GTD, GTD+ orders when markets are
    /// closed", measured 2026-11-15).
    rests_closed: bool,
    reads: &'static [Read],
    /// Seconds before each read, under the vendor's plan limit.
    pace: u64,
    /// Files the vendor's plugin finds in the scratch home before boot.
    prepare: Option<fn(&Path)>,
}

/// One `GET` pinned to the vendor. `{today}`, `{tomorrow}`, `{d10}` and
/// `{d30}` in `path` are dates relative to today in UTC, as the kernel reads
/// a date (a local date behind UTC's asks a past `to`, which a now-only
/// vendor refuses); `{es}` is the E-mini S&P 500 of the quarter after today's,
/// which has listed and not expired.
struct Read {
    step: &'static str,
    path: &'static str,
    checks: &'static [Check],
}

enum Check {
    /// At least one row.
    Rows,
    /// The column never decreases down the rows (numbers as numbers).
    Ordered(&'static str),
    /// The column never increases down the rows.
    Newest(&'static str),
    /// Every row's column is this text.
    Is(&'static str, &'static str),
    /// Some row's column contains this text.
    Has(&'static str, &'static str),
}

const ALPACA: Vendor = Vendor {
    id: "alpaca",
    kind: Kind::Paper,
    keys: &[("key", "ALPACA_API_KEY"), ("secret", "ALPACA_API_SECRET")],
    orders: true,
    rests_closed: true,
    reads: &[],
    pace: 0,
    prepare: None,
};

const TRADESTATION: Vendor = Vendor {
    id: "tradestation",
    kind: Kind::Oauth,
    keys: &[
        ("key", "TRADESTATION_API_KEY"),
        ("secret", "TRADESTATION_API_SECRET"),
        ("refresh_token", "TRADESTATION_REFRESH_TOKEN"),
    ],
    orders: true,
    rests_closed: false,
    reads: &[],
    pace: 0,
    prepare: None,
};

const YAHOO: Vendor = Vendor {
    id: "yahoo",
    kind: Kind::Data,
    keys: &[],
    orders: false,
    rests_closed: false,
    reads: &[
        Read {
            step: "bars",
            path: "/get/bars?symbols=equity:AAPL&timeframe=D&from={d10}&to={tomorrow}",
            checks: &[
                Check::Rows,
                Check::Ordered("start_dt"),
                Check::Is("symbol", "AAPL"),
                Check::Is("provider", "yahoo"),
            ],
        },
        Read {
            step: "quotes",
            path: "/get/quotes?symbols=equity:AAPL",
            checks: &[
                Check::Rows,
                Check::Is("symbol", "AAPL"),
                Check::Is("provider", "yahoo"),
            ],
        },
        Read {
            step: "chains",
            path: "/get/chains?symbols=equity:AAPL",
            checks: &[
                Check::Rows,
                Check::Is("underlying", "AAPL"),
                Check::Is("provider", "yahoo"),
            ],
        },
        Read {
            step: "earnings",
            path: "/get/earnings?symbols=equity:AAPL&from=2025-10-01&to=2025-11-30",
            checks: &[
                Check::Rows,
                Check::Is("symbol", "AAPL"),
                Check::Is("provider", "yahoo"),
            ],
        },
        Read {
            step: "corporate_actions",
            path: "/get/corporate_actions?symbols=equity:AAPL&from=2020-08-01&to=2020-09-30",
            checks: &[
                Check::Rows,
                Check::Is("symbol", "AAPL"),
                Check::Is("provider", "yahoo"),
            ],
        },
        Read {
            step: "fundamentals",
            path: "/get/fundamentals?symbols=equity:AAPL&kind=income",
            checks: &[
                Check::Rows,
                Check::Is("symbol", "AAPL"),
                Check::Is("kind", "income"),
                Check::Has("provider", "yahoo"),
            ],
        },
        Read {
            step: "analyst",
            path: "/get/fundamentals?symbols=equity:AAPL&kind=analyst",
            checks: &[
                Check::Rows,
                Check::Has("line", "target_low"),
                Check::Has("line", "target_high"),
                Check::Has("line", "analyst_buy"),
                Check::Has("provider", "yahoo"),
            ],
        },
        Read {
            step: "estimates",
            path: "/get/estimates?symbols=equity:AAPL&period=annual",
            checks: &[
                Check::Rows,
                Check::Has("line", "revenue"),
                Check::Has("line", "eps"),
                Check::Is("period", "annual"),
                Check::Is("provider", "yahoo"),
            ],
        },
        Read {
            step: "ratings",
            path: "/get/ratings?symbols=equity:AAPL",
            checks: &[
                Check::Rows,
                Check::Newest("knowable_utc"),
                Check::Is("symbol", "AAPL"),
                Check::Is("provider", "yahoo"),
            ],
        },
        Read {
            step: "search",
            path: "/get/search?class=equity&search=apple",
            checks: &[
                Check::Rows,
                Check::Has("symbol", "AAPL"),
                Check::Is("provider", "yahoo"),
            ],
        },
        Read {
            step: "instrument",
            path: "/get/instrument?symbols=equity:AAPL",
            checks: &[Check::Rows, Check::Is("symbol", "AAPL")],
        },
        Read {
            step: "details",
            path: "/get/details?symbols=equity:AAPL",
            checks: &[Check::Rows, Check::Is("symbol", "AAPL")],
        },
        Read {
            step: "news",
            path: "/get/news?symbols=equity:AAPL&from={d10}&to={tomorrow}",
            checks: &[
                Check::Rows,
                Check::Has("symbols", "AAPL"),
                Check::Is("provider", "yahoo"),
            ],
        },
        Read {
            step: "statistics",
            path: "/get/statistics?symbols=future:{es}&from={d30}",
            checks: &[Check::Rows, Check::Has("symbol", "ES")],
        },
        Read {
            step: "screener",
            path: "/get/screener?class=equity&scan=day_gainers",
            checks: &[Check::Rows, Check::Ordered("rank")],
        },
        Read {
            step: "ipos",
            path: "/get/ipos?from={d30}&to={today}",
            checks: &[Check::Rows, Check::Is("provider", "yahoo")],
        },
        Read {
            step: "economic",
            path: "/get/economic?from={d10}&to={today}",
            checks: &[
                Check::Rows,
                Check::Ordered("knowable_utc"),
                Check::Is("values", "yahoo"),
            ],
        },
    ],
    pace: 0,
    prepare: None,
};

const EDGAR: Vendor = Vendor {
    id: "edgar",
    kind: Kind::Data,
    keys: &[],
    orders: false,
    rests_closed: false,
    reads: &[
        Read {
            step: "filings",
            path: "/get/filings?symbols=equity:AAPL",
            checks: &[
                Check::Rows,
                Check::Newest("filed"),
                Check::Is("cik", "320193"),
            ],
        },
        Read {
            step: "filing_sections",
            path: "/get/filing_sections?accession=0000320193-25-000079",
            checks: &[
                Check::Rows,
                Check::Is("accession", "0000320193-25-000079"),
                Check::Has("id", "item1a"),
            ],
        },
        Read {
            step: "fundamentals",
            path: "/get/fundamentals?symbols=equity:AAPL&kind=income",
            checks: &[
                Check::Rows,
                Check::Is("symbol", "AAPL"),
                Check::Is("kind", "income"),
                Check::Has("provider", "edgar"),
            ],
        },
        Read {
            step: "insider_trades",
            path: "/get/insider_trades?symbols=equity:AAPL&limit=5",
            checks: &[
                Check::Rows,
                Check::Is("symbol", "AAPL"),
                Check::Is("issuer_cik", "320193"),
            ],
        },
        Read {
            step: "holdings",
            path: "/get/holdings?symbols=equity:AAPL&limit=5",
            checks: &[
                Check::Rows,
                Check::Is("symbol", "AAPL"),
                Check::Is("cusip", "037833100"),
            ],
        },
        Read {
            step: "ownership_stakes",
            path: "/get/ownership_stakes?symbols=equity:AAPL&limit=5",
            checks: &[Check::Rows, Check::Is("issuer_cik", "320193")],
        },
        Read {
            step: "executive_comp",
            path: "/get/executive_comp?symbols=equity:AAPL",
            checks: &[
                Check::Rows,
                Check::Is("symbol", "AAPL"),
                Check::Has("name", "Tim Cook"),
            ],
        },
    ],
    pace: 0,
    prepare: Some(edgar_contact),
};

const CBOE: Vendor = Vendor {
    id: "cboe-daily",
    kind: Kind::Data,
    keys: &[],
    orders: false,
    rests_closed: false,
    reads: &[
        Read {
            step: "index_daily SPX",
            path: "/get/index_daily?symbols=index:SPX&from={d30}",
            checks: &[
                Check::Rows,
                Check::Ordered("ts_utc"),
                Check::Is("symbol", "$SPX"),
            ],
        },
        Read {
            step: "index_daily VIX",
            path: "/get/index_daily?symbols=index:VIX&from={d30}",
            checks: &[
                Check::Rows,
                Check::Ordered("ts_utc"),
                Check::Is("symbol", "$VIX"),
            ],
        },
    ],
    pace: 0,
    prepare: None,
};

/// Basic plans allow 5 requests a minute.
const MASSIVE: Vendor = Vendor {
    id: "massive",
    kind: Kind::Data,
    keys: &[("key", "MASSIVE_API_KEY")],
    orders: false,
    rests_closed: false,
    reads: &[
        Read {
            step: "bars",
            path: "/get/bars?symbols=equity:AAPL&timeframe=D&from={d10}&to={tomorrow}",
            checks: &[
                Check::Rows,
                Check::Ordered("start_dt"),
                Check::Is("symbol", "AAPL"),
                Check::Is("provider", "massive"),
            ],
        },
        Read {
            step: "search",
            path: "/get/search?class=equity&search=apple",
            checks: &[
                Check::Rows,
                Check::Has("symbol", "AAPL"),
                Check::Is("provider", "massive"),
            ],
        },
        Read {
            step: "corporate_actions",
            path: "/get/corporate_actions?symbols=equity:AAPL&from=2020-08-01&to=2020-09-30",
            checks: &[
                Check::Rows,
                Check::Is("symbol", "AAPL"),
                Check::Is("provider", "massive"),
            ],
        },
    ],
    pace: 13,
    prepare: None,
};

const FRED: Vendor = Vendor {
    id: "fred",
    kind: Kind::Data,
    keys: &[("key", "FRED_API_KEY")],
    orders: false,
    rests_closed: false,
    reads: &[Read {
        step: "economic",
        path: "/get/economic?from={d30}&to={today}",
        checks: &[
            Check::Rows,
            Check::Ordered("knowable_utc"),
            Check::Is("values", "fred"),
        ],
    }],
    pace: 0,
    prepare: None,
};

const SYMBOL: &str = "AAPL";

#[test]
#[ignore = "links the Alpaca paper key and rests one order on it"]
fn alpaca() {
    leg(&ALPACA);
}

#[test]
#[ignore = "signs in to TradeStation and rests one order on a SIM account"]
fn tradestation() {
    leg(&TRADESTATION);
}

#[test]
#[ignore = "reads Yahoo, no key"]
fn yahoo() {
    leg(&YAHOO);
}

#[test]
#[ignore = "reads sec.gov, no key"]
fn edgar() {
    leg(&EDGAR);
}

#[test]
#[ignore = "reads Cboe's daily history, no key"]
fn cboe() {
    leg(&CBOE);
}

#[test]
#[ignore = "links the Massive key and reads 5 times a minute"]
fn massive() {
    leg(&MASSIVE);
}

#[test]
#[ignore = "links the FRED key"]
fn fred() {
    leg(&FRED);
}

/// SEC asks a contact of every client; the plugin keeps the one it finds in
/// `<home>/edgar-agent`, so the leg's is a random address at a reserved
/// domain, never a person's.
fn edgar_contact(home: &Path) {
    let id = taji_types::ids::mint("contact").simple().to_string();
    std::fs::create_dir_all(home).unwrap();
    std::fs::write(
        home.join("edgar-agent"),
        format!("Taji {}@taji.is", &id[..16]),
    )
    .unwrap();
}

fn cell(vendor: &Vendor, step: &str, outcome: &str) {
    taji_live::note(&format!("CELL {} {step} {outcome}", vendor.id));
}

fn leg(vendor: &Vendor) {
    let mut link = match vendor.kind {
        Kind::Paper => json!({"venue": vendor.id, "env": "paper"}),
        Kind::Oauth => json!({"venue": vendor.id}),
        Kind::Data => json!({"provider": vendor.id}),
    };
    for (field, name) in vendor.keys {
        let Some(value) = taji_live::env::secret(name) else {
            taji_live::note(&format!("CELL {} SKIP no {name}", vendor.id));
            return;
        };
        link[*field] = json!(value);
    }

    let root = tempfile::tempdir().unwrap();
    if let Some(prepare) = vendor.prepare {
        prepare(&root.path().join("home"));
    }
    if matches!(vendor.kind, Kind::Data) {
        // The harness's default turns every keyless source off; only the vendor's own leg wants it.
        std::fs::create_dir_all(root.path().join("state")).unwrap();
        std::fs::write(
            root.path().join("state/settings.json"),
            kernel::data_settings(&[vendor.id]),
        )
        .unwrap();
    }
    let kernel = Kernel::boot(
        env!("CARGO_BIN_EXE_taji").as_ref(),
        root,
        |command| {
            command.env_remove("TAJI_PLUGINS");
        },
        |kernel| {
            kernel
                .ask("GET", "/read/link", "")
                .is_some_and(|(code, body)| {
                    code == 200 && String::from_utf8_lossy(&body).contains(r#""bound":true"#)
                })
        },
    );

    if !vendor.keys.is_empty() {
        let (code, _) = json(&kernel, "POST", "/verb/link/vault/mint", "{}");
        assert_eq!(code, 200, "vault/mint");
        let verb = match vendor.kind {
            Kind::Paper => "venue/link",
            Kind::Oauth => "venue/oauth",
            Kind::Data => "data/link",
        };
        let (code, said) = json(
            &kernel,
            "POST",
            &format!("/verb/link/{verb}"),
            &link.to_string(),
        );
        if code != 200 {
            let word = said["error"].as_str().unwrap_or("unanswered");
            cell(vendor, "link", &format!("FAIL {word}"));
            panic!("{verb}: {code} {word}");
        }
    }
    match vendor.kind {
        Kind::Paper | Kind::Oauth => paper_steps(&kernel, vendor),
        Kind::Data => {
            if !vendor.keys.is_empty() {
                cell(vendor, "link", "PASS");
            }
            for read in vendor.reads {
                std::thread::sleep(Duration::from_secs(vendor.pace));
                answer(&kernel, vendor, read);
                cell(vendor, read.step, "PASS");
            }
        }
    }
}

fn paper_steps(kernel: &Kernel, vendor: &Vendor) {
    let account = paper_row(kernel, vendor);
    cell(vendor, "link", "PASS");

    let last = last_close(kernel, vendor);
    cell(vendor, "bars", "PASS");

    if taji_live::rth() {
        quote_frame(kernel, vendor);
        cell(vendor, "quotes", "PASS");
    } else {
        cell(vendor, "quotes", "SKIP closed");
    }

    let Some(account) = account else {
        cell(vendor, "account", "SKIP no_sim_account");
        if vendor.orders {
            cell(vendor, "order", "SKIP no_sim_account");
        }
        return;
    };
    let (code, said) = json(
        kernel,
        "GET",
        &format!("/read/trading/{account}/account"),
        "",
    );
    assert_eq!(code, 200, "account: {}", said["error"]);
    assert!(said["positions"].is_array(), "account: no positions");
    cell(vendor, "account", "PASS");

    if vendor.orders && (vendor.rests_closed || taji_live::rth()) {
        rest_and_cancel(kernel, &account, last);
        cell(vendor, "order", "PASS");
    } else if vendor.orders {
        cell(vendor, "order", "SKIP closed");
    }
}

/// `read`'s path with its dates filled in, `provider=` the vendor's, the
/// kernel's answer 200 and each check held of its rows.
fn answer(kernel: &Kernel, vendor: &Vendor, read: &Read) {
    let today = taji_types::clock::now()
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .date();
    let ago = |days| today.checked_sub(jiff::Span::new().days(days)).unwrap();
    let next = today.checked_add(jiff::Span::new().months(3)).unwrap();
    let code = ["H", "M", "U", "Z"][usize::from(next.month().unsigned_abs() - 1) / 3];
    let path = read
        .path
        .replace("{es}", &format!("ES{code}{:02}", next.year() % 100))
        .replace("{today}", &today.to_string())
        .replace("{tomorrow}", &today.tomorrow().unwrap().to_string())
        .replace("{d10}", &ago(10).to_string())
        .replace("{d30}", &ago(30).to_string());
    let path = format!("{path}&provider={}", vendor.id);
    let (code, body) = kernel.ask("GET", &path, "").expect("the kernel answers");
    assert_eq!(
        code,
        200,
        "{} {}: {}",
        vendor.id,
        read.step,
        String::from_utf8_lossy(&body)
    );
    let reader = arrow::ipc::reader::StreamReader::try_new(body.as_slice(), None).unwrap();
    let mut rows: Vec<HashMap<String, String>> = Vec::new();
    for batch in reader.flatten() {
        for i in 0..batch.num_rows() {
            rows.push(
                batch
                    .schema()
                    .fields()
                    .iter()
                    .zip(batch.columns())
                    .map(|(field, array)| {
                        (
                            field.name().clone(),
                            array_value_to_string(array, i).unwrap(),
                        )
                    })
                    .collect(),
            );
        }
    }
    let step = read.step;
    for check in read.checks {
        match *check {
            Check::Rows => assert!(!rows.is_empty(), "{step}: no rows"),
            Check::Ordered(column) => assert!(
                rows.windows(2)
                    .all(|w| order(&w[0][column], &w[1][column]).is_le()),
                "{step}: {column} out of order"
            ),
            Check::Newest(column) => assert!(
                rows.windows(2)
                    .all(|w| order(&w[0][column], &w[1][column]).is_ge()),
                "{step}: {column} out of order"
            ),
            Check::Is(column, text) => assert!(
                rows.iter().all(|row| row[column] == text),
                "{step}: a row's {column} is not {text}"
            ),
            Check::Has(column, text) => assert!(
                rows.iter().any(|row| row[column].contains(text)),
                "{step}: no row's {column} has {text}"
            ),
        }
    }
}

/// Numbers by value, else text (the ISO instants and dates the answers print sort as text).
fn order(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(a), Ok(b)) => a.total_cmp(&b),
        _ => a.cmp(b),
    }
}

fn json(kernel: &Kernel, method: &str, path: &str, body: &str) -> (u16, Value) {
    let (code, body) = kernel.ask(method, path, body).expect("the kernel answers");
    (code, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

/// `path`'s 200 answer once `done` holds of it, within [`HANG`].
fn until(kernel: &Kernel, path: &str, what: &str, done: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + HANG;
    loop {
        let (code, said) = json(kernel, "GET", path, "");
        if code == 200 && done(&said) {
            return said;
        }
        assert!(
            Instant::now() < deadline,
            "{what} within {HANG:?} (last {code})"
        );
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// A bound `/read/link` row of the vendor reading `live: false` that trades
/// equity, once no row is connecting; `None` when the vendor lists no
/// `live: false` row at all.
fn paper_row(kernel: &Kernel, vendor: &Vendor) -> Option<String> {
    let link = until(kernel, "/read/link", "no row connecting", |link| {
        link["accounts"]
            .as_array()
            .is_some_and(|rows| rows.iter().all(|row| row["state"] != "connecting"))
    });
    let paper: Vec<&Value> = link["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["brokerage"] == vendor.id && row["live"] == false)
        .collect();
    if paper.is_empty() {
        return None;
    }
    let row = paper
        .iter()
        .find(|row| {
            row["bound"] == true
                && row["classes"]
                    .as_array()
                    .is_some_and(|classes| classes.contains(&json!("equity")))
        })
        .unwrap_or_else(|| panic!("no bound paper row of {} trades equity", vendor.id));
    Some(row["id"].as_str().unwrap().to_string())
}

/// The vendor's daily bars of [`SYMBOL`] over the last ten days: the newest close.
fn last_close(kernel: &Kernel, vendor: &Vendor) -> Decimal {
    let today = taji_types::clock::now()
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .date();
    let from = today.checked_sub(jiff::Span::new().days(10)).unwrap();
    let to = today.tomorrow().unwrap();
    let path = format!(
        "/get/bars?symbols=equity:{SYMBOL}&timeframe=D&from={from}&to={to}&provider={}",
        vendor.id
    );
    let (code, body) = kernel.ask("GET", &path, "").expect("get/bars answers");
    assert_eq!(code, 200, "{path}: {}", String::from_utf8_lossy(&body));
    let reader = arrow::ipc::reader::StreamReader::try_new(body.as_slice(), None).unwrap();
    let mut last = None;
    for batch in reader.flatten() {
        let closes = batch.column_by_name("close").unwrap();
        let closes = closes.as_any().downcast_ref::<Decimal128Array>().unwrap();
        if !closes.is_empty() {
            last = Some(closes.value_as_string(closes.len() - 1).parse().unwrap());
        }
    }
    let last: Decimal = last.expect("a daily bar");
    assert!(last > Decimal::ZERO, "close {last}");
    last
}

/// One `quotes` frame of [`SYMBOL`] carrying rows, off `/ws/market`.
fn quote_frame(kernel: &Kernel, vendor: &Vendor) {
    let ask = format!("ws://127.0.0.1:{}/ws/market", kernel.port)
        .into_client_request()
        .unwrap();
    let tcp = TcpStream::connect(("127.0.0.1", kernel.port)).unwrap();
    tcp.set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    let (mut socket, _) = tungstenite::client(ask, tcp).unwrap();
    for ask in [
        json!({"type": "auth", "token": kernel.token}),
        json!({"type": "stream", "id": "quotes", "product": "quotes",
            "symbols": [format!("equity:{SYMBOL}")], "session": "regular", "provider": vendor.id}),
    ] {
        socket.send(Message::text(ask.to_string())).unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        assert!(Instant::now() < deadline, "no quote frame in 60 s");
        match socket.read() {
            Ok(Message::Binary(bytes)) => {
                let n = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
                let header: Value = serde_json::from_slice(&bytes[4..4 + n]).unwrap();
                assert_ne!(header["type"], "error", "quotes: {}", header["error"]);
                let arrow = &bytes[4 + n..];
                if header["type"] == "rows" && header["id"] == "quotes" && !arrow.is_empty() {
                    let mut reader =
                        arrow::ipc::reader::StreamReader::try_new(arrow, None).unwrap();
                    if reader.next().unwrap().unwrap().num_rows() > 0 {
                        return;
                    }
                }
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => panic!("quotes: the socket broke: {e}"),
        }
    }
}

/// Cancels its order however the leg ends.
struct Resting<'a> {
    kernel: &'a Kernel,
    cancel: String,
    sent: bool,
}

impl Resting<'_> {
    fn cancel(&mut self) -> u16 {
        self.sent = true;
        json(self.kernel, "POST", &self.cancel, "{}").0
    }
}

impl Drop for Resting<'_> {
    fn drop(&mut self) {
        if !self.sent {
            self.cancel();
        }
    }
}

/// One [`SYMBOL`] limit buy, Day, at half of `last` on `account`; read
/// working, cancelled, and read gone from `orders?working=1`.
fn rest_and_cancel(kernel: &Kernel, account: &str, last: Decimal) {
    let limit = (last / Decimal::TWO)
        .round_dp_with_strategy(2, RoundingStrategy::ToZero)
        .to_string();
    let entry = json!({"Limit": limit});
    let orders = format!("/read/trading/{account}/orders");
    let working = format!("{orders}?working=1");
    let ids = |said: &Value| -> Vec<String> {
        said["rows"]
            .as_array()
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| row["intent_id"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    let before = ids(&until(kernel, &orders, "orders", |_| true));

    let (_, link) = json(kernel, "GET", "/read/link", "");
    assert!(
        link["accounts"].as_array().is_some_and(|rows| rows
            .iter()
            .any(|row| row["id"] == account && row["live"] == false)),
        "the order's account reads live: false"
    );

    let place = json!({
        "kind": {"Order": {"instrument": {"Equity": {"symbol": SYMBOL}},
            "side": "Buy", "qty": "1", "entry": entry, "tif": "Day"}},
        "account": account, "live": false, "ref_price": limit,
    });
    let (code, said) = json(
        kernel,
        "POST",
        "/verb/trading/orders/equity/place",
        &place.to_string(),
    );
    assert_eq!(code, 202, "place: {}", said["error"]);

    // The place answers no id: the new row that sends this entry.
    let new = |said: &Value| {
        said["rows"].as_array().and_then(|rows| {
            rows.iter()
                .find(|row| {
                    row["intent"]["kind"]["Order"]["entry"] == entry
                        && row["intent_id"]
                            .as_str()
                            .is_some_and(|id| !before.iter().any(|b| b == id))
                })
                .and_then(|row| row["intent_id"].as_str().map(str::to_string))
        })
    };
    let id = new(&until(kernel, &orders, "the placed row", |said| {
        new(said).is_some()
    }))
    .unwrap();
    let mut resting = Resting {
        kernel,
        cancel: format!("/verb/trading/{account}/orders/{id}/cancel"),
        sent: false,
    };
    until(kernel, &working, "the order working", |said| {
        ids(said).contains(&id)
    });
    assert_eq!(resting.cancel(), 202, "cancel");
    until(kernel, &working, "the order gone from working", |said| {
        !ids(said).contains(&id)
    });
}
