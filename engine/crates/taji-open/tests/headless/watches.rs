//! A Desk's alerts, watchlists and symbol notes on a booted kernel, each verb
//! read back off its `GET`. No alert fires here: the fake's quote stream
//! sends one row and never moves, so `watches/read` and `watches/clear_log`
//! have no fire to change.

use serde_json::{Value, json};

use super::*;

pub const COVERS: &[(&str, fn())] = &[
    ("desk/{desk}/watches/add", alerts),
    ("desk/{desk}/watches/edit", alerts),
    ("desk/{desk}/watches/pause", alerts),
    ("desk/{desk}/watches/clone", alerts),
    ("desk/{desk}/watches/read", alerts),
    ("desk/{desk}/watches/clear_log", alerts),
    ("desk/{desk}/watches/remove", alerts),
    ("/read/desk/{desk}/watches", alerts),
    ("desk/{desk}/watchlist/add", watchlist_rows),
    ("desk/{desk}/watchlist/remove", watchlist_rows),
    ("desk/{desk}/watchlist/set", watchlist_rows),
    ("desk/{desk}/watchlist/flag", watchlist_rows),
    ("desk/{desk}/watchlist/unflag_all", watchlist_rows),
    ("desk/{desk}/watchlist/create", watchlist_lists),
    ("desk/{desk}/watchlist/rename", watchlist_lists),
    ("desk/{desk}/watchlist/pick", watchlist_lists),
    ("desk/{desk}/watchlist/copy", watchlist_lists),
    ("desk/{desk}/watchlist/clear", watchlist_lists),
    ("desk/{desk}/watchlist/delete", watchlist_lists),
    ("/read/desk/{desk}/watchlist", watchlist_rows),
    ("desk/{desk}/symbol_notes/add", symbol_notes),
    ("desk/{desk}/symbol_notes/edit", symbol_notes),
    ("desk/{desk}/symbol_notes/remove", symbol_notes),
    ("/read/desk/{desk}/symbol_notes", symbol_notes),
];

/// One Desk's wire: its id off `GET /read/desks`.
struct Desk<'a> {
    kernel: &'a Kernel,
    id: String,
}

impl<'a> Desk<'a> {
    fn of(kernel: &'a Kernel) -> Self {
        let (code, desks) = kernel.json("GET", "/read/desks", "");
        assert_eq!(code, 200, "{desks}");
        let rows = desks.as_array().unwrap();
        assert_eq!(rows.len(), 1, "{desks}");
        Desk {
            kernel,
            id: rows[0]["id"].as_str().unwrap().to_string(),
        }
    }

    /// `verb` (`watches/add`) posted with `body`.
    fn post(&self, verb: &str, body: Value) -> (u16, Value) {
        let path = format!("/verb/desk/{}/{verb}", self.id);
        self.kernel.json("POST", &path, &body.to_string())
    }

    /// `verb` posted and answered 200.
    fn ok(&self, verb: &str, body: Value) -> Value {
        let (code, said) = self.post(verb, body);
        assert_eq!(code, 200, "{verb}: {said}");
        said
    }

    /// `verb` posted and refused with `code` and the error word `error`.
    fn refused(&self, verb: &str, body: Value, code: u16, error: &str) {
        let (got, said) = self.post(verb, body);
        assert_eq!((got, said["error"].as_str()), (code, Some(error)), "{said}");
    }

    /// `GET /read/desk/<id>/<what>`.
    fn read(&self, what: &str) -> Value {
        let path = format!("/read/desk/{}/{what}", self.id);
        let (code, said) = self.kernel.json("GET", &path, "");
        assert_eq!(code, 200, "{path}: {said}");
        said
    }

    fn watches(&self) -> Vec<Value> {
        self.read("watches").as_array().unwrap().clone()
    }
}

