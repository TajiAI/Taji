import { expect, mock, test } from "bun:test";
import { registerDom } from "../test/dom";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const real = await import("@base-ui/react/select");
const RealRoot = real.Select.Root;
const seen: unknown[] = [];
mock.module("@base-ui/react/select", () => ({
  Select: { ...(real.Select as object), Root: (props: { items: unknown }) => (seen.push(props.items), <RealRoot {...(props as object)} />) },
}));
const { Dropdown } = await import("./Select");

test("a Dropdown rerendered with equal options hands Base UI the same items array", async () => {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const draw = (value: string) => root.render(<Dropdown value={value} options={[{ value: "a", label: "A" }, { value: "b", label: "B" }]} onValueChange={() => {}} />);
  await act(async () => draw("a"));
  await act(async () => draw("a"));
  await act(async () => draw("b"));
  expect(seen.length).toBeGreaterThanOrEqual(3);
  expect(new Set(seen).size).toBe(1);
  await act(async () => root.render(<Dropdown value="a" options={[{ value: "a", label: "A" }, { value: "c", label: "C" }]} onValueChange={() => {}} />));
  expect(new Set(seen).size).toBe(2);
});
