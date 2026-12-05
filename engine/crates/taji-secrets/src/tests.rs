//! Security + behavior tests. Offline by construction: no
//! network, no OS keystore, no prompts — the password is the only way in.

use tempfile::TempDir;

use crate::format;
use crate::{ProviderId, SecretBytes, VaultError, VaultHandle};

// Header offsets (see the `format` layout).
const SALT_OFF: usize = format::MAGIC.len() + 2 + 1;
const KEY_ID_OFF: usize = SALT_OFF + format::SALT_LEN;
const DEK_NONCE_OFF: usize = KEY_ID_OFF + format::KEY_ID_LEN;
const WRAPPED_DEK_OFF: usize = DEK_NONCE_OFF + format::NONCE_LEN;
const CRED_OFF: usize = format::FIXED_HEADER_LEN + 2;

fn setup() -> TempDir {
    tempfile::tempdir().expect("tempdir")
}

fn pid(s: &str) -> ProviderId {
    ProviderId::new(s).expect("valid provider id")
}

fn vault_path(dir: &TempDir) -> std::path::PathBuf {
    dir.path().join("secrets").join("vault.taji")
}

/// A password as `unlock`'s input. (It is secret material, so it rides the same
/// zeroizing wrapper as a stored secret.)
fn pass(s: &str) -> SecretBytes {
    SecretBytes::from_slice(s.as_bytes())
}

/// The password for tests that only need *a* sealed vault.
fn key() -> SecretBytes {
    pass("vault-test-password")
}

/// The parsed on-disk header (dek_nonce assertions).
fn on_disk_header(path: &std::path::Path) -> format::Header {
    let bytes = std::fs::read(path).unwrap();
    format::Header::parse(&bytes).unwrap().0
}

/// The nonce of the sole record on disk (asserts exactly one record).
fn only_record_nonce(path: &std::path::Path) -> [u8; format::NONCE_LEN] {
    let bytes = std::fs::read(path).unwrap();
    let (_h, rest) = format::Header::parse(&bytes).unwrap();
    let records = format::read_records(rest).unwrap();
    assert_eq!(records.len(), 1, "expected exactly one record");
    records[0].nonce
}

/// The provider ids on disk, in record order.
fn on_disk_providers(path: &std::path::Path) -> Vec<ProviderId> {
    let bytes = std::fs::read(path).unwrap();
    let (_h, rest) = format::Header::parse(&bytes).unwrap();
    let records = format::read_records(rest).unwrap();
    records.into_iter().map(|r| r.provider).collect()
}

// ── Round-trip & persistence ─────────────────────────────────────────────────

#[test]
fn round_trip_store_read_delete() {
    let dir = setup();
    let vault = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&key())
        .unwrap();

    let secret = SecretBytes::from_slice(b"rh-refresh-token-abc123");
    vault.store(&pid("second"), &secret).unwrap();

    let got = vault
        .read(&pid("second"))
        .unwrap()
        .expect("stored secret present");
    assert_eq!(got, secret);

    vault.delete(&pid("second")).unwrap();
    assert!(vault.read(&pid("second")).unwrap().is_none());
}

#[test]
fn read_absent_provider_is_none() {
    let dir = setup();
    let vault = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&key())
        .unwrap();
    assert!(vault.read(&pid("first")).unwrap().is_none());
}

#[test]
fn persists_across_reopen() {
    let dir = setup();
    {
        let v = VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&key())
            .unwrap();
        v.store(
            &pid("first"),
            &SecretBytes::from_slice(b"key-id/secret-key"),
        )
        .unwrap();
        v.lock();
    }
    let handle = VaultHandle::open(dir.path()).unwrap();
    assert!(handle.exists(), "vault file should exist after first store");
    let v = handle.unlock(&key()).unwrap();
    let got = v.read(&pid("first")).unwrap().unwrap();
    assert_eq!(got.expose(), b"key-id/secret-key");
}

#[test]
fn store_replaces_existing() {
    let dir = setup();
    let v = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&key())
        .unwrap();
    v.store(&pid("second"), &SecretBytes::from_slice(b"v1"))
        .unwrap();
    v.store(&pid("second"), &SecretBytes::from_slice(b"v2"))
        .unwrap();
    assert_eq!(v.read(&pid("second")).unwrap().unwrap().expose(), b"v2");
    assert_eq!(
        on_disk_providers(&vault_path(&dir)).len(),
        1,
        "replace must not add a second record"
    );
}

#[test]
fn store_replace_rotates_nonce() {
    // A replace re-seals under a FRESH nonce — never reuses the prior record's
    // nonce (nonce reuse under the same DEK is a catastrophic AEAD failure).
    // Same-length payloads, so this guards a future "skip unchanged-length
    // replace" optimization from silently reusing the nonce.
    let dir = setup();
    let v = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&key())
        .unwrap();
    v.store(&pid("second"), &SecretBytes::from_slice(b"same-length-a"))
        .unwrap();
    let nonce_1 = only_record_nonce(&vault_path(&dir));
    v.store(&pid("second"), &SecretBytes::from_slice(b"same-length-b"))
        .unwrap();
    let nonce_2 = only_record_nonce(&vault_path(&dir));
    assert_ne!(nonce_1, nonce_2, "replace must rotate the record nonce");
}

