import { readFileSync } from "node:fs";
import { expect, test } from "bun:test";
import { Refused } from "@taji/plugin";
import { fixture } from "@taji/plugin/test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { setProviders } from "@taji/kit/link/forms";
import { renderToStaticMarkup } from "react-dom/server";
import type { Distribution, Edge, Near, Spec, StudyCard, StudyRun } from "@taji/kit/state/study";
import Card, { cardProps } from "./Card";
import Caveats from "./Caveats";
import { ABOVE, STATED, UNDER } from "./card.fake";
import DistributionFigure, { counted, signed, tails } from "./Distribution";
import { Like, Similar, levelWord } from "./Near";
import Odds, { pill, sameHorizon } from "./Odds";
import { pct } from "./Paths";

/** The card over a kernel whose study, layout and plugins rows stand as given; a server render runs no effect, so an unseeded read stays pending. */
function shown(props: unknown, seeded: Record<string, unknown> = {}, chart: string | null = null) {
  const client = new QueryClient();
  for (const [path, body] of Object.entries(seeded)) client.setQueryData(["read", path], body);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Card deskId="d" chart={chart} place="d/7" paneId={7} props={props} active maximized={false} onMaximize={null} linked={chart !== null} />
    </QueryClientProvider>,
  );
}

// JSON imports widen string literals, so the fixture is held to the route's type by the kernel's own test.
const DESK = fixture<StudyRun & { spec: Spec }>("wire/desk-study.json");
const study = (run: StudyRun) => shown({ study: run.id }, { [`desk/d/studies/${run.id}`]: run });
/** Every element's text, tags out and apostrophes unescaped, one string. */
const text = (markup: string) => markup.replace(/<[^>]+>/g, " ").replaceAll("&#x27;", "'").replace(/\s+/g, " ");

