// Page Quit routes through `window.taji.quit` inside Taji's window and falls back to `verb("ui/quit", ...)` in a browser; the kernel's refusal over held exits opens the confirm.
import { registerDom } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, test } from "bun:test";

registerDom("http://localhost/app/");
const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { QuitButton } = await import("./Quit");

let posts: string[] = [];
let bodies: string[] = [];
/** The kernel's answer to a post of `body` to `ui/quit`; a 204 by default. */
let quitAnswer: (body: string) => Response = () => new Response(null, { status: 204 });
const realFetch = globalThis.fetch;
let root: ReturnType<typeof createRoot> | null = null;

beforeEach(() => {
  posts = [];
  bodies = [];
  queryClient.clear();
  document.body.innerHTML = "";
  delete (window as unknown as { taji?: unknown }).taji;
  quitAnswer = () => new Response(null, { status: 204 });
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url.startsWith("/verb/")) {
      posts.push(url);
      bodies.push(String(init?.body ?? ""));
      return quitAnswer(String(init?.body ?? ""));
    }
    return new Promise<Response>(() => {});
  }) as typeof fetch;
});

afterEach(async () => {
  delete (window as unknown as { taji?: unknown }).taji;
  globalThis.fetch = realFetch;
  await act(async () => root?.unmount());
  root = null;
});

async function renderQuit() {
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root!.render(createElement(QueryClientProvider, { client: queryClient }, createElement(QuitButton, { className: "btn", eid: "test.quit" }))),
  );
}

test("inside Taji's window, Quit calls window.taji.quit and does not post ui/quit", async () => {
  let bridgeCalls = 0;
  (window as unknown as { taji: { quit: () => Promise<void> } }).taji = {
    quit: async () => void bridgeCalls++,
  };
  await renderQuit();
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="test.quit"]')!.click());
  expect(bridgeCalls).toBe(1);
  expect(posts).toEqual([]);
});

test("after confirming while something runs, Quit calls window.taji.quit", async () => {
  let bridgeCalls = 0;
  (window as unknown as { taji: { quit: () => Promise<void> } }).taji = {
    quit: async () => void bridgeCalls++,
  };
  queryClient.setQueryData(["read", "busy"], { running: ["orb on Alpaca paper"], held: [] });
  await renderQuit();
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="test.quit"]')!.click());
  expect(bridgeCalls).toBe(0);
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="quit.confirm.go"]')!.click());
  expect(bridgeCalls).toBe(1);
  expect(posts).toEqual([]);
});

test("in a browser tab without the window bridge, Quit posts verb ui/quit", async () => {
  await renderQuit();
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="test.quit"]')!.click());
  expect(posts).toEqual(["/verb/ui/quit"]);
});

test("before anything has loaded, Quit asks the kernel first and draws the exits it holds in the confirm", async () => {
  const held = ["AMD stop 95 on taji_sim"];
  quitAnswer = (body) =>
    JSON.parse(body).stop_exits === true
      ? new Response(JSON.stringify({ quit: true }), { status: 200 })
      : new Response(JSON.stringify({ error: "holds_exits", reason: "Taji holds 1 exit", held }), { status: 409 });
  await renderQuit();
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="test.quit"]')!.click());
  expect(bodies.map((body) => JSON.parse(body))).toEqual([{}]);
  expect(document.querySelector('[data-eid="quit.confirm.said"]')?.textContent).toBe(
    "Taji holds 1 exit: AMD stop 95 on taji_sim. It is not sent while Taji is closed. Positions stay open.",
  );
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="quit.confirm.go"]')!.click());
  expect(bodies.map((body) => JSON.parse(body))).toEqual([{}, { stop_exits: true }]);
});
