//! A report the user's agent files: their words, the agent's diagnosis
//! labelled as its own, and the kernel's evidence, written to
//! `<state dir>/reports/<id>/` and sent only by `report/send`, the user's yes
//! through their agent: one ustar tar to the site the `report_url` setting names, scanned first for
//! anything secret, its receipt kept in `sent.json`. `report.json` holds
//! the words and the facts the kernel knows (version, OS, install id, the
//! linked handles with `bound` and `reason`, when this kernel took
//! `taji.lock`), beside the last 2,000 lines of `taji.log`, `taji.log.1` (the
//! run before, a crash's), `ui.log` and `window.log` and the Desk's tree under `tree/`,
//! written by the snapshot's own writer without its trading ([`recorded`]): no
//! position, balance or order, though a log line can name an order. Never this
//! run's `local` or `agent` token, the vault or an account record beyond its handle.

use crate::wire::Code;
use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::{Value, json};
use taji_types::DeskId;

use crate::wire::{Reply, Request};

/// Under the state dir, one directory per report.
const REPORTS: &str = "reports";

/// 16 random bytes, hex, minted on first need and never rewritten.
const INSTALL_ID: &str = "install-id";

/// The logs a report carries the tail of: the kernel's (`kernel.rs`
/// `init_log`, which rotates the last run's to `taji.log.1`), `ui.log`
/// (`exit_trace`) and the Electron window's stderr (`window.log`).
const LOGS: [&str; 4] = ["taji.log", "taji.log.1", "ui.log", "window.log"];

/// The lines of each log a report keeps.
const TAIL_LINES: usize = 2_000;

/// A report directory past this is refused rather than trimmed.
const CAP_BYTES: u64 = 8 * 1024 * 1024;

/// The user's words and the agent's diagnosis of a problem or a wish.
#[derive(Debug, Clone, PartialEq, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Report {
    /// Whether the report is a problem or a wish.
    pub kind: ReportKind,
    /// The user's own words, verbatim; blank is 400.
    pub words: String,
    /// The agent's diagnosis, labelled as its own in the report.
    #[serde(default)]
    pub diagnosis: Option<String>,
    /// The Desk `tree/` is of, by its id on `GET /read/desks`; else the active one.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub desk_id: Option<DeskId>,
}

/// What a report is.
#[derive(
    Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum ReportKind {
    Issue,
    Suggestion,
}

/// A report as its `report.json` holds it, which every upload carries first.
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct ReportFile {
    /// The report's id, its directory's name: the time it was written and three random bytes.
    pub id: String,
    pub kind: ReportKind,
    /// When it was written, RFC 3339 UTC to the millisecond.
    pub at_utc: String,
    /// The user's own words, verbatim.
    pub words: String,
    /// The agent's diagnosis, `null` with none.
    pub diagnosis: Option<String>,
    /// The kernel's version.
    pub version: String,
    /// The operating system and architecture.
    pub os: String,
    /// This install's id, minted on first need and never rewritten.
    pub install_id: String,
    /// The Desk `tree/` is of, `null` with none.
    pub desk_id: Option<String>,
    /// Each linked account's handle, whether it is bound and why not, never a secret.
    pub accounts: Vec<ReportAccount>,
    /// When this process took `taji.lock`, `null` before it has.
    pub booted_at: Option<String>,
}

/// One linked account as a report names it.
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct ReportAccount {
    /// The account's handle, `<venue>_<paper|live>_<last four>` (`taji_sim` for the in-process book).
    pub handle: String,
    /// Whether the account's state is `bound`.
    pub bound: bool,
    /// Why it is not bound, `null` while it is.
    pub reason: Option<String>,
}

/// Whether a report went to the site: its `sent.json`, `null` for both until it did.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Sent {
    /// When the site took it, RFC 3339 UTC to the millisecond.
    pub sent_at: Option<String>,
    /// The site's receipt.
    pub receipt: Option<String>,
}

/// What `report/send` answers once the site took the report.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Delivered {
    /// The report's id.
    pub id: String,
    /// When the site took it, RFC 3339 UTC to the millisecond.
    pub sent_at: String,
    /// The site's receipt, as `sent.json` now holds it.
    pub receipt: String,
}

/// One report as read: its `report.json` and whether it was sent.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct ReportRecord {
    #[serde(flatten)]
    pub report: ReportFile,
    #[serde(flatten)]
    pub sent: Sent,
}

/// One row of the report list.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct ReportEntry {
    /// The report's id, its directory's name.
    pub id: String,
    pub kind: ReportKind,
    /// When it was written, Unix seconds.
    pub at_utc: i64,
    /// What its directory holds.
    pub bytes: u64,
    /// When the site took it, `null` until `report/send` lands it.
    pub sent_at: Option<String>,
    /// The site's receipt, `null` until `report/send` lands it.
    pub receipt: Option<String>,
}

/// Every report under the state dir, newest first, `[]` with none.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Reports(pub Vec<ReportEntry>);

/// `report/write`'s body, its words checked: 400 for a body that is not as
/// [`Report`] says, or blank `words`.
///
/// # Errors
/// The 400 naming the word at fault.
pub fn asked(body: &[u8]) -> Result<Report, Reply> {
    let report: Report = crate::wire::answers::ask(body)?;
    if report.words.trim().is_empty() {
        return Err(Reply::refusal(
            Code::BadAsk,
            "words are the user's own, and not blank",
        ));
    }
    Ok(report)
}

/// A report written.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct ReportWritten {
    /// `<at_utc>-<6 hex>`, the directory's name under `reports/`.
    pub id: String,
    /// The directory, absolute.
    pub path: String,
    /// Its size in bytes.
    pub bytes: u64,
    /// What it holds, relative to `path`, `report.json` first.
    pub files: Vec<String>,
}

/// Write the report stamped `at`: `report.json`, the logs' tails, and
/// `snapshot`'s files under `tree/` (it is handed that directory and answers
/// what it wrote, nothing for no Desk). `desk` is the Desk the tree is of;
/// `link` the root's `link` node, of which only each account's handle,
/// `bound` and `reason` are kept.
///
/// # Errors
/// 413 `too_large` when the directory would pass 8 MB; 500 `io` the
/// filesystem's own words.
/// Either way the directory is removed again.
pub fn write(
    state: &Path,
    at: std::time::SystemTime,
    ask: &Report,
    desk: Option<DeskId>,
    link: &Value,
    snapshot: impl FnOnce(&Path) -> io::Result<Vec<String>>,
) -> Result<ReportWritten, Reply> {
    let at = chrono::DateTime::<chrono::Utc>::from(at);
    // No colon: a directory name on every OS. Milliseconds, so two reports
    // in one second still list in the order they were written.
    let id = format!("{}-{}", at.format("%Y%m%dT%H%M%S%.3fZ"), random_hex::<3>());
    let dir = state.join(REPORTS).join(&id);
    let refused = |e: io::Error| Reply::refusal(Code::Io, format!("{}: {e}", dir.display()));
    fs::create_dir_all(state.join(REPORTS)).map_err(refused)?;
    fs::create_dir(&dir).map_err(refused)?;
    let report = crate::wire::to_wire(ReportFile {
        id: id.clone(),
        kind: ask.kind,
        at_utc: at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        words: ask.words.clone(),
        diagnosis: ask.diagnosis.clone(),
        version: crate::VERSION.to_string(),
        os: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        install_id: install_id(state).map_err(refused)?,
        desk_id: desk.map(|desk| desk.to_string()),
        accounts: accounts(link),
        booted_at: crate::instance::booted_at().map(str::to_string),
    });
    let filled = fill(state, &dir, &report, snapshot)
        .map_err(refused)
        .and_then(|files| {
            let bytes = files
                .iter()
                .map(|file| fs::metadata(dir.join(file)).map_or(0, |meta| meta.len()))
                .sum::<u64>();
            if bytes > CAP_BYTES {
                return Err(Reply::refusal(
                    Code::TooLarge,
                    format!("the report would be {bytes} bytes, over 8 MB"),
                ));
            }
            Ok(ReportWritten {
                id: id.clone(),
                path: dir.display().to_string(),
                bytes,
                files,
            })
        });
    if filled.is_err() {
        let _ = fs::remove_dir_all(&dir);
    }
    filled
}

