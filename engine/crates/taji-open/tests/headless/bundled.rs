//! A plugin shipped with Taji laid under `TAJI_PLUGINS` as `bundle.sh` lays it
//! in the package: its manifest, its `ui/`, each `skill` file and its
//! `indicators/`, and its program built in its own workspace. Every file its manifest names is
//! there, as the kernel's seat reads them all and refuses the plugin, its
//! products with it, at one missing.

use std::process::Command;

use serde_json::Value;
use taji_plugin::Manifest;

use super::*;

/// The plugins shipped with Taji.
const BUNDLED: [&str; 4] = [
    "taji-gex",
    "taji-orderflow",
    "taji-darkpool",
    "taji-sectors",
];

/// `plugins/<id>`'s files laid in `dir/<id>`, its program not; the laid directory.
pub(crate) fn lay(id: &str, dir: &Path) -> PathBuf {
    let code = Path::new(env!("TAJI_CHECKOUT")).join("plugins").join(id);
    let manifest =
        Manifest::parse(&std::fs::read_to_string(code.join("taji-plugin.toml")).unwrap());
    let laid = dir.join(id);
    std::fs::create_dir_all(&laid).unwrap();
    let names = ["taji-plugin.toml", "indicators", "ui"]
        .into_iter()
        .map(String::from);
    for name in names.chain(manifest.skill) {
        if code.join(&name).exists() {
            taji::paths::copy_tree(&code.join(&name), &laid.join(&name)).unwrap();
        }
    }
    laid
}

/// `plugins/<id>` built (`cargo build --locked` in its directory, its own
/// workspace) and laid in `dir/<id>` with its program.
pub(crate) fn lay_built(id: &str, dir: &Path) {
    let code = Path::new(env!("TAJI_CHECKOUT")).join("plugins").join(id);
    // Held to the copy: a build replaces its program even where nothing changed.
    let turn = std::env::temp_dir().join(format!("taji-lay-{id}.lock"));
    let turn = std::fs::File::create(turn).unwrap();
    turn.lock().unwrap();
    let built = Command::new(env!("CARGO"))
        .args([
            "build",
            "--locked",
            "--message-format=json-render-diagnostics",
        ])
        .current_dir(&code)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let program = (String::from_utf8_lossy(&built.stdout).lines())
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|line| line["reason"] == "compiler-artifact" && line["target"]["name"] == id)
        .and_then(|line| line["executable"].as_str().map(PathBuf::from))
        .unwrap_or_else(|| panic!("{id}'s program among the artifacts"));
    let laid = lay(id, dir);
    taji::paths::copy_tree(&program, &laid.join(program.file_name().unwrap())).unwrap();
}

/// Each bundled plugin laid holds every file its manifest names: its `mark`,
/// each `skill` file and each indicator's `source`.
#[test]
fn a_bundled_plugin_laid_holds_its_mark_skill_and_scripts() {
    let dir = tempfile::tempdir().unwrap();
    for id in BUNDLED {
        let laid = lay(id, dir.path());
        let manifest =
            Manifest::parse(&std::fs::read_to_string(laid.join("taji-plugin.toml")).unwrap());
        let mark = manifest.mark.as_ref().map(|m| m.file.clone());
        assert!(mark.is_some(), "{id} declares its mark");
        let sources = manifest.indicators.iter().filter_map(|i| i.source.clone());
        for file in mark
            .into_iter()
            .chain(manifest.skill.clone())
            .chain(sources)
        {
            assert!(
                laid.join(&file).is_file(),
                "{id}: `{file}` its manifest names is not laid"
            );
        }
    }
}
