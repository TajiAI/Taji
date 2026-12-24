//! The Mac's own iMessage self-chat, both ways: `chat.db` read-only, polled each second, in; `osascript` to
//! Messages, out. The poll query and ROWID watermark, own addresses from `message.account`, the `attributedBody`
//! decoder and the argv send scripts are ported, and changed, from Anthropic's iMessage channel plugin
//! (`claude-plugins-official`, `external_plugins/imessage/server.ts`), Copyright 2026 Anthropic, PBC, under the
//! Apache License 2.0. Its 15 s text echo filter is replaced by the mark: every text sent starts with [`MARK`] and a
//! row that starts with it is never heard.

#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags};
use taji_plugin::channel::{Caps, Channel, Inbound, Inbox, Linked, Markup, Outbound, Secret};
use taji_plugin::report::{Failed, Report};
use taji_plugin::{Build, Manifest, Plugin, async_trait};

pub const MARK: &str = "Taji: ";

// Text and chat id go through argv: AppleScript's `on run` receives them as a list, so nothing is escaped into source.
const SEND_TEXT: &str = "on run argv
  tell application \"Messages\" to send (item 1 of argv) to chat id (item 2 of argv)
end run";
const SEND_FILE: &str = "on run argv
  tell application \"Messages\" to send (POSIX file (item 1 of argv)) to chat id (item 2 of argv)
end run";

/// Core Data epoch, 2001-01-01 UTC, in Unix seconds; `message.date` is nanoseconds since it.
const APPLE_EPOCH: i64 = 978_307_200;

/// Runs one AppleScript with its argv: the seam the tests fake.
type Osascript = Arc<dyn Fn(&'static str, Vec<String>) -> Result<(), Failed> + Send + Sync>;

pub struct IMessage {
    db: PathBuf,
    osascript: Osascript,
    /// The last ROWID `poll` saw, kept across `run`s so a rerun hears the gap; `None` until the first `run` or a link.
    watermark: Mutex<Option<i64>>,
}

impl Default for IMessage {
    fn default() -> Self {
        Self {
            db: PathBuf::from(std::env::var("HOME").unwrap_or_default())
                .join("Library/Messages/chat.db"),
            osascript: Arc::new(osascript),
            watermark: Mutex::new(None),
        }
    }
}

impl Plugin for IMessage {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut Build) {
        b.channel(Self::default());
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

#[async_trait]
impl Channel for IMessage {
    fn id(&self) -> &'static str {
        "imessage"
    }

    fn name(&self) -> &'static str {
        "iMessage"
    }

    fn fields(&self) -> &'static [&'static str] {
        &[]
    }

    fn caps(&self) -> Caps {
        Caps {
            inbound: true,
            images: true,
            // Taji's own bound: Apple documents no iMessage length, and users report sends failing near 20,000.
            text_limit: 20_000,
        }
    }

    fn markup(&self) -> Markup {
        Markup::Plain
    }

    /// The owner is the self-chat's chat id: what `send` addresses and what `run` names as each row's sender.
    async fn link(&self, secret: Secret, report: &Report) -> Result<Linked, Failed> {
        report.at("access");
        *self.watermark.lock().expect("watermark lock") = None;
        let db = self.db.clone();
        let conn = blocking(move || open(&db)).await??;
        report.at("chat");
        let chat = blocking(move || {
            let own = own_addresses(&conn).map_err(unreached)?;
            self_chat(&conn, &own).map_err(unreached)
        })
        .await??
        .ok_or_else(|| Failed::Word("no_chat".into()))?;
        report.at("send");
        let run = self.osascript.clone();
        let to = chat.clone();
        blocking(move || run(SEND_TEXT, vec![format!("{MARK}Linked to Taji."), to])).await??;
        Ok(Linked {
            secret,
            owner: Some(chat),
        })
    }

    async fn send(&self, _secret: &Secret, owner: &str, msg: &Outbound) -> Result<String, Failed> {
        let run = self.osascript.clone();
        let chat = owner.to_string();
        let text = msg.text.clone();
        let image = msg.image.clone();
        blocking(move || {
            if !text.is_empty() {
                run(SEND_TEXT, vec![format!("{MARK}{text}"), chat.clone()])?;
            }
            if let Some(png) = image {
                // Left for the OS's temp sweep: Messages reads the file after `osascript` returns.
                let path = std::env::temp_dir().join(format!("taji-imessage-{}.png", now_nanos()));
                std::fs::write(&path, png).map_err(unreached)?;
                run(SEND_FILE, vec![path.display().to_string(), chat])?;
            }
            // `osascript` names nothing it sent.
            Ok(String::new())
        })
        .await?
    }

    async fn run(&self, _secret: Secret, inbox: Inbox) -> Failed {
        let db = self.db.clone();
        let setup = blocking(move || {
            let conn = open(&db)?;
            let own = own_addresses(&conn).map_err(unreached)?;
            let mark: i64 = conn
                .query_row("SELECT IFNULL(MAX(ROWID), 0) FROM message", [], |r| {
                    r.get(0)
                })
                .map_err(unreached)?;
            Ok((conn, own, mark))
        })
        .await;
        let (conn, own, newest) = match setup {
            Ok(Ok(s)) => s,
            Ok(Err(f)) | Err(f) => return f,
        };
        let mut watermark = *self
            .watermark
            .lock()
            .expect("watermark lock")
            .get_or_insert(newest);
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tick.tick().await;
            match poll(&conn, &own, &mut watermark) {
                Ok(heard) => {
                    *self.watermark.lock().expect("watermark lock") = Some(watermark);
                    heard.into_iter().for_each(|m| inbox.heard(m));
                }
                Err(e) => return unreached(e),
            }
        }
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, Failed> {
    tokio::task::spawn_blocking(f).await.map_err(unreached)
}

