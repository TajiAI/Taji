//! Quote snapshot (REST) and quote stream.
//!
//! One REST call for a snapshot, one stream for updates, both folded through
//! [`crate::fold`] and framed through [`crate::stream`] exactly as
//! [`crate::barstream`] does for bars.
//!
//! # Endpoints
//!
//! | Call | URL | Builder |
//! |---|---|---|
//! | Snapshot | `GET /v3/marketdata/quotes/{symbols}` | [`quotes_url`] |
//! | Stream | `GET /v3/marketdata/stream/quotes/{symbols}` | [`stream_url`] |
//!
//! `{symbols}` is comma-joined, matching `symbols.rs`'s batch convention.
//! Documented: `tradestation-rs` (`github.com/antonio-hickey/tradestation-rs`),
//! `Quote::fetch` / `Quote::stream`.
//!
//! # `MarketFlags.IsDelayed` fails closed
//!
//! A delayed quote is a WRONG price, not a stale one -- pricing a spread off a
//! print that is actually several minutes old, while believing it live, is a
//! mispriced fill, not a late one. So [`decode_quotes_response`] never returns
//! a delayed quote in [`QuoteBatch::resolved`]; it is routed to
//! [`QuoteBatch::refused`] instead, scoped to that one symbol so one delayed leg
//! in a multi-leg batch does not hide the other legs' good prices.
//!
//! **A MISSING `MarketFlags` object is refused too, and harder: it fails the
//! whole batch decode, not just that symbol.** [`MarketFlags`] is modelled as a
//! REQUIRED field on the wire record, not `Option`, so serde itself refuses the
//! decode when the key is absent -- the same mechanism `symbols.rs` uses for a
//! missing `Root` (see its
//! `additive_vendor_field_is_tolerated_but_an_omission_is_not` test). Two
//! pieces of evidence support treating a snapshot's `MarketFlags` as required:
//!
//! - **Documented.** The reference client's snapshot type, `Quote`, declares
//!   `market_flags: MarketFlag` -- not `Option<MarketFlag>`. Only the DELTA
//!   type, `QuoteStreamUpdate`, makes it optional. This module only ever
//!   decodes the snapshot shape.
//! - **Measured.** In a 121-frame stream capture `MarketFlags` appears on
//!   exactly 3 frames -- the ones `fold.rs`'s `STICKY_FIELDS` comment
//!   identifies as the full snapshots, never on a delta. A REST snapshot
//!   response is the same "full record" shape as those 3 frames.
//!
//! Defaulting a missing `MarketFlags` to "assume not delayed" would silently
//! hand the caller a price it cannot distinguish from a live one, on the one
//! field this module exists to gate. (`symbols.rs`'s `decode_symbols_response`
//! likewise fails its whole call on one symbol missing a required field.)
//!
//! # The stream classifies four things, not one
//!
//! A stream frame can be a quote delta, a heartbeat, a stream-status change, or
//! a vendor error envelope. Documented: `StreamQuotesResp`'s four variants and
//! their discriminant keys -- `"Error"` present -> error, `"StreamStatus"`
//! present -> status, `"Heartbeat"` present -> heartbeat, otherwise -> quote.
//! [`crate::stream::Frame::classify`] carries out the FIRST split -- anything
//! with a `StatusCode` or `Error` key becomes [`crate::stream::Frame::Control`],
//! which [`QuoteStreamSession::next_batch`] turns into an `Err` before this
//! module ever sees it, via [`crate::stream::Frame::into_data`]. So a vendor
//! error envelope structurally cannot decode as a quote here: it never reaches
//! [`classify_and_fold`]. The remaining three classes are told apart by the
//! discriminant key.
//!
//! `Heartbeat` and `Status` are carried as the raw frame ([`serde_json::Value`])
//! rather than a typed payload. The heartbeat is measured,
//! `{"Heartbeat": 1, "Timestamp": "2026-08-02T17:58:08Z"}`, incrementing, at
//! **5.0 s** (gaps p50 5002 ms / max 5054 ms, n=3), so a read deadline over this
//! stream can be expressed in missed heartbeats. One capture from a shut market
//! is thin evidence for a schema, and `Status`'s payload is unobserved.
//!
//! # Sizes without prices are roughly half the traffic, not an edge case
//!
//! [`QuoteEvent::Quote`] carries the whole folded [`fold::Book`], so
//! `event.book.price_size_skew()` is one call away from anything that receives
//! an event. What a price-less delta should mean for a leg's freshness is
//! deliberately NOT decided here (see `fold.rs`'s module doc).
//!
//! # Evidence
//!
//! | Piece | Exercised against | Class |
//! |---|---|---|
//! | `Quote`/`MarketFlags` field names and types | `tradestation-rs` reference structs | documented |
//! | Sizes-without-prices delta shape | real frames | measured |
//! | Heartbeat / status / error discriminant KEYS | `tradestation-rs` `StreamQuotesResp::deserialize` | documented |
//! | Heartbeat / status payload SHAPE beyond the key | nothing | unknown, not asserted |
//! | The snapshot response ENVELOPE key (`"Quotes"`) | live `$SPX.X` and `$VIX1D.X` snapshots | measured |
//! | The stream route, auth, an encoded option symbol, the heartbeat | a live connect on two SPXW option symbols | measured |
//!
//! A wrong envelope key cannot pass silently:
//! `an_unrecognised_envelope_refuses_rather_than_returning_an_empty_batch`
//! makes the miss an `Err` naming `Quotes`.
//!
//! Option symbols contain a literal space, so both [`quotes_url`] and
//! [`stream_url`] percent-encode via [`url_encode_symbol`], which handles the
//! space and `$` (the index symbols) and nothing else, because nothing else has
//! been observed on this wire. The encoding is REQUEST-only: the vendor echoes
//! `Symbol` back decoded, and that decoded spelling is what the fold keys on.
//!
//! # The option SPREAD quote stream: the venue prices the whole spread
//!
//! Everything above streams ONE symbol at a time and leaves the arithmetic to
//! the consumer. `GET /v3/marketdata/stream/options/quotes` does the opposite:
//! it prices a whole multi-leg spread as a single instrument and publishes the
//! NET two-sided market, with greeks. It lives in this module because it is the
//! same endpoint family, the same framer, the same control-frame taxonomy and
//! the same encoding problem.
//!
//! Measured **2026-08-03 12:19 ET** against a live 0DTE SPXW iron condor.
//!
//! ## What this half of the module is, and the limit on it
//!
//! **Transport only.** Which side is executable is not settled by the capture.
//! The SIZE fields (next section) show the venue sizes exactly one side and
//! leaves the other at zero on all 209 frames -- one instrument, one ~30 s
//! window, two arms, and no fill. A sim fill cannot settle it either (a spread
//! with a 1.45 natural filled at 18.5 credit on sim).
//!
//! What the size evidence licenses is **naming which side carries size**, which
//! is a wire fact. What it does not license is this module choosing a side.
//! There is still **no `credit()`, no `natural()`, no `executable_side()`, no
//! start-price helper and no walk logic**. [`SpreadQuote`] exposes `bid`, `ask`,
//! `bid_size`, `ask_size` and `mid` exactly as the venue publishes them; the
//! reviewed consumer chooses. An accessor that picked a side would turn a
//! measurement with a live caveat on it into a silent default.
//!
//! ## Which side carries size, and the sign trap that hides it
//!
//! Measured over both committed tapes, every priced frame:
//!
//! | Tape | frames | `BidSize` | `AskSize` |
//! |---|---|---|---|
//! | signed arm | 104 | **0 on 104 of 104** | 20 (x80), 8 (x9), 22 (x6), 24 (x6), 10 (x3) |
//! | all-positive arm | 105 | **0 on 105 of 105** | 20 (x66), 24 (x34), 4 (x5) |
//!
//! The ask size moves around realistically while the bid carries no size at all,
//! so this is not "the venue omits sizes" -- it is one side with depth and one
//! side indicative.
//!
//! Cross-referenced against per-leg quotes at the same moment, made up here
//! (`P7560` 1.00/1.10, `P7510` 0.30/0.40, `C7620` 0.10/0.20, `C7670`
//! 0.00/0.10), the sized side is the one that **crosses the spread on every
//! leg**, on both arms:
//!
//! | Arm | Venue `Ask` | Leg arithmetic it reproduces | Size |
//! |---|---|---|---|
//! | signed (short P7560/C7620, long P7510/C7670) | `-0.60` | shorts at the BID, longs at the ASK: `1.00 - 0.40 + 0.10 - 0.10 = 0.60` | **populated** |
//! | signed -- other end | `Bid -1.00` | shorts at the ask, longs at the bid: `1.10 - 0.30 + 0.20 - 0.00 = 1.00` | **zero** |
//! | all-positive (four longs) | `1.80` | sum of the four leg ASKS: `1.10 + 0.40 + 0.20 + 0.10 = 1.80` | **populated** |
//! | all-positive -- other end | `Bid 1.20..1.30` | does not reproduce the leg-bid sum (1.40) -- see below | **zero** |
//!
//! So on both arms `Ask` is the pay-up side -- the smaller credit on the credit
//! arm, the larger debit on the debit arm -- and it is the side with size.
//!
//! **The trap.** On a signed spread the more
//! negative number is the LARGER credit, so `Bid -1.00` reads as the better
//! sale and `Ask -0.60` as the worse one. It is the wrong way round: `-1.00` is
//! the side with zero size. **The sized number is the less attractive one, and
//! the attractive one is unsized.** A credit walk that "starts at the bid"
//! because the bid is the bigger credit starts at the side the venue never
//! sized.
//!
//! Two honesty notes on the cross-reference above:
//!
//! - The signed arm's per-leg comparison is **contemporaneous** -- the legs
//!   were snapshotted immediately before opening that arm. The
//!   all-positive arm ran after it, so its comparison spans ~30-60 s of drift;
//!   that is why its `Bid` does not reproduce the leg-bid sum, and it is why
//!   the ask-side match there is corroboration rather than a second independent
//!   measurement.
//! - The size asymmetry is the primary fact. The arithmetic agreement is
//!   consistent with it and is not independent proof of it.
//!
//! If the venue ever starts sizing the bid, this section is what has to be re-read.
//!
//! ## `Ratio` sign encodes leg direction, and the control arm is what proves it
//!
//! The capture ran two arms over the SAME four leg symbols at the same moment,
//! differing only in the ratios:
//!
//! | Arm | `legs[N].Ratio` | Net `Bid` / `Ask` / `Mid` | Tape |
//! |---|---|---|---|
//! | signed | `-1 / +1 / -1 / +1` | `-1.00` / `-0.60` / `-0.80` | signed tape |
//! | all-positive (control) | `+1 / +1 / +1 / +1` | `1.30` / `1.80` / `1.55` | all-positive tape |
//!
//! The control is what makes the finding falsifiable rather than a story fitted
//! to one number: all-`+1` describes BUYING four contracts -- a different
//! structure -- and it returns a debit of a different magnitude on the same
//! legs. A negative ratio is how a short leg is expressed, and **negative = a
//! credit**, the same convention `LimitPrice` uses on a placement.
//!
//! The magnitudes are ours too. Per-leg quotes at the same instant, made up (`P7560`
//! 1.00/1.10, `P7510` 0.30/0.40, `C7620` 0.10/0.20, `C7670` 0.00/0.10) sums by
//! hand to a net of 0.60 at one end and 1.00 at the other; the venue quoted
//! `[-1.00, -0.60]`. So the venue computes what we compute and publishes both
//! ends. That establishes nothing about WHICH end fills.
//!
//! [`SpreadLegDirection`] exists so that sign is never a bare integer at a call
//! site. Flipping a `-1` to a `1` turns a credit spread into a debit structure
//! and the request stays perfectly well-formed, so the venue cannot catch it;
//! the type is the only place it can be caught.
//!
//! ## Leg indexes are unrepresentable rather than validated
//!
//! `legs[N].Symbol` / `legs[N].Ratio` must be indexed **sequentially from
//! zero**. Rather than validate that late, [`SpreadLegs`] owns the indexing
//! outright: a caller supplies an ordered set of [`SpreadLeg`]s and never sees
//! an index at all, and [`spread_stream_url`] assigns `0..n` from position.
//! There is no API surface through which a non-sequential or non-zero-based
//! request can be expressed.
//!
//! Whether the parameters' ORDER within the query string matters is
//! unmeasured: the only ordering ever sent is the one [`spread_stream_url`]
//! emits, `Symbol` then `Ratio` per leg in ascending index order.
//!
//! ## Every frame is a whole quote -- this stream is NOT delta-encoded
//!
//! [`crate::fold`] is deliberately **not** used here, and that is a measured
//! decision rather than an assumption. Across all **209** captured frames (104
//! signed + 105 control):
//!
//! | Observation | Count | What it rules out |
//! |---|---|---|
//! | frames carrying the identical 28-key set | 209 of 209 | a delta encoding, which by definition varies the key set |
//! | frames carrying static fields (`Legs`, `Strikes`, `DailyOpenInterest`) | 209 of 209 | a delta encoding, which omits what did not change |
//! | frames carrying a `Symbol` field | **0** | folding at all: `FoldState::fold` is keyed on a symbol this payload does not have, and a spread is not one symbol |
//!
//! Contrast the per-symbol quote stream above, where `MarketFlags` appeared on 3
//! of 121 frames and 60 of 121 carried a size without its price. Nothing of that
//! shape occurs here.
//!
//! The failure mode if that ever changes is loud, not silent: every
//! core field of [`SpreadQuote`] is REQUIRED, so a partial frame is a
//! decode refusal naming the missing field, never a half-filled quote. **That
//! refusal is the alarm that this decision needs re-measuring** -- it is not a
//! bug to be patched with a default.
//!
//! ## Cadence: ~20x the per-symbol stream, and no heartbeat at all
//!
//! | Stream | p50 | p95 | max |
//! |---|---|---|---|
//! | spread (signed arm) | **48 ms** | 942 ms | 978 ms |
//! | spread (control arm) | 20 ms | 981 ms | -- |
//! | per-symbol quote stream | 1000 ms (conflated floor) | ~1030 ms | -- |
//!
//! The per-symbol stream conflates to at most one frame per second; this one
//! does not appear to.
//!
//! **Neither arm received a single heartbeat**. The per-symbol stream heartbeats
//! at 5.0 s; a consumer of the
//! SPREAD stream **cannot** express a read deadline in missed heartbeats,
//! because none were observed to miss. What a quiet spread book emits is
//! unmeasured -- the capture ran on a busy 0DTE spread mid-session. The
//! heartbeat and status branches in [`classify_spread_frame`] are kept anyway
//! and are load-bearing rather than decorative: a heartbeat frame reaching the
//! required-field decode would be a spurious hard error on a healthy stream.
//!
//! ## Greeks are present, finite, and `Option` -- never zero
//!
//! Ten fields (`Delta`, `Gamma`, `Theta`, `Vega`, `Rho`, `ImpliedVolatility`,
//! `IntrinsicValue`, `ExtrinsicValue`, `TheoreticalValue`,
//! `TheoreticalValue_IV`), all present and all finite on all 209 frames of a
//! **0DTE** spread, which is where greeks most plausibly blow up.
//!
//! They are modelled as [`SpreadGreeks`] behind an `Option`, because the request
//! carries `enableGreeks` and a caller may set it false. The absence rule is
//! all-or-none and it never defaults a field: zero of ten present ->
//! `None`; ten of ten -> `Some`; anything between -> a refusal naming the
//! missing fields. Which fields `enableGreeks=false` actually drops is
//! **unmeasured** -- only `true` was ever sent -- so the grouping is a
//! hypothesis from the parameter's name, and the partial case refuses rather
//! than guessing at it.
//!
//! Per the vendor spec the greeks use 90-day historical volatility of the
//! underlying, the Bjerksund-Stensland model, and **the ASK price as the price
//! of the option**. That last clause is worth a consumer's attention: the greeks
//! are not symmetric in the side of the market a credit seller cares about. This
//! module records it and does not correct for it.
//!
//! ## The `Probability*` fields: on a one-leg frame only
//!
//! `ProbabilityITM`, `ProbabilityOTM`, `ProbabilityBE` and their `_IV` variants
//! (the vendor's documented response schema) arrive on a ONE-leg frame
//! (2026-10-10) and on **none** of the
//! 209 captured multi-leg frames, with `enableGreeks=true`:
//!
//! - They are not modelled on [`SpreadQuote`]: the hub reads them off a one-leg
//!   frame per contract; [`SPREAD_PROBABILITY_FIELDS`] is the key list.
//! - The captures show the multi-leg
//!   absence and the one-leg
//!   presence.
//!
//! ## Constraints and remaining unknowns
//!
//! | Item | Status |
//! |---|---|
//! | [`MAX_CONCURRENT_SPREAD_STREAMS`] = 10 | documented vendor cap; `ratelimit::RateLimits` holds it per sign-in and `http::TsClient::get_stream` takes a place |
//! | response content type is the v2 stream envelope on a v3 path | same as every market-data stream here -- see [`crate::STREAM_CONTENT_TYPE`] |
//! | `[` `]` `.` unencoded in the query PARAMETER names | measured: the accepted URL carries them raw |
//! | heartbeat / status frames on THIS endpoint | never observed; branches retained, payloads not asserted |
//! | behavior of a quiet or halted spread book | unmeasured |
//! | `enableGreeks=false` response shape | unmeasured; never sent |
//! | ratio magnitudes other than 1 | sent per the API spec ([`SpreadLeg::times`]); unmeasured |
//! | which end of the published market is executable | **open, and deliberately not decided here** |

