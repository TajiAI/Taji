// The root boundary's screen: what failed, and the one act that recovers.
import { registerDom } from "@taji/kit/test/dom";
import { afterEach, expect, test } from "bun:test";

if (!("document" in globalThis)) registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: Failed, Reloadable } = await import("./failed");

let root: ReturnType<typeof createRoot> | null = null;
let host: HTMLElement | null = null;
afterEach(() => {
  act(() => root!.unmount());
  host?.remove();
});

test("the screen names the error and its act runs on a click", () => {
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  const ran: string[] = [];
  act(() => root!.render(<Failed error={new Error("a null price")} act={{ label: "Reopen Taji", run: () => ran.push("run") }} />));
  expect(host.querySelector('[role="alert"]')?.textContent).toContain("a null price");
  const button = host.querySelector("button") as HTMLButtonElement;
  expect(button.textContent).toBe("Reopen Taji");
  act(() => button.click());
  expect(ran).toEqual(["run"]);
});

test("a pane that throws draws the screen over it, and Reload pane mounts it afresh", () => {
  let bad = true;
  const Body = () => {
    if (bad) throw new Error("a pane's own");
    return <b>drawn</b>;
  };
  const real = console.error;
  console.error = () => {};
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  try {
    act(() => root!.render(<Reloadable><Body /></Reloadable>));
    expect(host.querySelector('[role="alert"]')?.textContent).toContain("This pane hit an error.");
    bad = false;
    act(() => (host!.querySelector("button") as HTMLButtonElement).click());
    expect(host.textContent).toBe("drawn");
  } finally {
    console.error = real;
  }
});
