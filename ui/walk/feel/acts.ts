// The acts and streams the feel walk times, on the desks `feel.ts` seated.
import type { Drive } from "./feel";

const MOD = "Meta";

export default async function ({ page, cdp, act, stream, call, sleep, eid, busy, plain, out, say }: Drive) {
  const other = plain.id ?? plain.desk ?? (await call<{ id: string }[]>("/read/desks")).find((d) => d.id !== busy)!.id;
  const has = (selector: string) => `document.querySelector(${JSON.stringify(selector)})`;
  const none = (selector: string) => `!${has(selector)}`;
  const press = (name: string) => () => page.locator(eid(name)).first().click({ timeout: 3000 });
  const key = (chord: string) => () => page.keyboard.press(chord);
  const esc = async () => (await page.keyboard.press("Escape"), await sleep(250));
  const bars = `[...document.querySelectorAll("canvas[data-bars]")].some((c) => +c.dataset.bars > 0)`;
  const symbolIs = (s: string) => `(document.querySelector('[data-eid="toolbar.symbol"]')?.textContent ?? "").includes(${JSON.stringify(s)})`;
  const canvas = async () => (await page.locator("canvas[data-bars]").first().boundingBox())!;

  const pass = async (slow: string) => {
    await act(page, `open account menu${slow}`, press("side.account"), has(eid("side.account.menu")), {}, 3, esc);
    await act(page, `open symbol search${slow}`, press("toolbar.symbol"), has(eid("search.input")), {}, 3, esc);
    await page.locator(eid("toolbar.symbol")).first().click().catch(() => {});
    await sleep(300);
    await act(page, `type in symbol search${slow}`, () => page.keyboard.type("L1", { delay: 60 }), `${has(eid("search.input"))}?.value === "L1"`, { done: 200 });
    await esc();
    for (const s of ["L07", "L08"]) await act(page, `watchlist row to chart, ${s}${slow}`, () => page.locator(`${eid("watchlist.row")}:has-text("${s}")`).first().click({ timeout: 3000 }), symbolIs(s), {});
    await act(page, `watchlist row to chart, seen${slow}`, () => page.locator(`${eid("watchlist.row")}:has-text("L07")`).first().click({ timeout: 3000 }), `${symbolIs("L07")} && ${bars}`, {});
    await act(page, `desk switch, first${slow}`, press(`side.desk.${other}.name`), `${has(`[data-eid="side.desk.${other}.name"][aria-current="true"]`)} && ${none(eid("watchlist.row"))} && ${bars}`, {});
    await act(page, `desk switch back to the busy one${slow}`, press(`side.desk.${busy}.name`), `${has(eid("watchlist.row"))} && ${bars}`, {});
    await act(page, `desk switch, seen${slow}`, press(`side.desk.${other}.name`), `${has(`[data-eid="side.desk.${other}.name"][aria-current="true"]`)} && ${none(eid("watchlist.row"))} && ${bars}`, {});
    await page.locator(eid(`side.desk.${busy}.name`)).click();
    await sleep(1200);
    await act(page, `hide and show the sidebar${slow}`, key(`${MOD}+b`), null, {}, 4);
    await act(page, `focus the prompt${slow}`, key(`${MOD}+k`), `document.activeElement?.matches('textarea, [contenteditable], input')`, {}, 1);
    await act(page, `type in the prompt${slow}`, () => page.keyboard.type("compare the last four quarters of revenue", { delay: 35 }), null, {});
    for (let i = 0; i < 41; i++) await page.keyboard.press("Backspace");
    await esc();
    await act(page, `open Settings, first${slow}`, key(`${MOD}+,`), `/Settings/.test(document.querySelector('h1,h2,[role="heading"]')?.textContent ?? "") || ${has('[data-eid^="settings"]')}`, {});
    await page.screenshot({ path: `${out}/settings${slow.trim() && "-slow"}.png` });
    await esc();
    await act(page, `open Settings, again${slow}`, key(`${MOD}+,`), has('[data-eid^="settings"]'), {});
    await esc();
    await act(page, `open the catalog${slow}`, press("side.catalog"), has('[data-eid^="catalog.tab"]'), {});
    await esc();
    await sleep(600);
  };
  await pass("");
  await cdp.send("Network.enable");
  await cdp.send("Network.emulateNetworkConditions", { offline: false, latency: 300, downloadThroughput: -1, uploadThroughput: -1 });
  await pass(" +300ms");
  await cdp.send("Network.emulateNetworkConditions", { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
  await sleep(1500);

  await stream(page, cdp, "busy desk, ticks alone", () => sleep(5000));
  const box = await canvas();
  const [x, y] = [box.x + box.width * 0.5, box.y + box.height * 0.5];
  const moves = async (n: number, at: (i: number) => [number, number]) => {
    for (let i = 0; i < n; i++) (await page.mouse.move(...at(i)), await sleep(8));
  };
  await stream(page, cdp, "crosshair over the chart", () => moves(200, (i) => [x + 120 * Math.sin(i / 12), y + 60 * Math.cos(i / 9)]));
  await stream(page, cdp, "pan the chart", async () => {
    await page.mouse.move(x, y);
    await page.mouse.down();
    await moves(200, (i) => [x + 140 * Math.sin(i / 20), y]);
    await page.mouse.up();
  });
  await stream(page, cdp, "zoom the chart", async () => {
    for (let i = 0; i < 120; i++) (await page.mouse.wheel(0, i % 40 < 20 ? 30 : -30), await sleep(12));
  });
  const row = await page.locator(eid("watchlist.row")).first().boundingBox();
  if (row) {
    await page.mouse.move(row.x + 40, row.y + 40);
    await stream(page, cdp, "scroll the watchlist", async () => {
      for (let i = 0; i < 150; i++) (await page.mouse.wheel(0, i % 60 < 30 ? 60 : -60), await sleep(12));
    });
  }
  await page.locator(eid(`side.desk.${other}.name`)).click();
  await sleep(1500);
  await stream(page, cdp, "plain desk, ticks alone", () => sleep(4000));
  const heap = async () => {
    await cdp.send("HeapProfiler.enable");
    await cdp.send("HeapProfiler.collectGarbage");
    const m = Object.fromEntries((await cdp.send("Performance.getMetrics")).metrics.map((one) => [one.name, one.value]));
    return { heapMB: Math.round(m.JSHeapUsedSize! / 1e5) / 10, nodes: m.Nodes, listeners: m.JSEventListeners };
  };
  const start = await heap();
  for (let i = 0; i < 20; i++) for (const id of [busy, other]) (await page.locator(eid(`side.desk.${id}.name`)).click(), await sleep(150));
  await sleep(1500);
  const end = await heap();
  say({ name: "20 desk switches, kept", heapMB: `${start.heapMB}>${end.heapMB}`, nodes: `${start.nodes}>${end.nodes}`, listeners: `${start.listeners}>${end.listeners}` }, end.nodes! > start.nodes! * 1.5 ? ["nodes 1.5x"] : []);
}