use std::time::Duration;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::Value;

use crate::error::{Result, TsError};
use crate::fold::{self, FoldState};
use crate::stream::FrameReader;

// ------------------------------------------------------------- snapshot --

/// Accept a JSON string and parse it as `f64`. Every numeric value in a
/// TradeStation quote arrives as a JSON string (see the module doc's citation
/// table), never a bare number, so this does not accept a JSON number.
fn de_num_str<'de, D>(d: D) -> std::result::Result<f64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let s = String::deserialize(d)?;
    s.parse::<f64>().map_err(serde::de::Error::custom)
}

/// `MarketFlags` on a quote. All four fields, matching the documented
/// `MarketFlag` struct (`tradestation-rs`) and the captured shape
/// (e.g.
/// `"MarketFlags":{"IsDelayed":false,"IsHardToBorrow":false,"IsBats":false,"IsHalted":false}`).
///
/// `deny_unknown_fields` is deliberately NOT applied -- see the module doc's
/// capture table and `symbols.rs`'s identical stance on a vendor envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct MarketFlags {
    #[serde(rename = "IsBats")]
    pub is_bats: bool,
    /// The load-bearing field. See the module doc's "`MarketFlags.IsDelayed`
    /// fails closed" section.
    #[serde(rename = "IsDelayed")]
    pub is_delayed: bool,
    #[serde(rename = "IsHalted")]
    pub is_halted: bool,
    #[serde(rename = "IsHardToBorrow")]
    pub is_hard_to_borrow: bool,
}

/// The wire record for one snapshot quote. Crate-private: nothing outside this
/// module may hold a quote whose `TradeTime` is still an unparsed vendor
/// string. Only the fields a 0DTE iron-condor consumer acts on are modelled --
/// the two-sided market to price a leg, size to size a fill, open interest for
/// a liquidity screen, `TradeTime` for freshness, and `MarketFlags` for the
/// fail-closed gate. `market_flags` is REQUIRED (not `Option`) -- see the
/// module doc for why that is the argued decision, not an oversight.
/// Its numbers are JSON strings, read as `Decimal` exactly.
#[derive(Debug, Clone, Deserialize)]
struct RawQuote {
    #[serde(rename = "Symbol")]
    symbol: String,
    #[serde(rename = "Bid")]
    bid: Decimal,
    #[serde(rename = "BidSize")]
    bid_size: Decimal,
    #[serde(rename = "Ask")]
    ask: Decimal,
    #[serde(rename = "AskSize")]
    ask_size: Decimal,
    #[serde(rename = "Last")]
    last: Decimal,
    #[serde(rename = "LastSize")]
    last_size: Decimal,
    #[serde(rename = "Volume")]
    volume: Decimal,
    #[serde(rename = "DailyOpenInterest")]
    daily_open_interest: Decimal,
    #[serde(rename = "TradeTime")]
    trade_time: String,
    #[serde(rename = "MarketFlags")]
    market_flags: MarketFlags,
}

/// A decoded snapshot quote, never delayed (a delayed record never reaches
/// this type -- see [`decode_quotes_response`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Quote {
    pub symbol: String,
    pub bid: Decimal,
    pub bid_size: Decimal,
    pub ask: Decimal,
    pub ask_size: Decimal,
    pub last: Decimal,
    pub last_size: Decimal,
    pub volume: Decimal,
    pub daily_open_interest: Decimal,
    pub trade_time: DateTime<Utc>,
    pub market_flags: MarketFlags,
}

impl Quote {
    fn from_raw(r: RawQuote) -> Result<Self> {
        let trade_time: DateTime<Utc> = r.trade_time.parse().map_err(|e| {
            // A quote timestamp is not a bar-interval boundary, so this is
            // deliberately `UnrecognizedValue` rather than `TsError::Stamp` --
            // `Stamp`'s own doc scopes it to the open/close bar-stamp seam
            // (`stamp.rs`), and reusing it here would blur that boundary.
            TsError::UnrecognizedValue(format!("TradeTime {:?} on {}: {e}", r.trade_time, r.symbol))
        })?;
        Ok(Self {
            symbol: r.symbol,
            bid: r.bid,
            bid_size: r.bid_size,
            ask: r.ask,
            ask_size: r.ask_size,
            last: r.last,
            last_size: r.last_size,
            volume: r.volume,
            daily_open_interest: r.daily_open_interest,
            trade_time,
            market_flags: r.market_flags,
        })
    }
}

/// Why a quote was withheld from [`QuoteBatch::resolved`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuoteRefusalReason {
    /// `MarketFlags.IsDelayed == true`.
    ///
    /// **Never once observed set by a real server.** `false` on a book 46 h
    /// stale; and `false` on `NQU26.D` -- TradeStation's own delayed symbol
    /// family -- in the SAME response that priced `NQU26` 254 points away and
    /// 52.8 h fresher (2026-08-02,
    /// see also the `.D`
    /// note in `symbols.rs`). The branch is retained because failing closed on
    /// a flag that never fires costs nothing, but nothing downstream may treat
    /// it as a freshness or an entitlement control.
    Delayed,
    /// The vendor returned this symbol in `Errors[]` rather than `Quotes[]`:
    /// it has no price to give. Carries the vendor's message verbatim, e.g.
    /// `"FAILED, INVALID SYMBOL"`.
    ///
    /// **Why this is a refusal and not a silent drop.** A decoder that read only
    /// `Quotes[]` would make a symbol the venue rejected vanish: absent from
    /// `resolved`, absent from `refused`, reported nowhere. A
    /// caller pricing a four-leg spread would get three legs back with no
    /// indication the fourth had been rejected -- fail-OPEN, in the one place
    /// a freshness probe needs the opposite. Routing it here makes
    /// `resolved.len() + refused.len()` equal the number of symbols asked for,
    /// which is a property a caller can actually assert on.
    VendorRejected(String),
}

/// One entry of the response's `Errors[]`. Both keys REQUIRED: the two
/// the vendor documents and the two measured on the wire
/// (`{"Error":"FAILED, INVALID SYMBOL","Symbol":"ZZQQNOTREAL"}`, 2026-08-02).
#[derive(Debug, Clone, Deserialize)]
struct RawQuoteError {
    #[serde(rename = "Symbol")]
    symbol: String,
    #[serde(rename = "Error")]
    error: String,
}

