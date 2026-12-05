import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { type RowsBody, Refused } from "@taji/plugin";
import { Rows, type Answer } from "./shell";

const HEAD = <table data-eid="head" />;

const shown = (answer: Answer, head?: typeof HEAD) =>
  renderToStaticMarkup(
    <QueryClientProvider client={new QueryClient()}>
      <Rows<{ n: number }> answer={answer} label="Insider trades" product="insider_trades" none="None filed." head={head}>
        {(rows) => <ol data-eid="rows">{rows.map((row) => <li key={row.n}>{row.n}</li>)}</ol>}
      </Rows>
    </QueryClientProvider>,
  );

const body = (rows: { n: number }[]): RowsBody => ({ rows, provider: null, lapsed: null, lost: 0 });

test("while its read is unanswered Rows draws the head it was given, and nothing without one", () => {
  const pending = { data: undefined, pending: true, error: null };
  expect(shown(pending, HEAD)).toBe('<table data-eid="head"></table>');
  expect(shown(pending)).toBe("");
});

test("refused, Rows says so in the head's place; answered, its none or its rows", () => {
  const refused = shown({ data: undefined, pending: false, error: new Refused("get/insider_trades", 501, { error: "not_served", reason: "alpaca: reads no filings" }) }, HEAD);
  expect(refused).toContain("Insider trades is not served by your linked providers");
  expect(refused).not.toContain('data-eid="head"');
  expect(shown({ data: body([]), pending: false, error: null }, HEAD)).toContain("None filed.");
  const rows = shown({ data: body([{ n: 1 }]), pending: false, error: null }, HEAD);
  expect(rows).toContain('data-eid="rows"');
  expect(rows).not.toContain('data-eid="head"');
});
