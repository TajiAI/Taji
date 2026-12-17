import { afterAll, afterEach, beforeAll, beforeEach, expect, jest, test } from "bun:test";
import { QueryObserver } from "@tanstack/react-query";
import { invalidate, lastSeq, read, whenSeen } from "@taji/plugin";
import { until } from "@taji/kit/test/until";
import { queryClient } from "@taji/plugin/window";
import { fixture as kernel, heard } from "@taji/plugin/test";
import { addHorizontal, addTrendline, setAnchors, type Anchors } from "./acts";
import { acked, deleteDrawing, moveDrawing, nextZ, onAck, placeDrawing, relabelDrawing, restyleDrawing, seated, stillOwed, type Pending } from "./drawact";
import { drawnObjects, type DrawnObject, type ObjectBody, type ObjectRow } from "./objects";

const fixture = kernel<{ annotation: { id: string } & Record<string, unknown> }>("wire/desk-drawing.json");
const DESK = "01994f5c-8f00-7000-8000-00000000cafe";
const CHART = `desk/${DESK}/chart/1`;
const LIST = `${CHART}/objects`;
const NEW = "01994f5c-8f00-7000-8000-0000000a0002";
const OLD = "01994f5c-8f00-7000-8000-0000000a0001";
const node = (id: string) => `${LIST}/${id}`;

// A kernel behind `fetch`: each post waits for the test to answer it; a read answers what `tree` holds and is counted.
type Posted = { path: string; body: unknown; answer: (status: number, body?: unknown) => void };
let posts: Posted[] = [];
let reads: string[] = [];
let tree: Record<string, unknown> = {};
/** A read of a gated path answers what the tree held when asked, once its gate opens. */
let gates: Record<string, Promise<void>> = {};
const real = globalThis.fetch;
beforeAll(
  () =>
    void (globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = String(input);
      if (path.startsWith("/read/")) {
        const at = path.slice("/read/".length);
        reads.push(at);
        const answer = tree[at];
        await gates[at];
        return answer !== undefined ? Response.json(answer) : Response.json({ error: "no_node" }, { status: 404 });
      }
      return new Promise<Response>((done, fail) => {
        init?.signal?.addEventListener("abort", () => fail(init.signal?.reason));
        posts.push({
          path,
          body: JSON.parse(String(init?.body)),
          answer: (status, body) => done(Response.json(body ?? (status === 200 ? {} : { error: "declined" }), { status })),
        });
      });
    }) as typeof fetch),
);
afterAll(() => void (globalThis.fetch = real));
afterEach(async () => {
  for (let round = 0; round < 8; round += 1) {
    posts.forEach((one) => one.answer(200));
    await until(() => true);
  }
});

const LINE = { hline: "#dbdbdb", stroke: 1 };
const hline: ObjectBody = seated(addHorizontal(CHART, 63, { color: "#3b82f6", opacity: 1, width: "medium", line_style: "solid" }).body as never, OLD, DESK, 0);

/** The list and each body read by an active observer, as the pane reads them, so an invalidate rereads them. */
let stops: (() => void)[] = [];
const watch = (path: string) => stops.push(new QueryObserver(queryClient, { queryKey: ["read", path], queryFn: ({ signal }) => read(path, signal) }).subscribe(() => {}));
beforeEach(() => {
  stops.forEach((stop) => stop());
  stops = [];
  posts = [];
  reads = [];
  gates = {};
  queryClient.clear();
  tree = { [LIST]: [{ id: OLD, kind: "horizontal", node: node(OLD) }], [node(OLD)]: hline };
  queryClient.setQueryData(["read", LIST], tree[LIST]);
  queryClient.setQueryData(["read", node(OLD)], hline);
  watch(LIST);
  watch(node(OLD));
});

