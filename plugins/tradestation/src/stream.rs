//! Newline-delimited JSON frame reader for TradeStation's chunked streams.
//!
//! # The rule this module enforces
//!
//! **HTTP chunks are not message delimiters.** TradeStation documents it, and a
//! raw socket capture confirms it: of 543 frames in
//! the capture, **4 spanned more than one chunk**. A reader that
//! treats one chunk as one message corrupts roughly 1 frame in 135 -- and keeps
//! running. That is the failure worth designing against: not a loud one, but an
//! occasional bad bar in an otherwise healthy-looking feed.
//!
//! So this reader is deliberately transport-agnostic. It accepts arbitrary byte
//! slices -- whatever the transport happened to hand over, chunk-aligned or not --
//! and emits only whole frames, holding any partial tail. It cannot be *told* the
//! wrong boundary because it is never told a boundary at all.
//!
//! # Control frames are data-shaped
//!
//! An expired access token on stream CONNECT returns **HTTP 200** with a JSON
//! error object as the first frame. So the status code cannot be trusted to say
//! whether a stream is healthy, and a decoder that assumes frame one is a bar
//! either mis-parses it or waits forever on a stream that will never carry data.
//! [`Frame::Control`] makes that a first-class outcome.

use serde_json::Value;

use crate::error::{Result, TsError};

/// A stream frame, after classification.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    /// A payload frame -- a bar, a quote, whatever the endpoint serves.
    Data(Value),
    /// A vendor control/error frame. Carries `StatusCode` and/or `Message`, and
    /// arrives with an HTTP status of 200 like everything else.
    Control {
        status: Option<i64>,
        message: String,
        /// The one symbol a multi-symbol quote stream's frame names
        /// (`{"Symbol":"NQU26","Error":"FAILED"}`), else `None`.
        symbol: Option<String>,
    },
}

impl Frame {
    /// Classify a decoded JSON object.
    ///
    /// The oracle is the presence of `StatusCode` or `Error`, which no observed
    /// bar or quote frame carries. `Message` alone is not enough on its own --
    /// keeping the test narrow avoids reclassifying a future data field named
    /// `Message` as a fatal control frame.
    fn classify(v: Value) -> Self {
        let status = v.get("StatusCode").and_then(Value::as_i64);
        let has_error = v.get("Error").is_some();
        if status.is_some() || has_error {
            let message = v
                .get("Message")
                .and_then(Value::as_str)
                .or_else(|| v.get("Error").and_then(Value::as_str))
                .unwrap_or("(no message)")
                .to_string();
            let symbol = v.get("Symbol").and_then(Value::as_str).map(str::to_string);
            Frame::Control {
                status,
                message,
                symbol,
            }
        } else {
            Frame::Data(v)
        }
    }

    /// Turn a control frame into the error it represents. Data frames pass through.
    pub fn into_data(self) -> Result<Value> {
        match self {
            Frame::Data(v) => Ok(v),
            Frame::Control {
                status, message, ..
            } => Err(TsError::StreamControl { status, message }),
        }
    }
}

/// Reassembles newline-delimited JSON from an arbitrarily-fragmented byte stream.
#[derive(Debug)]
pub struct FrameReader {
    buf: Vec<u8>,
    max_frame_bytes: usize,
}

impl Default for FrameReader {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameReader {
    /// The default cap on a single un-terminated frame.
    ///
    /// This is a liveness guard, not a size estimate. Without it, a peer that
    /// stops emitting newlines -- or a mis-negotiated response that is not
    /// newline-delimited at all -- grows the buffer without bound and the process
    /// dies of memory exhaustion rather than of a diagnosable stream fault. The
    /// largest observed frame is under 1 KB; 1 MiB is four orders of magnitude of
    /// headroom and still bounded.
    pub const DEFAULT_MAX_FRAME_BYTES: usize = 1024 * 1024;

    #[must_use]
    pub fn new() -> Self {
        Self {
            buf: Vec::with_capacity(8192),
            max_frame_bytes: Self::DEFAULT_MAX_FRAME_BYTES,
        }
    }

    #[must_use]
    pub fn with_max_frame_bytes(max_frame_bytes: usize) -> Self {
        Self {
            buf: Vec::with_capacity(8192),
            max_frame_bytes,
        }
    }

    /// Feed bytes; get back every frame that completed.
    ///
    /// A partial tail stays buffered for the next call. Fragmentation is
    /// invisible to the caller by construction.
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Frame>> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        let mut start = 0usize;
        while let Some(nl) = memchr_newline(&self.buf[start..]) {
            let end = start + nl;
            let line = trim_cr(&self.buf[start..end]);
            start = end + 1;
            if line.is_empty() {
                // Blank separator lines are legal and carry nothing. Silently
                // skipping them is right; parsing them as JSON is not.
                continue;
            }
            let v: Value = serde_json::from_slice(line).map_err(TsError::StreamFrame)?;
            out.push(Frame::classify(v));
        }
        self.buf.drain(..start);
        if self.buf.len() > self.max_frame_bytes {
            let n = self.buf.len();
            self.buf.clear();
            return Err(TsError::InvalidRequest(format!(
                "stream frame exceeded {} bytes ({n} buffered with no newline) -- the peer is not \
                 sending newline-delimited JSON",
                self.max_frame_bytes
            )));
        }
        Ok(out)
    }

    /// Bytes held for an incomplete frame. Non-zero here is normal mid-stream.
    #[must_use]
    pub fn pending_bytes(&self) -> usize {
        self.buf.len()
    }

    /// Drop any partial frame.
    ///
    /// Called on reconnect. The held bytes are the first half of a frame whose
    /// second half died with the old connection; carrying them across would
    /// concatenate them onto the *new* connection's first frame and produce one
    /// corrupt record at exactly the moment recovery is supposed to restore
    /// correctness.
    pub fn reset(&mut self) {
        self.buf.clear();
    }
}

