//! The word `calc` on a `GET /get/<product>`, and `get/calc`, a product of one
//! row holding nothing but its sums ([`crate::calc`]). Its names, columns and
//! units are judged before anything is read. Every read under it is then made
//! as a caller would make it alone, through the route's own path, each once,
//! those that wait on no other at the same time, as of the asking read's `at`
//! or before: a sum sees nothing that read could not. The answer names every
//! read's provider, and carries every read's marks.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use arrow::array::{Array, AsArray, RecordBatch, RecordBatchOptions};
use arrow::datatypes::{DataType, Int64Type, Schema, SchemaRef};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass, ReadError, Subject, parse_item, parse_symbols};

use super::data::{
    ARROW, DATED, DELAY_S, Words, asked_product, bad_ask, fetch_instant, needs, not_a_product,
    read_refusal, with_metadata,
};
use super::{Code, DataOrigin, Reply, Served};
use crate::calc::{self, Calc, Read, Rows};

/// The word, and the product of nothing else.
pub(crate) const CALC: &str = "calc";

/// `GET /get/<product>?<query>` of one product with no sum in its query,
/// marked and stamped.
pub(super) type One<'a> = &'a (dyn Fn(&str, &str) -> Reply + Sync);

/// `GET /get/<word>?<query>`, its sums worked out; `None` where it asks none.
pub(super) fn read(word: &str, query: &str, one: One<'_>) -> Option<Reply> {
    if word != CALC && !asks(query) {
        return None;
    }
    let made = Asked::of(word, query).and_then(|asked| {
        asked.judged(None)?;
        let reading = Reading {
            one,
            made: Mutex::default(),
        };
        reading.read(&asked)
    });
    Some(made.map_or_else(|refused| refused, Made::reply))
}

/// Whether `query` asks a sum.
fn asks(query: &str) -> bool {
    Words::new(query).field(CALC).is_some()
}

/// A read, its `calc` taken out of its words.
#[derive(Clone)]
pub(super) struct Asked {
    /// Its product, and its words unescaped but `calc`.
    read: Read,
    sums: Option<Calc>,
}

impl Asked {
    /// `GET /get/<word>?<query>`.
    ///
    /// # Errors
    /// 400: a `calc` twice, one off the language, or an `at` that is no instant.
    pub(super) fn of(word: &str, query: &str) -> Result<Self, Reply> {
        Self::as_of(None, word, query)
    }

    /// [`Self::of`] under a read as of `at`: at that instant where it names none,
    /// or names that one's day, which two products may start hours apart.
    fn as_of(at: Option<i64>, word: &str, query: &str) -> Result<Self, Reply> {
        let words = Words::new(query);
        let (calcs, words): (Vec<_>, Vec<_>) = (words.pairs())
            .map(|(word, value)| (word.to_owned(), value.to_owned()))
            .partition(|(word, _)| word == CALC);
        let mut calcs = (calcs.into_iter().map(|(_, text)| text)).filter(|text| !text.is_empty());
        let text = calcs.next();
        if calcs.next().is_some() {
            return Err(bad_ask("calc is there twice: join its sums with ;"));
        }
        let sums = (text.map(|text| Calc::parse(&text)).transpose()).map_err(bad_ask)?;
        let asked = Self {
            read: Read {
                product: word.to_owned(),
                words: Some(words),
            },
            sums,
        };
        let own = asked.at()?;
        let same_day = asked.word("at").is_some_and(|day| {
            let starts = [true, false].map(|utc| fetch_instant("at", &json!(day), utc));
            starts.into_iter().flatten().any(|start| start == at)
        });
        Ok(asked.held_to(own.filter(|_| !same_day).or(at)))
    }

    /// As of `at`, in seconds.
    fn held_to(mut self, at: Option<i64>) -> Self {
        if let Some(at) = at {
            let words = self.read.words.get_or_insert_default();
            words.retain(|(word, _)| word != "at");
            words.push(("at".to_owned(), at.to_string()));
        }
        self
    }

    /// `product` named bare, of `symbols`.
    fn bare(product: &str, symbols: String) -> Self {
        Self {
            read: Read {
                product: product.to_owned(),
                words: Some(vec![("symbols".to_owned(), symbols)]),
            },
            sums: None,
        }
    }

    pub(super) fn product(&self) -> &str {
        &self.read.product
    }

    fn words(&self) -> &[(String, String)] {
        self.read.words.as_deref().unwrap_or_default()
    }

    /// A word's value; an empty one is an absent one.
    pub(super) fn word(&self, name: &str) -> Option<&str> {
        (self.words().iter().find(|(word, _)| word == name))
            .map(|(_, value)| value.as_str())
            .filter(|value| !value.is_empty())
    }

    fn query(&self) -> String {
        query_of(self.words())
    }

    /// Its instant, a day read as its own product's words read one.
    fn at(&self) -> Result<Option<i64>, Reply> {
        let dated = asked_product(self.product()).is_some_and(|of| DATED.contains(&of));
        match self.word("at").filter(|_| dated) {
            Some(day) => fetch_instant("at", &json!(day), true),
            None => Words::new(&self.query()).seconds("at"),
        }
    }

    /// The items its `symbols` name; none where they do not parse, which the
    /// read refuses.
    fn symbols(&self) -> Vec<Subject> {
        (self.word("symbols").map(parse_symbols))
            .and_then(Result::ok)
            .unwrap_or_default()
    }

    /// The class of a row that names its symbol without one.
    fn class(&self) -> InstrumentClass {
        let stated = self.word("class").and_then(InstrumentClass::of_wire);
        // An index's members are stocks.
        if stated.is_none() && self.product() == DataProduct::Constituents.wire() {
            return InstrumentClass::Equity;
        }
        let classes = self
            .symbols()
            .iter()
            .map(Subject::class)
            .collect::<Vec<_>>();
        let one = (classes.first().copied().flatten())
            .filter(|one| classes.iter().all(|class| *class == Some(*one)));
        stated.or(one).unwrap_or(InstrumentClass::Equity)
    }

    /// The other reads its sums name, in [`Calc::reads`]' order, each as of
    /// its own instant or this read's: `None` for a product named bare.
    fn others(&self) -> Result<Vec<(&Read, Option<Self>)>, Reply> {
        let at = self.at()?;
        (self.sums.iter().flat_map(Calc::reads))
            .map(|read| {
                let words = read.words.as_deref();
                let under = |words| Self::as_of(at, &read.product, &query_of(words));
                Ok((read, words.map(under).transpose()?))
            })
            .collect()
    }

    /// Refuses, nothing read, what no row could mend: the sums' names, columns
    /// and units, a word no sum stands beside, and an instant past `under`,
    /// the one it is read for. Answers the columns the read answers.
    fn judged(&self, under: Option<i64>) -> Result<Option<SchemaRef>, Reply> {
        let product = self.product();
        let at = self.at()?;
        if let (Some(to), Some(at)) = (at, under)
            && to > at
        {
            let reason = format!("calc: {product}[…] names at {to}, after the {at} it is read for");
            return Err(read_refusal(ReadError::Lookahead { at, to, reason }));
        }
        if self.word("cursor").is_some() {
            return Err(bad_ask(
                "calc: a cursor's page is part of a read: narrow from and to for its sums",
            ));
        }
        if product == DataProduct::Search.wire() && self.word("search").is_none() {
            return Err(bad_ask(
                "calc: get/search with no search answers a list, no rows a sum works on",
            ));
        }
        if product == CALC {
            let other = |(word, value): &&(String, String)| word != "at" && !value.is_empty();
            if let Some((word, _)) = self.words().iter().find(other) {
                return Err(bad_ask(format!("get/calc takes calc and at, not {word}")));
            }
            if self.sums.is_none() {
                return Err(needs(CALC, CALC));
            }
        }
        let Some(sums) = &self.sums else {
            return Ok(schema(&self.read));
        };
        let schema = sums.check(&self.read, &schema).map_err(bad_ask)?;
        for (_, other) in self.others()? {
            if let Some(other) = other {
                other.judged(at)?;
            }
        }
        Ok(Some(schema))
    }