/// One symbol the decode refused to hand back as a live price.
#[derive(Debug, Clone, PartialEq)]
pub struct QuoteRefusal {
    pub symbol: String,
    pub reason: QuoteRefusalReason,
}

/// The decoded batch: quotes safe to price off, and quotes refused. Shaped
/// after `symbols.rs`'s `SymbolBatch` deliberately, per this task's brief.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct QuoteBatch {
    pub resolved: Vec<Quote>,
    pub refused: Vec<QuoteRefusal>,
}

/// Decode a `GET /v3/marketdata/quotes/{symbols}` body.
///
/// Refuses the WHOLE call (not just one symbol) when a quote object is missing
/// a required field, `MarketFlags` included -- see the module doc. Two things
/// are different and are scoped to their own symbol instead: a DELAYED quote,
/// which is well-formed but must not be priced off; and a symbol the vendor
/// put in `Errors[]`, which has no price at all. Both land in
/// [`QuoteBatch::refused`], so that for a well-formed response
/// `resolved.len() + refused.len()` is the number of symbols asked for.
///
/// `Errors` is OPTIONAL on the wire -- a batch where every symbol resolves
/// omits the key entirely (measured 2026-08-02) -- so its absence is normal
/// and is not an error. `Quotes` stays required.
pub fn decode_quotes_response(body: &Value) -> Result<QuoteBatch> {
    let arr = body
        .get("Quotes")
        .and_then(Value::as_array)
        .ok_or_else(|| TsError::InvalidRequest("quotes response carries no Quotes array".into()))?;
    let mut resolved = Vec::new();
    let mut refused = Vec::new();
    for v in arr {
        let raw: RawQuote = serde_json::from_value(v.clone())?;
        let q = Quote::from_raw(raw)?;
        if q.market_flags.is_delayed {
            refused.push(QuoteRefusal {
                symbol: q.symbol,
                reason: QuoteRefusalReason::Delayed,
            });
        } else {
            resolved.push(q);
        }
    }
    // Deliberately NOT `unwrap_or_default` on a malformed entry: an `Errors[]`
    // element that does not carry the two documented keys is a shape this
    // decoder has not seen, and guessing at it would reintroduce exactly the
    // silent drop this block exists to close.
    if let Some(errs) = body.get("Errors") {
        let errs = errs.as_array().ok_or_else(|| {
            TsError::InvalidRequest("quotes response carries a non-array Errors".into())
        })?;
        for e in errs {
            let raw: RawQuoteError = serde_json::from_value(e.clone())?;
            refused.push(QuoteRefusal {
                symbol: raw.symbol,
                reason: QuoteRefusalReason::VendorRejected(raw.error),
            });
        }
    }
    Ok(QuoteBatch { resolved, refused })
}

/// The most symbols `GET /v3/marketdata/quotes/{symbols}` accepts in ONE
/// request.
///
/// > "List of valid symbols in comma separated format; for example
/// > `"MSFT,BTCUSD"`. **No more than 100 symbols per request.**"
///
/// (the v3 OpenAPI document
/// -- the `symbols` path parameter of `GetQuoteSnapshots`, read directly.)
///
/// **This is not the same number as
/// [`crate::symbols::MAX_SYMBOL_DETAIL_SYMBOLS`]**, which is 50. Those two
/// endpoints differ by one path segment and take identically-shaped
/// comma-joined lists, which is exactly what makes them easy to conflate; see
/// [`crate::enforce_batch_cap`] for the full table and for why no shared
/// constant is used.
pub const MAX_QUOTE_SNAPSHOT_SYMBOLS: usize = 100;

/// The most symbols `GET /v3/marketdata/stream/quotes/{symbols}` accepts in ONE
/// request.
///
/// > "List of valid symbols in comma separated format; for example
/// > `"MSFT,BTCUSD"`. **No more than 100 symbols per request.**"
///
/// (same file as [`MAX_QUOTE_SNAPSHOT_SYMBOLS`], line 7202 -- the `symbols`
/// path parameter of `GetQuoteChangeStream`.)
///
/// Numerically equal to [`MAX_QUOTE_SNAPSHOT_SYMBOLS`] today and deliberately
/// **not** an alias of it: these are two separate sentences on two separate
/// endpoints in the vendor's own spec, and this crate has no evidence they are
/// one fact. Aliasing them would make a future divergence unrepresentable --
/// the same mistake as sharing a constant with the 50-cap endpoint, one step
/// less obvious.
pub const MAX_QUOTE_STREAM_SYMBOLS: usize = 100;

/// Symbols must be non-empty, comma-free individually, and no more numerous
/// than the calling endpoint's documented cap -- shared by [`quotes_url`] and
/// [`stream_url`], mirroring `symbols_url`'s own validation. The empty/comma
/// checks stay duplicated rather than imported because `symbols.rs`'s are
/// private to its own module and the logic is trivial. The COUNT check is NOT
/// duplicated: it is the one piece of policy that differs between endpoints
/// only by a number, so it lives once in [`crate::enforce_batch_cap`] alongside
/// the table of every cap, and each caller supplies its own constant.
///
/// `max` is the caller's per-endpoint constant and `endpoint` is the path it
/// names, so the refusal says WHICH cap was exceeded rather than just "too
/// many".
fn validate_symbol_batch(symbols: &[String], max: usize, endpoint: &str) -> Result<()> {
    if symbols.is_empty() {
        return Err(TsError::InvalidRequest(
            "quote symbol batch is empty".into(),
        ));
    }
    crate::enforce_batch_cap(symbols.len(), max, endpoint, "symbol")?;
    if let Some(bad) = symbols
        .iter()
        .find(|s| s.trim().is_empty() || s.contains(','))
    {
        return Err(TsError::InvalidRequest(format!(
            "symbol {bad:?} is empty or contains a comma (the batch separator)"
        )));
    }
    Ok(())
}

/// Percent-encode the two characters a real TradeStation symbol carries that a
/// URL **path segment** cannot: a literal space and `$`.
///
/// Not a general URL encoder, and deliberately so -- both characters are
/// measured, not anticipated. The space comes from the option grammar
/// (`"SPXW 260731C7500"`, real frames,
/// and the output form of [`crate::occ::occ_to_tradestation`]); the `$` from the
/// index symbols `$SPX.X` / `$VIX1D.X`. Everything else these symbols contain is
/// ASCII alphanumeric or `.`, which a path segment passes through unchanged, and
/// encoding characters that have never appeared on this wire would be
/// unevidenced generality.
///
/// `%20` rather than `+`: this is a path segment, not a query string, and `+` is
/// a literal plus there.
///
/// **The encoding is for the REQUEST only.** The vendor echoes `Symbol` back
/// DECODED (`"Symbol":"SPXW 260731C7500"` in the same capture), and that decoded
/// spelling is what [`crate::fold::FoldState`] keys on and what a consumer
/// compares against. Encoding a symbol into anything a consumer then holds would
/// break that match.
fn url_encode_symbol(symbol: &str) -> String {
    symbol
        .replace('%', "%25")
        .replace(' ', "%20")
        .replace('$', "%24")
}

/// `GET /v3/marketdata/options/expirations/{underlying}`: an equity's or an
/// index's expirations, each `{Date, Type, Root}`.
#[must_use]
pub fn expirations_url(underlying: &str) -> String {
    crate::v3_url(&format!(
        "marketdata/options/expirations/{}",
        url_encode_symbol(underlying)
    ))
}

/// `GET /v3/marketdata/options/strikes/{underlying}`: the single-leg strikes
/// for `expiration` (the spec's `MM-DD-YYYY`), else the vendor's next one.
#[must_use]
pub fn strikes_url(underlying: &str, expiration: Option<jiff::civil::Date>) -> String {
    let url = crate::v3_url(&format!(
        "marketdata/options/strikes/{}",
        url_encode_symbol(underlying)
    ));
    match expiration {
        Some(date) => format!("{url}?expiration={}", date.strftime("%m-%d-%Y")),
        None => url,
    }
}

/// `GET /v3/marketdata/stream/marketdepth/aggregates/{symbol}`: the book, asked
/// at the vendor's default `maxlevels` of 20 (MNQZ26 streamed 10 a side), each
/// frame `{Bids, Asks}` of one `{Price, TotalSize, TotalOrderCount, LatestTime,
/// ..}` per price, best first (OpenAPI `MarketDepthAggregate`: bids high to low,
/// asks low to high).
#[must_use]
pub fn depth_stream_url(symbol: &str) -> String {
    crate::v3_url(&format!(
        "marketdata/stream/marketdepth/aggregates/{}",
        url_encode_symbol(symbol)
    ))
}

/// `GET /v3/marketdata/stream/options/chains/{underlying}`: single-leg spreads
/// around the last price on `expiration` (the spec's `MM-DD-YYYY`), else the
/// vendor's next one, one frame per spread (OpenAPI `Spread`: greeks, the
/// market, `Strikes`, `Legs`). `right` is `optionType`; the vendor takes no
/// strike bound, so the strikes centre the stream (`priceCenter`) and
/// `strikeProximity` 50 spreads either side covers the window's 20 strikes at any
/// spacing it shows: the caller drops the rows outside the bounds.
#[must_use]
pub fn chain_stream_url(
    underlying: &str,
    expiration: Option<jiff::civil::Date>,
    right: Option<taji_plugin::vendor::brokerage::OptionRight>,
    (strike_min, strike_max): (Option<Decimal>, Option<Decimal>),
) -> String {
    use taji_plugin::vendor::brokerage::OptionRight;
    let url = crate::v3_url(&format!(
        "marketdata/stream/options/chains/{}",
        url_encode_symbol(underlying)
    ));
    let mut query = Vec::new();
    if let Some(date) = expiration {
        query.push(format!("expiration={}", date.strftime("%m-%d-%Y")));
    }
    if let Some(right) = right {
        let side = match right {
            OptionRight::Call => "Call",
            OptionRight::Put => "Put",
        };
        query.push(format!("optionType={side}"));
    }
    let center = match (strike_min, strike_max) {
        (Some(min), Some(max)) => Some((min + max) / Decimal::TWO),
        (one, other) => one.or(other),
    };
    if let Some(center) = center {
        query.push(format!("priceCenter={}", center.normalize()));
        query.push("strikeProximity=50".to_string());
    }
    if query.is_empty() {
        url
    } else {
        format!("{url}?{}", query.join("&"))
    }
}

/// `GET /v3/marketdata/symbollists/cryptopairs/symbolnames`: every crypto
/// pair, which "cannot be traded".
#[must_use]
pub fn crypto_pairs_url() -> String {
    crate::v3_url("marketdata/symbollists/cryptopairs/symbolnames")
}

/// Build the snapshot URL, percent-encoding each symbol for the path segment.
/// Refuses a batch over [`MAX_QUOTE_SNAPSHOT_SYMBOLS`].
pub fn quotes_url(symbols: &[String]) -> Result<String> {
    validate_symbol_batch(
        symbols,
        MAX_QUOTE_SNAPSHOT_SYMBOLS,
        "/v3/marketdata/quotes/{symbols}",
    )?;
    let joined = symbols
        .iter()
        .map(|s| url_encode_symbol(s))
        .collect::<Vec<_>>()
        .join(",");
    Ok(crate::v3_url(&format!("marketdata/quotes/{joined}")))
}

// --------------------------------------------------------------- stream --

/// Build the quote-stream URL, percent-encoding each symbol for the path
/// segment. See [`url_encode_symbol`]. Refuses a batch over
/// [`MAX_QUOTE_STREAM_SYMBOLS`] -- its OWN constant, not the snapshot's, even
/// though the two hold the same value today.
pub fn stream_url(symbols: &[String]) -> Result<String> {
    validate_symbol_batch(
        symbols,
        MAX_QUOTE_STREAM_SYMBOLS,
        "/v3/marketdata/stream/quotes/{symbols}",
    )?;
    let joined = symbols
        .iter()
        .map(|s| url_encode_symbol(s))
        .collect::<Vec<_>>()
        .join(",");
    Ok(crate::v3_url(&format!("marketdata/stream/quotes/{joined}")))
}

