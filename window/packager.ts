// `Taji.app` and the Windows and Linux packages: this window's build, with `stage.sh`'s tree in its resources (`bin/`,
// `skills/`, `digest`, `python/`, `bun/`, `plugins/`, `indicators/`, the notices, `commit`), at `TAJI_VERSION`.
//   node window/packager.ts [--platform darwin|linux|win32] [--arch arm64|x64]   → window/out/Taji-<platform>-<arch>
// Each defaults to the host's. `engine/crates/taji/scripts/package.sh` stages, runs and images it. It is left unsigned:
// `package.sh <os> sign` signs it in a step that runs no package's code.
import { existsSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { type FuseConfig, FuseV1Options, FuseVersion, flipFuses } from "@electron/fuses";
import { type Options, packager } from "@electron/packager";

const require = createRequire(import.meta.url);
const ROOT = join(import.meta.dirname, "..");
// The Windows package is built on a Mac or Linux, so the host's platform cannot pick the stage.
const STAGE = join(ROOT, "target/stage", process.env.TAJI_STAGE_OS ?? "mac");

export const fuses = {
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
} satisfies FuseConfig;

export const options = {
  dir: import.meta.dirname,
  out: join(import.meta.dirname, "out"),
  overwrite: true,
  // Else packager warns that `Taji.icon`, which there is not, was skipped for `Taji.icns`.
  quiet: true,
  name: "Taji",
  // Written to the asar's package.json too, which Electron's `app.getVersion()` reads.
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
  afterCopy: [
    async ({ buildPath, platform, arch }) => {
      // `buildPath` is the resources' `app/`; packager has not renamed the binary yet.
      const binary = { darwin: "MacOS/Electron", win32: "electron.exe" }[platform as string] ?? "electron";
      // Apple silicon runs no binary whose signature the flip broke.
      const resetAdHocDarwinSignature = platform === "darwin" && arch === "arm64";
      await flipFuses(join(buildPath, "../..", binary), { ...fuses, resetAdHocDarwinSignature });
    },
  ],
} satisfies Options;

if (process.argv[1] === import.meta.filename) {
  const { platform, arch } = parseArgs({ options: { platform: { type: "string" }, arch: { type: "string" } } }).values;
  // packager refuses a name it does not know.
  await packager({ ...options, platform: platform as Options["platform"], arch: arch as Options["arch"] });
}