/// An alert is added, refused as a duplicate, edited (restarted at a new
/// price), paused, cloned, marked read, its log cleared and removed.
#[test]
fn alerts() {
    let kernel = boot();
    let desk = Desk::of(&kernel);
    assert_eq!(desk.watches().len(), 0);

    let level = json!({"symbol": "equity:fake", "when": "crosses_up", "price": 150});
    let added = desk.ok("watches/add", level.clone());
    let id = added["id"].as_str().unwrap().to_string();
    assert_eq!(added["node"], format!("desk/{}/watches/{id}", desk.id));
    desk.refused("watches/add", level, 409, "duplicate");
    let rows = desk.watches();
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(row["id"], id.as_str(), "{row}");
    assert_eq!(
        (&row["symbol"], &row["when"], &row["price"], &row["state"]),
        (
            &json!("equity:FAKE"),
            &json!("crosses_up"),
            &json!(150.0),
            &json!("active")
        )
    );

    desk.ok("watches/edit", json!({"id": id, "price": 160}));
    assert_eq!(desk.watches()[0]["price"], json!(160.0));
    // Count 0: a pinned kernel counts its ids from 1, as this process would mint them.
    let unknown = taji_types::ids::pinned_id(jiff::Timestamp::UNIX_EPOCH, "watch", 0);
    desk.refused(
        "watches/edit",
        json!({"id": unknown.to_string(), "price": 1}),
        404,
        "watch",
    );

    desk.ok("watches/pause", json!({"id": id}));
    assert_eq!(desk.watches()[0]["state"], "paused");
    desk.refused("watches/pause", json!({"id": id}), 409, "not_active");

    let cloned = desk.ok("watches/clone", json!({"ids": [id]}));
    let copy = cloned["ids"][0].as_str().unwrap().to_string();
    let rows = desk.watches();
    assert_eq!(rows.len(), 2, "{rows:?}");
    let copied = rows.iter().find(|row| row["id"] == copy.as_str()).unwrap();
    assert_eq!(
        (&copied["state"], &copied["price"]),
        (&json!("active"), &json!(160.0))
    );

    desk.ok("watches/read", json!({"ids": [id]}));
    desk.ok("watches/clear_log", json!({}));
    assert_eq!(desk.watches().len(), 2);

    let removed = desk.ok("watches/remove", json!({"id": id}));
    assert_eq!(removed["removed"], id.as_str());
    let rows = desk.watches();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["id"], copy.as_str());
}

