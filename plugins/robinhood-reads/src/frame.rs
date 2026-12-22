//! The tool frame's vocabulary: its envelope, its `data`, and the error a
//! refusal or a frame of the wrong shape is.

use serde_json::Value;
use taji_plugin::vendor::brokerage;

/// What went wrong, split by who fixes it.
///
/// Every arm's payload is already credential-free by construction — refusal details
/// carry STATUS LINES and vendor messages, never response bodies — so deriving
/// `Debug` cannot leak one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpError {
    /// The refresh grant failed, or the endpoint answered 401. Construction-or-boot
    /// refusal material: no retry loop and no degraded mode, because a credential
    /// does not heal on its own.
    Auth(String),
    /// Could not reach the endpoint, timed out, or the body was not parseable as
    /// JSON-RPC.
    Transport(String),
    /// The connection failed before the request was written: nothing left.
    NotSent(String),
    /// A JSON-RPC `error`, or an MCP `isError` result that is NOT a not-found shape.
    /// Includes both cap refusals, whose text names the fix.
    Vendor(String),
    /// The vendor's own throttle refusal ("RATE_LIMITED: ...") or an HTTP 429,
    /// split from `Vendor` because the caller may retry it after
    /// [`RATE_LIMIT_HOLD`]. Positive, prefix-anchored classification only: any
    /// unrecognized vendor message stays `Vendor` and therefore a hard refusal.
    RateLimited(String),
    /// Refused on the session's own budget: nothing was sent.
    Budget(brokerage::queue::Held),
    /// The vendor's `rh_error_category: "unknown_tool"`: its server does not serve
    /// the named tool to this client. Measured 2026-09-22 on `get_advanced_orders`.
    UnknownTool(String),
    /// The frame arrived, decoded as JSON, and did not carry a key a Taji node
    /// needs. Named `"<tool>: no <key>"` and NEVER defaulted: a zero buying power
    /// or an absent order state read as a fact would move the book on a shape
    /// nobody measured.
    Shape(String),
    /// A place was sent once and the transport died, the venue throttled it, or
    /// the MCP server relayed an upstream failure (a 5xx/408, timeout prose, or a
    /// JSON-RPC internal or server error), so this process does not
    /// know whether the venue took it. The caller reconciles before the book
    /// moves; it never re-sends and never assumes.
    Ambiguous(String),
    /// The alone-batch rejection shape, parsed.
    ///
    /// Two consumers can read this differently and both be right: a SCREEN
    /// classifies it as "not listed" (that is the answer it asked for), and a FETCH
    /// treats it as vendor incompleteness (a screen over the same vendor already
    /// ran, so a symbol disappearing between the two passes is a mid-boot vendor
    /// inconsistency, not a population fact).
    NotFoundAlone {
        missing: Vec<String>,
        inactive: Vec<String>,
    },
}

impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            McpError::Auth(d) => write!(f, "auth: {d}"),
            McpError::Transport(d) => write!(f, "transport: {d}"),
            McpError::NotSent(d) => write!(f, "not sent: {d}"),
            McpError::Vendor(d) => write!(f, "vendor: {d}"),
            McpError::RateLimited(d) => write!(f, "rate limited: {d}"),
            McpError::Budget(held) => write!(f, "not sent: {held}"),
            McpError::UnknownTool(d) => write!(f, "unknown tool: {d}"),
            McpError::Shape(d) => write!(f, "shape: {d}"),
            McpError::Ambiguous(d) => write!(f, "ambiguous: {d}"),
            McpError::NotFoundAlone { missing, inactive } => write!(
                f,
                "vendor does not carry: missing_instruments {missing:?}, inactive_instruments \
                 {inactive:?}"
            ),
        }
    }
}

/// Library politeness so callers can `?` this into a `Box<dyn Error>`. Zero
/// behavior: `Display` above is the whole message.
impl std::error::Error for McpError {}

/// How long one `RATE_LIMITED` holds every call on the session.
pub const RATE_LIMIT_HOLD: std::time::Duration = std::time::Duration::from_secs(5);

