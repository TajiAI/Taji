use std::collections::VecDeque;
use std::task::{Context, Poll};

use super::*;

/// A socket's client end over channels.
pub(crate) struct Pipe {
    heard: mpsc::UnboundedReceiver<Message>,
    said: mpsc::UnboundedSender<Message>,
}

impl Stream for Pipe {
    type Item = Result<Message, Error>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.get_mut().heard.poll_recv(cx).map(|m| m.map(Ok))
    }
}

impl Sink<Message> for Pipe {
    type Error = Error;

    fn poll_ready(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), Error>> {
        Poll::Ready(Ok(()))
    }

    fn start_send(self: Pin<&mut Self>, item: Message) -> Result<(), Error> {
        self.said.send(item).map_err(|_| Error::ConnectionClosed)
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), Error>> {
        Poll::Ready(Ok(()))
    }

    fn poll_close(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), Error>> {
        Poll::Ready(Ok(()))
    }
}

/// A socket's server end: what it sends, and what the client said after its
/// login, which the dial itself sends.
pub(crate) struct Server {
    says: mpsc::UnboundedSender<Message>,
    heard: mpsc::UnboundedReceiver<Message>,
}

impl Server {
    pub(crate) fn say(&self, frame: Value) {
        (self.says.send(Message::text(frame.to_string()))).expect("a client");
    }

    pub(crate) fn answer(&self, status: u16, message: &str) {
        self.say(json!({"event": "login", "status": status, "message": message}));
    }

    pub(crate) async fn hears(&mut self) -> Message {
        self.heard.recv().await.expect("a frame")
    }

    /// The client let go of the socket, saying nothing more.
    async fn left(&mut self) {
        assert_eq!(self.heard.recv().await, None);
    }
}

pub(crate) type Queue = Arc<Mutex<VecDeque<Result<Pipe, SendError>>>>;

/// A stream whose dials take the queued sockets in turn, then fail.
pub(crate) fn queued() -> (FmpStream, Queue) {
    let queue = Queue::default();
    let sockets = queue.clone();
    let dial: Dial = Arc::new(move || {
        let next = sockets.lock().expect("the queue").pop_front();
        Box::pin(async move {
            let pipe = next.unwrap_or_else(|| Err(SendError::Stream("nothing listens".into())))?;
            Ok(Box::pin(pipe) as Conn)
        })
    });
    (FmpStream::over(dial), queue)
}

pub(crate) fn listen(queue: &Queue) -> Server {
    let (says, heard_by_client) = mpsc::unbounded_channel();
    let (said, heard) = mpsc::unbounded_channel();
    queue.lock().expect("the queue").push_back(Ok(Pipe {
        heard: heard_by_client,
        said,
    }));
    Server { says, heard }
}

pub(crate) fn asked(event: &str, symbols: &[&str]) -> Message {
    let symbols: Vec<String> = symbols.iter().map(ToString::to_string).collect();
    ask(event, &symbols)
}

pub(crate) fn trade(symbol: &str, price: f64) -> Value {
    json!({"s": symbol, "t": 1_797_863_460_000_i64, "type": "T", "lp": price, "ls": 5})
}

fn shut() -> Result<Heard, broadcast::error::RecvError> {
    Ok(Heard::Shut(RECONNECTING.into()))
}

#[test]
fn an_ask_is_the_event_and_its_tickers() {
    let Message::Text(said) = asked("subscribe", &["zzz", "zz-b"]) else {
        panic!("not text");
    };
    assert_eq!(
        serde_json::from_str::<Value>(&said).expect("JSON"),
        json!({"event": "subscribe", "data": {"ticker": ["zzz", "zz-b"]}})
    );
}

#[tokio::test(start_paused = true)]
async fn a_symbol_is_subscribed_once_the_login_is_taken_and_heard_until_let_go_or_it_is_replaced() {
    let (stream, queue) = queued();
    let mut first = listen(&queue);
    let mut zzz = stream.subscribe("ZZZ");
    let mut class_b = stream.subscribe("ZZ-B");
    first.say(json!({"event": "heartbeat"}));
    first.answer(200, "Welcome");
    // One frame of both: neither went out before the answer.
    assert_eq!(first.hears().await, asked("subscribe", &["zz-b", "zzz"]));
    let mut later = stream.subscribe("YYY");
    assert_eq!(first.hears().await, asked("subscribe", &["yyy"]));
    let mut again = stream.subscribe("zzz");
    first.say(json!({"s": "ZZZ", "t": 1_797_863_460_000_i64, "type": "B", "lp": 9.0}));
    for (symbol, price) in [("ELSE", 1.0), ("ZZZ", 11.0), ("zz-b", 12.0), ("yyy", 13.0)] {
        first.say(trade(symbol, price));
    }
    assert_eq!(zzz.recv().await, Ok(Heard::Tick(trade("ZZZ", 11.0))));
    assert_eq!(again.recv().await, Ok(Heard::Tick(trade("ZZZ", 11.0))));
    assert_eq!(class_b.recv().await, Ok(Heard::Tick(trade("zz-b", 12.0))));
    assert_eq!(later.recv().await, Ok(Heard::Tick(trade("yyy", 13.0))));
    assert_eq!(locked(&stream.state).breaks, 1, "a break is not served");

    drop(later);
    assert_eq!(first.hears().await, asked("unsubscribe", &["yyy"]));
    drop((zzz, again, class_b));
    first.left().await;

    // The last let go closed the socket: the next symbol opens another.
    let mut second = listen(&queue);
    let mut zzz = stream.subscribe("ZZZ");
    second.answer(200, "Welcome");
    assert_eq!(second.hears().await, asked("subscribe", &["zzz"]));
    stream.end("replaced");
    assert_eq!(zzz.recv().await, Ok(Heard::Lapsed("replaced".into())));
    second.left().await;
    // An ask that was on its way when the login went dials nothing.
    let late = stream.subscribe("YYY").recv().await;
    assert_eq!(late, Ok(Heard::Lapsed("replaced".into())));
    assert!(locked(&stream.state).asks.is_none(), "no session on it");
}

