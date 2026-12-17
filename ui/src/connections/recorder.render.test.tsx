import { afterAll, beforeAll, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import type { LinkNode } from "@taji/plugin";
import { queryClient } from "@taji/plugin/window";
import { setProviders } from "@taji/kit/link/forms";
import { bytesOf, recorderLine, type RecordingsNode } from "./model";

// The page reads its address at import; a server render has none.
const held = globalThis.location;
let Settings: typeof import("../settings/Page").default;
let Recorder: typeof import("./Recorder");
beforeAll(async () => {
  Object.assign(globalThis, { location: { search: "", hash: "" } });
  // The shell fills the provider names off `plugins`; a server render has no shell.
  setProviders(root.plugins);
  Settings = (await import("../settings/Page")).default;
  Recorder = await import("./Recorder");
});
afterAll(() => void Object.assign(globalThis, { location: held }));

const HELD: RecordingsNode = {
  off: false,
  bytes: 48_300_000,
  tape_bytes: 0,
  flow_bytes: 0,
  tape_days: 30,
  tape_gb: 20,
  rows: [
    { product: "chains", label: "Option chains", symbol: "equity:SPY", provider: "alpaca", refused: null, rows: 61_240, since: "2026-09-02", words: {} },
    { product: "short_volume", label: "Short volume", symbol: "equity:AAPL", provider: null, refused: "No linked provider serves short volume.", rows: 0, since: null, words: {} },
  ],
};
const OFF: RecordingsNode = { ...HELD, off: true };
const EMPTY: RecordingsNode = { ...HELD, rows: [] };
/** A chain no close has read yet: neither recording nor refused. */
const AWAITING: RecordingsNode["rows"][number] = { product: "chains", label: "Option chains", symbol: "equity:QQQ", provider: null, refused: null, rows: 0, since: null, words: {} };
const WALLS: RecordingsNode["rows"][number] = { product: "toy.walls", label: "Walls", symbol: "equity:SPY", provider: "alpaca", refused: null, rows: 3, since: "2026-09-02", words: { side: "call", dte: "45" } };

/** `node` over a kernel whose `recorder` read answered `recorder` (absent: still on its way) or refused with `refused`. */
function shown(node: ReactNode, recorder?: RecordingsNode, refused?: Error) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  if (recorder) client.setQueryData(["read", "recorder"], recorder);
  if (refused) client.getQueryCache().build(client, { queryKey: ["read", "recorder"] }).setState({ status: "error", error: refused, fetchStatus: "idle" });
  return renderToStaticMarkup(<QueryClientProvider client={client}>{node}</QueryClientProvider>);
}

const page = (recorder?: RecordingsNode, refused?: Error) => shown(<Settings link={linked as unknown as LinkNode} />, recorder, refused);

test("the byte count reads in its largest decimal unit", () => {
  expect(bytesOf(0)).toBe("0 B");
  expect(bytesOf(999)).toBe("999 B");
  expect(bytesOf(1_500)).toBe("1.5 KB");
  expect(bytesOf(48_300_000)).toBe("48.3 MB");
  expect(bytesOf(2_100_000_000)).toBe("2.1 GB");
});

test("a byte count that rounds to 1000 reads in the next unit", () => {
  expect(bytesOf(999_949)).toBe("999.9 KB");
  expect(bytesOf(999_950)).toBe("1.0 MB");
  expect(bytesOf(999_950_000)).toBe("1.0 GB");
});

test("the row's caption counts what records and what is not served, and names the bytes as the store's", () => {
  expect(recorderLine(HELD)).toBe("1 recording · 1 not served · 48.3 MB store");
  expect(recorderLine({ ...HELD, rows: [HELD.rows[0]!, AWAITING] })).toBe("1 recording · 48.3 MB store");
  expect(recorderLine(EMPTY)).toBe("Nothing recorded yet");
  expect(recorderLine(OFF)).toBe("Off");
});

