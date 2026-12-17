//! Contract 1's plugins that run from boot (decision 12), on the headless
//! kernel booted twice on one state: a bundled one waits for a consent only
//! Taji's own window gives, and one `TAJI_PLUGINS` holds runs with no call.
//! Its consent is not given here: the by-hand token is bought only with the
//! window key, which the kernel writes to the window it starts alone, so
//! `taji`'s `install::tests` hold the consented plugin's start at each boot.

use serde_json::{Value, json};

use super::*;

/// What a boot plugin consents to, among its lines.
const BOOT_LINE: &str = "Runs from the moment Taji starts, whether or not anything reads it.";

/// Plugin `id` in `dir/id`, run from boot: its program marks each start in
/// its `HOME`, says hello and answers each call.
fn early(dir: &Path, id: &str) {
    let code = dir.join(id);
    std::fs::create_dir_all(&code).unwrap();
    std::fs::write(
        code.join("taji-plugin.toml"),
        format!(
            "id = \"{id}\"\nname = \"Early\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"bin\"]\nstart = \"boot\"\n"
        ),
    )
    .unwrap();
    taji_plugin::script::write_script(
        &code.join("bin"),
        &format!(
            r#"#!/bin/sh
: > "$HOME/started"
printf '%s\n' '{{"hello":"taji-plugin/1","id":"{id}"}}'
while IFS= read -r line; do
  case $line in
    *'"id":'*) n=${{line#*\"id\":}}; n=${{n%%[,\}}]*}}; printf '{{"id":%s,"ok":null}}\n' "$n" ;;
  esac
done
"#
        ),
    );
}

/// `id`'s start mark.
fn started(kernel: &Kernel, id: &str) -> PathBuf {
    (kernel.root.path())
        .join("state/plugins")
        .join(id)
        .join("data/started")
}

/// Kernel `root`, `bundled` holding `early` and `plugins` holding `steady`.
fn booted(root: tempfile::TempDir) -> Kernel {
    let (bundled, plugins) = (root.path().join("bundled"), root.path().join("plugins"));
    boot_with(root, |command| {
        command
            .env("TAJI_BUNDLED", bundled)
            .env("TAJI_PLUGINS", plugins);
    })
}

/// `early`'s `GET /read/plugins` row.
fn row(kernel: &Kernel) -> Value {
    let (code, rows) = kernel.json("GET", "/read/plugins", "");
    assert_eq!(code, 200, "{rows}");
    (rows.as_array().unwrap().iter())
        .find(|row| row["id"] == "early")
        .cloned()
        .unwrap_or_else(|| panic!("no early row: {rows}"))
}

/// A bundled plugin that runs from boot waits for your consent: `wire-token`
/// cannot give it (403 `hand`), nor the agent (403 `scope`); nothing of it
/// starts, and a boot on the same state finds it waiting still, while a
/// `TAJI_PLUGINS` plugin that runs from boot starts at each boot with no call.
#[test]
fn a_bundled_boot_plugin_waits_across_a_boot_while_a_dev_one_runs_with_no_call() {
    let root = tempfile::tempdir().unwrap();
    early(&root.path().join("bundled"), "early");
    early(&root.path().join("plugins"), "steady");
    let mut kernel = booted(root);

    let waiting = row(&kernel);
    assert_eq!(
        (&waiting["enabled"], &waiting["reason"], &waiting["source"]),
        (&json!(false), &json!("consent"), &json!("build")),
        "{waiting}"
    );
    let lines = waiting["consent"]["lines"].as_array().unwrap();
    assert!(lines.contains(&json!(BOOT_LINE)), "{waiting}");
    let enable = json!({ "id": "early", "digest": waiting["consent"]["digest"] }).to_string();
    let (code, said) = kernel.json("POST", "/verb/plugins/enable", &enable);
    assert_eq!((code, &said["error"]), (403, &json!("hand")), "{said}");
    let agent = std::fs::read_to_string(kernel.root.path().join("state/agent-token")).unwrap();
    let local = std::mem::replace(&mut kernel.token, agent.trim().to_string());
    let (code, said) = kernel.json("POST", "/verb/plugins/enable", &enable);
    assert_eq!((code, &said["error"]), (403, &json!("scope")), "{said}");
    kernel.token = local;

    let steady = started(&kernel, "steady");
    taji_types::testing::until("steady started with no call", || steady.exists());
    assert_eq!(row(&kernel)["reason"], "consent");
    assert!(!started(&kernel, "early").exists(), "early never started");

    std::fs::remove_file(&steady).unwrap();
    let root = std::mem::replace(&mut kernel.root, tempfile::tempdir().unwrap());
    drop(kernel);
    let kernel = booted(root);
    taji_types::testing::until("steady started again with no call", || steady.exists());
    let still = row(&kernel);
    assert_eq!(
        (&still["enabled"], &still["reason"]),
        (&json!(false), &json!("consent")),
        "{still}"
    );
    assert!(!started(&kernel, "early").exists(), "early never started");
}