/// A socket that opens and does not take the login waits longer each time.
#[tokio::test(start_paused = true)]
async fn a_drop_says_shut_and_is_dialled_again_later_each_time_until_the_login_is_taken() {
    let (stream, queue) = queued();
    let mut mute = listen(&queue);
    let servers = [listen(&queue), listen(&queue)];
    let mut silent = listen(&queue);
    let start = Instant::now();
    let mut zzz = stream.subscribe("ZZZ");
    assert_eq!(zzz.recv().await, shut(), "the login unanswered");
    assert_eq!(start.elapsed(), HANDSHAKE);
    let mut dropped = vec![Instant::now()];
    mute.left().await;
    for mut server in servers {
        server.answer(503, "Unavailable");
        server.left().await;
        assert_eq!(zzz.recv().await, shut(), "another answer to it");
        dropped.push(Instant::now());
    }
    silent.answer(200, "Welcome");
    assert_eq!(silent.hears().await, asked("subscribe", &["zzz"]));
    assert!(dropped[1] - dropped[0] >= BASE_BACKOFF);
    assert!(dropped[2] - dropped[1] >= 2 * BASE_BACKOFF);
    assert!(dropped[2].elapsed() >= 4 * BASE_BACKOFF);

    let taken = Instant::now();
    assert!(matches!(silent.hears().await, Message::Ping(_)));
    assert_eq!(taken.elapsed(), PING_AFTER);
    let mut second = listen(&queue);
    assert_eq!(zzz.recv().await, shut(), "a ping unanswered");
    assert_eq!(taken.elapsed(), PING_AFTER + PONG_WITHIN);
    second.answer(200, "Welcome");
    assert_eq!(second.hears().await, asked("subscribe", &["zzz"]));
    second.say(trade("ZZZ", 11.0));
    assert_eq!(zzz.recv().await, Ok(Heard::Tick(trade("ZZZ", 11.0))));

    let mut third = listen(&queue);
    drop(second);
    assert_eq!(zzz.recv().await, shut(), "a socket dropped");
    third.answer(200, "Welcome");
    assert_eq!(third.hears().await, asked("subscribe", &["zzz"]));
    third.say(trade("ZZZ", 11.0));
    assert_eq!(zzz.recv().await, Ok(Heard::Tick(trade("ZZZ", 11.0))));
}

/// FMP answers a 401 and leaves the socket open: this end closes it.
#[tokio::test(start_paused = true)]
async fn a_401_login_is_the_plans_refusal_and_is_not_dialled_again() {
    let (stream, queue) = queued();
    let mut first = listen(&queue);
    let _second = listen(&queue);
    let mut zzz = stream.subscribe("ZZZ");
    let mut yyy = stream.subscribe("YYY");
    first.answer(401, "Unauthorized");
    for symbol in [&mut zzz, &mut yyy] {
        assert_eq!(
            symbol.recv().await,
            Ok(Heard::Refused(NOT_STREAMED.to_string()))
        );
        assert_eq!(
            symbol.recv().await,
            Err(broadcast::error::RecvError::Closed)
        );
    }
    first.left().await;
    assert!(locked(&stream.state).asks.is_none(), "the session is over");
    assert_eq!(queue.lock().expect("the queue").len(), 1, "dialled again");
}

#[test]
fn a_failed_logins_words_hide_a_key_they_echo() {
    let key = "FMPTESTKEY0123456789ABCDEFGHIJKL";
    let frame = json!({"event": "login", "status": 500, "message": format!("no such key {key}")});
    assert_eq!(
        answer("login", &frame),
        Some(Answer::Failed("500 no such key <key>".into()))
    );
    let bare = json!({"event": "login"});
    assert!(matches!(answer("login", &bare), Some(Answer::Failed(_))));
}
