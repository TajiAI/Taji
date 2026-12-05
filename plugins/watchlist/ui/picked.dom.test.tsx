import { afterEach, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { answered, registerDom } from "@taji/kit/test/dom";
import { arrived, pick, usePicked } from "./picked";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");

const [ONE, TWO] = ["desk/d/chart/1", "desk/d/chart/2"];
const Probe = ({ chart }: { chart: string }) => <i data-eid="picked">{usePicked("d", chart) ?? "none"}</i>;

const roots: ReturnType<typeof createRoot>[] = [];
afterEach(async () => {
  await act(async () => {
    for (const root of roots.splice(0)) root.unmount();
    for (const chart of [ONE, TWO, null]) pick("d", chart, null, null);
  });
  document.body.innerHTML = "";
});

test("a pick ends when its chart shows another symbol, whichever chart the pane followed meanwhile", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  const view = (chart: string, symbol: string) => client.setQueryData(["read", `${chart}/view`], { symbol });
  view(ONE, "equity:AAPL");
  view(TWO, "equity:AAPL");
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  roots.push(root);
  // Each chart followed reads its view: its answer lands inside the act.
  const follow = async (chart: string) => {
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <Probe chart={chart} />
        </QueryClientProvider>,
      ),
    );
    await answered(client);
  };
  const read = () => host.querySelector('[data-eid="picked"]')?.textContent;

  await follow(ONE);
  await act(async () => pick("d", ONE, "equity:MSFT", "equity:AAPL"));
  await act(async () => view(ONE, "equity:MSFT"));
  expect(read()).toBe("equity:MSFT");

  // Chart 2 is followed while chart 1's symbol is set elsewhere (a linked chart's fan).
  await follow(TWO);
  expect(read()).toBe("none");
  await act(async () => view(ONE, "equity:TSLA"));
  await follow(ONE);
  expect(read()).toBe("none");
});

test("a pick the chart took ends when the chart goes back to the symbol it was picked over; a refused one holds", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  const view = (chart: string, symbol: string) => client.setQueryData(["read", `${chart}/view`], { symbol });
  view(ONE, "equity:AAPL");
  view(TWO, "equity:AAPL");
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  roots.push(root);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Probe chart={ONE} />
        <Probe chart={TWO} />
      </QueryClientProvider>,
    ),
  );
  const picks = () => [...host.querySelectorAll('[data-eid="picked"]')].map((node) => node.textContent);

  await act(async () => pick("d", ONE, "equity:MSFT", "equity:AAPL"));
  await act(async () => (arrived("d", ONE, "equity:MSFT"), view(ONE, "equity:MSFT")));
  // The query notifies on a timeout: wait it out inside act.
  await act(async () => (view(ONE, "equity:AAPL"), await new Promise((done) => setTimeout(done, 0))));
  expect(picks()[0]).toBe("none");

  // Refused: chart 2 stays on the symbol it was picked over, and the pick holds.
  await act(async () => pick("d", TWO, "equity:NVDA", "equity:AAPL"));
  expect(picks()[1]).toBe("equity:NVDA");
});
