//! The files written behind the loop: the settings and each Desk's three
//! mirrored files ([`crate::desks_dir`]). One thread writes them, each the
//! newest bytes it was handed, so no click waits on the disk; a file refused
//! is kept and tried again. [`read`] answers what was last handed over,
//! written yet or not, [`landed`] waits for one file, off the loop, and
//! [`flush`] leaves nothing behind. Whatever must be
//! on disk before its caller goes on (the vault, a link, a journal, an order)
//! calls `taji_persist::write_atomic` itself.

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// How long a refused file waits to be tried again.
const RETRY: Duration = Duration::from_secs(5);

static WRITER: LazyLock<Arc<Writer>> = LazyLock::new(|| {
    Writer::start(RETRY, |path, body| {
        // [`Writer::put`] made the directory: one gone since took its files with it.
        if path.parent().is_some_and(|dir| !dir.is_dir()) {
            return Ok(());
        }
        taji_persist::write_atomic(path, body)
    })
});

/// `body` handed over as `path`'s, in place of any not yet written; its
/// directory is made here.
///
/// # Errors
/// The directory could not be made.
pub fn put(path: &Path, body: impl Into<Arc<[u8]>>) -> io::Result<()> {
    WRITER.put(path, body.into())
}

/// `path`'s bytes as last handed over, else as on disk.
///
/// # Errors
/// The file's own.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    WRITER.read(path)
}

