//! The repository's docs tests, in a crate of their own so they build in seconds: `tests/docs.rs`
//! holds the docs' links, paths, examples, templates, ADRs and plugin pages, and
//! `tests/legacy_words.rs` bans the words of wire surfaces Taji no longer serves. They read files
//! and use nothing of `taji`; `cargo test -p taji-docs` runs them.
