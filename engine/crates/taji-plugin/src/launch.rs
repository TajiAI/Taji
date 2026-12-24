//! A compiled-in plugin's door to its `[[sidecars]]` rows. The kernel's
//! supervisor starts each row's program; the plugin holds a [`Sidecar`] per
//! row ([`crate::Build::sidecar`]) and names arguments, never a program.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, Lines};
use tokio::sync::oneshot;

use crate::BoxFuture;

/// The kernel's supervisor, as a compiled-in plugin reaches it.
pub trait Launch: Send + Sync {
    /// The row `sidecar`'s `run` followed by `args`, started.
    fn start(&self, sidecar: &str, args: Vec<String>) -> BoxFuture<'static, Result<Run, Refused>>;
    /// The person started the remote or channel, or an unlink must start it to sign out: an off `sidecar` may start
    /// again.
    fn anew(&self, sidecar: &str);
    /// Bar a loopback `port` this sidecar listens on from every process plugin's proxy CONNECT.
    fn bar_port(&self, _port: u16) {}
}

/// One `[[sidecars]]` row of the plugin.
pub struct Sidecar {
    name: &'static str,
    launch: Arc<dyn Launch>,
}

impl Sidecar {
    /// The row `name`, started through `launch`; a plugin's own tests pass a fake one.
    #[must_use]
    pub fn new(name: &'static str, launch: Arc<dyn Launch>) -> Self {
        Self { name, launch }
    }

    /// The row's `run` followed by `args`, started.
    ///
    /// # Errors
    /// [`Refused`]: the row is off, or its program is missing.
    pub async fn start(&self, args: impl IntoIterator<Item = String>) -> Result<Run, Refused> {
        let args = args.into_iter().collect();
        self.launch.start(self.name, args).await
    }

    /// The person started the remote or channel, or an unlink must start it to sign out: an off row may start again.
    pub fn anew(&self) {
        self.launch.anew(self.name);
    }

    /// Bar a loopback `port` this sidecar listens on from every process plugin's proxy CONNECT.
    pub fn bar_port(&self, port: u16) {
        self.launch.bar_port(port);
    }
}

/// The door of a build no supervisor was handed.
pub(crate) struct Unlaunched;

impl Launch for Unlaunched {
    fn start(&self, sidecar: &str, _: Vec<String>) -> BoxFuture<'static, Result<Run, Refused>> {
        let why = format!(
            "the sidecar `{sidecar}` has no launcher: the kernel hands a compiled-in plugin one (Build::with_launch)"
        );
        Box::pin(async move { Err(Refused::Missing(why)) })
    }

    fn anew(&self, _: &str) {}
}

/// A started program: its stdin, its stdout's lines and its end.
///
/// A `Run` dropped before its program ended (a task aborted) is ended as
/// [`Self::ending`] ends it, by the supervisor; not counted. An end asked
/// once its program's stdout has ended is the program's own: counted.
pub struct Run {
    // First, so a dropped run asks its end before its stdin closes.
    kill: oneshot::Sender<Duration>,
    stdin: Stdin,
    stdout: Lines<BufReader<Box<dyn AsyncRead + Send + Unpin>>>,
    exit: Exit,
}

/// A run's stdin, apart from it once [`Run::split`] has handed it off.
pub struct Stdin(Option<Box<dyn AsyncWrite + Send + Unpin>>);

impl Stdin {
    /// `line` and a newline.
    ///
    /// # Errors
    /// Its stdin is closed, or split off.
    pub async fn send(&mut self, line: &str) -> io::Result<()> {
        let stdin = self
            .0
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "its stdin was split off"))?;
        stdin.write_all(line.as_bytes()).await?;
        stdin.write_all(b"\n").await?;
        stdin.flush().await
    }
}

