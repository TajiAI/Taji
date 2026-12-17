import { afterEach, expect, spyOn, test } from "bun:test";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parse } from "../src/key";
import { autostartFile, desktopEntry, launched, reconcile, reconciler, registration, starts } from "../src/login";

const dirs: string[] = [];
afterEach(() => {
  for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true });
});
const temp = () => {
  const dir = mkdtempSync(join(tmpdir(), "taji-login-"));
  dirs.push(dir);
  return dir;
};
const no = () => false;
const yes = () => true;

test("a login's launch opens no window: `--login`, or a Mac's login item, becomes `--background`", () => {
  expect(launched(["--login"], no)).toEqual(["--background"]);
  expect(launched(["--login"], yes)).toEqual(["--background"]);
  expect(launched([], yes)).toEqual(["--background"]);
  expect(launched(["--gl"], no)).toEqual(["--gl"]);
  // The kernel's own window says itself whether it is one.
  expect(launched(["--keyed"], yes)).toEqual(["--keyed"]);
  expect(launched(["--keyed", "--background"], yes)).toEqual(["--keyed", "--background"]);
  expect(parse(launched(["--login"], no))).toEqual({ background: true, gl: false, keyed: false });
});

test("the autostart file is in an absolute $XDG_CONFIG_HOME, else ~/.config", () => {
  // In this OS's separators: only Linux reads the file, but the rule holds on every OS.
  const fallback = join("/home/u", ".config", "autostart", "taji.desktop");
  expect(autostartFile({}, "/home/u")).toBe(fallback);
  expect(autostartFile({ XDG_CONFIG_HOME: "/cfg" }, "/home/u")).toBe(join("/cfg", "autostart", "taji.desktop"));
  for (const XDG_CONFIG_HOME of ["", "cfg"]) expect(autostartFile({ XDG_CONFIG_HOME }, "/home/u")).toBe(fallback);
});

test("the autostart file starts this program with --login, its path quoted and escaped", () => {
  expect(desktopEntry("/opt/Taji/Taji")).toBe('[Desktop Entry]\nType=Application\nName=Taji\nTryExec=/opt/Taji/Taji\nExec="/opt/Taji/Taji" --login\nIcon=taji\nTerminal=false\n');
  expect(desktopEntry("/a b/100%/$x")).toContain("\nTryExec=/a b/100%/$x\n");
  expect(desktopEntry("/a b/100%/$x")).toContain('Exec="/a b/100%%/\\\\$x" --login\n');
});

test("an autostart file marked Hidden=true starts nothing, as no file does", () => {
  expect(starts(null)).toBe(false);
  expect(starts(desktopEntry("/opt/Taji/Taji"))).toBe(true);
  expect(starts(`${desktopEntry("/opt/Taji/Taji")}Hidden=true\n`)).toBe(false);
  expect(starts(`${desktopEntry("/opt/Taji/Taji")}Hidden=false\n`)).toBe(true);
});

test("at the start the OS's state is kept; on a later change the setting is registered; alike, neither", () => {
  for (const on of [true, false]) {
    expect(reconcile(on, !on, false)).toBe("keep");
    expect(reconcile(on, !on, true)).toBe("register");
    expect([reconcile(on, on, false), reconcile(on, on, true)]).toEqual([null, null]);
  }
});

/** A kernel holding the setting, and an OS holding its registration. */
function pair(kept: boolean, registered: boolean) {
  const at = { kept, registered, down: false, waits: 0, back: Infinity };
  const run = reconciler(
    { state: () => at.registered, apply: (on) => void (at.registered = on) },
    {
      read: async () => {
        if (at.down) throw new Error("no answer");
        return at.kept;
      },
      write: async (on) => void (at.kept = on),
    },
    async () => {
      at.waits += 1;
      if (at.waits >= at.back) at.down = false;
    },
  );
  return { at, run };
}

test("turned off in the OS's settings, the switch is off at the next start; turned on in Taji after it, the OS has it", async () => {
  const { at, run } = pair(true, false);
  await run();
  expect(at).toMatchObject({ kept: false, registered: false });
  at.kept = true;
  await run();
  expect(at.registered).toBe(true);
  at.kept = false;
  await run();
  expect(at.registered).toBe(false);
});

test("a start whose read fails at first is tried again before a switch moved after it is heard", async () => {
  const { at, run } = pair(false, false);
  at.down = true;
  at.back = 2;
  await run();
  expect(at.waits).toBe(2);
  at.kept = true;
  await run();
  expect(at).toMatchObject({ kept: true, registered: true });
});

test("a start whose read failed is still the start at the next call", async () => {
  const said = spyOn(console, "error").mockImplementation(() => {});
  try {
    const { at, run } = pair(true, false);
    at.down = true;
    await run();
    expect(said).toHaveBeenCalledTimes(1);
    at.down = false;
    await run();
    expect(at).toMatchObject({ kept: false, registered: false });
  } finally {
    said.mockRestore();
  }
});

test("macOS registers the app's login item, Windows its Run value with --login", () => {
  const asked: unknown[] = [];
  const settings = { status: "requires-approval", executableWillLaunchAtLogin: true };
  const app = {
    getLoginItemSettings: (options?: unknown) => (asked.push(options), settings),
    setLoginItemSettings: (options: unknown) => void asked.push(options),
  } as unknown as Parameters<typeof registration>[0];
  const mac = registration(app, "darwin", "/x", "/nowhere");
  // Waiting for the user's yes in System Settings, it does not open yet.
  expect(mac.state()).toBe(false);
  settings.status = "enabled";
  expect(mac.state()).toBe(true);
  asked.length = 0;
  mac.apply(true);
  const windows = registration(app, "win32", "/x", "/nowhere");
  expect(windows.state()).toBe(true);
  windows.apply(false);
  expect(asked).toEqual([{ openAtLogin: true }, { args: ["--login"] }, { openAtLogin: false, args: ["--login"] }]);
});

test("Linux writes the autostart file, making its directory, and deletes it; a file the desktop hid is off and rewritten", () => {
  const file = join(temp(), "config", "autostart", "taji.desktop");
  const os = registration({} as Parameters<typeof registration>[0], "linux", "/opt/Taji/Taji", file);
  expect(os.state()).toBe(false);
  os.apply(false);
  os.apply(true);
  expect(os.state()).toBe(true);
  expect(readFileSync(file, "utf8")).toBe(desktopEntry("/opt/Taji/Taji"));
  writeFileSync(file, `${desktopEntry("/opt/Taji/Taji")}Hidden=true\n`);
  expect(os.state()).toBe(false);
  os.apply(true);
  expect(os.state()).toBe(true);
  os.apply(false);
  expect(existsSync(file)).toBe(false);
});
