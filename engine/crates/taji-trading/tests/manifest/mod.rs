//! A manifest read as text, for the audit.

/// Manifest dependency KEYS in any `*dependencies*` table.
pub fn dep_names(manifest: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut in_deps = false;
    for line in manifest.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') {
            in_deps = trimmed.contains("dependencies");
            continue;
        }
        if !in_deps || trimmed.starts_with('#') {
            continue;
        }
        if let Some(eq) = line.find('=') {
            let key = line[..eq].trim();
            if !key.is_empty() {
                names.push(key.to_string());
            }
        }
    }
    names
}