impl Run {
    /// A run over its program's pipes: `exit` carries its end; `kill`
    /// asks for it, sent the wait after which its group is killed, or
    /// dropped unsent for the supervisor's own end (stdin closed, its
    /// grace, then the group killed). An asked end is not counted, unless
    /// the program's stdout had ended before the ask: `kill` is sent or
    /// dropped before the program is handed what it exits on.
    #[must_use]
    pub fn from_parts(
        stdin: impl AsyncWrite + Send + Unpin + 'static,
        stdout: impl AsyncRead + Send + Unpin + 'static,
        exit: oneshot::Receiver<Ended>,
        kill: oneshot::Sender<Duration>,
    ) -> Self {
        let stdout: Box<dyn AsyncRead + Send + Unpin> = Box::new(stdout);
        Self {
            stdin: Stdin(Some(Box::new(stdin))),
            stdout: BufReader::new(stdout).lines(),
            exit: Exit::Waiting(exit),
            kill,
        }
    }

    /// `line` and a newline, on its stdin.
    ///
    /// # Errors
    /// Its stdin is closed, or split off.
    pub async fn send(&mut self, line: &str) -> io::Result<()> {
        self.stdin.send(line).await
    }

    /// Its stdin apart, so one task writes while another reads its lines: a
    /// program blocked on a full stdout reads no stdin, so a long write in
    /// the task that reads would wait on it for good. The run's
    /// [`Self::send`] and [`Self::finish`] then answer its stdin split off.
    /// The supervisor closes the program's stdin itself for an end the run
    /// asks with [`Self::ending`] or by being dropped; drop the [`Stdin`]
    /// after the run, since a program that exits at its stdin's end before
    /// any ask has ended on its own, counted.
    #[must_use]
    pub fn split(mut self) -> (Stdin, Self) {
        let stdin = std::mem::replace(&mut self.stdin, Stdin(None));
        (stdin, self)
    }

    /// Its next stdout line; `None` at its end.
    pub async fn line(&mut self) -> Option<String> {
        self.stdout.next_line().await.ok()?
    }

    /// Its exit, which it was not asked for: counted.
    pub async fn exited(&mut self) -> Ended {
        self.exit.ended().await
    }

    /// Its exit, asked by `line`, a command it exits on (`quit`, `logout`):
    /// the end is asked before `line` goes, so an exit at once is not
    /// counted either; its stdin stays open until the exit and its stdout
    /// is read out; past `within` its group is killed.
    ///
    /// # Errors
    /// Its stdin is closed or split off, so `line` never reached it; its
    /// end stays asked.
    pub async fn finish(self, line: &str, within: Duration) -> io::Result<Ended> {
        let Self {
            mut stdin,
            mut stdout,
            mut exit,
            kill,
        } = self;
        let _ = kill.send(within);
        stdin.send(line).await?;
        let ended = read_out(&mut stdout, &mut exit).await;
        drop(stdin);
        Ok(ended)
    }

    /// Its exit, asked: its stdin closed and its stdout read out, the
    /// supervisor's grace, then its group killed. Not counted, unless its
    /// stdout had ended first.
    pub async fn ending(self) -> Ended {
        let Self {
            stdin,
            mut stdout,
            mut exit,
            kill,
        } = self;
        drop((kill, stdin));
        read_out(&mut stdout, &mut exit).await
    }
}

/// `exit`'s end, `stdout` read and dropped meanwhile: a program blocked
/// writing to a full pipe never exits.
async fn read_out(
    stdout: &mut Lines<BufReader<Box<dyn AsyncRead + Send + Unpin>>>,
    exit: &mut Exit,
) -> Ended {
    let mut open = true;
    loop {
        tokio::select! {
            ended = exit.ended() => return ended,
            line = stdout.next_line(), if open => open = matches!(line, Ok(Some(_))),
        }
    }
}

enum Exit {
    Waiting(oneshot::Receiver<Ended>),
    Ended(Ended),
}