test("above the floor: the lead in counts beside the base rate, bands and a median line from the kernel's quantiles, the end returns in the kernel's 1% bins", () => {
  const markup = study(ABOVE);
  expect(text(markup)).toContain("up 41 of 64 times; any 20 days, 33 of 64");
  expect(markup.match(/class="outer"/g)).toHaveLength(1);
  expect(markup.match(/class="inner"/g)).toHaveLength(1);
  expect(markup.match(/class="median"/g)).toHaveLength(1);
  expect(markup).not.toContain('class="case"');
  // A bar per bin, the median marked with its value.
  expect(markup.match(/class="dist-bar /g)).toHaveLength(ABOVE.card!.rows[0]!.distribution!.counts.length);
  expect(text(markup)).toContain(`median ${pct(0.011)}`);
  expect(markup).toContain('aria-label="64 end returns in 1% bins; median +1.1%"');
  expect(markup).toContain('data-eid="stock.card.fixed"');
  expect(text(markup)).toContain("not advice");
});

test("the foot counts other studies in the singular at one", () => {
  const on = (n: number) => text(study({ ...ABOVE, card: { ...ABOVE.card!, on_focus: n } }));
  expect(on(1)).toContain("1 other study on these symbols");
  expect(on(2)).toContain("2 other studies on these symbols");
});

test("under the floor: no bands, no distribution, no rate; each case drawn and listed singly; the kernel's sentence names the count", () => {
  const markup = study(UNDER);
  const cases = UNDER.card!.rows[0]!.paths!.cases.length;
  expect(markup).not.toMatch(/class="(outer|inner|median|bar)"/);
  expect(markup).not.toContain('data-eid="stock.card.distribution"');
  expect(markup.match(/class="case"/g)).toHaveLength(cases);
  expect(text(markup)).toContain("insufficient: 23 separate periods, under 30");
  expect(text(markup)).toContain(`Cases, ${cases}`);
  // The cases table holds one row per period, the head's row aside.
  const table = markup.slice(markup.indexOf('data-eid="stock.card.cases"'));
  expect(table.match(/<tr/g)!.length - 1).toBe(cases);
  // The hits in counts; no base rate, median or spread under the floor: their cells are empty.
  const hits = UNDER.card!.rows[0]!.all.hits;
  expect(markup).toContain(`>${hits} of 23<span class="odds-interval">45–81%</span></td><td class="n"></td><td class="n"></td><td class="n"></td></tr>`);
  expect(text(markup)).toContain("QRX: too few bars");
  expect(text(markup)).toContain("tried yahoo (empty); massive would serve it.");
});

test("each event (a playbook leading with it): every case listed over the floor too, beside the counts, with no median, spread or EV", () => {
  const row = ABOVE.card!.rows[0]!;
  const cases = Array.from({ length: row.all.n }, (_, i) => ({ at: 1_483_315_200 + i * 86_400 * 30, events: 1, hit: i < row.all.hits, ret: 0.01, points: 1 }));
  const listed = { ...row, finding: { state: "each_event" as const, cases }, edge: null, paths: null, distribution: undefined };
  const markup = study({ ...ABOVE, card: { ...ABOVE.card!, rows: [listed] } });
  expect(text(markup)).toContain(`Cases, ${cases.length}`);
  const table = markup.slice(markup.indexOf('data-eid="stock.card.cases"'));
  expect(table.match(/<tr/g)!.length - 1).toBe(cases.length);
  expect(markup).toContain(`>41 of 64<span class="odds-interval">52–75%</span></td><td class="n">33 of 64</td><td class="n"></td><td class="n"></td></tr>`);
  expect(text(markup)).not.toContain("EV");
});

// The edge's EV is the one mean the card shows, labelled EV; the finding's mean is never read, so moving it moves nothing.
test("no mean is drawn or said, above the floor or under it: the finding's mean moves nothing on the card", () => {
  const row = ABOVE.card!.rows[0]!;
  const moved = { ...row, finding: { ...row.finding, mean: -0.0421 } };
  expect(study({ ...ABOVE, card: { ...ABOVE.card!, rows: [moved] } })).toBe(study(ABOVE));
  for (const run of [ABOVE, UNDER]) expect(text(study(run))).not.toMatch(/\bmean\b/i);
});

test("every rate is a count beside its n, never a bare percent: hits and base rate as x of n, since kept first", () => {
  const card: StudyCard = { ...ABOVE.card!, since_kept: { n: 5, hits: 3, lead: "since kept on 2026-11-30: up 3 of 5 times" } };
  const kept: StudyRun = { ...ABOVE, card };
  const words = text(study(kept));
  // The kernel's sentence, as served: the window words no count of its own.
  expect(words.trim().startsWith("since kept on 2026-11-30: up 3 of 5 times")).toBe(true);
  expect(words).toContain("41 of 64");
  expect(words).toContain("33 of 64");
  expect(words).toContain("Recent fifth: 9 of 13 (42–87%); before it: 32 of 51 (49–75%).");
  // The kernel's base share (0.52) is never printed as a percent.
  expect(words).not.toContain("52%");
  // A share the kernel words (today's place) says its n: "at or above 62% of the 64 periods".
  expect(words.match(/\d% of(?! the \d+ periods)/g)).toBeNull();
});

test("a study on rows its source stated the times of leads with the kernel's sentence, before the count since Keep", () => {
  const { stated, since_kept } = STATED.card!;
  expect(text(study(STATED)).trim().startsWith(`${stated} ${since_kept!.lead}`)).toBe(true);
  expect(text(study(ABOVE))).not.toContain(stated!);
});

test("an answer's foot names its lease's layers and the symbol and bars that chart needs", () => {
  const lease = { chart: 1, layers: [{ definition: "taji.path_bands", params: { study: "st-above" }, read: null }] };
  const markup = shown(
    { study: ABOVE.id },
    {
      [`desk/d/studies/${ABOVE.id}`]: ABOVE,
      "desk/d/layout": { answers: [{ pane_id: 7, kind: "taji.card", props: { study: ABOVE.id }, title: null, chat: null, at_utc: 0, last_focus_utc: 0, lease }] },
      plugins: [{ id: "taji", layers: [{ id: "taji.path_bands", label: "Path bands" }] }],
    },
  );
  expect(text(markup)).toContain("On the chart: Path bands, drawn while it shows AAPL on D bars.");
  // The foot sits above the fixed line, which ends the card.
  expect(markup.indexOf('data-eid="stock.card.lease"')).toBeLessThan(markup.indexOf('data-eid="stock.card.fixed"'));
});

test("a count stands beside its 95% interval as a percent range; none where the kernel serves none", () => {
  const words = text(study(ABOVE));
  expect(words).toContain("95% interval: 52–75%");
  expect(words).toContain("41 of 64 (52–75%)");
  const row = ABOVE.card!.rows[0]!;
  const bare = { n: 0, hits: 0, test: null };
  const none = text(study({ ...ABOVE, card: { ...ABOVE.card!, rows: [{ ...row, all: bare, recent: bare, rest: bare }] } }));
  expect(none).toContain("Recent fifth: 0 of 0; before it: 0 of 0.");
  expect(none).not.toContain("95% interval");
});

/** The head's markup alone. */
const head = (markup: string) => markup.slice(markup.indexOf('data-eid="stock.card.head"'), markup.indexOf('class="stock-about"'));

test("the head: the lead, a dot per period with the hits lit, the base's dots on the same n, the verdict", () => {
  const markup = head(study(DESK));
  const { n, hits, test } = DESK.card!.rows[0]!.all;
  expect(text(markup)).toContain(DESK.card!.rows[0]!.lead);
  expect(markup).toContain(`aria-label="${hits} of ${n} hit"`);
  const rows = markup.split('class="dots-row ').slice(1);
  expect(rows).toHaveLength(2);
  expect(rows[0]!.match(/dots-(on|off)/g)).toHaveLength(n);
  expect(rows[0]!.match(/dots-on/g)).toHaveLength(hits);
  expect(rows[1]!.match(/dots-on/g)).toHaveLength(test!.base_hits);
  // The caption says the base's count, so its dots are not said again.
  expect(rows[1]!.startsWith('dots-base" aria-hidden="true">')).toBe(true);
  expect(text(markup)).toContain(`Each session open: ${test!.base_hits} of ${n}`);
  expect(text(markup)).toContain(DESK.card!.rows[0]!.verdict);
});

test("under the floor the head draws no base dots and no base caption", () => {
  const markup = head(study(UNDER));
  expect(markup.match(/class="dots-row /g)).toHaveLength(1);
  expect(markup).not.toContain("dots-base");
  expect(markup).not.toContain("dots-caption");
});

test("a tally past 100 periods draws no dots; the lead carries the count", () => {
  const row = { ...ABOVE.card!.rows[0]!, all: { n: 101, hits: 60, test: { base_hits: 50, p: 0.2, bar: 0.05, verdict: "usual" as const } } };
  const markup = head(study({ ...ABOVE, card: { ...ABOVE.card!, rows: [row] } }));
  expect(markup).not.toContain("dots-row");
  expect(text(markup)).toContain("Base: 50 of 101");
});

test("a study with no hit named captions its base \"Base\"", () => {
  expect(ABOVE.spec.hit).toBeNull();
  expect(text(head(study(ABOVE)))).toContain("Base: 33 of 64");
});

const ROW = DESK.card!.rows[0]!;
/** The film's bins: 34 moves, 10 points wide from −110. */
const FILM: Distribution = { unit: "price", from: -110, width: 10, counts: [1, 1, 2, 2, 3, 3, 3, 2, 2, 1, 4, 1, 3, 2, 2, 1, 1], base: [0, 0, 0, 1, 1, 1, 2, 2, 3, 3, 4, 4, 3, 3, 3, 2, 2], below: 0, above: 0, quantiles: [-82, -62.5, -30, 12.5, 32] };
const drawn = (distribution: Distribution, all = ROW.all, edge?: Edge | null) => renderToStaticMarkup(<DistributionFigure distribution={distribution} all={all} base="Each session open" edge={edge} />);

test("the distribution: a bar per bin, the base outlined, the entry and the median marked, each tail counted", () => {
  const d = ROW.distribution!;
  const markup = drawn(d);
  expect(markup.match(/class="dist-bar /g)).toHaveLength(d.counts.length);
  expect(markup).toContain('class="dist-base"');
  expect(text(markup)).toContain("entry");
  expect(text(markup)).toContain(`median ${signed(d.quantiles[2]!)} pts`);
  const { below, above } = tails(d);
  expect(text(markup)).toContain(`under ${signed(below.edge)} pts: ${below.count} of ${ROW.all.n}`);
  expect(text(markup)).toContain(`${signed(above.edge)} pts or higher: ${above.count} of ${ROW.all.n}`);
  expect(text(markup)).toContain(`Hit ${counted(ROW.all)} · Each session open ${ROW.all.test!.base_hits} of ${ROW.all.n} · Median`);
  expect(markup).toContain(`role="img" aria-label="${ROW.all.n} moves in bins of 0.1 pts; median ${signed(d.quantiles[2]!)} pts"`);
  expect(markup).not.toContain("NaN");
});

test("a percent distribution, a path's end returns, says percent on every figure it labels", () => {
  const all = { n: 34, hits: 24, test: null };
  const markup = drawn({ ...FILM, unit: "percent", from: -11, width: 1, quantiles: [-8.2, -6.25, -3, 1.25, 3.2] }, all);
  expect(markup).toContain('aria-label="34 end returns in 1% bins; median −3%"');
  expect(text(markup)).toContain("median −3%");
  expect(text(markup)).toContain("under −6%: 9 of 34");
  expect(text(markup)).toContain("+1% or higher: 9 of 34");
  expect(text(markup)).toContain("Median −3%");
  expect(text(drawn(FILM, all))).not.toContain("%");
});

test("a price distribution says points on every figure it labels: ticks, median, tails, the stats line and its bins", () => {
  const all = { n: 34, hits: 24, test: null };
  const markup = drawn(FILM, all);
  expect(markup).toContain('aria-label="34 moves in bins of 10 pts; median −30 pts"');
  expect(text(markup)).toContain("median −30 pts");
  expect(text(markup)).toContain("under −60 pts: 9 of 34");
  expect(text(markup)).toContain("+10 pts or higher: 9 of 34");
  expect(text(markup)).toContain("Median −30 pts");
  const ticks = [...plot(markup).matchAll(/<text[^>]*y="182"[^>]*>([^<]*)</g)].map((m) => m[1]);
  expect(ticks.length).toBeGreaterThan(2);
  for (const tick of ticks) expect(tick).toMatch(/ pts$/);
});

test("the distribution's edge: win rate and a signed EV above the bars, the side in its label; no edge draws neither", () => {
  const all = { n: 34, hits: 24, test: null };
  const edge: Edge = { side: "short", wins: 24, points: 24.9, usd: 497.4, ret: 0.0123 };
  const markup = drawn(FILM, all, edge);
  expect(text(markup)).toContain("Win rate 71% 24 of 34");
  expect(text(markup)).toContain("EV, short +$497 a contract · +24.9 pts, before costs");
  expect(markup).toContain('class="edge-up"');
  expect(text(drawn(FILM, all, { ...edge, points: -24.9, usd: -497.4 }))).toContain("−$497");
  expect(text(drawn(FILM, all, { ...edge, usd: null }))).toContain("+24.9 pts");
  expect(drawn(FILM, all)).not.toContain("dist-edge");
  expect(text(drawn(FILM, all))).not.toContain("Win rate");
});

test("a net edge adds a second EV line from the kernel's fields, in the same unit; no net adds none", () => {
  const all = { n: 34, hits: 24, test: null };
  const edge: Edge = { side: "short", wins: 24, points: 24.9, usd: 497.4, ret: 0.0123, net: { n: 20, wins: 14, points: 19.2, usd: 383.6, ret: 0.0091, spread: 0.0004 } };
  const net = text(drawn(FILM, all, edge));
  expect(net).toContain("EV, short +$497 a contract · +24.9 pts, before costs +$384 net of the quoted spread · 20 of 34 periods");
  expect(text(drawn(FILM, all, { ...edge, net: { ...edge.net!, usd: null } }))).toContain("+19.2 pts net of the quoted spread");
  expect(text(drawn(FILM, all, { ...edge, net: { ...edge.net!, points: -3, usd: -60 } }))).toContain("−$60 net of");
  expect(text(drawn(FILM, all, { ...edge, net: { ...edge.net!, points: undefined, usd: null } }))).toContain("+0.91% net of the quoted spread");
  expect(text(drawn(FILM, all, { ...edge, net: null }))).not.toContain("net of");
  expect(text(drawn(FILM, all, { ...edge, net: undefined }))).not.toContain("net of");
});

test("a percent distribution's EV is the mean return in percent, never points or dollars", () => {
  const all = { n: 34, hits: 24, test: null };
  const markup = text(drawn({ ...FILM, unit: "percent", from: -11, width: 1, quantiles: [-8.2, -6.25, -3, 1.25, 3.2] }, all, { side: "short", wins: 24, points: 24.9, usd: 497.4, ret: 0.0123 }));
  expect(markup).toContain("EV, short +1.23% before costs");
  expect(markup).not.toContain("pts");
  expect(markup).not.toContain("$");
});

/** The figure's plot alone: what is drawn among the bars. */
const plot = (markup: string) => markup.slice(markup.indexOf("<svg"), markup.indexOf("</svg>"));
/** The figure's key line alone. */
const key = (markup: string) => text(markup.match(/<p class="dist-key">.*?<\/p>/)![0]).trim();

test("the base's bars beyond the bins are counted in the key beside the base, never on the bars; none said where there are none", () => {
  const markup = drawn({ ...FILM, below: 4, above: 8 });
  expect(text(plot(markup))).not.toMatch(/below|above/);
  expect(key(markup)).toContain("each session open, 4 below and 8 above the bins");
  expect(key(drawn({ ...FILM, below: 0, above: 8 }))).toContain("each session open, 8 above the bins");
  expect(key(drawn(FILM))).toBe("below entry at or above entry each session open");
});

test("the distribution's key names each bar colour drawn and the base", () => {
  const markup = drawn(FILM);
  expect(markup).toContain("dist-lo");
  expect(markup).toContain("dist-hi");
  expect(text(markup)).toContain("below entry at or above entry each session open");
  // Several symbols: no base binned, so none outlined or named in the key; its rate stays in the line below.
  const several = drawn({ ...FILM, base: [], below: 0, above: 0 });
  expect(several).not.toContain("dist-base");
  expect(several).not.toContain("dist-key-base");
  expect(several.match(/class="dist-bar /g)).toHaveLength(FILM.counts.length);
});

test("the bars' colours are their own, never a hit's or a miss's: no series colour the head's dots or the days' lines wear", () => {
  const css = readFileSync(new URL("./card.css", import.meta.url), "utf8");
  const fills = (selector: string) => [...css.matchAll(new RegExp(`${selector}[^{]*\\{([^}]*)\\}`, "g"))].map((m) => m[1]!).join(";");
  const hitMiss = new Set([...css.matchAll(/\.(?:dots-hit|near-hit|near-miss|like-hit|like-miss|like-key-days|like-key-miss)[^{]*\{[^}]*?(--series-\d)/g)].map((m) => m[1]));
  expect(hitMiss.size).toBe(2);
  for (const bar of ["\\.stock-fig \\.dist-lo", "\\.stock-fig \\.dist-hi", "\\.dist-key-lo::before", "\\.dist-key-hi::before"]) {
    const rule = fills(bar);
    expect(rule).toMatch(/--series-\d/);
    for (const used of hitMiss) expect(rule).not.toContain(used!);
  }
});

test("the horizon table sizes its columns to their words and wraps a cell rather than cut it, so a 301px pane keeps every unit", () => {
  const css = readFileSync(new URL("./card.css", import.meta.url), "utf8");
  expect(css).toMatch(/\.stock-card \.tbl table\{table-layout:auto\}/);
  expect(css).toMatch(/\.stock-card \.tbl :is\(th,td\)\{white-space:normal;overflow:visible\}/);
  expect(study(ABOVE)).not.toMatch(/<col style="width:\d/);
});

test("tails are sums of the counts, cut at the bin edge nearest each quartile", () => {
  for (const d of [ROW.distribution!, FILM]) {
    const { below, above } = tails(d);
    const cut = (q: number) => Math.round((q - d.from) / d.width);
    const lo = cut(d.quantiles[1]!);
    const hi = cut(d.quantiles[3]!);
    expect(below.count).toBe(d.counts.slice(0, lo).reduce((a, b) => a + b, 0));
    expect(above.count).toBe(d.counts.slice(hi).reduce((a, b) => a + b, 0));
  }
  expect(tails(FILM)).toEqual({ below: { edge: -60, count: 9 }, above: { edge: 10, count: 9 } });
  expect(signed(-62.5)).toBe("−62.5");
  expect(signed(1234.256)).toBe("+1,234.26");
});

test("a quartile half way between two edges cuts away from the median", () => {
  const d: Distribution = { unit: "price", from: 0, width: 1, counts: [1, 1, 1, 1, 1, 1], base: [1, 1, 1, 1, 1, 1], below: 0, above: 0, quantiles: [0.5, 1.5, 3, 4.5, 5.5] };
  expect(tails(d)).toEqual({ below: { edge: 1, count: 1 }, above: { edge: 5, count: 1 } });
});

test("bins all above zero draw no entry line nor a below-entry key; under the floor no base stat", () => {
  const markup = drawn({ ...FILM, from: 10 }, { n: 34, hits: 24, test: null });
  expect(markup).not.toContain("dist-entry");
  expect(text(markup.slice(0, markup.indexOf("</svg>")))).not.toContain("entry");
  expect(text(markup)).not.toContain("below entry");
  expect(text(markup)).toContain("Hit 24 of 34 · Median");
});

test("a card with no props, or props of neither form, is one line saying so", () => {
  for (const props of [undefined, null, { columns: [] }]) expect(text(shown(props)).trim()).toBe("No study or product chosen for this card.");
});

test("a card over a table draws the table above it, before its study is read; a part of the card draws none", () => {
  const { rows, columns } = { rows: [{ symbol: "equity:QRV", cells: [{ value: 9.8, provider: "yahoo", at_utc: 1_783_026_000 }] }], columns: [{ name: "pe", label: "P/E", unit: "ratio", how: "", origin: null }] };
  const table = { id: "t1", title: "Cheap names", computed_utc: 1_783_026_000, columns, rows, filtered: 0, gaps: [], assumed: [], reading: null };
  const seeded = { "desk/d/tables/t1": table };
  const waiting = shown({ study: ABOVE.id, table: "t1" }, seeded);
  expect(text(waiting)).toContain("QRV");
  expect(waiting.indexOf('data-eid="stock.table"')).toBeLessThan(waiting.indexOf('data-eid="stock.card.pending"'));
  const whole = shown({ study: ABOVE.id, table: "t1" }, { ...seeded, [`desk/d/studies/${ABOVE.id}`]: ABOVE });
  expect(whole.indexOf('data-eid="stock.table"')).toBeGreaterThan(-1);
  expect(whole.indexOf('data-eid="stock.table"')).toBeLessThan(whole.indexOf('data-eid="stock.card"'));
  const part = shown({ study: ABOVE.id, table: "t1", part: "distribution" }, { ...seeded, [`desk/d/studies/${ABOVE.id}`]: ABOVE });
  expect(part).not.toContain('data-eid="stock.table"');
});

test("a study card's props keep the table it was run over", () => {
  expect(cardProps({ study: "s1", table: "t1" })).toEqual({ study: "s1", table: "t1" });
  expect(cardProps({ study: "s1" })).toEqual({ study: "s1" });
});

test("a study card's props keep a part only when it is one of the five", () => {
  expect(cardProps({ study: "s1", part: "near" })).toEqual({ study: "s1", part: "near" });
  expect(cardProps({ study: "s1", part: "x" })).toEqual({ study: "s1" });
});

test("an indicator card's props name the custom and nothing else", () => {
  expect(cardProps({ indicator: "session_zones@1", title: "Call wall" })).toEqual({ indicator: "session_zones@1" });
});

test("an indicator card draws the stored source, its comments muted, and the line count in the foot", () => {
  const source = '// @taji/indicators\n// The call wall\nexport default 1;\n';
  const markup = shown({ indicator: "z@1" }, { "desk/d/catalog/indicator/z@1": { title: "z", source, test: null, indicator: { name: "z" } } });
  expect(markup).toContain('role="region"');
  expect(markup).toContain('tabindex="0"');
  expect(markup).toContain('aria-label="z: its source"');
  expect(markup.match(/class="stock-source-note"/g)).toHaveLength(2);
  expect(markup.match(/<code/g)).toHaveLength(3);
  expect(text(markup)).toContain("export default 1;");
  expect(text(markup)).toContain("✓ kernel-checked · 3 lines");
});

test("an indicator card over a seated version that did not compile shows its source and says so, never kernel-checked", () => {
  const row = { title: "broken", source: "export default 1;\n", test: null, indicator: null, about: "Seated version did not compile." };
  const markup = shown({ indicator: "broken" }, { "desk/d/catalog/indicator/broken": row });
  expect(text(markup)).toContain("export default 1;");
  expect(text(markup)).toContain("Seated version did not compile.");
  expect(text(markup)).not.toContain("kernel-checked");
});

test("an indicator card whose row the kernel refuses shows the stock unserved state", () => {
  // A seeded error is retried on mount, which a server render reports as pending, unless that retry is off.
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client
    .getQueryCache()
    .build(client, { queryKey: ["read", "desk/d/catalog/indicator/z@9"] })
    .setState({ status: "error", error: new Refused("desk/d/catalog/indicator/z@9", 404, { error: "not_found", reason: "No indicator z@9 on this Desk" }) });
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Card deskId="d" chart={null} place="d/7" paneId={7} props={{ indicator: "z@9" }} active maximized={false} onMaximize={null} linked={false} />
    </QueryClientProvider>,
  );
  expect(markup).toContain('data-eid="stock.card.unserved"');
  expect(text(markup)).toContain("No indicator z@9 on this Desk");
  expect(markup).not.toContain("kernel-checked");
});

test("a study the kernel refuses is worded by its reason alone, no status or code", () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client
    .getQueryCache()
    .build(client, { queryKey: ["read", "desk/d/studies/s1"] })
    .setState({ status: "error", error: new Refused("desk/d/studies/s1", 409, { error: "stored_older", reason: "stored by an older Taji: run it again" }) });
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Card deskId="d" chart={null} place="d/7" paneId={7} props={{ study: "s1" }} active maximized={false} onMaximize={null} linked={false} />
    </QueryClientProvider>,
  );
  expect(markup).toMatch(/data-eid="stock.card.said">Stored by an older Taji: run it again</);
});

test("the product form draws the latest row's columns, whichever end it is served at, a null empty, its source and time on focus", () => {
  const body = { rows: [{ ts_utc: 1_790_000_000, knowable_utc: 1_790_000_060, iv_rank: 31, implied_move: null }, { ts_utc: 1_790_086_400, knowable_utc: 1_790_086_460, iv_rank: 42.5, implied_move: null }], provider: "cboe", lapsed: null, lost: 0 };
  const markup = shown({ product: "statistics", words: { symbols: "equity:AAPL" }, columns: ["iv_rank", "implied_move"] }, { "get/statistics?symbols=equity%3AAAPL": body });
  expect(markup).toContain("<dd tabindex=\"0\"");
  expect(text(markup)).toContain("iv_rank 42.5");
  expect(markup).toMatch(/<dt>implied_move<\/dt><dd[^>]*><\/dd>/);
  expect(markup).toMatch(/data-tip="cboe · as of [^"]+ · knowable [^"]+"/);
  // Filings are served newest first.
  const filings = { rows: [{ knowable_utc: 1_790_086_460, form: "8-K" }, { knowable_utc: 1_790_000_060, form: "10-Q" }], provider: "edgar", lapsed: null, lost: 0 };
  expect(text(shown({ product: "filings", words: { symbols: "equity:AAPL" }, columns: ["form"] }, { "get/filings?symbols=equity%3AAAPL": filings }))).toContain("form 8-K");
});

test("the product form's row the kernel marks delayed carries its D with how late; a live row, none", () => {
  const read = (row: Record<string, unknown>) =>
    shown({ product: "statistics", words: { symbols: "equity:AAPL" }, columns: ["implied_move"] }, { "get/statistics?symbols=equity%3AAAPL": { rows: [{ ts_utc: 1_790_000_000, implied_move: 0.06, ...row }], provider: "yahoo", lapsed: null, lost: 0 } });
  const late = read({ delayed: true, delay_s: 900 });
  expect(late).toContain('data-eid="stock.card.delayed"');
  expect(late).toContain("Delayed 15m");
  expect(read({ delayed: null, delay_s: null })).not.toContain('data-eid="stock.card.delayed"');
});

test("a many-symbol card linked to a chart draws the kernel's rows of the chart's symbol; unlinked, or on a symbol it did not measure, the pooled rows", () => {
  const pooled = ABOVE.card!;
  const of = (symbol: string, lead: string, kept: string) => ({ symbol, rows: [{ ...pooled.rows[0]!, lead }], since_kept: { n: 2, hits: 1, lead: kept } });
  const card: StudyCard = { ...pooled, symbols: ["equity:AAPL", "equity:MSFT"], by_symbol: [of("equity:AAPL", "up 30 of 40 times", "AAPL since kept"), of("equity:MSFT", "up 11 of 24 times", "MSFT since kept")] };
  const run: StudyRun = { ...ABOVE, card };
  const CHART = "desk/d/layout/panes/1";
  const on = (symbol: string | null) => text(shown({ study: run.id }, { [`desk/d/studies/${run.id}`]: run, [`${CHART}/view`]: { symbol } }, symbol === null ? null : CHART));
  const msft = on("equity:MSFT");
  expect(msft).toContain("up 11 of 24 times");
  expect(msft).toContain("MSFT since kept");
  expect(msft).not.toContain(pooled.rows[0]!.lead);
  expect(msft).toContain("MSFT of 2 symbols measured");
  for (const words of [on(null), on("equity:TSLA")]) {
    expect(words).toContain(pooled.rows[0]!.lead);
    expect(words).not.toContain("up 11 of 24 times");
    expect(words).toContain("AAPL, MSFT");
  }
});

// Similar and Like: the fixture's nearest days and today, and the guards on short lines and flat ones.

const NEAR = DESK.card!.near!;
/** A component reading the display zone, over a kernel whose `ui` row is unseeded: the default zone. */
const inClient = (node: React.ReactNode) => renderToStaticMarkup(<QueryClientProvider client={new QueryClient()}>{node}</QueryClientProvider>);

test("most similar days: a row per day with its match count and move, a foot counting the hits", () => {
  const markup = inClient(<Similar near={NEAR} />);
  expect(markup.match(/<li /g)).toHaveLength(NEAR.days.length);
  expect(text(markup)).toContain(`matched on: ${NEAR.on.join(" · ")}`);
  expect(text(markup)).toContain(`${NEAR.days[0]!.matched} of ${NEAR.on.length}`);
  expect(text(markup)).toContain(signed(NEAR.days[0]!.points));
  expect(text(markup)).toContain(`${NEAR.days.filter((day) => day.hit).length} of ${NEAR.days.length} hit.`);
  expect(markup).not.toContain("NaN");
});

test("like today: a line per day and today's, the now line at today's last minute, every tick inside the span", () => {
  const markup = inClient(<Like near={NEAR} level="100" />);
  expect(markup.match(/class="like-line /g)).toHaveLength(NEAR.days.length + 1);
  expect(markup).toContain(`aria-label="Today against its ${NEAR.days.length} nearest days, distance to 100"`);
  const today = markup.match(/class="like-line like-today" d="([^"]+)"/)![1]!;
  const end = today.match(/L([\d.]+),[\d.]+$/)![1]!;
  expect(Number(markup.match(/class="like-now"><line x1="([\d.]+)"/)![1])).toBeCloseTo(Number(end), 1);
  // The days end at minute 55: x spans the last minute of any line, and no tick falls past it.
  const right = Math.max(...[...markup.matchAll(/d="([^"]+)"/g)].flatMap((m) => [...m[1]!.matchAll(/[ML]([\d.]+),/g)].map((p) => Number(p[1]))));
  for (const tick of markup.matchAll(/class="like-tick" x="([\d.]+)"/g)) expect(Number(tick[1])).toBeLessThanOrEqual(right);
  expect(text(markup)).toContain(`${NEAR.days.length} nearest days`);
  expect(markup).not.toContain("NaN");
});

test("like today's key lists missed only when some day missed", () => {
  const key = (near: Near) => text(inClient(<Like near={near} level="100" />)).includes("missed");
  expect(key({ ...NEAR, days: NEAR.days.map((day, i) => ({ ...day, hit: i > 0 })) })).toBe(true);
  expect(key({ ...NEAR, days: NEAR.days.map((day) => ({ ...day, hit: true })) })).toBe(false);
});

test("no counted day: both say the kernel's sentence", () => {
  const empty: Near = { ...NEAR, days: [], today: { ...NEAR.today, line: [] } };
  expect(text(inClient(<Similar near={empty} />))).toContain("No counted day to set beside today.");
  expect(text(inClient(<Like near={empty} level="100" />))).toContain("No counted day to set beside today.");
});

test("a one-point line and a flat domain draw without NaN; no today bar says so", () => {
  const flat: Near = { ...NEAR, days: [{ ...NEAR.days[0]!, line: [[0, 0], [5, 0]] }, { ...NEAR.days[1]!, line: [[0, 1]] }], today: { ...NEAR.today, line: [[0, 0]] } };
  for (const markup of [inClient(<Similar near={flat} />), inClient(<Like near={flat} level="100" />)]) expect(markup).not.toContain("NaN");
  const like = inClient(<Like near={flat} level="100" />);
  expect(like.match(/class="like-line /g)).toHaveLength(1);
  expect(text(like)).toContain("today: no bar yet");
  const alone: Near = { ...NEAR, days: [], today: { ...NEAR.today, line: [[0, 0], [0, 0]] } };
  expect(inClient(<Like near={alone} level="100" />)).not.toContain("NaN");
});

test("an assumed span bound reads in words, never its member name", () => {
  const assumed = [...ABOVE.card!.assumed, { param: "to_utc", value: Date.UTC(2026, 11, 11) / 1000 }, { param: "from_utc", value: "the first bar held" }];
  expect(text(renderToStaticMarkup(<Caveats gaps={[]} assumed={assumed} eid="stock.card" />)).trim()).toBe("Assumed: hit up, from Jan 1, 2016, to Dec 11, 2026, from the first bar held.");
});

test("levelWord names the anchor near lines are measured from, a level column in the kernel's words", () => {
  const touches = (level: number | { column: string }) => ({ touches: { level, closes: "below" as const } });
  const trigger: Spec["events"] = { symbols: null, timeframe: "5m", trigger: { symbol: "future:NQZ26", session: "regular", price: 1, when: "crosses_up" } };
  expect(levelWord(DESK.spec)).toBe("100");
  expect(levelWord({ ...DESK.spec, events: trigger, hit: touches({ column: "call_wall" }) })).toBe("Call wall");
  expect(levelWord({ ...DESK.spec, hit: touches({ column: "call_wall" }) })).toBe("the session's open");
  expect(levelWord({ ...DESK.spec, hit: null })).toBe("the session's open");
});


const SPLITS = DESK.card!.splits!;
const odds = (splits = SPLITS, whole = ROW) => renderToStaticMarkup(<Odds splits={splits} whole={whole} />);

test("what moves the odds: two sides per split at the whole's horizon, each its count and pill, the whole a tick", () => {
  const markup = odds();
  expect(markup).toContain('data-eid="stock.card.splits"');
  expect(markup.match(/class="odds-row"/g)).toHaveLength(2 * SPLITS.length);
  expect(markup.match(/class="odds-tick"/g)).toHaveLength(2 * SPLITS.length);
  expect(text(markup)).toContain(`Tick: all, ${counted(ROW.all)}.`);
});

test("each side's row draws its events, days and periods, as a horizon's does", () => {
  const counts = [...odds().matchAll(/<span class="stock-counts odds-counts">([^<]*)<\/span>/g)].map((m) => m[1]);
  const rows = SPLITS.flatMap((split) => split.rows.filter((row) => sameHorizon(row.horizon, ROW.horizon)));
  expect(counts).toEqual(rows.map((row) => `${row.events} events · ${row.days} days · ${row.all.n} periods`));
});

test("a side's label is one line, its full words the tip while it is cut", () => {
  const side = SPLITS[0]!.sides[0];
  expect(odds()).toContain(`<span class="odds-side" data-tip="${side}" data-tip-cut="">${side}</span>`);
});

test("the bar keeps a minimum width, and in a narrow card each name takes its own line above it", async () => {
  expect(odds()).toContain('class="stock-fig odds"');
  const css = await Bun.file(new URL("./card.css", import.meta.url)).text();
  expect(css).toContain("grid-template-columns:minmax(0,max-content) minmax(48px,1fr) auto auto auto");
  expect(css).toMatch(/@container \(width < 360px\)\{\s*\.odds-split\{grid-template-columns:minmax\(48px,1fr\) auto auto auto\}\s*\.odds-side\{grid-column:1\/-1\}/);
});

test("each side's share of its count, and its EV in dollars where the kernel gave one", () => {
  const rows = SPLITS[0]!.rows.map((row) => ({ ...row, edge: row.all.n === 0 ? null : { side: "long" as const, wins: row.all.hits, points: -1, usd: -612, ret: -0.004 } }));
  const markup = odds([{ ...SPLITS[0]!, rows }], ROW);
  const filled = rows.find((row) => row.all.n > 0)!;
  expect(text(markup)).toContain(`${filled.all.hits} of ${filled.all.n} · ${Math.round((100 * filled.all.hits) / filled.all.n)}%`);
  expect(markup).toContain('class="odds-ev edge-down">−$612<');
  const none = odds([{ ...SPLITS[0]!, rows: rows.map((row) => ({ ...row, edge: null })) }], ROW);
  expect(none).not.toContain("odds-ev edge");
  expect(text(none)).not.toContain("$");
  expect(text(none)).not.toContain("0 of 0 ·");
});

test("an empty side reads 0 of 0, listed, with an empty bar; the foot says why", () => {
  expect(SPLITS[0]!.rows.some((row) => row.all.n === 0)).toBe(true);
  const markup = odds();
  expect(text(markup)).toContain(`${SPLITS[0]!.sides[1]} 0 of 0 listed`);
  expect(markup).toContain("--v:0");
  expect(markup).not.toContain("NaN");
  expect(text(markup)).toContain("Listed: too few cases to rate.");
});

test("a whole of no periods draws no tick", () => {
  const markup = odds(SPLITS, { ...ROW, all: { n: 0, hits: 0, test: null } });
  expect(markup).not.toContain("odds-tick");
  expect(markup).not.toContain("NaN");
});

test("a side over the floor reads its verdict's word, and its bar takes the verdict", () => {
  const rated = { bar: 0.05, base_hits: 9, p: 0.01, verdict: "more_often" as const };
  const rows = SPLITS[0]!.rows.map((row) => ({ ...row, all: { n: 19, hits: 15, test: rated } }));
  const markup = odds([{ ...SPLITS[0]!, rows }]);
  expect(text(markup)).toContain(`${SPLITS[0]!.sides[0]} 15 of 19 · 79% more often`);
  expect(markup).toContain("odds-bar odds-more_often");
  expect(text(markup)).not.toContain("Listed:");
  expect(pill({ n: 19, hits: 15, test: rated })).toBe("more often");
  expect(pill({ n: 19, hits: 10, test: { ...rated, verdict: "usual" } })).toBe("usual");
  expect(pill({ n: 19, hits: 3, test: { ...rated, verdict: "less_often" } })).toBe("less often");
});

test("sameHorizon matches bars to equal bars and session to session, never one to the other", () => {
  expect(sameHorizon({ bars: 6 }, { bars: 6 })).toBe(true);
  expect(sameHorizon("session", "session")).toBe(true);
  expect(sameHorizon({ bars: 6 }, "session")).toBe(false);
  expect(sameHorizon("session", { bars: 6 })).toBe(false);
  expect(sameHorizon({ bars: 6 }, { bars: 12 })).toBe(false);
});

// The whole card and its parts alone.
const FIGURES = { head: "stock.card.head", distribution: "stock.card.distribution", near: "stock.card.near", today: "stock.card.like", splits: "stock.card.splits" } as const;
const part = (run: StudyRun, which: string) => shown({ study: run.id, part: which }, { [`desk/d/studies/${run.id}`]: run });

test("the whole v2 card holds every figure, the head's chips naming the first split's sides", () => {
  const markup = study(DESK);
  for (const eid of Object.values(FIGURES)) expect(markup).toContain(`data-eid="${eid}"`);
  const chips = markup.slice(markup.indexOf('data-eid="stock.card.chips"'));
  const split = SPLITS[0]!;
  for (const side of split.rows) expect(text(chips)).toContain(`${split.sides[side.above ? 0 : 1]} · ${counted(side.all)} · ${pill(side.all)}`);
  for (const heading of ["What moves the odds", "Most similar days", "Like today"]) expect(text(markup)).toContain(heading);
});

test("a part draws its figure alone", () => {
  for (const [which, eid] of Object.entries(FIGURES)) {
    const markup = part(DESK, which);
    for (const other of Object.values(FIGURES)) expect(markup.includes(`data-eid="${other}"`)).toBe(other === eid);
    expect(markup).not.toContain('data-eid="stock.card.fixed"');
  }
});

test("a part fits a short pane body: its card fills the body, its figure's drawing shrinks, never grows, down to a legible floor, and below that the card scrolls", () => {
  const css = readFileSync(new URL("./card.css", import.meta.url), "utf8");
  for (const which of ["distribution", "today"]) expect(part(DESK, which)).toContain(`class="stock-card" data-eid="stock.card" data-part="${which}"`);
  expect(study(DESK)).not.toContain("data-part");
  expect(css).toMatch(/\.stock-card\[data-part\]\{flex:1;min-height:0;overflow:auto\}/);
  expect(css).toMatch(/\.stock-card\[data-part\]>\.stock-fig\{min-height:0\}/);
  expect(css).toMatch(/\.stock-card\[data-part\] \.stock-fig svg\{min-height:96px\}/);
  // Never grown: the drawing's own height (its width over the viewBox's) is its most.
  expect(css).not.toMatch(/\.stock-card\[data-part\][^{]*\{[^}]*flex-grow/);
});

test("a part the card lacks is one line saying so", () => {
  expect(text(part(ABOVE, "near")).trim()).toBe("This study matches no days.");
  expect(text(part(ABOVE, "today")).trim()).toBe("This study matches no days.");
  expect(text(part(ABOVE, "splits")).trim()).toBe("This study names no splits.");
  expect(text(part(UNDER, "distribution")).trim()).toBe("No distribution on this card.");
  const narrow = { ...UNDER, card: { ...UNDER.card!, rows: [{ ...UNDER.card!.rows[0]!, too_narrow: 0.01 }] } };
  expect(text(part(narrow, "distribution")).trim()).toBe("Moves need too many bins of 0.01: widen bins.");
});

test("a narrowed card says so above its lead, whole and head alone; an unnarrowed one has no such line", () => {
  const words = "Only where net gamma is above 0";
  const narrowed = { ...ABOVE, card: { ...ABOVE.card!, narrowed: words } };
  for (const markup of [study(narrowed), part(narrowed, "head")]) {
    expect(markup).toMatch(new RegExp(`<p class="stock-only">${words}</p><p class="stock-lead">`));
  }
  expect(study(ABOVE)).not.toContain("stock-only");
  expect(part(ABOVE, "head")).not.toContain("stock-only");
});

test("the card's sources in one line: each provider by its name, then each tool as the kernel says it; none on a card stored before them", () => {
  setProviders([{ id: "alpaca", name: "Alpaca" }]);
  const tool = { origin: "yours" as const, name: "dayrank@3", badge: null, lead: "Read dayrank@3, written on this machine: ", said: "Read dayrank@3, written on this machine", reach: null };
  const sourced = { ...ABOVE, card: { ...ABOVE.card!, sources: { providers: ["alpaca", "samplefeed"], tools: [tool] } } };
  expect(text(study(sourced))).toContain("Sources: Alpaca, samplefeed · Read dayrank@3, written on this machine");
  const bare = { ...ABOVE, card: { ...ABOVE.card!, sources: { providers: ["alpaca"], tools: [] } } };
  expect(text(study(bare))).toContain("Sources: Alpaca ");
  expect(text(study(ABOVE))).not.toContain("Sources:");
});

test("a horizon's detail draws its events, days and periods on their own line, the days at least the periods", () => {
  const markup = study(ABOVE);
  expect(markup).toContain('<span class="stock-counts" data-eid="stock.card.counts">71 events · 66 days · 64 periods</span>');
  expect(text(markup)).not.toContain("events across");
  for (const run of [ABOVE, UNDER]) for (const row of run.card!.rows) expect(row.days).toBeGreaterThanOrEqual(row.all.n);
});

test("a card whose recorded history starts on a day draws the kernel's sentence as served, and none without", () => {
  const recorded = (recorded_from: string | null) => study({ ...ABOVE, card: { ...ABOVE.card!, recorded_from } });
  const markup = recorded("Recorded history starts on 2026-03-02.");
  expect(markup).toContain('<p class="stock-note" data-eid="stock.card.recorded">Recorded history starts on 2026-03-02.</p>');
  expect(recorded(null)).not.toContain("stock.card.recorded");
  // Right under the span line it qualifies, ahead of the sources and the table.
  expect(markup.indexOf("stock-about")).toBeLessThan(markup.indexOf("stock.card.recorded"));
  expect(markup.indexOf("stock.card.recorded")).toBeLessThan(markup.indexOf("<table"));
  expect(markup.slice(markup.indexOf("stock-about"), markup.indexOf("stock.card.recorded")).match(/<p /g)).toHaveLength(1);
});

test("each case states its options' implied move beside its return, blank where the kernel serves none", () => {
  const row = UNDER.card!.rows[0]!;
  const cases = [
    { at: 1_483_315_200, events: 1, hit: true, ret: 0.062, points: 1, implied: 0.0412 },
    { at: 1_491_004_800, events: 1, hit: false, ret: -0.013, points: -1, implied: null },
    { at: 1_498_867_200, events: 1, hit: true, ret: 0.021, points: 1 },
  ];
  const markup = study({ ...UNDER, card: { ...UNDER.card!, rows: [{ ...row, finding: { state: "each_event", cases } }] } });
  const table = markup.slice(markup.indexOf('data-eid="stock.card.cases"'));
  expect(text(table)).toMatch(/Return\b.*Implied\b.*Hit\b/);
  expect(table).toContain('<td class="n">+6.2%</td><td class="n">±4.1%</td>');
  expect(table).toContain('<td class="n">−1.3%</td><td class="n"></td>');
  expect(table).toContain('<td class="n">+2.1%</td><td class="n"></td>');
});

test("a card naming which reports' implied moves it holds draws the kernel's sentence right after where recorded history starts, and none without", () => {
  const said = "Implied moves: recorded for 2 of 8 reports, since 2026-03-02.";
  const covered = (implied_moves: string | null) => study({ ...ABOVE, card: { ...ABOVE.card!, recorded_from: "Recorded history starts on 2026-03-02.", implied_moves } });
  expect(covered(said)).toContain(`Recorded history starts on 2026-03-02.</p><p class="stock-note" data-eid="stock.card.implied">${said}</p>`);
  expect(covered(null)).not.toContain("stock.card.implied");
});
