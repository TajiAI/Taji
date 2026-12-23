//! A second `taji` on a state dir a kernel holds exits 0 without binding: the
//! wire token the first minted is never re-minted. A `taji` whose wire port is
//! taken exits 1 and mints none. `--help` and `--version` answer before either.
//! A store file a start sets aside is named in `taji.log`.

use std::process::{Child, ExitStatus, Stdio};

const KERNEL: &str = env!("CARGO_BIN_EXE_taji");

mod kernel;

use kernel::{Kernel, command};

/// Kills a child however the test ends.
struct Spawned(Child);

impl Drop for Spawned {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Spawned {
    /// Its exit status, once it exits.
    fn exited(&mut self) -> ExitStatus {
        kernel::exit_of(&mut self.0, "the taji is still running", String::new)
    }
}

#[test]
fn heavy_a_second_taji_on_a_held_state_dir_exits_0_without_binding() {
    let first = Kernel::boot(
        KERNEL.as_ref(),
        tempfile::tempdir().unwrap(),
        |_| {},
        |kernel| kernel.ask("GET", "/", "").is_some(),
    );
    let root = first.root.path();
    let token = root.join("state/wire-token");

    let mut second = Spawned(
        command(KERNEL.as_ref(), root)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let status = second.exited();
    assert!(status.success(), "{status:?}");
    let mut said = String::new();
    std::io::Read::read_to_string(&mut second.0.stderr.take().unwrap(), &mut said).unwrap();
    let owned = format!("another Taji owns {}", root.join("state").display());
    assert!(said.contains(&owned), "{said}");
    assert_eq!(std::fs::read_to_string(&token).unwrap(), first.token);
}

/// A port another process holds ends the boot: exit 1 naming the port, and no
/// token, so no client mistakes this kernel for one that listens.
#[test]
fn a_taken_port_ends_the_boot_with_no_token() {
    let root = tempfile::tempdir().unwrap();
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port();
    let token = root.path().join("state/wire-token");
    let mut taken = Spawned(
        command(KERNEL.as_ref(), root.path())
            .env("TAJI_WIRE", port.to_string())
            .spawn()
            .unwrap(),
    );
    let status = taken.exited();
    let said = std::fs::read_to_string(root.path().join("kernel.log")).unwrap();
    assert_eq!(status.code(), Some(1), "{said}");
    assert!(said.contains(&format!("127.0.0.1:{port}")), "{said}");
    assert!(
        !token.exists(),
        "a token was minted while 127.0.0.1:{port} is taken"
    );
}

#[test]
fn heavy_a_store_file_set_aside_at_start_is_in_the_log() {
    let root = tempfile::tempdir().unwrap();
    let store = root.path().join("store");
    std::fs::create_dir(&store).unwrap();
    std::fs::write(store.join("taji.duckdb"), "not a database\n".repeat(1_000)).unwrap();
    let kernel = Kernel::boot(
        KERNEL.as_ref(),
        root,
        |_| {},
        |kernel| kernel.ask("GET", "/", "").is_some(),
    );
    let log = std::fs::read_to_string(kernel.root.path().join("state/taji.log")).unwrap();
    assert!(log.contains("it is kept as taji.duckdb.bad"), "{log}");
}

/// `taji <args>` on state under `root`: its exit code, stdout and stderr.
fn ran(root: &std::path::Path, args: &[&str]) -> (Option<i32>, String, String) {
    let out = command(KERNEL.as_ref(), root)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (out.status.code(), text(out.stdout), text(out.stderr))
}

/// A one-shot command that fails says why once, whichever stream it says it on.
#[test]
fn heavy_a_failed_one_shot_command_says_why_once() {
    let root = tempfile::tempdir().unwrap();
    let bare = root.path().join("bare");
    std::fs::create_dir(&bare).unwrap();
    let bare = bare.to_str().unwrap();
    for (args, why) in [
        (
            &["plugin", "dev", bare, "--headless"][..],
            "taji-plugin.toml",
        ),
        (&["plugin", "check", bare], "taji-plugin.toml"),
        (
            &["plugin", "new", "Bad Id", "--pane", "--dir", bare],
            "Bad Id",
        ),
        (&["registry", "keygen", bare], bare),
    ] {
        let (code, said, erred) = ran(root.path(), args);
        assert!(code != Some(0), "{args:?}");
        let told = said.matches(why).count() + erred.matches(why).count();
        assert_eq!(told, 1, "{args:?}: {said}{erred}");
    }
}

/// `--help` and `--version` answer on stdout and exit 0, whatever state dir
/// is there; a usage error is told once, on stderr.
#[test]
fn heavy_help_and_version_answer_on_stdout_and_a_usage_error_is_told_once() {
    let root = tempfile::tempdir().unwrap();
    let ran = |word: &str| ran(root.path(), &[word]);
    for word in ["--help", "-h", "help"] {
        let (code, said, erred) = ran(word);
        assert_eq!((code, erred.as_str()), (Some(0), ""), "{word}");
        assert!(said.contains("\n  taji quit "), "{word}: {said}");
    }
    for word in ["--version", "-V"] {
        let version = format!("taji {}\n", taji::VERSION);
        assert_eq!(ran(word), (Some(0), version, String::new()), "{word}");
    }
    let (code, said, erred) = ran("bogus");
    assert_eq!((code, said.as_str()), (Some(1), ""));
    assert_eq!(erred.matches("usage: ").count(), 1, "{erred}");
}