    /// Every read made to answer it, each once with no sum of its own and this
    /// one's first. `get/calc` reads nothing itself. A product named bare is
    /// read for this read's `symbols`, empty where its rows alone will say.
    pub(super) fn each(&self) -> Result<Vec<Self>, Reply> {
        let own = (self.product() != CALC).then(|| Self {
            read: self.read.clone(),
            sums: None,
        });
        let under = self.under()?.into_iter().flat_map(|(_, reads)| reads);
        let mut seen = HashSet::new();
        Ok((own.into_iter().chain(under))
            .filter(|read| seen.insert(read.key()))
            .collect())
    }

    /// [`Self::each`] of the other reads, by the sum that first names each.
    fn under(&self) -> Result<Vec<(String, Vec<Self>)>, Reply> {
        let at = self.at()?;
        let namers = self.sums.iter().flat_map(Calc::namers);
        (self.others()?.into_iter().zip(namers))
            .map(|((read, other), name)| {
                let reads = match other {
                    Some(other) => other.each()?,
                    None => {
                        let symbols = self.word("symbols").unwrap_or_default().to_owned();
                        vec![Self::bare(&read.product, symbols).held_to(at)]
                    }
                };
                Ok((name.to_owned(), reads))
            })
            .collect()
    }

    /// The same for the same read, whatever order its words are in and however
    /// it spells its instant.
    fn key(&self) -> String {
        let at = self.at().ok().flatten();
        let mut words = (self.words().iter())
            .filter(|(word, value)| !value.is_empty() && (word != "at" || at.is_none()))
            .map(|(word, value)| format!("{word}={}", escaped(value)))
            .chain(at.map(|at| format!("at={at}")))
            .collect::<Vec<_>>();
        words.sort_unstable();
        format!("{}?{}", self.product(), words.join("&"))
    }
}

/// How many reads `GET <path>` makes: a sum's each count as one asked alone.
pub(super) fn count(path: &str) -> u32 {
    let (route, query) = path.split_once('?').unwrap_or((path, ""));
    let reads = (route.strip_prefix("/get/").filter(|_| asks(query)))
        .and_then(|word| Asked::of(word, query).ok()?.each().ok())
        .map_or(1, |reads| reads.len().max(1));
    u32::try_from(reads).unwrap_or(u32::MAX)
}

/// Why no read of `query`, `word`'s with a sum in it, is ever answered, or that
/// a sum takes a served column's name, which sum and where in its text; else the columns it answers, `None` where a
/// plugin's product under it is not here to say. The words of the read itself
/// are not judged, nor of a plugin's product.
///
/// # Errors
/// That sentence.
pub(super) fn never(word: &str, query: &str, now: i64) -> Result<Option<SchemaRef>, String> {
    let asked = Asked::of(word, query).map_err(|refused| reason(&refused))?;
    let absent =
        |read: &Asked| read.product().contains('.') && asked_product(read.product()).is_none();
    if (asked.each().map_err(|refused| reason(&refused))?.iter()).any(absent) {
        return Ok(None);
    }
    let answered = asked.judged(None).map_err(|refused| reason(&refused))?;
    if let Some(sums) = &asked.sums {
        sums.taken(&asked.read, &schema)?;
    }
    for (name, reads) in asked.under().map_err(|refused| reason(&refused))? {
        for mut read in reads {
            // One may be linked later.
            (read.read.words.iter_mut())
                .for_each(|words| words.retain(|(word, _)| word != "provider"));
            // Its symbols are its rows' to name.
            let unsaid = read.word("symbols").is_none()
                && read.words().iter().any(|(word, _)| word == "symbols");
            let judged =
                asked_product(read.product()).filter(|_| !read.product().contains('.') && !unsaid);
            if let Some(refused) =
                judged.and_then(|of| super::data::refusal(of, &read.query(), now))
            {
                return Err(format!("calc: {name}: {}", reason(&refused)));
            }
        }
    }
    Ok(answered)
}

fn reason(refused: &Reply) -> String {
    let body: Value = serde_json::from_slice(&refused.body).unwrap_or_default();
    body["reason"].as_str().unwrap_or_default().to_owned()
}

/// Each read under `product`'s `words`: the sum that first makes it, its
/// product and its words. None where there is no sum or one is refused.
pub(crate) fn under(
    product: &str,
    words: &BTreeMap<String, String>,
) -> Vec<(String, String, BTreeMap<String, String>)> {
    let words = (words.iter()).map(|(word, value)| (word.clone(), value.clone()));
    let asked = Asked::of(product, &query_of(&words.collect::<Vec<_>>()));
    let under = asked.and_then(|asked| asked.under()).unwrap_or_default();
    (under.into_iter())
        .flat_map(|(name, reads)| {
            reads.into_iter().map(move |Asked { read, .. }| {
                let words = read.words.into_iter().flatten().collect();
                (name.clone(), read.product, words)
            })
        })
        .collect()
}

fn escaped(value: &str) -> impl std::fmt::Display {
    utf8_percent_encode(value, NON_ALPHANUMERIC)
}