/// `tree` as a report holds it: no `trading.json`, and no order's or position's line on a chart.
///
/// # Errors
/// Whatever the filesystem answered.
pub fn recorded(tree: crate::tree::Tree, dir: &Path) -> io::Result<Vec<String>> {
    tree.with_trading_objects(&std::collections::HashMap::new())
        .write(dir, None)
}

/// The files of one report, `dir`-relative, `report.json` first.
fn fill(
    state: &Path,
    dir: &Path,
    report: &Value,
    snapshot: impl FnOnce(&Path) -> io::Result<Vec<String>>,
) -> io::Result<Vec<String>> {
    let mut files = vec!["report.json".to_string()];
    fs::write(dir.join("report.json"), pretty(report))?;
    for log in LOGS {
        if let Some(text) = tail(&state.join(log), TAIL_LINES) {
            // A log an earlier release wrote may hold a full number.
            fs::write(
                dir.join(log),
                taji_brokerage::number::masked(&text).as_ref(),
            )?;
            files.push(log.to_string());
        }
    }
    files.extend(
        snapshot(&dir.join("tree"))?
            .into_iter()
            .map(|file| format!("tree/{file}")),
    );
    Ok(files)
}

/// Each account row of the root's `link` as its handle, `bound` and `reason`
/// alone.
fn accounts(link: &Value) -> Vec<ReportAccount> {
    link["accounts"].as_array().map_or_else(Vec::new, |rows| {
        rows.iter()
            .map(|row| ReportAccount {
                handle: row["id"].as_str().unwrap_or_default().to_string(),
                bound: row["bound"].as_bool().unwrap_or_default(),
                reason: row["reason"].as_str().map(str::to_string),
            })
            .collect()
    })
}

/// `GET /read/reports`, `GET /read/reports/<id>` and `POST
/// /verb/report/send`, answered on the connection thread off the state dir;
/// `None` for every other request.
pub fn intercept(request: &Request, state: &Path) -> Option<Reply> {
    if request.method == "POST" && request.path == "/verb/report/send" {
        return Some(send(state, &request.body, |name| std::env::var(name).ok()));
    }
    if request.method != "GET" {
        return None;
    }
    let reports = state.join(REPORTS);
    if request.path == "/read/reports" {
        return Some(Reply::of(200, &list(&reports)));
    }
    let id = request.path.strip_prefix("/read/reports/")?;
    Some(read(&reports, id).map_or_else(
        || Reply::refusal(Code::Report, "no report"),
        |report| {
            let sent = sent(&reports.join(id));
            Reply::of(200, &ReportRecord { report, sent })
        },
    ))
}

/// The report to send off the machine.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sending {
    /// The report's id, as `GET /read/reports` serves it.
    pub id: String,
}

/// `report/send {id}`: tar the report, scan it, and post it to the
/// `report_url` setting, recording the receipt in `sent.json`.
/// `var` reads the environment. 403 `reports_off` under `TAJI_NO_REPORT=1`
/// before anything is read; 400 for a body that names no id; 404 for an id
/// that is not a report; 409 `sent` naming the receipt of one already sent;
/// 409 `report_url` when the setting names no site, before anything is read;
/// 409 `holds_secret` naming the file and the rule (and the field, for a JSON
/// field), never the value; 500 `io` the filesystem's words; 502 `send_failed`
/// with the site's refusal word or the transport's words as `reason`, and the report's path. Every
/// failure leaves the directory as it was.
fn send(state: &Path, body: &[u8], var: impl Fn(&str) -> Option<String>) -> Reply {
    if var("TAJI_NO_REPORT").as_deref() == Some("1") {
        return Reply::refusal(
            Code::ReportsOff,
            "TAJI_NO_REPORT=1: this Taji sends no report",
        );
    }
    let Sending { id } = match crate::wire::answers::ask(body) {
        Ok(sending) => sending,
        Err(refused) => return refused,
    };
    let reports = state.join(REPORTS);
    let Some(report) = read(&reports, &id) else {
        return Reply::refusal(Code::Report, "no report");
    };
    let dir = reports.join(&id);
    let held = sent(&dir);
    if held.receipt.is_some() {
        return Reply::refusal_with(
            Code::Sent,
            "this report is already sent",
            json!({ "receipt": held.receipt, "sent_at": held.sent_at }),
        );
    }
    let Some(url) = crate::wire::settings::string_in(state, SETTING).filter(|url| !url.is_empty())
    else {
        return Reply::refusal(
            Code::ReportUrl,
            format!("the setting {SETTING} names no site to send a report to"),
        );
    };
    let refused = |e: io::Error| Reply::refusal(Code::Io, format!("{}: {e}", dir.display()));
    let files = match bundled(&dir) {
        Ok(files) => files,
        Err(e) => return refused(e),
    };
    let read = |file: &str| fs::read_to_string(state.join(file)).unwrap_or_default();
    let (local, agent) = (read("wire-token"), read("agent-token"));
    let numbers = taji_brokerage::number::known();
    let mut held = vec![("wire_token", local.trim()), ("agent_token", agent.trim())];
    held.extend(numbers.iter().map(|n| ("account_number", n.as_str())));
    match scan(&dir, &files, &held) {
        Ok(None) => {}
        Ok(Some(found)) => return found.answer(),
        Err(e) => return refused(e),
    }
    let tar = match tar(&dir, &files) {
        Ok(tar) => tar,
        Err(e) => return refused(e),
    };
    // The report's own version and install id: the site holds the headers to
    // `report.json`, so a report written before an update still sends.
    match post(&url, &report.version, &report.install_id, tar) {
        Ok(receipt) => {
            let sent_at = chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let record = crate::wire::to_wire(Sent {
                sent_at: Some(sent_at.clone()),
                receipt: Some(receipt.clone()),
            });
            if let Err(e) = fs::write(dir.join(SENT), pretty(&record)) {
                log::warn!("report: {id} sent as {receipt}, but {SENT} did not write ({e})");
            }
            log::info!("report: {id} sent, receipt {receipt}");
            Reply::of(
                200,
                &Delivered {
                    id,
                    sent_at,
                    receipt,
                },
            )
        }
        Err((error, status)) => {
            log::info!("report: {id} not sent ({error})");
            Reply::refusal_with(
                Code::SendFailed,
                error,
                json!({ "status": status, "path": dir.display().to_string() }),
            )
        }
    }
}

/// The setting that names the site a report is posted to.
pub(crate) const SETTING: &str = "report_url";

/// A post that has not answered by then has failed.
const SEND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Beside a sent report, `{sent_at, receipt}`; written after the tar is built,
/// so it is never in an upload.
const SENT: &str = "sent.json";

/// A report's `sent.json`, both members null when unsent.
fn sent(dir: &Path) -> Sent {
    fs::read(dir.join(SENT))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Post `tar`, answering the site's receipt, or its refusal word (or the
/// transport's words) with its status (`None` when it never answered).
fn post(
    url: &str,
    version: &str,
    install: &str,
    tar: Vec<u8>,
) -> Result<String, (String, Option<u16>)> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| (format!("no runtime for the send: {e}"), None))?;
    runtime.block_on(async {
        let client = reqwest::Client::builder()
            .timeout(SEND_TIMEOUT)
            .build()
            .map_err(|e| (e.to_string(), None))?;
        let response = client
            .post(url)
            .header("content-type", "application/x-tar")
            .header("x-taji-version", version)
            .header("x-taji-install", install)
            .body(tar)
            .send()
            .await
            .map_err(|e| (e.to_string(), None))?;
        let status = response.status().as_u16();
        let answer: Value = response.json().await.unwrap_or_default();
        match (status, answer["receipt"].as_str(), answer["error"].as_str()) {
            (200, Some(receipt), _) => Ok(receipt.to_string()),
            (_, _, Some(word)) => Err((word.to_string(), Some(status))),
            _ => Err((
                format!("the site answered {status} with no receipt"),
                Some(status),
            )),
        }
    })
}