fn memchr_newline(hay: &[u8]) -> Option<usize> {
    hay.iter().position(|b| *b == b'\n')
}

fn trim_cr(line: &[u8]) -> &[u8] {
    let mut end = line.len();
    while end > 0 && line[end - 1] == b'\r' {
        end -= 1;
    }
    &line[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: &str = r#"{"Close":"28270","TimeStamp":"2026-07-30T19:24:00Z","IsRealtime":true,"BarStatus":"Open"}"#;

    #[test]
    fn whole_frames_in_one_push() {
        let mut r = FrameReader::new();
        let f = r.push(format!("{BAR}\n{BAR}\n").as_bytes()).unwrap();
        assert_eq!(f.len(), 2);
        assert_eq!(r.pending_bytes(), 0);
    }

    /// The core requirement, exercised at its worst: one byte at a time. If the
    /// reader survives this it survives any chunking a proxy can invent.
    #[test]
    fn a_frame_split_across_arbitrary_boundaries_still_arrives_whole() {
        let payload = format!("{BAR}\n");
        let mut r = FrameReader::new();
        let mut got = Vec::new();
        for byte in payload.as_bytes() {
            got.extend(r.push(&[*byte]).unwrap());
        }
        assert_eq!(got.len(), 1);
        let Frame::Data(v) = &got[0] else {
            panic!("classified as control")
        };
        assert_eq!(v["TimeStamp"], "2026-07-30T19:24:00Z");
    }

    #[test]
    fn a_partial_tail_is_held_not_parsed() {
        let mut r = FrameReader::new();
        let half = &BAR[..40];
        assert!(r.push(half.as_bytes()).unwrap().is_empty());
        assert_eq!(r.pending_bytes(), 40);
        let rest = format!("{}\n", &BAR[40..]);
        assert_eq!(r.push(rest.as_bytes()).unwrap().len(), 1);
        assert_eq!(r.pending_bytes(), 0);
    }

    #[test]
    fn crlf_line_endings_are_handled() {
        let mut r = FrameReader::new();
        assert_eq!(r.push(format!("{BAR}\r\n").as_bytes()).unwrap().len(), 1);
    }

    #[test]
    fn blank_lines_are_skipped_not_parsed() {
        let mut r = FrameReader::new();
        let f = r.push(format!("\n\n{BAR}\n\n").as_bytes()).unwrap();
        assert_eq!(f.len(), 1);
    }

    /// The expired-token case: HTTP 200, and the first frame is an error object.
    #[test]
    fn an_error_object_is_classified_as_control_not_data() {
        let mut r = FrameReader::new();
        let f = r
            .push(b"{\"Message\":\"The credentials provided were invalid.\",\"StatusCode\":401}\n")
            .unwrap();
        assert_eq!(f.len(), 1);
        match &f[0] {
            Frame::Control {
                status, message, ..
            } => {
                assert_eq!(*status, Some(401));
                assert!(message.contains("invalid"));
            }
            Frame::Data(_) => panic!("an auth failure was classified as a bar"),
        }
    }

    #[test]
    fn a_control_frame_converts_to_a_recoverable_error() {
        let f = Frame::Control {
            status: Some(401),
            message: "expired".into(),
            symbol: None,
        };
        let e = f.into_data().unwrap_err();
        assert!(matches!(
            e,
            TsError::StreamControl {
                status: Some(401),
                ..
            }
        ));
        assert!(
            e.is_recoverable(),
            "a 401 mid-stream should reconnect after a refresh"
        );
    }

    #[test]
    fn a_bar_is_not_mistaken_for_a_control_frame() {
        let mut r = FrameReader::new();
        let f = r.push(format!("{BAR}\n").as_bytes()).unwrap();
        assert!(matches!(f[0], Frame::Data(_)));
    }

    #[test]
    fn a_peer_that_never_sends_a_newline_is_refused_rather_than_buffered_forever() {
        let mut r = FrameReader::with_max_frame_bytes(64);
        let e = r.push(&[b'x'; 128]).unwrap_err();
        assert!(format!("{e}").contains("newline-delimited"));
        // and the buffer is released rather than left holding the offending bytes
        assert_eq!(r.pending_bytes(), 0);
    }

    /// One line that is not JSON, before any live frame, redials with backoff
    /// (the snapshot replays) rather than ending the stream for good.
    #[test]
    fn an_undecodable_line_redials_rather_than_stopping() {
        use crate::reconnect::{Action, ReconnectPolicy, Reconnector};
        let e = FrameReader::new()
            .push(
                format!(
                    "{BAR}
not json
"
                )
                .as_bytes(),
            )
            .unwrap_err();
        let action = Reconnector::new(ReconnectPolicy::default()).on_stream_end(0, Some(&e));
        assert!(
            matches!(action, Action::ReconnectAfter { .. }),
            "{action:?}"
        );
    }

    #[test]
    fn reset_drops_a_half_frame_so_reconnect_cannot_splice_it_onto_the_next_one() {
        let mut r = FrameReader::new();
        r.push(&BAR.as_bytes()[..40]).unwrap();
        assert_eq!(r.pending_bytes(), 40);
        r.reset();
        assert_eq!(r.pending_bytes(), 0);
        // The next connection's first frame parses cleanly rather than inheriting
        // the previous connection's severed head.
        assert_eq!(r.push(format!("{BAR}\n").as_bytes()).unwrap().len(), 1);
    }

    #[test]
    fn malformed_json_surfaces_as_an_error_rather_than_being_skipped() {
        let mut r = FrameReader::new();
        assert!(r.push(b"{not json}\n").is_err());
    }
}
