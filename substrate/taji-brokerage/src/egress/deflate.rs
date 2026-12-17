//! [`Login::dial_deflate`]: a dial offering permessage-deflate (RFC 7692),
//! which tungstenite 0.30 cannot read (a compressed frame sets RSV1), on
//! `yawc`. Plugins see tungstenite's [`Message`] alone, so this body is the
//! one thing to change when tungstenite ships deflate.

use std::pin::Pin;
use std::task::{Context, Poll, ready};

use futures_util::{Sink, Stream};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::{Message, Utf8Bytes};
use yawc::close::CloseCode;
use yawc::{CompressionLevel, Frame, OpCode, Options, TcpWebSocket, WebSocketError};

use super::{Login, SendError};

/// The headers every dial writes for itself, never copied from the request.
const OWN: [header::HeaderName; 5] = [
    header::CONNECTION,
    header::UPGRADE,
    header::SEC_WEBSOCKET_KEY,
    header::SEC_WEBSOCKET_VERSION,
    header::SEC_WEBSOCKET_EXTENSIONS,
];

impl Login {
    /// [`Login::dial`] offering permessage-deflate (RFC 7692): the same
    /// handshake swap, over the default TLS roots. A refused upgrade is
    /// [`SendError::Handshake`]; every other failure, in words with this
    /// login's values redacted, [`SendError::Stream`].
    pub async fn dial_deflate(
        &self,
        req: impl IntoClientRequest + Unpin,
    ) -> Result<Deflated, SendError> {
        let (req, _) = self.handshake(req)?;
        let url = req
            .uri()
            .to_string()
            .parse()
            .map_err(|e| SendError::Stream(format!("not a socket url: {e}")))?;
        let mut builder = yawc::HttpRequestBuilder::new();
        for (name, value) in req.headers() {
            if !OWN.contains(name) {
                builder = builder.header(name, value);
            }
        }
        let options = Options::default().with_compression_level(CompressionLevel::fast());
        let ws = yawc::WebSocket::connect(url)
            .with_options(options)
            .with_request(builder)
            .await
            .map_err(|e| self.failed(&e))?;
        Ok(Deflated {
            ws,
            login: self.clone(),
            done: false,
        })
    }

    fn failed(&self, e: &WebSocketError) -> SendError {
        match e {
            WebSocketError::InvalidStatusCode(status) => SendError::Handshake(*status),
            e => SendError::Stream(
                String::from_utf8_lossy(&self.redact(e.to_string().as_bytes())).into_owned(),
            ),
        }
    }
}

/// A socket [`Login::dial_deflate`] opened: tungstenite's messages in and
/// out, inflated and deflated as negotiated. Pings are answered for it; the
/// stream ends at the peer's close or the first failure.
pub struct Deflated {
    ws: TcpWebSocket,
    login: Login,
    done: bool,
}

impl Stream for Deflated {
    type Item = Result<Message, SendError>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if this.done {
            return Poll::Ready(None);
        }
        let read = ready!(this.ws.poll_next_frame(cx));
        let message = match read {
            Err(WebSocketError::ConnectionClosed) => None,
            Err(e) => Some(Err(this.login.failed(&e))),
            Ok(frame) => Some(message(frame)),
        };
        this.done = !matches!(message, Some(Ok(ref m)) if !m.is_close());
        Poll::Ready(message)
    }
}

impl Sink<Message> for Deflated {
    type Error = SendError;

    fn poll_ready(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), SendError>> {
        let this = self.get_mut();
        Pin::new(&mut this.ws)
            .poll_ready(cx)
            .map_err(|e| this.login.failed(&e))
    }

    fn start_send(self: Pin<&mut Self>, item: Message) -> Result<(), SendError> {
        let this = self.get_mut();
        let frame = frame(item)?;
        Pin::new(&mut this.ws)
            .start_send(frame)
            .map_err(|e| this.login.failed(&e))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), SendError>> {
        let this = self.get_mut();
        Pin::new(&mut this.ws)
            .poll_flush(cx)
            .map_err(|e| this.login.failed(&e))
    }

    fn poll_close(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), SendError>> {
        let this = self.get_mut();
        Pin::new(&mut this.ws)
            .poll_close(cx)
            .map_err(|e| this.login.failed(&e))
    }
}

/// `frame` as tungstenite's message; a continuation never reaches here,
/// since yawc reassembles a fragmented message.
fn message(frame: Frame) -> Result<Message, SendError> {
    let (opcode, _, payload) = frame.clone().into_parts();
    Ok(match opcode {
        OpCode::Text => Message::Text(
            Utf8Bytes::try_from(payload)
                .map_err(|_| SendError::Stream("a text frame not UTF-8".into()))?,
        ),
        OpCode::Binary | OpCode::Continuation => Message::Binary(payload),
        OpCode::Ping => Message::Ping(payload),
        OpCode::Pong => Message::Pong(payload),
        OpCode::Close => Message::Close(frame.close_code().map(|code| {
            CloseFrame {
                code: u16::from(code).into(),
                reason: frame
                    .close_reason()
                    .ok()
                    .flatten()
                    .unwrap_or_default()
                    .into(),
            }
        })),
    })
}

/// `message` as yawc's frame; a raw frame is tungstenite's alone.
fn frame(message: Message) -> Result<Frame, SendError> {
    Ok(match message {
        Message::Text(text) => Frame::text(bytes::Bytes::from(text)),
        Message::Binary(bytes) => Frame::binary(bytes),
        Message::Ping(bytes) => Frame::ping(bytes),
        Message::Pong(bytes) => Frame::pong(bytes),
        Message::Close(close) => match close {
            Some(close) => Frame::close(CloseCode::from(u16::from(close.code)), close.reason),
            None => Frame::close(CloseCode::Normal, ""),
        },
        Message::Frame(_) => {
            return Err(SendError::Refused("a raw frame on a deflate socket".into()));
        }
    })
}
