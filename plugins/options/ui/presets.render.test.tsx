import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import BuilderPresets from "./BuilderPresets";

test("a strategy card draws its payoff's box only where the kernel priced one", () => {
  const preset = (id: string, payoff: unknown) => ({ id, name: id, group: "directional", outlook: "bullish", finder: true, legs: [], net: null, payoff, note: null });
  const presets = [preset("long_call", null), preset("long_put", { vertices: [["90", "-1"], ["110", "5"]] })];
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={new QueryClient()}>
      <BuilderPresets
        underlying="equity:SPY"
        read={{ data: { spot: "100", feed: null, presets } as never, error: null }}
        door={{ stage: "paper", account: "taji_sim", why: null, post: async () => null }}
        onBack={() => {}}
        onUnderlying={() => {}}
        onScratch={() => {}}
        onStaged={() => {}}
      />
    </QueryClientProvider>,
  );
  expect(markup.match(/data-eid="options.builder.card"/g)).toHaveLength(2);
  expect(markup.match(/ob-thumb-box/g)).toHaveLength(1);
  expect(markup.match(/<svg class="ob-thumb"/g)).toHaveLength(1);
});
