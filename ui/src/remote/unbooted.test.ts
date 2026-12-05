import { expect, test } from "bun:test";
import { unbooted, workerScript } from "./unbooted";

const at = (hostname: string, pathname = "/app/", hash = "") => unbooted({ hostname, pathname, hash });

test("a loopback host is the window's own page, whatever the address carries", () => {
  for (const host of ["localhost", "127.0.0.1", "[::1]"]) {
    expect(at(host)).toEqual({ page: "window" });
    expect(at(host, "/app/pair", "#pair=hjkmnpqr")).toEqual({ page: "window" });
  }
});

test("any other host is the phone's: the QR's code or the typed code's path pairs, anything else unlocks", () => {
  const host = "taji.tail-test.ts.net";
  expect(at(host, "/app/", "#pair=hjkmnpqr")).toEqual({ page: "pair", code: "hjkmnpqr" });
  expect(at(host, "/app/pair")).toEqual({ page: "pair", code: null });
  expect(at(host)).toEqual({ page: "unlock" });
});

test("the service worker's policy passes /app/sw.js alone", () => {
  expect(workerScript("/app/sw.js")).toBe("/app/sw.js");
  for (const url of ["/app/sw.js?x", "https://evil.example/app/sw.js", "/app/assets/sw.js", "data:text/javascript,1", ""]) {
    expect(() => workerScript(url)).toThrow();
  }
});
