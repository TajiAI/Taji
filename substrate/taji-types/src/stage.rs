//! The two test stages (`docs/contribute/test-strategy.md`): nextest's `unit` profile runs every test
//! not named `heavy_`, and a heavy seam reached under it ends that test's process.

/// Ends the process when a debug test under nextest's `unit` profile reaches the heavy `seam`. It
/// exits rather than panics: a seam often runs on a spawned thread or task, where a panic is lost.
pub fn heavy(seam: &str) {
    if !cfg!(debug_assertions) || std::env::var_os("NEXTEST_PROFILE").is_none_or(|p| p != "unit") {
        return;
    }
    end(&format!(
        "heavy seam under the unit profile: {seam}. Prefix the test, a module on its path or its test target with heavy_ (docs/contribute/test-strategy.md#which-stage-does-a-test-run-in)"
    ))
}

/// Ends the process of a test that read the wall clock with no `TAJI_CLOCK` to pin it.
pub(crate) fn unpinned() -> ! {
    end(
        "a test read the real clock: TAJI_CLOCK is unset, which .config/nextest.toml's setup script sets (docs/contribute/test-strategy.md#what-time-is-it-in-a-test)",
    )
}

fn end(why: &str) -> ! {
    let var = |k| std::env::var(k).unwrap_or_default();
    eprintln!(
        "{} {}: {why}\n{}",
        var("NEXTEST_BINARY_ID"),
        var("NEXTEST_TEST_NAME"),
        std::backtrace::Backtrace::force_capture()
    );
    std::process::exit(101);
}
