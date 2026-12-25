//! The sums a read works out (`calc`): `name = formula`, more joined by `;`,
//! each a column its answer gains. [`Calc::parse`] reads the text once,
//! [`Calc::reads`] names the other reads it needs, [`Calc::check`] judges its
//! names, columns and units against schemas with nothing read, and
//! [`Calc::apply`] works it out. Every figure carries what it counts, and every
//! column one more of no row, counting what the schema says: the check is the
//! same walk as the working out, over no rows. A refusal is a sentence holding
//! its place in the text, a character counted from 1.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use arrow::array::{Array, ArrayRef, AsArray, Float64Array, RecordBatch, RecordBatchOptions};
use arrow::datatypes::{
    DataType, Decimal128Type, Field, Float64Type, Int64Type, Schema, SchemaRef,
};
use taji_brokerage::read::{Subject, dec_at, parse_symbols};
use taji_brokerage::reference::Currency;
use taji_plugin::Unit as Word;

const MAX_CHARS: usize = 2_000;
const MAX_SUMS: usize = 16;
/// Other reads under one text, those inside brackets among them.
const MAX_READS: usize = 8;
const MAX_BRACKETS: usize = 2;
const MAX_NESTED: usize = 32;
/// `prev`'s furthest row back: the most rows a read serves a symbol.
const MAX_BACK: usize = 10_000;
const MAX_DIGITS: usize = 10;
/// The most figures one ask works out, its steps by the rows it reads: at 24
/// bytes each, 240 MB held.
const MAX_FIGURES: usize = 10_000_000;

/// A read as a sum names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub product: String,
    /// The words in its brackets, verbatim and unescaped, `calc` among them;
    /// `None` for a product named bare, read for the asking read's own symbols
    /// ([`items`]).
    pub words: Option<Vec<(String, String)>>,
}

impl Read {
    /// A word's value; an empty one is an absent one, as on the wire.
    fn word(&self, name: &str) -> Option<&str> {
        let words = self.words.as_deref().unwrap_or_default();
        (words.iter().find(|(word, _)| word == name))
            .map(|(_, value)| value.as_str())
            .filter(|value| !value.is_empty())
    }

    /// How many items its `symbols` name.
    fn asked(&self) -> Result<usize, String> {
        match self.word("symbols") {
            None => Ok(0),
            Some(raw) => parse_symbols(raw).map(|items| items.len()),
        }
    }

    /// Whether a row finds its own symbol's rows here, not all of them: a read
    /// bracketed for one symbol, or of none, answers every row.
    pub fn by_symbol(&self, schema: &Schema) -> bool {
        self.words.is_none() || (self.asked() != Ok(1) && names_symbols(schema))
    }

    /// The columns a row's place in time is read from, the first that states
    /// one; none where no column puts one symbol's rows in order: a chain's
    /// contracts, a book's levels, a statement's lines and a filing's share an
    /// instant, and `knowable_utc` is when a row was known, not what it is of.
    fn clock(&self, schema: &Schema) -> Vec<&'static str> {
        let columns: &[&str] = match self.product.as_str() {
            "bars" => &["start_dt"],
            // Without either a quote is now, a row a symbol.
            "quotes" if self.word("from").or(self.word("limit")).is_some() => &["ts"],
            "trades" | "option_flow" | "imbalance" | "status" => &["ts_event", "ts_init"],
            "index_daily" => &["ts_utc"],
            "earnings" => &["report_date"],
            "corporate_actions" => &["ex_date", "effective_date"],
            // One a published action, known when it was.
            "ratings" => &["knowable_utc"],
            plugins if plugins.contains('.') => &["ts_ms", "ts_utc"],
            _ => &[],
        };
        (columns.iter().copied())
            .filter(|column| schema.column_with_name(column).is_some())
            .collect()
    }
}

/// A read's answer and the items it was asked for. A row's item is its `item`,
/// else its bare `symbol`, which two classes may share: it is the asked item
/// spelled so, and refused where two are.
#[derive(Clone, Copy)]
pub struct Rows<'a> {
    pub batch: &'a RecordBatch,
    pub asked: &'a [Subject],
}

/// What refuses a read, and how to put it right.
type Why = (String, String);

/// The items `rows` are of, each once: what a product named bare is read for.
///
/// # Errors
/// Rows whose symbols cannot be told apart, in words.
pub fn items(rows: Rows<'_>) -> Result<Vec<String>, String> {
    let mut seen = BTreeSet::new();
    let named = named(rows).map_err(|(what, how)| format!("{what}: {how}"))?;
    Ok((named.into_iter().flatten())
        .filter(|item| !item.is_empty() && seen.insert(item.clone()))
        .collect())
}

/// The columns that name a row's symbol where it has no `item`: a chain's rows
/// are its underlying's.
const SYMBOLS: [&str; 3] = ["symbol", "underlying", "series"];

/// What else tells one row from another, by [`named`] and [`Read::clock`]: no
/// sum takes one's name, whether or not its read has the column yet.
const TOLD_BY: [&str; 11] = [
    "item",
    "start_dt",
    "ts",
    "ts_event",
    "ts_init",
    "ts_ms",
    "ts_utc",
    "report_date",
    "ex_date",
    "effective_date",
    "knowable_utc",
];

/// Whether `schema`'s rows say whose they are.
fn names_symbols(schema: &Schema) -> bool {
    schema.column_with_name("item").is_some()
        || (SYMBOLS.iter()).any(|name| schema.column_with_name(name).is_some())
}

fn nameless() -> Why {
    let what = "a read of several symbols whose rows name none";
    (what.into(), "read one symbol at a time".into())
}

/// Each row's item: empty for rows of no symbol at all, `None` for one that
/// leaves its symbol null, a bare symbol where no asked item is spelled so.
pub fn named(rows: Rows<'_>) -> Result<Vec<Option<String>>, Why> {
    let n = rows.batch.num_rows();
    let text = |name: &str| (rows.batch.column_by_name(name)?).as_string_opt::<i32>();
    let (stated, symbols) = (text("item"), SYMBOLS.iter().find_map(|name| text(name)));
    if stated.is_none() && symbols.is_none() {
        return match rows.asked {
            [] => Ok(vec![Some(String::new()); n]),
            [one] => Ok(vec![Some(one.to_string()); n]),
            _ => Err(nameless()),
        };
    }
    let mut asked = BTreeMap::<String, Vec<String>>::new();
    for item in rows.asked {
        asked.entry(item.key()).or_default().push(item.to_string());
    }
    let at = |column: Option<&arrow::array::StringArray>, row: usize| {
        (column.filter(|c| c.is_valid(row)).map(|c| c.value(row)))
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    (0..n)
        .map(|row| {
            let Some(symbol) = at(symbols, row).filter(|_| at(stated, row).is_none()) else {
                return Ok(at(stated, row));
            };
            match asked.get(&symbol).map(Vec::as_slice) {
                None => Ok(Some(symbol)),
                Some([one]) => Ok(Some(one.clone())),
                Some(many) => Err((
                    format!("{symbol} is {} in one read", many.join(" and ")),
                    "read them apart".into(),
                )),
            }
        })
        .collect()
}

/// A stated unit: a word of a plugin's manifest, or a currency but `usd`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Of(Word),
    Money(Currency),
}

impl Unit {
    /// `None` for a word that is neither: it states nothing a sum can check.
    fn of_word(word: &str) -> Option<Self> {
        let word = word.to_ascii_lowercase();
        (Word::ALL.into_iter().find(|unit| unit.word() == word))
            .map(Self::Of)
            .or_else(|| Currency::of_code(&word).map(Self::Money))
    }

    fn word(&self) -> &str {
        match self {
            Self::Of(unit) => unit.word(),
            Self::Money(currency) => currency.code(),
        }
    }
}

/// What a figure counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Counts {
    /// A number of the text's own.
    Plain,
    /// A column that states no unit, or a sum that has none.
    Unstated,
    /// Its row's to say: of a schema, or a null whose row is not there.
    ByRow,
    Stated(Unit),
}

use Counts::{ByRow, Plain, Stated, Unstated};

const PRICE: Counts = Stated(Unit::Of(Word::Price));
const USD: Counts = Stated(Unit::Of(Word::Usd));
const SHARES: Counts = Stated(Unit::Of(Word::Shares));
const CONTRACTS: Counts = Stated(Unit::Of(Word::Contracts));
const RATIO: Counts = Stated(Unit::Of(Word::Ratio));
const PERCENT: Counts = Stated(Unit::Of(Word::Percent));
const COUNT: Counts = Stated(Unit::Of(Word::Count));

/// What `a * b` counts, and which side is a percent to divide by 100. The
/// multiplier is the same side whichever is written first: `0.5 * change_pct`
/// is as `change_pct * 0.5`, half the percent.
fn times(a: Counts, b: Counts) -> (Counts, bool, bool) {
    let scales = |c| {
        [Plain, RATIO, PERCENT, COUNT, CONTRACTS]
            .iter()
            .position(|held| *held == c)
    };
    match (scales(a), scales(b)) {
        _ if a == ByRow || b == ByRow => (ByRow, false, false),
        _ if [(PRICE, SHARES), (SHARES, PRICE)].contains(&(a, b)) => (USD, false, false),
        (None, None) => (Unstated, false, false),
        (Some(left), right) if right.is_none_or(|right| left < right) => (b, a == PERCENT, false),
        _ => (a, false, b == PERCENT),
    }
}

/// What `a / b` counts, as [`times`]. A plain number divides as it multiplies:
/// `x / 2` is `x * 0.5`. A price is dollars, so another money over shares has
/// no unit, nor has one over a price.
fn per(a: Counts, b: Counts) -> (Counts, bool, bool) {
    match (a, b) {
        (ByRow, _) | (_, ByRow) => (ByRow, false, false),
        (_, Plain) => (a, false, false),
        (Stated(x), Stated(y)) if x == y => (RATIO, false, false),
        (PERCENT, RATIO) | (RATIO, PERCENT) => (RATIO, a == PERCENT, b == PERCENT),
        (USD, PRICE) => (SHARES, false, false),
        (USD, SHARES) => (PRICE, false, false),
        _ => (Unstated, a == PERCENT, b == PERCENT),
    }
}

/// One figure of one row.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cell {
    /// Null where it cannot be known; a test's is 1 or 0.
    value: Option<f64>,
    counts: Counts,
}

impl Cell {
    /// Its value beside figures that count `counts`: a percent among ratios
    /// is one.
    fn among(self, counts: Counts) -> Option<f64> {
        hundredth(self.value, self.counts == PERCENT && counts == RATIO)
    }
}

/// What figures of many rows count, those only a row not there could say left
/// out; the first two that differ, else. A plain number goes with any but a
/// percent.
fn agreed(rows: impl Iterator<Item = Counts>) -> Result<Counts, (Counts, Counts)> {
    let mut held = ByRow;
    for next in rows {
        held = match (held, next) {
            (ByRow, one) | (one, ByRow) => one,
            (held, next) if held == next => held,
            (Plain, one) | (one, Plain) if one != PERCENT => one,
            differ => return Err(differ),
        };
    }
    Ok(held)
}

fn hundredth(value: Option<f64>, percent: bool) -> Option<f64> {
    value.map(|v| if percent { v / 100.0 } else { v })
}

/// A sum's figure: null past a double and where it is no number, and no `-0`.
fn figure(value: f64) -> Option<f64> {
    value.is_finite().then_some(value + 0.0)
}

fn test(holds: bool) -> f64 {
    f64::from(u8::from(holds))
}

/// `value` at the 15 digits a double keeps of `scale`, the largest figure it
/// came of: `10.3 - 10.2` is 0.1, so a size floored off it is not a share
/// short.
fn tidy(value: f64, scale: f64) -> f64 {
    if !value.is_finite() || !scale.is_normal() {
        return value;
    }
    #[expect(clippy::cast_possible_truncation, reason = "a double's exponent")]
    let places = 14 - scale.abs().log10().floor() as i32;
    if !(1..=300).contains(&places) {
        return value;
    }
    let by = 10f64.powi(places);
    (value * by).round() / by
}

/// One step of a formula in postfix, on the figures the steps before left.
#[derive(Debug, Clone, PartialEq)]
struct Step {
    act: Act,
    /// The word or sign it is written as.
    word: &'static str,
    /// Where that is.
    at: usize,
    /// The text of all it works out.
    text: (usize, usize),
}