const posted = (n: number) => until(() => posts.length >= n);
const readsOf = (path: string) => reads.filter((one) => one === path).length;
/** No read in flight, and the turn after the last one's answer has run. */
const idle = () => until(() => queryClient.isFetching() === 0);
const cached = (path: string) => queryClient.getQueryData(["read", path]);
const bodyOf = (id: string) => cached(node(id)) as ObjectBody | undefined;
/** What the canvas draws off the cache, as `Pane.tsx` composes it. */
const drawn = (): DrawnObject[] => {
  const rows = (cached(LIST) as ObjectRow[] | undefined) ?? [];
  return drawnObjects([], rows, rows.map((row) => bodyOf(row.id)), LINE).objects;
};
const trend = addTrendline(CHART, { kind: "time_price", time: 100, price: 10 }, { kind: "time_price", time: 200, price: 20 }, { color: "#dbdbdb", opacity: 1, width: "thin", line_style: "solid" }, false);
const ghostOf = (id: string | null): Pending => ({ cid: "ghost:1", at: "AAPL|1D", shape: { id: "ghost:1", kind: "horizontal", price: 1, label: null, color: "#fff", opacity: 1, dashed: false, width: 1 }, id });
/** The trendline is on screen: the canvas's, or the pane's ghost while it is still owed. */
const shown = (held: Pending[]) => drawn().some((o) => o.kind === "trendline") || stillOwed(held, "AAPL|1D", bodyOf).length > 0;

test("the body composed for a new drawing is the fixture's, field for field", () => {
  const added = addHorizontal(CHART, 63, { color: "#3b82f6", opacity: 1, width: "medium", line_style: "solid" }, "the 63 shelf").body as never;
  const want = { ...fixture.annotation, primitive: { kind: "horizontal", payload: { anchor: { kind: "price_only", price: 63 } } }, scope: { kind: "desk" } };
  // The kernel's price is a decimal string; the window posts and reads a number.
  expect(seated({ ...(added as object), scope: { kind: "desk" } } as never, fixture.annotation.id, DESK, 0)).toEqual(want as never);
  expect(Object.keys(seated(added, OLD, DESK, 0)).sort()).toEqual(Object.keys(fixture.annotation).sort());
});

test("a new drawing paints over the chart's others: z one past the highest, 0 for the first", () => {
  expect(nextZ(CHART)).toBe(1);
  queryClient.setQueryData(["read", node(OLD)], { ...hline, z_index: 4 });
  expect(nextZ(CHART)).toBe(5);
  queryClient.setQueryData(["read", LIST], []);
  expect(nextZ(CHART)).toBe(0);
});

test("a placed shape is on screen before its post is answered, through the reply, and after the kernel's push rereads the list", async () => {
  let held = [ghostOf(null)];
  const placed = placeDrawing(CHART, DESK, trend);
  await posted(1);
  expect(posts.map((one) => one.path)).toEqual([`/verb/${CHART}/add_annotation`]);
  // Unanswered: the ghost alone holds it.
  expect(drawn().some((o) => o.kind === "trendline")).toBe(false);
  expect(shown(held)).toBe(true);
  // The kernel seats it; its push frames the list after the reply.
  tree[LIST] = [...(tree[LIST] as ObjectRow[]), { id: NEW, kind: "trendline", node: node(NEW) }];
  tree[node(NEW)] = { ...seated(trend.body as never, NEW, DESK, 1), primitive: { kind: "trendline", payload: { a: { kind: "time_price", time: 100, price: "10" }, b: { kind: "time_price", time: 200, price: "20" }, extend_left: false, extend_right: false } } };
  posts[0]!.answer(200, { node: node(NEW) });
  const id = (await placed)!.id;
  expect(id).toBe(NEW);
  // The reply named it: the pane's ghost waits on the body the cache now holds, which the canvas draws.
  held = held.map((one) => ({ ...one, id }));
  expect(bodyOf(NEW)).toEqual(seated(trend.body as never, NEW, DESK, 1) as never);
  expect(drawn().filter((o) => o.kind === "trendline")).toHaveLength(1);
  expect(stillOwed(held, "AAPL|1D", bodyOf)).toEqual([]);
  expect(shown(held)).toBe(true);
  // The pane reads the new body; the kernel's push frames the list, which rereads it and every body under it.
  watch(node(NEW));
  reads = [];
  await invalidate(LIST);
  expect(reads.sort()).toEqual([LIST, node(OLD), node(NEW)].sort());
  expect(drawn().filter((o) => o.kind === "trendline").map((o) => o.id)).toEqual([NEW]);
});

test("a place answers the seq of the frame its reply names, on which the pane releases its ghost; a reply naming none answers 0", async () => {
  const named = placeDrawing(CHART, DESK, trend);
  await posted(1);
  posts[0]!.answer(200, { node: node(NEW), seq: 1_793_000_000_000_041 });
  expect(await named).toEqual({ id: NEW, seq: 1_793_000_000_000_041 });
  const bare = placeDrawing(CHART, DESK, trend);
  await posted(2);
  posts[1]!.answer(200, { node: node(NEW) });
  expect(await bare).toEqual({ id: NEW, seq: 0 });
});