#[test]
fn absent_vault_is_created_on_first_unlock() {
    let dir = setup();
    let handle = VaultHandle::open(dir.path()).unwrap();
    assert!(!handle.exists(), "no vault file before first unlock");
    let _v = handle.unlock(&key()).unwrap();
    assert!(
        vault_path(&dir).exists(),
        "unlock creates + persists an empty vault"
    );
}

// ── Nonce uniqueness ─────────────────────────────────────────────────────────

#[test]
fn record_nonces_are_unique() {
    let dir = setup();
    let v = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&key())
        .unwrap();
    for (p, s) in [("second", "rh"), ("first", "al"), ("third", "sc")] {
        v.store(&pid(p), &SecretBytes::from_slice(s.as_bytes()))
            .unwrap();
    }
    v.lock();

    let bytes = std::fs::read(vault_path(&dir)).unwrap();
    let (_hdr, rest) = format::Header::parse(&bytes).unwrap();
    let records = format::read_records(rest).unwrap();
    let mut nonces: Vec<_> = records.iter().map(|r| r.nonce).collect();
    nonces.sort_unstable();
    nonces.dedup();
    assert_eq!(nonces.len(), 3, "each record must have a distinct nonce");
}

#[test]
fn distinct_vaults_have_distinct_dek_material() {
    let d1 = setup();
    let d2 = tempfile::tempdir().unwrap();
    VaultHandle::open(d1.path())
        .unwrap()
        .unlock(&key())
        .unwrap()
        .lock();
    VaultHandle::open(d2.path())
        .unwrap()
        .unlock(&key())
        .unwrap()
        .lock();

    let b1 = std::fs::read(vault_path(&d1)).unwrap();
    let b2 = std::fs::read(d2.path().join("secrets").join("vault.taji")).unwrap();
    let (h1, _) = format::Header::parse(&b1).unwrap();
    let (h2, _) = format::Header::parse(&b2).unwrap();

    // Same password, but a fresh salt + DEK + nonce + key_id per vault → the
    // wrapped DEK differs.
    assert_ne!(h1.dek_nonce, h2.dek_nonce);
    assert_ne!(h1.key_id, h2.key_id);
    assert_ne!(h1.wrapped_dek, h2.wrapped_dek);
}

/// A MAC is the open vault's alone: the same for the same label and message
/// across unlocks, another for another label, message or vault, verified only
/// as made, and neither made nor verified once locked.
#[test]
fn a_mac_is_the_open_vaults_alone() {
    let dir = setup();
    let v = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&key())
        .unwrap();
    let tag = v.mac("label", b"message").unwrap();
    assert_eq!(tag.len(), 64);
    assert!(v.verifies("label", b"message", &tag));
    assert!(!v.verifies("label", b"massage", &tag));
    assert!(!v.verifies("other", b"message", &tag));
    assert!(!v.verifies("label", b"message", ""));
    assert_ne!(v.mac("other", b"message").unwrap(), tag);

    let again = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&key())
        .unwrap();
    assert_eq!(again.mac("label", b"message").unwrap(), tag);
    let other = tempfile::tempdir().unwrap();
    let elsewhere = VaultHandle::open(other.path())
        .unwrap()
        .unlock(&key())
        .unwrap();
    assert!(!elsewhere.verifies("label", b"message", &tag));

    v.lock();
    assert!(matches!(
        v.mac("label", b"message"),
        Err(VaultError::Locked)
    ));
    assert!(!v.verifies("label", b"message", &tag));
}

// ── Header authentication (AAD binding) ──────────────────────────────────────

#[test]
fn header_tamper_fails_to_unlock() {
    let dir = setup();
    {
        let v = VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&key())
            .unwrap();
        v.store(&pid("second"), &SecretBytes::from_slice(b"secret"))
            .unwrap();
        v.lock();
    }
    let path = vault_path(&dir);
    let good = std::fs::read(&path).unwrap();

    // salt, key_id, last dek_nonce byte (all AAD), and the wrapped_dek
    // ciphertext itself — each must break the tag.
    for off in [SALT_OFF, KEY_ID_OFF, WRAPPED_DEK_OFF - 1, WRAPPED_DEK_OFF] {
        let mut bytes = good.clone();
        bytes[off] ^= 0xFF;
        std::fs::write(&path, &bytes).unwrap();

        let err = VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&key())
            .unwrap_err();
        assert!(
            matches!(err, VaultError::Decryption),
            "tamper at offset {off} must fail decryption, got {err:?}"
        );
    }
}

#[test]
fn an_older_vault_or_unknown_alg_is_refused() {
    let dir = setup();
    VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&key())
        .unwrap()
        .lock();
    let path = vault_path(&dir);
    let good = std::fs::read(&path).unwrap();
    let version_off = format::MAGIC.len();

    for old in [1u16, 2, 3] {
        let mut bytes = good.clone();
        bytes[version_off..version_off + 2].copy_from_slice(&old.to_le_bytes());
        std::fs::write(&path, &bytes).unwrap();
        assert!(matches!(
            VaultHandle::open(dir.path()),
            Err(VaultError::UnsupportedVersion)
        ));
    }

    let mut bytes = good;
    bytes[version_off + 2] = 99;
    std::fs::write(&path, &bytes).unwrap();
    assert!(matches!(
        VaultHandle::open(dir.path()),
        Err(VaultError::UnrecognizedHeader)
    ));
}

