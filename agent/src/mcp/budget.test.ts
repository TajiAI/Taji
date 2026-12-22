import { afterEach, expect, setSystemTime, test } from "bun:test";
import { ANSWER_BYTES, fit, type Body } from "./budget";

const size = (text: string) => Buffer.byteLength(text);
const bar = (i: number) => ({ start_dt: `2026-01-01T00:${String(i % 60).padStart(2, "0")}:00Z`, i, pad: "x".repeat(200) });
const contract = (i: number) => ({ i, pad: "c".repeat(380) });
const rows = (make: (i: number) => unknown, n: number) => Array.from({ length: n }, (_, i) => make(i));

/** A fake kernel: `limit` clamps the rows and mints `meta.cursor` when more remain. */
function kernel(all: unknown[], last?: string) {
  const asked: Record<string, unknown>[] = [];
  const ask = async (args: Record<string, unknown>): Promise<Body> => {
    asked.push(args);
    const page = all.slice(0, Number(args.limit ?? 5000));
    const meta: Record<string, unknown> = { source: "store" };
    if (page.length < all.length) meta.cursor = "kernel-cursor";
    else if (last) meta.cursor = last;
    return { meta, rows: page };
  };
  return { ask, asked };
}

afterEach(() => setSystemTime());

test("an answer within budget is the body byte for byte, after one ask", async () => {
  const { ask, asked } = kernel(rows(bar, 10));
  const text = await fit("bars", ["symbols", "limit"], { symbols: "AAPL" }, ask);
  expect(asked.length).toBe(1);
  expect(text).toBe(JSON.stringify({ meta: { source: "store" }, rows: rows(bar, 10) }));
});

test("a bars from read re-asks once at the fitted limit", async () => {
  const { ask, asked } = kernel(rows(bar, 5000));
  const text = await fit("bars", ["symbols", "from", "limit"], { symbols: "AAPL", from: "2026-01-01" }, ask);
  expect(asked.length).toBe(2);
  const n = asked[1]!.limit as number;
  const body = JSON.parse(text);
  expect(size(text)).toBeLessThanOrEqual(ANSWER_BYTES);
  expect(body.meta.fit).toBe(n);
  expect(body.meta.cursor).toBe("kernel-cursor");
  expect(body.rows.length).toBe(n);
  expect(n).toBeGreaterThan(50);
});

test("a tail re-asks the same way, and two symbols halve n", async () => {
  const one = kernel(rows(bar, 5000));
  await fit("bars", ["symbols", "limit"], { symbols: "AAPL" }, one.ask);
  const two = kernel(rows(bar, 5000));
  await fit("bars", ["symbols", "limit"], { symbols: "AAPL,MSFT" }, two.ask);
  const n1 = one.asked[1]!.limit as number;
  const n2 = two.asked[1]!.limit as number;
  expect(one.asked.length).toBe(2);
  expect(Math.abs(n1 / 2 - n2)).toBeLessThanOrEqual(1);
});

test("a re-ask still over budget is cut", async () => {
  const all = rows(bar, 5000);
  let calls = 0;
  const ask = async (): Promise<Body> => {
    calls += 1;
    return { meta: {}, rows: all.slice(0, calls === 1 ? 5000 : 400) };
  };
  const text = await fit("bars", ["limit"], {}, ask);
  const body = JSON.parse(text);
  expect(calls).toBe(2);
  expect(size(text)).toBeLessThanOrEqual(ANSWER_BYTES);
  expect(body.meta.fit).toBeDefined();
  expect(body.meta.cursor).toMatch(/^[0-9a-f-]{36}$/);
});

test("a screener and a live read are not re-asked", async () => {
  for (const [product, args] of [["screener", { from: "x" }], ["bars", { hold: 500 }]] as const) {
    const { ask, asked } = kernel(rows(bar, 400));
    const text = await fit(product, ["limit"], { ...args }, ask);
    expect(asked.length).toBe(1);
    expect(size(text)).toBeLessThanOrEqual(ANSWER_BYTES);
  }
});

test("chains are cut into pages that walk by meta.cursor and join to the original", async () => {
  const all = rows(contract, 1600);
  const { ask, asked } = kernel(all, "kernel-last");
  const pages: Body[] = [];
  let args: Record<string, unknown> = { symbols: "SPY" };
  for (;;) {
    const text = await fit("chains", [], args, async (a) => ({ ...(await ask(a)), snapshot: "s" }));
    expect(size(text)).toBeLessThanOrEqual(ANSWER_BYTES);
    const page = JSON.parse(text) as Body;
    pages.push(page);
    const cursor = page.meta?.cursor as string | undefined;
    if (cursor === undefined || cursor === "kernel-last") break;
    args = { cursor };
  }
  expect(asked.length).toBe(1);
  expect(pages.length).toBeGreaterThan(20);
  expect(pages.flatMap((page) => page.rows!)).toEqual(all);
  expect(pages.at(-1)!.meta!.cursor).toBe("kernel-last");
  expect(pages[0]!.snapshot).toBe("s");
});

test("a body with no kernel cursor ends on a page with none", async () => {
  const { ask } = kernel(rows(contract, 200));
  let page = JSON.parse(await fit("chains", [], { symbols: "SPY" }, ask)) as Body;
  const seen: unknown[] = [];
  while (page.meta?.cursor !== undefined) {
    seen.push(...page.rows!);
    page = JSON.parse(await fit("chains", [], { cursor: page.meta.cursor }, ask)) as Body;
  }
  expect(seen.length + page.rows!.length).toBe(200);
});

