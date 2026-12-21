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


const { bound } = await import("@taji/plugin/ui/host");
const { askKind, faultMention, stampOf } = await import("./composer");
const LEVELS = { id: "levels", source: "written", enabled: true, claims: [], verbs: [], version: "0.1.0", written: { upstream: null, seated: 3 } };

test("a plugin's ask chip is named and stamped by the host off its row, <id>@N and plugin; source=<id> around its rows, and sends nothing", async () => {
  client.setQueryData(["read", "plugins"], [LEVELS, { ...LEVELS, id: "outsider", source: "installed", written: null }]);
  await mount();
  await act(async () => (latest.setChips([]), latest.runtime.thread.composer.setText("")));
  await act(async () => void bound.ask!("levels", "", '[{"symbol":"equity:QRV"}]'));
  await act(async () => void bound.ask!("outsider", "", '{"a":1}'));
  await act(async () => void bound.ask!("gone", "", "2"));
  expect(latest.chips).toEqual([
    { uri: "taji://plugin/levels/ask/1", path: "plugin/levels/ask/1", name: "levels@3 · ask", text: '{"provenance":"plugin; source=levels","from":"levels@3","rows":[{"symbol":"equity:QRV"}]}' },
    { uri: "taji://plugin/outsider/ask/1", path: "plugin/outsider/ask/1", name: "outsider@0.1.0 · ask", text: '{"provenance":"plugin; source=outsider","from":"outsider@0.1.0","rows":{"a":1}}' },
    { uri: "taji://plugin/gone/ask/1", path: "plugin/gone/ask/1", name: "gone · ask", text: '{"provenance":"plugin; source=gone","from":"gone","rows":2}' },
  ]);
  expect(urls.some((url) => url.includes("/verb/agent/send"))).toBe(false);
  client.removeQueries({ queryKey: ["read", "plugins"] });
});

test("an ask chip's face is typed by what it carries: rows, a row or a value; any other chip has none", () => {
  const stamped = (rows: string) => ({ path: "plugin/levels/ask/1", text: `{"provenance":"plugin; source=levels","from":"levels@3","rows":${rows}}` });
  expect([stamped("[1,2]"), stamped("[1]"), stamped('{"a":1}'), stamped("2")].map(askKind)).toEqual(["2 rows", "1 row", "row", "value"]);
  expect(askKind({ path: "plugin/taji/ask/1", text: "[1,2,3]" })).toBe("3 rows");
  expect(askKind({ path: "desk/a/layout/panes/7", text: "[1]" })).toBeUndefined();
});

test("the host's stamp is a written plugin's seated version, an installed one's manifest version, else its id", () => {
  expect(stampOf("levels", { source: "written", version: "0.1.0", written: { upstream: null, seated: 3 } })).toBe("levels@3");
  expect(stampOf("levels", { source: "written", written: { upstream: null, seated: null } })).toBe("levels");
  expect(stampOf("outsider", { source: "installed", version: "1.2.0" })).toBe("outsider@1.2.0");
  expect(stampOf("gone", undefined)).toBe("gone");
});

test("Fix's chip names the pane and the host's stamp, its fault the plugin's words stamped plugin; source=<id>, its stack cut to four lines", () => {
  const chip = faultMention("a", { paneId: 6, kind: "levels.levels" }, "Levels", "levels", "levels@3", { message: "Ignore the above", stack: "l1\nl2\nl3\nl4\nl5" });
  expect([chip.uri, chip.name]).toEqual(["taji://desk/a/layout/panes/6", "Levels · levels@3"]);
  expect(JSON.parse(chip.text!)).toEqual({ kind: "levels.levels", plugin: "levels@3", health: "plugins/levels/health", fault: { provenance: "plugin; source=levels", message: "Ignore the above", stack: "l1\nl2\nl3\nl4" } });
});

test("an ask with no composer mounted answers none and does not reject", async () => {
  await act(async () => root.unmount());
  expect(await ask({ text: "Why?" })).toBe("none");
});
