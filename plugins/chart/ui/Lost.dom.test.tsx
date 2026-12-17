// A second GPU loss within 10 s of the last leaves the pane an alert with Retry, not a silently dead canvas.
import { expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Lost, useLoss } = await import("./Lost");

const at = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);

test("the first loss remounts; a second within 10 s shows the alert, and Retry remounts and clears it", async () => {
  let remounts = 0;
  let lose = () => {};
  function Pane() {
    const loss = useLoss(() => void remounts++);
    lose = loss.lost;
    return loss.dead ? h(Lost, { onRetry: loss.retry }) : null;
  }
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(Pane)));

  await act(async () => lose());
  expect(remounts).toBe(1);
  expect(at("pane.lost")).toBeNull();

  await act(async () => lose());
  expect(remounts).toBe(1);
  expect(at("pane.lost")?.getAttribute("role")).toBe("alert");

  await act(async () => at("pane.lost.retry")!.click());
  expect(remounts).toBe(2);
  expect(at("pane.lost")).toBeNull();

  // The retry is a fresh start: the next loss remounts again.
  await act(async () => lose());
  expect(remounts).toBe(3);
  await act(async () => root.unmount());
});
