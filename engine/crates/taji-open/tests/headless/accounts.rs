//! The credential and account verbs on a booted kernel: the vault ceremony,
//! the sim row's alias, approval and preferences and the data budget, each read
//! back off `GET /read/link`. No vendor links here (the exclusions name where).
//! Passwords are made per test and never put in a message.

use serde_json::json;

use super::*;

pub const COVERS: &[(&str, fn())] = &[
    ("/read/link", link_verbs_read_back_off_link),
    ("link/vault/mint", vault_ceremony),
    ("link/vault/lock", vault_ceremony),
    ("link/vault/unlock", vault_ceremony),
    ("link/vault/ttl", vault_ceremony),
    ("link/vault/forget", vault_ceremony),
    ("link/vault/prove", vault_ceremony),
    ("link/vault/rekey", vault_ceremony),
    ("link/vault/unlock_device", vault_ceremony),
    ("link/vault/enroll_device", vault_ceremony),
    ("link/prefer", link_verbs_read_back_off_link),
    (
        "link/accounts/{handle}/approve",
        link_verbs_read_back_off_link,
    ),
    (
        "link/accounts/{handle}/approvals",
        link_verbs_read_back_off_link,
    ),
    ("link/account/alias", link_verbs_read_back_off_link),
    ("link/data/budget", link_verbs_read_back_off_link),
    ("/read/approvals", parked_until_answered),
    ("approvals/{id}/approve", parked_until_answered),
    ("approvals/{id}/edit", parked_until_answered),
    ("approvals/{id}/decline", parked_until_answered),
];

fn password() -> String {
    // a test password is a secret: it stays random
    #[allow(clippy::disallowed_methods)]
    let (a, b) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    format!("{a}-{b}")
}

fn password_body(password: &str) -> String {
    json!({ "password": password }).to_string()
}

impl Kernel {
    fn link(&self) -> Value {
        let (code, link) = self.json("GET", "/read/link", "");
        assert_eq!(code, 200, "{link}");
        link
    }

    /// `link/<path>` posted.
    fn verb(&self, path: &str, body: &str) -> (u16, Value) {
        self.json("POST", &format!("/verb/link/{path}"), body)
    }

    /// The vault's state word and `ttl_hours` as `/read/link` says them.
    fn vault(&self) -> (String, Value) {
        let vault = self.link()["vault"].clone();
        (
            vault["state"].as_str().unwrap().to_string(),
            vault["ttl_hours"].clone(),
        )
    }