impl McpError {
    /// The throttle and the local budget as the wait a caller honours; `None`
    /// for every other class.
    #[must_use]
    pub fn rate_limited(&self) -> Option<brokerage::BrokerageError> {
        match self {
            McpError::RateLimited(_) => Some(brokerage::BrokerageError::RateLimited {
                retry_after_ms: RATE_LIMIT_HOLD.as_millis() as u64,
            }),
            McpError::Budget(held) => Some(held.clone().into()),
            _ => None,
        }
    }
}

/// MCP tool results arrive as `result.content[] = {type: "text", text: "..."}`.
pub(crate) fn tool_text(v: &Value) -> String {
    v.pointer("/result/content")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|i| i.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default()
}

/// The tool result's payload, JSON-parsed. `structuredContent` when the server sends
/// it, otherwise the concatenated text.
pub fn tool_payload(v: &Value) -> Value {
    if let Some(sc) = v.pointer("/result/structuredContent") {
        return sc.clone();
    }
    serde_json::from_str::<Value>(&tool_text(v)).unwrap_or(Value::Null)
}

/// The alone-batch rejection shape, if this text is one.
///
/// Both spellings are real and mean different things:
/// `API error 404: {"missing_instruments":["BK"]}` — the symbol does not resolve at
/// all — and `API error 400: {"inactive_instruments":["EA"]}` — known, no longer
/// trading.
///
/// It parses the embedded JSON rather than matching on the prose, and it returns
/// `None` unless the names it found are a SUBSET of what was requested. A server that
/// named a symbol we did not send is answering about something else, and classifying
/// on it would let an unrelated failure shrink a population.
pub(crate) fn parse_not_found_alone(
    text: &str,
    requested: &[String],
) -> Option<(Vec<String>, Vec<String>)> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    let parsed: Value = serde_json::from_str(text.get(start..=end)?).ok()?;
    let names = |key: &str| -> Vec<String> {
        parsed
            .get(key)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let missing = names("missing_instruments");
    let inactive = names("inactive_instruments");
    if missing.is_empty() && inactive.is_empty() {
        return None;
    }
    let known: std::collections::BTreeSet<&str> = requested.iter().map(String::as_str).collect();
    if !missing
        .iter()
        .chain(inactive.iter())
        .all(|s| known.contains(s.as_str()))
    {
        return None;
    }
    Some((missing, inactive))
}

/// Is this tool-result text the vendor's own THROTTLE refusal?
///
/// Observed verbatim on 2026-08-23T06:00:06Z, through the shipping path, on the 836-batch
/// un-paced screen: `error: RATE_LIMITED: too many requests, please try again shortly`.
///
/// The match is POSITIVE and ANCHORED, never a substring search, and the direction of the
/// remaining failure mode is the whole design: a vendor message this does not recognize stays
/// [`McpError::Vendor`], which every consumer already treats as a hard refusal. If the vendor
/// rewords its throttle text tomorrow, a paced boot refuses LOUDLY instead of retrying in a
/// silent loop against a limit it can no longer see.
///
/// The rule, in the order it applies:
///
/// 1. Trim surrounding whitespace.
/// 2. Strip at most ONE leading `error:` — the exact spelling the tool result carries — and trim
///    what follows it. `vendor: ` is deliberately NOT stripped: that prefix is
///    [`McpError`]'s own `Display`, so tolerating it would mean classifying our own formatting.
/// 3. What remains must START with the token `RATE_LIMITED`, followed by `:`, whitespace, or
///    end-of-string — so `RATE_LIMITED_SOMETHING_ELSE` is a different vendor word and does not
///    classify.
///
/// Case-sensitive throughout: the token is a machine word in the vendor's own message, and
/// case-folding it would widen the match to prose that merely mentions the concept.
pub fn is_rate_limited_text(text: &str) -> bool {
    let text = text.trim();
    let text = text.strip_prefix("error:").map_or(text, str::trim_start);
    text.strip_prefix("RATE_LIMITED").is_some_and(|rest| {
        rest.is_empty() || rest.starts_with(':') || rest.starts_with(char::is_whitespace)
    })
}

