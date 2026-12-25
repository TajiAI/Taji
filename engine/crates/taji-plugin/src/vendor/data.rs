use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use arrow::array::RecordBatch;
use rust_decimal::Decimal;
use taji_brokerage::chain::ChainRow;
use taji_brokerage::data_request::{Access, Depth};
use taji_brokerage::read::{OptionPrint, fills_of};
use taji_brokerage::{
    DataProduct, EquitySession, InstrumentClass, OptionRight, ProviderId, QuoteTick, Subject,
    TradeTick,
};
use taji_types::{OHLCV, Timeframe};

/// Whether a product is asked (`History`), streams (`Live`), or is one
/// snapshot of now answered on request (`Now`), which is neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Span {
    /// An ask over a range of the past.
    History,
    /// A stream of what happens next.
    Live,
    /// One snapshot of now, answered on request.
    Now,
}

/// One symbol's unit of a `Get`, what a source is handed (the hub's
/// `read::unit`). `words` carries the product's `takes` beyond symbol, range
/// and limit (`timeframe`, `expiry`, `search`).
#[derive(Debug, Clone, PartialEq)]
pub struct Unit {
    /// The product asked.
    pub product: DataProduct,
    /// What the unit is read as: its item's class, a chain's its options'.
    pub class: InstrumentClass,
    /// The asked item, which the answer's part echoes and a source spells.
    pub asked: Option<Subject>,
    /// The start of the range asked, in UTC seconds.
    pub from: Option<i64>,
    /// The end of the range asked, in UTC seconds.
    pub to: Option<i64>,
    /// The most rows asked.
    pub limit: Option<usize>,
    /// The product's other words, by name.
    pub words: BTreeMap<String, String>,
    /// Ask the vendor even where a stored now answer is still reusable.
    pub refresh: bool,
}

impl Unit {
    /// The asked item's store and vendor text ([`Subject::key`]).
    pub fn symbol(&self) -> Option<String> {
        self.asked.as_ref().map(Subject::key)
    }
}

/// One non-bars product series or point: whose answer, of what, for which
/// class and symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductKey {
    /// Whose answer.
    pub provider: ProviderId,
    /// Of what.
    pub product: DataProduct,
    /// For which class.
    pub class: InstrumentClass,
    /// For which symbol; none for a market-wide product.
    pub symbol: Option<String>,
    /// For which equity session.
    pub session: EquitySession,
    /// `None` a range series; `Some(words)` the history of one now ask's
    /// answers, keyed by its words.
    pub asked: Option<String>,
}

impl ProductKey {
    /// Where plugin `provider` records `item` of its own `product`: the regular
    /// session, `asked` the product's declared words sorted, each one `words` omits at
    /// its default (`lens=gamma&units=usd`), `None` for a product of no words. The host
    /// writes under it and the hub reads under it.
    #[must_use]
    pub fn own(
        provider: ProviderId,
        product: DataProduct,
        class: InstrumentClass,
        item: Option<String>,
        words: &BTreeMap<String, String>,
    ) -> Self {
        let declared = product.own().map_or(&[][..], |own| own.words);
        let defaults = product.own().map_or(&[][..], |own| own.defaults);
        let asked: BTreeMap<&str, &str> = (declared.iter().zip(defaults))
            .map(|(word, default)| (*word, words.get(*word).map_or(*default, String::as_str)))
            .collect();
        let asked: Vec<String> = asked.iter().map(|(k, v)| format!("{k}={v}")).collect();
        Self {
            provider,
            product,
            class,
            symbol: item,
            session: EquitySession::Regular,
            asked: (!asked.is_empty()).then(|| asked.join("&")),
        }
    }

    /// Where the recorder keeps `provider`'s 1 s tape of `item`'s `product`
    /// (`quotes`, `depth` or `trades`); `None` for an item of no class.
    #[must_use]
    pub fn tape(provider: ProviderId, product: DataProduct, item: &Subject) -> Option<Self> {
        Some(Self {
            provider,
            product,
            class: item.class()?,
            symbol: Some(item.key()),
            session: EquitySession::Regular,
            asked: None,
        })
    }
}

/// One provider's scan for a hotlist on a market.
#[derive(Debug)]
pub struct Hotlist {
    /// The list's word, "gainers".
    pub list: &'static str,
    /// The market it ranks, "us".
    pub market: &'static str,
    /// Where it is asked among the providers ranking the list, lowest first,
    /// ahead of any preference: a scan whose rows carry prices before one
    /// whose rows name symbols alone.
    pub rank: u8,
    /// The words asking the provider's own scan.
    pub words: &'static [(&'static str, &'static str)],
}