fn unreached(e: impl std::fmt::Display) -> Failed {
    Failed::Unreached(e.to_string())
}

fn now_nanos() -> u128 {
    taji_plugin::clock::system_now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn osascript(script: &'static str, args: Vec<String>) -> Result<(), Failed> {
    let mut child = Command::new("osascript")
        .arg("-")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(unreached)?;
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(script.as_bytes())
        .map_err(unreached)?;
    let out = child.wait_with_output().map_err(unreached)?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(classify_osascript(out.status, &err))
}

/// The number AppleScript ends an error with, alone: its words quote the chat, a phone number or an email.
fn error_number(err: &str) -> String {
    (err.rsplit_once('('))
        .and_then(|(_, tail)| tail.strip_suffix(')')?.parse::<i32>().ok())
        .map_or("no error number".into(), |n| format!("error {n}"))
}

fn classify_osascript(status: impl std::fmt::Display, err: &str) -> Failed {
    if err.contains("(-1743)") {
        return Failed::Word("automation".into());
    }
    if err.contains("(-1712)") {
        return Failed::Word("no_answer".into());
    }
    if !err.is_empty() {
        eprintln!("imessage: osascript ({status}): {}", error_number(err));
    }
    Failed::Refused("Messages could not send that text.".into())
}

/// Without Full Disk Access macOS refuses the open or the first read.
fn open(db: &Path) -> Result<Connection, Failed> {
    let refused = |e: rusqlite::Error| {
        eprintln!("imessage: cannot read {}: {e}", db.display());
        Failed::Word("access".into())
    };
    let conn =
        Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(refused)?;
    conn.query_row("SELECT ROWID FROM message LIMIT 1", [], |_| Ok(()))
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok(()),
            e => Err(e),
        })
        .map_err(refused)?;
    Ok(conn)
}

