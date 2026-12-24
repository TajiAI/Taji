// One approval card per state: its level off the stakes, the standing act's two presses, the wait before its primary takes
// one, a warn row, the agent's reason, the sheet's end, busy and a down link; and no surface word that is Taji's machinery
// or the generic tool prompt's.
import { mountIn, press, registerDom } from "@taji/kit/test/dom";
import { afterEach, expect, spyOn, test } from "bun:test";
import type { components } from "@taji/wire";

registerDom("http://localhost/app/");
// The card's clock, moved by hand.
let clock = 0;
spyOn(performance, "now").mockImplementation(() => clock);
const { act, useState } = await import("react");
const { default: ApprovalCard } = await import("./ApprovalCard");
type Props = Parameters<typeof ApprovalCard>[0];
type Stakes = components["schemas"]["Stakes"];

const STAKES: Stakes = {
  verb: "Place order",
  sentence: "Buy 10 AAPL at 185.00 limit · $1,850.00 · 1.8% of buying power · no stop",
  side: "paper",
  standing: false,
  notional: "1850.00",
  buying_power_pct: "1.80",
  stops: [],
  risk: null,
  fee: null,
  rationale: null,
  details: [
    { label: "Order", value: "Buy 10 AAPL limit 185.00, day", warn: false },
    { label: "Cost", value: "$1,850.00", warn: false },
    { label: "Stop", value: "None", warn: true },
  ],
};

let calls: string[] = [];
afterEach(() => {
  calls = [];
  document.body.innerHTML = "";
});
const card = (over: Partial<Props> = {}, stakes: Partial<Stakes> = {}) => (
  <ApprovalCard
    surface="card"
    id="a"
    eid="approvals.card"
    by={<span>Claude Code</span>}
    agent="Claude Code"
    stakes={{ ...STAKES, ...stakes }}
    account={null}
    why="Approvals are on for this account."
    origin={[]}
    waits={null}
    minutesLeft={58}
    busy={false}
    refused={null}
    blocked={null}
    ended={null}
    onApprove={() => calls.push("approve")}
    onDecline={() => calls.push("decline")}
    onDone={() => calls.push("done")}
    {...over}
  />
);
const draw = (...props: Parameters<typeof card>) => mountIn(card(...props));
const q = (host: HTMLElement, eid: string) => host.querySelector<HTMLButtonElement>(`[data-eid="${eid}"]`);

test("plain: paper's tag, the verb as title and primary, the sentence describing the region, Decline before it", async () => {
  const host = await draw();
  const card = host.querySelector(".ask-card")!;
  expect(card.getAttribute("data-level")).toBe("plain");
  expect(card.querySelector(".acct-stage")?.textContent).toBe("Paper");
  expect(document.getElementById(card.getAttribute("aria-labelledby")!)?.textContent).toBe("Place order");
  expect(document.getElementById(card.getAttribute("aria-describedby")!)?.textContent).toBe(STAKES.sentence);
  expect([...card.querySelectorAll("button")].map((one) => one.textContent)).toEqual(["Decline", "Place order"]);
  expect(q(host, "approvals.approve")!.getAttribute("data-variant")).toBe("prominent");
  expect(host.textContent).toContain("58 min left");
  expect(document.activeElement).toBe(document.body);
  clock += 500;
  await press(q(host, "approvals.approve")!);
  await press(q(host, "approvals.decline")!);
  expect(calls).toEqual(["approve", "decline"]);
});

test("live: the Live tag and the live level, one press approves", async () => {
  const host = await draw({}, { side: "live" });
  expect(host.querySelector(".ask-card")!.getAttribute("data-level")).toBe("live");
  expect(host.querySelector(".acct-stage.live")?.textContent).toBe("Live");
  expect(host.querySelector('[data-eid="approvals.live"]')).toBeNull();
  clock += 500;
  await press(q(host, "approvals.approve")!);
  expect(calls).toEqual(["approve"]);
});

test("on every surface no button takes a press in its first 500 ms, looking no different, then each does", async () => {
  for (const surface of ["card", "row", "sheet"] as const)
    for (const [eid, call, ended] of [["approvals.approve", "approve", null], ["approvals.decline", "decline", null], ["approvals.done", "done", "Declined"]] as const) {
      calls = [];
      const host = await draw({ surface, ended });
      const button = q(host, eid)!;
      const drawn = button.outerHTML;
      clock += 499;
      await press(button);
      expect([surface, eid, calls]).toEqual([surface, eid, []]);
      clock += 1;
      expect(button.outerHTML).toBe(drawn);
      await press(button);
      expect([surface, eid, calls]).toEqual([surface, eid, [call]]);
    }
});