test("an act's ack runs its release in the act lane's next frame, never in the task the push's reread landed in", async () => {
  let dropped = 0;
  let release = () => {};
  const released = new Promise<void>((done) => (release = done));
  const acked = onAck(0, () => (dropped++, release()));
  await acked;
  expect(dropped).toBe(0);
  await released;
  expect(dropped).toBe(1);
});

test("an ack landing before the body reaches the pane's reads keeps the ghost; the render that draws the body drops it", () => {
  // The ack's frame ran before TanStack told the pane's observers of the reread: no body for the new id yet.
  queryClient.setQueryData(["read", node(NEW)], undefined);
  const held: Pending[] = [{ ...ghostOf(NEW), owed: true }];
  const marked = acked(held, (one) => one.cid === "ghost:1");
  expect(stillOwed(marked, "AAPL|1D", bodyOf)).toBe(marked);
  expect(shown(marked)).toBe(true);
  queryClient.setQueryData(["read", node(NEW)], seated(trend.body as never, NEW, DESK, 1));
  expect(stillOwed(marked, "AAPL|1D", bodyOf)).toEqual([]);
  // Owed an ack, a ghost outlasts its body's render; one `gone` does not pick is left owed.
  expect(stillOwed(held, "AAPL|1D", bodyOf)).toBe(held);
  expect(acked(held, () => false)).toBe(held);
});

test("a delete takes the drawing off the list before its post, the 200 leaves it off, a refusal puts it back", async () => {
  const before = cached(LIST);
  const done = deleteDrawing(CHART, OLD, { path: `${CHART}/delete_object`, body: { id: OLD } });
  expect(cached(LIST)).toEqual([]);
  expect(drawn()).toEqual([]);
  await posted(1);
  expect(posts.map((one) => [one.path, one.body])).toEqual([[`/verb/${CHART}/delete_object`, { id: OLD }]]);
  posts[0]!.answer(409);
  expect((await done).status).toBe(409);
  expect(cached(LIST)).toEqual(before);
  const again = deleteDrawing(CHART, OLD, { path: `${CHART}/delete_object`, body: { id: OLD } });
  await posted(2);
  posts[1]!.answer(200, { node: node(OLD) });
  expect((await again).status).toBe(200);
  expect(cached(LIST)).toEqual([]);
});

test("the ghost is dropped only once the body is in the cache, never on the reply alone", async () => {
  // The kernel's push read the list before the reply landed: the row is there, its body not yet read.
  queryClient.setQueryData(["read", LIST], [...(tree[LIST] as ObjectRow[]), { id: NEW, kind: "trendline", node: node(NEW) }]);
  queryClient.setQueryData(["read", node(NEW)], undefined);
  const held = [ghostOf(NEW)];
  expect(stillOwed(held, "AAPL|1D", bodyOf)).toBe(held);
  expect(drawn().some((o) => o.kind === "trendline")).toBe(false);
  queryClient.setQueryData(["read", node(NEW)], seated(trend.body as never, NEW, DESK, 1));
  expect(stillOwed(held, "AAPL|1D", bodyOf)).toEqual([]);
  expect(drawn().some((o) => o.kind === "trendline")).toBe(true);
  // The reply after the push's read keeps the kernel's body and lists the row once.
  const pushed = bodyOf(NEW);
  const placed = placeDrawing(CHART, DESK, trend);
  await posted(1);
  posts[0]!.answer(200, { node: node(NEW) });
  await placed;
  expect(bodyOf(NEW)).toBe(pushed);
  expect((cached(LIST) as ObjectRow[]).filter((row) => row.id === NEW)).toHaveLength(1);
  // One drawn on another symbol or interval is never owed.
  expect(stillOwed([ghostOf(null)], "MSFT|1D", bodyOf)).toEqual([]);
});

test("a refused place leaves the cache alone, answers null and rereads the list once", async () => {
  const before = cached(LIST);
  const placed = placeDrawing(CHART, DESK, trend);
  await posted(1);
  reads = [];
  posts[0]!.answer(409);
  expect(await placed).toBeNull();
  await until(() => readsOf(LIST) > 0);
  await idle();
  expect(reads.filter((one) => one === LIST)).toEqual([LIST]);
  expect(cached(LIST)).toEqual(before);
  expect(bodyOf(NEW)).toBeUndefined();
});

