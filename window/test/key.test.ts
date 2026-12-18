import { expect, test } from "bun:test";
import { handOffEnv, handsOff, keyOf, parse, stampsShortcut, uiArgs } from "../src/key";

test("the key is one line of 64 lowercase hex, else none", () => {
  const key = "0123456789abcdef".repeat(4);
  expect(keyOf(`${key}\n`)).toBe(key);
  expect(keyOf(key)).toBe(key);
  for (const bad of ["", "\n", key.slice(1), `${key}0`, key.toUpperCase(), `${key}\n\n`, `${key}\nmore`, ` ${key}`, `${key}\r\n`]) {
    expect(keyOf(bad)).toBeUndefined();
  }
});

test("a packaged window opened the normal way hands off; one the kernel started, keyed or not, never does", () => {
  expect(handsOff(true, false, {})).toBe(true);
  expect(handsOff(true, true, {})).toBe(false);
  expect(handsOff(true, false, { TAJI_SPAWNED: "1" })).toBe(false);
  expect(handsOff(false, false, {})).toBe(false);
});

test("the kernel's mark is read once and removed, so nothing the window starts (an update's installer) inherits it", () => {
  const env: Record<string, string | undefined> = { HOME: "/h", TAJI_SPAWNED: "1" };
  expect(handsOff(true, false, env)).toBe(false);
  expect(env).toEqual({ HOME: "/h" });
});

test("the hand-off asks `taji ui` with this window's flags, never through TAJI_WINDOW or TAJI_UI_DIR", () => {
  const target = "019a1f3c-0000-7000-8000-000000000001/orb";
  expect(uiArgs({ gl: true, form: "sign", target })).toEqual(["--gl", "--form", "sign", "--target", target]);
  expect(uiArgs({})).toEqual([]);
  expect(uiArgs({ gl: "yes", form: 1, target: null })).toEqual([]);
  const env = handOffEnv({ HOME: "/h", TAJI_BIN: "/b/taji", TAJI_WINDOW: "/w", TAJI_UI_DIR: "/u" });
  expect(env).toEqual({ HOME: "/h", TAJI_BIN: "/b/taji" });
});

test("--background is carried to `taji ui` and back, at most once and never beside a form", () => {
  expect(parse(["--background"])).toEqual({ background: true, gl: false, keyed: false });
  expect(parse(["--keyed", "--background"])).toEqual({ background: true, gl: false, keyed: true });
  expect(parse([])).toEqual({ background: false, gl: false, keyed: false });
  expect(uiArgs({ background: true })).toEqual(["--background"]);
  expect(uiArgs({ background: "yes" })).toEqual([]);
  for (const bad of [["--background", "--background"], ["--background", "--form", "vault"], ["--login"]]) expect(parse(bad)).toBeUndefined();
});

test("a packaged window stamps the Start Menu shortcut unless its kernel runs on throwaway folders", () => {
  expect(stampsShortcut(true, { TAJI_STATE_DIR: "/s" })).toBe(true);
  expect(stampsShortcut(true, { TAJI_STATE_DIR: "/s", TAJI_THROWAWAY: "1" })).toBe(false);
  expect(stampsShortcut(false, {})).toBe(false);
});
