// `SymbolInput` over a faked symbol search: what it is called, what a pick, a dismissal and the same symbol again each tell, and whom.
import { afterEach, expect, test } from "bun:test";
import { mountIn, press, registerDom } from "@taji/kit/test/dom";

registerDom();
const { act, useState } = await import("react");
const { bindShell } = await import("../../test");
const { SymbolInput } = await import("./SymbolInput");

let unbind = () => {};
afterEach(() => unbind());

/** The search as the shell binds it: open until the test answers it. */
function search() {
  const open: { pick(item: string | null): Promise<void>; fail(why: Error): Promise<void> }[] = [];
  const notes: string[] = [];
  unbind = bindShell({
    pickSymbol: () => new Promise((done, failed) => open.push({ pick: (item) => act(async () => done(item)), fail: (why) => act(async () => failed(why)) })),
    say: (note, refused) => notes.push(refused ? `refused: ${note}` : note),
  });
  return { open, notes };
}
const button = (host: HTMLElement) => host.querySelector<HTMLButtonElement>("button")!;
const named = (host: HTMLElement) => button(host).getAttribute("aria-labelledby")!.split(" ").map((id) => host.querySelector(`[id="${id}"]`)!.textContent).join(" ");

test("the button is named by its label and the symbol it holds, and its label presses it", async () => {
  const { open } = search();
  const host = await mountIn(<SymbolInput label="Compare with" value="equity:NVDA" onValueChange={() => {}} eid="view.sym" />);
  expect(named(host)).toBe("Compare with NVDA");
  expect([button(host).type, button(host).getAttribute("aria-haspopup"), button(host).dataset.eid]).toEqual(["button", "dialog", "view.sym"]);
  await press(host.querySelector("label")!);
  expect(open).toHaveLength(1);
});

test("an option reads as its words, never its item", async () => {
  const host = await mountIn(<SymbolInput label="Contract" value="option:NVDA  261218C00200000" onValueChange={() => {}} />);
  expect(button(host).textContent).toContain("NVDA");
  expect(button(host).textContent).not.toContain("option:");
});

test("a pick tells its item, once; a dismissed search and the same symbol again tell nothing", async () => {
  const { open } = search();
  const told: string[] = [];
  function Field() {
    const [item, set] = useState("equity:NVDA");
    return <SymbolInput label="Symbol" value={item} onValueChange={(next) => (told.push(next), set(next))} />;
  }
  const host = await mountIn(<Field />);
  for (const pick of [null, "equity:NVDA", "future:ESZ6", "future:ESZ6"]) {
    await press(button(host));
    await open.at(-1)!.pick(pick);
  }
  expect(told).toEqual(["future:ESZ6"]);
  expect(named(host)).toBe("Symbol ESZ6");
});

test("a pick made after the view under the search was redrawn is told to the redrawn view, against its own symbol", async () => {
  const { open } = search();
  const told: string[] = [];
  let redraw = (_: string) => {};
  function Field() {
    const [item, set] = useState("equity:NVDA");
    redraw = set;
    return <SymbolInput label="Symbol" value={item} onValueChange={(next) => told.push(`${item} to ${next}`)} />;
  }
  const host = await mountIn(<Field />);
  await press(button(host));
  await act(async () => redraw("equity:SPY"));
  await open[0]!.pick("equity:NVDA");
  await press(button(host));
  await open[1]!.pick("equity:SPY");
  expect(told).toEqual(["equity:SPY to equity:NVDA"]);
});

test("a search the host refuses says why and changes nothing", async () => {
  const { open, notes } = search();
  const told: string[] = [];
  const host = await mountIn(<SymbolInput label="Symbol" value="equity:NVDA" onValueChange={(item) => told.push(item)} />);
  await press(button(host));
  await open[0]!.fail(new Error("The pane is not focused"));
  expect([notes, told]).toEqual([["refused: The pane is not focused"], []]);
});
