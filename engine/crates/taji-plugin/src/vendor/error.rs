/// Every way a source or a venue arm refuses: the kernel's own refusals
/// (`taji_trading::VendorError`) take each of these one for one.
#[derive(Clone, Debug, thiserror::Error)]
pub enum VendorError {
    /// A paper pin refused; the sentence says which.
    #[error("refusing: {0}")]
    PaperPin(String),
    /// A live pin refused; the sentence says which.
    #[error("refusing: {0}")]
    LivePin(String),
    /// The venue refused the stored sign-in (a 401, a refresh refused as
    /// spent), in its words: only a new sign-in repairs it.
    #[error("auth failed: {0}")]
    SignIn(String),
    /// The vault holds no credential for the arm.
    #[error("no credential for this arm is stored in the secure vault")]
    NoStoredCredentials,
    /// The arm's HTTP client did not build.
    #[error("the venue arm could not build its HTTP client")]
    ClientBuild,
    /// The configuration is wrong; the sentence says how.
    #[error("config: {0}")]
    Config(String),
    /// Neither this device's own store nor any linked provider holds the range
    /// a history read asked for. The symbol, in the words `get/bars` answers;
    /// or a provider serves not the ask, a plugin's 501 `not_served`, in its words.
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
    /// The bound adapter does not implement the act, in its words.
    #[error("{0}")]
    Unsupported(String),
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

/// A bars client's refusal: a rate limit stays one, so the hub can answer
/// the part it stored, and no continuous stays one; anything else is the
/// vendor's words.
pub fn vendor_error(e: taji_brokerage::error::BrokerageError) -> VendorError {
    match e {
        taji_brokerage::error::BrokerageError::NoContinuous(why) => VendorError::NoContinuous(why),
        taji_brokerage::error::BrokerageError::RateLimited { retry_after_ms } => {
            VendorError::RateLimited { retry_after_ms }
        }
        taji_brokerage::error::BrokerageError::RateLimitedPart {
            retry_after_ms,
            bars,
            from,
        } => VendorError::RateLimitedPart {
            retry_after_ms,
            bars,
            from,
        },
        e => VendorError::Vendor(e.to_string()),
    }
}

/// The kernel's sentence for a stored sign-in the vendor refused, `{title}` the vendor's name.
pub const SIGN_IN_EXPIRED: &str = "Your {title} sign-in expired. Sign in again.";
