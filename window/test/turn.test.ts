import { expect, test } from "bun:test";
import { inTurn } from "../src/turn";

/** A page's `loadURL` as Electron settles it: a load begun while another is in flight ends on that one's abort. `land` finishes the load in flight. */
function contents() {
  let flying: { url: string; done: () => void } | null = null;
  const shown: string[] = [];
  const loadURL = (url: string) =>
    new Promise<void>((done, fail) => {
      if (flying) fail(new Error(` (-3) loading '${flying.url}'`));
      flying = { url, done };
    }).then(() => void shown.push(url));
  const land = () => {
    const landing = flying;
    flying = null;
    landing?.done();
  };
  return { loadURL, land, shown };
}

const tick = () => new Promise((wake) => setTimeout(wake, 0));

test("a page asked for while the starting page still loads is loaded after it, not ended on its abort", async () => {
  const page = contents();
  const load = inTurn(page.loadURL);
  void load("data:starting");
  const app = load("http://127.0.0.1:7780/app/");
  await tick();
  page.land();
  await tick();
  page.land();
  await app;
  expect(page.shown).toEqual(["data:starting", "http://127.0.0.1:7780/app/"]);
});

test("without the turn, the same two loads end the page's on the starting page's abort", async () => {
  const page = contents();
  void page.loadURL("data:starting");
  await expect(page.loadURL("http://127.0.0.1:7780/app/")).rejects.toThrow("(-3) loading 'data:starting'");
});

test("a load that failed does not hold the next one back, and its own failure is its caller's", async () => {
  const load = inTurn((url) => (url === "bad" ? Promise.reject(new Error("refused")) : Promise.resolve()));
  await expect(load("bad")).rejects.toThrow("refused");
  await load("good");
});