#[test]
fn record_tamper_fails_to_read() {
    let dir = setup();
    {
        let v = VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&key())
            .unwrap();
        v.store(&pid("second"), &SecretBytes::from_slice(b"secret"))
            .unwrap();
        v.lock();
    }
    let path = vault_path(&dir);
    let mut bytes = std::fs::read(&path).unwrap();
    let last = bytes.len() - 1; // last byte of the record's ciphertext/tag
    bytes[last] ^= 0xFF;
    std::fs::write(&path, &bytes).unwrap();

    // Header is intact → unlock succeeds; the tampered record fails its own tag.
    let v = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&key())
        .unwrap();
    assert!(matches!(
        v.read(&pid("second")).unwrap_err(),
        VaultError::Decryption
    ));
}

// ── Malformed input ──────────────────────────────────────────────────────────

#[test]
fn short_file_is_malformed() {
    let dir = setup();
    let secrets = dir.path().join("secrets");
    std::fs::create_dir_all(&secrets).unwrap();
    std::fs::write(secrets.join("vault.taji"), b"not a vault").unwrap();
    assert!(matches!(
        VaultHandle::open(dir.path()),
        Err(VaultError::MalformedVault)
    ));
}

#[test]
fn wrong_magic_is_malformed() {
    let dir = setup();
    let secrets = dir.path().join("secrets");
    std::fs::create_dir_all(&secrets).unwrap();
    // Correct length, zeroed magic → fails the magic check.
    let bytes = vec![0u8; format::FIXED_HEADER_LEN + 4];
    std::fs::write(secrets.join("vault.taji"), &bytes).unwrap();
    assert!(matches!(
        VaultHandle::open(dir.path()),
        Err(VaultError::MalformedVault)
    ));
}

// ── Bounds & validation ──────────────────────────────────────────────────────

#[test]
fn oversized_secret_rejected() {
    let dir = setup();
    let v = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&key())
        .unwrap();
    let big = SecretBytes::new(vec![0u8; crate::vault::MAX_SECRET_BYTES + 1]);
    assert!(matches!(
        v.store(&pid("second"), &big),
        Err(VaultError::SecretTooLarge)
    ));
}

#[test]
fn provider_id_validation() {
    for ok in ["second", "first-live", "data_vendor2", "a"] {
        assert!(ProviderId::new(ok).is_ok(), "{ok} should be valid");
    }
    for bad in [
        "",
        "Second",
        "has space",
        "-leading",
        "bad/slash",
        "tab\tchar",
    ] {
        assert!(
            matches!(ProviderId::new(bad), Err(VaultError::InvalidProviderId)),
            "{bad:?} should be rejected"
        );
    }
    let too_long = "a".repeat(crate::secret::MAX_PROVIDER_ID_LEN + 1);
    assert!(matches!(
        ProviderId::new(&too_long),
        Err(VaultError::InvalidProviderId)
    ));
}

// ── Zeroization (compile-level) ──────────────────────────────────────────────

#[test]
fn secret_type_is_zeroize_on_drop() {
    // Stronger than a runtime check: the secret wrapper's `ZeroizeOnDrop`
    // contract is asserted at compile time. The DEK is held in
    // `zeroize::Zeroizing<[u8; 32]>`, whose drop-zeroization is library-
    // guaranteed.
    static_assertions::assert_impl_all!(SecretBytes: zeroize::ZeroizeOnDrop);
    // The DEK, K_wrap and the Argon2id output are all `Zeroizing<[u8; 32]>`
    // (zeroize ALL key material and intermediates).
    static_assertions::assert_impl_all!(zeroize::Zeroizing<[u8; 32]>: zeroize::ZeroizeOnDrop);
}

#[test]
fn secret_debug_is_redacted() {
    let s = SecretBytes::from_slice(b"super-secret-token");
    let rendered = format!("{s:?}");
    assert!(
        !rendered.contains("super-secret-token"),
        "Debug must not leak bytes"
    );
    assert!(rendered.contains("redacted"));
}

// ── Format unit tests ────────────────────────────────────────────────────────

#[test]
fn header_serialize_roundtrip() {
    let mut h = format::Header {
        salt: [7u8; format::SALT_LEN],
        key_id: [3u8; format::KEY_ID_LEN],
        dek_nonce: [9u8; format::NONCE_LEN],
        wrapped_dek: [1u8; format::WRAPPED_DEK_LEN],
        device: None,
    };
    let bytes = h.to_bytes();
    assert_eq!(bytes.len(), format::FIXED_HEADER_LEN);
    let (h2, rest) = format::Header::parse(&bytes).unwrap();
    assert!(rest.is_empty());
    assert_eq!(h2.salt, h.salt);
    assert_eq!(h2.key_id, h.key_id);
    assert_eq!(h2.dek_nonce, h.dek_nonce);
    assert_eq!(h2.wrapped_dek, h.wrapped_dek);
    assert!(h2.device.is_none());

    h.device = Some(format::DeviceSlot {
        credential_id: vec![5u8; 300],
        salt: [4u8; format::DEVICE_SECRET_LEN],
        nonce: [6u8; format::NONCE_LEN],
        wrapped: [8u8; format::WRAPPED_DEK_LEN],
    });
    let bytes = h.to_bytes();
    let (h2, rest) = format::Header::parse(&bytes).unwrap();
    assert!(rest.is_empty());
    assert!(h2.device == h.device);
    let slot = h.device.clone().unwrap();
    assert_ne!(h.password_aad(), h.device_aad(&slot));

    // An empty credential id is malformed.
    let mut bad = bytes.clone();
    bad[format::FIXED_HEADER_LEN..CRED_OFF].copy_from_slice(&0u16.to_le_bytes());
    assert!(matches!(
        format::Header::parse(&bad),
        Err(VaultError::MalformedVault)
    ));

    // A slot_len that disagrees with cred_len is malformed.
    let mut bad = bytes.clone();
    bad[format::FIXED_HEADER_LEN - 2] ^= 1;
    assert!(matches!(
        format::Header::parse(&bad),
        Err(VaultError::MalformedVault)
    ));
}

