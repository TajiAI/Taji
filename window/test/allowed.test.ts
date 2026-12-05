import { expect, test } from "bun:test";
import { formRows, granted, verdict } from "../src/allowed";

const ROWS = [
  { opens: ["signin.example.com"], sources: [["Docs", "https://docs.example.com/start"]] as [string, string][] },
  { sources: [] },
];

test("a host a served sign-in opens opens on any path, not as a prefix of another host", () => {
  expect(verdict("https://signin.example.com/authorize?x=1", ROWS)).toBe("open");
  expect(verdict("https://signin.example.com.evil.test/", ROWS)).toBe("ask");
});

test("a source a served form cites opens exactly as cited", () => {
  expect(verdict("https://docs.example.com/start", ROWS)).toBe("open");
  expect(verdict("https://docs.example.com/start.evil.test", ROWS)).toBe("ask");
});

test("any other https link asks", () => {
  expect(verdict("https://www.sec.gov/x", ROWS)).toBe("ask");
  expect(verdict("https://example.org/", [])).toBe("ask");
});

test("a link that is not https, carries credentials or does not parse is refused", () => {
  for (const to of ["http://x/", "http://signin.example.com/", "mailto:a@b", "file:///etc", "https://www.sec.gov@localhost/", "https://u:p@localhost/start", "not a url"])
    expect(typeof verdict(to, ROWS)).toBe("object");
});

test("an answer that is no forms list names no row", () => {
  expect(formRows({ error: "x" })).toEqual([]);
  expect(formRows(null)).toEqual([]);
  expect(formRows({ forms: [{ opens: [] }] })).toEqual([{ opens: [] }]);
});

test("the app is granted the microphone alone, no camera, and no other origin is granted anything", () => {
  expect(granted("media", true, ["audio"])).toBe(true);
  expect(granted("media", true, ["video"])).toBe(false);
  expect(granted("media", true, ["audio", "video"])).toBe(false);
  expect(granted("media", true, [])).toBe(false);
  expect(granted("media", true)).toBe(false);
  expect(granted("media", false, ["audio"])).toBe(false);
  expect(granted("fullscreen", true)).toBe(true);
  expect(granted("fullscreen", false)).toBe(false);
  expect(granted("geolocation", true)).toBe(false);
});