test("a move patches the body's anchors before its post, keeps the payload's other fields, and a refusal restores them", async () => {
  const moved: Anchors = { kind: "horizontal", payload: { anchor: { kind: "price_only", price: 70 } } };
  const was = bodyOf(OLD);
  const held: Pending[] = [{ ...ghostOf(OLD), was }];
  const done = moveDrawing(CHART, OLD, moved, setAnchors(CHART, OLD, moved));
  // Synchronously: the patch is in, so the ghost of the move is no longer owed.
  expect(bodyOf(OLD)!.primitive).toEqual({ kind: "horizontal", payload: { anchor: { kind: "price_only", price: 70 } } });
  expect(bodyOf(OLD)!.style).toEqual(was!.style);
  expect(stillOwed(held, "AAPL|1D", bodyOf)).toEqual([]);
  await posted(1);
  expect(posts.map((one) => [one.path, one.body])).toEqual([[`/verb/${CHART}/set_anchors`, { id: OLD, anchors: moved }]]);
  posts[0]!.answer(409);
  expect((await done).status).toBe(409);
  expect(bodyOf(OLD)!.primitive).toEqual(was!.primitive);
});

test("a 200 leaves the moved anchors for the kernel's push, nothing reread", async () => {
  const moved: Anchors = { kind: "trendline", payload: { a: { kind: "time_price", time: 1, price: 2 }, b: { kind: "time_price", time: 3, price: 4 } } };
  queryClient.setQueryData(["read", node(OLD)], { ...hline, primitive: { kind: "trendline", payload: { a: {}, b: {}, extend_left: true, extend_right: false } } });
  const done = moveDrawing(CHART, OLD, moved, setAnchors(CHART, OLD, moved));
  await posted(1);
  reads = [];
  posts[0]!.answer(200);
  await done;
  await idle();
  expect(reads).toEqual([]);
  expect(bodyOf(OLD)!.primitive).toEqual({ kind: "trendline", payload: { ...moved.payload, extend_left: true, extend_right: false } } as never);
});

test("the kernel's frame landing before the reply, its list read held across it, still leaves the kernel's body cached", async () => {
  const placed = placeDrawing(CHART, DESK, trend);
  await posted(1);
  // The kernel seats it and frames the list before it replies; the list's reread is still out when the reply lands.
  const kernels = { ...seated(trend.body as never, NEW, DESK, 7), primitive: { kind: "trendline", payload: { a: { kind: "time_price", time: 100, price: "10" }, b: { kind: "time_price", time: 200, price: "20" }, extend_left: false, extend_right: false } } };
  tree[LIST] = [...(tree[LIST] as ObjectRow[]), { id: NEW, kind: "trendline", node: node(NEW) }];
  tree[node(NEW)] = kernels;
  let open = () => {};
  gates[LIST] = new Promise<void>((resolve) => (open = resolve));
  const listReads = readsOf(LIST);
  const framed = invalidate(LIST);
  await until(() => readsOf(LIST) > listReads);
  posts[0]!.answer(200, { node: node(NEW) });
  expect((await placed)?.id).toBe(NEW);
  // The composed body stands in meanwhile, so the canvas has it.
  expect(drawn().filter((o) => o.kind === "trendline")).toHaveLength(1);
  open();
  await framed;
  // The pane, now holding the row, reads the body: the kernel's, decimal prices and its z.
  watch(node(NEW));
  await until(() => readsOf(node(NEW)) > 0);
  await idle();
  expect(reads).toContain(node(NEW));
  expect(bodyOf(NEW)).toEqual(kernels as never);
});

test("a body read begun before a move lands under the move's anchors, and the list read begun before a place keeps its row", async () => {
  const moved: Anchors = { kind: "horizontal", payload: { anchor: { kind: "price_only", price: 70 } } };
  let open = () => {};
  gates[node(OLD)] = new Promise<void>((resolve) => (open = resolve));
  const oldReads = readsOf(node(OLD));
  const early = invalidate(node(OLD));
  await until(() => readsOf(node(OLD)) > oldReads);
  const done = moveDrawing(CHART, OLD, moved, setAnchors(CHART, OLD, moved));
  open();
  await early;
  expect(bodyOf(OLD)!.primitive).toEqual(moved as never);
  await posted(1);
  posts[0]!.answer(200);
  await done;

  gates[LIST] = new Promise<void>((resolve) => (open = resolve));
  const listReads = readsOf(LIST);
  const listed = invalidate(LIST);
  await until(() => readsOf(LIST) > listReads);
  const placed = placeDrawing(CHART, DESK, trend);
  await posted(2);
  posts[1]!.answer(200, { node: node(NEW) });
  expect((await placed)?.id).toBe(NEW);
  open();
  await listed;
  expect((cached(LIST) as ObjectRow[]).map((row) => row.id)).toEqual([OLD, NEW]);
  expect(drawn().filter((o) => o.kind === "trendline")).toHaveLength(1);
});

