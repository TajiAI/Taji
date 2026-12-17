// A live desk's composer reads the desk's watchlist for `@`'s rows and no node the kernel does not serve; a plugin's mention and ask put
// chips and a draft on it, and send nothing.
import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { until } from "@taji/kit/test/dom";
import { expect, mock, test } from "bun:test";

GlobalRegistrator.register({ url: "http://localhost/app/" });
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: () => {} }));
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Chat, useChat } = await import("./Chat");
const { ask, mention } = await import("@taji/plugin");
const { onAskPrompt } = await import("./composer");

const urls: string[] = [];
const fake = (async (url: string) => {
  urls.push(String(url));
  if (String(url).includes("/verb/agent/start")) return new Response(JSON.stringify({ session: "s-a", agent: "claude", config: [] }), { status: 200 });
  if (!String(url).includes("/verb/")) return new Promise<Response>(() => {});
  return new Response("{}", { status: 200 });
}) as unknown as typeof fetch;
globalThis.fetch = fake;
window.fetch = fake;

let latest!: ReturnType<typeof useChat>;
const Probe = () => ((latest = useChat()), null);
const root = createRoot(document.body.appendChild(document.createElement("div")));
const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }]);

test("the composer of a live desk reads its watchlist and no signals node", async () => {
  await act(async () => root.render(<QueryClientProvider client={client}><Chat deskId="a"><Probe /></Chat></QueryClientProvider>));
  await act(async () => latest.ensure());
  await until(() => latest.session === "s-a" && urls.some((url) => url.includes("/read/desk/a/watchlist")));
  expect(latest.session).toBe("s-a");
  expect(urls.some((url) => url.includes("/read/desk/a/watchlist"))).toBe(true);
  expect(urls.filter((url) => url.includes("/signals"))).toEqual([]);
});

test("a plugin's mention is a chip under taji://<path> that carries its own text, which Send inlines unread", async () => {
  await act(async () => root.render(<QueryClientProvider client={client}><Chat deskId="a"><Probe /></Chat></QueryClientProvider>));
  const path = "desk/a/layout/panes/7/rows/equity:QRV";
  await act(async () => mention(path, "QRV · table row", '{"symbol":"equity:QRV"}'));
  expect(latest.chips).toEqual([{ uri: `taji://${path}`, path, name: "QRV · table row", text: '{"symbol":"equity:QRV"}' }]);
  expect(urls.some((url) => url.includes("tables") || url.includes("rows/"))).toBe(false);
});

test("the same uri mentioned again replaces its chip, keeping the newer text", async () => {
  await act(async () => root.render(<QueryClientProvider client={client}><Chat deskId="a"><Probe /></Chat></QueryClientProvider>));
  await act(async () => latest.setChips([]));
  const path = "desk/a/layout/panes/7";
  await act(async () => mention(path, "Levels@1", "old"));
  await act(async () => mention(path, "Levels@2", "new"));
  expect(latest.chips).toEqual([{ uri: `taji://${path}`, path, name: "Levels@2", text: "new" }]);
});

/** What a window-realm ask leaves on the draft and the composer: its text, its chips, how often the composer was shown, and whether it sent. */
async function asking(draft: string, question: { text?: string; rows?: unknown }) {
  await act(async () => root.render(<QueryClientProvider client={client}><Chat deskId="a"><Probe /></Chat></QueryClientProvider>));
  await act(async () => (latest.setChips([]), latest.runtime.thread.composer.setText(draft)));
  let shown = 0;
  const stop = onAskPrompt(() => void shown++);
  try {
    await act(async () => ask(question));
  } finally {
    stop();
  }
  return { text: latest.runtime.thread.composer.getState().text, chips: latest.chips, shown, sent: urls.some((url) => url.includes("/verb/agent/send")) };
}

