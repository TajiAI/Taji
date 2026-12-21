// The view parts: each stands with no props, a change's sign, and a control that says its value once, when let go.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { mountIn, press, registerDom } from "../../test/dom";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Card, Grid, NumberInput, Section, Slider, Stack, Stat, TakeawayRow } = await import("./index");
const { changeOf, numberText } = await import("./figure");
const { rangeWords } = await import("./NumberInput");

const inputOf = (host: HTMLElement) => host.querySelector("input")!;
const fire = (target: Element, ...events: Event[]) =>
  act(async () => {
    for (const event of events) target.dispatchEvent(event);
  });
/** What a browser does as the value moves: the value set past React's tracker, then `input`. */
const move = (input: HTMLInputElement, to: number | string) => {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, String(to));
  return fire(input, new Event("input", { bubbles: true }));
};
const up = (key: string) => new KeyboardEvent("keyup", { key, bubbles: true });
const pointer = (type: string) => new PointerEvent(type, { bubbles: true, pointerId: 1 });
const change = () => new Event("change", { bubbles: true });

test("every part stands with no props: a control is named, a stat without a value is a dash", async () => {
  const host = await mountIn(
    <>
      <Stack />
      <Grid />
      <Card />
      <Section />
      <Stat />
      <Slider />
      <NumberInput />
    </>,
  );
  expect(host.children).toHaveLength(7);
  expect(host.querySelector("header")).toBeNull();
  expect(host.querySelector(".vw-stat")!.textContent).toBe("Value—");
  for (const input of host.querySelectorAll("input")) expect(host.querySelector(`label[for="${input.id}"]`)!.textContent).toBe("Value");
});

test("a card is an article and a section a section, each named by its title", async () => {
  const host = await mountIn(
    <Card title="Risk" aside="Paper">
      <Section title="Greeks" />
    </Card>,
  );
  for (const [tag, title] of [["article", "Risk"], ["section", "Greeks"]] as const) {
    const part = host.querySelector(tag)!;
    expect(host.querySelector(`[id="${part.getAttribute("aria-labelledby")}"]`)!.textContent).toBe(title);
  }
});

test("a change is down on - and − alike, neutral at any zero, up otherwise", () => {
  const cases: [number | string, string, string][] = [
    [0, "0", "flat"],
    [-0, "0", "flat"],
    ["0.00%", "0.00%", "flat"],
    ["-0.00%", "0.00%", "flat"],
    ["−0.00", "0.00", "flat"],
    ["+0.00", "0.00", "flat"],
    [-1.25, "−1.25", "down"],
    ["-1.25%", "−1.25%", "down"],
    ["−1.25%", "−1.25%", "down"],
    ["-$96.00", "−$96.00", "down"],
    ["$-96.00", "$−96.00", "down"],
    ["-.5", "−.5", "down"],
    [0.4, "+0.4", "up"],
    ["0.05%", "+0.05%", "up"],
    ["+$1,612.30", "+$1,612.30", "up"],
    ["—", "—", "flat"],
    [Number.NaN, "—", "flat"],
  ];
  expect(cases.map(([delta]) => [delta, ...Object.values(changeOf(delta))])).toEqual(cases);
  expect([numberText(-1234.5), numberText(0.00014)]).toEqual(["−1,234.5", "0.00014"]);
});

test("a stat draws its unit, change, source and time, and a zero change still shows", async () => {
  const host = await mountIn(<Stat label="Delta" value={0} unit="sh" delta={0} source="IBKR" asOf="3:59 PM" />);
  expect(host.querySelector("dt")!.textContent).toBe("Delta");
  expect([...host.querySelectorAll("dd")].map((dd) => dd.textContent)).toEqual(["0sh", "0", "IBKR · 3:59 PM"]);
  expect(host.querySelector<HTMLElement>(".vw-stat-d")!.dataset.direction).toBe("flat");
});

test("a drag moves the slider's words and fill and says nothing until the release, then once", async () => {
  const said: number[] = [];
  const host = await mountIn(<Slider label="Days" unit="days" value={10} onCommit={(n) => said.push(n)} />);
  const input = inputOf(host);
  const captured: number[] = [];
  input.setPointerCapture = (id) => void captured.push(id);
  await fire(input, pointer("pointerdown"));
  for (const at of [20, 30, 40]) await move(input, at);
  expect(said).toEqual([]);
  expect(input.getAttribute("aria-valuetext")).toBe("40 days");
  expect(input.style.getPropertyValue("--control-value")).toBe("40");
  await fire(document.body, pointer("pointerup"));
  await fire(input, change());
  expect(said).toEqual([40]);
  // WebKit drops its own drag of a range whose pointer is captured.
  expect(captured).toEqual([]);
  await fire(input, new FocusEvent("focusout", { bubbles: true }));
  expect(said).toEqual([40]);
});

