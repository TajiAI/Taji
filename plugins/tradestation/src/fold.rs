//! Folding quote deltas onto held state.
//!
//! TradeStation quote streams are delta-encoded: the first frame per symbol is a
//! full snapshot (~30 fields) and later frames carry **only what changed**. Callers
//! of this crate expect whole books, so the fold happens here, once.
//!
//! **Scope: quotes only.** The *bar* stream sends no deltas -- all 537 frames of a
//! live capture carried an identical key set -- so nothing in this module applies
//! to bars.
//!
//! # What folding cannot do, and why that is stated in the type
//!
//! Under an absent-means-unchanged encoding, **a bid that is withdrawn at the
//! venue is indistinguishable from a bid that did not move**, and folding is,
//! structurally, carrying forward. A consumer that treats an absent side as
//! unknown rather than unchanged needs that distinction. No captured frame shows
//! a withdrawal transition, so whether TradeStation emits an explicit `Bid: 0` or
//! null is **unknown**.
//!
//! This module therefore does not pretend to resolve it. It preserves the one
//! distinction it *can* make honestly -- [`Book::has_never_priced`], a leg with no
//! book at all versus a leg whose book is merely unchanged -- and it exposes
//! [`Book::stale_fields`] so a consumer can see how old each folded field is
//! instead of receiving a snapshot that looks uniformly fresh.
//!
//! # The subtler hazard: a book state that never existed
//!
//! 60 of 121 observed frames carried `Bid` **XOR** `BidSize` -- sizes with no
//! prices, or the reverse. Folded naively, that publishes a *new* size against an
//! *old* price as though both were observed together, and stamps the result with a
//! fresh receipt time that affirms the freshness chain. The result is not stale
//! data; it is **a book state that never existed on the venue**, wearing a current
//! timestamp.
//!
//! [`Book::price_size_skew`] reports exactly those pairs. Whether a price-less
//! frame should affirm a leg's freshness at all is a modelling decision this crate
//! deliberately does not make -- it only makes the skew visible, because a
//! consumer that cannot see it cannot decide.
//!
//! Two primitives serve that, and they answer different questions.
//! `price_size_skew` is about the WHOLE BOOK: are the price and size it now
//! reports things that were ever true together? [`Book::observed_now`] is about
//! ONE FRAME: of the numbers in this book, which did the venue just restate? A
//! consumer deciding whether a frame is evidence about a leg's PRICE needs the
//! second, and cannot derive it from the first.
//!
//! How often that matters is measured, not assumed:
//! a run drove the
//! whole capture through the fold and finds **48 of 76 SPXW option frames** state
//! neither `Bid` nor `Ask`, against **4 of 45** on the futures leg in the same
//! capture. A consumer calibrated on futures would badly under-estimate it for
//! options.

use std::collections::BTreeMap;

use serde_json::Value;

/// Fields that are **sticky**: once seen, they persist until explicitly replaced.
///
/// `MarketFlags` is the one that matters. It appeared on only 3 of 121 observed
/// frames -- the snapshots -- so treating its absence as "no flags" would clear
/// the delayed/halted state on every delta and reinstate it once per reconnect.
const STICKY_FIELDS: &[&str] = &["MarketFlags", "Symbol"];

/// The price/size pairs whose joint freshness the walk depends on.
const PRICE_SIZE_PAIRS: &[(&str, &str)] =
    &[("Bid", "BidSize"), ("Ask", "AskSize"), ("Last", "LastSize")];

/// A folded book for one symbol.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Book {
    fields: BTreeMap<String, Value>,
    /// Per-field: the fold sequence at which it was last *explicitly* observed.
    /// This is what makes staleness measurable rather than assumed.
    observed_at: BTreeMap<String, u64>,
    seq: u64,
    ever_priced: bool,
}

impl Book {
    /// Has this leg **ever** carried a price?
    ///
    /// Distinct from "unchanged", and the distinction is load-bearing: a leg that
    /// has never priced has *no book*, and a consumer must not treat its absent
    /// fields as a quote it may act on.
    #[must_use]
    pub fn has_never_priced(&self) -> bool {
        !self.ever_priced
    }

    #[must_use]
    pub fn get(&self, field: &str) -> Option<&Value> {
        self.fields.get(field)
    }

    #[must_use]
    pub fn fields(&self) -> &BTreeMap<String, Value> {
        &self.fields
    }

    /// The current fold sequence -- how many frames have been folded in.
    #[must_use]
    pub fn seq(&self) -> u64 {
        self.seq
    }

