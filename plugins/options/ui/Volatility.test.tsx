import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { surfacePath } from "@taji/kit/options/surface";
import Volatility, { Frame, Said, Smiles, smilesWords, termWords } from "./Volatility";

test("a plot is an image named by its curves, not hidden: each expiry's IV range, each tenor's IV", () => {
  const curves = [
    { expiry: "2026-12-18", root: "SPX", pts: [[5000, 0.2], [5100, 0.1534]] as const },
    { expiry: "2027-01-15", root: "SPXW", pts: [[5000, 0.22]] as const },
  ];
  expect(smilesWords(curves, "2026")).toBe("Implied volatility by strike: Dec 18 SPX, 15.34% to 20.00%; Jan 15, 2027 SPXW, 22.00% to 22.00%");
  expect(termWords([{ tenor: "1W", iv: "0.25" }, { tenor: "1M", iv: null }, { tenor: "3M", iv: "0.2" }])).toBe("ATM implied volatility by tenor: 1 week 25.00%, 1 month —, 3 months 20.00%");

  const markup = renderToStaticMarkup(
    <Frame eid="options.vol.smiles" label="Plot words" w={300} h={100} ys={[]} yText={String} xs={[]} tip={null} onMove={() => {}}>
      <polyline points="0,0 1,1" />
    </Frame>,
  );
  expect(markup).toContain('role="img"');
  expect(markup).toContain('aria-label="Plot words"');
  expect(markup).not.toContain("aria-hidden");
});

test("each smile's end is labelled with its expiry and root, so colour alone does not tell the curves apart", () => {
  const smile = (expiry: string, root: string) => ({ expiry, root, dte: 10, points: [["5000", "0.2"], ["5100", "0.15"]] as [string, string][] });
  const answer = { underlying: "SPX", provider: null, feed: null, spot: "5050", smiles: [smile("2099-12-18", "SPX"), smile("2099-12-18", "SPXW")], atm: [], tenors: [], volume: [] };
  const markup = renderToStaticMarkup(<Smiles answer={answer} order={["2099-12-18"]} w={400} />);
  expect(markup).toContain(">Dec 18, 2099 SPX</text>");
  expect(markup).toContain(">Dec 18, 2099 SPXW</text>");
});

test("a surface names its chain's provider, live or late, and its D where delayed", () => {
  const drawn = (feed: string | null) => renderToStaticMarkup(<Said answer={{ underlying: "SPY", provider: "one", feed, spot: "600", smiles: [], atm: [], tenors: [], volume: [] }} error={null} />);
  expect(drawn(null)).toBe('<span class="source-mark" data-eid="options.source">one</span>');
  expect(drawn("delayed")).toContain('data-tip="Delayed data from one"');
  expect(drawn("indicative")).toMatch(/options\.source">one<.*options\.indicative/);
});

test("the tab says it is reading, then in one sentence that no implied volatility came, with no empty chart", () => {
  const shown = (answer?: object) => {
    const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
    if (answer) client.setQueryData(["read", surfacePath("equity:SPY", [])], answer);
    return renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <Volatility underlying="equity:SPY" onUnderlying={() => {}} />
      </QueryClientProvider>,
    );
  };
  expect(shown()).toContain("Reading the volatility of SPY…");
  const none = shown({ underlying: "SPY", provider: "yahoo", feed: "delayed", spot: "600", smiles: [{ expiry: "2027-01-15", root: "SPY", dte: 24, points: [] }], atm: [], tenors: [{ tenor: "1M", iv: null }], volume: [] });
  expect(none).toContain("No implied volatility for SPY right now.");
  expect(none).not.toContain("ATM IV term structure");
  expect(none).not.toContain("Reading");
});
