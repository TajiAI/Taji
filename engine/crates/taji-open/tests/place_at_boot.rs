//! The sim account binds within a second of the wire's first answer, and a
//! place after it is accepted. A place that is the wire's very first request
//! can still meet `404 no node at trading/orders/equity` (the loop starts a
//! few ms before the boot's flight lands): that is how the wire behaves.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const KERNEL: &str = env!("CARGO_BIN_EXE_taji");
const BACKSTOP: Duration = Duration::from_secs(120);
const BOOTS: usize = 3;
const WINDOW: Duration = Duration::from_secs(1);
const PLACE: &str = r#"{"kind":{"Order":{"instrument":{"Equity":{"symbol":"RKLB"}},"side":"Buy","qty":"1","entry":"Market","tif":"Day"}},"ref_price":"12.60"}"#;

struct Kernel {
    child: Child,
    port: u16,
    token: String,
}

impl Drop for Kernel {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn(root: &Path, port: u16) -> Child {
    let state = root.join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("settings.json"), r#"{"data.yahoo":false}"#).unwrap();
    Command::new(KERNEL)
        .current_dir(root)
        .env("HOME", root)
        .env("TAJI_HOME", root.join("home"))
        .env("TAJI_STATE_DIR", &state)
        .env("TAJI_STORE_DIR", root.join("store"))
        .env("TAJI_HEADLESS", "1")
        .env("TAJI_NO_UPDATE_CHECK", "1")
        .env("TAJI_NO_REPORT", "1")
        .env("TAJI_WIRE", port.to_string())
        .env_remove("TAJI_SNAPSHOT")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(root.join("kernel.log")).unwrap())
        .spawn()
        .unwrap()
}

impl Kernel {
    fn ask(&self, method: &str, path: &str, body: &str) -> Option<(u16, String)> {
        let mut stream = TcpStream::connect_timeout(
            &SocketAddr::from(([127, 0, 0, 1], self.port)),
            Duration::from_secs(5),
        )
        .ok()?;
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .ok()?;
        let request = format!(
            "{method} {path} HTTP/1.0\r\nhost: 127.0.0.1\r\nx-taji-token: {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
            self.token,
            body.len()
        );
        stream.write_all(request.as_bytes()).ok()?;
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        let status = answer.get(9..12)?.parse().ok()?;
        let body = answer.split_once("\r\n\r\n").map_or("", |(_, body)| body);
        Some((status, body.to_string()))
    }
}

/// The first answer to a place, how long after it `taji_sim` reads bound, and
/// the answer to a place once it does.
fn first_place(root: &Path) -> (u16, String, Duration, u16) {
    let state = root.join("state");
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut kernel = Kernel {
        child: spawn(root, port),
        port,
        token: String::new(),
    };
    let deadline = Instant::now() + BACKSTOP;
    let (status, body, at) = loop {
        assert!(
            kernel.child.try_wait().unwrap().is_none(),
            "the kernel exited"
        );
        assert!(Instant::now() < deadline, "no wire answer in {BACKSTOP:?}");
        if let Ok(token) = std::fs::read_to_string(state.join("wire-token"))
            && !token.is_empty()
        {
            kernel.token = token.trim().to_string();
            if let Some((status, body)) =
                kernel.ask("POST", "/verb/trading/orders/equity/place", PLACE)
            {
                break (status, body, Instant::now());
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    let bound = loop {
        if let Some((200, link)) = kernel.ask("GET", "/read/link", "")
            && link.contains(r#""bound":true"#)
        {
            break at.elapsed();
        }
        assert!(Instant::now() < deadline, "taji_sim never bound");
        std::thread::sleep(Duration::from_millis(5));
    };
    let (placed, _) = kernel
        .ask("POST", "/verb/trading/orders/equity/place", PLACE)
        .expect("a place after the bind answers");
    (status, body, bound, placed)
}

#[test]
fn the_sim_binds_within_a_second_of_the_wires_first_answer() {
    for boot in 0..BOOTS {
        let root = tempfile::tempdir().unwrap();
        let (status, body, bound, placed) = first_place(root.path());
        eprintln!(
            "boot {boot}: first place {status} {body}; bound after {bound:?}; place then {placed}"
        );
        assert!(
            status == 202 || (status == 404 && body.contains("no node at trading/orders/equity")),
            "boot {boot}: first place answered {status} {body}"
        );
        assert!(
            bound < WINDOW,
            "boot {boot}: bound {bound:?} after the first answer"
        );
        assert_eq!(placed, 202, "boot {boot}: a place after the bind");
    }
}
