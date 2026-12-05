import { expect, test } from "bun:test";
import { notifyManager, QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { mountIn, registerDom } from "@taji/kit/test/dom";

registerDom();
// Every read stays in flight, the list's too.
globalThis.fetch = (() => new Promise(() => {})) as unknown as typeof fetch;
// React Query hands observers each change on a timer, and a change can start reads that notify on another: delivered
// at once, every update lands inside the act that caused it.
notifyManager.setScheduler((notify) => notify());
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
  await act(async () => view("5m"));
  expect(host.querySelector(".dt-sym")?.textContent).toBe("NQZ26");
});
