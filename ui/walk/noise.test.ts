import { describe, expect, test } from "bun:test";
import { NO_BLUETOOTH, policyNoise } from "./noise";

describe("policyNoise", () => {
  test("a browser without Web Bluetooth may say it does not know the feature", () => {
    expect(policyNoise("Error with Permissions-Policy header: Unrecognized feature: 'bluetooth'.", ["usb", "hid", "serial"])).toBe(true);
    expect(policyNoise(NO_BLUETOOTH, [])).toBe(true);
  });

  test("a browser that knows Web Bluetooth gets no excuse", () => {
    expect(policyNoise(NO_BLUETOOTH, ["bluetooth", "usb"])).toBe(false);
  });

  test("only bluetooth is excused", () => {
    expect(policyNoise("Error with Permissions-Policy header: Unrecognized feature: 'usb'.", [])).toBe(false);
  });

  test("a misspelled feature is never excused", () => {
    expect(policyNoise("Error with Permissions-Policy header: Unrecognized feature: 'blutooth'.", [])).toBe(false);
  });

  test("any other console text is the page's own", () => {
    expect(policyNoise("Refused to connect to 'https://example.com/' because it violates the Content Security Policy.", [])).toBe(false);
  });
});
