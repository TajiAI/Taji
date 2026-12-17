import { expect, test } from "bun:test";
import { type FilmState, merge } from "./state";

test("a patch replaces each key it holds, null clears it, and the rest stand", () => {
  const was: FilmState = { composer: { text: "Build" } };
  expect(merge(was, { composer: null })).toEqual({ composer: null });
  expect(merge(was, {})).toEqual(was);
  const composer = { text: "Build my", shots: [{ name: "TradingView", src: "data:," }] };
  expect(merge(was, { composer })).toEqual({ ...was, composer });
  expect(merge(was, { composer: null }).composer).toBeNull();
});
