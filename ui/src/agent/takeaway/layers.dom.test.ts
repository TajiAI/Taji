// The agent's surfaces stacked as their stylesheets set them: every card (the takeaway, its notes, the proposal) over every
// ring and connector, so none is drawn across a card's body; the voice dock over the cards.
import { registerDom } from "@taji/kit/test/dom";
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";

// The rise is under `prefers-reduced-motion: no-preference`.
registerDom(undefined, { device: { prefersReducedMotion: "no-preference" } });
for (const file of ["./takeaway.css", "./note.css", "./pointing.css", "../agent.css"]) {
  const style = document.head.appendChild(document.createElement("style"));
  style.textContent = readFileSync(new URL(file, import.meta.url), "utf8");
}
document.body.innerHTML = `
  <section class="ta" data-eid="agent.takeaway"></section><section class="ta ta-proposal"></section><div class="ta-note"></div>
  <div class="pt-wire"><svg></svg><i class="pt-spark"></i><i class="pt-dot"></i></div><div class="pt-ring"></div><div class="pt-glow"></div>
  <div class="vb-dock float"></div>`;
const z = (selector: string) => Number(getComputedStyle(document.querySelector(selector)!).zIndex);

test("every card stacks over every ring and connector", () => {
  const cards = [".ta", ".ta-proposal", ".ta-note"].map(z);
  const pointing = [".pt-wire svg", ".pt-spark", ".pt-dot", ".pt-ring", ".pt-glow"].map(z);
  for (const card of cards) for (const mark of pointing) expect(card).toBeGreaterThan(mark);
});

test("the voice dock stacks over the cards", () => {
  for (const card of [".ta", ".ta-note"]) expect(z(".vb-dock.float")).toBeGreaterThan(z(card));
});

test("the takeaway rises in as the proposal does", () => {
  // happy-dom computes the shorthand alone, not `animation-name`
  for (const card of [".ta:not(.ta-proposal)", ".ta-proposal"]) expect(getComputedStyle(document.querySelector(card)!).animation).toStartWith("ta-rise ");
});
