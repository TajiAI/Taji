import { afterEach, expect, test } from "bun:test";
import { registerDom } from "../test/dom";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Tabs } = await import("@base-ui/react/tabs");
const { default: Segmented } = await import("./Segmented");
const { default: TabBar } = await import("./TabBar");

const roots: ReturnType<typeof createRoot>[] = [];
afterEach(async () => {
  for (const root of roots.splice(0)) await act(async () => root.unmount());
  document.body.replaceChildren();
});

async function mount(node: React.ReactNode) {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  roots.push(root);
  await act(async () => root.render(node));
  return { host, root };
}

test("Segmented exposes a named radiogroup, marks the checked option aria-checked, and fires onValueChange only for enabled options", async () => {
  const picks: string[] = [];
  const options = [
    { value: "a", label: "Alpha" },
    { value: "b", label: "Beta" },
    { value: "c", label: "Gamma", disabled: true },
  ];
  const { host, root } = await mount(
    <Segmented aria-label="View" eid="seg.test" options={options} value="a" onValueChange={(next) => picks.push(next)} />,
  );

  const group = host.querySelector('[role="radiogroup"]');
  expect(group?.getAttribute("aria-label")).toBe("View");
  expect(group?.getAttribute("data-eid")).toBe("seg.test");

  const radios = [...host.querySelectorAll<HTMLButtonElement>('[role="radio"]')];
  expect(radios.map((el) => el.textContent)).toEqual(["Alpha", "Beta", "Gamma"]);
  expect(radios.map((el) => el.getAttribute("aria-checked"))).toEqual(["true", "false", "false"]);
  expect(host.querySelector(".seg-bar")).not.toBeNull();

  await act(async () => {
    radios[1]!.click();
  });
  await act(async () => {
    radios[2]!.click();
  });
  expect(picks).toEqual(["b"]);

  await act(async () => root.render(<Segmented aria-label="View" eid="seg.test" options={options} value={null} onValueChange={(next) => picks.push(next)} />));
  expect(host.querySelector(".seg-bar")).toBeNull();
  expect(radios.map((el) => el.getAttribute("aria-checked"))).toEqual(["false", "false", "false"]);
});

test("TabBar exposes a named tablist and marks the picked tab aria-selected", async () => {
  const tabs = [
    { value: "one", name: "One", eid: "tab.one" },
    { value: "two", name: "Two", eid: "tab.two" },
  ];
  const { host } = await mount(
    <Tabs.Root value="two">
      <TabBar tabs={tabs} value="two" label="Sections" eid="tabs.test" />
    </Tabs.Root>,
  );

  const list = host.querySelector('[role="tablist"]');
  expect(list?.getAttribute("aria-label")).toBe("Sections");
  expect(list?.getAttribute("data-eid")).toBe("tabs.test");

  const buttons = [...host.querySelectorAll<HTMLButtonElement>('[role="tab"]')];
  expect(buttons.map((el) => el.dataset.eid)).toEqual(["tab.one", "tab.two"]);
  expect(buttons.map((el) => el.dataset.tab)).toEqual(["one", "two"]);
  expect(buttons.map((el) => el.getAttribute("aria-selected"))).toEqual(["false", "true"]);
  expect(host.querySelector(".seg-bar")).not.toBeNull();

});
