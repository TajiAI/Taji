import { expect, test } from "bun:test";
import { mountIn, registerDom } from "@taji/kit/test/dom";
import type { Columns } from "../layer/contract";

registerDom();
const { act } = await import("react");
const { Chart, treemap } = await import("../chart");
const { queryClient } = await import("../state/store");
const { served } = await import("./boot");
const { capped, renderedOf, TEXT_BYTES } = await import("./rendered");

// happy-dom lays nothing out: the plot reads its size from this observer.
globalThis.ResizeObserver = class {
  constructor(private seen: ResizeObserverCallback) {}
  observe() {
    this.seen([{ contentRect: { width: 400, height: 200 } } as ResizeObserverEntry], this as unknown as ResizeObserver);
  }
  unobserve() {}
  disconnect() {}
};

type Row = { symbol: string; weight: number };

test("a Chart over three rows answers its own label and one label a rect, each its tooltip's names and values", async () => {
  const rows = { length: 3, symbol: ["AAA", "BBB", "CCC"], weight: Float64Array.from([3, 2, 1]) } as Columns<Row>;
  const host = await mountIn(<Chart label="Members" rows={rows} shapes={(size, tokens) => treemap(rows, { size: "weight" }, size, tokens)} />);
  expect(renderedOf(host).labels).toEqual(["Members", "Symbol AAA, Weight 3", "Symbol BBB, Weight 2", "Symbol CCC, Weight 1"]);
});

test("a label under an element drawn with display none is left out", async () => {
  const host = await mountIn(
    <div>
      <span aria-label="shown">a</span>
      <div style={{ display: "none" }}>
        <span aria-label="hidden">b</span>
      </div>
    </div>,
  );
  expect(renderedOf(host)).toEqual({ text: "a", labels: ["shown"], truncated: false });
});

test("70 KiB of text is cut at 64 KiB, on a character's edge, with truncated", async () => {
  const host = await mountIn(<p>{"é".repeat(35 * 1024)}</p>);
  const { text, truncated } = renderedOf(host);
  expect(new TextEncoder().encode(text).length).toBe(TEXT_BYTES);
  expect(text).toBe("é".repeat(32 * 1024));
  expect(truncated).toBe(true);
});

test("capped keeps text a string, at most 2,000 labels and strings alone, each cut marked truncated", () => {
  expect(capped({ text: 42, labels: [] })).toEqual({ text: "", labels: [], truncated: true });
  const many = capped({ text: "", labels: Array.from({ length: 3000 }, (_, i) => `l${i}`) });
  expect([many.labels.length, many.labels[1999], many.truncated]).toEqual([2000, "l1999", true]);
  expect(capped({ text: "t", labels: ["a", { toString: () => "b" }, "c"] })).toEqual({ text: "t", labels: ["a", "c"], truncated: true });
  expect(capped({ text: "t", labels: ["x".repeat(300)] })).toEqual({ text: "t", labels: ["x".repeat(200)], truncated: true });
  expect(capped({ text: "t", labels: ["a"] })).toEqual({ text: "t", labels: ["a"], truncated: false });
});

test("rendered reads the frame's root once its query client's read has landed", async () => {
  const root = document.body.appendChild(Object.assign(document.createElement("div"), { id: "root" }));
  let land!: () => void;
  const read = queryClient.fetchQuery({ queryKey: ["rendered.dom.test"], queryFn: () => new Promise<number>((done) => (land = () => done(1))) });
  let answered = false;
  const answer = served({ id: "p" }, () => {}, Promise.resolve())
    .rendered()
    .finally(() => (answered = true));
  await act(() => new Promise((turn) => setTimeout(turn, 50)));
  expect(answered).toBe(false);
  root.textContent = "drawn";
  await act(async () => land());
  await read;
  expect(await answer).toEqual({ text: "drawn", labels: [], truncated: false });
  root.remove();
});
