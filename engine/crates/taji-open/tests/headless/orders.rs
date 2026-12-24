//! Orders on `taji_sim`: the ticket's draft, preview, a place per equity
//! order word, cancel, cancel_all and reprice, market, close and reverse of a
//! position, and a plan over it, read back off `orders`, `fills`, `ticket`,
//! `account`, the positions stream, `trades`, `analytics`, `plans` and the book.
//! A resting order sits far from the fake's last (101.15), so no session and no
//! wall clock decides whether it fills.

use serde_json::{Value, json};

use super::kernel::Kernel;
use super::{boot, boot_at, boot_in, stream};

pub const COVERS: &[(&str, fn())] = &[
    (
        "trading/{account}/draft/stage",
        a_draft_is_staged_edited_cleared_kept_through_a_relaunch_and_placed,
    ),
    (
        "trading/{account}/draft/edit",
        a_draft_is_staged_edited_cleared_kept_through_a_relaunch_and_placed,
    ),
    (
        "trading/{account}/draft/clear",
        a_draft_is_staged_edited_cleared_kept_through_a_relaunch_and_placed,
    ),
    (
        "trading/{account}/draft/place",
        a_draft_is_staged_edited_cleared_kept_through_a_relaunch_and_placed,
    ),
    (
        "/read/trading/taji_sim/ticket",
        a_draft_is_staged_edited_cleared_kept_through_a_relaunch_and_placed,
    ),
    ("trading/orders/{class}/preview", classes),
    ("trading/orders/{class}/place", classes),
    ("/read/trading/taji_sim/fills", classes),
    (
        "/read/trading/taji_sim/orders",
        a_resting_order_is_cancelled_or_repriced,
    ),
    (
        "trading/{account}/orders/{order}/cancel",
        a_resting_order_is_cancelled_or_repriced,
    ),
    ("/read/events", a_resting_order_is_cancelled_or_repriced),
    (
        "trading/{account}/orders/cancel_all",
        a_resting_order_is_cancelled_or_repriced,
    ),
    (
        "trading/{account}/orders/{order}/reprice",
        a_resting_order_is_cancelled_or_repriced,
    ),
    ("trading/{account}/account/market", positions),
    ("/read/busy", positions),
    ("/read/trading/taji_sim/account", positions),
    ("/ws/market/positions", positions),
    ("trading/{account}/positions/{symbol}/close", positions),
    ("trading/{account}/positions/{symbol}/reverse", positions),
    ("trading/{account}/positions/{contract}/exercise", positions),
    ("/read/trading/taji_sim/trades", positions),
    ("/read/trading/taji_sim/analytics", positions),
    ("/read/trading/book", positions),
    ("/read/trading/book/trades", positions),
    ("/read/trading/book/orders", positions),
    ("/read/trading/book/fills", positions),
    ("trading/{account}/plans/open", plans),
    ("trading/{account}/plans/arm", plans),
    ("trading/{account}/plans/disarm", plans),
    ("trading/{account}/plans/discard", plans),
    ("/read/trading/exits", plans),
];

const TICKET: &str = "/read/trading/taji_sim/ticket";
const FILLS: &str = "/read/trading/taji_sim/fills";
const PLANS: &str = "/read/trading/taji_sim/plans";

impl Kernel {
    pub(super) fn post(&self, path: &str, body: &Value) -> (u16, Value) {
        self.json("POST", path, &body.to_string())
    }

    pub(super) fn read(&self, path: &str) -> Value {
        let (code, said) = self.json("GET", path, "");
        assert_eq!(code, 200, "{path}: {said}");
        said
    }

    /// `read(path)` once `done` holds of it, read again on each change.
    pub(super) fn until(&self, path: &str, done: impl Fn(&Value) -> bool) -> Value {
        self.settled(path, || Some(self.read(path)).filter(&done))
    }