test("a card that changes height moves its foot, which waits its 500 ms again", async () => {
  const real = globalThis.ResizeObserver;
  let resized = () => {};
  globalThis.ResizeObserver = class {
    constructor(private told: () => void) {}
    observe() {
      resized = this.told;
    }
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
  try {
    const host = await draw();
    clock += 500;
    resized();
    clock += 499;
    await press(q(host, "approvals.approve")!);
    expect(calls).toEqual([]);
    clock += 1;
    await press(q(host, "approvals.approve")!);
    expect(calls).toEqual(["approve"]);
  } finally {
    globalThis.ResizeObserver = real;
  }
});

test("a card reads who asks, the act, the sentence, the stage, then what it does to the position before its other rows", async () => {
  const details = [
    { label: "Order", value: "AAPL · SELL · 150 shares", warn: false },
    { label: "Position", value: "Closes your position and opens a short of 50", warn: true },
    { label: "Stop", value: "None", warn: true },
  ];
  const host = await draw({}, { side: "live", sentence: "Sell 150 AAPL at market", details });
  const read = [...host.querySelectorAll(".ask-by > *, .ask-sentence, .ask-acct, .ask-rows > div")].map((one) => one.textContent);
  expect(read).toEqual([
    "Claude Code",
    "Place order",
    "Sell 150 AAPL at market",
    "Live",
    "PositionCloses your position and opens a short of 50",
    "OrderAAPL · SELL · 150 shares",
    "StopNone",
  ]);
});

test("the account stands beside the stage on a live card, and elsewhere only where the sentence does not name it", async () => {
  const account = { id: "acme_1", brokerage: "acme", alias: "Acme one", tail: "0001", live: false } as unknown as Props["account"];
  for (const [side, sentence, row, drawn] of [
    ["live", "Buy 1 AAPL on Acme one ····0001", account, true],
    ["paper", "Buy 1 AAPL on Acme one ····0001", account, false],
    ["paper", "Arm the AAPL plan", account, true],
    ["paper", "Arm the AAPL plan", "acme_gone", true],
    ["sim", "Buy 1 AAPL", account, false],
    ["live", "Buy 1 AAPL", null, false],
  ] as const) {
    const host = await draw({ account: row }, { side, sentence });
    const stage = { live: "Live", paper: "Paper", sim: "Sim" }[side];
    expect([side, sentence, host.querySelector(".ask-acct")!.textContent !== stage]).toEqual([side, sentence, drawn]);
  }
});

test("another approval drawn in the same card waits its own 500 ms", async () => {
  let turn = () => {};
  const Place = () => {
    const [id, setId] = useState("a");
    turn = () => setId("b");
    return card({ id });
  };
  const host = await mountIn(<Place />);
  clock += 500;
  await act(async () => turn());
  clock += 150;
  await press(q(host, "approvals.approve")!);
  expect(calls).toEqual([]);
  clock += 350;
  await press(q(host, "approvals.approve")!);
  expect(calls).toEqual(["approve"]);
});

test("sim: the Sim tag at the plain level", async () => {
  const host = await draw({}, { side: "sim" });
  expect(host.querySelector(".ask-card")!.getAttribute("data-level")).toBe("plain");
  expect(host.querySelector(".acct-stage")?.textContent).toBe("Sim");
});

test("standing: the first press asks again, Back restores, the second press approves once", async () => {
  const host = await draw({}, { side: "live", standing: true, verb: "Arm strategy", sentence: "Arm orb on a live account · up to $5,000.00 at a time" });
  expect(host.querySelector(".ask-card")!.getAttribute("data-level")).toBe("standing");
  expect(host.querySelector('[data-eid="approvals.live"]')?.textContent).toBe("LIVE");
  expect(host.querySelector(".acct-stage")).toBeNull();
  expect(q(host, "approvals.approve")!.getAttribute("data-variant")).toBe("prominent");
  clock += 500;
  await press(q(host, "approvals.approve")!);
  expect(calls).toEqual([]);
  expect(host.querySelector('[data-eid="approvals.confirm"]')?.textContent).toContain("This lets it place orders with real money without asking you again.");
  expect(q(host, "approvals.decline")).toBeNull();
  clock += 500;
  await press(q(host, "approvals.back")!);
  expect(host.querySelector('[data-eid="approvals.confirm"]')).toBeNull();
  expect(q(host, "approvals.decline")).not.toBeNull();
  for (const _ of [1, 2]) {
    clock += 500;
    await press(q(host, "approvals.approve")!);
  }
  expect(calls).toEqual(["approve"]);
});

test("standing: a second press 150 ms after the first approves nothing, one at 500 ms does", async () => {
  const host = await draw({}, { side: "live", standing: true });
  clock += 500;
  await press(q(host, "approvals.approve")!);
  clock += 150;
  await press(q(host, "approvals.approve")!);
  expect(calls).toEqual([]);
  expect(q(host, "approvals.confirm")).not.toBeNull();
  clock += 350;
  await press(q(host, "approvals.approve")!);
  expect(calls).toEqual(["approve"]);
});

test("a warn row's value is marked; every row is the kernel's label and value", async () => {
  const host = await draw();
  const rows = [...host.querySelectorAll(".ask-rows > div")];
  expect(rows.map((row) => [row.querySelector("dt")?.textContent, row.querySelector("dd")?.textContent, row.hasAttribute("data-warn")])).toEqual([
    ["Order", "Buy 10 AAPL limit 185.00, day", false],
    ["Cost", "$1,850.00", false],
    ["Stop", "None", true],
  ]);
});

test("a rationale sits under its agent's caption, clamped until More, and Less clamps it again", async () => {
  const tall = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "scrollHeight");
  Object.defineProperty(HTMLElement.prototype, "scrollHeight", { configurable: true, get: () => 200 });
  try {
    const host = await draw({}, { rationale: "Breakout over the opening range on twice the volume." });
    expect(host.querySelector(".ask-reason .ask-cap")?.textContent).toBe("Claude Code's reason");
    const text = host.querySelector(".ask-reason-text")!;
    expect(text.textContent).toBe("Breakout over the opening range on twice the volume.");
    expect(text.hasAttribute("data-open")).toBe(false);
    const more = host.querySelector<HTMLButtonElement>(".ask-more")!;
    expect([more.textContent, more.getAttribute("aria-expanded")]).toEqual(["More", "false"]);
    await press(more);
    expect(text.hasAttribute("data-open")).toBe(true);
    expect([more.textContent, more.getAttribute("aria-expanded")]).toEqual(["Less", "true"]);
    await press(more);
    expect(text.hasAttribute("data-open")).toBe(false);
  } finally {
    if (tall) Object.defineProperty(HTMLElement.prototype, "scrollHeight", tall);
  }
});