/** The chip of a plugin's `n`th ask on the draft. */
const asked = (n: number, text = '[{"symbol":"equity:QRV"}]', id = "taji") => ({ uri: `taji://plugin/${id}/ask/${n}`, path: `plugin/${id}/ask/${n}`, name: `${id} · ask`, text });

const mount = () => act(async () => root.render(<QueryClientProvider client={client}><Chat deskId="a"><Probe /></Chat></QueryClientProvider>));
const word = async (question: { text?: string; rows?: unknown }) => {
  let said: unknown;
  await act(async () => void (said = await ask(question)));
  return said;
};

test("two asks in a row from one plugin are two chips, each with its own rows", async () => {
  await asking("", { rows: [{ symbol: "equity:QRV" }] });
  await act(async () => ask({ rows: [{ symbol: "equity:SPY" }] }));
  expect(latest.chips).toEqual([asked(1), asked(2, '[{"symbol":"equity:SPY"}]')]);
});

test("an ask numbers its chip after the highest the draft already holds under its plugin, so a reload never reuses a number", async () => {
  await mount();
  await act(async () => latest.setChips([asked(7), asked(2, "[]", "other")]));
  await act(async () => ask({ rows: [1] }));
  expect(latest.chips.map((chip) => chip.uri)).toEqual(["taji://plugin/taji/ask/7", "taji://plugin/other/ask/2", "taji://plugin/taji/ask/8"]);
});

test("an ask fills an empty draft with its text, adds the chip taji://plugin/<id>/ask/<n> carrying its rows, shows the composer and sends nothing", async () => {
  expect(await asking("", { text: "Why did QRV gap?", rows: [{ symbol: "equity:QRV" }] })).toEqual({ text: "Why did QRV gap?", chips: [asked(1)], shown: 1, sent: false });
});

test("an ask keeps a draft the trader typed and adds only its chip", async () => {
  expect(await asking("Mine", { text: "Why did QRV gap?", rows: [{ symbol: "equity:QRV" }] })).toEqual({ text: "Mine", chips: [asked(1)], shown: 1, sent: false });
});

test("an ask answers drafted when its text filled the draft, kept when the trader's words stood", async () => {
  await mount();
  await act(async () => (latest.setChips([]), latest.runtime.thread.composer.setText("")));
  expect(await word({ text: "Why?", rows: [1] })).toBe("drafted");
  expect(await word({ text: "Again?", rows: [2] })).toBe("kept");
});

test("an ask over the draft's five mentions answers full, adds nothing and does not reject", async () => {
  await mount();
  await act(async () => (latest.setChips([]), latest.runtime.thread.composer.setText("")));
  for (const n of [1, 2, 3, 4, 5]) await act(async () => ask({ rows: [n] }));
  expect(latest.chips).toHaveLength(5);
  expect(await word({ text: "More?", rows: [6] })).toBe("full");
  expect(latest.chips).toHaveLength(5);
  expect(latest.runtime.thread.composer.getState().text).toBe("");
});

test("an ask whose rows would take the draft's mentions over 64 KiB answers full, adds nothing and does not reject", async () => {
  await mount();
  const big = (n: number) => ({ ...asked(n, "x".repeat(15 * 1024)) });
  await act(async () => (latest.setChips([big(1), big(2), big(3), big(4)]), latest.runtime.thread.composer.setText("")));
  expect(await word({ text: "More?", rows: "y".repeat(8 * 1024) })).toBe("full");
  expect(latest.chips).toHaveLength(4);
  expect(await word({ rows: "y".repeat(1024) })).toBe("drafted");
});

test("an ask with a text that is not a string is 400 bad_ask", async () => {
  const refused = await ask({ text: 5 as unknown as string }).then(() => null, (error: { status: number; body: { error: string } }) => error);
  expect([refused?.status, refused?.body.error]).toEqual([400, "bad_ask"]);
});

test("an ask with no composer mounted answers none and does not reject", async () => {
  await act(async () => root.unmount());
  expect(await ask({ text: "Why?" })).toBe("none");
});
