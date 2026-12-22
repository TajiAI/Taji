//! Error type.
//!
//! The shape here follows one rule: **a failure that could be mistaken for
//! healthy data gets its own variant.** A gap-filler that receives a short window
//! cannot tell truncation from a quiet market, so anything that could produce a
//! short window must surface as an error rather than as `Ok(fewer_bars)`.

use thiserror::Error;

pub type Result<T> = std::result::Result<T, TsError>;

#[derive(Debug, Error)]
pub enum TsError {
    #[error("http transport: {0}")]
    Transport(#[from] reqwest::Error),

    /// The login failed a send some way other than its refusal or the wire:
    /// perhaps sent, never unsent, so read wherever `Transport` is.
    #[error("send: {0}")]
    Lost(String),

    #[error("json decode: {0}")]
    Json(#[from] serde_json::Error),

    /// A line on an open stream that is not JSON. Unlike a body that does not
    /// decode, a redial replays the snapshot or history and is likely clean.
    #[error("stream frame decode: {0}")]
    StreamFrame(serde_json::Error),

    /// A non-2xx response, with the vendor's own message preserved. The message
    /// is load-bearing: TradeStation's 400s explain themselves precisely (the
    /// history-limit and mutual-exclusion messages both name the fix), and
    /// flattening them to a status code throws that away.
    #[error("tradestation {status}: {message}")]
    Api { status: u16, message: String },

    /// The access token could not be minted or refreshed.
    #[error("auth: {0}")]
    Auth(String),

    /// The token endpoint refused the sign-in itself (a 400, 401 or 403: a
    /// dead or revoked refresh token): only a new sign-in repairs it.
    #[error("auth: {0}")]
    SignIn(String),

    /// A stream carried a control frame where a data frame was expected.
    ///
    /// This exists because an expired token on stream CONNECT returns **HTTP 200**
    /// with a JSON error object as the first frame. A decoder that assumes frame
    /// one is a bar either mis-parses it or waits forever on a dead stream, so the
    /// control frame has to be a first-class outcome rather than a parse failure.
    ///
    /// **This is the EXPIRED-token shape only, and it is not the only one.** A
    /// *corrupted* token 401s at the transport instead, before any frame arrives
    /// (a transport-level 401 on connect), and is handled by
    /// the retry in [`crate::http`] rather than here. Reading this variant as
    /// "CONNECT never returns a real 401" is a documented misreading -- see
    /// [`crate::auth`]'s module doc.
    #[error("stream control frame (status {status:?}): {message}")]
    StreamControl {
        status: Option<i64>,
        message: String,
    },

    /// The read deadline expired: no frame arrived within the allowed window.
    ///
    /// The half-open case. Not a transport error -- the socket is fine and the OS
    /// has nothing to report, which is exactly why this must be detected here.
    #[error("stream read deadline expired after {elapsed_secs}s of silence")]
    StreamStalled { elapsed_secs: u64 },

    /// A request was built that the vendor would reject, caught before sending.
    ///
    /// Preferring a local refusal to a round-trip is not about latency: it keeps
    /// the *reason* attached to the call site, where a 400 arriving later would
    /// have to be re-attributed.
    #[error("invalid request: {0}")]
    InvalidRequest(String),

    /// A bar could not be converted at the stamp seam.
    ///
    /// Loud by construction: a stamp that cannot be
    /// converted must never fall back to the un-converted value, because the two
    /// conventions differ by exactly one interval and the wrong one is a plausible
    /// timestamp that silently shifts every downstream join.
    #[error("stamp conversion: {0}")]
    Stamp(String),

    /// A successfully-decoded (2xx) response carried a value this crate does
    /// not know how to interpret safely: an order `Status` code outside the
    /// 14-row v2-documented table (`orders::STATUS_TABLE`), a `Route` echo
    /// that doesn't match what was sent, or a populated venue shape this
    /// crate has never captured evidence for (e.g. a non-flat `Positions`
    /// array, never yet observed).
    ///
    /// Distinct from [`TsError::Api`] (an HTTP-level vendor rejection, known
    /// before any body is parsed) and [`TsError::InvalidRequest`] (a request
    /// refused before it was ever sent): this fires AFTER a 2xx, on values
    /// INSIDE an otherwise well-formed response. Named for the same reason
    /// [`TsError::Stamp`] exists, above: on the money path, a plausible-
    /// looking wrong guess is worse than a loud refusal.
    #[error("unrecognized wire value: {0}")]
    UnrecognizedValue(String),

    /// The sign-in's `budget` refused the request before it was sent, or the
    /// venue answered a 429 naming it (`x-ratelimit-resource`); it frees in `retry_after_ms`. Never resent
    /// by the client.
    #[error("the {budget} rate budget is spent; retry in {retry_after_ms} ms")]
    RateLimited { budget: String, retry_after_ms: u64 },
}

impl From<taji_plugin::vendor::brokerage::queue::Held> for TsError {
    fn from(held: taji_plugin::vendor::brokerage::queue::Held) -> Self {
        TsError::RateLimited {
            retry_after_ms: held.retry_after_ms(),
            budget: held.budget,
        }
    }
}

impl TsError {
    /// Does this error mean "reconnect and refill", as opposed to "stop"?
    ///
    /// Deliberately conservative. An auth failure is NOT retryable here -- retrying
    /// a stream connect with a token the server just rejected produces a tight
    /// reconnect loop against the rate limiter, and the caller must mint a fresh
    /// token first.
    #[must_use]
    pub fn is_recoverable(&self) -> bool {
        match self {
            TsError::Transport(_)
            | TsError::Lost(_)
            | TsError::StreamStalled { .. }
            | TsError::StreamFrame(_)
            | TsError::RateLimited { .. } => true,
            TsError::Api { status, .. } => *status >= 500 || matches!(status, 408 | 429),
            TsError::StreamControl { status, .. } => {
                // A 401 control frame means the token died mid-stream: recoverable,
                // but only after a refresh, which `reconnect` sequences.
                matches!(status, Some(401) | Some(429)) || status.is_none_or(|s| s >= 500)
            }
            TsError::Auth(_)
            | TsError::SignIn(_)
            | TsError::Json(_)
            | TsError::InvalidRequest(_)
            | TsError::Stamp(_)
            | TsError::UnrecognizedValue(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stalled_stream_is_recoverable_because_the_socket_is_not_the_problem() {
        assert!(TsError::StreamStalled { elapsed_secs: 30 }.is_recoverable());
    }

    #[test]
    fn a_bad_request_is_not_recoverable_because_retrying_rebuilds_the_same_bad_request() {
        assert!(!TsError::InvalidRequest("barsback=0".into()).is_recoverable());
        assert!(
            !TsError::Api {
                status: 400,
                message: "mutually exclusive".into()
            }
            .is_recoverable()
        );
    }

    #[test]
    fn a_stamp_failure_never_retries_and_never_falls_back() {
        // The point of the variant: the two conventions differ by one interval, so
        // an un-converted stamp is a *plausible* wrong answer, not an obvious one.
        assert!(!TsError::Stamp("unit Minute, interval 0".into()).is_recoverable());
    }

    #[test]
    fn an_unrecognized_wire_value_never_retries_and_never_falls_back() {
        // Same shape as the stamp seam: retrying re-decodes the identical body and
        // gets the identical unrecognized value back.
        assert!(!TsError::UnrecognizedValue("Status code ZZZ".into()).is_recoverable());
    }

    #[test]
    fn server_side_and_throttle_failures_are_recoverable() {
        assert!(
            TsError::Api {
                status: 503,
                message: "".into()
            }
            .is_recoverable()
        );
        assert!(
            TsError::Api {
                status: 429,
                message: "".into()
            }
            .is_recoverable()
        );
        assert!(
            TsError::RateLimited {
                budget: "quotes".into(),
                retry_after_ms: 1
            }
            .is_recoverable()
        );
    }
}
