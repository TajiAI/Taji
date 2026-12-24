# Build and run Taji from source

You finish with Taji's kernel built from this checkout, running windowed or headless. You need macOS 27 or later on Apple Silicon, Linux (builds on Debian 13, where the sandbox suite passes; CI runs the workspace tests on Ubuntu 24.04, but no installed build has been walked there), or Windows 11 24H2, build 26100.9278 or later (x64); a network, since the build downloads dependencies and keyless data sources read the internet; and disk and time: a cold build takes minutes and `target/` passes 10 GB, and 67 GB after every check. To use the app instead, [install it](app.md). Run every command at the repository root, in Git Bash on Windows.

## Prerequisites

On Windows, do [Windows](#windows) first.

1. Install your platform's build tools, then `rustup`, `mise` and `uv`. `mise` and `rustup` fetch the pinned toolchain; `uv` lays Taji's Python in [Build](#build). Each installer's script asks you to follow its on-screen instructions.

   ```sh tab={"label":"macOS"}
   # macOS: the Command Line Tools, since `make dev` compiles the Touch ID helper with `xcrun swiftc`
   xcode-select --install
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   curl -fsSL https://mise.run | sh
   curl -LsSf https://astral.sh/uv/install.sh | sh
   ```

   ```sh tab={"label":"Linux"}
   # Linux (Debian, Ubuntu)
   sudo apt-get update && sudo apt-get install -y --no-install-recommends build-essential bubblewrap slirp4netns iptables iproute2 ca-certificates curl git python3 xz-utils unzip
   # The window's libraries
   sudo apt-get install -y --no-install-recommends xdg-utils libgtk-3-0t64 libnss3 libasound2t64 libgbm1 libxss1 libxtst6 libnotify4 libsecret-1-0 libdrm2 libatspi2.0-0t64 libuuid1
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   curl -fsSL https://mise.run | sh
   curl -LsSf https://astral.sh/uv/install.sh | sh
   ```

   ```powershell tab={"label":"Windows"}
   # Windows, in PowerShell
   winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
   winget install LLVM.LLVM
   winget install --id Git.Git -e
   winget install Rustlang.Rustup
   winget install jdx.mise
   winget install ezwinports.make
   winget install astral-sh.uv
   ```

   Open a new terminal (Git Bash on Windows) so the new tools are on `PATH`. mise must be 2026.11.15 or later, which reads `mise.lock`'s format; on Windows `winget upgrade jdx.mise` moves an older one.

2. Clone the repository and enter it.

   ```sh tab={"label":"macOS and Linux"}
   # macOS and Linux
   git clone https://github.com/TajiAI/Taji.git
   cd Taji
   ```

   ```sh tab={"label":"Windows"}
   # Windows, in Git Bash
   git config --global core.longpaths true
   git clone https://github.com/TajiAI/Taji.git
   cd Taji
   ```

   On macOS keep the checkout off an external drive, out of iCloud and out of `~/Documents`, `~/Desktop` and `~/Downloads`: a compiled-in plugin's helper starts with Taji's privacy permissions disclaimed ([P8](../architecture/constraints.md#p8-an-unconfined-helper-is-part-of-the-build)), so it asks for its own to read its program there, on a prompt no one sees, and the test starting it waits until it times out. Your terminal's Full Disk Access does not reach it; every other start, sandboxed or a debug build's `TAJI_UNSANDBOXED=1`, runs on the terminal's permissions.

3. Install the toolchain `.mise.toml` pins (Node, Go for the Tailscale sidecar, Bun and pnpm); `rustup` fetches the Rust `rust-toolchain.toml` pins at the first build. Without mise, install Rust, Go 1.27, Node 22.18 or later, pnpm 12 and Bun 1.4 yourself.

   ```sh tab={"label":"macOS"}
   # macOS (zsh); with Homebrew's mise: eval "$(mise activate zsh)"
   eval "$(~/.local/bin/mise activate zsh)"
   mise trust
   mise install
   ```

   ```sh tab={"label":"Linux"}
   # Linux (bash)
   eval "$(~/.local/bin/mise activate bash)"
   mise trust
   mise install
   ```

   ```sh tab={"label":"Windows"}
   # Windows (Git Bash)
   eval "$(mise activate bash)"
   mise trust
   mise install
   ```

## Build

1. Set up the checkout:

   ```sh
   make setup
   ```

   It adds Rust's `wasm32-unknown-unknown` target, from which the build lays `taji-rustc/` beside the kernel, the compiler a written indicator compiles with; it runs `pnpm install --frozen-lockfile`, unpacks Electron, installs the headless browser the gate scripts drive, and lays Taji's Python, Yahoo's and EDGAR's runtime, in `.python`. It ends with the interpreter `.python/python` (`python.exe` on Windows) in place.

2. Build the page, the window, the kernel and the sidecars the kernel spawns from its own directory, in this order: the kernel embeds the page, and a debug kernel spawns `window/`.

   ```sh tab={"label":"macOS"}
   # macOS
   pnpm --filter @taji/ui build
   pnpm --filter @taji/window build
   cargo build --locked -p taji-open
   make sidecar unlock
   ```

   ```sh tab={"label":"Linux"}
   # Linux
   pnpm --filter @taji/ui build
   pnpm --filter @taji/window build
   cargo build --locked -p taji-open
   make sidecar
   ```

   ```sh tab={"label":"Windows"}
   # Windows (Git Bash)
   pnpm --filter @taji/ui build
   pnpm --filter @taji/window build
   cargo build --locked -p taji-open
   make sidecar
   ```

   Cargo ends with `Finished`. The kernel is `target/debug/taji`, with `taji-tailscale` and `taji-robinhood-window` beside it (`.exe` on Windows), and `taji-unlock` on macOS, the Touch ID helper. A checkout kernel runs its Bun programs from `agent/` on the `bun` on your `PATH`: Bun's own binary, as step 3's `mise activate` puts it there, not a version manager's shim (mise's `shims/bun`), which the kernel refuses.

## Run

1. **With the window.** `make dev` runs the builds above, builds the four feature plugins (GEX, Order flow, Dark pool and Sector heatmap) into `target/bundled`, then opens Taji's window with them loaded, as the app loads them.

   ```sh
   make dev
   ```

   It returns once the window is open; Taji runs until you [quit it](#stop-and-reset).

   `FRESH=1 make dev` starts empty, with state, store and home under `target/fresh` on port 7790, and never attaches to a kernel on 7780; run again, it quits the one it started before. Stop that one with `TAJI_STATE_DIR=$PWD/target/fresh/state TAJI_WIRE=7790 target/debug/taji quit`: a bare `taji quit` stops the Taji on 7780.

2. **Headless**, the wire the only client. `TAJI_WIRE=0` takes a free port, which the kernel writes to `wire-port` in its state dir, just before its token:

   ```sh
   export TAJI_STATE_DIR=$(mktemp -d) TAJI_STORE_DIR=$(mktemp -d) TAJI_HOME=$(mktemp -d) TAJI_WIRE=0
   TAJI_HEADLESS=1 target/debug/taji &
   until [ -s "$TAJI_STATE_DIR/wire-token" ]; do sleep 1; done
   curl -H "x-taji-token: $(cat "$TAJI_STATE_DIR/wire-token")" "http://127.0.0.1:$(cat "$TAJI_STATE_DIR/wire-port")/read/desks"
   ```

   To load the feature plugins in a headless kernel, run `make bundled` first and start it with `TAJI_BUNDLED=$PWD/target/bundled` ([`TAJI_BUNDLED`](../reference/configuration.md#taji_bundled)); a bare `target/debug/taji` loads none. The kernel listens on `127.0.0.1` only. Each launch writes new tokens to the state dir, and every request carries `wire-token` as `x-taji-token` ([the wire](../reference/wire.md)). One kernel runs per state dir and store. The answer lists the desks of the empty state, one active:

```json file="examples/install/desks.json"
[
  {
    "active": true,
    "created_at": 1796398200,
    "id": "01a241ad-34c0-75ea-b767-427c00000002",
    "last_active": 1796398200,
    "name": null,
    "notes": 0
  }
]
```

*Captured 2026-12-04 on a keyless headless kernel.*

3. Stop it, with the same variables set: `target/debug/taji quit` prints `taji quit: stopped Taji on 127.0.0.1:<port>`.

## Upgrade

Stop Taji ([below](#stop-and-reset)), `git pull` and build again; the state dir is kept.

Before 1.0 an upgrade can change the store's layout: the next start keeps the older `taji.duckdb` beside the new one as `taji.duckdb.bad`, the quotes and prints you recorded in it, and rebuilds what you fetched from `pulls.db`. It refuses a store a newer Taji wrote: run that Taji, or rename the store dir's `taji.duckdb` to rebuild it. A damaged `taji.duckdb` or `catalog.db` is kept and rebuilt the same way, a second one as `<file>.bad-2`. Never `make reset` for this: it deletes the state, store and home. What a version may change: [Compatibility](../reference/compatibility.md).

## Stop and reset

- Stop one Taji: `target/debug/taji quit`. It reads `TAJI_WIRE` (unset: the state dir's `wire-port`, else 7780) and the state dir's token. `POST /verb/ui/quit` does the same. Holding exits, it refuses, naming them; `taji quit --yes` stops them too.
- Stop every running Taji: `make down`.
- Start over: `make reset` lists the state, store and home it would delete and stops there. With Taji stopped, `YES=1 make reset` deletes them and removes Taji's MCP server and skill from every agent it finds.

Unless `TAJI_STATE_DIR`, `TAJI_STORE_DIR` and `TAJI_HOME` name them, they are:

| | State | Store | Home |
|---|---|---|---|
| macOS | `~/Library/Application Support/Taji` | `~/.local/share/taji/store` | `~/.taji` |
| Linux | `~/.local/share/taji` | `~/.local/share/taji/store` | `~/.taji` |
| Windows | `%LOCALAPPDATA%\Taji` | `%LOCALAPPDATA%\Taji\store` | `%USERPROFILE%\.taji` |

On Linux an absolute `$XDG_DATA_HOME` replaces `~/.local/share`.

Compiled scripts are cached in `indicators/cache/` under the state folder. Deleting it costs the next boot a compile per script, but none for the bundled plugins' scripts: the package carries them compiled, in its own `indicators/`.

## Windows

1. Update Windows to 24H2 build 26100.9278 or later (`winver` shows it). Process plugins and the Python sources (Yahoo, EDGAR) need a sandbox that [KB5120998](https://support.microsoft.com/en-us/servicing/os/windows-11/2026/08/kb5120998-windows-11-24h2-25h2-update) rolls out gradually, so a machine at that build may lack it; once built, Yahoo's and EDGAR's `GET /read/plugins` rows reading `enabled: true` and `reason: null` show it, where a machine without it reads `no sandbox: …`.
2. The Visual Studio workload `Microsoft.VisualStudio.Workload.VCTools` (the MSVC x64 tools and a Windows 11 SDK) comes with the Build Tools command above. LLVM 21 or later needs `C:\Program Files\LLVM\bin` on `PATH`.
3. `rustup`'s default host is `x86_64-pc-windows-msvc`.

You do not need NASM, CMake or Developer Mode. Build and run as above. The kernel is `taji.exe` in `target/debug/`, with `taji-tailscale.exe` and `taji-robinhood-window.exe` beside it.

## Linux

- Process plugins and the Python sources (Yahoo, EDGAR) run only in the sandbox. [Security](../architecture/security.md) holds the sandbox suite's results.
- On Ubuntu, plugins and sources with network access (Yahoo, EDGAR), and a source build's window, start only once unprivileged user namespaces are allowed for unprofiled programs: `sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0`. This widens what every program on the machine may do; the `.deb` does not set it, and brings an AppArmor profile for its own window.
- The vault opens by backup password alone.
- Closing the window leaves Taji running. GNOME shows its tray item only with the AppIndicator extension; without it, `taji ui` reopens Taji and `taji quit` stops it. The installed app can also [start at login](app.md#open-at-login), with no window; a source build cannot.
- To run plugins you wrote unconfined, use a debug build with `TAJI_UNSANDBOXED=1`.

## If it fails

- **`command not found: bun`, `pnpm` or `go`, or `ERR_UNKNOWN_FILE_EXTENSION`.** This terminal has not run `mise activate`, or its Node is older than 22.18: run [Prerequisites](#prerequisites) step 3's first line in it.
- **`another Taji owns <dir>`, exit 0.** A kernel holds that state dir or store. Run `target/debug/taji quit` or `make down`, or give the second its own `TAJI_STATE_DIR` and `TAJI_STORE_DIR`.
- **`no sandbox: …` on every process plugin and Python source (Linux).** Bubblewrap, unprivileged user namespaces, `slirp4netns`, `iptables` or `ip` is missing or off, the message naming which. Nothing runs unconfined: fix the cause under [Linux](#linux).
- **`no sandbox: needs Windows' process isolation, …: run Windows Update` on every process plugin and Python source; the chart shows it for Yahoo's bars (Windows).** The build is below the floor or KB5120998's rollout has not reached it; nothing runs unconfined.
- **The linker is killed or the build runs out of memory.** Set `CARGO_BUILD_JOBS=2` (Linking with GNU ld is memory-hungry; this fits a 16 GB machine).

## Next

- [Quickstart](first-session.md): a first order on the simulated broker.
- [Connect your agent](agent.md): register Taji's MCP bridge from this checkout.
- [Configuration](../reference/configuration.md): every variable, setting and file.
