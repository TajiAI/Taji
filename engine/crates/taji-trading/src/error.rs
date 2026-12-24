use taji_plugin::vendor::{BindError, VendorError};

/// A refusal's word, what the wire answers 409 with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Word {
    Account,
    Alias,
    Arming,
    ClassRequired,
    ClassUnsupported,
    Halted,
    LiveIntent,
    Locked,
    Moved,
    NoBasis,
    NotAdoptable,
    NotConfirmed,
    NotHalted,
    NotLive,
    NotOpen,
    NotSighted,
    NotWorking,
    PartlyFilled,
    ReasonRequired,
    Rev,
    StaleDraft,
    StillHalted,
    ThroughMarket,
    Write,
}

impl Word {
    /// Its wire word.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Word::Account => "account",
            Word::Alias => "alias",
            Word::Arming => "arming",
            Word::ClassRequired => "class_required",
            Word::ClassUnsupported => "class_unsupported",
            Word::Halted => "halted",
            Word::LiveIntent => "live_intent",
            Word::Locked => "locked",
            Word::Moved => "moved",
            Word::NoBasis => "no_basis",
            Word::NotAdoptable => "not_adoptable",
            Word::NotConfirmed => "not_confirmed",
            Word::NotHalted => "not_halted",
            Word::NotLive => "not_live",
            Word::NotOpen => "not_open",
            Word::NotSighted => "not_sighted",
            Word::NotWorking => "not_working",
            Word::PartlyFilled => "partly_filled",
            Word::ReasonRequired => "reason_required",
            Word::Rev => "rev",
            Word::StaleDraft => "stale_draft",
            Word::StillHalted => "still_halted",
            Word::ThroughMarket => "through_market",
            Word::Write => "write",
        }
    }
}

/// Why [`crate::TradingRoot::set_rows`] put none of its rows in force.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RowsError {
    /// A row fails [`crate::SeatGate::bounds`], or names a key another row
    /// puts on another account; the sentence names the row and the bound.
    #[error("config: {0}")]
    Bounds(String),
    /// A row on a live account, which no row is in force on yet.
    #[error("config: {key} on {account}: a row on a live account is not in force yet")]
    Live { key: String, account: String },
    /// A root being replaced, or an actor that would not swap.
    #[error("{0}")]
    Core(String),
}