/// One symbol's quotes now: the book and the last print, either absent; both
/// absent is no quote.
pub type Pair = (Option<QuoteTick>, Option<TradeTick>);

/// Today's forming daily bar as a vendor counts it.
#[derive(Debug, Clone, PartialEq)]
pub struct Day {
    /// The forming bar.
    pub bar: OHLCV,
    /// The provider that counts it.
    pub provider: ProviderId,
    /// UTC second of the newest trade the vendor's day counts.
    pub as_of: i64,
}

/// What a pull asked its vendor, which a parser may need beside its pages.
#[derive(Clone, Copy)]
pub struct Pulled {
    /// The bars' timeframe.
    pub timeframe: Timeframe,
    /// The session the bars cover.
    pub session: EquitySession,
    /// The range pulled, `[from, to)` in UTC seconds.
    pub span: (i64, i64),
    /// The pull's instant, which a parser cuts a day not yet served at.
    pub now: i64,
}

/// One streamed product for one item, its platform words typed. `class` is what it is
/// read as, a chain's its options'; `from` asks a replay (a historical-replay source only);
/// `expiry` a live option chain's expiration (a brokerage or a gateway venue); `right`,
/// `strike_min` and `strike_max` narrow a live chain (a gateway venue); `words` are a plugin
/// product's own, as asked, passed to its source; `session` is the consumer's filter, never the
/// source's, and an equity's alone.
#[derive(Debug, Clone, PartialEq)]
pub struct TickAsk {
    /// What the item is read as.
    pub class: InstrumentClass,
    /// The product streamed.
    pub product: DataProduct,
    /// The asked item.
    pub asked: Subject,
    /// Where a replay starts, in UTC seconds.
    pub from: Option<i64>,
    /// A live option chain's expiration.
    pub expiry: Option<jiff::civil::Date>,
    /// The side a live chain narrows to.
    pub right: Option<OptionRight>,
    /// The least strike a live chain narrows to.
    pub strike_min: Option<Decimal>,
    /// The greatest strike a live chain narrows to.
    pub strike_max: Option<Decimal>,
    /// The product's other words, by name.
    pub words: BTreeMap<String, String>,
    /// The equity session the consumer filters to.
    pub session: EquitySession,
}

impl TickAsk {
    /// The asked item's vendor text ([`Subject::key`]); a chain's is its
    /// underlying's.
    pub fn symbol(&self) -> String {
        self.asked.key()
    }

    /// Whether a live chain's `row` is outside the ask's `right` and strike bounds.
    pub fn narrows(&self, row: &ChainRow) -> bool {
        self.right.is_some_and(|right| row.right != right)
            || !strike_inside(row.strike, self.strike_min, self.strike_max)
    }
}

/// Whether `strike` is inside `[min, max]`, an absent bound open: the one
/// strike rule of a live chain and of a chain read.
pub fn strike_inside(strike: Decimal, min: Option<Decimal>, max: Option<Decimal>) -> bool {
    min.is_none_or(|min| strike >= min) && max.is_none_or(|max| strike <= max)
}

/// What a source sends its upstream's consumers.
#[derive(Debug, Clone, PartialEq)]
pub enum TickEvent {
    /// A top-of-book quote.
    Quote(QuoteTick),
    /// A trade print.
    Trade(TradeTick),
    /// An option print as its provider states it; the hub classes it.
    OptionPrint(OptionPrint),
    /// Every other product's frame, on the schema its get answers.
    Batch(RecordBatch),
    /// Terminal: nothing restarts this upstream while a consumer holds it.
    Lapsed(String),
    /// Not terminal: the source does not publish now, for the reason (its
    /// provider and hours); its next row is the resume.
    Shut(String),
    /// Terminal like `Lapsed`, before any row, and the ask's own doing: 400 a
    /// filter or budget to narrow, 404 what the vendor does not list.
    Refused {
        /// The HTTP status the ask is refused with.
        status: u16,
        /// The sentence the refusal carries.
        why: String,
    },
    /// Terminal for its provider: the plan does not stream this product. The
    /// hub learns it and moves each consumer to the next provider.
    PlanRefused(String),
}

/// Whether a spread's upstream streams it as one instrument, which a native
/// open that loses its place to another composes out of.
pub type Native = Arc<AtomicBool>;

/// What a plan grants one class.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClassGrant {
    /// How the class is accessed; none keeps the prior.
    pub access: Option<Access>,
    /// How deep its book goes; none keeps the prior.
    pub depth: Option<Depth>,
    /// The access of each product the plan grants apart.
    pub products: BTreeMap<DataProduct, Access>,
}