test("no rationale draws no caption", async () => {
  const host = await draw();
  expect(host.querySelector(".ask-reason")).toBeNull();
  expect(host.textContent).not.toContain("reason");
});

test("an ended act draws its line and Done, and neither its buttons nor its minutes left", async () => {
  for (const surface of ["card", "sheet"] as const) {
    const host = await draw({ surface, ended: "Declined" });
    expect([...host.querySelectorAll(".ask-foot > *")].map((one) => one.textContent)).toEqual(["Declined", "Done"]);
  }
});

test("the sheet's primary comes over Decline", async () => {
  const host = await draw({ surface: "sheet", minutesLeft: null });
  expect([...host.querySelectorAll(".ask-foot button")].map((one) => one.textContent)).toEqual(["Place order", "Decline"]);
});

test("busy disables both", async () => {
  const host = await draw({ busy: true });
  expect(q(host, "approvals.approve")!.disabled).toBe(true);
  expect(q(host, "approvals.decline")!.disabled).toBe(true);
});

test("blocked disables the primary alone, described by the link's line", async () => {
  const host = await draw({ blocked: { line: <p id="down">Can't reach your device</p>, describe: { "aria-describedby": "down" }, refused: true } });
  expect(q(host, "approvals.approve")!.disabled).toBe(true);
  expect(q(host, "approvals.approve")!.getAttribute("aria-describedby")).toBe("down");
  expect(q(host, "approvals.decline")!.disabled).toBe(false);
  expect(host.textContent).toContain("Can't reach your device");
});

test("waits draws Taji's line that it asks again", async () => {
  const host = await draw({ waits: "Approvals are on for this account: Taji asks you again before it sends." });
  expect(host.querySelector(".ask-waits")?.textContent).toBe("Approvals are on for this account: Taji asks you again before it sends.");
});

test("no surface word is the generic prompt's or Taji's machinery", async () => {
  for (const over of [{}, { surface: "row" as const, minutesLeft: null }, { surface: "sheet" as const, minutesLeft: null }]) {
    const host = await draw(over, { side: "live" });
    const text = [...host.querySelectorAll("*")].filter((one) => one.children.length === 0).map((one) => one.textContent ?? "");
    for (const word of text) {
      expect(["Approve", "Allow", "Reject", "Deny"]).not.toContain(word);
      expect(word).not.toMatch(/[a-z]+_[a-z]+|\w+\/\w+\/\w+/);
    }
    document.body.innerHTML = "";
  }
});