test("Settings' Recorder section carries the Recorder row, its caption and its switch on", () => {
  const markup = page(HELD);
  const card = markup.slice(markup.indexOf('data-eid="settings.recorder"'), markup.indexOf('data-eid="settings.voice"'));
  expect(card).toContain('data-eid="recorder.row"');
  expect(card).toContain(">Recorder<");
  expect(card).toContain("1 recording · 1 not served · 48.3 MB store");
  expect(card).toMatch(/data-eid="recorder.switch"[^>]*aria-checked="true"|aria-checked="true"[^>]*data-eid="recorder.switch"/);
});

test("the row is marked current while its page is open, and only then", () => {
  const row = (selected: boolean) => shown(<Recorder.RecorderRow onPick={() => {}} selected={selected} />, HELD);
  expect(row(true)).toMatch(/aria-current="true"[^>]*data-eid="recorder.row"|data-eid="recorder.row"[^>]*aria-current="true"/);
  expect(row(false)).not.toContain('aria-current="true"');
});

test("off, the row says Off and its switch is off", () => {
  const markup = page(OFF);
  expect(markup).toContain('data-eid="recorder.row"');
  expect(markup).toContain(">Off<");
  expect(markup).toMatch(/data-eid="recorder.switch"[^>]*aria-checked="false"|aria-checked="false"[^>]*data-eid="recorder.switch"/);
});

test("the switch turned off keeps the rows before the kernel answers", async () => {
  const real = globalThis.fetch;
  globalThis.fetch = (async () => Response.json({})) as unknown as typeof fetch;
  try {
    queryClient.setQueryData(["read", "recorder"], HELD);
    const done = Recorder.switchRecorder(false);
    expect(queryClient.getQueryData<RecordingsNode>(["read", "recorder"])).toEqual(OFF);
    await done;
  } finally {
    globalThis.fetch = real;
    queryClient.clear();
  }
});

test("no row until the recorder answers; a refusal says why", () => {
  expect(page()).not.toContain('data-eid="recorder.list"');
  const refused = page(undefined, new Error("the kernel did not answer"));
  expect(refused).toContain('data-eid="recorder.list"');
  expect(refused).toContain("Taji could not read the recorder: the kernel did not answer");
});

const recorderPage = (node: RecordingsNode) => shown(<Recorder.RecorderPage onBack={() => {}} />, node);

test("the page shows the store's size and each item's product title, symbol, provider, first day and rows, with no Size column", () => {
  const markup = recorderPage(HELD);
  expect(markup).toContain('data-eid="recorder.page"');
  expect(markup).toContain("Store: 48.3 MB on disk");
  const heads = [...markup.matchAll(/<th[^>]*>(?:<[^>]+>)*([^<]+)/g)].map((m) => m[1]);
  expect(heads).toEqual(["Product", "Symbol", "Provider", "Since", "Rows"]);
  for (const cell of ["Option chains", "SPY", "Alpaca", "2026-09-02", "61,240", "Short volume", "AAPL", "No linked provider serves short volume."]) expect(markup).toContain(`>${cell}<`);
  expect(markup).not.toContain(">chains<");
  expect(markup).not.toContain(">short_volume<");
  expect(markup).not.toContain("equity:SPY");
});

test("a product's words follow its title in key order, and tell two items apart", () => {
  const puts = { ...WALLS, words: { side: "put", dte: "45" } };
  const markup = recorderPage({ ...HELD, rows: [WALLS, puts] });
  expect(markup.replace(/<[^>]+>/g, "")).toContain("Walls dte 45, side call");
  expect(Recorder.itemKey(WALLS)).not.toBe(Recorder.itemKey(puts));
});

test("a refused item's reason wraps in its cell and takes keyboard focus", () => {
  const markup = recorderPage(HELD);
  expect(markup).toMatch(/<td class="wrap"><span class="rec-none" tabindex="0">No linked provider serves short volume\.<\/span>/);
});

test("a reason's word wider than the column breaks inside the cell rather than clip", async () => {
  expect(await Bun.file(new URL("./page.css", import.meta.url)).text()).toContain(":is(.connections,.settings) .rec-none{color:var(--ink-2);overflow-wrap:anywhere}");
});

