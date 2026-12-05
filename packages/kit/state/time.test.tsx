import { afterEach, expect, jest, setSystemTime, test } from "bun:test";
import { registerDom } from "../test/dom";

registerDom();

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { useNow } = await import("./time");

afterEach(() => {
  jest.useRealTimers();
  setSystemTime();
  document.body.innerHTML = "";
});

test("useNow re-reads Date.now on each periodMs tick without another re-render", async () => {
  const t0 = Date.parse("2026-10-05T14:00:00Z");
  jest.useFakeTimers();
  setSystemTime(new Date(t0));

  function Probe({ periodMs }: { periodMs: number }) {
    const now = useNow(periodMs);
    return <span>{now}</span>;
  }

  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(<Probe periodMs={15_000} />));
  expect(host.textContent).toBe(String(t0));

  await act(async () => jest.advanceTimersByTime(14_999));
  expect(host.textContent).toBe(String(t0));

  await act(async () => jest.advanceTimersByTime(1));
  expect(host.textContent).toBe(String(t0 + 15_000));

  await act(async () => root.unmount());
});