#[test]
fn record_aad_is_deterministic_and_provider_bound() {
    let a = format::record_aad(&pid("second"));
    let b = format::record_aad(&pid("second"));
    let c = format::record_aad(&pid("first"));
    assert_eq!(a, b, "same provider → identical AAD");
    assert_ne!(a, c, "different provider → different AAD");
}

// ── Concurrency (creation-race regression) ───────────────────────────────────

#[test]
fn concurrent_first_unlock_is_consistent() {
    // N sessions racing the very
    // first `unlock` of a fresh vault must ALL succeed and converge on ONE vault
    // (one salt, one DEK, decryptable forever). Without the creation lock the
    // losers mint a second vault over the first, stranding its records.
    for round in 0..6u32 {
        let dir = tempfile::tempdir().expect("tempdir");

        let n = 12;
        let barrier = std::sync::Barrier::new(n);
        let results: Vec<Result<(), VaultError>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..n)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait(); // release all sessions at once
                        VaultHandle::open(dir.path())?.unlock(&key()).map(drop)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("thread panicked"))
                .collect()
        });

        for r in &results {
            assert!(
                r.is_ok(),
                "round {round}: concurrent first-unlock must succeed, got {:?}",
                r.as_ref().err()
            );
        }

        // The vault the race produced is durably usable: reopen, store, read.
        let vault = VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&key())
            .unwrap();
        vault
            .store(&pid("first"), &SecretBytes::from_slice(b"k"))
            .unwrap();
        assert_eq!(vault.read(&pid("first")).unwrap().unwrap().expose(), b"k");
    }
}

#[test]
fn create_absent_double_checks_and_loads_a_concurrent_create() {
    // If the vault appears (created by another handle/process) between our
    // `open()` Absent-snapshot and `create_absent`, the under-lock re-read must
    // LOAD it — never mint a second, divergent vault (different salt/DEK) that
    // would strand the first creator's records. This is the double-check that
    // makes the creation lock correct rather than merely serialized.
    let dir = tempfile::tempdir().expect("tempdir");

    // Open while the vault is absent, so this handle's snapshot is `Absent`.
    let handle = VaultHandle::open(dir.path()).unwrap();
    assert!(!handle.exists(), "vault must start absent for this test");

    // Someone else creates and populates the vault in the meantime.
    {
        let other = VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&key())
            .unwrap();
        other
            .store(&pid("first"), &SecretBytes::from_slice(b"k"))
            .unwrap();
        other.lock();
    }

    // Our stale-`Absent` handle now unlocks: `create_absent` must observe the
    // vault-now-exists under the lock and load it, so we see the other's record
    // (proving no divergent re-creation clobbered it). Same password either way:
    // what the lock protects is the salt + DEK the records were sealed under.
    let v = handle.unlock(&key()).unwrap();
    assert_eq!(v.read(&pid("first")).unwrap().unwrap().expose(), b"k");
}

/// The password every process in the cross-process race holds. The race is
/// about the salt + DEK one creator mints, not about who knows the password.
const RACE_PASS: &str = "cross-process-race-password";

