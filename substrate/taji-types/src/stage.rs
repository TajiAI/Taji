//! The two test stages (`docs/contribute/test-strategy.md`): nextest's `unit` profile runs every test
//! not named `heavy_`, and a heavy seam reached under it ends that test's process.

/// Ends the process when a debug test under nextest's `unit` profile reaches the heavy `seam`. It
/// exits rather than panics: a seam often runs on a spawned thread or task, where a panic is lost.
pub fn heavy(seam: &str) {
    if !cfg!(debug_assertions) || std::env::var_os("NEXTEST_PROFILE").is_none_or(|p| p != "unit") {
        return;
    }
    let var = |k| std::env::var(k).unwrap_or_default();
    eprintln!(
        "heavy seam under the unit profile: {seam}, in {} {}. Prefix the test, a module on its path or its test target with heavy_ (docs/contribute/test-strategy.md#which-stage-does-a-test-run-in)\n{}",
        var("NEXTEST_BINARY_ID"),
        var("NEXTEST_TEST_NAME"),
        std::backtrace::Backtrace::force_capture()
    );
    std::process::exit(101);
}
