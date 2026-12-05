// A float's body and open motion, and the pop-out's rows (base.css).
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { registerDom } from "../test/dom";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: Float, grow, SHEET_GLASS } = await import("./Float");

test("a float and the link sheet rest at --float-body, the body tokens.test.ts holds: liquikit's frost scale divided out", async () => {
  document.documentElement.style.setProperty("--r-glass", "14px");
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(<Float />));
  const pane = host.querySelector<HTMLElement>(".float")!;
  expect(pane.style.getPropertyValue("--glass-pane-fill")).toBe("var(--float-body)");
  // glass-pane.tsx: the body is tintOpacity·(0.35 + 0.65·frost) at rest; the 14px material blurred 30px.
  expect(Number(pane.style.getPropertyValue("--glass-pane-fill-opacity")) * (0.35 + 0.65 * SHEET_GLASS.frost.get())).toBeCloseTo(1, 9);
  expect(SHEET_GLASS.tint).toBe("var(--float-body)");
  expect(14 * SHEET_GLASS.frost.get()).toBeCloseTo(30, 9);
  await act(async () => root.unmount());
  host.remove();
});

const box = (left: number, top: number, width: number, height: number) => () => ({ left, top, width, height, right: left + width, bottom: top + height }) as DOMRect;

test("a float's open motion is none under reduced motion: its parts are left at their end state", () => {
  const [glass, content, from] = [0, 1, 2].map(() => document.body.appendChild(document.createElement("div")));
  glass!.getBoundingClientRect = content!.getBoundingClientRect = box(100, 100, 400, 300);
  from!.getBoundingClientRect = box(560, 230, 36, 36);
  expect(grow([glass, content], from!, true)).toEqual([]);
  for (const part of [glass!, content!]) expect([part.style.transform, part.style.transformOrigin, part.style.opacity]).toEqual(["", "", ""]);
  const moving = grow([glass, content], from!, false);
  expect(moving).toHaveLength(2);
  // Grown out of the opener's centre, in each part's own box.
  for (const part of [glass!, content!]) expect(part.style.transformOrigin).toBe("478px 148px");
  for (const one of moving) one.stop();
});

const base = readFileSync(new URL("../base.css", import.meta.url), "utf8");
const body = (selector: string) => base.match(new RegExp(`(?:^|\\})\\s*${selector.replace(/[.*+?^${}()|[\]\\>]/g, "\\$&")}\\{([^}]*)\\}`, "m"))?.[1] ?? "";

test("a tb-menu row spans its menu: the menu and its content lay their rows in a column that stretches them", () => {
  // `.float` with it: liquikit's `.glass-pane` sets `display:inline-block`, which shrinks the rows to their words.
  expect(body(".tb-menu.float")).toMatch(/(?:^|;)display:flex;flex-direction:column(?:;|$)/);
  const content = body(".float>.glass-pane__content");
  expect(content).toMatch(/(?:^|;)display:inherit;flex-direction:inherit;/);
  expect(content).toMatch(/align-items:inherit/);
  expect(body(".tb-menu.float")).not.toMatch(/align-items/);
});