/// One event from the quote stream, after classification.
#[derive(Debug, Clone, PartialEq)]
pub enum QuoteEvent {
    /// A folded quote delta -- the WHOLE book for `symbol` after this frame,
    /// not just what changed. `symbol` is carried alongside `book` rather than
    /// read back out of it: `fold.rs`'s own `FoldState::fold` keys on the
    /// symbol the CALLER supplies, not on a `"Symbol"` field the frame is
    /// allowed to omit, so `book.get("Symbol")` is not guaranteed to agree
    /// with (or even contain) the key this event was folded under.
    ///
    /// Call `book.price_size_skew()` to see whether this update paired a fresh
    /// size with a stale price rather than an update that never happened
    /// coherently at the venue -- see the module doc.
    Quote { symbol: String, book: fold::Book },
    /// The vendor's keep-alive frame, carried raw -- see the module doc for why
    /// this is not a typed payload.
    Heartbeat(Value),
    /// A stream state transition (closed / opened / paused / resumed per the
    /// documented shape), carried raw for the same reason as `Heartbeat`.
    Status(Value),
}

/// Classify one already-framed, already-non-control JSON value and, if it is a
/// quote, fold it. The function [`QuoteStreamSession::next_batch`] calls once
/// per frame -- pulled out as a free function so it is testable without a live
/// `reqwest::Response` (there is no wiremock-free way to construct one, and
/// this crate's own `barstream.rs` precedent does not attempt to; this module
/// goes further by keeping the per-frame logic itself independently testable).
///
/// A frame that is neither a heartbeat nor a status update must carry
/// `"Symbol"` to be folded -- `fold.rs`'s own doc allows a delta to omit it,
/// but only because a SINGLE-symbol fold can fall back to "the one symbol this
/// connection has". A multi-symbol quote stream (this module's normal case --
/// a spread's legs share one connection) has no
/// safe fallback: guessing which book an omitted-`Symbol` delta belongs to
/// risks folding one leg's update onto another leg's book. So this function
/// refuses rather than guesses, which is the same choice this crate makes for every
/// other missing required field.
fn classify_and_fold(fold: &mut FoldState, v: Value) -> Result<QuoteEvent> {
    if v.get("Heartbeat").is_some() {
        return Ok(QuoteEvent::Heartbeat(v));
    }
    if v.get("StreamStatus").is_some() {
        return Ok(QuoteEvent::Status(v));
    }
    let symbol = v
        .get("Symbol")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            TsError::InvalidRequest(
                "quote stream frame carries no Symbol and this is a multi-symbol \
                 stream -- refusing rather than guessing which book to fold it into"
                    .into(),
            )
        })?
        .to_string();
    let book = fold.fold(&symbol, &v).clone();
    Ok(QuoteEvent::Quote { symbol, book })
}

fn gate_armed(gate: crate::barstream::SessionGate) -> bool {
    // `SessionGate::armed` is private to `barstream`, so this mirrors its
    // trivial two-arm match rather than reimplementing session-gating policy
    // -- the TYPE is reused (imported, not redefined); only this unavoidable
    // one-line match is duplicated because the method itself is inaccessible
    // from outside its own module.
    match gate {
        crate::barstream::SessionGate::AlwaysArmed => true,
        crate::barstream::SessionGate::CallerManaged { in_session } => in_session,
    }
}

/// A live quote-stream session over one HTTP response. Built on
/// [`crate::stream::FrameReader`] and the [`crate::reconnect`] read-deadline
/// contract exactly as [`crate::barstream::BarStreamSession`] is, and reuses
/// [`crate::barstream::SessionGate`] directly rather than defining a
/// quotes-specific gate: the halt/quiet-contract reasoning that motivates a
/// caller-managed deadline is general, not bar-specific, and this crate has no
/// measured quote-stream quiet-period evidence of its own to justify a
/// different policy.
pub struct QuoteStreamSession {
    resp: reqwest::Response,
    reader: FrameReader,
    fold: FoldState,
    read_deadline: Duration,
    gate: crate::barstream::SessionGate,
    delivered: u64,
}

impl std::fmt::Debug for QuoteStreamSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuoteStreamSession")
            .field("delivered", &self.delivered)
            .field("deadline_armed", &gate_armed(self.gate))
            .field("symbols", &self.fold.symbols())
            .finish_non_exhaustive()
    }
}

impl QuoteStreamSession {
    #[must_use]
    pub fn new(
        resp: reqwest::Response,
        read_deadline: Duration,
        gate: crate::barstream::SessionGate,
    ) -> Self {
        Self {
            resp,
            reader: FrameReader::new(),
            fold: FoldState::new(),
            read_deadline,
            gate,
            delivered: 0,
        }
    }

    /// Frames delivered so far -- the reconnect policy's discriminator between
    /// "the stream ended" and "the stream never worked", identically to
    /// [`crate::barstream::BarStreamSession::delivered`].
    #[must_use]
    pub fn delivered(&self) -> u64 {
        self.delivered
    }

    /// Update the session gate as the calendar moves.
    pub fn set_in_session(&mut self, in_session: bool) {
        if let crate::barstream::SessionGate::CallerManaged { .. } = self.gate {
            self.gate = crate::barstream::SessionGate::CallerManaged { in_session };
        }
    }

    /// Called on reconnect, in addition to the transport being redialled:
    /// discards all held book state (per `fold.rs`'s `FoldState::reset`
    /// contract -- merging a fresh replay burst onto pre-outage state is
    /// silent corruption) and any partial frame tail (per `stream.rs`'s
    /// `FrameReader::reset` contract -- carrying a half-frame across a
    /// reconnect splices it onto the new connection's first frame).
    pub fn reset_for_reconnect(&mut self) {
        self.fold.reset();
        self.reader.reset();
    }

    /// Next batch of events, or `Ok(None)` when the stream ends. Mirrors
    /// [`crate::barstream::BarStreamSession::next_batch`]'s structure exactly:
    /// one network read yields zero or more events, and a control frame (a
    /// vendor error envelope, or the in-band 401 shape) ends the batch as an
    /// `Err` rather than ever reaching [`classify_and_fold`].
    pub async fn next_batch(&mut self) -> Result<Option<Vec<QuoteEvent>>> {
        loop {
            let chunk = if gate_armed(self.gate) {
                match tokio::time::timeout(self.read_deadline, self.resp.chunk()).await {
                    Ok(r) => r?,
                    Err(_) => {
                        return Err(TsError::StreamStalled {
                            elapsed_secs: self.read_deadline.as_secs(),
                        });
                    }
                }
            } else {
                self.resp.chunk().await?
            };

            let Some(bytes) = chunk else {
                self.reader.reset();
                return Ok(None);
            };

            let frames = self.reader.push(&bytes)?;
            if frames.is_empty() {
                continue;
            }

            let mut out = Vec::with_capacity(frames.len());
            for f in frames {
                // `into_data` is `Frame::Control -> Err(TsError::StreamControl)`,
                // `Frame::Data -> Ok(value)` -- this is the point at which an
                // error envelope stops being possible to mistake for a quote.
                let v = f.into_data()?;
                self.delivered += 1;
                out.push(classify_and_fold(&mut self.fold, v)?);
            }
            return Ok(Some(out));
        }
    }
}

// ===================================================== option SPREAD quotes ==
//
// See the module doc's "The option SPREAD quote stream" section for the
// measurement, the limit on what this may be used for, and every unknown
// it does not resolve. Citations below are to that section rather than repeated.

/// The vendor's cap on **concurrent** option-spread quote streams.
///
/// Ten. Documented by the vendor ("A maximum of 10 concurrent streams is
/// allowed"). Named as a const rather than left in prose
/// because it is a real resource budget a consumer has to plan
/// around: a per-spread stream means a portfolio of more than ten live spreads
/// cannot be watched this way at all, and finding that out at the eleventh
/// connect is the expensive way to learn it.
///
/// One [`SpreadQuoteStreamSession`] has no view of how many others exist; the
/// sign-in's [`crate::ratelimit::RateLimits`] counts them (option quote and
/// chain streams each), and [`crate::http::TsClient::get_stream`] refuses the
/// one past the cap before it opens.
pub const MAX_CONCURRENT_SPREAD_STREAMS: usize = 10;

/// Which way one leg of a spread points.
///
/// The wire field is `legs[N].Ratio`, an integer whose SIGN carries the
/// direction -- negative is short. This type exists so that sign is never a bare
/// integer at a call site: flipping `-1` to `1` turns a credit condor into a
/// four-lot debit purchase, and the resulting request is perfectly well-formed,
/// so the venue will price it rather than reject it. The control arm measured
/// exactly that (module doc's ratio table): same four symbols, all-`+1`, and a
/// debit of a different magnitude came back.
///
/// The magnitude is [`SpreadLeg::times`]'s: every observed ratio is `+1` or
/// `-1`, and a larger one is sent as the API spec states it, unmeasured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpreadLegDirection {
    /// Bought. `Ratio` `+1`.
    Long,
    /// Sold. `Ratio` `-1`, which is what makes the published net a credit.
    Short,
}

impl SpreadLegDirection {
    /// The wire value for this direction.
    #[must_use]
    pub const fn ratio(self) -> i64 {
        match self {
            SpreadLegDirection::Long => 1,
            SpreadLegDirection::Short => -1,
        }
    }
}

/// One leg of a spread quote REQUEST: a TradeStation option symbol and a
/// direction. Constructed only through [`SpreadLeg::new`] or
/// [`SpreadLeg::from_occ`], both of which validate; the fields are private so a
/// leg cannot be assembled around either check.
///
/// It carries no index. Indexing is [`spread_stream_url`]'s job -- see the
/// module doc's "Leg indexes are unrepresentable rather than validated".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpreadLeg {
    direction: SpreadLegDirection,
    symbol: String,
    quantity: u32,
}

impl SpreadLeg {
    /// From a symbol already in TradeStation's spelling (`"SPXW 260803P7560"`).
    ///
    /// Refuses a non-ASCII symbol. Not general-purpose fastidiousness: the query
    /// encoder ([`url_encode_query_value`]) is byte-oriented and escapes only
    /// the structural ASCII bytes these symbols have ever contained, so a
    /// multi-byte character would travel unescaped and subscribe to something
    /// other than what was asked for. No observed TradeStation symbol is
    /// non-ASCII, and [`crate::occ::occ_to_tradestation`] cannot produce one.
    ///
    /// # Errors
    ///
    /// [`TsError::InvalidRequest`] on an empty, blank or non-ASCII symbol.
    pub fn new(direction: SpreadLegDirection, symbol: impl Into<String>) -> Result<Self> {
        let symbol = symbol.into();
        if symbol.trim().is_empty() {
            return Err(TsError::InvalidRequest("spread leg symbol is empty".into()));
        }
        if !symbol.is_ascii() {
            return Err(TsError::InvalidRequest(format!(
                "spread leg symbol {symbol:?} is not ASCII -- this module's query encoder escapes \
                 only the structural ASCII bytes a TradeStation symbol has ever carried, so a \
                 multi-byte character would be sent unescaped"
            )));
        }
        Ok(Self {
            direction,
            symbol,
            quantity: 1,
        })
    }

    /// This leg `quantity` times per spread, its `Ratio`'s magnitude.
    ///
    /// # Errors
    ///
    /// [`TsError::InvalidRequest`] on zero.
    pub fn times(self, quantity: u32) -> Result<Self> {
        if quantity == 0 {
            return Err(TsError::InvalidRequest("spread leg ratio is zero".into()));
        }
        Ok(Self { quantity, ..self })
    }

