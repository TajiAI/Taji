//! `link.prefer`: the standing answer to "which account, which provider", per
//! instrument class or kind of data, and whether the router may choose at all (`routing`), at
//! `<state_dir>/prefer.json`.
//!
//! A preference is a preference. `"intelligent"` leaves an `orders` class to
//! the rule (`taji_trading::route`), and a handle is taken only where it is on
//! the order's side and capable — the paper/live line is the live-intent rule's, never a
//! setting's. One `orders` value per class serves both sides, so a paper handle
//! is simply ignored for a live order and the route's `why` says so. A `data`
//! class is the user's order of sources, `[]` leaving it to the hub's rule
//! (`taji_trading::hub::source`). A `products` list orders one data product of
//! every class, ahead of its class's list.

use crate::wire::Code;
use std::collections::BTreeMap;
use std::path::Path;

use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;
use taji_brokerage::{DataProduct, InstrumentClass, ProviderId};
use taji_trading::hub::PREFER_FILE as FILE;
use taji_trading::hub::{data_words, products};
use taji_trading::route::INTELLIGENT;

/// What a `link/prefer` names beside its `kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    Class(InstrumentClass),
    Product(DataProduct),
}

impl Over {
    /// Whether `p`'s facts read it in some product, or for some class.
    fn read_by(self, p: ProviderId) -> bool {
        let mut reads = products::reads(p).iter();
        match self {
            Self::Class(class) => reads.any(|(of, ..)| *of == class),
            // `hub/sources/economic.rs` picks its source by role, no list asked.
            Self::Product(DataProduct::Economic) => false,
            Self::Product(product) => {
                reads.any(|(_, of, _)| *of == product)
                    || (products::unclassed(p).iter()).any(|(of, _)| *of == product)
            }
        }
    }
}

/// The standing answer to "which account, which provider", as `link/prefer` writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Prefer {
    /// Every instrument class and the user's order of sources for its data, each a provider's word or a handle; `[]` leaves it to the hub's rule.
    pub data: BTreeMap<String, Vec<String>>,
    /// Each orderable class and its account: `intelligent` (the router's rule) or a handle off `link.accounts`.
    pub orders: BTreeMap<String, String>,
    /// Each data product (`news`, `bars`) the user ordered sources for, in every class, ahead of `data`'s list for the class; one with no list is absent, and the field with none.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub products: BTreeMap<String, Vec<String>>,
    pub routing: Routing,
}

/// Whether the router may choose an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Routing {
    /// The router chooses among approved rows.
    Auto,
    /// Every unnamed choice is `account_required`.
    Explicit,
}

