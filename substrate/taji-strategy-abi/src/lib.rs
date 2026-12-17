//! A strategy module's ABI 1.0: the kernel hands the module a [`Batch`] and it answers a [`Turn`], each JSON,
//! these types on both sides, so the log of batches reads as written. The module exports `abi_1_0()`,
//! `alloc(len) -> ptr` and `on_batch(ptr, len) -> ptr`, and imports nothing; `on_batch`'s pointer addresses a
//! little-endian `u32` length followed by that many bytes of the turn's JSON. The kernel runs it under
//! `taji_script::strategy`; a written strategy links it as `taji::strategy`.
//!
//! No proc macro: the bundled `rustc` loads every one a written module's dependencies name, and its bundle
//! ships none. Each type is JSON through [`serde_json::Value`]: an enum tagged by `kind`, an unknown field
//! ignored.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde::de::{DeserializeOwned, Error as _};
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

/// A batch or a turn as JSON: the one encoder, the kernel's and the module's. A non-finite number is refused,
/// naming its field, since JSON has none.
pub fn encode<T: Serialize>(value: &T) -> serde_json::Result<Vec<u8>> {
    serde_json::to_vec(value)
}

/// What [`encode`] wrote, read back.
pub fn decode<T: DeserializeOwned>(json: &[u8]) -> serde_json::Result<T> {
    serde_json::from_slice(json)
}

/// What one `on_batch` call is handed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Batch {
    pub seq: u64,
    pub now_ms: i64,
    pub seed: u64,
    pub events: Vec<Event>,
    pub facts: Facts,
    /// The last committed save, on the first batch after instantiation alone.
    pub save: Option<Vec<u8>>,
}

/// A minor adds kinds only.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Bar {
        symbol: String,
        tf: String,
        t_ms: i64,
        o: f64,
        h: f64,
        l: f64,
        c: f64,
        v: f64,
    },
    Fired {
        trigger: u32,
        symbol: String,
        t_ms: i64,
        close: f64,
    },
    /// `intent` is the ordinal the module's [`Act::Place`] gave it.
    Fill {
        intent: u32,
        qty: f64,
        price: f64,
        t_ms: i64,
    },
    Refused {
        intent: u32,
        why: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub position: Vec<Position>,
    /// This row's open intents, by ordinal.
    pub open: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Position {
    pub symbol: String,
    pub qty: f64,
    pub avg: f64,
}

/// What `on_batch` answers; `{}` is a turn that does nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Turn {
    pub decision: Option<Decision>,
    pub acts: Vec<Act>,
    /// Committed with this turn, and handed back on the first batch after a restart.
    pub save: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    pub id: String,
    pub cites: Vec<String>,
    pub says: String,
}

