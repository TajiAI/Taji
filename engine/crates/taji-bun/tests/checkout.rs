use std::path::Path;
use std::process::Command;

#[test]
fn checkout_root_and_no_manifest_dir_in_rust_sources() {
    let root = Path::new(env!("TAJI_CHECKOUT"));
    assert!(
        root.join("engine/crates/taji-bun/Cargo.toml").is_file(),
        "TAJI_CHECKOUT ({}) should contain engine/crates/taji-bun/Cargo.toml",
        root.display()
    );

    let needle = concat!("env!(\"", "CARGO_MANIFEST_DIR", "\")");
    let output = Command::new("git")
        .args(["grep", "-n", needle, "--", "*.rs"])
        .current_dir(root)
        .output()
        .expect("run git grep");
    let matches = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.stdout.is_empty(),
        "found {needle} in Rust sources:\n{matches}"
    );
    assert!(
        output.stderr.is_empty(),
        "git grep stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// `source`'s test code by outermost function: the line its head is on, and its text, attributes
/// and the comment lines over it included.
fn test_fns(path: &str, source: &str) -> Vec<(usize, String)> {
    let mut whole = path.contains("/tests/") || path.ends_with("tests.rs");
    let mut fns: Vec<(usize, String)> = Vec::new();
    let (mut above, mut marked, mut open) = (String::new(), false, None);
    for (at, line) in source.lines().enumerate() {
        let text = line.trim_start();
        if line == "#[cfg(test)]" {
            marked = true;
        } else if marked {
            whole |= line.starts_with("mod ") && line.ends_with('{');
            marked = false;
        }
        if !whole {
            continue;
        }
        if text.starts_with("#[") || text.starts_with("//") {
            above += line;
            above.push('\n');
            continue;
        }
        let head = text.split('(').next().unwrap_or_default();
        let indent = line.len() - text.len();
        if open.is_none() && head.split(' ').any(|word| word == "fn") {
            fns.push((at + 1, String::new()));
            open = (!text.ends_with(['}', ';'])).then_some(indent);
        }
        if open == Some(indent) && text.starts_with('}') {
            open = None;
        }
        if let Some((_, body)) = fns.last_mut() {
            *body += &std::mem::take(&mut above);
            *body += line;
            body.push('\n');
        }
        above.clear();
    }
    fns
}

/// The bound a wait of `text` names in figures, where it is under the 60 s hang guard.
fn short_bound(text: &str) -> Option<&str> {
    let bound = text.trim_start();
    let (path, rest) = bound.split_once("Duration::from_")?;
    if !path.chars().all(|c| c.is_ascii_lowercase() || c == ':') {
        return None;
    }
    let (unit, rest) = rest.split_once('(')?;
    let figures = rest.split_once(')')?.0.replace('_', "");
    let figures: u64 = figures.parse().ok()?;
    let ms = match unit {
        "secs" => figures.checked_mul(1_000)?,
        "millis" => figures,
        _ => 0,
    };
    (ms < 60_000).then(|| bound.split_once(')').map_or(bound, |(all, _)| all))
}

/// A wait cut short of the hang guard, or an elapsed time held under a bound, fails on a slow
/// machine. A held clock (`start_paused`, `time::pause`) or a line saying `// real time: <why>`
/// exempts the function; `docs/contribute/test-strategy.md` has what to wait on instead.
#[test]
fn no_test_is_judged_by_the_real_clock() {
    let planted = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn a() {\n        LINE\n    }\n}\n";
    let judged = |path: &str, source: &str| -> Vec<String> {
        let mut found = Vec::new();
        for (at, body) in test_fns(path, source) {
            if [
                "start_paused",
                "time::pause()",
                "#[ignore",
                "// real time: ",
            ]
            .iter()
            .any(|exempt| body.contains(exempt))
            {
                continue;
            }
            for wait in ["time::timeout(", "recv_timeout(", "wait_timeout("] {
                for rest in body.split(wait).skip(1) {
                    if let Some(bound) = short_bound(rest) {
                        found.push(format!("{path}:{at}: {wait}{bound}))"));
                    }
                }
            }
            for rest in body.split(".elapsed()").skip(1) {
                let bound = rest.trim_start();
                if bound.starts_with('<') && !bound.contains("HANG") {
                    let line = bound.lines().next().unwrap_or_default();
                    found.push(format!("{path}:{at}: .elapsed() {line}"));
                }
            }
        }
        found
    };
    for (line, refused) in [
        ("rx.recv_timeout(Duration::from_secs(5)).unwrap();", true),
        (
            "tokio::time::timeout(\n            std::time::Duration::from_millis(1_500), f);",
            true,
        ),
        ("assert!(began.elapsed() < Duration::from_secs(2));", true),
        ("rx.recv_timeout(HANG).unwrap();", false),
        (
            "tokio::time::pause();\n        fn b() {}\n        rx.recv_timeout(Duration::from_secs(5));",
            false,
        ),
        ("rx.recv_timeout(Duration::from_secs(60)).unwrap();", false),
        (
            "// real time: the limit is what is tested\n        rx.recv_timeout(Duration::from_millis(5));",
            false,
        ),
    ] {
        let found = judged("a/src/lib.rs", &planted.replace("LINE", line));
        assert_eq!(!found.is_empty(), refused, "{line}: {found:?}");
    }
    let root = Path::new(env!("TAJI_CHECKOUT"));
    let listed = Command::new("git")
        .args(["ls-files", "*.rs"])
        .current_dir(root)
        .output()
        .expect("run git ls-files");
    let mut found = Vec::new();
    // A vendor's live test waits on the vendor.
    for path in String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter(|path| !path.ends_with("live.rs"))
    {
        if let Ok(source) = std::fs::read_to_string(root.join(path)) {
            found.extend(judged(path, &source));
        }
    }
    assert!(
        found.is_empty(),
        "these tests fail on a slow machine:\n{}",
        found.join("\n")
    );
}
