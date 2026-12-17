import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { MarkChip } from "../book/mark";
import Table from "../table/Table";
import CountryFlag from "./CountryFlag";
import DelayedChip, { OffChip } from "./DelayedChip";

test("a chip with its word is named by the word; its dot alone is an image named by the words", () => {
  const late = { provider: "yahoo", delay_s: 600 };
  const whole = renderToStaticMarkup(<DelayedChip eid="d" delay={late} />);
  expect(whole).not.toContain("aria-label");
  expect(whole).toContain('data-tip="Delayed data: yahoo is 10 min delayed"');
  expect(whole).toContain('<span class="mk-chip" data-chip="delay" aria-hidden="true">D</span>· Delayed 10m');
  expect(renderToStaticMarkup(<DelayedChip eid="d" delay={late} short />)).toContain('role="img" aria-label="Delayed data: yahoo is 10 min delayed"');
  expect(renderToStaticMarkup(<DelayedChip eid="d" short />)).toContain('role="img" aria-label="Delayed data"');
  // A keyboard reaches the letter alone to show its tip; a tap shows it too. The word whole is no stop of its own.
  expect(renderToStaticMarkup(<DelayedChip eid="d" delay={late} short />)).toMatch(/data-tip-tap="true" role="img".* tabindex="0"/);
  expect(whole).not.toContain("tabindex");
  // Who, where no delay is stated.
  expect(renderToStaticMarkup(<DelayedChip eid="d" delay={{ provider: "yahoo", delay_s: null }} short />)).toContain('aria-label="Delayed data from yahoo"');
  // Late on some classes only: the chip names them, its tip says where.
  const some = renderToStaticMarkup(<DelayedChip eid="d" delay={late} on="Futures" />);
  expect(some).toContain('data-tip="Delayed data: yahoo is 10 min delayed on futures"');
  expect(some).toContain('<span class="mk-chip" data-chip="delay" aria-hidden="true">D</span>· Futures 10m');
  expect(renderToStaticMarkup(<OffChip eid="o" lapsed why="feed lapsed" />)).not.toContain("aria-label");
  expect(renderToStaticMarkup(<OffChip eid="o" lapsed why="feed lapsed" short />)).toContain('role="img" aria-label="Disconnected: feed lapsed"');
  expect(renderToStaticMarkup(<MarkChip note={{ chip: "delayed", letter: "D", words: "Delayed mark" }} />)).toContain('role="img" aria-label="Delayed mark"');
});

test("a flag with no art is an image only when it is named, else hidden beside the name it sits by", () => {
  expect(renderToStaticMarkup(<CountryFlag country="Atlantis" size={18} label="Atlantis" />)).toContain('role="img" aria-label="Atlantis"');
  const bare = renderToStaticMarkup(<CountryFlag country="Atlantis" size={18} />);
  expect(bare).toContain('aria-hidden="true"');
  expect(bare).not.toContain("role=");
});

test("a table's picked row is aria-current, not aria-selected, and the others carry neither", () => {
  const rows = [{ id: "a" }, { id: "b" }];
  const markup = renderToStaticMarkup(<Table columns={[{ id: "id", header: "Id", cell: ({ row }) => row.original.id }]} rows={rows} rowKey={(row) => row.id} selected="b" empty="None" />);
  expect(markup).not.toContain("aria-selected");
  expect(markup.match(/aria-current="true"/g)?.length).toBe(1);
  expect(markup).toMatch(/<tr[^>]*aria-current="true"[^>]*>(?:(?!<\/tr>).)*>b</);
});

test("a table's acting row is reached through a button in its first cell, never a bare focusable tr", () => {
  const rows = [{ id: "a", name: "Alpha" }];
  const columns = [
    { id: "id", header: "Id", cell: ({ row }: { row: { original: { id: string } } }) => row.original.id },
    { id: "name", header: "Name", cell: ({ row }: { row: { original: { name: string } } }) => row.original.name },
  ];
  const acting = renderToStaticMarkup(<Table columns={columns} rows={rows} rowKey={(row) => row.id} empty="None" onRow={() => {}} />);
  expect(acting).not.toContain("tabindex");
  expect(acting).toMatch(/<td[^>]*><button type="button" class="row-go">a<\/button><\/td><td[^>]*>Alpha<\/td>/);
  const inert = renderToStaticMarkup(<Table columns={columns} rows={rows} rowKey={(row) => row.id} empty="None" />);
  expect(inert).not.toContain("row-go");
});