    /// From a canonical OCC-21 symbol, re-spelled through
    /// [`crate::occ::occ_to_tradestation`].
    ///
    /// Routed through that one function rather than re-derived here, so the
    /// spread path and the per-symbol path cannot disagree about how a strike or
    /// a root is spelled -- the whole reason `occ.rs` exists as a shared seam.
    ///
    /// # Errors
    ///
    /// [`TsError::InvalidRequest`] carrying the `OccError`'s own message, which
    /// names the grammar rule that failed.
    pub fn from_occ(direction: SpreadLegDirection, occ: &str) -> Result<Self> {
        let symbol = crate::occ::occ_to_tradestation(occ)
            .map_err(|e| TsError::InvalidRequest(format!("spread leg: {e}")))?;
        Self::new(direction, symbol)
    }

    #[must_use]
    pub fn symbol(&self) -> &str {
        &self.symbol
    }

    #[must_use]
    pub fn direction(&self) -> SpreadLegDirection {
        self.direction
    }

    /// The wire `Ratio` this leg will be sent as: its direction's sign times
    /// its quantity.
    #[must_use]
    pub fn ratio(&self) -> i64 {
        self.direction.ratio() * i64::from(self.quantity)
    }
}

/// An ordered, non-empty set of legs -- the only thing [`spread_stream_url`]
/// will build a request from.
///
/// This type is where "leg indexes must be sequential from zero" is enforced,
/// and it enforces it by construction rather than by validation: the caller
/// never supplies an index, so there is no index to be wrong. Position in this
/// vector IS the index, assigned at URL-build time.
///
/// Duplicate symbols are **not** refused. Nothing measured says the venue
/// rejects them, and refusing them would be this crate inventing a rule it
/// cannot cite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpreadLegs(Vec<SpreadLeg>);

impl SpreadLegs {
    /// # Errors
    ///
    /// [`TsError::InvalidRequest`] if `legs` is empty -- a spread with no legs
    /// is not a request the vendor could answer, and refusing locally keeps the
    /// reason at the call site (see [`TsError::InvalidRequest`]'s own doc).
    pub fn new(legs: Vec<SpreadLeg>) -> Result<Self> {
        if legs.is_empty() {
            return Err(TsError::InvalidRequest(
                "an option spread quote needs at least one leg".into(),
            ));
        }
        Ok(Self(legs))
    }

    #[must_use]
    pub fn as_slice(&self) -> &[SpreadLeg] {
        &self.0
    }
}

/// Whether to ask the venue for greeks.
///
/// An enum rather than a `bool` so the call site reads as the request parameter
/// it becomes. `Disabled` has **never been sent** -- see the module doc's greeks
/// section for what that leaves unmeasured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpreadGreeksRequest {
    Enabled,
    Disabled,
}

impl SpreadGreeksRequest {
    const fn as_query_value(self) -> &'static str {
        match self {
            SpreadGreeksRequest::Enabled => "true",
            SpreadGreeksRequest::Disabled => "false",
        }
    }
}

/// Percent-encode a symbol for a QUERY VALUE.
///
/// Distinct from [`url_encode_symbol`], which encodes for a path SEGMENT, and
/// the difference is not cosmetic: a query value sits inside a `&`/`=`-delimited
/// grammar that a path segment does not have, so `&`, `=` and `+` are structural
/// here and inert there. Sending a symbol containing a raw `&` would not produce
/// a bad symbol -- it would produce an extra query PARAMETER, silently shifting
/// every leg index after it.
///
/// The captured requests escaped `%`, ` `, `$`, `&`. This escapes those and
/// three more (`=`, `+`, `#`). The extra three are closing a structural hole
/// rather than anticipating a symbol shape: no observed symbol contains any of
/// them, so this function's output is byte-identical to the captured URL on every
/// symbol ever captured, and the URL tests below assert exactly that against the
/// real accepted URLs.
///
/// `%` first, so a literal `%` cannot forge an escape -- the same ordering rule
/// and the same reason as [`url_encode_symbol`].
///
/// `%20` rather than `+` for a space: `+`-as-space is the form-encoding
/// convention, and the URL the server accepted used `%20`
/// (measured).
fn url_encode_query_value(symbol: &str) -> String {
    symbol
        .replace('%', "%25")
        .replace(' ', "%20")
        .replace('$', "%24")
        .replace('&', "%26")
        .replace('=', "%3D")
        .replace('+', "%2B")
        .replace('#', "%23")
}

/// Build the option-spread quote-stream URL.
///
/// Infallible by construction: [`SpreadLegs`] and [`SpreadLeg`] have already
/// refused everything there is to refuse, which is the point of them.
///
/// The emitted shape, byte-for-byte the one a real server accepted on
/// 2026-08-03:
///
/// ```text
/// .../v3/marketdata/stream/options/quotes
///     ?legs[0].Symbol=SPXW%20260803P7560&legs[0].Ratio=-1
///     &legs[1].Symbol=SPXW%20260803P7510&legs[1].Ratio=1
///     ...
///     &enableGreeks=true
/// ```
///
/// Three things about it are measured rather than chosen:
///
/// - **Indexes run `0..n` from position**, assigned here. The caller has no way
///   to supply one, so a non-sequential request is unrepresentable rather than
///   rejected.
/// - **`[`, `]` and `.` in the parameter NAMES are sent raw.** The accepted URL
///   in the artifact carries them unencoded; encoding them was never tested and
///   would be a change to a request shape known to work.
/// - **`/v3/` on the LIVE host**, via [`crate::v3_url`], like every other
///   market-data URL in this crate; the captured requests went to the same host.
#[must_use]
pub fn spread_stream_url(legs: &SpreadLegs, greeks: SpreadGreeksRequest) -> String {
    let mut query = String::new();
    for (index, leg) in legs.as_slice().iter().enumerate() {
        // `index` comes from position, never from the caller -- this line is the
        // whole of the sequential-from-zero guarantee.
        query.push_str(&format!(
            "legs[{index}].Symbol={}&legs[{index}].Ratio={}&",
            url_encode_query_value(leg.symbol()),
            leg.ratio()
        ));
    }
    query.push_str("enableGreeks=");
    query.push_str(greeks.as_query_value());
    crate::v3_url(&format!("marketdata/stream/options/quotes?{query}"))
}

/// The right of one echoed leg. Exactly the two spellings observed across all
/// 209 captured frames; anything else is a loud refusal rather than a default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpreadOptionRight {
    Call,
    Put,
}

fn right_from_wire(wire: &str) -> Result<SpreadOptionRight> {
    match wire {
        "Call" => Ok(SpreadOptionRight::Call),
        "Put" => Ok(SpreadOptionRight::Put),
        other => Err(TsError::UnrecognizedValue(format!(
            "option spread leg OptionType {other:?} is neither \"Call\" nor \"Put\" -- the only \
             two spellings in 209 captured frames"
        ))),
    }
}

/// The wire record for one leg the venue echoes back inside a spread quote.
/// Every field REQUIRED; all six appear on all 836 echoed legs across
/// both tapes.
#[derive(Debug, Clone, Deserialize)]
struct RawSpreadQuoteLeg {
    #[serde(rename = "Symbol")]
    symbol: String,
    #[serde(rename = "Ratio")]
    ratio: i64,
    #[serde(rename = "StrikePrice", deserialize_with = "de_num_str")]
    strike_price: f64,
    #[serde(rename = "Expiration")]
    expiration: String,
    #[serde(rename = "OptionType")]
    option_type: String,
    #[serde(rename = "AssetType")]
    asset_type: String,
}

/// One leg as the venue echoed it back.
///
/// `ratio` is carried as the raw wire integer rather than re-expressed as a
/// [`SpreadLegDirection`]: the echo is EVIDENCE about what the venue thinks it
/// priced, and narrowing it to a two-valued type would quietly discard a
/// magnitude this crate does not send but cannot prove the venue never returns.
#[derive(Debug, Clone, PartialEq)]
pub struct SpreadQuoteLeg {
    pub symbol: String,
    pub ratio: i64,
    pub strike_price: f64,
    pub expiration: DateTime<Utc>,
    pub right: SpreadOptionRight,
    pub asset_type: String,
}

impl SpreadQuoteLeg {
    fn from_raw(r: RawSpreadQuoteLeg) -> Result<Self> {
        let expiration: DateTime<Utc> = r.expiration.parse().map_err(|e| {
            TsError::UnrecognizedValue(format!(
                "spread leg Expiration {:?} on {}: {e}",
                r.expiration, r.symbol
            ))
        })?;
        Ok(Self {
            right: right_from_wire(&r.option_type)?,
            symbol: r.symbol,
            ratio: r.ratio,
            strike_price: r.strike_price,
            expiration,
            asset_type: r.asset_type,
        })
    }
}

/// The ten greek fields, decoded as a GROUP.
///
/// Every one is REQUIRED within the group; the group itself is optional. See
/// [`decode_spread_greeks`] for the all-or-none rule and why a partial set
/// refuses.
///
/// Per the vendor spec these are computed from 90-day historical volatility of
/// the underlying, under Bjerksund-Stensland, **using the ASK as the price of
/// the option** -- so they are not symmetric in the side a credit seller cares
/// about. Recorded, not corrected for.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct SpreadGreeks {
    #[serde(rename = "Delta", deserialize_with = "de_num_str")]
    pub delta: f64,
    #[serde(rename = "Gamma", deserialize_with = "de_num_str")]
    pub gamma: f64,
    #[serde(rename = "Theta", deserialize_with = "de_num_str")]
    pub theta: f64,
    #[serde(rename = "Vega", deserialize_with = "de_num_str")]
    pub vega: f64,
    #[serde(rename = "Rho", deserialize_with = "de_num_str")]
    pub rho: f64,
    #[serde(rename = "ImpliedVolatility", deserialize_with = "de_num_str")]
    pub implied_volatility: f64,
    #[serde(rename = "IntrinsicValue", deserialize_with = "de_num_str")]
    pub intrinsic_value: f64,
    #[serde(rename = "ExtrinsicValue", deserialize_with = "de_num_str")]
    pub extrinsic_value: f64,
    #[serde(rename = "TheoreticalValue", deserialize_with = "de_num_str")]
    pub theoretical_value: f64,
    #[serde(rename = "TheoreticalValue_IV", deserialize_with = "de_num_str")]
    pub theoretical_value_iv: f64,
}

/// The keys [`decode_spread_greeks`] treats as one group. Membership is a
/// hypothesis from the `enableGreeks` parameter's name, not a measurement --
/// only `enableGreeks=true` has ever been sent -- which is exactly why a PARTIAL
/// set refuses instead of guessing which side of the hypothesis it falls on.
const SPREAD_GREEK_FIELDS: &[&str] = &[
    "Delta",
    "Gamma",
    "Theta",
    "Vega",
    "Rho",
    "ImpliedVolatility",
    "IntrinsicValue",
    "ExtrinsicValue",
    "TheoreticalValue",
    "TheoreticalValue_IV",
];

/// The probability keys a one-leg frame carries and a multi-leg frame does
/// not, the exact list for the tests and a probe outside this crate. NOT
/// modelled on [`SpreadQuote`]: the hub reads them off the frame (module doc).
pub const SPREAD_PROBABILITY_FIELDS: &[&str] = &[
    "ProbabilityITM",
    "ProbabilityOTM",
    "ProbabilityBE",
    "ProbabilityITM_IV",
    "ProbabilityOTM_IV",
    "ProbabilityBE_IV",
];

