import { expect, test } from "bun:test";
import { registerDom } from "../test/dom";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { useScoped } = await import("./scoped");

test("a value holds for its scope: another reads the initial at once, and coming back does not bring the old one", async () => {
  let set: (next: string | ((was: string) => string)) => void = () => {};
  const seen: string[] = [];
  const Probe = ({ scope }: { scope: string }) => {
    const [value, setValue] = useScoped(scope, "none");
    set = setValue;
    seen.push(`${scope}:${value}`);
    return null;
  };
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(<Probe scope="A" />));
  await act(async () => set("open"));
  await act(async () => set((was) => `${was}!`));
  expect(seen.at(-1)).toBe("A:open!");
  seen.length = 0;
  await act(async () => root.render(<Probe scope="B" />));
  expect(new Set(seen)).toEqual(new Set(["B:none"]));
  await act(async () => root.render(<Probe scope="A" />));
  expect(seen.at(-1)).toBe("A:none");
  await act(async () => root.unmount());
});
