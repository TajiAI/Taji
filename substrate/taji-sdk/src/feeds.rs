//! `d.bars`, `d.events` and `d.product`: what a bar reads beyond its own,
//! laid out by the host in the feed row and the pool, and read through
//! [`Ctx`]; the fed inputs (`d.source`, `d.anchor`) and `ctx.syminfo()`.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::Cell;

use crate::declare::{Declare, Held, entry, num, opt};
use crate::text::quote;
use crate::{Ctx, NA};

/// A bar of a [`Declare::bars`] series. `time` is UTC seconds of its open;
/// every field is na where there is no bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ohlcv {
    pub time: f64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

fn ohlcv(b: &[f64]) -> Ohlcv {
    Ohlcv {
        time: b[0],
        open: b[1],
        high: b[2],
        low: b[3],
        close: b[4],
        volume: b[5],
    }
}

/// The chart symbol's corporate events [`Declare::events`] reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Field `amount`.
    Dividends,
    /// Fields `ratio_from` and `ratio_to`.
    Splits,
    /// Fields `eps_estimate`, `eps_actual`, `eps_surprise` and `eps_surprise_pct`.
    Earnings,
}

impl Event {
    fn word(self) -> &'static str {
        match self {
            Event::Dividends => "dividends",
            Event::Splits => "splits",
            Event::Earnings => "earnings",
        }
    }
}

/// Which instant of the chart's bar a series' or product's newest value is
/// closed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asof {
    /// The bar's close.
    Close,
    /// The bar's open: the value as it stood when the bar opened.
    Open,
}

/// What Taji knows of the chart's symbol, `ctx.syminfo()`: a string is
/// `None` and a number na where unknown.
#[derive(Clone, Debug, PartialEq)]
pub struct Syminfo {
    pub tickerid: Option<String>,
    /// Pine's `syminfo.type`.
    pub kind: Option<String>,
    pub currency: Option<String>,
    pub mintick: f64,
    pub pointvalue: f64,
    pub timezone: Option<String>,
    pub session: Option<String>,
}

impl Default for Syminfo {
    fn default() -> Self {
        Syminfo {
            tickerid: None,
            kind: None,
            currency: None,
            mintick: NA,
            pointvalue: NA,
            timezone: None,
            session: None,
        }
    }
}

impl Syminfo {
    /// `__sym_num`'s keys: 3 `mintick`, 4 `pointvalue`.
    pub(crate) fn set_num(&mut self, key: i32, v: f64) {
        match key {
            3 => self.mintick = v,
            4 => self.pointvalue = v,
            k => panic!("syminfo: key {k} is not a number"),
        }
    }

    /// `__sym_str`'s keys: 0 `tickerid`, 1 `type`, 2 `currency`, 5
    /// `timezone`, 6 `session`.
    pub(crate) fn set_str(&mut self, key: i32, v: String) {
        let field = match key {
            0 => &mut self.tickerid,
            1 => &mut self.kind,
            2 => &mut self.currency,
            5 => &mut self.timezone,
            6 => &mut self.session,
            k => panic!("syminfo: key {k} is not a string"),
        };
        *field = Some(v);
    }
}

/// A [`Declare::source`] input: [`Ctx::source`] reads its value per bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Source(pub(crate) u8);

/// A [`Declare::anchor`] input: [`Ctx::starts`] and [`Ctx::period_start`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Anchor(pub(crate) u8);

/// A [`Declare::bars`] series: [`Ctx::last`], [`Ctx::changed`],
/// [`Ctx::at`], [`Ctx::forming`], [`Ctx::intrabars`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Series(pub(crate) u8);

/// A [`Declare::events`] entry: [`Ctx::event_date`], [`Ctx::event_changed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Events(pub(crate) u8);

/// A field of an [`Events`] entry, [`Declare::event_number`]: [`Ctx::event`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EventNumber {
    entry: u8,
    field: u16,
}

/// A [`Declare::product`] entry: [`Ctx::rows`], [`Ctx::product_changed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Product(pub(crate) u8);

pub(crate) mod sealed {
    use alloc::string::String;

    /// A product column handle: its entry and its place in the entry's handles.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct ColumnRef {
        pub(crate) entry: u8,
        pub(crate) handle: u16,
    }

    pub trait Column: Copy {
        fn column(self) -> ColumnRef;
    }

    pub trait Word {
        /// Its JSON; `None` for a number that is not finite.
        fn json(&self) -> Option<String>;
    }
}
use sealed::ColumnRef;

/// A number column of a product, [`Declare::number`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NumberColumn(ColumnRef);
/// A bool column of a product, [`Declare::boolean`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BoolColumn(ColumnRef);
/// A list column of a product, [`Declare::list`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ListColumn(ColumnRef);

/// A product column of any kind: [`Ctx::none`] and [`Ctx::none_at`] take it.
pub trait Column: sealed::Column {}

impl sealed::Column for NumberColumn {
    fn column(self) -> ColumnRef {
        self.0
    }
}
impl sealed::Column for BoolColumn {
    fn column(self) -> ColumnRef {
        self.0
    }
}
impl sealed::Column for ListColumn {
    fn column(self) -> ColumnRef {
        self.0
    }
}
impl Column for NumberColumn {}
impl Column for BoolColumn {}
impl Column for ListColumn {}

/// A literal a product word takes: a number, a bool or a string.
pub trait WordValue: sealed::Word {}

impl sealed::Word for &str {
    fn json(&self) -> Option<String> {
        let mut o = String::new();
        quote(&mut o, self);
        Some(o)
    }
}
impl sealed::Word for bool {
    fn json(&self) -> Option<String> {
        Some(self.to_string())
    }
}
impl sealed::Word for i32 {
    fn json(&self) -> Option<String> {
        Some(self.to_string())
    }
}
impl sealed::Word for i64 {
    fn json(&self) -> Option<String> {
        Some(self.to_string())
    }
}
impl sealed::Word for f64 {
    fn json(&self) -> Option<String> {
        self.is_finite().then(|| num(*self))
    }
}
impl WordValue for &str {}
impl WordValue for bool {}
impl WordValue for i32 {}
impl WordValue for i64 {}
impl WordValue for f64 {}

/// A column the host placed with `__column`: a product's column or an
/// event's field, `kind` 0 number, 1 bool, 2 list, at `index` in its row.
#[derive(Clone, Debug)]
pub(crate) struct Placed {
    pub(crate) entry: String,
    pub(crate) column: String,
    pub(crate) kind: i32,
    pub(crate) index: i32,
}

const LIST: u8 = 2;
const KINDS: [&str; 3] = ["a number", "a bool", "a list"];
const MAX_DATA: usize = 8;

#[derive(Clone, Debug, Default)]
pub(crate) struct BarsDecl {
    interval: Option<String>,
    symbol: Option<String>,
    depth: Option<u16>,
    asof: Option<Asof>,
}

impl BarsDecl {
    fn depth(&self) -> usize {
        self.depth.map_or(1, usize::from)
    }

    /// The series, for a panic.
    fn what(&self) -> String {
        let i = self.interval.as_deref().unwrap_or("the chart's interval");
        match &self.symbol {
            Some(s) => alloc::format!("{i} of {s}"),
            None => i.to_string(),
        }
    }
}

/// Where a series' `.forming` starts in its columns: after `.last`,
/// `changed` and the older closed bars. Its `nests` and intrabar count follow
/// its six.
fn forming_at(o: usize, depth: usize) -> usize {
    o + 7 + 6 * (depth - 1)
}

fn count_at(o: usize, depth: usize) -> usize {
    forming_at(o, depth) + 7
}

#[derive(Clone, Debug)]
pub(crate) struct EventsDecl {
    event: Event,
    /// The fields the host placed, each at its index after `date`.
    fields: Vec<(String, usize)>,
    handles: Vec<(String, Option<usize>)>,
}

