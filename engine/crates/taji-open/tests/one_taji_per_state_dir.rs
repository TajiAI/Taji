//! A second `taji` on a state dir a kernel holds exits 0 without binding: the
//! wire token the first minted is never re-minted. A `taji` whose wire port is
//! taken exits 1 and mints none.

use std::process::{Child, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const KERNEL: &str = env!("CARGO_BIN_EXE_taji");

mod kernel;

use kernel::{BACKSTOP, Kernel, command};

/// Kills a child however the test ends.
struct Spawned(Child);

impl Drop for Spawned {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Spawned {
    /// Its exit status, once it exits; `alive` checked on each poll until then.
    fn exited(&mut self, alive: impl Fn()) -> ExitStatus {
        let deadline = Instant::now() + BACKSTOP;
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                return status;
            }
            alive();
            assert!(Instant::now() < deadline, "the taji is still running");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[test]
fn a_second_taji_on_a_held_state_dir_exits_0_without_binding() {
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
    let status = second.exited(|| {});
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
    let status = taken.exited(|| {
        assert!(
            !token.exists(),
            "a token was minted while 127.0.0.1:{port} is taken"
        );
    });
    let said = std::fs::read_to_string(root.path().join("kernel.log")).unwrap();
    assert_eq!(status.code(), Some(1), "{said}");
    assert!(said.contains(&format!("127.0.0.1:{port}")), "{said}");
    assert!(!token.exists());
}