/// Every file under `dir`, `/`-separated and `dir`-relative, `report.json`
/// first and the rest in name order; `sent.json` is never one of them.
fn bundled(dir: &Path) -> io::Result<Vec<String>> {
    fn walk(dir: &Path, at: &str, out: &mut Vec<String>) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = if at.is_empty() {
                name
            } else {
                format!("{at}/{name}")
            };
            let kind = entry.file_type()?;
            if kind.is_dir() {
                walk(&entry.path(), &path, out)?;
            } else if kind.is_file() && path != SENT {
                out.push(path);
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(dir, "", &mut files)?;
    files.sort_by_key(|file| (file != "report.json", file.clone()));
    Ok(files)
}

/// The names a secret goes by: a JSON field whose key holds one of them is
/// read as a secret. `scripts/secret_scan.sh`'s `names=` line is the same
/// pattern (a test holds them equal).
pub const SECRET_NAMES: &str = "KEY|SECRET|TOKEN|PASSWORD";

/// A value under this many characters is too common to mean a leak: the
/// floor `secret_scan.sh` takes too. It is what lets an honest `key`
/// (an adapter panel's identity, `VIX`) through.
const SECRET_FLOOR: usize = 12;

/// What the scan found: the file, the rule, and the JSON field it was in.
struct Found {
    file: String,
    rule: &'static str,
    field: Option<String>,
}

impl Found {
    fn answer(&self) -> Reply {
        Reply::refusal_with(
            Code::HoldsSecret,
            format!("{} holds a secret ({})", self.file, self.rule),
            json!({ "file": self.file, "rule": self.rule, "field": self.field }),
        )
    }
}

/// The send's refusal rule, over every file in order: `vault` or
/// `account_record` for a file that is one by name; each of `held`'s rules
/// (`wire_token` and `agent_token` this run's `local` and `agent` tokens,
/// `account_number` each account number this run's venues listed) for its
/// value anywhere in a file; in a `.json` or `.jsonl` file,
/// `secret_field` for a text field named like a secret holding a value of
/// [`SECRET_FLOOR`] characters or more, and `account_number` for an account
/// field holding five digits in a row, which only a venue's own number does
/// (a handle carries the last four, a masked number `****1234`).
fn scan(dir: &Path, files: &[String], held: &[(&'static str, &str)]) -> io::Result<Option<Found>> {
    for file in files {
        let found = |rule, field: Option<&str>| {
            Some(Found {
                file: file.clone(),
                rule,
                field: field.map(str::to_string),
            })
        };
        let parts: Vec<&str> = file.split('/').collect();
        let name = parts.last().copied().unwrap_or_default();
        if parts.contains(&"secrets") || name.ends_with(".taji") {
            return Ok(found("vault", None));
        }
        if parts[..parts.len() - 1].contains(&"accounts") {
            return Ok(found("account_record", None));
        }
        let bytes = fs::read(dir.join(file))?;
        for &(rule, word) in held {
            if !word.is_empty() && bytes.windows(word.len()).any(|w| w == word.as_bytes()) {
                return Ok(found(rule, None));
            }
        }
        if !(name.ends_with(".json") || name.ends_with(".jsonl")) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        let values: Vec<Value> = match serde_json::from_str(&text) {
            Ok(value) => vec![value],
            Err(_) => text
                .lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect(),
        };
        for value in &values {
            if let Some((field, rule)) = fielded(value) {
                return Ok(found(rule, Some(&field)));
            }
        }
    }
    Ok(None)
}

/// The first field of `value`, at any depth, that the scan refuses, with its
/// rule.
fn fielded(value: &Value) -> Option<(String, &'static str)> {
    match value {
        Value::Object(fields) => fields.iter().find_map(|(key, value)| {
            let text = match value {
                Value::String(text) => Some(text.clone()),
                Value::Number(number) => Some(number.to_string()),
                _ => None,
            };
            if let Some(text) = text {
                let upper = key.to_ascii_uppercase();
                if value.is_string()
                    && text.chars().count() >= SECRET_FLOOR
                    && SECRET_NAMES.split('|').any(|name| upper.contains(name))
                {
                    return Some((key.clone(), "secret_field"));
                }
                let bare: String = key
                    .chars()
                    .filter(char::is_ascii_alphanumeric)
                    .collect::<String>()
                    .to_ascii_lowercase();
                let account = matches!(
                    bare.as_str(),
                    "account"
                        | "accountid"
                        | "accountnumber"
                        | "accountno"
                        | "acctid"
                        | "acctnumber"
                );
                if account && digits_in_a_row(&text) >= 5 {
                    return Some((key.clone(), "account_number"));
                }
            }
            fielded(value)
        }),
        Value::Array(values) => values.iter().find_map(fielded),
        _ => None,
    }
}

/// The longest run of ASCII digits in `text`.
fn digits_in_a_row(text: &str) -> usize {
    text.split(|c: char| !c.is_ascii_digit())
        .map(str::len)
        .max()
        .unwrap_or(0)
}

/// `files` under `dir` as a plain ustar archive, in order, each a regular
/// file whose whole name fits the 100-byte name field (the prefix left
/// empty), then the two zero blocks that end it.
fn tar(dir: &Path, files: &[String]) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    for file in files {
        let bytes = fs::read(dir.join(file))?;
        if file.len() > 100 {
            return Err(io::Error::other(format!(
                "{file}: a name past ustar's 100 bytes"
            )));
        }
        let mut header = [0u8; 512];
        let mut put = |at: usize, field: &[u8]| header[at..at + field.len()].copy_from_slice(field);
        put(0, file.as_bytes());
        put(100, b"0000644\0");
        put(108, b"0000000\0");
        put(116, b"0000000\0");
        put(124, format!("{:011o}\0", bytes.len()).as_bytes());
        put(
            136,
            format!(
                "{:011o}\0",
                chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
                    .timestamp()
                    .max(0)
            )
            .as_bytes(),
        );
        put(148, b"        ");
        put(156, b"0");
        put(257, b"ustar\0");
        put(263, b"00");
        let sum: u32 = header.iter().map(|b| u32::from(*b)).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(&bytes);
        out.resize(out.len().div_ceil(512) * 512, 0);
    }
    out.resize(out.len() + 1024, 0);
    Ok(out)
}

/// Every report, newest first.
fn list(reports: &Path) -> Reports {
    let mut rows: Vec<ReportEntry> = fs::read_dir(reports)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter_map(|entry| {
                    let id = entry.file_name().into_string().ok()?;
                    let report = read(reports, &id)?;
                    let at = chrono::DateTime::parse_from_rfc3339(&report.at_utc).ok()?;
                    let held = sent(&entry.path());
                    Some(ReportEntry {
                        id,
                        kind: report.kind,
                        at_utc: at.timestamp(),
                        bytes: size(&entry.path()),
                        sent_at: held.sent_at,
                        receipt: held.receipt,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    // An id opens with its millisecond, which `at_utc` drops.
    rows.sort_by(|a, b| b.id.cmp(&a.id));
    Reports(rows)
}

/// One report's `report.json`; `None` for an id that is not one. Anything but
/// letters, digits, dots and dashes, or a leading dot (`..`), is refused
/// before it reaches the disk.
fn read(reports: &Path, id: &str) -> Option<ReportFile> {
    if id.is_empty()
        || id.starts_with('.')
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    {
        return None;
    }
    serde_json::from_slice(&fs::read(reports.join(id).join("report.json")).ok()?).ok()
}

/// Every byte under `dir`.
fn size(dir: &Path) -> u64 {
    fs::read_dir(dir).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .map(|entry| match entry.file_type() {
                Ok(kind) if kind.is_dir() => size(&entry.path()),
                _ => entry.metadata().map_or(0, |meta| meta.len()),
            })
            .sum()
    })
}

/// This state dir's install id, minted into `<state dir>/install-id` on first
/// need and read back unchanged ever after.
///
/// # Errors
/// The filesystem's.
pub fn install_id(state: &Path) -> io::Result<String> {
    let path = state.join(INSTALL_ID);
    if let Ok(held) = fs::read_to_string(&path) {
        let held = held.trim();
        if held.len() == 32 && held.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(held.to_string());
        }
    }
    fs::create_dir_all(state)?;
    let minted = random_hex::<16>();
    fs::write(&path, &minted)?;
    Ok(minted)
}

/// `N` bytes off the OS's CSPRNG, lowercase hex.
fn random_hex<const N: usize>() -> String {
    let mut bytes = [0u8; N];
    rand::fill(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).expect("a report prints")
}

/// The last `lines` lines of the file at `path`, read backwards from its end
/// a chunk at a time, so a long log is never read whole; `None` when it is
/// not there.
fn tail(path: &Path, lines: usize) -> Option<String> {
    const CHUNK: u64 = 64 * 1024;
    let mut file = fs::File::open(path).ok()?;
    let mut at = file.metadata().ok()?.len();
    let mut held: Vec<u8> = Vec::new();
    let mut newlines = 0;
    // One newline past `lines` means the oldest kept line is whole.
    while at > 0 && newlines <= lines {
        let step = CHUNK.min(at);
        at -= step;
        let mut chunk = vec![0u8; usize::try_from(step).ok()?];
        file.seek(SeekFrom::Start(at)).ok()?;
        file.read_exact(&mut chunk).ok()?;
        newlines += chunk.iter().filter(|b| **b == b'\n').count();
        chunk.extend_from_slice(&held);
        held = chunk;
    }
    let text = String::from_utf8_lossy(&held);
    let kept: Vec<&str> = text.lines().collect();
    let kept = &kept[kept.len().saturating_sub(lines)..];
    let mut out = kept.join("\n");
    if !kept.is_empty() {
        out.push('\n');
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    /// [`write_at`] now.
    fn write(
        state: &Path,
        ask: &Report,
        desk: Option<DeskId>,
        link: &Value,
        snapshot: impl FnOnce(&Path) -> io::Result<Vec<String>>,
    ) -> Result<Value, Reply> {
        let now = taji_types::clock::system_now();
        write_at(state, now, ask, desk, link, snapshot)
    }

    /// [`super::write`], its answer as the wire prints it and held to the contract.
    fn write_at(
        state: &Path,
        at: std::time::SystemTime,
        ask: &Report,
        desk: Option<DeskId>,
        link: &Value,
        snapshot: impl FnOnce(&Path) -> io::Result<Vec<String>>,
    ) -> Result<Value, Reply> {
        let answer = crate::wire::to_wire(super::write(state, at, ask, desk, link, snapshot)?);
        let sent = json!({ "kind": ask.kind, "words": ask.words });
        crate::wire::answers::conforms(
            "POST",
            "/verb/report/write",
            &sent.to_string(),
            200,
            "application/json",
            &answer.to_string(),
        )
        .unwrap_or_else(|fault| panic!("{fault}"));
        Ok(answer)
    }

    fn ask(kind: &'static str, words: &str) -> Report {
        Report {
            kind: if kind == "issue" {
                ReportKind::Issue
            } else {
                ReportKind::Suggestion
            },
            words: words.to_string(),
            diagnosis: Some("the agent thinks the feed lapsed".into()),
            desk_id: None,
        }
    }

    /// The root's `link` as a bound and an unbound row read it, carrying the
    /// fields a report must drop.
    fn link() -> Value {
        json!({
            "vault": { "state": "unlocked" },
            "accounts": [
                { "id": "alpaca_paper_0000", "brokerage": "alpaca", "live": false, "alias": "alpaca paper",
                  "tail": "0000", "record": "alpaca", "linked_at": "2026-09-16T00:00:00Z", "arm": "paper",
                  "bound": true, "reason": null, "approved": true, "allocated_usd": "0" },
                { "id": "ibkr_live_0000", "brokerage": "ibkr", "live": true, "alias": "ibkr",
                  "tail": "0000", "record": "ibkr-live", "linked_at": "2026-09-17T00:00:00Z", "arm": "live",
                  "bound": false, "reason": "gateway not running", "approved": false, "allocated_usd": "5000" },
            ],
        })
    }

    /// A state dir as a booted kernel leaves it: the lock, the token, a log.
    fn booted() -> tempfile::TempDir {
        let state = tempfile::tempdir().unwrap();
        crate::instance::acquire(state.path()).unwrap();
        fs::write(state.path().join("wire-token"), TOKEN).unwrap();
        fs::write(state.path().join("taji.log"), "booted\nwire: listening\n").unwrap();
        fs::write(state.path().join("ui.log"), "window opened\n").unwrap();
        state
    }

    fn tree(dir: &Path) -> io::Result<Vec<String>> {
        crate::tree::tests::tree().write(dir, None)
    }

    fn get(state: &Path, path: &str) -> Reply {
        let request = Request {
            method: "GET".into(),
            path: path.into(),
            body: Vec::new(),
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            asked: None,
            pane: None,
        };
        let reply = intercept(&request, state).expect("a reports read is answered here");
        crate::wire::answers::conforms(
            "GET",
            path,
            "",
            reply.status,
            "application/json",
            &String::from_utf8_lossy(&reply.body),
        )
        .unwrap_or_else(|fault| panic!("{fault}"));
        reply
    }

    fn body(reply: &Reply) -> Value {
        serde_json::from_slice(&reply.body).unwrap()
    }

    #[test]
    fn a_report_on_a_fresh_state_dir_holds_its_files_and_every_field() {
        let state = booted();
        let desk = DeskId(taji_types::ids::mint("desk"));
        let answer = write(
            state.path(),
            &ask("issue", "the chart is blank"),
            Some(desk),
            &link(),
            tree,
        )
        .expect("the report writes");

        let id = answer["id"].as_str().unwrap();
        let dir = state.path().join("reports").join(id);
        assert_eq!(answer["path"], dir.display().to_string(), "{answer}");
        let files: Vec<&str> = answer["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f.as_str().unwrap())
            .collect();
        for file in [
            "report.json",
            "taji.log",
            "ui.log",
            "tree/layout.json",
            "tree/tree.json",
        ] {
            assert!(files.contains(&file), "{file} missing from {files:?}");
            assert!(dir.join(file).is_file(), "{file} not on disk");
        }
        assert_eq!(files[0], "report.json", "{files:?}");
        let on_disk: u64 = files
            .iter()
            .map(|f| fs::metadata(dir.join(f)).unwrap().len())
            .sum();
        assert_eq!(answer["bytes"], on_disk, "{answer}");
        // `<at_utc>-<6 hex>`, a directory name every OS takes.
        let (stamp, hex) = id.rsplit_once('-').unwrap();
        assert_eq!(hex.len(), 6, "{id}");
        assert!(hex.chars().all(|c| c.is_ascii_hexdigit()), "{id}");
        assert!(!id.contains(':') && stamp.ends_with('Z'), "{id}");

        let report: Value =
            serde_json::from_slice(&fs::read(dir.join("report.json")).unwrap()).unwrap();
        assert_eq!(report["id"], id);
        assert_eq!(report["kind"], "issue");
        assert!(
            chrono::DateTime::parse_from_rfc3339(report["at_utc"].as_str().unwrap()).is_ok(),
            "{report}"
        );
        assert_eq!(report["words"], "the chart is blank");
        assert_eq!(report["diagnosis"], "the agent thinks the feed lapsed");
        assert_eq!(report["version"], crate::VERSION);
        assert!(
            report["os"]
                .as_str()
                .unwrap()
                .starts_with(std::env::consts::OS),
            "{report}"
        );
        assert_eq!(report["install_id"], install_id(state.path()).unwrap());
        assert_eq!(report["desk_id"], desk.to_string());
        assert!(
            chrono::DateTime::parse_from_rfc3339(report["booted_at"].as_str().unwrap()).is_ok(),
            "{report}"
        );
        assert_eq!(
            report["accounts"],
            json!([
                { "handle": "alpaca_paper_0000", "bound": true, "reason": null },
                { "handle": "ibkr_live_0000", "bound": false, "reason": "gateway not running" },
            ]),
        );
        let text = fs::read_to_string(dir.join("report.json")).unwrap();
        assert!(!text.contains(TOKEN), "the wire token leaked: {text}");
        for field in [
            "\"tail\"",
            "\"record\"",
            "ibkr-live",
            "\"alias\"",
            "\"allocated_usd\"",
        ] {
            assert!(
                !text.contains(field),
                "{field} leaked past the handle: {text}"
            );
        }
        assert_eq!(
            fs::read_to_string(dir.join("taji.log")).unwrap(),
            "booted\nwire: listening\n"
        );
    }

    #[test]
    fn a_missing_log_is_absent_and_no_desk_writes_no_tree() {
        let state = tempfile::tempdir().unwrap();
        let answer = write(
            state.path(),
            &ask("suggestion", "a dark theme"),
            None,
            &json!({}),
            |_| Ok(Vec::new()),
        )
        .expect("the report writes");
        assert_eq!(answer["files"], json!(["report.json"]), "{answer}");
        let dir = state
            .path()
            .join("reports")
            .join(answer["id"].as_str().unwrap());
        assert!(!dir.join("tree").exists());
        let report: Value =
            serde_json::from_slice(&fs::read(dir.join("report.json")).unwrap()).unwrap();
        assert_eq!(report["desk_id"], Value::Null);
        assert_eq!(report["accounts"], json!([]));
    }

    #[test]
    fn a_second_read_answers_the_same_report_json_and_the_list_names_it() {
        let state = booted();
        let at = |ms| std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms);
        let first = write_at(
            state.path(),
            at(1_000),
            &ask("issue", "orders stuck"),
            None,
            &link(),
            tree,
        )
        .unwrap();
        let second = write_at(
            state.path(),
            at(1_001),
            &ask("suggestion", "more hotkeys"),
            None,
            &link(),
            tree,
        )
        .unwrap();
        let id = first["id"].as_str().unwrap();
        let written: Value = serde_json::from_slice(
            &fs::read(state.path().join("reports").join(id).join("report.json")).unwrap(),
        )
        .unwrap();
        let once = get(state.path(), &format!("/read/reports/{id}"));
        let twice = get(state.path(), &format!("/read/reports/{id}"));
        assert_eq!(once.status, 200);
        // `report.json` with the send's two fields, null until it is sent.
        let mut unsent = written.clone();
        unsent["sent_at"] = Value::Null;
        unsent["receipt"] = Value::Null;
        assert_eq!(body(&once), unsent);
        assert_eq!(body(&twice), unsent);

        let list = get(state.path(), "/read/reports");
        assert_eq!(list.status, 200);
        let rows = body(&list);
        let rows = rows.as_array().unwrap();
        assert_eq!(rows.len(), 2, "{rows:?}");
        for row in rows {
            let keys: Vec<&String> = row.as_object().unwrap().keys().collect();
            assert_eq!(
                keys,
                ["at_utc", "bytes", "id", "kind", "receipt", "sent_at"],
                "{row}"
            );
        }
        let ids: Vec<&str> = rows.iter().map(|r| r["id"].as_str().unwrap()).collect();
        assert_eq!(ids, [second["id"].as_str().unwrap(), id], "newest first");
        assert_eq!(rows[0]["bytes"], second["bytes"]);
        assert_eq!(rows[1]["at_utc"], 1, "written at 1.001 s");
    }

    #[test]
    fn reports_written_within_one_second_list_newest_first() {
        let state = booted();
        let mut written = Vec::new();
        for n in 0..4 {
            let at = std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_000 + n);
            let answer = write_at(
                state.path(),
                at,
                &ask("issue", &format!("{n}")),
                None,
                &link(),
                tree,
            )
            .unwrap();
            written.push(answer["id"].as_str().unwrap().to_string());
        }
        written.reverse();
        let rows = body(&get(state.path(), "/read/reports"));
        let listed: Vec<&str> = rows
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect();
        assert_eq!(listed, written);
    }

    #[test]
    fn empty_or_blank_words_are_400() {
        for words in ["\"\"", "\"  \\n\\t \""] {
            let body = format!(r#"{{"kind": "issue", "words": {words}}}"#);
            let refused = asked(body.as_bytes()).expect_err(&body);
            assert_eq!(refused.status, 400, "{body}");
            assert!(
                String::from_utf8_lossy(&refused.body).contains("words"),
                "{body}"
            );
        }
        assert_eq!(
            asked(br#"{"kind": "issue", "words": null}"#)
                .unwrap_err()
                .status,
            400
        );
        assert!(asked(br#"{"kind": "issue", "words": "it froze"}"#).is_ok());
    }

    #[test]
    fn a_kind_outside_the_two_words_is_400() {
        for kind in ["\"bug\"", "\"Issue\"", "null", "3"] {
            let body = format!(r#"{{"kind": {kind}, "words": "it froze"}}"#);
            let refused = asked(body.as_bytes()).expect_err(&body);
            assert_eq!(refused.status, 400, "{body}");
        }
        let fine = asked(br#"{"kind": "suggestion", "words": "w", "diagnosis": "d", "desk_id": "6f1c2d3e-0000-4000-8000-000000000001"}"#)
            .unwrap();
        assert_eq!(fine.kind, ReportKind::Suggestion);
        assert_eq!(fine.diagnosis.as_deref(), Some("d"));
        assert_eq!(
            fine.desk_id.map(|d| d.to_string()).as_deref(),
            Some("6f1c2d3e-0000-4000-8000-000000000001")
        );
        assert_eq!(
            asked(br#"{"kind": "issue", "words": "w", "desk_id": "nope"}"#)
                .unwrap_err()
                .status,
            400,
        );
    }

    #[test]
    fn the_install_id_is_minted_once_and_stable_across_two_writes() {
        let state = booted();
        assert!(!state.path().join("install-id").exists());
        let first = write(state.path(), &ask("issue", "one"), None, &link(), tree).unwrap();
        let minted = fs::read_to_string(state.path().join("install-id")).unwrap();
        assert_eq!(minted.len(), 32, "{minted}");
        assert!(
            minted
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
            "{minted}"
        );
        let second = write(state.path(), &ask("issue", "two"), None, &link(), tree).unwrap();
        let read = |answer: &Value| -> Value {
            serde_json::from_slice(
                &fs::read(
                    state
                        .path()
                        .join("reports")
                        .join(answer["id"].as_str().unwrap())
                        .join("report.json"),
                )
                .unwrap(),
            )
            .unwrap()
        };
        assert_eq!(read(&first)["install_id"], minted);
        assert_eq!(read(&second)["install_id"], minted);
        assert_eq!(
            fs::read_to_string(state.path().join("install-id")).unwrap(),
            minted
        );
    }

    #[test]
    fn a_traversing_or_unknown_id_is_404() {
        let state = booted();
        write(state.path(), &ask("issue", "x"), None, &link(), tree).unwrap();
        fs::write(state.path().join("secret.json"), "{}").unwrap();
        for path in [
            "/read/reports/..",
            "/read/reports/.",
            "/read/reports/../wire-token",
            "/read/reports/..%2Fwire-token",
            "/read/reports/%2e%2e",
            "/read/reports/20260930T000000Z-abcdef",
            "/read/reports/",
            "/read/reports/a/b",
        ] {
            let reply = get(state.path(), path);
            assert_eq!(
                reply.status,
                404,
                "{path}: {}",
                String::from_utf8_lossy(&reply.body)
            );
            assert!(
                !String::from_utf8_lossy(&reply.body).contains(TOKEN),
                "{path}"
            );
        }
    }

    #[test]
    fn a_report_of_an_older_log_names_an_account_by_its_last_four() {
        let state = booted();
        taji_brokerage::number::know("OLDLOG1234567");
        fs::write(
            state.path().join("taji.log.1"),
            "/accounts/OLDLOG1234567/orders\n",
        )
        .unwrap();
        let dir = state.path().join("reports").join(written(state.path()));
        assert_eq!(
            fs::read_to_string(dir.join("taji.log.1")).unwrap(),
            "/accounts/****4567/orders\n"
        );
    }

    #[test]
    fn a_log_past_2000_lines_is_cut_to_its_last_2000() {
        let state = booted();
        let log: String = (1..=5_000).map(|n| format!("line {n}\n")).collect();
        fs::write(state.path().join("taji.log"), &log).unwrap();
        let answer = write(state.path(), &ask("issue", "x"), None, &link(), tree).unwrap();
        let kept = fs::read_to_string(
            state
                .path()
                .join("reports")
                .join(answer["id"].as_str().unwrap())
                .join("taji.log"),
        )
        .unwrap();
        let lines: Vec<&str> = kept.lines().collect();
        assert_eq!(lines.len(), 2_000);
        assert_eq!(lines[0], "line 3001");
        assert_eq!(lines[1_999], "line 5000");
        assert!(kept.ends_with('\n'));
        // A short log is kept whole.
        assert_eq!(
            tail(&state.path().join("ui.log"), TAIL_LINES).as_deref(),
            Some("window opened\n")
        );
        assert_eq!(tail(&state.path().join("absent.log"), TAIL_LINES), None);
    }

    #[test]
    fn the_previous_runs_log_is_collected_beside_this_ones() {
        let state = booted();
        fs::write(state.path().join("taji.log.1"), "panicked at x\n").unwrap();
        let answer = write(
            state.path(),
            &ask("issue", "it crashed"),
            None,
            &link(),
            tree,
        )
        .unwrap();
        let files = answer["files"].as_array().unwrap();
        assert!(files.contains(&json!("taji.log.1")), "{answer}");
        let dir = state
            .path()
            .join("reports")
            .join(answer["id"].as_str().unwrap());
        assert_eq!(
            fs::read_to_string(dir.join("taji.log.1")).unwrap(),
            "panicked at x\n"
        );
    }

    #[test]
    fn window_log_is_collected_in_a_report() {
        let state = booted();
        fs::write(state.path().join("window.log"), "electron crash\n").unwrap();
        let answer = write(
            state.path(),
            &ask("issue", "window died"),
            None,
            &link(),
            tree,
        )
        .unwrap();
        let files = answer["files"].as_array().unwrap();
        assert!(files.contains(&json!("window.log")), "{answer}");
        let dir = state
            .path()
            .join("reports")
            .join(answer["id"].as_str().unwrap());
        assert_eq!(
            fs::read_to_string(dir.join("window.log")).unwrap(),
            "electron crash\n"
        );
    }

    #[test]
    fn a_report_past_8_mb_is_refused_413_and_nothing_is_left() {
        let state = booted();
        let wide = "x".repeat(5_000);
        let log: String = (0..2_000).map(|n| format!("{n} {wide}\n")).collect();
        fs::write(state.path().join("taji.log"), &log).unwrap();
        let refused =
            write(state.path(), &ask("issue", "x"), None, &link(), tree).expect_err("over the cap");
        assert_eq!(
            refused.status,
            413,
            "{}",
            String::from_utf8_lossy(&refused.body)
        );
        let left = fs::read_dir(state.path().join("reports")).map_or(0, Iterator::count);
        assert_eq!(left, 0, "a refused report left its directory");
    }

    /// What the stub site heard of one post: the head's lines, then the body.
    type Heard = std::sync::Arc<std::sync::Mutex<Vec<(Vec<String>, Vec<u8>)>>>;

    /// A site on a port the OS picks, answering each post with the next of
    /// `answers` (the status line's code and words, then the body), recording
    /// what it heard; it hears nothing more once they run out.
    fn site(answers: Vec<(&'static str, String)>) -> (String, Heard) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().expect("its port").port();
        let heard = Heard::default();
        let posts = heard.clone();
        std::thread::spawn(move || {
            for (status, body) in answers {
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                let mut reader = BufReader::new(&stream);
                let (mut line, mut head) = (String::new(), Vec::new());
                while reader.read_line(&mut line).is_ok_and(|n| n > 0) && line != "\r\n" {
                    head.push(line.trim_end().to_string());
                    line.clear();
                }
                let length = head
                    .iter()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())?
                    })
                    .unwrap_or(0);
                let mut sent = vec![0u8; length];
                let _ = reader.read_exact(&mut sent);
                posts.lock().expect("heard").push((head, sent));
                let _ = (&stream).write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            }
        });
        (format!("http://127.0.0.1:{port}/api/report"), heard)
    }

    /// Points `state`'s `report_url` setting at `url`; the environment a send
    /// reads has `TAJI_NO_REPORT` unset.
    fn at(state: &Path, url: &str) -> impl Fn(&str) -> Option<String> {
        fs::write(
            state.join("settings.json"),
            json!({ SETTING: url }).to_string(),
        )
        .unwrap();
        |_| None
    }

    fn sent(state: &Path, id: &str, var: impl Fn(&str) -> Option<String>) -> Reply {
        let body = json!({ "id": id }).to_string();
        let reply = send(state, body.as_bytes(), var);
        crate::wire::answers::conforms(
            "POST",
            "/verb/report/send",
            &body,
            reply.status,
            "application/json",
            &String::from_utf8_lossy(&reply.body),
        )
        .unwrap_or_else(|fault| panic!("{fault}"));
        reply
    }

    /// A ustar archive's entries in order: name, the header's raw block, the
    /// bytes.
    fn entries(tar: &[u8]) -> Vec<(String, Vec<u8>, Vec<u8>)> {
        let field = |block: &[u8], at: usize, len: usize| -> String {
            let raw = &block[at..at + len];
            let end = raw.iter().position(|b| *b == 0).unwrap_or(len);
            String::from_utf8_lossy(&raw[..end]).into_owned()
        };
        let mut out = Vec::new();
        let mut at = 0;
        while at + 512 <= tar.len() && tar[at..at + 512].iter().any(|b| *b != 0) {
            let block = &tar[at..at + 512];
            let size =
                usize::from_str_radix(field(block, 124, 12).trim(), 8).expect("an octal size");
            out.push((
                field(block, 0, 100),
                block.to_vec(),
                tar[at + 512..at + 512 + size].to_vec(),
            ));
            at += 512 + size.div_ceil(512) * 512;
        }
        out
    }

    fn written(state: &Path) -> String {
        write(
            state,
            &ask("issue", "the chart is blank"),
            None,
            &link(),
            tree,
        )
        .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    #[test]
    fn a_send_posts_report_json_first_with_both_headers_and_records_the_receipt() {
        let state = booted();
        let id = written(state.path());
        let (url, heard) = site(vec![(
            "200 OK",
            json!({ "receipt": "a1b2c3d4e5f6" }).to_string(),
        )]);

        let reply = sent(state.path(), &id, at(state.path(), &url));
        assert_eq!(
            reply.status,
            200,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let answer = body(&reply);
        assert_eq!(answer["id"], id.as_str());
        assert_eq!(answer["receipt"], "a1b2c3d4e5f6");
        let sent_at = answer["sent_at"].as_str().expect("sent_at");
        assert!(
            chrono::DateTime::parse_from_rfc3339(sent_at).is_ok(),
            "{answer}"
        );

        let heard = heard.lock().unwrap();
        assert_eq!(heard.len(), 1);
        let (head, tar) = &heard[0];
        assert_eq!(head[0], "POST /api/report HTTP/1.1");
        let header = |name: &str| {
            head[1..].iter().find_map(|line| {
                let (n, v) = line.split_once(':')?;
                n.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
            })
        };
        let dir = state.path().join("reports").join(&id);
        let report: Value =
            serde_json::from_slice(&fs::read(dir.join("report.json")).unwrap()).unwrap();
        assert_eq!(header("content-type").as_deref(), Some("application/x-tar"));
        assert_eq!(header("x-taji-version").as_deref(), Some(crate::VERSION));
        assert_eq!(
            header("x-taji-install"),
            report["install_id"].as_str().map(str::to_string)
        );
        assert_eq!(
            header("x-taji-install"),
            Some(install_id(state.path()).unwrap())
        );

        let entries = entries(tar);
        let (name, block, bytes) = &entries[0];
        assert_eq!(name, "report.json");
        assert_eq!(&block[257..262], b"ustar", "the ustar magic");
        assert!(block[345..500].iter().all(|b| *b == 0), "an empty prefix");
        assert_eq!(block[156], b'0', "a regular file");
        assert_eq!(bytes, &fs::read(dir.join("report.json")).unwrap());
        let names: Vec<&str> = entries.iter().map(|(name, ..)| name.as_str()).collect();
        for file in ["taji.log", "ui.log", "tree/layout.json", "tree/tree.json"] {
            assert!(names.contains(&file), "{file} missing from {names:?}");
        }
        assert!(!names.contains(&"sent.json"), "{names:?}");
        assert!(
            tar.len() % 512 == 0 && tar.ends_with(&[0u8; 1024]),
            "two zero blocks end it"
        );

        let record: Value =
            serde_json::from_slice(&fs::read(dir.join("sent.json")).unwrap()).unwrap();
        assert_eq!(
            record,
            json!({ "sent_at": sent_at, "receipt": "a1b2c3d4e5f6" })
        );
        let rows = body(&get(state.path(), "/read/reports"));
        assert_eq!(rows[0]["receipt"], "a1b2c3d4e5f6", "{rows}");
        assert_eq!(rows[0]["sent_at"], sent_at, "{rows}");
        let one = body(&get(state.path(), &format!("/read/reports/{id}")));
        assert_eq!(
            (&one["receipt"], &one["sent_at"]),
            (&json!("a1b2c3d4e5f6"), &json!(sent_at))
        );
    }

    #[test]
    fn an_unsent_report_reads_sent_at_and_receipt_null() {
        let state = booted();
        let id = written(state.path());
        let rows = body(&get(state.path(), "/read/reports"));
        assert_eq!(
            (&rows[0]["sent_at"], &rows[0]["receipt"]),
            (&Value::Null, &Value::Null),
            "{rows}"
        );
        assert!(
            rows[0].as_object().unwrap().contains_key("receipt"),
            "{rows}"
        );
        let one = body(&get(state.path(), &format!("/read/reports/{id}")));
        assert!(one.as_object().unwrap().contains_key("sent_at"), "{one}");
        assert_eq!(one["receipt"], Value::Null);
    }

    #[test]
    fn a_second_send_is_409_naming_its_receipt_and_posts_nothing() {
        let state = booted();
        let id = written(state.path());
        let (url, heard) = site(vec![
            ("200 OK", json!({ "receipt": "0123456789ab" }).to_string()),
            ("200 OK", json!({ "receipt": "ffffffffffff" }).to_string()),
        ]);
        assert_eq!(sent(state.path(), &id, at(state.path(), &url)).status, 200);
        let again = sent(state.path(), &id, at(state.path(), &url));
        assert_eq!(
            again.status,
            409,
            "{}",
            String::from_utf8_lossy(&again.body)
        );
        assert_eq!(body(&again)["receipt"], "0123456789ab");
        assert_eq!(heard.lock().unwrap().len(), 1, "the second send posted");
    }

    #[test]
    fn a_throttled_site_is_502_carrying_its_word_and_the_directory_stays() {
        let state = booted();
        let id = written(state.path());
        let dir = state.path().join("reports").join(&id);
        let before: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        let (url, heard) = site(vec![(
            "429 Too Many Requests",
            json!({ "error": "throttled" }).to_string(),
        )]);
        let reply = sent(state.path(), &id, at(state.path(), &url));
        assert_eq!(
            reply.status,
            502,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let answer = body(&reply);
        assert_eq!(answer["error"], "send_failed", "{answer}");
        assert_eq!(answer["reason"], "throttled", "{answer}");
        assert_eq!(answer["status"], 429, "{answer}");
        assert_eq!(answer["path"], dir.display().to_string(), "{answer}");
        assert_eq!(heard.lock().unwrap().len(), 1);
        let after: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(
            before, after,
            "the directory is kept as it was, no sent.json"
        );
        assert_eq!(
            body(&get(state.path(), "/read/reports"))[0]["receipt"],
            Value::Null
        );
    }

    #[test]
    fn a_site_that_does_not_answer_is_502_in_words_with_the_path() {
        let state = booted();
        let id = written(state.path());
        // A port bound and let go: nothing listens there.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let url = format!("http://127.0.0.1:{port}/api/report");
        let reply = sent(state.path(), &id, at(state.path(), &url));
        assert_eq!(
            reply.status,
            502,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let answer = body(&reply);
        assert_eq!(answer["error"], "send_failed", "{answer}");
        assert!(!answer["reason"].as_str().unwrap().is_empty(), "{answer}");
        assert_eq!(answer["status"], Value::Null, "{answer}");
        assert!(
            state
                .path()
                .join("reports")
                .join(&id)
                .join("report.json")
                .is_file()
        );
    }

    #[test]
    fn no_report_url_is_409_naming_the_setting_and_posts_nothing() {
        let state = booted();
        let id = written(state.path());
        let reply = sent(state.path(), &id, |_| None);
        assert_eq!(
            reply.status,
            409,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        assert_eq!(body(&reply)["error"], "report_url");
        assert!(
            body(&reply)["reason"]
                .as_str()
                .unwrap()
                .contains("report_url"),
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        assert!(!state.path().join("reports").join(&id).join(SENT).exists());
    }

    #[test]
    fn taji_no_report_refuses_before_anything_is_read_or_posted() {
        let state = booted();
        let id = written(state.path());
        let (url, heard) = site(vec![(
            "200 OK",
            json!({ "receipt": "0123456789ab" }).to_string(),
        )]);
        let _ = at(state.path(), &url);
        let off = |name: &str| (name == "TAJI_NO_REPORT").then(|| "1".to_string());
        for id in [id.as_str(), "no-such-report"] {
            let reply = sent(state.path(), id, off);
            assert_eq!(
                reply.status,
                403,
                "{}",
                String::from_utf8_lossy(&reply.body)
            );
            assert_eq!(body(&reply)["error"], "reports_off");
        }
        assert!(heard.lock().unwrap().is_empty(), "a refused send posted");
    }

    #[test]
    fn a_planted_wire_token_is_refused_409_naming_the_file_and_never_the_token() {
        let state = booted();
        fs::write(
            state.path().join("taji.log"),
            format!("booted\nasked with {TOKEN}\n"),
        )
        .unwrap();
        let id = written(state.path());
        let (url, heard) = site(vec![(
            "200 OK",
            json!({ "receipt": "0123456789ab" }).to_string(),
        )]);
        let reply = sent(state.path(), &id, at(state.path(), &url));
        let text = String::from_utf8_lossy(&reply.body).into_owned();
        assert_eq!(reply.status, 409, "{text}");
        let answer = body(&reply);
        assert_eq!(
            (&answer["file"], &answer["rule"]),
            (&json!("taji.log"), &json!("wire_token")),
            "{answer}"
        );
        assert!(
            !text.contains(TOKEN) && !text.contains(&TOKEN[..12]),
            "{text}"
        );
        assert!(heard.lock().unwrap().is_empty(), "a refused report posted");
        assert!(
            state
                .path()
                .join("reports")
                .join(&id)
                .join("taji.log")
                .is_file()
        );
    }

    #[test]
    fn a_planted_agent_token_is_refused_409_naming_the_file_and_never_the_token() {
        const AGENT: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
        let state = booted();
        fs::write(state.path().join("agent-token"), AGENT).unwrap();
        fs::write(
            state.path().join("taji.log"),
            format!("booted\nasked with {AGENT}\n"),
        )
        .unwrap();
        let id = written(state.path());
        let (url, heard) = site(Vec::new());
        let reply = sent(state.path(), &id, at(state.path(), &url));
        let text = String::from_utf8_lossy(&reply.body).into_owned();
        assert_eq!(reply.status, 409, "{text}");
        let answer = body(&reply);
        assert_eq!(
            (&answer["file"], &answer["rule"]),
            (&json!("taji.log"), &json!("agent_token")),
            "{answer}"
        );
        assert!(
            !text.contains(AGENT) && !text.contains(&AGENT[..12]),
            "{text}"
        );
        assert!(heard.lock().unwrap().is_empty(), "a refused report posted");
    }

    #[test]
    fn a_session_file_in_the_state_dir_is_no_secret_the_scan_looks_for() {
        const PLANTED: &str = "planted-session-value-0123456789";
        let state = booted();
        fs::write(state.path().join("session"), PLANTED).unwrap();
        fs::write(
            state.path().join("taji.log"),
            format!("booted\nbearer {PLANTED}\n"),
        )
        .unwrap();
        let id = written(state.path());
        let (url, heard) = site(vec![(
            "200 OK",
            json!({ "receipt": "0123456789ab" }).to_string(),
        )]);
        let reply = sent(state.path(), &id, at(state.path(), &url));
        let text = String::from_utf8_lossy(&reply.body).into_owned();
        assert_eq!(reply.status, 200, "{text}");
        assert_eq!(heard.lock().unwrap().len(), 1, "the report posted once");
    }

    #[test]
    fn a_secret_field_a_vault_file_an_account_record_or_a_full_account_number_is_refused() {
        let state = booted();
        let id = written(state.path());
        let dir = state.path().join("reports").join(&id);
        let (url, heard) = site(Vec::new());
        let refused = |file: &str, rule: &str, field: Option<&str>| {
            let reply = sent(state.path(), &id, at(state.path(), &url));
            let text = String::from_utf8_lossy(&reply.body).into_owned();
            assert_eq!(reply.status, 409, "{file}: {text}");
            let answer = body(&reply);
            assert_eq!(
                (&answer["file"], &answer["rule"]),
                (&json!(file), &json!(rule)),
                "{answer}"
            );
            assert_eq!(
                answer["field"],
                field.map_or(Value::Null, |f| json!(f)),
                "{answer}"
            );
            assert!(!text.contains("SEKRIT00000000"), "{text}");
            text
        };

        fs::write(
            dir.join("tree/extra.json"),
            r#"{"venue": {"api_secret": "SEKRIT00000000"}}"#,
        )
        .unwrap();
        refused("tree/extra.json", "secret_field", Some("api_secret"));
        fs::write(
            dir.join("tree/extra.json"),
            r#"{"auth": [{"refresh_token": "SEKRIT00000000"}]}"#,
        )
        .unwrap();
        refused("tree/extra.json", "secret_field", Some("refresh_token"));
        fs::write(
            dir.join("tree/extra.json"),
            r#"{"Password": "SEKRIT00000000"}"#,
        )
        .unwrap();
        refused("tree/extra.json", "secret_field", Some("Password"));
        // A venue's balances row as the venue sends it.
        fs::write(
            dir.join("tree/extra.json"),
            r#"{"balances": {"AccountID": "SIM1234567M"}}"#,
        )
        .unwrap();
        refused("tree/extra.json", "account_number", Some("AccountID"));
        fs::remove_file(dir.join("tree/extra.json")).unwrap();
        taji_brokerage::number::know("REPORT1234567");
        fs::write(dir.join("older.log"), "/accounts/REPORT1234567/orders\n").unwrap();
        refused("older.log", "account_number", None);
        fs::remove_file(dir.join("older.log")).unwrap();

        fs::create_dir_all(dir.join("secrets")).unwrap();
        fs::write(dir.join("secrets/vault.taji"), "sealed").unwrap();
        refused("secrets/vault.taji", "vault", None);
        fs::remove_dir_all(dir.join("secrets")).unwrap();
        fs::create_dir_all(dir.join("accounts")).unwrap();
        fs::write(dir.join("accounts/alpaca_paper_0000.json"), "{}").unwrap();
        refused("accounts/alpaca_paper_0000.json", "account_record", None);
        fs::remove_dir_all(dir.join("accounts")).unwrap();
        assert!(heard.lock().unwrap().is_empty());

        // A masked number, a handle, and an empty or non-text secret-named field pass.
        fs::write(
            dir.join("tree/extra.json"),
            r#"{"account": "ibkr_live_0000", "account_number": "****1234", "api_key": "", "key_count": 3}"#,
        )
        .unwrap();
        let (url, _) = site(vec![(
            "200 OK",
            json!({ "receipt": "0123456789ab" }).to_string(),
        )]);
        let reply = sent(state.path(), &id, at(state.path(), &url));
        assert_eq!(
            reply.status,
            200,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
    }

    #[test]
    fn an_unknown_or_malformed_id_is_404_or_400_and_posts_nothing() {
        let state = booted();
        written(state.path());
        let (url, heard) = site(Vec::new());
        for id in ["20260930T000000Z-abcdef", "..", "../wire-token"] {
            assert_eq!(
                sent(state.path(), id, at(state.path(), &url)).status,
                404,
                "{id}"
            );
        }
        assert_eq!(
            send(state.path(), b"{}", at(state.path(), &url)).status,
            400
        );
        assert_eq!(
            send(state.path(), b"nope", at(state.path(), &url)).status,
            400
        );
        let unknown = send(
            state.path(),
            br#"{"id":"x","extra":1}"#,
            at(state.path(), &url),
        );
        assert_eq!(unknown.status, 400);
        assert!(String::from_utf8_lossy(&unknown.body).contains("bad_ask"));
        assert!(heard.lock().unwrap().is_empty());
    }

    /// `secret_scan.sh` and the Rust rule read one name pattern: the script's
    /// `names='…'` line is this crate's [`SECRET_NAMES`].
    #[test]
    fn secret_scan_sh_and_the_rust_rule_share_their_names() {
        let script =
            fs::read_to_string(Path::new(crate::CRATE_DIR).join("scripts/secret_scan.sh")).unwrap();
        let names: Vec<&str> = script
            .lines()
            .filter_map(|line| line.strip_prefix("names='")?.strip_suffix('\''))
            .collect();
        assert_eq!(
            names,
            [SECRET_NAMES],
            "secret_scan.sh's names= line drifted"
        );
        assert!(
            script.contains(r#"=~ $names"#),
            "the script matches against $names"
        );
        assert!(
            script.contains(&format!("-ge {SECRET_FLOOR} ]]")),
            "secret_scan.sh's floor drifted from {SECRET_FLOOR}"
        );
    }
}