    fn sim_row(&self) -> Value {
        let link = self.link();
        let rows = link["accounts"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{link}");
        rows[0].clone()
    }
}

fn refused(said: &Value, word: &str) {
    assert_eq!(said["error"], word, "{said}");
}

/// A fresh vault is unsealed; mint seals and opens it, `ttl` sets the lock
/// clock, and lock and unlock (wrong, then right) move it between `locked` and
/// `unlocked`. Prove and rekey judge the backup password, and a rekey changes
/// which password unlocks; the device verbs refuse where this machine has no
/// slot or helper, and the vault says so. Forget returns it to unsealed.
#[test]
fn vault_ceremony() {
    let kernel = boot();
    let (old, new) = (password(), password());

    assert_eq!(kernel.vault(), ("unsealed".into(), json!(12)));
    let (code, said) = kernel.verb("vault/lock", "");
    assert_eq!(code, 409, "{said}");
    refused(&said, "not_sealed");

    let (code, minted) = kernel.verb("vault/mint", &password_body(&old));
    assert_eq!(code, 200, "mint refused");
    assert!(
        minted["password"] == json!(old),
        "mint answered another password"
    );
    assert_eq!(kernel.vault().0, "unlocked");
    assert!(kernel.link()["vault"]["locks_at"].is_u64());
    let (code, said) = kernel.verb("vault/mint", "{}");
    assert_eq!(code, 409, "{said}");
    refused(&said, "already_sealed");

    let (code, said) = kernel.verb("vault/ttl", r#"{"hours":null}"#);
    assert_eq!((code, &said), (200, &json!({ "ttl_hours": null })));
    assert_eq!(kernel.vault(), ("unlocked".into(), Value::Null));
    let (code, said) = kernel.verb("vault/ttl", r#"{"hours":5}"#);
    assert_eq!(code, 400, "{said}");
    assert_eq!(kernel.vault().1, Value::Null);

    let (code, said) = kernel.verb("vault/lock", "");
    assert_eq!((code, &said), (200, &json!({ "state": "locked" })));
    assert_eq!(kernel.vault().0, "locked");

    let (code, said) = kernel.verb("vault/unlock", &password_body(&password()));
    assert_eq!(code, 409, "{said}");
    refused(&said, "wrong_password");
    assert_eq!(kernel.vault().0, "locked");
    let (code, said) = kernel.verb("vault/unlock", &password_body(&old));
    assert_eq!((code, &said), (200, &json!({ "state": "unlocked" })));
    // The TTL is off, so no clock runs.
    assert_eq!(kernel.vault().0, "unlocked");
    assert!(kernel.link()["vault"]["locks_at"].is_null());

    let (code, said) = kernel.verb("vault/ttl", r#"{"hours":12}"#);
    assert_eq!((code, &said), (200, &json!({ "ttl_hours": 12 })));
    assert_eq!(kernel.vault().1, json!(12));

    let (code, said) = kernel.verb("vault/prove", &password_body(&old));
    assert_eq!((code, &said), (200, &json!({ "state": "unlocked" })));
    let (code, said) = kernel.verb("vault/prove", &password_body(&new));
    assert_eq!(code, 409, "{said}");
    refused(&said, "wrong_password");

    let rekey = |current: &str, password: &str| {
        let body = json!({ "current": current, "password": password }).to_string();
        kernel.verb("vault/rekey", &body)
    };
    let (code, said) = rekey(&new, &new);
    assert_eq!(code, 409, "{said}");
    refused(&said, "wrong_password");
    let (code, said) = rekey(&old, &new);
    assert_eq!((code, &said), (200, &json!({ "state": "unlocked" })));

    let (code, _) = kernel.verb("vault/lock", "");
    assert_eq!(code, 200);
    let (code, said) = kernel.verb("vault/unlock", &password_body(&old));
    assert_eq!(code, 409, "{said}");
    let (code, said) = kernel.verb("vault/unlock", &password_body(&new));
    assert_eq!((code, &said), (200, &json!({ "state": "unlocked" })));

    // No device slot was ever written, and no helper stands beside the example.
    let (code, said) = kernel.verb("vault/unlock_device", "");
    assert_eq!(code, 409, "{said}");
    refused(&said, "no_device");
    let (code, said) = kernel.verb("vault/enroll_device", &password_body(&new));
    assert_eq!(code, 409, "{said}");
    refused(&said, "device_unavailable");
    let link = kernel.link();
    assert_eq!(link["vault"]["device"]["enrolled"], false, "{link}");
    assert_eq!(link["vault"]["state"], "unlocked", "{link}");

    let (code, said) = kernel.verb("vault/forget", "");
    assert_eq!((code, &said), (200, &json!({ "state": "unsealed" })));
    assert_eq!(kernel.vault().0, "unsealed");
}

/// A fresh kernel's `/read/link`: the sim row bound and approved, a vault
/// nothing sealed, no venue, and every data entry with a record null. Then the
/// row's alias, the approval a paper row keeps (asked on the wire token, it
/// waits for Taji's window), its approvals, the `prefer` choices and the data
/// budget, each read back; refusals for a handle or word the device does not
/// have.
#[test]
fn link_verbs_read_back_off_link() {
    let kernel = boot();
    let link = kernel.link();

    let row = kernel.sim_row();
    assert_eq!(row["id"], "taji_sim", "{link}");
    assert_eq!(row["state"], "bound", "{link}");
    assert_eq!(row["bound"], true, "{link}");
    assert_eq!(row["live"], false, "{link}");
    assert_eq!(row["approved"], true, "{link}");
    assert_eq!(link["venues"], json!({}), "{link}");
    assert_eq!(link["vault"]["state"], "unsealed", "{link}");
    let data = link["data"].as_object().unwrap();
    assert!(!data.is_empty(), "{link}");
    // A provider switched off reads `enabled: false`; the others hold no
    // record, which reads `null`.
    for (provider, entry) in data {
        assert!(
            entry.is_null() || entry["enabled"] == false,
            "{provider}: {entry}"
        );
    }
    assert!(link["last"]["verb"].is_null(), "{link}");

    assert_eq!(kernel.sim_row()["alias"], "sim");

    let rename = |id: &str, alias: &str| {
        let body = json!({ "id": id, "alias": alias }).to_string();
        kernel.verb("account/alias", &body)
    };
    let (code, said) = rename("taji_sim", "  scratch book ");
    assert_eq!((code, &said), (200, &json!({ "node": "link" })));
    assert_eq!(kernel.sim_row()["alias"], "scratch book");
    assert_eq!(rename("taji_sim", "   ").0, 400);
    assert_eq!(rename("nowhere_paper_0000", "x").0, 404);
    assert_eq!(kernel.sim_row()["alias"], "scratch book");

    // A sim row is approved by what it is; the wire token's ask waits for
    // Taji's window, so nothing changes.
    let (code, said) = kernel.verb("accounts/taji_sim/approve", r#"{"approved":false}"#);
    assert_eq!(code, 202, "{said}");
    assert!(said["approval"].is_string(), "{said}");
    assert_eq!(kernel.sim_row()["approved"], true);

    // A sim row's approvals are off until the user turns them on.
    assert_eq!(kernel.sim_row()["approvals"], false);
    let (code, row) = kernel.verb("accounts/taji_sim/approvals", r#"{"on":true}"#);
    assert_eq!(code, 200, "{row}");
    assert_eq!(row["approvals"], true, "{row}");
    assert_eq!(kernel.sim_row()["approvals"], true);
    assert_eq!(kernel.verb("accounts/taji_sim/approvals", "{}").0, 400);
    let (code, said) = kernel.verb("accounts/nowhere_paper_0000/approvals", r#"{"on":true}"#);
    assert_eq!(code, 404, "{said}");
    refused(&said, "account");

    assert_eq!(kernel.link()["prefer"]["routing"], "auto");
    let (code, said) = kernel.verb("prefer", r#"{"kind":"routing","value":"explicit"}"#);
    assert_eq!(code, 200, "{said}");
    assert_eq!(kernel.link()["prefer"]["routing"], "explicit");
    let pin = r#"{"kind":"orders","class":"equity","value":"taji_sim"}"#;
    let (code, said) = kernel.verb("prefer", pin);
    assert_eq!(code, 200, "{said}");
    assert_eq!(kernel.link()["prefer"]["orders"]["equity"], "taji_sim");
    let unlinked = r#"{"kind":"orders","class":"equity","value":"nowhere_paper_0000"}"#;
    let (code, said) = kernel.verb("prefer", unlinked);
    assert_eq!(code, 409, "{said}");
    refused(&said, "unlinked");
    assert_eq!(kernel.link()["prefer"]["orders"]["equity"], "taji_sim");

    let link = kernel.link();
    assert_eq!(link["data_budget"], Value::Null, "{link}");
    let (code, set) = kernel.json(
        "POST",
        "/verb/link/data/budget",
        r#"{"data_budget":"12.5"}"#,
    );
    assert_eq!(code, 200, "{set}");
    let link = kernel.link();
    assert_eq!(link["data_budget"], "12.5", "{link}");
}

/// The agent's token is refused the vault's sealing acts, and its asks for the
/// vault's lifetime and an account's rename park: each waits in
/// `/read/approvals` until the user declines it, and the wire token can neither
/// approve it nor take it into the ticket (only Taji's own window does), so
/// nothing runs.
#[test]
fn parked_until_answered() {
    let mut kernel = boot();
    let agent = std::fs::read_to_string(kernel.root.path().join("state/agent-token"))
        .unwrap()
        .trim()
        .to_string();
    let full = kernel.token.clone();
    let ask = |kernel: &mut Kernel, path: &str, body: &str| {
        kernel.token = agent.clone();
        let answer = kernel.verb(path, body);
        kernel.token = full.clone();
        answer
    };
    let park = |kernel: &mut Kernel, path: &str, body: &str| {
        let (code, said) = ask(kernel, path, body);
        assert_eq!(code, 202, "{path}: {said}");
        said["approval"].as_str().unwrap().to_string()
    };
    let lifetime = r#"{"hours":null}"#;
    let rename = json!({ "id": "taji_sim", "alias": "agent's book" }).to_string();

    let (code, said) = ask(&mut kernel, "vault/mint", "{}");
    assert_eq!(code, 403, "{said}");
    refused(&said, "scope");
    let id = park(&mut kernel, "vault/ttl", lifetime);
    let renamed = park(&mut kernel, "account/alias", &rename);
    assert_eq!(kernel.vault(), ("unsealed".into(), json!(12)));
    assert_eq!(kernel.sim_row()["alias"], "sim");

    let (code, held) = kernel.json("GET", "/read/approvals", "");
    assert_eq!(code, 200, "{held}");
    for id in [&id, &renamed] {
        assert!(held.to_string().contains(id), "{id}: {held}");
    }
    let (code, said) = kernel.json("POST", &format!("/verb/approvals/{id}/decline"), "{}");
    assert_eq!(code, 200, "{said}");
    assert_eq!(kernel.vault(), ("unsealed".into(), json!(12)));

    let id = park(&mut kernel, "vault/ttl", lifetime);
    for verb in ["approve", "edit"] {
        let (code, said) = kernel.json("POST", &format!("/verb/approvals/{id}/{verb}"), "{}");
        assert_eq!(code, 403, "{verb}: {said}");
        refused(&said, "hand");
    }
    assert_eq!(kernel.vault(), ("unsealed".into(), json!(12)));

    // On the user's token the same two asks run.
    for (path, body) in [("vault/ttl", lifetime), ("account/alias", rename.as_str())] {
        let (code, said) = kernel.verb(path, body);
        assert_eq!(code, 200, "{path}: {said}");
    }
    assert_eq!(kernel.vault(), ("unsealed".into(), Value::Null));
    assert_eq!(kernel.sim_row()["alias"], "agent's book");
}