/// Is this tool-result text an upstream failure that leaves a write's fate
/// unknown?
///
/// An anchored `API error <code>` (optionally prefixed with `error:`) is
/// decided by its code alone: 5xx or 408 classifies as [`McpError::Ambiguous`],
/// any other stays [`McpError::Vendor`], whatever prose follows it. Unanchored
/// text classifies on case-insensitive timeout or upstream-failure prose,
/// because a timed-out upstream order may have landed.
pub fn is_ambiguous_error_text(text: &str) -> bool {
    const PROSE: [&str; 8] = [
        "deadline exceeded",
        "timed out",
        "timeout",
        "bad gateway",
        "service unavailable",
        "gateway timeout",
        "connection reset",
        "connection closed",
    ];
    match api_error(text) {
        Some(code) => matches!(code, Some(408 | 500..=599)),
        None => {
            let lower = text.to_lowercase();
            PROSE.iter().any(|p| lower.contains(p))
        }
    }
}

/// Whether this tool-result text states a 4xx but 408, the one text that alone proves a write was refused.
pub fn is_refusal_text(text: &str) -> bool {
    matches!(api_error(text), Some(Some(400..=407 | 409..=499)))
}

/// The code of an anchored `API error <code>` text (optionally prefixed with `error:`), `Some(None)` where what
/// follows is no HTTP code; `None` for any other text.
fn api_error(text: &str) -> Option<Option<u16>> {
    let text = text.trim();
    let text = text.strip_prefix("error:").map_or(text, str::trim_start);
    let rest = text.strip_prefix("API error ")?;
    let code = rest.get(..3).filter(|_| {
        let tail = &rest[3..];
        tail.is_empty() || tail.starts_with([':', '{']) || tail.starts_with(char::is_whitespace)
    });
    Some(code.and_then(|digits| digits.parse().ok()))
}

/// The error class of a JSON-RPC envelope that is a refusal, or `None` for a result.
/// Shared by every tool so a throttle classifies the same on each.
pub fn tool_error(value: &Value, requested: &[String]) -> Option<McpError> {
    // A JSON-RPC-level error, and an MCP `isError: true` result, are the same event
    // wearing two envelopes -- the vendor uses the second for tool refusals and the
    // first for protocol ones.
    let rpc_code = value.pointer("/error/code").and_then(Value::as_i64);
    let error_text = if let Some(err) = value.get("error") {
        Some(
            err.get("message")
                .and_then(Value::as_str)
                .map_or_else(|| err.to_string(), str::to_string),
        )
    } else if value
        .pointer("/result/isError")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        Some(tool_text(value))
    } else {
        None
    };
    let text = error_text?;
    if value
        .pointer("/result/_meta/rh_error_category")
        .and_then(Value::as_str)
        == Some("unknown_tool")
    {
        return Some(McpError::UnknownTool(text));
    }
    Some(match parse_not_found_alone(&text, requested) {
        Some((missing, inactive)) => McpError::NotFoundAlone { missing, inactive },
        // The vendor's THROTTLE refusal is the one tool-result error a consumer may
        // lawfully retry after a wait, so it is split out here -- at the one
        // boundary that already parses this text -- rather than by matching the
        // string a second time at the call site.
        None if is_rate_limited_text(&text) => McpError::RateLimited(text),
        // A JSON-RPC internal or server error, or a relayed upstream failure,
        // leaves whether a write landed unknown.
        None if rpc_code.is_some_and(|c| c == -32603 || (-32099..=-32000).contains(&c)) => {
            McpError::Ambiguous(text)
        }
        None if is_ambiguous_error_text(&text) => McpError::Ambiguous(text),
        // Everything else keeps the vendor's own words: a cap refusal names the
        // fix ("split your request into smaller batches", "narrow the range or
        // coarsen the interval"), and paraphrasing it would throw that away.
        None => McpError::Vendor(text),
    })
}

/// The tool result's `data` object, or the shape refusal naming the tool. An
/// object or array that is no frame (neither `result` nor `error`) is
/// Robinhood's REST body itself, which the tool carries under `data` (a web-app
/// read); any other value is no data.
pub fn data_of(tool: &str, value: &Value) -> Result<Value, McpError> {
    if value.get("result").is_none() && value.get("error").is_none() {
        return if value.is_object() || value.is_array() {
            Ok(value.clone())
        } else {
            Err(McpError::Shape(format!("{tool}: no data")))
        };
    }
    if let Some(e) = tool_error(value, &[]) {
        return Err(e);
    }
    tool_payload(value)
        .get("data")
        .cloned()
        .ok_or_else(|| McpError::Shape(format!("{tool}: no data")))
}