#[derive(Clone, Debug)]
pub(crate) struct ProductDecl {
    product: String,
    words: Vec<(String, String)>,
    symbol: Option<String>,
    asof: Option<Asof>,
    /// The columns the host placed, in row order.
    kinds: Vec<(String, u8)>,
    handles: Vec<(String, Option<usize>)>,
}

impl ProductDecl {
    /// Where `column`'s cell of the row at `start` of `buf` is; the row's end
    /// for `kinds.len()`.
    fn cell(&self, name: &str, buf: &[f64], start: usize, column: usize) -> usize {
        let mut p = start;
        for (_, kind) in &self.kinds[..column] {
            let Some(v) = buf.get(p) else {
                panic!("data {name}: a row runs past the {} values held", buf.len())
            };
            p += if *kind == LIST && !v.is_nan() {
                1 + *v as usize
            } else {
                1
            };
        }
        p
    }

    #[track_caller]
    fn column(&self, name: &str, handle: u16) -> usize {
        match &self.handles[usize::from(handle)] {
            (_, Some(i)) => *i,
            (column, None) => panic!("data {name}: the host placed no column {column}"),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum DataKind {
    Bars(BarsDecl),
    Events(EventsDecl),
    Product(ProductDecl),
}

/// A declared `data` entry.
#[derive(Clone, Debug)]
pub(crate) struct DataDecl {
    pub(crate) name: String,
    pub(crate) kind: DataKind,
    /// Its first column in the feed row, -1 until the host places it.
    pub(crate) offset: i32,
    /// A word, interval or symbol names an input, so the manifest depends on
    /// the params.
    pub(crate) computed: bool,
}

impl DataDecl {
    pub(crate) fn json(&self, o: &mut String) {
        entry(o, &self.name);
        match &self.kind {
            DataKind::Bars(b) => {
                o.push_str("\"kind\":\"bars\"");
                opt(o, "interval", b.interval.as_deref());
                opt(o, "symbol", b.symbol.as_deref());
                if let Some(d) = b.depth {
                    o.push_str(&alloc::format!(",\"depth\":{d}"));
                }
                asof(o, b.asof);
            }
            DataKind::Events(e) => {
                o.push_str(&alloc::format!(
                    "\"kind\":\"events\",\"event\":\"{}\"",
                    e.event.word()
                ));
            }
            DataKind::Product(p) => {
                o.push_str("\"kind\":\"product\",\"product\":");
                quote(o, &p.product);
                if !p.words.is_empty() {
                    o.push_str(",\"words\":{");
                    for (k, (key, v)) in p.words.iter().enumerate() {
                        if k > 0 {
                            o.push(',');
                        }
                        quote(o, key);
                        o.push(':');
                        o.push_str(v);
                    }
                    o.push('}');
                }
                opt(o, "symbol", p.symbol.as_deref());
                asof(o, p.asof);
            }
        }
        o.push_str("}]");
    }
}

fn asof(o: &mut String, a: Option<Asof>) {
    opt(
        o,
        "asof",
        a.map(|a| match a {
            Asof::Close => "close",
            Asof::Open => "open",
        }),
    );
}

impl Declare {
    #[track_caller]
    fn push_data(&mut self, name: &str, kind: DataKind) -> u8 {
        self.check_name(name, "data");
        if self.data.len() == MAX_DATA {
            panic!("at most {MAX_DATA} data entries");
        }
        self.data.push(DataDecl {
            name: name.to_string(),
            kind,
            offset: -1,
            computed: false,
        });
        (self.data.len() - 1) as u8
    }

    /// The host's columns of entry `name`.
    fn placed<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Placed> {
        self.columns.iter().filter(move |p| p.entry == name)
    }

    /// Bars of another interval or symbol, read per bar through [`Ctx::last`]
    /// and its siblings: `d.bars("h").interval("1h").done()`.
    #[track_caller]
    pub fn bars(&mut self, name: &str) -> BarsSpec<'_> {
        let i = self.push_data(name, DataKind::Bars(BarsDecl::default()));
        BarsSpec { d: self, i }
    }

    /// The chart symbol's `event`s; read each field with
    /// [`Declare::event_number`].
    #[track_caller]
    pub fn events(&mut self, name: &str, event: Event) -> Events {
        let fields = (self.placed(name))
            .map(|p| (p.column.clone(), usize::try_from(p.index).unwrap_or(0)))
            .collect();
        Events(self.push_data(
            name,
            DataKind::Events(EventsDecl {
                event,
                fields,
                handles: Vec::new(),
            }),
        ))
    }

    /// Field `field` of `e`'s newest event, read with [`Ctx::event`].
    #[track_caller]
    pub fn event_number(&mut self, e: Events, field: &str) -> EventNumber {
        let Some(DataDecl {
            name,
            kind: DataKind::Events(ev),
            ..
        }) = self.data.get_mut(usize::from(e.0))
        else {
            panic!("not events of this indicator")
        };
        let index = ev.fields.iter().find(|(f, _)| f == field).map(|(_, i)| *i);
        if index.is_none() && !ev.fields.is_empty() {
            panic!("data {name}: {} has no field {field}", ev.event.word());
        }
        ev.handles.push((field.to_string(), index));
        EventNumber {
            entry: e.0,
            field: (ev.handles.len() - 1) as u16,
        }
    }

    /// The rows of `product`, a platform product a plugin serves, read
    /// through the columns [`Declare::number`], [`Declare::boolean`] and
    /// [`Declare::list`] declare: `d.product("gex", "taji-gex.levels").done()`.
    #[track_caller]
    pub fn product(&mut self, name: &str, product: &str) -> ProductSpec<'_> {
        let mut kinds: Vec<(String, u8)> = Vec::new();
        for p in self.placed(name) {
            let (Ok(i), Some(k)) = (
                usize::try_from(p.index),
                u8::try_from(p.kind)
                    .ok()
                    .filter(|k| usize::from(*k) < KINDS.len()),
            ) else {
                panic!(
                    "data {name}: column {} of kind {} at {}",
                    p.column, p.kind, p.index
                )
            };
            if kinds.len() <= i {
                kinds.resize(i + 1, (String::new(), 0));
            }
            kinds[i] = (p.column.clone(), k);
        }
        let i = self.push_data(
            name,
            DataKind::Product(ProductDecl {
                product: product.to_string(),
                words: Vec::new(),
                symbol: None,
                asof: None,
                kinds,
                handles: Vec::new(),
            }),
        );
        ProductSpec { d: self, i }
    }

    #[track_caller]
    fn column_of(&mut self, p: Product, column: &str, want: u8) -> ColumnRef {
        let Some(DataDecl {
            name,
            kind: DataKind::Product(pd),
            ..
        }) = self.data.get_mut(usize::from(p.0))
        else {
            panic!("not a product of this indicator")
        };
        let index = pd.kinds.iter().position(|(c, _)| c == column);
        match index {
            Some(i) if pd.kinds[i].1 != want => panic!(
                "data {name}: column {column} is {}, not {}",
                KINDS[usize::from(pd.kinds[i].1)],
                KINDS[usize::from(want)]
            ),
            None if !pd.kinds.is_empty() => {
                panic!("data {name}: {} serves no column {column}", pd.product)
            }
            _ => {}
        }
        pd.handles.push((column.to_string(), index));
        ColumnRef {
            entry: p.0,
            handle: (pd.handles.len() - 1) as u16,
        }
    }

    /// Number column `column` of `p`: [`Ctx::number`], [`Ctx::number_at`].
    #[track_caller]
    pub fn number(&mut self, p: Product, column: &str) -> NumberColumn {
        NumberColumn(self.column_of(p, column, 0))
    }

    /// Bool column `column` of `p`: [`Ctx::boolean`], [`Ctx::boolean_at`].
    #[track_caller]
    pub fn boolean(&mut self, p: Product, column: &str) -> BoolColumn {
        BoolColumn(self.column_of(p, column, 1))
    }

    /// List column `column` of `p`: [`Ctx::list`], [`Ctx::list_at`].
    #[track_caller]
    pub fn list(&mut self, p: Product, column: &str) -> ListColumn {
        ListColumn(self.column_of(p, column, LIST))
    }

    /// The fed input or `data` entry `name` reads the feed row from `offset`:
    /// `kind` 0 an input, 1 an entry.
    pub(crate) fn place(&mut self, kind: i32, name: &str, offset: i32) {
        match kind {
            0 => match self.inputs.iter_mut().find(|i| i.name == name) {
                Some(i) if i.fed() => i.feed = offset,
                Some(_) => panic!("input {name} is not fed"),
                None => panic!("unknown input {name}"),
            },
            1 => match self.data.iter_mut().find(|e| e.name == name) {
                Some(e) => e.offset = offset,
                None => panic!("unknown data {name}"),
            },
            k => panic!("place: kind {k}"),
        }
    }

    /// Input `input`'s value as a string: `setter`'s on entry `entry`.
    #[track_caller]
    fn text_of(&self, entry: &str, setter: &str, input: &str) -> String {
        match self.held(input) {
            Some(Held::Text(s)) => s.clone(),
            Some(_) => panic!("data {entry}: {setter} takes a string input; `{input}` is not one"),
            None => panic!("data {entry}: {setter} names no input `{input}`: declare it first"),
        }
    }
}

/// [`Declare::bars`]' options. End it with [`BarsSpec::done`].
#[must_use = "end it with .done(), whose handle ctx reads the series by"]
pub struct BarsSpec<'a> {
    d: &'a mut Declare,
    i: u8,
}

