use std::sync::mpsc;

use super::*;

/// How long a test waits for what it needs before it fails.
const HANG: Duration = Duration::from_secs(60);

/// A socket path of this test run's own, short enough for `sun_path`.
fn socket(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("sc-{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

#[test]
fn a_client_that_sends_no_line_does_not_hold_tally() {
    let path = socket("count");
    let listener = UnixListener::bind(&path).unwrap();
    std::thread::spawn(move || count(listener));
    let _silent = UnixStream::connect(&path).unwrap();
    let asking = UnixStream::connect(&path).unwrap();
    // Under `WAIT`, which a serial tally that bounds the silent client still answers within.
    asking.set_read_timeout(Some(WAIT / 2)).unwrap();
    writeln!(&asking, "SPY").unwrap();
    let mut answer = String::new();
    BufReader::new(&asking).read_line(&mut answer).unwrap();
    assert_eq!(answer, "1\n");
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn a_helper_that_never_answers_is_refused() {
    let path = socket("reach");
    let listener = UnixListener::bind(&path).unwrap();
    let (tx, rx) = mpsc::channel();
    let asked = path.clone();
    std::thread::spawn(move || {
        let _ = tx.send(reach(|| UnixStream::connect(&asked), Some("SPY")));
    });
    let refusal = rx.recv_timeout(HANG).unwrap().unwrap_err();
    assert_eq!((refusal.status, refusal.error.as_str()), (502, "helper"));
    drop(listener);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn tally_without_home_is_refused() {
    let refusal = tally_socket(None).unwrap_err();
    assert_eq!((refusal.status, refusal.error.as_str()), (502, "helper"));
    assert_eq!(refusal.reason, "a helper's socket: HOME is not set");
}