#[test]
fn cross_process_creation_race_converges() {
    // The end-to-end regression for the cross-process first-creation race: N
    // fresh Taji PROCESSES race the first `unlock` of one absent vault. Without
    // the cross-process creation lock, several of them each observe the vault
    // absent and each mint their own salt + DEK; the last writer's header lands
    // on disk while the others hold a DEK it does not wrap, so records sealed
    // through those handles are undecryptable. With the lock, exactly one
    // process creates and the rest load it, and a fresh verifier process can
    // still unlock the result and round-trip a secret.
    //
    // What it does NOT cover: concurrent cross-process *record* writes. The
    // per-path write lock is in-process, so two processes storing at once can
    // still lose a record — that is the vault's documented single-writer model,
    // not this race.
    //
    // Real processes are REQUIRED here: in-process, the `VAULT_CREATE_LOCK` mutex
    // already serializes threads, masking the file lock's effect — only separate
    // address spaces (separate mutex statics) exercise the cross-process layer.
    if std::env::var("TAJI_RACE_ROLE").is_ok() {
        return; // never run the orchestrator inside a spawned child
    }
    let exe = std::env::current_exe().expect("current exe");

    // Several rounds of many racers raise the odds of catching a regression
    // (the un-guarded race is probabilistic). Each round is a fresh state_dir.
    // GREEN is deterministic once the guard serializes creation.
    for round in 0..5u32 {
        let shared = tempfile::tempdir().expect("tempdir");
        let state_dir = shared.path().join("state");
        let ready_dir = shared.path().join("ready");
        let go_file = shared.path().join("go");
        std::fs::create_dir_all(&ready_dir).unwrap();

        let n = 10usize;
        let mut racers: Vec<std::process::Child> = (0..n)
            .map(|i| {
                spawn_race_child(
                    &exe,
                    "racer",
                    &state_dir,
                    &go_file,
                    &ready_dir.join(format!("r{i}")),
                )
            })
            .collect();

        // Wait until every racer is parked at the gate, then open it so they all
        // hit `create_absent` near-simultaneously.
        let racer_markers = (0..n)
            .map(|i| ready_dir.join(format!("r{i}")))
            .collect::<Vec<_>>();
        wait_for_ready(&mut racers, &racer_markers, round);
        std::fs::write(&go_file, b"1").unwrap();

        for (i, mut child) in racers.into_iter().enumerate() {
            let status = child.wait().expect("wait racer");
            assert!(
                status.success(),
                "round {round}: racer {i} failed to unlock (divergent creation?)",
            );
        }

        // A fresh process proves the vault the race produced is durably usable:
        // its password still unwraps the on-disk DEK.
        let verify_ready = ready_dir.join("verifier");
        let verify_go = shared.path().join("go-verify");
        let mut verifier =
            spawn_race_child(&exe, "verifier", &state_dir, &verify_go, &verify_ready);
        wait_for_ready(
            std::slice::from_mut(&mut verifier),
            std::slice::from_ref(&verify_ready),
            round,
        );
        std::fs::write(&verify_go, b"1").unwrap();
        let status = verifier.wait().expect("wait verifier");
        assert!(
            status.success(),
            "round {round}: post-race vault is not durably unlockable (salt/DEK divergence)",
        );
    }
}

/// Spawn this test binary re-exec'd into the `race_child` entry point, wired for
/// one role. stdout/stderr are silenced so the child's libtest banner does not
/// pollute the parent run.
fn spawn_race_child(
    exe: &std::path::Path,
    role: &str,
    state_dir: &std::path::Path,
    go_file: &std::path::Path,
    ready_marker: &std::path::Path,
) -> std::process::Child {
    std::process::Command::new(exe)
        .args([
            "--exact",
            "tests::race_child",
            "--ignored",
            "--test-threads=1",
        ])
        .env("TAJI_RACE_ROLE", role)
        .env("TAJI_RACE_STATE_DIR", state_dir)
        .env("TAJI_RACE_GO_FILE", go_file)
        .env("TAJI_RACE_READY", ready_marker)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn race child")
}

/// Block until every `marker` path exists (a child has parked at the gate), with
/// a generous deadline so a stuck child fails loudly instead of hanging forever.
/// On the (rare) timeout path, reap `children` before panicking — `Child::drop`
/// does NOT terminate the process, so without this a stuck child spinning on its
/// gate file would leak as an orphan on a loaded CI runner.
fn wait_for_ready(
    children: &mut [std::process::Child],
    markers: &[std::path::PathBuf],
    round: u32,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        if markers.iter().all(|m| m.exists()) {
            return;
        }
        if std::time::Instant::now() >= deadline {
            for child in children.iter_mut() {
                let _ = child.kill();
            }
            panic!("round {round}: race children never became ready");
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// Child entry point for [`cross_process_creation_race_converges`], reached only
/// by re-exec (env-driven). `#[ignore]` keeps it out of the normal suite; run
/// bare with `--ignored` and no env, it no-ops so it can never hang a run.
#[test]
#[ignore = "spawned via re-exec by cross_process_creation_race_converges"]
fn race_child() {
    let Ok(role) = std::env::var("TAJI_RACE_ROLE") else {
        return; // not a spawned child — do nothing
    };
    let state_dir = std::env::var("TAJI_RACE_STATE_DIR").expect("state dir env");
    let go_file = std::env::var("TAJI_RACE_GO_FILE").expect("go file env");
    let ready_marker = std::env::var("TAJI_RACE_READY").expect("ready marker env");

    // Park at the gate so all racers release together (tightening the window).
    std::fs::write(&ready_marker, b"1").expect("write ready marker");
    while !std::path::Path::new(&go_file).exists() {
        std::thread::sleep(std::time::Duration::from_micros(200));
    }

    let outcome: Result<(), VaultError> = (|| {
        let vault = VaultHandle::open(&state_dir)?.unlock(&pass(RACE_PASS))?;
        if role == "verifier" {
            // The property the race destroys: the produced vault must still be
            // unlockable (the password unwraps the on-disk DEK) and round-trip
            // a secret.
            vault.store(&pid("canary"), &SecretBytes::from_slice(b"v"))?;
            let got = vault.read(&pid("canary"))?.expect("canary present");
            assert_eq!(got.expose(), b"v");
        }
        Ok(())
    })();

    std::process::exit(if outcome.is_ok() { 0 } else { 1 });
}

// ── The password ────────────────────────────────────────────────────────────

#[test]
fn wrong_password_fails() {
    let dir = setup();
    VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&pass("right-password"))
        .unwrap()
        .lock();

    let err = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&pass("WRONG-password"))
        .unwrap_err();
    assert!(
        matches!(err, VaultError::Decryption),
        "a wrong password must fail as opaque Decryption, got {err:?}"
    );
}