impl BarsSpec<'_> {
    fn bars(&mut self) -> &mut BarsDecl {
        match &mut self.d.data[usize::from(self.i)].kind {
            DataKind::Bars(b) => b,
            _ => unreachable!("a BarsSpec names its bars"),
        }
    }

    fn name(&self) -> &str {
        &self.d.data[usize::from(self.i)].name
    }

    /// An interval word: `1h`, `D`, `W`, `15m`. The chart's by default.
    pub fn interval(mut self, word: &str) -> Self {
        self.bars().interval = Some(word.to_string());
        self
    }

    /// The interval string input `input` (declared before) holds.
    #[track_caller]
    pub fn interval_input(mut self, input: &str) -> Self {
        let v = self.d.text_of(self.name(), "interval_input", input);
        self.bars().interval = Some(v);
        self.d.data[usize::from(self.i)].computed = true;
        self
    }

    /// Another symbol's bars. The chart's by default.
    pub fn symbol(mut self, symbol: &str) -> Self {
        self.bars().symbol = Some(symbol.to_string());
        self
    }

    /// The symbol string input `input` (declared before) holds.
    #[track_caller]
    pub fn symbol_input(mut self, input: &str) -> Self {
        let v = self.d.text_of(self.name(), "symbol_input", input);
        self.bars().symbol = Some(v);
        self.d.data[usize::from(self.i)].computed = true;
        self
    }

    /// How many closed bars [`Ctx::at`] reaches, 1 to 500; 1 by default.
    #[track_caller]
    pub fn depth(mut self, depth: u16) -> Self {
        if !(1..=500).contains(&depth) {
            panic!("data {}: depth {depth}: use 1 to 500", self.name());
        }
        self.bars().depth = Some(depth);
        self
    }

    /// Which instant of the chart's bar closes the series' newest bar.
    pub fn asof(mut self, asof: Asof) -> Self {
        self.bars().asof = Some(asof);
        self
    }

    /// The series' handle.
    pub fn done(self) -> Series {
        Series(self.i)
    }
}

/// [`Declare::product`]'s options. End it with [`ProductSpec::done`].
#[must_use = "end it with .done(), whose handle declares the product's columns"]
pub struct ProductSpec<'a> {
    d: &'a mut Declare,
    i: u8,
}

impl ProductSpec<'_> {
    fn product(&mut self) -> &mut ProductDecl {
        match &mut self.d.data[usize::from(self.i)].kind {
            DataKind::Product(p) => p,
            _ => unreachable!("a ProductSpec names its product"),
        }
    }

    fn name(&self) -> &str {
        &self.d.data[usize::from(self.i)].name
    }

    fn put_word(&mut self, key: &str, json: String) {
        let words = &mut self.product().words;
        words.retain(|(k, _)| k != key);
        words.push((key.to_string(), json));
    }

    /// Query word `key` takes `value`: a number, a bool or a string.
    #[track_caller]
    pub fn word(mut self, key: &str, value: impl WordValue) -> Self {
        let Some(json) = value.json() else {
            panic!("data {}: word {key} is not finite", self.name())
        };
        self.put_word(key, json);
        self
    }

    /// Query word `key` takes the value of input `input` (declared before).
    #[track_caller]
    pub fn word_input(mut self, key: &str, input: &str) -> Self {
        let json = match self.d.held(input) {
            Some(Held::Json(j)) => j.clone(),
            Some(Held::Text(s)) => {
                let mut o = String::new();
                quote(&mut o, s);
                o
            }
            Some(Held::Nothing) => panic!(
                "data {}: word {key}: input `{input}` has no value a word can take",
                self.name()
            ),
            None => panic!(
                "data {}: word {key} names no input `{input}`: declare it first",
                self.name()
            ),
        };
        self.put_word(key, json);
        self.d.data[usize::from(self.i)].computed = true;
        self
    }

    /// Another symbol's rows. The chart's by default.
    pub fn symbol(mut self, symbol: &str) -> Self {
        self.product().symbol = Some(symbol.to_string());
        self
    }

    /// The symbol string input `input` (declared before) holds.
    #[track_caller]
    pub fn symbol_input(mut self, input: &str) -> Self {
        let v = self.d.text_of(self.name(), "symbol_input", input);
        self.product().symbol = Some(v);
        self.d.data[usize::from(self.i)].computed = true;
        self
    }

    /// Which instant of the chart's bar closes the newest row.
    pub fn asof(mut self, asof: Asof) -> Self {
        self.product().asof = Some(asof);
        self
    }

    /// The product's handle.
    pub fn done(self) -> Product {
        Product(self.i)
    }
}

/// One bar's series intrabars and product rows, from its feed row and pool.
#[derive(Default)]
pub(crate) struct Loaded {
    /// Per data entry: a series' intrabars.
    intrabars: Vec<Vec<Ohlcv>>,
    /// Per data entry: where each of a product's rows starts in the pool.
    starts: Vec<Vec<usize>>,
}

impl Loaded {
    /// Reads the bar's pool from `*at` on, moving `*at` past what it read:
    /// every series' intrabars, then every product's rows, in data order.
    pub(crate) fn load(&mut self, data: &[DataDecl], row: &[f64], pool: &[f64], at: &mut usize) {
        self.intrabars.resize_with(data.len(), Vec::new);
        self.starts.resize_with(data.len(), Vec::new);
        for (e, bars) in data.iter().zip(&mut self.intrabars) {
            bars.clear();
            let (DataKind::Bars(b), Ok(o)) = (&e.kind, usize::try_from(e.offset)) else {
                continue;
            };
            let n = row[count_at(o, b.depth())];
            if n.is_nan() {
                continue;
            }
            let end = *at + 6 * n as usize;
            let Some(cells) = pool.get(*at..end) else {
                panic!("data {}: the pool ends before its {n} intrabars", e.name)
            };
            bars.extend(cells.as_chunks::<6>().0.iter().map(|c| ohlcv(c)));
            *at = end;
        }
        for (e, starts) in data.iter().zip(&mut self.starts) {
            starts.clear();
            let (DataKind::Product(p), Ok(o)) = (&e.kind, usize::try_from(e.offset)) else {
                continue;
            };
            for _ in 0..row[o + 1] as usize {
                starts.push(*at);
                *at = p.cell(&e.name, pool, *at, p.kinds.len());
            }
        }
    }
}

