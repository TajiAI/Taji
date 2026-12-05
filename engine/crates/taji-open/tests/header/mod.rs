//! The `GET` routes the `//!` route header of `wire/mod.rs` lists, shared by the
//! `routes` and `headless` targets.

const HEADER: &str = include_str!("../../../taji/src/wire/mod.rs");

/// The routes the header lists as a `GET`, one string per placeholder fill:
/// the first cell's backticked spans of each `//! |` row, optional `[..]`
/// groups and the query dropped, `{a,b}` expanded, `<id>` the kernel's Desk,
/// `<acct>` the sim row, `<class>` equity and `<product>` each product's word.
/// A row with another placeholder (a report's `<id>` is not a Desk's), a `…`
/// or a `/ws/` or `/app/` route is no fillable read and is skipped.
pub fn header_gets(desk: &str) -> Vec<String> {
    let mut routes = Vec::new();
    for row in HEADER
        .lines()
        .filter_map(|line| line.strip_prefix("//! | "))
    {
        let cell = row.split(" | ").next().unwrap_or_default();
        for span in cell.split('`').skip(1).step_by(2) {
            let Some(path) = span.strip_prefix("GET ") else {
                continue;
            };
            let mut flat = String::new();
            let mut depth = 0;
            for c in path.chars() {
                match c {
                    '[' => depth += 1,
                    ']' => depth -= 1,
                    _ if depth == 0 => flat.push(c),
                    _ => {}
                }
            }
            let flat = flat.split('?').next().unwrap_or_default().to_string();
            if flat.contains('…') || flat.starts_with("/ws/") || flat.starts_with("/app/") {
                continue;
            }
            for alternative in expand(&flat) {
                let mut filled = alternative
                    .replace("<acct>", "taji_sim")
                    .replace("<class>", "equity");
                if filled.contains("/desk/<id>") {
                    filled = filled.replace("<id>", desk);
                }
                if filled.contains("<product>") {
                    for product in taji_brokerage::DataProduct::ALL {
                        routes.push(filled.replace("<product>", product.wire()));
                    }
                    continue;
                }
                if filled.contains('<') {
                    continue;
                }
                routes.push(filled);
            }
        }
    }
    routes.sort();
    routes.dedup();
    routes
}

/// `a/{b,c}/d` as `a/b/d` and `a/c/d`.
fn expand(path: &str) -> Vec<String> {
    let Some((head, rest)) = path.split_once('{') else {
        return vec![path.to_string()];
    };
    let Some((words, tail)) = rest.split_once('}') else {
        return vec![path.to_string()];
    };
    words
        .split(',')
        .flat_map(|word| expand(&format!("{head}{word}{tail}")))
        .collect()
}