/// The Mac's own addresses, from `message.account` ("E:you@example.com", "p:+1555…") on rows it sent; the reference
/// avoids `chat.last_addressed_handle`, which holds short codes and other people's numbers.
fn own_addresses(conn: &Connection) -> rusqlite::Result<HashSet<String>> {
    let mut q = conn.prepare(
        "SELECT DISTINCT account FROM message WHERE is_from_me = 1 AND account IS NOT NULL AND account != '' LIMIT 50",
    )?;
    let rows = q.query_map([], |r| r.get::<_, String>(0))?;
    rows.map(|a| {
        a.map(|a| {
            let bare = match a.as_bytes() {
                [c, b':', ..] if c.is_ascii_alphabetic() => &a[2..],
                _ => a.as_str(),
            };
            bare.to_lowercase()
        })
    })
    .collect()
}

/// The one-to-one iMessage chat (style 45) with one of the own addresses, of several the one with the newest message:
/// `hear` drops every SMS row, so an SMS self-chat would hear nothing.
fn self_chat(conn: &Connection, own: &HashSet<String>) -> rusqlite::Result<Option<String>> {
    let mut q = conn.prepare(
        "SELECT c.guid, h.id FROM chat c
         JOIN chat_handle_join chj ON chj.chat_id = c.ROWID
         JOIN handle h ON h.ROWID = chj.handle_id
         WHERE c.style = 45 AND h.service = 'iMessage'
         ORDER BY (SELECT IFNULL(MAX(cmj.message_id), 0) FROM chat_message_join cmj WHERE cmj.chat_id = c.ROWID) DESC",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        if own.contains(&r.get::<_, String>(1)?.to_lowercase()) {
            return Ok(Some(r.get(0)?));
        }
    }
    Ok(None)
}

/// Every row past `watermark`, moving it to the last; returns the ones the owner wrote in the self-chat.
fn poll(
    conn: &Connection,
    own: &HashSet<String>,
    watermark: &mut i64,
) -> rusqlite::Result<Vec<Inbound>> {
    let rows = fetch(conn, own, *watermark)?;
    if let Some((id, _)) = rows.last() {
        *watermark = *id;
    }
    Ok(rows
        .into_iter()
        .filter_map(|(_, row)| hear(row, own))
        .collect())
}

/// The rows past `watermark` that could be the owner's: iMessage, one-to-one, from an own address. The query
/// filters on style and handle, not a stored chat guid, which can change; no other conversation's text is read.
fn fetch(
    conn: &Connection,
    own: &HashSet<String>,
    watermark: i64,
) -> rusqlite::Result<Vec<(i64, Row)>> {
    let marks = vec!["?"; own.len()].join(",");
    let mut q = conn.prepare(&format!(
        "SELECT m.ROWID, m.guid, m.text, m.attributedBody, m.date, m.is_from_me, m.service, h.id, c.guid, c.style
         FROM message m
         JOIN chat_message_join cmj ON cmj.message_id = m.ROWID
         JOIN chat c ON c.ROWID = cmj.chat_id
         JOIN handle h ON h.ROWID = m.handle_id
         WHERE m.ROWID > ? AND c.style = 45 AND m.service = 'iMessage' AND lower(h.id) IN ({marks})
         ORDER BY m.ROWID ASC"
    ))?;
    let params =
        std::iter::once(Value::Integer(watermark)).chain(own.iter().cloned().map(Value::Text));
    let mut rows = q.query(rusqlite::params_from_iter(params))?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let row = Row {
            guid: r.get(1)?,
            text: r.get(2)?,
            body: r.get(3)?,
            date: r.get::<_, Option<i64>>(4)?.unwrap_or(0),
            from_me: r.get::<_, Option<i64>>(5)?.unwrap_or(0) != 0,
            service: r.get(6)?,
            handle: r.get(7)?,
            chat: r.get(8)?,
            style: r.get(9)?,
        };
        out.push((r.get(0)?, row));
    }
    Ok(out)
}

struct Row {
    guid: String,
    text: Option<String>,
    body: Option<Vec<u8>>,
    date: i64,
    from_me: bool,
    service: Option<String>,
    handle: Option<String>,
    chat: String,
    style: Option<i64>,
}