/// Per product, the newest row of the last closed bar that had one: what
/// the newest row is on a bar that moved with none. A commit or restore
/// copies it.
#[derive(Default)]
pub(crate) struct Closed(Vec<Option<Vec<f64>>>);

impl Clone for Closed {
    fn clone(&self) -> Self {
        Closed(self.0.clone())
    }
    fn clone_from(&mut self, source: &Self) {
        self.0.clone_from(&source.0);
    }
}

impl Closed {
    /// After a closed bar.
    pub(crate) fn close(&mut self, data: &[DataDecl], loaded: &Loaded, pool: &[f64]) {
        self.0.resize(data.len(), None);
        for ((e, starts), kept) in data.iter().zip(&loaded.starts).zip(&mut self.0) {
            let (DataKind::Product(p), Some(&s)) = (&e.kind, starts.last()) else {
                continue;
            };
            let row = kept.get_or_insert_with(Vec::new);
            row.clear();
            row.extend_from_slice(&pool[s..p.cell(&e.name, pool, s, p.kinds.len())]);
        }
    }
}

/// What [`Ctx`] reads beyond the bar.
#[derive(Clone, Copy)]
pub(crate) struct Reads<'a> {
    pub(crate) decl: &'a Declare,
    pub(crate) row: &'a [f64],
    pub(crate) pool: &'a [f64],
    pub(crate) loaded: &'a Loaded,
    pub(crate) closed: &'a Closed,
    pub(crate) syminfo: &'a Syminfo,
    /// Set when a series' `.forming` is read.
    pub(crate) formed: &'a Cell<bool>,
}

/// The list whose length is at `p` of `buf`; empty where null.
fn list_at(buf: &[f64], p: usize) -> &[f64] {
    let n = buf[p];
    if n.is_nan() {
        &[]
    } else {
        &buf[p + 1..p + 1 + n as usize]
    }
}

impl<'a> Ctx<'a> {
    /// What Taji knows of the chart's symbol.
    #[must_use]
    pub fn syminfo(&self) -> &'a Syminfo {
        self.reads.syminfo
    }

    /// Fed input `i`'s first column in the feed row; `None` before the host
    /// places it.
    #[track_caller]
    fn fed(&self, i: u8) -> Option<usize> {
        match self.reads.decl.inputs.get(usize::from(i)) {
            Some(input) => usize::try_from(input.feed).ok(),
            None => panic!("not an input of this indicator"),
        }
    }

    /// Source input `s`'s value on this bar; na before the host feeds it.
    #[must_use]
    #[track_caller]
    pub fn source(&self, s: Source) -> f64 {
        self.fed(s.0).map_or(NA, |o| self.reads.row[o])
    }

    /// Whether anchor `a`'s period starts on this bar.
    #[must_use]
    #[track_caller]
    pub fn starts(&self, a: Anchor) -> bool {
        self.fed(a.0).is_some_and(|o| self.reads.row[o] != 0.0)
    }

    /// The date anchor `a`'s period started, `yyyymmdd`; na where none.
    #[must_use]
    #[track_caller]
    pub fn period_start(&self, a: Anchor) -> f64 {
        self.fed(a.0).map_or(NA, |o| self.reads.row[o + 1])
    }

    #[track_caller]
    fn entry(&self, i: u8) -> (&'a DataDecl, usize) {
        let Some(e) = self.reads.decl.data.get(usize::from(i)) else {
            panic!("not a data entry of this indicator")
        };
        match usize::try_from(e.offset) {
            Ok(o) => (e, o),
            Err(_) => panic!("data {}: the host placed no columns for it", e.name),
        }
    }

    #[track_caller]
    fn bars(&self, s: Series) -> (&'a str, &'a BarsDecl, usize) {
        let (e, o) = self.entry(s.0);
        match &e.kind {
            DataKind::Bars(b) => (&e.name, b, o),
            _ => panic!("not a series of this indicator"),
        }
    }

    /// `s` as `read` reads it: a series not finer than the chart's.
    #[track_caller]
    fn coarse(&self, s: Series, read: &str) -> (&'a str, &'a BarsDecl, usize) {
        let (name, b, o) = self.bars(s);
        if !self.reads.row[count_at(o, b.depth())].is_nan() {
            panic!(
                "ctx.{read}({name}): {} is finer than the interval it computes on: read ctx.intrabars({name})",
                b.what()
            );
        }
        (name, b, o)
    }

    /// `s`'s newest closed bar.
    #[must_use]
    #[track_caller]
    pub fn last(&self, s: Series) -> Ohlcv {
        let (_, _, o) = self.coarse(s, "last");
        ohlcv(&self.reads.row[o..])
    }

    /// Whether `s`'s newest closed bar is new on this bar.
    #[must_use]
    #[track_caller]
    pub fn changed(&self, s: Series) -> bool {
        let (_, _, o) = self.coarse(s, "changed");
        self.reads.row[o + 6] == 1.0
    }

    /// `s`'s `k`-th newest closed bar, 0 its [`Ctx::last`]; `k` below the
    /// series' depth.
    #[must_use]
    #[track_caller]
    pub fn at(&self, s: Series, k: usize) -> Ohlcv {
        let (name, b, o) = self.coarse(s, "at");
        let depth = b.depth();
        if k >= depth {
            panic!(
                "ctx.at({name}, {k}): k outside 0..{}; .depth(n) on d.bars reaches further",
                depth - 1
            );
        }
        let at = if k == 0 { o } else { o + 7 + 6 * (k - 1) };
        ohlcv(&self.reads.row[at..])
    }

    /// `s`'s bar forming at this bar: it moves until it closes, so the
    /// indicator repaints.
    #[must_use]
    #[track_caller]
    pub fn forming(&self, s: Series) -> Ohlcv {
        let (name, b, o) = self.coarse(s, "forming");
        let f = forming_at(o, b.depth());
        if self.reads.row[f + 6] != 1.0 {
            panic!(
                "ctx.forming({name}): the chart's bars do not nest in {}",
                b.what()
            );
        }
        self.reads.formed.set(true);
        ohlcv(&self.reads.row[f..])
    }

    /// The bars of `s`, finer than the chart's, inside this bar, oldest first.
    #[must_use]
    #[track_caller]
    pub fn intrabars(&self, s: Series) -> &'a [Ohlcv] {
        let (name, b, o) = self.bars(s);
        if self.reads.row[count_at(o, b.depth())].is_nan() {
            panic!(
                "ctx.intrabars({name}): {} is not finer than the interval it computes on",
                b.what()
            );
        }
        &self.reads.loaded.intrabars[usize::from(s.0)]
    }

    #[track_caller]
    fn events(&self, e: u8) -> (&'a str, &'a EventsDecl, usize) {
        let (d, o) = self.entry(e);
        match &d.kind {
            DataKind::Events(ev) => (&d.name, ev, o),
            _ => panic!("not events of this indicator"),
        }
    }

    /// The date of `e`'s newest event, `yyyymmdd`; na where none.
    #[must_use]
    #[track_caller]
    pub fn event_date(&self, e: Events) -> f64 {
        let (_, _, o) = self.events(e.0);
        self.reads.row[o]
    }

    /// Whether `e`'s newest event is new on this bar.
    #[must_use]
    #[track_caller]
    pub fn event_changed(&self, e: Events) -> bool {
        let (_, ev, o) = self.events(e.0);
        let fields = ev.fields.iter().map(|(_, i)| *i).max().unwrap_or(0);
        self.reads.row[o + 1 + fields] == 1.0
    }

    /// Field `n` of its entry's newest event; na where none.
    #[must_use]
    #[track_caller]
    pub fn event(&self, n: EventNumber) -> f64 {
        let (name, ev, o) = self.events(n.entry);
        match &ev.handles[usize::from(n.field)] {
            (_, Some(i)) => self.reads.row[o + i],
            (field, None) => panic!("data {name}: the host placed no field {field}"),
        }
    }

    #[track_caller]
    fn product(&self, p: u8) -> (&'a str, &'a ProductDecl, usize) {
        let (d, o) = self.entry(p);
        match &d.kind {
            DataKind::Product(pd) => (&d.name, pd, o),
            _ => panic!("not a product of this indicator"),
        }
    }

    /// How many of `p`'s rows the `_at` reads reach: row 0 the oldest.
    #[must_use]
    #[track_caller]
    pub fn rows(&self, p: Product) -> usize {
        let (_, _, o) = self.product(p.0);
        self.reads.row[o] as usize
    }

    /// Whether any of `p`'s rows moved with this bar.
    #[must_use]
    #[track_caller]
    pub fn product_changed(&self, p: Product) -> bool {
        let (_, _, o) = self.product(p.0);
        self.reads.row[o + 1] > 0.0
    }

    /// Column `c`'s cell of the newest row: this bar's newest, else the last
    /// close's; `None` with no row.
    #[track_caller]
    fn newest(&self, c: ColumnRef) -> Option<(&'a [f64], usize)> {
        let (name, p, _) = self.product(c.entry);
        let column = p.column(name, c.handle);
        let k = usize::from(c.entry);
        if let Some(&s) = self.reads.loaded.starts[k].last() {
            let pool = self.reads.pool;
            return Some((pool, p.cell(name, pool, s, column)));
        }
        let row = self.reads.closed.0.get(k)?.as_deref()?;
        Some((row, p.cell(name, row, 0, column)))
    }

    /// Column `c`'s cell of row `i`, 0 the oldest of [`Ctx::rows`].
    #[track_caller]
    fn nth(&self, c: ColumnRef, i: usize, read: &str) -> (&'a [f64], usize) {
        let (name, p, o) = self.product(c.entry);
        let column = p.column(name, c.handle);
        let n = self.reads.row[o] as usize;
        if i >= n {
            panic!("ctx.{read}: {name} has {n} rows, so row {i} is not one");
        }
        let starts = &self.reads.loaded.starts[usize::from(c.entry)];
        let Some(&s) = (starts.len().checked_sub(n)).and_then(|first| starts.get(first + i)) else {
            panic!(
                "data {name}: the pool holds {} rows, not the {n} its row counts",
                starts.len()
            )
        };
        let pool = self.reads.pool;
        (pool, p.cell(name, pool, s, column))
    }

    /// `c` of the newest row; na where null or with no row.
    #[must_use]
    #[track_caller]
    pub fn number(&self, c: NumberColumn) -> f64 {
        self.newest(c.0).map_or(NA, |(b, p)| b[p])
    }

    /// `c` of row `i`, 0 the oldest of [`Ctx::rows`]; na where null.
    #[must_use]
    #[track_caller]
    pub fn number_at(&self, c: NumberColumn, i: usize) -> f64 {
        let (b, p) = self.nth(c.0, i, "number_at");
        b[p]
    }

    /// `c` of the newest row; false where null or with no row.
    #[must_use]
    #[track_caller]
    pub fn boolean(&self, c: BoolColumn) -> bool {
        self.newest(c.0).is_some_and(|(b, p)| b[p] == 1.0)
    }

    /// `c` of row `i`, 0 the oldest of [`Ctx::rows`]; false where null.
    #[must_use]
    #[track_caller]
    pub fn boolean_at(&self, c: BoolColumn, i: usize) -> bool {
        let (b, p) = self.nth(c.0, i, "boolean_at");
        b[p] == 1.0
    }

    /// `c` of the newest row; empty where null or with no row.
    #[must_use]
    #[track_caller]
    pub fn list(&self, c: ListColumn) -> &'a [f64] {
        self.newest(c.0).map_or(&[], |(b, p)| list_at(b, p))
    }

    /// `c` of row `i`, 0 the oldest of [`Ctx::rows`]; empty where null.
    #[must_use]
    #[track_caller]
    pub fn list_at(&self, c: ListColumn, i: usize) -> &'a [f64] {
        let (b, p) = self.nth(c.0, i, "list_at");
        list_at(b, p)
    }

    /// Whether `c` of the newest row is null; true with no row.
    #[must_use]
    #[track_caller]
    pub fn none(&self, c: impl Column) -> bool {
        self.newest(c.column()).is_none_or(|(b, p)| b[p].is_nan())
    }

    /// Whether `c` of row `i` is null, 0 the oldest of [`Ctx::rows`].
    #[must_use]
    #[track_caller]
    pub fn none_at(&self, c: impl Column, i: usize) -> bool {
        let (b, p) = self.nth(c.column(), i, "none_at");
        b[p].is_nan()
    }
}

