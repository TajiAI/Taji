// Chapter 2, "Bring any data": What My Desk reads opened as the Plan sheet (`#reads=<desk>`), the agent's focus on a pane,
// the Robinhood account row's Connect pressed to open its venue sheet (nothing linked) and that closed, the Plan closed. Asserts the sheet
// names a source for each pane that reads one, the working card and the attention rim on the pane while the focus runs, the
// pane focuses, the venue sheet renders.
import type { components } from "@taji/wire";
import { act } from "./agent";
import type { Film } from "./run";

type Arrangement = components["schemas"]["Arrangement"];

export async function ch2(film: Film) {
  const { page, see, read } = film;
  const desk = film.desk;
  const layout = await read<Arrangement>(`desk/${desk}/layout`);
  const reading = layout.panes.filter((pane) => (pane.reads?.length ?? 0) > 0);

  film.step("reads sheet");
  await page.evaluate((id) => void (location.hash = `reads=${id}`), desk);
  await see(`the Plan to name a source for each of the ${reading.length} panes that read one`, async () => {
    const plan = page.locator('[data-eid="plan"]');
    if ((await plan.count()) === 0) return "no plan";
    // A pane's own row, not its indicators' rows under it.
    const rows = await plan.locator('[data-eid^="plan.row.layouts["]').evaluateAll((all) =>
      all
        .filter((row) => /\.pane\[\d+\]$/.test(row.getAttribute("data-eid") ?? ""))
        .map((row) => ({ eid: row.getAttribute("data-eid"), state: row.getAttribute("data-state"), from: [...row.querySelectorAll(".plan-from[data-provider]")].map((one) => one.getAttribute("data-provider")) })),
    );
    const sourced = rows.filter((row) => row.from.length > 0).length;
    const words = rows.map((row) => `${row.eid}=${row.state}[${row.from.join(",")}]`).join(" ");
    return sourced >= reading.length ? true : `${sourced} pane rows name a provider: ${words || "no pane rows"}`;
  });

  film.step("layout/focus_pane");
  const target = (reading.at(-1) ?? layout.panes.at(-1))!.paneId;
  await act("Which pane reads my data?", [{ route: `verb/desk/${desk}/layout/focus_pane`, body: { pane_id: target } }], { during: () => film.working("layout/focus_pane", async () => target) });
  await see(`pane ${target} focused`, async () => {
    const active = await page.locator('[data-eid="pane"][data-active="true"]').getAttribute("data-pane-id", { timeout: 1000 }).catch(() => null);
    return active === String(target) ? true : `active pane ${active}`;
  });

  film.step("Robinhood Connect");
  const row = page.locator('[data-eid="plan.accounts"] [data-eid^="plan.account."]').filter({ hasText: /robinhood/i });
  const connect = row.locator('[data-eid$=".connect"]');
  const found = await see("a Robinhood account row with Connect in the Plan", async () => {
    if ((await connect.count()) > 0) return true;
    const rows = await page.locator('[data-eid^="plan.account."]').evaluateAll((all) => all.map((one) => one.getAttribute("data-eid")).join(" "));
    return `account rows: ${rows || "none"}`;
  });
  if (found) {
    await connect.first().click({ timeout: 5000 });
    if (await see("the venue sheet to render", async () => ((await page.locator('[data-eid="link.sheet"]').count()) > 0 ? true : "no link.sheet"))) {
      film.step("link.sheet.close");
      await page.locator('[data-eid="link.sheet.close"]').first().click({ timeout: 5000 });
      await see("the venue sheet closed", async () => ((await page.locator('[data-eid="link.sheet"]').count()) === 0 ? true : "the venue sheet still open"));
    }
  }

  film.step("plan.close");
  const close = page.locator('[data-eid="plan.close"]');
  if ((await close.count()) > 0) await close.first().click({ timeout: 5000 });
  await see("the Plan closed", async () => ((await page.locator('[data-eid="plan"]').count()) === 0 ? true : "the plan still open"));
}