/// `data.<key>`, the array a list-shaped tool answers under (every key measured
/// 2026-09-19).
pub fn rows_of(tool: &str, data: &Value, key: &str) -> Result<Vec<Value>, McpError> {
    data.get(key)
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| McpError::Shape(format!("{tool}: no {key}")))
}

/// A named string off a row. Strings only: every money and quantity field this
/// venue publishes is decimal TEXT, and accepting a number here would be this
/// decoder deciding what the vendor meant.
pub fn text(tool: &str, row: &Value, key: &str) -> Result<String, McpError> {
    row.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| McpError::Shape(format!("{tool}: no {key}")))
}

/// `data.next`, the cursor a caller follows until it is absent.
pub fn next_of(data: &Value) -> Option<String> {
    data.get("next")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn syms(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_string()).collect()
    }

    /// The laundering rail, at the one place it can be enforced mechanically.
    ///
    /// A server that names a symbol the request did not carry is answering about
    /// something else. Classifying on it would let an unrelated failure shrink a
    /// population.
    #[test]
    fn a_not_found_naming_an_unrequested_symbol_is_never_classified() {
        assert!(
            parse_not_found_alone(
                "API error 404: {\"missing_instruments\":[\"ZZZZ\"]}",
                &syms(&["BK"]),
            )
            .is_none()
        );
        assert!(parse_not_found_alone("some other failure entirely", &syms(&["BK"])).is_none());
        assert!(parse_not_found_alone("API error 500: {}", &syms(&["BK"])).is_none());
    }

    /// A relayed upstream 5xx or 408, timeout or upstream-failure prose, and a
    /// JSON-RPC internal or server error classify as `Ambiguous`; an anchored
    /// 4xx refusal (whatever prose it carries) and every other error stay `Vendor`.
    #[test]
    fn upstream_failures_classify_as_ambiguous_refusals_stay_vendor() {
        let is_err = |text: &str| {
            serde_json::json!({
                "result": {"isError": true, "content": [{"type": "text", "text": text}]},
            })
        };
        for text in [
            "API error 500: unavailable",
            "API error 502: bad gateway",
            "API error 504",
            "error: API error 503: upstream busy",
            "API error 408: request timeout",
            "upstream deadline exceeded",
            "request timed out",
            "error: Request Timeout",
            "Bad Gateway",
            "service unavailable",
            "upstream gateway timeout",
            "connection reset by peer",
            "connection closed before message completed",
        ] {
            assert!(
                matches!(tool_error(&is_err(text), &[]), Some(McpError::Ambiguous(_))),
                "{text}"
            );
        }
        for text in [
            "API error 400: insufficient buying power",
            "API error 401: unauthorized",
            "API error 403: forbidden",
            "API error 404: not found",
            "API error 422: tick size",
            "API error 429: too many requests",
            "API error 5000: not an HTTP status",
            "API error 400: upstream timeout on the quote",
            "error: API error 422: connection closed by the exchange",
            "multi-leg option orders are not available through this tool yet",
        ] {
            assert!(
                matches!(tool_error(&is_err(text), &[]), Some(McpError::Vendor(_))),
                "{text}"
            );
        }
        let rpc_err = |code: i64, message: &str| {
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": 2,
                "error": {"code": code, "message": message},
            })
        };
        for (code, message) in [(-32603, "Internal error"), (-32000, "Server error")] {
            assert!(
                matches!(
                    tool_error(&rpc_err(code, message), &[]),
                    Some(McpError::Ambiguous(_))
                ),
                "{code}"
            );
        }
        for (code, message) in [
            (-32602, "Invalid params: bad price"),
            (-32601, "Method not found"),
            (-32600, "Invalid Request"),
        ] {
            assert!(
                matches!(
                    tool_error(&rpc_err(code, message), &[]),
                    Some(McpError::Vendor(_))
                ),
                "{code}"
            );
        }
    }

    /// A null value is no frame and no REST body: the shape refusal, never
    /// `Ok(Null)`.
    #[test]
    fn a_null_value_is_no_data() {
        assert_eq!(
            data_of("tool", &Value::Null),
            Err(McpError::Shape("tool: no data".to_string()))
        );
        let body = serde_json::json!({"results": []});
        assert_eq!(data_of("tool", &body), Ok(body));
    }
}
