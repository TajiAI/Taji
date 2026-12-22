/// Errors from brokerage operations.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum BrokerageError {
    #[error("auth failed: {0}")]
    Auth(String),

    /// The retry in whole seconds, rounded up: the words a person reads. On a
    /// write, a 429 the venue answered without taking the order: none exists,
    /// and a fresh submit is safe. A 429 that may follow a landed order is
    /// [`Self::AckedUnconfirmed`].
    #[error("rate limited, retry after {} s", retry_after_ms.div_ceil(1000))]
    RateLimited { retry_after_ms: u64 },

    /// A multi-page bars read rate limited after some pages landed: `bars`
    /// are those pages', covering `[from, end)` of the ask.
    #[error(
        "rate limited after part of the range, retry after {} s",
        retry_after_ms.div_ceil(1000)
    )]
    RateLimitedPart {
        retry_after_ms: u64,
        bars: Vec<taji_types::OHLCV>,
        from: i64,
    },

    #[error("not found: {0}")]
    NotFound(String),

    /// A determinate refusal: the adapter refused before sending, or the venue
    /// definitely refused a write it received. No order exists; stadium ends
    /// the intent rejected.
    #[error("order rejected: {0}")]
    OrderRejected(String),

    /// A DETERMINATE venue refusal — a 4xx answer to a request that would have
    /// created or changed an order. The venue did NOT act, so the pre-request
    /// state stands and a caller may route around it.
    ///
    /// The separation from [`Self::AckedUnconfirmed`], [`Self::Network`] and
    /// [`Self::Provider`] is the whole point: those carry states in which the
    /// venue MAY have acted, and a caller must never degrade on one of those,
    /// because the second wire action would be taken on an ambiguous first one.
    #[error("venue refused: {status} -- {body}")]
    Refused { status: u16, body: String },

    /// A request, read or write, that provably never reached the venue: the
    /// connection failed before it was written (`reqwest::Error::is_connect`),
    /// or its login refused it. No order exists, as with [`Self::Refused`].
    #[error("not sent: {0}")]
    NotSent(String),

    /// A write that may have reached the venue and was not confirmed: a
    /// timeout or broken read after the request left, a 5xx, or a 2xx whose
    /// body does not confirm. The venue may hold it; reconcile decides.
    #[error("sent, unconfirmed: {0}")]
    AckedUnconfirmed(String),

    /// The venue cannot move this order or leg in place, by its shape or its
    /// state (Alpaca's `accepted`): nothing moved, so a caller may cancel and
    /// place it again.
    #[error("not movable in place: {0}")]
    NotInPlace(String),

    /// On a write, the request may have reached the venue; stadium leaves the
    /// intent for reconcile.
    #[error("network: {0}")]
    Network(String),

    /// On a write, the request may have reached the venue; stadium leaves the
    /// intent for reconcile.
    #[error("provider: {0}")]
    Provider(String),

    #[error("not connected")]
    NotConnected,

    /// Minted before any wire call; an adapter that learns a shape is
    /// unsupported from the venue's answer returns `OrderRejected`.
    #[error("operation not supported by this brokerage: {0}")]
    Unsupported(String),

    /// A read or stream of a continuous future the provider serves no
    /// continuous series for, in its words.
    #[error("{0}")]
    NoContinuous(String),
}

impl BrokerageError {
    /// The one refusal for a shape an adapter does not send: `<venue> does not
    /// send <shape>`, `shape` an [`crate::intent::OrderWord`] or `tif gtd`,
    /// `notional`, `effect`, `extended hours` and the like.
    #[must_use]
    pub fn unsent(venue: &str, shape: &str) -> Self {
        Self::Unsupported(format!("{venue} does not send {shape}"))
    }

    /// Itself, met before a write's one send: the venue holds nothing, so what
    /// would read as possibly live is [`Self::NotSent`].
    #[must_use]
    pub fn before_send(self) -> Self {
        match self {
            Self::AckedUnconfirmed(words) | Self::Network(words) | Self::Provider(words) => {
                Self::NotSent(words)
            }
            e @ (Self::Auth(_) | Self::NotFound(_) | Self::NotConnected) => {
                Self::NotSent(e.to_string())
            }
            e => e,
        }
    }

    /// Itself, its words [`crate::number::masked`].
    #[must_use]
    pub fn masked(self) -> Self {
        let cut = |words: String| crate::number::masked(&words).into_owned();
        match self {
            Self::Auth(words) => Self::Auth(cut(words)),
            Self::NotFound(words) => Self::NotFound(cut(words)),
            Self::OrderRejected(words) => Self::OrderRejected(cut(words)),
            Self::Refused { status, body } => Self::Refused {
                status,
                body: cut(body),
            },
            Self::NotSent(words) => Self::NotSent(cut(words)),
            Self::AckedUnconfirmed(words) => Self::AckedUnconfirmed(cut(words)),
            Self::NotInPlace(words) => Self::NotInPlace(cut(words)),
            Self::Network(words) => Self::Network(cut(words)),
            Self::Provider(words) => Self::Provider(cut(words)),
            Self::Unsupported(words) => Self::Unsupported(cut(words)),
            Self::NoContinuous(words) => Self::NoContinuous(cut(words)),
            Self::RateLimited { .. } | Self::RateLimitedPart { .. } | Self::NotConnected => self,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::BrokerageError;

    /// Before its one send a write left nothing, so no failure there may read as
    /// possibly live; a refusal or a wait keeps its meaning.
    #[test]
    fn a_failure_before_the_send_is_not_sent() {
        type E = BrokerageError;
        for e in [
            E::Auth("a".into()),
            E::NotFound("a".into()),
            E::AckedUnconfirmed("a".into()),
            E::Network("a".into()),
            E::Provider("a".into()),
            E::NotConnected,
        ] {
            assert!(matches!(e.before_send(), E::NotSent(_)));
        }
        let wait = E::RateLimited { retry_after_ms: 1 };
        assert!(matches!(wait.before_send(), E::RateLimited { .. }));
        let refused = E::Unsupported("a".into());
        assert!(matches!(refused.before_send(), E::Unsupported(_)));
    }

    /// A 429's hint reads whole seconds, never "retry after 30000ms".
    #[test]
    fn a_rate_limits_retry_reads_in_whole_seconds() {
        let said = |retry_after_ms| BrokerageError::RateLimited { retry_after_ms }.to_string();
        assert_eq!(said(30_000), "rate limited, retry after 30 s");
        assert_eq!(said(1_500), "rate limited, retry after 2 s");
    }
}
