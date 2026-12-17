import { registerDom } from "../test/dom";
import { expect, test } from "bun:test";
import { held, useHeld } from "./held";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");

/** A row: its id, and a section head when it starts with `#`. */
const id = (row: string) => row;
const head = (row: string) => row.startsWith("#");
const shown = (ids: string[] | null, order: string[]) => held(ids, order, id, head);

test("ticks that would re-rank change no place, and the held order is then stale", () => {
  expect(shown(["a", "b", "c"], ["c", "a", "b"])).toEqual({ rows: ["a", "b", "c"], stale: true });
  expect(shown(["a", "b", "c"], ["a", "b", "c"])).toEqual({ rows: ["a", "b", "c"], stale: false });
});

test("null ids take the true order: a head click freezes it", () => {
  expect(shown(null, ["c", "a", "b"])).toEqual({ rows: ["c", "a", "b"], stale: false });
});

test("a row that leaves is dropped and the rest keep their places", () => {
  expect(shown(["a", "b", "c"], ["c", "a"])).toEqual({ rows: ["a", "c"], stale: true });
});

test("a row that joins goes after the row the true order puts before it, within its block", () => {
  // Held: # x under its head; the true order now ranks c, a, b in the first block and puts the joiner j after a.
  expect(shown(["a", "b", "c", "#s", "x"], ["c", "a", "j", "b", "#s", "x"]).rows).toEqual(["a", "j", "b", "c", "#s", "x"]);
  // First in its block: before the held rows, after its head.
  expect(shown(["a", "#s", "x", "y"], ["a", "#s", "j", "y", "x"]).rows).toEqual(["a", "#s", "j", "x", "y"]);
  // Two joiners in a row keep the true order between them.
  expect(shown(["b", "a"], ["a", "j", "k", "b"]).rows).toEqual(["b", "a", "j", "k"]);
});

test("a row moved to another block takes its sorted place there", () => {
  expect(shown(["a", "b", "#s", "x", "y"], ["b", "#s", "y", "a", "x"]).rows).toEqual(["b", "#s", "x", "y", "a"]);
});

/** The hook under a root, its rows and staleness read after each render. */
function mount(order: string[], sort: unknown) {
  const seen: { rows: readonly string[]; stale: boolean; click: (sorted: boolean, step: () => void) => void }[] = [];
  function Probe(props: { order: string[]; sort: unknown }) {
    seen.push(useHeld(props.order, props.sort, id, head));
    return null;
  }
  const root = createRoot(document.createElement("div"));
  const render = (next: string[], by: unknown) => act(() => root.render(<Probe order={next} sort={by} />));
  render(order, sort);
  return { render, last: () => seen.at(-1)! };
}

test("the hook holds until a head click; a stale sorted head re-sorts, a fresh one steps", async () => {
  const down = { col: "chg", dir: -1 };
  const { render, last } = mount(["c", "a", "b"], down);
  expect(last().rows).toEqual(["c", "a", "b"]);
  await render(["a", "b", "c"], down);
  expect(last()).toMatchObject({ rows: ["c", "a", "b"], stale: true });

  let stepped = 0;
  await act(() => last().click(true, () => stepped++));
  expect(stepped).toBe(0);
  expect(last()).toMatchObject({ rows: ["a", "b", "c"], stale: false });

  last().click(true, () => stepped++);
  expect(stepped).toBe(1);
  last().click(false, () => stepped++);
  expect(stepped).toBe(2);

  const up = { col: "chg", dir: 1 };
  await render(["c", "b", "a"], up);
  expect(last()).toMatchObject({ rows: ["c", "b", "a"], stale: false });
  await render(["a", "b", "c"], null);
  expect(last()).toMatchObject({ rows: ["a", "b", "c"], stale: false });
});
