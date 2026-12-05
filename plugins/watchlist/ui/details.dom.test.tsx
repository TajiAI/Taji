import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { mountIn, registerDom, until } from "@taji/kit/test/dom";

registerDom();
// Every read stays in flight, the list's too.
globalThis.fetch = (() => new Promise(() => {})) as unknown as typeof fetch;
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
  view("5m");
  // React Query hands the new view to its observers on a timer: its render lands inside act here.
  await until(() => true);
  expect(host.querySelector(".dt-sym")?.textContent).toBe("NQZ26");
});
