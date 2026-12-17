//! What a registry run said, for the test binaries whose failure prints it;
//! each declares it with `#[path]`, so a binary that does not compiles none of it.

use std::path::Path;

/// The last lines of the caller's `log`, then of each program's own
/// `<run>/<program>.log`, each headed by its path: a run's output is in the
/// latter, read before the temporary directory holding it is removed.
pub fn said(log: &Path, run: &Path) -> String {
    let mut logs = vec![log.to_path_buf()];
    let mut own: Vec<_> = (std::fs::read_dir(run).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "log"))
        .collect();
    own.sort();
    logs.extend(own);
    (logs.iter())
        .map(|path| {
            let text = std::fs::read_to_string(path).unwrap_or_default();
            let lines: Vec<&str> = text.lines().collect();
            let tail = lines[lines.len().saturating_sub(40)..].join("\n");
            format!("{}:\n{tail}", path.display())
        })
        .collect::<Vec<_>>()
        .join("\n")
}