    /// Fields not refreshed by the most recent frame, with how many folds ago they
    /// last were. A snapshot handed downstream looks uniformly current; this is the
    /// only way to see that it is not.
    #[must_use]
    pub fn stale_fields(&self) -> BTreeMap<String, u64> {
        self.observed_at
            .iter()
            .filter(|(_, at)| **at < self.seq)
            .map(|(k, at)| (k.clone(), self.seq - at))
            .collect()
    }

    /// Did the MOST RECENT frame explicitly restate `field`?
    ///
    /// The one thing folding destroys and no consumer can reconstruct from the
    /// folded book: **which of these numbers the venue just said.** Everything
    /// else on a [`Book`] is a whole-book value by construction, so a consumer
    /// holding one cannot tell a price the venue restated this instant from one
    /// carried forward, unchanged, since the opening snapshot.
    ///
    /// That distinction is not cosmetic downstream. A leg whose price froze but
    /// whose SIZE ticks every second keeps arriving in frames; if each of those
    /// frames is read as evidence about the price, the leg stays "fresh" to a
    /// staleness rail indefinitely while quoting a price nobody has restated --
    /// a phantom book wearing a current timestamp. A per-side freshness check
    /// is built from exactly this call.
    ///
    /// [`Self::stale_fields`] can answer the same question by absence, but only
    /// by allocating a map of every stale field and then reading a `None` from
    /// it. A per-field predicate is what a per-frame consumer actually wants,
    /// and asking it directly cannot be got wrong the way "absent from the stale
    /// set" can (a field that was NEVER observed is also absent from that set,
    /// and would read as fresh).
    ///
    /// Returns `false` for a field this book has never carried -- never observed
    /// is not observed now.
    #[must_use]
    pub fn observed_now(&self, field: &str) -> bool {
        self.observed_at
            .get(field)
            .is_some_and(|at| *at == self.seq)
    }

    /// Price/size pairs whose two halves were observed at different folds.
    ///
    /// Non-empty means the snapshot pairs a price and a size that were never on the
    /// book together. Returns `(price_field, size_field, folds_apart)`.
    #[must_use]
    pub fn price_size_skew(&self) -> Vec<(&'static str, &'static str, u64)> {
        PRICE_SIZE_PAIRS
            .iter()
            .filter_map(|(p, s)| {
                let (pa, sa) = (self.observed_at.get(*p)?, self.observed_at.get(*s)?);
                (pa != sa).then(|| (*p, *s, pa.abs_diff(*sa)))
            })
            .collect()
    }

    fn apply(&mut self, frame: &Value) {
        self.seq += 1;
        let Some(obj) = frame.as_object() else { return };
        for (k, v) in obj {
            if v.is_null() {
                // An explicit null is a positive statement, unlike absence. Preserve
                // it verbatim rather than folding it away -- if TradeStation ever
                // does signal withdrawal, this is the shape it would arrive in, and
                // silently dropping it would destroy the evidence.
                self.fields.insert(k.clone(), Value::Null);
                self.observed_at.insert(k.clone(), self.seq);
                continue;
            }
            self.fields.insert(k.clone(), v.clone());
            self.observed_at.insert(k.clone(), self.seq);
            if PRICE_SIZE_PAIRS.iter().any(|(p, _)| p == k) {
                self.ever_priced = true;
            }
        }
        // Sticky fields keep their prior value when absent; that is the default
        // behavior of a fold and is called out only because MarketFlags is the
        // field most likely to be "cleaned up" by a future reader.
        let _ = STICKY_FIELDS;
    }
}

/// Per-symbol fold state for one stream connection.
#[derive(Debug, Default)]
pub struct FoldState {
    books: BTreeMap<String, Book>,
}