/// Decode the greek group: none present -> `None`, all present -> `Some`,
/// anything between -> refuse.
///
/// The middle arm is the loud-failure one. Defaulting an absent `Delta` to `0.0` would
/// hand a consumer a delta-neutral reading of a position that is not, in a type
/// that cannot express the difference between "measured zero" and "absent". A
/// 0DTE condor's `Delta` really is near zero (`0.0604` in the capture), so the
/// wrong answer here is specifically the plausible-looking one.
fn decode_spread_greeks(v: &Value) -> Result<Option<SpreadGreeks>> {
    let present = SPREAD_GREEK_FIELDS
        .iter()
        .filter(|k| v.get(**k).is_some())
        .count();
    if present == 0 {
        return Ok(None);
    }
    if present < SPREAD_GREEK_FIELDS.len() {
        let missing: Vec<&&str> = SPREAD_GREEK_FIELDS
            .iter()
            .filter(|k| v.get(**k).is_none())
            .collect();
        return Err(TsError::UnrecognizedValue(format!(
            "option spread quote carries {present} of {} greek fields (missing {missing:?}) -- a \
             partial greek set is a shape this crate has never captured, and defaulting the \
             absentees would publish an unmeasured zero as though it were a measurement",
            SPREAD_GREEK_FIELDS.len()
        )));
    }
    Ok(Some(SpreadGreeks::deserialize(v)?))
}

/// The 18 non-greek fields, all REQUIRED. Present on all 209 captured frames.
///
/// Note the type split against the per-symbol [`RawQuote`] above: there, EVERY
/// numeric arrives as a JSON string; here the prices and greeks are strings but
/// `AskSize`, `BidSize`, `Volume` and `DailyOpenInterest` arrive as bare JSON
/// integers. Two endpoints in the same family, two conventions -- which is why
/// [`de_num_str`] is applied field by field rather than to the whole record.
#[derive(Debug, Clone, Deserialize)]
struct RawSpreadQuote {
    #[serde(rename = "Bid", deserialize_with = "de_num_str")]
    bid: f64,
    #[serde(rename = "Ask", deserialize_with = "de_num_str")]
    ask: f64,
    #[serde(rename = "Mid", deserialize_with = "de_num_str")]
    mid: f64,
    #[serde(rename = "BidSize")]
    bid_size: i64,
    #[serde(rename = "AskSize")]
    ask_size: i64,
    #[serde(rename = "Last", deserialize_with = "de_num_str")]
    last: f64,
    #[serde(rename = "Open", deserialize_with = "de_num_str")]
    open: f64,
    #[serde(rename = "High", deserialize_with = "de_num_str")]
    high: f64,
    #[serde(rename = "Low", deserialize_with = "de_num_str")]
    low: f64,
    #[serde(rename = "Close", deserialize_with = "de_num_str")]
    close: f64,
    #[serde(rename = "PreviousClose", deserialize_with = "de_num_str")]
    previous_close: f64,
    #[serde(rename = "NetChange", deserialize_with = "de_num_str")]
    net_change: f64,
    #[serde(rename = "NetChangePct", deserialize_with = "de_num_str")]
    net_change_pct: f64,
    #[serde(rename = "Volume")]
    volume: i64,
    #[serde(rename = "DailyOpenInterest")]
    daily_open_interest: i64,
    #[serde(rename = "Side")]
    side: String,
    #[serde(rename = "Strikes")]
    strikes: Vec<String>,
    #[serde(rename = "Legs")]
    legs: Vec<RawSpreadQuoteLeg>,
}

/// The venue's net market for a whole spread, decoded.
///
/// **`bid`, `ask`, `mid` and both sizes are published as-is, and nothing here
/// picks between them.** There is no `credit()`, no `natural()` and no
/// start-price helper. The size fields say which side the venue is standing
/// behind (see below); what to DO about that is the reviewed consumer's call,
/// and an accessor that chose would turn a caveated measurement into a silent
/// default.
///
/// Sign convention, measured: a **negative** net is a credit, matching
/// `LimitPrice` on a placement. `bid < ask` still holds in the credit case
/// (`-1.00 < -0.60`), so a naive `bid <= ask` sanity check passes -- and reads
/// backwards to a human, because `bid` is the more negative, i.e. the larger
/// credit.
///
/// **Only one side is sized, and it is not the flattering one.** `bid_size` is
/// **0 on all 209 captured frames** while `ask_size` varies realistically
/// (20/8/22/24/10 on the signed arm, 20/24/4 on the control). `ask` is the side
/// that crosses the spread on every leg -- the smaller credit on a credit
/// spread, the larger debit on a debit spread. So on a credit spread the number
/// that LOOKS better (`bid`, the more negative, the bigger credit) is the one
/// carrying no size. See the module doc's "Which side carries size, and the sign
/// trap that hides it" for the leg arithmetic and for the caveat: one
/// instrument, one ~30 s window, no fill.
///
/// **The session-aggregate fields are a trap on a synthesized instrument.** The
/// venue negates `High`/`Low` along with everything else on a credit spread
/// without re-ordering them, so the signed arm reports `High -30.00` and
/// `Low -0.50`: **the high is BELOW the low**, on all 104 frames. The control
/// arm, being a debit, reports them the right way round (`60.00` / `1.50`).
/// They are carried because they were measured, not because they are usable: a
/// consumer computing a session range from them gets a negative width.
#[derive(Debug, Clone, PartialEq)]
pub struct SpreadQuote {
    /// The net bid. Negative means a credit.
    pub bid: f64,
    /// The net ask. Negative means a credit.
    pub ask: f64,
    /// The venue's midpoint. Exactly `(bid + ask) / 2` on all 209 captured
    /// frames, to three decimals -- unrounded to a tick, so `-0.975` occurs.
    ///
    /// Derivable from the other two, and carried anyway: it is the venue's own
    /// number, and a consumer that re-derived it would never learn that the
    /// venue agrees.
    pub mid: f64,
    /// **Zero on all 209 captured frames.** Not "sizes are absent on this
    /// endpoint" -- [`Self::ask_size`] is populated and moves. The bid is the
    /// indicative side. See the type doc.
    pub bid_size: i64,
    /// Populated and varying on all 209 captured frames: the side the venue is
    /// standing behind. See the type doc.
    pub ask_size: i64,
    pub last: f64,
    pub open: f64,
    /// See the type doc: BELOW [`Self::low`] on a credit spread.
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub previous_close: f64,
    pub net_change: f64,
    pub net_change_pct: f64,
    pub volume: i64,
    pub daily_open_interest: i64,
    /// Only `"Both"` has been observed. Left as the vendor's string rather than
    /// narrowed to an enum with one measured variant and invented siblings.
    pub side: String,
    /// The strike ladder as the venue spells it, in leg order.
    pub strikes: Vec<String>,
    /// The legs the venue believes it priced -- see [`SpreadQuote::verify_echo`].
    pub legs: Vec<SpreadQuoteLeg>,
    /// `None` only when the whole group is absent; never a defaulted zero. See
    /// [`decode_spread_greeks`].
    pub greeks: Option<SpreadGreeks>,
}

impl SpreadQuote {
    /// Does the venue's echoed leg set match what was asked for?
    ///
    /// This is a TRANSPORT check, not a pricing one, and it is worth having
    /// because the failure it catches is otherwise invisible: a spread quote
    /// carries no symbol of its own, so a request that lost, gained or
    /// re-signed a leg still returns a perfectly well-formed net market -- for a
    /// different structure. There is nothing in `bid`/`ask`/`mid` that would
    /// look wrong.
    ///
    /// Compared as a MULTISET of `(symbol, ratio)`. Both arms echoed in request
    /// order, so the stricter order-sensitive check would also have passed on
    /// the capture. The multiset is used anyway because the only thing that
    /// makes a spread the spread asked for is WHICH legs at WHICH signs, and
    /// two captures of one instrument are thin grounds for also pinning the
    /// venue's echo order -- a stricter check would turn a cosmetic vendor
    /// change into a live refusal on a correctly-priced structure.
    ///
    /// # Errors
    ///
    /// [`TsError::UnrecognizedValue`] naming both sets when they differ.
    pub fn verify_echo(&self, requested: &SpreadLegs) -> Result<()> {
        let mut want: Vec<(&str, i64)> = requested
            .as_slice()
            .iter()
            .map(|l| (l.symbol(), l.ratio()))
            .collect();
        let mut got: Vec<(&str, i64)> = self
            .legs
            .iter()
            .map(|l| (l.symbol.as_str(), l.ratio))
            .collect();
        want.sort_unstable();
        got.sort_unstable();
        if want == got {
            return Ok(());
        }
        Err(TsError::UnrecognizedValue(format!(
            "option spread quote echoes legs {got:?} but {want:?} were requested -- the venue is \
             pricing a different structure from the one asked for"
        )))
    }
}

/// Decode one spread-quote frame.
///
/// Refuses rather than defaults on every absent core field. On this
/// endpoint that refusal carries a second meaning worth knowing: the stream is
/// measured to be snapshot-encoded (module doc), so a frame missing a core field
/// is either a vendor change or a delta encoding appearing for the first time,
/// and either way the right response is a loud stop rather than a half-filled
/// quote folded onto whatever came before.
///
/// # Errors
///
/// [`TsError::Json`] on a missing or mistyped core field;
/// [`TsError::UnrecognizedValue`] on an unparseable expiration, an unknown
/// option right, an empty leg list, or a partial greek group.
pub fn decode_spread_quote(v: &Value) -> Result<SpreadQuote> {
    let raw = RawSpreadQuote::deserialize(v)?;
    if raw.legs.is_empty() {
        return Err(TsError::UnrecognizedValue(
            "option spread quote carries an empty Legs array -- there is no structure to attribute \
             the net market to"
                .into(),
        ));
    }
    let legs = raw
        .legs
        .into_iter()
        .map(SpreadQuoteLeg::from_raw)
        .collect::<Result<Vec<_>>>()?;
    Ok(SpreadQuote {
        bid: raw.bid,
        ask: raw.ask,
        mid: raw.mid,
        bid_size: raw.bid_size,
        ask_size: raw.ask_size,
        last: raw.last,
        open: raw.open,
        high: raw.high,
        low: raw.low,
        close: raw.close,
        previous_close: raw.previous_close,
        net_change: raw.net_change,
        net_change_pct: raw.net_change_pct,
        volume: raw.volume,
        daily_open_interest: raw.daily_open_interest,
        side: raw.side,
        strikes: raw.strikes,
        legs,
        greeks: decode_spread_greeks(v)?,
    })
}

/// One event from the option-spread quote stream.
///
/// `Quote` is boxed because it is an order of magnitude wider than the two
/// raw-frame variants, and an un-boxed enum would pay that width on every
/// heartbeat (`clippy::large_enum_variant`).
#[derive(Debug, Clone, PartialEq)]
pub enum SpreadQuoteEvent {
    /// A whole net market for the spread. **Not** a delta and not folded --
    /// every captured frame carried the complete record (module doc).
    Quote(Box<SpreadQuote>),
    /// The vendor keep-alive, carried raw for the same reason
    /// [`QuoteEvent::Heartbeat`] is. **Never observed on this endpoint** across
    /// both arms; the branch exists so that one arriving is classified rather
    /// than failing the required-field decode.
    Heartbeat(Value),
    /// A stream state transition, carried raw. Also never observed here.
    Status(Value),
}

/// Classify one already-framed, already-non-control frame.
///
/// The order of the three tests matters and mirrors [`classify_and_fold`]: the
/// discriminant keys are checked first, because a heartbeat is a valid frame
/// that would otherwise fail a decode expecting 18 required fields.
///
/// There is no `Symbol` fallback question here, and that is the structural
/// difference from [`classify_and_fold`]: a spread quote has no `Symbol` field
/// at all (0 of 209 frames), because the instrument it describes is the leg set
/// the caller subscribed with. Nothing needs to be keyed, so nothing can be
/// mis-keyed.
///
/// # Errors
///
/// Whatever [`decode_spread_quote`] refuses.
fn classify_spread_frame(v: Value) -> Result<SpreadQuoteEvent> {
    if v.get("Heartbeat").is_some() {
        return Ok(SpreadQuoteEvent::Heartbeat(v));
    }
    if v.get("StreamStatus").is_some() {
        return Ok(SpreadQuoteEvent::Status(v));
    }
    Ok(SpreadQuoteEvent::Quote(Box::new(decode_spread_quote(&v)?)))
}

