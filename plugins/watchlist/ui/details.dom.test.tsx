import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { mountIn, registerDom } from "@taji/kit/test/dom";

registerDom();
// Every read stays in flight, the list's too.
globalThis.fetch = (() => new Promise(() => {})) as unknown as typeof fetch;
const { act } = await import("react");
const { default: Details } = await import("./Details");

test("on a chart symbol the list does not hold, before the list answers, the details render again without looping", async () => {
  const client = new QueryClient();
  const view = (timeframe: string) => client.setQueryData(["read", "desk/d/chart/1/view"], { symbol: "future:NQZ26", timeframe });
  view("1D");
  const host = await mountIn(
    <QueryClientProvider client={client}>
      <Details deskId="d" chart="desk/d/chart/1" />
    </QueryClientProvider>,
  );
  // Written inside the act: React Query hands the new view to its observers on a timer, which an event-loop turn before
  // the act opens would let fire outside it.
  await act(async () => {
    view("5m");
    await new Promise((turn) => setTimeout(turn, 0));
  });
  expect(host.querySelector(".dt-sym")?.textContent).toBe("NQZ26");
});
