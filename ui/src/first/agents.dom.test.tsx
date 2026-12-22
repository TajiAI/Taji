// The first run's Agents step: the likeliest four apps ticked, the rest behind "N more", one `agent/connect` for every
// ticked app, then each row's answer and Continue; a refusal other than `register` stands above the list.
import { afterEach, beforeEach, expect, test } from "bun:test";
import { press, registerDom } from "@taji/kit/test/dom";
import type { LinkNode } from "@taji/plugin";

registerDom();
type Platform = { id: string; name: string; current: boolean; registered: boolean; command: string | null; config: string };
const app = (id: string, name: string, over: Partial<Platform> = {}): Platform => ({ command: null, config: `~/.${id}`, current: false, id, name, registered: false, ...over });

/** What `agent/connect` answers, and the list the kernel reads after it. */
let answer: { status: number; body: unknown } = { status: 200, body: {} };
let after: Platform[] = [];
const posts: { url: string; body: unknown }[] = [];
globalThis.fetch = ((url: string, init?: RequestInit) => {
  if (init?.method !== "POST") return String(url).endsWith("/read/agent") ? Promise.resolve(Response.json({ platforms: after })) : new Promise<Response>(() => {});
  posts.push({ url: String(url), body: JSON.parse(String(init.body)) });
  if (String(url).endsWith("/verb/agent/detect")) return new Promise<Response>(() => {});
  return Promise.resolve(Response.json(answer.body, { status: answer.status }));
}) as unknown as typeof fetch;

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: Agents } = await import("./Agents");

let mounted: ReturnType<typeof createRoot> | null = null;
let nexts = 0;
beforeEach(() => {
  answer = { status: 200, body: {} };
  after = [];
  posts.length = 0;
  nexts = 0;
});
afterEach(async () => {
  if (mounted) await act(async () => mounted!.unmount());
  document.body.innerHTML = "";
  mounted = null;
});

const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const link = { accounts: [], venues: {}, vault: { state: "unlocked", device: { kind: "touchid", enrolled: true } } } as unknown as LinkNode;
async function draw(platforms: Platform[]) {
  queryClient.clear();
  queryClient.setQueryData(["read", "agent"], { platforms });
  mounted = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    mounted!.render(
      <QueryClientProvider client={queryClient}>
        <Agents link={link} onNext={() => void nexts++} />
      </QueryClientProvider>,
    ),
  );
}
const rows = () => [...document.querySelectorAll<HTMLInputElement>('[data-eid="first.agents.list"] input[type="checkbox"]')].map((box) => `${box.getAttribute("aria-label")}:${box.checked ? "x" : "-"}`);
const go = () => find("first.agents.go")!;
const connects = () => posts.filter((one) => one.url.endsWith("/verb/agent/connect")).map((one) => one.body);

test("the likeliest four, found on the device, come ticked; N more opens the rest; the act counts what is ticked", async () => {
  await draw([app("zed", "Zed"), app("goose", "Goose"), app("cursor", "Cursor"), app("junie", "Junie", { registered: true }), app("codex", "Codex"), app("claude-code", "Claude Code")]);
  expect(find("first.agents.title")!.textContent).toBe("Bring your agents");
  expect(rows()).toEqual(["Junie:x", "Claude Code:x", "Codex:x", "Cursor:x"]);
  expect(find("first.agent.codex")!.textContent).toContain("Found on this Mac");
  expect(go().textContent).toBe("Connect 4 apps");
  expect(find("first.agents.more")!.textContent).toBe("2 more");
  await press(find("first.agents.more")!);
  expect(rows()).toEqual(["Junie:x", "Claude Code:x", "Codex:x", "Cursor:x", "Zed:-", "Goose:-"]);
  expect(find("first.agents.more")).toBeNull();
  expect(document.activeElement === find("first.agent.zed")!.querySelector("input")).toBe(true);
  for (const id of ["junie", "claude-code", "codex"]) await press(find(`first.agent.${id}`)!.querySelector("input")!);
  expect(go().textContent).toBe("Connect Cursor");
  await press(find("first.agent.cursor")!.querySelector("input")!);
  expect(go().textContent).toBe("Pick at least one app");
  expect((go() as HTMLButtonElement).disabled).toBe(true);
});

