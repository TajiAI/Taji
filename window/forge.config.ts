// `Taji.app` and the Windows package: this window's build, with `stage.sh`'s tree in its resources (`bin/`, `skills/`,
// `digest`, `python/`, `bun/`, `plugins/`, `indicators/`, the notices, `commit`), at `TAJI_VERSION`; `engine/crates/taji/scripts/package.sh`
// stages, runs and images it. Forge leaves it unsigned: `package.sh <os> sign` signs it in a step that runs no package's code.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { FusesPlugin } from "@electron-forge/plugin-fuses";
import { FuseV1Options, FuseVersion } from "@electron/fuses";

const require = createRequire(import.meta.url);
const ROOT = join(import.meta.dirname, "..");
// The Windows package is built on a Mac or Linux, so the host's platform cannot pick the stage.
const STAGE = join(ROOT, "target/stage", process.env.TAJI_STAGE_OS ?? "mac");

export default {
  packagerConfig: {
    name: "Taji",
    appVersion: process.env.TAJI_VERSION,
    appBundleId: "is.taji.app",
    // Check every downloaded Electron zip against the lockfile-pinned package's checksums rather than remote SHASUMS256.txt.
    download: { checksums: require("electron/checksums.json") as Record<string, string> },
    // Extensionless: packager completes `.icns` on darwin and `.ico` on win32.
    icon: join(import.meta.dirname, "Taji"),
    win32metadata: { CompanyName: "Taji", ProductName: "Taji", FileDescription: "Taji" },
    // The native addon is unpacked so package.sh signs it.
    asar: { unpack: "*.node" },
    // Copied by basename into `Contents/Resources/`, where `taji::resources` finds the digest above `bin/`.
    extraResource: [
      ...["bin", "resources/skills", "resources/digest", "python", "bun", "plugins", "indicators"],
      ...["NOTICE", "LICENSE-APACHE", "THIRD_PARTY_NOTICES", "commit"],
      // Electron's, staged by `package.sh`; Windows' package holds them beside `Taji.exe` already.
      ...["LICENSE-ELECTRON", "LICENSES.chromium.html"],
    ]
      .map((path) => join(STAGE, path))
      .filter(existsSync),
    ignore: (path: string) =>
      !(
        path === "" ||
        path === "/package.json" ||
        path === "/Taji.ico" ||
        (["/dist", "/tray"].some((d) => path === d || path.startsWith(`${d}/`)) &&
          // A Mac Mach-O is dead weight in the Windows package.
          !(path === "/dist/haptic.node" && (process.env.TAJI_STAGE_OS ?? "mac") !== "mac"))
      ),
    extendInfo: {
      LSMinimumSystemVersion: "27.0",
      NSHighResolutionCapable: true,
      NSAppleEventsUsageDescription: "Taji sends your alerts and replies as texts to yourself through Messages.",
      NSMicrophoneUsageDescription: "Taji listens while voice is on, to hear what you tell your agent.",
      // Electron's generic strings for what Taji neither uses nor is entitled to (`package.sh`).
      NSAudioCaptureUsageDescription: "Taji does not capture system audio.",
      NSBluetoothAlwaysUsageDescription: "Taji does not use Bluetooth.",
      NSBluetoothPeripheralUsageDescription: "Taji does not use Bluetooth.",
      NSCameraUsageDescription: "Taji does not use the camera.",
    },
  },
  hooks: {
    // Electron's `app.getVersion()` reads the asar's package.json, written here before the asar is made.
    packageAfterCopy: async (_config: unknown, buildPath: string) => {
      const manifest = join(buildPath, "package.json");
      writeFileSync(
        manifest,
        `${JSON.stringify({ ...JSON.parse(readFileSync(manifest, "utf8")), version: process.env.TAJI_VERSION }, null, 2)}\n`,
      );
    },
  },
  plugins: [
    new FusesPlugin({
      version: FuseVersion.V1,
      // A fuse a bump adds fails the build until it is set here.
      strictlyRequireAllFuses: true,
      [FuseV1Options.RunAsNode]: false,
      [FuseV1Options.EnableCookieEncryption]: true,
      [FuseV1Options.EnableNodeOptionsEnvironmentVariable]: false,
      [FuseV1Options.EnableNodeCliInspectArguments]: false,
      [FuseV1Options.EnableEmbeddedAsarIntegrityValidation]: true,
      [FuseV1Options.OnlyLoadAppFromAsar]: true,
      [FuseV1Options.LoadBrowserProcessSpecificV8Snapshot]: false,
      [FuseV1Options.GrantFileProtocolExtraPrivileges]: false,
      [FuseV1Options.WasmTrapHandlers]: true,
    }),
  ],
};