#[test]
fn rewrap_rotates_dek_nonce_each_cycle() {
    // The dek_wrap_nonce is fresh across EVERY re-wrap, not only
    // per-record writes. Capture it after create and after each re-seal.
    let dir = setup();
    let v = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&pass("p0"))
        .unwrap();
    let nonce_0 = on_disk_header(&vault_path(&dir)).dek_nonce;

    v.seal_with_passphrase(&pass("p1")).unwrap();
    let nonce_1 = on_disk_header(&vault_path(&dir)).dek_nonce;

    v.seal_with_passphrase(&pass("p2")).unwrap();
    let nonce_2 = on_disk_header(&vault_path(&dir)).dek_nonce;

    assert_ne!(nonce_0, nonce_1, "a re-seal must rotate the dek_nonce");
    assert_ne!(nonce_1, nonce_2, "and again on the next one");
    assert_ne!(nonce_0, nonce_2, "the first and last wraps must differ too");
}

#[test]
fn argon2_prod_params_pinned() {
    // The crate's test build derives at reduced Argon2 cost for speed; guard the
    // PRODUCTION params against drift, and confirm they construct.
    assert_eq!(crate::kdf::PROD_M_COST_KIB, 64 * 1024, "m = 64 MiB");
    assert_eq!(crate::kdf::PROD_T_COST, 3, "t = 3");
    assert_eq!(crate::kdf::PROD_P_COST, 2, "p = 2");
    assert!(
        crate::kdf::prod_params_are_valid(),
        "production Argon2id params must construct"
    );
}

// ── Presence (record-index, promptless) ────────────────────────

#[test]
fn present_reflects_store_and_delete() {
    let dir = setup();
    let v = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&key())
        .unwrap();
    v.store(&pid("second"), &SecretBytes::from_slice(b"tok"))
        .unwrap();
    v.store(&pid("first"), &SecretBytes::from_slice(b"key"))
        .unwrap();
    v.lock();

    // A fresh, NOT-yet-unlocked handle reports presence from the record index.
    let h = VaultHandle::open(dir.path()).unwrap();
    assert!(h.present(&pid("second")));
    assert!(h.present(&pid("first")));
    assert!(!h.present(&pid("third")));

    // Delete is reflected on the next open.
    let v = h.unlock(&key()).unwrap();
    v.delete(&pid("first")).unwrap();
    v.lock();
    let h = VaultHandle::open(dir.path()).unwrap();
    assert!(!h.present(&pid("first")));
    assert!(h.present(&pid("second")));
}

#[test]
fn present_on_absent_vault_is_false() {
    let dir = setup();
    let h = VaultHandle::open(dir.path()).unwrap();
    assert!(!h.exists());
    assert!(!h.present(&pid("second")));
}

#[test]
fn presence_needs_no_password_and_creates_nothing() {
    // `present()` is the header + record index alone. It is what gates
    // every read and delete, because `unlock` on an absent vault CREATES one —
    // so on an absent state dir it must answer false and leave no file behind.
    let dir = setup();
    {
        let v = VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&key())
            .unwrap();
        v.store(&pid("second"), &SecretBytes::from_slice(b"tok"))
            .unwrap();
        v.lock();
    }
    let h = VaultHandle::open(dir.path()).unwrap();
    assert!(h.present(&pid("second")), "no password needed to answer");
    assert!(!h.present(&pid("nope")));

    let empty = tempfile::tempdir().unwrap();
    let h = VaultHandle::open(empty.path()).unwrap();
    assert!(!h.present(&pid("second")));
    assert!(
        !vault_path(&empty).exists(),
        "a presence read must not create a vault"
    );
}

#[test]
fn concurrent_instances_over_one_path_merge_not_clobber() {
    // Two `UnlockedVault` instances over ONE path must MERGE their writes, not
    // last-writer-clobber. Deterministically: instance B captures its snapshot
    // BEFORE A writes, so a naive write-my-own-snapshot would drop A's record.
    let dir = setup();
    let unlock = || pass("pw");

    // Create the vault + a baseline record.
    let v0 = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&unlock())
        .unwrap();
    v0.store(&pid("baseline"), &SecretBytes::from_slice(b"b"))
        .unwrap();
    drop(v0);

    // A and B both unlock the existing vault; B's in-memory snapshot is captured
    // now and will NOT see A's subsequent write.
    let a = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&unlock())
        .unwrap();
    let b = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&unlock())
        .unwrap();

    a.store(&pid("first"), &SecretBytes::from_slice(b"ka"))
        .unwrap();
    b.store(&pid("second"), &SecretBytes::from_slice(b"kr"))
        .unwrap();

    // A fresh reader must see ALL THREE — B merged, didn't clobber first/baseline.
    let v = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&unlock())
        .unwrap();
    let providers = on_disk_providers(&vault_path(&dir));
    assert_eq!(providers.len(), 3, "all three records must survive a merge");
    assert!(providers.contains(&pid("baseline")));
    assert!(providers.contains(&pid("first")));
    assert!(providers.contains(&pid("second")));
    assert_eq!(v.read(&pid("first")).unwrap().unwrap().expose(), b"ka");
    assert_eq!(v.read(&pid("second")).unwrap().unwrap().expose(), b"kr");
    assert_eq!(v.read(&pid("baseline")).unwrap().unwrap().expose(), b"b");
}