/// [`read`], as text.
///
/// # Errors
/// [`read`]'s, or it is not UTF-8.
pub fn read_to_string(path: &Path) -> io::Result<String> {
    String::from_utf8(read(path)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Whether `path` is a file, written yet or not.
#[must_use]
pub fn is_file(path: &Path) -> bool {
    WRITER.of(path, |_| ()).is_some() || path.is_file()
}

/// Why the disk refused `path`'s last write, while it still does.
#[must_use]
pub fn refused(path: &Path) -> Option<String> {
    WRITER.of(path, |file| file.refused.clone())?
}

/// Returns once what was last handed over as `path`'s is written. Never on the
/// loop.
///
/// # Errors
/// Why the disk refused it; it is kept and tried again.
pub fn landed(path: &Path) -> Result<(), String> {
    WRITER.landed(path)
}

/// Whether the disk has `path`'s write in hand.
#[cfg(test)]
pub(crate) fn writing(path: &Path) -> bool {
    WRITER.held().writes(path)
}

/// Returns once every file handed over is written, or refused once more.
pub fn flush() {
    WRITER.flush();
}

/// Drops what is not yet written under `dir`, and returns once nothing there
/// is being written.
pub fn forget(dir: &Path) {
    WRITER.forget(dir);
}

#[derive(Default)]
struct Writer {
    held: Mutex<Held>,
    /// A file was handed over, or a write ended.
    moved: Condvar,
}

#[derive(Default)]
struct Held {
    /// One a path, in the order written.
    waiting: VecDeque<File>,
    writing: Option<File>,
}

#[derive(Clone)]
struct File {
    path: PathBuf,
    body: Arc<[u8]>,
    /// Why its path's last write was refused.
    refused: Option<String>,
    /// Whether it is tried now, not once the retry time is up.
    due: bool,
}

impl Held {
    fn waiting(&mut self, path: &Path) -> Option<&mut File> {
        self.waiting.iter_mut().find(|file| file.path == path)
    }

    fn writes(&self, path: &Path) -> bool {
        (self.writing.as_ref()).is_some_and(|file| file.path == path)
    }

    fn all_due(&mut self) {
        for file in &mut self.waiting {
            file.due = true;
        }
    }
}

impl Writer {
    /// A writer of files by `write`, a refused one tried again `retry` on.
    fn start(
        retry: Duration,
        write: impl Fn(&Path, &[u8]) -> io::Result<()> + Send + 'static,
    ) -> Arc<Self> {
        let writer = Arc::new(Self::default());
        let its = writer.clone();
        std::thread::spawn(move || its.run(retry, write));
        writer
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn moved<'a>(&self, held: MutexGuard<'a, Held>) -> MutexGuard<'a, Held> {
        self.moved
            .wait(held)
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn run(&self, retry: Duration, write: impl Fn(&Path, &[u8]) -> io::Result<()>) {
        let mut held = self.held();
        loop {
            let Some(at) = held.waiting.iter().position(|file| file.due) else {
                if held.waiting.is_empty() {
                    held = self.moved(held);
                    continue;
                }
                let (again, waited) =
                    (self.moved.wait_timeout(held, retry)).unwrap_or_else(PoisonError::into_inner);
                held = again;
                if waited.timed_out() {
                    held.all_due();
                }
                continue;
            };
            let file = held.waiting.remove(at).expect("its position");
            held.writing = Some(file.clone());
            drop(held);
            let wrote = write(&file.path, &file.body);
            held = self.held();
            held.writing = None;
            let refused = wrote.err().map(|e| e.to_string());
            if let (Some(why), None) = (&refused, &file.refused) {
                log::warn!("{} not written, tried again ({why})", file.path.display());
            }
            if let Some(newer) = held.waiting(&file.path) {
                newer.refused = refused;
            } else if refused.is_some() {
                held.waiting.push_back(File {
                    refused,
                    due: false,
                    ..file
                });
            }
            self.moved.notify_all();
        }
    }

    fn put(&self, path: &Path, body: Arc<[u8]>) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut held = self.held();
        if let Some(file) = held.waiting(path) {
            file.body = body;
        } else {
            let refused = (held.writing.as_ref())
                .filter(|file| file.path == path)
                .and_then(|file| file.refused.clone());
            held.waiting.push_back(File {
                path: path.to_path_buf(),
                body,
                refused,
                due: true,
            });
        }
        held.all_due();
        self.moved.notify_all();
        Ok(())
    }

    /// `f` of `path`'s newest bytes not yet known written.
    fn of<T>(&self, path: &Path, f: impl Fn(&File) -> T) -> Option<T> {
        let mut held = self.held();
        if let Some(file) = held.waiting(path) {
            return Some(f(file));
        }
        held.writing.as_ref().filter(|w| w.path == path).map(f)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        match self.of(path, |file| file.body.clone()) {
            Some(body) => Ok(body.to_vec()),
            None => std::fs::read(path),
        }
    }

    fn landed(&self, path: &Path) -> Result<(), String> {
        let mut held = self.held();
        loop {
            let out = held.writes(path);
            match held.waiting(path) {
                Some(file) if !out && !file.due => {
                    return Err(file.refused.clone().unwrap_or_default());
                }
                None if !out => return Ok(()),
                _ => held = self.moved(held),
            }
        }
    }

    fn flush(&self) {
        let mut held = self.held();
        held.all_due();
        self.moved.notify_all();
        while held.writing.is_some() || held.waiting.iter().any(|file| file.due) {
            held = self.moved(held);
        }
    }

    fn forget(&self, dir: &Path) {
        let mut held = self.held();
        held.waiting.retain(|file| !file.path.starts_with(dir));
        while (held.writing.as_ref()).is_some_and(|file| file.path.starts_with(dir)) {
            held = self.moved(held);
        }
        held.waiting.retain(|file| !file.path.starts_with(dir));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, Sender, channel};

    use taji_types::testing::{HANG, until};

    use super::*;

    /// A writer on a disk that says each write it is asked and takes it on the
    /// test's word: whether it lands.
    struct Gated {
        writer: Arc<Writer>,
        asked: Receiver<(PathBuf, Vec<u8>)>,
        lands: Sender<bool>,
        dir: tempfile::TempDir,
    }

    /// A retry time no test reaches.
    const NEVER: Duration = Duration::MAX;

    fn gated(retry: Duration) -> Gated {
        let ((say, asked), (lands, told)) = (channel(), channel());
        let writer = Writer::start(retry, move |path, body| {
            let _ = say.send((path.to_path_buf(), body.to_vec()));
            match told.recv() {
                Ok(true) => std::fs::write(path, body),
                _ => Err(io::Error::other("full")),
            }
        });
        let dir = tempfile::tempdir().expect("a directory");
        Gated {
            writer,
            asked,
            lands,
            dir,
        }
    }

    impl Gated {
        fn put(&self, name: &str, body: &str) {
            let path = self.dir.path().join(name);
            (self.writer.put(&path, body.as_bytes().into())).expect("its directory");
        }

        fn read(&self, name: &str) -> String {
            let body = self.writer.read(&self.dir.path().join(name));
            String::from_utf8(body.expect("read")).expect("text")
        }

        /// The write the disk is asked next: its file and its bytes.
        fn asked(&self) -> (String, String) {
            let (path, body) = self.asked.recv_timeout(HANG).expect("a write");
            let name = path.strip_prefix(self.dir.path()).expect("under it");
            (
                name.display().to_string(),
                String::from_utf8(body).expect("text"),
            )
        }

        fn lands(&self, lands: bool) {
            self.lands.send(lands).expect("the disk waits");
        }
    }

    fn wrote(name: &str, body: &str) -> (String, String) {
        (name.into(), body.into())
    }

    /// While one write is out the caller goes on: the newest bytes of each
    /// file wait, a read sees them, and the bytes between are never written.
    #[test]
    fn the_newest_bytes_of_a_file_are_written_and_read_before_they_land() {
        let disk = gated(NEVER);
        disk.put("a", "1");
        assert_eq!(disk.asked(), wrote("a", "1"));
        assert_eq!(disk.read("a"), "1", "in flight");
        disk.put("a", "2");
        disk.put("deep/b", "x");
        disk.put("a", "3");
        assert_eq!(disk.read("a"), "3");
        assert!(!disk.dir.path().join("a").exists(), "nothing landed yet");
        disk.lands(true);
        assert_eq!(disk.asked(), wrote("a", "3"));
        disk.lands(true);
        assert_eq!(disk.asked(), wrote("deep/b", "x"));
        disk.lands(true);
        disk.writer.flush();
        assert_eq!(
            std::fs::read_to_string(disk.dir.path().join("a")).unwrap(),
            "3"
        );
        assert_eq!(disk.read("deep/b"), "x");
    }

    /// A refused write is tried again once the retry time is up, nothing else
    /// handed over, and is kept, read and said until it lands.
    #[test]
    fn a_refused_file_is_kept_and_tried_again() {
        let disk = gated(Duration::from_millis(1));
        let path = disk.dir.path().join("a");
        let refused = || disk.writer.of(&path, |file| file.refused.clone()).flatten();
        disk.put("a", "1");
        assert_eq!(disk.asked(), wrote("a", "1"));
        disk.lands(false);
        assert_eq!(disk.asked(), wrote("a", "1"), "tried again");
        assert_eq!(refused().as_deref(), Some("full"), "not yet taken");
        assert_eq!(disk.read("a"), "1");
        disk.lands(true);
        disk.writer.flush();
        assert_eq!(refused(), None);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "1");
    }

    /// A file handed over has a refused one tried with it, before its retry.
    #[test]
    fn a_refused_file_is_tried_with_the_next_one_handed_over() {
        let disk = gated(NEVER);
        let path = disk.dir.path().join("a");
        disk.put("a", "1");
        assert_eq!(disk.asked(), wrote("a", "1"));
        disk.lands(false);
        until("the refusal", || {
            disk.writer.of(&path, |file| !file.due) == Some(true)
        });
        disk.put("b", "x");
        assert_eq!(disk.asked(), wrote("a", "1"));
        disk.lands(true);
        assert_eq!(disk.asked(), wrote("b", "x"));
        disk.lands(true);
        disk.writer.flush();
    }

    /// A forgotten directory's write in flight is waited out and its others
    /// are dropped, one handed over during that wait too; what lies elsewhere
    /// is still written.
    #[test]
    fn a_forgotten_directory_takes_no_more_writes() {
        let disk = gated(NEVER);
        disk.put("gone/a", "1");
        assert_eq!(disk.asked(), wrote("gone/a", "1"));
        for file in ["gone/a", "gone/b", "kept"] {
            disk.put(file, "2");
        }
        let (writer, gone) = (disk.writer.clone(), disk.dir.path().join("gone"));
        let b = gone.join("b");
        let forgetting = std::thread::spawn(move || writer.forget(&gone));
        until("the drop", || disk.writer.of(&b, |_| ()).is_none());
        // Dropped by the forget only if that still waits for the write in flight.
        disk.put("gone/c", "3");
        disk.lands(true);
        assert_eq!(disk.asked(), wrote("kept", "2"));
        forgetting.join().expect("forgotten");
        disk.lands(true);
        // For a write of `c`, which must not come.
        disk.lands(true);
        disk.writer.flush();
        assert!(disk.asked.try_recv().is_err(), "nothing more under it");
    }
}