/// A live option-spread quote-stream session over one HTTP response.
///
/// Structurally [`QuoteStreamSession`] minus the fold: same [`FrameReader`],
/// same [`crate::barstream::SessionGate`], same control-frame handling, no
/// [`FoldState`], because this stream is snapshot-encoded (module doc).
///
/// **The read deadline cannot be reasoned about in heartbeats here.** Zero
/// heartbeats arrived on either arm, so a deadline has to be set against
/// expected QUOTE cadence -- p50 48 ms and p95 942 ms on a busy 0DTE condor
/// mid-session -- and what a quiet or halted spread book emits is unmeasured.
/// [`crate::barstream::SessionGate::CallerManaged`] exists for exactly that
/// uncertainty: a caller that owns a calendar can disarm the deadline rather
/// than have it fire on a legitimately silent book.
///
/// Remember [`MAX_CONCURRENT_SPREAD_STREAMS`]: this type has no view of how many
/// siblings exist; the sign-in's cap counts them when the stream opens.
pub struct SpreadQuoteStreamSession {
    resp: reqwest::Response,
    reader: FrameReader,
    read_deadline: Duration,
    gate: crate::barstream::SessionGate,
    delivered: u64,
}

impl std::fmt::Debug for SpreadQuoteStreamSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpreadQuoteStreamSession")
            .field("delivered", &self.delivered)
            .field("deadline_armed", &gate_armed(self.gate))
            .finish_non_exhaustive()
    }
}

impl SpreadQuoteStreamSession {
    #[must_use]
    pub fn new(
        resp: reqwest::Response,
        read_deadline: Duration,
        gate: crate::barstream::SessionGate,
    ) -> Self {
        Self {
            resp,
            reader: FrameReader::new(),
            read_deadline,
            gate,
            delivered: 0,
        }
    }

    /// Frames delivered so far -- the reconnect policy's discriminator between
    /// "the stream ended" and "the stream never worked".
    #[must_use]
    pub fn delivered(&self) -> u64 {
        self.delivered
    }

    /// Update the session gate as the calendar moves.
    pub fn set_in_session(&mut self, in_session: bool) {
        if let crate::barstream::SessionGate::CallerManaged { .. } = self.gate {
            self.gate = crate::barstream::SessionGate::CallerManaged { in_session };
        }
    }

    /// Called on reconnect, alongside redialling the transport: drops any
    /// partial frame tail (per `stream.rs`'s [`FrameReader::reset`] contract).
    ///
    /// There is no book state to discard, and that is the one way reconnect is
    /// *simpler* here than on the per-symbol stream: [`QuoteStreamSession`] must
    /// throw away held state or a replay burst merges onto pre-outage values,
    /// whereas the first frame after a redial is already a whole quote.
    pub fn reset_for_reconnect(&mut self) {
        self.reader.reset();
    }

    /// Next batch of events, or `Ok(None)` when the stream ends.
    ///
    /// Mirrors [`QuoteStreamSession::next_batch`] exactly, including that a
    /// control frame (vendor error envelope, or the in-band 401 shape) ends the
    /// batch as an `Err` before it could ever reach a decoder.
    ///
    /// # Errors
    ///
    /// [`TsError::StreamStalled`] on the read deadline,
    /// [`TsError::StreamControl`] on a control frame, plus whatever
    /// [`decode_spread_quote`] refuses.
    pub async fn next_batch(&mut self) -> Result<Option<Vec<SpreadQuoteEvent>>> {
        loop {
            let chunk = if gate_armed(self.gate) {
                match tokio::time::timeout(self.read_deadline, self.resp.chunk()).await {
                    Ok(r) => r?,
                    Err(_) => {
                        return Err(TsError::StreamStalled {
                            elapsed_secs: self.read_deadline.as_secs(),
                        });
                    }
                }
            } else {
                self.resp.chunk().await?
            };

            let Some(bytes) = chunk else {
                self.reader.reset();
                return Ok(None);
            };

            let frames = self.reader.push(&bytes)?;
            if frames.is_empty() {
                continue;
            }

            let mut out = Vec::with_capacity(frames.len());
            for f in frames {
                let v = f.into_data()?;
                self.delivered += 1;
                out.push(classify_spread_frame(v)?);
            }
            return Ok(Some(out));
        }
    }
}

// ------------------------------------------------------------------ tests --
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // ------------------------------------------------------------ decode --

    /// A quote's text reads exactly, past f64's 15 digits.
    #[test]
    fn a_quote_reads_its_text_exactly() {
        let body = serde_json::json!({"Quotes": [{
            "Symbol": "SPY", "Bid": "1234.56789012345678", "BidSize": "3",
            "Ask": "0.3", "AskSize": "4", "Last": "0.1", "LastSize": "1",
            "Volume": "100", "DailyOpenInterest": "0",
            "TradeTime": "2026-08-03T13:30:00Z",
            "MarketFlags": {"IsBats": false, "IsDelayed": false, "IsHalted": false, "IsHardToBorrow": false},
        }]});
        let q = &decode_quotes_response(&body).unwrap().resolved[0];
        assert_eq!(q.bid.to_string(), "1234.56789012345678");
        assert_eq!(
            (q.ask.to_string(), q.last.to_string()),
            ("0.3".into(), "0.1".into())
        );
    }

    /// The missing-`MarketFlags` decision (refuse the
    /// whole batch), tested directly.
    #[test]
    fn a_quote_missing_market_flags_fails_the_whole_decode_rather_than_assuming_not_delayed() {
        let body = json!({
            "Quotes": [{
                "Symbol": "MNQU26", "Bid": "1", "BidSize": "1", "Ask": "1", "AskSize": "1",
                "Last": "1", "LastSize": "1", "Volume": "1", "DailyOpenInterest": "1",
                "TradeTime": "2026-07-30T17:22:53Z"
            }]
        });
        let err = decode_quotes_response(&body).unwrap_err();
        assert!(matches!(err, TsError::Json(_)), "got {err:?}");
        assert!(
            format!("{err}")
                .to_ascii_lowercase()
                .contains("marketflags"),
            "the refusal must name the missing field: {err}"
        );
    }

    /// A different required field, missing, must also refuse -- proving the
    /// loud-fail behavior is general, not special-cased to `MarketFlags`.
    #[test]
    fn a_quote_missing_bid_also_fails_the_whole_decode() {
        let body = json!({
            "Quotes": [{
                "Symbol": "MNQU26", "BidSize": "1", "Ask": "1", "AskSize": "1",
                "Last": "1", "LastSize": "1", "Volume": "1", "DailyOpenInterest": "1",
                "TradeTime": "2026-07-30T17:22:53Z",
                "MarketFlags": {"IsBats": false, "IsDelayed": false, "IsHalted": false, "IsHardToBorrow": false}
            }]
        });
        assert!(decode_quotes_response(&body).is_err());
    }

    /// `deny_unknown_fields` is not applied anywhere
    /// in this module -- an additive vendor field must not fail a decode.
    #[test]
    fn an_additive_vendor_field_is_tolerated() {
        let body = json!({
            "Quotes": [{
                "Symbol": "MNQU26", "Bid": "1", "BidSize": "1", "Ask": "1", "AskSize": "1",
                "Last": "1", "LastSize": "1", "Volume": "1", "DailyOpenInterest": "1",
                "TradeTime": "2026-07-30T17:22:53Z",
                "MarketFlags": {"IsBats": false, "IsDelayed": false, "IsHalted": false, "IsHardToBorrow": false},
                "SomeFieldTradeStationAddedLater": 42,
                "High52Week": "0"
            }]
        });
        let batch = decode_quotes_response(&body).unwrap();
        assert_eq!(
            batch.resolved.len(),
            1,
            "an unmodelled sibling key must not fail the decode"
        );
    }

    #[test]
    fn an_unrecognised_envelope_refuses_rather_than_returning_an_empty_batch() {
        let err = decode_quotes_response(&json!({"Message": "nope"})).unwrap_err();
        assert!(format!("{err}").contains("Quotes"));
    }

    // --------------------------------------------------------------- urls --

    /// The real captured option spelling, both builders, with the space encoded
    /// for the path segment and the comma left as the batch separator.
    #[test]
    fn quotes_url_is_v3_comma_joins_and_encodes_the_option_symbol_space() {
        let u = quotes_url(&[
            "SPXW 260731C7500".to_string(),
            "SPXW 260731P7300".to_string(),
        ])
        .unwrap();
        assert_eq!(
            u,
            "https://api.tradestation.com/v3/marketdata/quotes/SPXW%20260731C7500,SPXW%20260731P7300"
        );
        assert!(
            !u.contains("quotes/SPXW "),
            "a raw space in a path segment is not a valid request"
        );
    }

    #[test]
    fn the_depth_and_chain_streams_are_v3_under_the_stream_path() {
        assert_eq!(
            depth_stream_url("MSFT"),
            "https://api.tradestation.com/v3/marketdata/stream/marketdepth/aggregates/MSFT"
        );
        assert_eq!(
            chain_stream_url("$SPX.X", None, None, (None, None)),
            "https://api.tradestation.com/v3/marketdata/stream/options/chains/%24SPX.X"
        );
        assert_eq!(
            chain_stream_url(
                "SPY",
                Some(jiff::civil::date(2026, 10, 2)),
                None,
                (None, None)
            ),
            "https://api.tradestation.com/v3/marketdata/stream/options/chains/SPY?expiration=10-02-2026"
        );
        let strikes = (Some(Decimal::from(7400)), Some(Decimal::from(7420)));
        assert_eq!(
            chain_stream_url(
                "$SPX.X",
                Some(jiff::civil::date(2026, 12, 8)),
                Some(taji_plugin::vendor::brokerage::OptionRight::Put),
                strikes
            ),
            "https://api.tradestation.com/v3/marketdata/stream/options/chains/%24SPX.X?expiration=12-08-2026&optionType=Put&priceCenter=7410&strikeProximity=50"
        );
        assert!(
            chain_stream_url("SPY", None, None, (Some(Decimal::from(500)), None))
                .ends_with("/SPY?priceCenter=500&strikeProximity=50")
        );
    }

    #[test]
    fn stream_url_is_v3_under_the_stream_path() {
        let u = stream_url(&["MNQU26".to_string()]).unwrap();
        assert_eq!(
            u,
            "https://api.tradestation.com/v3/marketdata/stream/quotes/MNQU26"
        );
    }

    #[test]
    fn the_stream_url_encodes_the_same_way_the_snapshot_url_does() {
        let syms = ["SPXW 260731C7500".to_string()];
        let s = stream_url(&syms).unwrap();
        assert!(s.ends_with("/stream/quotes/SPXW%20260731C7500"), "{s}");
    }

    /// The chain and pair URLs the SIM host answered 2026-09-24.
    #[test]
    fn the_chain_and_pair_urls_are_the_specs() {
        let base = "https://api.tradestation.com/v3/marketdata";
        assert_eq!(
            expirations_url("$SPX.X"),
            format!("{base}/options/expirations/%24SPX.X")
        );
        assert_eq!(
            strikes_url("SPY", Some(jiff::civil::date(2026, 9, 25))),
            format!("{base}/options/strikes/SPY?expiration=09-25-2026")
        );
        assert_eq!(
            strikes_url("SPY", None),
            format!("{base}/options/strikes/SPY")
        );
        assert_eq!(
            crypto_pairs_url(),
            format!("{base}/symbollists/cryptopairs/symbolnames")
        );
    }

    /// The index symbols this crate's other consumer carries. `$` is not legal
    /// unencoded in a path segment either.
    #[test]
    fn a_dollar_prefixed_index_symbol_is_encoded_too() {
        let u = quotes_url(&["$SPX.X".to_string()]).unwrap();
        assert_eq!(
            u,
            "https://api.tradestation.com/v3/marketdata/quotes/%24SPX.X"
        );
    }

    /// A literal `%` must not be able to forge an escape: encoding it first is
    /// what stops `"A%20B"` and `"A B"` becoming the same request.
    #[test]
    fn a_literal_percent_is_escaped_before_anything_else_so_two_symbols_cannot_collide() {
        let literal = quotes_url(&["A%20B".to_string()]).unwrap();
        let spaced = quotes_url(&["A B".to_string()]).unwrap();
        assert_ne!(literal, spaced);
        assert!(literal.ends_with("/A%2520B"), "{literal}");
    }

    #[test]
    fn a_comma_in_a_symbol_refuses_rather_than_shifting_the_batch() {
        assert!(quotes_url(&["A,B".to_string()]).is_err());
        assert!(stream_url(&["A,B".to_string()]).is_err());
        assert!(quotes_url(&[]).is_err());
    }

    /// `n` distinct dummy symbols -- enough to exercise a cap boundary without
    /// caring what they spell.
    fn n_symbols(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("SYM{i}")).collect()
    }

    /// Both quote endpoints are capped at 100, and the boundary is inclusive:
    /// exactly 100 builds a URL, 101 refuses. Exceeding the cap yields a vendor
    /// 400 rather than a silent truncation, so what this buys is an error that
    /// names the cap and the count -- pinned here so a future edit cannot
    /// quietly drop the guard.
    #[test]
    fn a_quote_batch_over_one_hundred_refuses_at_the_boundary_on_both_endpoints() {
        assert!(
            quotes_url(&n_symbols(MAX_QUOTE_SNAPSHOT_SYMBOLS)).is_ok(),
            "exactly at the cap is a legal request"
        );
        assert!(stream_url(&n_symbols(MAX_QUOTE_STREAM_SYMBOLS)).is_ok());

        for (label, err) in [
            (
                "snapshot",
                quotes_url(&n_symbols(MAX_QUOTE_SNAPSHOT_SYMBOLS + 1)).unwrap_err(),
            ),
            (
                "stream",
                stream_url(&n_symbols(MAX_QUOTE_STREAM_SYMBOLS + 1)).unwrap_err(),
            ),
        ] {
            let msg = format!("{err}");
            assert!(
                msg.contains("101 symbols"),
                "{label}: the refusal must name the actual count: {msg}"
            );
            assert!(
                msg.contains("at most 100"),
                "{label}: and the cap it exceeded: {msg}"
            );
        }
    }

    /// The two quote endpoints name their OWN caps. This is the pin against
    /// `stream_url` being re-pointed at the snapshot constant (or vice versa)
    /// on the reasoning that "they're both 100 anyway" -- true today, and not a
    /// fact this crate has evidence will stay true. The refusal must name the
    /// endpoint it came from.
    #[test]
    fn each_quote_endpoint_refuses_under_its_own_name() {
        let snap = format!("{}", quotes_url(&n_symbols(101)).unwrap_err());
        let stream = format!("{}", stream_url(&n_symbols(101)).unwrap_err());
        assert!(snap.contains("/v3/marketdata/quotes/{symbols}"), "{snap}");
        assert!(
            stream.contains("/v3/marketdata/stream/quotes/{symbols}"),
            "{stream}"
        );
        assert_ne!(snap, stream, "two endpoints, two messages");
    }

    /// The conflation this guard exists for, from the quotes side: a 51-symbol
    /// batch is a perfectly legal quote request and an ILLEGAL symbol-details
    /// request. One path segment apart.
    #[test]
    fn fifty_one_symbols_is_legal_for_quotes_and_illegal_for_symbol_details() {
        let batch = n_symbols(51);
        assert!(quotes_url(&batch).is_ok(), "100 is the quotes cap");
        assert!(
            crate::symbols::symbols_url(&batch).is_err(),
            "50 is the symbol-details cap"
        );
    }

    // ---------------------------------------------------------- streaming --

    /// Normal quote delta classification, and the symbol is carried on the
    /// event even for a delta that omits `Symbol` (via the FoldState's
    /// already-established key), not read back out of the book.
    #[test]
    fn a_quote_delta_classifies_as_a_quote_event_and_folds() {
        let mut fold = FoldState::new();
        classify_and_fold(&mut fold, json!({"Symbol":"W","Bid":1.20,"BidSize":10})).unwrap();
        let ev = classify_and_fold(&mut fold, json!({"Symbol":"W","Ask":1.30})).unwrap();
        let QuoteEvent::Quote { symbol, book } = ev else {
            panic!("expected a Quote event")
        };
        assert_eq!(symbol, "W");
        assert_eq!(
            book.get("Bid"),
            Some(&json!(1.20)),
            "the fold is real, not a pass-through"
        );
    }

    #[test]
    fn a_frame_with_no_symbol_and_no_heartbeat_or_status_key_refuses_rather_than_guessing() {
        let mut fold = FoldState::new();
        // No symbol supplied, and this is (deliberately) a fresh FoldState
        // with no prior single symbol to fall back to -- the multi-symbol
        // case this module is built for.
        let err = classify_and_fold(&mut fold, json!({"Bid": 1.0})).unwrap_err();
        assert!(matches!(err, TsError::InvalidRequest(_)));
    }

    // ------------------------------------------------- session, end to end --
    //
    // Real `reqwest::Response`s via `wiremock`, the same seam `http.rs`'s own
    // tests use -- proving `QuoteStreamSession::next_batch` itself, not just
    // the free functions it calls. `barstream.rs` has no equivalent test of
    // its own `next_batch`; this module adds one because the dev-dependency
    // was already present and the coverage is cheap.

    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn stream_response(server: &MockServer, route: &str, body: String) -> reqwest::Response {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(server)
            .await;
        reqwest::get(format!("{}{route}", server.uri()))
            .await
            .expect("mock connect")
    }

    #[tokio::test]
    async fn next_batch_returns_none_at_a_clean_end_of_stream() {
        let server = MockServer::start().await;
        let resp = stream_response(&server, "/qend", String::new()).await;

        let mut session = QuoteStreamSession::new(
            resp,
            Duration::from_secs(5),
            crate::barstream::SessionGate::AlwaysArmed,
        );
        assert!(session.next_batch().await.unwrap().is_none());
    }
}

