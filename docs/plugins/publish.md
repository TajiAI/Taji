# Pack and install a plugin from a local signed registry

You pack a plugin into a registry you sign, point a kernel at it, install the plugin by its consent digest, then update and remove it. You need a checkout [built from source](../guide/install.md) with `cargo build -p taji-open` and the `.python` that `make setup` lays, which runs the plugin, and `jq`. Every command runs from the repository root, in one shell.

A [registry](../reference/glossary.md#signed-registry) is a directory you sign: `index.json`, its signature and one artifact per version. There is no hosted registry, so the directory is local and the setting that names it is a `file://` URL. The kernel checks the index's signature against its registry key before it reads a line of it. A release kernel holds no key and installs from no registry; a debug kernel reads the public key from `TAJI_REGISTRY_KEY` ([configuration](../reference/configuration.md#environment-variables)). Your own plugin takes the same steps as `pyecho`, the Python plugin below.

## 1. Stage a clean directory

`pack` builds nothing. It packs the directory as it stands, so build the program first and copy what ships into a new directory:

| In the directory | What pack does |
|---|---|
| `taji-plugin.toml`, the program `[process] run` names | Packs them. The program is the script, `pyecho.py` here, or a Rust plugin's built file (its `.exe` on Windows). |
| Every skill file `skill` names, indicator scripts, the Python `lock` | Packs them and signs their text into the index, because consent shows each whole. `pack` refuses skill files over 64 KiB together, and a `SKILL.md` that does not open with `---` frontmatter holding `name` (the plugin's id) and a `description` of 1,024 characters at most, or is 500 lines or more. |
| `ui/` | Packs only `index.js`, `index.css`, `.svg` and `.png` files and the renderer scripts and shaders your `[[ui.layers]]` name, from its top level. Run `bun run ui/pack.ts <dir>` first ([window reference](window.md#pack-serve-and-open)). |
| Anything else | Packs it, except `.venv` and `node_modules` at any depth. A `target/` that `plugin check` or `plugin dev` wrote is packed too, so stage a copy instead of packing your working directory. |

A symlink anywhere in the directory is refused.

```sh
W=$(mktemp -d); mkdir -p "$W/pyecho" "$W/registry"
cp plugins/pyecho/taji-plugin.toml plugins/pyecho/pyecho.py "$W/pyecho/"
```

## 2. Make a key and pack

`keygen` writes the private key to a file, mode `0600`, and never over one that exists. It prints the public key, 64 hex digits, alone on stdout. Keep the private key outside the registry directory. `pack` writes the artifact, adds its entry to `index.json` and signs the index again. `--publisher` is the name consent shows.

```sh
export TAJI_REGISTRY_KEY=$(target/debug/taji registry keygen "$W/registry.key")
target/debug/taji registry pack --registry "$W/registry" --key "$W/registry.key" --publisher "Me" "$W/pyecho"
```

You see one line, `packed pyecho 0.1.0` and the artifact's sha256. The registry holds `artifacts/pyecho-0.1.0.tar.gz`, `index.json` and `index.json.sig`.

- Packing an id and version already in the index repacks only from the same bytes under the same publisher. Anything else is refused: pack a higher `version`.
- The same tree packs to the same bytes on every OS, whatever mode its filesystem gives a file.

## 3. Boot a kernel that holds the key

Boot a headless kernel on throwaway state, in the shell that exported `TAJI_REGISTRY_KEY`. `TAJI_WIRE=0` takes a free port, and every request carries the token in `x-taji-token`:

```sh
mkdir -p "$W/state" "$W/store" "$W/home"
export TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_STATE_DIR=$W/state TAJI_STORE_DIR=$W/store TAJI_HOME=$W/home
TAJI_HEADLESS=1 TAJI_WIRE=0 target/debug/taji > "$W/boot.log" 2>&1 &
until [ -s "$W/state/wire-token" ] && curl -sf -o /dev/null -H "x-taji-token: $(cat "$W/state/wire-token")" "localhost:$(cat "$W/state/wire-port")/"; do sleep 1; done
PORT=$(cat "$W/state/wire-port"); TOKEN=$(cat "$W/state/wire-token")
get() { curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/$1"; echo; }
v() { curl -s -H "x-taji-token: $TOKEN" -H 'content-type: application/json' -X POST "localhost:$PORT/verb/$1" --data-binary "$2"; echo; }
```

## 4. Name the registry

Set `taji.plugins.registry` to the registry's absolute `file://` URL:

```sh
v ui/settings/set "{\"key\":\"taji.plugins.registry\",\"value\":\"file://$W/registry\"}"
```

You see the key and a `seq` number. Until you set it, `GET /read/plugins/index` answers `503 no_registry`.

## 5. Read the offer

`GET /read/plugins/index` verifies the signature and answers one offer per version in the index. Pyecho's has seven `lines`: its publisher, that it places no order, that it runs its own Python script, that it has no network, its one verb, that it may ask to buy data up to a budget you set, which starts at $0, and its one node. Each field of an offer:

| Field | It is |
|---|---|
| `lines` | What consent says, one sentence per grant. A manifest's own words come only after "it says:". |
| `added` | The lines the installed version lacks, every line when none is installed. |
| `digest` | The 64 hex digits that bind those lines to the artifact. Installing sends it back. |
| `refused` | What an install would refuse the offer with, `null` if nothing. |
| `installed` | The installed record of the plugin, `null` if none. |

```sh
D=$(get read/plugins/index | jq -r '.[] | select(.version == "0.1.0") | .digest'); echo "$D"
```

You see 64 hex digits. The whole answer:

```json file="examples/publish/offer.json" title="offer.json"
[
  {
    "id": "pyecho",
    "name": "Python echo",
    "description": null,
    "details_text": null,
    "version": "0.1.0",
    "publisher": "Me",
    "panes": [],
    "lines": [
      "Python echo (pyecho) 0.1.0, published by Me.",
      "Places no order through Taji: orders reach your accounts only by Taji's own order path, which an installed plugin cannot call.",
      "Runs its own Python script, pyecho.py, on Taji's Python, confined to its own folder.",
      "Has no network access.",
      "Adds the verb pyecho/say, your agent's tool pyecho_say for local, agent and page; it says: “Tell the pyecho plugin, a Python process, some text: it answers `{said}` (with `packaging`'s version where its lock carries it) and keeps it as its node `pyecho`.”",
      "Can ask for data purchases while its verbs run, up to a budget you set for it, which starts at $0.",
      "Adds the node pyecho; it says: “the last text the pyecho plugin was told”"
    ],
    "added": [
      "Python echo (pyecho) 0.1.0, published by Me.",
      "Places no order through Taji: orders reach your accounts only by Taji's own order path, which an installed plugin cannot call.",
      "Runs its own Python script, pyecho.py, on Taji's Python, confined to its own folder.",
      "Has no network access.",
      "Adds the verb pyecho/say, your agent's tool pyecho_say for local, agent and page; it says: “Tell the pyecho plugin, a Python process, some text: it answers `{said}` (with `packaging`'s version where its lock carries it) and keeps it as its node `pyecho`.”",
      "Can ask for data purchases while its verbs run, up to a budget you set for it, which starts at $0.",
      "Adds the node pyecho; it says: “the last text the pyecho plugin was told”"
    ],
    "digest": "214ef44c5f8108ca5d779287f614ceaa763173cfac2be8965322f93f74f2e634",
    "refused": null,
    "installed": null,
    "layers": []
  }
]
```

*Captured 2026-12-04 on a headless kernel holding a key made for it, `pyecho` packed into a local registry that key signs.*

The `agent` token cannot read the index (`403 scope`): the lines hold skill text nobody has agreed to.

## 6. Install

Send the digest as `consent`. Only the `local` token and a sheet's may install; the `agent` and `page` tokens get `403 scope`.

```sh
v plugins/install "{\"id\":\"pyecho\",\"version\":\"0.1.0\",\"consent\":\"$D\"}"
get read/plugins/index
v pyecho/say '{"text":"hello"}'
```

The install answers pyecho's `GET /read/plugins` row, with `"source":"installed"`, `"publisher":"Me"` and `"enabled":true`. Its `sandbox` is your OS's confinement: `seatbelt` on macOS, `bubblewrap` on Linux, `processcontainer` on Windows. Read the index again and the offer holds the installed record, and `refused` is the `installed` refusal a second install of it answers:

```json file="examples/publish/installed.json" title="installed.json"
[
  {
    "id": "pyecho",
    "name": "Python echo",
    "description": null,
    "details_text": null,
    "version": "0.1.0",
    "publisher": "Me",
    "panes": [],
    "lines": [
      "Python echo (pyecho) 0.1.0, published by Me.",
      "Places no order through Taji: orders reach your accounts only by Taji's own order path, which an installed plugin cannot call.",
      "Runs its own Python script, pyecho.py, on Taji's Python, confined to its own folder.",
      "Has no network access.",
      "Adds the verb pyecho/say, your agent's tool pyecho_say for local, agent and page; it says: “Tell the pyecho plugin, a Python process, some text: it answers `{said}` (with `packaging`'s version where its lock carries it) and keeps it as its node `pyecho`.”",
      "Can ask for data purchases while its verbs run, up to a budget you set for it, which starts at $0.",
      "Adds the node pyecho; it says: “the last text the pyecho plugin was told”"
    ],
    "added": [],
    "digest": "214ef44c5f8108ca5d779287f614ceaa763173cfac2be8965322f93f74f2e634",
    "refused": {
      "error": "installed",
      "reason": "Python echo 0.1.0 is installed"
    },
    "installed": {
      "version": "0.1.0",
      "publisher": "Me",
      "enabled": true
    },
    "layers": []
  }
]
```

Then the verb's answer:

```json file="examples/publish/say.json" title="say.json"
{
  "said": "hello"
}
```

- Taji unpacked the package into `<state dir>/plugins/pyecho/package-<12 hex>/`, started its process in the sandbox and recorded what you agreed to in `<state dir>/plugins.json`. A plugin with a `SKILL.md` also has it laid into the `taji` skill.
- Any other digest is `409 consent`, and its body holds the lines and the digest the offer wants.

## 7. Update, disable and remove

To update, pack a higher `version` into the same registry and install the new offer's digest. The index keeps every version, so select the new one:

```sh
sed 's/^version = "0.1.0"/version = "0.2.0"/' "$W/pyecho/taji-plugin.toml" > "$W/pyecho/next.toml" && mv "$W/pyecho/next.toml" "$W/pyecho/taji-plugin.toml"
target/debug/taji registry pack --registry "$W/registry" --key "$W/registry.key" --publisher "Me" "$W/pyecho"
D=$(get read/plugins/index | jq -r '.[] | select(.version == "0.2.0") | .digest')
v plugins/install "{\"id\":\"pyecho\",\"version\":\"0.2.0\",\"consent\":\"$D\"}"
```

The new offer's first line is `Updates Python echo from 0.1.0 to 0.2.0.`, and its `added` holds only the lines the old version lacks. It also lists each alert the update stops (one pinned to a script at the version it leaves) and each Desk whose own script of the same name the install takes over. The same id from another publisher is a different offer: `lines[0]` names both publishers, `added` is every line, and the plugin starts unlinked.

`plugins/disable`, `plugins/enable` and `plugins/uninstall` take the id:

```sh
v plugins/disable '{"id":"pyecho"}'
v plugins/enable '{"id":"pyecho"}'
v plugins/uninstall '{"id":"pyecho"}'
v ui/quit '{}'
```

- Disable stops the process and takes its verbs out of the registry; its row stays, `enabled` false with `reason` `disabled`.
- Enable checks the package against what you agreed to and starts it again. If the package changed on disk, it answers `409 consent`: install it again.
- Uninstall forgets the plugin's link, removes its record and deletes its files, its `data/` included whatever modes the plugin gave it; its row is gone. If its files cannot be deleted, it answers `500 io` and the row stays, `enabled` false, until an uninstall succeeds.

`engine/crates/taji/scripts/plugin_install_gate.sh` walks every step, with the `sheet` token and the consent page.

## If it fails

- **`503 no_registry`:** the setting is unset or is not an absolute `file://` directory, or the kernel holds no key. Export `TAJI_REGISTRY_KEY` before you start the kernel.
- **`502 signature`:** `index.json` changed after it was signed, or another key signed it. Pack again with the key whose public half the kernel holds.
- **`409 consent`:** the digest is not the offer's. An update's digest differs from the installed version's: read the index again.
- **`409 claim`:** the id belongs to this build, `TAJI_PLUGINS`, Taji's package or a first-party provider. Rename it.
- **`409 manifest`:** the offer's `refused` says which rule the package breaks.

The `plugins/install` row in the `//!` header of `engine/crates/taji/src/wire/mod.rs` lists every refusal.

## Next

- [The plugin platform](../architecture/plugins.md): the registry, the tiers and install, from the inside.
- [The manifest](manifest.md): every field a package's lines are derived from.
- [Build your first plugin](first-plugin.md): a plugin worth packing.
- [Configuration](../reference/configuration.md#environment-variables): `TAJI_REGISTRY_KEY` and every other variable.