/// Rows are added (an item once, a section), removed, flagged and unflagged,
/// and the columns and symbol display set.
#[test]
fn watchlist_rows() {
    let kernel = boot();
    let desk = Desk::of(&kernel);
    let symbols = |list: &Value| -> Vec<String> {
        list["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["symbol"].as_str().unwrap().to_string())
            .collect()
    };

    let list = desk.read("watchlist");
    assert_eq!(list["name"], "Watchlist");
    assert_eq!(
        symbols(&list),
        [
            "equity:SPY",
            "equity:QQQ",
            "crypto:BTC/USD",
            "crypto:ETH/USD"
        ]
    );
    desk.ok("watchlist/clear", json!({}));

    desk.ok("watchlist/add", json!({"symbol": "equity:fake"}));
    desk.refused(
        "watchlist/add",
        json!({"symbol": "equity:FAKE"}),
        409,
        "duplicate",
    );
    desk.ok("watchlist/add", json!({"symbol": "equity:ZED"}));
    desk.ok("watchlist/add", json!({"symbol": "###Tech", "at": 0}));
    assert_eq!(
        symbols(&desk.read("watchlist")),
        ["###Tech", "equity:FAKE", "equity:ZED"]
    );

    let removed = desk.ok("watchlist/remove", json!({"symbol": "equity:ZED"}));
    assert_eq!(removed["removed"], "equity:ZED");
    assert_eq!(symbols(&desk.read("watchlist")), ["###Tech", "equity:FAKE"]);

    desk.ok(
        "watchlist/set",
        json!({"columns": ["volume", "last"], "logo": false, "show": "name"}),
    );
    let list = desk.read("watchlist");
    assert_eq!(
        (&list["columns"], &list["logo"], &list["show"]),
        (&json!(["last", "volume"]), &json!(false), &json!("name"))
    );

    desk.ok(
        "watchlist/set",
        json!({"columns": [{"product": {"name": "quotes", "column": "bid", "label": "x"}}, "last"]}),
    );
    assert_eq!(
        desk.read("watchlist")["columns"],
        json!(["last", {"product": {"name": "quotes", "column": "bid", "label": "Bid"}}])
    );
    desk.refused(
        "watchlist/set",
        json!({"columns": [{"product": {"name": "chains", "column": "strike"}}]}),
        400,
        "bad_column",
    );

    desk.ok(
        "watchlist/flag",
        json!({"symbol": "equity:FAKE", "flag": "red"}),
    );
    assert_eq!(
        desk.read("watchlist")["flags"],
        json!({"equity:FAKE": "red"})
    );
    desk.ok("watchlist/unflag_all", json!({}));
    assert_eq!(desk.read("watchlist")["flags"], json!({}));
}

/// Lists are created, renamed, picked, copied, cleared and deleted; the
/// active one cannot be deleted.
#[test]
fn watchlist_lists() {
    let kernel = boot();
    let desk = Desk::of(&kernel);
    let names = |list: &Value| -> Vec<String> {
        list["lists"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["name"].as_str().unwrap().to_string())
            .collect()
    };

    desk.ok("watchlist/clear", json!({}));
    desk.ok("watchlist/add", json!({"symbol": "equity:FAKE"}));
    desk.ok("watchlist/create", json!({"name": "Futures"}));
    let list = desk.read("watchlist");
    assert_eq!(list["name"], "Futures");
    assert_eq!(names(&list), ["Futures", "Watchlist"]);
    assert_eq!(list["rows"], json!([]));
    desk.refused(
        "watchlist/create",
        json!({"name": "Futures"}),
        409,
        "duplicate",
    );

    desk.ok("watchlist/rename", json!({"name": "Index"}));
    assert_eq!(names(&desk.read("watchlist")), ["Index", "Watchlist"]);

    desk.ok("watchlist/pick", json!({"name": "Watchlist"}));
    let list = desk.read("watchlist");
    assert_eq!(list["name"], "Watchlist");
    assert_eq!(list["rows"][0]["symbol"], "equity:FAKE");

    desk.ok("watchlist/copy", json!({"name": "Spare"}));
    let list = desk.read("watchlist");
    assert_eq!(list["name"], "Spare");
    assert_eq!(list["rows"][0]["symbol"], "equity:FAKE");

    desk.ok("watchlist/clear", json!({}));
    assert_eq!(desk.read("watchlist")["rows"], json!([]));

    desk.refused(
        "watchlist/delete",
        json!({"name": "Spare"}),
        409,
        "list_shown",
    );
    desk.ok("watchlist/delete", json!({"name": "Index"}));
    assert_eq!(names(&desk.read("watchlist")), ["Spare", "Watchlist"]);
}

/// Notes are added on a symbol and on none, narrowed by `symbols`, edited
/// (made newest) and removed.
#[test]
fn symbol_notes() {
    let kernel = boot();
    let desk = Desk::of(&kernel);

    assert_eq!(desk.read("symbol_notes"), json!([]));
    let added = desk.ok(
        "symbol_notes/add",
        json!({"symbol": "equity:fake", "text": "gap fill"}),
    );
    let fake = added["id"].as_str().unwrap().to_string();
    assert_eq!(added["node"], format!("desk/{}/symbol_notes", desk.id));
    let added = desk.ok("symbol_notes/add", json!({"text": "rates day"}));
    let free = added["id"].as_str().unwrap().to_string();

    let notes = desk.read("symbol_notes");
    let ids: Vec<&Value> = notes.as_array().unwrap().iter().map(|n| &n["id"]).collect();
    assert_eq!(ids, [free.as_str(), fake.as_str()]);
    let narrowed = desk.read("symbol_notes?symbols=equity:FAKE");
    assert_eq!(narrowed.as_array().unwrap().len(), 1, "{narrowed}");
    assert_eq!(
        (&narrowed[0]["symbol"], &narrowed[0]["text"]),
        (&json!("equity:FAKE"), &json!("gap fill"))
    );
    assert_eq!(notes[0]["symbol"], Value::Null);

    desk.ok("symbol_notes/edit", json!({"id": fake, "text": "filled"}));
    let notes = desk.read("symbol_notes");
    assert_eq!(
        (&notes[0]["id"], &notes[0]["text"]),
        (&json!(fake), &json!("filled"))
    );

    desk.ok("symbol_notes/remove", json!({"id": fake}));
    let notes = desk.read("symbol_notes");
    assert_eq!(notes.as_array().unwrap().len(), 1, "{notes}");
    assert_eq!(notes[0]["id"], free.as_str());
    let (code, _) = desk.post("symbol_notes/remove", json!({"id": fake}));
    assert_eq!(code, 404);
}
