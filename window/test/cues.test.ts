import { expect, test } from "bun:test";
import { cues } from "../src/cues";

const ACCT = "alpaca_paper_0000107";

/** An `events` row of `kind` by `source`, the fields cues do not read left out. */
const row = (seq: number, kind: string, source: unknown = { Seat: "orb" }) => ({ seq, kind, source, title: `${kind} on AAPL`, account: null });
/** A `plugin` row `quiet` added, a notice or not. */
const pluginRow = (seq: number, notice: boolean) => ({ ...row(seq, "plugin", null), plugin: "quiet", notice });

/** A kernel of `nodes` by path, a clock moved by hand, and each sound played. */
function kernel(nodes: Record<string, unknown>) {
  const played: [string, number][] = [];
  const parked: string[] = [];
  let at = 0;
  const waiting: [number, () => void][] = [];
  const heard = cues(
    async (path) => (path in nodes ? { status: 200, body: nodes[path] } : { status: 404, body: null }),
    (sound, volume) => played.push([sound, volume]),
    (title) => parked.push(title),
    () => at,
    (ms, then) => void waiting.push([at + ms, then]),
  );
  // Frames land in microtasks behind their reads.
  const settle = () => new Promise((done) => setTimeout(done, 0));
  /** The clock moved `ms`, each wait it passes run. */
  const tick = (ms: number) => {
    at += ms;
    for (const [due, then] of waiting.splice(0).filter(([due, then]) => due > at || void then())) waiting.push([due, then]);
  };
  return { nodes, played, parked, heard, settle, tick };
}

const linked = () => ({ link: { accounts: [{ id: ACCT }] }, events: { seq: 10, rows: [] } });

/** The kernel appends `rows`, its node answering every read after the cursor as `GET /read/events?after=` does. */
const append = (k: ReturnType<typeof kernel>, ...rows: ReturnType<typeof row>[]) => {
  const all = [...((k.nodes.events as { rows: ReturnType<typeof row>[] }).rows ?? []), ...rows];
  const seq = all.at(-1)?.seq ?? 10;
  k.nodes.events = { seq, rows: all };
  for (let after = 0; after <= seq; after += 1) k.nodes[`events?after=${after}`] = { seq, rows: all.filter((one) => one.seq > after) };
  k.heard.frame("changed", { path: "events" });
};

test("a seat's order filled plays Filled's sound once, and none when the who map turns seats off", async () => {
  const k = kernel(linked());
  await k.heard.start();
  append(k, row(11, "filled"));
  await k.settle();
  expect(k.played).toEqual([["3 Notes Reverb", 0.5]]);

  const off = kernel({ ...linked(), "ui/settings": { "taji.sounds": { who: { seat: false } } } });
  await off.heard.start();
  append(off, row(11, "filled"));
  await off.settle();
  expect(off.played).toEqual([]);
});

test("rows at or before the baseline never sound, nor does a frame before the baseline is read", async () => {
  const k = kernel({ ...linked(), events: { seq: 10, rows: [row(9, "filled"), row(10, "rejected")] } });
  const started = k.heard.start();
  append(k);
  await started;
  await k.settle();
  expect(k.played).toEqual([]);
});

test("a failed baseline read sounds nothing it missed; the next good read is the baseline", async () => {
  const { events: _, ...rest } = linked();
  const k = kernel(rest);
  await k.heard.start();
  k.nodes.events = { seq: 0, rows: [] };
  append(k, row(9, "filled"), row(10, "rejected"));
  await k.settle();
  expect(k.played).toEqual([]);
  append(k, row(11, "filled"));
  await k.settle();
  expect(k.played).toEqual([["3 Notes Reverb", 0.5]]);
});

test("two frames in a row hear each row once", async () => {
  const k = kernel(linked());
  await k.heard.start();
  append(k, row(11, "filled"));
  k.tick(5000);
  append(k, row(12, "rejected", "Human"));
  await k.settle();
  expect(k.played).toEqual([["3 Notes Reverb", 0.5], ["Fault", 0.5]]);
});

test("a parked act and a relink play nothing; a refusal sounds as a rejection; a plugin's notice rings", async () => {
  const k = kernel(linked());
  await k.heard.start();
  append(k, row(11, "parked", { Agent: "claude" }), row(12, "relink", null), row(13, "refused", "Human"), pluginRow(14, true));
  await k.settle();
  expect(k.played).toEqual([["Fault", 0.5], ["Alarm Clock", 0.5]]);
});

test("a parked act is told once, by its title; one parked before the window opened is not", async () => {
  const k = kernel({ ...linked(), events: { seq: 10, rows: [row(10, "parked", { Agent: "claude" })] } });
  await k.heard.start();
  append(k, { ...row(11, "parked", { Agent: "claude" }), title: "Buy 10 AAPL" }, row(12, "filled"));
  k.heard.frame("changed", { path: "events" });
  await k.settle();
  expect(k.parked).toEqual(["Buy 10 AAPL"]);
});