test("a held id is read once, and idle 60 s it reaches ask", async () => {
  const start = Date.parse("2026-01-01T00:00:00Z");
  setSystemTime(new Date(start));
  const { ask, asked } = kernel(rows(contract, 400));
  const first = JSON.parse(await fit("chains", [], { symbols: "SPY" }, ask)) as Body;
  const id = first.meta!.cursor as string;

  const second = JSON.parse(await fit("chains", [], { cursor: id }, ask)) as Body;
  expect(second.rows!.length).toBeGreaterThan(0);
  expect(asked.length).toBe(1);
  await fit("chains", [], { cursor: id }, ask);
  expect(asked.at(-1)).toEqual({ cursor: id });

  const next = second.meta!.cursor as string;
  setSystemTime(new Date(start + 60_000));
  const before = asked.length;
  await fit("chains", [], { cursor: next }, ask);
  expect(asked.length).toBe(before + 1);
  expect(asked.at(-1)).toEqual({ cursor: next });
});

test("a row over budget is a valid page of its own, its cursor kept, and page 2 is reachable", async () => {
  const big = { pad: "z".repeat(50_000) };
  const after = [{ i: 1 }, { i: 2 }];
  const { ask } = kernel([big, ...after]);
  const text = await fit("chains", [], {}, ask);
  const page = JSON.parse(text) as Body;
  expect(size(text)).toBeLessThanOrEqual(ANSWER_BYTES);
  expect(page.rows!.length).toBe(1);
  expect(page.rows![0]).toMatchObject({ truncated: true, bytes: size(JSON.stringify(big)) });
  const second = JSON.parse(await fit("chains", [], { cursor: page.meta!.cursor }, ask)) as Body;
  expect(second.rows).toEqual(after);
});

test("a series cut into pages walks by cursor to the end, and an unknown id is cursor_expired", async () => {
  const words = ["names", "from", "to", "limit"];
  const all = rows((i) => ({ i, pad: "s".repeat(250) }), 1600);
  const asked: Record<string, unknown>[] = [];
  const ask = async (args: Record<string, unknown>): Promise<Body> => {
    asked.push(args);
    return { meta: {}, rows: all };
  };
  let args: Record<string, unknown> = { names: "vix" };
  const seen: unknown[] = [];
  for (;;) {
    const text = await fit("series", words, args, ask);
    expect(size(text)).toBeLessThanOrEqual(ANSWER_BYTES);
    const page = JSON.parse(text) as Body;
    seen.push(...page.rows!);
    if (page.meta?.cursor === undefined) break;
    args = { names: "vix", cursor: page.meta.cursor };
  }
  expect(seen).toEqual(all);
  expect(asked.every((a) => a.cursor === undefined)).toBe(true);

  const gone = fit("series", words, { names: "vix", cursor: "nope" }, ask);
  await expect(gone).rejects.toThrow('{"error":"cursor_expired","reason":"cursor expired"}');
  expect(asked.every((a) => a.cursor === undefined)).toBe(true);
});

test("a body without rows over budget is cut into pages by its keys, each valid JSON, that join to the original", async () => {
  const root = { active: "d1", plugins: rows(contract, 40), desk: { pad: "d".repeat(30_000) }, version: "1" };
  const ask = async (): Promise<Body> => structuredClone(root);
  let page = JSON.parse(await fit("/", [], {}, ask)) as Body;
  const joined: Record<string, unknown> = {};
  for (let n = 0; ; n++) {
    expect(size(JSON.stringify(page))).toBeLessThanOrEqual(ANSWER_BYTES);
    const { meta, ...keys } = page;
    Object.assign(joined, keys);
    if (meta?.cursor === undefined) break;
    expect(n).toBeLessThan(5);
    page = JSON.parse(await fit("/", [], { cursor: meta.cursor }, ask)) as Body;
  }
  expect(joined.active).toBe("d1");
  expect(joined.plugins).toEqual(root.plugins);
  expect(joined.version).toBe("1");
  expect(joined.desk).toMatchObject({ truncated: true, bytes: size(JSON.stringify(root.desk)) });
});

/** Every page of `ask`'s answer, each at most the budget, walked by `meta.cursor`. */
async function walked(ask: () => Promise<Body>): Promise<Body[]> {
  const pages: Body[] = [];
  let args: Record<string, unknown> = {};
  for (;;) {
    const text = await fit("/", [], args, ask);
    expect(size(text)).toBeLessThanOrEqual(ANSWER_BYTES);
    pages.push(JSON.parse(text) as Body);
    const cursor = pages.at(-1)!.meta?.cursor;
    if (cursor === undefined) return pages;
    expect(pages.length).toBeLessThan(20);
    args = { cursor };
  }
}

test("a bare list over budget is cut into pages of `rows` that join to the original; one within it stays a bare list", async () => {
  const all = rows(contract, 200);
  const pages = await walked(async () => all as unknown as Body);
  expect(pages.length).toBeGreaterThan(1);
  expect(pages.flatMap((page) => page.rows!)).toEqual(all);
  expect(await fit("/", [], {}, async () => all.slice(0, 2) as unknown as Body)).toBe(JSON.stringify(all.slice(0, 2)));
});

test("a list too long for a page goes on under its key, whole, the other keys beside it", async () => {
  const forms = rows(contract, 200);
  const pages = await walked(async () => ({ active: "d1", forms, version: "1" }));
  expect(pages.length).toBeGreaterThan(1);
  expect(pages.flatMap((page) => (page.forms as unknown[] | undefined) ?? [])).toEqual(forms);
  expect(pages[0]!.active).toBe("d1");
  expect(pages.at(-1)!.version).toBe("1");
});