#[cfg(test)]
mod tests {
    use crate::rt::tests::{bar, caught, golden, line_of};
    use crate::rt::{GOES_ON, Run};
    use crate::{
        Anchor, Asof, Bar, BoolColumn, Ctx, Declare, Event, EventNumber, Events, Indicator, Kind,
        ListColumn, NumberColumn, Ohlc, Out, Pane, Plot, Product, Series, Source, Unit,
    };
    use alloc::string::ToString;
    use alloc::vec::Vec;
    use serde_json::{Value, json};
    use taji_indicators::manifest::Manifest;

    /// `run`'s manifest, parsed into the kernel's `Manifest` and checked.
    fn parsed<T: Indicator>(run: &mut Run<T>) -> Manifest {
        let m: Manifest = serde_json::from_str(run.manifest()).expect("a Manifest");
        assert_eq!(m.check(), Ok(()));
        m
    }

    fn same<T: Indicator>(run: &mut Run<T>, golden_name: &str) {
        let want: Manifest =
            serde_json::from_value(golden(golden_name)["manifest"].clone()).expect("the golden's");
        assert_eq!(parsed(run), want, "{golden_name}");
    }

    // ma_src.rs's declaration.
    #[derive(Clone)]
    struct MaSrc;
    impl Indicator for MaSrc {
        const NAME: &'static str = "MA of source";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            d.source("src", "close");
            d.int("length", 9);
            d.min(1);
            d.plot("ma", Kind::Line);
            MaSrc
        }
        fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
    }

    // anchored_vwap.rs's.
    #[derive(Clone)]
    struct AnchoredVwap;
    impl Indicator for AnchoredVwap {
        const NAME: &'static str = "Anchored VWAP";
        const PANE: Pane = Pane::Price;
        fn new(d: &mut Declare) -> Self {
            d.time("start", None);
            d.input_title("Anchor").confirm();
            d.anchor("anchor", "time");
            d.at("start");
            let vwap = d.plot("vwap", Kind::Line);
            d.title(vwap, "VWAP");
            AnchoredVwap
        }
        fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
    }

    // cvd.rs's (the example).
    #[derive(Clone)]
    struct CvdExample;
    impl Indicator for CvdExample {
        const NAME: &'static str = "Cumulative Volume Delta";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            d.anchor("anchor", "session");
            d.bars("ltf").interval("1m").done();
            d.ohlc("cvd", Ohlc::Candle);
            CvdExample
        }
        fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
    }

    // rsi_htf.rs's.
    #[derive(Clone)]
    struct RsiHtf;
    impl Indicator for RsiHtf {
        const NAME: &'static str = "RSI of 1h";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            d.int("length", 14);
            d.min(2);
            d.bars("h").interval("1h").done();
            d.plot("rsi", Kind::Line);
            RsiHtf
        }
        fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
    }

    // dialog_inputs.rs's.
    #[derive(Clone)]
    struct Dialogs;
    impl Indicator for Dialogs {
        const NAME: &'static str = "Dialog inputs";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            d.bool("show", true);
            d.input_title("Show")
                .group("Look")
                .tooltip("Draws the plot.");
            d.text("label", "ab");
            d.input_title("Label")
                .group("Look")
                .inline("row")
                .active("show");
            d.color_input("hue", crate::Color::hex(0x2962ff));
            d.group("Look").inline("row");
            d.session("hours", "0930-1600");
            d.input_title("Session");
            d.interval("frame", "1h");
            d.input_title("Timeframe");
            d.symbol("ticker", "SPY");
            d.input_title("Symbol");
            d.choice("mode", "fast", &["fast", "slow"]);
            d.input_title("Mode");
            d.plot("n", Kind::Line);
            Dialogs
        }
        fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
    }

    // gex_net.rs's.
    #[derive(Clone)]
    struct GexNet;
    impl Indicator for GexNet {
        const NAME: &'static str = "GEX net";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            d.choice(
                "lens",
                "gamma",
                &["gamma", "delta", "vanna", "charm", "vega", "iv_oi", "oi"],
            );
            d.choice(
                "expiries",
                "all",
                &[
                    "all",
                    "0dte",
                    "week",
                    "month",
                    "front",
                    "to_friday",
                    "to_next_friday",
                    "to_opex",
                    "to_next_opex",
                    "to_q_opex",
                ],
            );
            d.choice("units", "usd", &["usd", "underlying"]);
            let gex = d
                .product("gex", "taji-gex.levels")
                .word_input("lens", "lens")
                .word_input("expiries", "expiries")
                .word_input("units", "units")
                .done();
            d.number(gex, "net");
            let net = d.plot("net", Kind::Line);
            d.title(net, "Net");
            d.unit(net, Unit::Usd);
            d.levels("zero", &[0.0]);
            GexNet
        }
        fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
    }

    // taji-orderflow's cvd.rs.
    #[derive(Clone)]
    struct Flow;
    impl Indicator for Flow {
        const NAME: &'static str = "Cumulative delta";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            d.anchor("session", "session");
            let flow = d.product("flow", "taji-orderflow.delta").done();
            d.number(flow, "delta");
            let cvd = d.plot("cvd", Kind::Line);
            d.title(cvd, "CVD");
            d.unit(cvd, Unit::Count);
            Flow
        }
        fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
    }

    #[test]
    fn each_feed_kind_of_the_examples_and_plugins_parses_into_its_goldens_manifest() {
        same(&mut Run::<MaSrc>::default(), "example.ma_src");
        same(&mut Run::<AnchoredVwap>::default(), "example.anchored_vwap");
        same(&mut Run::<CvdExample>::default(), "example.cvd");
        same(&mut Run::<RsiHtf>::default(), "example.rsi_htf");
        same(&mut Run::<Dialogs>::default(), "example.dialog_inputs");
        same(&mut Run::<GexNet>::default(), "taji-gex.gex_net");
        same(&mut Run::<Flow>::default(), "taji-orderflow.cvd");
        let mut run = Run::<GexNet>::default();
        run.bind_str("expiries", "0dte");
        same(&mut run, "taji-gex.gex_net@expiries_0dte");
    }

    #[derive(Clone)]
    struct EveryFeed;
    impl Indicator for EveryFeed {
        const NAME: &'static str = "Every feed";
        const PANE: Pane = Pane::Price;
        fn new(d: &mut Declare) -> Self {
            d.time("from", Some(1_700_000_000_000));
            d.price("level", Some(101.5));
            d.price("pick", None);
            d.confirm();
            d.source("src", "hl2");
            d.anchor("period", "week");
            d.interval("frame", "D");
            d.symbol("ticker", "QQQ");
            let n = d.int("n", 3);
            d.float("k", 0.25);
            d.bool("on", false);
            d.text("label", "a\"b");
            d.bars("daily")
                .interval_input("frame")
                .symbol_input("ticker")
                .depth(3)
                .asof(Asof::Open)
                .done();
            d.bars("spy").symbol("SPY").asof(Asof::Close).done();
            for (name, event) in [
                ("divs", Event::Dividends),
                ("splits", Event::Splits),
                ("earn", Event::Earnings),
            ] {
                d.events(name, event);
            }
            d.product("chain", "vendor.chain")
                .word("dte", 30)
                .word("ratio", 0.5)
                .word("calls", true)
                .word("side", "put")
                .word_input("count", "n")
                .word_input("scale", "k")
                .word_input("flag", "on")
                .word_input("tag", "label")
                .symbol_input("ticker")
                .asof(Asof::Close)
                .done();
            let p = d.plot("p", Kind::Line);
            let _ = n;
            let _ = p;
            EveryFeed
        }
        fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
    }

    #[test]
    fn every_input_and_data_kind_reaches_the_manifest_computed_where_one_names_an_input() {
        let mut run = Run::<EveryFeed>::default();
        run.bind_num("n", 7.0);
        run.bind_str("frame", "W");
        parsed(&mut run);
        let v: Value = serde_json::from_str(run.manifest()).expect("JSON");
        let want = json!({
            "name": "Every feed", "pane": "price",
            "inputs": [
                ["from", {"kind": "time", "default": 1_700_000_000_000_i64}],
                ["level", {"kind": "price", "default": 101.5}],
                ["pick", {"kind": "price", "confirm": true}],
                ["src", {"kind": "source", "default": "hl2"}],
                ["period", {"kind": "anchor", "default": "week"}],
                ["frame", {"kind": "interval", "default": "D"}],
                ["ticker", {"kind": "symbol", "default": "QQQ"}],
                ["n", {"kind": "int", "default": 3}],
                ["k", {"kind": "float", "default": 0.25}],
                ["on", {"kind": "bool", "default": false}],
                ["label", {"kind": "text", "default": "a\"b"}],
            ],
            "data": [
                ["daily", {"kind": "bars", "interval": "W", "symbol": "QQQ", "depth": 3, "asof": "open"}],
                ["spy", {"kind": "bars", "symbol": "SPY", "asof": "close"}],
                ["divs", {"kind": "events", "event": "dividends"}],
                ["splits", {"kind": "events", "event": "splits"}],
                ["earn", {"kind": "events", "event": "earnings"}],
                ["chain", {"kind": "product", "product": "vendor.chain", "words": {
                    "dte": 30, "ratio": 0.5, "calls": true, "side": "put",
                    "count": 7, "scale": 0.25, "flag": false, "tag": "a\"b",
                }, "symbol": "QQQ", "asof": "close"}],
            ],
            "computed": true,
            "plots": [["p", {"kind": "line"}]],
            "max_lines": 50, "max_labels": 50, "max_boxes": 50, "max_polylines": 50,
        });
        assert_eq!(v, want);
    }

    #[derive(Clone)]
    struct Columns;
    impl Indicator for Columns {
        const NAME: &'static str = "Columns";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            let g = d.product("g", "gex.levels").done();
            d.number(g, "net");
            d.number(g, "flip"); // never placed
            Columns
        }
        fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
    }

    #[test]
    fn a_product_column_the_host_never_placed_panics_in_setup_naming_it() {
        let mut run = Run::<Columns>::default();
        // Before the host gives the columns there is nothing to check against.
        run.setup();
        run.column("g", "net", 0, 0);
        run.column("g", "calls", 0, 1);
        let line = line_of(include_str!("feeds.rs"), "// never placed");
        assert_eq!(
            caught(|| run.setup()),
            ("data g: gex.levels serves no column flip".to_string(), line)
        );
    }

    /// A live step's feed row and pool.
    fn feed<T: Indicator>(run: &mut Run<T>, row: &[f64], pool: &[f64]) {
        run.row(row.len()).copy_from_slice(row);
        run.pool(pool.len()).copy_from_slice(pool);
    }

    #[derive(Clone)]
    struct Fed {
        src: Source,
        a: Anchor,
        p: [Plot; 4],
    }
    impl Indicator for Fed {
        const NAME: &'static str = "Fed";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            Fed {
                src: d.source("src", "close"),
                a: d.anchor("a", "session"),
                p: ["s", "st", "ps", "tick"].map(|n| d.plot(n, Kind::Line)),
            }
        }
        fn next(&mut self, _: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
            out.set(self.p[0], ctx.source(self.src));
            out.set(self.p[1], u8::from(ctx.starts(self.a)));
            out.set(self.p[2], ctx.period_start(self.a));
            let info = ctx.syminfo();
            let ticker = info.tickerid.as_deref().map_or(0, str::len);
            out.set(self.p[3], info.mintick + ticker as f64);
        }
    }

    fn outs<T: Indicator>(run: &mut Run<T>) -> Vec<f64> {
        run.outs().to_vec()
    }

    /// `run` with each of `plots` at its index of the outputs.
    fn slots<T: Indicator>(run: &mut Run<T>, plots: &[&str]) {
        for (k, name) in plots.iter().enumerate() {
            run.slot(name, k as i32, -1);
        }
    }

    #[test]
    fn a_fed_input_and_the_symbol_read_where_the_host_placed_them_and_na_before() {
        let fed = ["s", "st", "ps", "tick"];
        let mut run = Run::<Fed>::default();
        slots(&mut run, &fed);
        run.setup();
        run.step(&bar(1.0), 1);
        let o = outs(&mut run);
        assert!(o[0].is_nan() && o[1] == 0.0 && o[2].is_nan() && o[3].is_nan());
        let mut run = Run::<Fed>::default();
        run.place(0, "src", 2);
        run.place(0, "a", 0);
        slots(&mut run, &fed);
        run.setup();
        run.sym_str(0, "SPY");
        run.sym_num(3, 0.25);
        feed(&mut run, &[1.0, 20_240_304.0, 5.5], &[]);
        run.step(&bar(1.0), 1);
        assert_eq!(outs(&mut run), [5.5, 1.0, 20_240_304.0, 3.25]);
    }

    #[test]
    fn the_host_placing_what_was_never_declared_panics_naming_it() {
        for (kind, name, message) in [
            (0, "nope", "unknown input nope"),
            (1, "nope", "unknown data nope"),
            (0, "length", "input length is not fed"),
        ] {
            let mut run = Run::<RsiHtf>::default();
            run.place(kind, name, 0);
            assert_eq!(caught(|| run.setup()).0, message);
        }
        let mut run = Run::<RsiHtf>::default();
        run.column("nope", "x", 0, 0);
        assert_eq!(caught(|| run.setup()).0, "unknown data nope");
    }

    #[derive(Clone)]
    struct Htf {
        h: Series,
        ltf: Series,
        p: [Plot; 5],
    }
    impl Indicator for Htf {
        const NAME: &'static str = "Htf";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            Htf {
                h: d.bars("h").interval("1h").depth(2).done(),
                ltf: d.bars("ltf").interval("1m").done(),
                p: ["last", "changed", "prior", "volume", "forming"].map(|n| d.plot(n, Kind::Line)),
            }
        }
        fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
            match bar.phase {
                1 => out.set(self.p[4], ctx.forming(self.h).close), // forming
                2 => _ = ctx.last(self.ltf),                        // finer
                3 => _ = ctx.at(self.h, 2),                         // too deep
                4 => _ = ctx.intrabars(self.h),                     // not finer
                _ => {
                    out.set(self.p[0], ctx.last(self.h).close);
                    out.set(self.p[1], u8::from(ctx.changed(self.h)));
                    out.set(self.p[2], ctx.at(self.h, 1).close);
                    let v: f64 = ctx.intrabars(self.ltf).iter().map(|b| b.volume).sum();
                    out.set(self.p[3], v);
                }
            }
        }
    }

    /// `h` at 0 (depth 2: 21 columns), `ltf` at 21 (15): its count at 35.
    fn htf() -> Run<Htf> {
        let mut run = Run::<Htf>::default();
        run.place(1, "h", 0);
        run.place(1, "ltf", 21);
        slots(&mut run, &["last", "changed", "prior", "volume", "forming"]);
        run.setup();
        run
    }

    /// A row whose `h` closed at `close` after 9, forming at 11 and nesting,
    /// and whose `ltf` holds `intrabars` this bar.
    fn htf_row(close: f64, intrabars: usize) -> Vec<f64> {
        let mut row = std::vec![f64::NAN; 36];
        row[..7].copy_from_slice(&[0.0, 1.0, 1.0, 1.0, close, 1.0, 1.0]);
        row[11] = 9.0;
        row[17] = 11.0;
        row[19] = 1.0;
        row[35] = intrabars as f64;
        row
    }

    /// An intrabar of volume `v`.
    fn intrabar(v: f64) -> [f64; 6] {
        [0.0, 1.0, 1.0, 1.0, 1.0, v]
    }

    #[test]
    fn a_series_reads_its_columns_and_its_intrabars_from_the_pool() {
        let mut run = htf();
        let pool: Vec<f64> = [intrabar(3.0), intrabar(4.0)].concat();
        feed(&mut run, &htf_row(10.0, 2), &pool);
        assert_eq!(run.step(&bar(1.0), 1), 0);
        assert_eq!(outs(&mut run)[..4], [10.0, 1.0, 9.0, 7.0]);
        assert!(!run.repaints());
        let b = Bar {
            phase: 1,
            ..bar(1.0)
        };
        assert_eq!(run.step(&b, 2), 2, "bit 1: a .forming was read");
        assert_eq!(outs(&mut run)[4], 11.0);
        assert!(run.repaints());
        assert_eq!(run.step(&bar(1.0), 2), 0);
        assert!(run.repaints(), "repaints since setup");
    }

    #[test]
    fn a_historys_pool_is_read_on_from_bar_to_bar_within_a_chunk() {
        let counts = [1, 0, 2, 1];
        let volumes = [[5.0, 0.0], [0.0, 0.0], [1.0, 2.0], [7.0, 0.0]];
        let mut live = htf();
        let mut want = Vec::new();
        for (n, v) in counts.iter().zip(volumes) {
            let pool: Vec<f64> = v[..*n].iter().flat_map(|v| intrabar(*v)).collect();
            feed(&mut live, &htf_row(10.0, *n), &pool);
            live.step(&bar(1.0), 1);
            want.push(outs(&mut live)[3]);
        }
        assert_eq!(want, [5.0, 0.0, 3.0, 7.0]);
        let mut run = htf();
        run.row(36);
        let mut got = Vec::new();
        for chunk in [0..3, 3..4] {
            let n = chunk.len();
            run.bars(n).fill(0.0);
            let rows: Vec<f64> = counts[chunk.clone()]
                .iter()
                .flat_map(|c| htf_row(10.0, *c))
                .collect();
            run.rows(n).copy_from_slice(&rows);
            let pool: Vec<f64> = (chunk.clone())
                .flat_map(|i| volumes[i][..counts[i]].iter().flat_map(|v| intrabar(*v)))
                .collect();
            run.pool(pool.len()).copy_from_slice(&pool);
            run.history(n, if chunk.end == 4 { 0 } else { GOES_ON });
            got.extend(run.results().chunks(5).map(|r| r[3]));
        }
        assert_eq!(got, want);
    }

    #[test]
    fn a_series_read_the_wrong_way_panics_at_the_callers_line() {
        for (phase, mark, row, message) in [
            (
                2,
                "// finer",
                htf_row(10.0, 0),
                "ctx.last(ltf): 1m is finer than the interval it computes on: read ctx.intrabars(ltf)",
            ),
            (
                3,
                "// too deep",
                htf_row(10.0, 0),
                "ctx.at(h, 2): k outside 0..1; .depth(n) on d.bars reaches further",
            ),
            (
                4,
                "// not finer",
                htf_row(10.0, 0),
                "ctx.intrabars(h): 1h is not finer than the interval it computes on",
            ),
            (
                1,
                "// forming",
                {
                    let mut r = htf_row(10.0, 0);
                    r[19] = 0.0;
                    r
                },
                "ctx.forming(h): the chart's bars do not nest in 1h",
            ),
        ] {
            let mut run = htf();
            feed(&mut run, &row, &[]);
            let b = Bar { phase, ..bar(1.0) };
            let line = line_of(include_str!("feeds.rs"), mark);
            assert_eq!(caught(|| _ = run.step(&b, 1)), (message.to_string(), line));
        }
    }

    #[derive(Clone)]
    struct Rows {
        divs: Events,
        amount: EventNumber,
        g: Product,
        net: NumberColumn,
        on: BoolColumn,
        xs: ListColumn,
        p: [Plot; 9],
    }
    impl Indicator for Rows {
        const NAME: &'static str = "Rows";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            let divs = d.events("divs", Event::Dividends);
            let g = d.product("g", "vendor.rows").done();
            Rows {
                divs,
                amount: d.event_number(divs, "amount"),
                g,
                net: d.number(g, "net"),
                on: d.boolean(g, "on"),
                xs: d.list(g, "xs"),
                p: ROWS.map(|n| d.plot(n, Kind::Line)),
            }
        }
        fn next(&mut self, _: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
            let rows = ctx.rows(self.g);
            let xs = ctx.list(self.xs);
            let values = [
                ctx.event(self.amount),
                ctx.event_date(self.divs),
                f64::from(u8::from(ctx.event_changed(self.divs))),
                rows as f64,
                f64::from(u8::from(ctx.product_changed(self.g))),
                ctx.number(self.net),
                f64::from(u8::from(ctx.boolean(self.on))),
                if ctx.none(self.xs) {
                    -1.0
                } else {
                    xs.iter().sum::<f64>() + xs.len() as f64 * 100.0
                },
                if rows > 1 && ctx.none_at(self.on, 1) && ctx.boolean_at(self.on, 0) {
                    ctx.number_at(self.net, 0) + ctx.list_at(self.xs, 0).len() as f64 * 10.0
                } else {
                    NA_
                },
            ];
            for (p, v) in self.p.iter().zip(values) {
                out.set(*p, v);
            }
        }
    }
    const NA_: f64 = f64::NAN;
    const ROWS: [&str; 9] = [
        "amount", "date", "changed", "rows", "moved", "net", "on", "xs", "first",
    ];

    fn rows() -> Run<Rows> {
        let mut run = Run::<Rows>::default();
        run.place(1, "divs", 0);
        run.place(1, "g", 3);
        run.column("divs", "amount", 0, 1);
        run.column("g", "net", 0, 0);
        run.column("g", "on", 1, 1);
        run.column("g", "xs", 2, 2);
        slots(&mut run, &ROWS);
        run.setup();
        run
    }

    fn same_bits(a: &[f64], b: &[f64]) -> bool {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|(a, b)| a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()))
    }

    #[test]
    fn events_and_product_rows_read_their_cells_and_a_bar_with_none_the_last_closes_row() {
        let mut run = rows();
        // Two rows: net 1, on, xs [7, 8]; then net 2, on null, xs null.
        let pool = [1.0, 1.0, 2.0, 7.0, 8.0, 2.0, NA_, NA_];
        feed(&mut run, &[20_240_301.0, 0.5, 1.0, 2.0, 2.0, 2.0], &pool);
        run.step(&bar(1.0), 1);
        let first = 1.0 + 2.0 * 10.0;
        let want = [0.5, 20_240_301.0, 1.0, 2.0, 1.0, 2.0, 0.0, -1.0, first];
        assert!(same_bits(&outs(&mut run), &want), "{:?}", outs(&mut run));
        // A forming tick moves with a row of its own; it is gone at the next bar.
        feed(
            &mut run,
            &[20_240_301.0, 0.5, 0.0, 1.0, 1.0, 1.0],
            &[5.0, 1.0, 1.0, 9.0],
        );
        run.step(&bar(1.0), 2);
        assert_eq!(outs(&mut run)[5..8], [5.0, 1.0, 109.0]);
        feed(&mut run, &[20_240_301.0, 0.5, 0.0, 0.0, 0.0, 0.0], &[]);
        run.step(&bar(1.0), 1);
        let o = outs(&mut run);
        assert_eq!(
            (o[2], o[3], o[4], o[5], o[6], o[7]),
            (0.0, 0.0, 0.0, 2.0, 0.0, -1.0)
        );
        assert!(o[8].is_nan());
    }

    #[test]
    fn a_product_row_outside_its_rows_panics_at_the_callers_line() {
        #[derive(Clone)]
        struct Past(NumberColumn);
        impl Indicator for Past {
            const NAME: &'static str = "Past";
            const PANE: Pane = Pane::Own;
            fn new(d: &mut Declare) -> Self {
                let g = d.product("g", "vendor.rows").done();
                Past(d.number(g, "net"))
            }
            fn next(&mut self, _: &Bar, ctx: &Ctx, _: &mut Out<'_>) {
                _ = ctx.number_at(self.0, 1); // past the rows
            }
        }
        let mut run = Run::<Past>::default();
        run.place(1, "g", 0);
        run.column("g", "net", 0, 0);
        run.setup();
        feed(&mut run, &[1.0, 1.0, 1.0], &[4.0]);
        let line = line_of(include_str!("feeds.rs"), "// past the rows");
        assert_eq!(
            caught(|| _ = run.step(&bar(1.0), 1)),
            (
                "ctx.number_at: g has 1 rows, so row 1 is not one".to_string(),
                line
            )
        );
    }

    #[test]
    fn a_product_column_read_with_no_columns_given_panics_at_the_callers_line() {
        #[derive(Clone)]
        struct Unplaced(NumberColumn);
        impl Indicator for Unplaced {
            const NAME: &'static str = "Unplaced";
            const PANE: Pane = Pane::Own;
            fn new(d: &mut Declare) -> Self {
                let g = d.product("g", "vendor.rows").done();
                Unplaced(d.number(g, "net"))
            }
            fn next(&mut self, _: &Bar, ctx: &Ctx, _: &mut Out<'_>) {
                _ = ctx.number(self.0); // no columns given
            }
        }
        let mut run = Run::<Unplaced>::default();
        run.place(1, "g", 0);
        run.setup();
        feed(&mut run, &[0.0, 0.0], &[]);
        let line = line_of(include_str!("feeds.rs"), "// no columns given");
        assert_eq!(
            caught(|| _ = run.step(&bar(1.0), 1)),
            ("data g: the host placed no column net".to_string(), line)
        );
    }

    #[derive(Clone)]
    struct WrongKind;
    impl Indicator for WrongKind {
        const NAME: &'static str = "Wrong kind";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            let g = d.product("g", "vendor.rows").done();
            d.boolean(g, "net"); // a number
            let e = d.events("e", Event::Splits);
            d.event_number(e, "amount"); // no such field
            WrongKind
        }
        fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
    }

    #[test]
    fn a_column_of_the_wrong_kind_or_a_field_the_event_lacks_panics_at_the_callers_line() {
        let mut run = Run::<WrongKind>::default();
        run.column("g", "net", 0, 0);
        let line = line_of(include_str!("feeds.rs"), "// a number");
        assert_eq!(
            caught(|| run.setup()),
            (
                "data g: column net is a number, not a bool".to_string(),
                line
            )
        );
        let mut run = Run::<WrongKind>::default();
        run.column("e", "ratio_from", 0, 1);
        run.column("e", "ratio_to", 0, 2);
        let line = line_of(include_str!("feeds.rs"), "// no such field");
        assert_eq!(
            caught(|| run.setup()),
            ("data e: splits has no field amount".to_string(), line)
        );
    }
}