test("a held arrow key says one value, as it is let go; Enter says it at once", async () => {
  const said: number[] = [];
  const host = await mountIn(<Slider value={10} onCommit={(n) => said.push(n)} />);
  const input = inputOf(host);
  for (const at of [11, 12, 13]) {
    await press(input, "ArrowRight");
    await move(input, at);
    await fire(input, change());
  }
  expect(said).toEqual([]);
  await fire(input, up("ArrowRight"));
  expect(said).toEqual([13]);
  await move(input, 20);
  await press(input, "Enter");
  expect(said).toEqual([13, 20]);
});

test("a click or a leave that moves nothing says nothing, a value off the slider's range included", async () => {
  const said: number[] = [];
  const host = await mountIn(<Slider value={150} onCommit={(n) => said.push(n)} />);
  const input = inputOf(host);
  await fire(input, pointer("pointerup"), change(), new FocusEvent("focusout", { bubbles: true }));
  expect(said).toEqual([]);
});

test("the owner's new value moves the control, but not one under the hand; Escape takes the owner's", async () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const draw = (value: number) => act(async () => root.render(<Slider value={value} />));
  await draw(10);
  await draw(12);
  expect(inputOf(host).value).toBe("12");
  await move(inputOf(host), 30);
  await draw(14);
  expect(inputOf(host).value).toBe("30");
  await press(inputOf(host), "Escape");
  expect(inputOf(host).value).toBe("14");
  await act(async () => root.unmount());
});

test("a typed number is said on Enter or on leaving, never per digit", async () => {
  const said: number[] = [];
  const host = await mountIn(<NumberInput value={1} onCommit={(n) => said.push(n)} />);
  const input = inputOf(host);
  await move(input, "2");
  await fire(input, up("2"));
  await move(input, "25");
  expect(said).toEqual([]);
  await press(input, "Enter");
  await fire(input, change(), new FocusEvent("focusout", { bubbles: true }));
  expect(said).toEqual([25]);
  await move(input, "30");
  await fire(input, new FocusEvent("focusout", { bubbles: true }));
  expect(said).toEqual([25, 30]);
});

test("a number out of range or an empty field is refused in words and never said", async () => {
  const said: number[] = [];
  const host = await mountIn(<NumberInput value={5} min={1} max={10} onCommit={(n) => said.push(n)} />);
  const input = inputOf(host);
  const why = () => host.querySelector('[role="status"]')!.textContent;
  for (const bad of ["11", ""]) {
    await move(input, bad);
    await press(input, "Enter");
    expect([input.getAttribute("aria-invalid"), why()]).toEqual(["true", "Enter a number from 1 to 10."]);
  }
  expect(said).toEqual([]);
  await move(input, "7");
  await press(input, "Enter");
  expect([input.getAttribute("aria-invalid"), why(), said]).toEqual([null, "", [7]]);
  expect([rangeWords(), rangeWords(0), rangeWords(undefined, -2), rangeWords(1, 9, 2)]).toEqual([
    "Enter a number.",
    "Enter a number of 0 or more.",
    "Enter a number of −2 or less.",
    "Enter a number from 1 to 9, in steps of 2.",
  ]);
});

test("a takeaway row is anchored by its name alone, whatever else it is handed", async () => {
  const more = { "data-price": "101" };
  const host = await mountIn(
    <TakeawayRow row="NVDA" {...more}>
      NVDA
    </TakeawayRow>,
  );
  expect(host.innerHTML).toBe('<div class="vw-row" data-row="NVDA">NVDA</div>');
});

test("view.css: a card and a grid are containers, the slider fills to its value and rings on a keyboard's focus", () => {
  const css = readFileSync(join(import.meta.dir, "view.css"), "utf8");
  expect(css).toContain(":is(.vw-card,.vw-grid){container:vw / inline-size;width:100%}");
  expect(css).toMatch(/@container vw \(/);
  expect(css).toContain("var(--control-value)");
  expect(css).toMatch(/\.vw-range:focus-visible\{outline:3px solid var\(--focus-ring\)/);
});
