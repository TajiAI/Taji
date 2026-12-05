//! The login an ignored live test or an example sends on: its sign-in, and
//! an access token if it brings one, admitted into a table of its own toward
//! TradeStation's hosts.

// Each includer (a test, or an example through `#[path]`) uses a subset.
#![allow(dead_code)]

use taji_brokerage::egress::{Egress, Grant, Login};
use taji_tradestation::auth::{ACCESS_TOKEN, CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN};
use zeroize::Zeroizing;

pub fn login(key: String, secret: String, refresh: String, access: Option<String>) -> Login {
    let mut fields = vec![
        (CLIENT_ID, Zeroizing::new(key)),
        (CLIENT_SECRET, Zeroizing::new(secret)),
        (REFRESH_TOKEN, Zeroizing::new(refresh)),
    ];
    fields.extend(access.map(|access| (ACCESS_TOKEN, Zeroizing::new(access))));
    Egress::new().admit(Grant {
        plugin: "tradestation",
        record: "tradestation",
        identity: &[CLIENT_ID, REFRESH_TOKEN],
        fields,
        hosts: taji_tradestation::HOSTS,
        reveal: &[],
    })
}

/// [`login`] off `TRADESTATION_API_KEY`, `_API_SECRET` and `_REFRESH_TOKEN`,
/// read as `taji_live::env::secret` reads them; `Err` names the first missing.
pub fn from_env(access: Option<&str>) -> Result<Login, String> {
    let get = |k: &str| taji_live::env::secret(k).ok_or_else(|| format!("no {k}"));
    Ok(login(
        get("TRADESTATION_API_KEY")?,
        get("TRADESTATION_API_SECRET")?,
        get("TRADESTATION_REFRESH_TOKEN")?,
        access.map(str::to_owned),
    ))
}

/// True, after printing a `SKIP no <NAME>` cell, when the sign-in or one of
/// `extra` is missing: the keyed test returns instead of panicking.
pub fn unkeyed(class: &str, word: &str, extra: &[&str]) -> bool {
    let names = [
        "TRADESTATION_API_KEY",
        "TRADESTATION_API_SECRET",
        "TRADESTATION_REFRESH_TOKEN",
    ];
    let Some(missing) = names
        .iter()
        .chain(extra)
        .find(|n| taji_live::env::secret(n).is_none())
    else {
        return false;
    };
    taji_live::cell("tradestation", class, word, &format!("SKIP no {missing}"));
    true
}
