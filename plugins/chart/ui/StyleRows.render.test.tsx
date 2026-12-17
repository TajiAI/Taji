import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { VisibilityRows } from "./StyleRows";

test("an indicator's Visibility tab keeps Seconds off, saying it is not built, and Ticks off for want of tick data", () => {
  const html = renderToStaticMarkup(<VisibilityRows style={{}} onStyle={() => {}} onCommit={() => {}} />);
  const label = (name: string) => new RegExp(`<label[^>]*data-disabled="true"[^>]*data-tip="([^"]*)"[^>]*>(?:(?!</label>).)*<span>${name}</span>`).exec(html)?.[1];
  expect(label("Seconds")).toBe("Seconds visibility is not built");
  expect(label("Ticks")).toBe("Needs tick data");
});