/// What one call to the vendor with a key learned. Only `Accepted` is sealed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyVerdict {
    /// The vendor served an authenticated call with it, or refused one only for
    /// that key's spent limit.
    Accepted,
    /// The vendor answered anything but a success, in its own words.
    Refused(String),
    /// No answer: the call timed out or never reached the vendor.
    Unreachable,
}

/// How long the vendor gets to answer a key's check. The verb blocks on it,
/// so an unreachable vendor costs the caller this and no more.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(5);

/// Which of a venue's environments an arm reaches. An account row carries the
/// `live` flag that picks it; the live link command seals the funded key
/// under its own vault record and writes the row that binds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Env {
    /// The venue's paper environment.
    Paper,
    /// The venue's live environment.
    Live,
}

impl Env {
    /// The word the chip and the wire name this environment by.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Env::Paper => "paper",
            Env::Live => "live",
        }
    }
}

/// Holds `facts`' fills declaration to its decoders: each entry names a
/// product it reads of that class and only that product's optional columns
/// ([`fills_of`]), and `filled`, the columns non-null in any row its fixture
/// decodes of `class` and `product` (before the kernel computes any), is the
/// declared set. A provider's decode tests call it on each product it reads.
///
/// # Panics
/// On a declaration that breaks either, naming the columns declared and filled.
pub fn assert_fills(
    facts: &super::Facts,
    class: InstrumentClass,
    product: DataProduct,
    filled: impl IntoIterator<Item = &'static str>,
) {
    let id = facts.id;
    for (n, (c, p, columns)) in facts.fills.iter().enumerate() {
        assert!(
            facts.reads.iter().any(|(rc, rp, _)| rc == c && rp == p),
            "{id}: fills {} {} it does not read",
            c.wire(),
            p.wire()
        );
        assert!(
            !facts.fills[..n]
                .iter()
                .any(|(oc, op, _)| oc == c && op == p),
            "{id}: fills {} {} twice",
            c.wire(),
            p.wire()
        );
        for column in *columns {
            assert!(
                fills_of(*p).contains(column),
                "{id}: {} {} has no optional column {column}",
                c.wire(),
                p.wire()
            );
        }
    }
    let declared: BTreeSet<&str> = (facts.fills.iter())
        .filter(|(c, p, _)| *c == class && *p == product)
        .flat_map(|(_, _, columns)| columns.iter().copied())
        .collect();
    let filled: BTreeSet<&str> = filled.into_iter().collect();
    assert_eq!(
        declared,
        filled,
        "{id}: {} {} declares fills {declared:?}, its rows fill {filled:?}",
        class.wire(),
        product.wire()
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vendor::Facts;

    const OPTION: InstrumentClass = InstrumentClass::Option;
    const CHAINS: DataProduct = DataProduct::Chains;

    fn facts(columns: &'static [&'static str]) -> Facts {
        Facts {
            id: "p",
            reads: &[(OPTION, CHAINS, Span::History)],
            fills: Box::leak(Box::new([(OPTION, CHAINS, columns)])),
            ..Facts::NONE
        }
    }

    #[test]
    fn fills_the_rows_fill_hold() {
        assert_fills(
            &facts(&["iv", "delta"]),
            OPTION,
            CHAINS,
            ["delta", "iv", "iv"],
        );
        assert_fills(&facts(&[]), InstrumentClass::Equity, CHAINS, []);
    }

    #[test]
    #[should_panic(expected = "declares fills {\"delta\", \"iv\"}, its rows fill {\"iv\"}")]
    fn a_declared_column_no_row_fills_fails() {
        assert_fills(&facts(&["iv", "delta"]), OPTION, CHAINS, ["iv"]);
    }

    #[test]
    #[should_panic(expected = "its rows fill {\"iv\", \"rho\"}")]
    fn a_filled_column_not_declared_fails() {
        assert_fills(&facts(&["iv"]), OPTION, CHAINS, ["iv", "rho"]);
    }

    #[test]
    #[should_panic(expected = "option chains has no optional column mid")]
    fn a_column_the_kernel_derives_is_no_fill() {
        assert_fills(&facts(&["mid"]), OPTION, CHAINS, ["mid"]);
    }

    #[test]
    #[should_panic(expected = "p: fills equity chains it does not read")]
    fn a_product_it_does_not_read_is_no_fill() {
        let facts = Facts {
            fills: &[(InstrumentClass::Equity, CHAINS, &[])],
            ..facts(&[])
        };
        assert_fills(&facts, OPTION, CHAINS, []);
    }
}
