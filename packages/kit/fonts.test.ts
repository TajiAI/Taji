import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";

// A `font:` shorthand resets font-variant-numeric to normal, so a root that sets one (the Accounts page's among them)
// loses `body`'s tabular-nums; the face's own feature setting is the one a shorthand cannot reset.
test("Geist's face carries tabular figures, which no `font:` shorthand resets", () => {
  const css = readFileSync(new URL("./fonts.css", import.meta.url), "utf8");
  const geist = css.split("@font-face").find((face) => /font-family:\s*"Geist";/.test(face));
  expect(geist).toMatch(/font-feature-settings:\s*"tnum"/);
});

test("Latin Extended faces for Geist and Geist Mono carry a unicode-range and, for Geist, tabular figures", () => {
  const css = readFileSync(new URL("./fonts-ext.css", import.meta.url), "utf8");
  const faces = css.split("@font-face").slice(1);
  expect(faces.map((face) => /font-family:\s*"([^"]+)"/.exec(face)?.[1])).toEqual(["Geist", "Geist Mono"]);
  for (const face of faces) {
    expect(face).toMatch(/unicode-range:\s*U\+0100/);
    expect(face).toMatch(/-latin-ext-wght-normal\.woff2/);
  }
  expect(faces[0]).toMatch(/font-feature-settings:\s*"tnum"/);
});