#[derive(Debug, Clone, PartialEq)]
enum Act {
    Number(f64),
    Percent(f64),
    /// A bare word: an earlier sum, else this row's column.
    Named(String),
    /// Another read's column: its latest row.
    Latest(usize, String),
    Negate,
    Not,
    And,
    Or,
    /// `+ - * / ^` and the comparisons, by [`Step::word`].
    Two,
    /// `abs sqrt ln exp floor ceil`, by [`Step::word`].
    Each,
    Round(i32),
    /// `min` and `max` of so many.
    Among(usize),
    If,
    /// `price(x)` and its like; `None` for `number(x)`.
    States(Option<Unit>),
    /// Over the rows of one symbol: the last step's, or another read's column.
    Over {
        how: Over,
        /// Its first rows that never have a figure, as `prev` has no row to
        /// look back to there: no figure is missing in them.
        skip: usize,
        read: Option<(usize, String)>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Over {
    Sum,
    Avg,
    Stdev,
    Highest,
    Lowest,
    First,
    Last,
    Count,
    Prev(usize),
}

impl Over {
    fn follows_time(self) -> bool {
        matches!(self, Self::First | Self::Last | Self::Prev(_))
    }
}

#[derive(Debug, Clone)]
struct Sum {
    name: String,
    at: usize,
    formula: String,
    steps: Vec<Step>,
    /// [`Act::Over`]'s `skip` for one over this sum.
    lead: usize,
}

#[derive(Debug, Clone)]
struct Other {
    read: Read,
    at: usize,
    /// The sum that names it first.
    sum: usize,
    /// Its own `calc`.
    calc: Option<Calc>,
}

impl Other {
    /// [`Sum::lead`] of its column, on its own rows.
    fn lead(&self, column: &str) -> usize {
        let mut sums = self.calc.iter().flat_map(|calc| &calc.sums);
        (sums.find(|sum| sum.name == column)).map_or(0, |sum| sum.lead)
    }
}

/// A `calc`, parsed.
#[derive(Debug, Clone)]
pub struct Calc {
    /// The whole text, a nested one's too: every place is in it.
    text: Arc<str>,
    sums: Vec<Sum>,
    others: Vec<Other>,
}

/// `what` refused at byte `at` of `text`, and `how` to put it right.
fn refusal(text: &str, at: usize, what: &str, how: &str) -> String {
    let place = text.get(..at).unwrap_or(text).chars().count() + 1;
    format!("{what} at {place}: {how}")
}

struct Parser<'a> {
    text: &'a Arc<str>,
    at: usize,
    end: usize,
    brackets: usize,
    nested: usize,
    /// Other reads so far, those of an outer `calc` among them.
    spent: usize,
    sums: Vec<Sum>,
    others: Vec<Other>,
    steps: Vec<Step>,
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The bytes of `text` before its first character that is not `of`.
fn run(text: &str, of: impl Fn(char) -> bool) -> usize {
    text.find(|c| !of(c)).unwrap_or(text.len())
}

const COMPARED: [&str; 6] = ["<=", ">=", "==", "!=", "<", ">"];
const EACH: [&str; 6] = ["abs", "sqrt", "ln", "exp", "floor", "ceil"];
const OVERS: [(&str, Over); 9] = [
    ("sum", Over::Sum),
    ("avg", Over::Avg),
    ("stdev", Over::Stdev),
    ("highest", Over::Highest),
    ("lowest", Over::Lowest),
    ("first", Over::First),
    ("last", Over::Last),
    ("count", Over::Count),
    ("prev", Over::Prev(1)),
];

/// Every parse of a formula's part answers its lead ([`Sum::lead`]).
impl Parser<'_> {
    fn refuse<T>(&self, at: usize, what: &str, how: &str) -> Result<T, String> {
        Err(refusal(self.text, at, what, how))
    }

    fn rest(&self) -> &str {
        &self.text[self.at..self.end]
    }

    fn skip(&mut self) {
        self.at += run(self.rest(), char::is_whitespace);
    }

    fn eat(&mut self, sign: &str) -> bool {
        self.skip();
        let eaten = self.rest().starts_with(sign);
        self.at += if eaten { sign.len() } else { 0 };
        eaten
    }

    fn eat_word(&mut self, word: &str) -> bool {
        self.skip();
        let eaten = &self.rest()[..run(self.rest(), is_word)] == word;
        self.at += if eaten { word.len() } else { 0 };
        eaten
    }

    /// `sign`, else the refusal of what stands there.
    fn need(&mut self, sign: &str, how: &str) -> Result<(), String> {
        if self.eat(sign) {
            return Ok(());
        }
        self.unexpected(how)
    }

    fn unexpected<T>(&self, how: &str) -> Result<T, String> {
        let what = match self.rest().chars().next() {
            Some(c) => format!("unexpected `{c}`"),
            None => "the text ends".into(),
        };
        self.refuse(self.at, &what, how)
    }

    fn push(&mut self, act: Act, word: &'static str, at: usize, from: usize) {
        self.steps.push(Step {
            act,
            word,
            at,
            text: (from, self.at),
        });
    }

    fn sums(&mut self) -> Result<(), String> {
        loop {
            self.skip();
            let at = self.at;
            let name = self.rest()[..run(self.rest(), is_word)].to_owned();
            self.at += name.len();
            let named = |c: char| c.is_ascii_lowercase() || c == '_';
            if name.is_empty() {
                return self.unexpected("a sum is name = formula");
            }
            if !name.starts_with(named) || name.contains(|c: char| c.is_ascii_uppercase()) {
                let how = "a name is lowercase letters, digits and _, no digit first";
                return self.refuse(at, &format!("{name} is no name"), how);
            }
            if ["and", "or", "not"].contains(&name.as_str()) {
                let how = "it joins tests, so name the sum another word";
                return self.refuse(at, &format!("{name} is no name"), how);
            }
            if SYMBOLS.iter().chain(&TOLD_BY).any(|held| *held == name) {
                let how = "it tells rows apart, so name the sum another word";
                return self.refuse(at, &format!("{name} is no name"), how);
            }
            if self.sums.iter().any(|sum| sum.name == name) {
                return self.refuse(
                    at,
                    &format!("{name} is named twice"),
                    "a sum has one formula",
                );
            }
            if self.sums.len() == MAX_SUMS {
                let what = format!("{name} is a sum too many");
                return self.refuse(at, &what, &format!("{MAX_SUMS} at most"));
            }
            self.need("=", "a sum is name = formula")?;
            self.skip();
            let from = self.at;
            let lead = (self.formula()).map_err(|why| format!("{name}: {why}"))?;
            self.sums.push(Sum {
                name,
                at,
                formula: self.text[from..self.at].trim().to_owned(),
                steps: std::mem::take(&mut self.steps),
                lead,
            });
            self.skip();
            if self.rest().is_empty() {
                return Ok(());
            }
            self.need(";", "a sum ends at ; and a test for equal is ==")?;
        }
    }

    /// `part`, one level deeper than what holds it.
    fn deeper(
        &mut self,
        part: impl FnOnce(&mut Self) -> Result<usize, String>,
    ) -> Result<usize, String> {
        if self.nested == MAX_NESTED {
            let how = format!("{MAX_NESTED} levels at most: name a part of it first");
            return self.refuse(self.at, "nested too deep", &how);
        }
        self.nested += 1;
        let lead = part(self);
        self.nested -= 1;
        lead
    }

    fn formula(&mut self) -> Result<usize, String> {
        self.joined("or", Act::Or, |p| p.joined("and", Act::And, Self::negated))
    }

    fn joined(
        &mut self,
        word: &'static str,
        act: Act,
        part: impl Fn(&mut Self) -> Result<usize, String>,
    ) -> Result<usize, String> {
        self.skip();
        let from = self.at;
        let mut lead = part(self)?;
        while self.eat_word(word) {
            let at = self.at - word.len();
            lead = lead.max(part(self)?);
            self.push(act.clone(), word, at, from);
        }
        Ok(lead)
    }

    fn negated(&mut self) -> Result<usize, String> {
        self.skip();
        let from = self.at;
        if !self.eat_word("not") {
            return self.compared();
        }
        let lead = self.deeper(Self::negated)?;
        self.push(Act::Not, "not", from, from);
        Ok(lead)
    }

    fn compared(&mut self) -> Result<usize, String> {
        self.skip();
        let from = self.at;
        let mut lead = self.added()?;
        if let Some((word, at)) = self.sign(&COMPARED) {
            lead = lead.max(self.added()?);
            self.push(Act::Two, word, at, from);
            if let Some((word, at)) = self.sign(&COMPARED) {
                let how = "join two tests with and";
                return self.refuse(at, &format!("a second {word}"), how);
            }
        }
        Ok(lead)
    }

    /// The first of `signs` that stands here, and where.
    fn sign(&mut self, signs: &[&'static str]) -> Option<(&'static str, usize)> {
        let word = signs.iter().find(|sign| self.eat(sign))?;
        Some((word, self.at - word.len()))
    }

    fn added(&mut self) -> Result<usize, String> {
        self.chained(&["+", "-"], |p| p.chained(&["*", "/"], Self::signed))
    }

    fn chained(
        &mut self,
        signs: &[&'static str],
        part: impl Fn(&mut Self) -> Result<usize, String>,
    ) -> Result<usize, String> {
        self.skip();
        let from = self.at;
        let mut lead = part(self)?;
        while let Some((word, at)) = self.sign(signs) {
            lead = lead.max(part(self)?);
            self.push(Act::Two, word, at, from);
        }
        Ok(lead)
    }

    /// `-x ^ 2` is `-(x ^ 2)`, and `2 ^ -x` and `2 ^ x ^ y` read from the right.
    fn signed(&mut self) -> Result<usize, String> {
        self.skip();
        let from = self.at;
        if self.eat("-") {
            let lead = self.deeper(Self::signed)?;
            self.push(Act::Negate, "-", from, from);
            return Ok(lead);
        }
        let lead = self.atom()?;
        let Some((word, at)) = self.sign(&["^"]) else {
            return Ok(lead);
        };
        let lead = lead.max(self.deeper(Self::signed)?);
        self.push(Act::Two, word, at, from);
        Ok(lead)
    }

    fn atom(&mut self) -> Result<usize, String> {
        self.skip();
        let from = self.at;
        if self.eat("(") {
            let lead = self.deeper(Self::formula)?;
            self.need(")", "a ( is closed by )")?;
            return Ok(lead);
        }
        match self.rest().chars().next() {
            Some(c) if c.is_ascii_digit() => {
                let value = self.number()?;
                let act = if self.rest().starts_with('%') {
                    self.at += 1;
                    Act::Percent(value)
                } else {
                    Act::Number(value)
                };
                self.push(act, "", from, from);
                Ok(0)
            }
            Some(c) if is_word(c) => self.named(),
            _ => self.unexpected("a number, a column, a name or a function stands here"),
        }
    }

    fn number(&mut self) -> Result<f64, String> {
        let digit = |c: char| c.is_ascii_digit();
        let (from, rest) = (self.at, self.rest());
        let mut len = run(rest, digit);
        if rest[len..].starts_with('.') {
            len += 1 + run(&rest[len + 1..], digit);
        }
        if rest[len..].starts_with(['e', 'E']) {
            let sign = usize::from(rest[len + 1..].starts_with(['+', '-']));
            len += 1 + sign + run(&rest[len + 1 + sign..], digit);
        }
        // `2x` and `1.2.3` are no number and more.
        len += run(&rest[len..], |c| is_word(c) || c == '.');
        let written = rest[..len].to_owned();
        self.at += len;
        match written.parse::<f64>() {
            Ok(value) if value.is_finite() && !written.ends_with('.') => Ok(value),
            _ => {
                let how = "write it as 1, 0.5 or 1e6";
                self.refuse(from, &format!("{written} is no number"), how)
            }
        }
    }

    /// A whole number written out, as `prev` and `round` take.
    fn whole(&mut self, least: usize, most: usize) -> Result<usize, String> {
        self.skip();
        let from = self.at;
        let written = self.rest()[..run(self.rest(), is_word)].to_owned();
        self.at += written.len();
        match written.parse::<usize>() {
            Ok(n) if (least..=most).contains(&n) => Ok(n),
            _ => {
                let how = format!("{least} to {most}, written out");
                self.refuse(from, "a whole number stands here", &how)
            }
        }
    }

    /// A word: a function, a name or column, or another read's column.
    fn named(&mut self) -> Result<usize, String> {
        let (from, rest) = (self.at, self.rest());
        // A plugin's product is `<id>.<name>` and its id may hold a `-`, which is
        // no minus where a column or a bracket follows the name.
        let id = run(rest, |c| is_word(c) || c == '-');
        let dashed = rest[id..].strip_prefix('.').is_some_and(|name| {
            let len = run(name, is_word);
            len > 0 && name[len..].starts_with(['.', '['])
        });
        let mut len = if dashed { id } else { run(rest, is_word) };
        while rest[len..].starts_with('.') {
            match run(&rest[len + 1..], is_word) {
                0 => {
                    let how = "a column follows it, as quotes.last";
                    return self.refuse(from + len, "unexpected `.`", how);
                }
                n => len += 1 + n,
            }
        }
        let path = rest[..len].to_owned();
        self.at += len;
        if self.rest().starts_with('[') {
            return self.bracketed(path, from);
        }
        if let Some((product, column)) = path.rsplit_once('.') {
            let read = Read {
                product: product.to_owned(),
                words: None,
            };
            let read = self.other(read, None, from)?;
            self.push(Act::Latest(read, column.to_owned()), "", from, from);
            return Ok(0);
        }
        if self.eat("(") {
            return self.deeper(|p| p.called(&path, from));
        }
        self.at = from + len;
        let lead = (self.sums.iter().find(|sum| sum.name == path)).map_or(0, |sum| sum.lead);
        self.push(Act::Named(path), "", from, from);
        Ok(lead)
    }

    /// `read`'s index among the others, itself added where it is new.
    fn other(&mut self, read: Read, calc: Option<Calc>, at: usize) -> Result<usize, String> {
        if let Some(held) = self.others.iter().position(|other| other.read == read) {
            return Ok(held);
        }
        self.spent += 1;
        if self.spent > MAX_READS {
            let what = format!("{} is a read too many", read.product);
            return self.refuse(at, &what, &format!("{MAX_READS} other reads at most"));
        }
        self.others.push(Other {
            read,
            at,
            sum: self.sums.len(),
            calc,
        });
        Ok(self.others.len() - 1)
    }

    /// `[words].column` of `product`, its `calc` parsed in its place.
    fn bracketed(&mut self, product: String, from: usize) -> Result<usize, String> {
        let open = self.at;
        if self.brackets == MAX_BRACKETS {
            let how = format!("{MAX_BRACKETS} deep at most");
            return self.refuse(open, "brackets too deep", &how);
        }
        let (mut deep, mut starts, mut close) = (0_usize, vec![open + 1], None);
        for (i, c) in self.rest().char_indices() {
            match c {
                '[' => deep += 1,
                ']' => deep -= 1,
                '&' if deep == 1 => starts.push(open + i + 1),
                _ => {}
            }
            if deep == 0 {
                close = Some(open + i);
                break;
            }
        }
        let Some(close) = close else {
            return self.refuse(open, "a [ is open", "it is closed by ]");
        };
        let spent = self.spent;
        let mut words = Vec::<(String, String)>::new();
        let mut calc = None;
        if open + 1 < close {
            let ends = (starts.iter().skip(1).map(|next| next - 1)).chain([close]);
            for (&start, end) in starts.iter().zip(ends) {
                let Some((word, value)) = self.text[start..end].split_once('=') else {
                    let what = format!("`{}` is no word of a read", &self.text[start..end]);
                    return self.refuse(start, &what, "it is word=value, joined by &");
                };
                if words.iter().any(|(held, _)| held == word) {
                    return self.refuse(start, &format!("{word} is there twice"), "write it once");
                }
                if word == "calc" {
                    let mut inner = Parser {
                        text: self.text,
                        at: end - value.len(),
                        end,
                        brackets: self.brackets + 1,
                        nested: self.nested,
                        spent: self.spent,
                        sums: Vec::new(),
                        others: Vec::new(),
                        steps: Vec::new(),
                    };
                    inner.sums()?;
                    self.spent = inner.spent;
                    calc = Some(Calc {
                        text: self.text.clone(),
                        sums: inner.sums,
                        others: inner.others,
                    });
                }
                words.push((word.to_owned(), value.to_owned()));
            }
        }
        self.at = close + 1;
        let column = (self.rest().strip_prefix('.'))
            .map(|column| column[..run(column, is_word)].to_owned())
            .filter(|column| !column.is_empty());
        let Some(column) = column else {
            return self.unexpected("a column follows the brackets, as ].close");
        };
        self.at += 1 + column.len();
        let read = Read {
            product,
            words: Some(words),
        };
        // The same read again spends nothing more.
        if self.others.iter().any(|other| other.read == read) {
            self.spent = spent;
        }
        let read = self.other(read, calc, from)?;
        self.push(Act::Latest(read, column), "", from, from);
        Ok(0)
    }

    /// `name`'s arguments and its `)`, its `(` read.
    fn called(&mut self, name: &str, from: usize) -> Result<usize, String> {
        let close = |p: &mut Self, form: &str| p.need(")", &format!("it is {form}"));
        let one = |p: &mut Self| {
            let lead = p.formula()?;
            close(p, &format!("{name}(x)")).map(|()| lead)
        };
        if let Some(word) = EACH.iter().find(|word| **word == name) {
            let lead = one(self)?;
            self.push(Act::Each, word, from, from);
            return Ok(lead);
        }
        if let Some((word, how)) = OVERS.iter().find(|(word, _)| *word == name) {
            return self.over(word, *how, from);
        }
        // `count(x)` is the rows', above.
        if let Some(unit) = Word::ALL.into_iter().find(|unit| unit.word() == name) {
            let lead = one(self)?;
            self.push(Act::States(Some(Unit::Of(unit))), unit.word(), from, from);
            return Ok(lead);
        }
        match name {
            "number" => {
                let lead = one(self)?;
                self.push(Act::States(None), "number", from, from);
                Ok(lead)
            }
            "round" => {
                let lead = self.formula()?;
                self.need(",", "it is round(x, digits)")?;
                let digits = self.whole(0, MAX_DIGITS)?;
                close(self, "round(x, digits)")?;
                let digits = i32::try_from(digits).unwrap_or_default();
                self.push(Act::Round(digits), "round", from, from);
                Ok(lead)
            }
            "min" | "max" => {
                let word = if name == "min" { "min" } else { "max" };
                let (mut lead, mut n) = (self.formula()?, 1);
                while self.eat(",") {
                    lead = lead.max(self.formula()?);
                    n += 1;
                }
                close(self, &format!("{name}(a, b, …)"))?;
                if n == 1 {
                    let how = "it is the least or the most of two or more";
                    return self.refuse(from, &format!("{name} of one figure"), how);
                }
                self.push(Act::Among(n), word, from, from);
                Ok(lead)
            }
            "if" => {
                let form = "it is if(test, a, b)";
                let asked = self.formula()?;
                self.need(",", form)?;
                let then = self.formula()?;
                self.need(",", form)?;
                let other = self.formula()?;
                self.need(")", form)?;
                self.push(Act::If, "if", from, from);
                Ok(asked.max(then.min(other)))
            }
            _ => {
                let words = (EACH.iter().copied())
                    .chain(["round", "min", "max", "if"])
                    .chain(OVERS.iter().map(|(word, _)| *word))
                    .chain(
                        Word::ALL
                            .map(Word::word)
                            .into_iter()
                            .filter(|w| *w != "count"),
                    )
                    .chain(["number"]);
                let how = format!("there are {}", words.collect::<Vec<_>>().join(", "));
                self.refuse(from, &format!("{name} is no function"), &how)
            }
        }
    }

    fn over(&mut self, word: &'static str, how: Over, from: usize) -> Result<usize, String> {
        let first = self.steps.len();
        let mut lead = self.formula()?;
        let mut how = how;
        if matches!(how, Over::Prev(_)) && self.eat(",") {
            how = Over::Prev(self.whole(1, MAX_BACK)?);
        }
        let form = if word == "prev" {
            "it is prev(x) or prev(x, n)".to_owned()
        } else {
            format!("it is {word}(x)")
        };
        self.need(")", &form)?;
        let read = match &self.steps[first..] {
            [
                Step {
                    act: Act::Latest(read, column),
                    ..
                },
            ] => Some((*read, column.clone())),
            // One figure among many rows: `avg(a[…].high - a[…].low)` would be the
            // latest range, not the average one.
            steps => {
                let latest = steps
                    .iter()
                    .find(|step| matches!(step.act, Act::Latest(..)));
                if let Some(step) = latest {
                    let said = self.text[step.text.0..step.text.1].trim();
                    let how = format!(
                        "{word} goes over that read's rows by its column alone, a sum in its brackets worked out there; for its latest row, name it in a sum of its own first"
                    );
                    return self.refuse(step.at, &format!("{said} is not alone in {word}"), &how);
                }
                None
            }
        };
        let skip = (read.as_ref()).map_or(lead, |(read, column)| self.others[*read].lead(column));
        lead = match (how, &read) {
            (Over::Prev(back), None) => lead + back,
            _ => 0,
        };
        if read.is_some() {
            self.steps.pop();
        }
        self.push(Act::Over { how, skip, read }, word, from, from);
        Ok(lead)
    }
}

/// A read a sum works on: its rows, or its schema alone.
struct Table<'a> {
    read: &'a Read,
    schema: SchemaRef,
    rows: Option<Rows<'a>>,
    /// How many items it was asked for.
    asked: usize,
    /// The read the sums are on, not one they name.
    own: bool,
    /// The columns its own `calc` adds, before there are any.
    sums: Vec<(String, Held)>,
    grouped: OnceCell<Result<Grouped, Why>>,
}

/// A table's rows by symbol.
struct Grouped {
    /// Each row's group; `None` for a row that names no symbol.
    of: Vec<Option<usize>>,
    groups: Vec<Group>,
    index: BTreeMap<String, usize>,
    /// The items asked that were refused, which is not to have no rows.
    refused: BTreeSet<String>,
}

struct Group {
    name: String,
    /// Oldest first where `timed`, else as served.
    rows: Vec<usize>,
    /// Whether time puts each row in its place.
    timed: bool,
}

/// What a row finds of another read.
#[derive(Clone, Copy)]
enum Found {
    Group(usize),
    /// A read that has no row of its symbol.
    Nothing,
    /// A symbol that read was refused, or none to look by.
    Unknown,
}

impl<'a> Table<'a> {
    fn new(read: &'a Read, schema: SchemaRef, asked: usize, own: bool) -> Self {
        Self {
            read,
            schema,
            rows: None,
            asked,
            own,
            sums: Vec::new(),
            grouped: OnceCell::new(),
        }
    }

    fn len(&self) -> usize {
        self.rows.map_or(0, |rows| rows.batch.num_rows())
    }

    fn grouped(&self) -> Result<&Grouped, Why> {
        (self.grouped.get_or_init(|| self.group()).as_ref()).map_err(Clone::clone)
    }

    fn group(&self) -> Result<Grouped, Why> {
        // A product named bare is read by symbol, so of one at least.
        let least = usize::from(!self.own && self.read.words.is_none());
        if !names_symbols(&self.schema) && !(least..=1).contains(&self.asked) {
            return Err(nameless());
        }
        let mut grouped = Grouped {
            of: Vec::new(),
            groups: Vec::new(),
            index: BTreeMap::new(),
            refused: BTreeSet::new(),
        };
        let Some(rows) = self.rows else {
            return Ok(grouped);
        };
        if !self.own && !self.read.by_symbol(&self.schema) {
            grouped.groups.push(Group {
                name: String::new(),
                rows: (0..self.len()).collect(),
                timed: true,
            });
        } else {
            for (row, name) in named(rows)?.into_iter().enumerate() {
                let group = name.map(|name| {
                    let next = grouped.groups.len();
                    let group = *grouped.index.entry(name.clone()).or_insert(next);
                    if group == next {
                        grouped.groups.push(Group {
                            name,
                            rows: Vec::new(),
                            timed: true,
                        });
                    }
                    grouped.groups[group].rows.push(row);
                    group
                });
                grouped.of.push(group);
            }
        }
        if self.read.product == "chains" {
            let past = superseded(rows.batch);
            for group in &mut grouped.groups {
                group.rows.retain(|row| !past.contains(row));
            }
        }
        let schema = rows.batch.schema();
        let missing = schema.metadata().get("missing");
        let missing = missing.and_then(|m| serde_json::from_str::<serde_json::Value>(m).ok());
        grouped.refused = (missing.as_ref().and_then(|m| m.as_array()).into_iter())
            .flatten()
            .filter_map(|entry| entry["symbol"].as_str().map(str::to_owned))
            .collect();
        let times = self.times(rows.batch)?;
        // The kernel's own ticks of one instant are served in turn; a plugin's rows
        // of one may be a ladder.
        let ties = !self.read.product.contains('.');
        for group in &mut grouped.groups {
            let at = |row: Option<&usize>| row.and_then(|row| times[*row]);
            if at(group.rows.first()) > at(group.rows.last()) {
                group.rows.reverse();
            }
            group.rows.sort_by_key(|row| times[*row]);
            group.timed = group.rows.len() < 2
                || group.rows.iter().all(|row| times[*row].is_some())
                    && (ties || group.rows.windows(2).all(|w| times[w[0]] < times[w[1]]));
        }
        Ok(grouped)
    }

    /// Each row's place in time off [`Read::clock`].
    fn times(&self, batch: &RecordBatch) -> Result<Vec<Option<i64>>, Why> {
        let mut times = vec![None; batch.num_rows()];
        for name in self.read.clock(&self.schema) {
            let Some(column) = batch.column_by_name(name) else {
                continue;
            };
            let column = arrow::compute::cast(column, &DataType::Int64)
                .map_err(|e| (format!("{name} is no time"), e.to_string()))?;
            for (time, held) in times.iter_mut().zip(column.as_primitive::<Int64Type>()) {
                *time = time.or(held);
            }
        }
        Ok(times)
    }

    /// What each row of this table finds of `other`.
    fn finds(&self, other: &Self) -> Result<Vec<Found>, Why> {
        let groups = other.grouped()?;
        if !other.read.by_symbol(&other.schema) {
            return Ok(vec![Found::Group(0); self.len()]);
        }
        if !names_symbols(&self.schema) && self.asked == 0 {
            let (product, own) = (&other.read.product, &self.read.product);
            return Err((
                format!("{product} is read by a row's symbol and {own} rows name none"),
                format!("read one symbol's, as {product}[symbols=equity:SPY]"),
            ));
        }
        let own = self.grouped()?;
        let found = own.of.iter().map(|group| {
            let Some(name) = group.map(|group| &own.groups[group].name) else {
                return Found::Unknown;
            };
            match groups.index.get(name) {
                Some(group) => Found::Group(*group),
                None if groups.refused.contains(name) => Found::Unknown,
                None => Found::Nothing,
            }
        });
        Ok(found.collect())
    }

    /// Column `name`'s cells, whether they are tests and their [`Hundred`]; else
    /// what refuses it and how to put it right.
    fn column(&self, name: &str) -> Result<(Vec<Cell>, bool, Hundred), Why> {
        let product = &self.read.product;
        if let Some((_, sum)) = self.sums.iter().find(|(sum, _)| sum == name) {
            // As it is read back: off its field, which states one unit or none.
            let counts = match sum.absent().counts {
                ByRow => {
                    let what = format!("{product}.{name} counts what its row says");
                    let how = "state one unit in its brackets, as usd(value)";
                    return Err((what, how.into()));
                }
                Plain => Unstated,
                counts => counts,
            };
            let hundred = match sum.hundred {
                Hundred::Times(None) => Hundred::Times(Some(sum.text)),
                hundred => hundred,
            };
            let value = None;
            return Ok((vec![Cell { value, counts }], false, hundred));
        }
        let Some((at, field)) = self.schema.column_with_name(name) else {
            let names = (self.schema.fields().iter().map(|f| f.name().as_str()))
                .chain(self.sums.iter().map(|(sum, _)| sum.as_str()))
                .collect::<Vec<_>>();
            let has = if names.is_empty() {
                "it has none".to_owned()
            } else {
                format!("it has {}", names.join(", "))
            };
            return Err((format!("{name} is no column of {product}"), has));
        };
        let kind = match field.data_type() {
            DataType::Boolean => "",
            kind if kind.is_numeric() => "",
            DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View => "a text",
            kind if kind.is_temporal() => "a date",
            kind if kind.is_nested() => "a list",
            _ => "no number",
        };
        if !kind.is_empty() {
            let how = "a sum works on numbers".to_owned();
            return Err((format!("{product}.{name} is {kind}"), how));
        }
        let test = field.data_type() == &DataType::Boolean;
        let stated = field.metadata().get("unit");
        let by_row = stated.is_none()
            && name == "value"
            && (self.schema.column_with_name("unit"))
                .is_some_and(|(_, unit)| unit.data_type() == &DataType::Utf8);
        let counts = match stated {
            _ if test => Plain,
            Some(word) => Unit::of_word(word).map_or(Unstated, Stated),
            None if by_row => ByRow,
            None => Unstated,
        };
        let value = None;
        let absent = Cell { value, counts };
        let Some(rows) = self.rows else {
            return Ok((vec![absent], test, Hundred::Not));
        };
        let units = (by_row.then(|| rows.batch.column_by_name("unit")).flatten())
            .and_then(|units| units.as_string_opt::<i32>());
        let cells = (values(rows.batch.column(at)).into_iter().enumerate())
            .map(|(row, value)| Cell {
                value,
                counts: units.map_or(counts, |units| {
                    (units.is_valid(row).then(|| Unit::of_word(units.value(row))))
                        .flatten()
                        .map_or(Unstated, Stated)
                }),
            })
            .chain([absent])
            .collect();
        Ok((cells, test, Hundred::Not))
    }
}

/// The rows of a dated chain, every snapshot held of it, that a later snapshot
/// of the same contract follows: a contract counts once, as it last stood.
fn superseded(chain: &RecordBatch) -> BTreeSet<usize> {
    let contracts = (chain.column_by_name("contract")).and_then(|c| c.as_string_opt::<i32>());
    let taken = (chain.column_by_name("snapshot_dt"))
        .and_then(|at| arrow::compute::cast(at, &DataType::Int64).ok());
    let (Some(contracts), Some(taken)) = (contracts, taken) else {
        return BTreeSet::new();
    };
    let taken = taken.as_primitive::<Int64Type>();
    let mut newest = BTreeMap::<&str, usize>::new();
    (0..chain.num_rows())
        .filter_map(|row| {
            let was = newest.insert(contracts.value(row), row)?;
            if taken.value(was) <= taken.value(row) {
                return Some(was);
            }
            newest.insert(contracts.value(row), was);
            Some(row)
        })
        .collect()
}

/// `column`'s numbers, or its tests as 1 and 0.
fn values(column: &ArrayRef) -> Vec<Option<f64>> {
    if let Some(tests) = column.as_boolean_opt() {
        return tests.iter().map(|v| v.map(test)).collect();
    }
    if let Some(decimals) = column.as_primitive_opt::<Decimal128Type>() {
        // A mantissa over its power of ten is the double nearest a decimal of 15 digits.
        return (0..decimals.len())
            .map(|row| {
                let held = dec_at(decimals, row)?;
                let scale = i32::try_from(held.scale()).ok()?;
                #[expect(clippy::cast_precision_loss, reason = "a sum is a double")]
                figure(held.mantissa() as f64 / 10f64.powi(scale))
            })
            .collect();
    }
    arrow::compute::cast(column, &DataType::Float64).map_or_else(
        |_| vec![None; column.len()],
        |floats| {
            let floats = floats.as_primitive::<Float64Type>().iter();
            floats.map(|v| v.and_then(figure)).collect()
        },
    )
}

/// What a step leaves: its figures, and the text they are of.
#[derive(Clone)]
struct Held {
    /// One a row, then [`Self::absent`].
    cells: Vec<Cell>,
    test: bool,
    text: (usize, usize),
    /// A column as `product.column`.
    name: Option<String>,
    /// The number the text writes there, a sign before it or a name for it.
    literal: Option<f64>,
    hundred: Hundred,
}

/// What of a percent's 100 is in a figure already; of two put together, the
/// greater.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Hundred {
    Not,
    /// A written `* 100`, and the text it is of where a bracket's sum holds it.
    Times(Option<(usize, usize)>),
    /// A percent, as its hundredth.
    Taken,
}

impl Held {
    /// Its figure where there is no row: null, and what the schema says it counts.
    fn absent(&self) -> Cell {
        *self.cells.last().expect("the figure of no row")
    }