test("one press posts every ticked app in one agent/connect, then says Connected, the new-chat line and Continue", async () => {
  await draw([app("codex", "Codex"), app("cursor", "Cursor")]);
  after = [app("codex", "Codex", { registered: true, current: true }), app("cursor", "Cursor", { registered: true, current: true })];
  await press(go());
  await act(async () => new Promise((done) => setTimeout(done, 0)));
  expect(connects()).toEqual([{ platforms: ["codex", "cursor"] }]);
  expect(find("first.agent.codex")!.textContent).toBe("CodexConnected");
  expect(find("first.agent.cursor")!.textContent).toBe("CursorConnected");
  expect(find("first.agents.note")!.textContent).toBe("An app already open picks up Taji in a new chat.");
  expect(find("first.agents.skip")).toBeNull();
  expect(go().textContent).toBe("Continue");
  await press(go());
  expect(nexts).toBe(1);
});

test("a 502 register: a row still unregistered says the kernel's reason, one now registered Connected, and Continue goes on", async () => {
  await draw([app("codex", "Codex"), app("cursor", "Cursor")]);
  answer = { status: 502, body: { error: "register", reason: "cursor: config is not writable" } };
  after = [app("codex", "Codex", { registered: true, current: true }), app("cursor", "Cursor")];
  await press(go());
  await act(async () => new Promise((done) => setTimeout(done, 0)));
  expect(find("first.agent.codex")!.textContent).toBe("CodexConnected");
  expect(find("first.agent.cursor")!.textContent).toBe("CursorCursor: config is not writable");
  expect(go().textContent).toBe("Continue");
  // Try again posts the one that failed, and goes once it is connected.
  expect(find("first.agents.again")!.textContent).toBe("Try again");
  answer = { status: 200, body: {} };
  after = [app("codex", "Codex", { registered: true, current: true }), app("cursor", "Cursor", { registered: true, current: true })];
  await press(find("first.agents.again")!);
  await act(async () => new Promise((done) => setTimeout(done, 0)));
  expect(connects()).toEqual([{ platforms: ["codex", "cursor"] }, { platforms: ["cursor"] }]);
  expect(find("first.agent.codex")!.textContent).toBe("CodexConnected");
  expect(find("first.agent.cursor")!.textContent).toBe("CursorConnected");
  expect(find("first.agents.again")).toBeNull();
});

test("a 409 move_first says the kernel's words above the list and keeps the pick", async () => {
  await draw([app("codex", "Codex")]);
  answer = { status: 409, body: { error: "move_first", reason: "drag Taji to Applications, then open it from there" } };
  after = [app("codex", "Codex")];
  await press(go());
  expect(find("first.agents.said")!.textContent).toBe("Drag Taji to Applications, then open it from there");
  expect(rows()).toEqual(["Codex:x"]);
  expect(go().textContent).toBe("Connect Codex");
});

test("Not now goes on without posting", async () => {
  await draw([app("codex", "Codex")]);
  await press(find("first.agents.skip")!);
  expect(nexts).toBe(1);
  expect(connects()).toEqual([]);
});

test("each row is the app's mark, its name over its state, then its tick; one Taji has no mark for gets its initial", async () => {
  await draw([app("claude-code", "Claude Code"), app("goose", "Goose")]);
  const row = find("first.agent.claude-code")!;
  expect(row.querySelector(".fa-mark img")).not.toBeNull();
  expect(row.querySelector(".fa-words")!.textContent).toBe("Claude CodeFound on this Mac");
  expect(row.lastElementChild!.getAttribute("type")).toBe("checkbox");
  expect(find("first.agent.goose")!.querySelector(".fa-mark img")).toBeNull();
  expect(find("first.agent.goose")!.querySelector(".fa-mark .app-mono")!.getAttribute("data-initial")).toBe("G");
});

const caption = () => find("first.agents.preview")!.querySelector("figcaption span")!.textContent;

test("the sample names the first app ticked or connected, never one left unticked", async () => {
  await draw([app("codex", "Codex"), app("cursor", "Cursor")]);
  expect(caption()).toBe("What Codex does on your desk");
  await press(find("first.agent.codex")!.querySelector("input")!);
  expect(caption()).toBe("What Cursor does on your desk");
  await press(find("first.agent.cursor")!.querySelector("input")!);
  expect(caption()).toBe("What your agent does on your desk");
});
