import { expect, test } from "bun:test";

// The page's globals, as much of them as an ask touches.
const page = { pathname: "/app/", search: "?n=", hash: "" };
const heard: (() => void)[] = [];
Object.assign(globalThis, {
  location: page,
  history: {
    replaceState: (_s: unknown, _t: string, url: string) => Object.assign(page, { pathname: url, search: "", hash: "" }),
  },
  addEventListener: (event: string, hear: () => void) => event === "hashchange" && heard.push(hear),
});
const { onAsked, openedForm, openedTarget, readOpening } = await import("./asked");

const ask = (hash: string) => {
  page.hash = hash;
  for (const hear of heard) hear();
};

test("a later #form= is an ask the page hears in place", () => {
  readOpening();
  expect(openedForm()).toBe(null);
  let asks = 0;
  onAsked(() => asks++);

  ask("#form=vault");
  expect(openedForm()).toBe("vault");
  expect(page.pathname + page.search + page.hash).toBe("/app/");
  expect(asks).toBe(1);

  // Any other word is the sheet's to answer, "No such form" for one no form is.
  ask("#form=nonesuch");
  expect(openedForm()).toBe("nonesuch");

  expect(openedTarget()).toBe(null);
  ask("#form=nonesuch&target=desk/name");
  expect(openedForm()).toBe("nonesuch");
  expect(openedTarget()).toBe("desk/name");
});