    /// Whether it is a `100` of the text's own.
    fn is_hundred(&self) -> bool {
        self.literal == Some(100.0) && self.absent().counts == Plain
    }

    fn with(self, hundred: Hundred) -> Self {
        Self { hundred, ..self }
    }
}

impl Calc {
    /// `text` as its sums.
    ///
    /// # Errors
    /// What is not the language's, or is past a cap, and where.
    pub fn parse(text: &str) -> Result<Self, String> {
        let long = text.chars().count();
        if long > MAX_CHARS {
            return Err(format!("calc: {long} characters, {MAX_CHARS} at most"));
        }
        let text = Arc::<str>::from(text);
        let mut parser = Parser {
            text: &text,
            at: 0,
            end: text.len(),
            brackets: 0,
            nested: 0,
            spent: 0,
            sums: Vec::new(),
            others: Vec::new(),
            steps: Vec::new(),
        };
        parser.sums().map_err(|why| format!("calc: {why}"))?;
        let Parser { sums, others, .. } = parser;
        Ok(Self { text, sums, others })
    }

    /// The other reads it needs, each once: [`Self::apply`] takes their answers
    /// in this order.
    pub fn reads(&self) -> impl ExactSizeIterator<Item = &Read> {
        self.others.iter().map(|other| &other.read)
    }

    /// The sum that first names each of [`Self::reads`].
    pub fn namers(&self) -> impl Iterator<Item = &str> {
        (self.others.iter()).map(|other| self.sums[other.sum].name.as_str())
    }

    /// Each sum's name, a column of the answer.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.sums.iter().map(|sum| sum.name.as_str())
    }

    /// Refuses a sum named as a column its read serves. Asked where a view is
    /// written: at a read the sum stands for the column, which its product may
    /// have gained since.
    ///
    /// # Errors
    /// The first such name, and where.
    pub fn taken(
        &self,
        own: &Read,
        schema: &dyn Fn(&Read) -> Option<SchemaRef>,
    ) -> Result<(), String> {
        let served = schema(own);
        let is_served = |sum: &&Sum| {
            (served.as_ref()).is_some_and(|served| served.column_with_name(&sum.name).is_some())
        };
        if let Some(Sum { name, at, .. }) = self.sums.iter().find(is_served) {
            let what = format!("{name} is a column of {}", own.product);
            let why = self.refuse(*at, &what, "name the sum another word");
            return Err(format!("calc: {name}: {why}"));
        }
        (self.others.iter())
            .filter_map(|other| Some((other, other.calc.as_ref()?)))
            .try_for_each(|(other, calc)| calc.taken(&other.read, schema))
    }

    /// The sums judged on `own`'s schema, nothing read: `schema` is a read's
    /// before its own `calc`, `None` for no product. Answers `own`'s schema
    /// with a column a sum, in place of its own of that name, whose unit is
    /// absent where its row will say.
    ///
    /// # Errors
    /// The first name, column or unit refused, and where.
    pub fn check(
        &self,
        own: &Read,
        schema: &dyn Fn(&Read) -> Option<SchemaRef>,
    ) -> Result<SchemaRef, String> {
        let base =
            schema(own).ok_or_else(|| format!("calc: {} is no data product", own.product))?;
        let sums =
            (self.judged(own, base.clone(), schema)).map_err(|why| format!("calc: {why}"))?;
        Ok(self.widened(&base, sums.iter().map(|(_, held)| held.absent().counts)))
    }

    /// Each sum's name and its figure of no row on `own`, whose schema is `base`.
    fn judged(
        &self,
        own: &Read,
        base: SchemaRef,
        schema: &dyn Fn(&Read) -> Option<SchemaRef>,
    ) -> Result<Vec<(String, Held)>, String> {
        let asked = own.asked()?;
        let mut others = Vec::with_capacity(self.others.len());
        for other in &self.others {
            let judged = || {
                let product = &other.read.product;
                let base = schema(&other.read).ok_or_else(|| {
                    let how = if product.contains('-') {
                        "a minus has a space on each side"
                    } else {
                        "a dotted word is a product's column, as quotes.last"
                    };
                    self.refuse(other.at, &format!("{product} is no data product"), how)
                })?;
                let asked = match &other.read.words {
                    None => asked,
                    Some(_) => (other.read.asked()).map_err(|why| {
                        self.refuse(other.at, &format!("{product} is refused"), &why)
                    })?,
                };
                let mut table = Table::new(&other.read, base.clone(), asked, false);
                if let Some(calc) = &other.calc {
                    table.sums = calc.judged(&other.read, base, schema)?;
                }
                Ok(table)
            };
            let name = &self.sums[other.sum].name;
            others.push(judged().map_err(|why: String| format!("{name}: {why}"))?);
        }
        let held = self.work(&Table::new(own, base, asked, true), &others)?;
        Ok((self.sums.iter().map(|sum| sum.name.clone()).zip(held)).collect())
    }

    /// `rows`, `own`'s answer, with a nullable Float64 column a sum, in place of
    /// its own of that name: its
    /// field's metadata the sum's `unit`, where it has one, and `calc`, its
    /// formula as asked. `others` are the answers to [`Self::reads`], in order,
    /// a bracketed read's own `calc` worked out on its.
    ///
    /// Its schemas are to have passed [`Self::check`]: a bracketed sum's field
    /// cannot say that its rows count different things.
    ///
    /// # Errors
    /// As [`Self::check`], and what only the rows show: a unit a row carries,
    /// a page the hub cut under a sum of its rows, rows no time puts in order,
    /// a symbol two classes share.
    pub fn apply(
        &self,
        own: &Read,
        rows: Rows<'_>,
        others: &[Rows<'_>],
    ) -> Result<RecordBatch, String> {
        self.applied(own, rows, others)
            .map_err(|why| format!("calc: {why}"))
    }

    fn applied<'a>(
        &'a self,
        own: &'a Read,
        rows: Rows<'a>,
        others: &[Rows<'a>],
    ) -> Result<RecordBatch, String> {
        if others.len() != self.others.len() {
            return Err(format!(
                "{} other reads answered of {}",
                others.len(),
                self.others.len()
            ));
        }
        let table = |of, rows: Rows<'a>, own| Table {
            rows: Some(rows),
            ..Table::new(of, rows.batch.schema(), rows.asked.len(), own)
        };
        let theirs = (self.others.iter().zip(others))
            .map(|(other, rows)| table(&other.read, *rows, false))
            .collect::<Vec<_>>();
        let held = self.work(&table(own, rows, true), &theirs)?;
        let n = rows.batch.num_rows();
        let counts = held.iter().map(|held| match held.absent().counts {
            ByRow => agreed(held.cells[..n].iter().map(|cell| cell.counts)).unwrap_or(ByRow),
            counts => counts,
        });
        let schema = self.widened(&rows.batch.schema(), counts);
        let kept = self.kept(&rows.batch.schema()).into_iter();
        let columns = (kept.map(|at| rows.batch.column(at).clone()))
            .chain(held.iter().map(|held| {
                let values = held.cells[..n].iter().map(|cell| cell.value);
                Arc::new(values.collect::<Float64Array>()) as ArrayRef
            }))
            .collect();
        let options = RecordBatchOptions::new().with_row_count(Some(n));
        RecordBatch::try_new_with_options(schema, columns, &options).map_err(|e| e.to_string())
    }

    /// The columns of `base` no sum stands for.
    fn kept(&self, base: &Schema) -> Vec<usize> {
        (base.fields().iter().enumerate())
            .filter(|(_, field)| self.sums.iter().all(|sum| sum.name != *field.name()))
            .map(|(at, _)| at)
            .collect()
    }

    /// `base` with each sum's field.
    fn widened(&self, base: &Schema, counts: impl Iterator<Item = Counts>) -> SchemaRef {
        let kept = self.kept(base).into_iter();
        let mut fields = kept.map(|at| base.fields()[at].clone()).collect::<Vec<_>>();
        fields.extend(self.sums.iter().zip(counts).map(|(sum, counts)| {
            let mut said = std::collections::HashMap::new();
            if let Stated(unit) = counts {
                said.insert("unit".to_owned(), unit.word().to_owned());
            }
            said.insert("calc".to_owned(), sum.formula.clone());
            Arc::new(Field::new(&sum.name, DataType::Float64, true).with_metadata(said))
        }));
        Arc::new(Schema::new_with_metadata(fields, base.metadata().clone()))
    }

    fn refuse(&self, at: usize, what: &str, how: &str) -> String {
        refusal(&self.text, at, what, how)
    }

