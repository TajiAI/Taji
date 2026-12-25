// A plugin's items over a real MessageChannel: the offer lists them as `<slot>/<id>` and the host's agrees check passes,
// the host's `item` call runs `run` with the slot's arguments (`MenuAt` for `chart.menu@1`, `(arg, CommandAt)` for
// `composer.command@1`), `chart.menu@1` rejections go through `say`, and `composer.command@1` rejections return to the caller.
import { afterEach, expect, test } from "bun:test";
import type { CommandAt, Item, MenuAt, Plugin } from "../plugin";
import { items, register, setInstalled } from "../plugin";
import { Refused } from "../state/wire";
import { bound } from "../ui/host";
import { API, connect, type Channel } from "./channel";
import { offerOf, served } from "./boot";
import { serve, type Seat } from "./host";

const AT: MenuAt = { chart: "desk/d/chart/1", symbol: "AAPL", price: "190.10", time: 1_700_000_000 };
const COMMAND_AT: CommandAt = { deskId: "d", chart: "desk/d/chart/1" };
const item = (id: string, run: Extract<Item, { slot: "chart.menu@1" }>["run"], order = 0): Item => ({ slot: "chart.menu@1", id, order, label: id, run });
const command = (id: string, run: Extract<Item, { slot: "composer.command@1" }>["run"], order = 0): Item => ({ slot: "composer.command@1", id, order, label: id, run });

const channels: Channel[] = [];
const said: string[] = [];
afterEach(() => {
  for (const channel of channels.splice(0)) channel.close();
  said.length = 0;
  delete bound.say;
});

/** The host's `item` call on `plugin`'s frame, its `hello` already agreed. */
function home(plugin: Plugin) {
  const offer = offerOf(plugin);
  const seat: Seat = { plugin: plugin.id, grant: { name: plugin.id, verbs: [], claims: [], reads: [], offer, written: false, trades: false }, chart: () => null, linked: () => false, mount() {}, off() {}, fault() {}, focused: () => true, key() {}, overlay() {}, pointer() {}, picked: () => () => {}, kept: () => null, keep() {} };
  const { port1, port2 } = new MessageChannel();
  const toFrame = connect(port1, serve(seat, new Set()));
  const toHost = connect(port2, served(plugin, () => {}, Promise.resolve()));
  channels.push(toFrame, toHost);
  return { toFrame, toHost, offer };
}

test("a plugin with items offers them as <slot>/<id>, sorted, and the manifest-agrees check passes", async () => {
  const plugin: Plugin = { id: "p", items: [item("p.zed", () => {}), item("p.mark", () => {})] };
  const { toHost, offer } = home(plugin);
  expect(offer).toEqual({ id: "p", panes: [], items: ["chart.menu@1/p.mark", "chart.menu@1/p.zed"] });
  await toHost.call("hello", { api: API, offer });
  const other = home({ id: "p", items: [item("p.mark", () => {})] });
  const refused = await other.toHost.call("hello", { api: API, offer }).then(
    () => null,
    (e: unknown) => e as Refused,
  );
  expect(refused?.body).toEqual({ error: "manifest", reason: "p's bundle and its taji-plugin.toml disagree on items" });
});

test("an item call runs the item's run with the MenuAt", async () => {
  const ran: MenuAt[] = [];
  const { toFrame } = home({ id: "p", items: [item("p.mark", (at) => void ran.push(at)), item("p.other", () => void ran.push({ ...AT, symbol: "wrong" }))] });
  await toFrame.call("item", "chart.menu@1", "p.mark", AT);
  expect(ran).toEqual([AT]);
});

test("a rejecting run is said, and the call itself answers", async () => {
  bound.say = (note) => void said.push(note);
  const { toFrame } = home({ id: "p", items: [item("p.mark", () => Promise.reject(new Error("no symbol to mark")))] });
  await toFrame.call("item", "chart.menu@1", "p.mark", AT);
  expect(said).toEqual(["no symbol to mark"]);
});

test("a composer.command@1 item offers itself, runs with (arg, at), and returns a rejection to the caller", async () => {
  const ran: [string, CommandAt][] = [];
  const plugin: Plugin = {
    id: "p",
    items: [
      command("p.go", (arg, at) => void ran.push([arg, at])),
      command("p.fail", () => Promise.reject(new Error("no such set"))),
      command("p.refuse", () => Promise.reject(new Refused("desk/d/layout/popup", 409, { error: "popup_open", reason: "another popup is open" }))),
    ],
  };
  const { toHost, toFrame, offer } = home(plugin);
  expect(offer).toEqual({ id: "p", panes: [], items: ["composer.command@1/p.fail", "composer.command@1/p.go", "composer.command@1/p.refuse"] });
  await toHost.call("hello", { api: API, offer });

  const other = home({ id: "p", items: [command("p.go", () => {})] });
  const mismatch = await other.toHost.call("hello", { api: API, offer }).then(
    () => null,
    (e: unknown) => e as Refused,
  );
  expect(mismatch?.body).toEqual({ error: "manifest", reason: "p's bundle and its taji-plugin.toml disagree on items" });

  await toFrame.call("item", "composer.command@1", "p.go", { arg: "perf", at: COMMAND_AT });
  expect(ran).toEqual([["perf", COMMAND_AT]]);

  bound.say = (note) => void said.push(note);
  const err = await toFrame.call("item", "composer.command@1", "p.fail", { arg: "bad", at: COMMAND_AT }).then(
    () => null,
    (e: unknown) => e,
  );
  expect(err).toBeInstanceOf(Error);
  expect((err as Error).message).toBe("no such set");
  expect(said).toEqual([]);

  const refused = await toFrame.call("item", "composer.command@1", "p.refuse", { arg: "", at: COMMAND_AT }).then(
    () => null,
    (e: unknown) => e,
  );
  expect(refused).toBeInstanceOf(Refused);
  expect((refused as Refused).status).toBe(409);
  expect((refused as Refused).body).toEqual({ error: "popup_open", reason: "another popup is open" });
  expect(said).toEqual([]);
});

test("items(slot) reads compiled-in then installed, each by order", () => {
  const run = () => {};
  register([{ id: "it-built", items: [item("it-built.b", run, 2), item("it-built.a", run, 1), command("it-built.cmd", run, 1)] }]);
  setInstalled([{ id: "it-in", items: [item("it-in.z", run, 0), command("it-in.cmd", run, 0)] }]);
  expect(items("chart.menu@1").map((one) => one.id)).toEqual(["it-built.a", "it-built.b", "it-in.z"]);
  expect(items("composer.command@1").map((one) => one.id)).toEqual(["it-built.cmd", "it-in.cmd"]);
  expect(setInstalled([{ id: "it-in2", items: [item("it-built.a", run)] }])).toEqual({ "it-in2": "it-in2's item `chart.menu@1/it-built.a` is taken" });
  expect(setInstalled([{ id: "it-in3", items: [command("it-built.cmd", run)] }])).toEqual({ "it-in3": "it-in3's item `composer.command@1/it-built.cmd` is taken" });
  setInstalled([]);
});