impl Exit {
    /// The end, kept once read; a supervisor gone unreporting is its own end.
    async fn ended(&mut self) -> Ended {
        match self {
            Self::Ended(ended) => ended.clone(),
            Self::Waiting(exit) => {
                let ended = exit.await.unwrap_or_else(|_| Ended {
                    status: None,
                    why: Some("its supervisor ended".into()),
                });
                *self = Self::Ended(ended.clone());
                ended
            }
        }
    }
}

/// How a program ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    /// Its exit code; `None` when a signal ended it.
    pub status: Option<i32>,
    /// The supervisor's sentence when it ended the program: a ceiling's,
    /// `killed after 10 s`.
    pub why: Option<String>,
}

/// A start the supervisor refused, each with its sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Off after its fifth exit in ten minutes, until [`Sidecar::anew`].
    Off(String),
    /// Its program is not there to run.
    Missing(String),
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, DuplexStream, duplex};

    use super::*;
    use crate::{Build, Post};

    const HANG: Duration = Duration::from_secs(60);

    /// A run, the program's stdin and stdout ends, its exit's sender and
    /// the supervisor's end of `kill`.
    fn piped() -> (
        Run,
        DuplexStream,
        DuplexStream,
        oneshot::Sender<Ended>,
        oneshot::Receiver<Duration>,
    ) {
        let (stdin, program_in) = duplex(256);
        let (program_out, stdout) = duplex(256);
        let (exited, exit) = oneshot::channel();
        let (kill, killed) = oneshot::channel();
        let run = Run::from_parts(stdin, stdout, exit, kill);
        (run, program_in, program_out, exited, killed)
    }

    /// What `program_in` reads until its end.
    async fn read_all(program_in: &mut DuplexStream) -> String {
        let mut read = String::new();
        program_in.read_to_string(&mut read).await.unwrap();
        read
    }

    /// `program_in` has nothing to read and is not at its end.
    async fn open(program_in: &mut DuplexStream) -> bool {
        let mut byte = [0; 1];
        tokio::select! {
            biased;
            _ = program_in.read(&mut byte) => false,
            () = std::future::ready(()) => true,
        }
    }

    const CLEAN: Ended = Ended {
        status: Some(0),
        why: None,
    };

    #[tokio::test]
    async fn a_run_from_parts_reads_lines_and_ends() {
        let (mut run, mut program_in, mut program_out, exited, _killed) = piped();
        run.send("{\"cmd\":\"login\"}").await.unwrap();
        program_out.write_all(b"auth\r\nup\nlast").await.unwrap();
        drop(program_out);
        assert_eq!(run.line().await.as_deref(), Some("auth"));
        assert_eq!(run.line().await.as_deref(), Some("up"));
        assert_eq!(run.line().await.as_deref(), Some("last"));
        assert_eq!(run.line().await, None);
        let ended = Ended {
            status: Some(1),
            why: Some("ceiling: memory past 2 GiB".into()),
        };
        exited.send(ended.clone()).unwrap();
        assert_eq!(run.exited().await, ended);
        assert_eq!(run.exited().await, ended, "an ended run stays ended");
        drop(run);
        assert_eq!(read_all(&mut program_in).await, "{\"cmd\":\"login\"}\n");
    }

    #[tokio::test]
    async fn finish_keeps_stdin_open_until_the_exit() {
        let (run, mut program_in, _program_out, exited, killed) = piped();
        let finishing = tokio::spawn(run.finish("{\"cmd\":\"logout\"}", Duration::from_secs(90)));
        assert_eq!(killed.await, Ok(Duration::from_secs(90)));
        let mut sent = [0; 17];
        program_in.read_exact(&mut sent).await.unwrap();
        assert_eq!(&sent, b"{\"cmd\":\"logout\"}\n");
        assert!(open(&mut program_in).await, "stdin closed before the exit");
        exited.send(CLEAN).unwrap();
        assert_eq!(finishing.await.unwrap().unwrap(), CLEAN);
        assert_eq!(read_all(&mut program_in).await, "");
    }

    /// A program that, once `line` is read (or its stdin's end, for
    /// `None`), writes more than its stdout holds and only then exits.
    fn talkative(
        mut program_in: DuplexStream,
        mut program_out: DuplexStream,
        exited: oneshot::Sender<Ended>,
        line: Option<&'static str>,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut read = Vec::new();
            let mut byte = [0; 1];
            while program_in.read(&mut byte).await.unwrap() == 1 {
                read.push(byte[0]);
                if line.is_some_and(|line| read == format!("{line}\n").as_bytes()) {
                    break;
                }
            }
            program_out.write_all(&[b'.'; 4096]).await.unwrap();
            exited.send(CLEAN).unwrap();
        })
    }

    #[tokio::test]
    async fn an_asked_end_reads_out_what_the_program_writes_before_its_exit() {
        let (run, program_in, program_out, exited, _killed) = piped();
        let program = talkative(program_in, program_out, exited, Some("logout"));
        let finishing = run.finish("logout", Duration::from_secs(90));
        let finished = tokio::time::timeout(HANG, finishing).await;
        assert_eq!(
            finished.map(Result::unwrap),
            Ok(CLEAN),
            "finish waited on a program blocked on its stdout"
        );
        program.await.unwrap();

        let (run, program_in, program_out, exited, _killed) = piped();
        let program = talkative(program_in, program_out, exited, None);
        let ending = tokio::time::timeout(HANG, run.ending()).await;
        assert_eq!(
            ending,
            Ok(CLEAN),
            "ending waited on a program blocked on its stdout"
        );
        program.await.unwrap();
    }

    /// What the supervisor's end of `kill` held when the program's stdin
    /// was first written and when it closed.
    #[derive(Default)]
    struct Seen {
        at_write: Option<Result<Duration, oneshot::error::TryRecvError>>,
        at_close: Option<Result<Duration, oneshot::error::TryRecvError>>,
    }

    /// The supervisor's end of `kill`, and what it held when looked at.
    type Killed = Arc<std::sync::Mutex<(oneshot::Receiver<Duration>, Seen)>>;

    /// A stdin that notes, as the program could first see a command or
    /// its stdin's end, whether the supervisor was already told the end
    /// was asked.
    struct Watched {
        stdin: DuplexStream,
        killed: Killed,
    }

    impl AsyncWrite for Watched {
        fn poll_write(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
            buf: &[u8],
        ) -> std::task::Poll<io::Result<usize>> {
            {
                let mut killed = self.killed.lock().unwrap();
                let (kill, seen) = &mut *killed;
                if seen.at_write.is_none() {
                    seen.at_write = Some(kill.try_recv());
                }
            }
            std::pin::Pin::new(&mut self.stdin).poll_write(cx, buf)
        }

        fn poll_flush(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            std::pin::Pin::new(&mut self.stdin).poll_flush(cx)
        }

        fn poll_shutdown(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            std::pin::Pin::new(&mut self.stdin).poll_shutdown(cx)
        }
    }

    impl Drop for Watched {
        fn drop(&mut self) {
            let mut killed = self.killed.lock().unwrap();
            let (kill, seen) = &mut *killed;
            seen.at_close = Some(kill.try_recv());
        }
    }

    /// A run whose stdin is [`Watched`], the program's stdin end, its
    /// exit's sender and what was seen.
    fn watched() -> (Run, DuplexStream, oneshot::Sender<Ended>, Killed) {
        let (stdin, program_in) = duplex(256);
        let (_program_out, stdout) = duplex(256);
        let (exited, exit) = oneshot::channel();
        let (kill, killed) = oneshot::channel();
        let killed = Arc::new(std::sync::Mutex::new((killed, Seen::default())));
        let stdin = Watched {
            stdin,
            killed: Arc::clone(&killed),
        };
        let run = Run::from_parts(stdin, stdout, exit, kill);
        (run, program_in, exited, killed)
    }

    #[tokio::test]
    async fn an_asked_end_is_asked_before_the_program_can_exit_on_it() {
        use oneshot::error::TryRecvError::Closed;

        let (run, _program_in, exited, killed) = watched();
        exited.send(CLEAN).unwrap();
        assert_eq!(
            run.finish("logout", Duration::from_secs(90)).await.unwrap(),
            CLEAN
        );
        let seen = std::mem::take(&mut killed.lock().unwrap().1);
        assert_eq!(
            seen.at_write,
            Some(Ok(Duration::from_secs(90))),
            "logout went before its end was asked"
        );

        let (run, _program_in, exited, killed) = watched();
        exited.send(CLEAN).unwrap();
        assert_eq!(run.ending().await, CLEAN);
        let seen = std::mem::take(&mut killed.lock().unwrap().1);
        assert_eq!(
            seen.at_close,
            Some(Err(Closed)),
            "ending closed stdin before its end was asked"
        );

        let (run, _program_in, _exited, killed) = watched();
        drop(run);
        let seen = std::mem::take(&mut killed.lock().unwrap().1);
        assert_eq!(
            seen.at_close,
            Some(Err(Closed)),
            "a dropped run closed stdin before its end was asked"
        );
    }

    #[tokio::test]
    async fn a_dropped_run_is_ended_uncounted() {
        let (run, mut program_in, _program_out, _exited, killed) = piped();
        drop(run);
        assert!(killed.await.is_err(), "kill sent, not dropped");
        assert_eq!(read_all(&mut program_in).await, "");

        let (run, mut program_in, _program_out, exited, mut killed) = piped();
        let ending = tokio::spawn(run.ending());
        assert_eq!(read_all(&mut program_in).await, "");
        assert_eq!(killed.try_recv(), Err(oneshot::error::TryRecvError::Closed));
        exited.send(CLEAN).unwrap();
        assert_eq!(ending.await.unwrap(), CLEAN);
    }

    /// A split run's stdin is written apart from its lines, the run's own
    /// write refused, and closes when that half is dropped, not with the run.
    #[tokio::test]
    async fn a_split_runs_stdin_is_written_apart_from_its_lines() {
        let (run, mut program_in, mut program_out, exited, mut killed) = piped();
        let (mut stdin, mut run) = run.split();
        program_out.write_all(b"up\n").await.unwrap();
        stdin.send("login").await.unwrap();
        let mut sent = [0; 6];
        program_in.read_exact(&mut sent).await.unwrap();
        assert_eq!(&sent, b"login\n");
        assert_eq!(run.line().await.as_deref(), Some("up"));
        let refused = run.send("again").await.unwrap_err();
        assert_eq!(
            (refused.kind(), refused.to_string()),
            (io::ErrorKind::BrokenPipe, "its stdin was split off".into())
        );
        let (mut twice, run) = run.split();
        assert!(twice.send("again").await.is_err(), "split off once only");
        exited.send(CLEAN).unwrap();
        assert_eq!(run.ending().await, CLEAN);
        assert_eq!(killed.try_recv(), Err(oneshot::error::TryRecvError::Closed));
        assert!(
            open(&mut program_in).await,
            "the run's end closed the half held apart"
        );
        drop(stdin);
        assert_eq!(read_all(&mut program_in).await, "");
    }

    #[tokio::test]
    async fn a_sidecar_with_no_launcher_answers_missing() {
        let mut build = Build::new(Post::new(|_| {}));
        let chat = build.sidecar("chat");
        assert_eq!(
            chat.start(["--quiet".to_string()]).await.err(),
            Some(Refused::Missing(
                "the sidecar `chat` has no launcher: the kernel hands a compiled-in plugin one (Build::with_launch)"
                    .into()
            ))
        );
    }
}