/// The whole node, every class present: a file that is missing or short of a
/// class reads `"intelligent"` (`orders`) or `[]` (`data`) there, because that
/// is what an unanswered question means. A file that is there and does not
/// read is no answer to read as "auto": its `routing` is `explicit`, so no
/// order is routed on a guess until the user sets it.
#[must_use]
pub fn read_at(state_dir: &Path) -> Prefer {
    let held = match std::fs::read_to_string(state_dir.join(FILE)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
        Ok(text) => serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    if let Err(e) = &held {
        log::warn!("prefer: {FILE} does not read ({e}); routing is explicit");
    }
    let unreadable = held.is_err();
    let held = held.unwrap_or(Value::Null);
    Prefer {
        data: (InstrumentClass::ALL.iter())
            .map(|class| {
                let words = data_words(&held["data"][class.wire()]);
                (class.wire().to_string(), words)
            })
            .collect(),
        orders: (InstrumentClass::ORDERABLE.iter())
            .map(|class| {
                let word = held["orders"][class.wire()].as_str().unwrap_or(INTELLIGENT);
                (class.wire().to_string(), word.to_string())
            })
            .collect(),
        products: (held["products"].as_object().into_iter().flatten())
            .map(|(product, list)| (product.clone(), data_words(list)))
            .filter(|(_, words)| !words.is_empty())
            .collect(),
        routing: if unreadable || held["routing"] == "explicit" {
            Routing::Explicit
        } else {
            Routing::Auto
        },
    }
}

/// `link/prefer`: the value written once it is one this device can follow — for
/// `orders` a handle off `link.accounts` whose venue trades the class; for
/// `data` a list, each word once, each linked here (a provider in `data`, the
/// linked ones, or a handle) or already in the class's or product's list, and
/// reading it.
///
/// # Errors
/// `unlinked`, `incapable`, `kind`, `class`, `value` or `write`.
pub fn set_at(
    state_dir: &Path,
    kind: &str,
    over: Option<Over>,
    value: &Value,
    data: &[ProviderId],
) -> Result<Prefer, Code> {
    if let Some(over) = over
        && kind == "data"
    {
        let mut node = read_at(state_dir);
        let listed = match over {
            Over::Class(class) => node.data.remove(class.wire()),
            Over::Product(product) => node.products.remove(product.wire()),
        }
        .unwrap_or_default();
        let words = value.as_array().ok_or(Code::Value)?;
        for (i, word) in words.iter().enumerate() {
            let word = word.as_str().ok_or(Code::Value)?;
            if words[..i].iter().any(|before| before == word) {
                return Err(Code::Value);
            }
            data_word(state_dir, over, word, &listed, data)?;
        }
    } else if let Some(Over::Class(class)) = over
        && let Some(handle) = value.as_str().filter(|word| *word != INTELLIGENT)
    {
        let row = taji_trading::accounts::read_all(state_dir)
            .into_iter()
            .find(|row| row.id == handle)
            .ok_or(Code::Unlinked)?;
        if crate::wire::coverage::capable(row.brokerage.venue(), class).trade == Some(false) {
            return Err(Code::Incapable);
        }
    }
    write(state_dir, kind, over, value)
}

/// One `data` word for `over`: linked, or already `listed`, and its facts
/// read it ([`Over::read_by`]). A listed word whose plugin's facts are not
/// composed (a plugin disabled) stays.
fn data_word(
    state_dir: &Path,
    over: Over,
    word: &str,
    listed: &[String],
    data: &[ProviderId],
) -> Result<(), Code> {
    let known = ProviderId::from_wire(word).filter(|p| taji_trading::hub::seat(*p).is_some());
    let (linked, provider) = match known {
        Some(p) => (data.contains(&p), Some(p)),
        None => match (taji_trading::accounts::read_all(state_dir).into_iter())
            .find(|row| row.id == word)
        {
            Some(row) => (
                true,
                row.brokerage
                    .venue()
                    .and_then(taji_trading::venues::provider),
            ),
            None => (false, None),
        },
    };
    if !linked && !listed.iter().any(|held| held == word) {
        return Err(Code::Unlinked);
    }
    match provider {
        Some(p) if !over.read_by(p) => Err(Code::Incapable),
        None if linked => Err(Code::Incapable),
        _ => Ok(()),
    }
}

/// Write one value. `kind` is `orders`, `class` one of its classes and `value`
/// `"intelligent"` or a handle; or `data`, any `class` and `value` a list of
/// words [`set_at`] checked; or `routing`, no class, and `value` `"auto"` or
/// `"explicit"`.
///
/// # Errors
/// `kind`, `class`, `value` or the filesystem's own words.
pub fn write_at(
    state_dir: &Path,
    kind: &str,
    class: Option<InstrumentClass>,
    value: &Value,
) -> Result<Prefer, Code> {
    write(state_dir, kind, class.map(Over::Class), value)
}

/// [`write_at`], a `data` list a product's too.
fn write(state_dir: &Path, kind: &str, over: Option<Over>, value: &Value) -> Result<Prefer, Code> {
    let mut node = read_at(state_dir);
    match kind {
        "routing" => {
            node.routing = match value.as_str() {
                Some("auto") => Routing::Auto,
                Some("explicit") => Routing::Explicit,
                _ => return Err(Code::Value),
            };
        }
        "orders" => {
            let class = match over {
                Some(Over::Class(class)) if InstrumentClass::ORDERABLE.contains(&class) => class,
                _ => return Err(Code::Class),
            };
            let word = value.as_str().ok_or(Code::Value)?;
            (node.orders).insert(class.wire().to_string(), word.to_string());
        }
        "data" => {
            let words = (value.as_array().into_iter().flatten())
                .map(|word| word.as_str().map(str::to_string))
                .collect::<Option<Vec<_>>>()
                .ok_or(Code::Value)?;
            match over.ok_or(Code::Class)? {
                Over::Class(class) => {
                    node.data.insert(class.wire().to_string(), words);
                }
                Over::Product(product) if words.is_empty() => {
                    node.products.remove(product.wire());
                }
                Over::Product(product) => {
                    node.products.insert(product.wire().to_string(), words);
                }
            }
        }
        _ => return Err(Code::Kind),
    }
    let body = serde_json::to_string_pretty(&node).map_err(|_| Code::Write)? + "\n";
    taji_persist::write_atomic(&state_dir.join(FILE), body.as_bytes()).map_err(|_| Code::Write)?;
    Ok(node)
}

/// Every value naming `account` (a handle or a provider word) is dropped: an
/// `orders` value goes back to `"intelligent"`, a `data` or `products` list
/// loses the word.
/// Called when a provider is unlinked: a preference for one this device no
/// longer has is a rule nobody can follow.
pub fn forget_at(state_dir: &Path, account: &str) {
    let mut node = read_at(state_dir);
    let mut moved = false;
    for word in node.orders.values_mut().filter(|word| *word == account) {
        *word = INTELLIGENT.to_string();
        moved = true;
    }
    for words in (node.data.values_mut()).chain(node.products.values_mut()) {
        let before = words.len();
        words.retain(|word| word != account);
        moved |= words.len() != before;
    }
    node.products.retain(|_, words| !words.is_empty());
    if moved
        && let Ok(body) = serde_json::to_string_pretty(&node)
        && let Err(e) = taji_persist::write_atomic(&state_dir.join(FILE), (body + "\n").as_bytes())
    {
        log::warn!("prefer: {account} is unlinked but its preferences stand ({e})");
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use InstrumentClass::{Equity, Future, Index};

    const PAPER: &str = "alpaca_paper_0000";

    /// Nothing written is every `orders` class `intelligent` and every `data`
    /// class `[]`; a write is one value and leaves the rest; an unlink resets
    /// the values naming the row.
    #[test]
    fn a_preference_is_one_value_and_an_unlink_resets_it() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let node = read_at(dir.path());
        assert_eq!(node.orders["equity"], INTELLIGENT);
        assert_eq!(node.data["index"], Vec::<String>::new());
        assert!(
            !node.orders.contains_key("index"),
            "an index routes no order"
        );

        write_at(dir.path(), "orders", Some(Equity), &json!(PAPER)).expect("the write");
        write_at(dir.path(), "data", Some(Index), &json!([PAPER])).expect("the write");
        let node = read_at(dir.path());
        assert_eq!(node.orders["equity"], PAPER);
        assert_eq!(node.orders["option"], INTELLIGENT);

        assert_eq!(
            write_at(dir.path(), "venues", Some(Equity), &json!(PAPER)),
            Err(Code::Kind)
        );
        assert_eq!(
            write_at(dir.path(), "orders", Some(Index), &json!(PAPER)),
            Err(Code::Class)
        );
        assert_eq!(node.routing, Routing::Auto);
        let written = write_at(dir.path(), "routing", None, &json!("explicit")).expect("the write");
        assert_eq!(written.routing, Routing::Explicit);
        assert_eq!(read_at(dir.path()).orders["equity"], PAPER);
        assert_eq!(
            write_at(dir.path(), "routing", None, &json!("sometimes")),
            Err(Code::Value)
        );

        forget_at(dir.path(), PAPER);
        let node = read_at(dir.path());
        assert_eq!(node.orders["equity"], INTELLIGENT);
        assert_eq!(node.data["index"], Vec::<String>::new());
    }

    /// A file that is there and does not read (emptied, torn, not JSON) is not
    /// an unanswered question: it reads `explicit`, so no order is routed on a
    /// guess. A missing file is still `auto`, and one written before the list
    /// has its one `data` word read as `[]`.
    #[test]
    fn a_prefer_file_that_does_not_read_fails_closed_and_one_from_before_the_list_holds_none() {
        let word = equity_readers()[0].wire();
        let before = json!({
            "orders": {"equity": PAPER},
            "data": {"equity": word, "index": "intelligent"},
            "routing": "auto",
        })
        .to_string();
        for (case, file, routing, equity) in [
            ("missing", None, Routing::Auto, INTELLIGENT),
            ("emptied", Some(""), Routing::Explicit, INTELLIGENT),
            ("torn", Some("{not json"), Routing::Explicit, INTELLIGENT),
            ("blank", Some("  \n"), Routing::Explicit, INTELLIGENT),
            (
                "before the list",
                Some(before.as_str()),
                Routing::Auto,
                PAPER,
            ),
        ] {
            let dir = tempfile::tempdir().expect("a temp state dir");
            if let Some(file) = file {
                std::fs::write(dir.path().join(FILE), file).expect("the file");
            }
            let node = read_at(dir.path());
            assert_eq!(node.routing, routing, "{case}");
            assert_eq!(node.orders["equity"], equity, "{case}");
            for class in ["equity", "index"] {
                assert_eq!(node.data[class], Vec::<String>::new(), "{case}: {class}");
            }
            assert_eq!(node.products, BTreeMap::new(), "{case}");
            let wire = crate::wire::to_wire(node);
            assert_eq!(wire.get("products"), None, "{case}");
            let classes: Vec<&String> = wire["data"].as_object().expect("a map").keys().collect();
            assert_eq!(classes.len(), InstrumentClass::ALL.len(), "{case}");
        }
    }

    /// A list may order any class's data: crypto, forex and future options too.
    #[test]
    fn every_class_takes_a_list() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        for class in InstrumentClass::ALL {
            let words = json!([PAPER]);
            write_at(dir.path(), "data", Some(class), &words).expect("the write");
            let node = crate::wire::to_wire(read_at(dir.path()));
            assert_eq!(node["data"][class.wire()], words, "{class:?}");
        }
    }

    /// A product's list is checked as a class's is, against who reads the
    /// product; it leaves the class lists alone, `[]` and an unlink clear it,
    /// and `orders` takes no product.
    #[test]
    fn a_product_list_holds_linked_words_that_read_the_product() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let news = Some(Over::Product(DataProduct::News));
        let set = |over, value: Value, linked: &[ProviderId]| {
            set_at(dir.path(), "data", over, &value, linked)
                .map(|node| crate::wire::to_wire(node)["products"].clone())
        };
        let (readers, others): (Vec<_>, Vec<_>) = (equity_readers().into_iter())
            .partition(|&p| Over::Product(DataProduct::News).read_by(p));
        let (one, two, other) = (readers[0], readers[1], others[0]);
        let (a, b) = (one.wire(), two.wire());
        let linked = [one, two, other];

        write_at(dir.path(), "data", Some(Equity), &json!([b])).expect("the write");
        assert_eq!(
            set(news, json!([b, a]), &linked),
            Ok(json!({ "news": [b, a] }))
        );
        assert_eq!(read_at(dir.path()).data["equity"], [b]);
        assert_eq!(set(news, json!([a, a]), &linked), Err(Code::Value));
        assert_eq!(set(news, json!(a), &linked), Err(Code::Value));
        assert_eq!(
            set(news, json!([other.wire()]), &linked),
            Err(Code::Incapable)
        );
        assert_eq!(
            set(news, json!(["nobody_paper_0000"]), &linked),
            Err(Code::Unlinked)
        );
        let bars = Some(Over::Product(DataProduct::Bars));
        assert_eq!(set(bars, json!([a]), &[]), Err(Code::Unlinked));
        assert_eq!(
            set(news, json!([a, b]), &[]),
            Ok(json!({ "news": [a, b] })),
            "a listed word reorders while it is not linked"
        );
        // The economic calendar picks its source by role.
        let economic = Some(Over::Product(DataProduct::Economic));
        assert_eq!(set(economic, json!([a]), &linked), Err(Code::Incapable));
        assert_eq!(
            set_at(dir.path(), "orders", news, &json!(INTELLIGENT), &linked),
            Err(Code::Class)
        );

        forget_at(dir.path(), a);
        assert_eq!(read_at(dir.path()).products["news"], [b]);
        forget_at(dir.path(), b);
        assert_eq!(read_at(dir.path()).products, BTreeMap::new());
        assert_eq!(set(news, json!([a]), &linked), Ok(json!({ "news": [a] })));
        assert_eq!(set(news, json!([]), &linked), Ok(Value::Null));
    }

    /// A write that fails leaves the file whole: temp file, then rename.
    #[test]
    fn a_failed_prefer_write_leaves_the_file_whole() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        write_at(dir.path(), "orders", Some(Equity), &json!(PAPER)).expect("the write");
        let whole = std::fs::read(dir.path().join(FILE)).expect("written");
        std::fs::create_dir(dir.path().join(format!("{FILE}.tmp"))).expect("a blocker");
        assert!(write_at(dir.path(), "routing", None, &json!("explicit")).is_err());
        assert_eq!(std::fs::read(dir.path().join(FILE)).unwrap(), whole);
    }

    /// The providers whose facts read equities, in the hub's table order.
    fn equity_readers() -> Vec<ProviderId> {
        let composed = crate::wire::fixture::composed();
        (composed.vendors().capped().into_iter().map(|(p, _)| p))
            .filter(|&p| {
                (taji_trading::hub::products::reads(p).iter()).any(|read| read.0 == Equity)
            })
            .collect()
    }

    /// A `data` list takes each word once, linked here or already listed, and
    /// reading the class; an unlink drops its word from every list.
    #[test]
    fn a_data_list_holds_linked_capable_words_once() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let set = |value: Value, linked: &[ProviderId]| {
            set_at(
                dir.path(),
                "data",
                Some(Over::Class(Equity)),
                &value,
                linked,
            )
            .map(|node| crate::wire::to_wire(node)["data"]["equity"].clone())
        };
        let [one, two, three] = [0, 1, 2].map(|i| equity_readers()[i]);
        let (a, b, c) = (one.wire(), two.wire(), three.wire());
        // A provider no source declares is not known, so it is not linked.
        let none = ProviderId::SYNTHETIC;
        let linked = [one, two, none];
        assert_eq!(set(json!([a, b]), &linked), Ok(json!([a, b])));
        assert_eq!(set(json!([c]), &linked), Err(Code::Unlinked));
        assert_eq!(
            set(json!(["nobody_paper_0000"]), &linked),
            Err(Code::Unlinked)
        );
        assert_eq!(set(json!([none.wire()]), &linked), Err(Code::Unlinked));
        assert_eq!(set(json!([a, a]), &linked), Err(Code::Value));
        assert_eq!(set(json!(a), &linked), Err(Code::Value));
        assert_eq!(set(json!([1]), &linked), Err(Code::Value));
        assert_eq!(
            set(json!([b, a]), &[one]),
            Ok(json!([b, a])),
            "a listed word reorders while it is not linked"
        );
        assert_eq!(set(json!([b]), &[one]), Ok(json!([b])));
        assert_eq!(set(json!([a, b]), &[]), Err(Code::Unlinked));

        write_at(dir.path(), "data", Some(Future), &json!([b, c])).expect("the write");
        write_at(
            dir.path(),
            "data",
            Some(InstrumentClass::Option),
            &json!([a]),
        )
        .expect("the write");
        forget_at(dir.path(), b);
        let data = crate::wire::to_wire(read_at(dir.path()))["data"].clone();
        assert_eq!(data["equity"], json!([]));
        assert_eq!(data["future"], json!([c]));
        assert_eq!(data["option"], json!([a]));
    }

    /// A listed word of a plugin whose facts are not composed stays, though
    /// the process has interned the word.
    #[test]
    fn a_listed_word_of_an_absent_plugin_stays() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let one = equity_readers()[0];
        let absent = ProviderId::register("absent-f9").expect("interned");
        let words = json!([one.wire(), absent.wire()]);
        write_at(dir.path(), "data", Some(Equity), &words).expect("the write");
        assert_eq!(
            set_at(
                dir.path(),
                "data",
                Some(Over::Class(Equity)),
                &words,
                &[one]
            )
            .map(|node| crate::wire::to_wire(node)["data"]["equity"].clone()),
            Ok(words)
        );
    }

    #[test]
    fn a_registered_source_is_preferable() {
        use std::sync::Arc;
        use taji_brokerage::DataProduct;
        use taji_plugin::Cx;
        use taji_plugin::vendor::{Facts, Make, Plan, Seat, Seated, Source, Span, Unit};
        use taji_trading::hub::Vendors;

        struct Toy;

        static FACTS: Facts = Facts {
            id: "toy-l13-40",
            reads: &[(Index, DataProduct::Bars, Span::History)],
            seat: Seat::Key { anew: false },
            ..Facts::NONE
        };

        #[async_trait::async_trait]
        impl Source for Toy {
            fn facts(&self) -> &'static Facts {
                &FACTS
            }
            fn seat(&self, _: &Cx) -> Option<Seated> {
                None
            }
            async fn probe(&self, _: &Cx) -> Option<Plan> {
                None
            }
            async fn read(
                &self,
                _: &Cx,
                _: &Unit,
            ) -> Result<Value, taji_plugin::vendor::VendorError> {
                Err(taji_plugin::vendor::VendorError::NoSource("toy".into()))
            }
        }

        let make: Make = Arc::new(|| Arc::new(Toy) as Arc<dyn Source>);
        Vendors::default()
            .add(vec![make], Vec::new(), Vec::new())
            .expect("admitted");
        let registered = ProviderId::from_wire(FACTS.id).expect("registered");

        let dir = tempfile::tempdir().expect("a temp state dir");
        assert_eq!(
            set_at(
                dir.path(),
                "data",
                Some(Over::Class(Index)),
                &json!([FACTS.id]),
                &[]
            ),
            Err(Code::Unlinked)
        );
        assert_eq!(
            set_at(
                dir.path(),
                "data",
                Some(Over::Class(Index)),
                &json!([FACTS.id]),
                &[registered]
            )
            .map(|node| crate::wire::to_wire(node)["data"]["index"].clone()),
            Ok(json!([FACTS.id]))
        );
        assert_eq!(
            set_at(
                dir.path(),
                "data",
                Some(Over::Class(Equity)),
                &json!([FACTS.id]),
                &[registered]
            ),
            Err(Code::Incapable)
        );
    }
}
