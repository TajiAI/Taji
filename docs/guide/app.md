# Install Taji

You will have Taji running on your machine, installed from a signed release or built from source. Pick your route:

| | From a release | From source |
|---|---|---|
| macOS 27+, Apple Silicon | [Download `Taji-macos-arm64.dmg`](https://github.com/TajiAI/Taji/releases/latest/download/Taji-macos-arm64.dmg) | [Build from source](install.md) |
| Windows 11 24H2 build 26100.9278+ with KB5120998 for process plugins, x64 | [Download `Taji-windows-x64-setup.exe`](https://github.com/TajiAI/Taji/releases/latest/download/Taji-windows-x64-setup.exe) | [Build from source](install.md#windows) |
| Debian 13+ or Ubuntu 26.04+, x64 | [Download `Taji-linux-x64.deb`](https://github.com/TajiAI/Taji/releases/latest/download/Taji-linux-x64.deb) | [Build from source](install.md#linux) |

Every release and its notes are on [GitHub Releases](https://github.com/TajiAI/Taji/releases). The first run needs no account and no key: when Taji is open, go on to [Quickstart: your first session](first-session.md).

## From a release

### macOS

1. [Download `Taji-macos-arm64.dmg`](https://github.com/TajiAI/Taji/releases/latest/download/Taji-macos-arm64.dmg).
2. Open it and drag Taji onto Applications.
3. Open Taji from Applications. macOS asks you to confirm an app downloaded from the internet: choose Open. If it says it cannot verify Taji, stop and [verify the download](#verify-the-download).

### Windows

You need Windows 11 24H2, build 26100.9278 or later (`winver` shows it), with [KB5120998](https://support.microsoft.com/en-us/servicing/os/windows-11/2026/08/kb5120998-windows-11-24h2-25h2-update) installed. Without that update Taji runs, but refuses every process plugin and Python source: Yahoo's keyless data, EDGAR, GEX, Order flow and Dark pool are unavailable. Taji tells you on first run if the update is missing.

1. [Download `Taji-windows-x64-setup.exe`](https://github.com/TajiAI/Taji/releases/latest/download/Taji-windows-x64-setup.exe). If Edge says it isn't commonly downloaded, open **…** in the downloads panel, choose **Keep**, then **Show more** › **Keep anyway**.
2. Run it. If SmartScreen calls Taji an unrecognized app, choose **More info**, check the publisher against [step 5 of Verify the download](#verify-the-download), then **Run anyway**: a new signature has no reputation yet.
3. It installs for you alone in `%LOCALAPPDATA%\Programs\Taji`, needs no administrator, and opens Taji.

### Linux

You need Debian 13 or later, or Ubuntu 26.04 or later, on x64.

1. [Download `Taji-linux-x64.deb`](https://github.com/TajiAI/Taji/releases/latest/download/Taji-linux-x64.deb).
2. Install it: `sudo apt install ./Taji-linux-x64.deb`. It installs to `/opt/Taji`, puts `taji` on your `PATH`, adds Taji to the app menu and loads an AppArmor profile that lets the window's own sandbox start; it changes no system-wide setting.
3. Open Taji from the app menu.

Opened from the app menu, Taji runs every plugin and source. On Ubuntu, a kernel you start yourself from a terminal (`taji`, headless) runs outside the window's profile, where Ubuntu's AppArmor keeps the sandbox from giving a process a network of its own: there Yahoo's keyless data, EDGAR and any plugin that declares hosts are refused.

### Agent conversations in the window

Claude Code and Codex conversations in Taji's window need nothing installed: Taji downloads each one's adapter, with its own `claude` or `codex`, the first time you start it, and runs it on the Bun it ships. On Windows, Codex also needs Developer Mode, and Taji says where to turn it on. To connect an agent you run yourself, see [Connect your agent](agent.md).

## From source

Building from source works on every platform, other Linux distributions included. [Build from source](install.md) lists the toolchain for each platform; with it installed, at the repository root:

```sh
make setup
make dev
```

## Verify the download

Optional: these checks prove an installer is the release's own. Each release holds seven files: `taji-<version>.tar.gz` and its `.sig`, the `.dmg`, the `.exe`, the `.deb`, `SHA256SUMS` and `SHA256SUMS.sig`. Put the ones you downloaded in one folder.

1. Check the checksums list. `SHA256SUMS.sig` is signed with the release key, in a clone of this repository (or with `.github/allowed_signers` downloaded):

   ```sh tab={"label":"macOS and Linux"}
   # macOS and Linux
   ssh-keygen -Y verify -f .github/allowed_signers -I taji-release -n file -s SHA256SUMS.sig < SHA256SUMS
   ```

   ```powershell tab={"label":"Windows"}
   # Windows: PowerShell has no `<`
   cmd /c "ssh-keygen -Y verify -f .github/allowed_signers -I taji-release -n file -s SHA256SUMS.sig < SHA256SUMS"
   ```

2. Check each file against it, under the name the release gives it: rename a download your browser renamed.

   ```sh tab={"label":"macOS and Linux"}
   # macOS and Linux: fails on a file that is missing
   grep -F '  <file>' SHA256SUMS | shasum -a 256 -c -
   ```

   ```powershell tab={"label":"Windows"}
   # Windows: prints True when the hash matches that file's line in SHA256SUMS
   (Get-FileHash .\<file>).Hash -ieq (Select-String -SimpleMatch '  <file>' SHA256SUMS).Line.Split(' ')[0]
   ```

3. Check that the installer is the release's asset, which GitHub checks:

   ```sh
   gh release verify-asset v<version> <the installer> -R TajiAI/Taji
   ```

4. Check that GitHub built the installer from this repository's release workflow at the release's tag:

   ```sh
   gh attestation verify <the installer> -R TajiAI/Taji --signer-workflow TajiAI/Taji/.github/workflows/release.yml --source-ref refs/tags/v<version>
   ```

   Release installers are attested rather than byte-for-byte reproducible: verify this provenance attestation and the signatures above rather than comparing local rebuilds.

5. Check the installer's signer (the `.deb` has none: `apt` checks no signature on a file you download, so steps 1 to 4 are its check). On macOS, after installing, `codesign -dvv /Applications/Taji.app` names `Developer ID Application: Kevin Chun (GLN225WYE5)`, Team ID `GLN225WYE5`. On Windows, `Status` reads `Valid` and `SignerCertificate.Subject` names the publisher SmartScreen showed:

   ```sh tab={"label":"macOS"}
   # macOS
   codesign --verify --deep --strict --verbose=2 /Applications/Taji.app
   spctl -a -vv /Applications/Taji.app
   ```

   ```powershell tab={"label":"Windows"}
   # Windows
   Get-AuthenticodeSignature .\<the .exe you downloaded> | Format-List Status, SignerCertificate
   ```

6. Check the source tarball, in a clone of this repository:

   ```sh
   ssh-keygen -Y verify -f .github/allowed_signers -I taji-release -n file -s <tarball>.sig < <tarball>
   ```

## Update

At launch and once a day the app asks GitHub's latest-release API for this repository for the latest version. The ask is a bare GET that sends nothing about you, and it installs nothing.

1. Look at the top bar. When a newer release is out it shows `Taji <version> is out.`; install that release as above.
2. To turn the ask off, set `TAJI_NO_UPDATE_CHECK=1` when you start Taji from a terminal. For a Finder or Start-menu launch, quit Taji and set `"update_url": ""` in `settings.json` in the state dir [below](#find-your-data). If you edit `settings.json` by hand and it does not parse, the kernel moves it to `settings.json.bad` and starts with empty settings.
3. To go back, install an earlier patch of the same release (`0.5.1` over `0.5.2`): it starts on the state dir as it is. Taji refuses a state dir that a newer `<major>.<minor>` wrote, naming both versions.

The wire gives the same answer: `GET /read/update` is `{"version": "<x.y.z>"}` while a newer release exists, else `null`. A source build has no update page, so it answers `null`:

```json file="examples/app/update.json" title="update.json"
null
```

*Captured 2026-12-04 on a keyless headless kernel.*

Each launch records its version in `version` inside the state dir and refuses to start on a state dir stamped by a newer release.

## Open at login

Closing Taji's window leaves Taji running in the tray, or the menu bar on macOS: recording, alerts, held exits, the turns your agent is set to start and Remote Control go on. A restart of your computer stops them until you open Taji again. To have Taji start when you log in, turn on **Open Taji at login** in **Settings**. It is off until you do.

It starts with no window, only its tray or menu bar item; open the window from that item, or open Taji as you always do. On GNOME the item shows only with the AppIndicator extension, so open Taji from the app menu.

Your system's own list works too: turn Taji off in **System Settings** > **General** > **Login Items** on macOS or **Settings** > **Apps** > **Startup** on Windows, or delete `~/.config/autostart/taji.desktop` on Linux (under `$XDG_CONFIG_HOME` if you set it), and the switch in Taji is off the next time it opens.

## Find your data

| OS | State (vault, desks, settings, logs) |
|---|---|
| macOS | `~/Library/Application Support/Taji` |
| Linux | `~/.local/share/taji` |
| Windows | `%LOCALAPPDATA%\Taji` |

The market data store is `~/.local/share/taji/store` on macOS and Linux (an absolute `$XDG_DATA_HOME` replaces `~/.local/share` on Linux), and `%LOCALAPPDATA%\Taji\store` on Windows. Taji's home, `~/.taji` (`%USERPROFILE%\.taji` on Windows), holds what the app lays out at boot. [Configuration](../reference/configuration.md) lists the files.

## Uninstall

1. While Taji runs, sign out of Tailscale, unlink your channels and revoke each brokerage's grant for Taji: nothing runs after you uninstall, and what you granted stays granted at the other end. Unlinking a brokerage deletes its sealed credential here and asks the brokerage to revoke the sign-in where it offers that (TradeStation does, and ends every refresh token of that API key); where it does not, or Taji could not reach it, revoke the grant in the brokerage's own settings.
2. Quit Taji from its tray item, then stop a headless kernel an agent started:

   ```sh tab={"label":"macOS"}
   # macOS
   /Applications/Taji.app/Contents/Resources/bin/taji quit
   ```

   ```powershell tab={"label":"Windows"}
   # Windows
   & "$env:LOCALAPPDATA\Programs\Taji\resources\bin\taji.exe" quit
   ```

   ```sh tab={"label":"Linux"}
   # Linux
   taji quit
   ```

3. Remove it from your agent apps. Windows's uninstaller does this itself, so Windows needs no command:

   ```sh tab={"label":"macOS"}
   # macOS
   /Applications/Taji.app/Contents/Resources/bin/taji register remove
   ```

   ```sh tab={"label":"Linux"}
   # Linux
   taji register remove
   ```

4. On macOS, drag Taji from Applications to the Trash. On Windows, open Settings › Apps › Taji › Uninstall. On Linux, `sudo apt remove taji`.
5. To remove your data too, delete the state dir and the store in the table above, `~/.taji` and the `taji-agent` folder beside the state dir (`~/Library/Application Support/taji-agent` on macOS, `~/.local/share/taji-agent` on Linux, `%LOCALAPPDATA%\taji-agent` on Windows). They hold your vault and desks: nothing recovers them. On macOS, also delete the window's storage key from your login keychain: `security delete-generic-password -s "Taji Safe Storage"`. Claude Code keeps each Agent chat's session in its own `~/.claude`: delete it there if you want it gone.

## If it fails

- **macOS says it cannot verify Taji.** Stop and [verify the download](#verify-the-download): the checks say whether it is the release's.
- **`no sandbox: …` on Yahoo, EDGAR or a plugin that declares hosts (Linux).** The kernel was started from a terminal, outside the window's profile: open Taji from the app menu ([Linux](#linux)).
- **`no sandbox: needs Windows' process isolation, …: run Windows Update` on every process plugin and Python source (Windows).** The build is below 24H2 build 26100.9278 or KB5120998's rollout has not reached the machine. Run Windows Update; nothing runs unconfined meanwhile. Taji tells you on first run if the update is missing.

## Next

- [Quickstart: your first session](first-session.md) opens a chart and fills a simulated order.
- [Connect your agent](agent.md) registers Taji with your agent.
- [Build from source](install.md) covers every platform's toolchain.
