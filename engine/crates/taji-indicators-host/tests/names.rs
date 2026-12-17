//! The kernel names no indicator: outside its tests, a definition reaches
//! `taji`, this crate and `taji-open` only through the catalog plugins
//! register (`IndicatorHost`), never the SDK's static.

use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, TokenStream, TokenTree};

const NAMED: [&str; 3] = ["defs::DEFS", "defs::resolve", "defs::by_name"];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("a source dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// `[cfg(test)]`, or the test rigs a plugin's tests borrow (`test-support`).
fn cfg_test(attribute: &TokenTree) -> bool {
    matches!(attribute, TokenTree::Group(g) if g.delimiter() == Delimiter::Bracket
        && ["cfg(test)", r#"cfg(any(test,feature="test-support"))"#]
            .contains(&g.stream().to_string().replace(' ', "").as_str()))
}

/// `tokens` without their test items ([`cfg_test`]), at any depth, and the
/// modules those declare by `mod <name>;`. An item ends at its first `;` or
/// braced group: a field or a struct-literal field skips to the next one,
/// which names nothing.
fn live(tokens: TokenStream, out: &mut String, tests: &mut Vec<String>) {
    let mut tokens = tokens.into_iter().peekable();
    while let Some(token) = tokens.next() {
        if matches!(&token, TokenTree::Punct(p) if p.as_char() == '#')
            && tokens.peek().is_some_and(cfg_test)
        {
            tokens.next();
            let mut item: Vec<String> = Vec::new();
            for skipped in tokens.by_ref() {
                match skipped {
                    TokenTree::Punct(p) if p.as_char() == ';' => {
                        if let [.., m, name] = &item[..]
                            && m == "mod"
                        {
                            tests.push(name.clone());
                        }
                        break;
                    }
                    TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => break,
                    other => item.push(other.to_string()),
                }
            }
            continue;
        }
        match token {
            TokenTree::Group(g) => live(g.stream(), out, tests),
            other => out.push_str(&other.to_string()),
        }
    }
}

/// The directory a file's `mod <name>;` children live in.
fn children(file: &Path) -> PathBuf {
    let dir = file.parent().expect("a parent");
    match file.file_stem().and_then(|s| s.to_str()) {
        Some("lib" | "main" | "mod") | None => dir.to_path_buf(),
        Some(stem) => dir.join(stem),
    }
}

#[test]
fn the_kernel_names_no_indicator() {
    let crates = Path::new(env!("TAJI_CHECKOUT")).join("engine/crates");
    let mut files = Vec::new();
    for krate in ["taji", "taji-indicators-host", "taji-open"] {
        sources(&crates.join(krate).join("src"), &mut files);
    }
    let read: Vec<(PathBuf, String, Vec<String>)> = files
        .into_iter()
        .map(|file| {
            let text = std::fs::read_to_string(&file).expect("a source");
            let tokens: TokenStream = text.parse().expect("Rust");
            let (mut out, mut tests) = (String::new(), Vec::new());
            live(tokens, &mut out, &mut tests);
            (file, out, tests)
        })
        .collect();
    // A module declared as a test is one: its file and all below it.
    let tests: Vec<PathBuf> = (read.iter())
        .flat_map(|(file, _, mods)| mods.iter().map(|m| children(file).join(m)))
        .collect();
    let named: Vec<String> = (read.iter())
        .filter(|(file, ..)| {
            !(tests.iter()).any(|t| file.with_extension("") == *t || file.starts_with(t))
        })
        .flat_map(|(file, text, _)| {
            (NAMED.iter())
                .filter(|n| text.contains(*n))
                .map(move |n| format!("{} names {n}", file.display()))
        })
        .collect();
    assert!(
        named.is_empty(),
        "the kernel names indicators:\n{}",
        named.join("\n")
    );
}
