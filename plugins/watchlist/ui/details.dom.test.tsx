import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { holdWire, mountIn, registerDom, until } from "@taji/kit/test/dom";

registerDom();
// Every read stays in flight, the list's too.
holdWire();
const { act } = await import("react");
const { default: Details } = await import("./Details");
const { Refused } = await import("@taji/plugin");

test("on a chart symbol the list does not hold, before the list answers, the details render again without looping", async () => {
  const client = new QueryClient();
  const view = (timeframe: string) => client.setQueryData(["read", "desk/d/chart/1/view"], { symbol: "future:NQZ26", timeframe });
  view("1D");
  const host = await mountIn(
    <QueryClientProvider client={client}>
      <Details deskId="d" chart="desk/d/chart/1" />
    </QueryClientProvider>,
  );
  // Written inside the act: React Query hands the new view to its observers on a timer, which firing outside it would
  // draw outside the act.
  await act(async () => view("5m"));
  await until(() => true);
  expect(host.querySelector(".dt-sym")?.textContent).toBe("NQZ26");
});

test("a symbol no linked source states anything of says so in place of an empty pane", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", "desk/d/chart/1/view"], { symbol: "future:ZZZ99", timeframe: "1D" });
  const missing = new Refused("get/details", 501, { error: "not_served", reason: "yahoo: states no future details" });
  const host = await mountIn(
    <QueryClientProvider client={client}>
      <Details deskId="d" chart="desk/d/chart/1" />
    </QueryClientProvider>,
  );
  expect(host.querySelector('[data-eid="details.none"]')).toBeNull();
  const read = client.getQueryCache().findAll().find((one) => JSON.stringify(one.queryKey).includes("details"))!;
  await act(async () => read.setState({ status: "error", error: missing, fetchStatus: "idle" }));
  await until(() => host.querySelector('[data-eid="details.none"]') !== null);
  expect(host.querySelector('[data-eid="details.none"]')!.textContent).toBe("No linked source has anything on ZZZ99.");
});
