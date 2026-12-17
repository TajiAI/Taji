// The floating conversation's open motion, with motion allowed.
import { registerDom } from "@taji/kit/test/dom";
import { expect, test } from "bun:test";

registerDom("http://localhost/app/");
window.matchMedia = ((media: string) => ({ media, matches: false, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Card } = await import("./Agent");
const { keep } = await import("@taji/plugin");

const rect = (left: number, top: number, width: number, height: number) => ({ left, top, width, height, right: left + width, bottom: top + height, x: left, y: top, toJSON() {} }) as DOMRect;

test("the first float grows out of the composer's centre measured against its placed box, not the unplaced one", async () => {
  // Hiding on: the composer a gap over the foot, as the placed box below assumes.
  keep("taji.composer.hide", true);
  const chart = document.body.appendChild(document.createElement("div"));
  chart.className = "fr-center";
  chart.getBoundingClientRect = () => rect(256, 54, 1016, 770);
  const prompt = document.body.appendChild(document.createElement("div"));
  prompt.className = "prompt";
  prompt.getBoundingClientRect = () => rect(520, 740, 240, 90);
  // The DOM lays nothing out: a box is its inline place.
  HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
    return rect(parseFloat(this.style.left) || 0, parseFloat(this.style.top) || 0, parseFloat(this.style.width) || 0, parseFloat(this.style.height) || 0);
  };
  const computed = window.getComputedStyle;
  window.getComputedStyle = ((element: Element, pseudo?: string) => {
    const style = computed(element, pseudo);
    const read = style.getPropertyValue.bind(style);
    style.getPropertyValue = (name: string) => (name === "--frame-gap" ? "6px" : name === "--prompt-h" ? "90px" : read(name));
    return style;
  }) as typeof window.getComputedStyle;
  window.innerWidth = 1280;
  window.innerHeight = 832;
  const host = document.body.appendChild(document.createElement("div"));
  await act(async () => createRoot(host).render(<Card shown onKeyDown={() => {}}>{null}</Card>));
  const card = host.querySelector<HTMLElement>('[data-eid="agent"]')!;
  // Placed at 554, 162 (head.test.tsx); the composer's centre 640, 785.
  expect([card.style.left, card.style.top]).toEqual(["554px", "162px"]);
  expect(card.style.transformOrigin).toBe("86px 623px");
  expect(host.querySelector<HTMLElement>(".agent-glass")!.style.transformOrigin).toBe("86px 623px");
  keep("taji.composer.hide", null);
});
