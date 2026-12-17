import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { chooseBook, useBookAccount, type AccountRow } from "./account";
import { withPending } from "./pending.fake";
import { setStage, useStage } from "./stage";
import { queryClient } from "./store";

function Shown() {
  return <>{`${useStage() ?? "unknown"} ${useBookAccount()?.id ?? "no book"}`}</>;
}

const row = (id: string, live: boolean) => ({ id, brokerage: "alpaca", live, bound: true, classes: ["equity"] }) as AccountRow;

/** The page over a kernel whose `ui` has answered `ui`, or not yet (undefined). */
function shown(ui?: object) {
  const client = new QueryClient();
  client.setQueryData(["read", "link"], { accounts: [row("alpaca_paper_0000107", false), row("alpaca_live_0000124", true)] });
  if (ui) client.setQueryData(["read", "ui"], ui);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Shown />
    </QueryClientProvider>,
  );
}

test("the stage is unknown, and no book is picked, until the kernel's ui answers", () => {
  expect(shown()).toBe("unknown no book");
  expect(shown({ stage: "live" })).toBe("live alpaca_live_0000124");
  expect(shown({ stage: "paper" })).toBe("paper alpaca_paper_0000107");
});

test("a failed ui read is asked again until it answers, so the stage is never left unknown on one lost answer", async () => {
  let asked = 0;
  const flaky = async () => {
    asked += 1;
    if (asked < 3) throw new Error("connection reset");
    return { stage: "live" };
  };
  const answer: unknown = await queryClient.fetchQuery({ queryKey: ["read", "ui"], queryFn: flaky });
  expect(answer).toEqual({ stage: "live" });
  expect(asked).toBe(3);
  queryClient.removeQueries({ queryKey: ["read", "ui"] });
});

test("setStage shows the stage before the kernel answers, and a refusal restores it", async () => {
  const stage = () => (queryClient.getQueryData(["read", "ui"]) as { stage: string }).stage;
  await withPending(async (answer) => {
    for (const status of [200, 409]) {
      queryClient.setQueryData(["read", "ui"], { stage: "paper" });
      const post = setStage("live");
      expect(stage()).toBe("live");
      await answer(status);
      const ok = await post;
      expect(ok).toBe(status === 200);
      expect(stage()).toBe(status === 200 ? "live" : "paper");
    }
  });
});

test("a pick in the other stage survives, and a refused ui/stage leaves both stage and pick unchanged", async () => {
  const accounts = [row("taji_sim", false), row("alpaca_paper_0000107", false), row("alpaca_live_0000124", true), row("schwab_live_0000125", true)];
  const renderShared = () =>
    renderToStaticMarkup(
      <QueryClientProvider client={queryClient}>
        <Shown />
      </QueryClientProvider>,
    );
  try {
    await withPending(async (answer) => {
      queryClient.setQueryData(["read", "link"], { accounts });
      queryClient.setQueryData(["read", "ui"], { stage: "paper" });
      chooseBook("taji_sim", "paper");
      expect(renderShared()).toBe("paper taji_sim");

      // Accepted switch to live + pick in live: survives across renders.
      const accepted = setStage("live").then((ok) => {
        if (ok) chooseBook("schwab_live_0000125", "live");
      });
      await answer(200);
      await accepted;
      expect(renderShared()).toBe("live schwab_live_0000125");
      expect(renderShared()).toBe("live schwab_live_0000125");

      // Back to paper with a paper pick, then a refused switch to live leaves stage paper and pick unchanged.
      queryClient.setQueryData(["read", "ui"], { stage: "paper" });
      chooseBook("taji_sim", "paper");
      const refused = setStage("live").then((ok) => {
        if (ok) chooseBook("schwab_live_0000125", "live");
      });
      await answer(409);
      await refused;
      expect(renderShared()).toBe("paper taji_sim");
    });
  } finally {
    chooseBook(null, "paper");
    chooseBook(null, "live");
  }
});
