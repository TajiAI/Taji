//! **This crate is v3, and no v2 path is constructed outside `src/v2.rs`**,
//! whose four prefixes are the whole allow-list.
//!
//! Enforced by scanning the crate's own source. That sounds crude, and it is
//! deliberately so: the alternative -- trusting review -- is exactly what fails
//! when someone copies a URL out of the (v2-only) public swagger, and the v2
//! generation is deprecated, so a v2 path that slips in would work right up until
//! it silently stops.
//!
//! There is a second, independent guard at runtime in
//! [`TsClient::guard_v3`](taji_tradestation::http::TsClient), because these two
//! catch different holes: this test catches a literal in the tree, the guard
//! catches a URL assembled at runtime from strings this test would never see.

use std::path::{Path, PathBuf};

fn src_dir() -> PathBuf {
    Path::new(env!("TAJI_CHECKOUT")).join("plugins/tradestation/src")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("read src dir").flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn no_source_file_constructs_a_v2_path() {
    let mut files = Vec::new();
    rust_files(&src_dir(), &mut files);
    assert!(
        !files.is_empty(),
        "scanned no files -- the test would pass vacuously"
    );

    let mut offenders = Vec::new();
    let mut exemptions = Vec::new();
    for f in &files {
        if f.ends_with("v2.rs") {
            continue;
        }
        let text = std::fs::read_to_string(f).expect("read source");
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            // The stream media type is `application/vnd.tradestation.streams.v2+json`
            // -- a v2 ENVELOPE version on a v3 URL, not a v2 API path. It is the one
            // legitimate "v2" in the tree and is named explicitly so this test does
            // not train anyone to delete it.
            if line.contains("vnd.tradestation.streams.v2") {
                continue;
            }
            if !(line.contains("/v2/") || line.contains("\"v2\"")) {
                continue;
            }
            // A negative control -- a v2 URL that exists precisely to be refused --
            // must be marked on the preceding line. Marking is deliberately
            // awkward so it is never the path of least resistance.
            let exempt = i > 0 && lines[i - 1].contains("no-v2-scan-exempt");
            let entry = format!("{}:{}: {}", f.display(), i + 1, line.trim());
            if exempt {
                exemptions.push(entry);
            } else {
                offenders.push(entry);
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "v2 path(s) constructed:\n{}",
        offenders.join("\n")
    );

    // The exemption count is pinned. Without this, an exemption marker becomes a
    // way to silence the scanner rather than to document a control, and the test
    // would decay into decoration. Changing this number is a deliberate act that
    // shows up in a diff.
    assert_eq!(
        exemptions.len(),
        1,
        "expected exactly 1 marked negative control; found {}:\n{}",
        exemptions.len(),
        exemptions.join("\n")
    );
}

#[test]
fn the_only_api_base_is_the_v3_host() {
    assert_eq!(taji_tradestation::API_BASE, "https://api.tradestation.com");
    assert!(taji_tradestation::v3_url("marketdata/quotes/NQU26").contains("/v3/"));
}

#[test]
fn the_stream_media_type_is_the_v2_envelope_and_that_is_intentional() {
    // Pinned so that a future "cleanup" of the v2 string breaks a test that
    // explains itself, rather than breaking content negotiation in production.
    assert_eq!(
        taji_tradestation::STREAM_CONTENT_TYPE,
        "application/vnd.tradestation.streams.v2+json"
    );
}

#[test]
fn every_v2_path_in_the_v2_module_is_under_an_allow_listed_prefix() {
    let prefixes = taji_tradestation::v2::V2_PREFIXES;
    assert_eq!(prefixes.len(), 4, "{prefixes:?}");
    let text = std::fs::read_to_string(src_dir().join("v2.rs")).expect("read v2.rs");
    let mut seen = 0;
    for (at, _) in text.match_indices("/v2/") {
        seen += 1;
        assert!(
            prefixes.iter().any(|p| text[at..].starts_with(p)),
            "v2.rs spells a v2 path outside the allow-list: {}",
            &text[at..text[at..].find('\n').map_or(text.len(), |n| at + n)]
        );
    }
    assert!(seen >= 4, "the scan saw {seen} v2 paths");
}
