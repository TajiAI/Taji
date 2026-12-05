// The sign-in's readers and Chrome's discovery, off any browser or network: the live sign-in is the user's.
import { expect, test } from "bun:test";
import { chromePath, devToolsPort, deviceTokenOf, pairOf } from "./robinhood";

test("deviceTokenOf reads the JSON and the form spelling, else null", () => {
  expect(deviceTokenOf(JSON.stringify({ device_token: "dev-json", grant_type: "password" }))).toBe("dev-json");
  expect(deviceTokenOf("grant_type=password&device_token=dev-form")).toBe("dev-form");
  expect(deviceTokenOf(JSON.stringify({ grant_type: "password" }))).toBeNull();
  expect(deviceTokenOf("grant_type=password")).toBeNull();
  expect(deviceTokenOf("")).toBeNull();
  expect(deviceTokenOf(null)).toBeNull();
});

test("pairOf takes the device from the request, else the response, and never half a pair", () => {
  expect(pairOf({ refresh_token: "r", device_token: "from-response" }, "from-request")).toEqual({ key: "r", secret: "from-request" });
  expect(pairOf({ refresh_token: "r", device_token: "from-response" }, "")).toEqual({ key: "r", secret: "from-response" });
  expect(pairOf({ mfa_required: true }, "from-request")).toBeNull();
  expect(pairOf({ refresh_token: "" }, "from-request")).toBeNull();
  expect(pairOf({ refresh_token: "r" }, "")).toBeNull();
  expect(pairOf(null, "from-request")).toBeNull();
});

test("devToolsPort reads the first line as the port", () => {
  expect(devToolsPort("53117\n/devtools/browser/abc-def\n")).toBe(53117);
  expect(devToolsPort("")).toBeNull();
  expect(devToolsPort("\n/devtools/browser/abc")).toBeNull();
});

test("chromePath picks the first present candidate per OS", () => {
  const only = (path: string) => (candidate: string) => candidate === path;
  const macSystem = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
  const macUser = "/Users/you/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
  const mac = { HOME: "/Users/you" };
  expect(chromePath("darwin", mac, () => true)).toBe(macSystem);
  expect(chromePath("darwin", mac, only(macUser))).toBe(macUser);
  expect(chromePath("darwin", mac, () => false)).toBeNull();

  const linux = { PATH: "/usr/local/bin:/usr/bin" };
  expect(chromePath("linux", linux, () => true)).toBe("/usr/local/bin/google-chrome-stable");
  expect(chromePath("linux", linux, only("/usr/bin/google-chrome"))).toBe("/usr/bin/google-chrome");
  expect(chromePath("linux", linux, () => false)).toBeNull();

  const windows = { ProgramFiles: "C:\\Program Files", "ProgramFiles(x86)": "C:\\Program Files (x86)", LOCALAPPDATA: "C:\\Users\\you\\AppData\\Local" };
  expect(chromePath("win32", windows, () => true)).toBe("C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe");
  const local = "C:\\Users\\you\\AppData\\Local\\Google\\Chrome\\Application\\chrome.exe";
  expect(chromePath("win32", windows, only(local))).toBe(local);
  expect(chromePath("win32", {}, () => true)).toBeNull();
});