/// Prices are absolute.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Place {
        ordinal: u32,
        symbol: String,
        side: Side,
        qty: f64,
        entry: Entry,
        stop: f64,
        target: Option<f64>,
        tif: Tif,
    },
    Cancel {
        ordinal: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Buy,
    Sell,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entry {
    Market,
    Limit { price: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tif {
    Day,
    Gtc,
}

/// A value to and from its JSON.
trait Json: Sized {
    fn to_json(&self) -> Result<Value, String>;
    fn from_json(v: &Value) -> Result<Self, String>;
}

/// `T` read from `v` by `read`, or an error naming `what` it should have been.
fn read<'a, T>(
    v: &'a Value,
    what: &str,
    read: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<T, String> {
    read(v).ok_or_else(|| format!("expected {what}, found {v}"))
}

fn object(v: &Value) -> Result<&Map<String, Value>, String> {
    read(v, "an object", Value::as_object)
}

/// `name` of `o`, absent read as null.
fn field<T: Json>(o: &Map<String, Value>, name: &str) -> Result<T, String> {
    T::from_json(o.get(name).unwrap_or(&Value::Null)).map_err(|e| format!("{name}: {e}"))
}

/// `name` of `o`, its default when absent or null.
fn field_or_default<T: Json + Default>(o: &Map<String, Value>, name: &str) -> Result<T, String> {
    match o.get(name) {
        None | Some(Value::Null) => Ok(T::default()),
        Some(_) => field(o, name),
    }
}

/// `value`'s JSON, or an error naming `name`.
fn named<T: Json>(name: &str, value: &T) -> Result<Value, String> {
    value.to_json().map_err(|e| format!("{name}: {e}"))
}

impl Json for f64 {
    fn to_json(&self) -> Result<Value, String> {
        serde_json::Number::from_f64(*self)
            .map(Value::Number)
            .ok_or_else(|| format!("expected a finite number, found {self}"))
    }
    fn from_json(v: &Value) -> Result<Self, String> {
        read(v, "a number", Value::as_f64)
    }
}

impl Json for i64 {
    fn to_json(&self) -> Result<Value, String> {
        Ok(Value::from(*self))
    }
    fn from_json(v: &Value) -> Result<Self, String> {
        read(v, "an integer", Value::as_i64)
    }
}

impl Json for u64 {
    fn to_json(&self) -> Result<Value, String> {
        Ok(Value::from(*self))
    }
    fn from_json(v: &Value) -> Result<Self, String> {
        read(v, "an unsigned integer", Value::as_u64)
    }
}

impl Json for u32 {
    fn to_json(&self) -> Result<Value, String> {
        Ok(Value::from(*self))
    }
    fn from_json(v: &Value) -> Result<Self, String> {
        read(v, "a u32", |v| v.as_u64()?.try_into().ok())
    }
}

impl Json for u8 {
    fn to_json(&self) -> Result<Value, String> {
        Ok(Value::from(*self))
    }
    fn from_json(v: &Value) -> Result<Self, String> {
        read(v, "a byte", |v| v.as_u64()?.try_into().ok())
    }
}

impl Json for String {
    fn to_json(&self) -> Result<Value, String> {
        Ok(Value::from(self.as_str()))
    }
    fn from_json(v: &Value) -> Result<Self, String> {
        read(v, "a string", |v| v.as_str().map(ToString::to_string))
    }
}

impl<T: Json> Json for Vec<T> {
    fn to_json(&self) -> Result<Value, String> {
        self.iter()
            .enumerate()
            .map(|(i, x)| x.to_json().map_err(|e| format!("[{i}]: {e}")))
            .collect::<Result<_, _>>()
            .map(Value::Array)
    }
    fn from_json(v: &Value) -> Result<Self, String> {
        read(v, "an array", Value::as_array)?
            .iter()
            .enumerate()
            .map(|(i, x)| T::from_json(x).map_err(|e| format!("[{i}]: {e}")))
            .collect()
    }
}

impl<T: Json> Json for Option<T> {
    fn to_json(&self) -> Result<Value, String> {
        self.as_ref().map_or(Ok(Value::Null), Json::to_json)
    }
    fn from_json(v: &Value) -> Result<Self, String> {
        match v {
            Value::Null => Ok(None),
            v => T::from_json(v).map(Some),
        }
    }
}

/// serde's traits for a [`Json`] type, so the kernel's own types may hold it.
macro_rules! serde_by_json {
    ($($t:ty),*) => {$(
        impl Serialize for $t {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                self.to_json().map_err(S::Error::custom)?.serialize(s)
            }
        }

        impl<'de> Deserialize<'de> for $t {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                Self::from_json(&Value::deserialize(d)?).map_err(D::Error::custom)
            }
        }
    )*};
}

/// A struct as an object of its fields; `$lenient` fields read their default when absent.
macro_rules! record {
    ($t:ident { $($f:ident),* } $(lenient { $($lenient:ident),* })?) => {
        impl Json for $t {
            fn to_json(&self) -> Result<Value, String> {
                let mut o = Map::new();
                $(o.insert(stringify!($f).into(), named(stringify!($f), &self.$f)?);)*
                $($(o.insert(stringify!($lenient).into(), named(stringify!($lenient), &self.$lenient)?);)*)?
                Ok(Value::Object(o))
            }
            fn from_json(v: &Value) -> Result<Self, String> {
                let o = object(v)?;
                Ok($t {
                    $($f: field(o, stringify!($f))?,)*
                    $($($lenient: field_or_default(o, stringify!($lenient))?,)*)?
                })
            }
        }
    };
}

/// An enum as an object whose `kind` names the variant, beside the variant's fields.
macro_rules! tagged {
    ($t:ident { $($v:ident = $word:literal { $($f:ident),* }),* $(,)? }) => {
        impl Json for $t {
            fn to_json(&self) -> Result<Value, String> {
                let mut o = Map::new();
                match self {
                    $($t::$v { $($f),* } => {
                        o.insert("kind".into(), $word.into());
                        $(o.insert(stringify!($f).into(), named(stringify!($f), $f)?);)*
                    })*
                }
                Ok(Value::Object(o))
            }
            fn from_json(v: &Value) -> Result<Self, String> {
                let o = object(v)?;
                match o.get("kind").and_then(Value::as_str) {
                    $(Some($word) => Ok($t::$v { $($f: field(o, stringify!($f))?),* }),)*
                    _ => Err(format!("an unknown kind: {}", o.get("kind").unwrap_or(&Value::Null))),
                }
            }
        }
    };
}

/// A field-less enum as one word.
macro_rules! words {
    ($t:ident { $($v:ident = $word:literal),* }) => {
        impl Json for $t {
            fn to_json(&self) -> Result<Value, String> {
                Ok(match self {
                    $($t::$v => $word.into(),)*
                })
            }
            fn from_json(v: &Value) -> Result<Self, String> {
                match v.as_str() {
                    $(Some($word) => Ok($t::$v),)*
                    _ => Err(format!("an unknown word: {v}")),
                }
            }
        }
    };
}

record!(Batch {
    seq,
    now_ms,
    seed,
    events,
    facts,
    save
});
record!(Facts { position, open });
record!(Position { symbol, qty, avg });
record!(Turn {} lenient { decision, acts, save });
record!(Decision { id, cites, says });
tagged!(Event {
    Bar = "bar" { symbol, tf, t_ms, o, h, l, c, v },
    Fired = "fired" { trigger, symbol, t_ms, close },
    Fill = "fill" { intent, qty, price, t_ms },
    Refused = "refused" { intent, why },
});
tagged!(Act {
    Place = "place" { ordinal, symbol, side, qty, entry, stop, target, tif },
    Cancel = "cancel" { ordinal },
});
tagged!(Entry {
    Market = "market" {},
    Limit = "limit" { price },
});
words!(Side { Buy = "buy", Sell = "sell" });
words!(Tif { Day = "day", Gtc = "gtc" });
serde_by_json!(
    Batch, Event, Facts, Position, Turn, Decision, Act, Side, Entry, Tif
);

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    fn round_trips<T: serde::Serialize + DeserializeOwned + PartialEq + core::fmt::Debug>(
        value: &T,
    ) -> String {
        let json = encode(value).unwrap();
        assert_eq!(&decode::<T>(&json).unwrap(), value);
        String::from_utf8(json).unwrap()
    }

    #[test]
    fn a_batch_of_every_event_round_trips() {
        let batch = Batch {
            seq: 7,
            now_ms: 1_700_000_000_000,
            seed: u64::MAX,
            events: vec![
                Event::Bar {
                    symbol: "SPY".into(),
                    tf: "5m".into(),
                    t_ms: 1,
                    o: 1.1,
                    h: 2.2,
                    l: 0.1,
                    c: 0.1 + 0.2,
                    v: 1e9,
                },
                Event::Fired {
                    trigger: 0,
                    symbol: "SPY".into(),
                    t_ms: 2,
                    close: 501.37,
                },
                Event::Fill {
                    intent: 1,
                    qty: 10.0,
                    price: 501.4,
                    t_ms: 3,
                },
                Event::Refused {
                    intent: 2,
                    why: "past the cap".into(),
                },
            ],
            facts: Facts {
                position: vec![Position {
                    symbol: "SPY".into(),
                    qty: -3.0,
                    avg: 499.99,
                }],
                open: vec![1, 2],
            },
            save: Some(vec![0, 255, 7]),
        };
        let json = round_trips(&batch);
        assert!(json.contains(r#""kind":"fired""#), "{json}");
    }

    #[test]
    fn a_turn_of_every_act_round_trips() {
        let turn = Turn {
            decision: Some(Decision {
                id: "d1".into(),
                cites: vec!["bar:SPY:5m:1".into()],
                says: "Fired 0 at 501.37; bracket stop 496.36 target 511.4".into(),
            }),
            acts: vec![
                Act::Place {
                    ordinal: 0,
                    symbol: "SPY".into(),
                    side: Side::Buy,
                    qty: 10.0,
                    entry: Entry::Market,
                    stop: 496.36,
                    target: Some(511.4),
                    tif: Tif::Day,
                },
                Act::Place {
                    ordinal: 1,
                    symbol: "QQQ".into(),
                    side: Side::Sell,
                    qty: 1.5,
                    entry: Entry::Limit { price: 430.25 },
                    stop: 440.0,
                    target: None,
                    tif: Tif::Gtc,
                },
                Act::Cancel { ordinal: 0 },
            ],
            save: Some(vec![1]),
        };
        round_trips(&turn);
        round_trips(&Turn::default());
    }

    #[test]
    fn a_non_finite_number_is_refused_naming_its_field() {
        let turn = Turn {
            acts: vec![Act::Place {
                ordinal: 0,
                symbol: "SPY".into(),
                side: Side::Buy,
                qty: 1.0,
                entry: Entry::Market,
                stop: 1.0,
                target: Some(f64::NAN),
                tif: Tif::Day,
            }],
            ..Turn::default()
        };
        assert_eq!(
            encode(&turn).unwrap_err().to_string(),
            "acts: [0]: target: expected a finite number, found NaN"
        );
        let batch = Batch {
            events: vec![Event::Bar {
                symbol: "SPY".into(),
                tf: "5m".into(),
                t_ms: 1,
                o: 1.0,
                h: f64::INFINITY,
                l: 1.0,
                c: 1.0,
                v: 1.0,
            }],
            ..Batch::default()
        };
        assert_eq!(
            encode(&batch).unwrap_err().to_string(),
            "events: [0]: h: expected a finite number, found inf"
        );
    }

    #[test]
    fn an_empty_object_is_a_turn_that_does_nothing() {
        assert_eq!(decode::<Turn>(b"{}").unwrap(), Turn::default());
    }

    #[test]
    fn an_unknown_field_is_ignored_and_an_unknown_kind_or_a_wrong_type_names_where() {
        let fired =
            br#"{"kind":"fired","trigger":1,"symbol":"SPY","t_ms":2,"close":3,"later":true}"#;
        assert_eq!(
            decode::<Event>(fired).unwrap(),
            Event::Fired {
                trigger: 1,
                symbol: "SPY".into(),
                t_ms: 2,
                close: 3.0,
            }
        );
        let e = decode::<Event>(br#"{"kind":"split"}"#).unwrap_err();
        assert_eq!(e.to_string(), r#"an unknown kind: "split""#);
        let e = decode::<Turn>(br#"{"acts":[{"kind":"cancel","ordinal":-1}]}"#).unwrap_err();
        assert_eq!(
            e.to_string(),
            "acts: [0]: ordinal: expected a u32, found -1"
        );
    }
}