test("the word beside the page's switch says whether it records", () => {
  const word = (node: RecordingsNode) => /data-eid="recorder.page.state"[^>]*>([^<]*)</.exec(recorderPage(node))?.[1];
  expect(word(HELD)).toBe("Recording");
  expect(word(OFF)).toBe("Off");
});

test("off, the page says what is held is kept and lists it", () => {
  const markup = recorderPage(OFF);
  expect(markup).toContain("Off. What is held is kept.");
  expect(markup).toContain(">Option chains<");
  expect(recorderPage(HELD)).not.toContain("What is held is kept.");
});

test("with nothing held the page says so, off or on", () => {
  expect(recorderPage(EMPTY)).toContain("Nothing recorded yet.");
  expect(recorderPage({ ...EMPTY, off: true })).toContain("Nothing recorded yet.");
});

const row = (product: string, symbol: string, provider: string | null, refused: string | null, rows: number): RecordingsNode["rows"][number] => ({
  product,
  label: product,
  symbol,
  provider,
  refused,
  rows,
  since: rows > 0 ? "2026-12-10" : null,
  words: {},
});
/** SPY held off Alpaca (its book refused), QQQ refused, AAPL open with no row yet, `SPY?` no item; 14 days kept. */
const TAPED: RecordingsNode = {
  ...HELD,
  tape_days: 14,
  rows: [
    ...HELD.rows,
    row("quotes", "equity:SPY", "alpaca", null, 23_400),
    row("depth", "equity:SPY", null, "no provider streams it", 0),
    row("trades", "equity:SPY", "alpaca", null, 600),
    ...["quotes", "depth", "trades"].map((product) => row(product, "equity:QQQ", null, "databento bills for its stream; the recorder buys none", 0)),
    row("quotes", "equity:AAPL", "alpaca", null, 0),
    row("quotes", "SPY?", null, "not an item", 0),
  ],
};

/** The page over `node` with `recorder_tape` kept as `list`: each chip's name and its state's words, in order. */
async function chips(node: RecordingsNode, list: unknown[]) {
  const { hold } = await import("@taji/plugin/state/settings");
  hold("recorder_tape", list);
  try {
    const markup = recorderPage(node);
    return [...markup.matchAll(/data-eid="recorder.tape.chip"><span class="rec-chip-name">([^<]*)<\/span><span class="([^"]*)"[^>]*>([^<]*)</g)].map((m) => [m[1], m[3], m[2]!.includes("rec-none") ? "dim" : "held"]);
  } finally {
    hold("recorder_tape", null);
  }
}

test("each tape entry is a chip as written: held with its provider and rows, refused with its reason, else waiting", async () => {
  expect(await chips(TAPED, ["equity:SPY", "equity:QQQ", "equity:AAPL", "equity:MSFT"])).toEqual([
    ["equity:SPY", "Alpaca · 24,000 rows", "held"],
    ["equity:QQQ", "databento bills for its stream; the recorder buys none", "dim"],
    ["equity:AAPL", "Waiting", "dim"],
    ["equity:MSFT", "Waiting", "dim"],
  ]);
});

test("an entry with a stream open and unrefused waits while another of its streams is refused", async () => {
  const open: RecordingsNode = {
    ...TAPED,
    rows: [row("quotes", "equity:IWM", "alpaca", null, 0), row("depth", "equity:IWM", null, "no provider streams it", 0), row("trades", "equity:IWM", "alpaca", null, 0)],
  };
  expect(await chips(open, ["equity:IWM"])).toEqual([["equity:IWM", "Waiting", "dim"]]);
});

test("an entry the kernel lists as no item shows its sentence", async () => {
  expect(await chips(TAPED, ["SPY?"])).toEqual([["SPY?", "not an item", "dim"]]);
});

test("the days field shows the node's tape days; the about names the tape's three streams and its size", () => {
  const markup = recorderPage(TAPED);
  expect(markup).toMatch(/data-eid="recorder.tape.days"[^>]*value="14"|value="14"[^>]*data-eid="recorder.tape.days"/);
  expect(markup.replace(/<[^>]+>/g, "").replace(/\s+/g, " ")).toContain("Each symbol on the tape holds three live streams, the quote, the best ten levels and the prints, tens of MB a day.");
});