    /// Every sum over `own`'s rows, in order.
    fn work(&self, own: &Table<'_>, others: &[Table<'_>]) -> Result<Vec<Held>, String> {
        let steps = (self.sums.iter()).map(|sum| sum.steps.len()).sum::<usize>();
        let rows = own.len() + others.iter().map(Table::len).sum::<usize>();
        if steps.saturating_mul(rows) > MAX_FIGURES {
            let what = format!("{steps} steps over {rows} rows is too much for one ask");
            return Err(self.refuse(self.sums[0].at, &what, "ask for fewer symbols or rows"));
        }
        let mut done = Vec::<Held>::with_capacity(self.sums.len());
        for sum in &self.sums {
            let held = (self.worked(sum, own, others, &done))
                .map_err(|why| format!("{}: {why}", sum.name))?;
            done.push(held);
        }
        Ok(done)
    }

    fn worked(
        &self,
        sum: &Sum,
        own: &Table<'_>,
        others: &[Table<'_>],
        done: &[Held],
    ) -> Result<Held, String> {
        let mut stack = Vec::<Held>::new();
        for step in &sum.steps {
            let held = self.step(step, own, others, done, &mut stack)?;
            stack.push(held);
        }
        let held = stack.pop().expect("a formula leaves its figure");
        if held.test {
            let said = self.written(&held);
            let how = format!("a sum is a number, as if({said}, 1, 0)");
            return Err(self.refuse(held.text.0, &format!("{said} is a test"), &how));
        }
        Ok(held)
    }

    fn step(
        &self,
        step: &Step,
        own: &Table<'_>,
        others: &[Table<'_>],
        done: &[Held],
        stack: &mut Vec<Held>,
    ) -> Result<Held, String> {
        let n = own.len();
        let mut pop = || stack.pop().expect("a step's operands stand before it");
        let held = |cells: Vec<Cell>, test: bool| Held {
            cells,
            test,
            text: step.text,
            name: None,
            literal: None,
            hundred: Hundred::Not,
        };
        let one = |number: f64, counts| {
            let value = Some(number);
            let mut cells = vec![Cell { value, counts }; n + 1];
            cells[n].value = None;
            Ok(Held {
                literal: value,
                ..held(cells, false)
            })
        };
        let each = |of: &dyn Fn(usize) -> Result<Cell, String>| {
            (0..=n).map(of).collect::<Result<Vec<_>, _>>()
        };
        match &step.act {
            Act::Number(value) => one(*value, Plain),
            Act::Percent(value) => one(*value, PERCENT),
            Act::Named(name) => {
                if let Some(at) = self.sums.iter().position(|sum| sum.name == *name)
                    && let Some(sum) = done.get(at)
                {
                    return Ok(Held {
                        text: step.text,
                        name: None,
                        ..sum.clone()
                    });
                }
                self.column(step, own, name)
            }
            Act::Latest(read, column) => {
                let other = &others[*read];
                let of = self.column(step, other, column)?;
                let absent = of.absent();
                let cells = self.found(step, own, other, absent, |group| {
                    if !group.timed {
                        return Err(self.untimed(step, other, group));
                    }
                    Ok(group.rows.last().map_or(absent, |row| of.cells[*row]))
                })?;
                Ok(Held { cells, ..of })
            }
            Act::Negate => {
                let of = self.number(step, pop())?;
                let cells = each(&|row| {
                    let Cell { value, counts } = of.cells[row];
                    let value = value.and_then(|v| figure(-v));
                    Ok(Cell { value, counts })
                })?;
                Ok(Held {
                    literal: of.literal.map(|v| -v),
                    ..held(cells, false).with(of.hundred)
                })
            }
            Act::Not => {
                let of = self.test(step, pop())?;
                let cells = each(&|row| {
                    let Cell { value, counts } = of.cells[row];
                    let value = value.map(|v| 1.0 - v);
                    Ok(Cell { value, counts })
                })?;
                Ok(held(cells, true))
            }
            Act::And | Act::Or => {
                let (b, a) = (self.test(step, pop())?, self.test(step, pop())?);
                let pick = if step.act == Act::And {
                    f64::min
                } else {
                    f64::max
                };
                let cells = each(&|row| {
                    let both = a.cells[row].value.zip(b.cells[row].value);
                    let value = both.map(|(a, b)| pick(a, b));
                    let counts = Plain;
                    Ok(Cell { value, counts })
                })?;
                Ok(held(cells, true))
            }
            Act::Two => {
                let (b, a) = (self.number(step, pop())?, self.number(step, pop())?);
                let cells = each(&|row| self.two(step, &a, &b, row))?;
                Ok(held(cells, COMPARED.contains(&step.word)).with(hundred(step, &a, &b)))
            }
            Act::Each => {
                let of = self.number(step, pop())?;
                let cells = each(&|row| {
                    let Cell { value, counts } = of.cells[row];
                    let work = match step.word {
                        "abs" => f64::abs,
                        "floor" => |v| tidy(v, v).floor(),
                        "ceil" => |v| tidy(v, v).ceil(),
                        word => {
                            self.bare(step, &of, counts)?;
                            match word {
                                "sqrt" => f64::sqrt,
                                "ln" => f64::ln,
                                _ => f64::exp,
                            }
                        }
                    };
                    let value = value.and_then(|v| figure(work(v)));
                    Ok(Cell { value, counts })
                })?;
                Ok(match step.word {
                    "abs" | "floor" | "ceil" => held(cells, false).with(of.hundred),
                    _ => held(cells, false),
                })
            }
            Act::Round(digits) => {
                let of = self.number(step, pop())?;
                let by = 10f64.powi(*digits);
                let cells = each(&|row| {
                    let Cell { value, counts } = of.cells[row];
                    let round = |v: f64| {
                        let wide = v * by;
                        // Past a double's whole numbers there is no digit to round.
                        if wide.is_finite() {
                            tidy(wide, wide).round() / by
                        } else {
                            v
                        }
                    };
                    let value = value.and_then(|v| figure(round(v)));
                    Ok(Cell { value, counts })
                })?;
                Ok(held(cells, false).with(of.hundred))
            }
            Act::Among(many) => {
                let mut sides = Vec::with_capacity(*many);
                for _ in 0..*many {
                    sides.push(self.number(step, pop())?);
                }
                sides.reverse();
                let sides = sides.iter().collect::<Vec<_>>();
                let pick = if step.word == "min" {
                    f64::min
                } else {
                    f64::max
                };
                let cells = each(&|row| {
                    let counts = self.joined(step, &sides, row)?;
                    let all = sides.iter().map(|side| side.cells[row].among(counts));
                    let all = all.collect::<Option<Vec<_>>>();
                    let value = all.and_then(|all| all.into_iter().reduce(pick));
                    Ok(Cell { value, counts })
                })?;
                let hundred = sides.iter().map(|side| side.hundred).max();
                Ok(held(cells, false).with(hundred.unwrap_or(Hundred::Not)))
            }
            Act::If => {
                let (b, a) = (self.number(step, pop())?, self.number(step, pop())?);
                let asked = self.test(step, pop())?;
                let cells = each(&|row| {
                    let joined = self.joined(step, &[&a, &b], row)?;
                    let Some(holds) = asked.cells[row].value else {
                        let (value, counts) = (None, joined);
                        return Ok(Cell { value, counts });
                    };
                    // The side not taken is no part of the figure, so its null is not either,
                    // nor a unit only its row could say.
                    let side = if holds == 1.0 { &a } else { &b }.cells[row];
                    let counts = if joined == ByRow { side.counts } else { joined };
                    let value = side.among(counts);
                    Ok(Cell { value, counts })
                })?;
                Ok(held(cells, false).with(a.hundred.max(b.hundred)))
            }
            Act::States(unit) => {
                let of = self.number(step, pop())?;
                let stated = unit.map_or(Plain, Stated);
                // A ratio times 100 is the percent it is said to be.
                let restated = stated == PERCENT && of.hundred == Hundred::Times(None);
                let cells = each(&|row| {
                    let Cell { value, counts } = of.cells[row];
                    if let (Stated(has), Some(_)) = (counts, unit)
                        && counts != stated
                        && !(restated && counts == RATIO)
                    {
                        let what = format!("{} counts {}", self.said(&of), has.word());
                        let how = format!("number({}) drops its unit", self.written(&of));
                        return Err(self.refuse(of.text.0, &what, &how));
                    }
                    let counts = stated;
                    Ok(Cell { value, counts })
                })?;
                Ok(held(cells, false).with(match of.hundred {
                    _ if unit.is_none() => Hundred::Not,
                    Hundred::Times(_) if of.absent().counts != stated => Hundred::Not,
                    hundred => hundred,
                }))
            }
            Act::Over { how, skip, read } => {
                let table = read.as_ref().map_or(own, |(read, _)| &others[*read]);
                if how.follows_time() && table.read.clock(&table.schema).is_empty() {
                    let what = format!("{} needs rows in time order", step.word);
                    let how = format!("{} has none", table.read.product);
                    return Err(self.refuse(step.at, &what, &how));
                }
                let of = match read {
                    None => self.number(step, pop())?,
                    Some((_, column)) => {
                        let of = self.column(step, table, column)?;
                        self.number(step, of)?
                    }
                };
                let over = |group: &Group| self.over(step, *how, *skip, table, &of, group);
                let (absent, hundred) = match how {
                    Over::Count => {
                        let (value, counts) = (None, COUNT);
                        (Cell { value, counts }, Hundred::Not)
                    }
                    _ => (of.absent(), of.hundred),
                };
                if read.is_some() {
                    let cells = self.found(step, own, table, absent, over)?;
                    return Ok(held(cells, false).with(hundred));
                }
                self.uncut(step, own)?;
                let groups =
                    (own.grouped()).map_err(|(what, how)| self.refuse(step.at, &what, &how))?;
                let mut cells = vec![absent; n + 1];
                for group in &groups.groups {
                    if let Over::Prev(back) = how {
                        if !group.timed {
                            return Err(self.untimed(step, own, group));
                        }
                        for (i, row) in group.rows.iter().enumerate() {
                            let before = i.checked_sub(*back).map(|i| of.cells[group.rows[i]]);
                            cells[*row] = before.unwrap_or(absent);
                        }
                        continue;
                    }
                    let cell = over(group)?;
                    group.rows.iter().for_each(|row| cells[*row] = cell);
                }
                Ok(held(cells, false).with(hundred))
            }
        }
    }

    /// `table`'s column `name` at `step`.
    fn column(&self, step: &Step, table: &Table<'_>, name: &str) -> Result<Held, String> {
        let (cells, test, hundred) =
            (table.column(name)).map_err(|(what, how)| self.refuse(step.at, &what, &how))?;
        Ok(Held {
            cells,
            test,
            text: step.text,
            name: Some(format!("{}.{name}", table.read.product)),
            literal: None,
            hundred,
        })
    }

    /// A figure a row of `own` off what it finds of `other`, each group's
    /// worked out once, and `absent` where nothing is known.
    fn found(
        &self,
        step: &Step,
        own: &Table<'_>,
        other: &Table<'_>,
        absent: Cell,
        of: impl Fn(&Group) -> Result<Cell, String>,
    ) -> Result<Vec<Cell>, String> {
        let refuse = |(what, how): Why| self.refuse(step.at, &what, &how);
        self.uncut(step, other)?;
        let found = own.finds(other).map_err(refuse)?;
        let groups = &other.grouped().map_err(refuse)?.groups;
        let none = Group {
            name: String::new(),
            rows: Vec::new(),
            timed: true,
        };
        let mut worked = vec![None; groups.len()];
        (found.into_iter())
            .map(|found| match found {
                Found::Unknown => Ok(absent),
                Found::Nothing => of(&none),
                Found::Group(group) => {
                    if let Some(cell) = worked[group] {
                        return Ok(cell);
                    }
                    let cell = of(&groups[group])?;
                    worked[group] = Some(cell);
                    Ok(cell)
                }
            })
            .chain([Ok(absent)])
            .collect()
    }

    /// Refused where the hub cut `table`'s page: the rows past it are not in it.
    fn uncut(&self, step: &Step, table: &Table<'_>) -> Result<(), String> {
        if !table.schema.metadata().contains_key("cursor") {
            return Ok(());
        }
        let what = format!("{} was cut to a page", table.read.product);
        let how = "a figure of its rows needs them all: narrow from and to";
        Err(self.refuse(step.at, &what, how))
    }

    fn untimed(&self, step: &Step, table: &Table<'_>, group: &Group) -> String {
        let of = if group.name.is_empty() {
            String::new()
        } else {
            format!(" of {}", group.name)
        };
        let what = format!("{} has {} rows{of}", table.read.product, group.rows.len());
        self.refuse(step.at, &what, "no time tells which comes last")
    }

    /// `how` over `group`'s rows of `of`; `prev`, off the latest.
    fn over(
        &self,
        step: &Step,
        how: Over,
        skip: usize,
        table: &Table<'_>,
        of: &Held,
        group: &Group,
    ) -> Result<Cell, String> {
        if !group.timed && (how.follows_time() || skip > 0) {
            return Err(self.untimed(step, table, group));
        }
        let cell = |row: &usize| of.cells[*row];
        if how == Over::Count {
            let held = group.rows.iter().filter(|row| cell(row).value.is_some());
            #[expect(clippy::cast_precision_loss, reason = "a page's rows")]
            let value = Some(held.count() as f64);
            let counts = COUNT;
            return Ok(Cell { value, counts });
        }
        let rows = group.rows.get(skip..).unwrap_or_default();
        let picked = match how {
            Over::First => Some(rows.first()),
            Over::Last => Some(rows.last()),
            Over::Prev(back) => {
                let at = group.rows.len().checked_sub(back + 1);
                Some(at.map(|at| &group.rows[at]))
            }
            _ => None,
        };
        if let Some(picked) = picked {
            return Ok(picked.map_or(of.absent(), cell));
        }
        if group.rows.is_empty() {
            return Ok(of.absent());
        }
        let counts = agreed(group.rows.iter().map(|row| cell(row).counts)).map_err(|(a, b)| {
            let word = |counts: Counts| match counts {
                Stated(unit) => unit.word().to_owned(),
                _ => "no stated unit".into(),
            };
            let (a, b) = (word(a), word(b));
            let what = format!("{} counts {a} and {b} in one symbol's rows", self.said(of));
            self.refuse(step.at, &what, &format!("{} takes one unit", step.word))
        })?;
        let values = rows.iter().map(|row| cell(row).value);
        let value = (values.collect::<Option<Vec<_>>>()).and_then(|values| folded(how, &values));
        Ok(Cell { value, counts })
    }

    fn two(&self, step: &Step, a: &Held, b: &Held, row: usize) -> Result<Cell, String> {
        let (x, y) = (a.cells[row], b.cells[row]);
        let (counts, sides) = match step.word {
            "*" | "/" => {
                if step.word == "/"
                    && b.is_hundred()
                    && (x.counts == PERCENT || a.hundred == Hundred::Taken)
                {
                    let said = self.written(a);
                    let what = format!("the percent in {said} already counts as its hundredth");
                    let how = format!("drop / {}", self.written(b));
                    return Err(self.refuse(step.at, &what, &how));
                }
                let (counts, left, right) = scales(step, a, b, row);
                (
                    counts,
                    hundredth(x.value, left).zip(hundredth(y.value, right)),
                )
            }
            "^" => {
                self.bare(step, a, x.counts)?;
                self.bare(step, b, y.counts)?;
                (x.counts, x.value.zip(y.value))
            }
            _ => {
                let counts = self.joined(step, &[a, b], row)?;
                (counts, x.among(counts).zip(y.among(counts)))
            }
        };
        let value = sides.and_then(|(x, y)| {
            let scale = x.abs().max(y.abs());
            let off = tidy(x - y, scale);
            figure(match step.word {
                "+" => tidy(x + y, scale),
                "-" => off,
                "*" => x * y,
                "/" => x / y,
                "^" => x.powf(y),
                "<" => test(off < 0.0),
                "<=" => test(off <= 0.0),
                ">" => test(off > 0.0),
                ">=" => test(off >= 0.0),
                "==" => test(off == 0.0),
                _ => test(off != 0.0),
            })
        });
        Ok(Cell { value, counts })
    }

    /// What `sides` count together at `row` under `+`, a comparison, `min`,
    /// `max` or `if`.
    fn joined(&self, step: &Step, sides: &[&Held], row: usize) -> Result<Counts, String> {
        let hundredfold = sides.iter().find_map(|side| match side.hundred {
            Hundred::Times(text) if side.cells[row].counts == RATIO => {
                Some((side, text.unwrap_or(side.text)))
            }
            _ => None,
        });
        if let Some((ratio, (from, to))) = hundredfold
            && let Some(percent) = sides.iter().find(|side| side.cells[row].counts == PERCENT)
        {
            let (ratio, percent) = (self.said(ratio), self.said(percent));
            let what = format!("{ratio} is a ratio times 100 and {percent} counts percent");
            let text = self.text[from..to].trim();
            let how = format!("write percent({text}) or drop * 100");
            return Err(self.refuse(from, &what, &how));
        }
        let mut counts = Plain;
        let mut by = sides[0];
        for side in sides {
            let next = side.cells[row].counts;
            counts = match (counts, next) {
                (ByRow, _) | (_, ByRow) => ByRow,
                (PERCENT, Plain) => return Err(self.unmarked(by, side)),
                (Plain, PERCENT) if !std::ptr::eq(by, *side) => {
                    return Err(self.unmarked(side, by));
                }
                (held, Plain) => held,
                (Plain, next) => next,
                (held, next) if held == next => held,
                (PERCENT, RATIO) | (RATIO, PERCENT) => RATIO,
                (Unstated, Stated(unit)) => return Err(self.unstated(by, unit)),
                (Stated(unit), Unstated) => return Err(self.unstated(side, unit)),
                (Stated(held), Stated(next)) => {
                    let (held, next) = (held.word(), next.word());
                    let what = format!(
                        "{} counts {held} and {} counts {next}",
                        self.said(by),
                        self.said(side)
                    );
                    let how = (self.scaled(step, sides, row))
                        .unwrap_or_else(|| format!("{} takes one unit", step.word));
                    return Err(self.refuse(step.at, &what, &how));
                }
                (Unstated, Unstated) => Unstated,
            };
            if counts == next {
                by = side;
            }
        }
        Ok(counts)
    }

    /// How to move a figure by a percent, where `step` adds or takes one off.
    fn scaled(&self, step: &Step, sides: &[&Held], row: usize) -> Option<String> {
        let percent = |side: &Held| side.cells[row].counts == PERCENT;
        let (figure, by) = match (step.word, sides) {
            ("+" | "-", [figure, by]) if percent(by) => (figure, by),
            ("+", [by, figure]) if percent(by) => (figure, by),
            _ => return None,
        };
        let whole = |of: &Held| {
            let text = self.written(of);
            if text.contains(|sign: char| " +-*/^".contains(sign)) {
                format!("({text})")
            } else {
                text.to_owned()
            }
        };
        let (figure, by) = (whole(figure), whole(by));
        Some(format!("write {figure} * (ratio(1) {} {by})", step.word))
    }

    /// `plain` beside `percent`.
    fn unmarked(&self, percent: &Held, plain: &Held) -> String {
        let (percent, plain, at) = (self.said(percent), self.written(plain), plain.text.0);
        let what = format!("{percent} counts percent and {plain} is a plain number");
        let marked = if plain.parse::<f64>().is_ok() {
            format!("{plain}%")
        } else {
            format!("percent({plain})")
        };
        self.refuse(at, &what, &format!("write {marked} or ratio({plain})"))
    }

    fn unstated(&self, of: &Held, unit: Unit) -> String {
        let what = format!("{} states no unit", self.said(of));
        let how = format!(
            "say what it counts, as {}({})",
            unit.word(),
            self.written(of)
        );
        self.refuse(of.text.0, &what, &how)
    }

    /// `ln exp sqrt ^` take a plain number or a ratio.
    fn bare(&self, step: &Step, of: &Held, counts: Counts) -> Result<(), String> {
        match counts {
            Plain | RATIO | ByRow => Ok(()),
            Unstated => Err(self.unstated(of, Unit::Of(Word::Ratio))),
            Stated(unit) => {
                let what = format!("{} counts {}", self.said(of), unit.word());
                let how = format!(
                    "{} takes a plain number or a ratio, as number({})",
                    step.word,
                    self.written(of)
                );
                Err(self.refuse(of.text.0, &what, &how))
            }
        }
    }

    fn number(&self, step: &Step, of: Held) -> Result<Held, String> {
        if !of.test {
            return Ok(of);
        }
        let said = self.written(&of);
        let how = format!("{} takes a number, as if({said}, 1, 0)", step.word);
        Err(self.refuse(of.text.0, &format!("{said} is a test"), &how))
    }

    fn test(&self, step: &Step, of: Held) -> Result<Held, String> {
        if of.test {
            return Ok(of);
        }
        let said = self.written(&of);
        let percent = of.cells.iter().any(|cell| cell.counts == PERCENT);
        let zero = if percent { "0%" } else { "0" };
        let how = format!("{} takes a test, as {said} > {zero}", step.word);
        Err(self.refuse(of.text.0, &format!("{said} is a number"), &how))
    }

    /// `of` as a sentence names it: a column by its product too.
    fn said(&self, of: &Held) -> String {
        (of.name.clone()).unwrap_or_else(|| self.written(of).to_owned())
    }

    fn written(&self, of: &Held) -> &str {
        self.text[of.text.0..of.text.1].trim()
    }
}

/// What a product or a quotient counts at `row`, as [`times`] and [`per`].
fn scales(step: &Step, a: &Held, b: &Held, row: usize) -> (Counts, bool, bool) {
    let (x, y) = (a.cells[row].counts, b.cells[row].counts);
    match step.word {
        // `5000 * 1%` is 50: a percent written there is its hundredth.
        "*" if b.literal.is_some() && y == PERCENT => (x, false, true),
        "*" => times(x, y),
        _ => per(x, y),
    }
}

/// The [`Hundred`] of `a` and `b` under `step`. A quotient is of its own scale:
/// `usd(50000) * 1% / (price(450) - price(440)) / 100` is contracts, not a
/// percent's hundredth again.
fn hundred(step: &Step, a: &Held, b: &Held) -> Hundred {
    let taken = |side: fn((Counts, bool, bool)) -> bool| {
        (0..a.cells.len()).any(|row| side(scales(step, a, b, row)))
    };
    let both = a.hundred.max(b.hundred);
    match step.word {
        "*" if a.is_hundred() || b.is_hundred() => Hundred::Times(None),
        "*" if taken(|(_, left, right)| left || right) => Hundred::Taken,
        "/" if b.is_hundred() => Hundred::Not,
        "/" if taken(|(_, left, _)| left) => Hundred::Taken,
        "/" if b.hundred == Hundred::Not && a.hundred != Hundred::Taken => a.hundred,
        "*" | "+" | "-" => both,
        _ => Hundred::Not,
    }
}

/// `values`, none missing, as one figure.
fn folded(how: Over, values: &[f64]) -> Option<f64> {
    #[expect(clippy::cast_precision_loss, reason = "a page's rows")]
    let n = values.len() as f64;
    let total = |values: &mut dyn Iterator<Item = f64>| {
        let (sum, scale) = values.fold((0.0, 0.0), |(sum, scale), v| (sum + v, scale + v.abs()));
        tidy(sum, scale)
    };
    let mean = |values: &[f64]| total(&mut values.iter().copied()) / n;
    if values.is_empty() {
        return None;
    }
    figure(match how {
        Over::Sum => total(&mut values.iter().copied()),
        Over::Avg => mean(values),
        Over::Stdev if values.len() < 2 => return None,
        Over::Stdev => {
            let mean = mean(values);
            let off = |v: f64| tidy(v - mean, v.abs().max(mean.abs())).powi(2);
            (values.iter().map(|v| off(*v)).sum::<f64>() / (n - 1.0)).sqrt()
        }
        Over::Highest => values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        Over::Lowest => values.iter().copied().fold(f64::INFINITY, f64::min),
        Over::First | Over::Last | Over::Count | Over::Prev(_) => return None,
    })
}

#[cfg(test)]
mod tests {
    use arrow::array::{
        BooleanArray, Date32Array, Decimal128Array, Int64Array, ListArray, StringArray,
        TimestampMicrosecondArray,
    };
    use proptest::prelude::*;
    use taji_brokerage::DataProduct;
    use taji_brokerage::read::dec_array;

    use super::*;

    const DAY: i64 = 86_400_000_000;

    /// A batch of `(name, unit, column)`.
    fn batch(columns: &[(&str, &str, ArrayRef)]) -> RecordBatch {
        let fields = columns.iter().map(|(name, unit, column)| {
            let field = Field::new(*name, column.data_type().clone(), true);
            match *unit {
                "" => field,
                unit => field.with_metadata([("unit".to_owned(), unit.to_owned())]),
            }
        });
        let schema = Arc::new(Schema::new(fields.collect::<Vec<_>>()));
        let columns = columns.iter().map(|(.., column)| column.clone()).collect();
        RecordBatch::try_new(schema, columns).unwrap()
    }

    fn decimals(values: &[Option<&str>]) -> ArrayRef {
        Arc::new(dec_array(
            values.iter().map(|v| v.map(|v| v.parse().unwrap())),
        ))
    }

    fn dec(values: &[&str]) -> ArrayRef {
        decimals(&values.iter().copied().map(Some).collect::<Vec<_>>())
    }

    fn texts(values: &[&str]) -> ArrayRef {
        Arc::new(StringArray::from(values.to_vec()))
    }

    fn days(values: &[i64]) -> ArrayRef {
        let at = values.iter().map(|day| day * DAY).collect::<Vec<_>>();
        Arc::new(TimestampMicrosecondArray::from(at).with_timezone("UTC"))
    }

    /// Every row of `product` a test's kernel holds.
    fn held(product: &str) -> Option<RecordBatch> {
        let list = ListArray::from_iter_primitive::<Int64Type, _, _>([Some([Some(1)]), None]);
        Some(match product {
            // Interleaved, and SPY's newest first.
            "bars" => batch(&[
                (
                    "symbol",
                    "",
                    texts(&["NVDA", "SPY", "NVDA", "SPY", "NVDA", "SPY"]),
                ),
                ("start_dt", "", days(&[1, 3, 2, 2, 3, 1])),
                (
                    "high",
                    "price",
                    dec(&["11", "410", "13", "405", "10", "401"]),
                ),
                ("low", "price", dec(&["9", "400", "10", "400", "8", "399"])),
                (
                    "close",
                    "price",
                    dec(&["10", "408", "12", "404", "9", "400"]),
                ),
                (
                    "volume",
                    "shares",
                    dec(&["100", "3", "300", "2", "200", "1"]),
                ),
            ]),
            "details" => batch(&[
                ("symbol", "", texts(&["NVDA", "AMD"])),
                ("item", "", texts(&["equity:NVDA", "equity:AMD"])),
                ("name", "", texts(&["NVIDIA", "Advanced Micro Devices"])),
                ("list_date", "", Arc::new(Date32Array::from(vec![1, 2]))),
                ("ladder", "", Arc::new(list)),
                (
                    "tradable",
                    "",
                    Arc::new(BooleanArray::from(vec![Some(true), None])),
                ),
                ("high_52w", "price", dec(&["18", "200"])),
                ("market_cap", "usd", dec(&["1000", "3000"])),
                ("dividend_yield", "percent", dec(&["2", "0"])),
                ("beta", "ratio", decimals(&[Some("1.5"), None])),
            ]),
            "quotes" => batch(&[
                ("symbol", "", texts(&["NVDA", "AMD", "SPY"])),
                ("ts", "", days(&[4, 4, 4])),
                ("last", "price", decimals(&[Some("9"), None, Some("408")])),
                ("change_pct", "percent", dec(&["2.5", "-1", "0.5"])),
            ]),
            "statistics" => batch(&[
                ("symbol", "", texts(&["NVDA", "NVDA"])),
                ("ts_event", "", Arc::new(Int64Array::from(vec![1, 2]))),
                ("price", "", dec(&["3", "4"])),
            ]),
            "fundamentals" => batch(&[
                ("symbol", "", texts(&["NVDA", "NVDA", "TM"])),
                ("line", "", texts(&["revenue", "gross_margin", "revenue"])),
                ("value", "", dec(&["50", "0.7", "9000"])),
                ("unit", "", texts(&["usd", "ratio", "jpy"])),
            ]),
            "taji-gex.levels" => batch(&[
                ("ts_utc", "", Arc::new(Int64Array::from(vec![20, 10]))),
                ("net", "usd", dec(&["7", "5"])),
            ]),
            "taji.ladder" => batch(&[
                ("ts_utc", "", Arc::new(Int64Array::from(vec![10, 10]))),
                ("size", "shares", dec(&["7", "5"])),
            ]),
            "calc" => RecordBatch::try_new_with_options(
                Arc::new(Schema::empty()),
                Vec::new(),
                &RecordBatchOptions::new().with_row_count(Some(1)),
            )
            .unwrap(),
            _ => return None,
        })
    }

    fn read(product: &str, words: &[(&str, &str)]) -> Read {
        let words = words.iter().map(|(k, v)| ((*k).into(), (*v).into()));
        Read {
            product: product.into(),
            words: Some(words.collect()),
        }
    }

    fn schema(read: &Read) -> Option<SchemaRef> {
        held(&read.product).map(|rows| rows.schema())
    }

    /// Every row of a product a kernel holds.
    type Kernel<'a> = &'a dyn Fn(&str) -> Option<RecordBatch>;

    fn answer(of: &Read, asked: &[Subject]) -> Result<RecordBatch, String> {
        answer_of(&held, of, asked)
    }

    /// `of`'s answer for `asked`, its own `calc` worked out, as a kernel reads it.
    fn answer_of(kernel: Kernel<'_>, of: &Read, asked: &[Subject]) -> Result<RecordBatch, String> {
        let rows = kernel(&of.product).unwrap();
        let rows = match rows.column_by_name("symbol") {
            None => rows,
            Some(symbols) => {
                let keys = asked.iter().map(Subject::key).collect::<Vec<_>>();
                let keep = symbols.as_string::<i32>().iter();
                let keep = keep.map(|s| Some(keys.iter().any(|key| Some(key.as_str()) == s)));
                arrow::compute::filter_record_batch(&rows, &keep.collect::<BooleanArray>()).unwrap()
            }
        };
        match of.word("calc") {
            None => Ok(rows),
            Some(calc) => worked_of(kernel, calc, of, &rows, asked),
        }
    }

    fn worked(
        text: &str,
        own: &Read,
        rows: &RecordBatch,
        asked: &[Subject],
    ) -> Result<RecordBatch, String> {
        worked_of(&held, text, own, rows, asked)
    }

    fn worked_of(
        kernel: Kernel<'_>,
        text: &str,
        own: &Read,
        rows: &RecordBatch,
        asked: &[Subject],
    ) -> Result<RecordBatch, String> {
        let calc = Calc::parse(text)?;
        let others = calc.reads().map(|other| {
            let asked = match other.word("symbols") {
                Some(symbols) => parse_symbols(symbols).unwrap(),
                None if other.words.is_none() => asked.to_vec(),
                None => Vec::new(),
            };
            answer_of(kernel, other, &asked).map(|batch| (batch, asked))
        });
        let others = others.collect::<Result<Vec<_>, _>>()?;
        let others = (others.iter())
            .map(|(batch, asked)| Rows { batch, asked })
            .collect::<Vec<_>>();
        calc.apply(own, Rows { batch: rows, asked }, &others)
    }

    /// `text` on `product` for `symbols`, checked with nothing read and then
    /// worked out.
    fn got(product: &str, symbols: &str, text: &str) -> Result<RecordBatch, String> {
        got_of(&held, product, symbols, text)
    }

    fn got_of(
        kernel: Kernel<'_>,
        product: &str,
        symbols: &str,
        text: &str,
    ) -> Result<RecordBatch, String> {
        let words: &[(&str, &str)] = &[("symbols", symbols)];
        let own = read(product, if symbols.is_empty() { &[] } else { words });
        let schema = |read: &Read| kernel(&read.product).map(|rows| rows.schema());
        let checked = Calc::parse(text)?.check(&own, &schema)?;
        let asked = if symbols.is_empty() {
            Vec::new()
        } else {
            parse_symbols(symbols).unwrap()
        };
        let rows = worked_of(
            kernel,
            text,
            &own,
            &answer_of(kernel, &own, &asked)?,
            &asked,
        )?;
        for (checked, field) in checked.fields().iter().zip(rows.schema().fields()) {
            assert_eq!(checked.name(), field.name());
            let [said, held] = [checked, field].map(|field| field.metadata().get("unit"));
            // What a `value` counts, its rows say.
            let by_row = said.is_none() && text.contains("value");
            assert!(said == held || by_row, "{text}: {said:?}, {held:?}");
        }
        Ok(rows)
    }

    fn figures(rows: &RecordBatch, name: &str) -> Vec<Option<f64>> {
        let column = rows.column_by_name(name).expect(name);
        column.as_primitive::<Float64Type>().iter().collect()
    }

    fn unit(rows: &RecordBatch, name: &str) -> String {
        let schema = rows.schema();
        let field = schema.field_with_name(name).unwrap();
        field.metadata().get("unit").cloned().unwrap_or_default()
    }

    /// `x = formula` on no product's rows: its figure and its unit.
    fn one(formula: &str) -> Result<(Option<f64>, String), String> {
        let rows = got("calc", "", &format!("x = {formula}"))?;
        Ok((figures(&rows, "x")[0], unit(&rows, "x")))
    }

    /// A sum's name, its figure a row and what it counts.
    type Figure<'a> = (&'a str, &'a [Option<f64>], &'a str);

    #[test]
    fn a_row_answers_its_own_symbols_figure_over_rows_in_time_and_other_reads() {
        let spy = "bars[symbols=equity:SPY&timeframe=D&limit=3";
        let latest = format!(
            "now = {spy}].close; avg_now = avg({spy}].close); was = prev({spy}].close); vol = stdev({spy}&calc=r = ln(close / prev(close))].r); rel = quotes.last / now"
        );
        let calc = Calc::parse(&latest).unwrap();
        let reads = calc.reads().cloned().collect::<Vec<_>>();
        let words = [
            ("symbols", "equity:SPY"),
            ("timeframe", "D"),
            ("limit", "3"),
        ];
        let mut summed = words.to_vec();
        summed.push(("calc", "r = ln(close / prev(close))"));
        let own_symbols = Read {
            product: "quotes".into(),
            words: None,
        };
        assert_eq!(
            reads,
            [read("bars", &words), read("bars", &summed), own_symbols]
        );

        let six = "equity:NVDA,equity:SPY";
        let table: &[(&str, &str, &str, &[Figure<'_>])] = &[
            // The reads a sum is for.
            (
                "details",
                "equity:NVDA,equity:AMD",
                "off_high = quotes.last / high_52w - 1",
                &[("off_high", &[Some(-0.5), None], "ratio")],
            ),
            (
                "bars",
                "equity:NVDA",
                "base = close / first(close) * 100",
                &[("base", &[Some(100.0), Some(120.0), Some(90.0)], "ratio")],
            ),
            (
                "calc",
                "",
                "risk = usd(100000) * 1%; size = floor(risk / (price(450) - price(440)))",
                &[
                    ("risk", &[Some(1000.0)], "usd"),
                    ("size", &[Some(100.0)], "shares"),
                ],
            ),
            (
                "bars",
                six,
                "a = prev(close); b = prev(close, 2)",
                &[
                    (
                        "a",
                        &[None, Some(404.0), Some(10.0), Some(400.0), Some(12.0), None],
                        "price",
                    ),
                    (
                        "b",
                        &[None, Some(400.0), None, None, Some(10.0), None],
                        "price",
                    ),
                ],
            ),
            // A bracketed read: its latest row, and over its rows.
            (
                "details",
                "equity:NVDA,equity:AMD",
                &latest,
                &[
                    ("now", &[Some(408.0); 2], "price"),
                    ("avg_now", &[Some(404.0); 2], "price"),
                    ("was", &[Some(404.0); 2], "price"),
                    ("rel", &[Some(9.0 / 408.0), None], "ratio"),
                ],
            ),
            (
                "calc",
                "",
                "x = floor(usd(50000) * 1% / (quotes[symbols=equity:NVDA].last - 8))",
                &[("x", &[Some(500.0)], "shares")],
            ),
            // Its latest row is a figure on every row here, whatever its own first lacks.
            (
                "bars",
                "equity:NVDA",
                "x = bars[symbols=equity:SPY&calc=r = close - prev(close)].r; s = sum(x)",
                &[("s", &[Some(12.0); 3], "price")],
            ),
            // Asked for several, each row finds its own symbol's.
            (
                "quotes",
                "equity:NVDA,equity:AMD,equity:SPY",
                "x = last(bars[symbols=equity:NVDA,equity:SPY].close); n = count(bars[symbols=equity:NVDA,equity:SPY].close)",
                &[
                    ("x", &[Some(9.0), None, Some(408.0)], "price"),
                    ("n", &[Some(3.0), Some(0.0), Some(3.0)], "count"),
                ],
            ),
            // Its sum of no unit, once stated.
            (
                "bars",
                "equity:NVDA",
                "x = close + price(bars[symbols=equity:SPY&calc=r = 2 * 3].r)",
                &[("x", &[Some(16.0), Some(18.0), Some(15.0)], "price")],
            ),
            // A side not there still says what the figure counts: `details` has
            // no row of SPY.
            (
                "quotes",
                six,
                "x = if(last > 0, change_pct, details.beta)",
                &[("x", &[Some(0.025), Some(0.005)], "ratio")],
            ),
            (
                "quotes",
                six,
                "x = if(last > 0, change_pct, avg(details.beta))",
                &[("x", &[Some(0.025), Some(0.005)], "ratio")],
            ),
            (
                "bars",
                "equity:NVDA",
                "r = close / first(close); x = if(close > 0, 5%, prev(r))",
                &[("x", &[Some(0.05); 3], "ratio")],
            ),
            // Where only its row could say, the side taken counts what it did.
            (
                "quotes",
                "equity:SPY",
                "x = last * if(last > 0, change_pct, fundamentals.value)",
                &[("x", &[Some(2.04)], "price")],
            ),
            (
                "fundamentals",
                "equity:NVDA,equity:TM",
                "x = if(1 < 2, 1, fundamentals[symbols=equity:TM,equity:AMD].value)",
                &[("x", &[Some(1.0); 3], "jpy")],
            ),
            // A unit a row carries is its own.
            (
                "fundamentals",
                "equity:NVDA,equity:TM",
                "x = value * 2",
                &[("x", &[Some(100.0), Some(1.4), Some(18000.0)], "")],
            ),
            (
                "fundamentals",
                "equity:TM",
                "x = value * 2",
                &[("x", &[Some(18000.0)], "jpy")],
            ),
            (
                "details",
                "equity:NVDA",
                "x = avg(fundamentals[symbols=equity:NVDA&calc=r = number(value) * 2].r)",
                &[("x", &[Some(50.7)], "")],
            ),
            // A price is dollars, so yen a share are none.
            (
                "fundamentals",
                "equity:TM",
                "x = value / shares(3); back = x * shares(3)",
                &[("x", &[Some(3000.0)], ""), ("back", &[Some(9000.0)], "")],
            ),
            // A plugin's rows are the symbol asked.
            (
                "details",
                "equity:NVDA",
                "a = taji-gex.levels.net; b = first(taji-gex.levels[symbols=index:SPX].net); c = beta - taji-gex.levels.net / usd(1)",
                &[
                    ("a", &[Some(7.0)], "usd"),
                    ("b", &[Some(5.0)], "usd"),
                    ("c", &[Some(-5.5)], "ratio"),
                ],
            ),
            (
                "taji.ladder",
                "equity:NVDA",
                "x = sum(size)",
                &[("x", &[Some(12.0); 2], "shares")],
            ),
            // A column's tests are tests.
            (
                "details",
                "equity:NVDA,equity:AMD",
                "x = if(tradable, 1, 0); y = if(not tradable or beta > 1, 1, 0)",
                &[("x", &[Some(1.0), None], ""), ("y", &[Some(1.0), None], "")],
            ),
        ];
        for &(product, symbols, text, wanted) in table {
            let rows = got(product, symbols, text).unwrap_or_else(|why| panic!("{text}: {why}"));
            for &(name, want, counts) in wanted {
                assert_eq!(figures(&rows, name), want, "{text}: {name}");
                assert_eq!(unit(&rows, name), counts, "{text}: {name}");
            }
        }
        let rows = got("details", "equity:NVDA,equity:AMD", &latest).unwrap();
        let (a, b) = ((404.0_f64 / 400.0).ln(), (408.0_f64 / 404.0).ln());
        let want = (a - b).abs() / 2.0_f64.sqrt();
        assert!((figures(&rows, "vol")[0].unwrap() - want).abs() < 1e-12);
        assert_eq!(unit(&rows, "vol"), "ratio");

        // Over one symbol's rows in time, whatever order they come.
        let near = |text: &str, want: [f64; 6]| {
            let rows = got("bars", six, &format!("x = {text}")).unwrap();
            for (got, want) in figures(&rows, "x").into_iter().zip(want) {
                assert!(
                    (got.unwrap() - want).abs() < 1e-9,
                    "{text}: {got:?}, {want}"
                );
            }
            unit(&rows, "x")
        };
        let (nvda, spy) = (31.0 / 3.0, 404.0);
        assert_eq!(
            near("sum(volume)", [600.0, 6.0, 600.0, 6.0, 600.0, 6.0]),
            "shares"
        );
        assert_eq!(
            near("avg(close)", [nvda, spy, nvda, spy, nvda, spy]),
            "price"
        );
        let nvda = (7.0_f64 / 3.0).sqrt();
        assert_eq!(
            near("stdev(close)", [nvda, 4.0, nvda, 4.0, nvda, 4.0]),
            "price"
        );
        near("highest(high)", [13.0, 410.0, 13.0, 410.0, 13.0, 410.0]);
        near("lowest(low)", [8.0, 399.0, 8.0, 399.0, 8.0, 399.0]);
        near("first(close)", [10.0, 400.0, 10.0, 400.0, 10.0, 400.0]);
        near("last(close)", [9.0, 408.0, 9.0, 408.0, 9.0, 408.0]);
        assert_eq!(near("count(close)", [3.0; 6]), "count");
        near("sum(if(close > avg(close), 1, 0))", [1.0; 6]);
    }

    #[test]
    fn an_answer_keeps_what_it_held_and_names_each_formula() {
        let own = read("details", &[("symbols", "equity:NVDA,equity:AMD")]);
        let asked = parse_symbols("equity:NVDA,equity:AMD").unwrap();
        let rows = answer(&own, &asked).unwrap();
        let said = std::collections::HashMap::from([("provider".to_owned(), "x".to_owned())]);
        let tagged = Schema::new_with_metadata(rows.schema().fields().clone(), said.clone());
        let rows = rows.with_schema(Arc::new(tagged)).unwrap();
        let text = " a =  beta * 2 ; b=a+1";
        let out = worked(text, &own, &rows, &asked).unwrap();
        assert_eq!(
            out.schema().metadata().get("provider"),
            said.get("provider")
        );
        let n = rows.num_columns();
        assert_eq!(&out.columns()[..n], rows.columns());
        assert_eq!(&out.schema().fields()[..n], &rows.schema().fields()[..]);
        for (name, formula) in [("a", "beta * 2"), ("b", "a+1")] {
            let schema = out.schema();
            let field = schema.field_with_name(name).unwrap();
            assert!(field.is_nullable());
            assert_eq!(field.data_type(), &DataType::Float64);
            assert_eq!(field.metadata().get("calc").unwrap(), formula);
            assert_eq!(field.metadata().get("unit").unwrap(), "ratio");
        }
        assert_eq!(figures(&out, "b"), [Some(4.0), None]);

        // A product may gain a column of a stored sum's name: the sum stands for it.
        let nvda = |text: &str| got("details", "equity:NVDA", text).unwrap();
        let out = nvda("beta = high_52w / 2; x = beta * 2; high_52w = beta");
        let schema = out.schema();
        let named = |name| schema.fields().iter().filter(|f| f.name() == name).count();
        assert_eq!(["beta", "high_52w"].map(named), [1, 1]);
        for (name, value) in [("beta", 9.0), ("x", 18.0), ("high_52w", 9.0)] {
            assert_eq!(figures(&out, name), [Some(value)], "{name}");
        }
        let under = nvda("x = details[symbols=equity:NVDA&calc=beta = price(3)].beta");
        assert_eq!(figures(&under, "x"), [Some(3.0)]);
        // A name for a percent multiplies as that percent does.
        for (text, value) in [
            ("risk = 1%; x = 5000 * risk", 50.0),
            ("move = -5%; x = 50000 * move", -2500.0),
        ] {
            assert_eq!(figures(&nvda(text), "x"), [Some(value)], "{text}");
        }
    }

    #[test]
    fn a_figure_and_what_it_counts() {
        for (formula, value, counts) in [
            // Numbers and signs.
            ("1 + 2 * 3 - 4 / 2", 5.0, ""),
            ("(1 + 2) * 1e1", 30.0, ""),
            ("2 ^ 3 ^ 2", 512.0, ""),
            ("-2 ^ 2", -4.0, ""),
            ("2 ^ -1", 0.5, ""),
            ("1 - -0.5", 1.5, ""),
            // Per value.
            ("abs(-3)", 3.0, ""),
            ("sqrt(ratio(4))", 2.0, "ratio"),
            ("ln(exp(1))", 1.0, ""),
            ("floor(shares(2.7))", 2.0, "shares"),
            ("ceil(-0.5)", 0.0, ""),
            ("round(2.675, 2)", 2.68, ""),
            ("round(price(12.5), 0)", 13.0, "price"),
            ("min(price(3), 2, price(5))", 2.0, "price"),
            ("max(1, 7, 3)", 7.0, ""),
            ("max(5%, ratio(0.04))", 0.05, "ratio"),
            ("if(1 < 2, price(3), 4)", 3.0, "price"),
            (
                "if(not 1 > 2 and 3 >= 3 or 1 == 2 and 1 != 1, 1, 0)",
                1.0,
                "",
            ),
            ("if(1 <= 1 and 0.1 + 0.2 == 0.3, 1, 0)", 1.0, ""),
            // The same unit, and a plain number with a stated one.
            ("price(3) + price(4)", 7.0, "price"),
            ("usd(3) - 1", 2.0, "usd"),
            ("1 + contracts(3)", 4.0, "contracts"),
            ("count(1) + 1", 2.0, "count"),
            ("5% + 1%", 6.0, "percent"),
            ("ratio(0.5) + 5%", 0.55, "ratio"),
            ("5% - ratio(0.5)", -0.45, "ratio"),
            ("if(ratio(0.04) < 5%, 1, 0)", 1.0, ""),
            // `*` by what only scales.
            ("price(10) * 2", 20.0, "price"),
            ("2 * price(10)", 20.0, "price"),
            ("price(10) * 5%", 0.5, "price"),
            ("5% * price(10)", 0.5, "price"),
            ("contracts(2) * price(5)", 10.0, "price"),
            ("usd(5) * ratio(2)", 10.0, "usd"),
            ("usd(5) * count(1)", 5.0, "usd"),
            ("2 * contracts(10)", 20.0, "contracts"),
            ("0.5 * ratio(0.3)", 0.15, "ratio"),
            // The same whichever is written first; a percent written after `*`
            // is its hundredth, and any other one of a plain number a percent.
            ("floor(contracts(5000) * 1%)", 50.0, "contracts"),
            ("floor(1% * contracts(5000))", 50.0, "contracts"),
            ("percent(2.5) * 0.5", 1.25, "percent"),
            ("0.5 * percent(2.5)", 1.25, "percent"),
            ("percent(2.5) - 2 * percent(2.5)", -2.5, "percent"),
            ("5000 * 1%", 50.0, ""),
            ("1% * 3", 3.0, "percent"),
            ("10% * 10%", 1.0, "percent"),
            // A sign before it is its own.
            ("50000 * -5%", -2500.0, ""),
            ("50000 * (-5%)", -2500.0, ""),
            // A percent is its hundredth once, so nothing is divided by 100; a
            // size over 100 is contracts.
            ("price(9) * percent(2.5)", 0.225, "price"),
            ("price(9) * (ratio(1) + percent(2.5))", 9.225, "price"),
            ("percent(2.5) * percent(2.5)", 0.0625, "percent"),
            (
                "floor(usd(500000) * 1% / (price(450) - price(440)) / 100)",
                5.0,
                "shares",
            ),
            // A ratio times 100 beside its like is one still, and said to be a
            // percent is that percent.
            ("ratio(0.5) * 100 - ratio(0.25) * 100", 25.0, "ratio"),
            ("percent(ratio(0.5) * 100)", 50.0, "percent"),
            ("ratio(0.5) * 100 / 100 + 5%", 0.55, "ratio"),
            ("percent(5% / ratio(0.5) * 100)", 10.0, "percent"),
            // Prices, shares and money.
            ("price(4) * shares(10)", 40.0, "usd"),
            ("shares(10) * price(4)", 40.0, "usd"),
            ("usd(40) / price(4)", 10.0, "shares"),
            ("usd(40) / shares(10)", 4.0, "price"),
            ("price(4) / price(2)", 2.0, "ratio"),
            ("5% / 2%", 2.5, "ratio"),
            ("5% / ratio(0.5)", 0.1, "ratio"),
            ("ratio(0.5) / 5%", 10.0, "ratio"),
            // A plain number divides as it multiplies.
            ("(price(4) + price(5)) / 2", 4.5, "price"),
            ("6% / 2 * price(100)", 3.0, "price"),
            // Any other has no unit, a percent still a hundredth.
            ("price(2) * price(3)", 6.0, ""),
            ("price(4) / shares(2)", 2.0, ""),
            ("1 / price(4)", 0.25, ""),
            ("price(1) / 2%", 50.0, ""),
            ("number(5%)", 5.0, ""),
            ("percent(number(ratio(0.5)) * 100)", 50.0, "percent"),
            ("price(price(4))", 4.0, "price"),
            // The 15 digits a double keeps.
            (
                "floor(usd(1000) / (price(10.3) - price(10.2)))",
                10_000.0,
                "shares",
            ),
            ("floor(0.3 / 0.1)", 3.0, ""),
        ] {
            let (got, unit) = one(formula).unwrap_or_else(|why| panic!("{formula}: {why}"));
            let got = got.unwrap_or_else(|| panic!("{formula} is null"));
            assert!((got - value).abs() < 1e-12, "{formula}: {got}");
            assert_eq!(unit, counts, "{formula}");
        }
    }

    #[test]
    fn what_is_not_known_is_null() {
        // A formula's own.
        for formula in [
            "1 / 0",
            "0 / 0",
            "ln(0)",
            "ln(0 - 1)",
            "sqrt(-1)",
            "exp(1000)",
            "1e308 * 10",
            "(-8) ^ 0.5",
            "1 + 1 / 0",
            "if(1 / 0 > 1, 1, 0)",
            "prev(1)",
        ] {
            let got = got("bars", "equity:NVDA", &format!("x = {formula}"));
            assert_eq!(figures(&got.unwrap(), "x")[0], None, "{formula}");
        }
        assert_eq!(one("stdev(1)").unwrap().0, None, "of one row");

        // A column's.
        let big = Decimal128Array::from(vec![Some(i128::MAX), Some(i128::MIN), None]);
        let big = big.with_precision_and_scale(38, 10).unwrap();
        let odd = Float64Array::from(vec![f64::NAN, f64::INFINITY, -0.0]);
        let whole = Int64Array::from(vec![i64::MIN, 0, i64::MAX]);
        assert_eq!(values(&(Arc::new(big) as ArrayRef)), [None; 3]);
        assert_eq!(
            values(&(Arc::new(odd) as ArrayRef)),
            [None, None, Some(0.0)]
        );
        assert_eq!(values(&(Arc::new(whole) as ArrayRef))[1], Some(0.0));
        assert_eq!(
            values(&dec(&["3234567890123", "5123456.78", "0.0000000001"])),
            [Some(3_234_567_890_123.0), Some(5_123_456.78), Some(1e-10)]
        );

        // A row's that is missing makes its sum null, and no row before the first does not.
        let rows = |closes: &[Option<&str>], text: &str| {
            let n = i64::try_from(closes.len()).unwrap();
            let rows = batch(&[
                ("symbol", "", texts(&vec!["NVDA"; closes.len()])),
                ("start_dt", "", days(&(0..n).collect::<Vec<_>>())),
                ("close", "price", decimals(closes)),
            ]);
            got_of(&|_: &str| Some(rows.clone()), "bars", "equity:NVDA", text).unwrap()
        };
        let text = "r = close / prev(close) - 1; s = sum(r); n = count(r); f = first(r); c = sum(close); l = last(close); k = count(close); g = if(k > 1, 1, c)";
        let first = |rows: &RecordBatch, name| *figures(rows, name).last().unwrap();

        let whole = rows(&[Some("10"), Some("15"), Some("30")], text);
        assert_eq!(figures(&whole, "r"), [None, Some(0.5), Some(1.0)]);
        assert_eq!(first(&whole, "s"), Some(1.5));
        assert_eq!(first(&whole, "n"), Some(2.0));
        assert_eq!(first(&whole, "f"), Some(0.5));

        let holed = rows(&[Some("10"), None, Some("30")], text);
        for (name, value) in [
            ("s", None),
            ("n", Some(0.0)),
            ("f", None),
            ("c", None),
            ("l", Some(30.0)),
            ("k", Some(2.0)),
            // The side not taken is no part of the figure.
            ("g", Some(1.0)),
        ] {
            assert_eq!(first(&holed, name), value, "{name}");
        }

        let none = rows(&[], text);
        assert_eq!(none.num_rows(), 0);
        assert_eq!(unit(&none, "s"), "ratio");

        let level = rows(&[Some("0.1"); 3], "d = stdev(close); z = 1 / d");
        assert_eq!((first(&level, "d"), first(&level, "z")), (Some(0.0), None));

        // A symbol's the other read was refused is unknown, not none.
        let refused = |product: &str| {
            let mut rows = held(product)?;
            if product == "bars" {
                let missing = r#"[{"product": "bars", "symbol": "equity:AMD", "status": 501}]"#;
                (rows.schema_metadata_mut()).insert("missing".to_owned(), missing.to_owned());
            }
            Some(rows)
        };
        let symbols = "equity:NVDA,equity:AMD";
        let out = got_of(&refused, "quotes", symbols, "n = count(bars.close)").unwrap();
        assert_eq!(figures(&out, "n"), [Some(3.0), None]);
    }

    /// What `mended` has in place of a part of `text`, or that part where it has
    /// nothing there.
    fn change<'a>(text: &'a str, mended: &'a str) -> &'a str {
        let same = |a: &mut dyn Iterator<Item = u8>, b: &mut dyn Iterator<Item = u8>| {
            a.zip(b).take_while(|(a, b)| a == b).count()
        };
        let head = same(&mut text.bytes(), &mut mended.bytes());
        let (was, is) = (&text[head..], &mended[head..]);
        let tail = same(&mut was.bytes().rev(), &mut is.bytes().rev());
        let [was, is] = [was, is].map(|of| of[..of.len() - tail].trim());
        if is.is_empty() { was } else { is }
    }

    #[test]
    fn a_refusal_says_what_where_and_how() {
        // Judged with nothing read.
        let unread = |product: &str, symbols: &str, text: &str| {
            let own = read(product, &[("symbols", symbols)]);
            let checked = Calc::parse(text).and_then(|calc| calc.check(&own, &schema));
            checked.map(|_| ())
        };
        // A refusal that says what to write has its text mended so, which is taken.
        let mends = |text: &str, why: &str, mended: &[&str]| {
            let says = ["write ", ", as ", "drop"]
                .iter()
                .any(|how| why.contains(how));
            assert!(!says || !mended.is_empty(), "{text}: {why}");
            for mended in mended {
                assert!(why.contains(change(text, mended)), "{mended}: {why}");
            }
        };
        let refused: &[(&str, &str, &str, &[&str])] = &[
            (
                "details",
                "off_high = quotes.last / high_52",
                "off_high: high_52 is no column of details at 26: it has symbol, item, name, list_date, ladder, tradable, high_52w, market_cap, dividend_yield, beta",
                &["off_high = quotes.last / high_52w"],
            ),
            (
                "calc",
                "x = close",
                "x: close is no column of calc at 5: it has none",
                &[],
            ),
            (
                "details",
                "x = name",
                "x: details.name is a text at 5: a sum works on numbers",
                &[],
            ),
            (
                "details",
                "x = list_date",
                "x: details.list_date is a date at 5: a sum works on numbers",
                &[],
            ),
            (
                "details",
                "x = ladder",
                "x: details.ladder is a list at 5: a sum works on numbers",
                &[],
            ),
            (
                "details",
                "item = 1",
                "item is no name at 1: it tells rows apart, so name the sum another word",
                &[],
            ),
            (
                "details",
                "ts_utc = 1",
                "ts_utc is no name at 1: it tells rows apart, so name the sum another word",
                &[],
            ),
            (
                "details",
                "x = tradable",
                "x: tradable is a test at 5: a sum is a number, as if(tradable, 1, 0)",
                &["x = if(tradable, 1, 0)"],
            ),
            (
                "details",
                "x = tradable + 1",
                "x: tradable is a test at 5: + takes a number, as if(tradable, 1, 0)",
                &["x = if(tradable, 1, 0) + 1"],
            ),
            (
                "details",
                "x = if(beta, 1, 0)",
                "x: beta is a number at 8: if takes a test, as beta > 0",
                &["x = if(beta > 0, 1, 0)"],
            ),
            (
                "details",
                "x = if(dividend_yield, 1, 0)",
                "x: dividend_yield is a number at 8: if takes a test, as dividend_yield > 0%",
                &["x = if(dividend_yield > 0%, 1, 0)"],
            ),
            (
                "details",
                "x = nope.last",
                "x: nope is no data product at 5: a dotted word is a product's column, as quotes.last",
                &["x = quotes.last"],
            ),
            (
                "details",
                "x = market_cap-taji-gex.levels.net",
                "x: market_cap-taji-gex.levels is no data product at 5: a minus has a space on each side",
                &["x = market_cap - taji-gex.levels.net"],
            ),
            // Units.
            (
                "details",
                "x = dividend_yield + 1",
                "x: details.dividend_yield counts percent and 1 is a plain number at 22: write 1% or ratio(1)",
                &["x = dividend_yield + 1%", "x = dividend_yield + ratio(1)"],
            ),
            (
                "details",
                "x = if(1 < dividend_yield, 1, 0)",
                "x: details.dividend_yield counts percent and 1 is a plain number at 8: write 1% or ratio(1)",
                &[
                    "x = if(1% < dividend_yield, 1, 0)",
                    "x = if(ratio(1) < dividend_yield, 1, 0)",
                ],
            ),
            (
                "details",
                "x = 5% + number(beta)",
                "x: 5% counts percent and number(beta) is a plain number at 10: write percent(number(beta)) or ratio(number(beta))",
                &[
                    "x = 5% + percent(number(beta))",
                    "x = 5% + ratio(number(beta))",
                ],
            ),
            (
                "details",
                "x = high_52w + market_cap",
                "x: details.high_52w counts price and details.market_cap counts usd at 14: + takes one unit",
                &[],
            ),
            (
                "details",
                "x = price(5) + 2 * contracts(10)",
                "x: price(5) counts price and 2 * contracts(10) counts contracts at 14: + takes one unit",
                &[],
            ),
            (
                "details",
                "x = high_52w - 1%",
                "x: details.high_52w counts price and 1% counts percent at 14: write high_52w * (ratio(1) - 1%)",
                &["x = high_52w * (ratio(1) - 1%)"],
            ),
            (
                "details",
                "x = (high_52w - price(1)) - (high_52w - price(2)) + dividend_yield / 2",
                "x: (high_52w - price(1)) - (high_52w - price(2)) counts price and dividend_yield / 2 counts percent at 51: write ((high_52w - price(1)) - (high_52w - price(2))) * (ratio(1) + (dividend_yield / 2))",
                &[
                    "x = ((high_52w - price(1)) - (high_52w - price(2))) * (ratio(1) + (dividend_yield / 2))",
                ],
            ),
            (
                "details",
                "x = 5% + high_52w",
                "x: 5% counts percent and details.high_52w counts price at 8: write high_52w * (ratio(1) + 5%)",
                &["x = high_52w * (ratio(1) + 5%)"],
            ),
            (
                "details",
                "x = 5% - high_52w",
                "x: 5% counts percent and details.high_52w counts price at 8: - takes one unit",
                &[],
            ),
            (
                "details",
                "x = high_52w < 1%",
                "x: details.high_52w counts price and 1% counts percent at 14: < takes one unit",
                &[],
            ),
            (
                "details",
                "x = min(high_52w, market_cap)",
                "x: details.high_52w counts price and details.market_cap counts usd at 5: min takes one unit",
                &[],
            ),
            (
                "statistics",
                "x = price + ratio(1)",
                "x: statistics.price states no unit at 5: say what it counts, as ratio(price)",
                &["x = ratio(price) + ratio(1)"],
            ),
            (
                "bars",
                "x = close - close * close",
                "x: close * close states no unit at 13: say what it counts, as price(close * close)",
                &["x = close - price(close * close)"],
            ),
            (
                "details",
                "x = ln(high_52w)",
                "x: details.high_52w counts price at 8: ln takes a plain number or a ratio, as number(high_52w)",
                &["x = ln(number(high_52w))"],
            ),
            (
                "details",
                "x = 2 ^ 5%",
                "x: 5% counts percent at 9: ^ takes a plain number or a ratio, as number(5%)",
                &["x = 2 ^ number(5%)"],
            ),
            (
                "statistics",
                "x = sqrt(price)",
                "x: statistics.price states no unit at 10: say what it counts, as ratio(price)",
                &["x = sqrt(ratio(price))"],
            ),
            (
                "details",
                "x = usd(high_52w)",
                "x: details.high_52w counts price at 9: number(high_52w) drops its unit",
                &["x = usd(number(high_52w))"],
            ),
            // A percent is its hundredth once.
            (
                "details",
                "x = dividend_yield / 100",
                "x: the percent in dividend_yield already counts as its hundredth at 20: drop / 100",
                &["x = dividend_yield"],
            ),
            (
                "details",
                "x = quotes.last * quotes.change_pct / 100",
                "x: the percent in quotes.last * quotes.change_pct already counts as its hundredth at 37: drop / 100",
                &["x = quotes.last * quotes.change_pct"],
            ),
            (
                "details",
                "x = high_52w * (ratio(1) + dividend_yield / 100)",
                "x: the percent in dividend_yield already counts as its hundredth at 43: drop / 100",
                &["x = high_52w * (ratio(1) + dividend_yield)"],
            ),
            (
                "details",
                "x = dividend_yield * dividend_yield / 100",
                "x: the percent in dividend_yield * dividend_yield already counts as its hundredth at 37: drop / 100",
                &["x = dividend_yield * dividend_yield"],
            ),
            (
                "details",
                "x = usd(50000) * 1% / 100",
                "x: the percent in usd(50000) * 1% already counts as its hundredth at 21: drop / 100",
                &["x = usd(50000) * 1%"],
            ),
            (
                "bars",
                "part = close * quotes.change_pct; x = -sum(part) / 100",
                "x: the percent in -sum(part) already counts as its hundredth at 50: drop / 100",
                &["part = close * quotes.change_pct; x = -sum(part)"],
            ),
            (
                "bars",
                "day = (close / prev(close) - 1) * 100; x = last(day) - quotes.change_pct",
                "x: last(day) is a ratio times 100 and quotes.change_pct counts percent at 44: write percent(last(day)) or drop * 100",
                &[
                    "day = (close / prev(close) - 1) * 100; x = percent(last(day)) - quotes.change_pct",
                    "day = (close / prev(close) - 1); x = last(day) - quotes.change_pct",
                ],
            ),
            (
                "bars",
                "x = if(quotes.change_pct < -abs((close - low) * 100 / low), 1, 0)",
                "x: -abs((close - low) * 100 / low) is a ratio times 100 and quotes.change_pct counts percent at 28: write percent(-abs((close - low) * 100 / low)) or drop * 100",
                &[
                    "x = if(quotes.change_pct < percent(-abs((close - low) * 100 / low)), 1, 0)",
                    "x = if(quotes.change_pct < -abs((close - low) / low), 1, 0)",
                ],
            ),
            (
                "details",
                "x = max(5%, 100 * beta)",
                "x: 100 * beta is a ratio times 100 and 5% counts percent at 13: write percent(100 * beta) or drop * 100",
                &["x = max(5%, percent(100 * beta))"],
            ),
            (
                "details",
                "x = dividend_yield - bars[symbols=equity:SPY&calc=r = close / first(close) * 100].r",
                "x: bars.r is a ratio times 100 and details.dividend_yield counts percent at 55: write percent(close / first(close) * 100) or drop * 100",
                &[
                    "x = dividend_yield - bars[symbols=equity:SPY&calc=r = percent(close / first(close) * 100)].r",
                    "x = dividend_yield - bars[symbols=equity:SPY&calc=r = close / first(close)].r",
                ],
            ),
            // Rows.
            (
                "details",
                "x = first(beta)",
                "x: first needs rows in time order at 5: details has none",
                &[],
            ),
            (
                "quotes",
                "x = prev(last)",
                "x: prev needs rows in time order at 5: quotes has none",
                &[],
            ),
            (
                "calc",
                "x = quotes.last",
                "x: quotes is read by a row's symbol and calc rows name none at 5: read one symbol's, as quotes[symbols=equity:SPY]",
                &["x = quotes[symbols=equity:SPY].last"],
            ),
            (
                "bars",
                "x = avg(close / bars[symbols=equity:SPY].close)",
                "x: bars[symbols=equity:SPY].close is not alone in avg at 17: avg goes over that read's rows by its column alone, a sum in its brackets worked out there; for its latest row, name it in a sum of its own first",
                &[],
            ),
            // The text.
            (
                "details",
                "",
                "the text ends at 1: a sum is name = formula",
                &[],
            ),
            (
                "details",
                "x",
                "the text ends at 2: a sum is name = formula",
                &[],
            ),
            (
                "details",
                "X = 1",
                "X is no name at 1: a name is lowercase letters, digits and _, no digit first",
                &[],
            ),
            (
                "details",
                "1x = 1",
                "1x is no name at 1: a name is lowercase letters, digits and _, no digit first",
                &[],
            ),
            (
                "details",
                "not = 1",
                "not is no name at 1: it joins tests, so name the sum another word",
                &[],
            ),
            (
                "details",
                "x = 1; x = 2",
                "x is named twice at 8: a sum has one formula",
                &[],
            ),
            (
                "details",
                "x = ",
                "x: the text ends at 5: a number, a column, a name or a function stands here",
                &[],
            ),
            (
                "details",
                "é = 1",
                "unexpected `é` at 1: a sum is name = formula",
                &[],
            ),
            (
                "details",
                "x = 1 × 2",
                "unexpected `×` at 7: a sum ends at ; and a test for equal is ==",
                &[],
            ),
            (
                "details",
                "x = 2x",
                "x: 2x is no number at 5: write it as 1, 0.5 or 1e6",
                &["x = 1", "x = 0.5", "x = 1e6"],
            ),
            (
                "details",
                "x = 1e999",
                "x: 1e999 is no number at 5: write it as 1, 0.5 or 1e6",
                &["x = 1", "x = 0.5", "x = 1e6"],
            ),
            (
                "details",
                "x = 1 < 2 < 3",
                "x: a second < at 11: join two tests with and",
                &[],
            ),
            (
                "details",
                "x = (1",
                "x: the text ends at 7: a ( is closed by )",
                &[],
            ),
            (
                "details",
                "x = round(1)",
                "x: unexpected `)` at 12: it is round(x, digits)",
                &[],
            ),
            (
                "details",
                "x = round(1, 11)",
                "x: a whole number stands here at 14: 0 to 10, written out",
                &[],
            ),
            (
                "bars",
                "x = prev(close, 0)",
                "x: a whole number stands here at 17: 1 to 10000, written out",
                &[],
            ),
            (
                "details",
                "x = median(beta)",
                "x: median is no function at 5: there are abs, sqrt, ln, exp, floor, ceil, round, min, max, if, sum, avg, stdev, highest, lowest, first, last, count, prev, price, usd, shares, contracts, ratio, percent, number",
                &[],
            ),
            (
                "details",
                "x = quotes[symbols=equity:SPY",
                "x: a [ is open at 11: it is closed by ]",
                &[],
            ),
            (
                "details",
                "x = quotes[symbols].last",
                "x: `symbols` is no word of a read at 12: it is word=value, joined by &",
                &[],
            ),
            (
                "details",
                "x = bars[symbols=equity:SPY]",
                "x: the text ends at 29: a column follows the brackets, as ].close",
                &["x = bars[symbols=equity:SPY].close"],
            ),
            (
                "details",
                "é_ = bars[symbols=equity:SPY&calc=r = clos].r",
                "unexpected `é` at 1: a sum is name = formula",
                &[],
            ),
            (
                "details",
                "x = bars[symbols=equity:SPY&calc=r = clos].r",
                "x: r: clos is no column of bars at 38: it has symbol, start_dt, high, low, close, volume",
                &["x = bars[symbols=equity:SPY&calc=r = close].r"],
            ),
            (
                "bars",
                "x = close + bars[symbols=equity:SPY&calc=r = 2 * 3].r",
                "x: bars.r states no unit at 13: say what it counts, as price(bars[symbols=equity:SPY&calc=r = 2 * 3].r)",
                &["x = close + price(bars[symbols=equity:SPY&calc=r = 2 * 3].r)"],
            ),
            // A field states one unit, so what is read back off it has said which.
            (
                "details",
                "x = avg(fundamentals[symbols=equity:NVDA&calc=r = value * 2].r)",
                "x: fundamentals.r counts what its row says at 5: state one unit in its brackets, as usd(value)",
                &["x = avg(fundamentals[symbols=equity:NVDA&calc=r = usd(value) * 2].r)"],
            ),
        ];
        for (product, text, why, mended) in refused {
            let symbols = if *product == "calc" {
                ""
            } else {
                "equity:NVDA"
            };
            assert_eq!(
                unread(product, symbols, text),
                Err(format!("calc: {why}")),
                "{text}"
            );
            mends(text, why, mended);
            for mended in *mended {
                assert_eq!(unread(product, symbols, mended), Ok(()), "{mended}");
            }
        }
        assert_eq!(
            unread("details", "equity:NVDA,equity:AMD", "x = taji-gex.levels.net"),
            Err("calc: x: a read of several symbols whose rows name none at 5: read one symbol at a time".into())
        );

        // What only the rows show: a unit one carries, no time to order them,
        // a page the hub cut, a bare symbol of two classes.
        let cut = |product: &str| {
            let mut rows = held(product)?;
            if product == "bars" {
                (rows.schema_metadata_mut()).insert("cursor".to_owned(), "c".to_owned());
            }
            Some(rows)
        };
        let shared = batch(&[
            ("symbol", "", texts(&["ESZ26", "ESZ26"])),
            ("start_dt", "", days(&[1, 1])),
            ("close", "price", dec(&["1", "2"])),
        ]);
        let twice = |_: &str| Some(shared.clone());
        let on_rows = |kernel: Kernel<'_>, product: &str, symbols: &str, text: &str| {
            assert_eq!(unread(product, symbols, text), Ok(()), "{text}");
            let own = read(product, &[("symbols", symbols)]);
            let asked = parse_symbols(symbols).unwrap();
            let rows = answer_of(kernel, &own, &asked).unwrap();
            worked_of(kernel, text, &own, &rows, &asked)
        };
        let [whole, cut, twice]: [Kernel<'_>; 3] = [&held, &cut, &twice];
        let both = "equity:ESZ26,future:ESZ26";
        assert!(on_rows(cut, "bars", "equity:NVDA", "x = high - low").is_ok());
        assert!(on_rows(twice, "bars", both, "x = close * 2").is_ok());
        let paged =
            "bars was cut to a page at 5: a figure of its rows needs them all: narrow from and to";
        for (kernel, product, symbols, text, why, mended) in [
            (
                whole,
                "fundamentals",
                "equity:NVDA",
                "x = value + ratio(1)",
                "fundamentals.value counts usd and ratio(1) counts ratio at 11: + takes one unit",
                None,
            ),
            (
                whole,
                "fundamentals",
                "equity:TM",
                "x = value + usd(1)",
                "fundamentals.value counts jpy and usd(1) counts usd at 11: + takes one unit",
                None,
            ),
            (
                whole,
                "fundamentals",
                "equity:NVDA",
                "x = sum(value)",
                "fundamentals.value counts usd and ratio in one symbol's rows at 5: sum takes one unit",
                None,
            ),
            (
                whole,
                "fundamentals",
                "equity:TM",
                "x = price(value)",
                "fundamentals.value counts jpy at 11: number(value) drops its unit",
                Some("x = price(number(value))"),
            ),
            (
                whole,
                "details",
                "equity:NVDA",
                "x = fundamentals.value",
                "fundamentals has 2 rows of equity:NVDA at 5: no time tells which comes last",
                None,
            ),
            (
                whole,
                "taji.ladder",
                "equity:NVDA",
                "x = last(size)",
                "taji.ladder has 2 rows of equity:NVDA at 5: no time tells which comes last",
                None,
            ),
            (cut, "bars", "equity:NVDA", "x = avg(close)", paged, None),
            (cut, "bars", "equity:NVDA", "x = prev(close)", paged, None),
            (cut, "bars", "equity:NVDA", "x = count(close)", paged, None),
            (
                cut,
                "details",
                "equity:NVDA",
                "x = bars[symbols=equity:NVDA].close",
                paged,
                None,
            ),
            (
                twice,
                "bars",
                both,
                "x = sum(close)",
                "ESZ26 is equity:ESZ26 and future:ESZ26 in one read at 5: read them apart",
                None,
            ),
        ] {
            let refused = on_rows(kernel, product, symbols, text).unwrap_err();
            assert_eq!(refused, format!("calc: x: {why}"), "{text}");
            mends(text, why, mended.as_slice());
            if let Some(mended) = mended {
                assert!(
                    on_rows(kernel, product, symbols, mended).is_ok(),
                    "{mended}"
                );
            }
        }

        // The items a read names, where its rows tell them apart.
        let asked = parse_symbols(both).unwrap();
        let of = |asked| Rows {
            batch: &shared,
            asked,
        };
        assert_eq!(items(of(&asked[1..])).unwrap(), ["future:ESZ26"]);
        assert!(items(of(&asked)).is_err());
        let details = held("details").unwrap();
        let batch = &details;
        let named = items(Rows { batch, asked: &[] }).unwrap();
        assert_eq!(named, ["equity:NVDA", "equity:AMD"]);
    }

    #[test]
    fn past_a_cap_is_refused_by_name() {
        let refused = |text: &str| Calc::parse(text).map(|_| ()).unwrap_err();
        let long = format!("x = 1{}", " ".repeat(1_995));
        assert!(Calc::parse(&long).is_ok());
        assert_eq!(
            refused(&format!("{long} ")),
            "calc: 2001 characters, 2000 at most"
        );

        let sums = |n: usize| {
            let sums = (0..n).map(|i| format!("x{i} = 1"));
            sums.collect::<Vec<_>>().join(";")
        };
        assert!(Calc::parse(&sums(16)).is_ok());
        assert!(refused(&sums(17)).contains("x16 is a sum too many at"));

        // The same read again is no other, and one inside brackets counts.
        let reads = |n: usize| {
            let reads = (0..n).map(|i| format!("p{i}.a + p{i}.b"));
            reads.collect::<Vec<_>>().join(" + ")
        };
        assert_eq!(
            Calc::parse(&format!("x = {}", reads(8)))
                .unwrap()
                .reads()
                .len(),
            8
        );
        assert!(refused(&format!("x = {}", reads(9))).contains("p8 is a read too many at"));
        let inside = format!("x = q[calc=y = {}].y", reads(8));
        assert!(refused(&inside).contains("8 other reads at most"));

        let deep = "x = a[calc=y = b[calc=z = 1].z].y";
        assert!(Calc::parse(deep).is_ok());
        let deeper = "x = a[calc=y = b[calc=z = c[d=1].e].z].y";
        assert_eq!(
            refused(deeper),
            "calc: x: y: z: brackets too deep at 28: 2 deep at most"
        );

        for (open, close) in [("(", ")"), ("-", ""), ("abs(", ")"), ("2 ^ ", "")] {
            let nest = |n: usize| format!("x = {}1{}", open.repeat(n), close.repeat(n));
            assert!(Calc::parse(&nest(32)).is_ok(), "{open}");
            assert!(refused(&nest(33)).contains("32 levels at most"), "{open}");
        }
        // A long sum is no deep one.
        let long = Calc::parse(&format!("x = 1{}", " + 1".repeat(400))).unwrap();

        // Its steps by the rows it reads, before a figure is worked out.
        let rows = |n: usize| {
            let options = RecordBatchOptions::new().with_row_count(Some(n));
            RecordBatch::try_new_with_options(Arc::new(Schema::empty()), Vec::new(), &options)
        };
        let over = |n: usize| {
            let (batch, asked) = (rows(n).unwrap(), &[][..]);
            let rows = Rows {
                batch: &batch,
                asked,
            };
            long.apply(&read("calc", &[]), rows, &[]).map(|_| ())
        };
        assert_eq!(over(10), Ok(()));
        assert_eq!(
            over(12_485).unwrap_err(),
            "calc: 801 steps over 12485 rows is too much for one ask at 1: ask for fewer symbols or rows"
        );
    }

    /// A column a product's order is read from is one its schema holds.
    #[test]
    fn the_core_products_rows_that_follow_time() {
        let clock = |of: DataProduct, words: &[(&str, &str)]| {
            let schema = taji_trading::hub::answer_schema(of).unwrap();
            read(of.wire(), words).clock(&schema).first().copied()
        };
        let ordered = (DataProduct::ALL.into_iter())
            .filter_map(|of| Some((of.wire(), clock(of, &[])?)))
            .collect::<BTreeMap<_, _>>();
        let want = [
            ("bars", "start_dt"),
            ("trades", "ts_event"),
            ("option_flow", "ts_event"),
            ("imbalance", "ts_event"),
            ("status", "ts_event"),
            ("index_daily", "ts_utc"),
            ("earnings", "report_date"),
            ("corporate_actions", "ex_date"),
            ("ratings", "knowable_utc"),
        ];
        assert_eq!(ordered, want.into());
        for of in [DataProduct::Economic, DataProduct::Ipos] {
            assert_eq!(clock(of, &[]), None);
        }
        assert_eq!(clock(DataProduct::Quotes, &[("from", "1")]), Some("ts"));
        assert_eq!(clock(DataProduct::Quotes, &[("from", "")]), None);
    }

    /// Texts near the language: its own words in any order, and any text.
    fn text() -> impl Strategy<Value = String> {
        let words = prop::sample::select(vec![
            "x = ",
            "y = ",
            "; ",
            "1",
            "0",
            "2.5",
            "1e308",
            "3%",
            "close",
            "volume",
            "beta",
            "x",
            "price",
            "value",
            "nope",
            "quotes.last",
            "bars[symbols=equity:SPY].close",
            "bars[symbols=equity:SPY&limit=3&calc=r = ",
            "].r",
            "taji-gex.levels.net",
            "[",
            "]",
            "&",
            "=",
            ".",
            ",",
            " + ",
            " - ",
            "-",
            " * ",
            " / ",
            " ^ ",
            " < ",
            " == ",
            " and ",
            " or ",
            "not ",
            "(",
            ")",
            "if(",
            "sum(",
            "stdev(",
            "first(",
            "prev(",
            "count(",
            "round(",
            "min(",
            "ln(",
            "usd(",
            "number(",
            " ",
            "é",
            "\u{0}",
        ]);
        prop_oneof![
            4 => prop::collection::vec(words, 0..24).prop_map(|words| words.concat()),
            4 => formula().prop_map(|formula| format!("x = {formula}")),
            1 => any::<String>(),
        ]
    }

    /// A formula that parses, and may be of any units.
    fn formula() -> impl Strategy<Value = String> {
        let leaf = prop::sample::select(vec![
            "0",
            "1",
            "1e308",
            "3%",
            "close",
            "volume",
            "quotes.last",
            "value",
            "bars[symbols=equity:SPY].close",
            "bars[symbols=equity:SPY,equity:NVDA&calc=r = close / prev(close)].r",
        ]);
        leaf.prop_map(str::to_owned)
            .prop_recursive(5, 32, 3, |part| {
                let sign = prop::sample::select(vec!["+", "-", "*", "/", "^"]);
                let of = prop::sample::select(vec![
                    "abs", "ln", "exp", "sqrt", "floor", "number", "ratio", "sum", "avg", "stdev",
                    "highest", "first", "last", "count", "prev",
                ]);
                prop_oneof![
                    (part.clone(), sign, part.clone())
                        .prop_map(|(a, sign, b)| format!("({a} {sign} {b})")),
                    (of, part.clone()).prop_map(|(of, a)| format!("{of}({a})")),
                    (part.clone(), part.clone(), part.clone())
                        .prop_map(|(a, b, c)| format!("if({a} < {b}, {c}, {a})")),
                    part.prop_map(|a| format!("round(-{a}, 3)")),
                ]
            })
    }

    proptest! {
        /// Read, judged and worked out, no text panics; and what the check
        /// takes is refused after only for what the rows show.
        #[test]
        fn no_text_panics(text in text()) {
            for (product, symbols) in [
                ("bars", "equity:NVDA,equity:SPY"),
                ("details", "equity:NVDA"),
                ("fundamentals", "equity:NVDA,equity:TM"),
                ("calc", ""),
            ] {
                match got(product, symbols, &text) {
                    Ok(rows) => {
                        let sums = Calc::parse(&text).unwrap().sums;
                        for sum in sums {
                            let figures = figures(&rows, &sum.name);
                            prop_assert!(figures.iter().flatten().all(|v| v.is_finite()));
                        }
                    }
                    Err(why) => prop_assert!(why.starts_with("calc: "), "{}", why),
                }
            }
        }
    }

    const ALL: &str = "equity:NVDA,equity:AMD,equity:SPY";
    const TICKERS: [&str; 3] = ["NVDA", "AMD", "SPY"];
    const COLUMNS: [(&str, &str); 5] = [
        ("close", "price"),
        ("cap", "usd"),
        ("volume", "shares"),
        ("change", "percent"),
        ("beta", "ratio"),
    ];

    /// A ticker, a day no other row is of, and a value a column.
    type Row = (usize, i64, Vec<Option<i64>>);

    fn rows(most: usize) -> impl Strategy<Value = Vec<Row>> {
        let value = prop::option::weighted(0.9, -40..40_i64);
        let row = (
            0..TICKERS.len(),
            prop::collection::vec(value, COLUMNS.len()),
        );
        prop::collection::vec(row, 0..most).prop_map(|rows| {
            let days = (0..11).map(|i| i * 7 % 11);
            let rows = days.zip(rows).map(|(day, (of, row))| (of, day, row));
            rows.collect()
        })
    }

    /// `bars` of every row and `quotes` of each ticker's first; `restated`, a
    /// percent column holds the ratios it is.
    fn random(product: &str, [bars, quotes]: [&[Row]; 2], restated: bool) -> Option<RecordBatch> {
        let mut seen = BTreeSet::new();
        let rows: Vec<&Row> = match product {
            "bars" => bars.iter().collect(),
            "quotes" => quotes.iter().filter(|row| seen.insert(row.0)).collect(),
            _ => return None,
        };
        let tickers = rows.iter().map(|row| TICKERS[row.0]).collect::<Vec<_>>();
        let mut columns = vec![
            ("symbol", "", texts(&tickers)),
            (
                "start_dt",
                "",
                days(&rows.iter().map(|row| row.1).collect::<Vec<_>>()),
            ),
        ];
        for (i, (name, unit)) in COLUMNS.into_iter().enumerate() {
            let (unit, scale) = match unit {
                "percent" if restated => ("ratio", 3),
                unit => (unit, 1),
            };
            let values = rows.iter().map(|row| row.2[i]);
            let values = values.map(|v| v.map(|v| rust_decimal::Decimal::new(v, scale)));
            columns.push((name, unit, Arc::new(dec_array(values))));
        }
        Some(batch(&columns))
    }

    /// The choices a formula is built off, each its first once they run out.
    struct Dice<'a>(std::slice::Iter<'a, u8>);

    impl Dice<'_> {
        fn roll(&mut self, sides: usize) -> usize {
            self.0.next().map_or(0, |byte| usize::from(*byte) % sides)
        }

        fn of<'t>(&mut self, all: &[&'t str]) -> &'t str {
            all[self.roll(all.len())]
        }
    }

    /// A formula that mostly counts [`COLUMNS`]' `kind`, 3 a percent or a ratio
    /// and 4 a plain number.
    fn mixed(d: &mut Dice<'_>, kind: usize) -> String {
        const OVERS: [&str; 5] = ["sum", "avg", "highest", "lowest", "stdev"];
        let kind = if d.roll(32) == 31 { d.roll(5) } else { kind };
        match d.roll(16) {
            0..=5 => {
                let column = match kind {
                    3 => d.of(&["change", "beta", "change", "beta", "5%", "ratio(0.5)"]),
                    4 => d.of(&["2", "0.5", "3"]),
                    kind => COLUMNS[kind].0,
                };
                if !COLUMNS.iter().any(|(name, _)| *name == column) {
                    return column.to_owned();
                }
                let bars = format!("bars[symbols={ALL}");
                match d.roll(8) {
                    0 | 1 => column.to_owned(),
                    2 => format!("quotes.{column}"),
                    3 | 4 => format!("{}(quotes.{column})", d.of(&OVERS)),
                    5 => format!("{bars}].{column}"),
                    6 => format!("{}({bars}].{column})", d.of(&["first", "last", "prev"])),
                    _ => format!("{}({bars}&calc=r = {}].r)", d.of(&OVERS), mixed(d, kind)),
                }
            }
            6 => format!(
                "({} {} {})",
                mixed(d, kind),
                d.of(&["+", "-"]),
                mixed(d, kind)
            ),
            7 => format!(
                "{}({}, {})",
                d.of(&["min", "max"]),
                mixed(d, kind),
                mixed(d, kind)
            ),
            8..=10 => {
                let of = d.roll(5);
                let test = [mixed(d, of), d.of(&["<", ">=", "=="]).into(), mixed(d, of)].concat();
                format!("if({test}, {}, {})", mixed(d, kind), mixed(d, kind))
            }
            11 => {
                let [a, b] = [[kind, 3], [3, kind], [kind, 4], [4, kind]][d.roll(4)];
                format!("({} * {})", mixed(d, a), mixed(d, b))
            }
            12 => format!("({} / {})", mixed(d, kind), mixed(d, 4)),
            13 => format!("{}({})", d.of(&OVERS), mixed(d, kind)),
            14 => {
                let of = d.roll(5);
                let (a, sign, b) = [
                    (1, "/", 2),
                    (0, "*", 2),
                    (1, "/", 0),
                    (of, "/", of),
                    (4, "+", 4),
                ][kind];
                format!("({} {sign} {})", mixed(d, a), mixed(d, b))
            }
            _ => format!("prev({}, {})", mixed(d, kind), d.of(&["1", "2"])),
        }
    }

    /// `x` in the unit its field states, a percent as the ratio it is.
    fn stated(rows: &RecordBatch) -> (Vec<Option<f64>>, String) {
        let (mut figures, unit) = (figures(rows, "x"), unit(rows, "x"));
        if unit != "percent" {
            return (figures, unit);
        }
        figures.iter_mut().flatten().for_each(|v| *v /= 100.0);
        (figures, "ratio".into())
    }

    fn alike(a: &[Option<f64>], b: &[Option<f64>]) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0);
        let pairs = || a.iter().zip(b);
        a.len() == b.len()
            && pairs().all(|(a, b)| a.is_some() == b.is_some())
            && pairs().all(|(a, b)| a.zip(*b).is_none_or(|(a, b)| near(a, b)))
    }

    proptest! {
        /// A percent is the ratio it is wherever it stands: with every percent
        /// column restated so, each figure is the same in the unit its field
        /// states, and what is refused is too, but for a plain number beside one.
        #[test]
        fn a_percent_restated_as_a_ratio_changes_no_figure(
            bars in rows(9),
            quotes in rows(3),
            dice in prop::collection::vec(any::<u8>(), 0..60),
        ) {
            let text = format!("x = {}", mixed(&mut Dice(dice.iter()), 3));
            let [percent, ratio] = [false, true].map(|restated| {
                let kernel = |product: &str| random(product, [&bars, &quotes], restated);
                got_of(&kernel, "bars", ALL, &text).map(|rows| stated(&rows))
            });
            match (percent, ratio) {
                (Ok((a, unit)), Ok((b, other))) => {
                    prop_assert_eq!(unit, other, "{}", text);
                    prop_assert!(alike(&a, &b), "{}: {:?}, {:?}", text, a, b);
                }
                (Err(why), Ok(_)) => prop_assert!(why.contains("is a plain number"), "{}", why),
                (percent, ratio) => prop_assert!(percent.is_err(), "{}: {:?}", text, ratio),
            }
        }

        /// A symbol's figures are its own: another's rows, there or not, change none.
        #[test]
        fn another_symbols_rows_change_no_figure(
            bars in rows(9),
            quotes in rows(3),
            dice in prop::collection::vec(any::<u8>(), 0..60),
            gone in 0..TICKERS.len(),
            of in 1..4_u8,
        ) {
            let text = format!("x = {}", mixed(&mut Dice(dice.iter()), 3));
            let [whole, without] = [0, of].map(|of| {
                let less = |rows: &[Row], bit| {
                    let kept = rows.iter().filter(|row| of & bit == 0 || row.0 != gone);
                    kept.cloned().collect::<Vec<_>>()
                };
                let (bars, quotes) = (less(&bars, 1), less(&quotes, 2));
                let kernel = |product: &str| random(product, [&bars, &quotes], false);
                let rows = got_of(&kernel, "bars", ALL, &text).ok()?;
                let figures = figures(&rows, "x").into_iter();
                let kept = figures.zip(rows["symbol"].as_string::<i32>());
                let kept = kept.filter(|(_, of)| *of != Some(TICKERS[gone]));
                Some((kept.map(|(v, _)| v).collect::<Vec<_>>(), unit(&rows, "x")))
            });
            prop_assert_eq!(whole.is_some(), without.is_some(), "{}", text);
            if let Some(((a, unit), (b, other))) = whole.zip(without) {
                prop_assert_eq!(unit, other, "{}", text);
                prop_assert!(alike(&a, &b), "{}: {:?}, {:?}", text, a, b);
            }
        }
    }
}