    /// The `orders` row (`?working=1`'s with `working`) of intent `id`, once
    /// `done` holds of it.
    pub(super) fn order(&self, id: &str, working: bool, done: impl Fn(&Value) -> bool) -> Value {
        let path = format!(
            "/read/trading/taji_sim/orders{}",
            if working { "?working=1" } else { "" }
        );
        let of = |said: &Value| {
            said["rows"]
                .as_array()
                .and_then(|rows| rows.iter().find(|row| row["intent_id"] == id))
                .cloned()
        };
        of(&self.until(&path, |said| of(said).is_some_and(|row| done(&row)))).unwrap()
    }

    /// `qty` of `FAKE` sent at market on `taji_sim`.
    pub(super) fn market(&self, side: &str, qty: &str) {
        let (code, said) = self.post(
            "/verb/trading/taji_sim/account/market",
            &json!({"symbol": "equity:FAKE", "side": side, "qty": qty}),
        );
        assert_eq!(code, 202, "{said}");
    }

    /// The `account` read once `FAKE`'s net is `net` (`"0"` also when no row).
    pub(super) fn position(&self, net: &str) -> Value {
        let at = |said: &Value| {
            said["positions"]
                .as_array()
                .and_then(|rows| rows.iter().find(|row| row["item"] == "equity:FAKE"))
                .map_or("0".to_string(), |row| {
                    row["net"].as_str().unwrap().to_string()
                })
        };
        self.until("/read/trading/taji_sim/account", |said| at(said) == net)
    }

