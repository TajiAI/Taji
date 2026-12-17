//! The TypeScript checkers' lock (`checkers/`): `tsc`, Biome and React's types at the checkout's own pins.

use std::path::Path;

use serde_json::{Map, Value};

fn read(path: &str) -> String {
    std::fs::read_to_string(Path::new(env!("TAJI_CHECKOUT")).join(path)).unwrap()
}

fn pins() -> Map<String, Value> {
    let ours: Value =
        serde_json::from_str(&read("engine/crates/taji-host/checkers/package.json")).unwrap();
    ours["dependencies"].as_object().unwrap().clone()
}

/// `tsc` and Biome as the root pins them, React's types as `@taji/plugin`, whose panes they check, does.
#[test]
fn each_checker_is_pinned_as_the_checkout_pins_it() {
    let pins = pins();
    assert_eq!(
        pins.keys().collect::<Vec<_>>(),
        ["@biomejs/biome", "@types/react", "typescript"]
    );
    for (name, pin) in &pins {
        let at = if name == "@types/react" {
            "packages/plugin/package.json"
        } else {
            "package.json"
        };
        let pinned: Value = serde_json::from_str(&read(at)).unwrap();
        assert_eq!(Some(pin), pinned["devDependencies"].get(name), "{name}");
    }
}

/// The lock was resolved from these pins and holds the binary package of each OS and
/// architecture Taji ships (macOS arm64, Linux x64, Windows x64): a lay takes this machine's.
#[test]
fn the_lock_holds_each_pin_for_every_platform_taji_ships() {
    let lock = read("engine/crates/taji-host/checkers/bun.lock");
    let pins = pins();
    for (name, binary) in [
        ("@biomejs/biome", "@biomejs/cli-"),
        ("typescript", "@typescript/typescript-"),
    ] {
        let pin = pins[name].as_str().unwrap();
        let platforms = ["darwin-arm64", "linux-x64", "win32-x64"].map(|p| format!("{binary}{p}"));
        for package in std::iter::once(name.to_owned()).chain(platforms) {
            let entry = format!("\"{package}\": [\"{package}@{pin}\"");
            assert!(lock.contains(&entry), "bun.lock lacks {entry}");
        }
    }
}