/// The owner rule's iMessage half: an iMessage (Apple-ID-authenticated; SMS senders are spoofable) in a one-to-one
/// chat from an own address, with text that is not the mark's.
fn hear(row: Row, own: &HashSet<String>) -> Option<Inbound> {
    if row.service.as_deref() != Some("iMessage") || row.style != Some(45) {
        return None;
    }
    // In the self-chat the `is_from_me = 1` rows are empty sent receipts; the text lands on the `is_from_me = 0` copy.
    if row.from_me || !own.contains(&row.handle?.to_lowercase()) {
        return None;
    }
    // U+FFFC stands in for an attachment; a row of only that, or of whitespace (a tapback, a receipt), is textless.
    let text = row
        .text
        .or_else(|| row.body.as_deref().and_then(attributed_text))?
        .replace('\u{fffc}', "");
    let text = text.trim();
    if text.is_empty() || text.starts_with(MARK.trim_end()) {
        return None;
    }
    Some(Inbound {
        id: row.guid,
        sender: row.chat,
        at_utc: APPLE_EPOCH + row.date / 1_000_000_000,
        text: text.to_string(),
    })
}

/// The NSString payload of a typedstream `NSAttributedString`, where newer macOS puts a message whose `text` is null.
fn attributed_text(blob: &[u8]) -> Option<String> {
    let at = blob.windows(8).position(|w| w == b"NSString")? + 8;
    // Class metadata runs to the '+' that opens the inline string.
    let mut i = at + blob[at..].iter().position(|&b| b == b'+')? + 1;
    let le = |n: usize| -> Option<usize> {
        let bytes = blob.get(i + 1..i + 1 + n)?;
        Some(
            bytes
                .iter()
                .rev()
                .fold(0, |acc, &b| (acc << 8) | b as usize),
        )
    };
    // A length is one literal byte, or 0x81 then a u16, or 0x82 then a u32, little-endian in a "streamtyped" stream
    // (crabstep 0.7.0 `deserializer/number.rs` `read_unsigned_int`; pytypedstream 0.1.0 `stream.py` `_read_integer`).
    let (len, n) = match *blob.get(i)? {
        0x81 => (le(2)?, 2),
        0x82 => (le(4)?, 4),
        b => (b as usize, 0),
    };
    i += 1 + n;
    String::from_utf8(blob.get(i..i + len)?.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use taji_plugin::report::Said;

    const SELF_CHAT: &str = "iMessage;-;owner@example.com";

    #[test]
    fn only_the_macos_grants_are_the_users_own() {
        let manifest = IMessage::default().manifest();
        let yours: Vec<_> = (manifest.link[0].steps.iter())
            .map(|s| (s.id.as_str(), s.yours))
            .collect();
        assert_eq!(yours, [("access", true), ("chat", false), ("send", true)]);
    }

    /// Each fake `osascript` run: its script and argv.
    type Sent = Arc<Mutex<Vec<(&'static str, Vec<String>)>>>;

    /// A `chat.db` of made-up addresses: handle 1 is the owner's, 2 a stranger's; chat 1 the self-chat, 2 a DM with
    /// the stranger, 3 a group holding the owner. Row 1 is the owner's own send, so `message.account` names them.
    struct Fixture {
        path: PathBuf,
        conn: Connection,
        next: i64,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("taji-imessage-{name}-{}.db", now_nanos()));
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(&format!(
                "CREATE TABLE message (ROWID INTEGER PRIMARY KEY, guid TEXT, text TEXT, attributedBody BLOB, date INTEGER,
                   is_from_me INTEGER, service TEXT, handle_id INTEGER, account TEXT, cache_has_attachments INTEGER);
                 CREATE TABLE handle (ROWID INTEGER PRIMARY KEY, id TEXT, service TEXT);
                 CREATE TABLE chat (ROWID INTEGER PRIMARY KEY, guid TEXT, style INTEGER);
                 CREATE TABLE chat_message_join (chat_id INTEGER, message_id INTEGER);
                 CREATE TABLE chat_handle_join (chat_id INTEGER, handle_id INTEGER);
                 INSERT INTO handle VALUES (1, 'Owner@example.com', 'iMessage'), (2, '+15550100', 'iMessage');
                 INSERT INTO chat VALUES (1, '{SELF_CHAT}', 45), (2, 'iMessage;-;+15550100', 45), (3, 'iMessage;+;chat1', 43);
                 INSERT INTO chat_handle_join VALUES (1, 1), (2, 2), (3, 1), (3, 2);"
            ))
            .unwrap();
            let mut f = Self {
                path,
                conn,
                next: 1,
            };
            f.insert(Msg {
                from_me: true,
                account: Some("E:owner@example.com"),
                handle: 0,
                ..Msg::owner("")
            });
            f
        }

        fn insert(&mut self, m: Msg) -> i64 {
            let id = self.next;
            self.next += 1;
            self.conn
                .execute(
                    "INSERT INTO message VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0)",
                    rusqlite::params![
                        id,
                        format!("guid-{id}"),
                        m.text,
                        m.body,
                        800_000_000_000_000_000i64,
                        m.from_me,
                        m.service,
                        m.handle,
                        m.account
                    ],
                )
                .unwrap();
            self.conn
                .execute(
                    "INSERT INTO chat_message_join VALUES (?1, ?2)",
                    [m.chat, id],
                )
                .unwrap();
            id
        }

        fn arm(&self, sent: Sent) -> IMessage {
            IMessage {
                db: self.path.clone(),
                osascript: Arc::new(move |script, args| {
                    sent.lock().unwrap().push((script, args));
                    Ok(())
                }),
                watermark: Mutex::new(None),
            }
        }

        fn heard(&self, watermark: &mut i64) -> Vec<String> {
            let reader = open(&self.path).unwrap();
            let own = own_addresses(&reader).unwrap();
            poll(&reader, &own, watermark)
                .unwrap()
                .into_iter()
                .map(|m| m.text)
                .collect()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    struct Msg {
        text: Option<&'static str>,
        body: Option<Vec<u8>>,
        from_me: bool,
        service: &'static str,
        handle: i64,
        account: Option<&'static str>,
        chat: i64,
    }

    impl Msg {
        fn owner(text: &'static str) -> Self {
            Self {
                text: Some(text),
                body: None,
                from_me: false,
                service: "iMessage",
                handle: 1,
                account: None,
                chat: 1,
            }
        }
    }

    fn body(s: &str) -> Vec<u8> {
        let mut b = b"\x04\x0bstreamtyped\x81\xe8\x03\x84\x01@\x84\x84\x84\x12NSAttributedString\x00\x84\x84\x08NSObject\x00\x85\x92\x84\x84\x84\x08NSString\x01\x94\x84\x01+".to_vec();
        match s.len() {
            n if n < 0x80 => b.push(n as u8),
            n if n <= 0xffff => {
                b.push(0x81);
                b.extend((n as u16).to_le_bytes());
            }
            n => {
                b.push(0x82);
                b.extend((n as u32).to_le_bytes());
            }
        }
        b.extend(s.as_bytes());
        b.extend(b"\x86\x84\x02iI\x01");
        b
    }

    #[tokio::test]
    async fn link_says_the_steps_in_order_and_sends_the_hello() {
        let f = Fixture::new("link");
        let sent = Sent::default();
        let steps = Arc::new(Mutex::new(Vec::new()));
        let report = Report::new({
            let steps = steps.clone();
            move |said| {
                if let Said::At(step) = said {
                    steps.lock().unwrap().push(step);
                }
            }
        });
        let linked = f
            .arm(sent.clone())
            .link(Secret::new(), &report)
            .await
            .unwrap();
        assert_eq!(linked.owner.as_deref(), Some(SELF_CHAT));
        assert_eq!(*steps.lock().unwrap(), ["access", "chat", "send"]);
        assert_eq!(
            *sent.lock().unwrap(),
            [(
                SEND_TEXT,
                vec!["Taji: Linked to Taji.".to_string(), SELF_CHAT.to_string()]
            )]
        );
    }

    #[tokio::test]
    async fn an_unreadable_db_says_access_and_a_missing_self_chat_no_chat() {
        let unreadable = IMessage {
            db: "/nonexistent/chat.db".into(),
            ..IMessage::default()
        };
        let f = Fixture::new("no-chat");
        f.conn
            .execute("DELETE FROM chat WHERE ROWID = 1", [])
            .unwrap();
        let chatless = f.arm(Default::default());
        for (case, arm, expected) in [
            ("an unreadable db", &unreadable, "access"),
            ("no self-chat", &chatless, "no_chat"),
        ] {
            let Err(Failed::Word(word)) = arm.link(Secret::new(), &Report::new(|_| {})).await
            else {
                panic!("{case}: link did not say a word")
            };
            assert_eq!(word, expected, "{case}");
        }
        let Failed::Word(word) = unreadable.run(Secret::new(), Inbox::new(|_| {})).await else {
            panic!("run did not say a word")
        };
        assert_eq!(word, "access");
    }

    #[tokio::test]
    async fn osascript_words_and_refusals_hold_for_link_and_send() {
        let msg = Outbound {
            text: "hi".into(),
            image: None,
        };
        for (stderr, expected) in [
            (
                "Not authorized to send Apple events to Messages. (-1743)",
                "automation",
            ),
            (
                "Messages got an error: AppleEvent timed out. (-1712)",
                "no_answer",
            ),
        ] {
            let f = Fixture::new(expected);
            let arm = IMessage {
                db: f.path.clone(),
                osascript: Arc::new(move |_, _| Err(classify_osascript("exit status: 1", stderr))),
                ..IMessage::default()
            };
            let Err(Failed::Word(w)) = arm.link(Secret::new(), &Report::new(|_| {})).await else {
                panic!("link did not say {expected}")
            };
            assert_eq!(w, expected);
            let Err(Failed::Word(w)) = arm.send(&Secret::new(), SELF_CHAT, &msg).await else {
                panic!("send did not say {expected}")
            };
            assert_eq!(w, expected);
        }
        let Failed::Refused(why) = classify_osascript("exit status: 1", "raw osascript stderr")
        else {
            panic!("other osascript failure was not Refused")
        };
        assert!(!why.contains("raw osascript stderr"), "{why}");
        let refused = IMessage {
            db: "/nonexistent/chat.db".into(),
            osascript: Arc::new(|_, _| {
                Err(Failed::Refused(
                    "Not authorized to send Apple events to Messages.".into(),
                ))
            }),
            ..IMessage::default()
        };
        assert!(
            matches!(
                refused.send(&Secret::new(), SELF_CHAT, &msg).await,
                Err(Failed::Refused(_))
            ),
            "send did not pass the refusal on"
        );
    }

    #[test]
    fn a_logged_osascript_error_names_no_chat() {
        for (err, said) in [
            (
                "execution error: Can\u{2019}t get chat id \"any;-;+15550100\". (-1728)",
                "error -1728",
            ),
            ("no chat (555) 0100", "no error number"),
        ] {
            assert_eq!(error_number(err), said);
        }
    }

    #[test]
    fn a_rows_text_or_its_attributed_bodys_is_heard_but_never_a_marked_or_textless_one() {
        let mut f = Fixture::new("text");
        f.insert(Msg::owner("Taji: AAPL crossed 200"));
        f.insert(Msg {
            text: None,
            body: Some(body("Taji: a chart")),
            ..Msg::owner("")
        });
        f.insert(Msg {
            text: None,
            body: None,
            ..Msg::owner("")
        });
        f.insert(Msg::owner("\u{fffc}"));
        f.insert(Msg::owner("  \n"));
        f.insert(Msg::owner("how is AAPL?"));
        let (long, longer) = ("x".repeat(200), "y".repeat(70_000));
        for text in ["buy 1 AAPL", &long, &longer] {
            f.insert(Msg {
                text: None,
                body: Some(body(text)),
                ..Msg::owner("")
            });
        }
        assert_eq!(
            f.heard(&mut 0),
            ["how is AAPL?", "buy 1 AAPL", &long, &longer]
        );
    }

    #[test]
    fn only_the_owners_imessage_in_the_self_chat_is_heard() {
        let mut f = Fixture::new("owner");
        f.insert(Msg {
            handle: 2,
            chat: 2,
            ..Msg::owner("a stranger's DM")
        });
        f.insert(Msg {
            handle: 2,
            ..Msg::owner("a stranger in the self-chat")
        });
        f.insert(Msg {
            chat: 3,
            ..Msg::owner("the owner in a group")
        });
        f.insert(Msg {
            service: "SMS",
            ..Msg::owner("an SMS")
        });
        f.insert(Msg {
            from_me: true,
            ..Msg::owner("a sent receipt")
        });
        f.insert(Msg {
            handle: 0,
            ..Msg::owner("no handle")
        });
        f.insert(Msg::owner("mine"));
        let reader = open(&f.path).unwrap();
        let heard = poll(&reader, &own_addresses(&reader).unwrap(), &mut 0).unwrap();
        assert_eq!(heard.len(), 1);
        assert_eq!(
            (heard[0].text.as_str(), heard[0].sender.as_str()),
            ("mine", SELF_CHAT)
        );
        assert_eq!(heard[0].at_utc, APPLE_EPOCH + 800_000_000);

        // `fetch`'s SQL drops each of the others first: `hear` refuses them by itself too.
        let own = own_addresses(&reader).unwrap();
        let hears = |change: fn(&mut Row)| {
            let mut row = Row {
                guid: "guid".into(),
                text: Some("mine".into()),
                body: None,
                date: 0,
                from_me: false,
                service: Some("iMessage".into()),
                handle: Some("Owner@example.com".into()),
                chat: SELF_CHAT.into(),
                style: Some(45),
            };
            change(&mut row);
            hear(row, &own).is_some()
        };
        assert!(hears(|_| {}));
        assert!(!hears(|r| r.handle = Some("+15550100".into())), "stranger");
        assert!(!hears(|r| r.handle = None), "no handle");
        assert!(!hears(|r| r.style = Some(43)), "a group");
        assert!(!hears(|r| r.service = Some("SMS".into())), "an SMS");
        assert!(!hears(|r| r.from_me = true), "a sent receipt");
    }

    #[test]
    fn another_persons_and_a_group_row_never_reach_hear() {
        let mut f = Fixture::new("reach");
        f.insert(Msg {
            handle: 2,
            chat: 2,
            ..Msg::owner("a stranger's DM")
        });
        f.insert(Msg {
            handle: 2,
            chat: 2,
            from_me: true,
            ..Msg::owner("the owner's text to a stranger")
        });
        f.insert(Msg {
            handle: 2,
            chat: 3,
            ..Msg::owner("a group member")
        });
        f.insert(Msg {
            chat: 3,
            ..Msg::owner("the owner in a group")
        });
        f.insert(Msg {
            service: "SMS",
            ..Msg::owner("an SMS")
        });
        f.insert(Msg::owner("mine"));
        let reader = open(&f.path).unwrap();
        let rows = fetch(&reader, &own_addresses(&reader).unwrap(), 0).unwrap();
        let texts: Vec<_> = rows.iter().filter_map(|(_, r)| r.text.as_deref()).collect();
        assert_eq!(texts, ["mine"]);
    }

    #[test]
    fn the_watermark_hears_each_row_once() {
        let mut f = Fixture::new("watermark");
        f.insert(Msg::owner("one"));
        let mut mark = 0;
        assert_eq!(f.heard(&mut mark), ["one"]);
        assert_eq!(f.heard(&mut mark), Vec::<String>::new());
        let stranger = f.insert(Msg {
            handle: 2,
            chat: 2,
            ..Msg::owner("not heard")
        });
        f.insert(Msg::owner("two"));
        assert_eq!(f.heard(&mut mark), ["two"]);
        assert!(mark > stranger, "a dropped row still moves the watermark");
    }

    /// Until `holds`, for at most 10 s: a run opens the database off its task
    /// and polls on a 1 s tick, which the tests' paused clock runs at once.
    async fn until(what: &str, holds: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !holds() {
            assert!(std::time::Instant::now() < deadline, "{what} within 10 s");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Whether a run has read where it starts.
    fn started(arm: &IMessage) -> bool {
        arm.watermark.lock().unwrap().is_some()
    }

    #[tokio::test(start_paused = true)]
    async fn a_rerun_hears_the_gap_and_a_first_run_or_one_after_a_link_only_what_comes_next() {
        let mut f = Fixture::new("rerun");
        f.insert(Msg::owner("before"));
        let heard = Arc::new(Mutex::new(Vec::new()));
        let arm = Arc::new(f.arm(Default::default()));
        let run = |arm: Arc<IMessage>| {
            let heard = heard.clone();
            let inbox = Inbox::new(move |m: Inbound| heard.lock().unwrap().push(m.text));
            tokio::spawn(async move { arm.run(Secret::new(), inbox).await })
        };
        let first = run(arm.clone());
        until("the first run starts", || started(&arm)).await;
        f.insert(Msg::owner("after"));
        until("the first run hears a row", || {
            !heard.lock().unwrap().is_empty()
        })
        .await;
        first.abort();
        assert_eq!(*heard.lock().unwrap(), ["after"]);
        f.insert(Msg::owner("between runs"));
        let rerun = run(arm.clone());
        until("the rerun hears a row", || heard.lock().unwrap().len() > 1).await;
        rerun.abort();
        f.insert(Msg::owner("before the link"));
        arm.link(Secret::new(), &Report::new(|_| {})).await.unwrap();
        let relinked = run(arm.clone());
        until("the relinked run starts", || started(&arm)).await;
        // Heard, a row after it proves a poll ran past the one before the link.
        f.insert(Msg::owner("after the link"));
        until("the relinked run hears a row", || {
            heard.lock().unwrap().len() > 2
        })
        .await;
        relinked.abort();
        assert_eq!(
            *heard.lock().unwrap(),
            ["after", "between runs", "after the link"]
        );
    }

    #[test]
    fn an_sms_self_chat_is_never_picked() {
        let mut f = Fixture::new("sms-chat");
        f.conn
            .execute_batch(
                "INSERT INTO handle VALUES (3, '+15550199', 'SMS');
                 INSERT INTO chat VALUES (4, 'SMS;-;+15550199', 45);
                 INSERT INTO chat_handle_join VALUES (4, 3);",
            )
            .unwrap();
        f.insert(Msg {
            from_me: true,
            service: "SMS",
            handle: 3,
            account: Some("p:+15550199"),
            chat: 4,
            ..Msg::owner("newest, by SMS")
        });
        let reader = open(&f.path).unwrap();
        let own = own_addresses(&reader).unwrap();
        assert_eq!(
            self_chat(&reader, &own).unwrap().as_deref(),
            Some(SELF_CHAT)
        );
    }

    #[tokio::test]
    async fn send_marks_the_text_and_passes_it_by_argv() {
        let f = Fixture::new("send");
        let sent = Arc::new(Mutex::new(Vec::new()));
        let arm = f.arm(sent.clone());
        let hostile = "\" & (do shell script \"id\") & \"";
        let msg = Outbound {
            text: hostile.into(),
            image: Some(b"\x89PNG".to_vec()),
        };
        arm.send(&Secret::new(), SELF_CHAT, &msg).await.unwrap();
        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 2);
        assert_eq!(
            sent[0],
            (
                SEND_TEXT,
                vec![format!("{MARK}{hostile}"), SELF_CHAT.to_string()]
            )
        );
        let (script, args) = &sent[1];
        assert_eq!((*script, args[1].as_str()), (SEND_FILE, SELF_CHAT));
        assert_eq!(std::fs::read(&args[0]).unwrap(), b"\x89PNG");
        std::fs::remove_file(&args[0]).unwrap();
    }
}