    /// One `FAKE` bought on `taji_sim` at `entry`, `Gtc`: its intent id, off
    /// the newest `orders` row that sends `entry`, since the place answers none.
    pub(super) fn buy(&self, entry: Value) -> String {
        let kind = json!({"Order": {
            "instrument": {"Equity": {"symbol": "FAKE"}},
            "side": "Buy", "qty": "1", "entry": entry, "tif": "Gtc",
        }});
        let (code, placed) = self.post(
            "/verb/trading/orders/equity/place",
            &json!({"kind": kind, "account": "taji_sim"}),
        );
        assert_eq!(code, 202, "{kind}: {placed}");
        let sent = |row: &Value| row["intent"]["kind"]["Order"]["entry"] == entry;
        let said = self.until("/read/trading/taji_sim/orders", |said| {
            said["rows"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(sent))
        });
        let row = said["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| sent(row));
        row.unwrap()["intent_id"].as_str().unwrap().to_string()
    }
}

/// An edit with nothing staged is refused. A limit staged on the ticket is
/// edited, each edit naming the rev the last answer gave, its quantity and then
/// its price and side, each read back off the ticket. It is cleared and staged
/// again; the kernel stopped, the next launch judges and prices it again with
/// nothing edited on it, under a rev of its own: the one it was staged with
/// sends nothing.
#[test]
fn a_draft_is_staged_edited_cleared_kept_through_a_relaunch_and_placed() {
    let mut kernel = boot();
    let edit = |body: Value| kernel.post("/verb/trading/taji_sim/draft/edit", &body);
    let (code, said) = edit(json!({"qty": "3", "rev": "00000000-0000-0000-0000-000000000000"}));
    assert_eq!(
        (code, said["error"].as_str()),
        (409, Some("nothing_staged")),
        "{said}"
    );

    let stage = json!({
        "symbol": "equity:FAKE", "side": "buy", "price": "50", "spot": "101.15",
        "qty": "1", "order_type": "limit", "tif": "GTC",
    });
    let (code, staged) = kernel.post("/verb/trading/taji_sim/draft/stage", &stage);
    assert_eq!(code, 200, "{staged}");
    let face = kernel.read(TICKET);
    assert_eq!(face["rev"], staged["rev"], "{face}");
    assert_eq!(face["header"], "FAKE · BUY · LIMIT 50.00", "{face}");

    let (code, edited) = edit(json!({"qty": "3", "rev": staged["rev"]}));
    assert_eq!(code, 200, "{edited}");
    let face = kernel.read(TICKET);
    assert_eq!(face["rev"], edited["rev"], "{face}");
    assert_eq!(face["header"], "FAKE · BUY · LIMIT 50.00", "{face}");
    assert_eq!(face["stats"][0]["value"], "3", "{face}");
    let (code, edited) = edit(json!({"price": "55", "side": "sell", "rev": edited["rev"]}));
    assert_eq!(code, 200, "{edited}");
    let face = kernel.read(TICKET);
    assert_eq!(face["rev"], edited["rev"], "{face}");
    assert_eq!(face["header"], "FAKE · SELL · LIMIT 55.00", "{face}");
    assert_eq!(face["stats"][0]["value"], "3", "{face}");

    let (code, cleared) = kernel.post("/verb/trading/taji_sim/draft/clear", &json!({}));
    assert_eq!(code, 200, "{cleared}");
    assert_eq!(kernel.read(TICKET), json!({"staged": false}));

    let (code, staged) = kernel.post("/verb/trading/taji_sim/draft/stage", &stage);
    assert_eq!(code, 200, "{staged}");
    let clear = |face: &Value| face["disposition"]["chip"] == "ADVISORY · CLEAR";
    kernel.until(TICKET, clear);

    let root = std::mem::replace(&mut kernel.root, tempfile::tempdir().unwrap());
    drop(kernel);
    let kernel = boot_in(root);
    let face = kernel.until(TICKET, clear);
    assert_eq!(face["header"], "FAKE · BUY · LIMIT 50.00", "{face}");

    let place =
        |rev: &Value| kernel.post("/verb/trading/taji_sim/draft/place", &json!({ "rev": rev }));
    let (code, said) = place(&staged["rev"]);
    assert_eq!(code, 409, "{said}");
    let (code, placed) = place(&face["rev"]);
    assert_eq!(code, 202, "{placed}");
    let id = placed["intent_id"].as_str().expect("an intent id");
    let row = kernel.order(id, true, |row| row["line_state"] == "WORKING");
    assert_eq!(row["price_now"], "50", "{row}");
}

/// Under a pinned clock an intent id counts the intents minted before it: a
/// stage's rev and a place each take the next, and nothing that passes while the
/// draft waits mints one, neither a re-quote, the ticket's verdict on the draft
/// nor a read of its face, else a placed order's id shifts with how often the
/// face was read.
#[test]
fn under_a_pinned_clock_a_stage_and_a_place_alone_mint_intent_ids() {
    let pin = "2026-12-04T15:30:00Z";
    let kernel = boot_at(pin);
    let stage = json!({
        "symbol": "equity:FAKE", "side": "buy", "price": "50", "spot": "101.15",
        "qty": "1", "order_type": "limit", "tif": "GTC",
    });
    // The id of a place, `wait` run between its stage and it.
    let placed = |wait: &dyn Fn()| {
        let (code, staged) = kernel.post("/verb/trading/taji_sim/draft/stage", &stage);
        assert_eq!(code, 200, "{staged}");
        wait();
        let (code, placed) = kernel.post(
            "/verb/trading/taji_sim/draft/place",
            &json!({"rev": staged["rev"]}),
        );
        assert_eq!(code, 202, "{placed}");
        placed["intent_id"]
            .as_str()
            .expect("an intent id")
            .to_string()
    };
    for n in [2, 4] {
        // Each answer is a kernel turn.
        let id = placed(&|| {
            for _ in 0..5 {
                kernel.read("/read/desks");
            }
        });
        let want = taji_types::ids::pinned_id(pin.parse().unwrap(), "intent", n).to_string();
        assert_eq!(id, want, "intent {n}");
    }

    let place = |reads: usize| {
        let id = placed(&|| {
            kernel.until(TICKET, |face| {
                face["disposition"]["chip"] == "ADVISORY · CLEAR"
            });
            for _ in 0..reads {
                kernel.read(TICKET);
            }
        });
        u32::from_str_radix(&id[id.len() - 8..], 16).unwrap()
    };
    let (first, second, read) = (place(0), place(0), place(10));
    assert_eq!(read - second, second - first, "ten reads moved the count");
}

/// Preview a market buy, then place one per equity word: the market buy fills
/// at the fake's last, `Gtc` or the previewed `Day`; a limit, stop, stop-limit
/// and trailing stop far from it rest.
#[test]
fn classes() {
    let kernel = boot();
    let market = json!({"Order": {
        "instrument": {"Equity": {"symbol": "FAKE"}},
        "side": "Buy", "qty": "1", "entry": "Market", "tif": "Day",
    }});
    let (code, preview) = kernel.post(
        "/verb/trading/orders/equity/preview",
        &json!({"kind": market, "account": "taji_sim"}),
    );
    assert_eq!(code, 200, "{preview}");
    assert_eq!(preview["rows"][0]["verdict"], "chosen", "{preview}");

    let id = kernel.buy(json!("Market"));
    let fills = kernel.until(FILLS, |fills| {
        fills.as_array().is_some_and(|rows| !rows.is_empty())
    });
    let fill = &fills[0];
    assert_eq!(fill["id"], id.as_str(), "{fill}");
    assert_eq!(fill["item"], "equity:FAKE", "{fill}");
    // No `ref_price` named: the kernel reads it off the fake's quote, and the
    // sim fills a market buy there.
    assert_eq!(fill["price"], "101.15", "{fill}");
    let row = kernel.order(&id, false, |row| !row["avg_fill_price"].is_null());
    assert_eq!(row["avg_fill_price"], "101.15", "{row}");

    let (code, placed) = kernel.post(
        "/verb/trading/orders/equity/place",
        &json!({"kind": market, "account": "taji_sim"}),
    );
    assert_eq!(code, 202, "{placed}");
    let fills = kernel.until(FILLS, |fills| {
        fills.as_array().is_some_and(|rows| rows.len() == 2)
    });
    for fill in fills.as_array().unwrap() {
        assert_eq!(fill["item"], "equity:FAKE", "{fill}");
        assert_eq!(fill["qty"], "1", "{fill}");
        assert_eq!(fill["price"], "101.15", "{fill}");
    }

    for entry in [
        json!({"Limit": "50"}),
        json!({"Stop": "200"}),
        json!({"StopLimit": {"stop": "200", "limit": "201"}}),
        json!({"TrailingStop": {"Amount": "50"}}),
    ] {
        let id = kernel.buy(entry.clone());
        let row = kernel.order(&id, true, |row| row["line_state"] == "WORKING");
        assert_eq!(row["resting_qty"], "1", "{entry}: {row}");
    }
}

/// Cancel one resting limit, then cancel_all over two more, then move a last
/// one's price.
#[test]
fn a_resting_order_is_cancelled_or_repriced() {
    let kernel = boot();
    let id = kernel.buy(json!({"Limit": "50"}));
    kernel.order(&id, true, |row| row["line_state"] == "WORKING");
    let (code, said) = kernel.json(
        "POST",
        &format!("/verb/trading/taji_sim/orders/{id}/cancel"),
        "",
    );
    assert_eq!(code, 202, "{said}");
    let row = kernel.order(&id, false, |row| !row["ended_utc"].is_null());
    assert_eq!(row["state"], "Canceled", "{row}");
    let kinds = |said: &Value| -> Vec<String> {
        said["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["order"] == id.as_str())
            .map(|row| row["kind"].as_str().unwrap().to_string())
            .collect()
    };
    let events = kernel.until("/read/events", |said| {
        kinds(said).contains(&"cancelled".to_string())
    });
    assert_eq!(kinds(&events), ["placed", "cancelled"], "{events}");
    let after = kernel.read(&format!("/read/events?after={}", events["seq"]));
    assert!(kinds(&after).is_empty(), "{after}");

    let ids = [
        kernel.buy(json!({"Limit": "49"})),
        kernel.buy(json!({"Limit": "48"})),
    ];
    for id in &ids {
        kernel.order(id, true, |row| row["line_state"] == "WORKING");
    }
    let (code, said) = kernel.json("POST", "/verb/trading/taji_sim/orders/cancel_all", "");
    assert_eq!(code, 200, "{said}");
    assert_eq!(said["answer"], "CANCELLED 2 of 2", "{said}");
    let working = kernel.read("/read/trading/taji_sim/orders?working=1");
    assert_eq!(working["rows"], json!([]), "{working}");

    let id = kernel.buy(json!({"Limit": "47"}));
    kernel.order(&id, true, |row| row["line_state"] == "WORKING");
    let (code, said) = kernel.post(
        &format!("/verb/trading/taji_sim/orders/{id}/reprice"),
        &json!({"price": "51"}),
    );
    assert_eq!(code, 202, "{said}");
    // The 202 comes before the venue answers; the receipt is written only once
    // the row has moved, so a row that says it says `price_now` too.
    let row = kernel.order(&id, true, |row| row["answer"] == "REPRICED 51.00");
    assert_eq!(row["price_now"], "51", "{row}");
}

/// A market buy, closed and bought again then reversed, read back off the
/// account, the positions stream, its trades and analytics and the book; the
/// sim refuses exercise. Nothing runs that Quit would stop.
#[test]
fn positions() {
    let kernel = boot();
    kernel.market("buy", "2");
    let held = kernel.position("2");
    let row = &held["positions"][0];
    // The market buy fills at the fake's last, 101.15.
    assert_eq!(
        (&row["item"], &row["basis"]),
        (&json!("equity:FAKE"), &json!("101.15")),
        "{row}"
    );
    let mut market = stream::open(&kernel, "/ws/market", json!({}));
    stream::send(
        &mut market,
        json!({"type": "stream", "id": "p", "product": "positions", "accounts": ["taji_sim"]}),
    );
    let (frame, _) = stream::until(&mut market, "positions", |(h, _)| {
        h["type"] == "rows" && h["id"] == "p" && h["view"] == "positions"
    });
    let streamed = (frame["rows"].as_array().unwrap().iter())
        .find(|r| r["body"]["item"] == "equity:FAKE")
        .unwrap_or_else(|| panic!("{frame}"));
    assert_eq!(
        (&streamed["body"]["net"], &streamed["body"]["basis"]),
        (&json!("2"), &json!("101.15")),
        "{frame}"
    );

    let (code, said) = kernel.post("/verb/trading/taji_sim/positions/FAKE/close", &json!({}));
    assert_eq!(code, 202, "{said}");
    kernel.position("0");
    let trades = kernel.read("/read/trading/taji_sim/trades");
    assert_eq!(trades["rows_total"], 1, "{trades}");
    let trip = &trades["rows"][0];
    assert_eq!(trip["side"], "long", "{trip}");
    assert_eq!(trip["qty"], "2", "{trip}");
    assert_eq!(trip["entry_price"], "101.15", "{trip}");
    assert_eq!(trip["exit_price"], "101.15", "{trip}");
    let analytics = kernel.read("/read/trading/taji_sim/analytics");
    assert_eq!(analytics["trades"], 1, "{analytics}");
    assert_eq!(analytics["net"], "0", "{analytics}");

    let book = kernel.read("/read/trading/book");
    assert_eq!(book["stage"], "paper", "{book}");
    assert_eq!(book["accounts"][0]["id"], "taji_sim", "{book}");
    let trades = kernel.read("/read/trading/book/trades");
    assert_eq!(trades["rows_total"], 1, "{trades}");
    assert_eq!(trades["rows"][0]["account"], "taji_sim", "{trades}");
    let orders = kernel.read("/read/trading/book/orders");
    assert_eq!(orders["rows_total"], 0, "{orders}");
    let fills = kernel.read("/read/trading/book/fills");
    let sides: Vec<&Value> = fills
        .as_array()
        .unwrap()
        .iter()
        .map(|f| &f["side"])
        .collect();
    assert_eq!(sides, ["Buy", "Sell"], "{fills}");

    kernel.market("buy", "1");
    kernel.position("1");
    let (code, said) = kernel.post("/verb/trading/taji_sim/positions/FAKE/reverse", &json!({}));
    assert_eq!(code, 202, "{said}");
    kernel.position("-1");

    let (code, said) = kernel.post(
        "/verb/trading/taji_sim/positions/AAPL261218C00150000/exercise",
        &json!({}),
    );
    assert_eq!(code, 409, "{said}");
    assert_eq!(said["error"], "unsupported", "{said}");

    let (code, busy) = kernel.json("GET", "/read/busy", "");
    assert_eq!((code, busy), (200, json!({ "running": [], "held": [] })));
}

/// A plan over held shares: opened, armed as an OCO pair at the venue, disarmed
/// and discarded. Both legs rest at the venue, so Taji holds none.
#[test]
fn plans() {
    let kernel = boot();
    kernel.market("buy", "2");
    kernel.position("2");
    let symbol = json!({"symbol": "equity:FAKE"});
    let (code, said) = kernel.post(
        "/verb/trading/taji_sim/plans/open",
        &json!({"symbol": "equity:FAKE", "stop": "90", "takes": ["110"], "runner": false}),
    );
    assert_eq!(code, 200, "{said}");
    let plans = kernel.read(PLANS);
    assert_eq!(plans[0]["armed"], false, "{plans}");
    assert_eq!(
        plans[0]["tranches"],
        json!([{"id": "tp1", "on": null, "qty": "2", "stop": "90", "take": "110"}]),
        "{plans}"
    );

    let arm = json!({"symbol": "equity:FAKE", "plan_rev": plans[0]["rev"]});
    let (code, said) = kernel.post("/verb/trading/taji_sim/plans/arm", &arm);
    assert_eq!(code, 202, "{said}");
    kernel.until(PLANS, |plans| plans[0]["armed"] == true);
    let working = kernel.until("/read/trading/taji_sim/orders?working=1", |said| {
        said["rows_total"] == 1
    });
    let exits = &working["rows"][0]["intent"]["kind"]["Order"]["exits"];
    assert_eq!(
        exits,
        &json!([{"qty": "2", "stop": {"price": "90"}, "take": "110"}])
    );
    assert_eq!(kernel.read("/read/trading/exits")["rows"], json!([]));

    let (code, said) = kernel.post("/verb/trading/taji_sim/plans/disarm", &symbol);
    assert_eq!(code, 202, "{said}");
    kernel.until(PLANS, |plans| plans[0]["armed"] == false);
    kernel.until("/read/trading/taji_sim/orders?working=1", |said| {
        said["rows_total"] == 0
    });

    let (code, said) = kernel.post("/verb/trading/taji_sim/plans/discard", &symbol);
    assert_eq!(code, 200, "{said}");
    assert_eq!(kernel.read(PLANS), json!([]));
}

/// A place repeated under its `intent_id` after the kernel was killed and
/// launched again over the same state answers 200 with that id, and places
/// nothing more.
#[test]
fn a_repeat_after_a_relaunch_places_nothing() {
    let mut kernel = boot();
    let id = taji_types::ids::mint("intent").to_string();
    let kind = json!({"Order": {
        "instrument": {"Equity": {"symbol": "FAKE"}},
        "side": "Buy", "qty": "1", "entry": {"Limit": "50"}, "tif": "Gtc",
    }});
    let place = json!({"kind": kind, "account": "taji_sim", "intent_id": id});
    let (code, placed) = kernel.post("/verb/trading/orders/equity/place", &place);
    assert_eq!((code, &placed["intent_id"]), (202, &json!(id)), "{placed}");
    kernel.order(&id, true, |row| row["line_state"] == "WORKING");

    let root = std::mem::replace(&mut kernel.root, tempfile::tempdir().unwrap());
    drop(kernel);
    let kernel = boot_in(root);
    let (code, again) = kernel.post("/verb/trading/orders/equity/place", &place);
    assert_eq!(
        (code, again),
        (
            200,
            json!({"node": format!("trading/taji_sim/orders/{id}"), "intent_id": id})
        )
    );
    let orders = kernel.read("/read/trading/taji_sim/orders");
    assert_eq!(orders["rows_total"], 1, "{orders}");
}
