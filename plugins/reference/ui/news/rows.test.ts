import { expect, test } from "bun:test";
import { tableFromIPC } from "apache-arrow";
import { fixtureRows, type Fixture } from "@taji/kit/test/fixture";
import { ROW_ARROWS, fixture } from "@taji/plugin/test";
import { rowsBodyOf } from "@taji/plugin";
import { ago, latestNews, storiesOf } from "@taji/kit/news/rows";
const newsFixture = fixture<Fixture>("wire/data-news.json");

const NOW = Date.UTC(2026, 9, 15, 18, 0);

test("the kernel's news rows map to stories, newest first: `published_utc` the time, `body` plain-text paragraphs else `summary`, `source` the provider", () => {
  const at = (ago: number) => NOW / 1000 - ago;
  const answer = {
    rows: [
      { id: "11", symbols: ["SPY", "QQQ"], knowable_utc: at(7200), published_utc: at(7200), headline: "Older", summary: "One.\n\nTwo.", body: null, author: "A. Writer", source: "benzinga" },
      { id: "12", symbols: ["SPY"], knowable_utc: at(60), published_utc: at(60), headline: "Newer", summary: "Teaser.", body: "Whole <y and y> text\n\nstory.", author: null, source: "benzinga" },
    ],
  };
  const news = storiesOf(answer);
  expect(news.map((one) => one.headline)).toEqual(["Newer", "Older"]);
  expect(news[0]).toMatchObject({ id: "12", at: (NOW / 1000 - 60) * 1000, author: null, body: ["Whole <y and y> text", "story."] });
  expect(news[1]).toMatchObject({ id: "11", symbols: ["SPY", "QQQ"], provider: "benzinga", author: "A. Writer", body: ["One.", "Two."] });
});

test("the wire fixture's news row reads as a story", () => {
  const answer = rowsBodyOf(tableFromIPC(ROW_ARROWS["get/news"]({ rows: fixtureRows(newsFixture) })));
  expect(storiesOf(answer)).toEqual([{ id: "1001", at: 1_791_462_600_000, symbols: ["SPY"], headline: "Example headline", provider: "example", by: "alpaca", author: "Example author", body: ["..."] }]);
});

test("a refusal, an empty answer or an unknown shape is no stories, never invented ones", () => {
  for (const answer of [null, { error: "not_served" }, { rows: [] }, { rows: [{ what: 1 }] }]) expect(storiesOf(answer)).toEqual([]);
});

test("a row's time reads in relative words", () => {
  expect(ago(NOW - 5 * 3_600_000, NOW)).toBe("5 hours ago");
  expect(ago(NOW - 26 * 3_600_000, NOW)).toBe("yesterday");
  expect(ago(NOW - 3 * 86_400_000, NOW)).toBe("3 days ago");
  expect(ago(Date.UTC(2026, 9, 1, 12), NOW)).toBe("Oct 1");
});

test("a latest-news read names the past week from its New York date, as a range read must", () => {
  // 00:30 UTC on the 16th is still the 15th in New York.
  const query = new URLSearchParams(latestNews("BRK.B", 50, Date.UTC(2026, 9, 16, 0, 30)));
  expect(Object.fromEntries(query)).toEqual({ symbols: "equity:BRK.B", from: "2026-10-08", limit: "50" });
});
