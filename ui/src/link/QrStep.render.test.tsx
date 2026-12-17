import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import QrStep from "./QrStep";

const draw = (qr: string) => renderToStaticMarkup(<QrStep qr={qr} how="Scan this code with your phone." />);
const pathOf = (html: string) => html.match(/<path d="([^"]*)"/)?.[1] ?? "";

test("the step holds its line and one path of modules", () => {
  const html = draw("2@abc,def,ghi");
  expect(html).toContain('data-eid="link.sheet.how"');
  expect(html).toContain("Scan this code with your phone.");
  expect(html.match(/<path /g)?.length).toBe(1);
  expect(pathOf(html).length).toBeGreaterThan(0);
});

test("two payloads draw two different paths", () => {
  expect(pathOf(draw("2@abc,def,ghi"))).not.toBe(pathOf(draw("2@xyz,uvw,rst")));
});
