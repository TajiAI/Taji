//! The runner of a `harness = false` test binary, speaking what `cargo test`
//! and `cargo nextest` ask of one: `--list --format terse [--ignored]`, and
//! filters, `--exact` matching a whole name. Any other flag, or a filter
//! naming no test, fails the run rather than passing it empty.

/// Runs `tests` as the arguments ask, exiting with the failed count.
pub fn run(tests: &[(&str, fn())]) -> ! {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    if flag("--list") {
        // No test of these is ignored.
        if !flag("--ignored") {
            tests.iter().for_each(|(name, _)| println!("{name}: test"));
        }
        std::process::exit(0);
    }
    if let Some(flag) = (args.iter())
        .find(|a| a.starts_with('-') && !["--exact", "--nocapture"].contains(&a.as_str()))
    {
        eprintln!(
            "unknown flag `{flag}`: this runner takes test-name filters, `--exact` and `--nocapture`"
        );
        std::process::exit(2);
    }
    let exact = flag("--exact");
    let filters: Vec<&str> = (args.iter())
        .filter(|a| !a.starts_with('-'))
        .map(String::as_str)
        .collect();
    let picks = |name: &str, filter: &str| {
        if exact {
            name == filter
        } else {
            name.contains(filter)
        }
    };
    if let Some(filter) = (filters.iter()).find(|f| !tests.iter().any(|(name, _)| picks(name, f))) {
        eprintln!("`{filter}` names no test");
        std::process::exit(2);
    }
    let mut failed = 0;
    for (name, test) in tests {
        if !filters.is_empty() && !filters.iter().any(|f| picks(name, f)) {
            continue;
        }
        let ok = std::panic::catch_unwind(*test).is_ok();
        println!("test {name} ... {}", if ok { "ok" } else { "FAILED" });
        failed += i32::from(!ok);
    }
    println!("test result: {failed} failed");
    std::process::exit(failed)
}
