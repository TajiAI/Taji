//! `get_with_auth_retry` builds its own
//! request via `self.http.get(url)`, so it is already structurally incapable of
//! sending a `POST` -- a marker type would buy nothing against the edit that
//! would break this, because the loop is `async fn`-private to `http.rs` and
//! nothing outside that module can call it at all.
//!
//! What is checked instead, in the idiom of `tests/no_v2.rs`: the function's own
//! source text, scanned rather than trusted, for the write verbs `reqwest`
//! exposes alongside `.get(` -- `.post(`, `.put(`, `.patch(`, `.delete(`. See
//! `no_v2.rs`'s own doc comment for why a source scan is the deliberate choice
//! here rather than review: the alternative is trusting that nobody adds a
//! `POST` call to a helper whose own doc comment says "POST must never call
//! this" -- exactly the kind of invariant that erodes quietly under review
//! pressure and holds under a test that fails loudly.

use std::path::{Path, PathBuf};

fn http_rs() -> PathBuf {
    Path::new(env!("TAJI_CHECKOUT")).join("plugins/tradestation/src/http.rs")
}

/// Extract `get_with_auth_retry`'s body as raw source text: from its `async fn`
/// signature line to the next top-level `fn` in the same `impl TsClient` block
/// (`guard_v3`). Crude on purpose, matching `no_v2.rs`'s own preference for a
/// scan a future reader can audit by eye over one that depends on `syn` parsing
/// staying in sync with the language.
fn auth_retry_body(src: &str) -> &str {
    let start = src
        .find("async fn get_with_auth_retry(")
        .expect("get_with_auth_retry not found in src/http.rs -- has it been renamed or moved?");
    let after_start = &src[start..];
    let end = after_start
        .find("fn guard_v3(")
        .expect("guard_v3 not found after get_with_auth_retry -- the extraction boundary moved");
    &after_start[..end]
}

#[test]
fn get_with_auth_retry_only_ever_sends_a_get() {
    let src = std::fs::read_to_string(http_rs()).expect("read src/http.rs");
    let body = auth_retry_body(&src);

    // A positive control: if this ever stops matching, the extraction boundary
    // (or the implementation itself) has moved and the negative checks below
    // would otherwise pass vacuously over the wrong text.
    assert!(
        body.contains("self.http.get("),
        "get_with_auth_retry no longer calls self.http.get( -- extraction boundary or \
         implementation moved, and the checks below would be scanning the wrong text"
    );

    for verb in [".post(", ".put(", ".patch(", ".delete("] {
        assert!(
            !body.contains(verb),
            "get_with_auth_retry's body now contains `{verb}` -- this helper is GET-only by \
             design (see its doc comment's \"POST must never call this\" section): a retried \
             POST does not retry an order, it places a second one"
        );
    }
}
