//! The login an ignored live test sends on: its pair, admitted into a table
//! of its own toward the data hosts and the paper trading host.

use taji_plugin::vendor::brokerage::egress::{Egress, Grant, Login};
use zeroize::Zeroizing;

pub fn login(key: String, secret: String) -> Login {
    let hosts: Vec<&str> = (taji_alpaca::HOSTS.iter().copied())
        .chain(["paper-api.alpaca.markets"])
        .collect();
    Egress::new().admit(Grant {
        plugin: "alpaca",
        record: "alpaca",
        identity: &["key"],
        fields: vec![
            (taji_alpaca::KEY, Zeroizing::new(key)),
            (taji_alpaca::SECRET, Zeroizing::new(secret)),
        ],
        hosts: &hosts,
        reveal: &[],
    })
}