impl FoldState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Fold one frame and return the resulting whole book.
    ///
    /// `symbol` is passed explicitly rather than read from the frame because a
    /// delta may omit `Symbol` -- and a fold keyed on a field the frame is allowed
    /// to omit would merge two instruments' books together.
    pub fn fold(&mut self, symbol: &str, frame: &Value) -> &Book {
        let b = self.books.entry(symbol.to_string()).or_default();
        b.apply(frame);
        b
    }

    #[must_use]
    pub fn book(&self, symbol: &str) -> Option<&Book> {
        self.books.get(symbol)
    }

    /// **Discard everything.** Called on every reconnect, without exception.
    ///
    /// Every reconnect replays a fresh snapshot burst. Merging that burst onto
    /// state held from before the disconnection is silent corruption: fields the
    /// venue changed while the connection was down would keep their pre-outage
    /// values, indefinitely, with no signal that anything was missed. Resetting
    /// costs one snapshot; merging costs correctness with no way to detect it.
    pub fn reset(&mut self) {
        self.books.clear();
    }

    #[must_use]
    pub fn symbols(&self) -> Vec<&str> {
        self.books.keys().map(String::as_str).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_snapshot_then_a_delta_yields_a_whole_book() {
        let mut s = FoldState::new();
        s.fold("SPXW", &json!({"Symbol":"SPXW","Bid":1.2,"BidSize":10,"Ask":1.4,"AskSize":8,"MarketFlags":{"IsDelayed":false}}));
        let b = s.fold("SPXW", &json!({"Ask":1.45}));
        assert_eq!(b.get("Ask"), Some(&json!(1.45)));
        assert_eq!(
            b.get("Bid"),
            Some(&json!(1.2)),
            "unchanged fields survive the fold"
        );
        assert!(b.get("MarketFlags").is_some(), "MarketFlags is sticky");
    }

    #[test]
    fn market_flags_survive_deltas_that_omit_them() {
        let mut s = FoldState::new();
        s.fold("SPXW", &json!({"Bid":1.0,"MarketFlags":{"IsDelayed":true}}));
        for _ in 0..20 {
            s.fold("SPXW", &json!({"Bid":1.1}));
        }
        // Clearing this on every delta would drop a delayed-data indicator and
        // reinstate it once per reconnect -- visible only in hindsight.
        assert_eq!(
            s.book("SPXW").unwrap().get("MarketFlags"),
            Some(&json!({"IsDelayed":true}))
        );
    }

    #[test]
    fn a_leg_with_no_price_is_distinguishable_from_one_that_is_merely_unchanged() {
        let mut s = FoldState::new();
        let b = s.fold(
            "WING",
            &json!({"Symbol":"WING","AskSize":0,"TradeTime":"2026-07-30T19:00:00Z"}),
        );
        assert!(b.has_never_priced(), "sizes and times are not a book");
        let b = s.fold("WING", &json!({"Bid":0.05}));
        assert!(!b.has_never_priced());
    }

    #[test]
    fn an_explicit_null_is_kept_because_it_is_the_only_shape_a_withdrawal_could_take() {
        let mut s = FoldState::new();
        s.fold("W", &json!({"Bid":0.05,"BidSize":3}));
        let b = s.fold("W", &json!({"Bid":null}));
        assert_eq!(b.get("Bid"), Some(&Value::Null));
        // Folding it away would leave 0.05 live and destroy the evidence that the
        // vendor said anything at all.
    }

    #[test]
    fn an_absent_field_is_carried_forward_and_that_is_exactly_the_unresolved_hazard() {
        let mut s = FoldState::new();
        s.fold("W", &json!({"Bid":0.05,"BidSize":3}));
        let b = s.fold("W", &json!({"Ask":0.10}));
        assert_eq!(b.get("Bid"), Some(&json!(0.05)));
        // This IS carry-forward. It cannot be distinguished from a withdrawal under
        // an absent-means-unchanged encoding. The staleness is at least visible:
        assert_eq!(b.stale_fields().get("Bid"), Some(&1));
    }

    /// The folded snapshot pairs a fresh size with a stale price.
    #[test]
    fn a_price_less_frame_produces_a_detectable_price_size_skew() {
        let mut s = FoldState::new();
        s.fold(
            "W",
            &json!({"Bid":1.20,"BidSize":10,"Ask":1.30,"AskSize":9}),
        );
        assert!(
            s.book("W").unwrap().price_size_skew().is_empty(),
            "a full snapshot is coherent"
        );

        // The representative observed late frame: sizes, no prices.
        let b = s.fold("W", &json!({"BidSize":25,"AskSize":40}));
        let skew = b.price_size_skew();
        assert_eq!(skew.len(), 2);
        assert!(
            skew.iter()
                .any(|(p, sz, d)| *p == "Bid" && *sz == "BidSize" && *d == 1)
        );
        // The book now says "bid 1.20 x 25" -- a pairing that never existed.
        assert_eq!(b.get("Bid"), Some(&json!(1.20)));
        assert_eq!(b.get("BidSize"), Some(&json!(25)));
    }

    /// The provenance folding destroys: after a size-only delta the book still
    /// reads `Bid 1.20`, and only `observed_now` can say the venue did not
    /// restate it.
    #[test]
    fn observed_now_separates_a_restated_price_from_a_carried_forward_one() {
        let mut s = FoldState::new();
        let b = s.fold(
            "W",
            &json!({"Bid":1.20,"BidSize":10,"Ask":1.30,"AskSize":9}),
        );
        assert!(
            b.observed_now("Bid") && b.observed_now("Ask"),
            "a snapshot states both"
        );

        let b = s.fold("W", &json!({"BidSize":25,"AskSize":40}));
        assert!(
            !b.observed_now("Bid"),
            "a size tick is not evidence about the price"
        );
        assert!(!b.observed_now("Ask"));
        assert!(
            b.observed_now("BidSize"),
            "what the frame DID say is still observed"
        );
        // The book reads identically to a restated one. That is the whole point.
        assert_eq!(b.get("Bid"), Some(&json!(1.20)));

        // One side restated is one side observed -- a pinned ask on a deep-OTM
        // wing while the bid moves is normal under a delta encoding, not a fault.
        let b = s.fold("W", &json!({"Bid":1.22}));
        assert!(b.observed_now("Bid"));
        assert!(!b.observed_now("Ask"));
    }

    /// A field the book has never carried must not read as observed. This is the
    /// failure mode the `stale_fields`-by-absence formulation has and this
    /// predicate does not: a never-seen field is absent from the stale set too.
    #[test]
    fn a_field_never_seen_is_not_observed_now_even_though_it_is_also_never_stale() {
        let mut s = FoldState::new();
        let b = s.fold("W", &json!({"BidSize":10}));
        assert!(!b.observed_now("Bid"));
        assert_eq!(
            b.stale_fields().get("Bid"),
            None,
            "and it is not in the stale set either"
        );
    }

    /// An explicit null IS a statement -- the one shape a withdrawal could take
    /// (see the sibling test above). It must read as observed, or the frame that
    /// carries the only withdrawal evidence would be the one treated as silent.
    #[test]
    fn an_explicit_null_counts_as_observed_because_the_venue_did_say_something() {
        let mut s = FoldState::new();
        s.fold("W", &json!({"Bid":0.05,"BidSize":3}));
        let b = s.fold("W", &json!({"Bid":null}));
        assert!(b.observed_now("Bid"));
    }

    #[test]
    fn a_coherent_update_of_both_halves_shows_no_skew() {
        let mut s = FoldState::new();
        s.fold("W", &json!({"Bid":1.20,"BidSize":10}));
        let b = s.fold("W", &json!({"Bid":1.25,"BidSize":11}));
        assert!(b.price_size_skew().is_empty());
    }

    #[test]
    fn reconnect_resets_rather_than_merges() {
        let mut s = FoldState::new();
        s.fold(
            "W",
            &json!({"Bid":1.20,"BidSize":10,"MarketFlags":{"IsDelayed":false}}),
        );
        s.reset();
        assert!(
            s.book("W").is_none(),
            "held state must not survive a reconnect"
        );

        // And the post-reconnect state starts clean: no pre-outage field can leak
        // through as though it were still current. A size-only first frame is the
        // sharpest case -- it proves the old Bid is gone rather than merely
        // overwritten, and that the leg is correctly reported as having no book.
        let b = s.fold("W", &json!({"BidSize":40}));
        assert_eq!(b.get("Bid"), None, "the pre-outage bid must not survive");
        assert_eq!(
            b.get("MarketFlags"),
            None,
            "not even sticky fields survive a reset"
        );
        assert!(b.has_never_priced(), "a size is not a book");
    }

    #[test]
    fn two_symbols_do_not_share_a_book_even_when_a_delta_omits_its_symbol() {
        let mut s = FoldState::new();
        s.fold("A", &json!({"Symbol":"A","Bid":1.0}));
        s.fold("B", &json!({"Symbol":"B","Bid":2.0}));
        s.fold("A", &json!({"Bid":1.5}));
        assert_eq!(s.book("A").unwrap().get("Bid"), Some(&json!(1.5)));
        assert_eq!(s.book("B").unwrap().get("Bid"), Some(&json!(2.0)));
        assert_eq!(s.symbols(), vec!["A", "B"]);
    }

    #[test]
    fn staleness_is_reported_in_folds_since_last_observation() {
        let mut s = FoldState::new();
        s.fold("W", &json!({"Bid":1.0,"Ask":2.0}));
        s.fold("W", &json!({"Ask":2.1}));
        s.fold("W", &json!({"Ask":2.2}));
        let b = s.book("W").unwrap();
        assert_eq!(b.stale_fields().get("Bid"), Some(&2));
        assert!(!b.stale_fields().contains_key("Ask"));
    }
}