test("a plugin's row that is no notice plays nothing, however many it adds; its notice plays once", async () => {
  const k = kernel(linked());
  await k.heard.start();
  for (let seq = 11; seq <= 15; seq += 1) {
    append(k, pluginRow(seq, false));
    k.tick(300);
    await k.settle();
  }
  expect(k.played).toEqual([]);
  append(k, pluginRow(16, true));
  await k.settle();
  expect(k.played).toEqual([["Alarm Clock", 0.5]]);
});

test("an exit Taji held that failed is a Fault; a feed that reopens itself is none", async () => {
  const k = kernel(linked());
  await k.heard.start();
  k.heard.frame("failed", { path: "trading/exits", err: "exit feed lapsed on AAPL; reopening" });
  k.heard.frame("failed", { path: "trading/exits", err: "stop on AAPL did not fire: the venue refused" });
  await k.settle();
  expect(k.played).toEqual([["Fault", 0.5]]);
});

test("taji.sounds rules every cue, read again once it changes; the page's own refusal is the user's", async () => {
  const k = kernel({ ...linked(), "ui/settings": { "taji.sounds": { on: false } } });
  await k.heard.start();
  await k.heard.refused();
  expect(k.played).toEqual([]);
  k.nodes["ui/settings"] = { "taji.sounds": { volume: 80, who: { you: true } } };
  await k.heard.refused();
  expect(k.played).toEqual([]);
  k.heard.forget();
  await k.heard.refused();
  expect(k.played).toEqual([["Fault", 0.8]]);
});

const feed = (k: ReturnType<typeof kernel>, state: string) => {
  k.nodes["data/liveness"] = { state };
  k.heard.frame("changed", { path: "data/liveness" });
};

test("a feed lapsed calls at once; back, it chirps once it has stayed live", async () => {
  const k = kernel({ ...linked(), "data/liveness": { state: "live" } });
  await k.heard.start();
  feed(k, "lapsed");
  await k.settle();
  expect(k.played).toEqual([["Calling", 0.5]]);
  feed(k, "live");
  await k.settle();
  k.tick(1000);
  await k.settle();
  expect(k.played).toHaveLength(1);
  k.tick(5000);
  await k.settle();
  expect(k.played).toEqual([["Calling", 0.5], ["Chirpy", 0.5]]);
});

test("a feed re-dialed briefly is a blip; one still re-dialing past DIAL_MS is lost", async () => {
  const k = kernel({ ...linked(), "data/liveness": { state: "live" } });
  await k.heard.start();
  feed(k, "dialing");
  await k.settle();
  feed(k, "live");
  await k.settle();
  k.tick(11_000);
  await k.settle();
  expect(k.played).toEqual([]);
  feed(k, "dialing");
  await k.settle();
  k.tick(11_000);
  await k.settle();
  expect(k.played).toEqual([["Calling", 0.5]]);
});

test("a broker whose reads fail past BROKER_MS is lost, and back once they succeed; a blip is neither", async () => {
  const path = `trading/${ACCT}/account`;
  const k = kernel({ ...linked(), [path]: { refresh_failed: null } });
  await k.heard.start();
  k.nodes[path] = { refresh_failed: { at: "2026-10-27T20:00:00Z", why: "timed out" } };
  k.heard.frame("changed", { path });
  await k.settle();
  k.nodes[path] = { refresh_failed: null };
  k.heard.frame("changed", { path });
  await k.settle();
  k.tick(11_000);
  await k.settle();
  expect(k.played).toEqual([]);
  k.nodes[path] = { refresh_failed: { at: "2026-10-27T20:01:00Z", why: "timed out" } };
  k.heard.frame("changed", { path });
  await k.settle();
  k.tick(11_000);
  await k.settle();
  k.nodes[path] = { refresh_failed: null };
  k.heard.frame("changed", { path });
  await k.settle();
  expect(k.played).toEqual([["Calling", 0.5], ["Chirpy", 0.5]]);
});

test("Taji stopping unasked calls", async () => {
  const k = kernel(linked());
  await k.heard.start();
  await k.heard.stopped();
  expect(k.played).toEqual([["Calling", 0.5]]);
});

test("a cue naming an own sound plays its file", async () => {
  const files: (string | undefined)[] = [];
  const nodes: Record<string, unknown> = { ...linked(), "ui/sounds": [{ name: "Desk bell", file: "desk-bell.wav" }], "ui/settings": { "taji.sounds": { cues: { rejected: { sound: "Desk bell" } } } } };
  const heard = cues(
    async (path) => (path in nodes ? { status: 200, body: nodes[path] } : { status: 404, body: null }),
    (sound, volume, file) => void files.push(`${sound} ${volume} ${file}`),
    () => {},
  );
  await heard.start();
  await heard.refused();
  expect(files).toEqual(["Desk bell 0.5 desk-bell.wav"]);
});
