// The brokerage picker: the brokerages the Connections card lists, each row opening its own link form.
import { afterEach, beforeEach, expect, test } from "bun:test";
import { mountIn, press, registerDom } from "@taji/kit/test/dom";
import coverage from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage.json";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import type { LinkNode } from "@taji/plugin";

registerDom("http://localhost/app/");
const reducedMotion = (media: string) => ({ media, matches: media.includes("reduced-motion"), addEventListener() {}, removeEventListener() {} });
window.matchMedia = reducedMotion as unknown as typeof window.matchMedia;
globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;

const { act } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: LinkSheet, closeLink } = await import("../link/Sheet");
const { default: BrokeragePick } = await import("./BrokeragePick");

const link = linked as unknown as LinkNode;
const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);

beforeEach(() => {
  queryClient.clear();
  queryClient.setQueryData(["read", "link"], link);
  queryClient.setQueryData(["read", "link/forms"], forms);
  queryClient.setQueryData(["read", "plugins"], root.plugins);
  queryClient.setQueryData(["read", "data/coverage"], coverage);
});
afterEach(async () => {
  await act(async () => closeLink());
  document.body.innerHTML = "";
});

test("Link a brokerage lists the card's brokerages; choosing one closes the list and opens its form", async () => {
  await mountIn(
    <QueryClientProvider client={queryClient}>
      <BrokeragePick trigger={<button type="button" data-eid="ask">Link a brokerage</button>} />
      <LinkSheet link={link} first={false} />
    </QueryClientProvider>,
  );
  expect(find("brokerage.pick")).toBeNull();
  await press(find("ask")!);

  const rows = [...document.querySelectorAll<HTMLElement>('[data-eid="brokerage.pick.rows"] > .cx-row')].map((row) => row.dataset.eid!.replace("brokerage.pick.", ""));
  const venues = root.plugins.filter((one) => one.kind === "venue").map((one) => one.id);
  expect(rows).toContain("alpaca");
  expect(rows).toContain("tradestation");
  expect(rows.every((key) => venues.includes(key))).toBe(true);
  // A venue with no link form (a keyless crypto feed) is not a brokerage to link.
  const formed = new Set(forms.forms.map((one) => one.plugin));
  expect(rows.every((key) => formed.has(key))).toBe(true);

  await press(find("brokerage.pick.tradestation.open")!);
  expect(find("brokerage.pick")).toBeNull();
  expect(find("link.sheet")?.dataset.form).toBe("tradestation-sim");
});
