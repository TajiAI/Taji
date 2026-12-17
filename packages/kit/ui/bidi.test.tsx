import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { BidiNote, showBidi } from "./bidi";

test("every bidi control becomes a visible marker; other text, including Arabic and Hebrew, is untouched", () => {
  expect(showBidi("echo hi; ‮rtfel‬")).toBe("echo hi; ‹U+202E›rtfel‹U+202C›");
  for (const code of ["061C", "200E", "200F", "202A", "202B", "202C", "202D", "202E", "2066", "2067", "2068", "2069"]) {
    expect(showBidi(String.fromCodePoint(parseInt(code, 16)))).toBe(`‹U+${code}›`);
  }
  expect(showBidi("שלום مرحبا ls")).toBe("שלום مرحبا ls");
});

test("the note is drawn only when text carries a control", () => {
  expect(renderToStaticMarkup(<BidiNote text="ls -la" />)).toBe("");
  expect(renderToStaticMarkup(<BidiNote text={"a‮b"} className="why" />)).toContain('class="why"');
});
