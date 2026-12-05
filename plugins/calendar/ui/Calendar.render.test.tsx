import { afterAll, beforeAll, expect, setSystemTime, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { install } from "@taji/plugin/test";
import Calendar from "./Calendar";

// Wednesday 2026-10-14 noon in New York: the week of 2026-10-12.
beforeAll(() => setSystemTime(new Date("2026-10-14T16:00:00Z")));
afterAll(() => setSystemTime());

const event = (title: string, date: string, time_utc: number) => ({ event: title, title, country: "US", date, time_utc, actual: "1", estimate: "2", prior: "3", unit: null, decimals: null, headline: true });

function shown(rows: ReturnType<typeof event>[] | null = [event("CPI", "2026-10-14", Date.parse("2026-10-14T12:30:00Z") / 1000), event("PPI", "2026-10-14", Date.parse("2026-10-14T12:45:00Z") / 1000)], zone = "America/New_York") {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "ui"], { display_tz: zone });
  if (rows) client.setQueryData(["read", `get/economic?from=2026-10-11&to=2026-10-19&countries=US`], { rows, providers: ["yahoo"] });
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Calendar chart={null} />
    </QueryClientProvider>,
  );
}

test("each day is a table: its name and the column heads over rows of one cell per column, an empty day's row too", () => {
  const html = shown();
  const days = html.split('role="table"').slice(1);
  expect(days).toHaveLength(7);
  expect(days[2]).toContain('aria-label="Wednesday, October 14"');
  for (const day of days) {
    const rows = day.split('role="row"').slice(1);
    const head = rows[0]!;
    // The day's name spans the three leading columns; the three figure columns carry their own heads.
    expect(head).toMatch(/role="columnheader"[^>]*aria-colspan="3"[^>]*>|aria-colspan="3"[^>]*role="columnheader"/);
    expect(head.match(/role="columnheader"/g)).toHaveLength(4);
    for (const row of rows.slice(1)) {
      const cells = row.match(/role="cell"/g)?.length ?? 0;
      expect(cells === 6 || /aria-colspan="6"/.test(row)).toBe(true);
    }
  }
  const wednesday = days[2]!.split('role="row"').slice(1);
  expect(wednesday).toHaveLength(3);
  for (const row of wednesday.slice(1)) expect(row.match(/role="cell"/g)).toHaveLength(6);
  expect(days[0]!.split('role="row"').slice(1)).toHaveLength(2);
});

test("the next release shows its Actual once the kernel carries one; Coming soon only while it has none", () => {
  const at = Date.parse("2026-10-14T18:00:00Z") / 1000;
  const html = shown([{ ...event("CPI", "2026-10-14", at), actual: "9.5" }, { ...event("PPI", "2026-10-14", at + 60), actual: null as unknown as string }]);
  expect(html).toContain("9.5");
  expect(html).not.toContain("Coming soon");
});

test("a week whose read is pending says Loading, not No events", () => {
  const html = shown(null);
  expect(html).toContain("Loading");
  expect(html).not.toContain("No events");
});

test("an answered empty week says No events", () => {
  const html = shown([]);
  expect(html).toContain("No events");
  expect(html).not.toContain("Loading");
});

test("the economic read starts a day early, so a zone east of New York keeps its Monday morning", () => {
  // Sunday 20:00 in New York is Monday 09:00 in Tokyo; the kernel's New York days put it before the week's Monday.
  const html = shown([event("Tokyo CPI", "2026-10-11", Date.parse("2026-10-12T00:00:00Z") / 1000)], "Asia/Tokyo");
  const monday = html.split('role="table"')[1]!;
  expect(monday).toContain('aria-label="Monday, October 12"');
  expect(monday).toContain("Tokyo CPI");
});
