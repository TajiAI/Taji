import { registerDom } from "@taji/kit/test/dom";
import { describe, expect, test } from "bun:test";
import type { Hand } from "../link/flows";

registerDom();
const { renderToStaticMarkup } = await import("react-dom/server");
const { default: HandStrip } = await import("./HandStrip");

const STATES: [Hand["state"], string][] = [
  ["working", "Working"],
  ["asking", "Needs approval"],
  ["needs_you", "Waiting on you"],
  ["stopped", "Stopped"],
  ["failed", "Failed"],
  ["done", "Done"],
];

const hand = (state: Hand["state"], over: Partial<Hand> = {}): Hand => ({
  session: "s1",
  agent: "claude",
  name: "Claude Code",
  state,
  why: null,
  last: null,
  flow: null,
  ...over,
});

const draw = (one: Hand, size: "strip" | "row" | "chip") => {
  document.body.innerHTML = renderToStaticMarkup(<HandStrip hand={one} size={size} onChat={() => {}} />);
  return document.body;
};
const acts = (body: HTMLElement) => [...body.querySelectorAll("[data-eid^='hand.']")].map((one) => one.getAttribute("data-eid"));

describe("each state's label in each size", () => {
  for (const [state, label] of STATES) {
    test(state, () => {
      expect(draw(hand(state), "strip").querySelector("[role=status]")!.textContent).toBe(`Claude Code${label}`);
      expect(draw(hand(state), "row").textContent).toBe(`Claude Code · ${label}`);
      // The chip goes quiet on done: the mark and the name alone.
      expect(draw(hand(state), "chip").textContent).toBe(state === "done" ? "Claude Code" : `Claude Code${label}`);
    });
  }
});

test("only working draws the spin; every other state a dot", () => {
  for (const [state] of STATES) {
    const body = draw(hand(state), "strip");
    expect(body.querySelector(".spin") !== null).toBe(state === "working");
    expect(body.querySelector(".hand-dot") !== null).toBe(state !== "working");
  }
});

test("the strip's acts: Show chat where the chat has the answer, Take over with a flow, Stop while a turn runs", () => {
  const want: Record<Hand["state"], string[]> = {
    working: ["hand.stop"],
    asking: ["hand.chat", "hand.stop"],
    needs_you: ["hand.chat"],
    stopped: ["hand.chat"],
    failed: ["hand.chat"],
    done: [],
  };
  for (const [state] of STATES) {
    expect(acts(draw(hand(state), "strip"))).toEqual(want[state]);
    const held = acts(draw(hand(state, { flow: "discord" }), "strip"));
    expect(held).toEqual([...want[state].filter((one) => one === "hand.chat"), "hand.take", ...want[state].filter((one) => one === "hand.stop")]);
  }
  expect(acts(draw(hand("needs_you", { flow: "discord" }), "row"))).toEqual([]);
  expect(acts(draw(hand("working", { flow: "discord" }), "chip"))).toEqual([]);
});

test("asking offers Review first where the surface can open the corner tile; no other state does, nor a surface without one", () => {
  const drawn = (state: Hand["state"]) => {
    document.body.innerHTML = renderToStaticMarkup(<HandStrip hand={hand(state)} size="strip" onChat={() => {}} onReview={() => {}} />);
    return acts(document.body);
  };
  expect(drawn("asking")).toEqual(["hand.review", "hand.chat", "hand.stop"]);
  for (const [state] of STATES.filter(([state]) => state !== "asking")) expect(drawn(state)).not.toContain("hand.review");
  expect(acts(draw(hand("asking"), "strip"))).not.toContain("hand.review");
});

test("last is drawn but never inside the polite line", () => {
  const body = draw(hand("working", { last: { text: "Reading", at_utc: 1 } }), "strip");
  expect(body.querySelector(".hand-last")!.textContent).toBe("Reading");
  expect(body.querySelector("[role=status]")!.textContent).not.toContain("Reading");
});

test("asking, needs_you and failed draw their why whole on its own line after the acts; last stays its one line", () => {
  const last = { text: "Reading", at_utc: 1 };
  for (const [state] of STATES) {
    const body = draw(hand(state, { why: "The portal did not load.", last }), "strip");
    const why = body.querySelector(".hand-why");
    expect(why?.textContent ?? null).toBe(["asking", "needs_you", "failed"].includes(state) ? "The portal did not load." : null);
    if (why) expect(why.previousElementSibling!.className).toBe("hand-acts");
    expect(body.querySelector(".hand-last")!.textContent).toBe("Reading");
    expect(draw(hand(state), "strip").querySelector(".hand-why")).toBeNull();
  }
});

test("the strip is a group named Your agent; the row and chip are faces with no group or live line", () => {
  const strip = draw(hand("needs_you"), "strip").querySelector("[role=group]")!;
  expect(strip.getAttribute("aria-label")).toBe("Your agent");
  expect(strip.querySelector("[role=status]")).not.toBeNull();
  for (const size of ["row", "chip"] as const) {
    const body = draw(hand("needs_you"), size);
    expect(body.querySelector("[role=group],[role=status]")).toBeNull();
  }
});
