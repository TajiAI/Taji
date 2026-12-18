//! `src/entitlements/hello.rs`, Windows Hello's WinRT bindings, is this writer's output. The
//! `windows` crate's metadata predates the window-parented `KeyCredential` calls.

use std::path::Path;

const BINDINGS: &str = concat!(
    env!("TAJI_CHECKOUT"),
    "/engine/crates/taji/src/entitlements/hello.rs"
);
const WRITE: &str =
    "cargo test -p taji --test hello_bindings write_the_hello_bindings -- --ignored";

fn bindings(out: &Path) -> bool {
    windows_bindgen::builder()
        .filter("Windows.Security.Credentials.KeyCredentialManager::{IsSupportedAsync, OpenAsync, RequestCreateForWindowAsync}")
        .filter("Windows.Security.Credentials.KeyCredential::RequestSignForWindowAsync")
        .filter("Windows.Security.Credentials.KeyCredentialRetrievalResult")
        .filter("Windows.Security.Credentials.KeyCredentialOperationResult")
        .filter("Windows.Security.Credentials.KeyCredentialStatus")
        .filter("Windows.Security.Credentials.KeyCredentialCreationOption")
        .filter("Windows.Security.Cryptography.CryptographicBuffer::{CreateFromByteArray, CopyToByteArray}")
        .filter("Windows.UI.WindowId")
        .filter("Windows.Security.Credentials.UI.UserConsentVerifier::CheckAvailabilityAsync")
        .filter("Windows.Security.Credentials.UI.UserConsentVerificationResult")
        .filter("IUserConsentVerifierInterop")
        .output(out)
        .write()
}

#[test]
fn the_hello_bindings_are_current() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("hello.rs");
    bindings(&out);
    assert!(
        std::fs::read(&out).unwrap() == std::fs::read(BINDINGS).unwrap_or_default(),
        "{BINDINGS} is stale; run `{WRITE}`"
    );
}

#[test]
#[ignore = "writes src/entitlements/hello.rs"]
fn write_the_hello_bindings() {
    bindings(Path::new(BINDINGS));
}
