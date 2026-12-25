// The one pressed rule (base.css): each shared control takes a step the moment it is held, with no fade in.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { registerDom } from "./test/dom";

registerDom();

const css = readFileSync(`${import.meta.dir}/base.css`, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
/** The sheet's top-level rules on `:active`, that state a `data-held` here: happy-dom presses nothing. */
const held = [...css.matchAll(/([^{}]+:active[^{}]*)\{([^{}]*)\}/g)].map(([, selector, body]) => ({
  selector: selector!.trim().replaceAll(":active", "[data-held]").replaceAll("::after", ""),
  body: body!,
}));
const pressed = (html: string) => {
  document.body.innerHTML = html;
  const at = document.querySelector("[data-at]")!;
  return held.filter((rule) => at.matches(rule.selector)).map((rule) => rule.body);
};

test("an act, a select, a dock app, a ticket side and a catalog or watchlist row each step up at once under a press", () => {
  for (const html of [
    `<button class="act" data-at data-held></button>`,
    `<button class="act act--prominent" data-at data-held></button>`,
    `<button class="select" data-at data-held></button>`,
    `<button class="dock-app" data-at data-held></button>`,
    `<button class="tk-side buy" data-at data-held></button>`,
    `<div class="ix-row" data-at data-held></div>`,
    `<div class="wl-row" data-at data-held></div>`,
  ]) {
    const rules = pressed(html);
    expect([html, rules.length]).toEqual([html, 1]);
    expect(rules[0]).toContain("background-color:");
    expect(rules[0]).toContain("transition-duration:0s");
  }
});

test("a disabled control, and a row whose own button is pressed, do not", () => {
  for (const html of [
    `<button class="act" disabled data-at data-held></button>`,
    `<button class="select" data-disabled data-at data-held></button>`,
    `<div class="ix-row" aria-disabled="true" data-at data-held></div>`,
    `<div class="wl-row" data-at data-held><button data-held></button></div>`,
  ])
    expect([html, pressed(html)]).toEqual([html, []]);
});