const BLUE = { color: "#3b82f6", opacity: 1, width: "medium", line_style: "solid" } as const;
const RED = { color: "#ef444480", opacity: 0.5, width: "thick", line_style: "dashed" } as const;

test("a restyle wears the style before its post, as the kernel seats it, the words' rows kept, and a 409 restores it", async () => {
  const words = { color: "#ffffff", size: 14, bold: false, italic: false, background: null, border: null, border_width: 0, wrap: false, title: null, visibility: null };
  queryClient.setQueryData(["read", node(OLD)], { ...hline, style: { ...hline.style, text: words } });
  const was = bodyOf(OLD);
  const done = restyleDrawing(CHART, OLD, RED);
  // Synchronously: the packed colour and the width's pixels, as `seated` reads the kernel's back.
  expect(bodyOf(OLD)!.style).toEqual({ ...seated({ ...(trend.body as object), style: RED } as never, OLD, DESK, 0).style, text: words });
  expect(bodyOf(OLD)!.primitive).toEqual(was!.primitive);
  await posted(1);
  expect(posts.map((one) => [one.path, one.body])).toEqual([[`/verb/${CHART}/update_annotation`, { id: OLD, patch: { style: RED } }]]);
  posts[0]!.answer(409);
  expect((await done).status).toBe(409);
  expect(bodyOf(OLD)!.style).toEqual(was!.style);
});

test("a relabel says its words before its post, and a 409 restores the old ones", async () => {
  const was = bodyOf(OLD)!.label;
  const done = relabelDrawing(CHART, OLD, "the 70 shelf");
  expect(bodyOf(OLD)!.label).toBe("the 70 shelf");
  expect(drawn().find((o) => o.id === OLD)?.label).toBe("the 70 shelf");
  await posted(1);
  expect(posts.map((one) => [one.path, one.body])).toEqual([[`/verb/${CHART}/update_annotation`, { id: OLD, patch: { label: { set: "the 70 shelf" } } }]]);
  posts[0]!.answer(409);
  expect((await done).status).toBe(409);
  expect(bodyOf(OLD)!.label).toBe(was);
});

test("a restyle's 200 naming a seq holds the style over a read until that frame's reread, the kernel's body, lands", async () => {
  const seq = lastSeq() + 100;
  const done = restyleDrawing(CHART, OLD, RED);
  await posted(1);
  posts[0]!.answer(200, { node: node(OLD), seq });
  await done;
  // Read before the frame: the kernel's answer may not hold the restyle yet, so the style stands over it.
  await invalidate(node(OLD));
  expect(bodyOf(OLD)!.style?.width).toBe(2.5);
  // The node's envelope, then its undo's, as the kernel may drain them apart: the second settles it.
  const kernels = { ...hline, style: { color: 0x80ef4444, line_style: "dashed", opacity: 0.5, width: 2.5 } };
  tree[node(OLD)] = kernels;
  heard("changed", { seq: seq - 1, paths: [{ path: node(OLD) }] });
  heard("changed", { seq, paths: [{ path: `desk/${DESK}/undo` }] });
  await whenSeen(seq);
  await until(() => bodyOf(OLD)?.style?.color === kernels.style.color);
  expect(bodyOf(OLD)).toEqual(kernels as never);
  // Acked: a read since is the kernel's answer, even one the restyle is not in.
  tree[node(OLD)] = hline;
  await invalidate(node(OLD));
  expect(bodyOf(OLD)).toEqual(hline);
});

test("an ack whose frame is lost runs its release once its bound has passed", async () => {
  let dropped = 0;
  jest.useFakeTimers();
  try {
    void onAck(lastSeq() + 100, () => dropped++, 20);
    jest.advanceTimersByTime(19);
    expect(dropped).toBe(0);
    jest.advanceTimersByTime(1);
    // The bound has passed: the release waits on promise turns and the act lane's next frame, no further time.
    for (let turns = 0; turns < 10 && dropped === 0; turns++) {
      await Promise.resolve();
      jest.advanceTimersByTime(0);
    }
    expect(dropped).toBe(1);
  } finally {
    jest.useRealTimers();
  }
});
