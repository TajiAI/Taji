import { expect, test } from "bun:test";
import { act } from "react";
import { registerDom } from "@taji/kit/test/dom";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { install } from "@taji/plugin/test";
import { defaultMessage, type Watch } from "@taji/kit/chart/alerts";

if (!("document" in globalThis)) registerDom();
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
const { createRoot } = await import("react-dom/client");
const { default: AlertsPanel, Row, Tip } = await import("./AlertsPanel");

const WATCH: Watch = {
  id: "w1", symbol: "equity:AAPL", when: "crosses", price: 190, upper: null, trigger: "once", expires_utc: null, message: defaultMessage("equity:AAPL", "crosses", 190, null),
  name: null, notify: { toast: true, sound: false, sound_secs: 0, schedule: "24/7" }, state: "active", added_utc: 0, spot: null, source: "alpaca", refused: null, fires: [], fired: null,
};
const FIELDS = { name: true, message: true, logo: false, last: true } as never;

function render(node: React.ReactNode) {
  install();
  const client = new QueryClient();
  client.setQueryData(["read", "ui"], { display_tz: "America/New_York", stage: "paper" });
  return renderToStaticMarkup(<QueryClientProvider client={client}>{node}</QueryClientProvider>);
}

test("a row whose tooltip shows is described by it, and by nothing while it does not", () => {
  const row = (described: boolean) => <Row deskId="d" watch={WATCH} fields={FIELDS} lit={false} described={described} onClick={() => {}} onMenu={() => {}} onTip={() => {}} />;
  const tip = render(<Tip watch={WATCH} top={10} right={10} />);
  const id = /\sid="([^"]+)"[^>]*role="tooltip"/.exec(tip)?.[1];
  expect(id).toBeTruthy();
  expect(render(row(true))).toContain(`aria-describedby="${id}"`);
  expect(render(row(false))).not.toContain("aria-describedby");
});

test("Escape on a row whose tooltip shows closes it and goes no further; on one without, it passes", () => {
  install();
  const client = new QueryClient();
  client.setQueryData(["read", "ui"], { display_tz: "America/New_York", stage: "paper" });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const closed: unknown[] = [];
  let reached = 0;
  const show = (described: boolean) =>
    act(() =>
      root.render(
        <QueryClientProvider client={client}>
          <div onKeyDown={(event) => event.key === "Escape" && reached++}>
            <Row deskId="d" watch={WATCH} fields={FIELDS} lit={false} described={described} onClick={() => {}} onMenu={() => {}} onTip={(at) => closed.push(at)} />
          </div>
        </QueryClientProvider>,
      ),
    );
  const escape = () => act(() => void host.querySelector(".ap-row")!.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
  show(true);
  escape();
  expect(closed).toEqual([null]);
  expect(reached).toBe(0);
  show(false);
  escape();
  expect(closed).toEqual([null]);
  expect(reached).toBe(1);
  act(() => root.unmount());
  host.remove();
});

test("Alerts and Log are Tabs: the arrows move focus and show the tab, the Log's badge stays inside its tab and hidden", async () => {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", "ui"], { display_tz: "America/New_York", stage: "paper" });
  client.setQueryData(["read", "desk/d/watches"], [{ ...WATCH, fires: [{ at_utc: 1, price: 190, read: false }] }]);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <AlertsPanel deskId="d" chart={null} />
      </QueryClientProvider>,
    ),
  );
  expect(host.querySelector('[role="tablist"]')?.getAttribute("aria-label")).toBe("Alerts and log");
  const tabs = () => [...host.querySelectorAll<HTMLElement>('[role="tab"]')];
  const selected = () => tabs().map((one) => one.getAttribute("aria-selected"));
  expect(tabs().map((one) => one.dataset.eid)).toEqual(["alertspanel.tab.alerts", "alertspanel.tab.log"]);
  expect(selected()).toEqual(["true", "false"]);
  expect(tabs()[1]!.querySelector('[data-eid="alertspanel.tab.badge"]')?.getAttribute("aria-hidden")).toBe("true");
  await act(async () => tabs()[0]!.focus());
  await act(async () => void document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true, cancelable: true })));
  expect(document.activeElement).toBe(tabs()[1]!);
  expect(selected()).toEqual(["false", "true"]);
  await act(async () => root.unmount());
  host.remove();
});