#[test]
fn concurrent_delete_reads_current_disk_not_stale_snapshot() {
    // The delete path: a stale-snapshot delete must re-read disk and
    // preserve a record another instance wrote after this one unlocked.
    let dir = setup();
    let unlock = || pass("pw");

    let v0 = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&unlock())
        .unwrap();
    v0.store(&pid("baseline"), &SecretBytes::from_slice(b"b"))
        .unwrap();
    drop(v0);

    let a = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&unlock())
        .unwrap();
    let b = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&unlock())
        .unwrap();

    // A adds "first" AFTER B captured its snapshot; B then deletes "baseline".
    a.store(&pid("first"), &SecretBytes::from_slice(b"ka"))
        .unwrap();
    b.delete(&pid("baseline")).unwrap();

    let v = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&unlock())
        .unwrap();
    let providers = on_disk_providers(&vault_path(&dir));
    assert_eq!(
        providers.len(),
        1,
        "only first should remain after the delete"
    );
    assert!(
        providers.contains(&pid("first")),
        "delete must preserve the concurrently-added first record"
    );
    assert!(
        !providers.contains(&pid("baseline")),
        "baseline must be gone"
    );
    assert_eq!(v.read(&pid("first")).unwrap().unwrap().expose(), b"ka");
}

/// A store from another instance, begun while `update`'s closure runs, lands
/// after the update: the record ends as the store's, not the update's.
#[test]
fn an_update_holds_the_vault_against_a_store_until_it_lands() {
    let dir = setup();
    let a = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&key())
        .unwrap();
    a.store(&pid("fourth"), &pass("A")).unwrap();
    let b = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&key())
        .unwrap();
    let (go, begun) = std::sync::mpsc::channel::<()>();
    let (stored, landed) = std::sync::mpsc::channel::<()>();
    let storer = std::thread::spawn(move || {
        begun.recv().unwrap();
        b.store(&pid("fourth"), &pass("B")).unwrap();
        stored.send(()).unwrap();
    });
    a.update(&pid("fourth"), |held| {
        assert_eq!(held.expose(), b"A");
        go.send(()).unwrap();
        // Unheld, the store lands well inside this wait.
        let _ = landed.recv_timeout(std::time::Duration::from_millis(500));
        Some(pass("A-prime"))
    })
    .unwrap();
    storer.join().unwrap();
    assert_eq!(a.read(&pid("fourth")).unwrap().unwrap().expose(), b"B");
}

// ── Re-sealing under a Taji-minted password ─────────────────────────────────

#[test]
fn seal_with_passphrase_keeps_a_record_another_instance_stored() {
    let dir = setup();
    let a = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&pass("old"))
        .unwrap();
    let b = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&pass("old"))
        .unwrap();
    b.store(&pid("openai"), &SecretBytes::from_slice(b"sk-openai"))
        .unwrap();
    a.seal_with_passphrase(&pass("new")).unwrap();

    let v = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&pass("new"))
        .unwrap();
    assert_eq!(
        v.read(&pid("openai")).unwrap().unwrap().expose(),
        b"sk-openai"
    );
}

#[test]
fn seal_with_passphrase_reseals_under_a_new_password() {
    let dir = setup();
    let v = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&pass("old"))
        .unwrap();
    v.store(&pid("openai"), &SecretBytes::from_slice(b"sk-openai"))
        .unwrap();
    v.seal_with_passphrase(&pass("new")).unwrap();
    v.lock();

    let err = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&pass("old"))
        .unwrap_err();
    assert!(matches!(err, VaultError::Decryption), "got {err:?}");

    let v = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&pass("new"))
        .unwrap();
    assert_eq!(
        v.read(&pid("openai")).unwrap().unwrap().expose(),
        b"sk-openai"
    );
}

#[test]
fn mint_passphrase_is_39_chars_over_the_alphabet_and_unique() {
    const ALPHABET: &str = "abcdefghjkmnpqrstuvwxyz23456789";
    let a = crate::mint_passphrase().unwrap();
    let text = std::str::from_utf8(a.expose()).unwrap().to_string();
    assert_eq!(text.len(), 39, "{text}");
    let groups: Vec<&str> = text.split('-').collect();
    assert_eq!(groups.len(), 8);
    for group in &groups {
        assert_eq!(group.len(), 4, "{text}");
        assert!(
            group.chars().all(|c| ALPHABET.contains(c)),
            "off-alphabet character in {text}"
        );
    }

    let b = crate::mint_passphrase().unwrap();
    assert_ne!(text, std::str::from_utf8(b.expose()).unwrap());
}

/// One lock reaches every holder of a shared vault, and a long-lived holder
/// reads what another instance wrote since it unlocked.
#[test]
fn a_lock_reaches_every_holder_and_reads_follow_disk() {
    let dir = setup();
    let shared = std::sync::Arc::new(
        VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&key())
            .unwrap(),
    );
    let holder = std::sync::Arc::clone(&shared);
    VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&key())
        .unwrap()
        .store(&pid("first"), &pass("written-elsewhere"))
        .unwrap();
    assert_eq!(
        holder.read(&pid("first")).unwrap().unwrap().expose(),
        b"written-elsewhere"
    );

    shared.lock();
    assert!(matches!(
        holder.read(&pid("first")),
        Err(VaultError::Locked)
    ));
    assert!(matches!(
        holder.store(&pid("first"), &pass("x")),
        Err(VaultError::Locked)
    ));
}

