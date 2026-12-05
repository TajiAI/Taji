import { expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { FuseV1Options } from "@electron/fuses";
import forge from "../forge.config";

const ROOT = join(import.meta.dirname, "../..");
const fuses = (forge.plugins[0] as unknown as { fusesConfig: Record<string, unknown> }).fusesConfig;
const info = forge.packagerConfig.extendInfo as Record<string, unknown>;
const download = (forge.packagerConfig as unknown as { download?: { checksums?: Record<string, string> } }).download;

test("every fuse Electron's wire holds is set, and a fuse added by a bump fails the build", () => {
  expect(fuses.strictlyRequireAllFuses).toBe(true);
  for (const name of Object.keys(FuseV1Options).filter((k) => Number.isNaN(Number(k)))) {
    expect(fuses[FuseV1Options[name as keyof typeof FuseV1Options]]).toBeBoolean();
  }
  expect(fuses[FuseV1Options.EnableCookieEncryption]).toBe(true);
});

test("the app's usage strings are Taji's own, never Electron's generic ones", () => {
  expect(info.NSMicrophoneUsageDescription).toMatch(/^Taji /);
  for (const key of ["NSAudioCaptureUsageDescription", "NSBluetoothAlwaysUsageDescription", "NSBluetoothPeripheralUsageDescription", "NSCameraUsageDescription"]) {
    expect(info[key]).toMatch(/^Taji /);
  }
});

test("Electron downloads verify against the lockfile-pinned electron/checksums.json", () => {
  const pkg = JSON.parse(readFileSync(join(ROOT, "window/package.json"), "utf8")) as {
    devDependencies: { electron: string };
  };
  const ver = pkg.devDependencies.electron;
  expect(download?.checksums).toBeDefined();
  expect(download?.checksums?.[`electron-v${ver}-win32-x64.zip`]).toMatch(/^[0-9a-f]{64}$/);
  expect(download?.checksums?.[`electron-v${ver}-darwin-arm64.zip`]).toMatch(/^[0-9a-f]{64}$/);
});

test("release build inputs are pinned across mise, stage.sh, package.sh, release.yml and app.md", () => {
  const mise = readFileSync(join(ROOT, ".mise.toml"), "utf8");
  expect(mise).toMatch(/^node = "\d+\.\d+\.\d+"/m);
  expect(mise).toMatch(/^go = "\d+\.\d+\.\d+"/m);
  expect(existsSync(join(ROOT, "mise.lock"))).toBe(true);

  const stage = readFileSync(join(ROOT, "engine/crates/taji/scripts/stage.sh"), "utf8");
  const cargoBuilds = stage.split("\n").filter((l) => /cargo (xwin |zig)?build\b/.test(l) && !l.trimStart().startsWith("#"));
  expect(cargoBuilds.length).toBeGreaterThanOrEqual(3);
  for (const line of cargoBuilds) {
    expect(line).toContain("--locked");
  }
  expect(stage).toContain("XWIN_SDK_VERSION");
  expect(stage).toContain("XWIN_CRT_VERSION");
  expect(stage).toContain("--compile-executable-path=");
  expect(stage).toMatch(/sha512-[A-Za-z0-9+/=]{80,}/);

  const pkgScript = readFileSync(join(ROOT, "engine/crates/taji/scripts/package.sh"), "utf8");
  expect(pkgScript).toContain("SOURCE_DATE_EPOCH");

  const release = readFileSync(join(ROOT, ".github/workflows/release.yml"), "utf8");
  expect(release).toContain("install_args: --locked");
  expect(release).toContain("XWIN_SDK_VERSION:");
  expect(release).toContain("XWIN_CRT_VERSION:");

  const appDoc = readFileSync(join(ROOT, "docs/guide/app.md"), "utf8");
  expect(appDoc).toMatch(/attested.+reproducible/i);
});
