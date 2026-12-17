// Positions and quotes reach a component when their hooks are built by the React Compiler: the compiler memoizes on
// what a callback reads, not on the list it declares.
import { transformAsync } from "@babel/core";
import { mountIn, registerDom, until } from "@taji/kit/test/dom";
import compiler from "babel-plugin-react-compiler";
import { plugin } from "bun";
import { beforeEach, expect, test } from "bun:test";
import { readFileSync } from "node:fs";

registerDom("http://localhost/app/");
const strip = new Bun.Transpiler({ loader: "ts" });
plugin({
  name: "react-compiler",
  setup(build) {
    build.onLoad({ filter: /packages\/plugin\/state\/(positions|quotes|keyed)\.ts$/ }, async ({ path }) => {
      const js = strip.transformSync(readFileSync(path, "utf8"));
      const out = await transformAsync(js, { filename: path, babelrc: false, configFile: false, plugins: [[compiler, { panicThreshold: "all_errors" }]] });
      return { contents: out!.code!, loader: "js" };
    });
  },
});

const { install, live, sent } = await import("../../packages/plugin/state/market.fake");
const { dayQuotesArrow } = await import("../../packages/plugin/test/data");
const { usePositions } = await import("../../packages/plugin/state/positions");
const { useQuotes } = await import("../../packages/plugin/state/quotes");
beforeEach(install);

test("a position's update after the first read reaches the component", async () => {
  const ACCT = "alpaca_paper_0000107";
  const Shown = () => <>{usePositions([ACCT])[0]?.rows[0]?.unrealized ?? "none"}</>;
  const host = await mountIn(<Shown />);
  await until(() => sent.some((one) => one.product === "positions"));
  const ask = sent.find((one) => one.product === "positions")!;
  const row = (unrealized: string) => ({ id: `${ACCT}/AAPL`, body: { account: ACCT, symbol: "AAPL", item: "equity:AAPL", net: "100", unrealized } });
  live().frame({ type: "rows", id: ask.id, view: "positions", rows: [row("312.00")] });
  await until(() => host.textContent === "312.00");
  expect(host.textContent).toBe("312.00");
  live().frame({ type: "rows", id: ask.id, view: "positions", rows: [row("315.50")] });
  await until(() => host.textContent === "315.50");
  expect(host.textContent).toBe("315.50");
});

test("a quote's tick after the first read reaches the component", async () => {
  const Shown = () => <>{useQuotes(["equity:AAPL"])[0]?.change ?? "none"}</>;
  const host = await mountIn(<Shown />);
  await until(() => sent.some((one) => one.product === "quotes"));
  const ask = sent.find((one) => one.product === "quotes")!;
  const day = (change: string) => ({ symbol: "equity:AAPL", last: "250", prev_close: "245", change, change_pct: "2", session: "regular", session_change: null, session_change_pct: null, next: null });
  live().frame({ type: "rows", id: ask.id, history: false }, dayQuotesArrow([day("4.33")]));
  await until(() => host.textContent === "4.33");
  expect(host.textContent).toBe("4.33");
  live().frame({ type: "rows", id: ask.id, history: false }, dayQuotesArrow([day("5.12")]));
  await until(() => host.textContent === "5.12");
  expect(host.textContent).toBe("5.12");
});
