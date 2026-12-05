import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { Plot } from "./Seasonals";

test("each year's line ends in its year, so colour alone does not tell the years apart", () => {
  const years = [
    { year: 2026, current: true as const, points: [[0.1, 0], [0.8, 25]] as [number, number][] },
    { year: 2025, points: [[0.1, 0], [0.9, -4]] as [number, number][] },
    { year: 2024, points: [[0.1, 0], [0.7, 6]] as [number, number][] },
  ];
  const markup = renderToStaticMarkup(<Plot years={years} />);
  for (const year of years) expect(markup).toContain(`data-year="${year.year}"`);
  expect(markup).toMatch(/data-year="2025"[^>]*>2025</);
});
