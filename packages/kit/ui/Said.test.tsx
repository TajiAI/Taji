import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { renderToStaticMarkup } from "react-dom/server";
import Said from "./Said";

test("Said stays mounted with role=status when empty and preserves className, tag and data attributes", () => {
  for (const empty of [null, undefined, false, ""]) {
    expect(renderToStaticMarkup(<Said className="tab-said" data-eid="tabs.said">{empty}</Said>)).toBe(
      '<span role="status" class="said-live tab-said" data-eid="tabs.said"></span>',
    );
  }
  expect(renderToStaticMarkup(<Said as="p" className="refusal lm-said">Denied</Said>)).toBe(
    '<p role="status" class="said-live refusal lm-said">Denied</p>',
  );
  expect(renderToStaticMarkup(<Said as="div" className="tk-note" data-tone="bad">Too large</Said>)).toBe(
    '<div role="status" class="said-live tk-note" data-tone="bad">Too large</div>',
  );
  expect(renderToStaticMarkup(<Said as="p" role="alert" className="cp-plan-error">Failed</Said>)).toBe(
    '<p role="alert" class="said-live cp-plan-error">Failed</p>',
  );
  expect(renderToStaticMarkup(<Said className="tab-said" said={{ text: "Denied", n: 2 }} />)).toBe(
    '<span role="status" class="said-live tab-said"><span>Denied</span></span>',
  );
});

test("said.css takes no room while empty without display:none or visibility:hidden", () => {
  const css = readFileSync(join(import.meta.dir, "said.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  expect(css).toContain(":empty");
  expect(css).toContain("position:absolute");
  expect(css).toContain("width:0");
  expect(css).toContain("height:0");
  expect(css).toContain("overflow:hidden");
  expect(css).not.toContain("display:none");
  expect(css).not.toContain("visibility:hidden");
});
