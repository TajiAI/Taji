// The sign-in's readers and the browser's discovery, off any browser or network: the live sign-in is the user's.
import { expect, test } from "bun:test";
import { browserPath, devToolsPort, deviceTokenOf, pairOf } from "./robinhood";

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

test("browserPath looks for Chrome, Edge, Chromium, Brave in that order per OS", () => {
  const only = (...paths: string[]) => (candidate: string) => paths.includes(candidate);
  const app = (name: string, dir = "/Applications") => `${dir}/${name}.app/Contents/MacOS/${name}`;
  const mac = { HOME: "/Users/you" };
  expect(browserPath("darwin", mac, () => true)).toBe(app("Google Chrome"));
  expect(browserPath("darwin", mac, only(app("Google Chrome", "/Users/you/Applications")))).toBe(app("Google Chrome", "/Users/you/Applications"));
  expect(browserPath("darwin", mac, only(app("Brave Browser"), app("Microsoft Edge")))).toBe(app("Microsoft Edge"));
  expect(browserPath("darwin", mac, only(app("Brave Browser"), app("Chromium")))).toBe(app("Chromium"));
  expect(browserPath("darwin", mac, only(app("Brave Browser")))).toBe(app("Brave Browser"));
  expect(browserPath("darwin", mac, () => false)).toBeNull();

  const linux = { PATH: "/usr/local/bin:/usr/bin" };
  expect(browserPath("linux", linux, () => true)).toBe("/usr/local/bin/google-chrome-stable");
  expect(browserPath("linux", linux, only("/usr/bin/google-chrome", "/usr/bin/chromium"))).toBe("/usr/bin/google-chrome");
  expect(browserPath("linux", linux, only("/usr/bin/brave-browser", "/usr/bin/microsoft-edge"))).toBe("/usr/bin/microsoft-edge");
  expect(browserPath("linux", linux, only("/usr/bin/brave-browser", "/usr/bin/chromium-browser"))).toBe("/usr/bin/chromium-browser");
  expect(browserPath("linux", linux, only("/usr/bin/brave-browser"))).toBe("/usr/bin/brave-browser");
  expect(browserPath("linux", linux, () => false)).toBeNull();

  const windows = { ProgramFiles: "C:\\Program Files", "ProgramFiles(x86)": "C:\\Program Files (x86)", LOCALAPPDATA: "C:\\Users\\you\\AppData\\Local" };
  expect(browserPath("win32", windows, () => true)).toBe("C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe");
  const local = "C:\\Users\\you\\AppData\\Local\\Google\\Chrome\\Application\\chrome.exe";
  expect(browserPath("win32", windows, only(local))).toBe(local);
  const edge = "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe";
  const brave = "C:\\Program Files\\BraveSoftware\\Brave-Browser\\Application\\brave.exe";
  expect(browserPath("win32", windows, only(brave, edge))).toBe(edge);
  expect(browserPath("win32", windows, only(brave))).toBe(brave);
  expect(browserPath("win32", {}, () => true)).toBeNull();
});