/// Every way constructing or booting the kernel's `TradingRoot` can refuse.
///
/// The credential path is payload-free: `VaultError` is collapsed to
/// a bare tag rather than formatted into ours, so no format string here can grow
/// a credential.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TradingError {
    /// A paper pin refused; the sentence says which.
    #[error("refusing: {0}")]
    PaperPin(String),
    /// A live pin refused; the sentence says which.
    #[error("refusing: {0}")]
    LivePin(String),
    /// The vault holds no credential for the arm.
    #[error("no credential for this arm is stored in the secure vault")]
    NoStoredCredentials,
    /// The arm's HTTP client did not build.
    #[error("the venue arm could not build its HTTP client")]
    ClientBuild,
    /// The configuration is wrong; the sentence says how.
    #[error("config: {0}")]
    Config(String),
    /// An order core error, in its words.
    #[error("{0}")]
    Core(String),
    /// This intent was not placed and whether the venue holds an order for it
    /// is unknown: never re-sent, reconcile resolves it.
    #[error("ambiguous submit for intent {intent_id}: {detail}")]
    AmbiguousSubmit {
        /// The intent that may be at the venue.
        intent_id: uuid::Uuid,
        /// What was ambiguous.
        detail: String,
    },
    /// The halt directory's path.
    #[error("halt directory {0} is not usable")]
    HaltDir(String),
    /// The account id nothing is bound to.
    #[error("no account {0} is bound to this root")]
    UnknownAccount(String),
    /// An owner feed asked to resume after more rows than the account's
    /// stream holds.
    #[error("{account}'s journal holds {len} rows; a feed cannot resume after row {after}")]
    FeedPastEnd {
        account: String,
        after: u64,
        len: u64,
    },
    /// An owner feed's mark names a row the account's stream no longer holds
    /// at its place: the stream was replaced.
    #[error("{account}'s journal row {n} is not the row the feed's mark names")]
    FeedMoved { account: String, n: u64 },
    /// A submit the gate or the venue refused: NO ORDER EXISTS. It is an `Err`
    /// rather than an `Ok` carrying a refusal so that nothing above can forward
    /// it as a placed order and draw a line for it.
    #[error("refused: {0}")]
    Refused(String),
    /// An act whose sender had given up on it by the time it could send.
    #[error("{0}")]
    Expired(String),
    /// `P` over a symbol with neither a position nor a staged limit entry.
    #[error("nothing on {0} to write a plan over")]
    NoPlanAnchor(String),
    /// The live-intent rule: the order did not say which side of the paper/live line it is
    /// for. `word` is what the wire answers 409 with.
    /// The live-intent rule refused the order.
    #[error("{detail}")]
    LiveIntent {
        /// The word the wire answers 409 with.
        word: Word,
        /// The sentence the refusal carries.
        detail: String,
    },
    /// The strategy door refused a send or a read ([`crate::strategy::Door`]):
    /// `word` is what the wire answers 409 with, 403 for `not_granted`.
    #[error("{detail}")]
    Door {
        /// The door's word.
        word: crate::strategy::DoorWord,
        /// The sentence the refusal carries.
        detail: String,
    },
    /// A plan refused at the door.
    #[error(transparent)]
    Plan(#[from] taji_brokerage::order::PlanError),
    /// An order's shape refused at the door: the wire's 422.
    #[error(transparent)]
    Intent(#[from] taji_brokerage::intent::IntentError),
    /// The rule armed on the first names the second, which has no target leg.
    #[error("a rule armed on {0} names {1}, which the plan's binding has no target leg for")]
    RuleUnbound(String, String),
    /// The venue would not cancel an order it holds and this root never placed.
    /// Its own id, and its own words.
    #[error("the venue would not cancel {0}: {1}")]
    VenueCancel(String, String),
    /// Neither this device's own store nor any linked provider holds the range
    /// a history read asked for. The symbol, in the words `get/bars` answers.
    #[error("no source for {0}")]
    NoSource(String),
    /// The vendor's plan refused this product for this class, in its words:
    /// the hub remembers it (`Hub::learn_refusal`) and passes over the
    /// provider as it does for [`Self::NoSource`].
    #[error("{0}")]
    PlanRefused(String),
    /// The provider serves no continuous series of this future, in its
    /// words: a read passes over it as over [`Self::NoSource`]; a live one
    /// streams the contract the provider says it trades as.
    #[error("{0}")]
    NoContinuous(String),
    /// The root booted and bound no row; each row's own reason, by its id.
    #[error("no account bound; there is no book")]
    NoneBound(std::collections::BTreeMap<String, String>),
    /// A provider refused a read, in ITS words — passed up verbatim so the
    /// client reads the vendor rather than a paraphrase of it.
    #[error("{0}")]
    Vendor(String),
    /// The provider lists no such symbol: a refusal, never an empty span.
    #[error("{} lists no {symbol}", provider.wire())]
    NotListed {
        /// The provider that lists nothing of the symbol.
        provider: taji_brokerage::ProviderId,
        /// The symbol it does not list.
        symbol: String,
    },
    /// A provider rate limited a history read, in its words.
    /// A provider rate limited a history read.
    #[error("rate limited, retry after {retry_after_ms}ms")]
    RateLimited {
        /// How long to wait, in milliseconds.
        retry_after_ms: u64,
    },
    /// A provider rate limited a multi-page read after some pages landed:
    /// `bars` cover `[from, end)` of the piece asked.
    #[error("rate limited after part of the range, retry after {retry_after_ms}ms")]
    RateLimitedPart {
        /// How long to wait, in milliseconds.
        retry_after_ms: u64,
        /// The bars that landed before the limit.
        bars: Vec<taji_types::OHLCV>,
        /// Where the piece asked starts, in UTC seconds.
        from: i64,
    },
    /// The client's ask does not parse (400).
    #[error("{0}")]
    Ask(String),
    /// An operator's adopt of a break, refused: `word` is what the wire
    /// answers 409 with.
    /// An adopt of a break refused.
    #[error("{detail}")]
    Break {
        /// The word the wire answers 409 with.
        word: Word,
        /// The sentence the refusal carries.
        detail: String,
    },
    /// The bound adapter does not implement the act, in its words.
    #[error("{0}")]
    Unsupported(String),
    /// An arm whose plan has legs only Taji would hold, without the opt-in:
    /// `legs` their labels (`SL1`, …).
    /// An arm's plan has legs only Taji would hold.
    #[error("{detail}")]
    HeldExits {
        /// The legs' labels.
        legs: Vec<String>,
        /// The sentence the refusal carries, for a person.
        detail: String,
        /// What a program sends to accept them.
        remedy: &'static str,
    },
    /// A metered provider restated what the store holds: the whole span is
    /// bought again only through `fetch`, as any uncovered span is.
    #[error("{} restated {from}..{to}: fetch this span on a desk", provider.wire())]
    FetchFirst {
        /// The metered provider that restated the span.
        provider: taji_brokerage::ProviderId,
        /// The span's start, in UTC seconds.
        from: i64,
        /// The span's end, in UTC seconds.
        to: i64,
    },
}

impl TradingError {
    /// Why, as a place's answer and the notice of it both say it: a refusal's own
    /// words, else the error's.
    #[must_use]
    pub fn why(&self) -> String {
        match self {
            Self::Refused(why) => why.clone(),
            err => err.to_string(),
        }
    }
}

impl From<VendorError> for TradingError {
    fn from(e: VendorError) -> Self {
        match e {
            VendorError::PaperPin(why) => Self::PaperPin(why),
            VendorError::LivePin(why) => Self::LivePin(why),
            VendorError::NoStoredCredentials => Self::NoStoredCredentials,
            VendorError::ClientBuild => Self::ClientBuild,
            VendorError::Config(why) => Self::Config(why),
            VendorError::NoSource(why) => Self::NoSource(why),
            VendorError::PlanRefused(why) => Self::PlanRefused(why),
            VendorError::NoContinuous(why) => Self::NoContinuous(why),
            VendorError::Vendor(why) => Self::Vendor(why),
            e @ VendorError::SignIn(_) => Self::Vendor(e.to_string()),
            VendorError::NotListed { provider, symbol } => Self::NotListed { provider, symbol },
            VendorError::RateLimited { retry_after_ms } => Self::RateLimited { retry_after_ms },
            VendorError::RateLimitedPart {
                retry_after_ms,
                bars,
                from,
            } => Self::RateLimitedPart {
                retry_after_ms,
                bars,
                from,
            },
            VendorError::Ask(why) => Self::Ask(why),
            VendorError::Unsupported(why) => Self::Unsupported(why),
            VendorError::FetchFirst { provider, from, to } => {
                Self::FetchFirst { provider, from, to }
            }
        }
    }
}

/// A kernel answer handed back through a source's door (`Host`): a refusal
/// a source could state stays itself, any other is its words.
impl From<TradingError> for VendorError {
    fn from(e: TradingError) -> Self {
        match e {
            TradingError::PaperPin(why) => Self::PaperPin(why),
            TradingError::LivePin(why) => Self::LivePin(why),
            TradingError::NoStoredCredentials => Self::NoStoredCredentials,
            TradingError::ClientBuild => Self::ClientBuild,
            TradingError::Config(why) => Self::Config(why),
            TradingError::NoSource(why) => Self::NoSource(why),
            TradingError::PlanRefused(why) => Self::PlanRefused(why),
            TradingError::NoContinuous(why) => Self::NoContinuous(why),
            TradingError::Vendor(why) => Self::Vendor(why),
            TradingError::NotListed { provider, symbol } => Self::NotListed { provider, symbol },
            TradingError::RateLimited { retry_after_ms } => Self::RateLimited { retry_after_ms },
            TradingError::RateLimitedPart {
                retry_after_ms,
                bars,
                from,
            } => Self::RateLimitedPart {
                retry_after_ms,
                bars,
                from,
            },
            TradingError::Ask(why) => Self::Ask(why),
            TradingError::Unsupported(why) => Self::Unsupported(why),
            TradingError::FetchFirst { provider, from, to } => {
                Self::FetchFirst { provider, from, to }
            }
            e => Self::Vendor(e.to_string()),
        }
    }
}

/// A kernel refusal ending a venue's bind, its pin refusals never retried.
impl From<TradingError> for BindError {
    fn from(e: TradingError) -> Self {
        VendorError::from(e).into()
    }
}

/// An order core error, or a journal's, as a [`TradingError`], an ambiguous
/// submit and one never sent kept apart.
pub(crate) fn core(e: impl Into<stadium::StadiumError>) -> TradingError {
    match e.into() {
        stadium::StadiumError::AmbiguousSubmit { intent_id, detail } => {
            TradingError::AmbiguousSubmit { intent_id, detail }
        }
        e @ stadium::StadiumError::NeverSent => TradingError::Refused(e.to_string()),
        e => TradingError::Core(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use stadium::JournalError;

    use super::*;

    /// A journal's error reaches a caller as an order core error in the
    /// journal's own words, never as an ambiguous submit.
    #[test]
    fn a_journal_error_reads_in_its_words() {
        for (e, text) in [
            (
                JournalError::Unavailable("disk".into()),
                "journal unavailable: disk",
            ),
            (
                JournalError::PayloadCodec("eof".into()),
                "payload codec: eof",
            ),
            (JournalError::Backend("pg".into()), "backend: pg"),
            (
                JournalError::OwnershipConflict {
                    claim_key: "SIM:AMD".into(),
                    owner: None,
                },
                "ownership conflict on SIM:AMD: owner None",
            ),
        ] {
            let err = core(e);
            assert!(
                matches!(&err, TradingError::Core(said) if said == text),
                "{err:?}"
            );
        }
    }
}