// ── Device slot ──────────────────────────────────────────────────────────────

const CREDENTIAL: &[u8] = b"a device credential id";
const SALT: [u8; 32] = [7; 32];
const SECRET: [u8; 32] = [9; 32];

/// A fresh vault holding one record, unlocked by password, with the device
/// enrolled.
fn enrolled(dir: &TempDir) {
    let v = VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&key())
        .unwrap();
    v.store(&pid("first"), &SecretBytes::from_slice(b"ka"))
        .unwrap();
    assert_eq!(VaultHandle::open(dir.path()).unwrap().device(), None);
    v.enroll_device(CREDENTIAL, &SALT, &SECRET).unwrap();
}

fn device_err(dir: &TempDir, secret: &[u8; 32]) -> VaultError {
    VaultHandle::open(dir.path())
        .unwrap()
        .unlock_device(secret)
        .unwrap_err()
}

fn reads_first(v: &crate::UnlockedVault) {
    assert_eq!(v.read(&pid("first")).unwrap().unwrap().expose(), b"ka");
}

#[test]
fn a_device_slot_opens_for_its_secret_alone() {
    let dir = setup();
    enrolled(&dir);
    let h = VaultHandle::open(dir.path()).unwrap();
    assert_eq!(h.device(), Some((CREDENTIAL.to_vec(), SALT)));
    reads_first(&h.unlock_device(&SECRET).unwrap());
    assert!(matches!(
        device_err(&dir, &[8; 32]),
        VaultError::DeviceInvalid
    ));
    reads_first(&h.unlock(&key()).unwrap());
}

#[test]
fn seal_writes_both_slots_at_once() {
    let dir = setup();
    let v = VaultHandle::open(dir.path())
        .unwrap()
        .seal(&key(), (CREDENTIAL, &SALT, &SECRET))
        .unwrap();
    let h = VaultHandle::open(dir.path()).unwrap();
    assert_eq!(h.device(), Some((CREDENTIAL.to_vec(), SALT)));
    v.store(&pid("first"), &SecretBytes::from_slice(b"ka"))
        .unwrap();
    reads_first(&h.unlock_device(&SECRET).unwrap());
    reads_first(&h.unlock(&key()).unwrap());
}

#[test]
fn no_vault_or_no_slot_is_no_device() {
    let dir = setup();
    assert!(matches!(device_err(&dir, &SECRET), VaultError::NoDevice));
    VaultHandle::open(dir.path())
        .unwrap()
        .unlock(&key())
        .unwrap();
    assert!(matches!(device_err(&dir, &SECRET), VaultError::NoDevice));
}

#[test]
fn rekey_keeps_the_device_slot_byte_identical() {
    let dir = setup();
    enrolled(&dir);
    let path = vault_path(&dir);
    let before = on_disk_header(&path).device;
    VaultHandle::open(dir.path())
        .unwrap()
        .unlock_device(&SECRET)
        .unwrap()
        .seal_with_passphrase(&pass("new"))
        .unwrap();
    assert!(on_disk_header(&path).device == before);

    let h = VaultHandle::open(dir.path()).unwrap();
    assert!(matches!(
        h.unlock(&key()).unwrap_err(),
        VaultError::Decryption
    ));
    reads_first(&h.unlock(&pass("new")).unwrap());
    reads_first(&h.unlock_device(&SECRET).unwrap());
}

#[test]
fn another_device_replaces_the_slot() {
    let dir = setup();
    enrolled(&dir);
    let other: [u8; 32] = [3; 32];
    VaultHandle::open(dir.path())
        .unwrap()
        .unlock_device(&SECRET)
        .unwrap()
        .enroll_device(b"another credential", &SALT, &other)
        .unwrap();
    let h = VaultHandle::open(dir.path()).unwrap();
    assert_eq!(h.device(), Some((b"another credential".to_vec(), SALT)));
    assert!(matches!(
        device_err(&dir, &SECRET),
        VaultError::DeviceInvalid
    ));
    reads_first(&h.unlock_device(&other).unwrap());
}

#[test]
fn a_flipped_public_byte_fails_only_its_slot() {
    let dir = setup();
    enrolled(&dir);
    let path = vault_path(&dir);
    let good = std::fs::read(&path).unwrap();
    let salt_off = CRED_OFF + CREDENTIAL.len();
    let nonce_off = salt_off + format::DEVICE_SECRET_LEN;

    for off in [SALT_OFF, DEK_NONCE_OFF] {
        let mut bytes = good.clone();
        bytes[off] ^= 0xFF;
        std::fs::write(&path, &bytes).unwrap();
        let h = VaultHandle::open(dir.path()).unwrap();
        assert!(
            matches!(h.unlock(&key()).unwrap_err(), VaultError::Decryption),
            "password slot flip at {off}"
        );
        reads_first(&h.unlock_device(&SECRET).unwrap());
    }
    for off in [CRED_OFF, salt_off, nonce_off] {
        let mut bytes = good.clone();
        bytes[off] ^= 0xFF;
        std::fs::write(&path, &bytes).unwrap();
        let h = VaultHandle::open(dir.path()).unwrap();
        let err = h.unlock_device(&SECRET).unwrap_err();
        assert!(
            matches!(err, VaultError::DeviceInvalid),
            "device slot flip at {off}: {err:?}"
        );
        reads_first(&h.unlock(&key()).unwrap());
    }
}
