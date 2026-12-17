//! The sim account binds after the wire's first answer, and a place after it
//! is accepted. A place that is the wire's very first request
//! can still meet `404 no node at trading/orders/equity` (the loop starts a
//! few ms before the boot's flight lands): that is how the wire behaves.

use std::cell::RefCell;
use std::time::{Duration, Instant};

const KERNEL: &str = env!("CARGO_BIN_EXE_taji");
const BOOTS: usize = 3;
const PLACE: &str = r#"{"kind":{"Order":{"instrument":{"Equity":{"symbol":"RKLB"}},"side":"Buy","qty":"1","entry":"Market","tif":"Day"}},"ref_price":"12.60"}"#;
const ROUTE: &str = "/verb/trading/orders/equity/place";

mod kernel;

use kernel::Kernel;

/// The first answer to a place, and the answer to a place once `taji_sim`
/// reads bound.
fn first_place(root: tempfile::TempDir) -> (u16, String, u16) {
    let first = RefCell::new(None);
    let kernel = Kernel::boot(
        KERNEL.as_ref(),
        root,
        |_| {},
        |kernel| {
            let Some((status, body)) = kernel.ask("POST", ROUTE, PLACE) else {
                return false;
            };
            let body = String::from_utf8_lossy(&body).into_owned();
            *first.borrow_mut() = Some((status, body));
            true
        },
    );
    let (status, body) = first.into_inner().expect("the first place answered");
    let deadline = Instant::now() + kernel::HANG;
    loop {
        if let Some((200, link)) = kernel.ask("GET", "/read/link", "")
            && String::from_utf8_lossy(&link).contains(r#""bound":true"#)
        {
            break;
        }
        assert!(Instant::now() < deadline, "taji_sim never bound");
        std::thread::sleep(Duration::from_millis(5));
    }
    let (placed, _) = kernel
        .ask("POST", ROUTE, PLACE)
        .expect("a place after the bind answers");
    (status, body, placed)
}

#[test]
fn the_sim_binds_after_the_wires_first_answer() {
    for boot in 0..BOOTS {
        let (status, body, placed) = first_place(tempfile::tempdir().unwrap());
        eprintln!("boot {boot}: first place {status} {body}; place then {placed}");
        assert!(
            status == 202 || (status == 404 && body.contains("no node at trading/orders/equity")),
            "boot {boot}: first place answered {status} {body}"
        );
        assert_eq!(placed, 202, "boot {boot}: a place after the bind");
    }
}
