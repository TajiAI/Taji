import { expect, test } from "bun:test";
import { bounded } from "./bounded";

test("a call that answers past its bound fails at the bound, naming its phase", async () => {
  const late = new Promise((done) => setTimeout(done, 2_000));
  await expect(bounded("settle", late, 50)).rejects.toThrow("settle gave no answer in 50 ms");
}, 1000);

test("an answer in time is the call's own, its refusal too", async () => {
  expect(await bounded("touch", Promise.resolve(7), 1000)).toBe(7);
  await expect(bounded("touch", Promise.reject(new Error("refused")), 1000)).rejects.toThrow("refused");
});
