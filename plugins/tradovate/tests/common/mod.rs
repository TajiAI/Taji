//! The demo login an ignored live test sends on, off `TRADOVATE_NAME`,
//! `_PASSWORD`, `_CID` and `_SEC` (the process, or the `.env` `TAJI_LIVE_ENV`
//! names) and a fresh device id, admitted into a table of its own toward the
//! demo hosts alone.

use taji_brokerage::egress::{Egress, Grant, Login};
use taji_tradovate::{CID, DEVICE_ID, NAME, PASSWORD, SEC};
use zeroize::Zeroizing;

/// `None` (a SKIP) unless all four names are set.
pub fn demo_login() -> Option<Login> {
    // A vendor-facing device id: it must differ per run, pin or not.
    #[allow(clippy::disallowed_methods)]
    let device = uuid::Uuid::new_v4().to_string();
    let env = |key: &str| taji_live::env::secret(key).map(Zeroizing::new);
    Some(Egress::new().admit(Grant {
        plugin: "tradovate",
        record: "tradovate",
        identity: &[NAME, PASSWORD, CID, SEC, DEVICE_ID],
        fields: vec![
            (NAME, env("TRADOVATE_NAME")?),
            (PASSWORD, env("TRADOVATE_PASSWORD")?),
            (CID, env("TRADOVATE_CID")?),
            (SEC, env("TRADOVATE_SEC")?),
            (DEVICE_ID, Zeroizing::new(device)),
        ],
        hosts: &["demo.tradovateapi.com", "md-demo.tradovateapi.com"],
        reveal: &[],
    }))
}