#[cfg(test)]
mod spread_tests {
    use super::*;
    // -------------------------------------------------------- the request --

    /// A short leg is a negative ratio and a long leg a positive one -- the one
    /// mapping a caller can never be allowed to get wrong, since the venue
    /// prices the flipped version rather than rejecting it.
    #[test]
    fn a_short_leg_is_a_negative_ratio_and_a_long_leg_a_positive_one() {
        assert_eq!(SpreadLegDirection::Short.ratio(), -1);
        assert_eq!(SpreadLegDirection::Long.ratio(), 1);
        let legs = SpreadLegs::new(vec![
            SpreadLeg::new(SpreadLegDirection::Short, "SPXW 260803P7560").unwrap(),
            SpreadLeg::new(SpreadLegDirection::Long, "SPXW 260803P7510").unwrap(),
        ])
        .unwrap();
        let url = spread_stream_url(&legs, SpreadGreeksRequest::Enabled);
        assert!(url.contains("legs[0].Ratio=-1"), "{url}");
        assert!(url.contains("legs[1].Ratio=1"), "{url}");
    }

    /// A leg's quantity is its `Ratio`'s magnitude, the sign its direction's;
    /// zero is refused.
    #[test]
    fn a_legs_quantity_is_its_ratios_magnitude() {
        let short = SpreadLeg::new(SpreadLegDirection::Short, "SPXW 260803P7560").unwrap();
        assert_eq!(short.clone().times(2).unwrap().ratio(), -2);
        assert!(short.times(0).is_err());
    }

    /// A non-sequential or non-zero-based leg index is
    /// **unrepresentable**, not merely rejected. There is no API surface that
    /// accepts an index at all -- [`SpreadLegs`] holds an ordered set and
    /// [`spread_stream_url`] assigns `0..n` from position. This pins the
    /// emission for every leg count a condor-scale request could have.
    #[test]
    fn leg_indexes_are_emitted_sequentially_from_zero_for_every_leg_count() {
        for n in 1..=6usize {
            let legs = SpreadLegs::new(
                (0..n)
                    .map(|i| {
                        SpreadLeg::new(
                            SpreadLegDirection::Long,
                            format!("SPXW 260803C{}", 7000 + i),
                        )
                        .unwrap()
                    })
                    .collect(),
            )
            .unwrap();
            let url = spread_stream_url(&legs, SpreadGreeksRequest::Enabled);
            for i in 0..n {
                assert!(url.contains(&format!("legs[{i}].Symbol=")), "n={n}: {url}");
                assert!(url.contains(&format!("legs[{i}].Ratio=")), "n={n}: {url}");
            }
            assert!(
                !url.contains(&format!("legs[{n}].")),
                "n={n} emitted an extra index: {url}"
            );
            assert_eq!(url.matches(".Symbol=").count(), n, "{url}");
        }
    }

    #[test]
    fn an_empty_leg_set_is_refused_before_a_request_can_be_built() {
        let err = SpreadLegs::new(Vec::new()).unwrap_err();
        assert!(matches!(err, TsError::InvalidRequest(_)), "{err:?}");
    }

    #[test]
    fn an_empty_or_non_ascii_leg_symbol_is_refused() {
        assert!(SpreadLeg::new(SpreadLegDirection::Long, "   ").is_err());
        assert!(SpreadLeg::new(SpreadLegDirection::Long, "").is_err());
        // The query encoder is byte-oriented, so a multi-byte character would
        // travel unescaped.
        let err = SpreadLeg::new(SpreadLegDirection::Long, "SPXW\u{00e9} 260803C7500").unwrap_err();
        assert!(format!("{err}").contains("ASCII"), "{err}");
    }

    /// A raw `&` or `=` in a query VALUE would not corrupt a symbol -- it would
    /// invent an extra query PARAMETER and shift every leg index after it. That
    /// is the failure this encoder exists to prevent, and it is invisible in the
    /// path-segment case [`url_encode_symbol`] handles.
    #[test]
    fn a_symbol_carrying_a_query_delimiter_is_escaped_rather_than_shifting_the_leg_indexes() {
        let legs = SpreadLegs::new(vec![
            SpreadLeg::new(SpreadLegDirection::Long, "A&B=C+D%E").unwrap(),
            SpreadLeg::new(SpreadLegDirection::Short, "SPXW 260803P7560").unwrap(),
        ])
        .unwrap();
        let url = spread_stream_url(&legs, SpreadGreeksRequest::Enabled);
        assert!(
            url.contains("legs[0].Symbol=A%26B%3DC%2BD%25E&legs[0].Ratio=1"),
            "{url}"
        );
        assert!(url.contains("legs[1].Symbol=SPXW%20260803P7560"), "{url}");
        // Four `&` exactly: two leg separators and the enableGreeks separator...
        assert_eq!(
            url.matches('&').count(),
            4,
            "an unescaped delimiter would add one: {url}"
        );
    }

    // ------------------------------------------------- session, end to end --

    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn spread_response(server: &MockServer, route: &str, body: Vec<u8>) -> reqwest::Response {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
            .mount(server)
            .await;
        reqwest::get(format!("{}{route}", server.uri()))
            .await
            .expect("mock connect")
    }

    #[tokio::test]
    async fn next_batch_returns_none_at_a_clean_end_of_stream() {
        let server = MockServer::start().await;
        let resp = spread_response(&server, "/send", Vec::new()).await;
        let mut session = SpreadQuoteStreamSession::new(
            resp,
            Duration::from_secs(5),
            crate::barstream::SessionGate::AlwaysArmed,
        );
        assert!(session.next_batch().await.unwrap().is_none());
    }

    /// The vendor cap is a number a consumer has to plan around, so it is pinned
    /// rather than left in prose where it can drift.
    #[test]
    fn the_concurrent_stream_cap_is_ten() {
        assert_eq!(MAX_CONCURRENT_SPREAD_STREAMS, 10);
    }
}