fn query_of(words: &[(String, String)]) -> String {
    (words.iter())
        .map(|(word, value)| format!("{word}={}", escaped(value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// The columns `read` answers before its own sums; `None` for no product.
fn schema(read: &Read) -> Option<SchemaRef> {
    if read.product == CALC {
        return Some(Arc::new(Schema::empty()));
    }
    let query = query_of(read.words.as_deref().unwrap_or_default());
    super::data::answered_schema(asked_product(&read.product)?, &Words::new(&query))
}

/// One read made: its rows, and what the answer says of it.
#[derive(Clone)]
struct Made {
    batch: RecordBatch,
    /// The items it was asked for, and those its rows name besides.
    asked: Vec<Subject>,
    /// Each read's `provider` by item, its own first.
    providers: serde_json::Map<String, Value>,
    /// The items whose price moves a read under a sum.
    follows: Vec<String>,
    /// Why the rows of a feed that ended are its last.
    lapsed: Option<String>,
    served: Vec<Served>,
    data_origin: Vec<DataOrigin>,
}

impl Made {
    fn of(batch: RecordBatch, asked: Vec<Subject>) -> Self {
        let schema = batch.schema();
        let said = |name: &str| schema.metadata().get(name);
        let providers = said("provider").map_or_else(serde_json::Map::new, |said| {
            match serde_json::from_str(said) {
                Ok(Value::Object(by)) => by,
                // A live read's one provider, of every item.
                _ => (asked.iter())
                    .map(|item| (item.to_string(), json!(said)))
                    .collect(),
            }
        });
        Self {
            providers,
            lapsed: said("lapsed").cloned(),
            batch,
            asked,
            follows: Vec::new(),
            served: Vec::new(),
            data_origin: Vec::new(),
        }
    }

    fn rows(&self) -> Rows<'_> {
        Rows {
            batch: &self.batch,
            asked: &self.asked,
        }
    }

    /// The items its rows are of, a row's bare symbol of the class `asked`'s
    /// are.
    fn named(&mut self, asked: &Asked) -> Result<Vec<Subject>, Reply> {
        let names = calc::items(self.rows()).map_err(|why| bad_ask(format!("calc: {why}")))?;
        let class = asked.class().wire();
        let items = (names.iter())
            .filter_map(|name| {
                (parse_item(name).ok()).or_else(|| parse_item(&format!("{class}:{name}")).ok())
            })
            .collect::<Vec<_>>();
        for item in &items {
            if !self.asked.contains(item) {
                self.asked.push(item.clone());
            }
        }
        Ok(items)
    }

    /// What its answer says is wrong with its rows, [`WARNS`], and by item how
    /// many seconds late a row says it is, null where it does not say.
    fn warns(&self) -> Vec<(&'static str, Value)> {
        let schema = self.batch.schema();
        let said = |key| Some((key, serde_json::from_str(schema.metadata().get(key)?).ok()?));
        let mut warns = WARNS.into_iter().filter_map(said).collect::<Vec<_>>();
        let column = |name: &str| self.batch.column_by_name(name);
        let delayed = column("delayed").and_then(|c| c.as_boolean_opt());
        if let (Some(delayed), Ok(names)) = (delayed, calc::named(self.rows())) {
            // One product serves it in 32 bits, another in 64.
            let by = column(DELAY_S).and_then(|c| arrow::compute::cast(c, &DataType::Int64).ok());
            let by = by.as_ref().map(|c| c.as_primitive::<Int64Type>());
            let late = (names.into_iter().zip(delayed).enumerate())
                .filter(|(_, (_, delayed))| *delayed == Some(true))
                .filter_map(|(row, (name, _))| {
                    let by = by.filter(|by| by.is_valid(row)).map(|by| by.value(row));
                    Some((name?, json!(by)))
                })
                .collect::<serde_json::Map<_, _>>();
            if !late.is_empty() {
                warns.push((DELAY_S, Value::Object(late)));
            }
        }
        warns
    }

    /// `other`, a read under this one's sums, named beside it.
    fn over(&mut self, other: Self) {
        for (key, theirs) in other.warns() {
            let ours = self.batch.schema();
            let ours = ours
                .metadata()
                .get(key)
                .and_then(|said| serde_json::from_str(said).ok());
            let said = both(ours.unwrap_or_default(), theirs);
            (self.batch.schema_metadata_mut()).insert(key.to_owned(), said.to_string());
        }
        for (item, theirs) in other.providers {
            let mut all = Vec::new();
            for said in [self.providers.remove(&item), Some(theirs)]
                .into_iter()
                .flatten()
            {
                match said {
                    Value::Array(said) => all.extend(said),
                    one => all.push(one),
                }
            }
            let mut seen = HashSet::new();
            all.retain(|one| seen.insert(one.to_string()));
            if all.len() > 1 {
                all.retain(|one| !one.is_null());
            }
            let one = (all.len() == 1).then(|| all.remove(0));
            self.providers
                .insert(item, one.unwrap_or(Value::Array(all)));
        }
        for item in other.follows {
            if !self.follows.contains(&item) {
                self.follows.push(item);
            }
        }
        self.lapsed = self.lapsed.take().or(other.lapsed);
        for served in other.served {
            if !self.served.contains(&served) {
                self.served.push(served);
            }
        }
        for origin in other.data_origin {
            if !self.data_origin.contains(&origin) {
                self.data_origin.push(origin);
            }
        }
    }

    fn reply(self) -> Reply {
        let mut said = HashMap::new();
        if !self.providers.is_empty() {
            said.insert(
                "provider".to_owned(),
                Value::Object(self.providers).to_string(),
            );
        }
        if !self.follows.is_empty() {
            said.insert("follows".to_owned(), json!(self.follows).to_string());
        }
        said.extend(self.lapsed.map(|why| ("lapsed".to_owned(), why)));
        Reply {
            served: self.served,
            data_origin: self.data_origin,
            ..super::data::ipc_reply(&with_metadata(self.batch, said))
        }
    }
}

type Slot = Arc<OnceLock<Result<Made, Reply>>>;

/// The reads one answer makes, each once.
struct Reading<'a> {
    one: One<'a>,
    made: Mutex<HashMap<String, Slot>>,
}

impl Reading<'_> {
    /// `asked`'s answer, its sums worked out.
    ///
    /// # Errors
    /// The refusal of its own read, else of the first read under it refused,
    /// else of its sums.
    fn read(&self, asked: &Asked) -> Result<Made, Reply> {
        let Some(sums) = &asked.sums else {
            return self.plain(asked);
        };
        let (at, others) = (asked.at()?, asked.others()?);
        let (own, bracketed) = std::thread::scope(|scope| {
            let bracketed = (others.iter())
                .map(|(_, other)| other.as_ref())
                .map(|other| other.map(|other| scope.spawn(move || self.read(other))))
                .collect::<Vec<_>>();
            let own = self.plain(asked);
            let made = (bracketed.into_iter()).map(|read| {
                read.map(|read| read.join().expect("a read answers"))
                    .transpose()
            });
            (own, made.collect::<Vec<_>>())
        });
        let mut own = own?;
        let bracketed = bracketed.into_iter().collect::<Result<Vec<_>, _>>()?;
        let by_symbol = |((read, _), made): (&(&Read, _), &Option<Made>)| {
            (made.as_ref()).is_none_or(|made| read.by_symbol(&made.batch.schema()))
        };
        let items = if others.iter().zip(&bracketed).any(by_symbol) {
            own.named(asked)?
        } else {
            Vec::new()
        };
        let made = std::thread::scope(|scope| {
            let (items, own) = (&items, &own);
            let reads = (others.iter().zip(bracketed))
                .map(|((read, _), made)| {
                    made.ok_or_else(|| {
                        scope.spawn(move || self.bare(&read.product, items, own, at))
                    })
                })
                .collect::<Vec<_>>();
            (reads.into_iter())
                .map(|read| read.or_else(|read| read.join().expect("a read answers")))
                .collect::<Result<Vec<_>, _>>()
        })?;
        own.batch = worked(sums, asked, &own, &made)?;
        for ((read, _), mut other) in others.iter().zip(made) {
            if at.is_none() && moves(read) {
                let items = other.asked.iter().map(ToString::to_string);
                other.follows.extend(items.collect::<Vec<_>>());
            }
            own.over(other);
        }
        Ok(own)
    }

    /// `asked` with no sum worked out.
    fn plain(&self, asked: &Asked) -> Result<Made, Reply> {
        let slot = {
            let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
            made.entry(asked.key()).or_default().clone()
        };
        slot.get_or_init(|| self.make(asked)).clone()
    }

    fn make(&self, asked: &Asked) -> Result<Made, Reply> {
        let product = asked.read.product.as_str();
        if product == CALC {
            let row = RecordBatchOptions::new().with_row_count(Some(1));
            let schema = Arc::new(Schema::empty());
            let batch = RecordBatch::try_new_with_options(schema, Vec::new(), &row);
            return Ok(Made::of(batch.expect("a row of no column"), Vec::new()));
        }
        let reply = (self.one)(product, &asked.query()).settled();
        if reply.status != 200 {
            return Err(reply);
        }
        if reply.content_type != ARROW {
            return Err(bad_ask(format!(
                "calc: get/{product} answers no rows a sum works on under these words"
            )));
        }
        let batch = taji_brokerage::read::decode_ipc(&reply.body).map_err(|why| {
            Reply::refusal(
                Code::Internal,
                format!("a get/{product} answer unread: {why}"),
            )
        })?;
        Ok(Made {
            served: reply.served,
            data_origin: reply.data_origin,
            ..Made::of(batch, asked.symbols())
        })
    }

    /// `product` named bare, for the `items` of `own`'s rows.
    fn bare(
        &self,
        product: &str,
        items: &[Subject],
        own: &Made,
        at: Option<i64>,
    ) -> Result<Made, Reply> {
        if items.is_empty() {
            let read = Read {
                product: product.to_owned(),
                words: None,
            };
            let schema = schema(&read)
                .ok_or_else(|| Reply::refusal(Code::NoProduct, not_a_product(product)))?;
            return Ok(Made::of(RecordBatch::new_empty(schema), own.asked.clone()));
        }
        let symbols = (items.iter().map(ToString::to_string)).collect::<Vec<_>>();
        self.plain(&Asked::bare(product, symbols.join(",")).held_to(at))
    }
}

/// Whether a price moves `read`'s answer, which a window then follows, as
/// `moves` in `packages/kit/state/rows.ts`: a span that ends at an instant is
/// past.
fn moves(read: &Read) -> bool {
    let words = read.words.as_deref().unwrap_or_default();
    let product = read.product.as_str();
    (product.contains('.')
        || ["bars", "chains", "quotes", "statistics", "trades"].contains(&product))
        && !(words.iter())
            .any(|(word, value)| ["to", "at"].contains(&word.as_str()) && !value.is_empty())
}

/// The metadata that says what is wrong with an answer's rows: the feed that
/// quoted an item, how late it runs, the spans it lacks and the items refused.
const WARNS: [&str; 4] = ["feed", DELAY_S, "gaps", "missing"];

/// What two reads warn of, an item's together: the later delay, each entry once.
fn both(ours: Value, theirs: Value) -> Value {
    match (ours, theirs) {
        (Value::Object(mut all), Value::Object(theirs)) => {
            for (item, theirs) in theirs {
                let ours = all.remove(&item).unwrap_or_default();
                all.insert(item, both(ours, theirs));
            }
            Value::Object(all)
        }
        (Value::Array(mut all), Value::Array(theirs)) => {
            for one in theirs {
                if !all.contains(&one) {
                    all.push(one);
                }
            }
            Value::Array(all)
        }
        (Value::Number(ours), Value::Number(theirs)) if ours.as_i64() < theirs.as_i64() => {
            Value::Number(theirs)
        }
        (Value::Null, theirs) => theirs,
        (ours, _) => ours,
    }
}

/// `calc` over `own`'s rows. A figure over the rows of a page the hub cut is
/// 422, as a fold of one is.
fn worked(calc: &Calc, asked: &Asked, own: &Made, others: &[Made]) -> Result<RecordBatch, Reply> {
    let work = |own: &Made, others: &[Made]| {
        let others = others.iter().map(Made::rows).collect::<Vec<_>>();
        calc.apply(&asked.read, own.rows(), &others)
    };
    work(own, others).map_err(|why| {
        let whole = |made: &Made| {
            let mut made = made.clone();
            made.batch.schema_metadata_mut().remove("cursor");
            made
        };
        let others = others.iter().map(whole).collect::<Vec<_>>();
        if work(&whole(own), &others).err().as_ref() == Some(&why) {
            bad_ask(why)
        } else {
            read_refusal(ReadError::TooManyRows { reason: why })
        }
    })
}

#[cfg(test)]
mod tests {
    use arrow::datatypes::Float64Type;
    use rust_decimal::Decimal;
    use taji_brokerage::chain::ChainRow;
    use taji_brokerage::read::ChainMeta;
    use taji_brokerage::reference::{Stat, constituents, details, statistics};
    use taji_brokerage::{
        Answer, Get, Miss, Missing, Part, Policy, ProviderId, Rows as Held, Source,
    };
    use taji_trading::hub::HistoryPlane;
    use taji_trading::hub::store::Store;
    use taji_types::OHLCV;

    use super::super::data::intercept;
    use super::super::data::tests::get;
    use super::*;

    const DAY: i64 = 86_400;
    const NOW: i64 = 1_800_000_000;

    fn d(value: f64) -> Decimal {
        taji_types::px::from_f64(value).unwrap()
    }

    /// A plane of invented rows as of `at`: a day's bar closes 10 above the one
    /// before it, NVDA's 52-week high is 200 and any other's 160, each 40 less
    /// a day ago, and a quote's last is NVDA's 180 or 120.
    #[derive(Clone, Copy, Default)]
    struct Sheet {
        /// The product it refuses.
        refused: Option<DataProduct>,
        /// The product it cuts a page of.
        cut: Option<DataProduct>,
        /// NVDA's quote runs 15 minutes late, its bars lack an hour and AMD's
        /// quote is refused.
        poor: bool,
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Sheet {
        fn now(&self) -> jiff::Timestamp {
            jiff::Timestamp::from_second(NOW).expect("an instant")
        }

        async fn fetch(
            &self,
            ask: &Get,
            _: &Policy,
            _: &taji_trading::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            self.answer(ask)
        }

        async fn get(
            &self,
            ask: &Get,
            _: &Policy,
            _: i64,
        ) -> Result<Result<Answer, Miss>, ReadError> {
            self.answer(ask).map(Ok)
        }
    }

    impl Sheet {
        fn answer(self, ask: &Get) -> Result<Answer, ReadError> {
            if self.refused == Some(ask.product) {
                return Err(paused());
            }
            let at = ask.at.unwrap_or(NOW);
            if ask.product == DataProduct::Bars {
                let bars = [(3, 400.0), (2, 410.0), (1, 420.0)].map(|(ago, close)| OHLCV {
                    time: NOW - ago * DAY,
                    open: d(close),
                    high: d(close),
                    low: d(close),
                    close: d(close),
                    volume: d(1.0),
                    ..OHLCV::default()
                });
                let known = bars.into_iter().filter(|bar| bar.time + DAY <= at);
                let mut answer = taji_trading::hub::bars_answer(
                    ask,
                    Some(taji_yahoo::provider()),
                    &known.collect::<Vec<_>>(),
                );
                for part in &mut answer.parts {
                    part.clamped = self.cut == Some(DataProduct::Bars);
                    part.through_utc = Some(at);
                    if let (true, Held::Batch(rows)) = (self.poor, &mut part.rows) {
                        let hole = json!([{"from_utc": at - 7200, "to_utc": at - 3600}]);
                        (rows.schema_metadata_mut()).insert("gaps".to_owned(), hole.to_string());
                    }
                }
                return Ok(answer);
            }
            // One contract as two snapshots ten minutes apart held it.
            if ask.product == DataProduct::Chains {
                let snapshot = |item: &Subject, ago: i64, open: u64| {
                    let contract = format!("{}270115C00400000", item.key());
                    let mut row = ChainRow::listing(&item.key(), &contract).expect("a contract");
                    row.open_interest = Some(open);
                    let meta = ChainMeta {
                        underlying: item.key().to_owned(),
                        provider: Some(taji_alpaca::provider()),
                        snapshot_dt: (at - ago) * 1_000_000,
                        spot: None,
                        expiries: Vec::new(),
                        feed: Some("indicative".into()),
                    };
                    let rows = taji_brokerage::read::chain_batch(meta, &[row]).unwrap();
                    part_of(item, rows, taji_alpaca::provider(), at)
                };
                return Ok(Answer {
                    product: ask.product,
                    parts: (ask.symbols.iter())
                        .flat_map(|item| [snapshot(item, 0, 100), snapshot(item, 600, 90)])
                        .collect(),
                    missing: Vec::new(),
                });
            }
            let part = |item: &Subject| {
                let (symbol, nvda) = (item.key().to_owned(), item.key() == "NVDA");
                let (rows, provider) = match ask.product {
                    DataProduct::Details => {
                        let row = details::Row {
                            symbol,
                            item: item.to_string(),
                            knowable_utc: at,
                            high_52w: Some(d(if nvda { 200.0 } else { 160.0 }
                                - if at < NOW { 40.0 } else { 0.0 })),
                            ..details::Row::default()
                        };
                        (details::to_batch(&[row]).unwrap(), taji_yahoo::provider())
                    }
                    DataProduct::Constituents => {
                        let member = |symbol: &str| constituents::Row {
                            symbol: symbol.into(),
                            weight: Some(d(5.0)),
                            knowable_utc: at,
                            ..constituents::Row::default()
                        };
                        let rows = [member("NVDA"), member("AMD")];
                        let rows = constituents::to_batch(&rows).unwrap();
                        (rows, taji_yahoo::provider())
                    }
                    DataProduct::Quotes => {
                        let last = if nvda { 180.0 } else { 120.0 };
                        let row = taji_brokerage::read::QuoteRow {
                            symbol,
                            ts: at * 1_000_000,
                            provider: Some(taji_alpaca::provider()),
                            last: Some(d(last)),
                            last_ts: Some(at * 1_000_000),
                            delayed: Some(self.poor && nvda),
                            ..Default::default()
                        };
                        let rows = taji_brokerage::read::quotes_batch(&[row]);
                        let rows = taji_brokerage::read::with_delay(rows, Some(900));
                        (rows, taji_alpaca::provider())
                    }
                    DataProduct::Statistics => {
                        let row = statistics::Row {
                            symbol,
                            ts_event: at * 1_000_000_000,
                            ts_init: at * 1_000_000_000,
                            stat: Some(Stat::ImpliedMove),
                            price: Some(d(0.02)),
                            delayed: Some(self.poor && nvda),
                            delay_s: Some(900),
                            ..statistics::Row::default()
                        };
                        (
                            statistics::to_batch(&[row]).unwrap(),
                            taji_yahoo::provider(),
                        )
                    }
                    // A written plugin's.
                    DataProduct::Registered(_) => {
                        let row = json!([{"ts_utc": at - 60, "v": 4.0, "knowable_utc": at - 60,
                            "recorded": false, "version": "2", "stated": false}]);
                        let rows = ask.product.batch(&row).expect("a row");
                        (rows, taji_yahoo::provider())
                    }
                    other => panic!("no row of {other:?}"),
                };
                part_of(item, rows, provider, at)
            };
            let refused = |item: &&Subject| {
                self.poor && ask.product == DataProduct::Quotes && item.key() == "AMD"
            };
            let (missing, served) = (ask.symbols.iter()).partition::<Vec<_>, _>(refused);
            Ok(Answer {
                product: ask.product,
                parts: served.into_iter().map(part).collect(),
                missing: (missing.into_iter())
                    .map(|item| Missing {
                        product: ask.product,
                        symbol: item.clone(),
                        timeframe: None,
                        error: paused(),
                    })
                    .collect(),
            })
        }
    }

    fn paused() -> ReadError {
        ReadError::RateLimited {
            provider: taji_yahoo::provider(),
            rest_after: None,
            tried: Vec::new(),
            reason: "Yahoo asks for a pause".into(),
        }
    }

    fn part_of(item: &Subject, rows: RecordBatch, provider: ProviderId, at: i64) -> Part {
        Part {
            tried: Vec::new(),
            symbol: Some(item.clone()),
            class: item.class(),
            provider: Some(provider),
            source: Source::Vendor,
            fetched_at_utc: Some(at),
            through_utc: None,
            count: rows.num_rows(),
            clamped: false,
            rows: Held::Batch(rows),
            error: None,
            cost_usd: None,
            segments: Vec::new(),
        }
    }

    /// `path`'s answer over `sheet`, its `calc` escaped as a caller escapes it.
    fn read_of(sheet: Sheet, path: &str) -> Reply {
        let _vendors = crate::wire::fixture::composed();
        let cache = tempfile::tempdir().unwrap();
        let store = Store::new(cache.path().to_path_buf());
        let plane: Arc<dyn HistoryPlane> = Arc::new(sheet);
        let reply = intercept(&get(&written(path)), &store, &plane, NOW, &|_| None);
        reply.expect("a data route").settled()
    }

    /// [`read_of`] of a read with sums, and each read made for it, its words
    /// unescaped and in order; none is answered until `together` are made.
    fn reads_of(path: &str, together: usize) -> (Reply, Vec<String>) {
        let made = Mutex::new(Vec::new());
        let one = |word: &str, query: &str| {
            let words = Words::new(query);
            let mut words: Vec<_> = words.pairs().map(|(w, v)| format!("{w}={v}")).collect();
            words.sort();
            made.lock()
                .unwrap()
                .push(format!("{word}?{}", words.join("&")));
            taji_types::testing::until("the reads at once", || {
                made.lock().unwrap().len() >= together
            });
            read_of(Sheet::default(), &format!("/get/{word}?{query}"))
        };
        let path = written(path);
        let (word, query) = path.strip_prefix("/get/").unwrap().split_once('?').unwrap();
        let reply = read(word, query, &one).expect("a sum");
        let mut made = made.into_inner().unwrap();
        made.sort();
        (reply, made)
    }

    /// `path` with its `calc`, the last word, escaped.
    fn written(path: &str) -> String {
        match path.split_once("calc=") {
            Some((head, calc)) => format!("{head}calc={}", escaped(calc)),
            None => path.to_owned(),
        }
    }

    fn rows(reply: &Reply) -> RecordBatch {
        let said = String::from_utf8_lossy(&reply.body);
        assert_eq!(reply.status, 200, "{said}");
        taji_brokerage::read::decode_ipc(&reply.body).expect("Arrow")
    }

    fn column(batch: &RecordBatch, name: &str) -> Vec<Option<f64>> {
        let column = batch.column_by_name(name).expect("a column");
        let column = arrow::compute::cast(column, &DataType::Float64).expect("figures");
        let column = column.as_primitive::<Float64Type>();
        (column.iter())
            .map(|value| value.map(|value| (value * 1e9).round() / 1e9))
            .collect()
    }

    fn said(batch: &RecordBatch, name: &str) -> Value {
        let schema = batch.schema();
        let said = schema.metadata().get(name);
        said.map_or(Value::Null, |said| serde_json::from_str(said).unwrap())
    }

    fn refusal(reply: &Reply) -> (u16, String, String) {
        let body: Value = serde_json::from_slice(&reply.body).expect("a refusal is JSON");
        let word = |name: &str| body[name].as_str().unwrap_or_default().to_owned();
        (reply.status, word("error"), word("reason"))
    }

    /// Each row's own figure and what it counts, each read made for it, a
    /// product named bare for the items the rows name, an index's members, and
    /// the items whose price moves it.
    #[test]
    fn a_sum_answers_each_rows_own_figure_and_names_its_reads_and_what_to_follow() {
        let off_high = "/get/details?symbols=equity:NVDA,equity:AMD&calc=off_high = quotes.last / high_52w - 1";
        let sized = "/get/calc?calc=risk = usd(100000) * 1%; size = floor(risk / (price(450) - price(440)))";
        for (path, made, sums, follows) in [
            (
                off_high,
                &[
                    "details?symbols=equity:NVDA,equity:AMD",
                    "quotes?symbols=equity:NVDA,equity:AMD",
                ][..],
                &[(
                    "off_high",
                    "quotes.last / high_52w - 1",
                    &[Some(-0.1), Some(-0.25)][..],
                    "ratio",
                )][..],
                json!(["equity:NVDA", "equity:AMD"]),
            ),
            (
                "/get/bars?symbols=equity:SPY&timeframe=D&limit=60&calc=base = close / first(close) * 100",
                &["bars?limit=60&symbols=equity:SPY&timeframe=D"][..],
                &[(
                    "base",
                    "close / first(close) * 100",
                    &[Some(100.0), Some(102.5), Some(105.0)][..],
                    "ratio",
                )][..],
                Value::Null,
            ),
            // `get/calc` is one row of its sums alone, and asks no provider anything.
            (
                sized,
                &[""; 0][..],
                &[
                    ("risk", "usd(100000) * 1%", &[Some(1000.0)][..], "usd"),
                    (
                        "size",
                        "floor(risk / (price(450) - price(440)))",
                        &[Some(100.0)][..],
                        "shares",
                    ),
                ][..],
                Value::Null,
            ),
            (
                "/get/constituents?symbols=index:$SPX&calc=part = quotes.last * weight",
                &[
                    "constituents?symbols=index:$SPX",
                    "quotes?symbols=equity:NVDA,equity:AMD",
                ][..],
                &[(
                    "part",
                    "quotes.last * weight",
                    &[Some(9.0), Some(6.0)][..],
                    "price",
                )][..],
                json!(["equity:NVDA", "equity:AMD"]),
            ),
            // Members find their own in a bracket too, no product named bare.
            (
                "/get/constituents?symbols=index:$SPX&calc=mean = avg(bars[symbols=equity:NVDA,equity:AMD&timeframe=D&limit=60].close); n = count(bars[symbols=equity:NVDA,equity:AMD&timeframe=D&limit=60].close)",
                &[
                    "bars?limit=60&symbols=equity:NVDA,equity:AMD&timeframe=D",
                    "constituents?symbols=index:$SPX",
                ][..],
                &[
                    (
                        "mean",
                        "avg(bars[symbols=equity:NVDA,equity:AMD&timeframe=D&limit=60].close)",
                        &[Some(410.0), Some(410.0)][..],
                        "price",
                    ),
                    (
                        "n",
                        "count(bars[symbols=equity:NVDA,equity:AMD&timeframe=D&limit=60].close)",
                        &[Some(3.0), Some(3.0)][..],
                        "count",
                    ),
                ][..],
                json!(["equity:NVDA", "equity:AMD"]),
            ),
            (
                "/get/constituents?symbols=index:$SPX&calc=part = quotes[symbols=equity:NVDA,equity:AMD].last * weight",
                &[
                    "constituents?symbols=index:$SPX",
                    "quotes?symbols=equity:NVDA,equity:AMD",
                ][..],
                &[(
                    "part",
                    "quotes[symbols=equity:NVDA,equity:AMD].last * weight",
                    &[Some(9.0), Some(6.0)][..],
                    "price",
                )][..],
                json!(["equity:NVDA", "equity:AMD"]),
            ),
            // One index bracketed answers every row, whatever items its rows name.
            (
                "/get/calc?calc=x = sum(constituents[symbols=index:$SPX&calc=p = quotes.last * weight].p)",
                &[
                    "constituents?symbols=index:$SPX",
                    "quotes?symbols=equity:NVDA,equity:AMD",
                ][..],
                &[(
                    "x",
                    "sum(constituents[symbols=index:$SPX&calc=p = quotes.last * weight].p)",
                    &[Some(15.0)][..],
                    "price",
                )][..],
                json!(["equity:NVDA", "equity:AMD"]),
            ),
        ] {
            let batch = rows(&read_of(Sheet::default(), path));
            let schema = batch.schema();
            for (name, formula, figures, unit) in sums {
                assert_eq!(column(&batch, name), *figures, "{path}: {name}");
                let field = schema.field_with_name(name).unwrap();
                assert_eq!(field.metadata()["unit"], *unit, "{path}: {name}");
                assert_eq!(field.metadata()["calc"], *formula, "{path}: {name}");
            }
            assert_eq!(said(&batch, "follows"), follows, "{path}");
            assert_eq!(reads_of(path, 0).1, made, "{path}");
        }
        let batch = rows(&read_of(Sheet::default(), sized));
        assert_eq!((batch.num_rows(), batch.num_columns()), (1, 2));
        let schema = batch.schema();
        assert_eq!(schema.field(0).metadata()["unit"], "usd");
        assert_eq!(schema.field(1).metadata()["unit"], "shares");
        let batch = rows(&read_of(Sheet::default(), off_high));
        assert_eq!(
            said(&batch, "provider"),
            json!({"equity:NVDA": ["yahoo", "alpaca"], "equity:AMD": ["yahoo", "alpaca"]})
        );

        // A read a price moves is followed under a sum, a span that is past and
        // a figure of the day are not.
        let bars = "bars[symbols=equity:SPY&timeframe=D&limit=1";
        // Bars as of an instant state their span.
        let past = format!("bars[symbols=equity:SPY&timeframe=D&from={}", NOW - 9 * DAY);
        for (path, follows) in [
            (
                format!("calc?calc=x = {bars}].close"),
                json!(["equity:SPY"]),
            ),
            (
                "calc?calc=x = sum(chains[symbols=equity:SPY].open_interest)".into(),
                json!(["equity:SPY"]),
            ),
            (format!("calc?calc=x = {bars}&to={NOW}].close"), Value::Null),
            (
                format!("calc?at={NOW}&calc=x = last({past}].close)"),
                Value::Null,
            ),
            (
                "calc?calc=x = details[symbols=equity:SPY].high_52w".into(),
                Value::Null,
            ),
        ] {
            let batch = rows(&read_of(Sheet::default(), &format!("/get/{path}")));
            assert_eq!(said(&batch, "follows"), follows, "{path}");
        }
    }

    /// What is wrong with a read is told of the sum over it: by item, a quote
    /// that runs late, an hour its bars lack, a feed that only indicates and an
    /// item refused; and as the whole answer, a page cut or a read refused.
    #[test]
    fn what_is_wrong_with_a_read_is_told_of_the_sum_over_it() {
        let poor = || Sheet {
            poor: true,
            ..Sheet::default()
        };
        let hole = json!([{"from_utc": NOW - 7200, "to_utc": NOW - 3600}]);
        for (key, warned, path) in [
            (
                "delay_s",
                json!({"equity:NVDA": 900}),
                "calc?calc=x = quotes[symbols=equity:NVDA].last - quotes[symbols=equity:SPY].last",
            ),
            (
                "delay_s",
                json!({"equity:NVDA": 900}),
                "details?symbols=equity:NVDA&calc=x = quotes.last / high_52w",
            ),
            // Served in 64 bits.
            (
                "delay_s",
                json!({"equity:NVDA": 900}),
                "calc?calc=x = statistics[symbols=equity:NVDA&from=2027-01-01].price",
            ),
            (
                "gaps",
                json!({"equity:SPY": hole}),
                "calc?calc=x = sum(bars[symbols=equity:SPY&timeframe=1h&limit=60].volume)",
            ),
            (
                "feed",
                json!({"equity:SPY": "indicative"}),
                "calc?calc=x = highest(chains[symbols=equity:SPY].open_interest)",
            ),
        ] {
            let batch = rows(&read_of(poor(), &format!("/get/{path}")));
            assert_eq!(said(&batch, key), warned, "{path}");
        }
        let path = "/get/details?symbols=equity:NVDA,equity:AMD&calc=x = quotes.last / high_52w";
        let batch = rows(&read_of(poor(), path));
        assert_eq!(column(&batch, "x"), [Some(0.9), None]);
        let missing = said(&batch, "missing");
        assert_eq!(missing.as_array().map(Vec::len), Some(1), "{missing}");
        assert_eq!(missing[0]["symbol"], "equity:AMD");
        assert_eq!(missing[0]["error"]["error"], "rate_limited");

        // A figure over rows the hub cut is refused as a fold of them is, its own
        // rows or a bracket's; a sum of one row alone is not, and the page still
        // names its next.
        let cut = || Sheet {
            cut: Some(DataProduct::Bars),
            ..Sheet::default()
        };
        let span = format!(
            "symbols=equity:SPY&timeframe=D&from={}&limit=3",
            NOW - 4 * DAY
        );
        let bars = format!("/get/bars?{span}&calc=");
        for path in [
            format!("{bars}x = close / first(close)"),
            format!("/get/calc?calc=x = avg(bars[{span}].close)"),
        ] {
            let (status, error, reason) = refusal(&read_of(cut(), &path));
            assert_eq!((status, error.as_str()), (422, "too_many_rows"), "{reason}");
            assert!(reason.starts_with("calc: x: "), "{reason}");
        }
        let batch = rows(&read_of(cut(), &format!("{bars}x = close * 2")));
        assert_eq!(column(&batch, "x")[0], Some(800.0));
        assert!(batch.schema().metadata().contains_key("cursor"));

        // A read refused refuses it all, in the words it is refused in alone.
        let refused = || Sheet {
            refused: Some(DataProduct::Quotes),
            ..Sheet::default()
        };
        let alone = read_of(refused(), "/get/quotes?symbols=equity:NVDA");
        assert_ne!(alone.status, 200);
        for path in [
            "/get/details?symbols=equity:NVDA&calc=x = quotes.last / high_52w",
            "/get/calc?calc=x = quotes[symbols=equity:NVDA].last",
        ] {
            let reply = read_of(refused(), path);
            assert_eq!(refusal(&reply), refusal(&alone), "{path}");
        }
    }

    /// Names, columns and units are judged before any provider is asked.
    #[test]
    fn a_sum_that_does_not_hold_is_refused_at_its_place_and_nothing_is_read() {
        let details = "/get/details?symbols=equity:NVDA&calc=";
        for (path, why) in [
            (
                format!("{details}x = high_52w + 3%"),
                "calc: x: details.high_52w counts price and 3% counts percent at 14: ",
            ),
            (
                format!("{details}off_high = quotes.last / high_52 - 1"),
                "calc: off_high: high_52 is no column of details at 26: it has ",
            ),
            (
                format!("{details}x = quote.last"),
                "calc: x: quote is no data product at 5: ",
            ),
            ("/get/calc?calc=".into(), "get/calc needs calc"),
            (
                "/get/calc?symbols=equity:NVDA&calc=x = 1".into(),
                "get/calc takes calc and at, not symbols",
            ),
            (
                "/get/bars?cursor=c1&calc=x = close".into(),
                "calc: a cursor's page is part of a read",
            ),
            (
                "/get/search?calc=x = 1".into(),
                "calc: get/search with no search answers a list",
            ),
        ] {
            let refused = refusal(&read_of(Sheet::default(), &path));
            let (status, error, reason) = &refused;
            assert_eq!(
                (*status, error.as_str()),
                (400, "bad_ask"),
                "{path}: {reason}"
            );
            assert!(reason.starts_with(why), "{path}: {reason}");
            if path.contains("calc=x") {
                let (reply, made) = reads_of(&path, 0);
                assert_eq!((refusal(&reply), made), (refused, vec![]), "{path}");
            }
        }
        let twice = get("/get/calc?calc=x%3D1&calc=y%3D2");
        let cache = tempfile::tempdir().unwrap();
        let store = Store::new(cache.path().to_path_buf());
        let plane: Arc<dyn HistoryPlane> = Arc::new(Sheet::default());
        let reply = intercept(&twice, &store, &plane, NOW, &|_| None).unwrap();
        assert!(refusal(&reply).2.contains("calc is there twice"));

        // What no read of a view's words would ever answer is told alike; a
        // read's own words are the read's to judge.
        let why = |word: &str, query: &str| never(word, &written(query), NOW).map(|_| ());
        let names = |word: &str, calc: &str| {
            why(word, &format!("symbols=equity:NVDA&calc={calc}")).expect_err(calc)
        };
        assert!(
            names("details", "off_high = quotes.last / high_52 - 1")
                .starts_with("calc: off_high: high_52 is no column of details at 26: it has "),
        );
        assert_eq!(
            names(
                "details",
                "a = 1; b = high_52w / bars[symbols=equity:SPY&timeframe=9q].close"
            ),
            format!(
                "calc: b: {}",
                refusal(&read_of(
                    Sheet::default(),
                    "/get/bars?symbols=equity:SPY&timeframe=9q"
                ))
                .2
            )
        );
        assert_eq!(
            why(
                "details",
                "symbols=equity:NVDA&calc=x = quotes.last / high_52w"
            ),
            Ok(())
        );
        assert_eq!(
            why("details", "calc=x = high_52w / 2"),
            Ok(()),
            "a view may leave its symbols to the chart"
        );
        assert_eq!(
            why("calc", "calc=x = gone-plugin.levels[symbols=equity:SPY].v"),
            Ok(())
        );
        // Refused as a view is written alone: its product may gain the column later.
        for (calc, taken) in [
            ("beta = 1", "calc: beta: beta is a column of details at 1"),
            (
                "x = quotes[calc=y = 1; last = 2].last",
                "calc: last: last is a column of quotes at 24",
            ),
        ] {
            assert_eq!(
                names("details", calc),
                format!("{taken}: name the sum another word")
            );
        }
    }

    /// C4: the asking read's `at` is that of every read under it, named bare,
    /// in brackets or in a bracket's own sum, so one that takes none is refused
    /// as it is alone; a bracket's earlier one is its own, and a later one is
    /// refused before anything is read.
    #[test]
    fn an_at_reaches_every_read_under_a_sum() {
        let at = NOW - DAY;
        let bars =
            |symbol: &str| format!("symbols=equity:{symbol}&timeframe=D&from={}", at - 4 * DAY);
        let path = format!(
            "/get/bars?{}&at={at}&calc=x = close / details.high_52w; y = last(bars[{}&calc=r = close / details.high_52w].r)",
            bars("NVDA"),
            bars("SPY")
        );
        let batch = rows(&read_of(Sheet::default(), &path));
        assert_eq!(column(&batch, "x"), [Some(2.5), Some(2.5625)]);
        assert_eq!(
            column(&batch, "y")[0],
            Some(3.416_666_667),
            "410 over 120, both as of then"
        );
        assert_eq!(
            reads_of(&path, 0).1,
            [
                format!(
                    "bars?at={at}&from={}&symbols=equity:NVDA&timeframe=D",
                    at - 4 * DAY
                ),
                format!(
                    "bars?at={at}&from={}&symbols=equity:SPY&timeframe=D",
                    at - 4 * DAY
                ),
                format!("details?at={at}&symbols=equity:NVDA"),
                format!("details?at={at}&symbols=equity:SPY"),
            ]
        );
        let quote = read_of(
            Sheet::default(),
            &format!("/get/details?symbols=equity:NVDA&at={at}&calc=x = quotes.last / high_52w"),
        );
        let alone = read_of(
            Sheet::default(),
            &format!("/get/quotes?symbols=equity:NVDA&at={at}"),
        );
        assert_eq!(refusal(&quote), refusal(&alone));

        let under = |to: i64| {
            let path =
                format!("/get/calc?at={at}&calc=x = details[symbols=equity:NVDA&at={to}].high_52w");
            reads_of(&path, 0)
        };
        let (earlier, made) = under(at - DAY);
        assert_eq!(column(&rows(&earlier), "x"), [Some(160.0)]);
        assert_eq!(
            made,
            [format!("details?at={}&symbols=equity:NVDA", at - DAY)]
        );
        let (later, made) = under(at + 1);
        let (status, error, reason) = refusal(&later);
        assert_eq!((status, error.as_str()), (400, "lookahead"), "{reason}");
        assert_eq!(made, [""; 0], "nothing is read");

        // A day is one instant on both sides: the asking product's, where both name
        // it, else its own product's.
        for (word, query, made) in [
            (
                "bars",
                "symbols=equity:SPY&timeframe=D&at=2026-12-22&calc=x = close / details[symbols=equity:SPY&at=2026-12-22].high_52w",
                ["1797897600", "1797897600"],
            ),
            (
                "details",
                "symbols=equity:SPY&at=2026-12-22&calc=x = high_52w / bars[symbols=equity:SPY&timeframe=D&at=2026-12-22].close",
                ["1797915600", "1797915600"],
            ),
            (
                "index_daily",
                "symbols=index:$SPX&from=2026-12-01&at=2026-12-20&calc=x = quotes.last",
                ["1797724800", "1797724800"],
            ),
            (
                "details",
                "symbols=equity:SPY&at=2026-12-22&calc=x = count(index_daily[symbols=index:$SPX&from=2026-12-01&at=2026-12-20].ts_utc)",
                ["1797915600", "1797724800"],
            ),
        ] {
            let query = written(query);
            let asked = Asked::of(word, &query).expect("a sum");
            let refused = asked.judged(None).err();
            let refused = refused.map(|refused| refusal(&refused));
            assert_eq!(refused, None, "{word}?{query}");
            let reads = asked.each().expect("its reads");
            let instants = reads.iter().map(|read| read.word("at").unwrap());
            assert_eq!(instants.collect::<Vec<_>>(), made, "{word}?{query}");
        }

        // Every snapshot held of that day's chain is served; a contract counts
        // once, as it last stood.
        let path =
            format!("/get/calc?at={at}&calc=x = sum(chains[symbols=equity:SPY].open_interest)");
        assert_eq!(
            column(&rows(&read_of(Sheet::default(), &path)), "x"),
            [Some(100.0)]
        );
    }

    /// The same read is made once however many sums name it, however its words
    /// are ordered; the budget counts what is made.
    #[test]
    fn each_read_is_made_once_at_once_and_counted_and_told_once() {
        let path = "/get/bars?symbols=equity:SPY&timeframe=D&limit=60&calc=\
            a = close / last(bars[limit=60&timeframe=D&symbols=equity:SPY].close); \
            b = quotes[symbols=equity:SPY].last / close; c = quotes.last / close; \
            d = bars[symbols=equity:QQQ&timeframe=D&limit=60&calc=e = close / quotes[symbols=equity:SPY].last].e";
        let (reply, made) = reads_of(path, 0);
        rows(&reply);
        assert_eq!(
            made,
            [
                "bars?limit=60&symbols=equity:QQQ&timeframe=D",
                "bars?limit=60&symbols=equity:SPY&timeframe=D",
                "quotes?symbols=equity:SPY",
            ]
        );
        assert_eq!(count(&written(path)), 3);
        assert_eq!(count("/get/bars?symbols=equity:SPY&timeframe=D"), 1);
        assert_eq!(count("/get/calc?calc=x%3D1"), 1);
        assert_eq!(
            count("/get/details?calc=%3D"),
            1,
            "a refused sum is one read"
        );
        assert_eq!(count("/read/account"), 1);

        // Each is answered once every one that waits on no other stands: one
        // made after another would never be.
        let path = "/get/details?symbols=equity:NVDA&calc=x = high_52w / bars[symbols=equity:SPY&timeframe=D&limit=60].close; y = quotes[symbols=equity:AMD].last / high_52w";
        let (reply, made) = reads_of(path, 3);
        rows(&reply);
        assert_eq!(made.len(), 3, "{made:?}");

        // Each is told by the sum that first names it.
        let text = "a = quotes.last; b = bars[symbols=equity:SPY&calc=u = close; v = u / quotes.last].v / quotes.last; c = details.pe";
        let words = BTreeMap::from([
            ("symbols".to_owned(), "equity:NVDA".to_owned()),
            (CALC.to_owned(), text.to_owned()),
        ]);
        let under = under("details", &words);
        let told: Vec<_> = (under.iter())
            .map(|(sum, product, words)| {
                (sum.as_str(), product.as_str(), words["symbols"].as_str())
            })
            .collect();
        assert_eq!(
            told,
            [
                ("a", "quotes", "equity:NVDA"),
                ("b", "bars", "equity:SPY"),
                ("b", "quotes", "equity:SPY"),
                ("c", "details", "equity:NVDA"),
            ]
        );
    }

    /// A3: a written plugin's product under a sum is marked served as its own
    /// read is, by name or in a bracket's sum.
    #[test]
    fn a_written_product_under_a_sum_is_marked_served() {
        let word = "sums-mine.levels";
        let manifest = taji_plugin::Manifest::parse(&crate::plugin::tests::levels("sums-mine"));
        taji_host::register_products(&manifest).expect("its product");
        let _vendors = crate::wire::fixture::composed();
        let cache = tempfile::tempdir().unwrap();
        let store = Store::new(cache.path().to_path_buf());
        let plane: Arc<dyn HistoryPlane> = Arc::new(Sheet::default());
        let by = |product: &str| {
            (product == word).then(|| {
                (
                    "sums-mine@2".to_owned(),
                    vec!["a.example.com".into()],
                    vec![],
                )
            })
        };
        let read = |path: &str| {
            let reply = intercept(&get(&written(path)), &store, &plane, NOW, &by);
            reply.expect("a data route").settled()
        };
        let alone = read(&format!("/get/{word}?symbols=equity:NVDA"));
        assert_eq!(alone.served.len(), 1);
        for path in [
            format!("/get/details?symbols=equity:NVDA&calc=x = ratio({word}.v)"),
            format!("/get/calc?calc=x = {word}[symbols=equity:NVDA].v"),
            format!("/get/calc?calc=x = details[symbols=equity:NVDA&calc=y = ratio({word}.v)].y"),
        ] {
            let reply = read(&path);
            assert_eq!(column(&rows(&reply), "x"), [Some(4.0)], "{path}");
            assert_eq!(reply.served, alone.served, "{path}");
        }
        assert_eq!(read("/get/calc?calc=x = 1").served, []);
    }
}
