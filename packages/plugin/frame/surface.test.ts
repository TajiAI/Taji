// The frame channel's surface, pinned: the names each side serves the other (the pane's declared state among the host's), their arity (by `tsc --noEmit`, the
// package's type-check), the messages on the port and the `/ws/market` asks as `schema/taji.json`'s `Frame*` `$defs`
// state them, and the theme tokens promised to a framed half. Every installed bundle carries its own copy of this
// package, so these are the contract between Taji and each one already built: changing or removing one bumps `API`'s
// major (`schema/taji.json` `version`, `channel.ts`); a call added that an older side lacks and copes without does not.
import { afterEach, beforeEach, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import Ajv2020 from "ajv/dist/2020";
import { createElement } from "react";
import { getProduct } from "../state/data";
import { install, sent } from "../state/market.fake";
import { watchQuote } from "../state/quotes";
import { until } from "@taji/kit/test/until";
import { API, connect, type Channel } from "./channel";
import { offerOf, served } from "./boot";
import { serve, type Seat } from "./host";
import { bindShell } from "../ui/shell";

type Arity<F> = F extends (...args: infer A) => unknown ? A["length"] : never;
type Arities<T> = { [K in keyof T]: Arity<T[K]> };
type Same<A, B> = [A] extends [B] ? ([B] extends [A] ? true : false) : false;
type Counts<T extends Record<string, readonly number[]>> = { [K in keyof T]: T[K][number] };

/** What the host serves a frame, each with its fewest and most arguments: `hello` first, then its reads, verbs, sockets,
 *  commands, keys, Esc depth, the symbol search, the note, a question for the composer, the book's pick, a pointer press, a fault, its chart's symbol and its declared state. */
const HOST = { hello: [1, 1], read: [1, 1], verb: [2, 2], verbOnLeave: [1, 2], openSocket: [2, 2], run: [1, 2], key: [1, 1], overlay: [1, 1], pickSymbol: [0, 0], say: [1, 1], ask: [1, 1], picked: [1, 2], pointer: [0, 0], fault: [1, 1], setChartSymbol: [1, 1], state: [0, 1] } as const;
/** What a frame serves the host: the region's mount, its props again, Esc, an item's run, and what it draws. */
const FRAME = { mount: [3, 3], props: [1, 1], closeTopmost: [0, 0], item: [3, 3], rendered: [0, 0] } as const;
const host: Same<Arities<ReturnType<typeof serve>>, Counts<typeof HOST>> = true;
const frame: Same<Arities<ReturnType<typeof served>>, Counts<typeof FRAME>> = true;

const SCHEMA = JSON.parse(readFileSync(join(import.meta.dir, "../../../schema/taji.json"), "utf8")) as {
  $id: string;
  $defs: Record<string, { oneOf?: { properties: { fn: { const: string }; args: { minItems: number; maxItems: number } } }[] }>;
};
const ajv = new Ajv2020({ allErrors: true });
ajv.addKeyword("version"); // taji.json's own, the contract's version: an annotation
ajv.addSchema(SCHEMA);
/** Null where `value` is `schema/taji.json`'s `def`, else why not. */
const invalid = (def: string, value: unknown) => {
  const check = ajv.getSchema(`${SCHEMA.$id}#/$defs/${def}`)!;
  return check(value) ? null : `${def}: ${ajv.errorsText(check.errors)} in ${JSON.stringify(value)}`;
};

/** The `--*` names a framed half may build on, as `docs/plugins/window.md` lists them: the roles a pane needs. Every other token
 *  is served in `/app/frame/kit.css` too, and may be renamed. */
const PROMISED = [
  "--ground", "--surface-1", "--surface-2", "--surface-3", "--line", "--line-strong", "--ink", "--ink-2", "--ink-3", "--accent", "--on-accent",
  "--up", "--down", "--well", "--focus", "--sans", "--mono", "--fs-micro", "--fs-dense", "--fs-body", "--fs-ui", "--fs-title", "--fs-table",
  "--fs-table-2", "--fs-table-3", "--sp-2", "--sp-4", "--sp-8", "--sp-12", "--sp-16", "--sp-24", "--r-control", "--r-card", "--dur-1", "--dur-2",
  "--ease-out", "--surface-card", "--hair-glass", "--up-list", "--series-1", "--series-2", "--series-3", "--series-4", "--series-5", "--series-6",
  "--fs-figure", "--sp-32", "--sp-48",
];

const ROOT = join(import.meta.dir, "../../..");

test("the host serves a frame exactly hello, read, verb, verbOnLeave, openSocket, run, key, overlay, pickSymbol, say, ask, picked, pointer, fault, setChartSymbol and state", () => {
  const seat = { plugin: "p", grant: { name: "P", verbs: [], claims: [], reads: [], offer: { id: "p", panes: [], items: [] }, written: false, trades: false } } as unknown as Seat;
  expect(host).toBe(true);
  expect(Object.keys(serve(seat, new Set())).sort()).toEqual(Object.keys(HOST).sort());
});

test("a frame serves the host exactly mount, props, closeTopmost, item and rendered", () => {
  expect(frame).toBe(true);
  expect(Object.keys(served({ id: "p" }, () => {}, Promise.resolve())).sort()).toEqual(Object.keys(FRAME).sort());
});

test("schema/taji.json's FrameHostCall and FrameCall name what each side serves, each with its fewest and most arguments", () => {
  const counts = (def: string): Record<string, readonly number[]> => Object.fromEntries(SCHEMA.$defs[def]!.oneOf!.map(({ properties: { fn, args } }) => [fn.const, [args.minItems, args.maxItems]]));
  expect(counts("FrameHostCall")).toEqual(HOST);
  expect(counts("FrameCall")).toEqual(FRAME);
});

const real = globalThis.fetch;
const channels: Channel[] = [];
beforeEach(() => {
  install();
  globalThis.fetch = (async () => Response.json({ ok: true })) as unknown as typeof fetch;
});
afterEach(() => {
  for (const channel of channels.splice(0)) channel.close();
  globalThis.fetch = real;
});

test("every message on a frame's port, the asks its SDK sends on /ws/market and the host's refusal of one are schema/taji.json's", async () => {
  const posted: { by: "host" | "frame"; msg: { fn?: unknown } }[] = [];
  const tapped = (port: MessagePort, by: "host" | "frame") => {
    const post = port.postMessage.bind(port);
    port.postMessage = ((msg: { fn?: unknown }, transfer?: Transferable[]) => {
      posted.push({ by, msg });
      post(msg, transfer ?? []);
    }) as typeof port.postMessage;
    return port;
  };
  const plugin = {
    id: "p",
    panes: [{ kind: "p.pane", label: "P", Icon: () => createElement("i"), Body: () => null }],
    items: [
      { slot: "chart.menu@1" as const, id: "p.mark", order: 0, label: "Mark", run: () => {} },
      { slot: "composer.command@1" as const, id: "p.cmd", order: 0, label: "Cmd", run: () => {} },
    ],
  };
  const offer = offerOf(plugin);
  const seat: Seat = { plugin: "p", grant: { name: "P", verbs: ["p/go"], claims: ["p"], reads: ["p.rows"], offer, written: true, trades: false }, chart: () => null, linked: () => false, mount() {}, off() {}, fault() {}, focused: () => true, key() {}, overlay() {}, pointer() {}, picked: () => () => {}, kept: () => null, keep() {} };
  const { port1, port2 } = new MessageChannel();
  const toFrame = connect(tapped(port1, "host"), serve(seat, new Set()));
  const toHost = connect(tapped(port2, "frame"), served(plugin, () => {}, Promise.resolve()));
  channels.push(toFrame, toHost);

  await toHost.call("hello", { api: API, offer });
  await toHost.call("read", "ui");
  await toHost.call("verb", "p/go", { n: 1 });
  await toHost.call("verbOnLeave", "p/go");
  await toHost.call("run", "watchlist.openNotes@1", "AAPL").catch(() => {});
  await toHost.call("key", { key: "k", metaKey: true });
  await toHost.call("overlay", 1);
  await toHost.call("pickSymbol");
  await toHost.call("say", "saved");
  const unbind = bindShell({ ask: () => "drafted" });
  await toHost.call("ask", { text: "why?", rows: [{ symbol: "equity:QRV" }] });
  unbind();
  await ((await toHost.call("picked", () => {})) as () => Promise<unknown>)();
  await toHost.call("pointer");
  await toHost.call("fault", { message: "boom", stack: "" });
  await toHost.call("setChartSymbol", "AAPL").catch(() => {});
  await toHost.call("state", "{}");
  await toHost.call("state");
  const heard: unknown[] = [];
  let opened!: () => void;
  const ready = new Promise<void>((done) => (opened = done));
  const socket = (await toHost.call("openSocket", "/ws/market", { frame: (header: unknown) => void heard.push(header), opened: () => opened(), down() {} })) as { send(msg: object): Promise<unknown> };
  await ready;
  await socket.send({ type: "stream", id: "s1", product: "quotes", symbols: ["equity:SPY"] });
  await toFrame.call("mount", "panes", "p.pane", { chart: null });
  await toFrame.call("props", { chart: null });
  await toFrame.call("closeTopmost");
  await toFrame.call("item", "chart.menu@1", "p.mark", { chart: "c", symbol: "AAPL", price: null, time: null });
  await toFrame.call("item", "composer.command@1", "p.cmd", { arg: "overview", at: { deskId: "d", chart: "c" } });
  await toFrame.call("rendered").catch(() => {});
  const called = () => new Set(posted.flatMap(({ msg }) => (typeof msg.fn === "string" ? [msg.fn] : [])));
  await until(() => heard.length === 1 && Object.keys({ ...HOST, ...FRAME }).every((fn) => called().has(fn)));

  const calls = posted.filter(({ msg }) => typeof msg.fn === "string");
  expect(new Set(calls.map(({ msg }) => msg.fn))).toEqual(new Set([...Object.keys(HOST), ...Object.keys(FRAME)]));
  const wrong = [
    ...posted.map(({ msg }) => invalid("FrameMessage", msg)),
    ...calls.map(({ by, msg }) => invalid(by === "frame" ? "FrameHostCall" : "FrameCall", msg)),
    ...heard.map((header) => invalid("FrameRefusal", header)),
  ];
  expect(heard).toHaveLength(1);

  const before = sent.length;
  void getProduct("screener", "symbols=equity:SPY").catch(() => {});
  watchQuote("equity:SPY", true)();
  await until(() => sent.length - before >= 2);
  expect(sent.length - before).toBeGreaterThanOrEqual(2);
  wrong.push(...sent.slice(before).map((ask) => invalid("FrameAsk", ask)));
  expect(wrong.filter((one) => one !== null)).toEqual([]);
});

test("every promised token is declared in the kit's tokens and listed in docs/plugins/window.md, the agent's guide naming no other", () => {
  const tokens = readFileSync(join(ROOT, "packages/kit/tokens.css"), "utf8");
  expect(PROMISED.filter((name) => !new RegExp(`(^|[\\s;{])${name}:`, "m").test(tokens))).toEqual([]);
  const doc = readFileSync(join(ROOT, "docs/plugins/window.md"), "utf8");
  const line = doc.split("The promised tokens:")[1]?.split("\n")[0] ?? "";
  expect([...line.matchAll(/`(--[a-z0-9-]+)`/g)].map((m) => m[1])).toEqual(PROMISED);
  // A pane the agent writes outlives the release, so what its guide names is promised.
  const guide = readFileSync(join(ROOT, "agent/skills/taji/references/view-kit.md"), "utf8");
  expect([...guide.matchAll(/`(--[a-z0-9-]+)`/g)].map((m) => m[1]!).filter((name) => !PROMISED.includes(name))).toEqual([]);
});
