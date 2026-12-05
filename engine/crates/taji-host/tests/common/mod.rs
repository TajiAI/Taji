//! The runner of a `harness = false` test binary: in order, each test whose
//! name holds a filter, or every test given none. An argument it does not
//! understand (any flag), or a filter naming no test, fails the run rather
//! than passing it empty.

use std::path::{Path, PathBuf};

/// `path` resolved, on Windows without the verbatim prefix, as the runner
/// names a path.
pub fn real(path: &Path) -> PathBuf {
    let real = path.canonicalize().unwrap();
    match real.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(plain) if cfg!(windows) => plain.into(),
        _ => real,
    }
}

pub fn run(tests: &[(&str, fn())]) -> ! {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(flag) = args.iter().find(|a| a.starts_with('-')) {
        eprintln!("unknown flag `{flag}`: this runner takes test-name filters only");
        std::process::exit(2);
    }
    if let Some(filter) = args
        .iter()
        .find(|f| !tests.iter().any(|(name, _)| name.contains(f.as_str())))
    {
        eprintln!("`{filter}` names no test");
        std::process::exit(2);
    }
    let mut failed = 0;
    for (name, test) in tests {
        if !args.is_empty() && !args.iter().any(|f| name.contains(f.as_str())) {
            continue;
        }
        let ok = std::panic::catch_unwind(*test).is_ok();
        println!("test {name} ... {}", if ok { "ok" } else { "FAILED" });
        failed += i32::from(!ok);
    }
    println!("test result: {failed} failed");
    std::process::exit(failed)
}
