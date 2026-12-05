//! The seam: a compiled-in plugin crate builds on `taji-plugin` alone (the
//! vocabulary its `vendor` contract names reached through it), and a Rust
//! process plugin (one whose `taji-plugin.toml` has `[process]`) on `taji-sdk`
//! alone, never on the kernel or another plugin (the kernel's type behind
//! `Build::native` is named only by a compiled-in plugin built on the `taji` crate, never a
//! `plugins/*` crate); a compiled-in plugin's tests may drive the
//! hub (`taji-trading[test-support]`), run its Python with no kernel
//! (`taji-python[direct]`), name the plugin itself for its test features, its
//! live suite run on `taji-live`, and a reconcile pass over its adapter on
//! `stadium`. A library, a `plugins/*` crate with no `taji-plugin.toml`, is
//! held to the same tables, and a plugin may name it. A crate with its own
//! `[workspace]` is built outside the tree against `schema/taji.json` alone,
//! so it names no taji crate and no path but `taji-sdk`.

use std::path::{Path, PathBuf};

/// The taji crates a plugin may name, per table.
const ALLOWED: &[(&str, &[&str])] = &[
    ("dependencies", &["taji-plugin"]),
    (
        "dev-dependencies",
        &[
            "taji-plugin",
            "taji-brokerage",
            "taji-types",
            "taji-trading",
            "taji-python",
            "taji-live",
            "stadium",
        ],
    ),
    ("build-dependencies", &[]),
];

/// The libraries a plugin may name in `[dependencies]` and `[dev-dependencies]`.
const LIBRARIES: &[&str] = &["taji-robinhood-reads"];

fn plugins_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins")
}

#[test]
fn a_library_is_a_plugins_package_with_no_plugin_manifest() {
    for library in LIBRARIES {
        let dir = std::fs::read_dir(plugins_dir())
            .expect("plugins")
            .flatten()
            .map(|dir| dir.path())
            .find(|dir| {
                let text = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap_or_default();
                let manifest: toml::Table = text.parse().unwrap_or_default();
                manifest
                    .get("package")
                    .and_then(|p| p.get("name"))
                    .and_then(toml::Value::as_str)
                    == Some(library)
            })
            .unwrap_or_else(|| panic!("{library} is no plugins/* package"));
        assert!(
            !dir.join("taji-plugin.toml").exists(),
            "{} is a plugin",
            dir.display()
        );
    }
}

#[test]
fn plugin_crates_depend_on_the_sdk_and_never_the_kernel_or_another_plugin() {
    let manifests: Vec<(PathBuf, toml::Table)> = std::fs::read_dir(plugins_dir())
        .expect("plugins")
        .flatten()
        .filter_map(|dir| {
            let text = std::fs::read_to_string(dir.path().join("Cargo.toml")).ok()?;
            Some((dir.path(), text.parse().expect("Cargo.toml")))
        })
        .collect();
    let plugins: Vec<&str> = manifests
        .iter()
        .map(|(_, m)| m["package"]["name"].as_str().expect("name"))
        .collect();
    assert!(!plugins.is_empty());
    for (dir, manifest) in &manifests {
        let outside = manifest.contains_key("workspace");
        let process = !outside
            && std::fs::read_to_string(dir.join("taji-plugin.toml"))
                .ok()
                .and_then(|t| t.parse::<toml::Table>().ok())
                .is_some_and(|m| m.contains_key("process"));
        let own = manifest["package"]["name"].as_str().expect("name");
        let deps = manifest["dependencies"].as_table().expect("dependencies");
        assert_eq!(
            deps.contains_key("taji-plugin"),
            !outside && !process,
            "{}",
            dir.display()
        );
        if !outside {
            assert_eq!(deps.contains_key("taji-sdk"), process, "{}", dir.display());
        }
        for (table, allowed) in ALLOWED {
            let allowed: &[&str] = if outside || process {
                &["taji-sdk"]
            } else {
                allowed
            };
            for (name, spec) in manifest
                .get(*table)
                .and_then(toml::Value::as_table)
                .into_iter()
                .flatten()
            {
                let taji = name.starts_with("taji") || plugins.contains(&name.as_str());
                let path = spec.get("path").is_some();
                let library = *table != "build-dependencies" && LIBRARIES.contains(&name.as_str());
                let itself = *table == "dev-dependencies" && name == own;
                assert!(
                    allowed.contains(&name.as_str()) || library || itself || !(taji || path),
                    "{} depends on {name}",
                    dir.display()
                );
            }
        }
    }
}

fn seam_string_leak(text: &str) -> Option<(usize, &'static str)> {
    const BANNED: &[&str] = &["read: &str", "write: &str", "tool: &str"];
    text.lines().enumerate().find_map(|(idx, line)| {
        BANNED
            .iter()
            .copied()
            .find(|pat| line.contains(pat))
            .map(|pat| (idx + 1, pat))
    })
}

#[test]
fn the_seam_names_no_read_by_string() {
    assert_eq!(
        seam_string_leak("fn venue_read(&self, read: &str) -> Result"),
        Some((1, "read: &str"))
    );
    assert_eq!(
        seam_string_leak("fn venue_write(&self, write: &str) -> Result"),
        Some((1, "write: &str"))
    );
    assert_eq!(
        seam_string_leak("fn call(&self, tool: &str) -> Result"),
        Some((1, "tool: &str"))
    );

    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    for rel in ["src/vendor/mod.rs", "src/vendor/venue.rs"] {
        let path = manifest_dir.join(rel);
        let text =
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        if let Some((line, pat)) = seam_string_leak(&text) {
            panic!("{}:{line}: seam names `{pat}`", path.display());
        }
    }
}

/// `historical_data.rs` is exempt: its `Raw` is the stored vendor answer its own parser reads.
#[test]
fn no_venue_trait_carries_untyped_json() {
    let traits =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../substrate/taji-brokerage/src/traits");
    let mut leaks = Vec::new();
    for entry in std::fs::read_dir(&traits).expect("traits").flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "rs") || path.ends_with("historical_data.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("trait file");
        let mut method = "";
        for (idx, line) in text.lines().enumerate() {
            if let Some(name) = line.trim_start().strip_prefix("fn ") {
                method = name.split(['(', '<']).next().unwrap_or_default();
            }
            if line.contains("serde_json::Value") {
                leaks.push(format!("{}:{} `{method}`", path.display(), idx + 1));
            }
        }
    }
    assert!(
        leaks.is_empty(),
        "a venue trait method names serde_json::Value: {leaks:#?}"
    );
}
